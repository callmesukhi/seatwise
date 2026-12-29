//! Versioned mapping from Figma product activity to the seats that permit it.
//!
//! The mapping follows Figma's published seat comparison ([`MAPPING_SOURCE`])
//! and [Slides modes](https://help.figma.com/hc/en-us/articles/24170630629911-Explore-Figma-Slides).
//! When the documentation or activity is ambiguous, the activity maps to
//! [`Requirement::Unknown`] so the person is flagged for manual review instead
//! of being guessed into a cheaper seat. When Figma changes its seats or adds
//! products, update this table and bump [`MAPPING_VERSION`].

use std::fmt;

use thiserror::Error;

use crate::product::{Activity, Product};
use crate::seat::Seat;

/// Documentation review date, with a revision suffix for same-day changes.
pub const MAPPING_VERSION: &str = "2026-12-29.2";

/// Figma documentation this mapping is based on.
pub const MAPPING_SOURCE: &str =
    "https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma";

/// A set of seats.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeatSet(u8);

impl SeatSet {
    /// No seats.
    pub const EMPTY: SeatSet = SeatSet(0);
    /// All four seats.
    pub const ALL: SeatSet = SeatSet::of(&Seat::ALL);

    const fn bit(seat: Seat) -> u8 {
        1 << seat.cost_rank()
    }

    /// The set containing exactly `seats`.
    #[must_use]
    pub const fn of(seats: &[Seat]) -> SeatSet {
        let mut bits = 0;
        let mut i = 0;
        while i < seats.len() {
            bits |= Self::bit(seats[i]);
            i += 1;
        }
        SeatSet(bits)
    }

    /// Whether `seat` is in the set.
    #[must_use]
    pub const fn contains(self, seat: Seat) -> bool {
        self.0 & Self::bit(seat) != 0
    }

    /// Seats in both sets.
    #[must_use]
    pub const fn intersection(self, other: SeatSet) -> SeatSet {
        SeatSet(self.0 & other.0)
    }

    /// The least expensive seat in the set, if any.
    #[must_use]
    pub fn cheapest(self) -> Option<Seat> {
        Seat::ALL.into_iter().find(|seat| self.contains(*seat))
    }
}

impl fmt::Debug for SeatSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(Seat::ALL.into_iter().filter(|seat| self.contains(*seat)))
            .finish()
    }
}

/// What a single kind of activity implies about a person's seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    /// Any of these seats permits the activity.
    AnyOf(SeatSet),
    /// Seatwise cannot determine which seat the activity needs.
    Unknown {
        /// Product the activity belongs to.
        product: Product,
        /// Why the requirement is unknown.
        reason: &'static str,
    },
}

const FULL: SeatSet = SeatSet::of(&[Seat::Full]);
const DEV_MODE: SeatSet = SeatSet::of(&[Seat::Full, Seat::Dev]);
const EDIT_FIGJAM: SeatSet = SeatSet::of(&[Seat::Full, Seat::Dev, Seat::Collab]);

/// The seats that permit `activity` in `product`.
#[must_use]
pub const fn requirement_for(product: Product, activity: Activity) -> Requirement {
    match (product, activity) {
        (Product::Design, Activity::Edit) => Requirement::AnyOf(FULL),
        (Product::DevMode, _) => Requirement::AnyOf(DEV_MODE),
        (Product::FigJam, Activity::Edit) => Requirement::AnyOf(EDIT_FIGJAM),
        (Product::Slides, Activity::Edit) => Requirement::Unknown {
            product,
            reason: "The People CSV does not show whether the editor used design mode, which requires a Full seat",
        },
        (Product::Design | Product::FigJam | Product::Slides, Activity::Seen) => {
            Requirement::AnyOf(SeatSet::ALL)
        }
        (Product::Make, _) => Requirement::Unknown {
            product,
            reason: "Figma Make needs a Full seat for full use, but every seat can try it in drafts",
        },
        (Product::Sites | Product::Buzz, _) => Requirement::Unknown {
            product,
            reason: "Figma lists this product as beta without a published seat requirement",
        },
        (Product::Weave, _) => Requirement::Unknown {
            product,
            reason: "Figma has not published which seats include this product",
        },
    }
}

