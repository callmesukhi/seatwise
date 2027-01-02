//! Preserve the effective-license comparison inputs, not the source CSV or credentials.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    Coverage, Evaluation, Profile, Result, Terminal, decisions, evaluate_bytes, fresh_export,
    hex_digest, load, prompt_artifacts, read_artifact, rebuild_entry, source, today,
    verification_entries, write_private_file,
};
pub(super) use crate::apps::verification::snapshot::Entry;
use crate::apps::verification::snapshot::{DecisionBinding, DirectoryMode, encode, parse_worklist};
use crate::apps::verification::{
    Baseline, GroupOverlap, ProviderHandoff, Snapshot as PinnedSnapshot,
};
use crate::apps::{grants::DirectoryFile, middleware};

#[derive(Debug, Clone, PartialEq, Eq, Args)]
struct DirectoryInputs {
    /// Original accepted manual bundle.
    #[arg(long)]
    worklist: PathBuf,
    /// Today's private snapshot for this directory assignment type.
    #[arg(long)]
    snapshot: PathBuf,
    /// Separately recorded digest of that snapshot.
    #[arg(long)]
    snapshot_sha256: String,
}

impl DirectoryInputs {
    fn load(&self, day: Date) -> Result<PinnedSnapshot> {
        Ok(PinnedSnapshot::parse_pinned(
            &read_artifact(&self.snapshot, "directory snapshot", 64)?,
            &self.snapshot_sha256,
            &read_artifact(&self.worklist, "accepted bundle", 64)?,
            None,
            day,
            day,
        )?)
    }

    fn prompt(ui: &mut Terminal<'_>) -> Result<Option<Self>> {
        let prompts = [
            "Accepted manual worklist bundle JSON:",
            "Today's private directory snapshot JSON:",
            "Separately saved snapshot SHA-256:",
        ];
        let Some([worklist, snapshot, snapshot_sha256]) = prompt_artifacts(ui, prompts)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            worklist: worklist.into(),
            snapshot: snapshot.into(),
            snapshot_sha256,
        }))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
struct ProviderInputs {
    /// Fresh Okta or Entra report. Requires the original guarded workspace and both observations.
    /// Retain the extra provider handoff SHA-256 separately for replay.
    #[arg(long, value_name = "JSON", requires_all = ["before_app", "before_directory", "before_provider_sha256"])]
    before_provider: Option<PathBuf>,
    /// Independently retained lowercase SHA-256 of the fresh provider report.
    #[arg(long, value_name = "SHA256", requires = "before_provider")]
    before_provider_sha256: Option<String>,
}

impl ProviderInputs {
    fn check(
        &self,
        snapshot: &PinnedSnapshot,
        day: Date,
        review: &Value,
    ) -> Result<Option<ProviderHandoff>> {
        let (path, pin) = match (&self.before_provider, &self.before_provider_sha256) {
            (None, None) => return Ok(None),
            (Some(path), Some(pin)) => (path, pin),
            _ => {
                return Err(
                    "supply --before-provider and --before-provider-sha256 together".into(),
                );
            }
        };
        let report = read_artifact(path, "pre-change provider report", 16)?;
        let (key, original, mode) = snapshot.provider_binding(day, &report, pin)?;
        let profile = load(key)?;
        let fresh = path.canonicalize()?;
        let inventory = current_roster(&profile, day, day)?;
        let mut coverage = Coverage::default();
        coverage.check(key, &profile, profile.account.as_deref(), day, &inventory)?;
        let evaluation = evaluate_bytes(&profile, &inventory, day, &mut coverage)?;
        if evaluation.id != original {
            return Err("the directory profile or its reviewed evidence changed".into());
        }
        let map_sha256 = mode.require_provider_before(
            &profile,
            evaluation
                .grants
                .as_ref()
                .ok_or("missing directory grants")?,
            &inventory,
            &report,
            |path, kind| {
                if matches!(kind, DirectoryFile::Report | DirectoryFile::DatedReport)
                    && fresh
                        == path
                            .canonicalize()
                            .map_err(|_| "cannot locate the original provider report")?
                {
                    return Err("collect a separate provider report after snapshot capture");
                }
                coverage.grants.dependency(path, Some(kind), None)
            },
        )?;
        Ok(Some(ProviderHandoff::new(review, map_sha256, pin)?))
    }

