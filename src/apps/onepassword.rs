//! Normalized 1Password Business membership metadata, never vault activity logs.

use super::{collector::MARKERS, contracts::Contract, evidence::Policy};
use crate::config::BillingModel;

pub(crate) const INCLUDED_GUESTS: u32 = 20;
pub(super) const FIELDS: [&str; 3] = ["team_status", "member_count", "guest_count"];
pub(super) const MEMBERS_ONLY: &str = "leave 1Password activity blank except for active members";

pub(super) fn check_headers<'a>(
    policy: &Policy,
    headers: impl Iterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let mapped = [
        &policy.email,
        &policy.license,
        &policy.assigned,
        &policy.protected,
    ];
    for header in headers {
        if !matches!(
            header,
            "account"
                | "user_id"
                | "owner"
                | "authority_id"
                | "directory_user_id"
                | "last_sign_in_or_use"
        ) && !mapped.iter().any(|name| *name == header)
            && !FIELDS.contains(&header)
            && !MARKERS.contains(&header)
        {
            return Err(
                "unexpected 1Password column; use only the starter roster, never vault or item data",
            );
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Population {
    expected: Option<(usize, usize)>,
    members: usize,
    guests: usize,
}

impl Population {
    pub(super) fn record(
        &mut self,
        license: &str,
        status: &str,
        members: &str,
        guests: &str,
    ) -> Result<Option<&'static str>, &'static str> {
        let totals = (
            members
                .parse()
                .map_err(|_| "missing or invalid 1Password member_count")?,
            guests
                .parse()
                .map_err(|_| "missing or invalid 1Password guest_count")?,
        );
        if self
            .expected
            .replace(totals)
            .is_some_and(|previous| previous != totals)
        {
            return Err("inconsistent 1Password member or guest counts");
        }
        match license {
            "member" => self.members += 1,
            "guest" => self.guests += 1,
            _ => return Err("expected 1Password member or guest"),
        }
        match status {
            "active" => Ok(None),
            "pending" | "suspended" => Ok(Some(
                "confirm 1Password membership and billing status separately",
            )),
            _ => Err("expected active, pending or suspended 1Password team_status"),
        }
    }

    pub(super) fn reconcile(&self, unique_people: usize) -> Result<(), &'static str> {
        if self.expected != Some((self.members, self.guests))
            || unique_people != self.members + self.guests
        {
            return Err(
                "reconcile distinct 1Password users against member_count and guest_count including covered guests",
            );
        }
        Ok(())
    }
}

pub(super) fn validate_pricing(plan: &str, contract: &Contract) -> Result<(), &'static str> {
    if plan != "business"
        || contract.model != BillingModel::PerAssignment
        || contract.tiers.len() != 2
        || !contract
            .tiers
            .get("member")
            .is_some_and(|t| t.included.is_none() && t.monthly_cents > 0 && t.minimum == 0)
        || !contract
            .tiers
            .get("guest")
            .is_some_and(|t| t.included == Some(INCLUDED_GUESTS))
    {
        return Err(
            "price only standard 1Password Business per_assignment member and guest rates with 20 included guests",
        );
    }
    Ok(())
}
