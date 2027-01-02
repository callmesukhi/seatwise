//! Export a manual review queue, never a provider plan or a source of authorization.

pub(in crate::cli) mod decisions;
pub(super) mod replay;
pub(in crate::cli) mod snapshot;
pub(super) mod submit;
pub use snapshot::Snapshot;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use jiff::civil::Date;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Evaluation, Profile, ReportDetails, Result, Summary, Terminal, evaluate_bytes, export_json,
    load, parse_date,
    portfolio::{self, Coverage},
    source, summarize, write_private_file,
};
use crate::apps::evidence::{Finding, Outcome, Owner, retain_proposals};
use crate::apps::middleware;
use crate::apps::portfolio::handoff::{Disclosure, bundle, manual_worklist};
use crate::apps::portfolio::{PORTFOLIO_LIMIT, Proposal};
use crate::apps::verification::snapshot::{Receipts, verification_entries};
use crate::apps::verification::{self, Status};
use crate::cli::export_source;
use crate::cli::managed::{hex_digest, read_artifact};
use crate::people::{fresh_export, today};

pub(super) fn prompt_artifacts<const N: usize>(
    ui: &mut Terminal<'_>,
    prompts: [&str; N],
) -> Result<Option<[String; N]>> {
    let mut answers = prompts.map(|_| String::new());
    for (prompt, answer) in prompts.into_iter().zip(&mut answers) {
        *answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(answers))
}

/// Review selected proposals without connecting to an application.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("destination").args(["preview", "export"])))]
#[command(group(clap::ArgGroup::new("selection").args(["select", "decision_template", "collect_decisions", "decisions"])))]
pub struct Handoff {
    /// Profile to audit, or a mapped profile for a manual worklist.
    #[arg(long, required_unless_present = "all", conflicts_with_all = ["all", "selection", "unchanged"])]
    app: Option<String>,
    /// Review explicit selections from a detailed portfolio, never all records by default.
    #[arg(long, requires = "selection", conflicts_with_all = ["record", "csv", "as_of"])]
    all: bool,
    /// Select profile:record from a portfolio (repeat or comma separate).
    #[arg(long, requires_all = ["all", "from"], value_delimiter = ',')]
    select: Vec<String>,
    /// Prepare a pending sheet of mapped proposals from a proposal-only portfolio.
    #[arg(long, requires_all = ["all", "export"], conflicts_with_all = ["emails", "include_access_loss"])]
    decision_template: bool,
    /// Share only this profile's proposals while retaining the complete audit digest.
    #[arg(long, requires = "decision_template", value_name = "PROFILE",
          conflicts_with_all = ["select", "decisions", "collect_decisions", "sheet_sha256"])]
    for_profile: Option<String>,
    /// Combine pinned single-profile replies into a full decision sheet. Repeat once per responding profile.
    #[arg(long, num_args = 3, value_names = ["PROFILE", "SHEET", "SHA256"],
          requires_all = ["all", "export"], conflicts_with_all = ["emails", "include_access_loss"])]
    collect_decisions: Vec<OsString>,
    /// Recheck external decisions against every audited profile. Never authorizes changes.
    #[arg(long, requires_all = ["all", "from"], conflicts_with_all = ["emails", "unchanged"])]
    decisions: Option<PathBuf>,
    /// Keep Figma assignments unchanged in an external review. Recheck their evidence and count their costs.
    #[arg(long, requires = "all", conflicts_with_all = ["app", "select", "unchanged"])]
    hold_figma: bool,
    /// Require the exact returned decision sheet, e.g. the SHA-256 from a reviewed preview.
    #[arg(long, requires = "decisions", value_name = "SHA256",
          conflicts_with_all = ["select", "decision_template", "collect_decisions"])]
    sheet_sha256: Option<String>,
    /// Recheck other profiles on the same agreement for pricing only (comma separated).
    #[arg(long, requires_all = ["all", "preview"], conflicts_with = "export", value_delimiter = ',')]
    unchanged: Vec<String>,
    /// Private JSON audit with --report-details proposals, records or emails.
    #[arg(long, requires = "destination")]
    from: Option<PathBuf>,
    /// Select a proposal by CSV record number (repeat or separate with commas).
    #[arg(long, requires = "from", value_delimiter = ',')]
    record: Vec<usize>,
    /// New private .json worklist or decision sheet.
    #[arg(long, requires = "from")]
    export: Option<PathBuf>,
    /// Reprice the selection without saving a worklist. Figma requires a detailed portfolio and is preview-only.
    #[arg(long, requires = "from", conflicts_with_all = ["decision_template", "collect_decisions"])]
    preview: bool,
    #[command(flatten)]
    view: PreviewOptions,
    /// Group accepted-only forecasts by notice deadline, from today through DAYS inclusive.
    #[arg(long, value_name = "DAYS", requires_all = ["all", "decisions", "preview"],
          conflicts_with_all = ["app", "select", "export", "by_application", "decision_template", "collect_decisions", "middleware_records"])]
    notice_within: Option<u16>,
    /// Price accepted counts together, e.g. desk:pro,plus. Repeat for other profiles on the same invoice (4096 combinations total).
    #[arg(long, value_name = "PROFILE:LICENSE[,LICENSE...]", requires_all = ["all", "decisions", "preview"],
          conflicts_with_all = ["app", "select", "export", "by_application", "notice_within", "decision_template", "collect_decisions", "middleware_records", "include_access_loss"])]
    quantities: Vec<String>,
    /// Rank quantities within contract caps and list excluded counts. Zero must fit.
    #[arg(long, requires = "quantities", conflicts_with_all = ["app", "select", "export", "by_application", "notice_within", "decision_template", "collect_decisions", "middleware_records", "include_access_loss"])]
    feasible: bool,
    /// Include emails in the new handoff. Requires a records or emails audit.
    #[arg(long, requires = "export", conflicts_with = "preview")]
    emails: bool,
    /// Save private application and grant IDs for one workflow owner. Requires a records or emails audit.
    #[arg(long, requires_all = ["app", "export"], conflicts_with_all = ["all", "emails", "include_access_loss", "preview"])]
    middleware: bool,
    /// Export one workflow's accepted IDs from pinned decisions plus a separate single-profile records audit.
    #[arg(long, value_name = "JSON", requires_all = ["all", "from", "decisions", "sheet_sha256", "export"],
          conflicts_with_all = ["app", "record", "select", "decision_template", "collect_decisions", "middleware", "emails", "include_access_loss", "preview"])]
    middleware_records: Option<PathBuf>,
    /// Include application access loss for additional human review, not execution.
    #[arg(long, requires = "from")]
    include_access_loss: bool,
    /// Override the profile with the same trusted CSV used in the audit.
    #[arg(long, requires_all = ["as_of", "from"])]
    csv: Option<PathBuf>,
    /// UTC export date of the override.
    #[arg(long, requires = "csv", value_parser = parse_date)]
    as_of: Option<Date>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Args)]
