//! Commercial quantities never enter the assignment workspace.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;
use serde_json::json;

use super::{
    ROOT, Result, Terminal, compare_plans, handoff::prompt_artifacts, parse_date, wizard,
    write_private_file,
};
use crate::apps::{self, Application, Collection, capacity};
use crate::cli::managed::read_artifact;
use crate::people::today;

/// Standalone commercial agreement and statement check.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("evidence").args(["statement", "template"]).required(true)))]
pub struct Options {
    /// Catalog key: crowdstrike, jamf or workday.
    application: String,
    /// Separate capacity contract v1, not a named-seat profile.
    #[arg(long, value_name = "TOML")]
    contract: PathBuf,
    /// Completed capacity_statement v1 without individual records.
    #[arg(long, value_name = "JSON")]
    statement: Option<PathBuf>,
    /// Write a new private statement with the subscription label but no observed count.
    #[arg(long, value_name = "JSON", conflicts_with = "json")]
    template: Option<PathBuf>,
    /// Expected statement day in UTC.
    #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
    as_of: Date,
    /// Print aggregate quantities without the subscription label.
    #[arg(long)]
    json: bool,
}

pub(super) fn hint(ui: &mut Terminal<'_>, app: &Application) -> Result<()> {
    writeln!(
        ui.out,
        "Only listed meters are supported. No named-seat profile or activity import."
    )?;
    writeln!(
        ui.out,
        "  seatwise app capacity {} --contract FILE.toml --statement FILE.json --as-of YYYY-MM-DD",
        app.id
    )?;
    writeln!(
        ui.out,
        "  Use --template NEW.json instead of --statement to prepare a blank statement."
    )?;
    Ok(())
}

fn basis(cumulative: bool) -> &'static str {
    if cumulative {
        "term to date"
    } else {
        "snapshot"
    }
}

pub(super) fn requirements(meter: capacity::Meter) -> String {
    let term = if meter.annual { ", annual term" } else { "" };
    let maximum = meter
        .maximum_purchase
        .map_or(String::new(), |n| format!(", maximum {n}"));
    format!(
        "{} ({}{term}), minimum purchase {}{maximum}",
        meter.unit,
        basis(meter.cumulative),
        meter.minimum_purchase
    )
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    write_private_file(path, "capacity file", |mut file| {
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })
}

fn application(key: &str) -> Result<&'static Application> {
    apps::find(key)
        .filter(|app| app.collection == Collection::Capacity)
        .ok_or_else(|| "choose a capacity application: crowdstrike, jamf or workday".into())
}

fn quantities(ui: &mut Terminal<'_>, comparison: &capacity::Comparison) -> Result<()> {
    writeln!(
        ui.out,
        "Purchased: {} | Observed: {} | Above purchase: {} | Below purchase: {}",
        comparison.purchased,
        comparison.observed,
        comparison.above_purchase,
        comparison.below_purchase
    )?;
    Ok(())
}

const LIMITS: &str =
    "Quantities only, not a bill, savings estimate or compliance finding. No changes.";

impl Options {
    pub(super) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let app = application(&self.application)?;
        let contract = read_artifact(&self.contract, "capacity contract", 1)?;
        let statement = match (&self.statement, &self.template) {
            (None, Some(path)) if !self.json => {
                if !path.extension().is_some_and(|e| e == "json") {
                    return Err("choose a new .json file for the private statement".into());
                }
                let blank = capacity::template(app.id, &contract, self.as_of, today())?;
                save(path, &blank)?;
                writeln!(
                    ui.out,
                    "Private template saved. Verify the subscription, unit and dates against the independent report. Fill observed and set complete to true only after checking full coverage."
                )?;
                return Ok(());
            }
            (Some(path), None) => read_artifact(path, "capacity statement", 1)?,
            _ => return Err("choose either --statement [--json] or --template".into()),
        };
        let comparison = capacity::reconcile(app.id, &contract, &statement, self.as_of, today())?;
        if self.json {
            writeln!(
                ui.out,
                "{}",
                json!({
                    "kind": "capacity_comparison", "version": 1, "catalog_version": apps::CATALOG_VERSION,
                    "application": app.id, "as_of": self.as_of.to_string(), "comparison": comparison,
                })
            )?;
        } else {
            writeln!(
                ui.out,
                "{} / {} | {} | {} | {} UTC",
                app.name,
                comparison.plan,
                comparison.unit,
                basis(comparison.cumulative),
                self.as_of
            )?;
            quantities(ui, &comparison)?;
            writeln!(ui.out, "{LIMITS}")?;
        }
        Ok(())
    }
}

