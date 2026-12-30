//! Read-only, provider-independent evaluation of Figma People activity.

use jiff::civil::{Date, date};

use crate::config::{GuestHandling, InactivityDays, Policies};
use crate::people::{DATE_ADDED, HeaderReport, PAID_SEAT_DATE_ASSIGNED, Person, Role};
use crate::seat_requirements::{Requirement, minimum_seat, requirement_for};
use crate::{
    Activity, Confidence, Config, EvidenceGap, EvidenceGaps, People, Product, Reason,
    Recommendation, Seat, SeatChange,
};

/// Evaluates each non-excluded person in export order, as of the UTC export date.
///
/// A window of N days includes the export date and the preceding N - 1 dates.
/// Quarantined records are available separately via [`People::quarantined`].
/// Apply permissions, dry-run and batch limits never change the audit results.
///
/// ```
/// use seatwise::{Config, audit, read_people};
///
/// let csv = include_bytes!("../examples/people.sample.csv");
/// let people = read_people(&csv[..])?;
/// assert!(people.quarantined().is_empty());
/// let recommendations = audit(&people, &Config::default(), "2026-12-20".parse()?);
/// assert_eq!(recommendations.len(), 12);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn audit(people: &People, config: &Config, as_of: Date) -> Vec<Recommendation> {
    audit_records(people, config, as_of)
        .map(|(_, recommendation)| recommendation)
        .collect()
}

// Carry the source person through filtering: guests and quarantine leave gaps.
pub(crate) fn audit_records<'a>(
    people: &'a People,
    config: &'a Config,
    as_of: Date,
) -> impl Iterator<Item = (&'a Person, Recommendation)> + 'a {
    people
        .rows()
        .iter()
        .filter(move |person| {
            person.role != Some(Role::Guest)
                || config.policies().guest_handling() != GuestHandling::Exclude
        })
        .map(move |person| (person, evaluate(person, people.header(), config, as_of)))
}

pub(crate) fn recent(day: Date, as_of: Date, days: u32) -> bool {
    (0..i64::from(days)).contains(&i64::from((as_of - day).get_days()))
}

fn protection(person: &Person, policies: &Policies, as_of: Date) -> Option<&'static str> {
    if policies.is_protected(&person.email) {
        return Some("This person is on the protected users list");
    }
    if person.role == Some(Role::Admin) && policies.protect_admins() {
        return Some("Organization administrators are protected");
    }
    if person.role == Some(Role::Guest) && policies.guest_handling() == GuestHandling::ReportOnly {
        return Some("Guests are report-only under the current policy");
    }
    if person
        .date_added
        .is_some_and(|day| recent(day, as_of, policies.new_hire_grace_days()))
    {
        return Some("This person is in the new hire grace period");
    }
    if person.seat.is_paid()
        && person
            .paid_seat_date_assigned
            .is_some_and(|day| recent(day, as_of, policies.new_paid_seat_grace_days()))
    {
        return Some("This seat is in the new paid seat grace period");
    }
    None
}

fn evaluate(
    person: &Person,
    header: &HeaderReport,
    config: &Config,
    as_of: Date,
) -> Recommendation {
    let policies = config.policies();
    let profile = config.directory.entry(&person.email, as_of);
    let groups = profile.and_then(|entry| entry.groups.as_ref());
    let protected = groups.is_some_and(|g| !g.is_disjoint(policies.protected_groups()));
    if let Some(reason) = protection(person, policies, as_of)
        .or_else(|| protected.then_some("A directory group protects this person's seat"))
    {
        return Recommendation::keep(
            person.email.clone(),
            person.seat,
            Reason::new(reason).expect("protection reasons are non-empty"),
            Confidence::High,
        );
    }

    let mut gaps = person.gaps.clone();
    if let Some(activity) = &config.activity {
        let windows = config.inactivity_days();
        let days = windows
            .for_product(Product::Design)
            .max(windows.for_product(Product::FigJam));
        match config.directory.verified_id(&person.email, as_of) {
            None => gaps.push(EvidenceGap::ActivityIdentity),
            Some(id) => {
                if let Some(&date) = activity.latest.get(id).filter(|d| recent(**d, as_of, days)) {
                    gaps.push(EvidenceGap::FileActivity { date });
                }
            }
        }
    }
    let department = profile.and_then(|entry| entry.department.as_ref());
    if (!policies.protected_groups().is_empty() && groups.is_none())
        || (!policies.minimum_seat_by_department().is_empty() && department.is_none())
    {
        gaps.push(EvidenceGap::Directory);
    }
    gaps.extend(header.activity_gaps());
    if !gaps.is_empty() {
        return review(person, gaps);
    }

    validate_dates(person, policies, as_of, &mut gaps);
    if !gaps.is_empty() {
        return review(person, gaps);
    }

    let latest = person
        .usage
        .iter()
        .flat_map(|usage| [usage.last_seen, usage.last_edit])
        .flatten()
        .max();
    match latest {
        None => review(person, vec![EvidenceGap::NoActivity]),
        Some(latest) => {
            let floor = department.and_then(|d| policies.minimum_seat_by_department().get(d));
            evaluate_activity(
                person,
                config.inactivity_days(),
                as_of,
                latest,
                floor.copied(),
            )
        }
    }
}

