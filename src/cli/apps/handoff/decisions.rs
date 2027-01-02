//! Recheck every subscription, including those without accepted proposals.

mod editor;

pub(in crate::cli) use editor::{check_response, edit, guided_editor};

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    Coverage, Current, Disclosure, Handoff, PreviewOptions, Result, Selection, Terminal, bundle,
    current_entry, export_json, portfolio, snapshot, summarize, worklist,
};
use crate::apps::contracts::{Contract, PricingInputs};
use crate::apps::evidence::retain_proposals;
use crate::apps::portfolio::{
    Bindings, ContractComparison, InvoiceMix, PORTFOLIO_LIMIT, Proposal, QuantityMember,
    decisions::{Decision, DecisionSheet, Item, Movement},
    pricing::Offer,
};
use crate::cli::managed::{hex_digest, read_artifact};

const MISMATCH: &str =
    "decision sheet mismatch; preserve the original audit and every proposal in order";

#[derive(Default, Serialize)]
pub(in crate::cli::apps) struct Held {
    pub subscriptions: usize,
    pub proposals: usize,
}

#[derive(Default, Serialize)]
pub(in crate::cli::apps) struct Summary {
    audit_sha256: String,
    sheet_sha256: String,
    #[serde(flatten)]
    pub counts: ReviewCounts,
}

#[derive(Default, Serialize)]
pub(in crate::cli::apps) struct ReviewCounts {
    pub accepted: usize,
    pub declined: usize,
    pub pending: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figma_held: Option<Held>,
}

impl Summary {
    fn display_held(&self, ui: &mut Terminal<'_>) -> Result<()> {
        if let Some(held) = &self.counts.figma_held {
            writeln!(
                ui.out,
                "Figma held unchanged | subscriptions: {} | proposals outside this sheet: {}. Use separate Figma approvals.",
                held.subscriptions, held.proposals
            )?;
        }
        Ok(())
    }

    pub(in crate::cli::apps) fn display(&self, ui: &mut Terminal<'_>) -> Result<()> {
        if !self.sheet_sha256.is_empty() {
            writeln!(ui.out, "Decision sheet SHA-256: {}", self.sheet_sha256)?;
        }
        writeln!(
            ui.out,
            "External decisions: {} accepted | {} declined | {} pending. Not proof of approval.",
            self.counts.accepted, self.counts.declined, self.counts.pending
        )?;
        self.display_held(ui)
    }
}

fn digest(bytes: &[u8]) -> String {
    hex_digest(Sha256::digest(bytes))
}

fn read_sheet(path: &Path, expected: Option<&str>) -> Result<(DecisionSheet, String)> {
    let bytes = read_artifact(path, "decision sheet", 64)?;
    match expected {
        Some(pin) => Ok((
            DecisionSheet::parse_pinned(&bytes, pin)?,
            pin.to_ascii_lowercase(),
        )),
        None => Ok((DecisionSheet::parse(&bytes)?, digest(&bytes))),
    }
}

pub(super) fn pinned_review(
    from: &Path,
    response: &Path,
    pin: &str,
) -> Result<(portfolio::Portfolio, DecisionSheet)> {
    let (sheet, _) = read_sheet(response, Some(pin))?;
    let bytes = read_artifact(from, "proposal audit", 64)?;
    if sheet.audit_sha256() != digest(&bytes) {
        return Err(MISMATCH.into());
    }
    Ok((portfolio::Portfolio::proposals(&bytes)?, sheet))
}

#[derive(Clone, Copy)]
pub(super) enum Capture<'a> {
    Standard,
    Directory(crate::apps::verification::snapshot::DirectoryMode),
    Submission(&'a crate::apps::middleware::Route),
}

enum Mode<'a> {
    Review {
        quantities: &'a [(String, String)],
    },
    Pricing {
        settings: &'a Bindings,
        offer: &'a mut Offer,
    },
    Snapshot {
        middleware: bool,
        capture: Capture<'a>,
    },
    Request {
        records: &'a [u8],
    },
}

