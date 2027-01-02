//! Replay the CLI's private pre-change snapshot without a current workspace.

mod directory;
pub(super) mod replay;

pub(crate) use directory::DirectoryMode;
pub use directory::{GroupOverlap, ProviderEvidence, ProviderOutcomes};

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Baseline, Coverage, Phase, Status};
use crate::apps::evidence::{Finding, Policy};
use crate::apps::grants::Grants;
use crate::apps::{
    contracts::agreement::SubscriptionIndex, middleware, portfolio::PORTFOLIO_LIMIT, valid_key,
};
use crate::people::{fresh_export, parse_export_date};
use crate::{hex_digest, valid_pin};

const KIND: &str = "manual_assignment_snapshot";
const GROUPS: &str = "directory_group_snapshot";
const DIRECT: &str = "directory_direct_snapshot";
const MIDDLEWARE: &str = "middleware_assignment_snapshot";
const MISMATCH: &str = "snapshot does not match the original worklist, scope or dates";
const MAX_SIZE: usize = 64 * 1024 * 1024;

/// Independently retain these two digests when sharing provider-checked routing.
/// Neither authenticates the source of the exports or authorizes a change.
#[derive(Debug)]
pub struct ProviderHandoff {
    /// SHA-256 of the portable, pretty-printed group or direct review JSON.
    pub review_sha256: String,
    /// Separate v1 binding of that routing, the reviewed map and the fresh report.
    pub handoff_sha256: String,
}

impl ProviderHandoff {
    pub(crate) fn new(
        review: &Value,
        map_sha256: &str,
        before_sha256: &str,
    ) -> Result<Self, &'static str> {
        let bytes =
            serde_json::to_vec_pretty(review).map_err(|_| "cannot encode checked routing")?;
        let review_sha256 = hex_digest(Sha256::digest(bytes));
        Ok(Self {
            handoff_sha256: Self::digest(&review_sha256, map_sha256, before_sha256),
            review_sha256,
        })
    }

    fn digest(review: &str, map: &str, before: &str) -> String {
        // The checked review already binds the snapshot, capture day and both observations.
        let mut hash = Sha256::new();
        hash.update(b"seatwise-provider-handoff-v1\0");
        hash.update(review);
        hash.update(map);
        hash.update(before);
        hex_digest(hash.finalize())
    }

    pub(crate) fn check_binding(
        &self,
        evidence: &ProviderEvidence<'_>,
    ) -> Result<(), &'static str> {
        let review = self.review_sha256.to_ascii_lowercase();
        if !valid_pin(&review)
            || !valid_pin(evidence.map_sha256)
            || !valid_pin(evidence.before_sha256)
            || self.handoff_sha256
                != Self::digest(&review, evidence.map_sha256, evidence.before_sha256)
        {
            return Err(
                "routing, map or pre-change report differs from the provider handoff SHA-256",
            );
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecisionBinding {
    pub(crate) audit_sha256: String,
    pub(crate) sheet_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    kind: String,
    version: u8,
    captured_on: String,
    worklist_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    dry_run_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decisions: Option<DecisionBinding>,
    all: bool,
    profiles: BTreeMap<String, Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) review_id: String,
    pub(crate) inventory_date: String,
    pub(crate) baseline: Baseline,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) directory: Option<directory::Directory>,
}

type Entries<'a> = BTreeMap<&'a str, &'a Value>;

pub(crate) fn parse_worklist(bytes: &[u8]) -> Result<Value, &'static str> {
    if bytes.len() > MAX_SIZE {
        return Err("manual worklist exceeds 64 MiB");
    }
    let saved: Value = serde_json::from_slice(bytes).map_err(|_| "invalid manual worklist")?;
    // Capture and replay both require the original CLI encoding. In particular,
    // parsing into Value alone would silently accept duplicate object keys.
    if serde_json::to_vec_pretty(&saved).map_err(|_| "invalid manual worklist")? != bytes
        || (saved["kind"] == "manual_portfolio_review_only"
            && saved.as_object().is_none_or(|bundle| bundle.len() != 3))
    {
        return Err("use the exact original manual worklist from review");
    }
    Ok(saved)
}

