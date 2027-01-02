//! Independent directory evidence for one decision-bound downgrade.

mod direct;
mod provider;

pub use provider::{ProviderEvidence, ProviderOutcomes};

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Baseline, Coverage, Snapshot, Status};
use crate::apps::Profile;
use crate::apps::evidence::{Action, Finding, Owner};
use crate::apps::grants::{
    DirectoryFile, GrantKind, Grants, ProviderAssignments, distinct_ids, schema::DIRECTORY_OWNERS,
    valid_user_id,
};
use crate::apps::verification::Assignment;
use crate::hex_digest;

const SCOPE: &str =
    "use one directory and one dedicated assignment per person of the requested kind";
const SELECTION: &str = "select one directory downgrade to an independently populated tier";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirectoryMode {
    Groups,
    Direct,
}

impl DirectoryMode {
    // Reproduce the review ID with the original evidence first. Only the
    // second comparison may use a newly collected provider report.
    pub(crate) fn require_provider_before<'a, B: AsRef<[u8]>>(
        self,
        profile: &'a Profile,
        grants: &Grants,
        inventory: &[u8],
        report: &[u8],
        read: impl FnMut(&Path, DirectoryFile) -> Result<B, &'static str>,
    ) -> Result<&'a str, &'static str> {
        let check = match self {
            Self::Groups => profile.group_check.as_ref(),
            Self::Direct => profile.direct_check.as_ref(),
        }
        .ok_or("the original review must require the matching group_check or direct_check")?;
        let (map, original) = check.inputs(grants.date, read)?;
        let matches = match self {
            Self::Groups => profile
                .compare_group_report(grants, inventory, map.as_ref(), report)?
                .reconciled(),
            Self::Direct => profile
                .compare_direct_report(grants, inventory, map.as_ref(), report)?
                .reconciled(),
        };
        if !matches {
            return Err("pre-change provider report disagrees with the reviewed assignments");
        }
        // The roster cannot express Entra group assignment IDs, Okta priorities
        // or synchronized app-user statuses. Check the reviewed report too.
        if !ProviderAssignments::compare_reviewed(
            grants.date,
            map.as_ref(),
            original.as_ref(),
            report,
        )?
        .reconciled()
        {
            return Err(
                "provider bindings or status changed since review; reconcile and audit again",
            );
        }
        Ok(&check.map_sha256)
    }
}

pub(super) enum Stage {
    Before,
    Overlap,
    After,
}

/// Evidence for a destination-first group move on the snapshot date.
/// Never derive observations from the reviewed routing or the desired state.
pub struct GroupOverlap<'a> {
    /// Exact original application export used for checked routing.
    pub before_app: &'a [u8],
    /// Exact original directory export used for checked routing.
    pub before_directory: &'a [u8],
    /// Independently retained SHA-256 of the checked v2 routing.
    pub review_sha256: &'a str,
    /// New whole-inventory application CSV while both grants are present.
    pub overlap_app: &'a [u8],
    /// New directory observations including direct and effective memberships.
    pub overlap_directory: &'a [u8],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Directory {
    owner: Owner,
    authority_id: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    groups: BTreeMap<String, String>,
    // A direct grant belongs to a single application user, not a tier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    direct_grants: BTreeMap<String, String>,
    // Application user ID -> directory principal. Neither is an email address.
    subjects: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    kind: String,
    version: u8,
    snapshot_sha256: String,
    as_of: String,
    application: String,
    workspace: String,
    account: String,
    owner: String,
    authority_id: String,
    complete: bool,
    bindings: Vec<Binding>,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    license: String,
    group_id: String,
    dedicated_static: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    user_id: String,
    directory_user_id: String,
    identity_active: bool,
    app_assigned: bool,
    group_only: bool,
    direct_groups: Vec<String>,
    effective_groups: Vec<String>,
}