fn new_contract(ui: &mut Terminal<'_>, app: &Application) -> Result<Option<PathBuf>> {
    let Some(plan) = wizard::choose_plan(ui, app, "unknown")? else {
        return Ok(None);
    };
    let Some(meter) = app.capabilities(&plan).capacity else {
        writeln!(
            ui.out,
            "No contract saved. Check the commercial unit on the order first."
        )?;
        return Ok(None);
    };
    ui.step("Use one verified order. Press Enter at any prompt to cancel.")?;
    let Some([account, start, end, quantity, path]) = prompt_artifacts(
        ui,
        [
            "Unique non-secret subscription label (letters, digits or hyphens):",
            "First covered day YYYY-MM-DD:",
            "First day NOT covered YYYY-MM-DD:",
            "Whole units purchased:",
            "New private .toml path outside seatwise.d:",
        ],
    )?
    else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    if !path.extension().is_some_and(|e| e == "toml")
        || path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(crate::config::DEFAULT_FILE_NAME))
        || path
            .iter()
            .chain(parent.iter())
            .any(|s| s.eq_ignore_ascii_case(ROOT))
    {
        return Err("use a separate .toml file outside seatwise.d, not seatwise.toml".into());
    }
    let purchased = quantity
        .parse()
        .map_err(|_| "enter a whole purchase quantity")?;
    let text = capacity::contract(
        app.id,
        &plan,
        &account,
        parse_date(&start)?,
        parse_date(&end)?,
        purchased,
    )?;
    writeln!(
        ui.out,
        "{plan}: {purchased} {} | {start} to {end} (exclusive)",
        meter.unit
    )?;
    if !ui.confirm("Save this private capacity contract?", false)? {
        return Ok(None);
    }
    save(&path, text.as_bytes())?;
    writeln!(
        ui.out,
        "Contract saved. Reuse this path for the same subscription term."
    )?;
    Ok(Some(path))
}

pub(super) fn guided(ui: &mut Terminal<'_>, app: &Application) -> Result<()> {
    compare_plans(ui, app)?;
    let contract = match ui
        .prompt("Capacity contract TOML or :new (Enter to cancel):")?
        .as_str()
    {
        "" => return Ok(()),
        ":new" => match new_contract(ui, app)? {
            Some(path) => path,
            None => return Ok(()),
        },
        path => PathBuf::from(path),
    };
    let Some([statement, day]) = prompt_artifacts(
        ui,
        [
            "Complete aggregate statement JSON or :template (Enter to stop):",
            "Expected UTC statement day YYYY-MM-DD (Enter to cancel):",
        ],
    )?
    else {
        return Ok(());
    };
    let as_of = parse_date(&day)?;
    let (statement, template) = if statement == ":template" {
        let path = ui.prompt("New private statement .json path (Enter to cancel):")?;
        if path.is_empty()
            || !ui.confirm(
                "Save a blank statement including the subscription label?",
                false,
            )?
        {
            return Ok(());
        }
        (None, Some(PathBuf::from(path)))
    } else {
        (Some(PathBuf::from(statement)), None)
    };
    Options {
        application: app.id.into(),
        contract,
        statement,
        template,
        as_of,
        json: false,
    }
    .run(ui)
}