pub(super) struct PreviewOptions {
    /// Print aggregate selection estimates in JSON, without individual records.
    #[arg(long, requires = "preview", conflicts_with = "export")]
    pub(super) json: bool,
    /// Group forecast costs and selected changes without subscription or agreement names.
    #[arg(long, requires_all = ["all", "preview"], conflicts_with_all = ["app", "export", "middleware_records"])]
    pub(super) by_application: bool,
    /// Save the grouped selection forecast as a new private .html file, never a worklist.
    #[arg(long, requires_all = ["all", "preview", "by_application"], conflicts_with_all = ["app", "export", "notice_within", "quantities"])]
    pub(super) dashboard: Option<PathBuf>,
}

impl PreviewOptions {
    fn guided_dashboard(ui: &mut Terminal<'_>) -> Result<Option<Self>> {
        let dest = ui.prompt("New private selection forecast (.html, Enter to cancel):")?;
        Ok((!dest.is_empty()).then(|| Self {
            by_application: true,
            dashboard: Some(dest.into()),
            ..Self::default()
        }))
    }
}

/// Offline comparison of a manual selection, not approval or execution.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("scope").required(true).args(["app", "all"])))]
#[command(group(clap::ArgGroup::new("mode").required(true).args(["observed", "template", "directory_template", "dry_run"])))]
#[command(group(clap::ArgGroup::new("original").required(true).args(["before", "snapshot"])))]
pub struct Verify {
    /// Original mapped profile key, including for a portfolio worklist.
    #[arg(long)]
    app: Option<String>,
    /// Use every profile in a manual portfolio bundle, with one PROFILE.csv per profile.
    #[arg(long)]
    all: bool,
    /// Manual worklist, bundle or single middleware review saved by review.
    #[arg(long)]
    worklist: PathBuf,
    /// Original CSV with stable user_id values, or its directory with --all.
    #[arg(long)]
    before: Option<PathBuf>,
    /// Private pre-change snapshot instead of the roster and original workspace.
    #[arg(long, requires = "snapshot_sha256", conflicts_with = "dry_run")]
    snapshot: Option<PathBuf>,
    /// Independently retained digest printed when saving the snapshot.
    #[arg(long, requires = "snapshot", conflicts_with_all = ["before", "dry_run"], value_name = "SHA256")]
    snapshot_sha256: Option<String>,
    /// Independent effective entitlement CSV, or its directory with --all.
    #[arg(long)]
    observed: Option<PathBuf>,
    /// Independent directory observations for a v3 group or v4 direct snapshot.
    #[arg(long, value_name = "JSON", requires_all = ["all", "snapshot", "observed", "whole_inventory"],
        conflicts_with_all = ["app", "before", "template", "dry_run"])]
    directory_observed: Option<PathBuf>,
    /// Compare a workflow owner's complete simulation JSON, not observed access.
    #[arg(long, requires = "app", conflicts_with = "all")]
    dry_run: Option<PathBuf>,
    /// Prepare blank application observations instead of comparing evidence.
    #[arg(long)]
    template: bool,
    /// Prepare blank directory observations for everyone in a v3 or v4 directory snapshot.
    #[arg(long, requires_all = ["all", "snapshot", "whole_inventory"],
        conflicts_with_all = ["app", "before", "directory_observed"])]
    directory_template: bool,
    /// Include every original user's assignments, not just users selected for review.
    #[arg(long, conflicts_with = "dry_run")]
    whole_inventory: bool,
    /// UTC date of the observations or middleware dry run.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// New private JSON receipt or directory template. With --template, a new CSV (directory for --all).
    #[arg(long)]
    export: PathBuf,
}

fn read_review(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read_artifact(path, "reviewed report", 64)?)
        .map_err(|_| "cannot read the reviewed application report".into())
}

pub(in crate::cli) fn run(ui: &mut Terminal<'_>, options: &Handoff) -> Result<()> {
    if let (Some(key), None, None) = (&options.app, &options.from, &options.export) {
        return super::audit_profile(
            ui,
            Some(key.clone()),
            None,
            super::ReportDetails::Summary,
            None,
        );
    }
    let path = options
        .from
        .as_deref()
        .ok_or("select a detailed audit with --from")?;
    if options.decision_template
        || options.decisions.is_some()
        || options.middleware_records.is_some()
        || !options.collect_decisions.is_empty()
    {
        return decisions::run(ui, path, options);
    }
    let saved = read_review(path)?;
    let disclosure = if ReportDetails::review_level(&saved) == Some(ReportDetails::Proposals) {
        if options.emails || options.middleware {
            return Err("proposal-only reports cannot export emails or middleware IDs; review a full records audit instead".into());
        }
        Disclosure::Proposals
    } else if options.emails {
        Disclosure::Emails
    } else {
        Disclosure::Records
    };
    let portfolio = saved["kind"] == "portfolio"
        && saved["version"]
            .as_u64()
            .is_some_and(|v| (1..=u64::from(super::portfolio::VERSION)).contains(&v));
    let mut choices = BTreeMap::<_, Vec<usize>>::new();
    if let Some(key) = options.app.as_deref() {
        if options.record.is_empty() {
            return Err("select at least one proposal with --record".into());
        }
        choices.insert(key, options.record.clone());
    } else {
        if !portfolio || options.select.is_empty() || options.select.len() > PORTFOLIO_LIMIT {
            return Err("select 1-500 profile:record entries from a detailed portfolio".into());
        }
        for value in &options.select {
            let (key, n) = value.split_once(':').ok_or("expected profile:record")?;
            choices
                .entry(key)
                .or_default()
                .push(n.parse().map_err(|_| "expected profile:record")?);
        }
    }
    let mut coverage = Coverage::default();
    let mut scenarios = BTreeMap::new();
    let mut worklists = BTreeMap::new();
    for (key, records) in choices {
        let previous = if portfolio {
            &saved["reports"][key]
        } else {
            &saved
        };
        if saved["detail_level"] != previous["detail_level"] {
            return Err("portfolio review mismatch; check the report detail level".into());
        }
        let (work, scenario) = prepare(
            ui,
            Some(options),
            key,
            previous,
            Selection {
                records: &records,
                disclosure,
                include_access_loss: options.include_access_loss,
                middleware: options.middleware,
            },
            &mut coverage,
        )?;
        if scenario.is_figma() && !portfolio {
            return Err("use a detailed audit --all portfolio for a Figma preview".into());
        }
        if let Some(work) = work {
            worklists.insert(key, work);
        }
        scenarios.insert(key, scenario);
    }
    if options.preview {
        for key in &options.unchanged {
            include_unchanged(ui, key, &saved, &mut scenarios, &mut coverage)?;
        }
        return portfolio::preview(ui, &scenarios, &options.view, None);
    }
    if worklists.len() != scenarios.len() {
        return Err("Figma is preview-only here; use its separate approval workflow".into());
    }
    let (work, count) = if let Some(key) = options.app.as_deref() {
        (
            worklists.remove(key).ok_or("missing manual review")?,
            options.record.len(),
        )
    } else {
        (bundle(worklists, disclosure), options.select.len())
    };
    let export = options
        .export
        .as_deref()
        .ok_or("choose --preview or --export")?;
    export_json(export, &work)?;
    writeln!(
        ui.out,
        "{count} manual review items exported. No changes authorized or applied."
    )?;
    Ok(())
}

