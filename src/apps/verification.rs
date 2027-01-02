//! Compare a manual selection with an independent application export, never an IdP write result.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::collector::{Scope, identities};
use super::evidence::{Action, Finding, Outcome};
use super::grants::schema::OBSERVATIONS;
use super::grants::valid_user_id;
use super::valid_key;
use crate::UserEmail;

pub(crate) mod snapshot;
pub use snapshot::replay::{
    ApplicationOutcomes, Outcomes, ProviderReplay, Replay, ReplaySummary, WorkflowReplay,
};
pub use snapshot::{
    Comparison, GroupOverlap, ProviderEvidence, ProviderHandoff, ProviderOutcomes, Snapshot,
};

/// Which original records to include in a template or outcome comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    /// Check all entitlements of selected users and report only selected records.
    Selection,
    /// Require observations for every original user and report every original record.
    WholeInventory,
}

/// Observations apply to a user's complete selected scenario, not just the source tier.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Explicit tier states agree and application access remains active, non-administrative.
    Matches,
    /// At least one expected tier was not independently reported.
    Incomplete,
    /// Access, administrator status or an observed assignment conflicts with the scenario.
    Differs,
    /// Access loss cannot be validated from entitlement evidence alone.
    AccessReview,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    application: String,
    workspace: String,
    account: String,
    as_of: String,
    user_id: String,
    email: String,
    license: String,
    assigned: bool,
    access_active: bool,
    admin: bool,
}

#[derive(Default)]
struct Scenario<'a> {
    email_sha256: &'a str,
    expected: BTreeMap<&'a str, bool>,
    observed: BTreeMap<String, bool>,
    conflicting_access: bool,
    checked: Vec<usize>,
    access_loss: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Before,
    After,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    record: usize,
    license: String,
    action: Option<Action>,
    target: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    email_sha256: String,
    assignments: Vec<Assignment>,
}

/// Private original assignments and selected transitions for later comparison.
/// Contains stable IDs and linkable email digests, not anonymous data. The host
/// must bind this to the worklist and protect the exact saved bytes independently.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    application: String,
    workspace: String,
    account: Option<String>,
    users: BTreeMap<String, Member>,
}

fn email_digest(scope: Scope<'_>, email: &UserEmail) -> String {
    // Do not give the same address a common identifier across subscriptions.
    let mut hash = Sha256::new();
    for field in [
        scope.application,
        scope.workspace,
        scope.account.unwrap_or_default(),
    ] {
        hash.update(field);
        hash.update([0]);
    }
    hash.update(email.as_str());
    crate::hex_digest(hash.finalize())
}

impl Baseline {
    fn project(rows: &[Finding], scope: Scope<'_>) -> Result<Self, &'static str> {
        let mut users = BTreeMap::new();
        for (id, email) in identities(rows)? {
            users.insert(
                id.to_owned(),
                Member {
                    email_sha256: email_digest(scope, email),
                    assignments: Vec::new(),
                },
            );
        }
        for row in rows {
            let member = row
                .user_id
                .as_deref()
                .and_then(|id| users.get_mut(id))
                .ok_or("unknown original identity")?;
            let (action, target) = match row.outcome {
                Outcome::Propose(action) => (Some(action), row.target.clone()),
                _ => (None, None),
            };
            member.assignments.push(Assignment {
                record: row.record,
                license: row.license.clone(),
                action,
                target,
            });
        }
        Ok(Self {
            application: scope.application.into(),
            workspace: scope.workspace.into(),
            account: scope.account.map(str::to_owned),
            users,
        })
    }

    /// Capture every assignment after marking all unselected proposals as kept.
    /// This does not authorize, perform or verify any change.
    pub fn capture(rows: &[Finding], scope: Scope<'_>) -> Result<Self, &'static str> {
        let baseline = Self::project(rows, scope)?;
        baseline.scenarios(Coverage::WholeInventory)?;
        Ok(baseline)
    }

    /// Subscription to which every observation must belong.
    pub fn scope(&self) -> Scope<'_> {
        Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: self.account.as_deref(),
        }
    }

    /// Number of original assignments, including unselected people and other tiers.
    pub fn assignments(&self) -> usize {
        self.users.values().map(|m| m.assignments.len()).sum()
    }

