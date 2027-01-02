//! Shared review and approval for live changes. Provider-specific identity
//! evidence stays attached to each candidate through review and execution.

pub(super) mod monthly;
mod plan;
pub(super) mod receipt;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use dialoguer::{MultiSelect, console::Term};
use jiff::civil::Date;
use serde_json::Value;

use super::{AnsiColor, Result, Terminal, review::Review, write_private_file};
use crate::figma::{Candidate, Outcome, Preview};
pub(super) use crate::hex_digest;
use crate::snapshot::Verification;
use crate::{Config, People};
use receipt::Receipt;
pub(super) use receipt::Status;
#[cfg(test)]
pub(super) use receipt::take_receipt;

pub(super) trait Provider {
    type Assignment;
    type ApplyError: std::fmt::Display;
    const NAME: &'static str;
    const CONFIRM: &'static str;

    fn context(&self) -> String;
    fn limit(&self) -> usize;
    fn check_apply(&self, as_of: Date) -> std::result::Result<(), &'static str>;
    fn reconcile(&self, people: &People, as_of: Date)
    -> Result<(Preview<Self::Assignment>, usize)>;
    fn describe(&self, _assignment: &Self::Assignment) -> Option<String> {
        None
    }
    fn snapshot(&self, batch: &[&Candidate<Self::Assignment>]) -> Value;
    fn submit(
        &self,
        candidate: &Candidate<Self::Assignment>,
        as_of: Date,
    ) -> std::result::Result<Outcome, Self::ApplyError>;
    fn failure(error: &Self::ApplyError) -> Status;
}

#[derive(Clone, Copy)]
pub(super) enum Action<'a> {
    Preview {
        show_changes: bool,
        save_plan: Option<&'a Path>,
    },
    Apply {
        snapshot: &'a Path,
        plan: Option<&'a Path>,
    },
}

pub(super) fn run<P: Provider>(
    ui: &mut Terminal<'_>,
    config: &Config,
    csv: &Path,
    as_of: Date,
    action: Action<'_>,
    connect: impl FnOnce() -> Result<P>,
) -> Result<()> {
    if let Action::Apply { snapshot, .. } = action {
        if ui.input.is_none() {
            return Err("applying changes requires an interactive terminal".into());
        }
        check_snapshot(snapshot)?;
    }
    super::activity::check_date(config, as_of)?;
    let (people, plan) = plan::prepare(action, config, csv, as_of)?;
    let client = connect()?;
    ui.step(&format!(
        "{} / Read live assignments and reconcile the People export",
        P::NAME
    ))?;
    let (preview, live) = client.reconcile(&people, as_of)?;
    let matched = match plan {
        Some(plan) => plan.check_or_save(&client, &preview)?,
        None => None,
    };
    summary(ui, P::NAME, &people, &preview, live)?;
    let review = Review {
        people: &people,
        config,
        date: as_of,
    };
    if config.billing().is_some() {
        review.scenario(
            ui,
            "Passing provider checks, before the batch limit",
            &preview.eligible.iter().map(|c| c.record).collect(),
        )?;
    }
    match action {
        Action::Preview {
            show_changes,
            save_plan,
        } => {
            if save_plan.is_some() {
                writeln!(ui.out, "Review plan saved. This is not approval.")?;
            }
            if let Err(reason) = client.check_apply(as_of) {
                writeln!(ui.out, "Apply disabled: {reason}.")?;
            }
            if show_changes {
                show_proposals(ui, &client, &preview)?;
            }
            writeln!(ui.out, "Preview only. No seats changed.")?;
            Ok(())
        }
        Action::Apply { snapshot, .. } => {
            if matched.is_some() {
                writeln!(
                    ui.out,
                    "Review plan matches the current inputs and live proposals."
                )?;
            }
            approve(ui, &review, &client, &preview, snapshot, matched.as_ref())
        }
    }
}

