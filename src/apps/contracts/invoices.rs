//! Paid invoices are independent of activity estimates and proposed changes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invoice {
    application: String,
    workspace: String,
    month: String,
    currency: String,
    baseline_cents: u64,
    paid_cents: u64,
    confirmed: bool,
}

#[derive(Default, Serialize)]
pub(crate) struct Amounts {
    pub baseline_cents: i128,
    pub paid_cents: i128,
    pub realized_savings_cents: i128,
}

#[derive(Default, Serialize)]
pub(crate) struct Coverage {
    pub configured: usize,
    pub confirmed: usize,
    pub pending: usize,
    pub missing: usize,
    #[serde(flatten)]
    pub amounts: Option<Amounts>,
}

#[derive(Serialize)]
pub(crate) struct Reconciliation {
    kind: &'static str,
    version: u8,
    pub unpriced: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_subscriptions: Option<usize>,
    #[serde(skip_serializing_if = "is_zero")]
    pub agreements: usize,
    pub months: BTreeMap<String, BTreeMap<String, Coverage>>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Compare each supplied month with the same current set of distinct subscriptions.
pub(crate) fn reconcile(
    subscriptions: &BTreeMap<(String, String), Option<String>>,
    shared: usize,
    input: impl Read,
    today: Date,
) -> Result<Reconciliation, &'static str> {
    let mut configured = BTreeMap::new();
    let mut report = Reconciliation {
        kind: "invoice_reconciliation",
        version: if shared == 0 { 2 } else { 3 },
        unpriced: 0,
        shared_subscriptions: (shared > 0).then_some(shared),
        agreements: subscriptions
            .keys()
            .filter(|(app, _)| app == "agreement")
            .count(),
        months: BTreeMap::new(),
    };
    for currency in subscriptions.values() {
        if let Some(currency) = currency {
            *configured.entry(currency).or_default() += 1usize;
        } else {
            report.unpriced += 1;
        }
    }
    let mut seen = BTreeSet::new();
    for row in csv::Reader::from_reader(input).deserialize::<Invoice>() {
        let row = row.map_err(|_| "invalid invoice CSV; check columns and amounts")?;
        let first = format!("{}-01", row.month);
        let start = first
            .parse::<Date>()
            .ok()
            .filter(|d| first.len() == 10 && d.to_string() == first)
            .ok_or("use YYYY-MM for the invoice month")?;
        if (start.year(), start.month()) >= (today.year(), today.month()) {
            return Err("invoices must cover completed UTC calendar months");
        }
        let scope = (row.application, row.workspace);
        if subscriptions.get(&scope).and_then(Option::as_ref) != Some(&row.currency) {
            return Err("invoice subscription or currency does not match configured pricing");
        }
        if !seen.insert((scope, start)) {
            return Err("use one complete invoice per subscription and month");
        }
        let group = report
            .months
            .entry(row.month)
            .or_default()
            .entry(row.currency)
            .or_default();
        if row.confirmed {
            group.confirmed += 1;
            let sums = group.amounts.get_or_insert_default();
            sums.baseline_cents += i128::from(row.baseline_cents);
            sums.paid_cents += i128::from(row.paid_cents);
            sums.realized_savings_cents = sums.baseline_cents - sums.paid_cents;
        } else {
            group.pending += 1;
        }
    }
    if report.months.is_empty() {
        return Err("invoice CSV contains no entries");
    }
    for groups in report.months.values_mut() {
        for (&currency, &count) in &configured {
            let group = groups.entry(currency.clone()).or_default();
            group.configured = count;
            group.missing = count - group.confirmed - group.pending;
        }
    }
    Ok(report)
}