pub(in crate::cli::apps) fn compare_offer(
    ui: &mut Terminal<'_>,
    settings: &Bindings,
    mut offer: Offer,
    files: &super::super::invoices::OfferDecisions,
    guided: bool,
) -> Result<Option<ContractComparison>> {
    let (Some(from), Some(response), Some(pin)) =
        (&files.from, &files.decisions, &files.sheet_sha256)
    else {
        return Err("supply --from, --decisions and --sheet-sha256 together".into());
    };
    let (audit, sheet) = pinned_review(from, response, pin)?;
    if !audit.reports.keys().eq(settings.keys()) {
        return Err(
            "compare reviewed offers with a proposal audit of the entire current workspace".into(),
        );
    }
    if audit.has_figma() != files.hold_figma {
        return Err("use --hold-figma exactly when the proposal audit includes Figma".into());
    }
    let mut include_access_loss = files.include_access_loss;
    if !include_access_loss && sheet.counts().accepted_access_loss != 0 {
        if !guided {
            return Err(
                "application access loss requires --include-access-loss for separate review".into(),
            );
        }
        if !ui.confirm("Model separately reviewed application access loss?", false)? {
            return Ok(None);
        }
        include_access_loss = true;
    }
    let checked = recheck(
        ui,
        &audit,
        Some(&sheet),
        include_access_loss,
        &mut ReviewCounts::default(),
        Mode::Pricing {
            settings,
            offer: &mut offer,
        },
    )?;
    let summaries: Vec<_> = checked.scenarios.into_values().map(|s| s.summary).collect();
    Ok(Some(
        offer
            .reviewed(&sheet, pin, files.hold_figma)
            .finish(&summaries)?,
    ))
}

pub(super) fn capture_worklist(
    ui: &mut Terminal<'_>,
    audit: &portfolio::Portfolio,
    sheet: &DecisionSheet,
    include_access_loss: bool,
    saved: &Value,
    capture: Capture<'_>,
) -> Result<BTreeMap<String, snapshot::Entry>> {
    let middleware = saved["kind"] == crate::apps::middleware::REVIEW;
    let mut summary = Summary::default();
    let checked = recheck(
        ui,
        audit,
        Some(sheet),
        include_access_loss,
        &mut summary.counts,
        Mode::Snapshot {
            middleware,
            capture,
        },
    )?;
    if middleware {
        if checked.worklists.len() != 1 || checked.worklists.values().next() != Some(saved) {
            return Err(
                "middleware request must match all accepted decisions for one profile".into(),
            );
        }
    } else if checked.worklists.is_empty()
        || bundle(checked.worklists, Disclosure::Proposals) != *saved
    {
        return Err("bundle does not match the accepted decisions; repeat the review".into());
    }
    if matches!(capture, Capture::Submission(_)) {
        portfolio::preview(
            ui,
            &checked.scenarios,
            &PreviewOptions::default(),
            Some(&summary),
        )?;
    }
    Ok(checked.profiles)
}

fn export_request(
    ui: &mut Terminal<'_>,
    audit: &portfolio::Portfolio,
    sheet: &DecisionSheet,
    pin: &str,
    records: &Path,
    dest: &Path,
) -> Result<()> {
    let mut summary = Summary {
        audit_sha256: sheet.audit_sha256().into(),
        sheet_sha256: pin.to_ascii_lowercase(),
        ..Summary::default()
    };
    let bytes = read_artifact(records, "private records audit", 64)?;
    let checked = recheck(
        ui,
        audit,
        Some(sheet),
        false,
        &mut summary.counts,
        Mode::Request { records: &bytes },
    )?;
    let mut requests = checked.worklists.into_values();
    let request = requests
        .next()
        .ok_or("no accepted proposals; no request saved")?;
    export_json(dest, &request)?;
    summary.display(ui)?;
    writeln!(
        ui.out,
        "Private middleware request saved. No changes sent, authorized or applied."
    )?;
    Ok(())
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
    Preview(PreviewOptions),
    Outlook {
        json: bool,
        within: u16,
    },
    Quantities {
        json: bool,
        feasible: bool,
        groups: Vec<(String, String)>,
    },
    Export(&'a Path),
    Guided,
}

fn quantities<'a>(
    values: impl Iterator<Item = &'a str>,
    json: bool,
    feasible: bool,
) -> Result<Output<'static>> {
    let mut groups = Vec::new();
    for value in values {
        let (profile, licenses) = value
            .split_once(':')
            .filter(|(key, tiers)| {
                crate::apps::valid_key(key) && tiers.split(',').all(crate::apps::valid_key)
            })
            .ok_or("expected profile:license or profile:license,license for mapped source tiers")?;
        groups.push((profile.into(), licenses.into()));
    }
    Ok(Output::Quantities {
        json,
        feasible,
        groups,
    })
}