fn check_snapshot(snapshot: &Path) -> Result<()> {
    check_new_json(snapshot, "snapshot")?;
    if receipt::path(snapshot).try_exists()? {
        return Err("receipt already exists. Choose a new snapshot path.".into());
    }
    Ok(())
}

pub(super) fn check_new_json(path: &Path, flag: &str) -> Result<()> {
    if path
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
    {
        return Err(format!("choose a new .json file for --{flag}").into());
    }
    if path.try_exists()? {
        return Err(format!("file already exists. Choose a new --{flag} path.").into());
    }
    Ok(())
}

struct BoundedFile {
    file: std::io::Take<File>,
    max_mib: u64,
}

impl Read for BoundedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.file.read(buf)?;
        // A file can grow after the metadata check. Never return EOF at a
        // valid CSV boundary when the file actually contains more records.
        if self.file.limit() == 0 {
            return Err(std::io::Error::other(format!(
                "file exceeds {} MiB",
                self.max_mib
            )));
        }
        Ok(count)
    }
}

pub(super) fn open_artifact(path: &Path, kind: &str, max_mib: u64) -> Result<impl Read> {
    let limit = max_mib * 1024 * 1024;
    let info = fs::metadata(path).map_err(|_| format!("cannot open {kind}"))?;
    if !info.is_file() || info.len() > limit {
        return Err(format!("{kind} must be a regular file of at most {max_mib} MiB").into());
    }
    let file = File::open(path).map_err(|_| format!("cannot open {kind}"))?;
    Ok(BoundedFile {
        file: file.take(limit + 1),
        max_mib,
    })
}

pub(super) fn read_artifact(path: &Path, kind: &str, max_mib: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    open_artifact(path, kind, max_mib)?.read_to_end(&mut data)?;
    Ok(data)
}

pub(super) fn read_evidence(path: &Path, kind: &str) -> Result<Vec<u8>> {
    read_artifact(path, kind, crate::apps::EVIDENCE_MIB)
}

pub(super) fn read_snapshot(path: &Path) -> Result<Vec<u8>> {
    read_artifact(path, "snapshot", 1)
}

pub(super) fn show_verification(
    ui: &mut Terminal<'_>,
    idp: Option<&str>,
    results: &[(usize, Verification)],
    show_records: bool,
) -> Result<()> {
    match idp {
        Some(name) => write!(ui.out, "{name} and Figma")?,
        None => write!(ui.out, "Figma Direct")?,
    }
    writeln!(ui.out, "  |  Current status, read-only")?;
    for (status, label) in [
        (Verification::Verified, "Verified at target"),
        (Verification::Pending, "Synchronization pending"),
        (
            Verification::AtSource,
            "Still at source (possibly not attempted)",
        ),
        (
            Verification::Overlap,
            "Both memberships present; check both groups",
        ),
        (Verification::Review, "Needs manual review"),
    ] {
        if idp.is_none() && matches!(status, Verification::Pending | Verification::Overlap) {
            continue;
        }
        let count = results.iter().filter(|&&(_, v)| v == status).count();
        writeln!(ui.out, "{count:>5}  {label}")?;
        if show_records {
            for &(record, outcome) in results {
                if outcome == status {
                    writeln!(ui.out, "         Record {record}")?;
                }
            }
        }
    }
    if results.is_empty()
        || results
            .iter()
            .any(|&(_, outcome)| outcome != Verification::Verified)
    {
        return Err(
            "not all targets verified. Review current assignments; no changes sent.".into(),
        );
    }
    Ok(())
}

fn roster<T>(
    ui: &mut Terminal<'_>,
    name: &str,
    people: &People,
    plan: &Preview<T>,
    live: usize,
) -> Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    writeln!(
        ui.out,
        "{accent}{name}{accent:#}  |  {} UTC  |  {live} SCIM users",
        plan.as_of
    )?;
    writeln!(
        ui.out,
        "Figma roster: {} matched, {} require review (all imported rows)",
        people.rows().len() - plan.unmatched.len(),
        plan.unmatched.len()
    )?;
    Ok(())
}

