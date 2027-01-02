//! Vary counts, never identities, on one reviewed subscription.

use std::cmp::Reverse;
use std::collections::BTreeSet;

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
    /// Total accepted changes modeled across the requested source tiers.
    pub quantity: usize,
    /// Additional prepaid seats needed across distinct destinations after all modeled moves.
    pub destination_purchases: usize,
    /// Estimated next full month's reduction from the current invoice.
    pub next_month_savings_cents: i128,
    /// Annual opportunity relative to current spend, including unused stock.
    pub renewal_annual_savings_cents: i128,
    /// Annual difference from holding the requested tiers at zero.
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

/// One independently varied source tier from a checked response.
#[derive(Debug, Serialize)]
pub struct QuantitySource {
    /// Source license key.
    pub license: String,
    /// Access-preserving action for each accepted change.
    pub action: Action,
    /// Destination for downgrades only.
    pub target: Option<String>,
    /// Largest count considered for this tier.
    pub accepted: usize,
}

/// One jointly priced combination. Shared destination purchases count once.
#[derive(Debug, Serialize)]
pub struct MixEstimate {
    /// Counts in the order of [`QuantityMix::sources`].
    pub quantities: Vec<usize>,
    /// Combined movements and complete invoice estimate.
    #[serde(flatten)]
    pub total: QuantityEstimate,
}

/// An unpriced combination, excluded from both rankings.
#[derive(Debug, Serialize)]
pub struct BlockedMix {
    /// Counts in the order of [`QuantityMix::sources`].
    pub quantities: Vec<usize>,
    /// First allocation limit exceeded.
    pub limit: AllocationLimit,
}

/// All combinations of accepted counts on one subscription, priced together.
/// Other selections on the same invoice stay fixed. No people are selected.
#[derive(Debug, Serialize)]
pub struct QuantityMix {
    /// Catalog key for the subscription being varied.
    pub application: String,
    /// UTC inventory date of the invoice.
    pub as_of: String,
    /// Source tiers in request order.
    pub sources: Vec<QuantitySource>,
    /// Number of subscriptions contributing to this invoice.
    pub subscriptions: usize,
    /// Contract currency.
    pub currency: String,
    /// Current monthly cost in hundredths of the currency.
    pub current_monthly_cents: i128,
    /// Best annual reduction, then best next month, then fewest moves.
    /// Exact ties favor the lexicographically first vector of counts.
    pub best_renewal_quantities: Vec<usize>,
    /// Same ranking without an increase over the current monthly cost.
    pub best_without_increase: Option<Vec<usize>>,
    /// Priced combinations in lexicographic order, beginning with all zeros.
    pub estimates: Vec<MixEstimate>,
    /// Combinations excluded by an allocation limit.
    pub above_cap: Vec<BlockedMix>,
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

impl QuantitySource {
    fn reviewed(key: &str, license: &str, sheet: &DecisionSheet) -> Result<Self, &'static str> {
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
        Ok(Self {
            license: license.into(),
            action: movement.action,
            target: movement.target.clone(),
            accepted: count,
        })
    }
}

