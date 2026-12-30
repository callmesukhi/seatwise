//! Figma seat types.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// A Figma seat type.
///
/// These are exactly the four seat types Figma offers. There is deliberately no
/// variant for "no seat", "deactivated" or "removed": Seatwise only ever moves a
/// person between seats and never takes their access away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Seat {
    /// Every Figma product, including editing Figma Design files.
    Full,
    /// Dev Mode, FigJam and Figma Slides (without design mode).
    Dev,
    /// FigJam and Figma Slides (without design mode).
    Collab,
    /// Free seat: view, comment and basic inspection only.
    View,
}

impl Seat {
    /// All seat types, from least to most expensive.
    pub const ALL: [Seat; 4] = [Seat::View, Seat::Collab, Seat::Dev, Seat::Full];

    /// The seat name exactly as Figma writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Seat::Full => "Full",
            Seat::Dev => "Dev",
            Seat::Collab => "Collab",
            Seat::View => "View",
        }
    }

    /// Whether this seat is billed. Only [`Seat::View`] is free.
    #[must_use]
    pub const fn is_paid(self) -> bool {
        !matches!(self, Seat::View)
    }

    /// Relative list-price rank: View (0) < Collab (1) < Dev (2) < Full (3).
    ///
    /// This ordering holds across Figma's published plans. It is a rank, not a
    /// price; reports must use the organization's actual pricing.
    #[must_use]
    pub const fn cost_rank(self) -> u8 {
        match self {
            Seat::View => 0,
            Seat::Collab => 1,
            Seat::Dev => 2,
            Seat::Full => 3,
        }
    }
}

impl fmt::Display for Seat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Returned when text is not one of Figma's seat types.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown seat type `{input}`; expected one of Full, Dev, Collab, View")]
pub struct ParseSeatError {
    input: String,
}

impl FromStr for Seat {
    type Err = ParseSeatError;

    /// Parses a seat name, ignoring surrounding whitespace and letter case.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        Seat::ALL
            .into_iter()
            .find(|seat| seat.as_str().eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| ParseSeatError {
                input: s.to_owned(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_figma_seat_names_case_insensitively() {
        assert_eq!("Full".parse(), Ok(Seat::Full));
        assert_eq!(" dev ".parse(), Ok(Seat::Dev));
        assert_eq!("COLLAB".parse(), Ok(Seat::Collab));
        assert_eq!("view".parse(), Ok(Seat::View));
    }

    #[test]
    fn rejects_values_that_are_not_seats() {
        for input in ["", "Admin", "Deactivated", "None", "Professional", "Viewer"] {
            assert!(input.parse::<Seat>().is_err(), "{input:?} must not parse");
        }
    }

    #[test]
    fn display_round_trips() {
        for seat in Seat::ALL {
            assert_eq!(seat.to_string().parse(), Ok(seat));
        }
    }

    #[test]
    fn only_view_is_free() {
        assert!(Seat::Full.is_paid());
        assert!(Seat::Dev.is_paid());
        assert!(Seat::Collab.is_paid());
        assert!(!Seat::View.is_paid());
    }
}
