//! Recheck every subscription, including those without accepted proposals.

mod editor;

pub(in crate::cli) use editor::edit;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    Coverage, Current, Disclosure, Handoff, Result, Selection, Terminal, bundle, current_entry,
    export_json, portfolio, summarize, worklist,
};
use crate::apps::evidence::retain_proposals;
use crate::apps::portfolio::{
    PORTFOLIO_LIMIT, Proposal,
    decisions::{Decision, DecisionSheet, Item, Movement},
};
use crate::cli::managed::{hex_digest, read_artifact};

const MISMATCH: &str =
    "decision sheet mismatch; preserve the original audit and every proposal in order";

#[derive(Default, Serialize)]
pub(in crate::cli::apps) struct Summary {
    audit_sha256: String,
    sheet_sha256: String,
    accepted: usize,
    declined: usize,
    pending: usize,
}

impl Summary {
    pub(in crate::cli::apps) fn display(&self, ui: &mut Terminal<'_>) -> Result<()> {
        writeln!(ui.out, "Decision sheet SHA-256: {}", self.sheet_sha256)?;
        writeln!(
            ui.out,
            "External decisions: {} accepted | {} declined | {} pending. Not proof of approval.",
            self.accepted, self.declined, self.pending
        )?;
        Ok(())
    }
}

fn movement(key: &str, proposal: Proposal) -> Result<Movement> {
    let Proposal::Mapped {
        record,
        license,
        action,
        target,
        owner,
        access_loss_review,
        ..
    } = proposal
    else {
        return Err("expected a mapped proposal".into());
    };
    Ok(Movement {
        profile: key.to_owned(),
        record,
        license,
        action,
        target,
        owner,
        access_loss_review,
    })
}

fn digest(bytes: &[u8]) -> String {
    hex_digest(Sha256::digest(bytes))
}

fn read_sheet(path: &Path, expected: Option<&str>) -> Result<(DecisionSheet, String)> {
    let bytes = read_artifact(path, "decision sheet", 64)?;
    let actual = digest(&bytes);
    if expected.is_some_and(|pin| !pin.eq_ignore_ascii_case(&actual)) {
        return Err("decision sheet differs from the expected SHA-256".into());
    }
    Ok((DecisionSheet::parse(&bytes)?, actual))
}

#[derive(Default)]
struct Replies(BTreeMap<String, (PathBuf, String)>);

impl Replies {
    fn add(&mut self, key: String, path: PathBuf, pin: String) -> Result<()> {
        if !crate::apps::valid_key(&key)
            || pin.len() != 64
            || !pin.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("expected a profile key and the full response SHA-256".into());
        }
        if self.0.insert(key, (path, pin)).is_some() {
            return Err("supply only one response per profile".into());
        }
        Ok(())
    }

    fn parse(args: &[OsString]) -> Result<Self> {
        let mut replies = Self::default();
        for reply in args.chunks(3) {
            let [key, path, pin] = reply else {
                return Err("expected profile, response file and SHA-256".into());
            };
            let key = key.to_str().ok_or("invalid response profile")?;
            let pin = pin.to_str().ok_or("invalid response SHA-256")?;
            replies.add(key.into(), path.into(), pin.into())?;
        }
        Ok(replies)
    }
}

enum Output<'a> {
    Sheet {
        path: &'a Path,
        profile: Option<&'a str>,
        replies: Replies,
    },
    Preview {
        json: bool,
    },
    Export(&'a Path),
    Guided,
}

pub(super) fn run(ui: &mut Terminal<'_>, from: &Path, options: &Handoff) -> Result<()> {
    let sheet = options.decision_template || !options.collect_decisions.is_empty();
    let output = match (sheet, options.export.as_deref()) {
        (true, Some(path)) => Output::Sheet {
            path,
            profile: options.for_profile.as_deref(),
            replies: Replies::parse(&options.collect_decisions)?,
        },
        (false, Some(path)) => Output::Export(path),
        (false, None) if options.preview => Output::Preview { json: options.json },
        _ => return Err("choose a decision template, preview or worklist".into()),
    };
    process(
        ui,
        from,
        options.decisions.as_deref(),
        options.sheet_sha256.as_deref(),
        options.include_access_loss,
        output,
    )
}