enum FigmaScope {
    MappedOnly,
    Hold,
    Prompt,
}

pub(super) fn run(ui: &mut Terminal<'_>, from: &Path, options: &Handoff) -> Result<()> {
    if let Some(records) = &options.middleware_records {
        let (Some(reply), Some(pin), Some(dest)) =
            (&options.decisions, &options.sheet_sha256, &options.export)
        else {
            return Err("middleware export requires pinned decisions and a destination".into());
        };
        let (audit, sheet) = pinned_review(from, reply, pin)?;
        if audit.has_figma() != options.hold_figma {
            return Err("use --hold-figma exactly when the proposal audit includes Figma".into());
        }
        return export_request(ui, &audit, &sheet, pin, records, dest);
    }
    let sheet = options.decision_template || !options.collect_decisions.is_empty();
    let output = match (sheet, options.export.as_deref()) {
        (true, Some(path)) => Output::Sheet {
            path,
            profile: options.for_profile.as_deref(),
            replies: Replies::parse(&options.collect_decisions)?,
        },
        (false, Some(path)) => Output::Export(path),
        (false, None) if options.preview && !options.quantities.is_empty() => quantities(
            options.quantities.iter().map(String::as_str),
            options.view.json,
            options.feasible,
        )?,
        (false, None) if options.preview => match options.notice_within {
            Some(within) => Output::Outlook {
                json: options.view.json,
                within,
            },
            None => Output::Preview(options.view.clone()),
        },
        _ => return Err("choose a decision template, preview or worklist".into()),
    };
    process(
        ui,
        from,
        options.decisions.as_deref(),
        options.sheet_sha256.as_deref(),
        options.include_access_loss,
        if options.hold_figma {
            FigmaScope::Hold
        } else {
            FigmaScope::MappedOnly
        },
        output,
    )
}

