//! Read execution artifacts without loading provider settings or credentials.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::apps::handoff::check_directory;
use crate::cli::managed::{read_artifact, read_snapshot, receipt};
use crate::cli::{Result, Terminal, today};
use crate::receipts::{self, Batch, ObservationSummary, Observations, ReviewedBatch, State};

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
    /// Compare all People and directory records before and after a plan-backed batch.
    #[arg(long, requires_all = ["plan", "observed_sha256"], value_name = "DIR")]
    observed: Option<PathBuf>,
    /// Independently retained SHA-256 of observations.json in that directory.
    #[arg(long, requires = "observed")]
    observed_sha256: Option<String>,
    /// Print only the UTC day, provider, terminal state and aggregate counts as JSON.
    #[arg(long)]
    json: bool,
}

impl CheckReceipt {
    fn compare(&self, batch: &ReviewedBatch) -> Result<Option<ObservationSummary>> {
        let Some(dir) = &self.observed else {
            return Ok(None);
        };
        let paths = [
            "before.csv",
            "before-directory.csv",
            "after.csv",
            "after-directory.csv",
        ];
        check_directory(dir, &paths.map(str::to_owned).into())
            .map_err(|_| "expected only the four original observation CSVs in a trusted directory without links")?;
        let manifest = dir.join("observations.json");
        if !manifest.symlink_metadata()?.is_file() {
            return Err("expected a regular observations.json file, not a link".into());
        }
        let [before, before_directory, after, after_directory] = paths.map(|name| dir.join(name));
        let files = Observations {
            manifest: &read_artifact(&manifest, "observation manifest", 1)?,
            manifest_sha256: self
                .observed_sha256
                .as_deref()
                .ok_or("missing --observed-sha256")?,
            before: &read_artifact(&before, "original People export", 64)?,
            before_directory: &read_artifact(&before_directory, "original directory", 64)?,
            after: &read_artifact(&after, "observed People export", 64)?,
            after_directory: &read_artifact(&after_directory, "observed directory", 64)?,
        };
        Ok(Some(batch.compare(files, jiff::Timestamp::now())?))
    }

    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let snapshot = read_snapshot(&self.snapshot)?;
        let receipt = read_artifact(&self.receipt, "receipt", 2)?;
        let (summary, observations) = match (&self.plan, &self.plan_sha256) {
            (None, None) if self.observed.is_none() => (
                receipts::replay(
                    &snapshot,
                    &self.snapshot_sha256,
                    &receipt,
                    &self.receipt_sha256,
                    today(),
                )?,
                None,
            ),
            (Some(path), Some(pin)) => {
                let batch = ReviewedBatch::parse_pinned(
                    &snapshot,
                    &self.snapshot_sha256,
                    &receipt,
                    &self.receipt_sha256,
                    &read_artifact(path, "review plan", receipts::PLAN_MIB)?,
                    pin,
                    today(),
                )?;
                (batch.summary(), self.compare(&batch)?)
            }
            _ => return Err("provide both --plan and --plan-sha256".into()),
        };
        if self.json {
            let mut report = serde_json::to_value(&summary)?;
            report["version"] = if let Some(ref results) = observations {
                report["observations"] = serde_json::to_value(results)?;
                3
            } else if summary.reviewed_proposals.is_some() {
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
            if let Some(ref results) = observations {
                writeln!(
                    ui.out,
                    "Observed {} UTC | {} additional identities",
                    results.observed_date, results.added
                )?;
                for (label, group) in [
                    ("Selected vs targets", &results.selected),
                    ("Others vs original seats", &results.unselected),
                ] {
                    writeln!(
                        ui.out,
                        "  {label}: {} matched, {} differ, {} missing",
                        group.matched, group.differs, group.missing
                    )?;
                }
            }
            writeln!(
                ui.out,
                "Historical outcomes only. Verify current access separately; do not retry the batch."
            )?;
        }
        Ok(
            if summary.state == State::Completed
                && !observations
                    .as_ref()
                    .is_some_and(ObservationSummary::needs_review)
            {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(3)
            },
        )
    }
}
