//! Seat recommendations.
//!
//! Every recommendation carries a human-readable [`Reason`]. A recommendation
//! either keeps the current seat, proposes a [`SeatChange`], or flags the person
//! for manual review with at least one [`EvidenceGap`]. Missing or ambiguous data
//! is never turned into a guessed change: only [`Decision::Change`] is actionable.

use std::fmt;

use jiff::civil::Date;
use thiserror::Error;

use crate::change::SeatChange;
use crate::product::Product;
use crate::seat::Seat;
use crate::user::UserEmail;

/// A short, non-empty explanation of a recommendation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reason(String);

/// Returned when a reason is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a recommendation reason must not be empty")]
pub struct EmptyReason;

impl Reason {
    /// Creates a reason from non-empty text.
    ///
    /// # Errors
    ///
    /// Returns [`EmptyReason`] if `text` is empty or only whitespace.
    pub fn new(text: impl Into<String>) -> Result<Self, EmptyReason> {
        let text = text.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(EmptyReason);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// The reason text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How strongly the available evidence supports a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
pub enum Confidence {
    /// Weak support; worth a closer look before approving.
    Low,
    /// Reasonable support.
    Medium,
    /// Strong, consistent support.
    High,
}

/// A specific piece of missing or unusable evidence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EvidenceGap {
    /// The organizational policy cannot be evaluated for this export.
    Directory,
    /// File creation or duplication doesn't identify the product or seat required.
    FileActivity {
        /// Last observed creation or duplication.
        date: Date,
    },
    /// Activity Logs cannot be independently attributed.
    ActivityIdentity,
    /// No product has a recorded use or edit date.
    NoActivity,
    /// The export contains a date later than the audit reference date.
    FutureDate {
        /// Column name.
        column: String,
        /// Date in UTC.
        date: Date,
    },
    /// A column Seatwise needs is absent from the export.
    ColumnMissing {
        /// Column name.
        column: String,
    },
    /// The export includes activity not covered by the product mapping.
    UnknownActivityColumn {
        /// Column name.
        column: String,
    },
    /// A value Seatwise needs is blank for this person.
    ValueMissing {
        /// Column name.
        column: String,
    },
    /// A value could not be interpreted.
    ValueInvalid {
        /// Column name.
        column: String,
        /// The value as exported.
        value: String,
    },
    /// The person used a product whose seat requirement is not known.
    UnknownSeatRequirement {
        /// The product.
        product: Product,
        /// Why the requirement is unknown.
        detail: &'static str,
    },
    /// No single seat permits all of the recorded activity.
    ConflictingRequirements,
}

impl fmt::Display for EvidenceGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EvidenceGap::Directory => {
                f.write_str("missing group or department evidence for this export date")
            }

            EvidenceGap::FileActivity { date } => write!(
                f,
                "Figma Activity Logs: file created or duplicated on {date}; verify the product and required seat"
            ),
            EvidenceGap::ActivityIdentity => {
                f.write_str("missing verified Figma ID for supplemental activity")
            }
            EvidenceGap::NoActivity => f.write_str("no dated product activity was recorded"),
            EvidenceGap::FutureDate { column, date } => {
                write!(f, "`{column}` contains a future date: {date}")
            }
            EvidenceGap::ColumnMissing { column } => {
                write!(f, "column `{column}` is missing from the export")
            }
            EvidenceGap::UnknownActivityColumn { column } => {
                write!(f, "activity column `{column}` has no known seat mapping")
            }
            EvidenceGap::ValueMissing { column } => write!(f, "`{column}` is blank"),
            EvidenceGap::ValueInvalid { column, value } => {
                write!(f, "`{column}` has an unreadable value `{value}`")
            }
            EvidenceGap::UnknownSeatRequirement { product, detail } => {
                write!(f, "{product} activity: {detail}")
            }
            EvidenceGap::ConflictingRequirements => {
                f.write_str("no one seat covers all recorded activity")
            }
        }
    }
}

pub(crate) fn gap_text(gap: &EvidenceGap) -> String {
    match gap {
        EvidenceGap::ValueInvalid { column, .. } => format!("invalid value in `{column}`"),
        other => other.to_string().escape_debug().to_string(),
    }
}

/// One or more evidence gaps. Never empty.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EvidenceGaps(Vec<EvidenceGap>);

/// Returned when a review is requested without naming any evidence gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a review must name at least one evidence gap")]
pub struct NoEvidenceGaps;

impl EvidenceGaps {
    /// Collects gaps.
    ///
    /// # Errors
    ///
    /// Returns [`NoEvidenceGaps`] if `gaps` is empty.
    pub fn new(gaps: Vec<EvidenceGap>) -> Result<Self, NoEvidenceGaps> {
        if gaps.is_empty() {
            return Err(NoEvidenceGaps);
        }
        Ok(Self(gaps))
    }

    /// A single gap.
    #[must_use]
    pub fn single(gap: EvidenceGap) -> Self {
        Self(vec![gap])
    }

    /// The gaps, in the order they were found.
    #[must_use]
    pub fn as_slice(&self) -> &[EvidenceGap] {
        &self.0
    }

