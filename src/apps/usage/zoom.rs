//! Zoom host reports give counts for a range, not timestamps or paid-feature use.

use super::{ActivityInterval, Policy, Result, evidence::Action};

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