pub(crate) fn verification_entries<'a>(
    app: Option<&'a str>,
    saved: &'a Value,
) -> Result<Entries<'a>, &'static str> {
    let bundle = saved["kind"] == "manual_portfolio_review_only";
    if bundle
        && (!matches!(saved["version"].as_u64(), Some(1 | 2))
            || !saved["worklists"].as_object().is_some_and(|entries| {
                entries.values().all(|work| {
                    work["version"] == saved["version"] && work["kind"] == "manual_review_only"
                })
            }))
    {
        return Err("invalid or mixed manual bundle versions");
    }
    if let Some(key) = app {
        if !valid_key(key) {
            return Err("invalid profile key");
        }
        let work = if bundle {
            &saved["worklists"][key]
        } else {
            saved
        };
        return Ok(BTreeMap::from([(key, work)]));
    }
    let entries = saved["worklists"]
        .as_object()
        .filter(|entries| bundle && !entries.is_empty() && entries.len() <= PORTFOLIO_LIMIT)
        .ok_or("expected a nonempty manual portfolio bundle")?;
    let mut count = 0;
    for (key, work) in entries {
        if !valid_key(key) {
            return Err("invalid bundle profile key");
        }
        count += work["items"].as_array().ok_or("missing selection")?.len();
        if count > PORTFOLIO_LIMIT {
            return Err("bundle exceeds the portfolio handoff limit");
        }
    }
    Ok(entries
        .iter()
        .map(|(key, work)| (key.as_str(), work))
        .collect())
}

impl Entry {
    pub(crate) fn bind_directory(
        &mut self,
        mode: DirectoryMode,
        policy: &Policy,
        grants: Option<&Grants>,
        rows: &[Finding],
    ) -> Result<(), &'static str> {
        if policy.coverage_days.is_none() {
            return Err("confirm activity coverage before a directory review");
        }
        self.directory = Some(directory::Directory::capture(mode, grants, rows)?);
        Ok(())
    }

    fn check(&self, key: &str, work: &Value, captured: Date) -> Result<(), &'static str> {
        let scope = self.baseline.scope();
        let middleware = work["kind"] == middleware::REVIEW;
        let scenario = if middleware {
            work
        } else {
            &work["selected_scenario"]
        };
        let items = work["items"].as_array().ok_or(MISMATCH)?;
        if let Some(directory) = &self.directory {
            if self.inventory_date != captured.to_string() {
                return Err("directory snapshots require today's inventory");
            }
            directory.check(&self.baseline, items)?;
        }
        let selected = self.baseline.selection();
        if work["profile"] != key
            || !valid_pin(&self.review_id)
            || work["review_id"] != self.review_id
            || scenario["application"] != scope.application
            || scenario["workspace"] != scope.workspace
            || scenario["as_of"] != self.inventory_date
            || !fresh_export(parse_export_date(&self.inventory_date)?, captured)
            || items.len() != selected.len()
            || items.is_empty()
            || items.len() > PORTFOLIO_LIMIT
        {
            return Err(MISMATCH);
        }
        if middleware {
            if work["version"] != 1
                || work["account"].as_str().is_none()
                || work["account"].as_str() != scope.account
            {
                return Err(MISMATCH);
            }
        } else if work["kind"] != "manual_review_only"
            || scenario["audited"] != self.baseline.assignments()
            || scenario["changes"] != selected.len()
        {
            return Err(MISMATCH);
        }
        for (item, (record, (license, action, target))) in items.iter().zip(selected) {
            let operation = match (middleware, work["version"].as_u64()) {
                (true, Some(1)) => {
                    if action.access_risk()
                        || !self
                            .baseline
                            .owns_record(item["user_id"].as_str().ok_or(MISMATCH)?, record)
                    {
                        return Err(MISMATCH);
                    }
                    &item["action"]
                }
                (false, Some(1)) => &item["outcome"]["propose"],
                (false, Some(2)) => &item["action"],
                _ => return Err(MISMATCH),
            };
            if item["record"] != record
                || item["license"] != license
                || operation != action.key()
                || item.get("target") != Some(&json!(target))
                || (!middleware && item["access_loss_review"] != action.access_risk())
            {
                return Err(MISMATCH);
            }
        }
        Ok(())
    }
}

