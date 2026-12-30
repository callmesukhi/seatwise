//! Operator-selected, local history. Never embed raw reports in HTML or notifications.

pub(super) mod batches;
mod dashboard;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::managed::read_artifact;
use super::{Result, Terminal, export::decimal, parse_date, write_private_file};
use crate::Seat;
use crate::config::BillingModel;
use crate::report::Counts;

const INVALID: &str = "expected a consistent Seatwise summary JSON, not a detailed report";

// The notification allowlist. Never include operator-supplied strings here.
#[derive(Deserialize, Serialize)]
pub(super) struct Totals {
    audited: usize,
    excluded: usize,
    quarantined: usize,
    changes: usize,
    reviews: usize,
    keeps: usize,
    activity_gaps: bool,
}

#[derive(Deserialize)]
struct Report {
    as_of: String,
    detail_level: String,
    mapping_version: String,
    #[serde(flatten)]
    totals: Totals,
    seats: [Tier; 4],
    transitions: Vec<Transition>,
    limitation: Option<String>,
    billing: Option<Costs>,
    non_scim_changes: Option<usize>,
    #[serde(default)]
    usage: Vec<Population>,
    recommendations: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Tier {
    seat: Seat,
    assigned: usize,
    projected: usize,
    monthly_price_cents: Option<u32>,
    purchased: Option<u32>,
}

#[derive(Deserialize)]
struct Costs {
    model: BillingModel,
    currency: String,
    current_monthly_cents: i128,
    projected_monthly_cents: i128,
}

impl Costs {
    fn consistent(&self, tiers: &[Tier]) -> bool {
        if self.currency.len() != 3 || !self.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return false;
        }
        let mut current = 0;
        let mut projected = 0;
        for t in tiers {
            let Some(rate) = t.monthly_price_cents.map(i128::from) else {
                return false;
            };
            let billed = match (t.seat.is_paid(), self.model, t.purchased) {
                (false, _, None) if rate == 0 => 0,
                (true, BillingModel::PerAssignment, None) => t.assigned,
                (true, BillingModel::Prepaid, Some(n)) if n as usize >= t.assigned => n as usize,
                _ => return false,
            };
            current += billed as i128 * rate;
            projected += t.projected as i128 * rate;
        }
        self.current_monthly_cents == current && self.projected_monthly_cents == projected
    }

    fn projection(&self) -> String {
        let delta = self.current_monthly_cents - self.projected_monthly_cents;
        let (label, saving) = match self.model {
            BillingModel::Prepaid => ("Annual renewal savings (no mid-term refund)", delta * 12),
            BillingModel::PerAssignment => ("Next bill savings", delta),
        };
        format!(
            "{} {} to {} per month. {label}: {} {}.",
            self.currency,
            decimal(self.current_monthly_cents),
            decimal(self.projected_monthly_cents),
            self.currency,
            decimal(saving)
        )
    }
}

#[derive(Deserialize)]
struct Transition {
    current: Seat,
    target: Seat,
    count: usize,
}

#[derive(Deserialize)]
struct Population {
    population: String,
    paid_active: usize,
    seats: BTreeMap<String, Counts>,
}

impl Population {
    fn check(&self, tiers: &[Tier], all: bool) -> Option<usize> {
        if self
            .seats
            .keys()
            .any(|key| !tiers.iter().any(|tier| tier.seat.as_str() == key))
        {
            return None;
        }
        let (mut assigned, mut projected, mut paid) = (0, 0, 0);
        for t in tiers {
            let (a, p) = self
                .seats
                .get(t.seat.as_str())
                .map_or((0, 0), |c| (c.assigned, c.projected));
            if a > t.assigned || p > t.projected || all && (a != t.assigned || p != t.projected) {
                return None;
            }
            assigned += a;
            projected += p;
            if t.seat.is_paid() {
                paid += a;
            }
        }
        (assigned == projected && self.paid_active <= paid).then_some(paid)
    }
}

pub(super) struct Month {
    pub date: Date,
    pub totals: Totals,
    pub limited: bool,
    paid: usize,
    active: Option<usize>,
    guest_paid: Option<usize>,
    costs: Option<Costs>,
    seats: [Tier; 4],
}

pub(super) fn load(path: &Path) -> Result<Month> {
    let bytes = read_artifact(path, "audit summary", 16)?;
    parse(&bytes)
}