fn include_unchanged<'a>(
    ui: &mut Terminal<'_>,
    key: &'a str,
    saved: &Value,
    scenarios: &mut BTreeMap<&'a str, portfolio::Scenario>,
    coverage: &mut Coverage,
) -> Result<()> {
    if scenarios.contains_key(key) {
        return Err("select or hold a profile unchanged only once".into());
    }
    if saved["detail_level"] != saved["reports"][key]["detail_level"] {
        return Err("portfolio review mismatch; check the report detail level".into());
    }
    let (profile, date, current) = current_entry(ui, None, key, &saved["reports"][key], coverage)?;
    let Current::Mapped(mut evaluation) = current else {
        return Err("unchanged profiles must belong to a selected shared agreement".into());
    };
    if !evaluation.agreement.as_ref().is_some_and(|terms| {
        scenarios.values().any(|s| {
            s.summary
                .agreement
                .as_ref()
                .is_some_and(|a| a.terms == *terms)
        })
    }) {
        return Err("unchanged profiles must belong to a selected shared agreement".into());
    }
    retain_proposals(&mut evaluation.rows, &[], 0)?;
    let summary = summarize(&profile, date, &evaluation)?;
    scenarios.insert(key, portfolio::Scenario::new(summary, &evaluation.rows));
    Ok(())
}

enum Current {
    Mapped(Box<Evaluation>),
    Figma(Box<portfolio::FigmaAudit>),
}

fn current_entry(
    ui: &mut Terminal<'_>,
    options: Option<&Handoff>,
    key: &str,
    previous: &Value,
    coverage: &mut Coverage,
) -> Result<(Profile, Date, Current)> {
    let profile = load(key)?;
    let (csv, date, inbox) = source(
        Some(&profile),
        options.and_then(|o| o.csv.as_deref()),
        options.and_then(|o| o.as_of),
        None,
    )?;
    if options.is_none_or(|o| o.view.json) && csv.is_none() && inbox.is_none() {
        return Err("save a dated inventory or inbox, or supply --csv and --as-of".into());
    }
    let (path, date) = export_source(ui, csv, date, inbox)?;
    let evaluation = if profile.config.is_some() {
        if !fresh_export(date, today()) {
            return Err("review requires today's or yesterday's UTC inventory".into());
        }
        let bytes = fs::read(&path).map_err(|_| "cannot read saved People inventory")?;
        let audit = portfolio::FigmaAudit::load(key, &profile, &path, date, &bytes, coverage)?;
        audit.check_review(&profile, previous)?;
        Current::Figma(Box::new(audit))
    } else {
        Current::Mapped(Box::new(reviewed(
            key, &profile, &path, date, previous, coverage,
        )?))
    };
    Ok((profile, date, evaluation))
}

fn prepare(
    ui: &mut Terminal<'_>,
    options: Option<&Handoff>,
    key: &str,
    previous: &Value,
    selection: Selection<'_>,
    coverage: &mut Coverage,
) -> Result<(Option<Value>, portfolio::Scenario)> {
    let (profile, date, current) = current_entry(ui, options, key, previous, coverage)?;
    match current {
        Current::Figma(audit) => Ok((
            None,
            audit.scenario(&profile.workspace, selection.records, None)?,
        )),
        Current::Mapped(mut evaluation) => {
            let (work, summary) = worklist(key, &profile, date, &mut evaluation, selection)?;
            Ok((
                Some(work),
                portfolio::Scenario::new(summary, &evaluation.rows),
            ))
        }
    }
}

fn reviewed(
    key: &str,
    profile: &Profile,
    path: &Path,
    date: Date,
    previous: &Value,
    coverage: &mut Coverage,
) -> Result<Evaluation> {
    if !fresh_export(date, today()) {
        return Err("review requires today's or yesterday's UTC inventory".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "cannot open assignment CSV")?;
    reviewed_bytes(key, profile, &bytes, date, previous, coverage)
}

fn reviewed_bytes(
    key: &str,
    profile: &Profile,
    bytes: &[u8],
    date: Date,
    previous: &Value,
    coverage: &mut Coverage,
) -> Result<Evaluation> {
    coverage.check(key, profile, profile.account.as_deref(), date, bytes)?;
    let evaluation = evaluate_bytes(profile, bytes, date, coverage)?;
    let level = ReportDetails::review_level(previous)
        .ok_or("review mismatch; use --report-details records, proposals or emails")?;
    if previous["version"] != 1
        || previous["review_id"] != evaluation.id
        || previous["summary"] != serde_json::to_value(summarize(profile, date, &evaluation)?)?
        || previous["records"].as_array() != super::audit_records(&evaluation.rows, level).as_ref()
    {
        return Err("review mismatch; audit the current profile and CSV again with --report-details records or proposals".into());
    }
    Ok(evaluation)
}

struct Selection<'a> {
    records: &'a [usize],
    disclosure: Disclosure,
    include_access_loss: bool,
    middleware: bool,
}

fn middleware_review(key: &str, profile: &Profile, evaluation: &Evaluation) -> Result<Value> {
    Ok(middleware::Review::selected(
        key,
        &evaluation.id,
        profile.scope(),
        profile.policy.as_ref().ok_or("expected a mapped profile")?,
        evaluation.grants.as_ref(),
        &evaluation.rows,
    )?)
}

fn worklist(
    key: &str,
    profile: &Profile,
    date: Date,
    evaluation: &mut Evaluation,
    options: Selection<'_>,
) -> Result<(Value, Summary)> {
    let policy = profile.policy.as_ref().ok_or("expected a mapped profile")?;
    if options.records.is_empty() {
        return Err("select at least one proposed record".into());
    }
    retain_proposals(&mut evaluation.rows, options.records, policy.max_changes)?;
    if options.middleware {
        return Ok((
            middleware_review(key, profile, evaluation)?,
            summarize(profile, date, evaluation)?,
        ));
    }
    profile.validate()?;
    let scenario = summarize(profile, date, evaluation)?;
    let work = manual_worklist(
        key,
        &evaluation.id,
        policy,
        &scenario,
        &evaluation.rows,
        options.disclosure,
        options.include_access_loss,
    )?;
    Ok((work, scenario))
}