impl Archive {
    fn check(&self, all: bool, entries: &Entries<'_>, as_of: Date) -> Result<(), &'static str> {
        let captured = parse_export_date(&self.captured_on)?;
        let middleware = entries
            .values()
            .any(|work| work["kind"] == middleware::REVIEW);
        let valid_binding = match (
            self.version,
            self.dry_run_sha256.as_deref(),
            &self.decisions,
        ) {
            (1, Some(pin), None) => middleware && !all && self.kind == MIDDLEWARE && valid_pin(pin),
            (1, None, None) => !middleware && self.kind == KIND,
            (2..=4, simulation, Some(review)) => {
                valid_pin(&review.audit_sha256)
                    && valid_pin(&review.sheet_sha256)
                    && match simulation {
                        Some(pin) if self.version == 2 => {
                            middleware && !all && self.kind == MIDDLEWARE && valid_pin(pin)
                        }
                        Some(_) => false,
                        None => {
                            !middleware
                                && all
                                && match (self.version, self.kind.as_str()) {
                                    (2, KIND) => true,
                                    (3, GROUPS) | (4, DIRECT) => entries.len() == 1,
                                    _ => false,
                                }
                                && entries.values().all(|entry| entry["version"] == 2)
                        }
                    }
            }
            _ => false,
        };
        if !valid_binding
            || self.all != all
            || captured > as_of
            || !self
                .profiles
                .keys()
                .map(String::as_str)
                .eq(entries.keys().copied())
        {
            return Err(MISMATCH);
        }
        let mut index = SubscriptionIndex::default();
        for (key, entry) in &self.profiles {
            if entry.directory.as_ref().map(directory::Directory::version)
                != (self.version >= 3).then_some(self.version)
            {
                return Err(MISMATCH);
            }
            index.include(entry.baseline.scope(), None)?;
            entry.check(key, entries[key.as_str()], captured)?;
        }
        Ok(())
    }
}

pub(crate) fn encode(
    entries: &Entries<'_>,
    profiles: BTreeMap<String, Entry>,
    captured: Date,
    all: bool,
    worklist_sha256: String,
    dry_run_sha256: Option<String>,
    decisions: Option<DecisionBinding>,
) -> Result<Vec<u8>, &'static str> {
    let (kind, version) = match profiles.values().find_map(|entry| entry.directory.as_ref()) {
        Some(directory) if directory.version() == 4 => (DIRECT, 4),
        Some(_) => (GROUPS, 3),
        None => (
            if dry_run_sha256.is_some() {
                MIDDLEWARE
            } else {
                KIND
            },
            if decisions.is_some() { 2 } else { 1 },
        ),
    };
    let archive = Archive {
        kind: kind.into(),
        version,
        captured_on: captured.to_string(),
        worklist_sha256,
        dry_run_sha256,
        decisions,
        all,
        profiles,
    };
    archive.check(all, entries, captured)?;
    let output = serde_json::to_vec(&archive).map_err(|_| "cannot encode assignment snapshot")?;
    if output.len() > MAX_SIZE {
        return Err("assignment snapshot exceeds 64 MiB");
    }
    Ok(output)
}

/// A checked private CLI assignment snapshot bound to the original worklist
/// and one observation date. Not evidence of authorization or execution.
pub struct Snapshot {
    archive: Archive,
    sha256: String,
    as_of: Date,
}

