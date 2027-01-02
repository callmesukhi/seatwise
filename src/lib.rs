//! Seatwise: local-first license auditing and optimization.
//!
//! Read a People CSV with [`read_people`] and evaluate it with [`audit()`].
//! Neither operation applies changes or makes network calls.
//!
//! Set `default-features = false` for the offline library. The default `cli`
//! feature also builds the command line, credential store and live clients.
//! Use [`report::Report`] for Figma inventory and billing, [`apps::collector::Scope`]
//! for mapped applications, [`apps::portfolio::audit`] for cross-application
//! forecasts, [`apps::portfolio::Workspace`] for saved CLI settings and
//! [`provider::Local`] for private directory exports.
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
mod artifact;
pub mod audit;
pub mod change;
#[cfg(feature = "cli")]
pub mod cli;
pub mod config;
mod directory;
#[cfg(feature = "cli")]
mod entra;
mod entra_group;
#[cfg(feature = "cli")]
mod figma;
#[cfg(feature = "cli")]
mod http;
#[cfg(feature = "cli")]
mod okta;
pub mod people;
pub mod product;
pub mod provider;
pub mod receipts;
pub mod recommendation;
pub mod report;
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

fn selected_records(
    records: &[usize],
    limit: usize,
) -> Result<std::collections::BTreeSet<usize>, &'static str> {
    let mut selected = std::collections::BTreeSet::new();
    if records.len() > limit || records.iter().any(|&record| !selected.insert(record)) {
        return Err("duplicate records or selection exceeds the handoff limit");
    }
    Ok(selected)
}

// CSV quoting alone doesn't prevent spreadsheets from interpreting text as a formula.
fn formula_like(value: &str) -> bool {
    value.starts_with([
        '=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}', '\u{feff}',
    ]) || value.starts_with(char::is_control)
}

fn valid_pin(pin: &str) -> bool {
    pin.len() == 64
        && pin
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn hex_digest(hash: sha2::digest::Output<sha2::Sha256>) -> String {
    use std::fmt::Write as _;

    let mut hex = String::with_capacity(hash.len() * 2);
    for byte in hash {
        write!(hex, "{byte:02x}").expect("writing to String is infallible");
    }
    hex
}
