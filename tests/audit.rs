//! End-to-end checks of the People importer and read-only audit policies.

use jiff::civil::date;
use seatwise::people::{HeaderError, REQUIRED_COLUMNS, Role, RowError, activity_columns};
use seatwise::{
    Config, Decision, EvidenceGap, ImportError, Recommendation, Seat, audit, read_people,
};

fn export(overrides: &[(&str, &str)]) -> String {
    let columns: Vec<_> = REQUIRED_COLUMNS
        .into_iter()
        .chain(activity_columns())
        .collect();
    let mut values = vec![""; columns.len()];
    values[..7].copy_from_slice(&[
        "Ada Example",
        "ada@example.com",
        "member",
        "2025-01-01",
        "Full",
        "2025-01-01",
        "true",
    ]);
    for &(column, value) in overrides {
        values[columns.iter().position(|&name| name == column).unwrap()] = value;
    }
    format!("{}\n{}\n", columns.join(","), values.join(","))
}

fn run(csv: &str, config: &str) -> Vec<Recommendation> {
    let people = read_people(csv.as_bytes()).unwrap();
    let config = Config::from_toml_str(config).unwrap();
    audit(&people, &config, date(2026, 12, 31))
}

fn gaps(rec: &Recommendation) -> &[EvidenceGap] {
    let Decision::NeedsReview { gaps } = rec.decision() else {
        panic!("expected manual review, got {:?}", rec.decision());
    };
    gaps.as_slice()
}

#[test]
fn group_protection_and_department_floors_require_evidence_and_preserve_activity() {
    let cfg = Config::from_toml_str(
        r#"
        [policies]
        protected_groups = ["Ops"]
        minimum_seat_by_department = { Product = "Dev" }
    "#,
    )
    .unwrap();
    let header = "as_of,email,figma_user_id,email_verified,department,groups\n";
    let evaluate = |date, groups, edit| {
        let csv = format!("{header}{date},ADA@example.com,42,true,product,{groups}\n");
        let config = cfg.clone().with_directory(csv.as_bytes()).unwrap();
        let people = read_people(export(&[("last_edit_figma", edit)]).as_bytes()).unwrap();
        audit(&people, &config, jiff::civil::date(2026, 12, 31)).remove(0)
    };
    let old = "2025-08-31";
    let day = "2026-12-31";
    let protected = evaluate(day, "Experts; OPS", old);
    assert!(matches!(protected.decision(), Decision::Keep { .. }));
    assert!(protected.reason().as_str().contains("group"));
    let floor = evaluate(day, "-", old);
    assert!(
        matches!(floor.decision(), Decision::Change { change, .. } if change.target() == Seat::Dev)
    );
    assert!(floor.reason().as_str().contains("department"));
    assert!(matches!(
        evaluate(day, "-", day).decision(),
        Decision::Keep { .. }
    ));
    assert_eq!(gaps(&evaluate(day, "", old)), &[EvidenceGap::Directory]);
    assert_eq!(gaps(&evaluate(old, "-", old)), &[EvidenceGap::Directory]);
    assert_eq!(gaps(&evaluate(day, "-", "")), &[EvidenceGap::NoActivity]);
    for duplicate in ["ADA@example.com,43", "other@example.com,42"] {
        let csv =
            format!("{header}{day},ada@example.com,42,true,Ops,-\n{day},{duplicate},true,Ops,-");
        assert!(cfg.clone().with_directory(csv.as_bytes()).is_err());
    }
    assert!(Config::from_toml_str("[policies]\nprotected_groups=['Ops',' OPS ']").is_err());
}

#[test]
fn quoted_reordered_fields_and_utc_timestamps_are_normalized() {
    let csv = "\u{feff} email ,role,name,seat_type,scim_provisioned,date_added,paid_seat_date_assigned,last_seen_dev_mode,teams\r\n\
        ADA@Example.COM ,Member,\"Example, \"\"Ada\"\"\nTeam\",dEv,YES,2024-02-29,2025-03-04 12:34:56 UTC,2026-12-02T00:15:00.000+01:00,\"A,B\"\r\n";
    let people = read_people(csv.as_bytes()).unwrap();
    let person = &people.rows()[0];
    assert_eq!(person.name, "Example, \"Ada\"\nTeam");
    assert_eq!(person.email.as_str(), "ada@example.com");
    assert_eq!(person.role, Some(Role::Member));
    assert_eq!(person.seat, Seat::Dev);
    assert_eq!(person.scim_provisioned, Some(true));
    assert_eq!(person.date_added, Some(date(2024, 2, 29)));
    assert_eq!(person.paid_seat_date_assigned, Some(date(2025, 3, 4)));
    let usage = person
        .usage
        .iter()
        .find(|u| u.product == seatwise::Product::DevMode)
        .unwrap();
    assert_eq!(usage.last_seen, Some(date(2026, 12, 1)));
}