pub(super) fn parse(bytes: &[u8]) -> Result<Month> {
    let data: Report = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let date = parse_date(&data.as_of).map_err(|_| INVALID)?;
    let t = data.totals;
    let population = t.audited.checked_add(t.excluded).ok_or(INVALID)?;
    if data.detail_level != "summary"
        || data.recommendations.is_some()
        || data.mapping_version.is_empty()
        || data.non_scim_changes.is_some_and(|n| n > t.changes)
        || data.billing.as_ref().is_some_and(|costs| {
            data.limitation.is_some() || t.quarantined > 0 || !costs.consistent(&data.seats)
        })
        || population == 0
        || t.changes
            .checked_add(t.reviews)
            .and_then(|s| s.checked_add(t.keeps))
            != Some(t.audited)
        || data
            .seats
            .iter()
            .try_fold(0_usize, |s, tier| s.checked_add(tier.assigned))
            != Some(population)
        || data
            .transitions
            .iter()
            .try_fold(0_usize, |s, row| s.checked_add(row.count))
            != Some(t.changes)
    {
        return Err(INVALID.into());
    }
    let mut moves = BTreeSet::new();
    for row in &data.transitions {
        if row.count == 0
            || row.current == row.target
            || !moves.insert((row.current.as_str(), row.target.as_str()))
        {
            return Err(INVALID.into());
        }
    }
    let mut paid = 0;
    for seat in Seat::ALL {
        let tier = data.seats.iter().find(|s| s.seat == seat).ok_or(INVALID)?;
        let outgoing = data
            .transitions
            .iter()
            .filter(|r| r.current == seat)
            .map(|r| r.count)
            .sum();
        let incoming = data
            .transitions
            .iter()
            .filter(|r| r.target == seat)
            .map(|r| r.count)
            .sum();
        if tier
            .assigned
            .checked_sub(outgoing)
            .and_then(|s| s.checked_add(incoming))
            != Some(tier.projected)
        {
            return Err(INVALID.into());
        }
        if seat.is_paid() {
            paid += tier.assigned;
        }
    }
    let (active, guest_paid) = match data.usage.as_slice() {
        [] => (None, None), // Older reports did not measure activity by population.
        [all, guests, ..]
            if all.population == "All"
                && guests.population == "Guests"
                && guests.paid_active <= all.paid_active =>
        {
            all.check(&data.seats, true).ok_or(INVALID)?;
            (
                Some(all.paid_active),
                Some(guests.check(&data.seats, false).ok_or(INVALID)?),
            )
        }
        _ => return Err(INVALID.into()),
    };
    Ok(Month {
        date,
        totals: t,
        paid,
        active,
        guest_paid,
        costs: data.billing,
        seats: data.seats,
        limited: data.limitation.is_some(),
    })
}

impl Month {
    fn attention(&self) -> bool {
        let t = &self.totals;
        t.quarantined > 0 || self.limited || t.activity_gaps
    }
}

pub(super) fn run(
    ui: &mut Terminal<'_>,
    reports: &[PathBuf],
    snapshots: &[PathBuf],
    dashboard: Option<&Path>,
    records: bool,
    financials: bool,
) -> Result<()> {
    let mut months = BTreeMap::new();
    let mut currency = None;
    for path in reports {
        let mut m = load(path)?;
        if !financials {
            m.costs = None;
        } else if let Some(c) = &m.costs {
            if currency.as_ref().is_some_and(|code| code != &c.currency) {
                return Err("select reports with a single currency for --financials".into());
            }
            currency = Some(c.currency.clone());
        }
        if months.insert((m.date.year(), m.date.month()), m).is_some() {
            return Err("choose only one summary per UTC month for a consistent trend".into());
        }
    }
    let months: Vec<_> = months.into_values().collect();
    let mut seen = BTreeSet::new();
    let mut batches = Vec::new();
    for path in snapshots {
        let batch = batches::load(path)?;
        if !seen.insert(batch.digest.clone()) {
            return Err("duplicate snapshot in history".into());
        }
        batches.push(batch);
    }
    batches.sort_by_key(|b| b.at);
    if let Some(path) = dashboard {
        if path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case("html"))
        {
            return Err("choose a new .html dashboard path".into());
        }
        write_private_file(path, "dashboard", |mut f| {
            Ok(dashboard::render(&mut f, &months, &batches)?)
        })?;
        writeln!(ui.out, "Private, read-only dashboard saved.")?;
    }
    for m in &months {
        let t = &m.totals;
        writeln!(
            ui.out,
            "{}  |  {} paid, {} recently active, {} paid guests, {} proposed, {} reviews, {} quarantined{}",
            m.date,
            m.paid,
            m.active.map_or_else(|| "unknown".into(), |n| n.to_string()),
            m.guest_paid
                .map_or_else(|| "unknown".into(), |n| n.to_string()),
            t.changes,
            t.reviews,
            t.quarantined,
            if m.attention() {
                "  |  check evidence or capacity"
            } else {
                ""
            }
        )?;
        if financials {
            writeln!(
                ui.out,
                "  {}",
                m.costs
                    .as_ref()
                    .map_or_else(|| "No estimate available.".to_owned(), Costs::projection)
            )?;
        }
    }
    for b in &batches {
        writeln!(ui.out, "{}  |  {}  |  {}", b.at, b.provider, b.summary())?;
        if records {
            for c in &b.changes {
                writeln!(
                    ui.out,
                    "  Record {}: {} -> {}  |  {}",
                    c.record, c.from, c.to, c.status
                )?;
            }
        }
    }
    Ok(())
}