pub(super) fn summary<T>(
    ui: &mut Terminal<'_>,
    name: &str,
    people: &People,
    plan: &Preview<T>,
    live: usize,
) -> Result<()> {
    roster(ui, name, people, plan, live)?;
    let audited = plan.kept + plan.reviews + plan.eligible.len() + plan.blocked.len();
    writeln!(
        ui.out,
        "{audited} audited, {} excluded, {} quarantined, {} manual reviews, {} keeps",
        people.rows().len() - audited,
        people.quarantined().len(),
        plan.reviews,
        plan.kept
    )?;
    writeln!(
        ui.out,
        "\n{:>5}  Proposed changes",
        plan.eligible.len() + plan.blocked.len()
    )?;
    let mut moves = BTreeMap::new();
    let eligible = plan.eligible.iter().map(|c| &c.change);
    for change in eligible.chain(plan.blocked.iter().map(|(_, change, _)| change)) {
        *moves
            .entry((change.current().as_str(), change.target().as_str()))
            .or_insert(0) += 1;
    }
    for ((from, to), count) in moves {
        writeln!(ui.out, "       {count:>5}  {from} -> {to}")?;
    }
    writeln!(ui.out, "{:>5}  Pass individual checks", plan.eligible.len())?;
    skipped(ui, plan)
}

fn skipped<T>(ui: &mut Terminal<'_>, plan: &Preview<T>) -> Result<()> {
    writeln!(ui.out, "{:>5}  Skipped proposals", plan.blocked.len())?;
    let mut blocked = BTreeMap::new();
    for (_, _, reason) in &plan.blocked {
        *blocked.entry(reason).or_insert(0) += 1;
    }
    for (reason, count) in blocked {
        writeln!(ui.out, "       {count:>5}  {reason}")?;
    }
    Ok(())
}

pub(super) fn show_proposals<P: Provider>(
    ui: &mut Terminal<'_>,
    client: &P,
    preview: &Preview<P::Assignment>,
) -> Result<()> {
    for (record, reason) in &preview.unmatched {
        writeln!(ui.out, "  Record {record}  |  Figma roster: {reason}")?;
    }
    for candidate in &preview.eligible {
        explain(ui, client, candidate)?;
    }
    for (record, change, reason) in &preview.blocked {
        writeln!(
            ui.out,
            "  Record {record}  {}  |  Skipped: {reason}",
            change.to_string().escape_debug()
        )?;
    }
    Ok(())
}

fn select<T>(eligible: &[Candidate<T>], limit: usize) -> Result<Vec<usize>> {
    let selected = MultiSelect::new()
        .with_prompt(format!(
            "Select up to {limit}: arrows move, Space toggles, Enter reviews, q cancels"
        ))
        .items(
            eligible
                .iter()
                .map(|c| format!("#{}  {}", c.record, c.change.to_string().escape_debug())),
        )
        .max_length(10)
        .report(false)
        .interact_on_opt(&Term::stdout())?;
    Ok(selected.unwrap_or_default())
}

fn approve<P: Provider>(
    ui: &mut Terminal<'_>,
    review: &Review<'_>,
    client: &P,
    preview: &Preview<P::Assignment>,
    snapshot: &Path,
    matched: Option<&plan::Matched>,
) -> Result<()> {
    if preview.eligible.is_empty() {
        writeln!(ui.out, "No eligible changes. No seats changed.")?;
        return Ok(());
    }
    client.check_apply(preview.as_of)?;
    let selected = select(&preview.eligible, client.limit())?;
    if !selected.is_empty() && selected.len() <= client.limit() && review.config.billing().is_some()
    {
        let records = selected
            .iter()
            .map(|&i| preview.eligible[i].record)
            .collect();
        review.scenario(ui, "Selected for review", &records)?;
    }
    confirm_and_apply(ui, client, preview, &selected, snapshot, matched)
}

