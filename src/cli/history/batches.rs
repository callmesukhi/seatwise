//! Read execution artifacts without opening provider sessions or credentials.

mod guided;
pub(in crate::cli) use guided::guided;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::apps::handoff::check_directory;
use crate::cli::managed::{read_artifact, read_snapshot, receipt};
use crate::cli::{Result, Terminal, today, write_private_file};
use crate::receipts::{
    self, Batch, ObservationSummary, Observations, PilotCase, PilotReport, PolicyInputs,
    PolicySummary, Population, ReplaySummary, ReviewedBatch, State,
};

pub(in crate::cli) fn load(path: &Path) -> Result<Batch> {
    let snapshot = read_snapshot(path)?;
    let receipt = read_artifact(&receipt::path(path), "receipt", 2)?;
    receipts::parse(&snapshot, &receipt).ok_or_else(|| receipts::INVALID.into())
}

#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
struct BatchInputs {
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
}

/// Historical native batch inputs, separate from mapped assignment comparisons.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CheckReceipt {
    #[command(flatten)]
    inputs: BatchInputs,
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
    /// Also check independent Okta or Entra groups and effective grants for the full preview.
    #[arg(long, requires_all = ["observed", "idp_sha256"], value_name = "JSON")]
    idp_observed: Option<PathBuf>,
    /// Independently retained SHA-256 of the IdP observations.
    #[arg(long, requires = "idp_observed")]
    idp_sha256: Option<String>,
    #[command(flatten)]
    policy: OriginalPolicy,
    /// Check one expected move (e.g. okta:Full:View) with original policy and all observations.
    /// Okta and Entra also require pinned IdP evidence. A skip is not a verified pilot move.
    #[arg(long, requires_all = ["plan", "original_policy", "observed"], value_name = "PROVIDER:FROM:TO")]
    pilot: Option<PilotCase>,
    /// Print aggregate JSON without identities or hashes. Pilot checks include the expected move.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, clap::Args)]
struct OriginalPolicy {
    /// Recompute reviewed decisions using this archived policy, not current settings.
    #[arg(long, requires_all = ["plan", "original_people"], value_name = "TOML")]
    original_policy: Option<PathBuf>,
    /// Exact People export used at preview.
    #[arg(long, requires = "original_policy", value_name = "CSV")]
    original_people: Option<PathBuf>,
    /// Directory supplied at preview, only if originally used.
    #[arg(long, requires = "original_policy", value_name = "CSV")]
    original_directory: Option<PathBuf>,
    /// Activity Logs extract supplied at preview, only if originally used.
    #[arg(long, requires = "original_directory", value_name = "JSON")]
    original_activity: Option<PathBuf>,
}

struct PolicyFiles {
    config: String,
    people: Vec<u8>,
    directory: Option<Vec<u8>>,
    activity: Option<Vec<u8>>,
}

impl PolicyFiles {
    fn inputs(&self) -> PolicyInputs<'_> {
        PolicyInputs {
            config: &self.config,
            people: &self.people,
            directory: self.directory.as_deref(),
            activity: self.activity.as_deref(),
        }
    }
}

impl OriginalPolicy {
    fn read(&self) -> Result<Option<PolicyFiles>> {
        if self == &Self::default() {
            return Ok(None);
        }
        let (Some(config), Some(people)) = (&self.original_policy, &self.original_people) else {
            return Err("provide both --original-policy and --original-people".into());
        };
        let read = |path: &Path, kind: &str, limit| -> Result<Vec<u8>> {
            if !path.symlink_metadata()?.is_file() {
                return Err(format!("expected regular {kind}, not a link").into());
            }
            read_artifact(path, kind, limit)
        };
        let directory = self
            .original_directory
            .as_ref()
            .map(|path| read(path, "original directory", 64))
            .transpose()?;
        let activity = self
            .original_activity
            .as_ref()
            .map(|path| read(path, "original activity", 16))
            .transpose()?;
        Ok(Some(PolicyFiles {
            config: String::from_utf8(read(config, "original policy", 1)?)
                .map_err(|_| "expected a UTF-8 policy")?,
            people: read(people, "original People export", 64)?,
            directory,
            activity,
        }))
    }
}

/// Capture independently confirmed Figma evidence at collection, not during replay.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CaptureObservations {
    #[command(flatten)]
    inputs: BatchInputs,
    /// Original full preview for the v2 approval.
    #[arg(long, value_name = "JSON")]
    plan: PathBuf,
    /// Independently retained digest of that preview.
    #[arg(long)]
    plan_sha256: String,
    /// Trusted directory with before.csv, after.csv and both corresponding -directory.csv files.
    #[arg(long, value_name = "DIR")]
    observed: PathBuf,
    /// Independently confirmed Figma tenant, not the IdP tenant.
    #[arg(long)]
    figma_tenant_id: String,
    /// Actual post-batch observation instant in canonical UTC (YYYY-MM-DDTHH:MM:SSZ).
    #[arg(long)]
    observed_at: String,
    /// Original population confirmed in the admin view, including admins and guests.
    #[arg(long)]
    before_count: usize,
    /// Observed population independently confirmed in the same tenant.
    #[arg(long)]
    after_count: usize,
    /// Output a private manifest digest and aggregate findings as JSON.
    #[arg(long)]
    json: bool,
}

