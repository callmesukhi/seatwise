//! Contract projections use integer hundredths and never drive an activity decision.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use super::evidence::{Action, Finding, Outcome};
use super::valid_key;
use crate::config::BillingModel;

pub(crate) mod agreement;
pub use agreement::{Agreement, AgreementMember, Estimate as AgreementEstimate, PoolQuantities};
pub mod invoices;
mod true_up;
pub use true_up::{Frequency, PeakEstimate, PeakRate, Settlement, TrueUp};

fn statement_csv(input: impl Read) -> csv::Reader<impl Read> {
    csv::Reader::from_reader(crate::artifact::bounded_reader(input, super::EVIDENCE_MIB))
}

/// Renewal date and advance notice for a subscription or shared agreement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Renewal {
    /// Calendar date in `YYYY-MM-DD` format.
    pub date: String,
    /// Required advance notice in calendar days, at most 730.
    pub notice_days: u16,
}

impl Renewal {
    /// Last day to give notice, accounting for calendar boundaries.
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

/// Terms for one subscription. All money is in hundredths of the named currency.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    /// Three-letter uppercase code; amounts are never converted.
    pub currency: String,
    /// Whether current charges reflect assignments or prepaid quantities.
    pub model: BillingModel,
    /// Discount on the seat subtotal, 100 basis points per percent.
    #[serde(default)]
    pub discount_bps: u16,
    /// Non-discountable recurring fee.
    #[serde(default)]
    pub fixed_monthly_cents: u32,
    /// Minimum monthly charge for discounted seats, before fixed fees.
    #[serde(default)]
    pub minimum_monthly_cents: u32,
    /// Combined billable seat limits for selected tiers of this subscription.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitment: Option<Commitment>,
    /// Optional day-count terms for prepaid additions in the current cycle.
    pub proration: Option<Proration>,
    /// Historic high-water billing, separate from recurring spend and renewal forecasts.
    pub true_up: Option<TrueUp>,
    /// Negotiated rates by exact normalized license key.
    pub tiers: BTreeMap<String, Tier>,
    /// Separate monthly charges measured by the vendor, not inferred from seat activity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meters: BTreeMap<String, Meter>,
}

/// Shared billing terms. A shortfall fee does not purchase or reassign seats.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commitment {
    /// License keys for a subscription, or `application/workspace/license` on an agreement.
    pub tiers: Vec<String>,
    /// Minimum combined billable quantity.
    #[serde(default)]
    pub minimum: u32,
    /// Fee per missing unit, before a subscription discount or net on a shared invoice.
    #[serde(default)]
    pub shortfall_monthly_cents: u32,
    /// Maximum combined billable quantity, including prepaid stock and top-ups.
    pub maximum: Option<u32>,
}

impl Commitment {
    fn validate_terms(&self) -> Result<(), &'static str> {
        if self.tiers.len() < 2
            || self.tiers.iter().collect::<BTreeSet<_>>().len() != self.tiers.len()
        {
            return Err("a shared commitment requires at least two distinct pricing tiers");
        }
        if (self.minimum == 0) != (self.shortfall_monthly_cents == 0)
            || (self.minimum == 0 && self.maximum.is_none())
        {
            return Err("set a shared cap or a positive minimum with a shortfall rate");
        }
        if self.maximum.is_some_and(|cap| cap < self.minimum) {
            return Err("shared allocation cap is below committed or purchased quantities");
        }
        Ok(())
    }

    fn validate(&self, contract: &Contract) -> Result<(), &'static str> {
        self.validate_terms()?;
        let mut reserved = 0u128;
        for name in &self.tiers {
            let tier = contract
                .tiers
                .get(name)
                .ok_or("unknown shared commitment tier")?;
            if tier.unlimited {
                return Err("unlimited free seats cannot count toward a shared commitment");
            }
            if tier.included.is_some() {
                return Err("tiers with included seats cannot count toward a shared commitment");
            }
            // A top-up must not reduce a prepaid bill by replacing a larger fee.
            if self.shortfall_monthly_cents > tier.lowest_rate() {
                return Err("shortfall price exceeds a participating tier's lowest marginal rate");
            }
            reserved += u128::from(tier.purchased.unwrap_or(tier.minimum));
        }
        if self.maximum.is_some_and(|cap| reserved > u128::from(cap)) {
            return Err("shared allocation cap is below committed or purchased quantities");
        }
        Ok(())
    }

    fn shortfall(&self, units: i128) -> Option<i128> {
        if self.maximum.is_some_and(|cap| units > i128::from(cap)) {
            return None;
        }
        Some((i128::from(self.minimum) - units).max(0) * i128::from(self.shortfall_monthly_cents))
    }
}