#[test]
fn unusable_headers_and_unreadable_streams_fail_the_whole_import() {
    let csv = export(&[]);
    let header = csv.lines().next().unwrap();
    assert!(matches!(
        read_people(header.as_bytes()),
        Err(ImportError::Empty)
    ));
    assert!(matches!(
        read_people("email,role\n".as_bytes()),
        Err(ImportError::Header(HeaderError::MissingRequired(_)))
    ));
    assert!(matches!(
        read_people(format!("{header}, email \n").as_bytes()),
        Err(ImportError::Header(HeaderError::Duplicate(_)))
    ));
    let mut invalid = csv.into_bytes();
    invalid.extend_from_slice(b"\xff\n");
    assert!(matches!(
        read_people(&invalid[..]),
        Err(ImportError::Csv(_))
    ));
}

#[test]
fn quarantine_includes_every_duplicate_even_when_one_has_a_bad_seat() {
    let mut csv = export(&[]);
    for (email, seat) in [
        ("bad-address", "Full"),
        (" ADA@EXAMPLE.COM ", "Dev"),
        ("bea@example.com", "Full"),
        ("bea@example.com", "Unknown"),
        ("cy@example.com", "Full"),
    ] {
        let row = export(&[
            ("email", email),
            ("seat_type", seat),
            ("last_seen_dev_mode", "2026-12-30"),
        ]);
        csv.push_str(row.split_once('\n').unwrap().1);
    }
    csv.push_str("short,row\n");
    let people = read_people(csv.as_bytes()).unwrap();
    let quarantine: Vec<_> = people
        .quarantined()
        .iter()
        .map(|r| (r.record, &r.reason))
        .collect();
    assert_eq!(
        quarantine,
        [
            (2, &RowError::DuplicateEmail),
            (3, &RowError::InvalidEmail),
            (4, &RowError::DuplicateEmail),
            (5, &RowError::DuplicateEmail),
            (6, &RowError::InvalidSeat),
            (
                8,
                &RowError::WrongWidth {
                    expected: 22,
                    found: 2
                }
            ),
        ]
    );
    let results = audit(&people, &Config::default(), date(2026, 12, 31));
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].user().as_str(), "cy@example.com");
    assert_eq!(results[0].proposed_change().unwrap().target(), Seat::Dev);
}

#[test]
fn no_dates_and_recent_views_without_edit_evidence_are_not_downgrades() {
    assert_eq!(gaps(&run(&export(&[]), "")[0]), &[EvidenceGap::NoActivity]);
    let csv = export(&[
        ("last_seen_figma", "2026-12-30"),
        ("last_seen_dev_mode", "2026-12-29"),
    ]);
    assert_eq!(
        gaps(&run(&csv, "")[0]),
        &[EvidenceGap::ValueMissing {
            column: "last_edit_figma".into()
        }]
    );
    let view = export(&[
        ("seat_type", "View"),
        ("paid_seat_date_assigned", ""),
        ("last_seen_figma", "2026-12-30"),
    ]);
    assert!(matches!(
        run(&view, "")[0].decision(),
        Decision::Keep { .. }
    ));
}

#[test]
fn missing_and_unrecognized_activity_headers_block_otherwise_supported_changes() {
    let csv = export(&[("last_seen_dev_mode", "2026-12-29")])
        .replace("last_edit_weave", "last_edit_future");
    assert_eq!(
        gaps(&run(&csv, "")[0]),
        &[
            EvidenceGap::ColumnMissing {
                column: "last_edit_weave".into()
            },
            EvidenceGap::UnknownActivityColumn {
                column: "last_edit_future".into()
            },
        ]
    );
}

#[test]
fn invalid_or_future_evidence_and_missing_grace_dates_need_review() {
    for (column, value) in [
        ("last_edit_figma", "2026-02-29"),
        ("last_seen_buzz", "not a date"),
        ("date_added", ""),
        ("paid_seat_date_assigned", ""),
        ("role", "pending"),
        ("scim_provisioned", "?"),
    ] {
        let csv = export(&[("last_edit_figjam", "2026-12-30"), (column, value)]);
        assert!(gaps(&run(&csv, "")[0])[0].to_string().contains(column));
    }
    for column in ["date_added", "paid_seat_date_assigned", "last_seen_weave"] {
        let csv = export(&[("last_edit_figjam", "2026-12-30"), (column, "2027-01-01")]);
        assert!(matches!(
            gaps(&run(&csv, "")[0]),
            [EvidenceGap::FutureDate { .. }]
        ));
    }
}

