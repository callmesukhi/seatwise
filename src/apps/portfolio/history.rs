//! Read saved aggregate reports without access to profiles or current prices.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use super::{
    ApplicationOverview, Costs, Prepaid, Projection, Summary, Totals,
    document::{Document, SUMMARY_LIMIT, VERSION},
    totals::{INVALID, totals},
};
use crate::apps::{collector::Scope, find, valid_key};
use crate::people::parse_export_date;

// Derived structs also accept positional arrays, and maps keep the last value
// for a repeated key. Check the original JSON before either can hide a record.
struct Layout;

impl<'de> DeserializeSeed<'de> for Layout {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Layout {
    type Value = ();

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("named summary fields")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate summary field"));
            }
            map.next_value_seed(Layout)?;
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        // Only agreement members and pooled tier keys are arrays in v1-v5.
        while seq.next_element::<String>()?.is_some() {}
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    // Large integer tokens are decoded as floats by deserialize_any. The
    // typed pass below parses the original bytes directly as i128/u128.
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
}

/// Aggregate audit history for a fixed set of application/workspace pairs.
/// These are private estimates, not evidence of actual payments. Validate
/// provenance independently: reconciled totals cannot authenticate the files.
pub struct History {
    today: Date,
    scope: BTreeSet<(String, String)>,
    pub(crate) series: BTreeMap<Date, Document<String>>,
}

/// Subscription membership compared with a trusted aggregate, not a comparison
/// of vendor accounts, policies, assignments or license counts.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ScopeChange {
    /// Application/workspace pairs in history but not in the current profiles.
    pub missing: usize,
    /// Application/workspace pairs in the current profiles but not in history.
    pub unexpected: usize,
}

impl ScopeChange {
    /// True only when both sets of subscriptions match exactly.
    pub fn matches(&self) -> bool {
        self.missing == 0 && self.unexpected == 0
    }
}

pub(crate) struct ScheduleGuard {
    pub(crate) scope: ScopeChange,
    counts: Option<BTreeMap<(String, String), [usize; 3]>>,
}

impl ScheduleGuard {
    pub(crate) fn count_mismatch(&self, s: &Summary) -> bool {
        self.counts_differ(
            &s.application,
            &s.workspace,
            [s.audited, s.excluded, s.quarantined],
        )
    }

    pub(crate) fn counts_differ(
        &self,
        application: &str,
        workspace: &str,
        actual: [usize; 3],
    ) -> bool {
        self.counts.as_ref().is_some_and(|counts| {
            counts.get(&(application.to_owned(), workspace.to_owned())) != Some(&actual)
        })
    }
}

impl History {
    /// Start an empty comparison using the actual UTC day as the latest allowed date.
    pub fn new(today: Date) -> Self {
        Self {
            today,
            scope: BTreeSet::new(),
            series: BTreeMap::new(),
        }
    }

    /// Add one `audit --all` summary (v1-v5, at most 16 MiB), in any order.
    /// Recheck totals and subscription scope. Duplicate run dates, detailed
    /// reports or other invalid inputs leave the existing comparison unchanged.
    pub fn add(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() > SUMMARY_LIMIT {
            return Err("portfolio summary exceeds 16 MiB");
        }
        serde_json::Deserializer::from_slice(bytes)
            .deserialize_map(Layout)
            .map_err(|_| INVALID)?;
        let mut p: Document<String> = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        let date = parse_export_date(&p.run_date)?;
        if !(1..=VERSION).contains(&p.version)
            || p.kind != "portfolio"
            || p.detail_level != "summary"
            || p.reports.is_empty()
            || date > self.today
        {
            return Err(INVALID);
        }
        let computed = totals(p.reports.values().map(|entry| &entry.summary), p.version)?;
        if p.version == 1 {
            // Legacy portfolios kept these scenarios only in each subscription.
            for (code, old) in &mut p.totals.currencies {
                if old.prepaid.is_some() || old.growth.is_some() {
                    return Err(INVALID);
                }
                let current = computed.currencies.get(code).ok_or(INVALID)?;
                old.prepaid = current.prepaid;
                old.growth = current.growth;
            }
        }
        if p.totals != computed {
            return Err(INVALID);
        }
        let mut subscriptions = BTreeSet::new();
        for (key, e) in &p.reports {
            let s = &e.summary;
            if let Some(share) = &s.agreement {
                let deadline = share
                    .terms
                    .renewal
                    .as_ref()
                    .map(|r| r.deadline())
                    .transpose()?;
                if e.notice_deadline != deadline.map(|d| d.to_string()) {
                    return Err(INVALID);
                }
            }
            if !valid_key(key)
                || e.version != 1
                || e.detail_level != "summary"
                || e.records.is_some()
                || e.review_id.is_some()
                || !valid_key(&s.workspace)
                || find(&s.application).is_none()
                || parse_export_date(&s.as_of)? > date
                || e.notice_deadline
                    .as_deref()
                    .is_some_and(|d| parse_export_date(d).is_err())
                || !subscriptions.insert((s.application.clone(), s.workspace.clone()))
            {
                return Err(INVALID);
            }
        }
        if (!self.scope.is_empty() && self.scope != subscriptions)
            || self.series.contains_key(&date)
        {
            return Err("compare the same portfolio with one report per run date");
        }
        self.scope = subscriptions;
        self.series.insert(date, p);
        Ok(())
    }