    fn owns_record(&self, user_id: &str, record: usize) -> bool {
        self.users
            .get(user_id)
            .is_some_and(|member| member.assignments.iter().any(|a| a.record == record))
    }

    /// Selected record, source license, action and destination, in original record order.
    pub fn selection(&self) -> BTreeMap<usize, (&str, Action, Option<&str>)> {
        self.users
            .values()
            .flat_map(|m| &m.assignments)
            .filter_map(|a| {
                Some((
                    a.record,
                    (a.license.as_str(), a.action?, a.target.as_deref()),
                ))
            })
            .collect()
    }

    fn scenarios(&self, coverage: Coverage) -> Result<BTreeMap<&str, Scenario<'_>>, &'static str> {
        self.scenarios_at(coverage, Phase::After)
    }

    fn scenarios_at(
        &self,
        coverage: Coverage,
        phase: Phase,
    ) -> Result<BTreeMap<&str, Scenario<'_>>, &'static str> {
        if self.scope().validate()?.id == "figma" {
            return Err("expected a mapped application and workspace");
        }
        let mut scenarios = BTreeMap::new();
        let mut records = BTreeSet::new();
        let mut emails = BTreeSet::new();
        let mut has_selection = false;
        for (id, member) in &self.users {
            let email = &member.email_sha256;
            if !valid_user_id(id)
                || email.len() != 64
                || !email
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || !emails.insert(email)
                || member.assignments.is_empty()
            {
                return Err("missing or ambiguous original identity");
            }
            let mut scenario = Scenario {
                email_sha256: email,
                ..Scenario::default()
            };
            for row in &member.assignments {
                let selected = row.action.is_some();
                if row.record < 2
                    || !records.insert(row.record)
                    || !valid_key(&row.license)
                    || scenario
                        .expected
                        .insert(&row.license, !selected || phase == Phase::Before)
                        .is_some()
                {
                    return Err("conflicting original assignments");
                }
                if selected || coverage == Coverage::WholeInventory {
                    scenario.checked.push(row.record);
                }
                if matches!(row.action, Some(Action::Keep | Action::Review))
                    || (row.action == Some(Action::Downgrade)) != row.target.is_some()
                {
                    return Err("invalid proposed transition");
                }
                has_selection |= selected;
                scenario.access_loss |=
                    phase == Phase::After && row.action.is_some_and(Action::access_risk);
                if let Some(target) = &row.target {
                    if !valid_key(target)
                        || scenario
                            .expected
                            .insert(target, phase == Phase::After)
                            .is_some()
                    {
                        return Err("conflicting destination assignments");
                    }
                }
            }
            scenarios.insert(id.as_str(), scenario);
        }
        if !has_selection {
            return Err("no selected proposals to compare");
        }
        Ok(scenarios)
    }

    /// Prepare a blank independent observation file for the original scope.
    pub fn template(&self, as_of: Date, coverage: Coverage) -> Result<Vec<u8>, &'static str> {
        write_template(self.scenarios(coverage)?, self.scope(), as_of)
    }

    /// Compare effective application evidence, not intended changes. The host
    /// must check the original snapshot digest, scope and observation date.
    pub fn compare(
        &self,
        observations: impl Read,
        as_of: Date,
        coverage: Coverage,
    ) -> Result<BTreeMap<usize, Status>, &'static str> {
        compare_scenarios(self.scenarios(coverage)?, observations, self.scope(), as_of)
    }
}

/// Prepare a private CSV of the entitlements to check for each selected user.
/// Supply the complete evaluated inventory, marking unselected proposals as kept.
/// Email and effective states must come from an independent application export.
/// Formula-like identifiers cannot be exported. Use [`compare`] with an
/// independently constructed observation file rather than changing an ID.
pub fn template(rows: &[Finding], scope: Scope<'_>, as_of: Date) -> Result<Vec<u8>, &'static str> {
    template_for(rows, scope, as_of, Coverage::Selection)
}

/// Like [`template`], optionally including stable IDs and tiers of unselected users.
/// The whole-inventory file is more sensitive and must be explicitly requested.
pub fn template_for(
    rows: &[Finding],
    scope: Scope<'_>,
    as_of: Date,
    coverage: Coverage,
) -> Result<Vec<u8>, &'static str> {
    Baseline::project(rows, scope)?.template(as_of, coverage)
}