    fn prompt(ui: &mut Terminal<'_>, required: bool) -> Result<Option<Self>> {
        if !required {
            return Ok(Some(Self::default()));
        }
        ui.step("Keep the original guarded workspace intact. Collect new Okta or Entra evidence after capture. Enter cancels.")?;
        let Some([report, pin]) = prompt_artifacts(
            ui,
            [
                "Fresh pre-change provider report JSON:",
                "Separately saved provider report SHA-256:",
            ],
        )?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            before_provider: Some(report.into()),
            before_provider_sha256: Some(pin),
        }))
    }
}

/// Private routing for an administrator, not a directory write request.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct GroupReview {
    #[command(flatten)]
    inputs: DirectoryInputs,
    /// Recheck every original seat against today's independent application CSV.
    #[arg(long, requires = "before_directory", value_name = "CSV")]
    before_app: Option<PathBuf>,
    /// Recheck every original binding and membership against today's directory observations.
    #[arg(long, requires = "before_app", value_name = "JSON")]
    before_directory: Option<PathBuf>,
    #[command(flatten)]
    provider: ProviderInputs,
    /// New private .json file for the administrator.
    #[arg(long)]
    export: PathBuf,
}

impl GroupReview {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let day = today();
        let snapshot = self.inputs.load(day)?;
        let (review, evidence) = match (&self.before_app, &self.before_directory) {
            (Some(app), Some(directory)) => (
                snapshot.checked_group_review(
                    day,
                    &read_artifact(app, "pre-change application observations", 64)?,
                    &read_artifact(directory, "pre-change directory observations", 16)?,
                )?,
                "Both pre-change exports match the original assignments.",
            ),
            (None, None) if self.provider == ProviderInputs::default() => (
                snapshot.group_review(day)?,
                "Snapshot only. Current assignments were not checked.",
            ),
            _ => return Err("supply both --before-app and --before-directory".into()),
        };
        let handoff = self.provider.check(&snapshot, day, &review)?;
        save_review(ui, day, &self.export, &review, "Group", evidence, handoff)
    }

    pub(super) fn guided(ui: &mut Terminal<'_>, recheck: bool, provider: bool) -> Result<()> {
        let Some(inputs) = DirectoryInputs::prompt(ui)? else {
            return Ok(());
        };
        let (before_app, before_directory) = if recheck {
            let app =
                ui.prompt("Today's pre-change application observations CSV (Enter to cancel):")?;
            if app.is_empty() {
                return Ok(());
            }
            let directory =
                ui.prompt("Today's pre-change directory observations JSON (Enter to cancel):")?;
            if directory.is_empty() {
                return Ok(());
            }
            (Some(app.into()), Some(directory.into()))
        } else {
            (None, None)
        };
        let Some(provider) = ProviderInputs::prompt(ui, provider)? else {
            return Ok(());
        };
        let export = ui.prompt("New private group review file (.json):")?;
        if export.is_empty() {
            return Ok(());
        }
        if ui.confirm("Save the selected person's application, directory and group IDs for separate administrator review?", false)? {
            Self {
                inputs,
                before_app,
                before_directory,
                provider,
                export: export.into(),
            }.run(ui)?;
        }
        Ok(())
    }
}

fn save_review(
    ui: &mut Terminal<'_>,
    day: Date,
    export: &Path,
    review: &Value,
    kind: &str,
    evidence: &str,
    handoff: Option<ProviderHandoff>,
) -> Result<()> {
    let (pin, handoff_pin) = match handoff {
        Some(pins) => (pins.review_sha256, Some(pins.handoff_sha256)),
        None => (
            hex_digest(Sha256::digest(serde_json::to_vec_pretty(review)?)),
            None,
        ),
    };
    if today() != day {
        return Err("UTC date changed during directory review; stop and reassess".into());
    }
    super::export_json(export, review)?;
    writeln!(
        ui.out,
        "Private routing saved for one downgrade. {evidence} Recheck live grants and obtain separate approval. No changes applied.\n{kind} review SHA-256: {pin}"
    )?;
    if let Some(pin) = handoff_pin {
        writeln!(
            ui.out,
            "Application, directory and provider exports match. Retain both digests separately for replay.\nProvider handoff SHA-256: {pin}"
        )?;
    }
    Ok(())
}