/// Returned when at least one activity has no known seat requirement.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("seat requirement cannot be determined; manual review needed")]
pub struct Undetermined {
    /// Each product with an unknown requirement, and why.
    pub unknown: Vec<(Product, &'static str)>,
}

/// The least expensive seat that permits every requirement.
///
/// No requirements means no qualifying activity, which maps to [`Seat::View`].
/// Callers must only treat that as a recommendation when the evidence is
/// complete; missing data is a reason for review, not proof of inactivity.
///
/// # Errors
///
/// Returns [`Undetermined`] if any requirement is [`Requirement::Unknown`], or
/// if no single seat satisfies them all.
pub fn minimum_seat<I>(requirements: I) -> Result<Seat, Undetermined>
where
    I: IntoIterator<Item = Requirement>,
{
    let mut allowed = SeatSet::ALL;
    let mut unknown = Vec::new();
    for requirement in requirements {
        match requirement {
            Requirement::AnyOf(seats) => allowed = allowed.intersection(seats),
            Requirement::Unknown { product, reason } => unknown.push((product, reason)),
        }
    }
    if !unknown.is_empty() {
        return Err(Undetermined { unknown });
    }
    allowed.cheapest().ok_or(Undetermined {
        unknown: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(product: Product, activity: Activity) -> Requirement {
        requirement_for(product, activity)
    }

    #[test]
    fn single_activities_map_to_the_documented_minimum_seat() {
        let cases = [
            (Product::Design, Activity::Edit, Seat::Full),
            (Product::DevMode, Activity::Seen, Seat::Dev),
            (Product::FigJam, Activity::Edit, Seat::Collab),
            (Product::Design, Activity::Seen, Seat::View),
            (Product::FigJam, Activity::Seen, Seat::View),
            (Product::Slides, Activity::Seen, Seat::View),
        ];
        for (product, activity, expected) in cases {
            assert_eq!(
                minimum_seat([req(product, activity)]),
                Ok(expected),
                "{product} {activity:?}"
            );
        }
    }

    #[test]
    fn slides_edits_need_review_even_with_other_collab_activity() {
        let slides = req(Product::Slides, Activity::Edit);
        let figjam = req(Product::FigJam, Activity::Edit);
        for result in [minimum_seat([slides]), minimum_seat([figjam, slides])] {
            let err = result.expect_err("Slides edits may require a Full seat");
            assert!(matches!(err.unknown.as_slice(), [(Product::Slides, _)]));
        }
    }

    #[test]
    fn combined_activity_picks_the_cheapest_seat_covering_everything() {
        let dev_mode_and_figjam = [
            req(Product::DevMode, Activity::Seen),
            req(Product::FigJam, Activity::Edit),
        ];
        assert_eq!(minimum_seat(dev_mode_and_figjam), Ok(Seat::Dev));

        let design_and_dev_mode = [
            req(Product::Design, Activity::Edit),
            req(Product::DevMode, Activity::Seen),
        ];
        assert_eq!(minimum_seat(design_and_dev_mode), Ok(Seat::Full));
    }

    #[test]
    fn no_qualifying_activity_maps_to_view() {
        assert_eq!(minimum_seat([]), Ok(Seat::View));
    }

    #[test]
    fn products_without_published_requirements_need_review() {
        for product in [Product::Make, Product::Sites, Product::Buzz, Product::Weave] {
            for activity in [Activity::Seen, Activity::Edit] {
                let result =
                    minimum_seat([req(Product::Design, Activity::Edit), req(product, activity)]);
                let err = result.expect_err("unknown requirement must not produce a seat");
                assert_eq!(err.unknown.len(), 1);
                assert_eq!(err.unknown[0].0, product);
            }
        }
    }

    #[test]
    fn full_permits_every_mapped_activity() {
        for product in Product::ALL {
            for activity in [Activity::Seen, Activity::Edit] {
                if let Requirement::AnyOf(seats) = req(product, activity) {
                    assert!(seats.contains(Seat::Full), "Full must permit everything");
                }
            }
        }
    }
}