pub(super) fn guided(
    ui: &mut Terminal<'_>,
    key: &str,
    profile: &Profile,
    report: &Path,
    one_off: Option<(PathBuf, Date)>,
) -> Result<()> {
    let (csv, date) = one_off.unzip();
    let (csv, date, inbox) = source(Some(profile), csv.as_deref(), date, None)?;
    let (path, date) = export_source(ui, csv, date, inbox)?;
    if date > today() {
        return Err("inventory cannot be from the future".into());
    }
    let summary = super::audit(
        ui,
        profile,
        (&path, date),
        false,
        None,
        Some(report),
        super::ReportDetails::Records,
    )?;
    writeln!(ui.out, "Private audit saved. No changes authorized.")?;
    if summary.reviews > 0 {
        follow_up_hint(ui)?;
    }
    if summary.changes == 0 {
        writeln!(ui.out, "No eligible proposals.")?;
        return Ok(());
    }
    if !fresh_export(date, today()) {
        writeln!(
            ui.out,
            "For a worklist, audit today's or yesterday's UTC inventory."
        )?;
        return Ok(());
    }
    if !ui.confirm(
        "Review proposals by record number for a manual worklist?",
        false,
    )? {
        return Ok(());
    }
    let saved = read_review(report)?;
    let profile = load(key)?;
    let mut evaluation = reviewed(key, &profile, &path, date, &saved, &mut Coverage::default())?;
    let limit = profile
        .policy
        .as_ref()
        .ok_or("expected a mapped profile")?
        .max_changes;
    let Some((records, include_access_loss)) = select(ui, &evaluation.rows, limit)? else {
        return Ok(());
    };
    let (mut work, scenario) = worklist(
        key,
        &profile,
        date,
        &mut evaluation,
        Selection {
            records: &records,
            disclosure: Disclosure::Records,
            include_access_loss,
            middleware: false,
        },
    )?;
    writeln!(
        ui.out,
        "Selected proposals: {}. Manual review only.",
        records.len()
    )?;
    super::display_selection_estimate(ui, &scenario)?;
    if !include_access_loss
        && profile
            .grants
            .as_ref()
            .is_some_and(super::GrantSource::bound)
        && evaluation
            .rows
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Propose(_)))
            .all(|r| r.owner == Some(Owner::Middleware))
    {
        match middleware_review(key, &profile, &evaluation) {
            Ok(private) if ui.confirm(
                "Save a middleware dry-run review with private account, user and grant IDs instead?",
                false,
            )? => work = private,
            Ok(_) => (),
            Err(err) => writeln!(ui.out, "Middleware export unavailable: {err}. Manual worklist only.")?,
        }
    }
    let dest = ui.prompt("New private worklist without emails (.json, Enter to cancel):")?;
    if !dest.is_empty() {
        reviewed(
            key,
            &load(key)?,
            &path,
            date,
            &saved,
            &mut Coverage::default(),
        )?;
        export_json(Path::new(&dest), &work)?;
        writeln!(ui.out, "Worklist saved. No changes authorized or applied.")?;
    }

    Ok(())
}

fn choose_profiles(
    ui: &mut Terminal<'_>,
    profiles: Vec<(String, Profile)>,
    now: Date,
) -> Result<Vec<String>> {
    let mut available = Vec::new();
    for (key, profile) in profiles {
        let (_, date, inbox) = source(Some(&profile), None, None, None)?;
        if inbox.is_some() || date.is_some_and(|d| fresh_export(d, now)) {
            available.push(key);
        }
    }
    if available.is_empty() {
        writeln!(
            ui.out,
            "Save today's or yesterday's UTC inventory or an inbox for a profile first."
        )?;
        return Ok(Vec::new());
    }
    writeln!(
        ui.out,
        "Profiles with recent UTC dates or inboxes: {}\nSelecting a Figma proposal makes the entire preview read-only. Select mapped proposals alone to export a worklist.",
        available.join(", ")
    )?;
    loop {
        let answer = ui.prompt("Profile keys to audit, separated by commas (Enter to cancel):")?;
        if answer.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen = BTreeSet::new();
        let keys: Vec<_> = answer.split(',').map(|s| s.trim().to_owned()).collect();
        if keys
            .iter()
            .all(|key| available.contains(key) && seen.insert(key))
        {
            return Ok(keys);
        }
        writeln!(
            ui.out,
            "Choose distinct listed profiles. Figma uses separate approvals."
        )?;
    }
}

pub(super) fn guided_portfolio(ui: &mut Terminal<'_>) -> Result<()> {
    let keys = choose_profiles(ui, super::profiles()?, today())?;
    if keys.is_empty() {
        return Ok(());
    }
    let path = ui.prompt(
        "New private portfolio audit without emails or activity dates (.json, Enter to cancel):",
    )?;
    if path.is_empty() {
        return Ok(());
    }
    let report = Path::new(&path);
    let code = portfolio::run(
        ui,
        &keys,
        None,
        None,
        Some(report),
        ReportDetails::Proposals,
    )?;
    if code != ExitCode::SUCCESS {
        return Err("portfolio audit did not complete".into());
    }
    writeln!(
        ui.out,
        "Private audit saved. Enter skips a profile. Select at most {PORTFOLIO_LIMIT} proposals in total."
    )?;
    let saved = read_review(report)?;
    let mut coverage = Coverage::default();
    let mut remaining = PORTFOLIO_LIMIT;
    let mut choices = BTreeMap::new();
    for key in &keys {
        if remaining == 0 {
            writeln!(
                ui.out,
                "Selection limit reached. No further profiles selected."
            )?;
            break;
        }
        ui.step(&format!("Review {key}"))?;
        let (profile, _, current) =
            current_entry(ui, None, key, &saved["reports"][key], &mut coverage)?;
        let selected = match current {
            Current::Mapped(evaluation) => {
                if evaluation.rows.iter().any(|r| r.outcome == Outcome::Review) {
                    follow_up_hint(ui)?;
                }
                let limit = profile
                    .policy
                    .as_ref()
                    .ok_or("expected a mapped profile")?
                    .max_changes;
                select(ui, &evaluation.rows, limit.min(remaining))?
            }
            Current::Figma(audit) => {
                if audit.report.summary.reviews > 0 {
                    follow_up_hint(ui)?;
                }
                let mut proposals = BTreeMap::new();
                for (record, rec) in &audit.report.records {
                    if let Some(proposal) = Proposal::figma(*record, rec) {
                        crate::cli::review::show_proposal(ui, &proposal)?;
                        proposals.insert(*record, false);
                    }
                }
                choose_records(ui, &proposals, audit.limit().min(remaining))?
            }
        };
        if let Some((records, include_access_loss)) = selected {
            remaining -= records.len();
            choices.insert(key.as_str(), (records, include_access_loss));
        }
    }
    if choices.is_empty() {
        writeln!(ui.out, "No proposals selected. No worklist saved.")?;
        return Ok(());
    }
    // An earlier profile may have changed while the operator reviewed later ones.
    let mut coverage = Coverage::default();
    let mut scenarios = BTreeMap::new();
    let mut worklists = BTreeMap::new();
    for (key, (records, include_access_loss)) in choices {
        let (work, scenario) = prepare(
            ui,
            None,
            key,
            &saved["reports"][key],
            Selection {
                records: &records,
                disclosure: Disclosure::Proposals,
                include_access_loss,
                middleware: false,
            },
            &mut coverage,
        )?;
        if let Some(work) = work {
            worklists.insert(key, work);
        }
        scenarios.insert(key, scenario);
    }
    for key in &keys {
        if !scenarios.contains_key(key.as_str())
            && scenarios.values().any(|s| {
                s.summary.agreement.as_ref().is_some_and(|a| {
                    saved["reports"][key]["summary"]["agreement"]["terms"]["id"] == a.terms.id
                })
            })
            && ui.confirm(
                &format!("Recheck {key} unchanged for agreement pricing only?"),
                false,
            )?
        {
            include_unchanged(ui, key, &saved, &mut scenarios, &mut coverage)?;
        }
    }
    portfolio::preview(ui, &scenarios, &PreviewOptions::default(), None)?;
    let destination = if scenarios.values().any(portfolio::Scenario::is_figma) {
        writeln!(
            ui.out,
            "Figma uses separate approvals. To export a manual bundle, select only mapped proposals."
        )?;
        ":html".to_owned()
    } else {
        ui.prompt("New private worklist bundle without emails (.json), :html for a forecast instead, or Enter to cancel:")?
    };
    let dashboard = if destination == ":html" {
        let Some(view) = PreviewOptions::guided_dashboard(ui)? else {
            return Ok(());
        };
        Some(view)
    } else if destination.is_empty() {
        return Ok(());
    } else {
        None
    };
    if read_review(report)? != saved {
        return Err("portfolio changed during selection; audit again".into());
    }
    let mut coverage = Coverage::default();
    for &key in scenarios.keys() {
        current_entry(ui, None, key, &saved["reports"][key], &mut coverage)?;
    }
    if let Some(view) = dashboard {
        return portfolio::preview(ui, &scenarios, &view, None);
    }
    export_json(
        Path::new(&destination),
        &bundle(worklists, Disclosure::Proposals),
    )?;
    writeln!(
        ui.out,
        "Worklist bundle saved. No changes authorized or applied."
    )?;
    Ok(())
}