fn validate_dates(person: &Person, policies: &Policies, as_of: Date, gaps: &mut Vec<EvidenceGap>) {
    for (column, date, required) in [
        (
            DATE_ADDED,
            person.date_added,
            policies.new_hire_grace_days() > 0,
        ),
        (
            PAID_SEAT_DATE_ASSIGNED,
            person.paid_seat_date_assigned,
            person.seat.is_paid() && policies.new_paid_seat_grace_days() > 0,
        ),
    ] {
        if let Some(date) = date {
            check_future(gaps, column, date, as_of);
        } else if required {
            gaps.push(EvidenceGap::ValueMissing {
                column: column.into(),
            });
        }
    }
    for usage in &person.usage {
        let product = usage.product;
        if let Some(date) = usage.last_seen {
            check_future(gaps, product.last_seen_column(), date, as_of);
        }
        if let (Some(column), Some(date)) = (product.last_edit_column(), usage.last_edit) {
            check_future(gaps, column, date, as_of);
        }
    }
}

fn evaluate_activity(
    person: &Person,
    windows: InactivityDays,
    as_of: Date,
    latest: Date,
    floor: Option<Seat>,
) -> Recommendation {
    let mut requirements = Vec::new();
    let mut evidence = Vec::new();
    let mut missing_edits = Vec::new();
    for usage in &person.usage {
        let product = usage.product;
        let days = windows.for_product(product);
        // Before July 2026, Figma recorded Make activity in the Design columns.
        // Either product's window can make that combined evidence relevant.
        if product == Product::Design
            && [usage.last_edit, usage.last_seen]
                .into_iter()
                .flatten()
                .any(|day| {
                    day < date(2026, 7, 1)
                        && recent(day, as_of, days.max(windows.for_product(Product::Make)))
                })
        {
            requirements.push(Requirement::Unknown {
                product,
                reason: "Before July 2026, Design dates could also reflect Figma Make activity",
            });
            continue;
        }

        let (activity, date) =
            if let Some(date) = usage.last_edit.filter(|d| recent(*d, as_of, days)) {
                (Activity::Edit, date)
            } else if let Some(date) = usage.last_seen.filter(|d| recent(*d, as_of, days)) {
                if let (Some(column), None) = (product.last_edit_column(), usage.last_edit) {
                    missing_edits.push(EvidenceGap::ValueMissing {
                        column: column.into(),
                    });
                }
                (Activity::Seen, date)
            } else {
                continue;
            };
        requirements.push(requirement_for(product, activity));
        let kind = match activity {
            Activity::Edit => "edit",
            Activity::Seen => "use",
        };
        evidence.push(format!("{product} {kind} on {date} ({days}-day window)"));
    }

    let target = match minimum_seat(requirements) {
        Ok(target) => target,
        Err(error) if error.unknown.is_empty() => {
            return review(person, vec![EvidenceGap::ConflictingRequirements]);
        }
        Err(error) => {
            let gaps = error
                .unknown
                .into_iter()
                .map(|(product, detail)| EvidenceGap::UnknownSeatRequirement { product, detail })
                .collect();
            return review(person, gaps);
        }
    };
    if target.cost_rank() < person.seat.cost_rank() && !missing_edits.is_empty() {
        return review(person, missing_edits);
    }

    let (mut reason, confidence) = if evidence.is_empty() {
        (
            format!(
                "All recorded activity falls outside the configured product windows; last activity on {latest}"
            ),
            Confidence::Medium,
        )
    } else {
        (
            format!("Recent activity: {}", evidence.join("; ")),
            Confidence::High,
        )
    };
    let target = if let Some(floor) = floor.filter(|s| s.cost_rank() > target.cost_rank()) {
        reason.push_str(&format!("; department policy requires at least {floor}"));
        floor
    } else {
        target
    };
    let reason = Reason::new(reason).expect("activity reasons are non-empty");
    if target == person.seat {
        Recommendation::keep(person.email.clone(), person.seat, reason, confidence)
    } else {
        let change = SeatChange::new(person.email.clone(), person.seat, target)
            .expect("the target differs from the current seat");
        Recommendation::change(change, reason, confidence)
    }
}

fn check_future(gaps: &mut Vec<EvidenceGap>, column: &str, date: Date, as_of: Date) {
    if date > as_of {
        gaps.push(EvidenceGap::FutureDate {
            column: column.into(),
            date,
        });
    }
}

fn review(person: &Person, gaps: Vec<EvidenceGap>) -> Recommendation {
    let gaps = EvidenceGaps::new(gaps).expect("review requires a specific evidence gap");
    let reason = Reason::new(format!("Manual review: {}", gaps.as_slice()[0]))
        .expect("review reasons are non-empty");
    Recommendation::needs_review(person.email.clone(), person.seat, reason, gaps)
}
