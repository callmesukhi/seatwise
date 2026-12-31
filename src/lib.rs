//! Seatwise: local-first license auditing and optimization.
//!
//! Read a People CSV with [`read_people`] and evaluate it with [`audit()`].
//! Neither operation applies changes or makes network calls.
//!
//! The Figma connector retains the following safety model:
//!
//! * [`Seat`] is exactly Figma's four seat types.
//! * [`SeatChange`] can only move a person between two different seats. It cannot
//!   express deactivation, removal from the organization, or admin-role changes.
//! * [`Recommendation`] always carries a [`Reason`]; missing or ambiguous data
//!   produces a review, never a guessed change.
//! * [`Config`] can only be built from a validated `seatwise.toml`.

#![forbid(unsafe_code)]

pub mod apps;
pub mod audit;
pub mod change;
pub mod cli;
pub mod config;
mod directory;
mod entra;
mod figma;
mod http;
mod okta;
pub mod people;
pub mod product;
pub mod provider;
pub mod recommendation;
mod report;
pub mod seat;
pub mod seat_requirements;
mod snapshot;
pub mod user;

pub use audit::audit;
pub use change::{ChangeDirection, SeatChange, SeatChangeError};
pub use config::{Config, ConfigError, ConfigIssue, FigmaPlan, ManagementMode};
pub use directory::DirectoryError;
pub use people::{ImportError, People, read_people};
pub use product::{Activity, Product};
pub use recommendation::{Confidence, Decision, EvidenceGap, EvidenceGaps, Reason, Recommendation};
pub use seat::{ParseSeatError, Seat};
pub use user::{InvalidEmail, UserEmail};

// CSV quoting alone doesn't prevent spreadsheets from interpreting text as a formula.
fn formula_like(value: &str) -> bool {
    value.starts_with([
        '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}', '\u{feff}',
    ]) || value.starts_with(char::is_control)
}

fn hex_digest(hash: sha2::digest::Output<sha2::Sha256>) -> String {
    use std::fmt::Write as _;

    let mut hex = String::with_capacity(hash.len() * 2);
    for byte in hash {
        write!(hex, "{byte:02x}").expect("writing to String is infallible");
    }
    hex
}
