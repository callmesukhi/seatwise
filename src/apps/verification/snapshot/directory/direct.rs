//! Personal grants whose immutable assignment ID survives an in-place tier change.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Baseline, Directory, Owner, SCOPE, SELECTION, Snapshot, Stage, Status, distinct_ids};
use crate::apps::{collector::Scope, parse_named_report, valid_key};
use crate::hex_digest;

const KIND: &str = "directory_direct_observations";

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
    supports_in_place: bool,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    user_id: String,
    directory_user_id: String,
    identity_active: bool,
    app_assigned: bool,
    admin: bool,
    direct_only: bool,
    isolated: bool,
    grant_ids: Vec<String>,
    direct_licenses: Vec<String>,
    effective_licenses: Vec<String>,
}

impl Directory {
    pub(super) fn direct_template(&self, snapshot: &Snapshot, scope: Scope<'_>) -> Value {
        let observations = self.subjects.keys().map(|id| {
            json!({
                "user_id": id, "directory_user_id": null, "identity_active": null,
                "app_assigned": null, "admin": null, "direct_only": null, "isolated": null,
                "grant_ids": null, "direct_licenses": null, "effective_licenses": null,
            })
        });
        json!({
            "kind": KIND, "version": 1, "snapshot_sha256": snapshot.sha256,
            "as_of": snapshot.as_of.to_string(), "application": scope.application,
            "workspace": scope.workspace, "account": scope.account, "owner": self.owner,
            "authority_id": self.authority_id, "complete": false, "supports_in_place": null,
            "observations": Value::Array(observations.collect()),
        })
    }

    pub(super) fn compare_direct(
        &self,
        baseline: &Baseline,
        snapshot: &Snapshot,
        bytes: &[u8],
        stage: Stage,
    ) -> Result<BTreeMap<usize, Status>, &'static str> {
        let report: Report = parse_named_report(
            bytes,
            &["observations"],
            "expected named direct directory observations with explicit grants and tiers",
        )?;
        let date_matches = match stage {
            Stage::Before => report.as_of == snapshot.archive.captured_on,
            Stage::After => report.as_of == snapshot.as_of.to_string(),
            Stage::Overlap => return Err("direct assignments cannot use group overlap"),
        };
        let scope = baseline.scope();
        if report.kind != KIND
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
                "expected complete direct observations for the same snapshot, scope and UTC date",
            );
        }
        if !report.supports_in_place {
            return Err(
                "stop: direct verification requires an access-preserving in-place tier change",
            );
        }
        if !distinct_ids(report.observations.iter().flat_map(|row| &row.grant_ids)) {
            return Err("invalid or duplicate direct assignment ID");
        }
        let mut observed = BTreeMap::new();
        for row in report.observations {
            for licenses in [&row.direct_licenses, &row.effective_licenses] {
                let mut seen = BTreeSet::new();
                if licenses
                    .iter()
                    .any(|tier| !valid_key(tier) || !seen.insert(tier))
                {
                    return Err("invalid or duplicate directory license");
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
            let tier = match (&stage, &assignment.target) {
                (Stage::After, Some(target)) => target,
                _ => &assignment.license,
            };
            let status = match observed.get(user) {
                None => Status::Incomplete,
                Some(row)
                    if row.identity_active
                        && row.app_assigned
                        && !row.admin
                        && row.direct_only
                        && row.isolated
                        && row.grant_ids == std::slice::from_ref(&self.direct_grants[user])
                        && row.direct_licenses == std::slice::from_ref(tier)
                        && row.effective_licenses == std::slice::from_ref(tier) =>
                {
                    Status::Matches
                }
                Some(_) => Status::Differs,
            };
            results.insert(assignment.record, status);
        }
        Ok(results)
    }
}

impl Snapshot {
    /// Export only the accepted person's private routing after checking both
    /// independent pre-change exports for everyone. Not approval or a write.
    pub fn checked_direct_review(
        &self,
        today: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Value, &'static str> {
        if self.as_of != today {
            return Err("compare pre-change observations on the snapshot date");
        }
        self.reconstruct_direct_review(today, application_csv, directory_json)
    }

    pub(in crate::apps::verification::snapshot) fn reconstruct_direct_review(
        &self,
        captured: Date,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<Value, &'static str> {
        if self.archive.version != 4 || self.archive.captured_on != captured.to_string() {
            return Err("use today's decision-bound direct directory snapshot (v4)");
        }
        self.check_before(captured, application_csv, directory_json)?;
        let entry = self.archive.profiles.values().next().ok_or(SELECTION)?;
        let directory = entry.directory.as_ref().ok_or(SELECTION)?;
        let scope = entry.baseline.scope();
        let (user, row) = entry.baseline.directory_selection()?;
        let mut review = json!({
            "kind": "directory_direct_review_only", "version": 1,
            "as_of": self.archive.captured_on, "snapshot_sha256": self.sha256,
            "before_app_sha256": hex_digest(Sha256::digest(application_csv)),
            "before_directory_sha256": hex_digest(Sha256::digest(directory_json)),
            "application": scope.application, "workspace": scope.workspace, "account": scope.account,
            "owner": directory.owner, "authority_id": directory.authority_id,
            "user_id": user, "directory_user_id": directory.subjects[user],
            "grant_id": directory.direct_grants[user], "license": row.license,
            "action": "downgrade", "target": row.target,
            "checks": [
                "Obtain separate approval. Recheck live identities, protection, assignment, role mapping, costs and recovery.",
                "Stop unless the same isolated grant can change tier in place without interrupting access. Never remove or recreate it, disable an identity or change admin rights.",
                "After sync, independently verify directory grants and effective application seats for everyone."
            ]
        });
        review.sort_all_objects();
        Ok(review)
    }
}
