//! Standalone quantity checks for agreements that do not bill named assignments.

use std::collections::BTreeSet;
use std::ops::Range;

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use super::collector::valid_account;
use crate::people::parse_export_date;

pub(crate) const NO_ASSIGNMENTS: &str = "not a named-seat application; use `seatwise app capacity` with a separate contract and statement";

/// Requirements for one supported commercial unit, not an activity policy.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Meter {
    /// Exact unit required in both inputs.
    pub unit: &'static str,
    /// Smallest covered purchase, not a minimum observed population.
    pub minimum_purchase: u32,
    /// Product purchase ceiling, not a bound on the reported count.
    pub maximum_purchase: Option<u32>,
    /// Require a single annual term rather than arbitrary contract dates.
    pub annual: bool,
    /// Require usage from term start through the requested day instead of a point count.
    pub cumulative: bool,
}

pub(super) fn meter(application: &str, plan: &str) -> Option<Meter> {
    let mut meter = Meter {
        unit: "device",
        minimum_purchase: 1,
        maximum_purchase: None,
        annual: false,
        cumulative: false,
    };
    match (application, plan) {
        ("crowdstrike", "falcon-go") => meter.maximum_purchase = Some(100),
        ("crowdstrike", "falcon-pro" | "falcon-enterprise") => {}
        ("jamf", "jamf-for-mac" | "jamf-for-mobile") => {
            meter.unit = if plan == "jamf-for-mac" {
                "macos_device"
            } else {
                "mobile_device"
            };
            meter.minimum_purchase = 25;
            meter.annual = true;
        }
        ("workday", "employee-count") => meter.unit = "employee",
        ("workday", "flex-credits") => {
            meter.unit = "flex_credit";
            meter.annual = true;
            meter.cumulative = true;
        }
        _ => return None,
    }
    Some(meter)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Contract {
    version: u8,
    application: String,
    account: String,
    plan: String,
    unit: String,
    starts_on: String,
    ends_before: String,
    purchased: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Statement {
    kind: String,
    version: u8,
    application: String,
    account: String,
    plan: String,
    unit: String,
    starts_on: String,
    ends_before: String,
    as_of: String,
    cumulative: bool,
    complete: bool,
    observed: Option<u32>,
}

/// Aggregate quantities for a single checked statement. Neither difference is a price.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Comparison {
    /// Validated catalog plan or meter key.
    pub plan: String,
    /// Commercial unit shared by the contract and statement.
    pub unit: &'static str,
    /// Whether the reported quantity covers the term to date.
    pub cumulative: bool,
    /// Units purchased for this term.
    pub purchased: u32,
    /// Complete reported quantity for this meter.
    pub observed: u32,
    /// Units above purchase, or zero. Not a compliance determination.
    pub above_purchase: u32,
    /// Difference below purchase, or zero. Not necessarily reusable.
    pub below_purchase: u32,
}

const LIMIT: usize = 1024 * 1024;
const UNSUPPORTED: &str = "unsupported capacity meter; check `seatwise app plans APPLICATION`";

impl Contract {
    fn validate(&self, application: &str) -> Result<(Meter, Range<Date>), &'static str> {
        if self.version != 1 || self.application != application || !valid_account(&self.account) {
            return Err("verify contract version, application and subscription label");
        }
        let meter = meter(application, &self.plan).ok_or(UNSUPPORTED)?;
        if self.unit != meter.unit
            || self.purchased < meter.minimum_purchase
            || meter
                .maximum_purchase
                .is_some_and(|max| self.purchased > max)
        {
            return Err("check the unit and purchase limits for this plan");
        }
        let start = parse_export_date(&self.starts_on)?;
        let end = parse_export_date(&self.ends_before)?;
        if start >= end {
            return Err("the exclusive contract end must follow the start");
        }
        if meter.annual && start.checked_add(Span::new().years(1)).ok() != Some(end) {
            return Err("this meter requires a single annual term");
        }
        Ok((meter, start..end))
    }
}

/// Prepare reusable private v1 TOML for one verified purchase. The end is exclusive.
pub fn contract(
    application: &str,
    plan: &str,
    account: &str,
    starts_on: Date,
    ends_before: Date,
    purchased: u32,
) -> Result<String, &'static str> {
    let terms = Contract {
        version: 1,
        application: application.into(),
        plan: plan.into(),
        account: account.into(),
        unit: meter(application, plan).ok_or(UNSUPPORTED)?.unit.into(),
        starts_on: starts_on.to_string(),
        ends_before: ends_before.to_string(),
        purchased,
    };
    terms.validate(application)?;
    toml::to_string(&terms).map_err(|_| "cannot serialize capacity contract")
}

fn terms_for_day(
    application: &str,
    contract: &[u8],
    as_of: Date,
    today: Date,
) -> Result<(Contract, Meter, Date), &'static str> {
    if contract.len() > LIMIT {
        return Err("capacity contract exceeds 1 MiB");
    }
    let invalid = "expected a capacity contract v1 TOML file";
    let terms: Contract =
        toml::from_str(std::str::from_utf8(contract).map_err(|_| invalid)?).map_err(|_| invalid)?;
    let (meter, term) = terms.validate(application)?;
    if as_of > today || !term.contains(&as_of) {
        return Err("choose a nonfuture statement date within the contract term");
    }
    Ok((terms, meter, term.end))
}

