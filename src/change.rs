//! Seat changes.
//!
//! A [`SeatChange`] can only move one person from one Figma seat to a different
//! Figma seat. This is the core safety property of Seatwise:
//!
//! * **Deactivation cannot be expressed.** In Figma's SCIM API, setting
//!   `active = false` removes the person from the organization. Seatwise must
//!   never send that for seat optimization. Moving someone to [`Seat::View`]
//!   frees a paid seat while keeping their account.
//! * **Removal from the organization cannot be expressed.**
//! * **Administrator roles cannot be expressed.** Admin flags such as the SCIM
//!   `figmaAdmin` attribute are never touched.
//!
//! The fields are private, so the only way to create a change is
//! [`SeatChange::new`]:
//!
//! ```
//! use seatwise::{Seat, SeatChange, UserEmail};
//!
//! let user = UserEmail::parse("ada@example.com").unwrap();
//! let change = SeatChange::new(user, Seat::Full, Seat::Dev).unwrap();
//! assert_eq!(change.target(), Seat::Dev);
//! ```
//!
//! Building one directly does not compile:
//!
//! ```compile_fail,E0451
//! use seatwise::{Seat, SeatChange, UserEmail};
//!
//! let user = UserEmail::parse("ada@example.com").unwrap();
//! let change = SeatChange { user, current: Seat::Full, target: Seat::Dev };
//! ```

use std::fmt;

use thiserror::Error;

use crate::seat::Seat;
use crate::user::UserEmail;

/// A request to move one person from their current seat to a different seat.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SeatChange {
    user: UserEmail,
    current: Seat,
    target: Seat,
}

/// Whether a change moves someone to a more or less expensive seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeDirection {
    /// To a more expensive seat (see [`Seat::cost_rank`]).
    Upgrade,
    /// To a less expensive seat.
    Downgrade,
}

/// Returned when a seat change would be invalid.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SeatChangeError {
    /// The current and target seats are the same.
    #[error("{user} already has a {seat} seat; a seat change must move to a different seat")]
    Unchanged {
        /// The person.
        user: UserEmail,
        /// Their current (and requested) seat.
        seat: Seat,
    },
}

impl SeatChange {
    /// Creates a change moving `user` from `current` to `target`.
    ///
    /// # Errors
    ///
    /// Returns [`SeatChangeError::Unchanged`] if `current == target`; a no-op is
    /// never recorded as a change.
    pub fn new(user: UserEmail, current: Seat, target: Seat) -> Result<Self, SeatChangeError> {
        if current == target {
            return Err(SeatChangeError::Unchanged {
                user,
                seat: current,
            });
        }
        Ok(Self {
            user,
            current,
            target,
        })
    }

    /// The person whose seat changes.
    #[must_use]
    pub fn user(&self) -> &UserEmail {
        &self.user
    }

    /// The seat the person has now.
    #[must_use]
    pub fn current(&self) -> Seat {
        self.current
    }

    /// The seat the person would move to.
    #[must_use]
    pub fn target(&self) -> Seat {
        self.target
    }

    /// Whether this is an upgrade or a downgrade.
    #[must_use]
    pub fn direction(&self) -> ChangeDirection {
        if self.target.cost_rank() > self.current.cost_rank() {
            ChangeDirection::Upgrade
        } else {
            ChangeDirection::Downgrade
        }
    }

    /// Whether this change releases a paid seat for someone else to use.
    ///
    /// Freeing a seat adds reusable capacity. It does not by itself reduce the
    /// number of seats on the subscription or the current invoice.
    #[must_use]
    pub fn frees_paid_seat(&self) -> bool {
        self.current.is_paid() && !self.target.is_paid()
    }
}

impl fmt::Display for SeatChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} -> {}", self.user, self.current, self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ada() -> UserEmail {
        UserEmail::parse("ada@example.com").unwrap()
    }

    #[test]
    fn rejects_changes_to_the_same_seat() {
        for seat in Seat::ALL {
            assert_eq!(
                SeatChange::new(ada(), seat, seat),
                Err(SeatChangeError::Unchanged { user: ada(), seat })
            );
        }
    }

    #[test]
    fn every_distinct_seat_pair_is_a_valid_change() {
        for current in Seat::ALL {
            for target in Seat::ALL.into_iter().filter(|s| *s != current) {
                let change = SeatChange::new(ada(), current, target).unwrap();
                assert_eq!((change.current(), change.target()), (current, target));
            }
        }
    }

    #[test]
    fn direction_follows_cost_rank() {
        let change = |current, target| SeatChange::new(ada(), current, target).unwrap();
        assert_eq!(
            change(Seat::Full, Seat::Dev).direction(),
            ChangeDirection::Downgrade
        );
        assert_eq!(
            change(Seat::Dev, Seat::Collab).direction(),
            ChangeDirection::Downgrade
        );
        assert_eq!(
            change(Seat::Collab, Seat::View).direction(),
            ChangeDirection::Downgrade
        );
        assert_eq!(
            change(Seat::View, Seat::Collab).direction(),
            ChangeDirection::Upgrade
        );
        assert_eq!(
            change(Seat::Collab, Seat::Dev).direction(),
            ChangeDirection::Upgrade
        );
        assert_eq!(
            change(Seat::Dev, Seat::Full).direction(),
            ChangeDirection::Upgrade
        );
    }

    #[test]
    fn only_moves_to_view_free_a_paid_seat() {
        let change = |current, target| SeatChange::new(ada(), current, target).unwrap();
        assert!(change(Seat::Full, Seat::View).frees_paid_seat());
        assert!(change(Seat::Collab, Seat::View).frees_paid_seat());
        assert!(!change(Seat::Full, Seat::Dev).frees_paid_seat());
        assert!(!change(Seat::View, Seat::Collab).frees_paid_seat());
    }
}
