//! Scheduled audit diagnostics shared by in-memory and filesystem hosts.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Finding, Grants, History, ScheduleGuard, Scope, ScopeChange, Totals, document::Entry};

/// Additional requirements for [`super::Workspace::check_schedule`] and
/// [`super::Workspace::run_schedule`]. The default requires fresh exports only.
#[derive(Clone, Copy, Default)]
pub struct Schedule<'a> {
    /// Require this exact export date, still today or yesterday UTC.
    pub expected_date: Option<Date>,
    /// Match the application/workspace pairs in this trusted history.
    pub reference: Option<&'a History>,
    /// Also match the latest reference's audited, excluded and quarantined counts.
    /// An error without a reference.
    pub expect_counts: bool,
    /// Require at least one mapped subscription and independently reconciled
    /// grants for every mapped assignment, including keeps. Figma is separate.
    pub require_ownership: bool,
}

impl Schedule<'_> {
    pub(crate) fn guard<'a>(
        &self,
        today: Date,
        profiles: impl Iterator<Item = Scope<'a>>,
    ) -> Result<Option<ScheduleGuard>, &'static str> {
        match self.reference {
            Some(history) => history.guard(today, profiles, self.expect_counts).map(Some),
            None if self.expect_counts => Err("inventory count checks require a trusted summary"),
            None => Ok(None),
        }
    }
}

/// None inside a variant means explicit capture, never comparison.
pub(crate) enum Pin<'a> {
    Assignments(Option<&'a str>),
    Ownership(Option<&'a str>),
}

/// Observe the same rows used for pricing. Never reread inputs or retain findings.
#[derive(Default)]
pub(crate) struct MappedChecks {
    require_ownership: bool,
    pin_ownership: bool,
    mapped: bool,
    unresolved: BTreeSet<(String, String)>,
    unidentified: BTreeSet<(String, String)>,
    unbound: BTreeSet<(String, String)>,
    pins: Option<BTreeSet<[u8; 32]>>,
    expected: Option<String>,
}

impl MappedChecks {
    pub(crate) fn new(require_ownership: bool, pin: Option<Pin<'_>>) -> Result<Self, &'static str> {
        let pin_ownership = matches!(pin, Some(Pin::Ownership(_)));
        let expected = match pin {
            Some(Pin::Assignments(value) | Pin::Ownership(value)) => value,
            None => None,
        };
        if expected.is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("provide the full reviewed SHA-256 for the selected pin");
        }
        Ok(Self {
            require_ownership: require_ownership || pin_ownership,
            pin_ownership,
            pins: pin.map(|_| BTreeSet::new()),
            expected: expected.map(str::to_owned),
            ..Self::default()
        })
    }

    pub(crate) fn observe(
        &mut self,
        scope: Scope<'_>,
        plan: &str,
        rows: &[Finding],
        grants: Option<&Grants>,
    ) {
        // The audit already rejects grant-only assignments and conflicting
        // authority exports. A declared owner alone never supplies a grant.
        self.mapped = true;
        if self.require_ownership
            && (grants.is_none()
                || rows.is_empty()
                || rows.iter().any(|r| r.corroborated_route().is_none()))
        {
            self.unresolved
                .insert((scope.application.to_owned(), scope.workspace.to_owned()));
            return;
        }
        if let Some(pins) = &mut self.pins {
            let bindings = grants.filter(|_| self.pin_ownership);
            if scope.account.is_none() || crate::apps::collector::identities(rows).is_err() {
                self.unidentified
                    .insert((scope.application.to_owned(), scope.workspace.to_owned()));
            } else if let Some(pin) = assignment_pin(scope, plan, rows, bindings) {
                pins.insert(pin);
            } else {
                self.unbound
                    .insert((scope.application.to_owned(), scope.workspace.to_owned()));
            }
        }
    }

    fn digest(&self) -> Option<String> {
        let mut hash = Sha256::new();
        if self.pin_ownership {
            hash.update(b"seatwise-mapped-ownership-v1\0");
        } else {
            hash.update(b"seatwise-mapped-assignments-v1\0");
        }
        for pin in self.pins.as_ref()? {
            hash.update(pin);
        }
        Some(crate::hex_digest(hash.finalize()))
    }

    pub(crate) fn validate(&self) -> Result<(), (CheckBlocker, &'static str)> {
        if self.require_ownership && !self.mapped {
            return Err((
                CheckBlocker::Ownership,
                super::ownership::NO_MAPPED_PROFILES,
            ));
        }
        if !self.unresolved.is_empty() {
            return Err((
                CheckBlocker::Ownership,
                "unresolved mapped ownership; run `seatwise app ownership --all` before scheduling",
            ));
        }
        if self.pins.is_some() && (!self.mapped || !self.unidentified.is_empty()) {
            return Err((
                CheckBlocker::Assignments,
                "pinning requires mapped profiles with verified account and unique, stable user_id values",
            ));
        }
        if !self.unbound.is_empty() {
            return Err((
                CheckBlocker::GrantContinuity,
                "ownership pins require directory or bound-flat grants for every mapped assignment",
            ));
        }
        if let Some(expected) = &self.expected {
            if !self
                .digest()
                .is_some_and(|d| d.eq_ignore_ascii_case(expected))
            {
                if self.pin_ownership {
                    return Err((
                        CheckBlocker::GrantContinuity,
                        "mapped assignments or grants changed; review rosters and assignment sources before replacing the ownership pin",
                    ));
                }
                return Err((
                    CheckBlocker::Assignments,
                    "mapped assignments changed; review the complete rosters before replacing the pin",
                ));
            }
        }
        Ok(())
    }
}

fn assignment_pin(
    scope: Scope<'_>,
    plan: &str,
    rows: &[Finding],
    grants: Option<&Grants>,
) -> Option<[u8; 32]> {
    fn fields(values: &[&str]) -> Sha256 {
        let mut hash = Sha256::new();
        for value in values {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value);
        }
        hash
    }
    let account = scope.account?;
    let mut assignments: Vec<[u8; 32]> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut hash = fields(&[row.user_id.as_deref()?, row.email.as_str(), &row.license]);
        if let Some(grants) = grants {
            let (layout, subject) = grants.bound_grant(row)?;
            let route = row.corroborated_route()?;
            // Bind the grant to this assignment before sorting. Hashing separate
            // sets would miss two people trading direct assignments.
            hash.update(
                serde_json::to_vec(&(
                    layout,
                    route,
                    &subject.authority_id,
                    &subject.grant_id,
                    &subject.user_id,
                ))
                .ok()?,
            );
        }
        assignments.push(hash.finalize().into());
    }
    assignments.sort_unstable();
    let mut hash = fields(&[scope.application, scope.workspace, account, plan]);
    hash.update(assignments.as_flattened());
    Some(hash.finalize().into())
}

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
    /// Independent grants are missing or do not resolve every assignment.
    UnresolvedOwnership,
    /// A mapped roster has no bound account or lacks reliable user IDs.
    UnidentifiedAssignments,
    /// A matched route lacks a bound subject and grant ID for continuity.
    UnboundGrant,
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
    /// No mapped profiles or at least one unresolved assignment.
    Ownership,
    /// The mapped assignment set is not identifiable or differs from the reviewed pin.
    Assignments,
    /// Mapped assignments or grant bindings changed or lack stable grant evidence.
    GrantContinuity,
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
    today: Date,
    scope_requested: bool,
    counts_requested: bool,
    ownership_requested: bool,
    pin_requested: bool,
    ownership_pin_requested: bool,
    /// Private whole-portfolio mapped assignment digest. Only present after an
    /// explicit capture on a ready check. Never returned during comparison.
    pub mapped_pin: Option<String>,
    /// Private mapped assignment and grant digest, only on successful explicit capture.
    pub ownership_pin: Option<String>,
}

