//! Private, non-executable selections. Never copy a person's identity or activity.

use std::collections::BTreeMap;

use serde::Serialize;

use super::Portfolio;
use crate::apps::evidence::{Action, Classification, Finding, Outcome, Owner};
use crate::{Confidence, Decision, Recommendation, Seat};

pub(super) type BySubscription = BTreeMap<(String, String), Vec<Proposal>>;

/// A complete audit with a private list of proposals by local profile key.
/// Record numbers can identify people when combined with the original CSV.
pub struct Review {
    /// The same aggregates as an audit of this snapshot.
    pub portfolio: Portfolio,
    /// Entries in original CSV order. Profiles without proposals have empty lists.
    pub proposals: BTreeMap<String, Vec<Proposal>>,
}

/// A possible movement, never a write command. No keeps or manual follow-ups.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proposal {
    /// Native seat transitions can only be previewed here.
    Figma {
        /// Logical CSV record number, including the header.
        record: usize,
        /// Current seat.
        current: Seat,
        /// Proposed seat.
        target: Seat,
        /// Strength of the supporting evidence.
        confidence: Confidence,
    },
    /// A mapped entitlement for administrator review.
    Mapped {
        /// Logical CSV record number, including the header.
        record: usize,
        /// Current license key.
        license: String,
        /// Destination key for a downgrade.
        target: Option<String>,
        /// Proposed action, not permission to execute it.
        action: Action,
        /// Whether separate access-loss review is required.
        access_loss_review: bool,
        /// Assignment authority or manual administrator.
        owner: Owner,
        /// Usage classification behind the proposal.
        classification: Classification,
        /// Static explanation without individual activity dates.
        reason: &'static str,
    },
}

impl Proposal {
    pub(crate) fn audit_record(&self) -> serde_json::Value {
        let mut value = serde_json::json!(self);
        // Keep the file digest stable if a host enables serde_json's preserve_order.
        value.sort_all_objects();
        value
    }

    /// Original record for a preview against the same snapshot, never a user ID.
    pub fn record(&self) -> usize {
        match self {
            Self::Mapped { record, .. } | Self::Figma { record, .. } => *record,
        }
    }

    pub(crate) fn mapped(row: &Finding) -> Option<Self> {
        let Outcome::Propose(action) = row.outcome else {
            return None;
        };
        Some(Self::Mapped {
            record: row.record,
            license: row.license.clone(),
            target: row.target.clone(),
            action,
            access_loss_review: action.access_risk(),
            owner: row.owner?,
            classification: row.classification,
            reason: row.reason,
        })
    }

    pub(crate) fn figma(record: usize, rec: &Recommendation) -> Option<Self> {
        let Decision::Change { change, confidence } = rec.decision() else {
            return None;
        };
        Some(Self::Figma {
            record,
            current: change.current(),
            target: change.target(),
            confidence: *confidence,
        })
    }
}