/// Review an in-place tier change. Both independent exports are mandatory.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct DirectReview {
    #[command(flatten)]
    inputs: DirectoryInputs,
    /// Today's whole-inventory effective application CSV.
    #[arg(long, value_name = "CSV")]
    before_app: PathBuf,
    /// Today's independent direct assignment observations for everyone.
    #[arg(long, value_name = "JSON")]
    before_directory: PathBuf,
    #[command(flatten)]
    provider: ProviderInputs,
    /// New private .json file for the administrator.
    #[arg(long)]
    export: PathBuf,
}

impl DirectReview {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let day = today();
        let snapshot = self.inputs.load(day)?;
        let review = snapshot.checked_direct_review(
            day,
            &read_artifact(&self.before_app, "pre-change application observations", 64)?,
            &read_artifact(
                &self.before_directory,
                "pre-change directory observations",
                16,
            )?,
        )?;
        save_review(
            ui,
            day,
            &self.export,
            &review,
            "Direct",
            "Both pre-change exports match. In-place changes only.",
            self.provider.check(&snapshot, day, &review)?,
        )
    }

    pub(super) fn guided(ui: &mut Terminal<'_>, provider: bool) -> Result<()> {
        ui.step("Direct IdP assignments only. Stop if the grant must be removed or replaced. Enter cancels.")?;
        let Some(inputs) = DirectoryInputs::prompt(ui)? else {
            return Ok(());
        };
        let Some([app, directory]) = prompt_artifacts(
            ui,
            [
                "Today's pre-change application observations CSV:",
                "Today's pre-change direct assignment observations JSON:",
            ],
        )?
        else {
            return Ok(());
        };
        let Some(provider) = ProviderInputs::prompt(ui, provider)? else {
            return Ok(());
        };
        let export = ui.prompt("New private direct review file (.json):")?;
        if export.is_empty() {
            return Ok(());
        }
        if ui.confirm("Recheck everyone and save only the selected person's private IDs for administrator review?", false)? {
            Self { inputs, before_app: app.into(), before_directory: directory.into(), provider, export: export.into() }.run(ui)?;
        }
        Ok(())
    }
}

/// Offline intermediate check only. Never removes a group or authorizes a change.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CheckGroupOverlap {
    #[command(flatten)]
    inputs: DirectoryInputs,
    /// Independently saved digest of checked v2 routing, not snapshot-only routing.
    #[arg(long, value_name = "SHA256")]
    group_review_sha256: String,
    /// Exact original application CSV from the checked routing.
    #[arg(long, value_name = "CSV")]
    before_app: PathBuf,
    /// Exact original directory JSON from the checked routing.
    #[arg(long, value_name = "JSON")]
    before_directory: PathBuf,
    /// Fresh application observations for everyone during the overlap.
    #[arg(long, value_name = "CSV")]
    overlap_app: PathBuf,
    /// Fresh directory bindings and memberships for everyone during the overlap.
    #[arg(long, value_name = "JSON")]
    overlap_directory: PathBuf,
    /// New private .json checkpoint, not a final receipt.
    #[arg(long)]
    export: PathBuf,
}