/// A report for explicitly supplied subscriptions on common statement dates.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("measurements").args(["pair", "history"]).required(true)))]
pub struct Overview {
    /// One statement per subscription. Repeat in the desired report order.
    #[arg(long, num_args = 3, value_names = ["APPLICATION", "CONTRACT_TOML", "STATEMENT_JSON"])]
    pair: Vec<OsString>,
    /// Two statements per subscription in the same term. Repeat instead of --pair.
    #[arg(long, requires = "since", num_args = 4, value_names = ["APPLICATION", "CONTRACT_TOML", "EARLIER_JSON", "LATER_JSON"])]
    history: Vec<OsString>,
    /// Expected UTC day of all earlier statements.
    #[arg(long, requires = "history", conflicts_with = "pair", value_name = "YYYY-MM-DD", value_parser = parse_date)]
    since: Option<Date>,
    /// Expected UTC day of the latest statements.
    #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
    as_of: Date,
    /// Print JSON without paths or account labels.
    #[arg(long)]
    json: bool,
    /// New private .json report.
    #[arg(long)]
    export: Option<PathBuf>,
}

fn include_pair(
    batch: capacity::Batch,
    pair: &[OsString],
    since: Option<Date>,
) -> Result<capacity::Batch> {
    let [key, contract, statements @ ..] = pair else {
        return Err("expected application and contract TOML".into());
    };
    let app = application(key.to_str().ok_or("expected a catalog key")?)?;
    let terms = read_artifact(Path::new(contract), "capacity contract", 1)?;
    let read = |file: &OsString| read_artifact(Path::new(file), "capacity statement", 1);
    match (since, statements) {
        (None, [current]) => Ok(batch.with_statement(app.id, &terms, &read(current)?)?),
        (Some(day), [previous, current]) => {
            Ok(batch.with_history(app.id, &terms, day, &read(previous)?, &read(current)?)?)
        }
        _ => Err("expected one statement per requested day".into()),
    }
}

impl Overview {
    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let inputs = match (self.since, self.pair.is_empty(), self.history.is_empty()) {
            (None, false, true) => self.pair.chunks(3),
            (Some(_), true, false) => self.history.chunks(4),
            _ => return Err("choose --pair or supply --history with --since".into()),
        };
        let mut batch = capacity::Batch::new(self.as_of, today());
        for (i, pair) in inputs.enumerate() {
            batch = include_pair(batch, pair, self.since)
                .map_err(|e| format!("pair {}: {e}", i + 1))?;
        }
        let overview = batch.finish()?;
        if let Some(path) = &self.export {
            super::export_json(path, &overview)?;
        }
        if self.json {
            writeln!(ui.out, "{}", serde_json::to_string(&overview)?)?;
            return Ok(());
        }
        writeln!(
            ui.out,
            "{} UTC | Selected contracts: {} | Contracts above purchase: {} | Contracts below purchase: {}",
            self.as_of,
            overview.contracts.len(),
            overview.contracts_above_purchase,
            overview.contracts_below_purchase
        )?;
        if let Some(day) = overview.since {
            writeln!(ui.out, "Earlier statement: {day} UTC")?;
        }
        for (i, row) in overview.contracts.iter().enumerate() {
            let c = &row.comparison;
            writeln!(
                ui.out,
                "\nPair {}: {} / {} | {} | {}",
                i + 1,
                row.application,
                c.plan,
                c.unit,
                basis(c.cumulative)
            )?;
            quantities(ui, c)?;
            match &row.movement {
                Some(capacity::Movement::Snapshot {
                    previous_observed,
                    net_change,
                }) => {
                    writeln!(
                        ui.out,
                        "Earlier snapshot: {previous_observed} | Net change: {net_change:+}"
                    )?;
                }
                Some(capacity::Movement::Cumulative {
                    previous_observed,
                    additional_consumed,
                }) => {
                    writeln!(
                        ui.out,
                        "Earlier term to date: {previous_observed} | Additional consumption: {additional_consumed}"
                    )?;
                }
                None => {}
            }
            writeln!(
                ui.out,
                "Term: {} to {} (exclusive) | Covered days left: {} (including statement day)",
                row.starts_on, row.ends_before, row.covered_days_left
            )?;
        }
        writeln!(ui.out, "{LIMITS}")?;
        Ok(())
    }
}