fn write_template(
    scenarios: BTreeMap<&str, Scenario<'_>>,
    scope: Scope<'_>,
    as_of: Date,
) -> Result<Vec<u8>, &'static str> {
    let account = scope.account.unwrap_or_default();
    let stamp = as_of.to_string();
    let mut csv = csv::Writer::from_writer(Vec::new());
    let failed = "cannot write observation template";
    csv.write_record(OBSERVATIONS.columns).map_err(|_| failed)?;
    for (id, scenario) in scenarios {
        if scenario.checked.is_empty() {
            continue;
        }
        if crate::formula_like(id) || crate::formula_like(account) {
            return Err(
                "cannot export formula-like identifiers; supply independent observations without a template",
            );
        }
        for &license in scenario.expected.keys() {
            csv.write_record([
                scope.application,
                scope.workspace,
                account,
                &stamp,
                id,
                "",
                license,
                "",
                "",
                "",
            ])
            .map_err(|_| failed)?;
        }
    }
    csv.into_inner().map_err(|_| failed)
}

/// Compare an evaluated roster with explicit post-change states for one mapped subscription.
/// Returns proposal results only. Contradictory observations for other users are
/// an error, not a successful comparison. Use [`compare_for`] for full coverage.
/// The caller must validate freshness and independently establish the provenance of both sources.
pub fn compare(
    rows: &[Finding],
    observations: impl Read,
    application: &str,
    workspace: &str,
    account: Option<&str>,
    as_of: Date,
) -> Result<BTreeMap<usize, Status>, &'static str> {
    compare_for(
        rows,
        observations,
        Scope {
            application,
            workspace,
            account,
        },
        as_of,
        Coverage::Selection,
    )
}

/// Compare independent states against a complete evaluated roster, with unselected
/// proposals marked as kept. Validate freshness and provenance before calling.
/// Each checked record inherits its user's entire outcome. Absence never confirms
/// release. A conflicting access state is a review signal, not proof of a change.
pub fn compare_for(
    rows: &[Finding],
    observations: impl Read,
    scope: Scope<'_>,
    as_of: Date,
    coverage: Coverage,
) -> Result<BTreeMap<usize, Status>, &'static str> {
    Baseline::project(rows, scope)?.compare(observations, as_of, coverage)
}

// A receiver has no sender roster. Use the independently reconciled grants
// for all of this person's tiers, not just the one named in the request.
pub(super) fn matches_current_access(
    grants: &super::grants::Grants,
    user_id: &str,
    record: usize,
    target: Option<&str>,
    observations: &[u8],
) -> Result<bool, &'static str> {
    let scope = grants.scope();
    let mut licenses = grants.bound_licenses(user_id).peekable();
    let (email, _) = licenses.peek().ok_or("missing current grant identity")?;
    let digest = email_digest(scope, email);
    let mut scenario = Scenario {
        email_sha256: &digest,
        expected: licenses.map(|(_, tier)| (tier, true)).collect(),
        checked: vec![record],
        ..Scenario::default()
    };
    if let Some(tier) = target {
        if scenario.expected.insert(tier, false).is_some() {
            return Ok(false);
        }
    }
    let results = compare_scenarios(
        BTreeMap::from([(user_id, scenario)]),
        observations,
        scope,
        grants.date,
    )?;
    Ok(results.get(&record) == Some(&Status::Matches))
}

