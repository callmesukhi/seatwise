use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::Summary;
use crate::apps::{
    contracts::{
        Projection, RenewalSplit,
        agreement::{self, Estimate, Forecast},
        usage_month,
    },
    valid_key,
};

type Result<T> = std::result::Result<T, &'static str>;
pub(crate) const INVALID: &str = "expected consistent aggregate-only portfolio reports";

/// Monthly and annual scenarios in hundredths of one currency. Negative savings are costs.
#[derive(Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Costs {
    /// Priced subscriptions, counting each shared member once.
    pub subscriptions: usize,
    /// Current recurring cost including committed but unused stock.
    pub current_monthly_cents: i128,
    /// Estimated difference on the next full monthly bill.
    pub next_month_savings_cents: i128,
    /// Annual opportunity at renewal, not confirmed savings.
    pub renewal_annual_savings_cents: i128,
    /// Existing capacity and proposal effects, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renewal_split: Option<RenewalSplit<i128>>,
    /// Gross movements for finite prepaid licenses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prepaid: Option<Prepaid>,
    /// Planned demand for subscriptions with growth forecasts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub growth: Option<Growth>,
}

impl Costs {
    pub(super) fn include_stock(&mut self, bill: &Projection) {
        if bill.inventory.values().any(|s| s.purchased.is_some()) {
            self.prepaid.get_or_insert_default().include(bill);
        }
    }

    pub(super) fn standalone(&mut self, bill: &Projection) {
        self.subscriptions += 1;
        self.current_monthly_cents += i128::from(bill.current_monthly_cents);
        self.next_month_savings_cents += i128::from(bill.next_month_savings_cents);
        self.renewal_annual_savings_cents += i128::from(bill.renewal_annual_savings_cents);
        if let Some(split) = bill.renewal_split {
            let sum = self.renewal_split.get_or_insert_default();
            sum.without_changes_cents += i128::from(split.without_changes_cents);
            sum.from_changes_cents += i128::from(split.from_changes_cents);
        }
        self.include_stock(bill);
        if let Some(avoidance) = bill.cost_avoidance_monthly_cents {
            let growth = self.growth.get_or_insert_default();
            growth.subscriptions += 1;
            growth.cost_avoidance_monthly_cents += i128::from(avoidance);
        }
    }

    pub(super) fn shared(&mut self, estimate: &Estimate, members: usize) {
        self.subscriptions += members;
        self.current_monthly_cents += estimate.current_monthly_cents;
        self.next_month_savings_cents += estimate.next_month_savings_cents;
        self.renewal_annual_savings_cents += estimate.renewal_annual_savings_cents;
        let sum = self.renewal_split.get_or_insert_default();
        sum.without_changes_cents += estimate.renewal_split.without_changes_cents;
        sum.from_changes_cents += estimate.renewal_split.from_changes_cents;
    }
}

/// Extra purchases that might be avoided under the declared demand.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Growth {
    /// Subscriptions with planned additions.
    pub subscriptions: usize,
    /// Monthly difference in incremental spend, not a current invoice reduction.
    pub cost_avoidance_monthly_cents: i128,
}

/// Finite prepaid seats. Spares never offset purchases in a different tier.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Prepaid {
    /// Subscriptions with prepaid inventory.
    pub subscriptions: usize,
    /// Total seats bought.
    pub purchased: u128,
    /// Unassigned before changes.
    pub unused_now: u128,
    /// Newly freed seats.
    pub reclaimable: u128,
    /// Existing spares consumed by proposals.
    pub spares_used: u128,
    /// Total unassigned after changes.
    pub reusable_after: u128,
    /// Required purchases beyond existing inventory.
    pub additional_needed: u128,
}