pub(super) fn guided_overview(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step("Use task 1 to prepare files. Supply complete statements for every subscription.")?;
    let day = ui.prompt(
        "Expected UTC statement day YYYY-MM-DD (:history for two dates, Enter to cancel):",
    )?;
    if day.is_empty() {
        return Ok(());
    }
    let (since, as_of) = if day == ":history" {
        let Some([earlier, later]) = prompt_artifacts(
            ui,
            [
                "Earlier UTC statement day YYYY-MM-DD (Enter to cancel):",
                "Later UTC statement day YYYY-MM-DD (Enter to cancel):",
            ],
        )?
        else {
            return Ok(());
        };
        (Some(parse_date(&earlier)?), parse_date(&later)?)
    } else {
        (None, parse_date(&day)?)
    };
    let mut pair = Vec::new();
    let mut history = Vec::new();
    loop {
        let Some([key, contract]) = prompt_artifacts(
            ui,
            [
                "Application key (crowdstrike, jamf or workday; Enter to cancel):",
                "Contract TOML path (Enter to cancel):",
            ],
        )?
        else {
            return Ok(());
        };
        if since.is_some() {
            let Some([earlier, later]) = prompt_artifacts(
                ui,
                [
                    "Earlier completed statement JSON path (Enter to cancel):",
                    "Later completed statement JSON path (Enter to cancel):",
                ],
            )?
            else {
                return Ok(());
            };
            history.extend([key, contract, earlier, later].map(OsString::from));
        } else {
            let statement = ui.prompt("Completed statement JSON path (Enter to cancel):")?;
            if statement.is_empty() {
                return Ok(());
            }
            pair.extend([key, contract, statement].map(OsString::from));
        }
        if !ui.confirm("Add another subscription?", false)? {
            break;
        }
    }
    Overview {
        pair,
        history,
        since,
        as_of,
        json: false,
        export: None,
    }
    .run(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_capacity_cancels_the_entire_history_before_reading_files() {
        let mut answers = &b":history\n2026-11-30\n2026-12-20\njamf\nfleet.toml\nbefore.json\nafter.json\ny\nworkday\npool.toml\ncredits.json\n\n"[..];
        let mut out = Vec::new();
        guided_overview(&mut Terminal {
            input: Some(&mut answers),
            out: &mut out,
            color: false,
        })
        .unwrap();
        let log = String::from_utf8(out).unwrap();
        assert_eq!(log.matches("Later completed statement").count(), 2);
        assert!(!log.contains("Selected contracts:"));
    }

    #[test]
    fn guided_capacity_requires_a_known_meter_and_separate_file_confirmations() {
        let root = std::env::temp_dir().join(format!("seatwise-capacity-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let contract = root.join("fleet.toml");
        let template = root.join("fleet.json");
        let run = |answers: &str| {
            let mut out = Vec::new();
            let mut input = answers.as_bytes();
            let mut ui = Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            };
            guided(&mut ui, apps::find("jamf").unwrap()).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert!(run(":new\n0\n").contains("No contract saved"));
        let new = format!(
            ":new\n2\nmobile42\n2025-01-01\n2026-01-01\n28\n{}\n",
            contract.display()
        );
        let blank = format!(":template\n2025-11-30\n{}\n", template.display());
        run(&format!("{new}\n"));
        assert!(!contract.exists());
        run(&format!("{new}y\n{blank}\n"));
        assert!(contract.exists() && !template.exists());
        let log = run(&format!("{}\n{blank}y\n", contract.display()));
        assert!(log.contains("Private template saved") && !log.contains("mobile42"));
        let statement: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&template).unwrap()).unwrap();
        assert_eq!(statement["unit"], "mobile_device");
        assert_eq!(statement["account"], "mobile42");
        std::fs::remove_file(template).unwrap();
        std::fs::remove_file(contract).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
