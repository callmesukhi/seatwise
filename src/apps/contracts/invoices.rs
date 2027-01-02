//! Paid invoices are independent of activity estimates and proposed changes.

use std::collections::{BTreeMap, BTreeSet, btree_map};
use std::io::Read;
use std::ops::{Bound, RangeInclusive};

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Agreement, agreement};
use crate::apps::collector::Scope;

/// Billing identity from independently checked contract settings.
/// An unpriced subscription has no currency and cannot supply an invoice.
pub struct Subscription {
    /// Catalog application, not the reserved invoice label `agreement`.
    pub application: String,
    /// Local subscription key.
    pub workspace: String,
    /// Effective vendor account when known, for detecting duplicate billing scopes.
    pub account: Option<String>,
    /// Confirmed plan key, or `unknown` when no plan is established. Distinct
    /// Google Workspace SKUs may share an exact customer ID. Invoice scope
    /// checks contract identities only, not assignment populations.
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
    configured: BTreeMap<&'a str, usize>,
    unpriced: usize,
    shared: usize,
    agreements: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    application: String,
    workspace: String,
    plan: String,
    currency: Option<String>,
    agreement: Option<String>,
}

// Verify the original bindings before discarding account IDs and contract terms.
fn entries(subscriptions: &[Subscription]) -> Result<Vec<Entry>, &'static str> {
    let groups = agreement::groups(subscriptions.iter().map(|s| {
        (
            s.application.as_str(),
            s.workspace.as_str(),
            s.agreement.as_ref(),
        )
    }))?;
    let mut index = agreement::SubscriptionIndex::default();
    let mut entries = Vec::with_capacity(subscriptions.len());
    let mut shared = 0;
    for s in subscriptions {
        let scope = Scope {
            application: &s.application,
            workspace: &s.workspace,
            account: s.account.as_deref(),
        };
        let app = scope.validate()?;
        if s.currency.is_some() && !app.can_price(&s.plan) {
            return Err("billing is not supported for this application and plan");
        }
        index.include(scope, Some(&s.plan))?;
        if let Some(terms) = &s.agreement {
            if s.currency.as_ref() != Some(&terms.currency) {
                return Err("agreement currency does not match the subscription");
            }
            shared += 1;
        }
        entries.push(Entry {
            application: s.application.clone(),
            workspace: s.workspace.clone(),
            plan: s.plan.clone(),
            currency: s.currency.clone(),
            agreement: s.agreement.as_ref().map(|a| a.id.clone()),
        });
    }
    if shared != groups.values().map(|a| a.members.len()).sum::<usize>() {
        return Err("missing shared agreement member; check every application/workspace binding");
    }
    Ok(entries)
}

fn ledger(entries: &[Entry]) -> Result<Ledger<'_>, &'static str> {
    let mut seen = BTreeSet::new();
    let mut members = BTreeMap::new();
    let mut ledger = Ledger {
        invoices: BTreeMap::new(),
        configured: BTreeMap::new(),
        unpriced: 0,
        shared: 0,
        agreements: 0,
    };
    for s in entries {
        // Historical invoice identities outlive the catalog's current pricing rules.
        if s.application == "agreement"
            || !crate::apps::valid_key(&s.application)
            || !crate::apps::valid_key(&s.workspace)
            || !crate::apps::valid_key(&s.plan)
            || !seen.insert((&s.application, &s.workspace))
        {
            return Err("invalid or duplicate billing subscription");
        }
        let key = if let Some(id) = &s.agreement {
            if s.application == "figma" || !crate::apps::valid_key(id) || s.currency.is_none() {
                return Err("invalid shared billing subscription");
            }
            *members.entry(id).or_insert(0usize) += 1;
            ledger.shared += 1;
            ("agreement", id.as_str())
        } else {
            (s.application.as_str(), s.workspace.as_str())
        };
        let Some(currency) = s.currency.as_deref() else {
            ledger.unpriced += 1;
            continue;
        };
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("expected three-letter uppercase billing currency");
        }
        if ledger
            .invoices
            .insert(key, currency)
            .is_some_and(|c| c != currency)
        {
            return Err("inconsistent shared invoice currencies");
        }
    }
    if members.values().any(|count| *count < 2) {
        return Err("missing shared agreement member");
    }
    ledger.agreements = members.len();
    for &currency in ledger.invoices.values() {
        *ledger.configured.entry(currency).or_default() += 1;
    }
    Ok(ledger)
}

/// Private invoice identities for a declared interval, not proof of payment.
/// The checksum detects accidental edits, not an untrusted publisher.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    kind: String,
    version: u8,
    from: String,
    through: String,
    subscriptions: Vec<Entry>,
    sha256: String,
}

