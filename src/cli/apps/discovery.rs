//! Offline application and task selection for interactive sessions.

use std::path::PathBuf;

use clap::ValueEnum;
use serde_json::json;

use super::{
    CATALOG, CheckCollector, CompareConnector, Profile, Result, Terminal, load, matches_query,
    parse_date, prompt_evidence_date, prompt_file, roster_key, show_source,
};
use crate::apps::{
    Application, Collection, ConnectorComparison, EvidenceDate, NativeReport, PlanAssessment,
    PlanFeature, Source, SourceKind, collector, find, grants::schema, graph,
};

// Keep the short menu labels separate from the hints shown in search results.
type Task = (&'static str, &'static str, &'static str);
const START: &[Task] = &[
    (
        "1",
        "Connect an application",
        "Add a profile, choose a Figma policy with :file or :new, or map a custom CSV with :csv",
    ),
    (
        "0",
        "Browse applications and compare plans",
        "Search the catalog and preview capabilities, :filters for readers, reports or downgrades",
    ),
];
const DEMO: &[Task] = &[(
    "32",
    "Try a sample audit and compare renewal costs",
    "Offline demo with fictional data",
)];
const COMMON: &[Task] = &[
    (
        "13",
        "Prepare, import or fetch activity evidence",
        "Roster templates, API reads, :formats, :collector, :verify a saved CSV or :use a first inventory",
    ),
    (
        "2",
        "Audit one profile",
        "Search saved subscriptions, audit Figma People or mapped CSVs, :use a first CSV or :prepare to import evidence",
    ),
    ("3", "Audit all applications", "Portfolio summary"),
    (
        "33",
        "Compare licenses and costs by application",
        "Portfolio savings forecast",
    ),
    (
        "4",
        "Review recommendations",
        "Save audit records or prepare a manual worklist",
    ),
    (
        "23",
        "Investigate manual reviews without emails",
        "Follow up on missing evidence",
    ),
    (
        "5",
        "View contract terms",
        "Check pricing, missing rates, purchased seats, commitments and renewal deadlines",
    ),
    (
        "6",
        "Review renewal deadlines",
        "Calendar, notice periods, :pin or :check renewal settings, or :outlook from a saved audit",
    ),
    (
        "7",
        "Export executive report",
        "Portfolio summary in HTML, CSV or JSON, :apps to omit local names",
    ),
    (
        "10",
        "Edit subscription settings",
        "Change inventory, policy, owner or pricing, including local Figma billing",
    ),
];
const EVIDENCE: &[Task] = &[
    (
        "9",
        "Check profile settings",
        "See eligible sources and CSV columns",
    ),
    (
        "29",
        "Deliver a completed inventory to a saved inbox",
        "Dated CSV delivery, trusted counts and roster pins",
    ),
    (
        "28",
        "Check all scheduled audit inputs",
        "Diagnose portfolio readiness",
    ),
    (
        "20",
        "Compare inventory and assignment owners",
        "Check grants or collect direct Okta and Entra assignments",
    ),
    (
        "21",
        "Prepare assignment evidence templates or check an export",
        "Grant CSVs (:check, :compare, :history across days) or Okta/Entra JSON (:provider same day, :drift across days)",
    ),
    (
        "31",
        "Compare connector outputs",
        "Collector, native report or saved API results (:pin or :check; :freeze or :replay for exact comparisons)",
    ),
    (
        "30",
        "Analyze JetBrains License Vault usage",
        "Concurrent licenses",
    ),
];
const REVIEW: &[Task] = &[
    (
        "14",
        "Review proposals across profiles",
        "Portfolio decisions, manual worklists and :html selection forecasts",
    ),
    (
        "24",
        "Prepare or check external review decisions",
        "Preview renewal savings with :apps, :html, :outlook, :quantities or :feasible",
    ),
    (
        "26",
        "Prepare one team's sheet or combine team responses",
        "Split external decisions by subscription",
    ),
    (
        "25",
        "Record pending decisions or check a reply offline",
        "Edit a review sheet",
    ),
    (
        "27",
        "Save or verify a pre-change assignment snapshot",
        "Provider routing, group overlap, direct grants and receipt replay (:handoff for provider pins)",
    ),
    (
        "34",
        "Check a Figma batch or record independent observations",
        "Replay an execution receipt, compare seats and roles or check a pilot move",
    ),
    (
        "22",
        "Compare a middleware dry run",
        "Check simulated results",
    ),
    (
        "35",
        "Preview a local middleware submission",
        "Review an approved queue request before sending",
    ),
    (
        "15",
        "Prepare blank verification templates",
        "Collect independent observations",
    ),
    (
        "11",
        "Verify a manual worklist",
        "Compare effective licenses",
    ),
];
const FINANCE: &[Task] = &[
    (
        "37",
        "Compare contract offers",
        "Copy pricing or compare peak charges, unchanged assignments, proposals or accepted decisions",
    ),
    (
        "36",
        "Compare device, workforce and credit contracts",
        "Capacity statements or :history across dates",
    ),
    (
        "8",
        "Compare audit history",
        "Portfolio summaries, :apps by application or :html for a grouped dashboard",
    ),
    (
        "12",
        "Estimate peak-seat overages",
        "Prepaid true-up statements; compare rates in task 37",
    ),
    ("16", "Reconcile paid invoices", "Check realized savings"),
    (
        "17",
        "Create or edit a shared agreement",
        "Preview invoice costs, pooled seats, spending minimums and fees",
    ),
    (
        "18",
        "Change agreement members or split an invoice",
        "Compare costs across shared and separate subscriptions",
    ),
    (
        "19",
        "Save a billing scope for past invoices",
        "Historical reconciliation",
    ),
];
const HOME: Task = (
    ":home",
    "Create or open Seatwise Workspace in your home folder",
    "Switch to the installer's workspace after confirmation",
);
const SHORTCUTS: &[Task] = &[
    HOME,
    (":list", "List saved profiles", "Find subscription keys"),
    (
        ":setup",
        "Plan evidence collection",
        "See per-profile CSV and API options",
    ),
    (
        ":days",
        "Plan scheduled collection",
        "Check compatible UTC dates",
    ),
    (
        ":refresh",
        "Refresh the overview",
        "Reload profiles and local evidence",
    ),
];
const TASKS: &[&[Task]] = &[START, DEMO, COMMON, EVIDENCE, REVIEW, FINANCE, SHORTCUTS];

fn tasks(ui: &mut Terminal<'_>, items: &[Task]) -> Result<()> {
    for (key, label, _) in items {
        writeln!(ui.out, " {key:>2}  {label}")?;
    }
    Ok(())
}

fn find_tasks(ui: &mut Terminal<'_>, query: &str) -> Result<()> {
    let query = query.to_ascii_lowercase();
    let mut found = false;
    for &(key, label, hint) in TASKS.iter().copied().flatten() {
        let text = format!("{label} {hint}").to_ascii_lowercase();
        if query
            .split_whitespace()
            .all(|word| key == word || text.contains(word))
        {
            writeln!(ui.out, " {key:>2}  {label}\n     {hint}")?;
            found = true;
        }
    }
    if !found {
        writeln!(
            ui.out,
            "No matching tasks. Try fewer words or use 0 to find an application."
        )?;
    }
    Ok(())
}

pub(super) fn home_choice(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<String> {
    ui.step("\nWhat would you like to do?")?;
    tasks(ui, START)?;
    if entries.is_empty() {
        tasks(ui, DEMO)?;
        tasks(ui, &[HOME])?;
    } else {
        tasks(ui, COMMON)?;
        writeln!(ui.out, " Workspace: :list, :setup, :days, :refresh, :home")?;
    }
    loop {
        let choice = ui.prompt(if entries.is_empty() {
            "Number, ? for all tasks, ?words to search, + to add, Enter to quit:"
        } else {
            "Number or profile key, ? for all tasks, ?words to search, Enter to quit:"
        })?;
        match choice.as_str() {
            "?" => {
                ui.step("\nApplications and audits")?;
                tasks(ui, START)?;
                tasks(ui, DEMO)?;
                tasks(ui, COMMON)?;
                ui.step("\nEvidence and settings")?;
                tasks(ui, EVIDENCE)?;
                ui.step("Review and verification")?;
                tasks(ui, REVIEW)?;
                ui.step("Contracts and history")?;
                tasks(ui, FINANCE)?;
                ui.step("Workspace shortcuts")?;
                tasks(ui, SHORTCUTS)?;
            }
            _ if choice.starts_with('?') => find_tasks(ui, &choice[1..])?,
            "" | "+" => return Ok(choice),
            _ if TASKS
                .iter()
                .copied()
                .flatten()
                .any(|(key, _, _)| *key == choice)
                || entries.iter().any(|(key, _)| *key == choice) =>
            {
                return Ok(choice);
            }
            _ => writeln!(ui.out, "Choose a task number or a saved profile key.")?,
        }
    }
}

pub(super) fn collector_formats(ui: &mut Terminal<'_>, json: bool) -> Result<()> {
    if json {
        writeln!(ui.out, "{}", collector::formats_json())?;
        return Ok(());
    }
    writeln!(ui.out, "External activity CSVs | Fixed columns in order")?;
    for layout in collector::formats() {
        writeln!(
            ui.out,
            "  {}: {}",
            layout.format,
            layout.fixed_columns.join(",")
        )?;
        if let Some(spec) = layout.specification {
            writeln!(
                ui.out,
                "    {}: lowercase SHA-256 of the original {} v{} JSON bytes. Dates for unrelated tiers are rejected.",
                spec.sha256_column, spec.kind, spec.version
            )?;
        } else {
            writeln!(ui.out, "    No tier mapping check.")?;
        }
    }
    writeln!(
        ui.out,
        "Append ordinary dates in policy order, then distinct premium and bundled columns sorted together.\n\
         Keep one row per user_id and license. Use UTC YYYY-MM-DD; leave unknown or unrelated dates blank.\n\
         Repeat the same scope, as_of date and period (continuous days through as_of) on every row.\n\
         Use `seatwise app check PROFILE --json` for eligible sources and exact collector_columns.\n\
         Use `seatwise app check-collector --help` to check a signals-v2 request or response."
    )?;
    Ok(())
}

pub(super) fn check_collector(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step("Use both original exports and independently confirmed digests. Enter cancels.")?;
    let prompts = [
        "Collector specification JSON:",
        "Specification SHA-256:",
        "Original blank signals-v2 CSV:",
        "Blank template SHA-256:",
        "Completed signals-v2 CSV or :request to check the blank request only:",
        "Agreed UTC inventory date (YYYY-MM-DD):",
        "Agreed coverage in days:",
    ];
    let mut answers = prompts.map(|_| String::new());
    for (prompt, value) in prompts.into_iter().zip(&mut answers) {
        *value = ui.prompt(prompt)?;
        if value.is_empty() {
            return Ok(());
        }
    }
    let [
        spec,
        spec_sha256,
        template,
        template_sha256,
        report,
        date,
        period,
    ] = answers;
    CheckCollector {
        spec: spec.into(),
        spec_sha256,
        template: template.into(),
        template_sha256,
        request_only: report == ":request",
        report: (report != ":request").then(|| report.into()),
        as_of: parse_date(&date)?,
        period: period.parse().map_err(|_| "enter coverage in whole days")?,
        json: false,
    }
    .run(ui)
}

pub(super) fn compare_connector(
    ui: &mut Terminal<'_>,
    entries: &[(String, Profile)],
) -> Result<()> {
    let Some(key) = eligible_profile(
        ui,
        entries,
        &[],
        |p| p.policy.is_some(),
        "No mapped profiles. Connect a mapped application with task 1.",
    )?
    else {
        return Ok(());
    };
    let profile = load(&key)?;
    if let Some(args) = comparison(ui, key, &profile)? {
        super::check_collection_profile(Some(&profile), &load(&args.profile)?)?;
        if args.run(ui, &profile)? == std::process::ExitCode::SUCCESS {
            writeln!(
                ui.out,
                "Normalized outputs match. Check source coverage separately."
            )?;
        } else {
            writeln!(
                ui.out,
                "Outputs differ. Investigate before switching connectors."
            )?;
        }
    }
    Ok(())
}

fn prompt_export(ui: &mut Terminal<'_>, prompt: &str, folder: bool) -> Result<Option<PathBuf>> {
    if !folder {
        return prompt_file(ui, prompt, None);
    }
    loop {
        let answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
        let path: PathBuf = std::path::Path::new(&answer).components().collect();
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => return Ok(Some(path)),
            Err(e)
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Err(format!("cannot inspect export folder: {e}").into());
            }
            _ => writeln!(
                ui.out,
                "Choose an existing export folder, not a file or link."
            )?,
        }
    }
}