fn read_exports(dir: &Path) -> Result<[Vec<u8>; 4]> {
    let paths = [
        "before.csv",
        "before-directory.csv",
        "after.csv",
        "after-directory.csv",
    ];
    check_directory(dir, &paths.map(str::to_owned).into()).map_err(
        |_| "expected only the four original observation CSVs in a trusted directory without links",
    )?;
    let [before, before_directory, after, after_directory] = paths.map(|name| dir.join(name));
    Ok([
        read_artifact(&before, "original People export", 64)?,
        read_artifact(&before_directory, "original directory", 64)?,
        read_artifact(&after, "observed People export", 64)?,
        read_artifact(&after_directory, "observed directory", 64)?,
    ])
}

impl BatchInputs {
    fn reviewed(&self, plan: &Path, pin: &str) -> Result<ReviewedBatch> {
        Ok(ReviewedBatch::parse_pinned(
            &read_snapshot(&self.snapshot)?,
            &self.snapshot_sha256,
            &read_artifact(&self.receipt, "receipt", 2)?,
            &self.receipt_sha256,
            &read_artifact(plan, "review plan", receipts::PLAN_MIB)?,
            pin,
            today(),
        )?)
    }
}

impl CaptureObservations {
    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>, guided: bool) -> Result<ExitCode> {
        let batch = self.inputs.reviewed(&self.plan, &self.plan_sha256)?;
        let destination = self.observed.join("observations.json");
        if destination.try_exists()? {
            return Err(
                "observations.json already exists; recheck it with its retained digest".into(),
            );
        }
        let [before, before_directory, after, after_directory] = read_exports(&self.observed)?;
        let captured = batch.capture_observations(
            Population {
                people: &before,
                directory: &before_directory,
                count: self.before_count,
            },
            Population {
                people: &after,
                directory: &after_directory,
                count: self.after_count,
            },
            &self.figma_tenant_id,
            &self.observed_at,
            jiff::Timestamp::now(),
        )?;
        let summary = batch.summary();
        let code = outcome(&summary, Some(&captured.summary));
        if guided {
            display(ui, &summary, Some(&captured.summary), false)?;
            if code != ExitCode::SUCCESS {
                ui.step(
                    "This evidence needs investigation. Saving it does not resolve the findings.",
                )?;
            }
            if !ui.confirm(
                "Save a new private observations.json with tenant, time, counts and file hashes?",
                false,
            )? {
                return Ok(code);
            }
        }
        write_private_file(&destination, "observation manifest", |mut file| {
            file.write_all(&captured.manifest)?;
            file.sync_all()?;
            Ok(())
        })?;
        if self.json {
            let report = serde_json::json!({
                "version": 1, "kind": "native_observation_capture",
                "manifest_sha256": captured.manifest_sha256,
                "execution": summary, "observations": captured.summary,
            });
            writeln!(ui.out, "{report}")?;
        } else {
            if !guided {
                display(ui, &summary, Some(&captured.summary), false)?;
            }
            writeln!(
                ui.out,
                "Keep this SHA-256 separately in the private change record: {}",
                captured.manifest_sha256
            )?;
        }
        Ok(code)
    }
}

impl CheckReceipt {
    fn with_observations<T>(
        &self,
        dir: &Path,
        check: impl FnOnce(
            Observations<'_>,
            Option<(&[u8], &str)>,
        ) -> std::result::Result<T, &'static str>,
    ) -> Result<T> {
        let [before, before_directory, after, after_directory] = read_exports(dir)?;
        let manifest = dir.join("observations.json");
        if !manifest.symlink_metadata()?.is_file() {
            return Err("expected a regular observations.json file, not a link".into());
        }
        let files = Observations {
            manifest: &read_artifact(&manifest, "observation manifest", 1)?,
            manifest_sha256: self
                .observed_sha256
                .as_deref()
                .ok_or("missing --observed-sha256")?,
            before: &before,
            before_directory: &before_directory,
            after: &after,
            after_directory: &after_directory,
        };
        let idp = match (&self.idp_observed, &self.idp_sha256) {
            (None, None) => None,
            (Some(path), Some(pin)) => {
                if !path.symlink_metadata()?.is_file() {
                    return Err("expected regular IdP observations, not a link".into());
                }
                Some((
                    read_artifact(path, "IdP observations", receipts::PLAN_MIB)?,
                    pin.as_str(),
                ))
            }
            _ => return Err("provide both --idp-observed and --idp-sha256".into()),
        };
        Ok(check(
            files,
            idp.as_ref().map(|(bytes, pin)| (bytes.as_slice(), *pin)),
        )?)
    }