impl QuantityMix {
    /// Reject the comparison if any combination exceeded a contract cap.
    pub fn require_all(&self) -> Result<(), &'static str> {
        if let Some(blocked) = self.above_cap.first() {
            return Err(PricingError::AboveCap(blocked.limit).message());
        }
        Ok(())
    }

    // Only call with freshly checked decisions and the resulting accepted-only summaries.
    pub(crate) fn checked<'a>(
        key: &str,
        licenses: &[&str],
        sheet: &DecisionSheet,
        contract: &Contract,
        accepted: &PricingInputs,
        selected: &Summary,
        subscriptions: impl Iterator<Item = &'a Summary>,
    ) -> Result<Self, &'static str> {
        if licenses.is_empty() {
            return Err("specify at least one source tier");
        }
        let mut sources = Vec::new();
        let mut combinations = 1usize;
        for (i, &license) in licenses.iter().enumerate() {
            if licenses[..i].contains(&license) {
                return Err("specify each source tier only once");
            }
            let source = QuantitySource::reviewed(key, license, sheet)?;
            combinations = combinations
                .checked_mul(source.accepted + 1)
                .filter(|&n| n <= 4096)
                .ok_or("more than 4096 quantity combinations; compare fewer tiers")?;
            sources.push(source);
        }
        let destinations: BTreeSet<_> =
            sources.iter().filter_map(|s| s.target.as_deref()).collect();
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
        let quote = |quantities: &[usize]| -> Result<_, PricingError> {
            let held = sources.iter().zip(quantities).map(|(s, &quantity)| {
                (
                    s.license.as_str(),
                    s.target.as_deref(),
                    s.accepted - quantity,
                )
            });
            let bill = contract.with_held_changes(accepted, held)?;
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
                quantity: quantities.iter().sum(),
                destination_purchases: destinations
                    .iter()
                    .map(|&tier| bill.inventory[tier].additional_needed)
                    .sum(),
                next_month_savings_cents: next,
                renewal_annual_savings_cents: annual,
                incremental_annual_savings_cents: 0,
            };
            Ok((monthly, estimate))
        };
        let mut quantities = vec![0; sources.len()];
        let (current_monthly_cents, held) = quote(&quantities).map_err(PricingError::message)?;
        let held_annual = held.renewal_annual_savings_cents;
        let mut above_cap = Vec::new();
        let mut estimates = Vec::with_capacity(combinations);
        estimates.push(MixEstimate {
            quantities: quantities.clone(),
            total: held,
        });
        for _ in 1..combinations {
            // Advance the last tier first, carrying into the preceding tier.
            for (count, source) in quantities.iter_mut().zip(&sources).rev() {
                if *count < source.accepted {
                    *count += 1;
                    break;
                }
                *count = 0;
            }
            let (_, mut total) = match quote(&quantities) {
                Ok(priced) => priced,
                Err(PricingError::AboveCap(limit)) => {
                    above_cap.push(BlockedMix {
                        quantities: quantities.clone(),
                        limit,
                    });
                    continue;
                }
                Err(PricingError::Invalid(message)) => return Err(message),
            };
            total.incremental_annual_savings_cents =
                total.renewal_annual_savings_cents - held_annual;
            estimates.push(MixEstimate {
                quantities: quantities.clone(),
                total,
            });
        }
        // max_by_key takes the last equal result, so visit smaller vectors last.
        let best = |no_increase: bool| {
            estimates
                .iter()
                .rev()
                .filter(|e| !no_increase || e.total.next_month_savings_cents >= 0)
                .max_by_key(|e| e.total.rank())
                .map(|e| e.quantities.clone())
        };
        Ok(Self {
            application: selected.application.clone(),
            as_of: selected.as_of.clone(),
            sources,
            subscriptions: members.len() + 1,
            currency: contract.currency.clone(),
            current_monthly_cents,
            best_renewal_quantities: best(false).ok_or("missing quantity estimates")?,
            best_without_increase: best(true),
            estimates,
            above_cap,
        })
    }

    pub(crate) fn single(self) -> Result<FeasibleQuantities, &'static str> {
        let [source]: [QuantitySource; 1] = self
            .sources
            .try_into()
            .map_err(|_| "expected one source tier")?;
        Ok(FeasibleQuantities {
            above_cap: self
                .above_cap
                .into_iter()
                .map(|entry| BlockedQuantity {
                    quantity: entry.quantities[0],
                    limit: entry.limit,
                })
                .collect(),
            comparison: QuantityComparison {
                application: self.application,
                as_of: self.as_of,
                license: source.license,
                action: source.action,
                target: source.target,
                subscriptions: self.subscriptions,
                currency: self.currency,
                current_monthly_cents: self.current_monthly_cents,
                best_renewal_quantity: self.best_renewal_quantities[0],
                best_without_increase: self.best_without_increase.map(|counts| counts[0]),
                estimates: self.estimates.into_iter().map(|e| e.total).collect(),
            },
        })
    }
}
