//! Calendar deadlines are independent of usage and financial forecasts.

use std::collections::BTreeSet;

use jiff::civil::Date;
use serde::Serialize;

use super::workspace::Bindings;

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