fn follow_up_hint(ui: &mut Terminal<'_>) -> Result<()> {
    writeln!(
        ui.out,
        "Manual reviews are separate from proposals. Use option 23 to investigate by CSV record without emails."
    )?;
    Ok(())
}

fn select(
    ui: &mut Terminal<'_>,
    rows: &[Finding],
    limit: usize,
) -> Result<Option<(Vec<usize>, bool)>> {
    let mut proposals = BTreeMap::new();
    for proposal in rows.iter().filter_map(Proposal::mapped) {
        if let Proposal::Mapped {
            record,
            access_loss_review,
            ..
        } = proposal
        {
            proposals.insert(record, access_loss_review);
            crate::cli::review::show_proposal(ui, &proposal)?;
        }
    }
    choose_records(ui, &proposals, limit)
}

fn choose_records(
    ui: &mut Terminal<'_>,
    proposals: &BTreeMap<usize, bool>,
    limit: usize,
) -> Result<Option<(Vec<usize>, bool)>> {
    if proposals.is_empty() {
        writeln!(ui.out, "No eligible proposals.")?;
        return Ok(None);
    }
    loop {
        let answer = ui.prompt(&format!(
            "Proposal numbers, separated by commas (maximum {limit}, Enter to skip):"
        ))?;
        if answer.is_empty() {
            return Ok(None);
        }
        let mut records = BTreeSet::new();
        if !answer.split(',').all(|s| {
            s.trim()
                .parse::<usize>()
                .is_ok_and(|n| proposals.contains_key(&n) && records.insert(n))
        }) || records.len() > limit
        {
            writeln!(
                ui.out,
                "Choose distinct proposal numbers from the list, up to {limit}."
            )?;
            continue;
        }
        let risk = records.iter().any(|n| proposals[n]);
        if risk
            && !ui.confirm(
                "Include potential access loss for separate human review?",
                false,
            )?
        {
            writeln!(ui.out, "Selection cancelled for this profile.")?;
            return Ok(None);
        }
        return Ok(Some((records.into_iter().collect(), risk)));
    }
}

pub(super) enum Check {
    Template,
    Observed,
    DryRun,
    Snapshot,
}

