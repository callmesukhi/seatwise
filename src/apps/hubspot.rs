//! Current seats-based subscriptions only. Eligibility is operator evidence,
//! not a permission inferred from the user's latest login.

use super::{
    Application,
    contracts::Contract,
    evidence::{Action, Policy},
};
use crate::config::BillingModel;

pub(super) const PLANS: &[&str] = &["starter-seats", "professional-seats", "enterprise-seats"];
pub(super) const FIELDS: [&str; 3] = ["hubspot_status", "super_admin", "view_only_ready"];

pub(super) fn validate_policy(app: &Application, policy: &Policy) -> Result<(), &'static str> {
    for rule in policy
        .licenses
        .values()
        .filter(|r| r.inactive == Action::Downgrade)
    {
        let valid = match rule.premium_activity.as_deref() {
            Some("last_paid_feature") => policy.signals == ["last_active"],
            None => policy.signals == app.signals,
            Some(_) => false,
        };
        if !valid {
            return Err("HubSpot downgrades require last_active and independent last_paid_feature");
        }
    }
    Ok(())
}

pub(super) fn eligibility(
    account: Option<&str>,
    coverage: Option<u32>,
    status: &str,
    super_admin: &str,
    ready: &str,
) -> Option<&'static str> {
    if account.is_none() || coverage.is_none() {
        Some("confirm the HubSpot account and continuous coverage before considering View-Only")
    } else if status != "active" {
        Some("View-Only requires a confirmed active HubSpot account")
    } else if super_admin != "false" {
        Some("View-Only cannot retain Super Admin permissions; confirm a non-admin assignment")
    } else if ready != "true" {
        Some("verify View-Only eligibility, including email logging, editing and automation")
    } else {
        None
    }
}

pub(super) fn validate_pricing(
    app: &Application,
    plan: &str,
    contract: &Contract,
) -> Result<(), &'static str> {
    let manual = app.manual_policy(plan).ok_or("missing HubSpot policy")?;
    if !app.can_price(plan) || contract.model != BillingModel::Prepaid {
        return Err("use prepaid pricing only on a confirmed HubSpot seats-based plan");
    }
    if contract.tiers.keys().all(|name| name == "view-only") {
        return Err("include the purchased HubSpot seats, not just View-Only");
    }
    for (name, tier) in &contract.tiers {
        if name == "view-only" {
            if !tier.unlimited {
                return Err("HubSpot view-only must be free and unlimited");
            }
        } else if tier.unlimited
            || !manual
                .for_license(name)
                .any(|o| o.action == Action::Downgrade)
        {
            return Err(
                "price only HubSpot seats available on this plan and the free view-only tier",
            );
        }
    }
    Ok(())
}
