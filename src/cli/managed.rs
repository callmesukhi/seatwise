//! Shared review and approval for live changes. Provider-specific identity
//! evidence stays attached to each candidate through review and execution.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use dialoguer::{MultiSelect, console::Term};
use jiff::{Timestamp, civil::Date};
use serde_json::{Value, json};

use super::{AnsiColor, Result, Terminal, load_audit_people, write_private_file};
use crate::People;
use crate::figma::{Candidate, Outcome, Preview};

pub(super) trait Provider {
    type Assignment;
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
    fn submit(&self, candidate: &Candidate<Self::Assignment>, as_of: Date) -> Result<Outcome>;
}

pub(super) enum Action<'a> {
    Preview { show_changes: bool },
    Apply { snapshot: &'a Path },
}

pub(super) fn run<P: Provider>(
    ui: &mut Terminal<'_>,
    csv: &Path,
    as_of: Date,
    action: Action<'_>,
    connect: impl FnOnce() -> Result<P>,
) -> Result<()> {
    if let Action::Apply { snapshot } = action {
        if ui.input.is_none() {
            return Err("applying changes requires an interactive terminal".into());
        }
        if snapshot
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
        {
            return Err("choose a new .json file for --snapshot".into());
        }
        if snapshot.try_exists()? {
            return Err("snapshot already exists. Choose a new snapshot path.".into());
        }
    }
    let people = load_audit_people(csv)?;
    let client = connect()?;
    ui.step(&format!(
        "{} / Read live assignments and reconcile the People export",
        P::NAME
    ))?;
    let (preview, live) = client.reconcile(&people, as_of)?;
    summary(ui, P::NAME, &people, &preview, live)?;
    match action {
        Action::Preview { show_changes } => {
            if let Err(reason) = client.check_apply(as_of) {
                writeln!(ui.out, "Apply disabled: {reason}.")?;
            }
            if show_changes {
                show_proposals(ui, &client, &preview)?;
            }
            writeln!(ui.out, "Preview only. No seats changed.")?;
            Ok(())
        }
        Action::Apply { snapshot } => {
            if preview.eligible.is_empty() {
                writeln!(ui.out, "No eligible changes. No seats changed.")?;
                return Ok(());
            }
            let selected = select(&preview.eligible, client.limit())?;
            confirm_and_apply(ui, &client, &preview, &selected, snapshot)
        }
    }
}

pub(super) fn summary<T>(
    ui: &mut Terminal<'_>,
    name: &str,
    people: &People,
    plan: &Preview<T>,
    live: usize,
) -> Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    let audited = plan.kept + plan.reviews + plan.eligible.len() + plan.blocked.len();
    writeln!(
        ui.out,
        "{accent}{name}{accent:#}  |  {} UTC  |  {live} SCIM users",
        plan.as_of
    )?;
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
    save_snapshot(snapshot, as_of, client.snapshot(&batch))?;
    writeln!(
        ui.out,
        "Snapshot saved. Rechecking each seat before applying."
    )?;
    let mut verified = 0;
    let mut unchanged = 0;
    for (index, candidate) in batch.iter().enumerate() {
        let record = candidate.record;
        match client.submit(candidate, as_of) {
            Ok(Outcome::AlreadyAtTarget) => {
                unchanged += 1;
                writeln!(ui.out, "  Record {record}: already at target, skipped.")?;
            }
            Ok(Outcome::Verified) => {
                verified += 1;
                writeln!(ui.out, "  Record {record}: verified {}.", candidate.change.target())?;
            }
            Err(error) => return Err(format!(
                "record {record}: {error}. Stopped: {verified} verified, {unchanged} already at target, {} not attempted.",
                count - index - 1
            ).into()),
        }
    }
    writeln!(
        ui.out,
        "{verified} verified, {unchanged} already at target."
    )?;
    Ok(())
}

fn save_snapshot(path: &Path, as_of: Date, mut data: Value) -> Result<()> {
    data["version"] = json!(1);
    data["created_at"] = json!(Timestamp::now().to_string());
    data["export_date"] = json!(as_of.to_string());
    write_private_file(path, "snapshot", |mut file| {
        file.write_all(&serde_json::to_vec_pretty(&data)?)?;
        file.sync_all()?;
        Ok(())
    })
}