impl CheckGroupOverlap {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        if !self.export.extension().is_some_and(|ext| ext == "json") {
            return Err("choose a new private .json file for the overlap checkpoint".into());
        }
        let day = today();
        let snapshot = self.inputs.load(day)?;
        let (bytes, pin) = snapshot.check_group_overlap(
            day,
            GroupOverlap {
                before_app: &read_artifact(
                    &self.before_app,
                    "pre-change application observations",
                    64,
                )?,
                before_directory: &read_artifact(
                    &self.before_directory,
                    "pre-change directory observations",
                    16,
                )?,
                review_sha256: &self.group_review_sha256,
                overlap_app: &read_artifact(
                    &self.overlap_app,
                    "overlap application observations",
                    64,
                )?,
                overlap_directory: &read_artifact(
                    &self.overlap_directory,
                    "overlap directory observations",
                    16,
                )?,
            },
        )?;
        if today() != day {
            return Err("UTC date changed during the overlap check; stop and reassess".into());
        }
        write_private_file(&self.export, "group overlap checkpoint", |mut file| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            Ok(())
        })?;
        writeln!(
            ui.out,
            "Private checkpoint saved. Both groups observed, destination seat effective. Not approval or a final receipt. No changes applied.\nGroup overlap SHA-256: {pin}"
        )?;
        Ok(())
    }

    pub(super) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
        ui.step("Check a separately approved transition on the capture day. Enter cancels. This does not authorize removal.")?;
        let Some(inputs) = DirectoryInputs::prompt(ui)? else {
            return Ok(());
        };
        let prompts = [
            "Independent Group review SHA-256 from checked routing (v2):",
            "Original pre-change application CSV:",
            "Original pre-change directory JSON:",
            "New application CSV while both groups are present:",
            "New directory JSON while both groups are present:",
            "New private overlap checkpoint (.json):",
        ];
        let Some(answers) = prompt_artifacts(ui, prompts)? else {
            return Ok(());
        };
        let [
            group_review_sha256,
            before_app,
            before_directory,
            overlap_app,
            overlap_directory,
            export,
        ] = answers;
        if ui.confirm(
            "Check everyone and save a private intermediate checkpoint?",
            false,
        )? {
            Self {
                inputs,
                group_review_sha256,
                before_app: before_app.into(),
                before_directory: before_directory.into(),
                overlap_app: overlap_app.into(),
                overlap_directory: overlap_directory.into(),
                export: export.into(),
            }
            .run(ui)?;
        }
        Ok(())
    }
}

/// Capture a private comparison baseline before independently approved manual work.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("scope").required(true).args(["app", "all"])))]
#[command(group(clap::ArgGroup::new("decision_scope").args(["all", "dry_run"])))]
pub struct Snapshot {
    /// One mapped profile with a saved dated inventory or inbox.
    #[arg(long)]
    pub(super) app: Option<String>,
    /// Include every selected profile in the manual bundle.
    #[arg(long)]
    pub(super) all: bool,
    /// Original manual worklist, bundle or single middleware review, not a provider plan.
    #[arg(long)]
    pub(super) worklist: PathBuf,
    #[command(flatten)]
    pub(super) review: DecisionInputs,
    /// Bind every directory principal and dedicated group for one accepted downgrade.
    #[arg(long, requires_all = ["all", "from", "decisions", "sheet_sha256"],
          conflicts_with_all = ["app", "dry_run", "include_access_loss"])]
    pub(super) directory_groups: bool,
    /// Bind every personal IdP grant for one accepted in-place tier downgrade.
    #[arg(long, requires_all = ["all", "from", "decisions", "sheet_sha256"],
          conflicts_with_all = ["directory_groups", "app", "dry_run", "include_access_loss"])]
    pub(super) directory_direct: bool,
    /// For middleware only: replay today's complete simulation, not its receipt.
    #[arg(long, requires_all = ["app", "dry_run_sha256"], conflicts_with = "all")]
    pub(super) dry_run: Option<PathBuf>,
    /// Independently retained digest of the reviewed simulation.
    #[arg(
        long,
        requires = "dry_run",
        conflicts_with = "all",
        value_name = "SHA256"
    )]
    pub(super) dry_run_sha256: Option<String>,
    /// New private JSON with stable IDs and licenses for all users in scope.
    #[arg(long)]
    pub(super) export: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
