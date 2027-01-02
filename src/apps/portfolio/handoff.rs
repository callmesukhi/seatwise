//! Manual review documents shared by the CLI and in-memory hosts.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Proposal, Summary};
use crate::apps::evidence::{Finding, Outcome, Owner, Policy};
use crate::apps::grants::GrantKind;

pub(crate) fn instructions(owner: Owner) -> Result<&'static str, &'static str> {
    Ok(match owner {
        Owner::Direct => {
            "Confirm no upstream authority. Review the assignment in the application admin console."
        }
        Owner::DirectScim => {
            "Confirm the SCIM client is authoritative and supports this entitlement. Review the provisioning mapping and verify the effective license after sync. Never disable the identity or remove the user to change a seat."
        }
        Owner::Okta
        | Owner::Entra
        | Owner::PingOne
        | Owner::Google
        | Owner::OneLogin
        | Owner::JumpCloud
        | Owner::Keycloak
        | Owner::Idp => {
            "Confirm the direct app grant or dedicated group by immutable ID in the named IdP. Stop on inherited, dynamic, shared or conflicting grants. Check app assignment, role priority and SCIM sync. Never disable the directory identity."
        }
        Owner::Middleware => {
            "Have the provisioning workflow owner review the source mapping and a dry run. Do not override the downstream application."
        }
        Owner::Manual => {
            "Identify one authoritative administrator and provisioning system before taking any action."
        }
        Owner::Hybrid => return Err("unresolved hybrid owner"),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disclosure {
    Proposals,
    #[cfg(feature = "cli")]
    Records,
    #[cfg(feature = "cli")]
    Emails,
}

impl Disclosure {
    fn version(self) -> u8 {
        if self == Self::Proposals { 2 } else { 1 }
    }

    fn item(self, row: &Finding) -> Result<Value, &'static str> {
        match self {
            Self::Proposals => {
                let mut item = json!(Proposal::mapped(row).ok_or("unresolved proposal owner")?);
                item["grant"] = json!(row.grant);
                Ok(item)
            }
            #[cfg(feature = "cli")]
            Self::Records | Self::Emails => Ok(detail(row, self == Self::Emails)),
        }
    }
}

fn detail(r: &Finding, email: bool) -> Value {
    let mut result = json!({"record":r.record,"owner":r.owner,"grant":r.grant,"classification":r.classification,"license":r.license,"target":r.target,"outcome":r.outcome,
                        "reason":r.reason,"last_active":r.last_active.map(|v|v.to_string()),"premium":r.premium.map(|v|v.to_string())});
    if email {
        result["email"] = json!(r.email.as_str());
    }
    result
}

pub(crate) fn audit_record(row: &Finding, emails: bool) -> Value {
    let mut record = detail(row, emails);
    record["activity"] = row
        .observations
        .iter()
        .map(|s| {
            let mut observation = json!({
                "column": s.column, "kind": s.kind, "window_days": s.window_days,
                "last": s.last.map(|day| day.to_string()), "recent": s.recent
            });
            if let Some(start) = s.period_start {
                observation["period_start"] = json!(start.to_string());
                observation["period_end"] = observation["last"].take();
            }
            observation
        })
        .collect();
    record
}

pub(crate) fn records_report(summary: &Summary, review_id: &str, records: Vec<Value>) -> Value {
    let mut report = json!({
        "version": 1, "summary": summary, "detail_level": "records", "review_id": review_id,
    });
    report["records"] = Value::Array(records);
    report.sort_all_objects();
    report
}

pub(crate) fn bundle(
    worklists: BTreeMap<impl serde::Serialize, Value>,
    disclosure: Disclosure,
) -> Value {
    let mut bundle = json!({"version":disclosure.version(), "kind":"manual_portfolio_review_only", "worklists":worklists});
    // Downstream hosts can enable serde_json's preserve_order feature.
    bundle.sort_all_objects();
    bundle
}

pub(crate) fn manual_worklist(
    key: &str,
    review_id: &str,
    policy: &Policy,
    scenario: &Summary,
    rows: &[Finding],
    disclosure: Disclosure,
    include_access_loss: bool,
) -> Result<Value, &'static str> {
    let application = crate::apps::find(&scenario.application).ok_or("unknown application")?;
    let minimized = disclosure == Disclosure::Proposals;
    let mut items = Vec::new();
    for row in rows {
        let Outcome::Propose(action) = row.outcome else {
            continue;
        };
        if action.access_risk() && !include_access_loss {
            return Err(
                "application access loss requires --include-access-loss for separate review",
            );
        }
        let mut item = disclosure.item(row)?;
        let rule = policy
            .licenses
            .get(&row.license)
            .ok_or("missing license rule")?;
        if let Some(base) = &rule.requires {
            item["retain_base_license"] = json!(base);
        }
        if !rule.bundled_activity.is_empty() {
            if minimized {
                item["bundled_signals_to_check"] = json!(rule.bundled_activity.len());
            } else {
                item["bundled_activity"] = json!(rule.bundled_activity);
            }
        }
        item["route"] = if row.grant == Some(GrantKind::Attribute) {
            json!(
                "Review the upstream assignment attribute and all its consumers. Stop if shared or inherited. Never modify the directory identity to reclaim a license."
            )
        } else {
            json!(instructions(row.owner.ok_or("unresolved owner")?)?)
        };
        item["access_loss_review"] = json!(action.access_risk());
        items.push(item);
    }
    let mut work = json!({
        "version":disclosure.version(), "kind":"manual_review_only", "review_id":review_id, "profile":key,
        "plan":policy.plan,
        "selected_scenario":scenario, "items":items, "application_guidance":application.actions,
        "checks":[
            "Obtain approval. Recheck stable identity, current license, ownership, protections, billing and dependencies. Stop on drift.",
            "Snapshot grants and prepare recovery. Review data retention, ownership transfer and continuity before any access loss.",
            "For a downgrade establish and verify the destination first. Never delete accounts or disable an organization identity.",
            "Verify effective access and billing after synchronization. Record the outcome; reconcile before retrying."
        ]
    });
    if !minimized {
        work["inactivity_days"] = json!(policy.days);
        work["signals"] = json!(policy.signals);
        if !policy.signal_days.is_empty() {
            work["signal_days"] = json!(policy.signal_days);
        }
    }
    Ok(work)
}
