//! Paid invoices are independent of activity estimates and proposed changes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::ops::RangeInclusive;

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use super::{Agreement, agreement};
use crate::apps::collector::Scope;

/// Current billing identity from independently checked contract settings.
/// An unpriced subscription has no currency and cannot supply an invoice.
pub struct Subscription {
    /// Catalog application, not the reserved invoice label `agreement`.
    pub application: String,
    /// Local subscription key.
    pub workspace: String,
    /// Effective vendor account when known, for detecting duplicate billing scopes.
    pub account: Option<String>,
    /// Confirmed plan key, or `unknown` when no plan is established.
    pub plan: String,
    /// Three-letter uppercase currency, if priced.
    pub currency: Option<String>,
    /// Shared terms, identical on every participating subscription.
    pub agreement: Option<Agreement>,
}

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

/// Confirmed amounts in hundredths of one currency.
#[derive(Default, Serialize)]
pub struct Amounts {
    /// Like-for-like baseline for the confirmed subset.
    pub baseline_cents: i128,
    /// Actual paid amounts for the same subset.
    pub paid_cents: i128,
    /// Baseline less paid; negative for a spending increase.
    pub realized_savings_cents: i128,
}

/// Expected invoices, with each shared agreement counted only once per month.
#[derive(Default, Serialize)]
pub struct Coverage {
    /// Total invoice count expected for priced subscriptions and agreements.
    pub configured: usize,
    /// Independently confirmed invoices.
    pub confirmed: usize,
    /// Submitted invoices not yet confirmed.
    pub pending: usize,
    /// Expected invoices with no submitted row.
    pub missing: usize,
    /// Absent without confirmation, distinct from confirmed zero savings.
    #[serde(flatten)]
    pub amounts: Option<Amounts>,
}

impl Coverage {
    fn add_confirmed(&mut self, baseline: i128, paid: i128) {
        let sums = self.amounts.get_or_insert_default();
        sums.baseline_cents += baseline;
        sums.paid_cents += paid;
        sums.realized_savings_cents = sums.baseline_cents - sums.paid_cents;
    }
}

/// Requested calendar window, including months with no submitted invoices.
#[derive(Serialize)]
pub struct Period {
    /// First included UTC month, `YYYY-MM`.
    pub from: String,
    /// Last included UTC month, `YYYY-MM`.
    pub through: String,
    /// Counts of monthly invoices and confirmed amounts across the entire window.
    pub currencies: BTreeMap<String, Coverage>,
}

/// Aggregate results without account identifiers or individual invoice rows.
#[derive(Serialize)]
pub struct Reconciliation {
    kind: &'static str,
    version: u8,
    /// Subscriptions with no configured prices, excluded from currency groups.
    pub unpriced: usize,
    /// Subscriptions counted through agreements, absent for independent invoices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_subscriptions: Option<usize>,
    /// Distinct shared invoices expected per month.
    #[serde(skip_serializing_if = "is_zero")]
    pub agreements: usize,
    /// Coverage by `YYYY-MM`, then currency.
    pub months: BTreeMap<String, BTreeMap<String, Coverage>>,
    /// Only present for an explicit inclusive window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn completed_month(month: &str, today: Date) -> Result<Date, &'static str> {
    let first = format!("{month}-01");
    let start = first
        .parse::<Date>()
        .ok()
        .filter(|d| first.len() == 10 && d.to_string() == first)
        .ok_or("use YYYY-MM for the invoice month")?;
    if start >= today.first_of_month() {
        return Err("invoices must cover completed UTC calendar months");
    }
    Ok(start)
}

struct Ledger<'a> {
    invoices: BTreeMap<(&'a str, &'a str), &'a str>,
    unpriced: usize,
    shared: usize,
    agreements: usize,
}

fn ledger(subscriptions: &[Subscription]) -> Result<Ledger<'_>, &'static str> {
    let groups = agreement::groups(subscriptions.iter().map(|s| {
        (
            s.application.as_str(),
            s.workspace.as_str(),
            s.agreement.as_ref(),
        )
    }))?;
    let mut accounts = BTreeSet::new();
    let mut ledger = Ledger {
        invoices: BTreeMap::new(),
        unpriced: 0,
        shared: 0,
        agreements: groups.len(),
    };
    for s in subscriptions {
        let app = Scope {
            application: &s.application,
            workspace: &s.workspace,
            account: s.account.as_deref(),
        }
        .validate()?;
        if s.currency.is_some() && !app.can_price(&s.plan) {
            return Err("billing is not supported for this application and plan");
        }
        if s.account
            .as_ref()
            .is_some_and(|a| !accounts.insert((&s.application, a.to_ascii_lowercase())))
        {
            return Err("duplicate subscription or vendor account; check profiles for overlap");
        }
        if s.currency
            .as_ref()
            .is_some_and(|c| c.len() != 3 || !c.bytes().all(|b| b.is_ascii_uppercase()))
        {
            return Err("expected three-letter uppercase billing currency");
        }
        let key = if let Some(terms) = &s.agreement {
            if s.currency.as_ref() != Some(&terms.currency) {
                return Err("agreement currency does not match the subscription");
            }
            ledger.shared += 1;
            ("agreement", terms.id.as_str())
        } else {
            (s.application.as_str(), s.workspace.as_str())
        };
        if let Some(currency) = &s.currency {
            ledger.invoices.insert(key, currency);
        } else {
            ledger.unpriced += 1;
        }
    }
    if ledger.shared != groups.values().map(|a| a.members.len()).sum::<usize>() {
        return Err("missing shared agreement member; check every application/workspace binding");
    }
    Ok(ledger)
}

