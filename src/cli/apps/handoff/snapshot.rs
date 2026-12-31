//! Preserve the effective-license comparison inputs, not the source CSV or credentials.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    Coverage, Evaluation, Profile, Result, Terminal, Verify, decisions, fresh_export, hex_digest,
    parse_date, read_artifact, rebuild_entry, source, today, verification_entries,
    write_private_file,
};
use crate::apps::contracts::agreement::SubscriptionIndex;
use crate::apps::middleware;
use crate::apps::verification::Baseline;

const KIND: &str = "manual_assignment_snapshot";
const MIDDLEWARE: &str = "middleware_assignment_snapshot";
const MISMATCH: &str = "snapshot does not match the original worklist, scope or dates";

/// Capture a private comparison baseline before independently approved manual work.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("scope").required(true).args(["app", "all"])))]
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
#[group(requires = "all", conflicts_with_all = ["app", "dry_run", "dry_run_sha256"])]
pub(super) struct DecisionInputs {
    /// Original proposal-only portfolio audit for the reviewed bundle.
    #[arg(long, requires = "decisions")]
    from: Option<PathBuf>,
    /// Recheck the entire bundle against this full external decision sheet.
    #[arg(long, requires_all = ["from", "sheet_sha256"])]
    decisions: Option<PathBuf>,
    /// Independently retained digest of the exact reviewed decision sheet.
    #[arg(long, requires = "decisions", value_name = "SHA256")]
    sheet_sha256: Option<String>,
    /// Recheck Figma evidence but keep its assignments outside the decision sheet.
    #[arg(long, requires = "decisions")]
    hold_figma: bool,
    /// Acknowledge separately reviewed access loss in the decision sheet.
    #[arg(long, requires = "decisions")]
    include_access_loss: bool,
}