pub(super) fn guided_verify(ui: &mut Terminal<'_>, mode: Check) -> Result<()> {
    let archived = matches!(mode, Check::Snapshot);
    let mut linked = false;
    let mut linked_workflow = false;
    let mut directory_groups = false;
    let mut directory_direct = false;
    let mut compare_directory = false;
    let mut directory_template = false;
    let (capture, template) = match mode {
        Check::Snapshot => {
            ui.step("Private assignment snapshots. Use only your own snapshot and a separately retained digest.")?;
            ui.step("1 Save without a decision sheet, 2 Prepare blank observations, 3 Compare effective licenses")?;
            ui.step("4 Save manual bundle against pinned decisions, 5 Save middleware simulation against pinned decisions")?;
            ui.step("6 Replay a historical receipt, 7 Replay with independent middleware grants, 8 Replay with grants and the exact receiver route")?;
            ui.step("Directory groups: 9 Save one downgrade against pinned decisions, 10 Export snapshot-only routing")?;
            ui.step("13 Recheck both systems before exporting one person's group routing, 14 Replay checked group routing and both outcomes")?;
            ui.step("16 Check the destination seat while both groups are present, 17 Replay before, overlap and final evidence")?;
            ui.step("Direct IdP grants: 18 Save one in-place downgrade against pinned decisions, 19 Recheck both systems for administrator review, 20 Replay checked routing and outcomes")?;
            ui.step("Groups or direct IdP grants: 11 Compare both exports, 12 Replay both exports, 15 Prepare blank directory observations for everyone")?;
            ui.step("Also recheck a fresh Okta or Entra report before routing: 21 Groups, 22 Direct grants")?;
            ui.step("23 Replay a completed middleware receiver journal and both grant exports")?;
            ui.step("Replay with independent Okta or Entra reports before and after: 24 Groups, 25 Direct grants")?;
            match ui
                .prompt("Choose a snapshot task (Enter to cancel):")?
                .as_str()
            {
                "1" => (true, false),
                "2" => (false, true),
                "3" => (false, false),
                "6" => return replay::guided(ui, replay::Evidence::Application),
                "7" => return replay::guided(ui, replay::Evidence::Grants),
                "8" => return replay::guided(ui, replay::Evidence::Route),
                "23" => return replay::guided(ui, replay::Evidence::Receiver),
                "24" => return replay::guided(ui, replay::Evidence::ProviderGroups),
                "25" => return replay::guided(ui, replay::Evidence::ProviderDirect),
                choice @ ("10" | "13" | "21") => {
                    return snapshot::GroupReview::guided(ui, choice != "10", choice == "21");
                }
                "11" => {
                    compare_directory = true;
                    (false, false)
                }
                "12" => return replay::guided(ui, replay::Evidence::Directory),
                "14" => return replay::guided(ui, replay::Evidence::CheckedDirectory),
                "15" => {
                    directory_template = true;
                    (false, false)
                }
                "16" => return snapshot::CheckGroupOverlap::guided(ui),
                "17" => return replay::guided(ui, replay::Evidence::Overlap),
                choice @ ("19" | "22") => {
                    return snapshot::DirectReview::guided(ui, choice == "22");
                }
                "20" => return replay::guided(ui, replay::Evidence::CheckedDirect),
                choice @ ("4" | "5" | "9" | "18") => {
                    linked = true;
                    linked_workflow = choice == "5";
                    directory_groups = choice == "9";
                    directory_direct = choice == "18";
                    (true, false)
                }
                "" => return Ok(()),
                _ => return Err("choose 1 through 25".into()),
            }
        }
        Check::Template | Check::Observed | Check::DryRun => {
            (false, matches!(mode, Check::Template))
        }
    };
    let dry_run = matches!(mode, Check::DryRun);
    ui.step(if capture {
        "Save stable IDs, email digests and assignments for all users in each selected profile. No changes will be made."
    } else if directory_template {
        "Prepare private directory JSON. Collect principal IDs, grants and actual access independently."
    } else if template {
        "Prepare private templates with stable user IDs. No observed states will be filled in."
    } else if dry_run {
        "Compare a middleware simulation offline. This is not approval or verification of effective access."
    } else {
        "Compare effective licenses offline. This does not authorize or apply changes."
    })?;
    let app = if linked_workflow || dry_run {
        ui.prompt("Middleware profile key (Enter to cancel):")?
    } else if linked || compare_directory || directory_template {
        "*".to_owned()
    } else {
        ui.prompt("Mapped profile key or * for an entire manual bundle (Enter to cancel):")?
    };
    if app.is_empty() {
        return Ok(());
    }
    let all = !dry_run && !linked_workflow && app == "*";
    if !archived && !all && load(&app)?.policy.is_none() {
        return Err("use provider verification for Figma".into());
    }
    let app = (!all).then_some(app);
    if capture {
        let worklist = ui.prompt(if linked_workflow {
            "Private middleware review JSON (Enter to cancel):"
        } else if linked {
            "Complete accepted worklist bundle JSON (Enter to cancel):"
        } else {
            "Manual worklist or middleware review JSON (Enter to cancel):"
        })?;
        if worklist.is_empty() {
            return Ok(());
        }
        let worklist = PathBuf::from(worklist);
        let review = if linked {
            let Some(review) = snapshot::DecisionInputs::prompt(
                ui,
                linked_workflow,
                directory_groups || directory_direct,
            )?
            else {
                return Ok(());
            };
            review
        } else {
            Default::default()
        };
        let (dry_run, dry_run_sha256) = if !all
            && read_review(&worklist)?["kind"] == middleware::REVIEW
        {
            let path = ui.prompt("Today's complete middleware dry-run JSON (Enter to cancel):")?;
            if path.is_empty() {
                return Ok(());
            }
            let pin =
                ui.prompt("Reviewed dry_run_sha256 from the exact match (Enter to cancel):")?;
            if pin.is_empty() {
                return Ok(());
            }
            (Some(path.into()), Some(pin))
        } else {
            (None, None)
        };
        let export = ui.prompt("New private snapshot (.json, Enter to cancel):")?;
        if !export.is_empty()
            && ui.confirm(if directory_groups || directory_direct {
                "Save private application IDs, directory IDs and grants for everyone, including protected users?"
            } else {
                "Save all original assignments, including protected users?"
            }, false)?
        {
            snapshot::capture(
                ui,
                &Snapshot {
                    app,
                    all,
                    worklist,
                    review,
                    directory_groups,
                    directory_direct,
                    dry_run,
                    dry_run_sha256,
                    export: export.into(),
                },
            )?;
        }
        return Ok(());
    }
    let (snapshot, snapshot_sha256) = if archived {
        let path = ui.prompt("Original private snapshot JSON (Enter to cancel):")?;
        if path.is_empty() {
            return Ok(());
        }
        let pin = ui.prompt("Separately saved snapshot SHA-256 (Enter to cancel):")?;
        if pin.is_empty() {
            return Ok(());
        }
        (Some(path.into()), Some(pin))
    } else {
        (None, None)
    };
    let directory_observed = if compare_directory {
        let path = ui.prompt(
            "Independent directory observations JSON for all original users (Enter to cancel):",
        )?;
        if path.is_empty() {
            return Ok(());
        }
        Some(path.into())
    } else {
        None
    };
    if directory_template
        && !ui.confirm(
            "Include all original application user IDs, including protected users, and tier keys for group snapshots?",
            false,
        )?
    {
        return Ok(());
    }
    let options = Verify {
        app,
        all,
        snapshot,
        snapshot_sha256,
        directory_observed,
        directory_template,
        whole_inventory: compare_directory || directory_template || !dry_run && ui.confirm(if template {
            "Include private IDs and licenses of all original users in the template?"
        } else {
            "Require effective evidence for all original users, including unselected people?"
        }, false)?,
        worklist: ui.prompt(if dry_run { "Private middleware review JSON:" } else { "Manual worklist or middleware review JSON:" })?.into(),
        before: if archived { None } else { Some(ui.prompt(if all {
            "Original roster directory (one PROFILE.csv per selected profile with stable user_id values):"
        } else {
            "Original roster CSV with stable user_id values:"
        })?.into()) },
        template,
        observed: if template || directory_template || dry_run {
            None
        } else {
            Some(ui.prompt(if all {
                "Independent effective license directory (one PROFILE.csv per selected profile):"
            } else {
                "Independent effective license CSV:"
            })?.into())
        },
        dry_run: if dry_run {
            Some(ui.prompt("Complete workflow dry-run JSON:")?.into())
        } else {
            None
        },
        as_of: parse_date(&ui.prompt(if dry_run { "UTC dry-run date YYYY-MM-DD:" } else { "UTC observation date YYYY-MM-DD:" })?)?,
        export: ui.prompt(match (template, all) {
            _ if directory_template => "New private directory observation template (.json, Enter to cancel):",
            (true, true) => "New private template directory (Enter to cancel):",
            (true, false) => "New private template (.csv, Enter to cancel):",
            (false, _) => "New private comparison receipt (.json, Enter to cancel):",
        })?.into(),
    };
    if !options.export.as_os_str().is_empty() && verify(ui, &options)? != ExitCode::SUCCESS {
        writeln!(
            ui.out,
            "Investigate the unresolved records before any further changes."
        )?;
    }
    Ok(())
}

pub(in crate::cli) fn check_directory(dir: &Path, expected: &BTreeSet<String>) -> Result<()> {
    // A final slash or `/.` would otherwise follow a directory symlink.
    let dir: PathBuf = dir.components().collect();
    if !dir.symlink_metadata()?.is_dir() {
        return Err("use a trusted evidence directory, not a symlink".into());
    }
    let mut missing = expected.clone();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            if !entry.file_type()?.is_file() {
                return Err("bundle evidence must use regular CSV files, not links".into());
            }
            if !missing.remove(entry.file_name().to_str().ok_or("invalid CSV filename")?) {
                return Err("unexpected CSV outside the selected bundle".into());
            }
        }
    }
    if !missing.is_empty() {
        return Err("expected exactly one PROFILE.csv for every profile in the bundle".into());
    }
    Ok(())
}

