//! Scheduled audit diagnostics shared by in-memory and filesystem hosts.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Value, json};

use super::{ScheduleGuard, Scope, ScopeChange, Totals, document::Entry};

/// Status of a saved profile in a scheduled input check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum InputStatus {
    /// The input was evaluated without findings or a due notice.
    Checked,
    /// Findings, evidence gaps, a pricing limitation or a due notice.
    Attention,
    /// A fresh inventory was available but reconciliation was incomplete.
    InputOnly,
    /// The host could not load the profile declaration.
    InvalidProfile,
    /// Neither a dated CSV nor an inbox is configured.
    MissingSource,
    /// No usable fresh delivery, or a malformed or future delivery name.
    InboxUnavailable,
    /// The inventory date is stale, future or not the required day.
    InvalidDate,
    /// The saved file could not be read or wasn't supplied.
    Unreadable,
    /// The profile's inventory, policy or dependencies failed reconciliation.
    InvalidEvidence,
    /// Audited, excluded or quarantined counts differ from the trusted summary.
    CountMismatch,
}

/// Why a scheduled check could not predict the outcome of a complete audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CheckBlocker {
    /// Subscriptions differ from the trusted reference.
    Scope,
    /// At least one subscription's inventory counts changed.
    Counts,
    /// An input or a cross-subscription check failed.
    Inputs,
    /// Combined pricing or aggregate validation failed.
    Totals,
}

/// Private, minimized diagnostics. An individual checked profile never implies
/// that the whole portfolio is ready. This is not an audit or an approval.
#[derive(Debug)]
pub struct ScheduledCheck {
    /// Local profile keys only, not account IDs, filenames or assignments.
    pub profiles: BTreeMap<String, InputStatus>,
    /// Counts when a trusted reference could be compared.
    pub scope: Option<ScopeChange>,
    /// `Ok(true)` predicts findings or notices; `Err` means no complete forecast.
    pub scheduled_attention: Result<bool, CheckBlocker>,
    pub(crate) today: Date,
    pub(crate) scope_requested: bool,
    pub(crate) counts_requested: bool,
}

impl ScheduledCheck {
    /// Whether a complete audit could be evaluated, even if it needs attention.
    pub fn ready(&self) -> bool {
        self.scheduled_attention.is_ok()
    }

    /// The `app check --all --json` format (v3 with counts, v2 with scope alone, else v1).
    pub fn json(&self) -> Value {
        let mut report = json!({
            "kind":"portfolio_check", "version":1, "run_date":self.today.to_string(),
            "ready":self.ready(), "blocked_at":self.scheduled_attention.err(),
            "scheduled_attention":self.scheduled_attention.ok(), "profiles":self.profiles,
        });
        if self.scope_requested {
            report["version"] = json!(2);
            report["scope"] = json!(self.scope);
        }
        if self.counts_requested {
            report["version"] = json!(3);
            report["counts_match"] = match self.scheduled_attention {
                Ok(_) => json!(true),
                Err(CheckBlocker::Counts) => json!(false),
                Err(_) => Value::Null,
            };
        }
        report
    }

    pub(crate) fn status<L>(
        entry: &Entry<L>,
        today: Date,
        guard: Option<&ScheduleGuard>,
    ) -> Result<InputStatus, &'static str> {
        Ok(if guard.is_some_and(|g| g.count_mismatch(&entry.summary)) {
            InputStatus::CountMismatch
        } else if entry.needs_attention(today)? {
            InputStatus::Attention
        } else {
            InputStatus::Checked
        })
    }

    pub(crate) fn attention(
        profiles: &BTreeMap<String, InputStatus>,
        totals: &Totals,
    ) -> Result<bool, CheckBlocker> {
        if profiles.values().any(|s| *s == InputStatus::CountMismatch) {
            return Err(CheckBlocker::Counts);
        }
        Ok(profiles.values().any(|s| *s == InputStatus::Attention)
            || totals.agreements.values().any(|a| a.billing.is_none()))
    }
}

// Cross-subscription failures need not have a single responsible profile.
pub(in crate::apps) struct EvaluationError {
    pub(in crate::apps) message: &'static str,
    pub(super) subscription: Option<(String, String)>,
    pub(super) blocker: CheckBlocker,
}

impl From<&'static str> for EvaluationError {
    fn from(message: &'static str) -> Self {
        Self {
            message,
            subscription: None,
            blocker: CheckBlocker::Inputs,
        }
    }
}

impl EvaluationError {
    pub(super) fn at(scope: Scope<'_>, message: &'static str) -> Self {
        Self {
            subscription: Some((scope.application.to_owned(), scope.workspace.to_owned())),
            ..message.into()
        }
    }

    pub(super) fn totals(message: &'static str) -> Self {
        Self {
            blocker: CheckBlocker::Totals,
            ..message.into()
        }
    }
}
