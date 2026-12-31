//! Compare a manual selection with an independent application export, never an IdP write result.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::collector::{Scope, identities};
use super::evidence::{Action, Finding, Outcome};
use super::valid_key;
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

struct Scenario<'a> {
    email: &'a UserEmail,
    expected: BTreeMap<&'a str, bool>,
    observed: BTreeMap<String, bool>,
    conflicting_access: bool,
    selected: Vec<usize>,
    access_loss: bool,
}

fn scenarios<'a>(
    rows: &'a [Finding],
    scope: Scope<'_>,
) -> Result<BTreeMap<&'a str, Scenario<'a>>, &'static str> {
    if scope.validate()?.id == "figma" {
        return Err("expected a mapped application and workspace");
    }
    let mut scenarios = BTreeMap::new();
    for (id, email) in identities(rows)? {
        scenarios.insert(
            id,
            Scenario {
                email,
                expected: BTreeMap::new(),
                observed: BTreeMap::new(),
                conflicting_access: false,
                selected: Vec::new(),
                access_loss: false,
            },
        );
    }
    let mut records = BTreeSet::new();
    for row in rows {
        let id = row
            .user_id
            .as_deref()
            .ok_or("original inventory needs stable user_id values")?;
        let scenario = scenarios.get_mut(id).ok_or("unknown original identity")?;
        let selected = matches!(row.outcome, Outcome::Propose(_));
        if !valid_key(&row.license) || scenario.expected.insert(&row.license, !selected).is_some() {
            return Err("conflicting original assignments");
        }
        if let Outcome::Propose(action) = row.outcome {
            if matches!(action, Action::Keep | Action::Review)
                || (action == Action::Downgrade) != row.target.is_some()
            {
                return Err("invalid proposed transition");
            }
            if !records.insert(row.record) {
                return Err("duplicate verification record");
            }
            scenario.selected.push(row.record);
            scenario.access_loss |= action.access_risk();
            if let Some(target) = &row.target {
                if !valid_key(target) || scenario.expected.insert(target, true).is_some() {
                    return Err("conflicting destination assignments");
                }
            }
        }
    }
    if records.is_empty() {
        return Err("no selected proposals to compare");
    }
    Ok(scenarios)
}

/// Prepare a private CSV of the entitlements to check for each selected user.
/// Supply the complete evaluated inventory, marking unselected proposals as kept.
/// Email and effective states must come from an independent application export.
/// Formula-like identifiers cannot be exported. Use [`compare`] with an
/// independently constructed observation file rather than changing an ID.
pub fn template(rows: &[Finding], scope: Scope<'_>, as_of: Date) -> Result<Vec<u8>, &'static str> {
    let scenarios = scenarios(rows, scope)?;
    let account = scope.account.unwrap_or_default();
    let stamp = as_of.to_string();
    let mut csv = csv::Writer::from_writer(Vec::new());
    let failed = "cannot write observation template";
    csv.write_record([
        "application",
        "workspace",
        "account",
        "as_of",
        "user_id",
        "email",
        "license",
        "assigned",
        "access_active",
        "admin",
    ])
    .map_err(|_| failed)?;
    for (id, scenario) in scenarios {
        if scenario.selected.is_empty() {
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
    let mut scenarios = scenarios(
        rows,
        Scope {
            application,
            workspace,
            account,
        },
    )?;
    let stamp = as_of.to_string();
    let mut input = csv::Reader::from_reader(observations);
    for observation in input.deserialize::<Observation>() {
        let observed = observation.map_err(|_| "invalid effective-access evidence")?;
        let email = UserEmail::parse(&observed.email).map_err(|_| "invalid observed identity")?;
        let scenario = scenarios
            .get_mut(observed.user_id.as_str())
            .ok_or("unknown observed identity")?;
        if observed.application != application
            || observed.workspace != workspace
            || observed.account != account.unwrap_or_default()
            || observed.as_of != stamp
            || !valid_key(&observed.license)
            || scenario.email != &email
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
