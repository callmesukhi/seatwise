//! Current calendar deadlines, historical estimates and reviewed renewal forecasts.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Costs, History, Summary, document::Document, totals, workspace::Bindings};
use crate::people::parse_export_date;

/// One contractual notice date, not evidence of a renewal or cancellation.
#[derive(Debug, Serialize)]
pub struct Notice {
    /// Local profile key or `agreement/ID` for a shared subscription.
    pub profile: String,
    /// Catalog key or `agreement`.
    pub application: String,
    /// Subscription workspace or agreement ID.
    pub workspace: String,
    /// Contractual renewal date.
    pub renewal: String,
    /// Last day to give notice.
    pub notice_deadline: String,
    /// Signed calendar days until the deadline. Negative means overdue.
    pub days_remaining: i32,
}

/// Aggregate renewal report, serialized in the CLI's `renewal_notices` format.
#[derive(Debug, Serialize)]
pub struct Notices {
    kind: &'static str,
    version: u8,
    /// UTC day used to evaluate deadlines.
    pub as_of: String,
    /// Inclusive lookahead, or no upper bound.
    pub within_days: Option<u16>,
    /// Profiles checked, including every member of each agreement.
    pub profiles: usize,
    /// Matching notices in deadline order, one per contract.
    pub notices: Vec<Notice>,
    /// Profile or agreement keys without terms, regardless of lookahead.
    pub missing: Vec<String>,
    /// Private digest of the reviewed scope, renewal terms and window, if requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_pin: Option<String>,
    /// `Some(true)` for a matched expectation, `Some(false)` for capture only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_checked: Option<bool>,
}

/// Non-overlapping estimates for a saved audit or accepted-only forecast, not confirmed savings.
#[derive(Debug, Serialize)]
pub struct RenewalOutlook<'a> {
    kind: &'static str,
    version: u8,
    /// UTC date of the original audit for history, or the recheck for accepted decisions.
    pub run_date: &'a str,
    /// Inclusive number of calendar days after the run date.
    pub within_days: u16,
    /// Notice due on the run date through the last day of the window.
    pub in_window: NoticeBand<'a>,
    /// Notice already past on the run date. Renewal is not inferred.
    pub overdue: NoticeBand<'a>,
    /// Notice due beyond the window.
    pub later: NoticeBand<'a>,
    /// No recorded notice deadline.
    pub undated: NoticeBand<'a>,
}

/// Aggregate coverage and costs for one set of notice deadlines.
#[derive(Debug, Serialize)]
pub struct NoticeBand<'a> {
    /// Standalone subscriptions plus distinct shared agreements, priced or not.
    pub contracts: usize,
    /// Profiles represented, counting every shared member in the report.
    pub subscriptions: usize,
    /// Catalog keys, without local subscription or agreement names.
    pub applications: BTreeSet<&'a str>,
    /// First recorded deadline, absent for an empty band or unknown terms.
    pub first_deadline: Option<&'a str>,
    /// Earliest inventory date in this band.
    pub oldest_inventory: Option<&'a str>,
    /// Subscriptions excluded from all prices.
    pub without_estimate: usize,
    /// Each priced invoice counted once, including all its members' stock.
    pub currencies: BTreeMap<String, Costs>,
}

type Forecast<'a> = (&'a Summary, Option<&'a str>);

