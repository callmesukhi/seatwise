//! Vary counts, never identities, within one accepted source tier.

use std::cmp::Reverse;

use serde::Serialize;

use super::{
    Contract, Finding, Summary,
    decisions::{Decision, DecisionSheet},
};
use crate::apps::{
    contracts::{AllocationLimit, PricingError, PricingInputs, agreement::Forecast},
    evidence::Action,
};

/// One complete invoice forecast in hundredths of its currency. Negative savings are costs.
#[derive(Debug, Serialize)]
pub struct QuantityEstimate {
    /// Number of the accepted changes modeled for the requested source tier.
    pub quantity: usize,
    /// Additional prepaid seats needed on the destination tier after all modeled moves.
    pub destination_purchases: usize,
    /// Estimated next full month's reduction from the current invoice.
    pub next_month_savings_cents: i128,
    /// Annual opportunity relative to current spend, including unused stock.
    pub renewal_annual_savings_cents: i128,
    /// Annual difference from holding this tier's accepted changes at zero.
    pub incremental_annual_savings_cents: i128,
}

impl QuantityEstimate {
    fn rank(&self) -> (i128, i128, Reverse<usize>) {
        (
            self.renewal_annual_savings_cents,
            self.next_month_savings_cents,
            Reverse(self.quantity),
        )
    }
}

/// Repriced options for one source license on a single invoice. Other accepted
/// movements stay fixed. No option selects a person or modifies a decision.
#[derive(Debug, Serialize)]
pub struct QuantityComparison {
    /// Catalog key for the subscription being varied.
    pub application: String,
    /// UTC inventory date of the invoice.
    pub as_of: String,
    /// Source license key.
    pub license: String,
    /// Access-preserving movement applied to this tier.
    pub action: Action,
    /// Destination tier for downgrades only.
    pub target: Option<String>,
    /// Number of subscriptions sharing the priced invoice, one if standalone.
    pub subscriptions: usize,
    /// Contract currency. No exchange rates are applied.
    pub currency: String,
    /// Current monthly cost of this invoice in hundredths of its currency.
    pub current_monthly_cents: i128,
    /// Best annual renewal estimate, then best next month, then fewest moves.
    pub best_renewal_quantity: usize,
    /// Same ranking without increasing next month's bill over current spend.
    /// Absent if even the other accepted changes preclude this.
    pub best_without_increase: Option<usize>,
    /// Priced quantities in ascending order, starting at zero. Strict comparisons
    /// include every count through the accepted quantity.
    pub estimates: Vec<QuantityEstimate>,
}

/// One quantity excluded from ranking, with no inferred cost or savings.
#[derive(Debug, Serialize)]
pub struct BlockedQuantity {
    /// Number of changes modeled on the source tier.
    pub quantity: usize,
    /// First allocation limit exceeded.
    pub limit: AllocationLimit,
}

/// A complete partition of zero through the accepted count on one tier.
#[derive(Debug, Serialize)]
pub struct FeasibleQuantities {
    /// Only priced quantities participate in the ranking.
    pub comparison: QuantityComparison,
    /// Counts that exceed a contract cap, in ascending order.
    pub above_cap: Vec<BlockedQuantity>,
}

impl Summary {
    pub(crate) fn quantity_inputs(
        &self,
        contract: &Contract,
        rows: &[Finding],
        date: jiff::civil::Date,
        usage: Option<&[u8]>,
    ) -> Result<PricingInputs, &'static str> {
        if let Some(bill) = self
            .billing
            .as_ref()
            .or_else(|| self.agreement.as_ref()?.before_agreement.as_ref())
        {
            return Ok(PricingInputs::from(bill));
        }
        // A cap may have withheld the entire accepted projection. Recover only
        // checked quantities and metered charges, never a price beyond the cap.
        contract.pricing_inputs(
            rows,
            usage.map(|bytes| {
                (
                    self.application.as_str(),
                    self.workspace.as_str(),
                    date,
                    bytes,
                )
            }),
        )
    }
}