#[derive(Default)]
struct SeatCost {
    cents: i128,
    qualifying: i128,
}

impl SeatCost {
    fn include(&mut self, tier: &Tier, units: usize, qualifies: bool) {
        self.cents += tier.subtotal(units);
        if qualifies {
            self.qualifying += units as i128;
        }
    }

    fn subtotal(self, commitment: Option<&Commitment>) -> Result<i128, PricingError> {
        let Some(terms) = commitment else {
            return Ok(self.cents);
        };
        terms
            .shortfall(self.qualifying)
            .map(|fee| self.cents + fee)
            .ok_or(PricingError::AboveCap(AllocationLimit::Subscription))
    }
}

/// Basis for a vendor's monthly measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Unique billable users according to the vendor.
    ActiveUsers,
    /// Measured consumption such as credits or envelopes.
    Consumption,
}

/// An allowance followed by whole, started blocks at a negotiated net rate.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meter {
    /// Meaning of one reported unit.
    pub basis: Basis,
    /// Units included per month before overages.
    pub included: u64,
    /// Number of additional units in each block.
    pub block_size: u32,
    /// Charge per started block in hundredths of the contract currency.
    pub block_cents: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    application: String,
    workspace: String,
    month: String,
    meter: String,
    basis: Basis,
    units: u64,
}

/// Charges held constant in all seat scenarios. Not a second source of savings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageCosts {
    /// Complete calendar month preceding the inventory date.
    pub month: String,
    /// Net cost of active-user meters.
    pub active_user_cents: i64,
    /// Net cost of consumption meters.
    pub consumption_cents: i64,
}

/// Customer-supplied day counts for a single monthly billing cycle.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proration {
    /// Billable days through cycle end.
    pub remaining_days: u32,
    /// Total days in this cycle.
    pub period_days: u32,
}

/// Graduated pricing, never retroactive to earlier units.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    /// Number of units charged at preceding rates.
    pub after: u32,
    /// Price per additional unit up to the next threshold.
    pub monthly_cents: u32,
}

/// License inventory and pricing terms.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    /// Monthly price per chargeable unit before the first volume threshold.
    pub monthly_cents: u32,
    /// Initial assignments included at no extra cost, before per-assignment rates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub included: Option<u32>,
    /// Ordered marginal price reductions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<Band>,
    /// Additional customer-forecast demand, separate from current assignments.
    #[serde(default)]
    pub planned_additions: u32,
    /// Free entitlement with no purchased stock in a prepaid subscription.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlimited: bool,
    /// Required only for finite prepaid quantities.
    pub purchased: Option<u32>,
    /// Minimum billable quantity at renewal or per assignment.
    #[serde(default)]
    pub minimum: u32,
    /// Optional hard allocation limit.
    pub maximum: Option<u32>,
    /// Explicitly verified contractual consequence, not permission to act.
    #[serde(default)]
    pub access_loss_releases_license: bool,
}

impl Tier {
    fn lowest_rate(&self) -> u32 {
        self.bands
            .last()
            .map_or(self.monthly_cents, |b| b.monthly_cents)
    }

    fn subtotal(&self, units: usize) -> i128 {
        let units = units.saturating_sub(self.included.unwrap_or_default() as usize);
        let mut total = units as i128 * i128::from(self.monthly_cents);
        let mut previous = self.monthly_cents;
        for band in &self.bands {
            total -= units.saturating_sub(band.after as usize) as i128
                * i128::from(previous - band.monthly_cents);
            previous = band.monthly_cents;
        }
        total
    }
}

/// Per-tier counts. Capacity is not an invoice reduction.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Stock {
    /// Assigned now, including retained and review-only grants.
    pub assigned: usize,
    /// Assigned if the selected proposals are implemented.
    pub projected: usize,
    /// Prepaid seats.
    pub purchased: Option<u32>,
    /// Already unassigned seats.
    pub unused_now: Option<usize>,
    /// Total unassigned seats after proposals.
    pub reusable_after: Option<usize>,
    /// Purchases required by the proposals before forecast demand.
    pub additional_needed: usize,
}

