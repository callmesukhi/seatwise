//! Zoom host reports give counts for a range, not timestamps or paid-feature use.

use super::{
    ActivityInterval, Date, Policy, Result,
    evidence::{Action, date},
};
use crate::apps::contracts::Contract;
use crate::config::BillingModel;

pub(in crate::apps) const FIELDS: &[&str] = &[
    "product_scope",
    "single_paid_plan",
    "snapshot_date",
    "member_status",
    "member_role",
    "licenses_assigned",
    "pending_invites",
    "activity_through",
    "basic_ready",
    "dependent_addons",
    "meetings_cleared",
    "recordings_cleared",
];

const PERIOD: u32 = 120;
const BUCKET: u32 = 24;
pub(in crate::apps) const HOSTS: ActivityInterval = ActivityInterval {
    signal: "last_host_period_end",
    interval_days: BUCKET,
    period_days: PERIOD,
};

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 22
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(in crate::apps) fn validate_workplace(policy: &Policy) -> Result<()> {
    if policy.licenses.values().any(|r| {
        r.requires.is_some()
            || !r.bundled_activity.is_empty()
            || (r.inactive == Action::Downgrade
                && (r.premium_activity.as_deref() != Some("last_paid_feature")
                    || (policy.signals != ["last_active", "last_hosted"]
                        && policy.signals != ["last_active", HOSTS.signal])))
    }) {
        return Err(
            "Zoom Workplace requires separate general, hosting and paid-feature evidence for Meetings Basic",
        );
    }
    Ok(())
}

pub(in crate::apps) fn validate_pricing(contract: &Contract) -> Result<()> {
    if contract.model != BillingModel::Prepaid
        || !contract.meters.is_empty()
        || contract.tiers.len() != 2
        || !contract.tiers.get("basic").is_some_and(|t| t.unlimited)
        || !contract.tiers.get("licensed").is_some_and(|t| {
            t.monthly_cents > 0
                && t.minimum > 0
                && t.purchased.is_some()
                && !t.access_loss_releases_license
        })
    {
        return Err(
            "price only prepaid Zoom Workplace licenses with a positive renewal minimum and uncapped, no-cost Meetings Basic",
        );
    }
    Ok(())
}

pub(in crate::apps) fn workplace_assignment<'a>(
    policy: &Policy,
    as_of: Date,
    count: &mut Option<usize>,
    get: impl Fn(&str) -> &'a str,
) -> Result<Option<&'static str>> {
    let assigned = get("licenses_assigned")
        .parse::<usize>()
        .map_err(|_| "supply the independent Zoom Workplace assigned license count")?;
    if get(&policy.license) != "licensed"
        || !valid_id(get("user_id"))
        || get("product_scope") != policy.plan
        || get("single_paid_plan") != "true"
        || date(get("snapshot_date"), as_of) != Some(as_of)
        || get("member_status") != "active"
        || get("pending_invites") != "0"
        || count
            .replace(assigned)
            .is_some_and(|prior| prior != assigned)
    {
        return Err(
            "verify one paid Zoom Workplace subscription, complete roster, edition and date with no pending invitations",
        );
    }
    match get("member_role") {
        "member" => (),
        "admin" | "owner" | "service" if get(&policy.protected) == "true" => (),
        _ => return Err("verify Zoom roles and protect owners, admins and service accounts"),
    }
    if date(get("activity_through"), as_of) != Some(as_of) || policy.coverage_days.is_none() {
        return Ok(Some(
            "confirm continuous Zoom activity coverage through the inventory date",
        ));
    }
    let activity = date(get("last_active"), as_of);
    // An interval end can follow the latest activity, but its start cannot.
    let hosted = if policy.signals.iter().any(|s| s == HOSTS.signal) {
        date(get(HOSTS.signal), as_of).and_then(|end| HOSTS.start(end))
    } else {
        date(get("last_hosted"), as_of)
    };
    if hosted.max(date(get("last_paid_feature"), as_of)) > activity {
        return Ok(Some(
            "reconcile Zoom hosting or paid use newer than the last activity",
        ));
    }
    Ok(if get("basic_ready") != "true" {
        Some("confirm Meetings Basic permission and the 40-minute limit; unassigned is not Basic")
    } else if get("dependent_addons") != "false" {
        Some("check dependent Zoom licenses, webinars and Large Meeting add-ons")
    } else if get("meetings_cleared") != "true" {
        Some("verify future Zoom meetings, recurring events and scheduling duties")
    } else if get("recordings_cleared") != "true" {
        Some("verify Zoom cloud recording access, ownership and retention")
    } else {
        None
    })
}

pub(super) fn validate_policy(policy: &Policy) -> Result<()> {
    if policy.signals != ["last_active", HOSTS.signal]
        || policy.window_for(HOSTS.signal) > PERIOD - BUCKET
        || !matches!(policy.coverage_days, Some(1..=PERIOD))
    {
        return Err(
            "Zoom requires last_active, last_host_period_end (30-96 days) and verified coverage up to 120 days",
        );
    }
    for (key, rule) in &policy.licenses {
        let allowed = match rule.inactive {
            Action::Keep | Action::Review => true,
            Action::Downgrade => {
                key == "licensed"
                    && rule.target.as_deref() == Some("basic")
                    && rule.premium_activity.as_deref() == Some("last_paid_feature")
            }
            _ => false,
        };
        if !allowed || rule.requires.is_some() || !rule.bundled_activity.is_empty() {
            return Err(
                "Zoom host reports allow only retention, review or a licensed to basic downgrade with independent last_paid_feature",
            );
        }
    }
    Ok(())
}