#[test]
fn per_product_windows_and_grace_periods_expire_at_the_boundary() {
    let config = "[inactivity_days]\ndesign = 30\n";
    let csv = export(&[
        ("last_edit_figma", "2026-12-01"),
        ("last_edit_figjam", "2026-12-01"),
        ("paid_seat_date_assigned", "2026-12-01"),
    ]);
    let results = run(&csv, config);
    assert_eq!(results[0].proposed_change().unwrap().target(), Seat::Collab);
    assert!(
        results[0]
            .reason()
            .as_str()
            .contains("FigJam edit on 2026-12-01")
    );
    assert!(matches!(run(&csv, "")[0].decision(), Decision::Keep { .. }));
    for column in ["date_added", "paid_seat_date_assigned"] {
        let csv = export(&[(column, "2026-12-02"), ("last_seen_dev_mode", "2026-12-30")]);
        assert!(matches!(run(&csv, "")[0].decision(), Decision::Keep { .. }));
        let config = "[policies]\nnew_hire_grace_days = 0\nnew_paid_seat_grace_days = 0";
        assert_eq!(
            run(&csv, config)[0].proposed_change().unwrap().target(),
            Seat::Dev
        );
    }
}

#[test]
fn ambiguous_products_and_legacy_make_activity_override_known_requirements() {
    for column in [
        "last_edit_slides",
        "last_seen_sites",
        "last_edit_weave",
        "last_seen_make",
        "last_edit_buzz",
    ] {
        let csv = export(&[(column, "2026-12-30"), ("last_edit_figjam", "2026-12-28")]);
        assert!(matches!(
            gaps(&run(&csv, "")[0]),
            [EvidenceGap::UnknownSeatRequirement { .. }]
        ));
    }
    let config = "[inactivity_days]\nmake = 365";
    let csv = export(&[("last_edit_figma", "2026-06-30")]);
    assert!(run(&csv, config)[0].needs_human_review());
    let csv = export(&[("last_edit_figma", "2026-07-01")]);
    assert_eq!(
        run(&csv, config)[0].proposed_change().unwrap().target(),
        Seat::View
    );
}

#[test]
fn provider_and_apply_settings_do_not_filter_or_truncate_audit_proposals() {
    let mut csv = export(&[
        ("last_seen_dev_mode", "2026-12-31"),
        ("last_edit_figjam", "2026-12-30"),
    ]);
    let second = export(&[
        ("email", "bea@example.com"),
        ("seat_type", "View"),
        ("paid_seat_date_assigned", ""),
        ("last_edit_figma", "2026-12-30"),
        ("scim_provisioned", "false"),
    ]);
    csv.push_str(second.split_once('\n').unwrap().1);
    let defaults = run(&csv, "");
    assert_eq!(defaults[0].proposed_change().unwrap().target(), Seat::Dev);
    assert_eq!(defaults[1].proposed_change().unwrap().target(), Seat::Full);
    for mode in ["identity_provider", "figma_direct"] {
        let config = format!(
            "mode = '{mode}'\nfigma_plan = 'enterprise'\n\
             [safety]\ndry_run = false\nmax_changes_per_run = 1\n\
             [policies]\napply_downgrades = true\napply_upgrades = true"
        );
        assert_eq!(run(&csv, &config), defaults);
    }
}

#[test]
fn guest_and_protection_policies_cannot_be_bypassed_by_case() {
    let guest = export(&[("role", "Guest"), ("last_edit_figjam", "2026-12-30")]);
    assert!(matches!(
        run(&guest, "")[0].decision(),
        Decision::Keep { .. }
    ));
    assert!(run(&guest, "[policies]\nguest_handling = 'exclude'").is_empty());
    assert_eq!(
        run(&guest, "[policies]\nguest_handling = 'include'")[0]
            .proposed_change()
            .unwrap()
            .target(),
        Seat::Collab
    );
    let admin = export(&[("role", "ADMIN"), ("last_edit_figjam", "2026-12-30")]);
    assert!(matches!(
        run(&admin, "")[0].decision(),
        Decision::Keep { .. }
    ));
    let config = "[policies]\nprotect_admins = false";
    assert!(run(&admin, config)[0].proposed_change().is_some());
    let config = format!("{config}\nprotected_users = ['ADA@example.com']");
    assert!(matches!(
        run(&admin, &config)[0].decision(),
        Decision::Keep { .. }
    ));
}