impl Directory {
    pub(super) fn capture(
        mode: DirectoryMode,
        grants: Option<&Grants>,
        rows: &[Finding],
    ) -> Result<Self, &'static str> {
        let grants = grants.ok_or("supply complete directory assignments and memberships")?;
        let mut authority = None;
        let mut groups = BTreeMap::new();
        let mut direct_grants = BTreeMap::new();
        let mut subjects = BTreeMap::new();
        for row in rows {
            let Some(("directory", subject)) = grants.bound_grant(row) else {
                return Err("reconcile every directory assignment, including protected users");
            };
            let (owner, kind) = row.corroborated_route().ok_or(SCOPE)?;
            let user = row.user_id.as_ref().ok_or(SCOPE)?;
            match (mode, kind) {
                (DirectoryMode::Groups, GrantKind::Group) => {
                    if groups
                        .insert(row.license.clone(), subject.grant_id.clone())
                        .is_some_and(|prior| prior != subject.grant_id)
                    {
                        return Err("use one dedicated static group per tier");
                    }
                }
                (DirectoryMode::Direct, GrantKind::Direct) => {
                    direct_grants.insert(user.clone(), subject.grant_id.clone());
                }
                _ => return Err(SCOPE),
            }
            let binding = (owner, &subject.authority_id);
            if authority
                .replace(binding)
                .is_some_and(|prior| prior != binding)
                || subjects
                    .insert(user.clone(), subject.user_id.clone())
                    .is_some()
            {
                return Err(SCOPE);
            }
        }
        let (owner, authority_id) = authority.ok_or(SCOPE)?;
        Ok(Self {
            owner,
            authority_id: authority_id.clone(),
            groups,
            direct_grants,
            subjects,
        })
    }

    pub(super) fn version(&self) -> u8 {
        if self.direct_grants.is_empty() { 3 } else { 4 }
    }

    pub(super) fn check(&self, baseline: &Baseline, items: &[Value]) -> Result<(), &'static str> {
        if baseline.scope().account.is_none()
            || !DIRECTORY_OWNERS.contains(&self.owner)
            || !valid_user_id(&self.authority_id)
            || !distinct_ids(self.subjects.values())
            || !self.subjects.keys().eq(baseline.users.keys())
        {
            return Err("bind the account and distinct opaque directory principal IDs");
        }
        let mut tiers = BTreeSet::new();
        for member in baseline.users.values() {
            let [row] = member.assignments.as_slice() else {
                return Err(SCOPE);
            };
            tiers.insert(row.license.as_str());
        }
        let kind = if self.direct_grants.is_empty() {
            if !distinct_ids(self.groups.values())
                || !tiers
                    .iter()
                    .copied()
                    .eq(self.groups.keys().map(String::as_str))
            {
                return Err(SCOPE);
            }
            "group"
        } else {
            if !self.groups.is_empty()
                || !distinct_ids(self.direct_grants.values())
                || !self.direct_grants.keys().eq(self.subjects.keys())
                || !distinct_ids(self.subjects.keys())
            {
                return Err(SCOPE);
            }
            "direct"
        };
        let [item] = items else { return Err(SELECTION) };
        if item["owner"] != json!(self.owner)
            || item["grant"] != kind
            || item["action"] != Action::Downgrade.key()
            || !item["target"]
                .as_str()
                .is_some_and(|tier| tiers.contains(tier))
        {
            return Err(SELECTION);
        }
        Ok(())
    }

    pub(super) fn compare(
        &self,
        baseline: &Baseline,
        snapshot: &Snapshot,
        bytes: &[u8],
        stage: Stage,
    ) -> Result<BTreeMap<usize, Status>, &'static str> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("directory observations exceed 16 MiB");
        }
        if !self.direct_grants.is_empty() {
            return self.compare_direct(baseline, snapshot, bytes, stage);
        }
        let report: Report = crate::apps::parse_named_report(
            bytes,
            &["bindings", "observations"],
            "expected named directory observations with explicit group lists",
        )?;
        let scope = baseline.scope();
        let date_matches = match stage {
            Stage::Before | Stage::Overlap => report.as_of == snapshot.archive.captured_on,
            Stage::After => report.as_of == snapshot.as_of.to_string(),
        };
        if report.kind != "directory_group_observations"
            || report.version != 1
            || !report.complete
            || report.snapshot_sha256 != snapshot.sha256
            || !date_matches
            || report.application != scope.application
            || report.workspace != scope.workspace
            || Some(report.account.as_str()) != scope.account
            || report.owner.parse::<Owner>()? != self.owner
            || report.authority_id != self.authority_id
            || report.observations.is_empty()
        {
            return Err(
                "expected complete directory observations for the same snapshot, scope and UTC date",
            );
        }
        // Check the source grant even if its last direct member moved away.
        let mut bindings = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for binding in report.bindings {
            if !self.groups.contains_key(&binding.license)
                || !valid_user_id(&binding.group_id)
                || !ids.insert(binding.group_id.to_ascii_lowercase())
                || bindings.insert(binding.license.clone(), binding).is_some()
            {
                return Err("unknown tier, invalid or ambiguous directory group binding");
            }
        }
        let mut observed = BTreeMap::new();
        for row in report.observations {
            for ids in [&row.direct_groups, &row.effective_groups] {
                if !distinct_ids(ids.iter()) {
                    return Err("invalid or duplicate observed group ID");
                }
            }
            if self.subjects.get(&row.user_id) != Some(&row.directory_user_id)
                || observed.insert(row.user_id.clone(), row).is_some()
            {
                return Err("unknown, changed or duplicate directory principal");
            }
        }
        let mut results = BTreeMap::new();
        for (user, member) in &baseline.users {
            let [assignment] = member.assignments.as_slice() else {
                return Err(SCOPE);
            };
            let source = self.groups.get(&assignment.license).ok_or(SCOPE)?;
            let target = assignment
                .target
                .as_ref()
                .map(|tier| self.groups.get(tier).ok_or(SCOPE))
                .transpose()?;
            let matches_groups = |ids: &[String]| match (&stage, target) {
                (Stage::Overlap, Some(target)) => {
                    ids.len() == 2 && ids.contains(source) && ids.contains(target)
                }
                (Stage::After, Some(target)) => ids == std::slice::from_ref(target),
                _ => ids == std::slice::from_ref(source),
            };
            let membership = match observed.get(user) {
                None => Status::Incomplete,
                Some(row)
                    if row.identity_active
                        && row.app_assigned
                        && row.group_only
                        && matches_groups(&row.direct_groups)
                        && matches_groups(&row.effective_groups) =>
                {
                    Status::Matches
                }
                Some(_) => Status::Differs,
            };
            let mut status = membership;
            for key in std::iter::once(&assignment.license).chain(&assignment.target) {
                let binding = match bindings.get(key) {
                    None => Status::Incomplete,
                    Some(b) if b.dedicated_static && self.groups[key] == b.group_id => {
                        Status::Matches
                    }
                    Some(_) => Status::Differs,
                };
                status = combine(&status, &binding);
            }
            results.insert(assignment.record, status);
        }
        Ok(results)
    }
}