impl Snapshot {
    /// Verify exact snapshot bytes against an independently retained digest.
    /// Supply the original worklist bytes, `Some(key)` for `--app` or `None`
    /// for `--all`, the observation date and the actual UTC day. Neither
    /// current settings nor archived policy decisions are reevaluated.
    pub fn parse_pinned(
        snapshot: &[u8],
        expected_sha256: &str,
        worklist: &[u8],
        profile: Option<&str>,
        as_of: Date,
        today: Date,
    ) -> Result<Self, &'static str> {
        if !fresh_export(as_of, today) {
            return Err("observations must be from today or yesterday UTC");
        }
        Self::load(snapshot, expected_sha256, worklist, profile, as_of)
    }

    fn load(
        snapshot: &[u8],
        expected_sha256: &str,
        worklist: &[u8],
        profile: Option<&str>,
        as_of: Date,
    ) -> Result<Self, &'static str> {
        if snapshot.len() > MAX_SIZE {
            return Err("assignment snapshot exceeds 64 MiB");
        }
        let sha256 = hex_digest(Sha256::digest(snapshot));
        if !sha256.eq_ignore_ascii_case(expected_sha256) {
            return Err("snapshot differs from the expected SHA-256");
        }
        let archive: Archive =
            serde_json::from_slice(snapshot).map_err(|_| "invalid assignment snapshot")?;
        if serde_json::to_vec(&archive).map_err(|_| MISMATCH)? != snapshot {
            return Err(MISMATCH);
        }
        let saved = parse_worklist(worklist)?;
        if archive.worklist_sha256 != hex_digest(Sha256::digest(worklist)) {
            return Err(MISMATCH);
        }
        let entries = verification_entries(profile, &saved)?;
        archive.check(profile.is_none(), &entries, as_of)?;
        for entry in archive.profiles.values() {
            entry.baseline.scenarios(Coverage::WholeInventory)?;
        }
        Ok(Self {
            archive,
            sha256,
            as_of,
        })
    }

    /// Local profile keys required for this comparison, in receipt order.
    pub fn profiles(&self) -> impl Iterator<Item = &str> {
        self.archive.profiles.keys().map(String::as_str)
    }

    pub(crate) fn provider_binding(
        &self,
        today: Date,
        report: &[u8],
        report_sha256: &str,
    ) -> Result<(&str, &str, DirectoryMode), &'static str> {
        let mode = match self.archive.version {
            3 => DirectoryMode::Groups,
            4 => DirectoryMode::Direct,
            _ => return Err("expected a directory snapshot"),
        };
        if self.as_of != today || self.archive.captured_on != today.to_string() {
            return Err("recheck the provider on the snapshot date");
        }
        if report.len() > 16 * 1024 * 1024 {
            return Err("pre-change provider report exceeds 16 MiB");
        }
        if hex_digest(Sha256::digest(report)) != report_sha256 {
            return Err("pre-change provider report differs from the reviewed SHA-256");
        }
        let (key, entry) = self.archive.profiles.first_key_value().ok_or(MISMATCH)?;
        Ok((key, &entry.review_id, mode))
    }

    pub(in crate::apps) fn check_before_access(
        &self,
        captured: Date,
        application_csv: &[u8],
    ) -> Result<(), &'static str> {
        if application_csv.len() > MAX_SIZE {
            return Err("application observations exceed 64 MiB");
        }
        let mut entries = self.archive.profiles.values();
        let baseline = &entries.next().ok_or(MISMATCH)?.baseline;
        if entries.next().is_some() || self.archive.captured_on != captured.to_string() {
            return Err(MISMATCH);
        }
        let seats = super::compare_scenarios(
            baseline.scenarios_at(Coverage::WholeInventory, Phase::Before)?,
            application_csv,
            baseline.scope(),
            captured,
        )?;
        if seats.values().any(|s| *s != Status::Matches) {
            return Err(
                "pre-change application evidence is incomplete or differs from the original assignments",
            );
        }
        Ok(())
    }

    pub(in crate::apps) fn check_before_grants(&self, grants: &Grants) -> Result<(), &'static str> {
        let baseline = &self
            .archive
            .profiles
            .values()
            .next()
            .ok_or(MISMATCH)?
            .baseline;
        let scope = baseline.scope();
        let mut expected = baseline.scenarios_at(Coverage::WholeInventory, Phase::Before)?;
        let mismatch = "bound grants must match every original application identity and assignment";
        for (email, id, tier) in grants.bound_assignments() {
            let member = expected.get_mut(id).ok_or(mismatch)?;
            if member.email_sha256 != super::email_digest(scope, email)
                || member.expected.remove(tier) != Some(true)
            {
                return Err(mismatch);
            }
        }
        if expected
            .values()
            .any(|member| member.expected.values().any(|&held| held))
        {
            return Err(mismatch);
        }
        Ok(())
    }

    pub(crate) fn submission_pins(&self) -> Result<(&str, &str), &'static str> {
        match (&self.archive.decisions, &self.archive.dry_run_sha256) {
            (Some(binding), Some(simulation))
                if self.archive.captured_on == self.as_of.to_string() =>
            {
                Ok((&binding.sheet_sha256, simulation))
            }
            _ => Err("use today's decision-bound middleware snapshot (v2)"),
        }
    }

    /// Blank private CSV templates keyed by profile. Never fill them from
    /// the intended changes: observe effective access independently.
    pub fn templates(&self, coverage: Coverage) -> Result<BTreeMap<&str, Vec<u8>>, String> {
        if self.archive.version >= 3 && coverage != Coverage::WholeInventory {
            return Err("directory templates require --whole-inventory".into());
        }
        self.archive
            .profiles
            .iter()
            .map(|(key, entry)| {
                entry
                    .baseline
                    .template(self.as_of, coverage)
                    .map(|csv| (key.as_str(), csv))
                    .map_err(|e| format!("profile {key}: {e}"))
            })
            .collect()
    }

    /// Compare independent application CSVs keyed by exact local profile
    /// name. Missing or extra profiles fail the whole comparison.
    pub fn compare(
        &self,
        observations: &BTreeMap<&str, &[u8]>,
        coverage: Coverage,
    ) -> Result<Comparison, String> {
        if !self.profiles().eq(observations.keys().copied()) {
            return Err("expected observations for exactly the snapshot profiles".into());
        }
        self.compare_with(coverage, None, |key| Ok(observations[key]))
    }

    /// Check a directory group snapshot v3 against one complete application
    /// CSV and an independent `directory_group_observations` v1 report.
    /// Both sources must agree for a record to match.
    pub fn compare_groups(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Comparison, String> {
        if self.archive.version != 3 {
            return Err("expected a directory group snapshot (v3)".into());
        }
        self.compare_with(Coverage::WholeInventory, Some(directory_json), |_| {
            Ok(application_csv)
        })
    }

    /// Compare all effective seats and the independently observed in-place
    /// direct assignments against a pinned directory snapshot v4.
    pub fn compare_direct(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Comparison, String> {
        if self.archive.version != 4 {
            return Err("expected a direct directory snapshot (v4)".into());
        }
        self.compare_with(Coverage::WholeInventory, Some(directory_json), |_| {
            Ok(application_csv)
        })
    }

    pub(crate) fn compare_with<T: AsRef<[u8]>>(
        &self,
        coverage: Coverage,
        directory: Option<&[u8]>,
        mut read: impl FnMut(&str) -> Result<T, String>,
    ) -> Result<Comparison, String> {
        let mut receipts = Receipts::new(
            self.as_of,
            coverage,
            &self.archive.worklist_sha256,
            Some(self),
        );
        for (key, entry) in &self.archive.profiles {
            receipts.add(key, entry, read(key)?.as_ref(), directory)?;
        }
        receipts.finish(self.archive.all)
    }
}

/// Private evidence comparison, not proof of execution or realized savings.
pub struct Comparison {
    /// Original assignment records consistent with the observed state.
    pub matched: usize,
    /// Records requiring investigation, including any application access loss.
    pub needs_review: usize,
    /// CLI-compatible single-profile or portfolio receipt.
    pub receipt: Value,
}

impl Comparison {
    /// Exact private CLI receipt bytes and the digest to retain separately.
    pub fn export(&self) -> Result<(Vec<u8>, String), &'static str> {
        let bytes =
            serde_json::to_vec_pretty(&self.receipt).map_err(|_| "cannot encode receipt")?;
        let digest = hex_digest(Sha256::digest(&bytes));
        Ok((bytes, digest))
    }
}

