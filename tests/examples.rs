//! Keeps the files in `examples/` valid and synthetic.

use std::collections::BTreeSet;

use seatwise::{Config, Decision, Seat, audit, read_people};

const EXAMPLE_CONFIG: &str = include_str!("../examples/seatwise.toml");
const SAMPLE_PEOPLE: &str = include_str!("../examples/people.sample.csv");

/// Domains reserved for documentation by RFC 2606.
const RESERVED_DOMAINS: [&str; 3] = ["example.com", "example.net", "example.org"];

#[test]
fn example_config_is_valid_and_shows_the_defaults() {
    let config = Config::from_toml_str(EXAMPLE_CONFIG).expect("example config is valid");
    assert_eq!(config, Config::default());
}

#[test]
fn sample_people_csv_is_complete_and_synthetic() {
    let people = read_people(SAMPLE_PEOPLE.as_bytes()).unwrap();
    assert!(people.header().activity_gaps().next().is_none());
    assert!(people.quarantined().is_empty());

    let mut seats = BTreeSet::new();
    for person in people.rows() {
        assert!(person.gaps.is_empty(), "{:?}", person.gaps);
        let email = &person.email;
        let domain = email.as_str().rsplit_once('@').unwrap().1;
        assert!(
            RESERVED_DOMAINS.contains(&domain),
            "{email} is not a reserved example domain"
        );
        seats.insert(person.seat.as_str());
    }
    assert_eq!(
        seats.len(),
        Seat::ALL.len(),
        "the sample covers every seat type"
    );
}

#[test]
fn sample_audit_proposes_only_supported_changes() {
    let people = read_people(SAMPLE_PEOPLE.as_bytes()).unwrap();
    let results = audit(&people, &Config::default(), "2026-12-20".parse().unwrap());
    let changes: Vec<_> = results
        .iter()
        .filter_map(|rec| rec.proposed_change())
        .map(|change| (change.user().as_str(), change.current(), change.target()))
        .collect();
    assert_eq!(
        changes,
        [
            ("casey@example.com", Seat::Full, Seat::Dev),
            ("emery@example.com", Seat::Full, Seat::View),
            ("finley@example.com", Seat::Collab, Seat::View),
        ]
    );
    let reviews: Vec<_> = results
        .iter()
        .filter(|rec| rec.needs_human_review())
        .map(|rec| rec.user().as_str())
        .collect();
    assert_eq!(
        reviews,
        [
            "devon@example.com",
            "indy@example.com",
            "jules@example.com",
            "lee@example.com"
        ]
    );
    assert_eq!(
        results
            .iter()
            .filter(|rec| matches!(rec.decision(), Decision::Keep { .. }))
            .count(),
        5
    );
}
