//! Current calendar deadlines and separate, historical notice-window estimates.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;

use super::{Costs, History, document::Entry, totals, workspace::Bindings};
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
}

/// Non-overlapping estimates at the time of a saved audit, not confirmed savings.
#[derive(Debug, Serialize)]
pub struct RenewalOutlook<'a> {
    kind: &'static str,
    version: u8,
    /// UTC run date, not the date the report was opened.
    pub run_date: &'a str,
    /// Inclusive number of calendar days after the run date.
    pub within_days: u16,
    /// Notice due on the run date through the last day of the window.
    pub in_window: NoticeBand<'a>,
    /// Notice already past at audit time. Renewal is not inferred.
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

impl<'a> NoticeBand<'a> {
    fn from_entries(entries: &[&'a Entry<String>], version: u8) -> Result<Self, &'static str> {
        // History::add checks every member against the same agreement deadline,
        // so partitioning cannot split a shared invoice across bands.
        let summaries = entries.iter().map(|e| &e.summary);
        let totals = totals(summaries.clone(), version)?;
        Ok(Self {
            contracts: summaries.clone().filter(|s| s.agreement.is_none()).count()
                + totals.agreements.len(),
            subscriptions: entries.len(),
            applications: summaries.clone().map(|s| s.application.as_str()).collect(),
            first_deadline: entries
                .iter()
                .filter_map(|e| e.notice_deadline.as_deref())
                .min(),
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
        let mut in_window = Vec::new();
        let mut overdue = Vec::new();
        let mut later = Vec::new();
        let mut undated = Vec::new();
        for entry in p.reports.values() {
            let Some(deadline) = &entry.notice_deadline else {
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
            kind: "renewal_outlook",
            version: 1,
            run_date: &p.run_date,
            within_days,
            in_window: NoticeBand::from_entries(&in_window, p.version)?,
            overdue: NoticeBand::from_entries(&overdue, p.version)?,
            later: NoticeBand::from_entries(&later, p.version)?,
            undated: NoticeBand::from_entries(&undated, p.version)?,
        })
    }
}

impl Notices {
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
        })
    }
}