/// Prepare private `capacity_statement` v1 JSON. This includes the account label
/// but no purchase count, measured value or claim of completeness.
pub fn template(
    application: &str,
    contract: &[u8],
    as_of: Date,
    today: Date,
) -> Result<Vec<u8>, &'static str> {
    let (terms, meter, _) = terms_for_day(application, contract, as_of, today)?;
    serde_json::to_vec_pretty(&Statement {
        kind: "capacity_statement".into(),
        version: 1,
        application: terms.application,
        account: terms.account,
        plan: terms.plan,
        unit: terms.unit,
        starts_on: terms.starts_on,
        ends_before: terms.ends_before,
        as_of: as_of.to_string(),
        cumulative: meter.cumulative,
        complete: false,
        observed: None,
    })
    .map_err(|_| "cannot serialize capacity statement")
}

/// Compare a v1 TOML contract against a separate normalized `capacity_statement`
/// v1 JSON object. Supply the expected application, statement day and current UTC
/// day independently. No profile, credential, individual records or prices are used.
pub fn reconcile(
    application: &str,
    contract: &[u8],
    statement: &[u8],
    as_of: Date,
    today: Date,
) -> Result<Comparison, &'static str> {
    let (terms, meter, _) = terms_for_day(application, contract, as_of, today)?;
    compare(&terms, meter, statement, as_of)
}

fn compare(
    terms: &Contract,
    meter: Meter,
    statement: &[u8],
    as_of: Date,
) -> Result<Comparison, &'static str> {
    if statement.len() > LIMIT {
        return Err("capacity statement exceeds 1 MiB");
    }
    let invalid = "expected a capacity_statement v1 JSON object";
    // Serde also accepts positional arrays for structs.
    if !statement.trim_ascii_start().starts_with(b"{") {
        return Err(invalid);
    }
    let usage: Statement = serde_json::from_slice(statement).map_err(|_| invalid)?;
    if usage.kind != "capacity_statement" || usage.version != 1 || !usage.complete {
        return Err("supply a complete capacity_statement v1");
    }
    if usage.application != terms.application
        || usage.account != terms.account
        || usage.plan != terms.plan
        || usage.unit != meter.unit
        || usage.starts_on != terms.starts_on
        || usage.ends_before != terms.ends_before
        || usage.cumulative != meter.cumulative
        || usage.as_of != as_of.to_string()
    {
        return Err(
            "statement must match the contract scope, unit, period, counting method and requested date",
        );
    }
    let observed = usage
        .observed
        .ok_or("supply the independently observed quantity")?;
    Ok(Comparison {
        plan: usage.plan,
        unit: meter.unit,
        cumulative: meter.cumulative,
        purchased: terms.purchased,
        observed,
        above_purchase: observed.saturating_sub(terms.purchased),
        below_purchase: terms.purchased.saturating_sub(observed),
    })
}

/// A single subscription in input order, without its private account label.
#[derive(Debug, Serialize)]
pub struct Entry {
    /// Catalog key.
    pub application: String,
    /// First covered UTC day.
    pub starts_on: String,
    /// First UTC day outside this term, not a cancellation deadline.
    pub ends_before: String,
    /// Covered days remaining, including the statement day.
    pub covered_days_left: i32,
    /// Quantities apply to this subscription alone.
    pub comparison: Comparison,
}

/// Same-day `capacity_overview` v1. Count contracts, never sum or net their units.
#[derive(Debug, Serialize)]
pub struct Overview {
    kind: &'static str,
    version: u8,
    /// Catalog revision used to validate every meter.
    pub catalog_version: u32,
    /// Common UTC statement day.
    pub as_of: String,
    /// Number of contracts with reported usage above purchase.
    pub contracts_above_purchase: usize,
    /// Number of contracts with reported usage below purchase.
    pub contracts_below_purchase: usize,
    /// Exactly one entry per supplied pair, in order.
    pub contracts: Vec<Entry>,
}

/// Check a set of private contract/statement pairs without retaining the input files.
/// A failed addition consumes the batch so no partial report can be returned.
pub struct Batch {
    as_of: Date,
    today: Date,
    subscriptions: BTreeSet<(String, String)>,
    contracts: Vec<Entry>,
}

impl Batch {
    /// Set the expected UTC statement day and the independently known current UTC day.
    pub fn new(as_of: Date, today: Date) -> Self {
        Self {
            as_of,
            today,
            subscriptions: BTreeSet::new(),
            contracts: Vec::new(),
        }
    }

    /// Include one complete pair. Subscription labels must be unique within an
    /// application, ignoring ASCII case, even across plans.
    pub fn with_statement(
        mut self,
        application: &str,
        contract: &[u8],
        statement: &[u8],
    ) -> Result<Self, &'static str> {
        let (terms, meter, end) = terms_for_day(application, contract, self.as_of, self.today)?;
        let comparison = compare(&terms, meter, statement, self.as_of)?;
        if !self.subscriptions.insert((
            terms.application.clone(),
            terms.account.to_ascii_lowercase(),
        )) {
            return Err("repeated subscription; check the application and account labels");
        }
        self.contracts.push(Entry {
            application: terms.application,
            starts_on: terms.starts_on,
            ends_before: terms.ends_before,
            covered_days_left: (end - self.as_of).get_days(),
            comparison,
        });
        Ok(self)
    }

    /// Summarize only the supplied contracts, not an inferred organization inventory.
    pub fn finish(self) -> Result<Overview, &'static str> {
        if self.contracts.is_empty() {
            return Err("supply at least one capacity contract and statement");
        }
        Ok(Overview {
            kind: "capacity_overview",
            version: 1,
            catalog_version: super::CATALOG_VERSION,
            as_of: self.as_of.to_string(),
            contracts_above_purchase: self
                .contracts
                .iter()
                .filter(|r| r.comparison.above_purchase > 0)
                .count(),
            contracts_below_purchase: self
                .contracts
                .iter()
                .filter(|r| r.comparison.below_purchase > 0)
                .count(),
            contracts: self.contracts,
        })
    }
}