fn compare_scenarios(
    mut scenarios: BTreeMap<&str, Scenario<'_>>,
    observations: impl Read,
    scope: Scope<'_>,
    as_of: Date,
) -> Result<BTreeMap<usize, Status>, &'static str> {
    let stamp = as_of.to_string();
    let mut input = OBSERVATIONS.reader(observations)?;
    for observation in input.deserialize::<Observation>() {
        let observed = observation.map_err(|_| "invalid effective-access evidence")?;
        let email = UserEmail::parse(&observed.email).map_err(|_| "invalid observed identity")?;
        let scenario = scenarios
            .get_mut(observed.user_id.as_str())
            .ok_or("unknown observed identity")?;
        if observed.application != scope.application
            || observed.workspace != scope.workspace
            || observed.account != scope.account.unwrap_or_default()
            || observed.as_of != stamp
            || !valid_key(&observed.license)
            || scenario.email_sha256 != email_digest(scope, &email)
        {
            return Err("effective-access evidence has a conflicting scope, date or identity");
        }
        scenario.conflicting_access |= !observed.access_active || observed.admin;
        if scenario
            .observed
            .insert(observed.license, observed.assigned)
            .is_some()
        {
            return Err("duplicate observed assignment");
        }
    }
    if scenarios.values().all(|s| s.observed.is_empty()) {
        return Err("no effective-access observations");
    }
    let mut results = BTreeMap::new();
    for s in scenarios.values() {
        let differs = s.conflicting_access
            || s.observed.iter().any(|(key, &assigned)| {
                s.expected.get(key.as_str()).copied().unwrap_or(false) != assigned
            });
        if s.checked.is_empty() && differs {
            return Err(
                "conflicting access or license evidence outside the selection; investigate with --whole-inventory",
            );
        }
        let incomplete = s.expected.keys().any(|key| !s.observed.contains_key(*key));
        for &record in &s.checked {
            let status = if s.access_loss {
                Status::AccessReview
            } else if differs {
                Status::Differs
            } else if incomplete {
                Status::Incomplete
            } else {
                Status::Matches
            };
            results.insert(record, status);
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::evidence::access_review_fixture;

    #[test]
    fn editable_templates_reject_formula_prefixes_without_rewriting_observed_ids() {
        let date = jiff::civil::date(2026, 1, 1);
        let scope = Scope {
            application: "custom",
            workspace: "west",
            account: None,
        };
        let mut rows = access_review_fixture();
        rows[1].user_id = Some("+unused".into());
        assert!(template(&rows, scope, date).is_ok());
        assert!(template_for(&rows, scope, date, Coverage::WholeInventory).is_err());
        assert!(
            template(
                &rows,
                Scope {
                    account: Some("-1"),
                    ..scope
                },
                date
            )
            .is_err()
        );
        for id in ["+1", "-1", "\u{ff1d}1", "\u{feff}=1", "=1+1"] {
            rows[0].user_id = Some(id.into());
            let error = template(&rows, scope, date).unwrap_err();
            assert!(error.contains("formula-like") && !error.contains(id));
        }
        let observed = b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
            custom,west,,2026-01-01,=1+1,lee@example.com,pro,false,false,false\n";
        let results = compare(&rows, &observed[..], "custom", "west", None, date).unwrap();
        assert_eq!(results[&2], Status::AccessReview);
    }

    #[test]
    fn restored_baseline_preserves_access_review_and_rejects_conflicting_identities() {
        let rows = access_review_fixture();
        let scope = Scope {
            application: "custom",
            workspace: "west",
            account: None,
        };
        let date = jiff::civil::date(2026, 1, 1);
        let original = Baseline::capture(&rows, scope).unwrap();
        let mut stored = serde_json::to_value(original).unwrap();
        let restored: Baseline = serde_json::from_value(stored.clone()).unwrap();
        let observed = b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
            custom,west,,2026-01-01,u1,lee@example.com,pro,false,false,false\n";
        let results = restored
            .compare(&observed[..], date, Coverage::Selection)
            .unwrap();
        assert_eq!(results[&2], Status::AccessReview);
        stored["users"]["u2"]["email_sha256"] = stored["users"]["u1"]["email_sha256"].clone();
        let conflicting: Baseline = serde_json::from_value(stored).unwrap();
        assert!(
            conflicting
                .compare(&observed[..], date, Coverage::Selection)
                .is_err()
        );
        assert!(
            conflicting
                .template(date, Coverage::WholeInventory)
                .is_err()
        );
    }

    #[test]
    fn access_loss_cannot_be_confirmed_by_an_unassigned_license() {
        let date = jiff::civil::date(2026, 1, 1);
        let rows = access_review_fixture();
        let evidence = b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
            custom,west,,2026-01-01,u1,lee@example.com,pro,false,false,false\n";
        let result = compare(&rows, &evidence[..], "custom", "west", None, date).unwrap();
        assert_eq!(result[&2], Status::AccessReview);
        assert!(compare(&rows, &evidence[..], "figma", "west", None, date).is_err());
    }
}