pub(crate) struct Receipts<'a> {
    as_of: Date,
    coverage: Coverage,
    digest: &'a str,
    snapshot: Option<&'a Snapshot>,
    profiles: BTreeMap<String, Value>,
    matched: usize,
    pending: usize,
}

impl<'a> Receipts<'a> {
    pub(crate) fn new(
        as_of: Date,
        coverage: Coverage,
        digest: &'a str,
        snapshot: Option<&'a Snapshot>,
    ) -> Self {
        Self {
            as_of,
            coverage,
            digest,
            snapshot,
            profiles: BTreeMap::new(),
            matched: 0,
            pending: 0,
        }
    }

    fn describe(&self, receipt: &mut Value) {
        let version = if let Some(snapshot) = self.snapshot {
            receipt["snapshot_sha256"] = json!(snapshot.sha256);
            receipt["coverage"] = json!("selection");
            let decisions = &snapshot.archive.decisions;
            let simulation = &snapshot.archive.dry_run_sha256;
            if let Some(binding) = decisions {
                receipt["decisions"] = json!(binding);
            }
            if let Some(pin) = simulation {
                receipt["dry_run_sha256"] = json!(pin);
            }
            match (decisions, simulation) {
                _ if snapshot.archive.version == 4 => 8,
                _ if snapshot.archive.version == 3 => 7,
                (Some(_), Some(_)) => 6,
                (Some(_), None) => 5,
                (None, Some(_)) => 4,
                (None, None) => 3,
            }
        } else if self.coverage == Coverage::WholeInventory {
            2
        } else {
            1
        };
        receipt["version"] = json!(version);
        receipt["worklist_sha256"] = json!(self.digest);
        receipt["observed_date"] = json!(self.as_of.to_string());
        if self.coverage == Coverage::WholeInventory {
            receipt["coverage"] = json!("whole_inventory");
        }
    }