#[group(requires = "decision_scope")]
pub(super) struct DecisionInputs {
    /// Original proposal-only portfolio audit for the bundle or middleware simulation.
    #[arg(long, requires = "decisions")]
    from: Option<PathBuf>,
    /// Recheck the entire selection against this full external decision sheet.
    #[arg(long, requires_all = ["from", "sheet_sha256"])]
    decisions: Option<PathBuf>,
    /// Independently retained digest of the exact reviewed decision sheet.
    #[arg(long, requires = "decisions", value_name = "SHA256")]
    sheet_sha256: Option<String>,
    /// Recheck Figma evidence but keep its assignments outside the decision sheet.
    #[arg(long, requires = "decisions")]
    hold_figma: bool,
    /// Acknowledge separately reviewed access loss in the decision sheet.
    #[arg(long, requires = "decisions", conflicts_with = "dry_run")]
    include_access_loss: bool,
}

impl DecisionInputs {
    pub(super) fn prompt(
        ui: &mut Terminal<'_>,
        middleware: bool,
        directory: bool,
    ) -> Result<Option<Self>> {
        let from = ui.prompt("Original proposal-only portfolio JSON (Enter to cancel):")?;
        if from.is_empty() {
            return Ok(None);
        }
        let response = ui.prompt("Complete returned decision sheet JSON (Enter to cancel):")?;
        if response.is_empty() {
            return Ok(None);
        }
        let pin = ui.prompt("Separately reviewed decision sheet SHA-256 (Enter to cancel):")?;
        if pin.is_empty() {
            return Ok(None);
        }
        let (audit, sheet) =
            decisions::pinned_review(Path::new(&from), Path::new(&response), &pin)?;
        if directory {
            sheet.check_directory_selection()?;
        }
        let hold_figma = audit.has_figma();
        if hold_figma && !ui.confirm("Recheck Figma but hold all its seats unchanged?", false)? {
            return Ok(None);
        }
        let include_access_loss = sheet.items().iter().any(|item| {
            item.decision == crate::apps::portfolio::decisions::Decision::AcceptedAccessLoss
        });
        if middleware && include_access_loss {
            return Err("middleware reviews cannot include access loss".into());
        }
        if include_access_loss
            && !ui.confirm(
                "Include separately reviewed application access loss?",
                false,
            )?
        {
            return Ok(None);
        }
        Ok(Some(Self {
            from: Some(from.into()),
            decisions: Some(response.into()),
            sheet_sha256: Some(pin),
            hold_figma,
            include_access_loss,
        }))
    }
}

impl Entry {
    pub(super) fn rebuild(
        key: &str,
        work: &Value,
        coverage: &mut Coverage,
        as_of: Date,
        before: Option<&Path>,
    ) -> Result<Self> {
        let (profile, evaluation, date) = rebuild_entry(key, work, coverage, as_of, before)?;
        Self::capture(&profile, &evaluation, date)
    }

    pub(super) fn capture(profile: &Profile, evaluation: &Evaluation, date: Date) -> Result<Self> {
        Ok(Self {
            review_id: evaluation.id.clone(),
            inventory_date: date.to_string(),
            baseline: Baseline::capture(&evaluation.rows, profile.scope())?,
            directory: None,
        })
    }
}

pub(super) fn current_roster(profile: &Profile, expected: Date, now: Date) -> Result<Vec<u8>> {
    let (path, stamp) = match source(Some(profile), None, None, None)? {
        (Some(csv), Some(stamp), None) => (csv.to_owned(), stamp),
        (None, None, Some(dir)) => crate::cli::activity::pickup(dir, now)?,
        _ => return Err("snapshot requires a saved dated inventory or inbox".into()),
    };
    if stamp != expected || !fresh_export(stamp, now) {
        return Err(
            "re-audit today's or yesterday's UTC inventory before taking a snapshot".into(),
        );
    }
    read_artifact(&path, "original roster", 64)
}