impl DecisionInputs {
    pub(super) fn prompt(ui: &mut Terminal<'_>) -> Result<Option<Self>> {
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
        let hold_figma = decisions::has_figma(&audit);
        if hold_figma && !ui.confirm("Recheck Figma but hold all its seats unchanged?", false)? {
            return Ok(None);
        }
        let include_access_loss = sheet.items().iter().any(|item| {
            item.decision == crate::apps::portfolio::decisions::Decision::AcceptedAccessLoss
        });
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DecisionBinding {
    pub(super) audit_sha256: String,
    pub(super) sheet_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Archive {
    kind: String,
    version: u8,
    captured_on: String,
    worklist_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dry_run_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) decisions: Option<DecisionBinding>,
    all: bool,
    pub(super) profiles: BTreeMap<String, Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) review_id: String,
    pub(super) inventory_date: String,
    pub(super) baseline: Baseline,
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
        })
    }

    fn check(&self, key: &str, work: &Value, captured: Date) -> Result<()> {
        let scope = self.baseline.scope();
        let middleware = work["kind"] == middleware::REVIEW;
        let scenario = if middleware {
            work
        } else {
            &work["selected_scenario"]
        };
        let items = work["items"].as_array().ok_or(MISMATCH)?;
        let selected = self.baseline.selection();
        if work["profile"] != key
            || work["review_id"] != self.review_id
            || scenario["application"] != scope.application
            || scenario["workspace"] != scope.workspace
            || scenario["as_of"] != self.inventory_date
            || !fresh_export(parse_date(&self.inventory_date)?, captured)
            || items.len() != selected.len()
        {
            return Err(MISMATCH.into());
        }
        if middleware {
            if work["version"] != 1
                || work["account"].as_str().is_none()
                || work["account"].as_str() != scope.account
            {
                return Err(MISMATCH.into());
            }
        } else if work["kind"] != "manual_review_only"
            || scenario["audited"] != self.baseline.assignments()
            || scenario["changes"] != selected.len()
        {
            return Err(MISMATCH.into());
        }
        for (item, (record, (license, action, target))) in items.iter().zip(selected) {
            let operation = match (middleware, work["version"].as_u64()) {
                (true, Some(1)) => {
                    if action.access_risk()
                        || !self
                            .baseline
                            .owns_record(item["user_id"].as_str().ok_or(MISMATCH)?, record)
                    {
                        return Err(MISMATCH.into());
                    }
                    &item["action"]
                }
                (false, Some(1)) => &item["outcome"]["propose"],
                (false, Some(2)) => &item["action"],
                _ => return Err(MISMATCH.into()),
            };
            if item["record"] != record
                || item["license"] != license
                || operation != action.key()
                || item["target"] != serde_json::json!(target)
                || (!middleware && item["access_loss_review"] != action.access_risk())
            {
                return Err(MISMATCH.into());
            }
        }
        Ok(())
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
    let saved: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid manual worklist")?;
    if serde_json::to_vec_pretty(&saved)? != bytes
        || (saved["kind"] == "manual_portfolio_review_only"
            && saved.as_object().is_none_or(|bundle| bundle.len() != 3))
    {
        return Err("use the exact original manual worklist from review".into());
    }
    let now = today();
    let middleware = saved["kind"] == middleware::REVIEW;
    let review = &options.review;
    let dry_run_sha256 = match (middleware, &options.dry_run, &options.dry_run_sha256) {
        (false, None, None) => None,
        (true, Some(path), Some(pin)) if !options.all => {
            let simulation = read_artifact(path, "middleware dry run", 16)?;
            let digest = hex_digest(Sha256::digest(&simulation));
            if !digest.eq_ignore_ascii_case(pin) {
                return Err("middleware dry run differs from the expected SHA-256".into());
            }
            if !middleware::compare_dry_run(&bytes, &simulation, now)?.exact_match() {
                return Err("resolve every missing, different or unexpected effect before capture".into());
            }
            Some(digest)
        }
        (true, _, _) => return Err("middleware snapshots require --app, today's --dry-run and its reviewed --dry-run-sha256".into()),
        _ => return Err("only a middleware review accepts a dry run".into()),
    };
    let entries = verification_entries(options.app.as_deref(), &saved)?;
    let mut profiles = BTreeMap::new();
    let decisions = match (&review.from, &review.decisions, &review.sheet_sha256) {
        (None, None, None) if !review.hold_figma && !review.include_access_loss => {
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
        (Some(from), Some(path), Some(pin)) if options.all && !middleware => {
            let (audit, sheet) = decisions::pinned_review(from, path, pin)?;
            if decisions::has_figma(&audit) != review.hold_figma {
                return Err(
                    "use --hold-figma exactly when the proposal audit includes Figma".into(),
                );
            }
            profiles =
                decisions::capture_bundle(ui, &audit, &sheet, review.include_access_loss, &saved)?;
            Some(DecisionBinding {
                audit_sha256: sheet.audit_sha256().into(),
                sheet_sha256: pin.to_ascii_lowercase(),
            })
        }
        _ => {
            return Err(
                "decision snapshots require --all, --from, --decisions and --sheet-sha256".into(),
            );
        }
    };
    for (key, work) in entries {
        profiles.get(key).ok_or(MISMATCH)?.check(key, work, now)?;
    }
    let archive = Archive {
        kind: if middleware { MIDDLEWARE } else { KIND }.into(),
        version: if decisions.is_some() { 2 } else { 1 },
        captured_on: now.to_string(),
        worklist_sha256: hex_digest(Sha256::digest(&bytes)),
        dry_run_sha256,
        decisions,
        all: options.all,
        profiles,
    };
    let output = serde_json::to_vec(&archive)?;
    if output.len() > 64 * 1024 * 1024 {
        return Err("assignment snapshot exceeds 64 MiB".into());
    }
    write_private_file(&options.export, "assignment snapshot", |mut file| {
        file.write_all(&output)?;
        file.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Private snapshot saved for {} profile(s), including unselected users. No changes authorized or applied.\nWorklist SHA-256: {}\nKeep this digest separately. Snapshot SHA-256: {}",
        archive.profiles.len(),
        archive.worklist_sha256,
        hex_digest(Sha256::digest(output))
    )?;
    Ok(())
}

pub(super) fn read(
    options: &Verify,
    worklist_sha256: &str,
    entries: &BTreeMap<&str, &Value>,
) -> Result<Option<Archive>> {
    let Some(path) = &options.snapshot else {
        return Ok(None);
    };
    let bytes = read_artifact(path, "assignment snapshot", 64)?;
    let pin = options
        .snapshot_sha256
        .as_deref()
        .ok_or("missing snapshot SHA-256")?;
    if !hex_digest(Sha256::digest(&bytes)).eq_ignore_ascii_case(pin) {
        return Err("snapshot differs from the expected SHA-256".into());
    }
    let archive: Archive =
        serde_json::from_slice(&bytes).map_err(|_| "invalid assignment snapshot")?;
    let captured = parse_date(&archive.captured_on)?;
    let middleware = entries
        .values()
        .any(|work| work["kind"] == middleware::REVIEW);
    let valid_pin = |pin: &str| {
        pin.len() == 64
            && pin
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    let valid_binding = match (
        archive.version,
        archive.dry_run_sha256.as_deref(),
        &archive.decisions,
    ) {
        (1, Some(pin), None) => {
            middleware && !options.all && archive.kind == MIDDLEWARE && valid_pin(pin)
        }
        (1, None, None) => !middleware && archive.kind == KIND,
        (2, None, Some(review)) => {
            !middleware
                && options.all
                && archive.kind == KIND
                && entries.values().all(|entry| entry["version"] == 2)
                && valid_pin(&review.audit_sha256)
                && valid_pin(&review.sheet_sha256)
        }
        _ => false,
    };
    if !valid_binding
        || archive.worklist_sha256 != worklist_sha256
        || archive.all != options.all
        || captured > options.as_of
        || !archive
            .profiles
            .keys()
            .map(String::as_str)
            .eq(entries.keys().copied())
        || serde_json::to_vec(&archive)? != bytes
    {
        return Err(MISMATCH.into());
    }
    let mut index = SubscriptionIndex::default();
    for (key, entry) in &archive.profiles {
        index.include(entry.baseline.scope(), None)?;
        entry.check(key, entries[key.as_str()], captured)?;
    }
    Ok(Some(archive))
}
