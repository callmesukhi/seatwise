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
    /// Original full preview. Required for v2 approvals, not accepted for v1.
    #[arg(long, requires = "plan_sha256", value_name = "JSON")]
    plan: Option<PathBuf>,
    /// Independently retained SHA-256 of the full preview.
    #[arg(long, requires = "plan")]
    plan_sha256: Option<String>,
    /// Print only the UTC day, provider, terminal state and aggregate counts as JSON.
    #[arg(long)]
    json: bool,
}

impl CheckReceipt {
    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let snapshot = read_snapshot(&self.snapshot)?;
        let receipt = read_artifact(&self.receipt, "receipt", 2)?;
        let summary = match (&self.plan, &self.plan_sha256) {
            (None, None) => receipts::replay(
                &snapshot,
                &self.snapshot_sha256,
                &receipt,
                &self.receipt_sha256,
                today(),
            )?,
            (Some(path), Some(pin)) => receipts::replay_with_plan(
                &snapshot,
                &self.snapshot_sha256,
                &receipt,
                &self.receipt_sha256,
                &read_artifact(path, "review plan", receipts::PLAN_MIB)?,
                pin,
                today(),
            )?,
            _ => return Err("provide both --plan and --plan-sha256".into()),
        };
        if self.json {
            let mut report = serde_json::to_value(&summary)?;
            report["version"] = if summary.reviewed_proposals.is_some() {
                2
            } else {
                1
            }
            .into();
            report["kind"] = "native_receipt_replay".into();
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
            if let Some(count) = summary.reviewed_proposals {
                writeln!(
                    ui.out,
                    "  Selected {} of {count} proposals from the checked plan",
                    summary.counts.values().sum::<usize>()
                )?;
            }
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