impl Prepaid {
    pub(crate) fn include(&mut self, bill: &Projection) {
        let mut prepaid = false;
        for stock in bill.inventory.values() {
            let (Some(n), Some(before), Some(after)) =
                (stock.purchased, stock.unused_now, stock.reusable_after)
            else {
                continue;
            };
            prepaid = true;
            // Count increases and decreases per tier. Spare seats cannot pay
            // for purchases on a different tier or subscription.
            self.purchased += u128::from(n);
            self.unused_now += before as u128;
            self.reclaimable += after.saturating_sub(before) as u128;
            self.spares_used += before.saturating_sub(after) as u128;
            self.reusable_after += after as u128;
            self.additional_needed += stock.additional_needed as u128;
        }
        self.subscriptions += usize::from(prepaid);
    }
}

/// Assignment counts and non-overlapping financial totals.
#[derive(Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Totals {
    /// Assignment decisions across subscriptions, not distinct people.
    pub audited: usize,
    /// Proposals included in this scenario.
    pub changes: usize,
    /// Assignments requiring human review.
    pub reviews: usize,
    /// Retained assignments.
    pub keeps: usize,
    /// Accepted rows excluded from decisions.
    pub excluded: usize,
    /// Rejected rows.
    pub quarantined: usize,
    /// Subscriptions missing from the currency totals.
    pub without_estimate: usize,
    /// All priced standalone subscriptions and agreements by currency.
    pub currencies: BTreeMap<String, Costs>,
    /// Shared invoice breakdowns. Already included in the currency totals when priced.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agreements: BTreeMap<String, Combined>,
}

/// A single shared invoice, including its commercial commitments.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Combined {
    /// Shared three-letter currency code.
    pub currency: String,
    /// Members supplied, not necessarily the complete group.
    pub subscriptions: usize,
    /// Absent for incomplete, differently dated or over-cap groups.
    pub billing: Option<Estimate>,
    /// Whether a pooled quantity cap prevented pricing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub above_cap: bool,
}

// Portfolio and selection preview schemas evolve independently.
pub(crate) fn report_versions<'a>(summaries: impl Iterator<Item = &'a Summary>) -> (u8, u8) {
    let mut versions = (3, 1);
    for share in summaries.filter_map(|s| s.agreement.as_ref()) {
        if share.terms.commitment.is_some() {
            return (5, 3);
        }
        versions = (4, 2);
    }
    versions
}

fn check_inventory(s: &Summary, bill: &Projection) -> Result<()> {
    let mut assigned = 0usize;
    let mut released = 0usize;
    let mut destinations = 0usize;
    for (key, stock) in &bill.inventory {
        if !valid_key(&key.to_ascii_lowercase()) {
            return Err(INVALID);
        }
        assigned = assigned.checked_add(stock.assigned).ok_or(INVALID)?;
        released = released
            .checked_add(stock.assigned.saturating_sub(stock.projected))
            .ok_or(INVALID)?;
        destinations = destinations
            .checked_add(stock.projected.saturating_sub(stock.assigned))
            .ok_or(INVALID)?;
        let purchased = stock.purchased.map(|n| n as usize);
        if purchased.is_some_and(|n| n < stock.assigned)
            || stock.unused_now != purchased.map(|n| n - stock.assigned)
            || stock.reusable_after != purchased.map(|n| n.saturating_sub(stock.projected))
            || stock.additional_needed != purchased.map_or(0, |n| stock.projected.saturating_sub(n))
        {
            return Err(INVALID);
        }
    }
    if s.audited.checked_add(s.excluded) != Some(assigned)
        || released > s.changes
        || destinations > released
    {
        return Err(INVALID);
    }
    if let Some(split) = bill.renewal_split {
        let spare = bill
            .inventory
            .values()
            .any(|s| s.unused_now.is_some_and(|n| n > 0));
        if split.without_changes_cents < 0
            || split.without_changes_cents % 12 != 0
            || split.from_changes_cents % 12 != 0
            || split.without_changes_cents / 12 > bill.current_monthly_cents
            || bill.renewal_annual_savings_cents / 12 > bill.current_monthly_cents
            || split
                .without_changes_cents
                .checked_add(split.from_changes_cents)
                != Some(bill.renewal_annual_savings_cents)
            || (released == 0 && split.from_changes_cents != 0)
            || (!spare && split.without_changes_cents != 0)
        {
            return Err(INVALID);
        }
    }
    Ok(())
}

