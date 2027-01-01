//! Reproduce archived comparisons without loading today's profiles or credentials.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use serde::Serialize;

use super::{Result, Terminal, check_directory, read_artifact, today};
use crate::apps::verification::{Outcomes, Replay, ReplaySummary};

/// Historical, read-only comparison inputs. No date or scope overrides.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Options {
    /// Original manual worklist, bundle or private workflow request.
    #[arg(long)]
    worklist: PathBuf,
    /// Private pre-change assignment snapshot.
    #[arg(long)]
    snapshot: PathBuf,
    /// SHA-256 recorded independently when the snapshot was saved.
    #[arg(long)]
    snapshot_sha256: String,
    /// Original v3-v6 comparison JSON from verify --snapshot.
    #[arg(long)]
    receipt: PathBuf,
    /// SHA-256 recorded independently when the receipt was saved.
    #[arg(long)]
    receipt_sha256: String,
    /// Exact original CSV, or directory of PROFILE.csv files for a portfolio.
    #[arg(long)]
    observed: PathBuf,
    /// Independent workflow grant observations for a whole-inventory middleware receipt.
    #[arg(long, requires = "middleware_sha256", value_name = "JSON")]
    middleware_observed: Option<PathBuf>,
    /// Separately retained digest of the workflow observations, not the simulation.
    #[arg(long, requires = "middleware_observed", value_name = "SHA256")]
    middleware_sha256: Option<String>,
    /// Print only historical dates, scope and grouped assignment counts.
    #[arg(long)]
    json: bool,
}

impl Options {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let replay = Replay::parse_pinned(
            &read_artifact(&self.snapshot, "assignment snapshot", 64)?,
            &self.snapshot_sha256,
            &read_artifact(&self.worklist, "original worklist", 64)?,
            &read_artifact(&self.receipt, "comparison receipt", 64)?,
            &self.receipt_sha256,
            today(),
        )?;
        let (summary, middleware, exact) =
            match (&self.middleware_observed, &self.middleware_sha256) {
                (Some(path), Some(pin)) if !replay.is_portfolio() => {
                    let both = replay.check_with_middleware(
                        &read_artifact(&self.observed, "original effective-access CSV", 64)?,
                        &read_artifact(path, "middleware observations", 16)?,
                        pin,
                    )?;
                    let exact = both.exact_match();
                    (both.effective, Some(both.middleware), exact)
                }
                (None, None) => {
                    if replay.is_portfolio() {
                        let expected = replay.profiles().map(|key| format!("{key}.csv")).collect();
                        check_directory(&self.observed, &expected)?;
                    }
                    let result = replay.check_with(|key| {
                        let path = if replay.is_portfolio() {
                            self.observed.join(format!("{key}.csv"))
                        } else {
                            self.observed.clone()
                        };
                        read_artifact(&path, "original effective-access CSV", 64)
                            .map_err(|e| e.to_string())
                    })?;
                    let exact = result.needs_review == 0;
                    (result, None, exact)
                }
                _ => {
                    return Err(
                        "supply both middleware options for a single workflow receipt".into(),
                    );
                }
            };
        if self.json {
            if let Some(grants) = &middleware {
                let report = serde_json::json!({
                    "kind": "historical_receipt_replay", "version": 2, "exact_match": exact,
                    "effective": summary, "middleware": grants,
                });
                writeln!(ui.out, "{report}")?;
            } else {
                #[derive(Serialize)]
                struct Report<'a> {
                    kind: &'static str,
                    version: u8,
                    #[serde(flatten)]
                    summary: &'a ReplaySummary,
                }
                let report = Report {
                    kind: "historical_receipt_replay",
                    version: 1,
                    summary: &summary,
                };
                writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
            }
        } else {
            writeln!(
                ui.out,
                "Reproduced receipt v{} from {} UTC | {} matched | {} need review",
                summary.receipt_version,
                summary.observed_date,
                summary.matched,
                summary.needs_review
            )?;
            for (app, counts) in &summary.applications {
                display(ui, app, "selected", &counts.selected)?;
                if let Some(other) = &counts.unselected {
                    display(ui, app, "unselected", other)?;
                }
            }
            if summary.coverage == crate::apps::verification::Coverage::Selection {
                writeln!(
                    ui.out,
                    "Selection only. Other assignments were not counted."
                )?;
            }
            if let Some(grants) = middleware {
                writeln!(
                    ui.out,
                    "Middleware grants: {} matched | {} differ | {} incomplete | {} unexpected effects",
                    grants.matched, grants.differs, grants.incomplete, grants.unexpected
                )?;
            }
            writeln!(
                ui.out,
                "Historical evidence only. Not current access, proof of execution or savings."
            )?;
        }
        Ok(if exact {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}

fn display(ui: &mut Terminal<'_>, app: &str, scope: &str, c: &Outcomes) -> Result<()> {
    writeln!(
        ui.out,
        "{app} / {scope}: {} matched | {} differ | {} incomplete | {} require access review",
        c.matched, c.differs, c.incomplete, c.access_review
    )?;
    Ok(())
}

pub(super) fn guided(ui: &mut Terminal<'_>, middleware: bool) -> Result<()> {
    ui.step("Replay historical evidence only. Use independently saved digests. Enter cancels.")?;
    let prompts = [
        "Original worklist or workflow request JSON:",
        "Original assignment snapshot JSON:",
        "Snapshot SHA-256:",
        "Original comparison receipt JSON:",
        "Receipt SHA-256:",
        "Original observation CSV or portfolio observation directory:",
    ];
    let mut answers = prompts.map(|_| String::new());
    for (prompt, answer) in prompts.into_iter().zip(&mut answers) {
        *answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(());
        }
    }
    let [
        worklist,
        snapshot,
        snapshot_sha256,
        receipt,
        receipt_sha256,
        observed,
    ] = answers;
    let (middleware_observed, middleware_sha256) = if middleware {
        let path = ui.prompt("Independent middleware grant observations JSON (not a dry run):")?;
        if path.is_empty() {
            return Ok(());
        }
        let pin = ui.prompt("Middleware observations SHA-256:")?;
        if pin.is_empty() {
            return Ok(());
        }
        (Some(path.into()), Some(pin))
    } else {
        (None, None)
    };
    let options = Options {
        worklist: worklist.into(),
        snapshot: snapshot.into(),
        snapshot_sha256,
        receipt: receipt.into(),
        receipt_sha256,
        observed: observed.into(),
        middleware_observed,
        middleware_sha256,
        json: false,
    };
    if options.run(ui)? != ExitCode::SUCCESS {
        writeln!(
            ui.out,
            "Investigate the unresolved outcomes. Do not retry a change from this receipt."
        )?;
    }
    Ok(())
}