    pub(crate) fn add(
        &mut self,
        key: &str,
        entry: &Entry,
        observed: &[u8],
        directory: Option<&[u8]>,
    ) -> Result<BTreeMap<usize, Status>, String> {
        let mut receipt = json!({
            "kind":"manual_evidence_comparison", "profile":key, "review_id":entry.review_id,
            "observations_sha256":hex_digest(Sha256::digest(observed)),
            "inventory_date":entry.inventory_date,
        });
        let mut results = entry
            .baseline
            .compare(observed, self.as_of, self.coverage)
            .map_err(|e| format!("profile {key}: {e}"))?;
        match (&entry.directory, directory, self.snapshot) {
            (Some(directory), Some(bytes), Some(snapshot)) if self.coverage == Coverage::WholeInventory => {
                let upstream = directory.compare(&entry.baseline, snapshot, bytes, directory::Stage::After)?;
                receipt["directory_sha256"] = json!(hex_digest(Sha256::digest(bytes)));
                receipt["directory_records"] = json!(upstream);
                receipt["application_records"] = json!(results);
                for (record, status) in &mut results {
                    *status = directory::combine(status, upstream.get(record).ok_or(MISMATCH)?);
                }
            }
            (None, None, _) => {}
            _ => return Err("directory snapshots require --whole-inventory and --directory-observed; omit directory observations for other snapshots".into()),
        }
        let pass = results.values().filter(|s| **s == Status::Matches).count();
        let review = results.len() - pass;
        self.matched += pass;
        self.pending += review;
        receipt["matched"] = json!(pass);
        receipt["needs_review"] = json!(review);
        receipt["records"] = json!(results);
        self.describe(&mut receipt);
        if self.coverage == Coverage::WholeInventory {
            receipt["selected_records"] =
                json!(entry.baseline.selection().into_keys().collect::<Vec<_>>());
        }
        self.profiles.insert(key.to_owned(), receipt);
        Ok(results)
    }

    pub(crate) fn finish(mut self, all: bool) -> Result<Comparison, String> {
        let mut receipt = if all {
            let mut bundle = json!({
                "kind":"manual_portfolio_comparison", "matched":self.matched, "needs_review":self.pending,
                "profiles":std::mem::take(&mut self.profiles),
            });
            self.describe(&mut bundle);
            bundle
        } else {
            self.profiles
                .into_values()
                .next()
                .ok_or("missing comparison")?
        };
        receipt.sort_all_objects();
        Ok(Comparison {
            matched: self.matched,
            needs_review: self.pending,
            receipt,
        })
    }
}