pub(crate) fn totals<'a>(
    summaries: impl Iterator<Item = &'a Summary>,
    version: u8,
) -> Result<Totals> {
    let mut total = Totals::default();
    let summaries: Vec<_> = summaries.collect();
    let groups = agreement::groups(summaries.iter().map(|s| {
        (
            s.application.as_str(),
            s.workspace.as_str(),
            s.agreement.as_ref().map(|a| &a.terms),
        )
    }))?;
    for s in &summaries {
        if s.changes
            .checked_add(s.reviews)
            .and_then(|count| count.checked_add(s.keeps))
            != Some(s.audited)
        {
            return Err(INVALID);
        }
        for (dest, value) in [
            (&mut total.audited, s.audited),
            (&mut total.changes, s.changes),
            (&mut total.reviews, s.reviews),
            (&mut total.keeps, s.keeps),
            (&mut total.excluded, s.excluded),
            (&mut total.quarantined, s.quarantined),
        ] {
            *dest = dest.checked_add(value).ok_or(INVALID)?;
        }
        if let Some(share) = &s.agreement {
            let scope = format!("{}/{}", s.application, s.workspace);
            let tiers = share.terms.participating(&scope);
            if version < 4
                || (version < 5 && share.terms.commitment.is_some())
                || tiers.collect::<BTreeSet<_>>()
                    != share.minimums.keys().map(String::as_str).collect()
                || s.billing.is_some()
                || s.quarantined != 0
                || (share.before_agreement.is_none() != s.limitation.is_some())
            {
                return Err(INVALID);
            }
            if let Some(b) = &share.before_agreement {
                if b.currency != share.terms.currency
                    || b.current_monthly_cents < 0
                    || b.next_month_savings_cents > b.current_monthly_cents
                    || b.renewal_split.is_none()
                    || b.usage.is_some()
                    || b.cost_avoidance_monthly_cents.is_some()
                    || b.prorated_top_up_cents.is_some()
                {
                    return Err(INVALID);
                }
                check_inventory(s, b)?;
            }
        } else if let Some(b) = &s.billing {
            if let Some(u) = &b.usage {
                if u.month != usage_month(s.as_of.parse().map_err(|_| INVALID)?)?
                    || u.active_user_cents < 0
                    || u.consumption_cents < 0
                    || u.active_user_cents
                        .checked_add(u.consumption_cents)
                        .is_none_or(|n| n > b.current_monthly_cents)
                {
                    return Err(INVALID);
                }
            }
            if b.currency.len() != 3
                || !b.currency.bytes().all(|b| b.is_ascii_uppercase())
                || b.current_monthly_cents < 0
                || b.renewal_split.is_some() != (version >= 3)
                || s.quarantined != 0
                || s.limitation.is_some()
            {
                return Err(INVALID);
            }
            check_inventory(s, b)?;
            total
                .currencies
                .entry(b.currency.clone())
                .or_default()
                .standalone(b);
        } else {
            total.without_estimate += 1;
        }
    }
    for (id, terms) in groups {
        let members: Vec<_> = summaries
            .iter()
            .filter_map(|s| {
                let share = s.agreement.as_ref()?;
                (share.terms.id == id).then_some((
                    s.as_of.as_str(),
                    share.before_agreement.as_ref(),
                    &share.minimums,
                ))
            })
            .collect();
        let (billing, above_cap) = match terms.project(members.iter().copied())? {
            Forecast::Priced(estimate) => (Some(estimate), false),
            Forecast::Incomplete => (None, false),
            Forecast::AboveCap => (None, true),
        };
        if let Some(b) = &billing {
            let c = total.currencies.entry(terms.currency.clone()).or_default();
            c.shared(b, members.len());
            for (_, component, _) in &members {
                c.include_stock(component.ok_or(INVALID)?);
            }
        } else {
            total.without_estimate += members.len();
        }
        total.agreements.insert(
            id.to_owned(),
            Combined {
                currency: terms.currency.clone(),
                subscriptions: members.len(),
                billing,
                above_cap,
            },
        );
    }
    Ok(total)
}