    /// Compare all current application/workspace pairs with this history before
    /// scheduling. Local filenames may change. A trusted reference is required;
    /// profile account IDs are not in summaries and must be verified separately.
    pub fn compare_scope<'a>(
        &self,
        profiles: impl IntoIterator<Item = Scope<'a>>,
    ) -> Result<ScopeChange, &'static str> {
        if self.scope.is_empty() {
            return Err("load a trusted portfolio summary before comparing subscriptions");
        }
        let mut current = BTreeSet::new();
        for scope in profiles {
            scope.validate()?;
            if !current.insert((scope.application.to_owned(), scope.workspace.to_owned())) {
                return Err("duplicate subscription in current profiles");
            }
        }
        Ok(ScopeChange {
            missing: self.scope.difference(&current).count(),
            unexpected: current.difference(&self.scope).count(),
        })
    }

    pub(crate) fn guard<'a>(
        &self,
        today: Date,
        profiles: impl IntoIterator<Item = Scope<'a>>,
        expect_counts: bool,
    ) -> Result<ScheduleGuard, &'static str> {
        let scope = self.compare_scope(profiles)?;
        let (date, latest) = self.series.last_key_value().ok_or(INVALID)?;
        if *date > today {
            return Err("expected a portfolio reference no later than the run date");
        }
        let counts = expect_counts.then(|| {
            latest
                .reports
                .values()
                .map(|entry| {
                    let s = &entry.summary;
                    (
                        (s.application.clone(), s.workspace.clone()),
                        [s.audited, s.excluded, s.quarantined],
                    )
                })
                .collect()
        });
        Ok(ScheduleGuard { scope, counts })
    }

    /// Reconciled totals in ascending UTC run-date order.
    pub fn runs(&self) -> impl DoubleEndedIterator<Item = (Date, &Totals)> {
        self.series.iter().map(|(&date, p)| (date, &p.totals))
    }

    /// Group one saved run using only its recorded subscription and pricing evidence.
    pub fn by_application(&self, date: Date) -> Result<ApplicationOverview<'_>, &'static str> {
        self.series
            .get(&date)
            .ok_or("no portfolio for that run date")?
            .by_application()
    }

    /// Compare saved forecasts by application and currency without exposing local keys.
    /// A subscription moving onto or off a multi-application invoice changes
    /// coverage in both subtotals, even if portfolio pricing is still comparable.
    /// Stock is compared separately, by workspace and finite tier, not currency.
    pub fn application_history(&self) -> Result<ApplicationHistory<'_>, &'static str> {
        let mut runs = BTreeMap::new();
        for p in self.series.values() {
            runs.insert(p.run_date.as_str(), p.by_application()?);
        }
        let reports = self.series.values();
        let trends = reports
            .clone()
            .zip(reports.skip(1))
            .map(|(a, b)| {
                ApplicationTrend::between(
                    a,
                    b,
                    &runs[a.run_date.as_str()],
                    &runs[b.run_date.as_str()],
                )
            })
            .collect();
        Ok(ApplicationHistory { runs, trends })
    }

    /// Compare consecutive supplied runs, oldest pair first. No interpolation,
    /// currency conversion or attribution to specific people or actions.
    pub fn trends(&self) -> impl Iterator<Item = Trend> {
        let runs = self.series.values();
        runs.clone()
            .zip(runs.skip(1))
            .map(|(a, b)| Trend::between(a, b))
    }

    /// Saved local keys and aggregate estimates for one run, or `None` if absent.
    /// Use application and workspace together across runs: local keys can change.
    pub fn subscriptions(&self, date: Date) -> Option<impl Iterator<Item = (&str, &Summary)>> {
        Some(
            self.series
                .get(&date)?
                .reports
                .iter()
                .map(|(key, e)| (key.as_str(), &e.summary)),
        )
    }
}