fn process(
    ui: &mut Terminal<'_>,
    from: &Path,
    response: Option<&Path>,
    expected: Option<&str>,
    mut include_access_loss: bool,
    output: Output<'_>,
) -> Result<()> {
    let bytes = read_artifact(from, "proposal audit", 64)?;
    let audit = portfolio::Portfolio::proposals(&bytes)?;
    let mut summary = Summary {
        audit_sha256: digest(&bytes),
        ..Summary::default()
    };
    let sheet = if let Some(path) = response {
        let (sheet, pin) = read_sheet(path, expected)?;
        summary.sheet_sha256 = pin;
        if sheet.audit_sha256() != summary.audit_sha256 {
            return Err(MISMATCH.into());
        }
        if matches!(output, Output::Guided)
            && sheet
                .items()
                .iter()
                .any(|i| i.decision == Decision::AcceptedAccessLoss)
        {
            if !ui.confirm(
                "Include separately reviewed application access loss?",
                false,
            )? {
                writeln!(ui.out, "Cancelled the whole selection. No worklist saved.")?;
                return Ok(());
            }
            include_access_loss = true;
        }
        Some(sheet)
    } else {
        None
    };
    let Checked {
        pending,
        scenarios,
        worklists,
    } = recheck(
        ui,
        &audit,
        sheet.as_ref(),
        include_access_loss,
        &mut summary,
    )?;
    let guided_path;
    let path = match output {
        Output::Sheet {
            path,
            profile,
            replies,
        } => {
            let mut sheet = DecisionSheet::pending(summary.audit_sha256, pending);
            if let Some(profile) = profile {
                sheet = sheet.into_profile(profile)?;
            }
            for (key, (file, pin)) in &replies.0 {
                let (response, _) = read_sheet(file, Some(pin))?;
                sheet.merge_profile(key, response)?;
            }
            editor::save_sheet(ui, path, &sheet)?;
            if replies.0.is_empty() {
                writeln!(
                    ui.out,
                    "{} pending proposals saved. Use `seatwise decide SHEET` to review a private copy.",
                    sheet.items().len()
                )?;
            } else {
                editor::counts(ui, &sheet)?;
                writeln!(
                    ui.out,
                    "Combined decisions saved. Preview with `review --decisions` before handoff. No changes authorized or applied."
                )?;
            }
            return Ok(());
        }
        Output::Preview { json } => {
            return portfolio::preview(ui, &scenarios, json, Some(&summary));
        }
        Output::Export(path) => path,
        Output::Guided => {
            portfolio::preview(ui, &scenarios, false, Some(&summary))?;
            if worklists.is_empty() {
                return Ok(());
            }
            guided_path = ui.prompt("New private worklist bundle (.json, Enter to cancel):")?;
            if guided_path.is_empty() {
                return Ok(());
            }
            let response = response.ok_or("missing decisions")?;
            if digest(&read_artifact(from, "proposal audit", 64)?) != summary.audit_sha256
                || digest(&read_artifact(response, "decision sheet", 64)?) != summary.sheet_sha256
            {
                return Err("audit or decisions changed during preview; start again".into());
            }
            let mut coverage = Coverage::default();
            for (key, entry) in &audit.reports {
                current_entry(ui, None, key, &serde_json::to_value(entry)?, &mut coverage)?;
            }
            Path::new(&guided_path)
        }
    };
    if worklists.is_empty() {
        return Err("no accepted proposals; no worklist saved".into());
    }
    export_json(path, &bundle(worklists, Disclosure::Proposals))?;
    if matches!(output, Output::Export(_)) {
        summary.display(ui)?;
    }
    writeln!(
        ui.out,
        "Manual worklist bundle saved. No changes authorized or applied."
    )?;
    Ok(())
}

#[derive(Default)]
struct Checked<'a> {
    pending: Vec<Item>,
    scenarios: BTreeMap<&'a str, portfolio::Scenario>,
    worklists: BTreeMap<&'a str, Value>,
}