    // Never include arbitrary headers or malformed cells. Follow-ups also omit dates.
    pub(crate) fn report_text(&self, follow_up: bool) -> String {
        self.0
            .iter()
            .map(|gap| match gap {
                EvidenceGap::UnknownActivityColumn { .. } => "unrecognized activity column".into(),
                EvidenceGap::FutureDate { column, .. } if follow_up => {
                    format!("verify future date in `{column}`")
                }
                EvidenceGap::FileActivity { .. } if follow_up => {
                    "file created or duplicated; verify the product and required seat".into()
                }
                EvidenceGap::Directory
                | EvidenceGap::ActivityIdentity
                | EvidenceGap::NoActivity
                | EvidenceGap::FutureDate { .. }
                | EvidenceGap::FileActivity { .. }
                | EvidenceGap::ColumnMissing { .. }
                | EvidenceGap::ValueMissing { .. }
                | EvidenceGap::ValueInvalid { .. }
                | EvidenceGap::UnknownSeatRequirement { .. }
                | EvidenceGap::ConflictingRequirements => gap_text(gap),
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// What Seatwise recommends for one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Keep the current seat.
    Keep {
        /// Strength of the evidence.
        confidence: Confidence,
    },
    /// Move to a different seat.
    Change {
        /// The proposed change.
        change: SeatChange,
        /// Strength of the evidence.
        confidence: Confidence,
    },
    /// Evidence is missing or ambiguous; a person must decide.
    NeedsReview {
        /// What is missing.
        gaps: EvidenceGaps,
    },
}

/// A recommendation for one person, with the reason behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommendation {
    user: UserEmail,
    current_seat: Seat,
    decision: Decision,
    reason: Reason,
}

impl Recommendation {
    /// Recommends keeping `current_seat`.
    #[must_use]
    pub fn keep(
        user: UserEmail,
        current_seat: Seat,
        reason: Reason,
        confidence: Confidence,
    ) -> Self {
        Self {
            user,
            current_seat,
            decision: Decision::Keep { confidence },
            reason,
        }
    }

    /// Recommends `change`. The person and current seat come from the change, so
    /// they cannot disagree with it.
    #[must_use]
    pub fn change(change: SeatChange, reason: Reason, confidence: Confidence) -> Self {
        Self {
            user: change.user().clone(),
            current_seat: change.current(),
            decision: Decision::Change { change, confidence },
            reason,
        }
    }

    /// Flags the person for manual review because of `gaps`.
    #[must_use]
    pub fn needs_review(
        user: UserEmail,
        current_seat: Seat,
        reason: Reason,
        gaps: EvidenceGaps,
    ) -> Self {
        Self {
            user,
            current_seat,
            decision: Decision::NeedsReview { gaps },
            reason,
        }
    }

    /// The person.
    #[must_use]
    pub fn user(&self) -> &UserEmail {
        &self.user
    }

    /// The person's seat at the time of the audit.
    #[must_use]
    pub fn current_seat(&self) -> Seat {
        self.current_seat
    }

    /// The decision.
    #[must_use]
    pub fn decision(&self) -> &Decision {
        &self.decision
    }

    /// Why Seatwise made this recommendation.
    #[must_use]
    pub fn reason(&self) -> &Reason {
        &self.reason
    }

    /// The proposed change, if any. Only a [`Decision::Change`] can ever be
    /// approved and applied.
    #[must_use]
    pub fn proposed_change(&self) -> Option<&SeatChange> {
        match &self.decision {
            Decision::Change { change, .. } => Some(change),
            Decision::Keep { .. } | Decision::NeedsReview { .. } => None,
        }
    }

    /// Whether a person must review this before anything else happens.
    #[must_use]
    pub fn needs_human_review(&self) -> bool {
        matches!(self.decision, Decision::NeedsReview { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ada() -> UserEmail {
        UserEmail::parse("ada@example.com").unwrap()
    }

    fn reason(text: &str) -> Reason {
        Reason::new(text).unwrap()
    }

    #[test]
    fn reasons_must_not_be_empty() {
        assert_eq!(Reason::new(""), Err(EmptyReason));
        assert_eq!(Reason::new(" \n\t"), Err(EmptyReason));
        assert_eq!(
            reason("  Only uses Dev Mode ").as_str(),
            "Only uses Dev Mode"
        );
    }

    #[test]
    fn review_requires_at_least_one_gap() {
        assert_eq!(EvidenceGaps::new(Vec::new()), Err(NoEvidenceGaps));
        let gaps = EvidenceGaps::new(vec![EvidenceGap::ValueMissing {
            column: "last_edit_figma".into(),
        }])
        .unwrap();
        assert_eq!(gaps.as_slice().len(), 1);
    }

    #[test]
    fn change_recommendation_takes_user_and_seat_from_the_change() {
        let change = SeatChange::new(ada(), Seat::Full, Seat::Dev).unwrap();
        let rec = Recommendation::change(
            change.clone(),
            reason("Only uses Dev Mode"),
            Confidence::High,
        );
        assert_eq!(rec.user(), &ada());
        assert_eq!(rec.current_seat(), Seat::Full);
        assert_eq!(rec.proposed_change(), Some(&change));
        assert!(!rec.needs_human_review());
    }

    #[test]
    fn review_and_keep_never_propose_a_change() {
        let review = Recommendation::needs_review(
            ada(),
            Seat::Full,
            reason("Activity columns are missing"),
            EvidenceGaps::single(EvidenceGap::ColumnMissing {
                column: "last_seen_weave".into(),
            }),
        );
        assert!(review.needs_human_review());
        assert_eq!(review.proposed_change(), None);

        let keep = Recommendation::keep(
            ada(),
            Seat::Full,
            reason("Edits Figma Design weekly"),
            Confidence::High,
        );
        assert!(!keep.needs_human_review());
        assert_eq!(keep.proposed_change(), None);
    }

    #[test]
    fn evidence_gaps_explain_themselves() {
        let gap = EvidenceGap::ValueInvalid {
            column: "seat_type".into(),
            value: "Viewer".into(),
        };
        assert_eq!(
            gap.to_string(),
            "`seat_type` has an unreadable value `Viewer`"
        );
    }
}