fn process(
    ui: &mut Terminal<'_>,
    from: &Path,
    response: Option<&Path>,
    expected: Option<&str>,
    mut include_access_loss: bool,
    figma: FigmaScope,
    output: Output<'_>,
) -> Result<()> {
    let review_day = super::today();
    let bytes = read_artifact(from, "proposal audit", 64)?;
    let audit = portfolio::Portfolio::proposals(&bytes)?;
    match (audit.has_figma(), &figma) {
        (true, FigmaScope::MappedOnly) => {
            return Err("Figma uses separate approvals; use --hold-figma to include its costs unchanged or audit only mapped profiles with --only".into());
        }
        (false, FigmaScope::Hold) => {
            return Err("--hold-figma requires a Figma profile in the proposal audit".into());
        }
        (true, FigmaScope::Prompt)
            if !ui.confirm(
                "Hold all Figma seats unchanged and review only mapped proposals? Figma costs still count.",
                false,
            )? =>
        {
            writeln!(ui.out, "Cancelled. No decision sheet or worklist saved.")?;
            return Ok(());
        }
        _ => {}
    }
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
        if matches!(output, Output::Quantities { .. }) && sheet.counts().accepted_access_loss > 0 {
            return Err("quantity comparisons exclude sheets with accepted access loss".into());
        }
        if matches!(figma, FigmaScope::Prompt)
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
        quantity_inputs,
        ..
    } = recheck(
        ui,
        &audit,
        sheet.as_ref(),
        include_access_loss,
        &mut summary.counts,
        Mode::Review {
            quantities: match &output {
                Output::Quantities { groups, .. } => groups,
                _ => &[],
            },
        },
    )?;
    let guided_path;
    let path = match output {
        Output::Sheet {
            path,
            profile,
            replies,
        } => {
            let mut sheet = DecisionSheet::pending(summary.audit_sha256.clone(), pending);
            if let Some(profile) = profile {
                sheet = sheet.into_profile(profile)?;
            }
            for (key, (file, pin)) in &replies.0 {
                let (response, _) = read_sheet(file, Some(pin))?;
                sheet.merge_profile(key, response)?;
            }
            editor::save_sheet(ui, path, &sheet)?;
            summary.display_held(ui)?;
            if replies.0.is_empty() {
                writeln!(
                    ui.out,
                    "{} pending proposal{} saved. Use `seatwise decide SHEET` to review a private copy.",
                    sheet.items().len(),
                    if sheet.items().len() == 1 { "" } else { "s" }
                )?;
            } else {
                editor::display_counts(ui, &sheet.counts())?;
                writeln!(
                    ui.out,
                    "Combined decisions saved. Preview with `review --decisions` before handoff. No changes authorized or applied."
                )?;
            }
            return Ok(());
        }
        Output::Preview(view) => {
            return portfolio::preview(ui, &scenarios, &view, Some(&summary));
        }
        Output::Quantities {
            json,
            feasible,
            groups,
        } => {
            let mut members = Vec::new();
            for (key, licenses) in &groups {
                let selected = scenarios
                    .get(key.as_str())
                    .ok_or("profile not in this audit")?;
                let (contract, accepted) = quantity_inputs
                    .get(key.as_str())
                    .ok_or("expected a mapped profile with a contract")?;
                members.push(QuantityMember {
                    key,
                    licenses: licenses.split(',').collect(),
                    contract,
                    accepted,
                    summary: &selected.summary,
                });
            }
            let invoice = InvoiceMix::checked(
                &members,
                sheet.as_ref().ok_or(MISMATCH)?,
                scenarios.values().map(|s| &s.summary),
            )?;
            if super::today() != review_day {
                return Err(
                    "UTC day changed during review; recheck the audit and inventories".into(),
                );
            }
            if !feasible {
                invoice.comparison.require_all()?;
            }
            if invoice.comparison.sources.len() > 1 {
                return portfolio::display_quantity_mix(ui, &summary, &invoice, json);
            }
            let report = invoice.comparison.single()?;
            return portfolio::display_quantities(
                ui,
                &summary,
                &report.comparison,
                feasible.then_some(&report.above_cap),
                json,
            );
        }
        Output::Outlook { json, within } => {
            if super::today() != review_day {
                return Err(
                    "UTC day changed during review; recheck the audit and inventories".into(),
                );
            }
            let access_loss = sheet
                .as_ref()
                .ok_or(MISMATCH)?
                .counts()
                .accepted_access_loss;
            return portfolio::decision_outlook(
                ui,
                (&audit, review_day),
                &scenarios,
                &summary,
                access_loss,
                within,
                json,
            );
        }
        Output::Export(path) => path,
        Output::Guided => {
            portfolio::preview(ui, &scenarios, &PreviewOptions::default(), Some(&summary))?;
            if worklists.is_empty() {
                return Ok(());
            }
            let can_request = worklists.len() == 1
                && !include_access_loss
                && sheet.as_ref().is_some_and(|s| {
                    s.items()
                        .iter()
                        .filter(|i| i.decision == Decision::Accepted)
                        .all(|i| i.proposal.owner == super::Owner::Middleware)
                });
            guided_path = ui.prompt(if can_request {
                "New private worklist bundle (.json), :middleware for a workflow request, or Enter to cancel:"
            } else {
                "New private worklist bundle (.json, Enter to cancel):"
            })?;
            if guided_path.is_empty() {
                return Ok(());
            }
            let response = response.ok_or("missing decisions")?;
            if guided_path == ":middleware" {
                if !can_request {
                    return Err(
                        "accept only access-preserving changes for one middleware profile".into(),
                    );
                }
                let pin =
                    ui.prompt("Independently confirmed response SHA-256 (Enter to cancel):")?;
                if pin.is_empty() {
                    return Ok(());
                }
                if !summary.sheet_sha256.eq_ignore_ascii_case(&pin) {
                    return Err("response SHA-256 differs from the preview".into());
                }
                let records = ui.prompt("Single-profile records audit JSON (Enter to cancel):")?;
                if records.is_empty() {
                    return Ok(());
                }
                let path = ui.prompt("New private middleware request (.json, Enter to cancel):")?;
                if path.is_empty()
                    || !ui.confirm(
                        "Save application user and grant IDs for the workflow owner?",
                        false,
                    )?
                {
                    return Ok(());
                }
                let (audit, sheet) = pinned_review(from, response, &pin)?;
                return export_request(
                    ui,
                    &audit,
                    &sheet,
                    &pin,
                    Path::new(&records),
                    Path::new(&path),
                );
            }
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
    profiles: BTreeMap<String, snapshot::Entry>,
    quantity_inputs: BTreeMap<&'a str, (Contract, PricingInputs)>,
}

fn recheck<'a>(
    ui: &mut Terminal<'_>,
    audit: &'a portfolio::Portfolio,
    sheet: Option<&DecisionSheet>,
    include_access_loss: bool,
    counts: &mut ReviewCounts,
    mut mode: Mode<'_>,
) -> Result<Checked<'a>> {
    let mut coverage = Coverage::default();
    if let Mode::Pricing { settings, .. } = &mode {
        coverage.check_dependencies = true;
        for (profile, _) in settings.values() {
            coverage.checks.track_roster(profile, false);
        }
    }
    let mut checked = Checked::default();
    let mut index = 0;
    for (key, entry) in &audit.reports {
        let previous = serde_json::to_value(entry)?;
        let (profile, date, current) =
            if matches!(mode, Mode::Snapshot { .. } | Mode::Request { .. })
                && entry.summary.application != "figma"
            {
                let profile = super::load(key)?;
                let date = super::parse_date(&entry.summary.as_of)?;
                let bytes = snapshot::current_roster(&profile, date, super::today())?;
                let evaluated =
                    super::reviewed_bytes(key, &profile, &bytes, date, &previous, &mut coverage)?;
                (profile, date, Current::Mapped(Box::new(evaluated)))
            } else {
                current_entry(ui, None, key, &previous, &mut coverage)?
            };
        if let Mode::Pricing { settings, .. } = &mode {
            super::super::check_collection_profile(Some(&settings[key].0), &profile)?;
        }
        if entry.notice_deadline != portfolio::notice_deadline(&profile, &entry.summary)? {
            return Err("renewal deadline does not match the proposal audit".into());
        }
        let mut evaluation = match current {
            Current::Mapped(evaluation) => evaluation,
            Current::Figma(native) => {
                let held = counts.figma_held.get_or_insert_default();
                held.subscriptions += 1;
                held.proposals += native.report.summary.changes;
                if sheet.is_some() {
                    let offer = match &mut mode {
                        Mode::Pricing { offer, .. } => Some(&mut **offer),
                        _ => None,
                    };
                    checked.scenarios.insert(
                        key.as_str(),
                        native.scenario(&profile.workspace, &[], offer)?,
                    );
                }
                continue;
            }
        };
        let mut selected = Vec::new();
        for proposal in evaluation.rows.iter().filter_map(Proposal::mapped) {
            let proposal = Movement::from_proposal(key, proposal)?;
            if let Some(sheet) = sheet {
                let item = sheet
                    .items()
                    .get(index)
                    .filter(|i| i.proposal == proposal)
                    .ok_or(MISMATCH)?;
                match item.decision {
                    Decision::Pending => counts.pending += 1,
                    Decision::Declined => counts.declined += 1,
                    Decision::Accepted | Decision::AcceptedAccessLoss => {
                        counts.accepted += 1;
                        if counts.accepted > PORTFOLIO_LIMIT {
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
        let projection = if let Mode::Pricing { settings, offer } = &mut mode {
            if evaluation.agreement != settings[key].1 {
                return Err("agreement changed during comparison; recheck the offer".into());
            }
            let policy = profile.policy.as_ref().ok_or("expected a mapped policy")?;
            coverage.checks.observe(
                profile.scope(),
                &policy.plan,
                &evaluation.rows,
                evaluation.grants.as_ref(),
            );
            retain_proposals(&mut evaluation.rows, &selected, policy.max_changes)?;
            offer.reprice(
                profile.scope(),
                profile.contract.as_ref(),
                evaluation.agreement.as_ref(),
                |rates, terms| {
                    crate::apps::portfolio::summarize(
                        profile.scope(),
                        date,
                        policy,
                        &evaluation.rows,
                        rates,
                        evaluation.usage.as_deref(),
                        terms,
                    )
                },
            );
            summarize(&profile, date, &evaluation)?
        } else if selected.is_empty() {
            retain_proposals(&mut evaluation.rows, &[], 0)?;
            summarize(&profile, date, &evaluation)?
        } else {
            if let Mode::Snapshot {
                capture: Capture::Submission(route),
                ..
            } = mode
            {
                route.check_grants(evaluation.grants.as_ref(), &evaluation.rows)?;
            }
            if let Mode::Request { records } = mode {
                if !checked.worklists.is_empty() {
                    return Err(
                        "all accepted proposals must belong to a single workflow profile".into(),
                    );
                }
                // Compare the complete private audit before holding unselected proposals.
                let report = super::super::mapped_report(
                    &entry.summary,
                    &evaluation.id,
                    &evaluation.rows,
                    super::ReportDetails::Records,
                );
                if serde_json::to_vec_pretty(&report)? != records {
                    return Err("supply the original audit --app --report-details records for the single accepted profile".into());
                }
            }
            let (work, projection) = worklist(
                key,
                &profile,
                date,
                &mut evaluation,
                Selection {
                    records: &selected,
                    disclosure: Disclosure::Proposals,
                    include_access_loss,
                    middleware: matches!(
                        mode,
                        Mode::Request { .. }
                            | Mode::Snapshot {
                                middleware: true,
                                ..
                            }
                    ),
                },
            )?;
            if let Mode::Snapshot { capture, .. } = mode {
                let mut baseline = snapshot::Entry::capture(&profile, &evaluation, date)
                    .map_err(|e| format!("profile {key}: {e}"))?;
                if let Capture::Directory(kind) = capture {
                    baseline.bind_directory(
                        kind,
                        profile.policy.as_ref().ok_or("expected a mapped profile")?,
                        evaluation.grants.as_ref(),
                        &evaluation.rows,
                    )?;
                }
                checked.profiles.insert(key.clone(), baseline);
            }
            checked.worklists.insert(key.as_str(), work);
            projection
        };
        if matches!(mode, Mode::Review { quantities } if quantities.iter().any(|(target, _)| target == key))
        {
            let contract = profile
                .contract
                .ok_or("expected a mapped profile with a contract")?;
            let inputs = projection.quantity_inputs(
                &contract,
                &evaluation.rows,
                date,
                evaluation.usage.as_deref(),
            )?;
            checked.quantity_inputs.insert(key, (contract, inputs));
        }
        checked.scenarios.insert(
            key.as_str(),
            portfolio::Scenario::new(projection, &evaluation.rows),
        );
    }
    if matches!(mode, Mode::Pricing { .. }) {
        coverage.checks.validate().map_err(|(_, message)| message)?;
    }
    audit.check_totals(index + counts.figma_held.as_ref().map_or(0, |h| h.proposals))?;
    if sheet.is_some_and(|sheet| sheet.items().len() != index) {
        return Err(MISMATCH.into());
    }
    if index == 0 {
        return Err("no proposals to review from mapped applications".into());
    }
    Ok(checked)
}

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>, by_profile: bool) -> Result<()> {
    let from = ui.prompt("Proposal-only portfolio JSON from option 14 (Enter to cancel):")?;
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
        let response = ui.prompt(
            "External decision sheet JSON, :apps by application, :html for a private forecast, :outlook by notice deadline, :quantities by tier, :feasible within caps, or Enter for a pending sheet:",
        )?;
        let (response, output) = if matches!(
            response.as_str(),
            ":apps" | ":html" | ":outlook" | ":quantities" | ":feasible"
        ) {
            let path = ui.prompt("Complete returned decision sheet JSON (Enter to cancel):")?;
            if path.is_empty() {
                return Ok(());
            }
            let output = if matches!(response.as_str(), ":quantities" | ":feasible") {
                let tier = ui.prompt(
                    "Source tiers on one invoice (desk:pro,plus or east:pro west:pro, Enter to cancel):",
                )?;
                if tier.is_empty() {
                    return Ok(());
                }
                quantities(
                    tier.split_ascii_whitespace(),
                    false,
                    response == ":feasible",
                )?
            } else if response == ":outlook" {
                Output::Outlook {
                    json: false,
                    within: portfolio::notice_window(ui, "today UTC")?,
                }
            } else if response == ":html" {
                let Some(view) = PreviewOptions::guided_dashboard(ui)? else {
                    return Ok(());
                };
                Output::Preview(view)
            } else {
                Output::Preview(PreviewOptions {
                    by_application: true,
                    ..PreviewOptions::default()
                })
            };
            (path, output)
        } else {
            (response, Output::Guided)
        };
        if !response.is_empty() {
            return process(
                ui,
                Path::new(&from),
                Some(Path::new(&response)),
                None,
                false,
                FigmaScope::Prompt,
                output,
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
            FigmaScope::Prompt,
            Output::Sheet {
                path: Path::new(&dest),
                profile: profile.as_deref(),
                replies,
            },
        )?;
    }
    Ok(())
}
