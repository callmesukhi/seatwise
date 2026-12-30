//! Export a manual review queue, never a provider plan or a source of authorization.

use std::collections::BTreeSet;
use std::path::PathBuf;

use clap::Args;
use jiff::civil::Date;
use serde_json::{Value, json};

use super::{Result, Terminal, detail, evaluate, export_json, load, parse_date, source, summarize};
use crate::apps::evidence::{Outcome, Owner};
use crate::cli::export_source;
use crate::people::{fresh_export, today};

/// Review selected proposals without connecting to an application.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Handoff {
    /// Mapped application profile.
    #[arg(long)]
    app: String,
    /// Private JSON audit with --report-details records or emails.
    #[arg(long)]
    from: PathBuf,
    /// Select a proposal by CSV record number (repeat or separate with commas).
    #[arg(long, required = true, value_delimiter = ',')]
    record: Vec<usize>,
    /// New private .json handoff file.
    #[arg(long)]
    export: PathBuf,
    /// Include emails in the new handoff. By default only record numbers identify people.
    #[arg(long)]
    emails: bool,
    /// Include application access loss for additional human review, not execution.
    #[arg(long)]
    include_access_loss: bool,
    /// Override the profile with the same trusted CSV used in the audit.
    #[arg(long, requires = "as_of")]
    csv: Option<PathBuf>,
    /// UTC export date of the override.
    #[arg(long, requires = "csv", value_parser = parse_date)]
    as_of: Option<Date>,
}

fn instructions(owner: Owner) -> Result<&'static str> {
    Ok(match owner {
        Owner::Direct => {
            "Confirm no upstream authority. Review the assignment in the application admin console."
        }
        Owner::Okta | Owner::Entra | Owner::PingOne | Owner::Idp => {
            "Confirm the direct app grant or dedicated group by immutable ID in the named IdP. Stop on inherited, dynamic, shared or conflicting grants. Check app assignment, role priority and SCIM sync. Never disable the directory identity."
        }
        Owner::Middleware => {
            "Have the provisioning workflow owner review the source mapping and a dry run. Do not override the downstream application."
        }
        Owner::Manual => {
            "Identify one authoritative administrator and provisioning system before taking any action."
        }
        Owner::Hybrid => return Err("unresolved hybrid owner".into()),
    })
}

pub(in crate::cli) fn run(ui: &mut Terminal<'_>, options: &Handoff) -> Result<()> {
    let profile = load(&options.app)?;
    let policy = profile
        .policy
        .as_ref()
        .ok_or("use the Figma review workflow for People exports")?;
    let selected: BTreeSet<_> = options.record.iter().copied().collect();
    if selected.len() != options.record.len() || selected.len() > policy.max_changes {
        return Err("duplicate records or selection exceeds the handoff limit".into());
    }
    let (csv, date, inbox) = source(Some(&profile), options.csv.as_deref(), options.as_of, None)?;
    let (path, date) = export_source(ui, csv, date, inbox)?;
    if !fresh_export(date, today()) {
        return Err("review requires today's or yesterday's UTC inventory".into());
    }
    let (mut rows, id) = evaluate(&profile, &path, date)?;
    let saved: Value = serde_json::from_slice(&crate::cli::managed::read_artifact(
        &options.from,
        "reviewed report",
        64,
    )?)
    .map_err(|_| "cannot read the reviewed application report")?;
    let previous = if saved["kind"] == "portfolio" && saved["version"] == 1 {
        &saved["reports"][&options.app]
    } else {
        &saved
    };
    let original_emails = previous["detail_level"] == "emails";
    if previous["version"] != 1
        || previous["review_id"] != id
        || previous["summary"] != serde_json::to_value(summarize(&profile, date, &rows))?
        || (!original_emails && previous["detail_level"] != "records")
        || previous["records"]
            != Value::Array(rows.iter().map(|r| detail(r, original_emails)).collect())
    {
        return Err("review mismatch; audit the current profile and CSV again with --report-details records".into());
    }
    let mut items = Vec::new();
    for row in &mut rows {
        if !selected.contains(&row.record) {
            if matches!(row.outcome, Outcome::Propose(_)) {
                row.outcome = Outcome::Keep;
            }
            continue;
        }
        let Outcome::Propose(action) = row.outcome else {
            return Err("select only proposed records from this audit".into());
        };
        if action.access_risk() && !options.include_access_loss {
            return Err(
                "application access loss requires --include-access-loss for separate review".into(),
            );
        }
        let mut item = detail(row, options.emails);
        item["route"] = json!(instructions(row.owner.ok_or("unresolved owner")?)?);
        item["access_loss_review"] = json!(action.access_risk());
        items.push(item);
    }
    if items.len() != selected.len() {
        return Err("record not present in reviewed inventory".into());
    }
    let application = profile.validate()?;
    let scenario = summarize(&profile, date, &rows);
    export_json(
        &options.export,
        &json!({
            "version":1, "kind":"manual_review_only", "review_id":id, "profile":options.app,
            "plan":policy.plan, "inactivity_days":policy.days, "signals":policy.signals,
            "selected_scenario":scenario, "items":items, "application_guidance":application.actions,
            "checks":[
                "Obtain approval. Recheck stable identity, current license, ownership, protections, billing and dependencies. Stop on drift.",
                "Snapshot grants and prepare recovery. Review data retention, ownership transfer and continuity before any access loss.",
                "For a downgrade establish and verify the destination first. Never delete accounts or disable an organization identity.",
                "Verify effective access and billing after synchronization. Record the outcome; reconcile before retrying."
            ]
        }),
    )?;
    writeln!(
        ui.out,
        "{} manual review items exported. No changes authorized or applied.",
        items.len()
    )?;
    Ok(())
}
