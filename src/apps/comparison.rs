//! Offline replay against an independently trusted output for the same input.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde_json::{Value, json};

use super::{CATALOG_VERSION, Profile, SourceKind, collector, grants, graph};
use grants::{Grants, schema};

/// File format and coverage shared by both connector outputs.
#[derive(Clone, Copy, Debug)]
pub enum ConnectorInput {
    /// A collector (v1 or v2) or native file import.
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
    /// Complete bound-flat grant snapshots, with a reconciled reference.
    BoundFlat {
        /// Assignments in the selected subscription's roster.
        assignments: usize,
        /// Added, missing or changed authorities in the entire export.
        changed_authorities: usize,
        /// Whether the candidate also reconciles to the scoped roster.
        candidate_reconciled: bool,
    },
    /// Complete directory snapshots, including any configured supplements.
    Directory {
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
            } | Self::Directory {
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
            }
            | Self::Directory {
                assignments,
                changed_authorities,
                candidate_reconciled,
            } => json!({
                "format": schema::FORMAT,
                "layout": if matches!(self, Self::Directory { .. }) { schema::DIRECTORY } else { schema::BOUND_FLAT.key },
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
    fn compare_grants(
        &self,
        roster: &[u8],
        reference: &Grants,
        candidate: &Grants,
        date: Date,
    ) -> Result<(usize, usize, bool), &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("use a mapped application profile")?;
        let scope = self.scope();
        let counts = reference.compare(scope, roster, policy, date)?;
        if !counts.reconciled() {
            return Err("reconcile the reference grants with the complete roster first");
        }
        Ok((
            counts.inventory,
            reference.changed_authorities(candidate),
            candidate.compare(scope, roster, policy, date)?.reconciled(),
        ))
    }

    pub(crate) fn directory_inputs(&self) -> Result<Vec<schema::Input>, &'static str> {
        if !matches!(self.grants, Some(grants::Source::Directory { .. })) {
            return Err("choose a profile configured with directory assignments and memberships");
        }
        Ok(self
            .grant_inputs()
            .into_iter()
            .filter(|file| file.key != schema::ACCESS_CHECKS.key)
            .collect())
    }

    pub(crate) fn compare_directory<B: AsRef<[u8]>>(
        &self,
        roster: &[u8],
        reference: &BTreeMap<&str, B>,
        candidate: &BTreeMap<&str, B>,
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let expected = self.directory_inputs()?;
        let source = self.grants.as_ref().ok_or("missing directory source")?;
        let read = |files: &BTreeMap<&str, B>| {
            let invalid = "provide exactly the configured directory grant layouts";
            if files.len() != expected.len() {
                return Err(invalid);
            }
            let get = |input: schema::Input| files.get(input.key).map(AsRef::as_ref).ok_or(invalid);
            source.parse_inputs(
                get(schema::ASSIGNMENTS)?,
                &self.application,
                &self.workspace,
                date,
                |_, input| get(input),
            )
        };
        let (assignments, changed_authorities, candidate_reconciled) =
            self.compare_grants(roster, &read(reference)?, &read(candidate)?, date)?;
        Ok(ConnectorComparison::Directory {
            assignments,
            changed_authorities,
            candidate_reconciled,
        })
    }

    fn compare_imports(
        &self,
        format: &'static str,
        [reference, candidate]: [&[u8]; 2],
        date: Date,
        join: impl Fn(&[u8]) -> Result<Vec<u8>, &'static str>,
    ) -> Result<ConnectorComparison, &'static str> {
        let original = join(reference)?;
        let assignments = self.check_import(&original, date)?;
        let new = join(candidate)?;
        let count = self.check_import(&new, date)?;
        // Both imports write one record per assignment in trusted roster order.
        let mut before = csv::Reader::from_reader(original.as_slice());
        let mut after = csv::Reader::from_reader(new.as_slice());
        let invalid = "incompatible normalized report layout";
        if assignments != count
            || before.headers().map_err(|_| invalid)? != after.headers().map_err(|_| invalid)?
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

    pub(crate) fn compare_microsoft_usage(
        &self,
        roster: &[u8],
        licenses: &[u8],
        reports: [&[u8]; 2],
        date: Date,
        period: u32,
    ) -> Result<ConnectorComparison, &'static str> {
        let (policy, inventory) = self.microsoft_inventory(roster, licenses, date, period)?;
        self.compare_imports(graph::SUITE_USAGE, reports, date, |usage| {
            graph::supplement_suite(&inventory, policy, usage, date, period)
        })
    }

    pub(crate) fn compare_connector(
        &self,
        input: ConnectorInput,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        match input {
            ConnectorInput::Report { kind, period } => {
                let format = match kind {
                    SourceKind::Collector => collector::FORMAT,
                    SourceKind::BoundCollector => collector::BOUND_FORMAT,
                    SourceKind::Native(format) => format.key(),
                    _ => return Err("choose a native file import or external collector"),
                };
                self.compare_imports(format, [reference, candidate], date, |report| {
                    self.import_report(kind, roster, report, date, period)
                })
            }
            ConnectorInput::BoundFlat => {
                let scope = self.scope();
                let read = |data: &[u8]| {
                    Grants::read_bound(data, scope.application, scope.workspace, date)
                };
                let (assignments, changed_authorities, candidate_reconciled) =
                    self.compare_grants(roster, &read(reference)?, &read(candidate)?, date)?;
                Ok(ConnectorComparison::BoundFlat {
                    assignments,
                    changed_authorities,
                    candidate_reconciled,
                })
            }
        }
    }
}