impl Snapshot {
    /// Record the exact complete months for which the caller verified the same
    /// billing arrangement. No vendor IDs, fees, users or rates are stored.
    pub fn capture(
        subscriptions: &[Subscription],
        today: Date,
        months: RangeInclusive<&str>,
    ) -> Result<Self, &'static str> {
        let (from, through) = months.into_inner();
        let mut snapshot = Self {
            kind: "billing_scope".into(),
            version: 1,
            from: from.to_owned(),
            through: through.to_owned(),
            subscriptions: entries(subscriptions)?,
            sha256: String::new(),
        };
        snapshot.checked(today)?;
        snapshot.sha256 = snapshot.checksum()?;
        Ok(snapshot)
    }

    fn checksum(&self) -> Result<String, &'static str> {
        let data = serde_json::to_vec(&(&self.from, &self.through, &self.subscriptions))
            .map_err(|_| "cannot encode billing scope")?;
        Ok(crate::hex_digest(Sha256::digest(data)))
    }

    fn checked(&self, today: Date) -> Result<(Date, Date, Ledger<'_>), &'static str> {
        let from = completed_month(&self.from, today)?;
        let through = completed_month(&self.through, today)?;
        if from > through {
            return Err("first invoice month must not follow the last");
        }
        let ledger = ledger(&self.subscriptions)?;
        if ledger.invoices.is_empty() {
            return Err("invoice coverage requires at least one priced subscription");
        }
        Ok((from, through, ledger))
    }
}

/// Counts for an interval during which the expected invoices did not change.
#[derive(Serialize)]
pub struct ScopePeriod {
    /// First included UTC month.
    pub from: String,
    /// Last included UTC month.
    pub through: String,
    /// Subscriptions excluded from monetary coverage.
    pub unpriced: usize,
    /// Number of subscriptions billed through shared invoices.
    pub shared_subscriptions: usize,
    /// Number of distinct shared invoices per month.
    pub agreements: usize,
}

/// Aggregate invoice reconciliation using the supplied billing history only.
#[derive(Serialize)]
pub struct HistoricalReconciliation {
    kind: &'static str,
    version: u8,
    /// Ordered billing intervals without identifying subscription keys.
    pub scopes: Vec<ScopePeriod>,
    /// Coverage for each month and only the currencies then in scope.
    pub months: BTreeMap<String, BTreeMap<String, Coverage>>,
    /// Confirmed totals and coverage across all supplied intervals.
    pub period: Period,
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
/// The CSV is limited to 64 MiB and the report to 100,000 month/currency groups.
pub fn reconcile(
    subscriptions: &[Subscription],
    input: impl Read,
    today: Date,
    months: Option<RangeInclusive<&str>>,
) -> Result<Reconciliation, &'static str> {
    let entries = entries(subscriptions)?;
    let ledger = ledger(&entries)?;
    let coverage = coverage(|_| Ok(&ledger), input, today, months.as_ref())?;
    Ok(Reconciliation {
        kind: "invoice_reconciliation",
        version: if months.is_some() {
            4
        } else if ledger.shared == 0 {
            2
        } else {
            3
        },
        unpriced: ledger.unpriced,
        shared_subscriptions: (ledger.shared > 0).then_some(ledger.shared),
        agreements: ledger.agreements,
        period: months.map(|range| summarize(&coverage, range)),
        months: coverage,
    })
}

/// Reconcile one invoice CSV using only trusted snapshots. They must exactly
/// tile the requested completed UTC months, with no gaps or overlaps.
/// Replay checks the saved bindings, not today's application or plan eligibility.
/// Check each snapshot's origin and effective dates independently.
/// The same CSV and report size limits apply as for [`reconcile`].
pub fn reconcile_history(
    snapshots: &[Snapshot],
    input: impl Read,
    today: Date,
    months: RangeInclusive<&str>,
) -> Result<HistoricalReconciliation, &'static str> {
    let mut ordered: Vec<_> = snapshots.iter().collect();
    ordered.sort_unstable_by_key(|s| &s.from);
    let mut scopes = Vec::new();
    let mut ledgers = BTreeMap::new();
    let mut expected = completed_month(months.start(), today)?;
    let last = completed_month(months.end(), today)?;
    for snapshot in ordered {
        if snapshot.kind != "billing_scope"
            || snapshot.version != 1
            || snapshot.sha256 != snapshot.checksum()?
        {
            return Err("invalid, modified or unsupported billing snapshot");
        }
        let (from, through, ledger) = snapshot.checked(today)?;
        if from != expected {
            return Err("billing snapshots must cover every requested month exactly once");
        }
        expected = next_month(through)?;
        scopes.push(ScopePeriod {
            from: snapshot.from.clone(),
            through: snapshot.through.clone(),
            unpriced: ledger.unpriced,
            shared_subscriptions: ledger.shared,
            agreements: ledger.agreements,
        });
        ledgers.insert(snapshot.from.as_str(), ledger);
    }
    if ledgers.is_empty() || expected != next_month(last)? {
        return Err("billing snapshots must cover every requested month exactly once");
    }
    let scope = |month: &str| {
        ledgers
            .range::<str, _>((Bound::Unbounded, Bound::Included(month)))
            .next_back()
            .map(|(_, l)| l)
            .ok_or("missing billing scope for invoice month")
    };
    let coverage = coverage(scope, input, today, Some(&months))?;
    Ok(HistoricalReconciliation {
        kind: "invoice_reconciliation",
        version: 5,
        scopes,
        period: summarize(&coverage, months),
        months: coverage,
    })
}

