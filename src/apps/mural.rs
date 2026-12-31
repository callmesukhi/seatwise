//! Internal members of one company on Mural's tiered Enterprise model.

use super::{contracts::Contract, evidence};
use crate::config::BillingModel;
use jiff::civil::Date;

pub(super) const TIERED: &str = "enterprise-tiered";
pub(super) const FIELDS: &[&str] = &[
    "product_scope",
    "snapshot_date",
    "member_status",
    "member_role",
    "trial",
    "pending_invites",
    "full_count",
    "limited_count",
    "activity_through",
    "limited_ready",
];

#[derive(Default)]
pub(super) struct Population {
    expected: Option<(usize, usize)>,
    full: usize,
    limited: usize,
    company_admin: bool,
}

impl Population {
    pub(super) fn record<'a>(
        &mut self,
        license: &str,
        protected: &str,
        as_of: Date,
        get: impl Fn(&str) -> &'a str,
    ) -> Result<Option<&'static str>, &'static str> {
        if get("product_scope") != TIERED
            || evidence::date(get("snapshot_date"), as_of) != Some(as_of)
            || get("member_status") != "active"
            || get("trial") != "false"
            || get("pending_invites") != "0"
        {
            return Err(
                "confirm active, non-trial Mural tiered company members on the inventory date and no pending invitations",
            );
        }
        match get("member_role") {
            "member" => (),
            "company-admin" | "workspace-admin" | "owner" | "service" if protected == "true" => {
                self.company_admin |= get("member_role") == "company-admin";
            }
            _ => {
                return Err(
                    "check Mural member roles and protect administrators, owners and services",
                );
            }
        }
        let counts = (
            get("full_count")
                .parse()
                .map_err(|_| "confirm Mural full_count")?,
            get("limited_count")
                .parse()
                .map_err(|_| "confirm Mural limited_count")?,
        );
        if self
            .expected
            .replace(counts)
            .is_some_and(|old| old != counts)
        {
            return Err("inconsistent Mural company member counts");
        }
        match license {
            "full" => self.full += 1,
            "limited" => self.limited += 1,
            _ => return Err("expected Mural full or limited, never guests or visitors"),
        }
        if evidence::date(get("activity_through"), as_of) != Some(as_of) {
            return Ok(Some(
                "verify Mural activity through the inventory date; reports can lag 48 hours",
            ));
        }
        if evidence::date(get("last_activity"), as_of)
            .zip(evidence::date(get("last_full_work"), as_of))
            .is_some_and(|(activity, full_work)| full_work > activity)
        {
            return Ok(Some(
                "reconcile Mural Full-only work newer than the reported last activity",
            ));
        }
        Ok((get("limited_ready") != "true")
            .then_some("verify Limited Member eligibility, facilitation duties and ownership"))
    }

    pub(super) fn reconcile(&self, people: usize) -> Result<(), &'static str> {
        if !self.company_admin
            || self.expected != Some((self.full, self.limited))
            || people != self.full + self.limited
        {
            return Err(
                "reconcile distinct Full and Limited Members including protected Mural company admins",
            );
        }
        Ok(())
    }
}

pub(super) fn validate_pricing(plan: &str, contract: &Contract) -> Result<(), &'static str> {
    if plan != TIERED
        || contract.model != BillingModel::Prepaid
        || contract.fixed_monthly_cents == 0
        || !contract.meters.is_empty()
        || contract.tiers.len() != 2
        || !contract.tiers.get("limited").is_some_and(|t| t.unlimited)
        || !contract.tiers.get("full").is_some_and(|t| {
            t.monthly_cents > 0 && t.purchased.is_some() && !t.access_loss_releases_license
        })
    {
        return Err(
            "Mural pricing requires a platform fee, prepaid Full seats and unlimited Limited Members at zero marginal cost",
        );
    }
    Ok(())
}