pub(super) fn combine(left: &Status, right: &Status) -> Status {
    match (left, right) {
        (Status::Matches, Status::Matches) => Status::Matches,
        (Status::Differs, _) | (_, Status::Differs) => Status::Differs,
        _ => Status::Incomplete,
    }
}

impl Baseline {
    fn directory_selection(&self) -> Result<(&str, &Assignment), &'static str> {
        self.users
            .iter()
            .find_map(|(user, member)| {
                let [row] = member.assignments.as_slice() else {
                    return None;
                };
                row.action.is_some().then_some((user.as_str(), row))
            })
            .ok_or(SELECTION)
    }
}

impl Snapshot {
    /// Prepare private v1 directory observations for every original user.
    /// Only scope and lookup keys come from the pinned v3 or v4 snapshot. Collect
    /// principal IDs, bindings and access independently before marking complete.
    pub fn directory_template(&self) -> Result<Value, &'static str> {
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let directory = entry
            .directory
            .as_ref()
            .ok_or("use a decision-bound directory snapshot (v3 or v4)")?;
        let scope = entry.baseline.scope();
        if !directory.direct_grants.is_empty() {
            return Ok(directory.direct_template(self, scope));
        }
        let bindings = directory
            .groups
            .keys()
            .map(|license| json!({"license": license, "group_id": null, "dedicated_static": null}));
        let observations = directory.subjects.keys().map(|user| {
            json!({
                "user_id": user, "directory_user_id": null,
                "identity_active": null, "app_assigned": null, "group_only": null,
                "direct_groups": null, "effective_groups": null,
            })
        });
        let mut template = json!({
            "kind": "directory_group_observations", "version": 1,
            "snapshot_sha256": self.sha256, "as_of": self.as_of.to_string(),
            "application": scope.application, "workspace": scope.workspace, "account": scope.account,
            "owner": directory.owner, "authority_id": directory.authority_id, "complete": false,
        });
        template["bindings"] = Value::Array(bindings.collect());
        template["observations"] = Value::Array(observations.collect());
        Ok(template)
    }

    /// Minimize today's pinned group snapshot to the one accepted assignment.
    /// Save privately for independent administrator review. This does not
    /// recheck current membership, confer approval or call the directory.
    pub fn group_review(&self, today: Date) -> Result<Value, &'static str> {
        if self.archive.version != 3 || self.archive.captured_on != today.to_string() {
            return Err("use today's decision-bound directory group snapshot (v3)");
        }
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let directory = entry.directory.as_ref().ok_or(SELECTION)?;
        let scope = entry.baseline.scope();
        let (user, row) = entry.baseline.directory_selection()?;
        let target = row.target.as_ref().ok_or(SELECTION)?;
        let mut review = json!({
            "kind": "directory_group_review_only", "version": 1,
            "as_of": self.archive.captured_on, "snapshot_sha256": self.sha256,
            "application": scope.application, "workspace": scope.workspace, "account": scope.account,
            "owner": directory.owner, "authority_id": directory.authority_id,
            "user_id": user, "directory_user_id": directory.subjects[user],
            "license": row.license, "source_group_id": directory.groups[&row.license],
            "action": "downgrade", "target": target, "target_group_id": directory.groups[target],
            "checks": [
                "Obtain separate approval. Recheck both IDs, protections, group dependencies, role priority, costs and recovery before any change.",
                "Stop unless both groups are dedicated and static. Verify the destination first and preserve application access. Never disable the identity or change admin rights.",
                "After sync, independently verify directory grants and effective application seats for everyone."
            ]
        });
        review.sort_all_objects();
        Ok(review)
    }

    /// Return private v2 routing only if independent same-day exports still
    /// match every original seat, group binding and membership. Includes both
    /// file digests. The caller must verify provenance, ordering and approval.
    pub fn checked_group_review(
        &self,
        today: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Value, &'static str> {
        if self.as_of != today {
            return Err("compare pre-change observations on the snapshot date");
        }
        self.reconstruct_group_review(today, application_csv, directory_json)
    }

    fn reconstruct_group_review(
        &self,
        captured: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Value, &'static str> {
        let mut review = self.group_review(captured)?;
        self.check_before(captured, application_csv, directory_json)?;
        review["version"] = json!(2);
        review["before_app_sha256"] = json!(hex_digest(Sha256::digest(application_csv)));
        review["before_directory_sha256"] = json!(hex_digest(Sha256::digest(directory_json)));
        review.sort_all_objects();
        Ok(review)
    }

    fn check_before(
        &self,
        captured: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<(), &'static str> {
        self.check_before_access(captured, application_csv)?;
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let baseline = &entry.baseline;
        let grants = entry.directory.as_ref().ok_or(SELECTION)?.compare(
            baseline,
            self,
            directory_json,
            Stage::Before,
        )?;
        if grants.values().any(|s| *s != Status::Matches) {
            return Err(
                "pre-change directory evidence is incomplete or differs from the original assignments",
            );
        }
        Ok(())
    }

    pub(super) fn reproduce_group_review(
        &self,
        captured: Date,
        application_csv: &[u8],
        directory_json: &[u8],
        pin: &str,
    ) -> Result<String, &'static str> {
        let review = self.reconstruct_group_review(captured, application_csv, directory_json)?;
        let bytes = serde_json::to_vec_pretty(&review)
            .map_err(|_| "cannot encode checked group routing")?;
        let digest = hex_digest(Sha256::digest(bytes));
        if !digest.eq_ignore_ascii_case(pin) {
            return Err("original observations did not reproduce the checked group review SHA-256");
        }
        Ok(digest)
    }

    /// Check the intermediate state for a single reviewed downgrade. The selected
    /// user must have both directory groups but only the destination seat.
    /// Returns private checkpoint JSON bytes and the SHA-256 to retain separately,
    /// not authorization to remove a membership. Verify collection order independently.
    pub fn check_group_overlap(
        &self,
        today: Date,
        evidence: GroupOverlap<'_>,
    ) -> Result<(Vec<u8>, String), &'static str> {
        if self.as_of != today {
            return Err("compare group overlap on the snapshot date");
        }
        self.reconstruct_group_overlap(today, evidence)
    }

    pub(super) fn reconstruct_group_overlap(
        &self,
        captured: Date,
        evidence: GroupOverlap<'_>,
    ) -> Result<(Vec<u8>, String), &'static str> {
        let review = self.reproduce_group_review(
            captured,
            evidence.before_app,
            evidence.before_directory,
            evidence.review_sha256,
        )?;
        if evidence.overlap_app.len() > super::MAX_SIZE {
            return Err("application observations exceed 64 MiB");
        }
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let baseline = &entry.baseline;
        // The destination must already be effective in the application. The
        // temporary second group is permitted only in this directory check.
        let seats = baseline.compare(evidence.overlap_app, captured, Coverage::WholeInventory)?;
        if seats.values().any(|s| *s != Status::Matches) {
            return Err(
                "stop: verify the destination seat, continued access and every other assignment during overlap",
            );
        }
        let groups = entry.directory.as_ref().ok_or(SELECTION)?.compare(
            baseline,
            self,
            evidence.overlap_directory,
            Stage::Overlap,
        )?;
        if groups.values().any(|s| *s != Status::Matches) {
            return Err(
                "stop: verify both dedicated groups for the selected person and unchanged grants for everyone else",
            );
        }
        let mut checkpoint = json!({
            "kind": "directory_group_overlap_check", "version": 1,
            "as_of": self.archive.captured_on, "assignments": seats.len(),
            "group_review_sha256": review,
            "overlap_app_sha256": hex_digest(Sha256::digest(evidence.overlap_app)),
            "overlap_directory_sha256": hex_digest(Sha256::digest(evidence.overlap_directory)),
        });
        checkpoint.sort_all_objects();
        let bytes = serde_json::to_vec_pretty(&checkpoint)
            .map_err(|_| "cannot encode group overlap checkpoint")?;
        let digest = hex_digest(Sha256::digest(&bytes));
        Ok((bytes, digest))
    }
}
