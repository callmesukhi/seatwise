//! Seatwise: local-first Figma seat auditing and license optimization.
//!
//! Seatwise reads Figma's admin People CSV export, recommends seat changes with
//! the evidence behind them, and flags missing evidence for human review. It is
//! in early development: nothing in this release applies changes or makes
//! network calls.
//!
//! The types in this crate encode the project's safety model:
//!
//! * [`Seat`] is exactly Figma's four seat types.
//! * [`SeatChange`] can only move a person between two different seats. It cannot
//!   express deactivation, removal from the organization, or admin-role changes.
//! * [`Recommendation`] always carries a [`Reason`]; missing or ambiguous data
//!   produces a review, never a guessed change.
//! * [`Config`] can only be built from a validated `seatwise.toml`.

#![forbid(unsafe_code)]

pub mod change;
pub mod cli;
pub mod config;
pub mod people;
pub mod product;
pub mod recommendation;
pub mod seat;
pub mod seat_requirements;
pub mod user;

pub use change::{ChangeDirection, SeatChange, SeatChangeError};
pub use config::{Config, ConfigError, ConfigIssue, FigmaPlan, ManagementMode};
pub use product::{Activity, Product};
pub use recommendation::{Confidence, Decision, EvidenceGap, EvidenceGaps, Reason, Recommendation};
pub use seat::{ParseSeatError, Seat};
pub use user::{InvalidEmail, UserEmail};
