//! Contract projections use integer hundredths and never drive an activity decision.

use std::collections::BTreeMap;

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use super::evidence::{Action, Finding, Outcome};
use super::valid_key;
use crate::config::BillingModel;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Renewal {
    pub date: String,
    pub notice_days: u16,
}

impl Renewal {
    pub fn deadline(&self) -> Result<Date, &'static str> {
        let date = self
            .date
            .parse::<Date>()
            .map_err(|_| "invalid renewal date")?;
        if date.to_string() != self.date || self.notice_days > 730 {
            return Err("use YYYY-MM-DD and at most 730 notice days");
        }
        date.checked_sub(Span::new().days(i64::from(self.notice_days)))
            .map_err(|_| "invalid notice deadline")
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contract {
    pub currency: String,
    pub model: BillingModel,
    #[serde(default)]
    pub discount_bps: u16,
    #[serde(default)]
    pub fixed_monthly_cents: u32,
    pub tiers: BTreeMap<String, Tier>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tier {
    pub monthly_cents: u32,
    pub purchased: Option<u32>,
    #[serde(default)]
    pub minimum: u32,
    pub maximum: Option<u32>,
    #[serde(default)]
    pub access_loss_releases_license: bool,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub(crate) struct Stock {
    pub assigned: usize,
    pub projected: usize,
    pub purchased: Option<u32>,
    pub unused_now: Option<usize>,
    pub reusable_after: Option<usize>,
    pub additional_needed: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Projection {
    pub currency: String,
    pub current_monthly_cents: i64,
    pub next_month_savings_cents: i64,
    pub renewal_annual_savings_cents: i64,
    pub inventory: BTreeMap<String, Stock>,
}

impl Contract {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.currency.len() != 3
            || !self.currency.bytes().all(|b| b.is_ascii_uppercase())
            || self.discount_bps > 10_000
            || self.tiers.is_empty()
        {
            return Err(
                "expected a three-letter currency, 0-10000 discount basis points and explicit tiers",
            );
        }
        for (name, tier) in &self.tiers {
            let bound = tier.purchased.unwrap_or(tier.minimum);
            if !valid_key(name)
                || (self.model == BillingModel::Prepaid) != tier.purchased.is_some()
                || tier.minimum > bound
                || tier.maximum.is_some_and(|max| bound > max)
            {
                return Err(
                    "check tier keys, minimum, maximum and purchased (required only for prepaid)",
                );
            }
        }
        Ok(())
    }

    pub fn project(&self, rows: &[Finding]) -> Result<Projection, &'static str> {
        let mut inventory: BTreeMap<_, _> = self
            .tiers
            .keys()
            .map(|name| (name.clone(), Stock::default()))
            .collect();
        for row in rows {
            let tier = self.tiers.get(&row.license).ok_or("unpriced assignment")?;
            let stock = inventory.get_mut(&row.license).ok_or("unknown license")?;
            stock.assigned += 1;
            match row.outcome {
                Outcome::Propose(Action::Downgrade) => {
                    let target = row.target.as_ref().ok_or("unknown destination")?;
                    if self
                        .tiers
                        .get(target)
                        .ok_or("unpriced destination")?
                        .monthly_cents
                        >= tier.monthly_cents
                    {
                        return Err("downgrade target is not cheaper");
                    }
                    inventory
                        .get_mut(target)
                        .ok_or("unpriced destination")?
                        .projected += 1;
                }
                Outcome::Propose(Action::Unassign | Action::RemoveAddon) => {}
                Outcome::Propose(Action::RemoveAccess | Action::Suspend | Action::Deactivate)
                    if tier.access_loss_releases_license => {}
                _ => stock.projected += 1,
            }
        }
        let (mut current, mut next, mut renewal) = (0i128, 0i128, 0i128);
        for (name, t) in &self.tiers {
            let stock = inventory.get_mut(name).ok_or("missing inventory")?;
            if t.maximum
                .is_some_and(|m| stock.assigned.max(stock.projected) > m as usize)
            {
                return Err("assignment or projected demand exceeds allocation cap");
            }
            let before = stock.assigned.max(t.minimum as usize);
            let after = stock.projected.max(t.minimum as usize);
            let rate = i128::from(t.monthly_cents);
            if let Some(count) = t.purchased {
                let n = count as usize;
                stock.purchased = Some(count);
                stock.unused_now = Some(
                    n.checked_sub(stock.assigned)
                        .ok_or("assignments exceed paid inventory")?,
                );
                stock.reusable_after = Some(n.saturating_sub(stock.projected));
                stock.additional_needed = after.saturating_sub(n);
                current += n as i128 * rate;
                next += n.max(after) as i128 * rate;
            } else {
                current += before as i128 * rate;
                next += after as i128 * rate;
            }
            renewal += after as i128 * rate;
        }
        let charge = |subtotal: i128| {
            let cents = (subtotal * i128::from(10_000 - self.discount_bps) + 5_000) / 10_000
                + i128::from(self.fixed_monthly_cents);
            i64::try_from(cents).map_err(|_| "contract exceeds supported amount")
        };
        let current = charge(current)?;
        Ok(Projection {
            currency: self.currency.clone(),
            current_monthly_cents: current,
            next_month_savings_cents: current - charge(next)?,
            renewal_annual_savings_cents: (current - charge(renewal)?)
                .checked_mul(12)
                .ok_or("annual estimate exceeds supported amount")?,
            inventory,
        })
    }
}
