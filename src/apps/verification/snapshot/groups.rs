//! Dedicated group assignments for one decision-bound downgrade.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Baseline, Coverage, Phase, Snapshot, Status};
use crate::apps::evidence::{Action, Finding, Owner};
use crate::apps::grants::{GrantKind, Grants, schema::DIRECTORY_OWNERS, valid_user_id};
use crate::apps::verification::compare_scenarios;
use crate::hex_digest;

const SCOPE: &str =
    "use one directory, one dedicated static group per tier and one seat per person";
const SELECTION: &str = "select one directory group downgrade to an independently populated tier";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Directory {
    owner: Owner,
    authority_id: String,
    groups: BTreeMap<String, String>,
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
    pub(super) fn capture(grants: Option<&Grants>, rows: &[Finding]) -> Result<Self, &'static str> {
        let grants = grants.ok_or("supply complete directory assignments and memberships")?;
        let mut authority = None;
        let mut groups = BTreeMap::new();
        let mut subjects = BTreeMap::new();
        for row in rows {
            let Some(("directory", subject)) = grants.bound_grant(row) else {
                return Err("reconcile every directory assignment, including protected users");
            };
            let Some((owner, GrantKind::Group)) = row.corroborated_route() else {
                return Err(SCOPE);
            };
            let binding = (owner, &subject.authority_id);
            if authority
                .replace(binding)
                .is_some_and(|prior| prior != binding)
                || groups
                    .insert(row.license.clone(), subject.grant_id.clone())
                    .is_some_and(|prior| prior != subject.grant_id)
                || subjects
                    .insert(row.user_id.clone().ok_or(SCOPE)?, subject.user_id.clone())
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
            subjects,
        })
    }

    pub(super) fn check(&self, baseline: &Baseline, items: &[Value]) -> Result<(), &'static str> {
        let unique = |ids: &BTreeMap<String, String>| {
            let mut seen = BTreeSet::new();
            ids.values()
                .all(|id| valid_user_id(id) && seen.insert(id.to_ascii_lowercase()))
        };
        if baseline.scope().account.is_none()
            || !DIRECTORY_OWNERS.contains(&self.owner)
            || !valid_user_id(&self.authority_id)
            || !unique(&self.groups)
            || !unique(&self.subjects)
            || !self.subjects.keys().eq(baseline.users.keys())
        {
            return Err("bind the account and distinct opaque directory group and principal IDs");
        }
        let mut tiers = BTreeSet::new();
        for member in baseline.users.values() {
            let [row] = member.assignments.as_slice() else {
                return Err(SCOPE);
            };
            tiers.insert(&row.license);
        }
        if !tiers.into_iter().eq(self.groups.keys()) {
            return Err(SCOPE);
        }
        let [item] = items else { return Err(SELECTION) };
        if item["owner"] != json!(self.owner)
            || item["grant"] != "group"
            || item["action"] != Action::Downgrade.key()
            || !item["target"]
                .as_str()
                .is_some_and(|tier| self.groups.contains_key(tier))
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
        phase: Phase,
    ) -> Result<BTreeMap<usize, Status>, &'static str> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("directory observations exceed 16 MiB");
        }
        let report: Report = crate::apps::parse_named_report(
            bytes,
            &["bindings", "observations"],
            "expected named directory observations with explicit group lists",
        )?;
        let scope = baseline.scope();
        let date_matches = match phase {
            Phase::Before => report.as_of == snapshot.archive.captured_on,
            Phase::After => report.as_of == snapshot.as_of.to_string(),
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
                let mut seen = BTreeSet::new();
                if ids
                    .iter()
                    .any(|id| !valid_user_id(id) || !seen.insert(id.to_ascii_lowercase()))
                {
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
            let tier = match phase {
                Phase::Before => &assignment.license,
                Phase::After => assignment.target.as_ref().unwrap_or(&assignment.license),
            };
            let group = self.groups.get(tier).ok_or(SCOPE)?;
            let membership = match observed.get(user) {
                None => Status::Incomplete,
                Some(row)
                    if row.identity_active
                        && row.app_assigned
                        && row.group_only
                        && row.direct_groups == std::slice::from_ref(group)
                        && row.effective_groups == std::slice::from_ref(group) =>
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

impl Snapshot {
    /// Prepare private v1 directory observations for every original user and tier.
    /// Only the scope and lookup keys come from the pinned v3 snapshot. Collect
    /// principal IDs, bindings and access independently before marking complete.
    pub fn directory_template(&self) -> Result<Value, &'static str> {
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let directory = entry
            .directory
            .as_ref()
            .ok_or("use a decision-bound directory group snapshot (v3)")?;
        let scope = entry.baseline.scope();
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
        let (user, row) = entry
            .baseline
            .users
            .iter()
            .find_map(|(user, member)| {
                member
                    .assignments
                    .iter()
                    .find(|a| a.action.is_some())
                    .map(|a| (user, a))
            })
            .ok_or(SELECTION)?;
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

    pub(super) fn reconstruct_group_review(
        &self,
        captured: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Value, &'static str> {
        let mut review = self.group_review(captured)?;
        if application_csv.len() > super::MAX_SIZE {
            return Err("application observations exceed 64 MiB");
        }
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let baseline = &entry.baseline;
        let seats = compare_scenarios(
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
        let groups = entry.directory.as_ref().ok_or(SELECTION)?.compare(
            baseline,
            self,
            directory_json,
            Phase::Before,
        )?;
        if groups.values().any(|s| *s != Status::Matches) {
            return Err(
                "pre-change directory evidence is incomplete or differs from the original group assignments",
            );
        }
        review["version"] = json!(2);
        review["before_app_sha256"] = json!(hex_digest(Sha256::digest(application_csv)));
        review["before_directory_sha256"] = json!(hex_digest(Sha256::digest(directory_json)));
        review.sort_all_objects();
        Ok(review)
    }
}