    pub(in crate::cli) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let inputs = &self.inputs;
        let (summary, observations) = match (&self.plan, &self.plan_sha256) {
            (None, None)
                if self.pilot.is_none()
                    && self.observed.is_none()
                    && self.policy == OriginalPolicy::default() =>
            {
                (
                    receipts::replay(
                        &read_snapshot(&inputs.snapshot)?,
                        &inputs.snapshot_sha256,
                        &read_artifact(&inputs.receipt, "receipt", 2)?,
                        &inputs.receipt_sha256,
                        today(),
                    )?,
                    None,
                )
            }
            (Some(path), Some(pin)) => {
                let batch = inputs.reviewed(path, pin)?;
                let files = self.policy.read()?;
                if let Some(expected) = self.pilot {
                    let dir = self
                        .observed
                        .as_deref()
                        .ok_or("pilot checks require --observed")?;
                    let policy = files.ok_or("pilot checks require the original audit inputs")?;
                    let report = self.with_observations(dir, |files, idp| {
                        batch.check_pilot(
                            expected,
                            policy.inputs(),
                            files,
                            idp,
                            jiff::Timestamp::now(),
                        )
                    })?;
                    return display_pilot(ui, &report, self.json);
                }
                let summary = match files {
                    Some(policy) => batch.replay_policy(policy.inputs())?,
                    None => batch.summary(),
                };
                let observations = self
                    .observed
                    .as_deref()
                    .map(|dir| {
                        self.with_observations(dir, |files, idp| {
                            batch.compare_observations(files, idp, jiff::Timestamp::now())
                        })
                    })
                    .transpose()?;
                (summary, observations)
            }
            _ => return Err("provide both --plan and --plan-sha256".into()),
        };
        display(ui, &summary, observations.as_ref(), self.json)?;
        Ok(outcome(&summary, observations.as_ref()))
    }
}

fn display_pilot(ui: &mut Terminal<'_>, report: &PilotReport, json: bool) -> Result<ExitCode> {
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(report)?)?;
    } else {
        let (from, to) = report.expected.transition();
        let finding = if report.execution.counts.contains_key("already at target") {
            "skipped; the receipt does not confirm a move"
        } else if report.needs_review {
            "investigate the safeguards, execution and observations below"
        } else {
            "recorded move and independent evidence agree"
        };
        writeln!(ui.out, "Pilot {from} -> {to}: {finding}.")?;
        let safeguards = &report.safeguards;
        for (enabled, label) in [
            (safeguards.limit_is_one, "limit of one change per run"),
            (safeguards.admins_protected, "administrator protection"),
            (
                safeguards.expected_direction_only,
                "only the expected change direction enabled",
            ),
        ] {
            if !enabled {
                writeln!(ui.out, "  Missing pilot safeguard: {label}.")?;
            }
        }
        display(ui, &report.execution, Some(&report.observations), false)?;
        writeln!(
            ui.out,
            "Administrators must still verify authorization, tenant isolation, who made the change, sign-in, other app access, recovery and credential revocation. This is not certification."
        )?;
    }
    Ok(if report.needs_review {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}

fn outcome(summary: &ReplaySummary, observations: Option<&ObservationSummary>) -> ExitCode {
    if summary.state == State::Completed
        && !summary
            .policy
            .as_ref()
            .is_some_and(PolicySummary::needs_review)
        && !observations.is_some_and(ObservationSummary::needs_review)
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    }
}

fn display(
    ui: &mut Terminal<'_>,
    summary: &ReplaySummary,
    observations: Option<&ObservationSummary>,
    json: bool,
) -> Result<()> {
    if json {
        let mut report = serde_json::to_value(summary)?;
        if let Some(results) = observations {
            report["observations"] = serde_json::to_value(results)?;
        }
        report["version"] = if summary.policy.is_some() {
            5
        } else if let Some(results) = observations {
            if results.idp.is_some() { 4 } else { 3 }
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
        for (outcome, count) in &summary.counts {
            writeln!(ui.out, "  {count} {outcome}")?;
        }
        let counts = |out: &mut dyn Write, label: &str, group: &receipts::Continuity| {
            writeln!(
                out,
                "  {label}: {} matched, {} differ, {} missing",
                group.matched, group.differs, group.missing
            )
        };
        if let Some(policy) = &summary.policy {
            counts(
                ui.out,
                "Original policy vs selected proposals",
                &policy.selected,
            )?;
            counts(
                ui.out,
                "Original policy vs excluded proposals",
                &policy.excluded,
            )?;
            writeln!(
                ui.out,
                "  {} other offline proposals outside this provider preview",
                policy.other_proposals
            )?;
        }
        if let Some(results) = observations {
            writeln!(
                ui.out,
                "Observed {} UTC | {} additional identities",
                results.observed_date, results.added
            )?;
            counts(ui.out, "Selected vs targets", &results.selected)?;
            counts(ui.out, "Others vs original seats", &results.unselected)?;
            if let Some(idp) = &results.idp {
                counts(ui.out, "IdP selected vs targets", &idp.selected)?;
                counts(ui.out, "IdP excluded vs original grants", &idp.excluded)?;
            }
        }
        writeln!(
            ui.out,
            "Historical outcomes only. Verify current access separately; do not retry the batch."
        )?;
    }
    Ok(())
}