pub(in crate::cli) fn verify(ui: &mut Terminal<'_>, options: &Verify) -> Result<ExitCode> {
    if options.directory_template
        && (!options.all || !options.whole_inventory || options.snapshot.is_none())
    {
        return Err(
            "directory templates require --all, --whole-inventory and a directory snapshot".into(),
        );
    }
    if options.directory_observed.is_some()
        && (!options.all
            || !options.whole_inventory
            || options.snapshot.is_none()
            || options.observed.is_none())
    {
        return Err("directory observations require a whole-inventory directory snapshot and application observations".into());
    }
    let original = read_artifact(&options.worklist, "manual worklist", 64)?;
    let now = today();
    let extent = if options.whole_inventory {
        verification::Coverage::WholeInventory
    } else {
        verification::Coverage::Selection
    };
    if let Some(path) = &options.snapshot {
        let snapshot = verification::Snapshot::parse_pinned(
            &read_artifact(path, "assignment snapshot", 64)?,
            options
                .snapshot_sha256
                .as_deref()
                .ok_or("missing snapshot SHA-256")?,
            &original,
            options.app.as_deref(),
            options.as_of,
            now,
        )?;
        if options.directory_template {
            let template = snapshot.directory_template()?;
            super::write_json(&options.export, &template, Some(16))?;
            writeln!(
                ui.out,
                "Private directory template saved. Replace every null from independent evidence and set complete only after checking everyone. No comparison performed."
            )?;
            return Ok(ExitCode::SUCCESS);
        }
        if options.all {
            options.check_observations(
                &snapshot
                    .profiles()
                    .map(|key| format!("{key}.csv"))
                    .collect(),
            )?;
        }
        if options.template {
            return options.save_templates(ui, &snapshot.templates(extent)?);
        }
        let directory = options
            .directory_observed
            .as_ref()
            .map(|path| read_artifact(path, "directory observations", 16))
            .transpose()?;
        let result = snapshot.compare_with(extent, directory.as_deref(), |key| {
            options.observations(key)
        })?;
        return options.save_comparison(ui, result);
    }
    let saved: Value = serde_json::from_slice(&original).map_err(|_| "invalid manual worklist")?;
    let digest = hex_digest(Sha256::digest(&original));
    if !fresh_export(options.as_of, now) {
        return Err("observations or dry runs must be from today or yesterday UTC".into());
    }
    if let Some(path) = &options.dry_run {
        let key = options
            .app
            .as_deref()
            .ok_or("expected one middleware profile")?;
        if saved["kind"] != middleware::REVIEW {
            return Err("use the original review --middleware export, not a manual bundle".into());
        }
        let (_, evaluation, date) = rebuild_entry(
            key,
            &saved,
            &mut Coverage::default(),
            options.as_of,
            options.before.as_deref(),
        )?;
        if !fresh_export(date, now) {
            return Err("re-audit fresh inventory before comparing a middleware dry run".into());
        }
        let simulation = read_artifact(path, "middleware dry run", 16)?;
        let comparison = middleware::compare_dry_run(&original, &simulation, options.as_of)?;
        let matched = comparison
            .records
            .values()
            .filter(|s| **s == Status::Matches)
            .count();
        let pending = comparison.records.len() - matched;
        let extra = comparison.unexpected.len();
        export_json(
            &options.export,
            &json!({
                "kind":"middleware_dry_run_comparison", "version":1, "profile":key,
                "review_id":evaluation.id, "worklist_sha256":digest,
                "dry_run_sha256":hex_digest(Sha256::digest(simulation)),
                "inventory_date":date.to_string(), "dry_run_date":options.as_of.to_string(),
                "exact_match":comparison.exact_match(), "matched":matched,
                "needs_review":pending, "records":comparison.records,
                "unexpected_effects":comparison.unexpected,
            }),
        )?;
        writeln!(
            ui.out,
            "{matched} matched | {pending} need review | {extra} unexpected effects. Simulation only, not approval or evidence of execution."
        )?;
        return Ok(if comparison.exact_match() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        });
    }
    let entries = verification_entries(options.app.as_deref(), &saved)?;
    let mut coverage = Coverage::default();
    let before = options.before.as_deref().ok_or("missing original roster")?;
    if options.all {
        let expected = entries.keys().map(|key| format!("{key}.csv")).collect();
        check_directory(before, &expected).map_err(|e| format!("original rosters: {e}"))?;
        coverage.originals = entries
            .keys()
            .map(|&key| (key.to_owned(), options.input(before, key)))
            .collect();
        options.check_observations(&expected)?;
    }
    let mut templates = BTreeMap::new();
    let mut receipts = Receipts::new(options.as_of, extent, &digest, None);
    for (key, work) in entries {
        let entry = snapshot::Entry::rebuild(
            key,
            work,
            &mut coverage,
            options.as_of,
            Some(&options.input(before, key)),
        )
        .map_err(|e| format!("profile {key}: {e}"))?;
        if options.template {
            let csv = entry
                .baseline
                .template(options.as_of, extent)
                .map_err(|e| format!("profile {key}: {e}"))?;
            templates.insert(key, csv);
        } else {
            receipts.add(key, &entry, &options.observations(key)?, None)?;
        }
    }
    if options.template {
        options.save_templates(ui, &templates)
    } else {
        options.save_comparison(ui, receipts.finish(options.all)?)
    }
}

impl Verify {
    fn describe_source(&self, ui: &mut Terminal<'_>) -> Result<()> {
        if self.snapshot.is_some() {
            writeln!(
                ui.out,
                "Using the saved assignment snapshot, not current policy or ownership."
            )?;
        }
        Ok(())
    }

    fn save_templates(
        &self,
        ui: &mut Terminal<'_>,
        templates: &BTreeMap<&str, Vec<u8>>,
    ) -> Result<ExitCode> {
        self.describe_source(ui)?;
        save_templates(self, templates)?;
        writeln!(
            ui.out,
            "Private templates saved: {}. Fill email, assigned, access_active and admin from independent evidence. No comparison performed.",
            templates.len()
        )?;
        Ok(ExitCode::SUCCESS)
    }