fn comparison(
    ui: &mut Terminal<'_>,
    key: String,
    profile: &Profile,
) -> Result<Option<CompareConnector>> {
    if profile.policy.is_none() {
        writeln!(ui.out, "Use a mapped profile, not a Figma People export.")?;
        return Ok(None);
    }
    let sources = profile.comparison_sources()?;
    let mut options: Vec<_> = sources
        .iter()
        .filter(|s| matches!(s.kind, SourceKind::Collector | SourceKind::Native(_)))
        .map(|s| (roster_key(s.kind), super::source_label(s.kind)))
        .collect();
    let suite = sources.iter().find(|s| !s.graph_usage_periods.is_empty());
    if suite.is_some() {
        options.push((
            graph::SUITE_USAGE,
            "Microsoft 365 Graph activity CSVs against one license export",
        ));
    }
    if profile.account.is_some() {
        options.push((
            schema::BOUND_FLAT.key,
            "Bound grants with stable application user IDs",
        ));
    }
    if matches!(profile.grants, Some(super::GrantSource::Directory { .. })) {
        options.push((
            schema::DIRECTORY,
            "Directory grants and effective memberships",
        ));
    }
    if let Some(s) = sources
        .iter()
        .find(|s| s.kind == SourceKind::BoundCollector)
    {
        options.push((roster_key(s.kind), super::source_label(s.kind)));
        if sources.iter().any(|s| s.kind == SourceKind::Collector) {
            options.push((
                collector::UPGRADE,
                "Collector upgrade: signals-v1 reference and signals-v2 candidate",
            ));
        }
    }
    if sources.iter().any(|s| s.kind == SourceKind::Api) {
        options.push((
            roster_key(SourceKind::Api),
            "Saved app fetch CSVs (offline, no vendor connection)",
        ));
    }
    let reader_reference = Source::reader_reference(&sources);
    if reader_reference.is_some() {
        options.push((
            ConnectorComparison::NATIVE_TO_API,
            "Native report vs saved app fetch CSV (offline)",
        ));
    }
    if options.is_empty() {
        writeln!(
            ui.out,
            "No compatible file comparisons. Check the profile's mapping and account."
        )?;
        return Ok(None);
    }
    ui.step("Compare two exports from the same snapshot. No files or licenses will change.")?;
    for (index, (_, label)) in options.iter().enumerate() {
        writeln!(ui.out, "{}  {label}", index + 1)?;
    }
    let mut show_reference_pin = false;
    let mut expect_reference_pin = None;
    let mut show_comparison_pin = false;
    let mut expect_comparison_pin = None;
    let format = loop {
        let pinned = show_reference_pin
            || expect_reference_pin.is_some()
            || show_comparison_pin
            || expect_comparison_pin.is_some();
        let choice = ui.prompt(if pinned {
            "Source number (Enter to cancel):"
        } else {
            "Reference only: :pin to capture, :check to verify.\nBoth exports and findings: :freeze to capture, :replay to verify.\nSource number or command (Enter to cancel):"
        })?;
        if choice.is_empty() {
            return Ok(None);
        }
        if !pinned && matches!(choice.as_str(), ":pin" | ":freeze") {
            show_reference_pin = choice == ":pin";
            show_comparison_pin = choice == ":freeze";
            continue;
        }
        if !pinned && matches!(choice.as_str(), ":check" | ":replay") {
            let pin = ui.prompt(if choice == ":check" {
                "Previously reviewed reference SHA-256 (Enter to cancel):"
            } else {
                "Previously reviewed comparison SHA-256 (Enter to cancel):"
            })?;
            if pin.is_empty() {
                return Ok(None);
            }
            if choice == ":check" {
                expect_reference_pin = Some(pin);
            } else {
                expect_comparison_pin = Some(pin);
            }
            continue;
        }
        if let Some(&(format, _)) = choice
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| options.get(n))
        {
            break format;
        }
        writeln!(ui.out, "Choose an available connector source number.")?;
    };
    let folders = format == schema::DIRECTORY;
    let graph_usage = format == graph::SUITE_USAGE;
    let native_to_api = format == ConnectorComparison::NATIVE_TO_API;
    let source = if native_to_api {
        reader_reference
    } else if graph_usage {
        suite
    } else if format == collector::UPGRADE {
        sources
            .iter()
            .find(|s| s.kind == SourceKind::BoundCollector)
    } else {
        sources.iter().find(|s| roster_key(s.kind) == format)
    };
    let report = if let Some(reader) = source.filter(|s| s.kind == SourceKind::Api) {
        writeln!(
            ui.out,
            "Use the original input roster and both saved reader outputs, not vendor reports."
        )?;
        super::show_source_fields(ui, reader)?;
        None
    } else if let Some(source) = source {
        let prompt = if native_to_api {
            show_reader_reference(ui, source)?;
            "Continuous days covered by the native report (Enter to cancel):"
        } else {
            show_source(ui, source)?;
            "Continuous days covered by both reports (Enter to cancel):"
        };
        Some((source, prompt))
    } else {
        if folders {
            let files = profile
                .directory_inputs()?
                .into_iter()
                .map(|file| format!("{}.csv", file.key))
                .collect::<Vec<_>>();
            writeln!(
                ui.out,
                "Each folder must contain only: {}",
                files.join(", ")
            )?;
            writeln!(
                ui.out,
                "Include authority_id and directory_user_id on the roster."
            )?;
        } else {
            writeln!(
                ui.out,
                "Include account and user_id on the roster. Use complete bound-flat exports."
            )?;
        }
        None
    };
    // Saved reader exports need not satisfy today's live collection window.
    let (period, as_of) = loop {
        let (period, rule) = if let Some((source, prompt)) = report {
            let days = if native_to_api {
                prompt_reader_period(ui, prompt, source)?
            } else {
                super::prompt_period(ui, prompt, source, graph_usage)?
            };
            let Some(days) = days else {
                return Ok(None);
            };
            (Some(days), source.date)
        } else {
            (None, EvidenceDate::Export)
        };
        let Some(date) = prompt_evidence_date(ui, rule, "UTC roster date matching both sources")?
        else {
            return Ok(None);
        };
        if let (Some(SourceKind::Native(native)), Some(days)) = (source.map(|s| s.kind), period) {
            if let Err(message) = native.check_window(date, days) {
                writeln!(ui.out, "{message}. Check both the date and coverage.")?;
                continue;
            }
        }
        break (period, date);
    };
    let Some(roster) = prompt_file(ui, "Trusted roster CSV (Enter to cancel):", None)? else {
        return Ok(None);
    };
    let licenses = if graph_usage {
        let Some(path) = prompt_file(
            ui,
            "Shared Microsoft 365 licensing JSON (Enter to cancel):",
            None,
        )?
        else {
            return Ok(None);
        };
        Some(path)
    } else {
        None
    };
    let (reference_kind, candidate_kind) = if folders {
        ("folder", "folder")
    } else if graph_usage {
        ("Graph CSV", "Graph CSV")
    } else if native_to_api {
        ("native report", "app fetch CSV")
    } else if format == roster_key(SourceKind::Api) {
        ("app fetch CSV", "app fetch CSV")
    } else {
        ("file", "file")
    };
    let Some(reference) = prompt_export(
        ui,
        &format!("Independently checked reference {reference_kind} (Enter to cancel):"),
        folders,
    )?
    else {
        return Ok(None);
    };
    let prompt = format!("Separate candidate {candidate_kind} (Enter to cancel):");
    let candidate = loop {
        let Some(path) = prompt_export(ui, &prompt, folders)? else {
            return Ok(None);
        };
        if path.canonicalize()? != reference.canonicalize()? {
            break path;
        }
        writeln!(ui.out, "Choose a candidate separate from the reference.")?;
    };
    Ok(Some(CompareConnector {
        profile: key,
        format: format.into(),
        period,
        as_of,
        roster,
        licenses,
        reference,
        candidate,
        show_reference_pin,
        expect_reference_pin,
        show_comparison_pin,
        expect_comparison_pin,
        reader_coverage: false,
        json: false,
    }))
}

fn source_label(app: &Application) -> &'static str {
    match app.collection {
        Collection::People => "Figma People CSV",
        Collection::Mapped if app.id == "jetbrains" => "Named licenses / Vault usage",
        Collection::Capacity => "Aggregate quantities only",
        Collection::Mapped if app.id == "custom" => "Your CSV and rules",
        Collection::Mapped if app.has_reader() => "CSV / report / optional API",
        Collection::Mapped if app.plans().any(|p| p.capabilities.native_format.is_some()) => {
            "CSV / report import"
        }
        Collection::Mapped => "Mapped CSV",
        _ => "CSV / optional API",
    }
}

const PAGE: usize = 8;

pub(super) fn profile(
    ui: &mut Terminal<'_>,
    entries: &[(String, Profile)],
    shortcuts: &[(&str, &str)],
) -> Result<Option<String>> {
    eligible_profile(
        ui,
        entries,
        shortcuts,
        |_| true,
        "No saved profiles. Choose 1 at home to connect an application.",
    )
}

pub(super) fn eligible_profile(
    ui: &mut Terminal<'_>,
    entries: &[(String, Profile)],
    shortcuts: &[(&str, &str)],
    eligible: impl Fn(&Profile) -> bool,
    empty: &str,
) -> Result<Option<String>> {
    let entries: Vec<_> = entries.iter().filter(|(_, p)| eligible(p)).collect();
    if entries.is_empty() {
        writeln!(ui.out, "{empty}")?;
        if shortcuts.is_empty() {
            return Ok(None);
        }
    }
    let mut query = String::new();
    let mut start = 0;
    loop {
        let matches: Vec<_> = entries
            .iter()
            .copied()
            .filter(|(key, profile)| {
                query.split_whitespace().all(|word| {
                    key.contains(word)
                        || profile.workspace.contains(word)
                        || find(&profile.application).is_some_and(|app| matches_query(app, word))
                })
            })
            .collect();
        let end = (start + PAGE).min(matches.len());
        if !matches.is_empty() {
            ui.step(&format!(
                "Saved profiles {}-{} of {} | Key | Application | Workspace | Inventory",
                start + 1,
                end,
                matches.len()
            ))?;
            for (index, (key, profile)) in matches[start..end].iter().enumerate() {
                let name = find(&profile.application)
                    .ok_or("unknown application")?
                    .name;
                let source = profile.inventory_source().unwrap_or("not set");
                writeln!(
                    ui.out,
                    "{:>3}  {key} | {name} | {} | {source}",
                    start + index + 1,
                    profile.workspace
                )?;
            }
            if end < matches.len() {
                writeln!(ui.out, "  :n  Next page")?;
            }
            if start > 0 {
                writeln!(ui.out, "  :p  Previous page")?;
            }
        } else if !entries.is_empty() {
            writeln!(ui.out, "No matching profiles. Try ? to clear the search.")?;
        }
        for (key, label) in shortcuts {
            writeln!(ui.out, "  {key}  {label}")?;
        }
        let choice = ui.prompt(if entries.is_empty() {
            "Shortcut above or Enter to cancel:"
        } else {
            "Number or profile key, ?words to filter, ? to reset, Enter to cancel:"
        })?;
        match choice.as_str() {
            "" => return Ok(None),
            ":n" if end < matches.len() => start = end,
            ":p" if start > 0 => start -= PAGE,
            _ if choice.starts_with('?') => {
                query = choice[1..].to_ascii_lowercase();
                start = 0;
            }
            _ if shortcuts.iter().any(|(key, _)| *key == choice)
                || matches.iter().any(|(key, _)| *key == choice) =>
            {
                return Ok(Some(choice));
            }
            _ => {
                if let Ok(n) = choice.parse::<usize>() {
                    if n > start && n <= end {
                        return Ok(Some(matches[n - 1].0.clone()));
                    }
                }
                if entries.is_empty() {
                    writeln!(ui.out, "Choose a listed shortcut or press Enter.")?;
                } else {
                    writeln!(
                        ui.out,
                        "Choose a displayed number or a matching profile key."
                    )?;
                }
            }
        }
    }
}