/// Two parts of the annual renewal estimate, in hundredths of the contract currency.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenewalSplit<T = i64> {
    /// Savings from resizing prepaid quantities with every current assignment retained.
    pub without_changes_cents: T,
    /// Additional savings (or cost if negative) from the proposed assignment changes.
    pub from_changes_cents: T,
}

/// Financial scenarios, never evidence of realized savings.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    /// Original contract currency.
    pub currency: String,
    /// Recurring monthly charge.
    pub current_monthly_cents: i64,
    /// Prior-month metering included in monthly cost, if configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageCosts>,
    /// Full-month difference; negative means an increase.
    pub next_month_savings_cents: i64,
    /// Annualized potential reduction at renewal.
    pub renewal_annual_savings_cents: i64,
    /// Breakdown of that reduction, unavailable in older saved projections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renewal_split: Option<RenewalSplit>,
    /// Incremental cost difference of meeting the same planned demand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_avoidance_monthly_cents: Option<i64>,
    /// Estimated current-cycle charge for prepaid additions, not recurring savings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prorated_top_up_cents: Option<i64>,
    /// Counts by entitlement.
    pub inventory: BTreeMap<String, Stock>,
}

/// The first allocation limit that prevents pricing a proposed quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AllocationLimit {
    /// A single license tier, including planned demand.
    Tier,
    /// A commitment across tiers in one subscription.
    Subscription,
    /// A pooled commitment across subscriptions on one invoice.
    Agreement,
}

pub(crate) enum PricingError {
    AboveCap(AllocationLimit),
    Invalid(&'static str),
}

impl From<&'static str> for PricingError {
    fn from(message: &'static str) -> Self {
        Self::Invalid(message)
    }
}

impl PricingError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::AboveCap(AllocationLimit::Tier) => {
                "assignment, projection or forecast exceeds allocation cap"
            }
            Self::AboveCap(AllocationLimit::Subscription) => {
                "billing quantity, top-ups or forecast exceed the shared allocation cap"
            }
            Self::AboveCap(AllocationLimit::Agreement) => {
                "billable quantities exceed the agreement allocation cap"
            }
            Self::Invalid(message) => message,
        }
    }
}

// Retain the validated movements, not an estimate for an over-limit selection.
pub(crate) struct PricingInputs {
    inventory: BTreeMap<String, Stock>,
    usage: Option<UsageCosts>,
}

impl From<&Projection> for PricingInputs {
    fn from(bill: &Projection) -> Self {
        Self {
            inventory: bill.inventory.clone(),
            usage: bill.usage.clone(),
        }
    }
}