    fn save_comparison(
        &self,
        ui: &mut Terminal<'_>,
        result: verification::Comparison,
    ) -> Result<ExitCode> {
        let matched = result.matched;
        let pending = result.needs_review;
        self.describe_source(ui)?;
        if self.snapshot.is_some() {
            if self.export.extension().is_none_or(|ext| ext != "json") {
                return Err("use a new .json file for application reports".into());
            }
            let (bytes, pin) = result.export()?;
            write_private_file(&self.export, "comparison receipt", |mut file| {
                file.write_all(&bytes)?;
                file.sync_all()?;
                Ok(())
            })?;
            writeln!(
                ui.out,
                "Keep this digest separately. Receipt SHA-256: {pin}"
            )?;
        } else {
            export_json(&self.export, &result.receipt)?;
        }
        if self.directory_observed.is_some() {
            writeln!(
                ui.out,
                "Compared application access and directory grants together. See the private receipt for each source."
            )?;
        }
        if self.whole_inventory {
            writeln!(
                ui.out,
                "All original assignment records, including unselected users:"
            )?;
        }
        writeln!(
            ui.out,
            "{matched} matched | {pending} need review. Evidence comparison only, not proof of execution or savings."
        )?;
        Ok(if pending == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }

    fn check_observations(&self, expected: &BTreeSet<String>) -> Result<()> {
        if let Some(observed) = &self.observed {
            check_directory(observed, expected).map_err(|e| format!("observations: {e}"))?;
        }
        Ok(())
    }

    fn observations(&self, key: &str) -> std::result::Result<Vec<u8>, String> {
        let path = self.observed.as_deref().ok_or("missing observation path")?;
        fs::read(self.input(path, key))
            .map_err(|_| format!("profile {key}: cannot open effective-access CSV"))
    }

    fn input(&self, path: &Path, key: &str) -> PathBuf {
        if self.all {
            path.join(format!("{key}.csv"))
        } else {
            path.to_owned()
        }
    }
}

fn save_templates(options: &Verify, templates: &BTreeMap<&str, Vec<u8>>) -> Result<()> {
    let save = |path: &Path, csv: &[u8]| {
        write_private_file(path, "observation template", |mut file| {
            file.write_all(csv)?;
            file.sync_all()?;
            Ok(())
        })
    };
    if !options.all {
        if !options.export.extension().is_some_and(|e| e == "csv") {
            return Err("use a new .csv path for the observation template".into());
        }
        return save(
            &options.export,
            templates.values().next().ok_or("missing template")?,
        );
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&options.export)
        .map_err(|e| format!("choose a new private template directory: {e}"))?;
    let mut written = Vec::new();
    for (key, csv) in templates {
        let path = options.export.join(format!("{key}.csv"));
        if let Err(error) = save(&path, csv) {
            for file in written {
                fs::remove_file(file)
                    .map_err(|e| format!("{error}; cannot remove partial template: {e}"))?;
            }
            fs::remove_dir(&options.export)
                .map_err(|e| format!("{error}; cannot remove template directory: {e}"))?;
            return Err(error);
        }
        written.push(path);
    }
    Ok(())
}

fn rebuild_entry(
    key: &str,
    work: &Value,
    coverage: &mut Coverage,
    as_of: Date,
    before: Option<&Path>,
) -> Result<(Profile, Evaluation, Date)> {
    let middleware = work["kind"] == middleware::REVIEW;
    if (!middleware && work["kind"] != "manual_review_only")
        || !(work["version"] == 1 || (!middleware && work["version"] == 2))
        || work["profile"] != key
    {
        return Err("expected a manual worklist for this mapped profile".into());
    }
    let scenario = if middleware {
        work
    } else {
        &work["selected_scenario"]
    };
    let date = parse_date(scenario["as_of"].as_str().ok_or("missing original date")?)?;
    if as_of < date {
        return Err("observations must not predate the inventory".into());
    }
    let items = work["items"].as_array().ok_or("missing selection")?;
    let records = items
        .iter()
        .map(|item| {
            item["record"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid record number")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let profile = load(key)?;
    let policy = profile
        .policy
        .as_ref()
        .ok_or("use provider verification for Figma")?;
    if [
        &policy.email,
        &policy.license,
        &policy.assigned,
        &policy.protected,
    ]
    .into_iter()
    .chain(policy.columns())
    .any(|h| h == "user_id")
    {
        return Err("verification needs a dedicated user_id column".into());
    }
    let before = match before {
        Some(path) => fs::read(path).map_err(|_| "cannot open original roster")?,
        None => snapshot::current_roster(&profile, date, as_of)?,
    };
    coverage.check(key, &profile, profile.account.as_deref(), date, &before)?;
    let mut evaluation = evaluate_bytes(&profile, &before, date, coverage)?;
    let (rebuilt, _) = worklist(
        key,
        &profile,
        date,
        &mut evaluation,
        Selection {
            records: &records,
            disclosure: if work["version"] == 2 {
                Disclosure::Proposals
            } else if items.iter().any(|item| item.get("email").is_some()) {
                Disclosure::Emails
            } else {
                Disclosure::Records
            },
            include_access_loss: !middleware,
            middleware,
        },
    )?;
    if &rebuilt != work {
        return Err("worklist does not match the original profile, evidence and selection".into());
    }
    Ok((profile, evaluation, date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::evidence::access_review_fixture;

    #[test]
    fn guided_quantities_cancel_before_opening_the_audit_or_saving_a_bundle() {
        for end in [
            ":quantities\n\n",
            ":quantities\nreply.json\n\n",
            ":feasible\n\n",
            ":feasible\nreply.json\n\n",
        ] {
            let prompts = format!("audit.json\n{end}");
            let mut input = prompts.as_bytes();
            let mut out = Vec::new();
            let mut ui = Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            };
            decisions::guided(&mut ui, false).unwrap();
            assert!(input.is_empty());
            assert!(!String::from_utf8(out).unwrap().contains("New private"));
        }
    }

    #[test]
    fn guided_provider_review_cancels_before_reading_files_or_exporting_by_default() {
        for option in ["21", "22"] {
            for end in ["\n", "fresh.json\n\n", "fresh.json\npin\nroute.json\n\n"] {
                let prompts = format!(
                    "{option}\nqueue.json\nsnapshot.json\npin\nbefore.csv\nbefore.json\n{end}"
                );
                let mut input = prompts.as_bytes();
                let mut out = Vec::new();
                let mut ui = Terminal {
                    input: Some(&mut input),
                    out: &mut out,
                    color: false,
                };
                guided_verify(&mut ui, Check::Snapshot).unwrap();
                assert!(input.is_empty());
                assert!(
                    String::from_utf8(out)
                        .unwrap()
                        .contains("Fresh pre-change provider")
                );
            }
        }
    }

    #[test]
    fn guided_provider_replay_cancels_before_loading_evidence() {
        for option in ["24", "25"] {
            for (end, prompt) in [
                (
                    "map\npin\nbefore\npin\nafter\n\n",
                    "Post-change provider report SHA-256",
                ),
                (":handoff\n\n", "Independent provider handoff SHA-256"),
                (":handoff\npin\n\n", "Archived Okta or Entra map TOML:"),
            ] {
                let prompts = format!(
                    "{option}\nqueue\nsnapshot\npin\nreceipt\npin\nobserved\ndir\npin\napp\ndir\n{end}"
                );
                let mut input = prompts.as_bytes();
                let mut out = Vec::new();
                let mut ui = Terminal {
                    input: Some(&mut input),
                    out: &mut out,
                    color: false,
                };
                guided_verify(&mut ui, Check::Snapshot).unwrap();
                assert!(input.is_empty());
                assert!(String::from_utf8(out).unwrap().contains(prompt));
            }
        }
    }

    #[test]
    fn guided_portfolio_offers_recent_profiles_and_inboxes_with_figma_preview_only() {
        let sample =
            || toml::from_str::<Profile>(include_str!("../../../examples/custom.toml")).unwrap();
        let mut inbox = sample();
        inbox.csv = None;
        inbox.as_of = None;
        inbox.inbox = Some("delivery".into());
        let mut old = sample();
        old.as_of = Some("2026-12-19".into());
        let profiles = vec![
            ("training".into(), sample()),
            ("sales".into(), inbox),
            ("old".into(), old),
            ("design".into(), toml::from_str("version=1\napplication='figma'\nworkspace='east'\nconfig='seatwise.toml'\ninbox='delivery'").unwrap()),
        ];
        let mut input = &b"old\nsales, sales\ntraining, sales, design\n"[..];
        let mut out = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        let keys = choose_profiles(&mut ui, profiles, jiff::civil::date(2026, 12, 21)).unwrap();
        assert_eq!(keys, ["training", "sales", "design"]);
        let screen = String::from_utf8(out).unwrap();
        assert_eq!(screen.matches("Choose distinct").count(), 2);
        assert!(!screen.contains("old") && screen.contains("design"));
        assert!(screen.contains("entire preview read-only"));
    }

    #[test]
    fn guided_selection_rejects_duplicates_and_defaults_to_no_access_loss() {
        let rows = access_review_fixture();
        let mut input = &b"3\n2,2\n2\n\n2\ny\n"[..];
        let mut out = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        assert_eq!(select(&mut ui, &rows, 1).unwrap(), None);
        assert_eq!(select(&mut ui, &rows, 1).unwrap(), Some((vec![2], true)));
        let screen = String::from_utf8(out).unwrap();
        assert_eq!(screen.matches("Choose distinct").count(), 2);
        assert!(!screen.contains('@') && !screen.contains("2024-"));
    }
}