fn check_headers(csv: &mut csv::Reader<impl Read>) -> Result<(), &'static str> {
    // Deserialization alone does not check the schema of a header-only file.
    let headers = csv
        .headers()
        .map_err(|_| "cannot read invoice CSV headers")?;
    let columns = [
        "application",
        "workspace",
        "month",
        "currency",
        "baseline_cents",
        "paid_cents",
        "confirmed",
    ];
    if headers.len() != columns.len() || !columns.iter().all(|c| headers.iter().any(|h| h == *c)) {
        return Err("expected the seven invoice CSV columns");
    }
    Ok(())
}

/// Compare completed UTC months with the same current set of subscriptions.
/// Use the invoice CSV described in the application guide. Callers must verify
/// actual contract scope, paid amounts and comparable baselines independently.
/// `None` reports only months present in the file. A window such as
/// `Some("2025-01"..="2025-12")` includes all intervening months, accepts a
/// header-only file, and rejects invoices outside the requested period.
pub fn reconcile(
    subscriptions: &[Subscription],
    input: impl Read,
    today: Date,
    months: Option<RangeInclusive<&str>>,
) -> Result<Reconciliation, &'static str> {
    let ledger = ledger(subscriptions)?;
    let mut configured = BTreeMap::new();
    let mut report = Reconciliation {
        kind: "invoice_reconciliation",
        version: if ledger.shared == 0 { 2 } else { 3 },
        unpriced: ledger.unpriced,
        shared_subscriptions: (ledger.shared > 0).then_some(ledger.shared),
        agreements: ledger.agreements,
        months: BTreeMap::new(),
        period: None,
    };
    for &currency in ledger.invoices.values() {
        *configured.entry(currency).or_default() += 1usize;
    }
    let mut csv = csv::Reader::from_reader(input);
    check_headers(&mut csv)?;
    if let Some(months) = months {
        let (from, through) = months.into_inner();
        let mut month = completed_month(from, today)?;
        let last = completed_month(through, today)?;
        if month > last {
            return Err("first invoice month must not follow the last");
        }
        if configured.is_empty() {
            return Err("invoice coverage requires at least one priced subscription");
        }
        loop {
            report.months.insert(
                format!("{:04}-{:02}", month.year(), month.month()),
                BTreeMap::new(),
            );
            if month == last {
                break;
            }
            month = month
                .checked_add(Span::new().months(1))
                .map_err(|_| "invalid invoice period")?;
        }
        report.version = 4;
        report.period = Some(Period {
            from: from.to_owned(),
            through: through.to_owned(),
            currencies: BTreeMap::new(),
        });
    }
    let mut seen = BTreeSet::new();
    for row in csv.deserialize::<Invoice>() {
        let row = row.map_err(|_| "invalid invoice CSV; check columns and amounts")?;
        let start = completed_month(&row.month, today)?;
        if report.period.is_some() && !report.months.contains_key(&row.month) {
            return Err("invoice month outside the requested period");
        }
        let scope = (row.application.as_str(), row.workspace.as_str());
        if ledger.invoices.get(&scope).copied() != Some(row.currency.as_str()) {
            return Err("invoice subscription or currency does not match configured pricing");
        }
        if !seen.insert((row.application, row.workspace, start)) {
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
            group.add_confirmed(row.baseline_cents.into(), row.paid_cents.into());
        } else {
            group.pending += 1;
        }
    }
    if report.months.is_empty() {
        return Err("invoice CSV contains no entries");
    }
    for groups in report.months.values_mut() {
        for (&currency, &count) in &configured {
            let group = groups.entry(currency.to_owned()).or_default();
            group.configured = count;
            group.missing = count - group.confirmed - group.pending;
            if let Some(period) = &mut report.period {
                let total = period.currencies.entry(currency.to_owned()).or_default();
                total.configured += count;
                total.confirmed += group.confirmed;
                total.pending += group.pending;
                total.missing += group.missing;
                if let Some(sums) = &group.amounts {
                    total.add_confirmed(sums.baseline_cents, sums.paid_cents);
                }
            }
        }
    }
    Ok(report)
}
