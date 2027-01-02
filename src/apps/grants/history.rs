//! Offline diagnostics for two independently dated grant deliveries.

use jiff::civil::Date;
use serde::Serialize;

use super::{ExportSummary, Grants, Key, Scope, Subject, schema};

/// Counts for the selected subscription, keyed by normalized email and license.
/// A changed email or license is a removal and an addition, not an inferred move.
#[derive(Debug, Default, Serialize)]
pub struct ExportChanges {
    /// Pairs present only in the later delivery.
    pub added: usize,
    /// Pairs present only in the original delivery.
    pub removed: usize,
    /// Common pairs with a changed owner, grant kind or routing blocker.
    pub routes: usize,
    /// Unblocked common pairs that switched between directory and flat evidence.
    pub sources: usize,
    /// Common pairs with comparable, unambiguous directory or bound-flat routes.
    pub ids_compared: usize,
    /// Comparable pairs with a different authority identifier.
    pub authority_ids: usize,
    /// Comparable pairs with a different grant or group identifier.
    pub grant_ids: usize,
    /// Comparable pairs with a different directory or application user identifier.
    pub user_ids: usize,
}

/// Two complete deliveries. Scoped counts can overlap and need not explain a
/// change in another subscription or in an unbound or blocked assignment.
#[derive(Debug)]
pub struct ExportHistory {
    reference_date: Date,
    candidate_date: Date,
    /// Earlier scoped checks, including existing blockers.
    pub reference: ExportSummary,
    /// Later scoped checks, including newly observed blockers.
    pub candidate: ExportSummary,
    /// Authorities added, removed or changed anywhere, excluding the export date.
    pub changed_authorities: usize,
    /// Differences in the selected subscription.
    pub changes: ExportChanges,
}

impl ExportHistory {
    /// No change in the complete exports and no scoped blockers on either day.
    /// This is not proof of ownership, continuity of access or approval.
    pub fn passed(&self) -> bool {
        self.changed_authorities == 0
            && self.reference.blocked.is_empty()
            && self.candidate.blocked.is_empty()
    }

    /// Aggregate `app check-grants --reference-as-of ... --json` result.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": "grant_export_history", "version": 1, "format": schema::FORMAT,
            "reference_as_of": self.reference_date.to_string(),
            "candidate_as_of": self.candidate_date.to_string(),
            "reference_assignments": self.reference.assignments,
            "candidate_assignments": self.candidate.assignments,
            "reference_blocked": self.reference.blocked,
            "candidate_blocked": self.candidate.blocked,
            "changed_authorities": self.changed_authorities,
            "changes": self.changes, "passed": self.passed(),
        })
    }
}

impl Grants {
    /// Compare an earlier export with a strictly later delivery of the same layout.
    /// Validate both against independent counts before attaching any impact checks.
    /// The caller supplies trusted export dates at ingestion and checks freshness.
    pub fn compare_later_export(
        &self,
        candidate: &Self,
        scope: Scope<'_>,
        reference_count: usize,
        candidate_count: usize,
    ) -> Result<ExportHistory, &'static str> {
        if self.date >= candidate.date {
            return Err("the reference grant date must be earlier than the candidate date");
        }
        self.check_export_pair(candidate)?;
        let (reference, original_unresolved) = self.checked_export(scope, reference_count)?;
        let (later, later_unresolved) = candidate.checked_export(scope, candidate_count)?;
        let mut changes = ExportChanges::default();
        for (key, before) in &self.assignments {
            let Some(after) = candidate.assignments.get(key) else {
                changes.removed += 1;
                continue;
            };
            let previous = before.checked_route(&key.0, &original_unresolved);
            let current = after.checked_route(&key.0, &later_unresolved);
            changes.routes += usize::from(previous != current);
            if previous.is_err() || current.is_err() {
                continue;
            }
            if self.directory_ids.contains_key(key) != candidate.directory_ids.contains_key(key) {
                changes.sources += 1;
                continue;
            }
            if let (Some(a), Some(b)) = (self.subject(key), candidate.subject(key)) {
                changes.ids_compared += 1;
                changes.authority_ids += usize::from(a.authority_id != b.authority_id);
                changes.grant_ids += usize::from(a.grant_id != b.grant_id);
                changes.user_ids += usize::from(a.user_id != b.user_id);
            }
        }
        changes.added = later.assignments - (reference.assignments - changes.removed);
        Ok(ExportHistory {
            reference_date: self.date,
            candidate_date: candidate.date,
            reference,
            candidate: later,
            changed_authorities: self
                .authority_differences(candidate, |a, b| a.content != b.content),
            changes,
        })
    }

    fn subject(&self, key: &Key) -> Option<&Subject> {
        self.directory_ids
            .get(key)
            .or_else(|| self.subjects.get(key))
    }
}