impl<'a> NoticeBand<'a> {
    fn from_entries(entries: &[Forecast<'a>], version: u8) -> Result<Self, &'static str> {
        let summaries = entries.iter().map(|&(s, _)| s);
        let totals = totals(summaries.clone(), version)?;
        Ok(Self {
            contracts: summaries.clone().filter(|s| s.agreement.is_none()).count()
                + totals.agreements.len(),
            subscriptions: entries.len(),
            applications: summaries.clone().map(|s| s.application.as_str()).collect(),
            first_deadline: entries.iter().filter_map(|&(_, deadline)| deadline).min(),
            oldest_inventory: summaries.map(|s| s.as_of.as_str()).min(),
            without_estimate: totals.without_estimate,
            currencies: totals.currencies,
        })
    }
}

impl History {
    /// Partition one validated summary by notice deadline relative to its UTC run
    /// date. Zero includes only that day in the window. No current terms are read.
    pub fn renewal_outlook(
        &self,
        date: Date,
        within_days: u16,
    ) -> Result<RenewalOutlook<'_>, &'static str> {
        let p = self
            .series
            .get(&date)
            .ok_or("no portfolio for that run date")?;
        RenewalOutlook::group(
            "renewal_outlook",
            &p.run_date,
            within_days,
            p.version,
            p.reports
                .values()
                .map(|e| (&e.summary, e.notice_deadline.as_deref())),
        )
    }
}

/// Fresh, accepted-only estimates for every subscription in a rechecked decision sheet.
/// The underlying subscription and agreement identifiers are private.
pub struct DecisionForecast(pub(super) Document<&'static str>);

impl DecisionForecast {
    /// Group repriced invoices relative to the UTC recheck date, not the proposal date.
    pub fn renewal_outlook(&self, within_days: u16) -> Result<RenewalOutlook<'_>, &'static str> {
        RenewalOutlook::accepted(
            &self.0.run_date,
            within_days,
            self.0
                .reports
                .values()
                .map(|e| (&e.summary, e.notice_deadline.as_deref())),
        )
    }
}

impl<'a> RenewalOutlook<'a> {
    pub(crate) fn accepted(
        run_date: &'a str,
        within_days: u16,
        entries: impl Iterator<Item = Forecast<'a>> + Clone,
    ) -> Result<Self, &'static str> {
        let (version, _) = super::report_versions(entries.clone().map(|(s, _)| s));
        // Check the complete invoice scope before grouping, including unchanged members.
        totals(entries.clone().map(|(s, _)| s), version)?;
        Self::group(
            "accepted_renewal_outlook",
            run_date,
            within_days,
            version,
            entries,
        )
    }

    fn group(
        kind: &'static str,
        run_date: &'a str,
        within_days: u16,
        version: u8,
        entries: impl Iterator<Item = Forecast<'a>>,
    ) -> Result<Self, &'static str> {
        let date = parse_export_date(run_date)?;
        let mut in_window = Vec::new();
        let mut overdue = Vec::new();
        let mut later = Vec::new();
        let mut undated = Vec::new();
        // History and decision rechecks verify the same deadline for every shared member.
        for entry in entries {
            let Some(deadline) = entry.1 else {
                undated.push(entry);
                continue;
            };
            let days = (parse_export_date(deadline)? - date).get_days();
            if days < 0 {
                overdue.push(entry);
            } else if days <= i32::from(within_days) {
                in_window.push(entry);
            } else {
                later.push(entry);
            }
        }
        Ok(RenewalOutlook {
            kind,
            version: 1,
            run_date,
            within_days,
            in_window: NoticeBand::from_entries(&in_window, version)?,
            overdue: NoticeBand::from_entries(&overdue, version)?,
            later: NoticeBand::from_entries(&later, version)?,
            undated: NoticeBand::from_entries(&undated, version)?,
        })
    }
}

impl Notices {
    pub(crate) fn with_pin(
        profiles: &Bindings,
        today: Date,
        within: u16,
        expected: Option<&str>,
    ) -> Result<Self, &'static str> {
        if profiles.is_empty() {
            return Err("no application profiles to check for renewals");
        }
        if expected
            .is_some_and(|pin| pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("provide the full reviewed SHA-256 notice pin");
        }
        // Bind all members before deduplication or date filtering. Neither today's
        // date nor routine inventory deliveries should move the baseline.
        let subscriptions: Vec<_> = profiles
            .iter()
            .map(|(key, (p, shared))| {
                let renewal = shared.as_ref().map_or(&p.renewal, |terms| &terms.renewal);
                (
                    key,
                    &p.application,
                    &p.workspace,
                    &p.account,
                    p.declared_plan(None),
                    &p.config,
                    &p.agreement,
                    renewal.as_ref().map(|r| (&r.date, r.notice_days)),
                )
            })
            .collect();
        let bytes = serde_json::to_vec(&("seatwise-renewal-notices-v1", within, subscriptions))
            .map_err(|_| "cannot encode renewal settings")?;
        let pin = crate::hex_digest(Sha256::digest(bytes));
        if expected.is_some_and(|value| !pin.eq_ignore_ascii_case(value)) {
            return Err(
                "renewal settings changed; check subscriptions, agreements, notice terms and window",
            );
        }
        let mut report = Self::from_profiles(profiles, today, Some(within))?;
        report.version = 3;
        report.notice_pin = Some(pin);
        report.notice_checked = Some(expected.is_some());
        Ok(report)
    }

    pub(crate) fn from_profiles(
        profiles: &Bindings,
        today: Date,
        within: Option<u16>,
    ) -> Result<Self, &'static str> {
        let mut notices = Vec::new();
        let mut missing = Vec::new();
        let mut agreements = BTreeSet::new();
        for (key, (p, shared)) in profiles {
            let (profile, application, workspace, renewal) = if let Some(terms) = shared {
                if !agreements.insert(&terms.id) {
                    continue;
                }
                (
                    format!("agreement/{}", terms.id),
                    "agreement".to_owned(),
                    terms.id.clone(),
                    &terms.renewal,
                )
            } else {
                (
                    key.clone(),
                    p.application.clone(),
                    p.workspace.clone(),
                    &p.renewal,
                )
            };
            let Some(r) = renewal else {
                missing.push(profile);
                continue;
            };
            let deadline = r.deadline()?;
            let days_remaining = (deadline - today).get_days();
            if within.is_some_and(|n| days_remaining > i32::from(n)) {
                continue;
            }
            notices.push(Notice {
                profile,
                application,
                workspace,
                renewal: r.date.clone(),
                notice_deadline: deadline.to_string(),
                days_remaining,
            });
        }
        notices.sort_by_key(|n| n.days_remaining);
        Ok(Self {
            kind: "renewal_notices",
            version: if agreements.is_empty() { 1 } else { 2 },
            as_of: today.to_string(),
            within_days: within,
            profiles: profiles.len(),
            notices,
            missing,
            notice_pin: None,
            notice_checked: None,
        })
    }
}