fn search(
    query: &str,
    plan: Option<&str>,
    features: &[PlanFeature],
) -> Vec<(&'static Application, Vec<PlanAssessment>)> {
    let mut matches: Vec<_> = CATALOG
        .iter()
        .filter(|app| matches_query(app, query))
        .filter_map(|app| {
            if features.is_empty() {
                return Some((app, Vec::new()));
            }
            let rows: Vec<_> = app
                .matching_plans(features)
                .filter(|row| plan.is_none_or(|key| key == row.plan))
                .collect();
            (!rows.is_empty()).then_some((app, rows))
        })
        .collect();
    matches.sort_by_cached_key(|(app, _)| (app.id != query, app.name.to_ascii_lowercase()));
    matches
}

pub(super) fn filtered_catalog(
    ui: &mut Terminal<'_>,
    query: &str,
    plan: Option<&str>,
    features: &[PlanFeature],
    json: bool,
) -> Result<()> {
    let matches = search(&query.to_ascii_lowercase(), plan, features);
    if matches.is_empty() {
        return Err("no matching application plan; check the key and required features".into());
    }
    if json {
        let rows: Vec<_> = matches
            .iter()
            .flat_map(|(app, plans)| {
                plans.iter().map(|row| {
                    json!({"application":super::plan_metadata(app, row.plan), "plan":row.plan,
                       "capabilities":row.capabilities, "provisioning":row.provisioning})
                })
            })
            .collect();
        let report = json!({"kind":"catalog_matches", "version":1,
            "catalog_version":crate::apps::CATALOG_VERSION, "with":features, "matches":rows});
        writeln!(ui.out, "{report}")?;
        return Ok(());
    }
    for (app, plans) in matches {
        for row in plans {
            let c = row.capabilities;
            write!(ui.out, "{} / {}", app.id, row.plan)?;
            if row.plan == "unknown" {
                write!(ui.out, " (no listed edition)")?;
            }
            if let Some(meter) = c.capacity {
                write!(ui.out, " | {}", super::capacity::requirements(meter))?;
            }
            if app.collection == Collection::People
                && c.inventory == crate::apps::Support::Supported
            {
                write!(ui.out, " | People CSV | Figma seat review")?;
            }
            if let Some(command) = c.inventory_reader {
                write!(ui.out, " | inventory: app {command}")?;
            }
            if let Some(signal) = c.api_signal {
                write!(ui.out, " | app fetch: {signal}")?;
            }
            if let (Some(format), Some(dates)) = (c.native_format, &c.native_activity) {
                write!(
                    ui.out,
                    " | {}: {}",
                    format.key(),
                    super::supplied_dates(dates)
                )?;
            }
            if let Some(policy) = c.manual_policy {
                for (from, to) in policy.named_downgrades() {
                    write!(ui.out, " | review: {from} -> {to}")?;
                }
            }
            writeln!(ui.out)?;
        }
    }
    writeln!(
        ui.out,
        "Check prerequisites with `seatwise app plans APPLICATION --plan PLAN`."
    )?;
    if features.contains(&PlanFeature::Reader)
        && (features.contains(&PlanFeature::Report)
            || features.contains(&PlanFeature::ActivityReport))
    {
        writeln!(
            ui.out,
            "Reports and readers may not be comparable. Check `app check PROFILE` after setup."
        )?;
    }
    writeln!(
        ui.out,
        "Confirm permissions and coverage separately. No changes authorized."
    )?;
    Ok(())
}

fn show_filters(ui: &mut Terminal<'_>) -> Result<()> {
    writeln!(
        ui.out,
        "Start with :reader or combine filters, e.g. :reader,downgrade zoom"
    )?;
    for value in PlanFeature::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
    {
        if let Some(help) = value.get_help() {
            writeln!(ui.out, "  :{:<18} {help}", value.get_name())?;
        }
    }
    Ok(())
}

