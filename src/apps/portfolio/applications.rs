//! Group decisions by catalog entry without allocating shared invoice costs.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{
    Costs, Portfolio, Prepaid, Summary, Totals, document::Document, report_versions, totals,
    totals::INVALID,
};

/// One row per application. No profile, agreement, workspace or person identifiers.
#[derive(Debug, Serialize)]
pub struct ApplicationOverview<'a> {
    /// Catalog keys, including one combined `custom` entry.
    pub applications: BTreeMap<&'a str, ApplicationSummary<'a>>,
    /// Priced invoices spanning several catalog entries, not split between them.
    pub cross_application: BTreeMap<String, Costs>,
    /// Priced portfolio totals, already including cross-application invoices.
    pub currencies: &'a BTreeMap<String, Costs>,
    /// Subscriptions excluded from all financial totals.
    pub without_estimate: usize,
}

/// Counts describe assignments, not distinct people. Costs are forecasts, not paid invoices.
#[derive(Debug, Default, Serialize)]
pub struct ApplicationSummary<'a> {
    /// Subscriptions included, including those without prices.
    pub subscriptions: usize,
    /// Earliest UTC inventory date among these subscriptions.
    pub oldest_inventory: &'a str,
    /// Latest UTC inventory date among these subscriptions.
    pub newest_inventory: &'a str,
    /// Accepted assignments including excluded Figma guests, never quarantined rows.
    pub assigned: usize,
    /// Assignments evaluated by policy.
    pub audited: usize,
    /// Proposed movements in this scenario.
    pub changes: usize,
    /// Cases needing manual investigation.
    pub reviews: usize,
    /// Retained assignments, including proposals held unchanged.
    pub keeps: usize,
    /// Accepted assignments outside the audit.
    pub excluded: usize,
    /// Rejected inventory rows.
    pub quarantined: usize,
    /// Subscriptions with known activity coverage gaps.
    pub activity_gaps: usize,
    /// Subscriptions excluded from portfolio costs.
    pub without_estimate: usize,
    /// Subscriptions priced only in the cross-application subtotal.
    pub priced_across_applications: usize,
    /// Gross finite prepaid stock across priced subscriptions, including shared invoices.
    pub prepaid: Option<Prepaid>,
    /// Standalone and single-application invoice costs only, by currency.
    pub currencies: BTreeMap<String, Costs>,
}

impl Portfolio {
    /// Group an audit or selection by application, rechecking the combined estimates.
    pub fn by_application(&self) -> Result<ApplicationOverview<'_>, &'static str> {
        let (version, _) = report_versions(self.subscriptions.iter());
        if self.subscriptions.is_empty()
            || self.subscriptions.iter().any(|s| {
                crate::apps::find(&s.application).is_none()
                    || crate::people::parse_export_date(&s.as_of).is_err()
            })
            || totals(self.subscriptions.iter(), version)? != self.totals
        {
            return Err(INVALID);
        }
        overview(self.subscriptions.iter(), &self.totals)
    }
}

impl<Level> Document<Level> {
    pub(crate) fn by_application(&self) -> Result<ApplicationOverview<'_>, &'static str> {
        overview(self.reports.values().map(|e| &e.summary), &self.totals)
    }
}

impl Summary {
    pub(super) fn priced_across_applications(&self) -> bool {
        self.agreement.as_ref().is_some_and(|share| {
            share.terms.members.iter().any(|member| {
                member
                    .split_once('/')
                    .is_some_and(|(key, _)| key != self.application)
            })
        })
    }
}

// Inputs have already passed portfolio-wide membership, count and pricing checks.
pub(crate) fn overview<'a>(
    rows: impl Iterator<Item = &'a Summary>,
    totals: &'a Totals,
) -> Result<ApplicationOverview<'a>, &'static str> {
    let mut applications = BTreeMap::new();
    let mut cross_application = BTreeMap::new();
    let mut counted = BTreeSet::new();
    for s in rows {
        let date = s.as_of.as_str();
        let app = applications
            .entry(s.application.as_str())
            .or_insert_with(|| ApplicationSummary {
                oldest_inventory: date,
                newest_inventory: date,
                ..ApplicationSummary::default()
            });
        app.subscriptions += 1;
        app.oldest_inventory = app.oldest_inventory.min(date);
        app.newest_inventory = app.newest_inventory.max(date);
        app.audited += s.audited;
        app.excluded += s.excluded;
        app.assigned = app.audited.checked_add(app.excluded).ok_or(INVALID)?;
        app.changes += s.changes;
        app.reviews += s.reviews;
        app.keeps += s.keeps;
        app.quarantined += s.quarantined;
        app.activity_gaps += usize::from(s.activity_gaps);
        let bill = if let Some(bill) = &s.billing {
            app.currencies
                .entry(bill.currency.clone())
                .or_default()
                .standalone(bill);
            bill
        } else if let Some(share) = &s.agreement {
            let group = totals.agreements.get(&share.terms.id).ok_or(INVALID)?;
            let Some(estimate) = &group.billing else {
                app.without_estimate += 1;
                continue;
            };
            let costs = if s.priced_across_applications() {
                app.priced_across_applications += 1;
                &mut cross_application
            } else {
                &mut app.currencies
            };
            let currency = costs.entry(group.currency.clone()).or_default();
            if counted.insert(&share.terms.id) {
                currency.shared(estimate, group.subscriptions);
            }
            let bill = share.before_agreement.as_ref().ok_or(INVALID)?;
            currency.include_stock(bill);
            bill
        } else {
            app.without_estimate += 1;
            continue;
        };
        if bill.inventory.values().any(|s| s.purchased.is_some()) {
            app.prepaid.get_or_insert_default().include(bill);
        }
    }
    Ok(ApplicationOverview {
        applications,
        cross_application,
        currencies: &totals.currencies,
        without_estimate: totals.without_estimate,
    })
}