type Months = BTreeMap<String, BTreeMap<String, Coverage>>;

fn next_month(month: Date) -> Result<Date, &'static str> {
    month
        .checked_add(Span::new().months(1))
        .map_err(|_| "invalid invoice period")
}

fn coverage<'a>(
    scope: impl Fn(&str) -> Result<&'a Ledger<'a>, &'static str>,
    input: impl Read,
    today: Date,
    months: Option<&RangeInclusive<&str>>,
) -> Result<Months, &'static str> {
    let mut remaining = 100_000usize;
    let mut prepare = |ledger: &Ledger<'_>| -> Result<_, &'static str> {
        let configured = &ledger.configured;
        if configured.is_empty() {
            return Err("invoice coverage requires at least one priced subscription");
        }
        remaining = remaining
            .checked_sub(configured.len())
            .ok_or("invoice report exceeds 100000 month/currency groups; split the period")?;
        Ok(configured
            .iter()
            .map(|(&currency, &count)| {
                (
                    currency.to_owned(),
                    Coverage {
                        configured: count,
                        missing: count,
                        ..Coverage::default()
                    },
                )
            })
            .collect::<BTreeMap<_, _>>())
    };
    let mut results = Months::new();
    let mut csv = super::statement_csv(input);
    check_headers(&mut csv)?;
    if let Some(range) = months {
        let mut month = completed_month(range.start(), today)?;
        let last = completed_month(range.end(), today)?;
        if month > last {
            return Err("first invoice month must not follow the last");
        }
        loop {
            let key = format!("{:04}-{:02}", month.year(), month.month());
            let groups = prepare(scope(&key)?)?;
            results.insert(key, groups);
            if month == last {
                break;
            }
            month = next_month(month)?;
        }
    }
    let mut seen = BTreeSet::new();
    for row in csv.deserialize::<Invoice>() {
        let row = row.map_err(|_| "invalid invoice CSV; check columns and amounts")?;
        let start = completed_month(&row.month, today)?;
        if months.is_some_and(|range| !range.contains(&row.month.as_str())) {
            return Err("invoice month outside the requested period");
        }
        let ledger = scope(&row.month)?;
        let key = (row.application.as_str(), row.workspace.as_str());
        if ledger.invoices.get(&key).copied() != Some(row.currency.as_str()) {
            return Err("invoice subscription or currency does not match configured pricing");
        }
        if !seen.insert((row.application, row.workspace, start)) {
            return Err("use one complete invoice per subscription and month");
        }
        let groups = match results.entry(row.month) {
            btree_map::Entry::Occupied(entry) => entry.into_mut(),
            btree_map::Entry::Vacant(entry) => entry.insert(prepare(ledger)?),
        };
        let group = groups
            .get_mut(&row.currency)
            .ok_or("missing invoice currency group")?;
        group.missing -= 1;
        if row.confirmed {
            group.confirmed += 1;
            group.add_confirmed(row.baseline_cents.into(), row.paid_cents.into());
        } else {
            group.pending += 1;
        }
    }
    if results.is_empty() {
        return Err("invoice CSV contains no entries");
    }
    Ok(results)
}

fn summarize(coverage: &Months, range: RangeInclusive<&str>) -> Period {
    let mut currencies = BTreeMap::<String, Coverage>::new();
    for groups in coverage.values() {
        for (currency, group) in groups {
            let total = currencies.entry(currency.to_owned()).or_default();
            total.configured += group.configured;
            total.confirmed += group.confirmed;
            total.pending += group.pending;
            total.missing += group.missing;
            if let Some(sums) = &group.amounts {
                total.add_confirmed(sums.baseline_cents, sums.paid_cents);
            }
        }
    }
    let (from, through) = range.into_inner();
    Period {
        from: from.to_owned(),
        through: through.to_owned(),
        currencies,
    }
}