pub(super) fn application(ui: &mut Terminal<'_>) -> Result<Option<&'static Application>> {
    loop {
        let input = ui
            .prompt("Search by name, key or category (Enter for all, :filters for capabilities):")?
            .to_ascii_lowercase();
        let (features, query) = if let Some(filter) = input.strip_prefix(':') {
            let (keys, query) = filter.split_once(' ').unwrap_or((filter, ""));
            let parsed: std::result::Result<Vec<_>, _> = keys
                .split(',')
                .map(|s| PlanFeature::from_str(s, false))
                .collect();
            let Ok(features) = parsed else {
                if keys != "filters" {
                    writeln!(ui.out, "Unknown filter. Use the following names:")?;
                }
                show_filters(ui)?;
                continue;
            };
            (features, query.trim())
        } else {
            (Vec::new(), input.as_str())
        };
        let matches = search(query, None, &features);
        let mut start = 0;
        loop {
            let end = (start + PAGE).min(matches.len());
            if matches.is_empty() && !features.is_empty() {
                writeln!(ui.out, "No matching plan. Use / to change the search.")?;
            } else if matches.is_empty() {
                writeln!(
                    ui.out,
                    "No matches. Search again or enter custom to map your own CSV."
                )?;
            } else {
                ui.step(&format!(
                    "Applications {}-{} of {} | Sources depend on the plan",
                    start + 1,
                    end,
                    matches.len()
                ))?;
                for (i, (app, plans)) in matches[start..end].iter().enumerate() {
                    write!(
                        ui.out,
                        "{:>3}  {:26} {:24} ",
                        start + i + 1,
                        app.name,
                        app.id
                    )?;
                    if features.is_empty() {
                        writeln!(ui.out, "{}", source_label(app))?;
                    } else {
                        let keys = plans.iter().map(|row| row.plan).collect::<Vec<_>>();
                        writeln!(ui.out, "Matches: {}", keys.join(", "))?;
                    }
                }
                if !features.is_empty() {
                    writeln!(
                        ui.out,
                        "Search does not select a plan. Verify your edition separately."
                    )?;
                }
            }
            if end < matches.len() || start > 0 {
                let navigation = match (end < matches.len(), start > 0) {
                    (true, true) => "[n] Next  [p] Previous",
                    (true, false) => "[n] Next",
                    _ => "[p] Previous",
                };
                writeln!(ui.out, "  {navigation}")?;
            }

            let input = ui
                .prompt("Number or key, / to search again, Enter to cancel:")?
                .to_ascii_lowercase();
            match input.as_str() {
                "" => return Ok(None),
                "/" => break,
                "n" if end < matches.len() => start = end,
                "p" if start > 0 => start -= PAGE,
                "custom" if matches.is_empty() && features.is_empty() => return Ok(find("custom")),
                _ => {
                    if let Some((app, _)) = matches.iter().find(|(app, _)| app.id == input) {
                        return Ok(Some(app));
                    }
                    if let Ok(n) = input.parse::<usize>() {
                        if n > start && n <= end {
                            return Ok(Some(matches[n - 1].0));
                        }
                    }
                    writeln!(
                        ui.out,
                        "Choose a displayed number or a matching application key."
                    )?;
                }
            }
        }
    }
}

pub(super) fn prompt_reader_period(
    ui: &mut Terminal<'_>,
    prompt: &str,
    source: &Source<'_>,
) -> Result<Option<u32>> {
    while let Some(days) = super::prompt_period(ui, prompt, source, false)? {
        match source.check_reader_period(days) {
            Ok(()) => return Ok(Some(days)),
            Err(reason) => writeln!(ui.out, "{reason}.")?,
        }
    }
    Ok(None)
}

pub(super) fn show_reader_reference(ui: &mut Terminal<'_>, source: &Source<'_>) -> Result<()> {
    writeln!(
        ui.out,
        "Use the same {} roster for both sources. Supply the original report, not a joined CSV.",
        roster_key(source.kind)
    )?;
    super::show_source_fields(ui, source)?;
    match source.kind {
        SourceKind::Native(NativeReport::Claude) => {
            writeln!(
                ui.out,
                "For reader comparisons use exactly 180 completed UTC days."
            )?;
        }
        SourceKind::Native(NativeReport::GithubCopilot) => {
            writeln!(ui.out, "Every pending_cancellation must be false.")?;
        }
        SourceKind::Native(NativeReport::GoogleWorkspace) => {
            writeln!(
                ui.out,
                "For this comparison omit service_events. The reader supplies only last_login."
            )?;
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(answers: &str) -> (Option<&'static str>, String) {
        let mut screen = Vec::new();
        let app = application(&mut Terminal {
            input: Some(&mut answers.as_bytes()),
            out: &mut screen,
            color: false,
        })
        .unwrap();
        (app.map(|a| a.id), String::from_utf8(screen).unwrap())
    }

    #[test]
    fn picker_retries_off_page_numbers_and_resets_the_selection_after_search() {
        let (id, screen) = pick("\nn\n1\np\n/\nZoOm\n2\n");
        assert_eq!(id, Some("zoominfo"));
        assert!(screen.contains("Applications 9-16"));
        assert!(screen.contains("Choose a displayed number"));
        assert!(screen.contains("Applications 1-2 of 2"));
        assert!(screen.contains("CSV / optional API"));
        assert_eq!(pick("Communication\nsLaCk\n").0, Some("slack"));
    }

    #[test]
    fn empty_search_and_capacity_results_do_not_implicitly_select_a_product() {
        let (id, screen) = pick("absent application\n1\n/\nJamf\n\n");
        assert_eq!(id, None);
        assert!(screen.contains("No matches") && screen.contains("Aggregate quantities only"));
        assert_eq!(pick("absent application\ncustom\n").0, Some("custom"));
    }

    #[test]
    fn capability_search_keeps_selection_explicit_and_retries_without_silently_dropping_filters() {
        let (id, screen) = pick(
            ":filters\n:reader,typo\n:reader,downgrade claude\ncustom\n/\n:READER,downgrade zoom\nzoominfo\n1\n",
        );
        assert_eq!(id, Some("zoom"));
        assert!(screen.contains(":activity-report") && screen.contains("Unknown filter"));
        assert!(screen.contains("No matching plan"));
        assert!(
            screen.contains("Matches: pro-workplace, business-workplace, enterprise-workplace")
        );
        assert!(!screen.contains("ZoomInfo"));
        assert_eq!(pick(":inventory-reader\n\n").0, None);
    }

    #[test]
    fn profile_picker_filters_across_fields_and_only_accepts_visible_numbers() {
        let entries = ["a", "b", "c", "d", "e", "f", "n", "p", "west"].map(|key| {
            let text = format!(
                "version=1\napplication='figma'\nworkspace='studio-{key}'\n\
                 config='private.toml'\ninbox='sensitive-path'\n"
            );
            (key.to_owned(), Profile::parse(key, &text).unwrap())
        });
        let mut answers =
            &b"9\n:n\n1\n?private\n?STUDIO west FiGma\na\n1\n:n\n:p\nn\n?west\n\n"[..];
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut answers),
            out: &mut screen,
            color: false,
        };
        assert_eq!(
            profile(&mut ui, &entries, &[]).unwrap().as_deref(),
            Some("west")
        );
        assert_eq!(
            profile(&mut ui, &entries, &[]).unwrap().as_deref(),
            Some("n")
        );
        assert!(profile(&mut ui, &entries, &[]).unwrap().is_none());
        let screen = String::from_utf8(screen).unwrap();
        assert!(screen.contains("Saved profiles 9-9 of 9"));
        assert!(
            screen.contains("No matching profiles") && screen.contains("Saved profiles 1-1 of 1")
        );
        assert!(screen.contains("1  west | Figma | studio-west | inbox"));
        assert!(!screen.contains("private") && !screen.contains("sensitive-path"));
    }

    #[test]
    fn guided_tasks_filter_before_reading_private_inputs_and_allow_cancellation() {
        use std::fs;
        use std::path::Path;

        super::super::reader::tests::reader_workspace("guided-eligible", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let home = |input: &str| {
                let mut answers = input.as_bytes();
                let mut out = Vec::new();
                super::super::home(
                    &mut Terminal {
                        input: Some(&mut answers),
                        out: &mut out,
                        color: false,
                    },
                    Path::new("seatwise.toml"),
                )
                .unwrap();
                assert!(answers.is_empty());
                String::from_utf8(out).unwrap()
            };
            fs::write(
                "seatwise.d/design.toml",
                "version=1\napplication='figma'\nworkspace='design'\nconfig='private.toml'",
            )
            .unwrap();
            let screen = home("31\n12\n29\n20\n:saved\n20\n*\n13\ndesign\n:formats\n\n");
            for message in [
                "No mapped profiles",
                "No peak true-ups",
                "No inventory inboxes",
                "No independent grants",
                "No saved direct checks",
                "Check Figma separately",
                "Choose a listed shortcut",
                "External activity CSVs",
            ] {
                assert!(screen.contains(message), "{message}");
            }
            let terms = include_str!("../../../examples/custom.toml");
            fs::write(
                "seatwise.d/ordinary.toml",
                terms.replace("sample", "ordinary"),
            )
            .unwrap();
            fs::write(
                "seatwise.d/annual.toml",
                format!(
                    "{terms}\n[contract.true_up]\nstart='2024-01-01'\nfrequency='annual'\n\
                 tiers.pro={{opening=5,annual_cents=21600}}\n"
                ),
            )
            .unwrap();
            fs::write(
                "peaks.csv",
                "application,workspace,currency,start,end_exclusive,license,peak\n\
                custom,sample,USD,2024-01-01,2025-01-01,pro,7\n",
            )
            .unwrap();
            fs::write(
                "seatwise.d/sales.toml",
                "version=1\napplication='custom'\nworkspace='sales'\n\
                inbox='private-inbox'\n[policy]\nlicenses.pro.inactive='review'",
            )
            .unwrap();
            let day = crate::people::today();
            let screen = home(&format!(
                "31\ndesign\n?ordinary\n1\n\n\
                 29\nordinary\n1\npeaks.csv\n2001-01-01\n\n\
                 29\nsales\npeaks.csv\n{day}\n\n\
                 12\nordinary\n1\n\n12\nannual\nmissing.csv\npeaks.csv\nincoming/charge.json\n\n"
            ));
            assert_eq!(screen.matches("Choose a displayed number").count(), 3);
            assert!(screen.contains("Compare two exports") && screen.contains("1  sales |"));
            assert!(screen.contains("today or yesterday") && screen.contains("File not found"));
            assert!(screen.contains("estimated term-to-date overage USD 432.00"));
            assert!(!screen.contains("private-") && !screen.contains("private.toml"));
            assert!(!Path::new("private-inbox").exists());
            let report: serde_json::Value =
                serde_json::from_slice(&fs::read("incoming/charge.json").unwrap()).unwrap();
            assert_eq!(report["profile"], "annual");
            assert_eq!(report["estimated_charge_cents"], 43200);
        });
    }

    #[test]
    fn ownership_shortcuts_filter_by_provider_and_guard_without_opening_maps() {
        let entry = |key: &str, owner: &str, guard: &str| {
            let mut text = format!(
                "version=1\napplication='custom'\nworkspace='{key}'\naccount='hidden-{key}'\n\
                 grants={{assignments='hidden.csv',memberships='members.csv'}}\n\
                 [policy]\nowner='{owner}'\nlicenses.pro.inactive='review'\n"
            );
            if !guard.is_empty() {
                text.push_str(&format!(
                    "[{guard}]\nmap='hidden.toml'\nmap_sha256='{}'\nreport='private.json'\n",
                    "a".repeat(64)
                ));
            }
            (key.to_string(), Profile::parse(key, &text).unwrap())
        };
        let entries = [
            entry("desk", "okta", "direct_check"),
            entry("art", "entra", "group_check"),
            entry("mixed", "hybrid", ""),
        ];
        for (shortcut, expected) in [
            (":okta-read", vec!["desk"]),
            (":entra-read", vec![]),
            (":saved", vec!["desk"]),
            (":saved-groups", vec!["art"]),
            (":okta", vec!["desk", "mixed"]),
            (":okta-groups", vec!["mixed"]),
            (":entra", vec!["mixed"]),
            (":entra-groups", vec!["art", "mixed"]),
        ] {
            let answers = format!("?nothing\n{shortcut}\n\n");
            let mut input = answers.as_bytes();
            let mut output = Vec::new();
            super::super::grants::guided_ownership(
                &mut Terminal {
                    input: Some(&mut input),
                    out: &mut output,
                    color: false,
                },
                &entries,
            )
            .unwrap();
            let screen = String::from_utf8(output).unwrap();
            let (_, results) = screen
                .rsplit_once("Collect direct Okta assignments")
                .unwrap();
            for (key, _) in &entries {
                assert_eq!(
                    results.contains(&format!("  {key} |")),
                    expected.contains(&key.as_str()),
                    "{shortcut}: {results}"
                );
            }
            if expected.is_empty() {
                assert!(results.contains("No pinned direct Entra maps"));
            }
            assert!(!screen.contains("hidden") && !screen.contains("private.json"));
        }
    }

    fn run_home(answers: &str) -> Result<String> {
        let mut input = answers.as_bytes();
        let mut output = Vec::new();
        super::super::home(
            &mut Terminal {
                input: Some(&mut input),
                out: &mut output,
                color: false,
            },
            std::path::Path::new("seatwise.toml"),
        )?;
        assert!(input.is_empty());
        Ok(String::from_utf8(output).unwrap())
    }

    #[test]
    fn guided_peak_offer_uses_one_statement_without_an_inventory() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("guided-peak-offer", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let base = include_str!("../../../examples/custom.toml")
                .lines()
                .filter(|line| !line.starts_with("csv =") && !line.starts_with("as_of ="))
                .collect::<Vec<_>>()
                .join("\n");
            let source = format!(
                "{base}\n[contract.true_up]\nstart='2024-01-01'\nfrequency='annual'\ntiers.pro={{opening=5,annual_cents=21600}}\n"
            );
            fs::write("seatwise.d/team.toml", &source).unwrap();
            fs::write("peaks.csv", "application,workspace,currency,start,end_exclusive,license,peak\ncustom,sample,USD,2024-01-01,2025-01-01,pro,7\n").unwrap();
            let offer = &source[source.find("[contract]").unwrap()..];
            fs::write("offer.toml", offer.replace("21600", "24000")).unwrap();
            fs::write("wrong.toml", offer.replace("USD", "CAD")).unwrap();
            let screen = run_home(
                "37\nteam\n6\npeaks.csv\nwrong.toml\noffer.toml\nalready.csv\nincoming/report.json\n\n",
            )
            .unwrap();
            assert!(screen.contains("keep the saved true-up currency"));
            assert!(screen.contains("annual rate per extra seat: 216.00 vs 240.00"));
            assert!(screen.contains("current 432.00 | offer 480.00 | 48.00 more"));
            assert!(!screen.contains("Compare with current assignments"));
            assert!(!Path::new("already.csv").exists());
            let report: serde_json::Value =
                serde_json::from_slice(&fs::read("incoming/report.json").unwrap()).unwrap();
            assert_eq!(report["difference_cents"], 4800);
            assert_eq!(fs::read_to_string("seatwise.d/team.toml").unwrap(), source);
        });
    }

    #[test]
    fn guided_offers_recover_bad_paths_and_cancel_without_writing() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("guided-offers", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let sample = include_str!("../../../examples/custom.toml")
                .replace("examples/licenses.sample.csv", "incoming/input.csv");
            let file = "seatwise.d/training.toml";
            fs::write(file, &sample).unwrap();
            fs::write(
                "incoming/input.csv",
                include_bytes!("../../../examples/licenses.sample.csv"),
            )
            .unwrap();
            let output =
                run_home("?contract offers\n37\ntraining\n3\ncancel.offer.toml\n\n\n").unwrap();
            assert!(output.contains("37  Compare contract offers"));
            assert!(!Path::new("cancel.offer.toml").exists());
            fs::write("bad.toml", "secret='never show me'").unwrap();
            fs::write("used.json", "private").unwrap();
            let screen = run_home(
                "37\ntraining\n3\nseatwise.d/bad.offer.toml\ncopy.offer.toml\ny\n\
                 37\ntraining\n1\nmissing.toml\nbad.toml\ncopy.offer.toml\n\
                 missing/held.json\nheld.csv\nused.json\nheld.json\n\
                 37\ntraining\n2\ncopy.offer.toml\nheld.json\n\n\n",
            )
            .unwrap();
            assert!(screen.contains("outside seatwise.d") && screen.contains("File not found"));
            assert!(screen.contains("Check the offer") && !screen.contains("never show me"));
            assert!(screen.contains("With current assignments: USD 109.00 next month"));
            assert!(screen.contains("After proposals: USD 113.50 next month"));
            assert!(screen.contains("Choose an existing output directory"));
            assert_eq!(screen.matches("Choose a new .json file").count(), 3);
            assert_eq!(screen.matches("Private cost comparison saved.").count(), 1);
            assert_eq!(fs::read_to_string("used.json").unwrap(), "private");
            assert!(!Path::new("held.csv").exists());
            assert!(!screen.contains('@') && !Path::new("seatwise.d/bad.offer.toml").exists());
            let held: serde_json::Value =
                serde_json::from_slice(&fs::read("held.json").unwrap()).unwrap();
            assert_eq!(held["current"]["cost"]["renewal_annual_cents"], 103800);
            assert_eq!(held["difference"]["monthly_cents"], 0);
            assert_eq!(fs::read_to_string(file).unwrap(), sample);
            fs::write(file, sample.split_once("[contract]").unwrap().0).unwrap();
            let screen = run_home("37\ntraining\n3\n\n\n").unwrap();
            assert!(
                screen.contains("No saved prices to copy") && !screen.contains("3  Copy saved")
            );
        });
    }

    #[test]
    fn guided_figma_checks_the_chosen_policy_and_people_before_creating_a_profile() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("figma-policy", || {
            let people = include_str!("../../../examples/people.sample.csv");
            let policy = "figma_plan='enterprise'\nmode='figma_direct'\n\
                [figma_direct]\ntenant_id='123456'\nallowed_user_ids=[]\n\
                [policies]\nprotected_users=['casey@example.com']\n";
            fs::write("seatwise.toml", "mode='audit_only'").unwrap();
            fs::write("old.toml", policy).unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write("incoming/team.csv", people).unwrap();
            fs::write("bad.toml", "secret='do-not-display'").unwrap();
            let screen = run_home("1\nfigma\n1\nstudio\n:file\nbad.toml\n-\n\n").unwrap();
            assert!(screen.contains("invalid configuration") && !screen.contains("do-not-display"));
            let screen =
                run_home("1\nfigma\n1\nstudio\n\nincoming/team.csv\n9999-01-01\n\n\n").unwrap();
            assert!(screen.contains("from the future") && !screen.contains("Save Figma profile"));
            assert!(!Path::new("seatwise.d").exists());
            let connect = "1\nfigma\n1\nstudio\n:file\nmissing.toml\nold.toml\nmissing.csv\nincoming/team.csv\nbad-date\n9999-01-01\n2026-12-20\n\n";
            let screen = run_home(&format!("{connect}\n\n")).unwrap();
            assert!(screen.contains("File not found") && screen.contains("Profile not saved"));
            assert!(screen.contains("existing People CSV") && screen.contains("from the future"));
            assert!(
                screen.contains("enterprise | figma_direct")
                    && screen.contains("Protected users: 1")
            );
            assert!(
                screen.contains("12 audited")
                    && !screen.contains('@')
                    && !screen.contains("123456")
            );
            assert!(!Path::new("seatwise.d").exists());

            let screen = run_home(&format!("{connect}y\n3\n\n")).unwrap();
            assert!(screen.contains("audited assignments: 12 | proposals: 2"));
            let saved = load("studio").unwrap();
            assert_eq!(saved.config.as_deref(), Some(Path::new("old.toml")));
            assert_eq!(saved.csv.as_deref(), Some(Path::new("incoming/team.csv")));
            assert_eq!(saved.as_of.as_deref(), Some("2026-12-20"));
            assert_eq!(saved.account.as_deref(), Some("123456"));
            assert_eq!(fs::read_to_string("old.toml").unwrap(), policy);
            assert_eq!(fs::read_to_string("incoming/team.csv").unwrap(), people);

            fs::write("copy.csv", people).unwrap();
            for (input, reason) in [
                (":file\nold.toml\n\n\n", "duplicate subscription"),
                ("\ncopy.csv\n2026-12-20\n\n", "duplicate inventory"),
            ] {
                let err = run_home(&format!("1\nfigma\n1\nwest\n{input}")).unwrap_err();
                assert!(err.to_string().contains(reason), "{err}");
                assert!(!Path::new("seatwise.d/west.toml").exists());
            }
        });
    }

    #[test]
    fn guided_figma_can_start_a_separate_policy_and_refuses_a_shared_empty_inbox() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("figma-multi", || {
            fs::write("seatwise.toml", "figma_plan='enterprise'").unwrap();
            fs::create_dir_all("incoming/west").unwrap();
            let connect = "1\nfigma\n1\nwest\n:new\n";
            let dedicated = Path::new("seatwise.figma.west.toml");
            fs::create_dir(dedicated).unwrap();
            let screen = run_home(&format!("{connect}-\n\n")).unwrap();
            assert!(screen.contains("path is occupied") && dedicated.is_dir());
            fs::remove_dir(dedicated).unwrap();
            let screen = run_home(&format!("{connect}professional\n\n")).unwrap();
            assert!(screen.contains("Cannot connect") && !dedicated.exists());
            let screen = run_home(&format!(
                "{connect}organization\n{}\n\n\n\n",
                "\n".repeat(9)
            ))
            .unwrap();
            assert!(screen.contains("Profile not saved") && !Path::new("seatwise.d").exists());
            assert_eq!(
                crate::Config::load(dedicated).unwrap().figma_plan(),
                Some(crate::FigmaPlan::Organization)
            );
            let screen = run_home(&format!(
                "{connect}:file\nseatwise.figma.west.toml\n:inbox\nincoming/west\n\ny\n\n"
            ))
            .unwrap();
            assert!(
                screen.contains("already exists")
                    && screen.contains("Evidence has not been verified")
            );
            assert_eq!(load("west").unwrap().config.as_deref(), Some(dedicated));
            let error = run_home("1\nfigma\n1\neast\n\n:inbox\n./incoming/west\n\n").unwrap_err();
            assert!(error.to_string().contains("separate inbox"));
            assert_eq!(
                fs::read_to_string("seatwise.toml").unwrap(),
                "figma_plan='enterprise'"
            );
            assert!(!Path::new("seatwise.d/east.toml").exists());
            let screen =
                run_home("1\nfigma\n1\neast\n:file\n./seatwise.figma.west.toml\n\n\ny\n\n")
                    .unwrap();
            assert!(screen.contains("Profile west uses the same policy"));
            assert!(screen.contains("Added Figma as east"));
            assert!(load("east").unwrap().account.is_none());
        });
    }

    #[test]
    fn guided_figma_pricing_preserves_protections_and_refuses_shared_policies() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("figma-billing", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write(
                "incoming/team.csv",
                include_str!("../../../examples/people.sample.csv"),
            )
            .unwrap();
            let settings = "version=1\napplication='figma'\nworkspace='west'\nconfig='west.toml'\n\
                            csv='incoming/team.csv'\nas_of='2026-12-20'\n";
            let policy = "# Keep this note\nfigma_plan='organization'\n[policies]\n\
                          protected_users=['casey@example.com']\nminimum_seat_by_department={'Sales.A'='Dev'}";
            fs::write("seatwise.d/west.toml", settings).unwrap();
            fs::write("west.toml", policy).unwrap();
            let backups = || {
                fs::read_dir(".")
                    .unwrap()
                    .map(|f| f.unwrap().path())
                    .filter(|p| p.extension().is_some_and(|e| e == "bak"))
                    .map(|p| fs::read_to_string(p).unwrap())
                    .collect::<Vec<_>>()
            };
            let prepaid = "10\nwest\n4\n2\ninvalid-currency\nusd\n2450\n1000\n500\n8\n2\n2\n";
            let full = format!("{policy}\n#{}", "x".repeat(1024 * 1024 - policy.len() - 2));
            fs::write("west.toml", &full).unwrap();
            let error = run_home(prepaid).unwrap_err();
            assert!(error.to_string().contains("1 MiB"), "{error}");
            assert_eq!(fs::read_to_string("west.toml").unwrap(), full);
            assert!(backups().is_empty() && !Path::new("west.toml.tmp").exists());
            fs::write("west.toml", policy).unwrap();
            let screen = run_home(&format!("{prepaid}y\n\n\n")).unwrap();
            assert!(screen.contains("Enter three letters") && !screen.contains("invalid-currency"));
            assert!(
                screen.contains("Proposed: USD") && screen.contains("Full: 2450 | purchased 8")
            );
            assert!(screen.contains("USD 226.00") && screen.contains("Immediate invoice savings"));
            assert!(!screen.contains('@') && !screen.contains("Sales.A"));
            assert_eq!(fs::read_to_string("west.toml").unwrap(), policy);
            assert!(backups().is_empty());
            let screen = run_home(&format!("{prepaid}\ny\n5\n\n")).unwrap();
            assert!(screen.contains("Full: 2450 cents/month | purchased 8"));
            let priced = fs::read_to_string("west.toml").unwrap();
            assert!(priced.starts_with(policy));
            assert_eq!(backups(), [policy]);
            assert!(
                run_home(&format!("{prepaid}\n"))
                    .unwrap()
                    .contains("No pricing changes")
            );
            assert_eq!(backups().len(), 1);

            let screen = run_home("10\nwest\n4\n3\neur\n1250\n600\n0\ny\ny\n5\n\n").unwrap();
            assert!(screen.contains("Current: USD") && screen.contains("Proposed: EUR"));
            let (old, new) = screen.split_once("Proposed pricing:").unwrap();
            assert!(old.contains("USD 226.00") && !new.contains("USD 226.00"));
            assert!(new.contains("Pay-per-assignment estimate") && new.contains("EUR 99.50"));
            assert!(new.contains("Different currencies") && !new.contains("under proposed terms"));
            let updated = crate::Config::load(Path::new("west.toml")).unwrap();
            let billing = updated.billing().unwrap();
            assert_eq!(billing.purchased(crate::Seat::Full), None);
            assert_eq!(billing.monthly_price_cents(crate::Seat::Collab), 0);
            assert_eq!(
                updated.policies(),
                crate::Config::from_toml_str(policy).unwrap().policies()
            );
            assert_eq!(
                fs::read_to_string("seatwise.d/west.toml").unwrap(),
                settings
            );
            assert!(backups().contains(&priced));

            fs::write("incoming/other.toml", policy).unwrap();
            fs::write(
                "seatwise.d/west.toml",
                settings.replace("west.toml", "incoming/other.toml"),
            )
            .unwrap();
            let error = run_home("10\nwest\n4\n").unwrap_err();
            assert!(error.to_string().contains("in the working directory"));
            fs::write("seatwise.d/west.toml", settings).unwrap();
            #[cfg(unix)]
            {
                fs::hard_link("west.toml", "alias.toml").unwrap();
                let error = run_home("10\nwest\n4\n").unwrap_err();
                assert!(error.to_string().contains("hard links"));
                fs::remove_file("alias.toml").unwrap();
            }
            let shared = settings
                .replace("workspace='west'", "workspace='east'")
                .replace("west.toml", "./west.toml");
            fs::write("seatwise.d/east.toml", shared).unwrap();
            let error = run_home("10\nwest\n4\n").unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("profile east uses the same Figma policy")
            );
            assert_eq!(backups().len(), 2);
        });
    }

    #[test]
    fn guided_pricing_checks_the_saved_roster_and_does_not_treat_missing_rates_as_zero() {
        use std::fs;

        super::super::reader::tests::reader_workspace("missing-rate-preview", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let prices = include_str!("../../../examples/custom.toml")
                .replace("examples/licenses.sample.csv", "incoming/team.csv");
            let (partial, _) = prices.split_once("tiers.basic =").unwrap();
            let path = "seatwise.d/team.toml";
            fs::write(path, partial).unwrap();
            let csv = include_str!("../../../examples/licenses.sample.csv");
            fs::write("incoming/team.csv", csv).unwrap();
            let edit = "10\nteam\n5\nbasic\ny\n500\n2\n0\ny\n5\ny\n";
            let screen = run_home(&format!("{edit}\n\n")).unwrap();
            let (before, after) = screen.split_once("Proposed pricing:").unwrap();
            assert!(before.contains("No cost estimate: unpriced destination"));
            assert!(after.contains("current monthly 109.00") && after.contains("1 extra needed"));
            assert!(!after.contains("under proposed terms") && !screen.contains('@'));
            assert_eq!(fs::read_to_string(path).unwrap(), partial);
            let pinned = format!(
                "account='test'\nscheduled_roster_sha256='{}'\n{partial}",
                "0".repeat(64)
            );
            fs::write(path, &pinned).unwrap();
            fs::write(
                "incoming/team.csv",
                "account,user_id,email,license,assigned_on,protected,last_login,last_use,last_premium\n\
                 test,42,lee@example.com,pro,2026-01-01,false,2026-03-01,2026-03-01,2026-03-01\n",
            )
            .unwrap();
            let error = run_home(edit).unwrap_err();
            assert!(
                error.to_string().contains("saved roster pin mismatch"),
                "{error}"
            );
            assert_eq!(fs::read_to_string(path).unwrap(), pinned);
            assert_eq!(fs::read_dir("seatwise.d").unwrap().count(), 1);
        });
    }

    #[test]
    fn guided_pricing_uses_the_whole_invoice_and_withholds_over_cap_forecasts() {
        use std::fs;

        super::super::reader::tests::reader_workspace("invoice-preview", || {
            fs::create_dir_all("seatwise.d/agreements").unwrap();
            fs::create_dir("incoming").unwrap();
            let prices = include_str!("../../../examples/custom.toml")
                .replace("examples/licenses.sample.csv", "incoming/east.csv")
                .replace("sample", "east")
                .replace("fixed_monthly_cents = 1000", "fixed_monthly_cents = 0");
            let (settings, terms) = prices.split_once("[renewal]").unwrap();
            let (_, rates) = terms.split_once("[contract]").unwrap();
            let east = format!("agreement='suite'\n{settings}[contract]{rates}");
            let west = east.replace("east", "west");
            let path = "seatwise.d/first.toml";
            fs::write(path, &east).unwrap();
            let csv = include_str!("../../../examples/licenses.sample.csv");
            fs::write("incoming/east.csv", csv).unwrap();
            fs::write(
                "incoming/west.csv",
                csv.replace("@example.", "@west.example."),
            )
            .unwrap();
            fs::write(
                "seatwise.d/agreements/suite.toml",
                "id='suite'\ncurrency='USD'\nmembers=['custom/east','custom/west']\n\
                 minimum_monthly_cents=15000\nfixed_monthly_cents=1000\n\
                 [commitment]\ntiers=['custom/east/pro','custom/west/pro']\n\
                 minimum=10\nshortfall_monthly_cents=1000\nmaximum=12\n",
            )
            .unwrap();
            let edit = "10\nfirst\n5\npro\n2500\n6\ny\n";
            let error = run_home(edit).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("restore all shared invoice members")
            );
            fs::write(
                "seatwise.d/second.toml",
                west.replace("2026-12-20", "2026-12-19"),
            )
            .unwrap();
            let different_days = run_home(&format!("{edit}\n\n")).unwrap();
            assert_eq!(different_days.matches("No combined estimate").count(), 2);
            assert!(!different_days.contains("under proposed terms"));
            fs::write("seatwise.d/second.toml", &west).unwrap();
            let capped = run_home("10\nfirst\n5\npro\n2500\n8\ny\n\n\n").unwrap();
            let (_, proposal) = capped.split_once("Proposed pricing:").unwrap();
            assert!(proposal.contains("exceed the agreement allocation cap"));
            assert!(
                !proposal.contains("renewal savings") && !proposal.contains("under proposed terms")
            );
            assert_eq!(fs::read_to_string(path).unwrap(), east);
            let screen = run_home(&format!("{edit}y\n\n")).unwrap();
            let (before, after) = screen.split_once("Proposed pricing:").unwrap();
            assert!(
                before.contains("USD monthly 208.00")
                    && before.contains("from proposals USD -24.00")
            );
            assert!(
                after.contains("USD monthly 253.00") && after.contains("from proposals USD 30.00")
            );
            assert!(after.contains("USD 45.00 more under proposed terms"));
            assert!(!screen.contains('@') && !screen.contains("standalone estimate"));
            assert_eq!(fs::read_to_string("seatwise.d/second.toml").unwrap(), west);
            assert_eq!(
                load("first").unwrap().contract.unwrap().tiers["pro"].purchased,
                Some(6)
            );
        });
    }

    #[test]
    fn guided_agreement_compares_the_same_subscriptions_across_regrouping_and_splits() {
        use std::fs;

        super::super::reader::tests::reader_workspace("price-grouping", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let prices = include_str!("../../../examples/custom.toml")
                .replace("fixed_monthly_cents = 1000", "fixed_monthly_cents = 0");
            let csv = include_str!("../../../examples/licenses.sample.csv");
            for key in ["east", "west", "north", "unrelated"] {
                fs::write(
                    format!("seatwise.d/{key}.toml"),
                    prices
                        .replace(
                            "examples/licenses.sample.csv",
                            &format!("incoming/{key}.csv"),
                        )
                        .replace("\"sample\"", &format!("\"{key}\"")),
                )
                .unwrap();
                if key != "unrelated" {
                    fs::write(
                        format!("incoming/{key}.csv"),
                        csv.replace("@example.", &format!("@{key}.example.")),
                    )
                    .unwrap();
                }
            }
            let create = run_home("17\nsuite\neast,west\n15000\n1000\n\n\n\ny\ny\n\n").unwrap();
            assert!(create.contains("USD (2 priced) | monthly 198.00"));
            assert!(create.contains("USD 10.00 more under proposed terms"));
            let path = "seatwise.d/agreements/suite.toml";
            let saved = fs::read(path).unwrap();
            let pool = run_home("10\neast\n2\n\n\n\n\ny\ncustom/east/pro,custom/west/pro\n10\n1000\ny\n12\ny\nn\n\n").unwrap();
            let (old, new) = pool.split_once("Proposed pricing:").unwrap();
            assert!(old.contains("potential annual renewal savings 576.00"));
            assert!(new.contains("potential annual renewal savings 276.00"));
            assert!(new.contains("Monthly cost before seat changes: unchanged."));
            assert_eq!(fs::read(path).unwrap(), saved);

            let regroup = "18\nsuite\neast,north\n12000\n230\n-\ny\n";
            let west = "seatwise.d/west.toml";
            let original = fs::read_to_string(west).unwrap();
            fs::write(west, original.replace("tiers.basic", "tiers.spare")).unwrap();
            assert_eq!(load("west").unwrap().unpriced_policy_tiers(), ["basic"]);
            let partial = run_home(&format!("{regroup}n\n\n")).unwrap();
            let (_, proposed) = partial.split_once("Proposed pricing:").unwrap();
            assert!(proposed.contains("No combined estimate"));
            assert!(!proposed.contains("USD monthly") && !proposed.contains("priced) | monthly"));
            assert!(!proposed.contains("under proposed terms"));
            fs::write(west, original).unwrap();
            let screen = run_home(&format!("{regroup}y\n\n")).unwrap();
            assert!(screen.contains("USD (3 priced) | monthly 307.00"));
            assert!(screen.contains("USD (3 priced) | monthly 330.30"));
            assert!(screen.contains("USD 23.30 more under proposed terms"));
            assert!(!screen.contains('@'));
            assert!(load("west").unwrap().agreement.is_none());
            let split = run_home("18\nsuite\n-\n0\n200\n-\n7500\n0\n-\ny\ny\n\n").unwrap();
            assert!(split.contains("USD (2 priced) | monthly 200.00"));
            assert!(split.contains("USD 8.00 less under proposed terms"));
            assert!(!std::path::Path::new(path).exists());
        });
    }

    #[test]
    fn guided_audit_uses_a_one_time_csv_unless_explicitly_saved() {
        use std::fs;
        use std::path::Path;

        super::super::reader::tests::reader_workspace("guided-audit", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let settings = "version=1\napplication='custom'\nworkspace='training'\n\
                [policy]\nlicenses.pro.inactive='keep'";
            fs::write("seatwise.d/team.toml", settings).unwrap();
            fs::write(
                "inventory.csv",
                "email,license,assigned_on,protected,last_active\n\
                rae@example.com,pro,2025-01-01,false,2026-12-18\n",
            )
            .unwrap();
            let screen = run_home("3\n7\n33\n23\n*\n2\n\n2\nunknown\n1\n\n\
                4\nteam\ncancelled.json\ninventory.csv\n\nteam\n:prepare\n4\n\n\
                4\n?training\n1\nincoming/records.json\nmissing.csv\nincoming\ninventory.csv\nbad\n2099-01-01\n2026-12-20\n\n").unwrap();
            assert_eq!(screen.matches("Portfolio audit not started").count(), 4);
            assert!(screen.contains("Create a blank assignment roster"));
            assert!(screen.contains("Choose an available activity source"));
            assert!(screen.contains("File not found") && !screen.contains("missing.csv"));
            assert!(screen.contains("not a directory") && screen.contains("from the future"));
            assert!(
                screen.contains("enter the UTC export date")
                    && screen.contains("Private audit saved")
            );
            assert!(!screen.contains('@') && !Path::new("cancelled.json").exists());
            assert_eq!(
                fs::read_to_string("seatwise.d/team.toml").unwrap(),
                settings
            );
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read("incoming/records.json").unwrap()).unwrap();
            assert_eq!(saved["summary"]["audited"], 1);
            assert!(!saved.to_string().contains('@'));

            let screen =
                run_home("4\nteam\nunused.json\n:use\ninventory.csv\n2026-12-20\n\n\n").unwrap();
            assert!(screen.contains("No separate report will be written"));
            assert!(!Path::new("unused.json").exists());
            assert!(load("team").unwrap().inventory_source().is_none());

            let screen = run_home("team\n:use\ninventory.csv\n2026-12-20\ny\n3\n\n").unwrap();
            assert!(screen.contains("subscriptions: 1 | audited assignments: 1"));
            assert!(!screen.contains('@'));
            assert_eq!(
                fs::read(load("team").unwrap().csv.unwrap()).unwrap(),
                fs::read("inventory.csv").unwrap()
            );
        });
    }

    #[test]
    fn first_people_inventory_requires_clean_rows_and_rechecks_the_policy_before_saving() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("first-people", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let settings =
                "version=1\napplication='figma'\nworkspace='design'\nconfig='policy.toml'\n";
            let people = include_str!("../../../examples/people.sample.csv");
            let config = include_str!("../../../examples/seatwise.toml");
            let original = Path::new("incoming/people.csv");
            let destination = Path::new("seatwise.d/inventory.design.2026-12-20.csv");
            fs::write("seatwise.d/design.toml", settings).unwrap();
            fs::write("policy.toml", config).unwrap();
            let copy = "2\ndesign\n:use\nincoming/people.csv\n2026-12-20\n";
            fs::write(original, people.replacen("avery@example.com", "invalid", 1)).unwrap();
            assert!(
                run_home(copy)
                    .unwrap_err()
                    .to_string()
                    .contains("quarantined")
            );
            fs::write(original, people).unwrap();
            let screen = run_home(&format!("{copy}\n3\n\n")).unwrap();
            assert!(
                screen.contains("12 audited") && screen.contains("Portfolio audit not started")
            );

            fs::write(
                "seatwise.d/other.toml",
                format!(
                    "{}csv='incoming/people.csv'\nas_of='2026-12-20'\n",
                    settings.replace("design", "other")
                ),
            )
            .unwrap();
            assert!(
                run_home(copy)
                    .unwrap_err()
                    .to_string()
                    .contains("duplicate inventory")
            );
            assert!(!destination.exists());
            fs::write(
                "policy.toml",
                "figma_plan='enterprise'\nmode='figma_direct'\n\
                [figma_direct]\ntenant_id='123'\nallowed_user_ids=[]\n",
            )
            .unwrap();
            assert!(
                run_home(copy)
                    .unwrap_err()
                    .to_string()
                    .contains("duplicate subscription")
            );
            fs::remove_file("seatwise.d/other.toml").unwrap();
            fs::write("policy.toml", config).unwrap();

            let mut yes = &b"y\n"[..];
            let error = super::super::wizard::first_inventory(
                &mut Terminal {
                    input: Some(&mut yes),
                    out: &mut Vec::new(),
                    color: false,
                },
                "design",
                &load("design").unwrap(),
                people.as_bytes(),
                "2026-12-20".parse().unwrap(),
                || Ok(fs::write("policy.toml", format!("{config}\n# Changed\n"))?),
            )
            .unwrap_err();
            assert!(error.to_string().contains("audit evidence changed"));
            assert_eq!(fs::read_dir("seatwise.d").unwrap().count(), 1);
            assert_eq!(
                fs::read_to_string("seatwise.d/design.toml").unwrap(),
                settings
            );
            let screen = run_home(&format!("{copy}y\n3\n\n")).unwrap();
            assert!(screen.contains("Saved first inventory for design"));
            assert!(screen.contains("subscriptions: 1 | audited assignments: 12"));
            assert!(!screen.contains('@') && !screen.contains("Avery"));
            assert_eq!(fs::read_to_string(destination).unwrap(), people);
            assert_eq!(fs::read_to_string(original).unwrap(), people);
            assert_eq!(load("design").unwrap().csv.as_deref(), Some(destination));
        });
    }

    #[test]
    fn first_import_needs_consent_then_works_in_the_same_portfolio_session() {
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("first-import", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let settings = include_str!("../../../examples/connector.toml")
                .replace("\r\n", "\n")
                .replace(
                    "csv = \"joined.csv\"\nas_of = \"2026-01-31\"\n",
                    "# No inventory yet\n",
                )
                .replace("examples/connector.grants.csv", "incoming/grants.csv");
            let path = "seatwise.d/team.toml";
            let csv = Path::new("seatwise.d/inventory.team.2026-01-31.csv");
            fs::write(path, &settings).unwrap();
            fs::write(
                "roster.csv",
                include_bytes!("../../../examples/connector.roster.csv"),
            )
            .unwrap();
            fs::write(
                "report.csv",
                include_bytes!("../../../examples/connector.signals.csv"),
            )
            .unwrap();
            let import = "2\nroster.csv\nreport.csv\n2026-01-31\n120\n:use\n";
            assert!(run_home(&format!("13\nteam\n{import}y\n\n")).is_err());
            assert!(!csv.exists());
            fs::write(
                "incoming/grants.csv",
                include_bytes!("../../../examples/connector.grants.csv"),
            )
            .unwrap();
            let screen = run_home(&format!("13\nteam\n{import}\n3\n\n")).unwrap();
            assert!(
                screen.contains("assignments: 4") && screen.contains("Portfolio audit not started")
            );
            assert!(screen.contains("Cancelled. No files or settings changed."));
            assert_eq!(fs::read_to_string(path).unwrap(), settings);
            assert_eq!(fs::read_dir("seatwise.d").unwrap().count(), 1);
            fs::write(
                "seatwise.d/other.toml",
                "version=1\napplication='custom'\nworkspace='other'\n\
                 csv='./seatwise.d/inventory.team.2026-01-31.csv'\nas_of='2026-01-31'\n[policy]",
            )
            .unwrap();
            let conflict = run_home(&format!("13\nteam\n{import}y\n\n")).unwrap_err();
            assert!(
                conflict
                    .to_string()
                    .contains("configured on another profile")
            );
            assert!(!csv.exists());
            fs::remove_file("seatwise.d/other.toml").unwrap();
            let screen = run_home(&format!(
                "team\n:prepare\n{import}y\n3\n13\nteam\n{import}\n\n"
            ))
            .unwrap();
            assert!(screen.contains("Saved first inventory for team"));
            assert!(screen.contains("subscriptions: 1 | audited assignments: 4"));
            assert!(screen.contains("isn't available") && !screen.contains('@'));
            let saved = load("team").unwrap();
            assert_eq!(saved.csv.as_deref(), Some(csv));
            assert_eq!(saved.as_of.as_deref(), Some("2026-01-31"));
            let backup = fs::read_dir("seatwise.d")
                .unwrap()
                .map(|f| f.unwrap().path())
                .find(|p| p.extension().is_some_and(|ext| ext == "bak"))
                .unwrap();
            assert_eq!(fs::read_to_string(backup).unwrap(), settings);
            let verified = run_home(
                "13\nteam\n2\nroster.csv\nreport.csv\n2026-01-31\n120\n\
                :verify\nseatwise.d/inventory.team.2026-01-31.csv\n\n",
            )
            .unwrap();
            assert!(verified.contains("Exact CSV match: 4 assignments"));
        });
    }

    #[test]
    fn guided_import_retries_inputs_but_stops_on_inconsistent_evidence_or_settings() {
        use super::super::{ImportSource, ImportTarget, Population, guided_import, import};
        use std::{fs, path::Path};

        super::super::reader::tests::reader_workspace("guided-import", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let settings = include_str!("../../../examples/connector.toml");
            let roster = include_bytes!("../../../examples/connector.roster.csv");
            fs::write("seatwise.d/team.toml", settings).unwrap();
            fs::write("roster.csv", roster).unwrap();
            fs::write(
                "report.csv",
                include_bytes!("../../../examples/connector.signals.csv"),
            )
            .unwrap();
            let run = |answers: &str| -> Result<String> {
                let mut input = answers.as_bytes();
                let mut out = Vec::new();
                guided_import(
                    &mut Terminal {
                        input: Some(&mut input),
                        out: &mut out,
                        color: false,
                    },
                    "team".into(),
                )?;
                assert!(input.is_empty());
                Ok(String::from_utf8(out).unwrap())
            };
            let files = "2\nroster.csv\nreport.csv\n2026-01-31\n120\n";
            let screen = run(
                "2\nmissing.csv\nincoming\nroster.csv\nmissing.csv\nreport.csv\n\
                bad\n2099-01-01\n2026-01-31\nnever\n1\n120\n:deliver\nroster.csv\n\
                missing/out.csv\njoined.txt\nincoming/joined.csv\n",
            )
            .unwrap();
            assert!(screen.contains("Private CSV saved"));
            assert!(!screen.contains("missing.csv") && !screen.contains('@'));
            assert_eq!(fs::read("roster.csv").unwrap(), roster);
            let verified = run(&format!(
                "{files}:verify\nabsent.csv\nincoming/joined.csv\n"
            ))
            .unwrap();
            assert!(verified.contains("Exact CSV match: 4 assignments"));
            for suffix in [":verify\n\n", ":deliver\n\n", "roster.csv\n\n"] {
                let cancelled = run(&format!("{files}{suffix}")).unwrap();
                assert!(!cancelled.contains("CSV saved") && !cancelled.contains("Exact CSV match"));
            }
            fs::write("report.csv", "not a report").unwrap();
            assert!(run(&format!("{files}incoming/bad.csv\n")).is_err());
            let before = load("team").unwrap();
            fs::write(
                "seatwise.d/team.toml",
                settings.replace("days = 90", "days = 80"),
            )
            .unwrap();
            for target in [
                ImportTarget::Check(&Population::NONE),
                ImportTarget::File(Path::new("incoming/bad.csv")),
            ] {
                let err = import(
                    &mut Terminal {
                        input: None,
                        out: &mut Vec::new(),
                        color: false,
                    },
                    &ImportSource {
                        profile: "team".into(),
                        roster: "roster.csv".into(),
                        as_of: "2026-01-31".parse().unwrap(),
                        period: 120,
                    },
                    SourceKind::Collector,
                    Some(Path::new("report.csv")),
                    None,
                    target,
                    Some(&before),
                )
                .unwrap_err();
                assert!(err.to_string().contains("profile changed during setup"));
            }
            assert_eq!(fs::read_dir("incoming").unwrap().count(), 1);
        });
    }

    #[test]
    fn guided_edits_preserve_combined_workspace_pricing_and_native_imports() {
        use std::fs;

        super::super::reader::tests::reader_workspace("edition-settings", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write("incoming/usage.csv", "not read for settings").unwrap();
            let office = "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
                [policy]\nplan='business-standard'\nsignals=['last_login','last_active']\n\
                coverage_days=120\nlicenses.business-standard.inactive='review'";
            let path = "seatwise.d/office.toml";
            fs::write(path, office).unwrap();
            let connect = "1\ngoogle-workspace\n1\nfield\nbusiness-standard\ny\n\n120\n\n\nn\nn\nC123\nn\n\n\n";
            let err = run_home(connect).unwrap_err();
            assert!(
                err.to_string().contains("cannot combine these editions"),
                "{err}"
            );
            assert!(!std::path::Path::new("seatwise.d/field.toml").exists());
            let added = run_home(&format!(
                "{}\n",
                connect.replace("business-standard", "enterprise-plus")
            ))
            .unwrap();
            assert!(added.contains("native google-workspace imports"));
            assert!(!added.contains("Blank mapped CSV") && !added.contains("app fetch field"));
            let field = fs::read_to_string("seatwise.d/field.toml").unwrap();
            let prices = "10\noffice\n4\nUSD\nper_assignment\n0\n0\n1200\n0\nn\nn\n";
            let metered =
                format!("{prices}y\nincoming/usage.csv\ncredits\nconsumption\n100\n10\n55\nn\n");
            let err = run_home(&metered).unwrap_err();
            assert!(err.to_string().contains("without meters"), "{err}");
            let (_, pin) = load("office").unwrap().collector_spec().unwrap();
            let err = run_home(&format!("10\noffice\n16\n{pin}\n")).unwrap_err();
            assert!(
                err.to_string().contains("all editions need native imports"),
                "{err}"
            );
            assert_eq!(fs::read_to_string(path).unwrap(), office);
            assert_eq!(fs::read_dir("seatwise.d").unwrap().count(), 2);
            let pinned = office.replace(
                "[policy]",
                &format!("[policy]\ncollector_spec_sha256='{pin}'"),
            );
            fs::write(path, &pinned).unwrap();
            assert!(super::super::billing_profiles().is_ok());
            let err = run_home(&metered).unwrap_err();
            assert!(err.to_string().contains("without meters"), "{err}");
            assert_eq!(fs::read_to_string(path).unwrap(), pinned);
            run_home("10\noffice\n16\ny\ny\n\n").unwrap();
            run_home(&format!("{prices}n\ny\n\n")).unwrap();
            assert_eq!(
                load("office").unwrap().contract.unwrap().tiers["business-standard"].monthly_cents,
                1200
            );
            assert!(super::super::billing_profiles().is_ok());

            fs::write("seatwise.d/field.toml", field.replace("C123", "C456")).unwrap();
            fs::write(path, office).unwrap();
            run_home(&format!("{metered}y\n\n")).unwrap();
            assert!(
                load("office")
                    .unwrap()
                    .contract
                    .unwrap()
                    .meters
                    .contains_key("credits")
            );
        });
    }

    #[test]
    fn guided_import_distinguishes_standalone_and_shared_suite_inventories() {
        use std::fs;

        super::super::reader::tests::reader_workspace("suite-options", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write("incoming/roster.csv", "not read before cancellation").unwrap();
            fs::write("report.json", "not read before cancellation").unwrap();
            let settings = "version=1\napplication='microsoft-365'\nworkspace='office'\n\
                account='10000000-0000-0000-0000-000000000001'\n[policy]\nplan='spe-e3'\n\
                signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']\n\
                coverage_days=120\nlicenses.seat.inactive='review'";
            fs::write("seatwise.d/office.toml", settings).unwrap();
            let options = |operation: &str, answer: &str| {
                run_home(&format!(
                    "13\noffice\n{operation}\nincoming/roster.csv\nreport.json\n{}\n120\n{answer}\n\n",
                    crate::people::today()
                ))
                .unwrap()
            };
            assert!(options("2", "").contains(":use  preview"));
            let other = settings.replace("office", "other");
            fs::write("seatwise.d/other.toml", other.replace("spe-e3", "spe-e5")).unwrap();
            let screen = options("2", ":use\n");
            assert!(screen.contains("require a native microsoft-licenses import"));
            assert!(screen.contains("isn't available") && !screen.contains(":use  preview"));
            for option in [":check", ":verify", ":audit"] {
                assert!(screen.contains(option));
            }
            assert!(options("3\nn", "").contains(":use  preview"));
            let err = run_home("10\noffice\n12\nspe-e5\n120\n").unwrap_err();
            assert!(
                err.to_string().contains("cannot combine these editions"),
                "{err}"
            );
            assert_eq!(
                fs::read_to_string("seatwise.d/office.toml").unwrap(),
                settings
            );
            fs::write("seatwise.d/other.toml", other).unwrap();
            let screen = options("3\nn", ":use\n");
            assert!(screen.contains("subscription conflict") && !screen.contains(":use  preview"));
            let repaired = run_home("10\noffice\n12\nspe-e5\n120\ny\n\n").unwrap();
            assert!(repaired.contains("Existing editions cannot be combined"));
            assert!(super::super::billing_profiles().is_ok());
        });
    }

    #[test]
    fn guided_import_checks_completed_days_and_vendor_history_before_asking_for_output() {
        let profile = Profile::parse(
            "review",
            "version=1\napplication='claude'\nworkspace='review'\n\
            account='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'\n[policy]\nplan='enterprise-usage'\n\
            coverage_days=180\nsignals=['last_claude_activity','last_other_use']\n\
            licenses.seat.inactive='review'",
        )
        .unwrap();
        let sources = profile.sources().unwrap();
        let source = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(NativeReport::Claude))
            .unwrap();
        let answers = format!(
            "{}\n2026-01-05\n180\n2026-12-20\n367\n180\n",
            crate::people::today()
        );
        let mut input = answers.as_bytes();
        let mut out = Vec::new();
        let result = super::super::prompt_import_window(
            &mut Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            },
            source,
            false,
        )
        .unwrap();
        assert_eq!(result, Some(("2026-12-20".parse().unwrap(), 180)));
        assert!(input.is_empty());
        let screen = String::from_utf8(out).unwrap();
        assert!(screen.contains("incomplete day") && screen.contains("2026-01-01"));
    }

    #[test]
    fn comparisons_use_profile_sources_and_only_ask_for_coverage_on_reports() {
        super::super::reader::tests::reader_workspace("comparison-inputs", check_comparison_inputs);
    }

    fn check_comparison_inputs() {
        use std::fs;

        fs::create_dir("ref").unwrap();
        fs::create_dir("incoming").unwrap();
        for path in [
            "roster.csv",
            "paid.csv",
            "sku.json",
            "ref.csv",
            "new.csv",
            "old.csv",
            "reader.csv",
            "incoming/memberships.csv",
        ] {
            fs::write(path, "not opened during setup").unwrap();
        }
        let choose = |settings: &str, answers: &str| {
            let profile = Profile::parse("ops", settings).unwrap();
            let mut screen = Vec::new();
            let mut input = answers.as_bytes();
            let request = comparison(
                &mut Terminal {
                    input: Some(&mut input),
                    out: &mut screen,
                    color: false,
                },
                "ops".into(),
                &profile,
            )
            .unwrap();
            assert!(input.is_empty());
            (request, String::from_utf8(screen).unwrap())
        };
        let workshop = include_str!("../../../examples/connector.toml");
        let (report, screen) = choose(
            workshop,
            "1\n120\n2026-01-31\nroster.csv\nref.csv\nnew.csv\n",
        );
        let report = report.unwrap();
        assert_eq!(
            (report.format.as_str(), report.period),
            ("signals-v1", Some(120))
        );
        assert!(!report.show_reference_pin && report.expect_reference_pin.is_none());
        let files = "2\n2026-01-31\nroster.csv\nref.csv\nnew.csv\n";
        let (capture, _) = choose(workshop, &format!("bad\n:pin\n0\n{files}"));
        assert!(capture.unwrap().show_reference_pin);
        let pin = "a".repeat(64);
        let (check, _) = choose(workshop, &format!(":check\n{pin}\n:pin\n99\n{files}"));
        assert_eq!(check.unwrap().expect_reference_pin.as_ref(), Some(&pin));
        let (freeze, _) = choose(workshop, &format!(":freeze\n0\n{files}"));
        assert!(freeze.unwrap().show_comparison_pin);
        let (replay, _) = choose(workshop, &format!(":replay\n{pin}\n:pin\n99\n{files}"));
        let replay = replay.unwrap();
        assert_eq!(replay.expect_comparison_pin, Some(pin));
        assert!(!replay.show_reference_pin && replay.expect_reference_pin.is_none());
        assert!(choose(workshop, ":replay\n\n").0.is_none());
        assert!(choose(workshop, ":freeze\n\n").0.is_none());
        assert!(choose(workshop, ":check\n\n").0.is_none());
        assert!(choose(workshop, ":pin\n\n").0.is_none());
        assert!(screen.contains("last_export") && !screen.contains("demo-team"));
        let (corrected, screen) = choose(
            workshop,
            "0\n1\n120\nbad\n2099-01-01\n2026-01-31\nmissing.csv\nref\nroster.csv\n\
             absent.csv\nref.csv\n./ref.csv\nincoming\nnew.csv\n",
        );
        assert_eq!(corrected.unwrap(), report);
        assert!(screen.contains("separate from the reference") && !screen.contains("missing.csv"));
        let (upgrade, screen) = choose(
            workshop,
            "4\n120\n2026-01-31\nroster.csv\nold.csv\nnew.csv\n",
        );
        let upgrade = upgrade.unwrap();
        assert_eq!(upgrade.format, "signals-v1-to-v2");
        assert_eq!(upgrade.period, Some(120));
        assert!(screen.contains("signals-v1 reference and signals-v2 candidate"));
        let pinned = workshop.replace(
            "[policy]",
            "[policy]\ncollector_spec_sha256='76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7'",
        );
        assert!(!choose(&pinned, "\n").1.contains("Collector upgrade"));
        assert!(
            choose(workshop, "2\n2026-01-31\nroster.csv\nref.csv\n\n")
                .0
                .is_none()
        );
        let (grants, screen) = choose(workshop, "2\n2026-01-31\nroster.csv\nref.csv\nnew.csv\n");
        let grants = grants.unwrap();
        assert_eq!(
            (grants.format.as_str(), grants.period),
            ("bound-flat", None)
        );
        assert!(!screen.contains("Continuous days"));
        let (directory, screen) = choose(
            "version=1\napplication='custom'\nworkspace='ops'\n\
             grants={assignments='roles.csv',memberships='effective.csv',group_links='groups.csv'}\n\
             [policy]\nowner='hybrid'\nlicenses.pro.inactive='keep'",
            "2\n2026-01-31\nroster.csv\nmissing\nref.csv\nref\n./ref\nincoming\n",
        );
        assert_eq!(directory.unwrap().format, "directory");
        assert!(screen.contains("assignments.csv, memberships.csv, group-links.csv"));
        assert!(
            screen.contains("existing export folder")
                && screen.contains("separate from the reference")
        );
        assert!(!screen.contains("Bound grants") && !screen.contains("roles.csv"));
        assert!(!screen.contains("Graph activity CSVs"));
        let suite = "version=1\napplication='microsoft-365'\nworkspace='ops'\n\
            account='10000000-0000-0000-0000-000000000001'\n\
            [policy]\nplan='spe-e5'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
            signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']";
        let prefix = "3\n120\n180\n2026-12-20\nroster.csv\n";
        assert!(choose(suite, &format!("{prefix}\n")).0.is_none());
        let (usage, screen) = choose(suite, &format!("{prefix}ref\nsku.json\nref.csv\nnew.csv\n"));
        let usage = usage.unwrap();
        assert_eq!(usage.format, "microsoft-usage");
        assert_eq!(usage.licenses.unwrap().to_str(), Some("sku.json"));
        assert!(screen.contains("90 or 180") && screen.contains("candidate Graph CSV"));
        assert!(screen.contains("Graph coverage periods"));
        let longer = format!("{suite}\nsignal_days.last_other_use=181");
        assert!(!choose(&longer, "\n").1.contains("Graph activity CSVs"));
        let miro = "version=1\napplication='miro'\nworkspace='boards'\naccount='987654321'\n\
            [policy]\nplan='enterprise-flp'\nsignals=['last_miro_activity','last_active']";
        let (request, screen) = choose(miro, "5\n2026-01-31\nroster.csv\nold.csv\nnew.csv\n");
        let request = request.unwrap();
        assert_eq!((request.format.as_str(), request.period), ("api", None));
        assert_eq!(request.as_of.to_string(), "2026-01-31");
        assert!(screen.contains("last_miro_activity") && screen.contains("last_active"));
        assert!(!screen.contains("Continuous days") && !screen.contains("987654321"));
        assert!(!screen.contains("Native report vs"));
        assert!(
            choose(miro, "5\n2026-01-31\nroster.csv\nold.csv\n\n")
                .0
                .is_none()
        );
        assert!(
            !choose(&miro.replace("enterprise-flp", "free"), "\n")
                .1
                .contains("Saved app fetch")
        );
        let office = "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
            [policy]\nplan='business-standard'\nsignals=['last_login','last_active']\n\
            licenses.business-standard.inactive='review'";
        assert!(choose(office, "7\n\n").0.is_none());
        let (request, screen) = choose(
            office,
            "7\n120\n2026-01-31\npaid.csv\nsku.json\nreader.csv\n",
        );
        let request = request.unwrap();
        assert_eq!(
            (request.format.as_str(), request.period),
            ("native-to-api", Some(120))
        );
        assert_eq!(request.reference.to_str(), Some("sku.json"));
        assert!(screen.contains("licenses_assigned") && screen.contains("omit service_events"));
        assert!(
            screen.contains("reference native report")
                && screen.contains("candidate app fetch CSV")
        );
        assert!(!screen.contains("Optional service_events") && !screen.contains("C123"));
        let offline = "version=1\napplication='salesforce'\nworkspace='crm'\naccount='00D000000000001EAA'\n\
            [policy]\nplan='enterprise'\nsignals=['last_login','last_active']\nlicenses.salesforce.inactive='review'";
        let (_, screen) = choose(offline, "\n");
        assert!(screen.contains("Native report vs saved app fetch CSV (offline)"));
        assert!(!screen.contains("00D000000000001EAA"));
        let claude = "version=1\napplication='claude'\nworkspace='ops'\n\
            account='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'\n[policy]\nplan='enterprise-usage'\n\
            coverage_days=180\nsignals=['last_claude_activity','last_other_use']\n\
            licenses.seat.inactive='review'";
        let (request, screen) = choose(
            claude,
            "2\n180\n2026-01-05\n180\n2026-12-20\nroster.csv\nref.csv\nnew.csv\n",
        );
        assert!(screen.contains("2026-01-01"));
        assert_eq!(request.unwrap().as_of.to_string(), "2026-12-20");
    }

    #[test]
    fn incomplete_home_names_only_missing_sources_and_accepts_setup() {
        let entries = ["daily", "sales", "support", "west", "work", "xray", "yard"].map(|key| {
            let inbox = if key == "daily" {
                "inbox='private'"
            } else {
                ""
            };
            let text =
                format!("version=1\napplication='custom'\nworkspace='{key}'\n{inbox}\n[policy]");
            (key.to_owned(), Profile::parse(key, &text).unwrap())
        });
        let mut out = Vec::new();
        let mut input = &b":setup\n:days\n?private\nsales\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        super::super::overview(&mut ui, &entries).unwrap();
        assert_eq!(home_choice(&mut ui, &entries).unwrap(), ":setup");
        assert_eq!(home_choice(&mut ui, &entries).unwrap(), ":days");
        assert_eq!(home_choice(&mut ui, &entries).unwrap(), "sales");
        let screen = String::from_utf8(out).unwrap();
        assert!(screen.contains("(6 of 7): sales, support, west, work, xray, ..."));
        assert!(screen.contains("No matching tasks"));
        assert!(!screen.contains("private") && !screen.contains("yard"));
    }

    #[test]
    fn task_search_shows_nested_choices_without_opening_a_task() {
        let mut input = &b"?Drift  OKTA\n?verify csv\n?renewal savings\n?scheduled dates\n?private@example.com\n21\n?demo\n\n"[..];
        let mut out = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "21");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "");
        let screen = String::from_utf8(out).unwrap();
        assert!(screen.contains("21  Prepare assignment") && screen.contains(":drift across days"));
        assert!(screen.contains("13  Prepare") && screen.contains(":verify a saved CSV"));
        assert!(screen.contains("24  Prepare") && screen.contains(":quantities"));
        assert!(screen.contains(":days  Plan scheduled collection"));
        assert!(!screen.contains("Check all scheduled audit inputs"));
        assert_eq!(screen.matches("No matching tasks").count(), 1);
        assert!(!screen.contains("private@example.com"));
    }

    #[test]
    fn first_run_is_compact_but_keeps_advanced_shortcuts() {
        let mut out = Vec::new();
        let mut input = &b"32\n21\nmissing\n?\n22\n:list\n:refresh\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "32");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "21");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "22");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), ":list");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), ":refresh");
        let screen = String::from_utf8(out).unwrap();
        let (initial, expanded) = screen.split_once("Choose a task number").unwrap();
        assert!(
            initial.contains("Connect an application")
                && initial.contains("Try a sample audit")
                && initial.contains(":home  Create or open Seatwise Workspace")
                && !initial.contains("Audit one profile")
        );
        assert!(
            expanded.contains("Compare a middleware dry run")
                && expanded.contains("Audit one profile")
        );
    }
}
