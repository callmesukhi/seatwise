//! Compare a manual selection with an independent application export, never an IdP write result.

use std::collections::BTreeMap;
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::evidence::{Action, Finding, Outcome};
use super::{find, valid_key};
use crate::UserEmail;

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
    expected: BTreeMap<&'a str, bool>,
    observed: BTreeMap<String, bool>,
    conflicting_access: bool,
    selected: Vec<usize>,
    access_loss: bool,
}

/// Compare an evaluated roster with explicit post-change states for one mapped subscription.
/// Only proposals are checked; retain *all* other rows to detect collateral changes.
/// The caller must validate freshness and independently establish the provenance of both sources.
pub fn compare(
    rows: &[Finding],
    observations: impl Read,
    application: &str,
    workspace: &str,
    account: Option<&str>,
    as_of: Date,
) -> Result<BTreeMap<usize, Status>, &'static str> {
    if application == "figma" || find(application).is_none() || !valid_key(workspace) {
        return Err("expected a mapped application and workspace");
    }
    let mut identities = BTreeMap::new();
    let mut ids = BTreeMap::new();
    let mut scenarios = BTreeMap::<_, Scenario>::new();
    for row in rows {
        let id = row
            .user_id
            .as_deref()
            .ok_or("original inventory needs stable user_id values")?;
        if id.is_empty()
            || id.len() > 256
            || id.contains('@')
            || id.chars().any(|c| c.is_control() || c.is_whitespace())
            || identities
                .insert(id, &row.email)
                .is_some_and(|e| e != &row.email)
            || ids
                .insert(&row.email, id)
                .is_some_and(|previous| previous != id)
        {
            return Err("missing or ambiguous original user_id");
        }
        let scenario = scenarios.entry(id).or_default();
        let selected = matches!(row.outcome, Outcome::Propose(_));
        if scenario.expected.insert(&row.license, !selected).is_some() {
            return Err("conflicting original assignments");
        }
        if let Outcome::Propose(action) = row.outcome {
            if action == Action::Keep || (action == Action::Downgrade) != row.target.is_some() {
                return Err("invalid proposed transition");
            }
            scenario.selected.push(row.record);
            scenario.access_loss |= action.access_risk();
            if let Some(target) = &row.target {
                if scenario.expected.insert(target, true).is_some() {
                    return Err("conflicting destination assignments");
                }
            }
        }
    }
    let stamp = as_of.to_string();
    let mut input = csv::Reader::from_reader(observations);
    for observation in input.deserialize::<Observation>() {
        let observed = observation.map_err(|_| "invalid effective-access evidence")?;
        let email = UserEmail::parse(&observed.email).map_err(|_| "invalid observed identity")?;
        if observed.application != application
            || observed.workspace != workspace
            || observed.account != account.unwrap_or_default()
            || observed.as_of != stamp
            || !valid_key(&observed.license)
            || identities.get(observed.user_id.as_str()).copied() != Some(&email)
        {
            return Err("effective-access evidence has a conflicting scope, date or identity");
        }
        let scenario = scenarios
            .get_mut(observed.user_id.as_str())
            .ok_or("unknown observed identity")?;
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
        let incomplete = s.expected.keys().any(|key| !s.observed.contains_key(*key));
        for &record in &s.selected {
            let status = if s.access_loss {
                Status::AccessReview
            } else if differs {
                Status::Differs
            } else if incomplete {
                Status::Incomplete
            } else {
                Status::Matches
            };
            if results.insert(record, status).is_some() {
                return Err("duplicate verification record");
            }
        }
    }
    if results.is_empty() {
        return Err("no selected proposals to compare");
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::evidence::{Policy, evaluate};

    #[test]
    fn access_loss_cannot_be_confirmed_by_an_unassigned_license() {
        let date = jiff::civil::date(2026, 1, 1);
        let policy: Policy = toml::from_str("licenses.pro.inactive = 'deactivate'").unwrap();
        let input = b"user_id,email,license,protected,assigned_on,last_active\n\
            u1,lee@example.com,pro,false,2024-01-01,2024-02-01\n";
        let rows = evaluate(&input[..], &policy, date).unwrap();
        let evidence = b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
            custom,west,,2026-01-01,u1,lee@example.com,pro,false,false,false\n";
        let result = compare(&rows, &evidence[..], "custom", "west", None, date).unwrap();
        assert_eq!(result[&2], Status::AccessReview);
        assert!(compare(&rows, &evidence[..], "figma", "west", None, date).is_err());
    }
}
