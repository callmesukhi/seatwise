//! Read execution artifacts without loading provider settings or credentials.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::managed::{read_artifact, read_snapshot, receipt};
use crate::cli::{Result, Terminal, today};
use crate::receipts::{self, Batch, State};

pub(in crate::cli) fn load(path: &Path) -> Result<Batch> {
    let snapshot = read_snapshot(path)?;
    let receipt = read_artifact(&receipt::path(path), "receipt", 2)?;
    receipts::parse(&snapshot, &receipt).ok_or_else(|| receipts::INVALID.into())
}

/// Historical native batch inputs, separate from mapped assignment comparisons.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CheckReceipt {
    /// Original pre-change JSON from a native provider batch.
    #[arg(long)]
    snapshot: PathBuf,
    /// Independently retained SHA-256 of the original snapshot.
    #[arg(long)]
    snapshot_sha256: String,
    /// Original append-only JSONL execution log.
    #[arg(long)]
    receipt: PathBuf,
    /// Independently retained SHA-256 of the execution log.
    #[arg(long)]
    receipt_sha256: String,
    /// Print only the UTC day, provider, terminal state and aggregate outcomes as JSON.
    #[arg(long)]
    json: bool,
}

impl CheckReceipt {
    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let summary = receipts::replay(
            &read_snapshot(&self.snapshot)?,
            &self.snapshot_sha256,
            &read_artifact(&self.receipt, "receipt", 2)?,
            &self.receipt_sha256,
            today(),
        )?;
        if self.json {
            let report = serde_json::json!({
                "version": 1, "kind": "native_receipt_replay",
                "date": summary.date, "provider": summary.provider,
                "state": summary.state, "stopped_step": summary.stopped_step, "counts": summary.counts,
            });
            writeln!(ui.out, "{report}")?;
        } else {
            let state = match summary.state {
                State::Completed => "completed",
                State::Stopped => "stopped",
                State::Interrupted => "interrupted",
            };
            writeln!(
                ui.out,
                "{} UTC | {} | {state}",
                summary.date, summary.provider
            )?;
            if let Some(step) = summary.stopped_step {
                writeln!(ui.out, "  Stopped at: {}", step.replace('_', " "))?;
            }
            for (outcome, count) in summary.counts {
                writeln!(ui.out, "  {count} {outcome}")?;
            }
            writeln!(
                ui.out,
                "Historical outcomes only. Verify current access separately; do not retry the batch."
            )?;
        }
        Ok(if summary.state == State::Completed {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}
