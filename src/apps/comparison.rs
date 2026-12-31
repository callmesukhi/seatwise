//! Offline replay against an independently trusted output for the same input.

use jiff::civil::Date;
use serde_json::{Value, json};

use super::{CATALOG_VERSION, Profile, SourceKind, collector, grants};
use grants::Grants;

/// File format and coverage shared by both connector outputs.
#[derive(Clone, Copy, Debug)]
pub enum ConnectorInput {
    /// A file import, either [`SourceKind::Collector`] or [`SourceKind::Native`].
    Report {
        /// Same source and policy for both joins.
        kind: SourceKind,
        /// Actual continuous coverage, in days.
        period: u32,
    },
    /// Complete `grants-v1` bound-flat exports, including other subscriptions.
    BoundFlat,
}

/// Aggregate differences only. Equivalent output is not proof of source completeness,
/// vendor compatibility, or authority to make a change.
#[derive(Debug)]
pub enum ConnectorComparison {
    /// Normalized imports in trusted roster order.
    Report {
        /// Import format key.
        format: &'static str,
        /// Assignments including protected and retained rows.
        assignments: usize,
        /// Assignments where at least one normalized field differs.
        changed_assignments: usize,
    },
    /// Complete grant snapshots, with a reconciled reference.
    BoundFlat {
        /// Assignments in the selected subscription's roster.
        assignments: usize,
        /// Added, missing or changed authorities in the entire export.
        changed_authorities: usize,
        /// Whether the candidate also reconciles to the scoped roster.
        candidate_reconciled: bool,
    },
}

impl ConnectorComparison {
    /// Both independently validated inputs have equivalent normalized evidence.
    pub fn matches(&self) -> bool {
        matches!(
            self,
            Self::Report {
                changed_assignments: 0,
                ..
            } | Self::BoundFlat {
                changed_authorities: 0,
                candidate_reconciled: true,
                ..
            }
        )
    }

    /// The `app compare-connector --json` projection, without paths or identities.
    pub fn json(&self) -> Value {
        let mut result = match self {
            Self::Report {
                format,
                assignments,
                changed_assignments,
            } => json!({
                "format": format, "assignments": assignments, "changed_assignments": changed_assignments,
            }),
            Self::BoundFlat {
                assignments,
                changed_authorities,
                candidate_reconciled,
            } => json!({
                "format": grants::schema::FORMAT, "layout": grants::schema::BOUND_FLAT.key,
                "assignments": assignments, "changed_authorities": changed_authorities,
                "candidate_reconciled": candidate_reconciled,
            }),
        };
        result["kind"] = json!("connector_comparison");
        result["version"] = json!(1);
        result["catalog_version"] = json!(CATALOG_VERSION);
        result["matches"] = json!(self.matches());
        result
    }
}

impl Profile {
    pub(crate) fn compare_connector(
        &self,
        input: ConnectorInput,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("use a mapped application profile")?;
        match input {
            ConnectorInput::Report { kind, period } => {
                let format = match kind {
                    SourceKind::Collector => collector::FORMAT,
                    SourceKind::Native(format) => format.key(),
                    _ => return Err("choose a native file import or signals-v1"),
                };
                let join = |report: &[u8]| {
                    let csv = self.import_report(kind, roster, report, date, period)?;
                    let count = self.check_import(&csv, date)?;
                    Ok::<_, &'static str>((csv, count))
                };
                let (original, assignments) = join(reference)?;
                let (new, count) = join(candidate)?;
                // Both importers write exactly one record per original assignment,
                // ordered by the roster, even when upstream reports are shuffled.
                let mut before = csv::Reader::from_reader(original.as_slice());
                let mut after = csv::Reader::from_reader(new.as_slice());
                let invalid = "incompatible normalized report layout";
                if assignments != count
                    || before.headers().map_err(|_| invalid)?
                        != after.headers().map_err(|_| invalid)?
                {
                    return Err(invalid);
                }
                let mut changed_assignments = 0;
                for (a, b) in before.byte_records().zip(after.byte_records()) {
                    if a.map_err(|_| invalid)? != b.map_err(|_| invalid)? {
                        changed_assignments += 1;
                    }
                }
                Ok(ConnectorComparison::Report {
                    format,
                    assignments,
                    changed_assignments,
                })
            }
            ConnectorInput::BoundFlat => {
                let scope = self.scope();
                let read = |data: &[u8]| {
                    Grants::read_bound(data, scope.application, scope.workspace, date)
                };
                let original = read(reference)?;
                let counts = original.compare(scope, roster, policy, date)?;
                if !counts.reconciled() {
                    return Err("reconcile the reference grants with the complete roster first");
                }
                let new = read(candidate)?;
                Ok(ConnectorComparison::BoundFlat {
                    assignments: counts.inventory,
                    changed_authorities: original.changed_authorities(&new),
                    candidate_reconciled: new.compare(scope, roster, policy, date)?.reconciled(),
                })
            }
        }
    }
}