fn recheck<'a>(
    ui: &mut Terminal<'_>,
    audit: &'a portfolio::Portfolio,
    sheet: Option<&DecisionSheet>,
    include_access_loss: bool,
    summary: &mut Summary,
) -> Result<Checked<'a>> {
    let mut coverage = Coverage::default();
    let mut checked = Checked::default();
    let mut index = 0;
    for (key, entry) in &audit.reports {
        let (profile, date, current) =
            current_entry(ui, None, key, &serde_json::to_value(entry)?, &mut coverage)?;
        let Current::Mapped(mut evaluation) = current else {
            return Err(
                "Figma uses separate approvals; audit only mapped profiles with --only".into(),
            );
        };
        if entry.notice_deadline != portfolio::notice_deadline(&profile, &entry.summary)? {
            return Err("renewal deadline does not match the proposal audit".into());
        }
        let mut selected = Vec::new();
        for proposal in evaluation.rows.iter().filter_map(Proposal::mapped) {
            let proposal = movement(key, proposal)?;
            if let Some(sheet) = sheet {
                let item = sheet
                    .items()
                    .get(index)
                    .filter(|i| i.proposal == proposal)
                    .ok_or(MISMATCH)?;
                match item.decision {
                    Decision::Pending => summary.pending += 1,
                    Decision::Declined => summary.declined += 1,
                    Decision::Accepted | Decision::AcceptedAccessLoss => {
                        summary.accepted += 1;
                        if summary.accepted > PORTFOLIO_LIMIT {
                            return Err("decision sheet exceeds the portfolio handoff limit".into());
                        }
                        selected.push(proposal.record);
                    }
                }
            } else {
                checked.pending.push(Item {
                    proposal,
                    decision: Decision::Pending,
                    reference: None,
                });
            }
            index += 1;
        }
        if sheet.is_none() {
            continue;
        }
        let projection = if selected.is_empty() {
            retain_proposals(&mut evaluation.rows, &[], 0)?;
            summarize(&profile, date, &evaluation)?
        } else {
            let (work, projection) = worklist(
                key,
                &profile,
                date,
                &mut evaluation,
                Selection {
                    records: &selected,
                    disclosure: Disclosure::Proposals,
                    include_access_loss,
                    middleware: false,
                },
            )?;
            checked.worklists.insert(key.as_str(), work);
            projection
        };
        checked.scenarios.insert(
            key.as_str(),
            portfolio::Scenario::new(projection, &evaluation.rows),
        );
    }
    audit.check_totals(index)?;
    if sheet.is_some_and(|sheet| sheet.items().len() != index) {
        return Err(MISMATCH.into());
    }
    if index == 0 {
        return Err("no proposals to review".into());
    }
    Ok(checked)
}

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>, by_profile: bool) -> Result<()> {
    let from =
        ui.prompt("Mapped proposal-only portfolio JSON from option 14 (Enter to cancel):")?;
    if from.is_empty() {
        return Ok(());
    }
    let mut replies = Replies::default();
    let mut profile = None;
    if by_profile {
        let choice = ui
            .prompt("Profile key for a pending sheet, * to combine responses (Enter to cancel):")?;
        if choice.is_empty() {
            return Ok(());
        }
        if choice == "*" {
            writeln!(
                ui.out,
                "Use each team's independently confirmed profile and digest. Omitted profiles stay pending."
            )?;
            loop {
                let key = ui.prompt("Responding profile key (Enter to finish):")?;
                if key.is_empty() {
                    break;
                }
                let path = ui.prompt("Returned decision sheet JSON (Enter to cancel):")?;
                if path.is_empty() {
                    return Ok(());
                }
                let pin = ui.prompt("Response SHA-256 (Enter to cancel):")?;
                if pin.is_empty() {
                    return Ok(());
                }
                replies.add(key, path.into(), pin)?;
            }
            if replies.0.is_empty() {
                return Ok(());
            }
        } else {
            profile = Some(choice);
        }
    } else {
        let response =
            ui.prompt("External decision sheet JSON (Enter to prepare a pending sheet):")?;
        if !response.is_empty() {
            return process(
                ui,
                Path::new(&from),
                Some(Path::new(&response)),
                None,
                false,
                Output::Guided,
            );
        }
    }
    let dest = ui.prompt("New private decision sheet (.json, Enter to cancel):")?;
    if !dest.is_empty() {
        process(
            ui,
            Path::new(&from),
            None,
            None,
            false,
            Output::Sheet {
                path: Path::new(&dest),
                profile: profile.as_deref(),
                replies,
            },
        )?;
    }
    Ok(())
}