/// Later minus earlier, for two saved reports with identical subscription scope.
/// A different policy, roster or contract can change an estimate without any
/// change in access or actual expenditure.
#[derive(Debug, Serialize)]
pub struct Trend {
    /// Earlier UTC run date.
    pub from: String,
    /// Later UTC run date.
    pub to: String,
    /// Difference in audited assignments, not unique people.
    pub audited_delta: i128,
    /// Difference in proposed movements, not completed changes.
    pub proposals_delta: i128,
    /// Difference in assignments needing review.
    pub reviews_delta: i128,
    /// Subscriptions with the same inventory date on both runs.
    pub unchanged_dates: usize,
    /// Subscriptions with an earlier inventory date on the later run.
    pub older_dates: usize,
    /// One entry per currency priced on either run. `None` means that the
    /// application/workspace pairs priced in this currency changed.
    pub currencies: BTreeMap<String, Option<CostChange>>,
}

/// Differences between two forecasts in hundredths of one currency.
/// A positive spend delta means higher cost. These are not realized savings.
#[derive(Debug, Serialize)]
pub struct CostChange {
    /// Number of subscriptions priced on both runs.
    pub subscriptions: usize,
    /// Change in current monthly cost, including shared charges once.
    pub current_monthly_cents: i128,
    /// Change in next month's estimated reduction.
    pub next_month_savings_cents: i128,
    /// Change in the annual renewal opportunity.
    pub renewal_annual_savings_cents: i128,
}

/// Saved application summaries and like-for-like comparisons in chronological order.
#[derive(Debug, Serialize)]
pub struct ApplicationHistory<'a> {
    /// Grouped forecasts keyed by UTC run date, not inventory date.
    pub runs: BTreeMap<&'a str, ApplicationOverview<'a>>,
    /// Adjacent pairs only. A single run has no differences.
    pub trends: Vec<ApplicationTrend<'a>>,
}

/// Changes in application forecasts, not observed payments or entitlement changes.
#[derive(Debug, Serialize)]
pub struct ApplicationTrend<'a> {
    /// Earlier UTC run date.
    pub from: &'a str,
    /// Later UTC run date.
    pub to: &'a str,
    /// Assignment and separately attributable price changes by catalog key.
    pub applications: BTreeMap<&'a str, ApplicationChange>,
    /// Multi-application invoices only. `None` means priced membership changed.
    pub cross_application: BTreeMap<String, Option<CostChange>>,
}

/// Later minus earlier for a single application, across all its workspaces.
#[derive(Debug, Default, Serialize)]
pub struct ApplicationChange {
    /// Change in accepted assignments including excluded guests.
    pub assigned_delta: i128,
    /// Change in proposals, not completed actions.
    pub proposals_delta: i128,
    /// Change in assignments needing investigation.
    pub reviews_delta: i128,
    /// Subscriptions with the same inventory date on both runs.
    pub unchanged_dates: usize,
    /// Subscriptions whose inventory date went backwards.
    pub older_dates: usize,
    /// Gross capacity differences, if the same nonempty set of workspace/tier
    /// pairs had finite prepaid inventory in both runs.
    pub prepaid: Option<PrepaidChange>,
    /// Attributable costs only. `None` means priced membership changed.
    pub currencies: BTreeMap<String, Option<CostChange>>,
}

/// Changes in finite seat counts, later minus earlier. These are not payments.
#[derive(Debug, Serialize)]
pub struct PrepaidChange {
    /// Subscriptions with comparable stock, not a delta.
    pub subscriptions: usize,
    /// Change in purchased seats.
    pub purchased: i128,
    /// Change in unused seats before proposals.
    pub unused_now: i128,
    /// Change in seats that proposals could free.
    pub reclaimable: i128,
    /// Change in existing spares that proposals would consume.
    pub spares_used: i128,
    /// Change in unused stock after proposals.
    pub reusable_after: i128,
    /// Change in additional seats needed beyond purchased stock.
    pub additional_needed: i128,
}

impl PrepaidChange {
    fn between(old: Prepaid, new: Prepaid) -> Self {
        // The 16 MiB input limit bounds sums of validated u32 and usize counts.
        Self {
            subscriptions: new.subscriptions,
            purchased: new.purchased as i128 - old.purchased as i128,
            unused_now: new.unused_now as i128 - old.unused_now as i128,
            reclaimable: new.reclaimable as i128 - old.reclaimable as i128,
            spares_used: new.spares_used as i128 - old.spares_used as i128,
            reusable_after: new.reusable_after as i128 - old.reusable_after as i128,
            additional_needed: new.additional_needed as i128 - old.additional_needed as i128,
        }
    }
}