impl FeasibleQuantities {
    pub(crate) fn strict(self) -> Result<QuantityComparison, &'static str> {
        if let Some(blocked) = self.above_cap.first() {
            return Err(PricingError::AboveCap(blocked.limit).message());
        }
        Ok(self.comparison)
    }

    // Only call with freshly checked decisions and the resulting accepted-only summaries.
    pub(crate) fn checked<'a>(
        key: &str,
        license: &str,
        sheet: &DecisionSheet,
        contract: &Contract,
        accepted: &PricingInputs,
        selected: &Summary,
        subscriptions: impl Iterator<Item = &'a Summary>,
    ) -> Result<Self, &'static str> {
        let mut moves = sheet.items().iter().filter(|item| {
            item.decision == Decision::Accepted
                && item.proposal.profile == key
                && item.proposal.license == license
        });
        let movement = &moves
            .next()
            .ok_or("no accepted changes for this tier")?
            .proposal;
        // A count is interchangeable for pricing only when the tier has one rule.
        let mut count = 1;
        for item in moves {
            if item.proposal.action != movement.action || item.proposal.target != movement.target {
                return Err("quantity comparison requires one movement per source tier");
            }
            count += 1;
        }
        let share = selected.agreement.as_ref();
        let mut members = Vec::new();
        if let Some(share) = share {
            for other in subscriptions {
                if other.application == selected.application
                    && other.workspace == selected.workspace
                {
                    continue;
                }
                if let Some(member) = other
                    .agreement
                    .as_ref()
                    .filter(|m| m.terms.id == share.terms.id)
                {
                    members.push((
                        other.as_of.as_str(),
                        member.before_agreement.as_ref(),
                        &member.minimums,
                    ));
                }
            }
        }
        let quote = |quantity| -> Result<_, PricingError> {
            let target = movement.target.as_deref();
            let bill = contract.with_held_changes(accepted, license, target, count - quantity)?;
            let (monthly, next, annual) = if let Some(share) = share {
                let component = (selected.as_of.as_str(), Some(&bill), &share.minimums);
                let invoice = match share
                    .terms
                    .project(members.iter().copied().chain([component]))?
                {
                    Forecast::Priced(invoice) => invoice,
                    Forecast::AboveCap => {
                        return Err(PricingError::AboveCap(AllocationLimit::Agreement));
                    }
                    Forecast::Incomplete => {
                        return Err("a complete, priced shared invoice is required".into());
                    }
                };
                (
                    invoice.current_monthly_cents,
                    invoice.next_month_savings_cents,
                    invoice.renewal_annual_savings_cents,
                )
            } else {
                (
                    i128::from(bill.current_monthly_cents),
                    i128::from(bill.next_month_savings_cents),
                    i128::from(bill.renewal_annual_savings_cents),
                )
            };
            let estimate = QuantityEstimate {
                quantity,
                destination_purchases: target
                    .map_or(0, |tier| bill.inventory[tier].additional_needed),
                next_month_savings_cents: next,
                renewal_annual_savings_cents: annual,
                incremental_annual_savings_cents: 0,
            };
            Ok((monthly, estimate))
        };
        let (current_monthly_cents, held) = quote(0).map_err(PricingError::message)?;
        let held_annual = held.renewal_annual_savings_cents;
        let mut above_cap = Vec::new();
        let mut estimates = Vec::with_capacity(count + 1);
        estimates.push(held);
        for quantity in 1..=count {
            let (_, mut estimate) = match quote(quantity) {
                Ok(priced) => priced,
                Err(PricingError::AboveCap(limit)) => {
                    above_cap.push(BlockedQuantity { quantity, limit });
                    continue;
                }
                Err(PricingError::Invalid(message)) => return Err(message),
            };
            estimate.incremental_annual_savings_cents =
                estimate.renewal_annual_savings_cents - held_annual;
            estimates.push(estimate);
        }
        let best = estimates
            .iter()
            .max_by_key(|e| e.rank())
            .ok_or("missing quantity estimates")?;
        let within = estimates
            .iter()
            .filter(|e| e.next_month_savings_cents >= 0)
            .max_by_key(|e| e.rank());
        Ok(Self {
            above_cap,
            comparison: QuantityComparison {
                application: selected.application.clone(),
                as_of: selected.as_of.clone(),
                license: license.into(),
                action: movement.action,
                target: movement.target.clone(),
                subscriptions: members.len() + 1,
                currency: contract.currency.clone(),
                current_monthly_cents,
                best_renewal_quantity: best.quantity,
                best_without_increase: within.map(|e| e.quantity),
                estimates,
            },
        })
    }
}