pub(in crate::cli) fn capture(ui: &mut Terminal<'_>, options: &Snapshot) -> Result<()> {
    if !options.export.extension().is_some_and(|ext| ext == "json") {
        return Err("choose a new private .json file for the snapshot".into());
    }
    let bytes = read_artifact(&options.worklist, "manual worklist", 64)?;
    let saved = parse_worklist(&bytes)?;
    let now = today();
    let middleware = saved["kind"] == middleware::REVIEW;
    let review = &options.review;
    let directory = match (options.directory_groups, options.directory_direct) {
        (true, false) => Some(DirectoryMode::Groups),
        (false, true) => Some(DirectoryMode::Direct),
        (false, false) => None,
        (true, true) => return Err("choose one directory assignment type".into()),
    };
    let dry_run_sha256 = match (middleware, &options.dry_run, &options.dry_run_sha256) {
        (false, None, None) => None,
        (true, Some(path), Some(pin)) if !options.all => {
            let simulation = read_artifact(path, "middleware dry run", 16)?;
            Some(middleware::Simulation {
                worklist: &bytes,
                dry_run: &simulation,
                dry_run_sha256: pin,
            }.check(now)?)
        }
        (true, _, _) => return Err("middleware snapshots require --app, today's --dry-run and its reviewed --dry-run-sha256".into()),
        _ => return Err("only a middleware review accepts a dry run".into()),
    };
    let entries = verification_entries(options.app.as_deref(), &saved)?;
    let mut profiles = BTreeMap::new();
    let decisions = match (&review.from, &review.decisions, &review.sheet_sha256) {
        (None, None, None)
            if !review.hold_figma && !review.include_access_loss && directory.is_none() =>
        {
            let mut coverage = Coverage::default();
            for (&key, &work) in &entries {
                if !middleware && work["kind"] != "manual_review_only" {
                    return Err("snapshot requires a mapped manual worklist".into());
                }
                let entry = Entry::rebuild(key, work, &mut coverage, now, None)
                    .map_err(|e| format!("profile {key}: {e}"))?;
                profiles.insert(key.to_owned(), entry);
            }
            None
        }
        (Some(from), Some(path), Some(pin)) if options.all || middleware => {
            if middleware && review.include_access_loss {
                return Err("middleware reviews cannot include access loss".into());
            }
            let (audit, sheet) = decisions::pinned_review(from, path, pin)?;
            if audit.has_figma() != review.hold_figma {
                return Err(
                    "use --hold-figma exactly when the proposal audit includes Figma".into(),
                );
            }
            let capture = if let Some(mode) = directory {
                if !options.all || middleware || review.include_access_loss {
                    return Err(
                        "directory snapshots require a manual bundle without access loss".into(),
                    );
                }
                audit.check_same_day_handoff(now, review.hold_figma)?;
                sheet.check_directory_selection()?;
                decisions::Capture::Directory(mode)
            } else {
                decisions::Capture::Standard
            };
            profiles = decisions::capture_worklist(
                ui,
                &audit,
                &sheet,
                review.include_access_loss,
                &saved,
                capture,
            )?;
            Some(DecisionBinding {
                audit_sha256: sheet.audit_sha256().into(),
                sheet_sha256: pin.to_ascii_lowercase(),
            })
        }
        _ => {
            return Err(
                "decision snapshots require --all or a middleware simulation, --from, --decisions and --sheet-sha256".into(),
            );
        }
    };
    let worklist_sha256 = hex_digest(Sha256::digest(&bytes));
    let output = encode(
        &entries,
        profiles,
        now,
        options.all,
        worklist_sha256.clone(),
        dry_run_sha256,
        decisions,
    )?;
    if directory.is_some() && today() != now {
        return Err("UTC date changed during directory capture; stop and reassess".into());
    }
    write_private_file(&options.export, "assignment snapshot", |mut file| {
        file.write_all(&output)?;
        file.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Private snapshot saved for {} profile(s), including unselected users. No changes authorized or applied.\nWorklist SHA-256: {}\nKeep this digest separately. Snapshot SHA-256: {}",
        entries.len(),
        worklist_sha256,
        hex_digest(Sha256::digest(output))
    )?;
    if directory.is_some() {
        writeln!(
            ui.out,
            "Includes private directory IDs. Verify the whole inventory with independent application and directory observations."
        )?;
    }
    Ok(())
}
