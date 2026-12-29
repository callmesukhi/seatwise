//! Keeps the files in `examples/` valid and synthetic.

use std::collections::BTreeSet;

use seatwise::people::{self, EMAIL, SEAT_TYPE};
use seatwise::{Config, Seat, UserEmail};

const EXAMPLE_CONFIG: &str = include_str!("../examples/seatwise.toml");
const SAMPLE_PEOPLE: &str = include_str!("../examples/people.sample.csv");

/// Domains reserved for documentation by RFC 2606.
const RESERVED_DOMAINS: [&str; 3] = ["example.com", "example.net", "example.org"];

#[test]
fn example_config_is_valid_and_shows_the_defaults() {
    let config = Config::from_toml_str(EXAMPLE_CONFIG).expect("example config is valid");
    assert_eq!(config, Config::default());
}

fn sample_rows() -> (Vec<&'static str>, Vec<Vec<&'static str>>) {
    // The sample deliberately avoids quoting so it can be split on commas.
    assert!(!SAMPLE_PEOPLE.contains('"'));
    let mut lines = SAMPLE_PEOPLE.lines();
    let header: Vec<_> = lines.next().expect("header row").split(',').collect();
    let rows = lines.map(|line| line.split(',').collect()).collect();
    (header, rows)
}

#[test]
fn sample_people_csv_has_a_complete_header() {
    let (header, _) = sample_rows();
    let report = people::validate_header(header.iter().copied()).expect("valid header");
    assert!(report.missing_activity_columns().is_empty());
}

#[test]
fn sample_people_csv_uses_only_synthetic_people_and_valid_seats() {
    let (header, rows) = sample_rows();
    let column = |name| header.iter().position(|c| *c == name).unwrap();
    let (email_col, seat_col) = (column(EMAIL), column(SEAT_TYPE));

    let mut seats = BTreeSet::new();
    for row in &rows {
        assert_eq!(
            row.len(),
            header.len(),
            "row has the wrong number of fields: {row:?}"
        );
        let email = UserEmail::parse(row[email_col]).expect("valid email");
        let domain = email.as_str().rsplit_once('@').unwrap().1;
        assert!(
            RESERVED_DOMAINS.contains(&domain),
            "{email} is not a reserved example domain"
        );
        let seat: Seat = row[seat_col].parse().expect("valid seat");
        seats.insert(seat.as_str());
    }
    assert_eq!(
        seats.len(),
        Seat::ALL.len(),
        "the sample covers every seat type"
    );
}
