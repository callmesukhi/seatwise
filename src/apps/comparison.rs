//! Offline replay against an independently trusted output for the same input.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde_json::{Value, json};

use super::{
    CATALOG_VERSION, EvidenceDate, Profile, Source, SourceKind, collector, evidence, grants, graph,
    reports::{NativeReport, column, microsoft_licenses},
    usage::Adapter,
};
use grants::{Grants, schema};

mod replay;
pub use replay::{ConnectorEvidence, ConnectorExports, ConnectorReplay};

/// Reader-supplied activity dates by assignment, including protected tiers.
/// The first five counts partition the roster. Protection differences overlap.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ReaderCoverage {
    /// Both sides supplied the same date.
    pub same_date: usize,
    /// Both sides supplied dates, but the dates differ.
    pub different_dates: usize,
    /// Only the independently checked reference supplied a date.
    pub reference_only: usize,
    /// Only the candidate supplied a date.
    pub candidate_only: usize,
    /// Neither side supplied a usable date. This does not establish inactivity.
    pub both_unknown: usize,
    /// Assignments with different resulting protection flags, regardless of date.
    pub protection_changes: usize,
}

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
    /// Normalized imports or saved reader results matched to a trusted roster.
    Report {
        /// Import format key, `api`, [`ConnectorComparison::NATIVE_TO_API`] or [`collector::UPGRADE`].
        format: &'static str,
        /// Assignments including protected and retained rows.
        assignments: usize,
        /// Assignments where at least one normalized field differs, including
        /// disabled service plans per assignment path for Microsoft 365 licenses.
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
    /// A native report compared with a saved `app fetch` inventory.
    pub const NATIVE_TO_API: &str = "native-to-api";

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

fn reader_date(value: &str, date: Date) -> Result<Option<Date>, &'static str> {
    if value.is_empty() {
        Ok(None)
    } else {
        evidence::date(value, date)
            .map(Some)
            .ok_or("invalid reader activity date")
    }
}

impl Profile {
    pub(super) fn native_reader_observations(
        &self,
        roster: &[u8],
        headers: &csv::StringRecord,
        rows: &[csv::StringRecord],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<Option<Date>>, &'static str> {
        let sources = self.comparison_sources()?;
        let source = Source::reader_reference(&sources)
            .ok_or("no comparable native report and reader for this profile")?;
        source.check_reader_period(period)?;
        if source.kind == SourceKind::Native(super::NativeReport::GithubCopilot) {
            // Cancellation masks the activity CSV date, but not the seats API date.
            let pending = column(headers, "pending_cancellation")?;
            if rows.iter().any(|row| &row[pending] != "false") {
                return Err("compare GitHub Copilot sources only with no pending cancellations");
            }
        }
        let joined = self.import_report(source.kind, roster, report, date, period)?;
        if self.check_import(&joined, date)? != rows.len() {
            return Err("native report does not cover the reader roster");
        }
        let mut csv = csv::Reader::from_reader(joined.as_slice());
        let invalid = "invalid normalized report for reader comparison";
        let headers = csv.headers().map_err(|_| invalid)?;
        let signal = column(headers, source.supplied[0])?;
        if signal + 1 != headers.len() {
            return Err(
                "Workspace service events have no reader equivalent; compare native reports instead",
            );
        }
        // Native imports preserve roster order and never add protection.
        csv.records()
            .map(|row| {
                let row = row.map_err(|_| invalid)?;
                reader_date(&row[signal], date)
            })
            .collect()
    }