fn explain<P: Provider>(
    ui: &mut Terminal<'_>,
    client: &P,
    candidate: &Candidate<P::Assignment>,
) -> Result<()> {
    writeln!(
        ui.out,
        "  Record {}  {}  |  Figma ID {}",
        candidate.record,
        candidate.change.to_string().escape_debug(),
        candidate.user_id()
    )?;
    if let Some(detail) = client.describe(&candidate.assignment) {
        writeln!(ui.out, "    {detail}")?;
    }
    writeln!(
        ui.out,
        "    {:?} confidence: {}",
        candidate.confidence, candidate.reason
    )?;
    Ok(())
}

pub(super) fn confirm_and_apply<P: Provider>(
    ui: &mut Terminal<'_>,
    client: &P,
    preview: &Preview<P::Assignment>,
    selected: &[usize],
    snapshot: &Path,
    matched: Option<&plan::Matched>,
) -> Result<()> {
    let count = selected.len();
    if count == 0 {
        writeln!(ui.out, "Cancelled. No seats changed.")?;
        return Ok(());
    }
    if count > client.limit() {
        return Err(format!(
            "{count} selected exceeds max_changes_per_run ({}). No seats changed.",
            client.limit()
        )
        .into());
    }
    let as_of = preview.as_of;
    ui.step(&format!(
        "\nReview {count} changes  |  {}  |  export {as_of} UTC",
        client.context()
    ))?;
    let batch: Vec<_> = selected
        .iter()
        .map(|&index| &preview.eligible[index])
        .collect();
    for candidate in &batch {
        explain(ui, client, candidate)?;
    }
    writeln!(
        ui.out,
        "Snapshot: {}",
        snapshot.to_string_lossy().escape_debug()
    )?;
    writeln!(
        ui.out,
        "Receipt: {}",
        receipt::path(snapshot).to_string_lossy().escape_debug()
    )?;
    writeln!(ui.out, "{}", P::CONFIRM)?;
    let confirmation = format!("APPLY {count}");
    let answer = ui.read_line(&format!(
        "Type {confirmation} to approve or press Enter to cancel:"
    ))?;
    if answer
        .strip_suffix("\r\n")
        .or_else(|| answer.strip_suffix('\n'))
        != Some(&confirmation)
    {
        writeln!(ui.out, "Cancelled. No seats changed.")?;
        return Ok(());
    }
    client.check_apply(as_of)?;
    let records: Vec<_> = batch.iter().map(|c| c.record).collect();
    let mut receipt = Receipt::begin(snapshot, as_of, client.snapshot(&batch), &records, matched)?;
    writeln!(
        ui.out,
        "Snapshot saved. Recording results and rechecking each seat before applying."
    )?;
    let mut verified = 0;
    let mut unchanged = 0;
    for (index, candidate) in batch.iter().enumerate() {
        let record = candidate.record;
        receipt.start(record)?;
        match client.submit(candidate, as_of) {
            Ok(Outcome::AlreadyAtTarget) => {
                receipt.result(record, Status::AlreadyAtTarget, None)?;
                unchanged += 1;
                writeln!(ui.out, "  Record {record}: already at target, skipped.")?;
            }
            Ok(Outcome::Verified) => {
                receipt.result(record, Status::Verified, None)?;
                verified += 1;
                writeln!(
                    ui.out,
                    "  Record {record}: verified {}.",
                    candidate.change.target()
                )?;
            }
            Err(error) => {
                let remaining = &records[index + 1..];
                receipt
                    .result(record, P::failure(&error), Some(remaining))
                    .map_err(|e| format!("record {record}: {error}. {e}"))?;
                return Err(format!(
                    "record {record}: {error}. Stopped: {verified} verified, {unchanged} already at target, {} not attempted.",
                    remaining.len()
                ).into());
            }
        }
    }
    receipt.complete(verified, unchanged)?;
    writeln!(
        ui.out,
        "{verified} verified, {unchanged} already at target."
    )?;
    Ok(())
}