impl ScheduledCheck {
    /// Whether a complete audit could be evaluated, even if it needs attention.
    pub fn ready(&self) -> bool {
        self.scheduled_attention.is_ok()
    }

    pub(crate) fn new(
        today: Date,
        profiles: BTreeMap<String, InputStatus>,
        guard: Option<ScheduleGuard>,
        reference_counts: Option<bool>,
        checks: &MappedChecks,
        scheduled_attention: Result<bool, CheckBlocker>,
    ) -> Self {
        let pin = if scheduled_attention.is_ok() && checks.expected.is_none() {
            checks.digest()
        } else {
            None
        };
        let (mapped_pin, ownership_pin) = if checks.pin_ownership {
            (None, pin)
        } else {
            (pin, None)
        };
        Self {
            today,
            profiles,
            scope: guard.map(|g| g.scope),
            scope_requested: reference_counts.is_some(),
            counts_requested: reference_counts == Some(true),
            ownership_requested: checks.require_ownership,
            pin_requested: checks.pins.is_some() && !checks.pin_ownership,
            ownership_pin_requested: checks.pin_ownership,
            mapped_pin,
            ownership_pin,
            scheduled_attention,
        }
    }

    /// The `app check --all --json` format (v6 with an ownership pin, v5 with an assignment pin,
    /// v4 with ownership, v3 with counts, v2 with scope alone, else v1).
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
                Ok(_)
                | Err(
                    CheckBlocker::Ownership
                    | CheckBlocker::Assignments
                    | CheckBlocker::GrantContinuity,
                ) => json!(true),
                Err(CheckBlocker::Counts) => json!(false),
                Err(_) => Value::Null,
            };
        }
        if self.ownership_requested {
            report["version"] = json!(4);
            report["mapped_reconciled"] = match self.scheduled_attention {
                Ok(_) | Err(CheckBlocker::Assignments | CheckBlocker::GrantContinuity) => {
                    json!(true)
                }
                Err(CheckBlocker::Ownership) => json!(false),
                Err(_) => Value::Null,
            };
        }
        if self.pin_requested {
            report["version"] = json!(5);
            report["mapped_pin"] = json!(self.mapped_pin);
        }
        if self.ownership_pin_requested {
            report["version"] = json!(6);
            report["ownership_pin"] = json!(self.ownership_pin);
        }
        report
    }

    pub(crate) fn status<L>(
        entry: &Entry<L>,
        today: Date,
        guard: Option<&ScheduleGuard>,
        checks: &MappedChecks,
    ) -> Result<InputStatus, &'static str> {
        let scope = (
            entry.summary.application.clone(),
            entry.summary.workspace.clone(),
        );
        Ok(if guard.is_some_and(|g| g.count_mismatch(&entry.summary)) {
            InputStatus::CountMismatch
        } else if checks.unresolved.contains(&scope) {
            InputStatus::UnresolvedOwnership
        } else if checks.unidentified.contains(&scope) {
            InputStatus::UnidentifiedAssignments
        } else if checks.unbound.contains(&scope) {
            InputStatus::UnboundGrant
        } else if entry.needs_attention(today)? {
            InputStatus::Attention
        } else {
            InputStatus::Checked
        })
    }

    pub(crate) fn attention(
        profiles: &BTreeMap<String, InputStatus>,
        totals: &Totals,
        checks: &MappedChecks,
    ) -> Result<bool, CheckBlocker> {
        if profiles.values().any(|s| *s == InputStatus::CountMismatch) {
            return Err(CheckBlocker::Counts);
        }
        checks.validate().map_err(|(blocker, _)| blocker)?;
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
