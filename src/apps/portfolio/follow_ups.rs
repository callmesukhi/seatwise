//! Cases for investigation, separate from selectable proposals.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use super::Portfolio;
use crate::apps::evidence::{Classification, Finding, Outcome, SignalKind};
use crate::{Decision, Recommendation, Seat};

/// A complete audit with only the assignments requiring manual review.
pub struct FollowUps {
    /// Aggregate audit including all proposals, keeps and reviews.
    pub portfolio: Portfolio,
    /// Private cases in CSV order, keyed by profile. Empty lists mean no reviews.
    pub cases: BTreeMap<String, Vec<FollowUp>>,
}

/// Location of inconclusive evidence, without a header, cell value or date.
#[derive(Debug, Serialize)]
pub struct UnresolvedActivity {
    /// The signal's role in this assignment's policy.
    pub kind: SignalKind,
    /// One-based column in the audited CSV, or `None` if absent.
    pub csv_column: Option<usize>,
}

/// A private investigation, never a proposed change or approval.
#[derive(Debug)]
pub enum FollowUp {
    /// Figma People evidence that does not justify a seat decision.
    Figma {
        /// Original logical CSV record, header = 1.
        record: usize,
        /// Current seat.
        current: Seat,
        /// Evidence gaps without personal activity dates or unrecognized headers.
        evidence: String,
    },
    /// A mapped assignment requiring investigation, even if its dates are complete.
    Mapped {
        /// Original logical CSV record, header = 1.
        record: usize,
        /// Current normalized entitlement key.
        license: String,
        /// Policy interpretation, not a suggested action.
        classification: Classification,
        /// Explanation without identity or activity data.
        reason: &'static str,
        /// Only the inconclusive signals relevant to this entitlement.
        unresolved_activity: Vec<UnresolvedActivity>,
    },
}

impl FollowUp {
    pub(crate) fn mapped(row: &Finding) -> Option<Self> {
        (row.outcome == Outcome::Review).then(|| Self::Mapped {
            record: row.record,
            license: row.license.clone(),
            classification: row.classification,
            reason: row.reason,
            unresolved_activity: row
                .unresolved_activity()
                .map(|s| UnresolvedActivity {
                    kind: s.kind,
                    csv_column: s.csv_column,
                })
                .collect(),
        })
    }

    pub(crate) fn figma(record: usize, rec: &Recommendation) -> Option<Self> {
        let Decision::NeedsReview { gaps } = rec.decision() else {
            return None;
        };
        Some(Self::Figma {
            record,
            current: rec.current_seat(),
            evidence: gaps.report_text(true),
        })
    }

    /// Original record on this snapshot. Never an identifier or selection.
    pub fn record(&self) -> usize {
        match self {
            Self::Figma { record, .. } | Self::Mapped { record, .. } => *record,
        }
    }

    /// One record in the CLI's `audit --all --report-details follow-ups` format.
    pub fn json(&self) -> Value {
        match self {
            Self::Figma {
                record,
                current,
                evidence,
            } => json!({
                "record":record, "current":current, "decision":"Review",
                "target":null, "confidence":null, "evidence":evidence,
            }),
            Self::Mapped {
                record,
                license,
                classification,
                reason,
                unresolved_activity,
            } => json!({
                "record":record, "license":license, "classification":classification,
                "reason":reason, "unresolved_activity":unresolved_activity,
            }),
        }
    }
}