    pub(crate) fn compare_reader(
        &self,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
        native_period: Option<u32>,
    ) -> Result<ConnectorComparison, &'static str> {
        let (comparison, _) =
            self.compare_reader_with_coverage(roster, reference, candidate, date, native_period)?;
        Ok(comparison)
    }

    fn compare_reader_with_coverage(
        &self,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
        native_period: Option<u32>,
    ) -> Result<(ConnectorComparison, ReaderCoverage), &'static str> {
        let policy = self.policy.as_ref().ok_or("use a mapped reader profile")?;
        let adapter = Adapter::for_policy(
            &self.application,
            self.account.as_deref().ok_or("expected a reader account")?,
            policy,
        )?;
        let today = crate::people::today();
        if date > today
            || (date == today
                && matches!(
                    adapter.evidence_date(),
                    EvidenceDate::Yesterday | EvidenceDate::CompletedDay
                ))
        {
            return Err(
                "use the original reader's UTC snapshot date, not a future or incomplete day",
            );
        }
        let (mut input, _) = adapter.checked_roster(&self.workspace, policy, roster, date)?;
        let headers = input.headers().map_err(|_| "invalid roster")?.clone();
        let id = column(&headers, "user_id")?;
        let tier = column(&headers, &policy.license)?;
        let protected = column(&headers, &policy.protected)?;
        let assigned = column(&headers, &policy.assigned)?;
        let rows = input
            .into_records()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid roster")?;
        let original: BTreeMap<_, _> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| ((&row[id], &row[tier]), (index, row)))
            .collect();
        let invalid = "expected complete app fetch output from the same trusted roster";
        let stamp = date.to_string();
        let read = |output: &[u8]| {
            if self.check_import(output, date)? != rows.len() {
                return Err(invalid);
            }
            let mut csv = csv::Reader::from_reader(output);
            if !csv
                .headers()
                .map_err(|_| invalid)?
                .iter()
                .eq(headers.iter().chain(adapter.columns()))
            {
                return Err(invalid);
            }
            let mut observed = vec![None; rows.len()];
            let mut by_user = BTreeMap::new();
            let mut zoom_caller = false;
            for record in csv.records() {
                let row = record.map_err(|_| invalid)?;
                let &(index, before) = original.get(&(&row[id], &row[tier])).ok_or(invalid)?;
                let added = before[protected] != row[protected];
                if before.iter().enumerate().any(|(i, value)| {
                    value != &row[i]
                        && !(i == protected && &row[i] == "true" && adapter.can_protect())
                }) || row[headers.len()] != self.application
                    || row[headers.len() + 1] != stamp
                {
                    return Err(invalid);
                }
                if added && matches!(adapter, Adapter::Zoom(_)) {
                    if zoom_caller {
                        return Err("only the Zoom caller can gain protection during a read");
                    }
                    zoom_caller = true;
                }
                let last = reader_date(&row[headers.len() + 2], date)?;
                if last.is_some_and(|day| !adapter.includes_activity(day, &row[assigned], date)) {
                    return Err("reader activity is outside the current assignment");
                }
                // Readers enrich every tier for one user from a single observation.
                // An already protected tier reveals nothing about new protection.
                let (day, protection) = by_user.entry(&before[id]).or_insert((last, None));
                if *day != last
                    || (&before[protected] != "true"
                        && protection.replace(added).is_some_and(|old| old != added))
                    || observed[index].replace((last, added)).is_some()
                {
                    return Err(invalid);
                }
            }
            observed
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or(invalid)
        };
        let (format, before) = if let Some(period) = native_period {
            (
                ConnectorComparison::NATIVE_TO_API,
                self.native_reader_observations(roster, &headers, &rows, reference, date, period)?
                    .into_iter()
                    .map(|day| (day, false))
                    .collect(),
            )
        } else {
            (SourceKind::Api.key(), read(reference)?)
        };
        if before.len() != rows.len() {
            return Err(invalid);
        }
        let after = read(candidate)?;
        let mut coverage = ReaderCoverage::default();
        let mut changed_assignments = 0;
        for ((left, was_protected), (right, now_protected)) in before.into_iter().zip(after) {
            let protection_changed = was_protected != now_protected;
            changed_assignments += usize::from(left != right || protection_changed);
            coverage.protection_changes += usize::from(protection_changed);
            match (left, right) {
                (Some(left), Some(right)) if left == right => coverage.same_date += 1,
                (Some(_), Some(_)) => coverage.different_dates += 1,
                (Some(_), None) => coverage.reference_only += 1,
                (None, Some(_)) => coverage.candidate_only += 1,
                (None, None) => coverage.both_unknown += 1,
            }
        }
        let comparison = ConnectorComparison::Report {
            format,
            assignments: rows.len(),
            changed_assignments,
        };
        Ok((comparison, coverage))
    }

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

    #[cfg(feature = "cli")]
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
        let source = self.grants.as_ref().ok_or("missing directory source")?;
        let read = |files: &BTreeMap<&str, B>| source.parse_directory(files, self.scope(), date);
        let (assignments, changed_authorities, candidate_reconciled) =
            self.compare_grants(roster, &read(reference)?, &read(candidate)?, date)?;
        Ok(ConnectorComparison::Directory {
            assignments,
            changed_authorities,
            candidate_reconciled,
        })
    }

    fn compare_joined(
        &self,
        format: &'static str,
        [original, new]: [&[u8]; 2],
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let assignments = self.check_import(original, date)?;
        let count = self.check_import(new, date)?;
        // Both imports write one record per assignment in trusted roster order.
        let mut before = csv::Reader::from_reader(original);
        let mut after = csv::Reader::from_reader(new);
        let invalid = "incompatible normalized report layout";
        let headers = before.headers().map_err(|_| invalid)?;
        if assignments != count || headers != after.headers().map_err(|_| invalid)? {
            return Err(invalid);
        }
        // Both imports and audits checked the version and binding. Only the
        // provenance marker must differ when upgrading from v1 to v2.
        let marker = if format == collector::UPGRADE {
            Some(
                headers
                    .iter()
                    .position(|h| h == collector::MARKERS[0])
                    .ok_or(invalid)?,
            )
        } else {
            None
        };
        let mut changed_assignments = 0;
        for (a, b) in before.byte_records().zip(after.byte_records()) {
            let (a, b) = (a.map_err(|_| invalid)?, b.map_err(|_| invalid)?);
            if a.iter()
                .zip(&b)
                .enumerate()
                .any(|(i, (x, y))| Some(i) != marker && x != y)
            {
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
        let join = |usage| graph::supplement_suite(&inventory, policy, usage, date, period);
        self.compare_joined(
            graph::SUITE_USAGE,
            [&join(reports[0])?, &join(reports[1])?],
            date,
        )
    }

    pub(crate) fn compare_collector_upgrade(
        &self,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
        period: u32,
    ) -> Result<ConnectorComparison, &'static str> {
        let join = |kind, report| self.import_report(kind, roster, report, date, period);
        self.compare_joined(
            collector::UPGRADE,
            [
                &join(SourceKind::Collector, reference)?,
                &join(SourceKind::BoundCollector, candidate)?,
            ],
            date,
        )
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
            ConnectorInput::Report {
                kind: SourceKind::Native(NativeReport::MicrosoftLicenses),
                period,
            } => microsoft_licenses::compare(self, roster, reference, candidate, date, period),
            ConnectorInput::Report { kind, period } => {
                if !matches!(
                    kind,
                    SourceKind::Collector | SourceKind::BoundCollector | SourceKind::Native(_)
                ) {
                    return Err("choose a native file import or external collector");
                }
                let join = |report| self.import_report(kind, roster, report, date, period);
                self.compare_joined(kind.key(), [&join(reference)?, &join(candidate)?], date)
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