impl Document<String> {
    fn paired<'a>(&'a self, later: &'a Self) -> impl Iterator<Item = (&'a Summary, &'a Summary)> {
        // History::add guarantees identical scopes, even if profile keys changed.
        let before: BTreeMap<_, _> = self
            .reports
            .values()
            .map(|entry| {
                let s = &entry.summary;
                ((&s.application, &s.workspace), s)
            })
            .collect();
        later.reports.values().map(move |entry| {
            let new = &entry.summary;
            (before[&(&new.application, &new.workspace)], new)
        })
    }

    fn priced_projection<'a>(&self, summary: &'a Summary) -> Option<&'a Projection> {
        if let Some(share) = &summary.agreement {
            self.totals.agreements[&share.terms.id].billing.as_ref()?;
            return share.before_agreement.as_ref();
        }
        summary.billing.as_ref()
    }

    fn priced_currency<'a>(&self, summary: &'a Summary) -> Option<&'a str> {
        Some(&self.priced_projection(summary)?.currency)
    }

    fn prepaid_tiers<'a>(&self, summary: &'a Summary) -> impl Iterator<Item = &'a String> {
        self.priced_projection(summary)
            .into_iter()
            .flat_map(|bill| &bill.inventory)
            .filter_map(|(tier, stock)| stock.purchased.map(|_| tier))
    }
}

// Any currency whose priced members changed is already marked incomparable.
fn compare_costs(
    changes: &mut BTreeMap<String, Option<CostChange>>,
    before: &BTreeMap<String, Costs>,
    after: &BTreeMap<String, Costs>,
) {
    for (code, current) in after {
        if changes.contains_key(code) {
            continue;
        }
        let previous = &before[code];
        changes.insert(
            code.clone(),
            Some(CostChange {
                subscriptions: current.subscriptions,
                current_monthly_cents: current.current_monthly_cents
                    - previous.current_monthly_cents,
                next_month_savings_cents: current.next_month_savings_cents
                    - previous.next_month_savings_cents,
                renewal_annual_savings_cents: current.renewal_annual_savings_cents
                    - previous.renewal_annual_savings_cents,
            }),
        );
    }
}

impl<'a> ApplicationTrend<'a> {
    fn between(
        a: &'a Document<String>,
        b: &'a Document<String>,
        before: &ApplicationOverview<'a>,
        after: &ApplicationOverview<'a>,
    ) -> Self {
        let mut applications = BTreeMap::new();
        let mut cross_application = BTreeMap::new();
        let mut changed_stock = BTreeSet::new();
        for (old, new) in a.paired(b) {
            let change = applications
                .entry(new.application.as_str())
                .or_insert_with(ApplicationChange::default);
            change.unchanged_dates += usize::from(new.as_of == old.as_of);
            change.older_dates += usize::from(new.as_of < old.as_of);
            if !a.prepaid_tiers(old).eq(b.prepaid_tiers(new)) {
                changed_stock.insert(new.application.as_str());
            }
            let previous = a
                .priced_currency(old)
                .map(|code| (code, old.priced_across_applications()));
            let current = b
                .priced_currency(new)
                .map(|code| (code, new.priced_across_applications()));
            if previous != current {
                for (code, shared) in previous.into_iter().chain(current) {
                    let bucket = if shared {
                        &mut cross_application
                    } else {
                        &mut change.currencies
                    };
                    bucket.insert(code.to_owned(), None);
                }
            }
        }
        for (&key, change) in &mut applications {
            let old = &before.applications[key];
            let new = &after.applications[key];
            change.assigned_delta = new.assigned as i128 - old.assigned as i128;
            change.proposals_delta = new.changes as i128 - old.changes as i128;
            change.reviews_delta = new.reviews as i128 - old.reviews as i128;
            if !changed_stock.contains(key) {
                change.prepaid = old
                    .prepaid
                    .zip(new.prepaid)
                    .map(|(a, b)| PrepaidChange::between(a, b));
            }
            compare_costs(&mut change.currencies, &old.currencies, &new.currencies);
        }
        compare_costs(
            &mut cross_application,
            &before.cross_application,
            &after.cross_application,
        );
        Self {
            from: &a.run_date,
            to: &b.run_date,
            applications,
            cross_application,
        }
    }
}

impl Trend {
    fn between(a: &Document<String>, b: &Document<String>) -> Self {
        let mut unchanged_dates = 0;
        let mut older_dates = 0;
        let mut currencies = BTreeMap::new();
        for (old, new) in a.paired(b) {
            unchanged_dates += usize::from(new.as_of == old.as_of);
            older_dates += usize::from(new.as_of < old.as_of);
            let previous = a.priced_currency(old);
            let current = b.priced_currency(new);
            if previous != current {
                for code in previous.into_iter().chain(current) {
                    currencies.insert(code.to_owned(), None);
                }
            }
        }
        compare_costs(&mut currencies, &a.totals.currencies, &b.totals.currencies);
        Self {
            from: a.run_date.clone(),
            to: b.run_date.clone(),
            audited_delta: b.totals.audited as i128 - a.totals.audited as i128,
            proposals_delta: b.totals.changes as i128 - a.totals.changes as i128,
            reviews_delta: b.totals.reviews as i128 - a.totals.reviews as i128,
            unchanged_dates,
            older_dates,
            currencies,
        }
    }
}