impl Contract {
    /// Validate pricing and quantity bounds independently of an audit.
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
        if self.proration.as_ref().is_some_and(|p| {
            self.model != BillingModel::Prepaid
                || !(1..=31).contains(&p.period_days)
                || p.remaining_days > p.period_days
        }) {
            return Err("proration requires prepaid terms and valid days in one monthly cycle");
        }
        if let Some(terms) = &self.true_up {
            terms.validate(self)?;
        }
        if self
            .meters
            .iter()
            .any(|(name, m)| !valid_key(name) || m.block_size == 0)
        {
            return Err("use normalized meter keys and positive block sizes");
        }
        for (name, tier) in &self.tiers {
            if let Some(included) = tier.included {
                if self.model != BillingModel::PerAssignment
                    || included == 0
                    || tier.monthly_cents == 0
                    || tier.minimum != 0
                    || tier.maximum.is_some_and(|limit| limit < included)
                {
                    return Err(
                        "included seats require per_assignment pricing, a positive allowance and overage rate, no minimum and a compatible cap",
                    );
                }
            }
            if tier.unlimited
                && (self.model != BillingModel::Prepaid
                    || tier.monthly_cents != 0
                    || tier.purchased.is_some()
                    || tier.minimum != 0
                    || tier.maximum.is_some()
                    || tier.planned_additions != 0
                    || tier.access_loss_releases_license)
            {
                return Err(
                    "unlimited requires a free prepaid tier without stock, limits, growth or release terms",
                );
            }
            let mut start = 0;
            let mut price = tier.monthly_cents;
            for band in &tier.bands {
                if band.after <= start || band.monthly_cents >= price {
                    return Err("volume bands need increasing thresholds and decreasing rates");
                }
                start = band.after;
                price = band.monthly_cents;
            }
            let bound = tier.purchased.unwrap_or(tier.minimum);
            if !valid_key(name)
                || (self.model == BillingModel::Prepaid && !tier.unlimited)
                    != tier.purchased.is_some()
                || tier.minimum > bound
                || tier.maximum.is_some_and(|max| bound > max)
            {
                return Err(
                    "check tier keys, minimum, maximum and purchased (required only for finite prepaid tiers)",
                );
            }
        }
        if let Some(terms) = &self.commitment {
            terms.validate(self)?;
        }
        Ok(())
    }

    /// Project all proposals against a complete, nonempty inventory from the evaluator.
    pub fn project(&self, rows: &[Finding]) -> Result<Projection, &'static str> {
        let inputs = self.pricing_inputs::<&[u8]>(rows, None)?;
        self.price_inventory(inputs.inventory, inputs.usage)
            .map_err(PricingError::message)
    }

    /// Price the preceding complete month's measured units (CSV up to 64 MiB) alongside the seat projection.
    /// An assignment change alone never predicts a change in measured usage.
    pub fn project_with_usage(
        &self,
        rows: &[Finding],
        application: &str,
        workspace: &str,
        as_of: Date,
        readings: impl Read,
    ) -> Result<Projection, &'static str> {
        let inputs = self.pricing_inputs(rows, Some((application, workspace, as_of, readings)))?;
        self.price_inventory(inputs.inventory, inputs.usage)
            .map_err(PricingError::message)
    }

    fn usage_costs(
        &self,
        application: &str,
        workspace: &str,
        as_of: Date,
        readings: impl Read,
    ) -> Result<UsageCosts, &'static str> {
        let month = usage_month(as_of)?;
        let mut costs = UsageCosts {
            month,
            active_user_cents: 0,
            consumption_cents: 0,
        };
        let mut remaining = self.meters.iter().collect::<BTreeMap<_, _>>();
        let mut csv = statement_csv(readings);
        for row in csv.deserialize::<Reading>() {
            let row = row.map_err(|_| "invalid metered usage CSV")?;
            let meter = remaining
                .remove(&row.meter)
                .ok_or("duplicate or unknown meter")?;
            if row.application != application
                || row.workspace != workspace
                || row.month != costs.month
                || row.basis != meter.basis
            {
                return Err(
                    "usage statement does not match subscription, preceding month or billing basis",
                );
            }
            let blocks = row
                .units
                .saturating_sub(meter.included)
                .div_ceil(u64::from(meter.block_size));
            let cents = match meter.basis {
                Basis::ActiveUsers => &mut costs.active_user_cents,
                Basis::Consumption => &mut costs.consumption_cents,
            };
            *cents = i64::try_from(
                i128::from(*cents) + i128::from(blocks) * i128::from(meter.block_cents),
            )
            .map_err(|_| "metered usage exceeds supported amount")?;
        }
        if self.meters.is_empty() || !remaining.is_empty() {
            return Err("expected one usage reading per configured meter");
        }
        Ok(costs)
    }

    pub(crate) fn pricing_inputs<R: Read>(
        &self,
        rows: &[Finding],
        statement: Option<(&str, &str, Date, R)>,
    ) -> Result<PricingInputs, &'static str> {
        self.validate()?;
        let usage = match statement {
            Some((application, workspace, date, readings)) => {
                Some(self.usage_costs(application, workspace, date, readings)?)
            }
            None if self.meters.is_empty() => None,
            None => return Err("metered contracts require a complete usage statement"),
        };
        if rows.is_empty() {
            return Err("cannot estimate from an empty inventory");
        }
        let mut inventory: BTreeMap<_, _> = self
            .tiers
            .keys()
            .map(|name| (name.clone(), Stock::default()))
            .collect();
        for row in rows {
            if let Some(reason) = row.billing_limitation {
                return Err(reason);
            }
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
                        >= tier.lowest_rate()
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
        Ok(PricingInputs { inventory, usage })
    }

    // Restore all held movements before testing caps or pricing shared stock.
    pub(super) fn with_held_changes<'a>(
        &self,
        accepted: &PricingInputs,
        changes: impl Iterator<Item = (&'a str, Option<&'a str>, usize)>,
    ) -> Result<Projection, PricingError> {
        let mut inventory = accepted.inventory.clone();
        for (source, target, held) in changes {
            let stock = inventory.get_mut(source).ok_or("unknown source license")?;
            stock.projected = stock
                .projected
                .checked_add(held)
                .ok_or("invalid source quantity")?;
            if let Some(target) = target {
                let stock = inventory.get_mut(target).ok_or("unknown destination")?;
                stock.projected = stock
                    .projected
                    .checked_sub(held)
                    .ok_or("invalid destination quantity")?;
            }
        }
        self.price_inventory(inventory, accepted.usage.clone())
    }

    fn price_inventory(
        &self,
        mut inventory: BTreeMap<String, Stock>,
        usage: Option<UsageCosts>,
    ) -> Result<Projection, PricingError> {
        let mut current = SeatCost::default();
        let mut next = SeatCost::default();
        let mut unchanged = SeatCost::default();
        let mut renewal = SeatCost::default();
        let mut growth_before = SeatCost::default();
        let mut growth_after = SeatCost::default();
        for (name, t) in &self.tiers {
            let stock = inventory.get_mut(name).ok_or("missing inventory")?;
            let growth = t.planned_additions as usize;
            let max_demand = stock
                .assigned
                .max(stock.projected)
                .checked_add(growth)
                .ok_or("forecast exceeds supported quantity")?;
            if t.maximum.is_some_and(|m| max_demand > m as usize) {
                return Err(PricingError::AboveCap(AllocationLimit::Tier));
            }
            let floor = t.purchased.unwrap_or(t.minimum) as usize;
            let after = stock.projected.max(t.minimum as usize);
            if let Some(count) = t.purchased {
                let n = count as usize;
                stock.purchased = Some(count);
                stock.unused_now = Some(
                    n.checked_sub(stock.assigned)
                        .ok_or("assignments exceed paid inventory")?,
                );
                stock.reusable_after = Some(n.saturating_sub(stock.projected));
                stock.additional_needed = after.saturating_sub(n);
            }
            let qualifies = self
                .commitment
                .as_ref()
                .is_some_and(|c| c.tiers.contains(name));
            current.include(t, floor.max(stock.assigned), qualifies);
            next.include(t, floor.max(stock.projected), qualifies);
            unchanged.include(t, stock.assigned.max(t.minimum as usize), qualifies);
            renewal.include(t, after, qualifies);
            growth_before.include(t, floor.max(stock.assigned + growth), qualifies);
            growth_after.include(t, floor.max(stock.projected + growth), qualifies);
        }
        let metered = usage.as_ref().map_or(0, |u| {
            i128::from(u.active_user_cents) + i128::from(u.consumption_cents)
        });
        let charge = |cost: SeatCost| -> Result<i64, PricingError> {
            let subtotal = cost.subtotal(self.commitment.as_ref())?;
            let seats = (subtotal * i128::from(10_000 - self.discount_bps) + 5_000) / 10_000;
            let cents = seats.max(i128::from(self.minimum_monthly_cents))
                + i128::from(self.fixed_monthly_cents)
                + metered;
            i64::try_from(cents)
                .map_err(|_| PricingError::Invalid("contract exceeds supported amount"))
        };
        let current = charge(current)?;
        let next = charge(next)?;
        let unchanged = charge(unchanged)?;
        let renewal = charge(renewal)?;
        let annual = |monthly: i64| {
            monthly
                .checked_mul(12)
                .ok_or("annual estimate exceeds supported amount")
        };
        let avoidance = if self.tiers.values().any(|t| t.planned_additions > 0) {
            Some((charge(growth_before)? - current) - (charge(growth_after)? - next))
        } else {
            None
        };
        let prorated = self
            .proration
            .as_ref()
            .map(|p| {
                let days = i128::from(p.period_days);
                let amount = i128::from(next - current) * i128::from(p.remaining_days);
                i64::try_from((amount + days / 2) / days)
                    .map_err(|_| "proration exceeds supported amount")
            })
            .transpose()?;
        Ok(Projection {
            currency: self.currency.clone(),
            current_monthly_cents: current,
            usage,
            next_month_savings_cents: current - next,
            cost_avoidance_monthly_cents: avoidance,
            prorated_top_up_cents: prorated,
            renewal_annual_savings_cents: annual(current - renewal)?,
            renewal_split: Some(RenewalSplit {
                without_changes_cents: annual(current - unchanged)?,
                from_changes_cents: annual(unchanged - renewal)?,
            }),
            inventory,
        })
    }
}

pub(crate) fn usage_month(as_of: Date) -> Result<String, &'static str> {
    let prior = as_of
        .first_of_month()
        .yesterday()
        .map_err(|_| "invalid usage period")?;
    Ok(format!("{:04}-{:02}", prior.year(), prior.month()))
}
