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
        if replay.is_portfolio() {
            let expected = replay.profiles().map(|key| format!("{key}.csv")).collect();
            check_directory(&self.observed, &expected)?;
        }
        let summary = replay.check_with(|key| {
            let path = if replay.is_portfolio() {
                self.observed.join(format!("{key}.csv"))
            } else {
                self.observed.clone()
            };
            read_artifact(&path, "original effective-access CSV", 64).map_err(|e| e.to_string())
        })?;
        if self.json {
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
            writeln!(
                ui.out,
                "Historical evidence only. Not current access, proof of execution or savings."
            )?;
        }
        Ok(if summary.needs_review == 0 {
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

pub(super) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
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
    let options = Options {
        worklist: worklist.into(),
        snapshot: snapshot.into(),
        snapshot_sha256,
        receipt: receipt.into(),
        receipt_sha256,
        observed: observed.into(),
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
