//! Keeps the files in `examples/` valid and synthetic.

use std::collections::BTreeSet;

use seatwise::apps::portfolio::Workspace;
use seatwise::{Config, Decision, Seat, audit, read_people};

const EXAMPLE_CONFIG: &str = include_str!("../examples/seatwise.toml");
const SAMPLE_PEOPLE: &str = include_str!("../examples/people.sample.csv");

/// Domains reserved for documentation by RFC 2606.
const RESERVED_DOMAINS: [&str; 3] = ["example.com", "example.net", "example.org"];

fn workspace<'a>(files: &[(&'a str, &'a str)]) -> Result<Workspace<'a>, String> {
    Workspace::from_files(files.iter().map(|&(name, text)| (name, text.as_bytes())))
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

#[test]
fn offline_reviewers_record_only_explicit_decisions_against_the_named_assignment() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    use serde_json::json;
    let mut file = json!({
        "kind":"manual_review_decisions", "version":1, "audit_sha256":"ab".repeat(32),
        "items":[
            {"proposal":{"profile":"east","record":2,"license":"pro","target":"basic","action":"downgrade","owner":"manual","access_loss_review":false},"decision":"pending","reference":null},
            {"proposal":{"profile":"west","record":2,"license":"paid","target":null,"action":"suspend","owner":"okta","access_loss_review":true},"decision":"pending","reference":null}
        ]
    });
    let mut sheet = DecisionSheet::parse(file.to_string().as_bytes()).unwrap();
    assert!(
        sheet
            .record("west", 2, Decision::Accepted, Some("case-1"))
            .is_err()
    );
    assert!(
        sheet
            .record("west", 3, Decision::Declined, Some("case-1"))
            .is_err()
    );
    assert!(sheet.record("east", 2, Decision::Accepted, None).is_err());
    assert!(
        sheet
            .items()
            .iter()
            .all(|i| i.decision == Decision::Pending)
    );
    sheet
        .record("west", 2, Decision::AcceptedAccessLoss, Some("case-1"))
        .unwrap();
    sheet
        .record("east", 2, Decision::Declined, Some("case-2"))
        .unwrap();
    assert!(
        sheet
            .record("east", 2, Decision::Pending, Some("case-3"))
            .is_err()
    );
    let roundtrip = DecisionSheet::parse(&sheet.to_json().unwrap()).unwrap();
    assert_eq!(roundtrip.items()[0].decision, Decision::Declined);
    assert_eq!(roundtrip.items()[1].reference.as_deref(), Some("case-1"));

    file["items"][0]["reference"] = json!("case-1");
    file["items"][0]["decision"] = json!({"accepted":null});
    assert!(DecisionSheet::parse(file.to_string().as_bytes()).is_err());
    let proposal = file["items"][0]["proposal"].take();
    file["items"][0] = json!([proposal, "accepted", "case-1"]);
    assert!(DecisionSheet::parse(file.to_string().as_bytes()).is_err());
}

#[test]
fn profile_replies_must_match_every_movement_before_any_decision_is_copied() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    use serde_json::json;
    let item = |profile: &str, record| {
        json!({
            "proposal":{"profile":profile,"record":record,"license":"paid","target":null,
                        "action":"suspend","owner":"okta","access_loss_review":true},
            "decision":"pending","reference":null
        })
    };
    let template = json!({
        "kind":"manual_review_decisions", "version":1, "audit_sha256":"ab".repeat(32),
        "items":[item("east",2),item("east",4),item("west",2)]
    });
    let parse = |v: &serde_json::Value| DecisionSheet::parse(v.to_string().as_bytes()).unwrap();
    let mut combined = parse(&template);
    let mut east = parse(&template).into_profile("east").unwrap();
    assert!(parse(&template).into_profile("unknown").is_err());
    east.record("east", 2, Decision::AcceptedAccessLoss, Some("case-2"))
        .unwrap();
    let reply = serde_json::to_value(&east).unwrap();
    assert_eq!(reply["items"].as_array().unwrap().len(), 2);
    assert!(!reply.to_string().contains("west"));
    for (field, value) in [
        ("/audit_sha256", json!("cd".repeat(32))),
        ("/items/1/proposal/owner", json!("entra")),
        ("/items", json!([reply["items"][0]])),
        ("/items", template["items"].clone()),
    ] {
        let mut changed = reply.clone();
        *changed.pointer_mut(field).unwrap() = value;
        assert!(combined.merge_profile("east", parse(&changed)).is_err());
        assert_eq!(serde_json::to_value(&combined).unwrap(), template);
    }
    combined.merge_profile("east", east).unwrap();
    assert!(
        combined
            .merge_profile("east", parse(&template).into_profile("east").unwrap())
            .is_err()
    );
    assert_eq!(combined.items()[0].decision, Decision::AcceptedAccessLoss);
    assert_eq!(combined.items()[0].reference.as_deref(), Some("case-2"));
    assert!(
        combined.items()[1..]
            .iter()
            .all(|i| i.decision == Decision::Pending)
    );
    assert!(combined.into_profile("east").is_err());
}

#[test]
fn workspace_blocks_oversized_inventories_before_parsing_or_falling_back() {
    use seatwise::apps::portfolio::InputStatus;
    let day = jiff::civil::date(2026, 12, 20);
    let oversized = vec![0; 64 * 1024 * 1024 + 1];
    let inputs: [(&str, &[u8]); 5] = [
        ("seatwise.d/first.toml", b"version=1\napplication='custom'\nworkspace='first'\ninbox='incoming'\n[policy]"),
        ("incoming/people-2026-12-20.csv", &oversized),
        ("incoming/people-2026-12-19.csv", b"email,license,assigned_on,protected,last_active\njo@example.com,pro,2025-01-01,true,\n"),
        ("seatwise.d/fixed.toml", b"version=1\napplication='custom'\nworkspace='fixed'\ncsv='saved.csv'\nas_of='2026-12-20'\n[policy]"),
        ("saved.csv", &oversized),
    ];
    let workspace = Workspace::from_files(inputs).unwrap();
    let check = workspace.check_scheduled(day, None, None).unwrap();
    assert_eq!(check.profiles["first"], InputStatus::Unreadable);
    assert_eq!(check.profiles["fixed"], InputStatus::Unreadable);
    assert!(workspace.scheduled(day).is_err());
}

#[test]
fn scheduled_check_reports_all_delivery_issues_without_evaluating_a_subset() {
    use seatwise::apps::portfolio::{CheckBlocker, History, InputStatus};
    use serde_json::json;

    let day = jiff::civil::date(2026, 12, 20);
    let profile = |key: &str, source: &str| {
        format!("version=1\napplication='custom'\nworkspace='{key}'\n{source}\n[policy]\n")
    };
    let present = profile("live", "inbox='private'");
    let absent = profile("absent", "csv='secret.csv'\nas_of='2026-12-20'");
    let stale = profile("stale", "csv='old.csv'\nas_of='2026-12-12'");
    let late = profile("late", "inbox='late'");
    let missing = profile("unset", "");
    let valid = "email,license,assigned_on,protected,last_active\n\
                 jo@example.com,pro,2025-01-01,true,\n";
    let files = [
        ("seatwise.d/first.toml", present.as_str()),
        ("private/people-2026-12-20.csv", valid),
        ("private/people-2026-12-19.csv", "bad"),
        ("seatwise.d/absent.toml", &absent),
        ("seatwise.d/stale.toml", &stale),
        ("seatwise.d/late.toml", &late),
        ("late/people-2026-12-21.csv", "bad"),
        ("seatwise.d/unset.toml", &missing),
    ];
    let saved = workspace(&files).unwrap();
    let check = saved.check_scheduled(day, None, None).unwrap();
    assert!(!check.ready());
    assert_eq!(
        check.json(),
        json!({
            "kind":"portfolio_check", "version":1, "run_date":"2026-12-20",
            "ready":false, "blocked_at":"inputs", "scheduled_attention":null,
            "profiles":{"first":"input_only","absent":"unreadable","stale":"invalid_date",
                        "late":"inbox_unavailable","unset":"missing_source"}
        })
    );
    let single = workspace(&files[..3]).unwrap();
    let mismatch = single
        .check_scheduled(day, day.yesterday().ok(), None)
        .unwrap();
    assert_eq!(mismatch.profiles["first"], InputStatus::InvalidDate);
    let good = single.check_scheduled(day, Some(day), None).unwrap();
    assert_eq!(good.scheduled_attention, Ok(false));
    assert_eq!(good.profiles["first"], InputStatus::Checked);
    let mut history = History::new(day);
    assert!(saved.check_scheduled(day, None, Some(&history)).is_err());
    history
        .add(&single.scheduled(day).unwrap().summary_json)
        .unwrap();
    let drift = saved.check_scheduled(day, None, Some(&history)).unwrap();
    assert_eq!(drift.scheduled_attention, Err(CheckBlocker::Scope));
    assert_eq!(drift.json()["scope"], json!({"missing":0,"unexpected":4}));
    assert_eq!(drift.profiles, check.profiles);
    assert!(
        single
            .check_scheduled(day.yesterday().unwrap(), None, Some(&history))
            .is_err()
    );

    let duplicate = profile("other", "inbox='private'");
    let overlap = workspace(&[files[0], files[1], ("seatwise.d/other.toml", &duplicate)]).unwrap();
    let blocked = overlap.check_scheduled(day, None, None).unwrap();
    assert_eq!(blocked.scheduled_attention, Err(CheckBlocker::Inputs));
    assert_eq!(blocked.profiles["other"], InputStatus::InvalidEvidence);
    assert_eq!(blocked.profiles["first"], InputStatus::InputOnly);
    assert!(overlap.scheduled(day).is_err());
}

#[test]
fn connector_replay_counts_normalized_changes_even_for_retained_assignments() {
    use seatwise::apps::{ConnectorComparison, ConnectorInput, SourceKind};
    let saved = workspace(&[(
        "seatwise.d/workshop.toml",
        include_str!("../examples/connector.toml"),
    )])
    .unwrap();
    let signals = include_str!("../examples/connector.signals.csv");
    let grants = include_str!("../examples/connector.grants.csv");
    let compare = |input, reference: &str, candidate: &str| {
        saved.compare_connector(
            "workshop",
            input,
            include_bytes!("../examples/connector.roster.csv"),
            reference.as_bytes(),
            candidate.as_bytes(),
            jiff::civil::date(2026, 1, 31),
        )
    };
    let report = ConnectorInput::Report {
        kind: SourceKind::Collector,
        period: 120,
    };
    let bound = ConnectorInput::BoundFlat;
    for (input, original) in [(report, signals), (bound, grants)] {
        let mut lines: Vec<_> = original.lines().collect();
        lines[1..].reverse();
        let reordered = lines.join("\r\n").replace("tay@", "TAY@");
        assert!(compare(input, original, &reordered).unwrap().matches());
        assert!(
            compare(
                input,
                original,
                &reordered.replace("2026-01-31", "2026-01-30")
            )
            .is_err()
        );
    }
    let changed = signals
        .replace("2025-10-09", "2025-10-08")
        .replace("2025-10-12", "2025-10-11")
        .replace("2025-10-16,", "2025-10-16,2025-10-01");
    let difference = compare(report, signals, &changed).unwrap();
    assert!(!difference.matches());
    assert!(matches!(
        difference,
        ConnectorComparison::Report {
            assignments: 4,
            changed_assignments: 2,
            ..
        }
    ));
    assert!(compare(report, signals, &signals.replace("app-9", "other")).is_err());

    let extra = "2026-01-31,custom,other,second,u1,li@example.com,pro,direct,direct,elsewhere,a1\n";
    let outside = format!("{}\n{extra}", grants.trim_end());
    let replacement = grants.replace("assignment-3", "alternate-3");
    for (before, after, count) in [
        (grants, outside.as_str(), 1),
        (outside.as_str(), replacement.as_str(), 2),
        (grants, replacement.as_str(), 1),
    ] {
        let result = compare(bound, before, after).unwrap();
        assert!(!result.matches());
        assert!(matches!(result, ConnectorComparison::BoundFlat {
            changed_authorities, candidate_reconciled: true, ..
        } if changed_authorities == count));
    }
    let swap = grants.replace("app-9", "other");
    assert!(compare(bound, &swap, &swap).is_err());
    assert!(matches!(
        compare(bound, grants, &swap).unwrap(),
        ConnectorComparison::BoundFlat {
            changed_authorities: 1,
            candidate_reconciled: false,
            ..
        }
    ));
}

#[test]
fn directory_replay_includes_nested_groups_and_mixed_grants_outside_the_subscription() {
    use std::collections::BTreeMap;

    let profile = "version=1\napplication='custom'\nworkspace='ops'\naccount='demo'\n\
        grants={assignments='roles.csv',memberships='users.csv',group_links='links.csv',flat={bound='other.csv'}}\n\
        [policy]\nowner='hybrid'\ncoverage_days=180\nlicenses.pro.inactive='keep'";
    let saved = workspace(&[("seatwise.d/ops.toml", profile)]).unwrap();
    let roster = b"account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        demo,app-1,lee@example.com,pro,2025-01-01,true,idp,d1,2025-03-01\n";
    let assignments = "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-01-31,idp,engineering,okta,group,custom,ops,pro\n\
        2026-01-31,idp,reporting,okta,group,gong,sales,paid\n";
    let members = "as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-01-31,idp,engineering,d1,lee@example.com,false\n\
        2026-01-31,idp,reporting,d2,jo@example.com,true\n\
        2026-01-31,idp,west,d2,jo@example.com,false\n";
    let links = "as_of,authority_id,child_group_id,parent_group_id\n\
        2026-01-31,idp,west,reporting\n";
    let flat = "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-31,custom,elsewhere,other,app-3,tay@example.com,pro,direct,direct,vendor,a1\n";
    let reference = BTreeMap::from([
        ("assignments", assignments.to_owned()),
        ("memberships", members.to_owned()),
        ("group-links", links.to_owned()),
        ("bound-flat", flat.to_owned()),
    ]);
    let compare = |before: &BTreeMap<&str, String>, after: &BTreeMap<&str, String>| {
        saved.compare_directory("ops", roster, before, after, jiff::civil::date(2026, 1, 31))
    };
    let mut candidate = reference.clone();
    candidate.insert("memberships", members.replace("lee@", "LEE@"));
    assert!(compare(&reference, &candidate).unwrap().matches());
    candidate.insert("group-links", links.replace("west", "east"));
    assert!(compare(&reference, &candidate).is_err());
    candidate.insert("memberships", members.replace("west", "east"));
    let result = compare(&reference, &candidate).unwrap().json();
    assert_eq!(result["layout"], "directory");
    assert_eq!(result["changed_authorities"], 1);
    assert_eq!(result["candidate_reconciled"], true);
    assert_eq!(result["matches"], false);
    candidate.insert("bound-flat", flat.replace("a1", "a2"));
    let result = compare(&reference, &candidate).unwrap().json();
    assert_eq!(result["changed_authorities"], 2);
    candidate.insert(
        "memberships",
        members.replace("west", "east").replace("d1,", "d9,"),
    );
    let result = compare(&reference, &candidate).unwrap().json();
    assert_eq!(result["candidate_reconciled"], false);
    assert!(compare(&candidate, &reference).is_err());
    for key in reference.keys() {
        let mut incomplete = reference.clone();
        incomplete.remove(key);
        assert!(compare(&reference, &incomplete).is_err());
    }
    candidate.insert("access-checks", String::new());
    assert!(compare(&reference, &candidate).is_err());
}

#[test]
fn strict_schedules_check_current_grants_even_for_retained_users() {
    use seatwise::apps::portfolio::{CheckBlocker, Schedule};
    let day = jiff::civil::date(2026, 1, 31);
    let profile = (
        "seatwise.d/workshop.toml",
        include_str!("../examples/connector.toml"),
    );
    let settings = workspace(&[profile]).unwrap();
    let joined = settings
        .import_report(
            "workshop",
            seatwise::apps::SourceKind::Collector,
            include_bytes!("../examples/connector.roster.csv"),
            include_bytes!("../examples/connector.signals.csv"),
            day,
            120,
        )
        .unwrap();
    let roster = ("joined.csv", std::str::from_utf8(&joined).unwrap());
    let grants = include_str!("../examples/connector.grants.csv");
    let files = [profile, roster, ("examples/connector.grants.csv", grants)];
    let saved = workspace(&files).unwrap();
    let strict = Schedule {
        require_ownership: true,
        ..Schedule::default()
    };
    assert!(saved.check_schedule(day, strict).unwrap().ready());
    // Captured with the v50 CLI. Collector order and activity dates do not
    // affect the reviewed population, even after a catalog upgrade.
    let previous_pin = "ad6cbbc0a1513524f2248c1ab0b8f2ddf79c5ec64d14f96d1325a562a9d124ee";
    assert_eq!(
        saved
            .run_schedule_with_pin(day, strict, previous_pin)
            .unwrap()
            .summary_json,
        saved.scheduled(day).unwrap().summary_json
    );
    assert_eq!(
        saved.run_schedule(day, strict).unwrap().summary_json,
        saved.scheduled(day).unwrap().summary_json
    );
    let invalid = Schedule {
        expect_counts: true,
        ..strict
    };
    assert!(saved.check_schedule(day, invalid).is_err());
    assert!(saved.run_schedule(day, invalid).is_err());
    let stale = day.tomorrow().unwrap().tomorrow().unwrap();
    assert!(saved.check_schedule(stale, strict).unwrap().json()["mapped_reconciled"].is_null());
    assert!(saved.run_schedule(stale, strict).is_err());

    let reused = format!(
        "{}\n2026-01-31,custom,other,demo-other,u7,kit@example.com,pro,okta,group,demo-idp,group-pro\n",
        grants.trim_end()
    );
    for changed in [reused, grants.replace("app-9", "other")] {
        let current = workspace(&[profile, roster, (files[2].0, &changed)]).unwrap();
        assert!(current.scheduled(day).is_ok());
        let check = current.check_schedule(day, strict).unwrap();
        assert_eq!(check.scheduled_attention, Err(CheckBlocker::Ownership));
        assert!(current.run_schedule(day, strict).is_err());
    }
}

#[test]
fn ownership_pin_binds_each_grant_in_a_mixed_directory_even_for_protected_users() {
    use seatwise::apps::portfolio::{CheckBlocker, InputStatus, Schedule};
    let day = jiff::civil::date(2026, 1, 31);
    let options = Schedule::default();
    let settings = "version=1\napplication='custom'\nworkspace='ops'\naccount='demo'\n\
        csv='people.csv'\nas_of='2026-01-31'\n\
        grants={assignments='roles.csv',memberships='users.csv',flat={bound='flat.csv'}}\n\
        [policy]\nowner='hybrid'\ncoverage_days=180\nlicenses.pro.inactive='keep'";
    let people = "account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        demo,app-1,lee@example.com,pro,2025-01-01,true,idp,d1,2025-03-01\n\
        demo,app-2,jo@example.com,pro,2025-01-01,false,,,2025-03-01\n\
        demo,app-3,ari@example.com,pro,2025-01-01,true,,,\n";
    let roles = "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-01-31,idp,engineering,okta,group,custom,ops,pro\n";
    let users = "as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-01-31,idp,engineering,d1,lee@example.com,false\n";
    let flat = "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-31,custom,ops,demo,app-2,jo@example.com,pro,direct,direct,vendor,a2\n\
        2026-01-31,custom,ops,demo,app-3,ari@example.com,pro,direct,direct,vendor,a3\n";
    let inputs = [
        ("seatwise.d/ops.toml", settings),
        ("people.csv", people),
        ("roles.csv", roles),
        ("users.csv", users),
        ("flat.csv", flat),
    ];
    let saved = workspace(&inputs).unwrap();
    let capture = saved
        .check_schedule_with_ownership_pin(day, options, None)
        .unwrap();
    assert!(capture.mapped_pin.is_none());
    let pin = capture.ownership_pin.unwrap();
    let assignment = saved
        .check_schedule_with_pin(day, options, None)
        .unwrap()
        .mapped_pin
        .unwrap();
    assert_ne!(pin, assignment);
    let original = saved
        .run_schedule_with_ownership_pin(day, options, &pin)
        .unwrap();
    assert_eq!(
        original.summary_json,
        saved.scheduled(day).unwrap().summary_json
    );
    assert!(
        saved
            .run_schedule_with_ownership_pin(day, options, &assignment)
            .is_err()
    );
    for (before, after) in [
        ("engineering", "design"),
        ("idp", "other-idp"),
        ("d1,", "d2,"),
        ("okta,group", "entra,group"),
        ("okta,group", "okta,direct"),
        ("vendor", "other-vendor"),
        ("app-3", "new-user"),
        ("a3\n", "a4\n"),
    ] {
        let changed = inputs.map(|(name, data)| (name, data.replace(before, after)));
        let current = workspace(
            &changed
                .each_ref()
                .map(|(name, data)| (*name, data.as_str())),
        )
        .unwrap();
        let check = current
            .check_schedule_with_ownership_pin(day, options, Some(&pin))
            .unwrap();
        assert_eq!(
            check.scheduled_attention,
            Err(CheckBlocker::GrantContinuity),
            "{before}"
        );
        assert_eq!(check.json()["mapped_reconciled"], true);
        assert!(check.ownership_pin.is_none() && check.mapped_pin.is_none());
        assert!(
            current
                .run_schedule_with_ownership_pin(day, options, &pin)
                .is_err()
        );
    }
    let swapped = flat
        .replace("a2\n", "temp\n")
        .replace("a3\n", "a2\n")
        .replace("temp\n", "a3\n");
    let mut other = inputs;
    other[4].1 = &swapped;
    let current = workspace(&other).unwrap();
    assert!(
        current
            .run_schedule_with_pin(day, options, &assignment)
            .is_ok()
    );
    assert!(
        current
            .run_schedule_with_ownership_pin(day, options, &pin)
            .is_err()
    );

    let next = inputs.map(|(name, data)| {
        let data = data
            .replace("2026-01-31", "2026-02-01")
            .replace("2025-03-01", "2026-01-31")
            .replace("lee@", "LEE@");
        if name.ends_with(".csv") {
            let (header, rows) = data.split_once('\n').unwrap();
            (
                name,
                format!(
                    "{header}\n{}",
                    rows.lines().rev().collect::<Vec<_>>().join("\n")
                ),
            )
        } else {
            (name, data)
        }
    });
    let fresh = workspace(&next.each_ref().map(|(name, data)| (*name, data.as_str()))).unwrap();
    assert!(
        fresh
            .run_schedule_with_ownership_pin(day.tomorrow().unwrap(), options, &pin.to_uppercase())
            .is_ok()
    );

    let legacy = settings.replace("{bound='flat.csv'}", "'flat.csv'");
    let unbound = flat
        .replace("account,user_id,", "")
        .replace("demo,app-2,", "")
        .replace("demo,app-3,", "");
    other[0].1 = &legacy;
    other[4].1 = &unbound;
    let current = workspace(&other).unwrap();
    let check = current
        .check_schedule_with_ownership_pin(day, options, None)
        .unwrap();
    assert_eq!(check.profiles["ops"], InputStatus::UnboundGrant);
    assert_eq!(
        check.scheduled_attention,
        Err(CheckBlocker::GrantContinuity)
    );
    assert!(check.ownership_pin.is_none());
}

#[test]
fn mapped_pin_tracks_entitlements_not_file_order_or_activity() {
    use seatwise::apps::portfolio::{CheckBlocker, InputStatus, Schedule};
    let today = jiff::civil::date(2026, 12, 20);
    let schedule = Schedule::default();
    let profile = "version=1\napplication='custom'\nworkspace='east'\naccount='org'\ncsv='east.csv'\nas_of='2026-12-20'\n[policy]\nplan='annual'";
    let header = "account,user_id,email,license,protected,assigned_on,last_active";
    let first = "org,a,jo@example.com,pro,true,2025-01-01,";
    let second = "org,b,lee@example.com,basic,false,2025-01-01,2026-03-01";
    let rows = format!("{header}\n{first}\n{second}\n");
    let saved = workspace(&[("seatwise.d/team.toml", profile), ("east.csv", &rows)]).unwrap();
    let pin = saved
        .check_schedule_with_pin(today, schedule, None)
        .unwrap()
        .mapped_pin
        .unwrap();
    let next = profile.replace("2026-12-20", "2026-12-21");
    let reordered = format!("{header}\n{second}\n{first}\n")
        .replace("2026-03-01", "2026-12-21")
        .replace("jo@", "JO@");
    let fresh = workspace(&[("seatwise.d/renamed.toml", &next), ("east.csv", &reordered)]).unwrap();
    let tomorrow = today.tomorrow().unwrap();
    let report = fresh
        .run_schedule_with_pin(tomorrow, schedule, &pin.to_uppercase())
        .unwrap();
    assert_eq!(
        report.summary_json,
        fresh.scheduled(tomorrow).unwrap().summary_json
    );
    assert!(
        !std::str::from_utf8(&report.summary_json)
            .unwrap()
            .contains(&pin)
    );
    assert!(fresh.run_schedule_with_pin(tomorrow, schedule, "").is_err());
    assert!(
        fresh
            .check_schedule_with_pin(tomorrow, schedule, Some(&"Z".repeat(64)))
            .is_err()
    );
    for (config, csv) in [
        (profile.to_string(), rows.replace(",a,", ",new,")),
        (profile.to_string(), rows.replace("jo@", "kit@")),
        (profile.to_string(), rows.replace(",pro,", ",basic,")),
        (profile.replace("annual", "monthly"), rows.clone()),
        (profile.replace("org", "org2"), rows.replace("org", "org2")),
        (profile.replace("'east'", "'west'"), rows.clone()),
    ] {
        let changed = workspace(&[("seatwise.d/team.toml", &config), ("east.csv", &csv)]).unwrap();
        let check = changed
            .check_schedule_with_pin(today, schedule, Some(&pin))
            .unwrap();
        assert_eq!(check.scheduled_attention, Err(CheckBlocker::Assignments));
        assert!(check.mapped_pin.is_none());
        assert!(
            changed
                .run_schedule_with_pin(today, schedule, &pin)
                .is_err()
        );
    }
    for (config, csv) in [
        (profile.replace("account='org'\n", ""), rows.clone()),
        (profile.to_string(), rows.replace(",a,", ",,")),
        (profile.to_string(), rows.replace(",a,", ",b,")),
    ] {
        let invalid = workspace(&[("seatwise.d/team.toml", &config), ("east.csv", &csv)]).unwrap();
        let check = invalid
            .check_schedule_with_pin(today, schedule, None)
            .unwrap();
        assert_eq!(check.profiles["team"], InputStatus::UnidentifiedAssignments);
        assert!(!check.ready() && check.mapped_pin.is_none());
    }
}

#[test]
fn scheduled_counts_compare_each_subscription_to_the_latest_trusted_run() {
    use seatwise::apps::portfolio::{CheckBlocker, History, InputStatus};
    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let east = "version=1\napplication='custom'\nworkspace='east'\ncsv='east.csv'\nas_of='2026-12-20'\n[policy]";
    let west = east.replace("east", "west");
    let one =
        "email,license,assigned_on,protected,last_active\njo@example.com,pro,2025-01-01,false,\n";
    let two = format!("{one}lee@example.com,pro,2025-01-01,true,\n");
    let mut files = [
        ("seatwise.d/e.toml", east),
        ("seatwise.d/w.toml", &west),
        ("east.csv", one),
        ("west.csv", &two),
    ];
    let before = workspace(&files).unwrap();
    let mut history = History::new(next);
    assert!(before.scheduled_with_counts(day, None, &history).is_err());
    history
        .add(&before.scheduled(day).unwrap().summary_json)
        .unwrap();
    files[2].1 = &two;
    files[3].1 = one;
    let moved = workspace(&files).unwrap();
    let check = moved
        .check_scheduled_counts(next, Some(day), &history)
        .unwrap();
    assert_eq!(check.scheduled_attention, Err(CheckBlocker::Counts));
    assert_eq!(check.profiles["e"], InputStatus::CountMismatch);
    assert_eq!(check.profiles["w"], InputStatus::CountMismatch);
    assert!(moved.scheduled_with_counts(next, None, &history).is_err());
    let approved = moved.scheduled(next).unwrap();
    history.add(&approved.summary_json).unwrap();
    assert_eq!(
        moved
            .scheduled_with_counts(next, Some(day), &history)
            .unwrap()
            .summary_json,
        approved.summary_json
    );
    assert!(moved.scheduled_with_counts(day, None, &history).is_err());
    assert!(
        moved
            .scheduled_with_counts(next, Some(next), &history)
            .is_err()
    );
    assert!(before.scheduled_with_counts(next, None, &history).is_err());
    let partial = workspace(&[files[0], files[2]]).unwrap();
    let blocked = partial
        .check_scheduled_counts(next, None, &history)
        .unwrap();
    assert_eq!(blocked.scheduled_attention, Err(CheckBlocker::Scope));
    assert!(blocked.json()["counts_match"].is_null());
    assert!(partial.scheduled_with_counts(next, None, &history).is_err());
}

#[test]
fn counts_include_excluded_guests_and_quarantines_even_with_unchanged_audited_seats() {
    use seatwise::apps::portfolio::{History, InputStatus};
    let day = jiff::civil::date(2026, 12, 20);
    let config = ("seatwise.toml", "[policies]\nguest_handling='exclude'");
    let profile = (
        "seatwise.d/design.toml",
        "version=1\napplication='figma'\nworkspace='design'\nconfig='seatwise.toml'\ncsv='roster.csv'\nas_of='2026-12-20'",
    );
    let saved = workspace(&[profile, config, ("roster.csv", SAMPLE_PEOPLE)]).unwrap();
    let mut reference = History::new(day);
    reference
        .add(&saved.scheduled(day).unwrap().summary_json)
        .unwrap();
    let audited = saved.audit(day).unwrap().totals.audited;
    let original = reference.by_application(day).unwrap();
    let design = &original.applications["figma"];
    assert_eq!(
        (design.assigned, design.audited, design.excluded),
        (12, audited, 12 - audited)
    );
    for roster in [
        SAMPLE_PEOPLE
            .lines()
            .filter(|row| !row.contains(",guest,"))
            .collect::<Vec<_>>()
            .join("\n"),
        format!("{}\nshort,row\n", SAMPLE_PEOPLE.trim_end()),
    ] {
        let now = workspace(&[profile, config, ("roster.csv", &roster)]).unwrap();
        let report = now.audit(day).unwrap();
        assert_eq!(report.totals.audited, audited);
        let applications = report.by_application().unwrap();
        let design = &applications.applications["figma"];
        if roster.contains("short,row") {
            assert_eq!((design.assigned, design.quarantined), (12, 1));
        } else {
            assert_eq!((design.assigned, design.excluded), (audited, 0));
        }
        let status = now.check_scheduled_counts(day, None, &reference).unwrap();
        assert_eq!(status.profiles["design"], InputStatus::CountMismatch);
        assert!(now.scheduled_with_counts(day, None, &reference).is_err());
    }
}

#[test]
fn saved_workspace_never_falls_back_to_disk_or_echoes_invalid_settings() {
    let profile = (
        "seatwise.d/training.toml",
        include_str!("../examples/custom.toml"),
    );
    let day = jiff::civil::date(2026, 12, 20);
    let settings = workspace(&[profile]).unwrap();
    assert_eq!(settings.profiles().next().unwrap().1.workspace, "sample");
    assert!(settings.audit(day).is_err()); // The configured file exists in the checkout.
    assert_eq!(settings.renewals(day, None).unwrap().notices.len(), 1);
    assert!(workspace(&[profile, ("./seatwise.d/training.toml", profile.1)]).is_err());
    assert!(workspace(&[profile, ("../seats.csv", "")]).is_err());
    for text in [
        "version=2",
        "token='private-value'",
        "application='private-value'\n[",
    ] {
        let error = workspace(&[(profile.0, text)]).err().unwrap();
        assert!(!error.contains("private-value"));
    }
    let native = (
        "seatwise.d/figma.toml",
        "version=1\napplication='figma'\nworkspace='design'\n\
        config='policy.toml'\naccount='456'\ninbox='./exports'",
    );
    let people = ("exports/people-2026-12-20.csv", SAMPLE_PEOPLE);
    let policy = "mode='figma_direct'\nfigma_plan='enterprise'\n\
        [figma_direct]\ntenant_id='123'\nallowed_user_ids=[]";
    let parsed = Config::from_toml_str(policy).unwrap();
    assert_eq!(parsed.figma_direct().unwrap().tenant_id(), "123");
    for text in [policy, "token='private-value'"] {
        let saved = workspace(&[native, people, ("policy.toml", text)]).unwrap();
        let error = saved.audit(day).unwrap_err();
        assert!(!error.contains("private-value"));
        let check = saved.check_scheduled(day, None, None).unwrap().json();
        assert_eq!(check["profiles"]["figma"], "invalid_evidence");
        assert!(!check.to_string().contains("private-value"));
        assert!(saved.billing_scope().is_err());
    }
    let files = [native, people, ("policy.toml", EXAMPLE_CONFIG)];
    let too_large = format!("#private-value{}", "x".repeat(1024 * 1024));
    for path in [profile.0, "seatwise.d/agreements/team.toml"] {
        let error = workspace(&[(path, &too_large)]).err().unwrap();
        assert!(error.contains("1 MiB") && !error.contains("private-value"));
    }
    let oversized = workspace(&[native, people, ("policy.toml", &too_large)]).unwrap();
    assert!(oversized.collection_plan().is_err());
    assert!(oversized.scheduled(day).is_err());
    assert!(!oversized.check_scheduled(day, None, None).unwrap().ready());
    let saved = workspace(&[
        files[0],
        files[1],
        files[2],
        ("exports/people-2026-12-19.csv", "old"),
    ])
    .unwrap();
    assert_eq!(saved.audit(day).unwrap().totals.changes, 3);
    assert!(saved.scheduled_for(day, day).is_ok());
    assert!(saved.scheduled_for(day, day.yesterday().unwrap()).is_err());
    assert!(saved.decision_template(day).is_err());
    assert!(saved.decision_template_holding_figma(day).is_err());
    assert!(saved.audit(day.yesterday().unwrap()).is_err());
    assert!(saved.audit(jiff::civil::date(2026, 12, 22)).is_err());
    assert!(
        workspace(&[files[0], files[1], files[2], ("exports/people-bad.csv", "")])
            .unwrap()
            .audit(day)
            .is_err()
    );
}

#[test]
fn scheduled_days_follow_the_utc_run_day_for_fixed_and_inbox_evidence() {
    use seatwise::apps::portfolio::{Schedule, SchedulePins};

    let day = jiff::civil::date(2027, 1, 1);
    let design = "version=1\napplication='figma'\nworkspace='design'\nconfig='policy.toml'\n\
        scheduled_day='yesterday'\ninbox='design'";
    let sales = "version=1\napplication='custom'\nworkspace='sales'\nscheduled_day='today'\n\
        csv='sales.csv'\nas_of='2027-01-01'\npolicy.licenses.pro.inactive='keep'";
    let files = [
        ("seatwise.d/design.toml", design),
        ("policy.toml", EXAMPLE_CONFIG),
        ("design/people-2026-12-31.csv", SAMPLE_PEOPLE),
        ("seatwise.d/sales.toml", sales),
        ("sales.csv", AGREEMENT_ROSTER),
    ];
    let saved = workspace(&files).unwrap();
    assert!(saved.check_scheduled(day, None, None).unwrap().ready());
    assert!(saved.scheduled(day).is_ok());
    for required in [day, day.yesterday().unwrap()] {
        assert!(
            !saved
                .check_scheduled(day, Some(required), None)
                .unwrap()
                .ready()
        );
        assert!(saved.scheduled_for(day, required).is_err());
    }
    let next = day.tomorrow().unwrap();
    let options = Schedule::default();
    let pin = saved
        .check_schedule_with_pins(
            day,
            options,
            SchedulePins {
                settings: Some(None),
                ..Default::default()
            },
        )
        .unwrap()
        .settings_pin
        .unwrap();
    let newer = [("design/people-2027-01-01.csv", SAMPLE_PEOPLE)];
    let updated = workspace(&[&files[..], &newer].concat()).unwrap();
    for (run, key) in [(day, "design"), (next, "sales")] {
        assert_eq!(
            updated.check_scheduled(run, None, None).unwrap().json()["profiles"][key],
            "invalid_date"
        );
        assert!(updated.scheduled(run).is_err());
        assert!(updated.audit(run).is_ok());
    }
    let current = sales.replace("2027-01-01", "2027-01-02");
    let mut refreshed = [&files[..], &newer].concat();
    refreshed[3].1 = &current;
    let pins = SchedulePins {
        settings: Some(pin.as_str()),
        ..Default::default()
    };
    assert!(
        workspace(&refreshed)
            .unwrap()
            .run_schedule_with_pins(next, options, pins)
            .is_ok()
    );
    let invalid = sales.replace("'today'", "'latest'");
    assert!(workspace(&[("seatwise.d/sales.toml", &invalid)]).is_err());
}

#[test]
fn scheduled_summaries_require_fresh_inputs_and_include_the_notice_boundary() {
    use seatwise::apps::portfolio::History;
    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let profile = "version=1\napplication='custom'\nworkspace='sample'\n\
        csv='paid.csv'\nas_of='2026-12-20'\npolicy.licenses.pro.inactive='keep'\n\
        renewal={date='2027-04-20',notice_days=30}";
    let csv = "email,license,assigned_on,protected,last_active\n\
        jo@example.com,pro,2025-01-01,false,2026-12-18\n";
    let saved = workspace(&[("seatwise.d/product.toml", profile), ("paid.csv", csv)]).unwrap();
    let first = saved.scheduled(day).unwrap();
    let second = saved.scheduled(next).unwrap();
    assert_eq!(
        saved.scheduled_for(next, day).unwrap().summary_json,
        second.summary_json
    );
    assert!(saved.scheduled_for(next, next).is_err());
    assert!(!first.needs_attention);
    assert!(second.needs_attention);
    assert_eq!(
        saved
            .check_scheduled(day, None, None)
            .unwrap()
            .scheduled_attention,
        Ok(false)
    );
    assert_eq!(
        saved
            .check_scheduled(next, Some(day), None)
            .unwrap()
            .scheduled_attention,
        Ok(true)
    );
    let stale = next.tomorrow().unwrap();
    assert!(saved.audit(stale).is_ok());
    assert!(saved.scheduled(stale).is_err());
    assert!(saved.scheduled_for(stale, day).is_err());
    assert!(saved.scheduled(day.yesterday().unwrap()).is_err());
    let raw = std::str::from_utf8(&first.summary_json).unwrap();
    for private in ["records", "review_id", "@", "2026-12-18", "paid.csv"] {
        assert!(!raw.contains(private));
    }
    let report: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert_eq!(
        report["reports"]["product"]["notice_deadline"],
        "2027-03-21"
    );
    let mut history = History::new(next);
    let scopes = || saved.profiles().map(|(_, scope)| scope);
    assert!(history.compare_scope(scopes()).is_err());
    history.add(&second.summary_json).unwrap();
    assert!(history.compare_scope(scopes()).unwrap().matches());
    assert!(history.compare_scope(scopes().chain(scopes())).is_err());
    let mut changed = scopes().next().unwrap();
    changed.application = "figma";
    let delta = history.compare_scope([changed]).unwrap();
    assert_eq!((delta.missing, delta.unexpected), (1, 1));
    let extra = history.compare_scope(scopes().chain([changed])).unwrap();
    assert_eq!((extra.missing, extra.unexpected), (0, 1));
    assert!(History::new(day).add(&second.summary_json).is_err());
    let duplicate = raw.replace(
        "\"product\": {",
        r#""product":{"detail_level":"emails","records":[{"email":"private@example.com"}]},"product": {"#,
    );
    let positional = serde_json::json!([
        report["version"],
        report["kind"],
        report["run_date"],
        report["detail_level"],
        report["reports"],
        report["totals"]
    ]);
    for invalid in [
        duplicate,
        positional.to_string(),
        raw.replace("\"keeps\": 1", "\"keeps\": 0, \"keeps\": 1"),
        raw.replace("\"sample\"", "\"other\""),
        raw.replace("\"summary\": {", "\"records\": [], \"summary\": {"),
        raw.replace("\"keeps\": 1", "\"keeps\": 2"),
    ] {
        assert!(history.add(invalid.as_bytes()).is_err());
        assert!(history.subscriptions(day).is_none());
    }
    history.add(&first.summary_json).unwrap();
    assert!(history.add(&first.summary_json).is_err());
    assert_eq!(
        history
            .runs()
            .map(|(date, totals)| (date, totals.keeps))
            .collect::<Vec<_>>(),
        [(day, 1), (next, 1)]
    );
    let (key, summary) = history.subscriptions(next).unwrap().next().unwrap();
    assert_eq!((key, summary.as_of.as_str()), ("product", "2026-12-20"));
}

#[test]
fn history_compares_exact_priced_scopes_per_currency_not_counts_or_local_names() {
    use seatwise::apps::portfolio::History;
    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let profile = |key, currency: &str, price| {
        let mut profile = format!(
            "version=1\napplication='custom'\nworkspace='{key}'\n\
            csv='{key}.csv'\nas_of='{day}'\npolicy.licenses.pro.inactive='unassign'\n"
        );
        if !currency.is_empty() {
            profile.push_str(&format!(
                "[contract]\ncurrency='{currency}'\nmodel='per_assignment'\n\
                tiers.pro.monthly_cents={price}"
            ));
        }
        profile
    };
    let snapshot = |date, east: &str, west: &str, cost, name| {
        let files = [
            ("seatwise.d/east.toml", profile("east", east, 1500)),
            ("seatwise.d/west.toml", profile("west", west, 700)),
            (name, profile("north", "EUR", cost)),
            ("east.csv", "email,license,assigned_on,protected,last_active\nlee@example.com,pro,2020-01-01,false,2021-01-01\n".to_owned()),
            ("west.csv", "email,license,assigned_on,protected,last_active\njo@example.com,pro,2020-01-01,false,2021-01-01\n".to_owned()),
            ("north.csv", "email,license,assigned_on,protected,last_active\nkim@example.com,pro,2020-01-01,false,2021-01-01\n".to_owned()),
        ];
        Workspace::from_files(files.iter().map(|(name, bytes)| (*name, bytes.as_bytes())))
            .unwrap()
            .scheduled(date)
            .unwrap()
            .summary_json
    };
    let start = snapshot(day, "USD", "", 1200, "seatwise.d/north.toml");
    let mut history = History::new(next);
    history
        .add(&snapshot(next, "", "USD", 900, "seatwise.d/renamed.toml"))
        .unwrap();
    assert!(history.trends().next().is_none());
    assert!(history.application_history().unwrap().trends.is_empty());
    history.add(&start).unwrap();
    let trend = history.trends().next().unwrap();
    assert_eq!((trend.unchanged_dates, trend.older_dates), (3, 0));
    assert!(trend.currencies["USD"].is_none());
    let euro = trend.currencies["EUR"].as_ref().unwrap();
    assert_eq!(euro.current_monthly_cents, -300);
    assert_eq!(euro.next_month_savings_cents, -300);
    assert_eq!(euro.renewal_annual_savings_cents, -3600);
    let grouped = history.application_history().unwrap();
    let custom = &grouped.trends[0].applications["custom"];
    assert_eq!((custom.unchanged_dates, custom.assigned_delta), (3, 0));
    assert!(custom.currencies["USD"].is_none());
    assert_eq!(
        custom.currencies["EUR"]
            .as_ref()
            .unwrap()
            .current_monthly_cents,
        -300
    );

    let mut changed = History::new(next);
    changed.add(&start).unwrap();
    changed
        .add(&snapshot(next, "CAD", "", 900, "seatwise.d/north.toml"))
        .unwrap();
    let trend = changed.trends().next().unwrap();
    assert!(trend.currencies["USD"].is_none() && trend.currencies["CAD"].is_none());
    let grouped = changed.application_history().unwrap();
    let costs = &grouped.trends[0].applications["custom"].currencies;
    assert!(costs["USD"].is_none() && costs["CAD"].is_none());
}

#[test]
fn prepaid_history_requires_the_same_finite_tiers_in_each_workspace() {
    use seatwise::apps::portfolio::History;
    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let profile = include_str!("../examples/custom.toml");
    let roster = include_str!("../examples/licenses.sample.csv");
    let snapshot = |date, name, settings: &str, csv: &str| {
        workspace(&[(name, settings), ("examples/licenses.sample.csv", csv)])
            .unwrap()
            .scheduled(date)
            .unwrap()
            .summary_json
    };
    let first = snapshot(day, "seatwise.d/original.toml", profile, roster);
    let compare = |new: &str, csv: &str| {
        let mut history = History::new(next);
        history
            .add(&snapshot(next, "seatwise.d/renamed.toml", new, csv))
            .unwrap();
        history.add(&first).unwrap();
        history
    };
    // Both downgrades disappear and the currency changes. Physical inventory
    // still compares, including a previously needed Basic purchase.
    let revised = profile
        .replace("USD", "EUR")
        .replace("purchased = 5", "purchased = 8")
        .replace("purchased = 2", "purchased = 1");
    let recent = roster
        .replace("2026-06-01", "2026-12-19")
        .replace("2026-04-01", "2026-12-19");
    let history = compare(&revised, &recent);
    let grouped = history.application_history().unwrap();
    let change = &grouped.trends[0].applications["custom"];
    assert!(change.currencies["USD"].is_none() && change.currencies["EUR"].is_none());
    let stock = change.prepaid.as_ref().unwrap();
    assert_eq!(
        (stock.subscriptions, stock.purchased, stock.unused_now),
        (1, 2, 2)
    );
    assert_eq!(
        (
            stock.reclaimable,
            stock.spares_used,
            stock.reusable_after,
            stock.additional_needed
        ),
        (-2, -1, 1, -1)
    );

    let renamed = compare(
        &profile.replace("basic", "starter"),
        &roster.replace("basic", "starter"),
    );
    let grouped = renamed.application_history().unwrap();
    let change = &grouped.trends[0].applications["custom"];
    assert!(change.prepaid.is_none());
    assert_eq!(
        change.currencies["USD"]
            .as_ref()
            .unwrap()
            .current_monthly_cents,
        0
    );

    // Identical combined tier names and counts cannot hide a workspace swap.
    let mut history = History::new(next);
    for (date, east, west) in [(day, "pro", "plus"), (next, "plus", "pro")] {
        let settings = |key: &str, tier| {
            profile
                .replace("sample", key)
                .replace(".pro", &format!(".{tier}"))
        };
        let assignments = |tier| roster.replace(",pro,", &format!(",{tier},"));
        let files = [
            ("seatwise.d/east.toml", settings("east", east)),
            ("seatwise.d/west.toml", settings("west", west)),
            ("examples/licenses.east.csv", assignments(east)),
            ("examples/licenses.west.csv", assignments(west)),
        ];
        let saved = Workspace::from_files(files.iter().map(|(k, v)| (*k, v.as_bytes()))).unwrap();
        history
            .add(&saved.scheduled(date).unwrap().summary_json)
            .unwrap();
    }
    let grouped = history.application_history().unwrap();
    for run in grouped.runs.values() {
        assert_eq!(run.applications["custom"].prepaid.unwrap().subscriptions, 2);
    }
    assert!(grouped.trends[0].applications["custom"].prepaid.is_none());
}

#[test]
fn application_history_explains_offsetting_changes_in_an_unchanged_portfolio() {
    use seatwise::apps::portfolio::History;
    let earlier = jiff::civil::date(2026, 12, 20);
    let later = earlier.tomorrow().unwrap();
    let mut history = History::new(later);
    for (day, first, second) in [(later, 2000, 2000), (earlier, 1000, 3000)] {
        let profile = |app: &str, cents| {
            format!(
                "version=1\napplication='{app}'\nworkspace='sample'\ncsv='{app}.csv'\nas_of='{day}'\n\
            policy.licenses.pro.inactive='unassign'\n[contract]\ncurrency='USD'\nmodel='per_assignment'\n\
            tiers.pro.monthly_cents={cents}"
            )
        };
        let files = [
            ("seatwise.d/first.toml", profile("custom", first)),
            ("seatwise.d/second.toml", profile("gong", second)),
            ("custom.csv", "email,license,protected,assigned_on,last_active\nada@example.com,pro,false,2020-01-01,2021-02-01\n".to_owned()),
            ("gong.csv", "email,license,protected,assigned_on,last_active\njo@example.com,pro,false,2020-01-01,2021-02-01\n".to_owned()),
        ];
        let saved = seatwise::apps::portfolio::Workspace::from_files(
            files.iter().map(|(path, data)| (*path, data.as_bytes())),
        )
        .unwrap();
        history
            .add(&saved.scheduled(day).unwrap().summary_json)
            .unwrap();
    }
    let portfolio = history.trends().next().unwrap();
    assert_eq!(
        portfolio.currencies["USD"]
            .as_ref()
            .unwrap()
            .current_monthly_cents,
        0
    );
    let grouped = history.application_history().unwrap();
    let change = &grouped.trends[0];
    assert!(change.cross_application.is_empty());
    for (key, expected) in [("custom", 1000), ("gong", -1000)] {
        let usd = change.applications[key].currencies["USD"].as_ref().unwrap();
        assert_eq!(usd.current_monthly_cents, expected);
        assert_eq!(usd.renewal_annual_savings_cents, expected * 12);
    }
}

#[test]
fn saved_figma_sources_protect_the_whole_roster_and_bind_even_unchanged_reviews() {
    use seatwise::apps::portfolio::{InputStatus, Schedule};

    let day = jiff::civil::date(2026, 12, 20);
    let people = SAMPLE_PEOPLE
        .lines()
        .filter(|s| s.starts_with("name,") || s.starts_with("Casey ") || s.starts_with("Emery "))
        .collect::<Vec<_>>()
        .join("\n");
    let directory = "as_of,email,figma_user_id,email_verified,department,groups\n\
        2026-12-20,casey@example.com,42,true,Engineering,On call\n\
        2026-12-20,emery@example.com,43,true,Marketing,-\n";
    let activity = r#"{"version":1,"org_id":"12","from":"2026-11-01","through":"2026-12-20","file_activity":[["43","2026-12-19"]]}"#;
    let mut files = [
        (
            "seatwise.d/training.toml",
            include_str!("../examples/custom.toml"),
        ),
        (
            "examples/licenses.sample.csv",
            include_str!("../examples/licenses.sample.csv"),
        ),
        (
            "seatwise.d/design.toml",
            "version=1\napplication='figma'\nworkspace='design'\n\
            config='policy.toml'\ncsv='people.csv'\nas_of='2026-12-20'\n\
            figma_directory='directory.csv'\nfigma_activity='activity.json'",
        ),
        (
            "policy.toml",
            "figma_plan='enterprise'\nactivity_org_id='12'\n[policies]\nprotected_groups=['On call']",
        ),
        ("people.csv", people.as_str()),
        ("directory.csv", directory),
        ("activity.json", activity),
    ];
    let saved = workspace(&files).unwrap();
    let results = saved.audit(day).unwrap();
    let design = results
        .subscriptions
        .iter()
        .find(|s| s.application == "figma")
        .unwrap();
    assert_eq!((design.changes, design.reviews, design.keeps), (0, 1, 1));
    let request = saved.decision_template_holding_figma(day).unwrap();
    let preview = |host: &Workspace<'_>| {
        host.preview_decisions(day, &request.audit_json, &request.sheet, false)
    };
    assert!(preview(&saved).is_ok());
    assert!(workspace(&files[..6]).unwrap().audit(day).is_err());
    for (i, changed) in [
        (5, directory.replace("Marketing", "Sales")),
        (6, format!("{activity}\n")),
    ] {
        let mut updated = files;
        updated[i].1 = &changed;
        let other = workspace(&updated).unwrap();
        assert_eq!(
            other.scheduled(day).unwrap().summary_json,
            saved.scheduled(day).unwrap().summary_json
        );
        assert!(preview(&other).is_err());
    }
    for (i, invalid) in [
        (5, directory.replace("42,true", "42,false")),
        (5, directory.replacen("2026-12-20", "2026-12-19", 1)),
        (5, directory.replace("casey@", "other@")),
        (
            5,
            format!("{directory}2026-12-20,other@example.com,44,true,Design,-\n"),
        ),
        (6, activity.replace("\"12\"", "\"13\"")),
        (6, activity.replace("\"43\"", "\"44\"")),
        (6, activity.replace("2026-12-20", "2026-12-19")),
        (6, activity.replace("2026-12-19", "2026-10-31")),
        (6, r#"[1,"12","2026-11-01","2026-12-20",[]]"#.into()),
    ] {
        let mut broken = files;
        broken[i].1 = &invalid;
        let host = workspace(&broken).unwrap();
        let check = host.check_schedule(day, Schedule::default()).unwrap();
        assert_eq!(check.profiles["design"], InputStatus::InvalidEvidence);
        assert!(!check.ready() && host.scheduled(day).is_err() && host.audit(day).is_err());
    }
    let only_directory = files[2].1.split("\nfigma_activity").next().unwrap();
    files[2].1 = only_directory;
    let unassisted = workspace(&files[..6]).unwrap().audit(day).unwrap();
    assert_eq!(unassisted.totals.changes, results.totals.changes + 1);
}

#[test]
fn offline_mixed_decisions_require_mapped_cases_and_bind_even_a_quiet_figma_profile() {
    let day = jiff::civil::date(2026, 12, 20);
    let mapped = (
        "seatwise.d/alpha.toml",
        include_str!("../examples/custom.toml"),
    );
    let licenses = (
        "examples/licenses.sample.csv",
        include_str!("../examples/licenses.sample.csv"),
    );
    let design = (
        "seatwise.d/zulu.toml",
        "version=1\napplication='figma'\nworkspace='design'\n\
        config='policy.toml'\ncsv='people.csv'\nas_of='2026-12-19'",
    );
    let admin = SAMPLE_PEOPLE.lines().take(2).collect::<Vec<_>>().join("\n");
    let files = [
        mapped,
        licenses,
        design,
        ("people.csv", &admin),
        ("policy.toml", EXAMPLE_CONFIG),
    ];
    assert!(
        workspace(&files[..2])
            .unwrap()
            .decision_template_holding_figma(day)
            .is_err()
    );
    let saved = workspace(&files).unwrap();
    let request = saved.decision_template_holding_figma(day).unwrap();
    let audit: serde_json::Value = serde_json::from_slice(&request.audit_json).unwrap();
    assert_eq!(audit["reports"]["zulu"]["records"], serde_json::json!([]));
    assert_eq!(audit["reports"]["alpha"]["summary"]["audited"], 5);
    let preview = saved
        .preview_decisions(day, &request.audit_json, &request.sheet, false)
        .unwrap();
    assert_eq!((preview.totals.audited, preview.totals.changes), (6, 0));
    assert!(
        saved
            .preview_decisions(
                day.tomorrow().unwrap(),
                &request.audit_json,
                &request.sheet,
                false
            )
            .is_err()
    );
    let protected = licenses.1.replace("false", "true");
    let mut quiet = files;
    quiet[1].1 = &protected;
    quiet[3].1 = SAMPLE_PEOPLE;
    assert!(
        workspace(&quiet)
            .unwrap()
            .decision_template_holding_figma(day)
            .is_err()
    );
}

#[test]
fn offline_capture_matches_the_pinned_selection_and_keeps_protected_assignments() {
    use seatwise::apps::portfolio::decisions::Decision;
    use seatwise::apps::verification::{Coverage, Status};

    let day = jiff::civil::date(2026, 12, 20);
    let profile = "version=1\napplication='custom'\nworkspace='east'\n\
        csv='team.csv'\nas_of='2026-12-20'\npolicy.licenses.pro.inactive='unassign'";
    let roster = "user_id,email,license,assigned_on,protected,last_active\n\
        u1,lee@example.com,pro,2020-01-01,false,2021-01-01\n\
        u2,jo@example.com,pro,2020-01-01,false,2021-01-01\n\
        u3,kim@example.com,pro,2020-01-01,true,2021-01-01\n";
    let mut files = [
        ("seatwise.d/sales.toml", profile),
        ("team.csv", roster),
        (
            "seatwise.d/design.toml",
            "version=1\napplication='figma'\nworkspace='design'\n\
            config='policy.toml'\ncsv='people.csv'\nas_of='2026-12-20'",
        ),
        ("policy.toml", EXAMPLE_CONFIG),
        ("people.csv", SAMPLE_PEOPLE),
    ];
    let saved = workspace(&files).unwrap();
    let mut request = saved.decision_template_holding_figma(day).unwrap();
    let audit = &request.audit_json;
    let pending = request.sheet.to_json().unwrap();
    assert!(
        saved
            .capture_decisions(day, audit, &pending, &digest(&pending), false)
            .is_err()
    );
    assert!(
        saved
            .archive_decisions(day, audit, &pending, &digest(&pending), false)
            .is_err()
    );
    request
        .sheet
        .record("sales", 3, Decision::Accepted, Some("case-1"))
        .unwrap();
    let mut reply = request.sheet.to_json().unwrap();
    let pin = digest(&reply);
    reply.push(b'\n');
    assert!(
        saved
            .archive_decisions(day, audit, &reply, &pin, false)
            .is_err()
    );
    assert!(
        saved
            .capture_decisions(day, audit, &reply, &pin, false)
            .is_err()
    );
    let pin = digest(&reply);
    let result = saved
        .capture_decisions(day, audit, &reply, &pin.to_ascii_uppercase(), false)
        .unwrap();
    assert_eq!(result.audit_sha256, digest(audit));
    assert_eq!(result.sheet_sha256, pin);
    assert_eq!(
        result.portfolio.totals,
        saved.preview(day, &[("sales", &[3])]).unwrap().totals
    );
    assert_eq!(result.baselines.len(), 1);
    let baseline = &result.baselines["sales"];
    assert_eq!(baseline.scope().workspace, "east");
    assert_eq!(baseline.assignments(), 3);
    assert_eq!(baseline.selection().into_keys().collect::<Vec<_>>(), [3]);
    let observed =
        b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,east,,2026-12-20,u1,lee@example.com,pro,true,true,false\n\
        custom,east,,2026-12-20,u2,jo@example.com,pro,false,true,false\n\
        custom,east,,2026-12-20,u3,kim@example.com,pro,false,true,false\n";
    let statuses = baseline
        .compare(&observed[..], day, Coverage::WholeInventory)
        .unwrap();
    assert_eq!(statuses[&2], Status::Matches);
    assert_eq!(statuses[&3], Status::Matches);
    assert_eq!(statuses[&4], Status::Differs);
    let archive = saved
        .archive_decisions(day, audit, &reply, &pin, false)
        .unwrap();
    assert_eq!(archive.portfolio.totals, result.portfolio.totals);
    let work = std::str::from_utf8(&archive.worklist_json).unwrap();
    for private in ["case-1", "@", "u2", "2021-01-01", "last_active", "design"] {
        assert!(!work.contains(private), "{private}");
    }
    let replay = seatwise::apps::verification::Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        day,
        day,
    )
    .unwrap();
    assert!(replay.profiles().eq(["sales"]));
    let receipt = replay
        .compare(
            &std::collections::BTreeMap::from([("sales", &observed[..])]),
            Coverage::WholeInventory,
        )
        .unwrap();
    assert_eq!((receipt.matched, receipt.needs_review), (2, 1));
    assert_eq!(receipt.receipt["version"], 5);
    assert_eq!(receipt.receipt["decisions"]["sheet_sha256"], pin);
    let changed = format!("{EXAMPLE_CONFIG}\n");
    files[3].1 = &changed;
    assert!(
        workspace(&files)
            .unwrap()
            .archive_decisions(day, audit, &reply, &pin, false)
            .is_err()
    );
    assert!(
        workspace(&files)
            .unwrap()
            .capture_decisions(day, audit, &reply, &pin, false)
            .is_err()
    );
}

#[test]
fn offline_decisions_bind_unchanged_profiles_and_recheck_freshness_and_limits() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    let day = jiff::civil::date(2026, 12, 20);
    let profile = "version=1\napplication='custom'\nworkspace='east'\n\
        inbox='east'\npolicy.max_changes=1\npolicy.licenses.pro.inactive='unassign'";
    let quiet = profile.replace("east", "quiet");
    let seats = "email,license,assigned_on,protected,last_active\n\
        lee@example.com,pro,2020-01-01,false,2021-01-01\n\
        jo@example.com,pro,2020-01-01,false,2021-01-01\n";
    let retained = seats.replace("false", "true");
    let mut files = [
        ("seatwise.d/first.toml", profile),
        ("seatwise.d/second.toml", &quiet),
        ("east/people-2026-12-20.csv", seats),
        ("quiet/people-2026-12-20.csv", &retained),
    ];
    let saved = workspace(&files).unwrap();
    assert!(
        workspace(&[files[1], files[3]])
            .unwrap()
            .decision_template(day)
            .is_err()
    );
    let review = saved.decision_template(day).unwrap();
    let original = &review.audit_json;
    assert!(!std::str::from_utf8(original).unwrap().contains('@'));
    let mut reply = DecisionSheet::parse(&review.sheet.to_json().unwrap()).unwrap();
    assert_eq!(
        saved
            .preview_decisions(day, original, &reply, false)
            .unwrap()
            .totals
            .keeps,
        4
    );
    reply
        .record("first", 2, Decision::Accepted, Some("case-3"))
        .unwrap();
    let next = day.tomorrow().unwrap();
    let preview = saved
        .preview_decisions(next, original, &reply, false)
        .unwrap();
    assert_eq!((preview.totals.changes, preview.totals.keeps), (1, 3));
    // A forecast doesn't need stable user IDs, but a verification baseline does.
    let bytes = reply.to_json().unwrap();
    let pin = digest(&bytes);
    assert!(
        saved
            .capture_decisions(next, original, &bytes, &pin, false)
            .is_err()
    );
    assert!(
        saved
            .preview_decisions(next.tomorrow().unwrap(), original, &reply, false)
            .is_err()
    );
    let mut altered = original.clone();
    altered.push(b'\n');
    assert!(
        saved
            .preview_decisions(day, &altered, &reply, false)
            .is_err()
    );
    reply
        .record("first", 3, Decision::Accepted, Some("case-7"))
        .unwrap();
    assert!(
        saved
            .preview_decisions(day, original, &reply, false)
            .is_err()
    );
    reply
        .record("first", 3, Decision::Declined, Some("case-7"))
        .unwrap();
    for index in [2, 3] {
        let mut refreshed = files;
        let changed = refreshed[index].1.replace("jo@", "kim@");
        refreshed[index].1 = &changed;
        let other = workspace(&refreshed).unwrap();
        assert_eq!(
            other.audit(day).unwrap().totals,
            saved.audit(day).unwrap().totals
        );
        assert!(
            other
                .preview_decisions(day, original, &reply, false)
                .is_err()
        );
    }
    files[3].0 = "quiet/people-2026-12-19.csv";
    let older = workspace(&files).unwrap();
    let first = older.decision_template(day).unwrap();
    assert!(
        older
            .preview_decisions(next, &first.audit_json, &first.sheet, false)
            .is_err()
    );
}

const SUITE_EAST: &str = "version=1\napplication='custom'\nworkspace='east'\nagreement='suite'\n\
        csv='east.csv'\nas_of='2026-12-20'\npolicy.licenses.pro.inactive='unassign'\n\
        [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1500";
const SUITE_TERMS: &str = "id='suite'\nmembers=['custom/east','custom/west']\ncurrency='USD'\n\
        fixed_monthly_cents=300\nminimum_monthly_cents=1000\n\
        renewal={date='2027-01-19',notice_days=30}";
const AGREEMENT_ROSTER: &str = "email,license,assigned_on,protected,last_active\n\
        lee@example.com,pro,2020-01-01,false,2021-01-01\n";

#[test]
fn settings_guard_allows_new_deliveries_but_not_a_revised_shared_agreement() {
    use seatwise::apps::portfolio::{CheckBlocker, Schedule, SchedulePins};
    let day = jiff::civil::date(2026, 12, 20);
    let (profile, terms, roster) = (SUITE_EAST, SUITE_TERMS, AGREEMENT_ROSTER);
    let west = profile.replace("east", "west");
    let other = roster.replace("lee@", "jo@");
    let mut files = [
        ("seatwise.d/first.toml", profile),
        ("seatwise.d/second.toml", &west),
        ("seatwise.d/agreements/suite.toml", terms),
        ("east.csv", roster),
        ("west.csv", &other),
    ];
    let capture = SchedulePins {
        settings: Some(None),
        ..Default::default()
    };
    let options = Schedule::default();
    let pin = workspace(&files)
        .unwrap()
        .check_schedule_with_pins(day, options, capture)
        .unwrap()
        .settings_pin
        .unwrap();
    let next = day.tomorrow().unwrap();
    let updated = profile.replace("2026-12-20", "2026-12-21") + "\n# fresh delivery";
    let recent = roster.replace("2021-01-01", "2026-12-21");
    files[0].1 = &updated;
    files[3].1 = &recent;
    let pins = SchedulePins {
        settings: Some(pin.as_str()),
        ..Default::default()
    };
    let current = workspace(&files).unwrap();
    assert_eq!(
        current
            .run_schedule_with_pins(next, options, pins)
            .unwrap()
            .summary_json,
        current.scheduled(next).unwrap().summary_json
    );
    for revision in [
        terms.replace("300", "400"),
        terms.replace("notice_days=30", "notice_days=60"),
    ] {
        let mut changed = files;
        changed[2].1 = &revision;
        let changed = workspace(&changed).unwrap();
        let check = changed
            .check_schedule_with_pins(next, options, pins.expectations())
            .unwrap();
        assert_eq!(check.scheduled_attention, Err(CheckBlocker::Settings));
        assert!(check.settings_pin.is_none());
        assert!(changed.run_schedule_with_pins(next, options, pins).is_err());
    }
}

#[test]
fn renewal_outlook_uses_the_saved_day_and_keeps_past_and_missing_terms_out_of_scope() {
    use seatwise::apps::portfolio::decisions::Decision;

    let day = jiff::civil::date(2026, 12, 20);
    let mut history = seatwise::apps::portfolio::History::new(jiff::civil::date(2028, 1, 1));
    let mut files = Vec::new();
    for (key, deadline, currency, price) in [
        ("past", Some("2026-12-19"), "USD", 100),
        ("now", Some("2026-12-20"), "USD", 200),
        ("last", Some("2027-03-20"), "CAD", 300),
        ("beyond", Some("2027-03-21"), "USD", 400),
        ("unknown", None, "USD", 500),
    ] {
        let mut profile = format!(
            "version=1\napplication='custom'\nworkspace='{key}'\ncsv='{key}.csv'\nas_of='{day}'\n\
             policy.licenses.pro.inactive='unassign'\ncontract.currency='{currency}'\n\
             contract.model='per_assignment'\ncontract.tiers.pro.monthly_cents={price}\n"
        );
        if let Some(date) = deadline {
            profile.push_str(&format!("renewal={{date='{date}',notice_days=0}}"));
        }
        files.push((format!("seatwise.d/{key}.toml"), profile));
        files.push((
            format!("{key}.csv"),
            AGREEMENT_ROSTER.replace("lee@", &format!("{key}@")),
        ));
    }
    let saved = Workspace::from_files(
        files
            .iter()
            .map(|(path, data)| (path.as_str(), data.as_bytes())),
    )
    .unwrap();
    history
        .add(&saved.scheduled(day).unwrap().summary_json)
        .unwrap();
    let outlook = history.renewal_outlook(day, 90).unwrap();
    let due = &outlook.in_window;
    assert_eq!(due.first_deadline, Some("2026-12-20"));
    assert_eq!(due.contracts, 2);
    assert_eq!(due.currencies["USD"].renewal_annual_savings_cents, 2400);
    assert_eq!(due.currencies["CAD"].renewal_annual_savings_cents, 3600);
    assert_eq!(outlook.overdue.currencies["USD"].current_monthly_cents, 100);
    assert_eq!(outlook.later.currencies["USD"].current_monthly_cents, 400);
    assert_eq!(outlook.undated.currencies["USD"].current_monthly_cents, 500);
    let today = history.renewal_outlook(day, 0).unwrap();
    assert_eq!(today.in_window.contracts, 1);
    assert_eq!(today.later.first_deadline, Some("2027-03-20"));
    assert!(
        history
            .renewal_outlook(day.tomorrow().unwrap(), 90)
            .is_err()
    );

    let mut request = saved.decision_template(day).unwrap();
    request
        .sheet
        .record("last", 2, Decision::Accepted, Some("checked"))
        .unwrap();
    let forecast = saved
        .decision_forecast(day, &request.audit_json, &request.sheet, false)
        .unwrap();
    let checked = forecast.renewal_outlook(90).unwrap();
    assert_eq!(checked.in_window.contracts, 2);
    assert_eq!(
        checked.in_window.currencies["USD"].renewal_annual_savings_cents,
        0
    );
    assert_eq!(
        checked.in_window.currencies["CAD"].renewal_annual_savings_cents,
        3600
    );
    assert_eq!(forecast.renewal_outlook(0).unwrap().in_window.contracts, 1);

    let next = day.tomorrow().unwrap();
    let rechecked = saved
        .decision_forecast(next, &request.audit_json, &request.sheet, false)
        .unwrap();
    let tomorrow = rechecked.renewal_outlook(90).unwrap();
    assert_eq!(tomorrow.run_date, "2026-12-21");
    assert_eq!(tomorrow.overdue.contracts, 2);
    assert_eq!(tomorrow.in_window.first_deadline, Some("2027-03-20"));
    assert_eq!(tomorrow.later.contracts, 0);
    assert_eq!(tomorrow.undated.subscriptions, 1);
    assert!(
        saved
            .decision_forecast(
                next.tomorrow().unwrap(),
                &request.audit_json,
                &request.sheet,
                false
            )
            .is_err()
    );
}

#[test]
fn saved_workspace_applies_shared_terms_once_and_holds_unselected_members() {
    let day = jiff::civil::date(2026, 12, 20);
    let (east, terms, roster) = (SUITE_EAST, SUITE_TERMS, AGREEMENT_ROSTER);
    let west = east.replace("east", "west");
    let profiles = [
        ("seatwise.d/first.toml", east),
        ("seatwise.d/second.toml", west.as_str()),
        ("seatwise.d/agreements/suite.toml", terms),
    ];
    assert!(workspace(&profiles[..2]).is_err());
    assert!(workspace(&profiles[1..]).is_err());
    let detached = east.replace("agreement='suite'\n", "");
    assert!(workspace(&[(profiles[0].0, &detached), profiles[1], profiles[2]]).is_err());
    let saved = workspace(&profiles).unwrap();
    let dates = saved.renewals(day, Some(0)).unwrap();
    assert_eq!((dates.profiles, dates.notices.len()), (2, 1));
    assert_eq!(dates.notices[0].profile, "agreement/suite");
    let invoice = b"application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
        agreement,suite,2026-11,USD,3300,3300,true\n";
    let paid = seatwise::apps::contracts::invoices::reconcile(
        &saved.billing_scope().unwrap(),
        invoice.as_slice(),
        day,
        None,
    )
    .unwrap();
    assert_eq!(paid.months["2026-11"]["USD"].configured, 1);
    let other = roster.replace("lee@", "jo@");
    let saved = workspace(&[
        profiles[0],
        profiles[1],
        profiles[2],
        ("east.csv", roster),
        ("west.csv", &other),
    ])
    .unwrap();
    let later = jiff::civil::date(2027, 1, 1);
    let run = saved.scheduled(day).unwrap();
    let next = day.tomorrow().unwrap();
    let mut history = seatwise::apps::portfolio::History::new(next);
    history.add(&run.summary_json).unwrap();
    let (_, totals) = history.runs().next().unwrap();
    assert_eq!(totals.currencies["USD"].current_monthly_cents, 3300);
    assert_eq!(totals.agreements["suite"].subscriptions, 2);
    let newer = west.replace("2026-12-20", "2026-12-21");
    let mismatched = workspace(&[
        profiles[0],
        ("seatwise.d/second.toml", &newer),
        profiles[2],
        ("east.csv", roster),
        ("west.csv", &other),
    ])
    .unwrap();
    history
        .add(&mismatched.scheduled(next).unwrap().summary_json)
        .unwrap();
    let request = mismatched.decision_template(next).unwrap();
    let forecast = mismatched
        .decision_forecast(next, &request.audit_json, &request.sheet, false)
        .unwrap();
    let overdue = forecast.renewal_outlook(90).unwrap().overdue;
    assert_eq!((overdue.contracts, overdue.without_estimate), (1, 2));
    assert!(overdue.currencies.is_empty());
    let change = history.trends().next().unwrap();
    assert_eq!(change.unchanged_dates, 1);
    assert!(change.currencies["USD"].is_none());
    let all = saved.audit(later).unwrap();
    assert_eq!(all.totals.currencies["USD"].next_month_savings_cents, 2000);
    let overview = all.by_application().unwrap();
    assert!(overview.cross_application.is_empty());
    let app = &overview.applications["custom"];
    assert_eq!((app.assigned, app.changes, app.subscriptions), (2, 2, 2));
    assert_eq!(app.currencies, all.totals.currencies);
    assert_eq!(app.currencies["USD"].current_monthly_cents, 3300);
    let missing = history.by_application(next).unwrap();
    let past = history.renewal_outlook(next, 90).unwrap().overdue;
    assert_eq!((past.contracts, past.without_estimate), (1, 2));
    assert!(past.currencies.is_empty());
    let app = &missing.applications["custom"];
    assert_eq!(
        (app.oldest_inventory, app.newest_inventory),
        ("2026-12-20", "2026-12-21")
    );
    assert_eq!(app.without_estimate, 2);
    assert!(app.currencies.is_empty());
    assert!(history.by_application(later).is_err());
    let historical = saved.review(later).unwrap();
    assert_eq!(historical.proposals["first"][0].record(), 2);
    assert_eq!(historical.proposals["second"][0].record(), 2);
    assert_eq!(
        serde_json::to_value(&historical.portfolio).unwrap(),
        serde_json::to_value(&all).unwrap()
    );
    assert!(saved.preview(later, &[("first", &[2])]).is_err());
    assert!(saved.scheduled(later).is_err());
    let selection = saved.preview(day, &[("first", &[2])]).unwrap();
    assert_eq!((selection.totals.changes, selection.totals.keeps), (1, 1));
    let selected = selection.by_application().unwrap();
    let app = &selected.applications["custom"];
    assert_eq!((app.changes, app.keeps), (1, 1));
    assert_eq!(app.currencies["USD"].next_month_savings_cents, 1500);
    let usd = &selection.totals.currencies["USD"];
    assert_eq!(
        (usd.current_monthly_cents, usd.next_month_savings_cents),
        (3300, 1500)
    );
    assert_eq!(saved.preview(day, &[]).unwrap().totals.changes, 0);
    assert!(saved.preview(day, &[("east", &[2])]).is_err());
    assert!(
        saved
            .preview(day, &[("first", &[2]), ("first", &[])])
            .is_err()
    );
}

#[test]
fn offline_follow_ups_minimize_untrusted_evidence_and_cannot_be_selected() {
    use seatwise::apps::portfolio::FollowUp;
    use serde_json::json;

    let today = jiff::civil::date(2026, 12, 20);
    let people = SAMPLE_PEOPLE
        .replace("2026-12-16T08:31:00Z", "private@example.com")
        .replace("2fa_enabled", "last_seen_private@example.com");
    let mut files = [
        (
            "seatwise.d/design.toml",
            "version=1\napplication='figma'\nworkspace='native'\n\
            config='seatwise.toml'\ncsv='people.csv'\nas_of='2026-12-20'",
        ),
        ("seatwise.toml", EXAMPLE_CONFIG),
        ("people.csv", &people),
        (
            "seatwise.d/training.toml",
            include_str!("../examples/custom.toml"),
        ),
        (
            "examples/licenses.sample.csv",
            "last_premium,email,assigned_on,last_use,license,protected\n\
            bad@example.com,lee@example.com,2025-01-01,2026-03-01,pro,false\n",
        ),
    ];
    let saved = workspace(&files).unwrap();
    let checks = saved.follow_ups(jiff::civil::date(2027, 1, 10)).unwrap();
    assert_eq!(checks.portfolio.totals, saved.audit(today).unwrap().totals);
    let mapped = &checks.cases["training"];
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].record(), 2);
    assert_eq!(
        mapped[0].json()["unresolved_activity"],
        json!([
            {"kind":"ordinary","csv_column":null},{"kind":"premium","csv_column":1}
        ])
    );
    let design = &checks.cases["design"];
    assert!(!design.is_empty());
    assert!(
        design
            .iter()
            .all(|case| matches!(case, FollowUp::Figma { .. }))
    );
    assert!(
        design
            .windows(2)
            .all(|pair| pair[0].record() < pair[1].record())
    );
    let private = format!("{:?}", checks.cases);
    assert!(private.contains("unrecognized activity column") && private.contains("invalid value"));
    for forbidden in ["@", "2099-09-17", "2026-03-01", "last_premium", "review_id"] {
        assert!(!private.contains(forbidden));
    }
    for (key, cases) in &checks.cases {
        assert!(
            saved
                .preview(today, &[(key, &[cases[0].record()])])
                .is_err()
        );
    }
    assert!(workspace(&files[..4]).unwrap().follow_ups(today).is_err());
    let future = SAMPLE_PEOPLE.replace("2026-12-16T08:30:00Z", "2099-09-17T08:30:00Z");
    files[2].1 = &future;
    let checks = workspace(&files).unwrap().follow_ups(today).unwrap();
    assert_eq!(
        checks.cases["design"][0].json()["evidence"],
        "verify future date in `last_seen_figma`"
    );
}

#[test]
fn saved_workspace_requires_the_named_addon_even_if_its_scope_exists() {
    let day = jiff::civil::date(2026, 12, 20);
    let base = (
        "seatwise.d/base.toml",
        "version=1\napplication='microsoft-365'\n\
        workspace='suite'\naccount='tenant-1'\ncsv='suite.csv'\nas_of='2026-12-20'\n\
        policy.licenses.pro.inactive='unassign'\n[required_by.assistant]\n\
        application='microsoft-365-copilot'\nworkspace='ai'\nlicense='copilot'\nbase='pro'",
    );
    let addon = "version=1\napplication='microsoft-365-copilot'\nworkspace='ai'\naccount='tenant-1'\n\
        csv='extra.csv'\nas_of='2026-12-20'\npolicy.licenses.copilot.inactive='remove_addon'";
    let unsaved = addon.replace("csv='extra.csv'\nas_of='2026-12-20'\n", "");
    let incomplete = workspace(&[base, ("seatwise.d/assistant.toml", &unsaved)]).unwrap();
    let setup = incomplete.collection_plan().unwrap();
    assert_eq!(setup.profiles["base"].supplements, ["required_by"]);
    assert_eq!(setup.profiles["assistant"].inventory, None);
    assert!(workspace(&[base]).unwrap().collection_plan().is_err());
    assert!(workspace(&[base]).unwrap().contract_register().is_err());
    assert_eq!(incomplete.contract_register().unwrap().contracts, 2);
    let inventory = "account,user_id,email,license,protected,assigned_on,last_active\n\
        tenant-1,u1,lee@example.com,pro,false,2020-01-01,2021-01-01\n";
    let extra = inventory.replace(",pro,", ",copilot,");
    let mut files = [
        base,
        ("seatwise.d/assistant.toml", addon),
        ("suite.csv", inventory),
        ("extra.csv", &extra),
    ];
    let saved = workspace(&files).unwrap();
    let offer = "[contract]\nmodel='per_assignment'\ncurrency='USD'\ntiers.pro.monthly_cents=2000";
    let result = saved.compare_pricing(day, "base", offer).unwrap();
    assert_eq!(result.invoice_profiles, ["base"]);
    assert_eq!(result.proposed.totals.reviews, 1);
    assert_eq!(result.proposed.totals.changes, 0);
    assert_eq!(
        result.proposed.totals.currencies["USD"].next_month_savings_cents,
        0
    );
    assert!(
        saved.sources("base").unwrap()[0]
            .roster
            .contains(&"user_id")
    );
    assert_eq!(saved.audit(day).unwrap().totals.reviews, 1);
    let review = saved.review(day).unwrap();
    assert!(review.proposals["base"].is_empty());
    assert_eq!(review.proposals["assistant"][0].record(), 2);
    assert_eq!(review.portfolio.totals.changes, 1);
    let follow_ups = saved.follow_ups(day).unwrap();
    assert_eq!(follow_ups.cases["base"][0].record(), 2);
    assert!(follow_ups.cases["assistant"].is_empty());
    assert!(saved.preview(day, &[("base", &[2])]).is_err());
    let rates = "[contract]\nmodel='per_assignment'\ncurrency='USD'\n\
        tiers.copilot.monthly_cents=1000\nmeters.calls={basis='consumption',included=20,block_size=5,block_cents=70}";
    let metered = format!("usage='separate.csv'\n{addon}\n{rates}");
    files[1].1 = &metered;
    let separate = workspace(&files).unwrap();
    assert!(separate.audit(day).is_err());
    assert!(separate.compare_pricing(day, "assistant", rates).is_err());
    assert_eq!(
        separate
            .compare_pricing(day, "base", offer)
            .unwrap()
            .proposed
            .totals,
        result.proposed.totals
    );
    let usage = "application,workspace,month,meter,basis,units\n\
        microsoft-365-copilot,ai,2026-11,calls,consumption,21\n";
    let addon_only = workspace(&[base, files[1], files[3], ("separate.csv", usage)]).unwrap();
    let quote = addon_only.compare_pricing(day, "assistant", rates).unwrap();
    assert_eq!(quote.invoice_profiles, ["assistant"]);
    assert_eq!(quote.current.cost.unwrap().monthly_cents, 1070);
    assert!(addon_only.compare_pricing(day, "base", offer).is_err());
    files[1].1 = addon;
    files[1].0 = "seatwise.d/renamed.toml";
    assert!(
        workspace(&files)
            .unwrap()
            .compare_pricing(day, "base", offer)
            .is_err()
    );
    assert!(workspace(&files).unwrap().audit(day).is_err());
    assert!(workspace(&files).unwrap().review(day).is_err());
    let blocked = workspace(&files)
        .unwrap()
        .check_scheduled(day, None, None)
        .unwrap();
    assert_eq!(blocked.json()["profiles"]["base"], "invalid_evidence");
    assert!(!blocked.ready());
}

#[test]
fn saved_workspace_requires_grant_dependencies_and_meter_statements() {
    let day = jiff::civil::date(2026, 12, 20);
    let profile = (
        "seatwise.d/ops.toml",
        "version=1\napplication='custom'\nworkspace='ops'\n\
        csv='seats.csv'\nas_of='2026-12-20'\nusage='usage.csv'\n\
        grants={assignments='groups.csv',memberships='members.csv',group_links='links.csv'}\n\
        policy.owner='okta'\npolicy.licenses.pro.inactive='unassign'\n\
        [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1500\n\
        meters.calls={basis='consumption',included=20,block_size=5,block_cents=70}",
    );
    let files = [
        profile,
        (
            "seats.csv",
            "email,license,authority_id,directory_user_id,protected,assigned_on,last_active\n\
            lee@example.com,pro,dir,u1,false,2020-01-01,2021-01-01\n",
        ),
        (
            "groups.csv",
            "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
            2026-12-20,dir,leaf,okta,group,custom,ops,pro\n\
            2026-12-20,dir,root,okta,group,gong,sales,paid\n",
        ),
        (
            "members.csv",
            "as_of,authority_id,grant_id,user_id,email,inherited\n\
            2026-12-20,dir,leaf,u1,lee@example.com,false\n\
            2026-12-20,dir,root,u1,lee@example.com,true\n",
        ),
        (
            "links.csv",
            "as_of,authority_id,child_group_id,parent_group_id\n\
            2026-12-20,dir,leaf,root\n",
        ),
        (
            "usage.csv",
            "application,workspace,month,meter,basis,units\n\
            custom,ops,2026-11,calls,consumption,26\n",
        ),
    ];
    let saved = workspace(&files).unwrap();
    let sources = saved.sources("ops").unwrap();
    assert!(sources[0].roster.contains(&"directory_user_id"));
    let expected = saved.grant_inputs("ops").unwrap();
    assert_eq!(
        expected.iter().map(|input| input.key).collect::<Vec<_>>(),
        ["assignments", "memberships", "group-links"]
    );
    for (input, (_, bytes)) in expected.iter().zip(&files[2..]) {
        assert_eq!(input.columns.join(","), bytes.lines().next().unwrap());
    }
    let without_meter = workspace(&files[..5]).unwrap();
    let comparison = without_meter.ownership(day).unwrap();
    assert!(!comparison.mapped_reconciled());
    assert_eq!(
        comparison.json(false)["checked"]["ops"]["counts"]["blocked"]["nested"],
        1
    );
    assert_eq!(
        comparison.json(true)["checked"]["ops"]["records"]["blocked"][0]["source"],
        serde_json::json!({"assignment":2, "membership":2})
    );
    assert!(workspace(&files[..4]).unwrap().ownership(day).is_err());
    assert!(saved.review(day).unwrap().proposals["ops"].is_empty());
    let report = saved.audit(day).unwrap();
    assert_eq!((report.totals.reviews, report.totals.changes), (1, 0));
    assert_eq!(report.totals.currencies["USD"].current_monthly_cents, 1640);
    for omitted in 2..files.len() {
        let mut partial = files.to_vec();
        partial.remove(omitted);
        assert!(workspace(&partial).unwrap().audit(day).is_err());
        let check = workspace(&partial)
            .unwrap()
            .check_scheduled(day, None, None)
            .unwrap();
        assert_eq!(check.json()["profiles"]["ops"], "invalid_evidence");
        assert!(!check.ready());
    }
}

#[test]
fn portfolio_ownership_checks_every_claim_before_returning_results() {
    let day = jiff::civil::date(2026, 12, 20);
    let east = "version=1\napplication='custom'\nworkspace='east'\ninbox='incoming'\n\
                grants='east.csv'\n[policy]\nowner='okta'";
    let west = "version=1\napplication='custom'\nworkspace='west'\ncsv='west-roster.csv'\n\
                as_of='2026-12-20'\ngrants='west.csv'\n[policy]\nowner='okta'";
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let a = "2026-12-20,custom,east,lee@example.com,pro,okta,group,tenant,first\n";
    let b = "2026-12-20,custom,west,jo@example.com,pro,okta,group,tenant,second\n";
    let complete = format!("{header}{a}{b}");
    let check = |profile: &str, grants: &str| {
        workspace(&[
            ("seatwise.d/east.toml", east),
            ("seatwise.d/west.toml", profile),
            (
                "incoming/people-2026-12-19.csv",
                "not the selected inventory",
            ),
            (
                "incoming/people-2026-12-20.csv",
                "email,license\nlee@example.com,pro\n",
            ),
            ("west-roster.csv", "email,license\njo@example.com,pro\n"),
            ("east.csv", &complete),
            ("west.csv", grants),
        ])
        .unwrap()
        .ownership(day)
    };
    assert!(
        check(west, &format!("{header}{b}{a}"))
            .unwrap()
            .mapped_reconciled()
    );
    let conflict = check(west, &format!("{header}{b}")).unwrap_err();
    assert!(conflict.contains("inconsistent grant snapshots") && !conflict.contains('@'));
    let omitted = check(&west.replace("grants='west.csv'", ""), "").unwrap_err();
    assert!(omitted.contains("incomplete grant coverage") && !omitted.contains('@'));
    let offer = "[contract]\nmodel='per_assignment'\ncurrency='USD'\ntiers.pro.monthly_cents=2000";
    let price_east = |grants: &str| {
        workspace(&[
            ("seatwise.d/east.toml", east),
            ("seatwise.d/west.toml", west),
            (
                "incoming/people-2026-12-20.csv",
                "email,license\nlee@example.com,pro\n",
            ),
            ("east.csv", &complete),
            ("west.csv", grants),
        ])
        .unwrap()
        .compare_pricing(day, "east", offer)
    };
    assert_eq!(price_east(&complete).unwrap().proposed.totals.audited, 1);
    let conflict = price_east(&format!("{header}{b}")).unwrap_err();
    assert!(conflict.contains("inconsistent grant snapshots") && !conflict.contains('@'));
}

#[test]
fn offline_directory_comparison_requires_the_expected_tenants_and_inventory_date() {
    use seatwise::config::ProviderKind;
    use seatwise::provider::{Comparison, Local, Mapping};

    let config = Config::from_toml_str(
        r#"mode = "identity_provider"
        figma_plan = "enterprise"
        [providers.custom]
        directory_id = "example"
        figma_tenant_id = "123"
        groups = { full = "g1", dev = "g2", collab = "g3", view = "g4" }"#,
    )
    .unwrap();
    let connection = &config.providers()[&ProviderKind::Custom];
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let groups = (1..=4)
        .map(|n| serde_json::json!({"id":format!("g{n}"),"name":"Example","control":"static"}))
        .collect::<Vec<_>>();
    let export = serde_json::json!({
        "version":1, "as_of":today.to_string(), "directory_id":"example", "figma_tenant_id":"123",
        "groups":groups, "users":[{"id":"u1","email":"lee@example.com","active":true,
        "email_verified":true, "memberships":[{"group_id":"g4","origin":"direct"}]}]
    })
    .to_string();
    let parse = |data: &str, day| Local::parse(data.as_bytes(), connection, day);
    let source = parse(&export, Some(today)).unwrap();
    let mapping = Mapping::inspect(&source, connection.groups()).unwrap();
    assert_eq!(
        mapping
            .compare("u1", &"lee@example.com".parse().unwrap(), Seat::View)
            .unwrap(),
        Comparison::Direct
    );
    assert!(parse(&export, Some(today.yesterday().unwrap())).is_err());
    assert!(parse(&export.replace("123", "456"), None).is_err());
    assert!(parse(&export.replace(&today.to_string(), "2000-01-01"), None).is_err());
}

#[test]
fn outreach_reader_requires_the_same_review_only_policy_after_reloading() {
    use seatwise::apps::{
        EvidenceDate, SourceKind,
        collector::Scope,
        evidence::{Action, Outcome, Policy},
        find,
    };
    let scope = Scope {
        application: "outreach",
        workspace: "reps",
        account: Some("sales"),
    };
    let mut policy = find("outreach").unwrap().recommended_policy().unwrap();
    policy.coverage_days = Some(120);
    let source = scope
        .sources(&policy)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == SourceKind::Api)
        .unwrap();
    assert_eq!(source.date, EvidenceDate::Today);
    assert_eq!(source.license, Some("seat"));
    assert_eq!(source.supplied, ["last_sign_in"]);
    assert_eq!(source.roster_activity, ["last_outreach_activity"]);
    let csv = "account,user_id,email,license,protected,assigned_on,last_outreach_activity,seatwise_app,seatwise_as_of,last_sign_in\n\
               sales,g1,lee@example.com,seat,false,2025-01-01,2026-01-01,outreach,2026-12-20,2026-02-01\n";
    let day = jiff::civil::date(2026, 12, 20);
    let audit = |input: &str, p: &Policy| scope.evaluate(input.as_bytes(), p, day, None);
    assert_eq!(audit(csv, &policy).unwrap()[0].outcome, Outcome::Review);
    assert!(audit(&csv.replace(",seat,", ",other,"), &policy).is_err());
    assert!(audit(&csv.replace("assigned_on", "missing"), &policy).is_err());
    for (signal, action) in [
        ("last_login", Action::Review),
        ("last_outreach_activity", Action::Unassign),
    ] {
        policy.signals[1] = signal.into();
        policy.licenses.get_mut("seat").unwrap().inactive = action;
        assert!(
            scope
                .sources(&policy)
                .unwrap()
                .iter()
                .all(|s| s.kind != SourceKind::Api)
        );
        assert!(audit(csv, &policy).is_err());
    }
}

#[test]
fn offline_engine_rechecks_the_scope_and_identities_of_saved_reader_output() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        evidence::{Action, Outcome, Policy, Rule},
        portfolio::{self, Mapped},
    };

    let scope = Scope {
        application: "slack",
        workspace: "team",
        account: Some("T1"),
    };
    let policy = Policy {
        plan: "pro".into(),
        signals: vec!["last_access".into(), "last_active".into()],
        licenses: [("pro".into(), Rule::new(Action::Unassign))].into(),
        ..Policy::default()
    };
    let source = scope
        .sources(&policy)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == SourceKind::Api)
        .unwrap();
    assert_eq!(source.supplied, ["last_access"]);
    assert_eq!(source.roster_activity, ["last_active"]);

    let saved = "account,user_id,email,license,protected,assigned_on,last_active,seatwise_app,seatwise_as_of,last_access\n\
        T1,U1,lee@example.com,pro,false,2025-01-01,2026-01-01,slack,2026-12-20,2026-12-19\n\
        T1,U2,jo@example.com,pro,false,2025-01-01,2026-01-01,slack,2026-12-20,\n";
    let date = jiff::civil::date(2026, 12, 20);
    let evaluate = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, date, None);
    let rows = evaluate(saved).unwrap();
    assert_eq!(rows[0].outcome, Outcome::Keep);
    assert_eq!(rows[1].outcome, Outcome::Review);
    let input = Mapped::new(scope, date, saved.as_bytes(), &policy);
    let report = portfolio::audit(&[input], &[]).unwrap();
    assert_eq!(report.totals.without_estimate, 1);
    assert_eq!((report.totals.keeps, report.totals.reviews), (1, 1));
    let json = serde_json::to_string(&report).unwrap();
    for private in ["@", "U1", "T1", "2026-12-19", "2026-01-01"] {
        assert!(!json.contains(private));
    }
    for bad in [
        saved.replace("T1", "T2"),
        saved.replace("U2", "U1"),
        saved.replace("U2", "U-2"),
        saved.replace("slack", "gong"),
        saved.replace("2026-12-20", "2026-12-19"),
        saved.replace("last_access", "last_login"),
    ] {
        assert!(evaluate(&bad).is_err());
    }
}

#[test]
fn offline_portfolio_reprices_selected_assignments_without_losing_reviews_or_stock() {
    use seatwise::apps::{
        collector::Scope,
        contracts::{Contract, RenewalSplit},
        evidence::Policy,
        portfolio::{self, Figma, Mapped},
    };

    #[derive(serde::Deserialize)]
    struct Sample {
        policy: Policy,
        contract: Contract,
    }
    let mut sample: Sample = toml::from_str(include_str!("../examples/custom.toml")).unwrap();
    sample.policy.max_changes = 1;
    let date = jiff::civil::date(2026, 12, 20);
    let mapped = Mapped {
        contract: Some(&sample.contract),
        ..Mapped::new(
            Scope {
                application: "custom",
                workspace: "sample",
                account: None,
            },
            date,
            include_bytes!("../examples/licenses.sample.csv"),
            &sample.policy,
        )
    };
    let config = Config::from_toml_str(
        r#"[billing]
        model = "prepaid"
        currency = "USD"
        monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
        purchased = { full = 8, dev = 2, collab = 2 }"#,
    )
    .unwrap();
    let design = Figma {
        workspace: "design",
        account: Some("tenant-123"),
        as_of: date,
        inventory: SAMPLE_PEOPLE.as_bytes(),
        config: &config,
        selected: None,
    };
    let mut full = portfolio::audit(&[mapped], &[design]).unwrap();
    let summary = &full.subscriptions[0];
    assert_eq!(
        (
            summary.audited,
            summary.changes,
            summary.reviews,
            summary.keeps
        ),
        (5, 2, 1, 2)
    );
    let opportunities = summary.opportunities.as_ref().unwrap();
    assert_eq!(
        (
            opportunities.inactive,
            opportunities.underutilized,
            opportunities.overlicensed
        ),
        (1, 1, Some(2))
    );
    let bill = summary.billing.as_ref().unwrap();
    assert_eq!(
        (
            bill.current_monthly_cents,
            bill.next_month_savings_cents,
            bill.renewal_annual_savings_cents
        ),
        (10900, -450, 37800)
    );
    let usd = &full.totals.currencies["USD"];
    assert_eq!(usd.current_monthly_cents, 33500);
    assert_eq!(usd.next_month_savings_cents, -1450);
    assert_eq!(usd.renewal_annual_savings_cents, 120000);
    assert_eq!(usd.prepaid.unwrap().purchased, 19);
    assert_eq!(usd.prepaid.unwrap().additional_needed, 2);
    let json = serde_json::to_string(&full).unwrap();
    for private in ["@", "tenant-123", "Avery", "2026-05-04", "2026-04-01"] {
        assert!(!json.contains(private));
    }
    let overview = full.by_application().unwrap();
    let custom = &overview.applications["custom"];
    let figma = &overview.applications["figma"];
    assert_eq!(custom.currencies["USD"].current_monthly_cents, 10900);
    assert_eq!(figma.currencies["USD"].current_monthly_cents, 22600);
    assert_eq!(custom.prepaid.unwrap().purchased, 7);
    assert_eq!(figma.prepaid.unwrap().purchased, 12);
    full.totals.without_estimate = 2;
    assert!(full.by_application().is_err());
    let select = |custom: &[usize], figma: &[usize]| {
        portfolio::audit(
            &[Mapped {
                selected: Some(custom),
                ..mapped
            }],
            &[Figma {
                selected: Some(figma),
                ..design
            }],
        )
    };
    let scenario = select(&[3], &[6]).unwrap();
    let t = &scenario.totals;
    assert_eq!((t.audited, t.changes, t.reviews, t.keeps), (17, 2, 5, 10));
    let usd = &t.currencies["USD"];
    assert_eq!(usd.next_month_savings_cents, 0);
    assert_eq!(
        usd.renewal_split,
        Some(RenewalSplit {
            without_changes_cents: 56400,
            from_changes_cents: 45600,
        })
    );
    assert_eq!(usd.prepaid.unwrap().reclaimable, 2);
    assert_eq!(usd.prepaid.unwrap().spares_used, 1);
    let held = select(&[], &[]).unwrap();
    assert_eq!((held.totals.changes, held.totals.reviews), (0, 5));
    assert_eq!(
        held.totals.currencies["USD"].renewal_annual_savings_cents,
        56400
    );
    for invalid in [&[3, 3][..], &[4], &[5], &[7], &[0]] {
        assert!(select(invalid, &[]).is_err());
    }
    for invalid in [&[6, 6][..], &[2], &[5], &[14], &[0]] {
        assert!(select(&[], invalid).is_err());
    }
    assert!(select(&[2, 3], &[]).is_err());
    assert!(
        portfolio::audit(
            &[],
            &[
                design,
                Figma {
                    workspace: "other",
                    account: None,
                    ..design
                }
            ]
        )
        .is_err()
    );
    assert!(portfolio::audit(&[], &[]).is_err());
}

#[test]
fn offline_forecasts_distinguish_invalid_terms_from_incomplete_billing_evidence() {
    use seatwise::apps::{
        collector::Scope,
        contracts::Contract,
        portfolio::{self, Mapped},
    };

    let date = jiff::civil::date(2026, 1, 15);
    let scope = Scope {
        application: "custom",
        workspace: "tools",
        account: None,
    };
    let policy = toml::from_str("licenses.pro.inactive='unassign'").unwrap();
    let inventory = b"email,license,protected,assigned_on,last_active\n\
        lee@example.com,pro,false,2024-01-01,2024-02-01\n";
    let input = Mapped::new(scope, date, inventory, &policy);
    let contract: Contract = toml::from_str(
        "currency='EUR'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1500\n\
        meters.calls={basis='consumption',included=20,block_size=5,block_cents=70}",
    )
    .unwrap();
    let statement = "application,workspace,month,meter,basis,units\ncustom,tools,2025-12,calls,consumption,26\n";
    let metered = Mapped {
        contract: Some(&contract),
        usage: Some(statement.as_bytes()),
        ..input
    };
    let report = portfolio::audit(&[metered], &[]).unwrap();
    let eur = &report.totals.currencies["EUR"];
    assert_eq!(
        report.by_application().unwrap().applications["custom"].currencies["EUR"],
        *eur
    );
    assert_eq!(
        (eur.current_monthly_cents, eur.next_month_savings_cents),
        (1640, 1500)
    );
    for bad in [
        statement.replace("2025-12", "2026-01"),
        statement.replace("tools", "other"),
        format!("{statement}custom,tools,2025-12,calls,consumption,26\n"),
    ] {
        let rejected = portfolio::audit(
            &[Mapped {
                usage: Some(bad.as_bytes()),
                ..metered
            }],
            &[],
        )
        .unwrap();
        assert_eq!(
            (rejected.totals.changes, rejected.totals.without_estimate),
            (1, 1)
        );
        assert!(rejected.totals.currencies.is_empty());
        assert!(rejected.subscriptions[0].limitation.is_some());
    }
    for bad in [
        Mapped {
            usage: None,
            ..metered
        },
        Mapped {
            contract: None,
            ..metered
        },
    ] {
        assert!(portfolio::audit(&[bad], &[]).is_err());
    }
    let short = toml::from_str(
        "currency='USD'\nmodel='prepaid'\ntiers.pro={monthly_cents=1500,purchased=0}",
    )
    .unwrap();
    let unpriced = Mapped {
        contract: Some(&short),
        ..input
    };
    let report = portfolio::audit(&[unpriced], &[]).unwrap();
    assert_eq!(
        report.subscriptions[0].limitation.as_deref(),
        Some("assignments exceed paid inventory")
    );
    assert_eq!(report.totals.changes, 1);
    assert_eq!(report.totals.without_estimate, 1);
    for (application, reason) in [
        ("cursor", "Cursor seat tiers"),
        ("freshdesk", "Freshdesk full-time seats"),
    ] {
        let unsupported = Mapped {
            scope: Scope {
                application,
                ..scope
            },
            ..unpriced
        };
        assert!(
            portfolio::audit(&[unsupported], &[])
                .unwrap_err()
                .contains(reason)
        );
    }
}

#[test]
fn bounded_activity_discovery_distinguishes_importable_from_older_events() {
    use seatwise::apps::{ActivityHistory, SourceKind, collector::Scope, evidence::Policy, find};

    let scope = Scope {
        application: "notion",
        workspace: "training",
        account: Some("aaaaaaaa-1111-4111-8111-000000000001"),
    };
    let mut policy = Policy {
        plan: "enterprise".into(),
        days: 400,
        signals: find("notion")
            .unwrap()
            .signals
            .iter()
            .map(|s| s.to_string())
            .collect(),
        ..Policy::default()
    };
    for cutoff in [364, 365, 366] {
        policy
            .signal_days
            .insert("last_page_activity".into(), cutoff);
        let native = scope
            .sources(&policy)
            .unwrap()
            .into_iter()
            .find(|s| matches!(s.kind, SourceKind::Native(_)));
        assert_eq!(native.is_some(), cutoff <= 365);
        if let Some(source) = native {
            assert!(source.periods.unwrap().accepts(cutoff));
            assert_eq!(
                source.history,
                ActivityHistory::BoundedEvents {
                    window_days: cutoff,
                    maximum_days: Some(365),
                    first_stale_period: (cutoff == 364).then_some(365),
                }
            );
        }
    }
}

#[test]
fn plan_dates_match_eligible_readers_and_native_rosters_before_setup() {
    use seatwise::apps::{
        CATALOG, Collection, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Policy, Rule},
    };

    for app in CATALOG {
        for row in app.plans() {
            let c = row.capabilities;
            assert_eq!(c.native_activity.is_some(), c.native_format.is_some());
            if c.activity_api != Support::Conditional || app.collection == Collection::People {
                assert!(c.api_signal.is_none());
                continue;
            }
            let account = match app.collection {
                Collection::Mapped if app.id == "claude" => "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
                Collection::Mapped if app.id == "salesforce" => "00D000000000001EAA",
                Collection::Directory => "C123",
                Collection::AccessLogs if row.plan == "enterprise-plus" => "E77",
                Collection::AccessLogs => "T77",
                Collection::GongDaily => "us-42",
                Collection::CopilotReport => "11111111-2222-3333-4444-555555555555",
                _ => "42",
            };
            let scope = Scope {
                application: app.id,
                workspace: "sample",
                account: Some(account),
            };
            let mut policy = if app.collection == Collection::ZoomHosts {
                app.host_period_policy(row.plan).unwrap()
            } else if c.preset.is_some() {
                app.recommended_policy_for(row.plan).unwrap()
            } else {
                Policy {
                    plan: row.plan.into(),
                    signals: app.signals.iter().map(|s| s.to_string()).collect(),
                    licenses: [("seat".into(), Rule::new(Action::Keep))].into(),
                    ..Policy::default()
                }
            };
            if policy.signals.len() == 1 {
                policy.signals.push("last_active".into());
            }
            policy.coverage_days = Some(90);
            let name = format!("{} / {}", app.id, row.plan);
            let sources = scope
                .sources(&policy)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let api = sources
                .iter()
                .find(|s| s.kind == SourceKind::Api)
                .expect(&name);
            assert_eq!(api.supplied, [c.api_signal.expect(&name)], "{name}");
            assert!(!api.roster_activity.is_empty(), "{name}");
            if let Some(native) = sources
                .iter()
                .find(|s| matches!(s.kind, SourceKind::Native(_)))
            {
                let dates = c.native_activity.expect(&name);
                assert_eq!(dates.supplied, native.supplied, "{name}");
                assert_eq!(dates.roster_activity, native.roster_activity, "{name}");
                if let Some(events) = native.google_service_events {
                    assert_eq!(dates.supplemental, events);
                }
            }
        }
    }
}

#[test]
fn exact_plan_discovery_distinguishes_export_limits_from_reader_permissions() {
    use seatwise::apps::{Support, find};

    let figma = find("figma").unwrap();
    assert!(figma.plan("enterprize").is_none());
    let pro = figma.plan("professional").unwrap().capabilities;
    assert_eq!(pro.inventory, Support::Unsupported);
    assert_eq!(pro.audit, Support::Unsupported);
    assert_eq!(pro.changes, Support::Unsupported);
    assert!(pro.pricing_models.is_empty() && pro.read_access.is_none());
    let org = figma.plan("organization").unwrap().capabilities;
    assert_eq!(org.audit, Support::Supported);
    assert_eq!(org.changes, Support::Manual);
    assert!(org.read_access.is_none());
    let enterprise = figma.plan("enterprise").unwrap().capabilities;
    assert_eq!(enterprise.changes, Support::Conditional);
    assert!(enterprise.read_access.unwrap().contains("Activity Logs"));

    for (app, plan) in [("miro", "free"), ("zoom", "basic"), ("gitlab", "free")] {
        let c = find(app).unwrap().plan(plan).unwrap().capabilities;
        assert!(c.read_access.is_none() && c.api_signal.is_none());
    }
    let info = find("zoominfo")
        .unwrap()
        .plan("unknown")
        .unwrap()
        .capabilities;
    assert_eq!(info.activity_api, Support::Unsupported);
    assert!(info.read_access.unwrap().contains("Usage Data CSV"));
}

#[test]
fn plan_comparison_distinguishes_provisioning_from_local_evidence_and_proposals() {
    use seatwise::apps::{Availability, CATALOG, Collection, Support, evidence::Action, find};
    use seatwise::config::BillingModel;

    for app in CATALOG {
        let mut keys = BTreeSet::new();
        for row in app.plans() {
            assert!(keys.insert(row.plan), "{}: {}", app.id, row.plan);
            let c = row.capabilities;
            if let Some(columns) = c.fixed_signals {
                let policy = app.recommended_policy_for(row.plan).unwrap();
                assert_eq!(policy.signals, columns);
            }
            if let Some(policy) = c.manual_policy {
                let changes = policy
                    .options
                    .iter()
                    .any(|option| !matches!(option.action, Action::Keep | Action::Review));
                assert_eq!(
                    c.changes,
                    if changes {
                        Support::Manual
                    } else {
                        Support::Unsupported
                    }
                );
            } else if app.collection == Collection::Capacity {
                assert_eq!(c.capacity.is_some(), row.plan != "unknown");
                assert_eq!(c.changes, Support::Unsupported);
                assert!(c.pricing_models.is_empty() && c.collector_format.is_none());
            } else {
                assert_eq!(app.id, "figma");
            }
        }
        assert!(keys.contains("unknown"));
    }

    let slack = find("slack").unwrap();
    let pro = slack.plans().find(|p| p.plan == "pro").unwrap();
    assert_eq!(pro.capabilities.activity_api, Support::Conditional);
    assert!(matches!(pro.provisioning.status, Availability::Unsupported));
    let enterprise = slack.plans().find(|p| p.plan == "enterprise").unwrap();
    assert_eq!(enterprise.capabilities.activity_api, Support::Unsupported);
    assert!(matches!(
        enterprise.provisioning.status,
        Availability::Documented
    ));
    assert_eq!(
        find("onepassword")
            .unwrap()
            .capabilities("business")
            .pricing_models,
        &[BillingModel::PerAssignment]
    );
    assert!(
        find("docker")
            .unwrap()
            .capabilities("business")
            .pricing_models
            .is_empty()
    );
}

#[test]
fn discovered_manual_rules_agree_with_the_public_policy_validator() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Policy, Rule},
        find,
    };
    for (application, plan, license, action, destination, allowed) in [
        (
            "onepassword",
            "business",
            "member",
            Action::Review,
            None,
            true,
        ),
        ("onepassword", "business", "guest", Action::Keep, None, true),
        (
            "onepassword",
            "business",
            "guest",
            Action::Review,
            None,
            false,
        ),
        (
            "onepassword",
            "business",
            "member",
            Action::Suspend,
            None,
            false,
        ),
        (
            "onepassword",
            "unknown",
            "member",
            Action::Review,
            None,
            false,
        ),
        (
            "hubspot",
            "starter-seats",
            "core",
            Action::Downgrade,
            Some("view-only"),
            true,
        ),
        (
            "hubspot",
            "starter-seats",
            "sales",
            Action::Downgrade,
            Some("view-only"),
            false,
        ),
        (
            "hubspot",
            "enterprise-seats",
            "service",
            Action::Downgrade,
            Some("view-only"),
            true,
        ),
        (
            "hubspot",
            "professional-seats",
            "revenue",
            Action::Downgrade,
            Some("partner"),
            false,
        ),
        (
            "hubspot",
            "enterprise",
            "core",
            Action::Downgrade,
            Some("view-only"),
            false,
        ),
        (
            "hubspot",
            "enterprise-seats",
            "sales",
            Action::RemoveAccess,
            None,
            false,
        ),
        ("webex", "suite", "suite", Action::Review, None, true),
        ("webex", "unknown", "suite", Action::Review, None, false),
        ("webex", "suite", "basic", Action::Review, None, false),
        ("webex", "suite", "suite", Action::Deactivate, None, false),
        ("smartsheet", "pro", "member", Action::Review, None, true),
        (
            "smartsheet",
            "legacy",
            "member",
            Action::Review,
            None,
            false,
        ),
        (
            "smartsheet",
            "business",
            "provisional",
            Action::Review,
            None,
            false,
        ),
        (
            "smartsheet",
            "enterprise",
            "member",
            Action::RemoveAccess,
            None,
            false,
        ),
        ("box", "business", "managed", Action::Review, None, true),
        (
            "box",
            "enterprise",
            "managed",
            Action::Deactivate,
            None,
            false,
        ),
        ("box", "unknown", "managed", Action::Unassign, None, false),
        ("dropbox", "standard", "team", Action::Review, None, true),
        ("dropbox", "advanced", "team", Action::Suspend, None, false),
        (
            "dropbox",
            "enterprise",
            "team",
            Action::RemoveAccess,
            None,
            false,
        ),
        ("dropbox", "unknown", "team", Action::Unassign, None, false),
        ("zendesk", "suite", "agent", Action::Review, None, true),
        ("zendesk", "support", "agent", Action::Suspend, None, false),
        ("zendesk", "unknown", "agent", Action::Review, None, false),
        (
            "freshdesk",
            "growth",
            "full-time",
            Action::Review,
            None,
            true,
        ),
        (
            "freshdesk",
            "pro",
            "occasional",
            Action::Review,
            None,
            false,
        ),
        (
            "freshdesk",
            "enterprise",
            "full-time",
            Action::Deactivate,
            None,
            false,
        ),
        (
            "freshdesk",
            "unknown",
            "full-time",
            Action::Review,
            None,
            false,
        ),
        ("docker", "business", "desktop", Action::Review, None, true),
        ("docker", "team", "desktop", Action::Review, None, true),
        ("docker", "team", "desktop", Action::Unassign, None, false),
        ("docker", "business", "seat", Action::Review, None, false),
        ("docker", "unknown", "desktop", Action::Review, None, false),
        ("zoominfo", "unknown", "seat", Action::Review, None, true),
        (
            "zoominfo",
            "unknown",
            "seat",
            Action::Deactivate,
            None,
            false,
        ),
        ("zoominfo", "sales", "custom", Action::Unassign, None, false),
        (
            "gemini",
            "business-standard",
            "expanded",
            Action::Review,
            None,
            true,
        ),
        (
            "gemini",
            "enterprise-plus",
            "expanded",
            Action::RemoveAddon,
            None,
            false,
        ),
        (
            "gemini",
            "business-plus",
            "workspace",
            Action::Review,
            None,
            false,
        ),
        (
            "gemini",
            "business-starter",
            "expanded",
            Action::Review,
            None,
            false,
        ),
        (
            "dropbox",
            "business",
            "personal",
            Action::Review,
            None,
            false,
        ),
        ("custom", "unknown", "user", Action::Review, None, true),
        ("jira", "premium", "user", Action::RemoveAccess, None, true),
        (
            "confluence",
            "free",
            "user",
            Action::RemoveAccess,
            None,
            false,
        ),
        (
            "notion",
            "enterprise",
            "guest",
            Action::RemoveAccess,
            None,
            false,
        ),
        (
            "chatgpt-enterprise",
            "edu",
            "chatgpt",
            Action::RemoveAccess,
            None,
            true,
        ),
        (
            "claude",
            "team",
            "premium",
            Action::Downgrade,
            Some("basic"),
            false,
        ),
        (
            "claude",
            "team",
            "premium",
            Action::Downgrade,
            Some("standard"),
            true,
        ),
        (
            "claude",
            "unknown",
            "premium",
            Action::RemoveAccess,
            None,
            false,
        ),
        ("gitlab", "ultimate", "user", Action::Suspend, None, false),
        (
            "mural",
            "enterprise",
            "full",
            Action::Downgrade,
            Some("limited"),
            false,
        ),
        (
            "mural",
            "enterprise-tiered",
            "full",
            Action::Downgrade,
            Some("limited"),
            true,
        ),
        (
            "mural",
            "enterprise-tiered",
            "full",
            Action::Downgrade,
            Some("guest"),
            false,
        ),
        (
            "mural",
            "enterprise-tiered",
            "full",
            Action::Deactivate,
            None,
            false,
        ),
        (
            "miro",
            "enterprise",
            "full",
            Action::Downgrade,
            Some("free-restricted"),
            false,
        ),
        (
            "miro",
            "enterprise-flp",
            "collaborate",
            Action::Downgrade,
            Some("free-restricted"),
            true,
        ),
        (
            "miro",
            "enterprise-flp",
            "full",
            Action::Downgrade,
            Some("free"),
            false,
        ),
        (
            "miro",
            "enterprise-flp",
            "advanced",
            Action::Downgrade,
            Some("free-restricted"),
            false,
        ),
        (
            "github-copilot",
            "business",
            "copilot",
            Action::Unassign,
            None,
            false,
        ),
        (
            "custom",
            "unknown",
            "extra",
            Action::RemoveAddon,
            None,
            true,
        ),
    ] {
        let choices = find(application)
            .unwrap()
            .capabilities(plan)
            .manual_policy
            .unwrap();
        let offered = choices
            .for_license(license)
            .any(|o| o.action == action && o.target.is_none_or(|t| Some(t) == destination));
        assert_eq!(offered, allowed, "{application} / {plan}");
        let scope = Scope {
            application,
            workspace: "example",
            account: matches!(
                application,
                "onepassword" | "zendesk" | "freshdesk" | "docker" | "mural"
            )
            .then_some("demo"),
        };
        let mut policy = Policy {
            plan: plan.into(),
            signals: find(application)
                .unwrap()
                .signals
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ..Policy::default()
        };
        let mut rule = Rule::new(action);
        if let Some(target) = destination {
            rule.target = Some(target.into());
            policy
                .licenses
                .insert(target.into(), Rule::new(Action::Keep));
        }
        policy.licenses.insert(license.into(), rule);
        assert_eq!(
            scope.validate_policy(&policy).is_ok(),
            allowed,
            "{application} / {plan}"
        );
    }
}

#[test]
fn zoom_workplace_reconciles_paid_assignments_before_recommending_basic() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome, Owner},
        find,
        portfolio::{Mapped, audit},
    };
    let app = find("zoom").unwrap();
    let day = jiff::civil::date(2026, 4, 30);
    let scope = Scope {
        application: "zoom",
        workspace: "meetings",
        account: Some("12345"),
    };
    let roster = "account,user_id,email,license,protected,assigned_on,product_scope,single_paid_plan,snapshot_date,member_status,member_role,licenses_assigned,pending_invites,activity_through,basic_ready,dependent_addons,meetings_cleared,recordings_cleared\n\
        12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2025-01-01,pro-workplace,true,2026-04-30,active,member,2,0,2026-04-30,true,false,true,true\n\
        12345,aaaaaaaaaaaaaaaaaaaaa2,pat@example.com,licensed,true,2025-01-01,pro-workplace,true,2026-04-30,active,owner,2,0,2026-04-30,,,,\n";
    let mut policy = app.recommended_policy_for("pro-workplace").unwrap();
    let report = String::from_utf8(
        scope
            .template(&policy, roster.as_bytes(), day, 120)
            .unwrap(),
    )
    .unwrap()
    .replace(
        "lee@example.com,licensed,,,",
        "lee@example.com,licensed,2026-04-25,2026-04-20,2025-12-15",
    );
    let joined = scope
        .import(&policy, roster.as_bytes(), report.as_bytes(), day, 120)
        .unwrap();
    let check = |policy: &_, csv: &[u8]| scope.evaluate(csv, policy, day, None);
    assert_eq!(check(&policy, &joined).unwrap()[0].outcome, Outcome::Review);
    policy.coverage_days = Some(120);
    let rows = check(&policy, &joined).unwrap();
    assert_eq!(rows[0].classification, Classification::Underutilized);
    assert_eq!(rows[0].outcome, Outcome::Propose(Action::Downgrade));
    assert_eq!(rows[0].target.as_deref(), Some("basic"));
    assert_eq!(rows[1].outcome, Outcome::Keep);
    let csv = String::from_utf8(joined).unwrap();
    for (old, new) in [
        ("true,false,true,true", "false,false,true,true"),
        ("true,false,true,true", "true,true,true,true"),
        ("true,false,true,true", "true,,true,true"),
        ("true,false,true,true", "true,false,false,true"),
        ("true,false,true,true", "true,false,true,"),
        ("2026-04-30,true,false", "2026-04-29,true,false"),
        ("2026-04-25", "2026-04-19"),
        ("2025-12-15", ""),
    ] {
        let held = check(&policy, csv.replace(old, new).as_bytes()).unwrap();
        assert_eq!(held[0].outcome, Outcome::Review, "{new}");
        assert!(held[0].target.is_none());
    }
    for bad in [
        csv.lines().take(2).collect::<Vec<_>>().join("\n"),
        csv.replace("member,2", "member,1"),
        csv.replace("owner,2,0", "owner,2,1"),
        csv.replace("licensed,true", "licensed,false"),
        csv.replace("active,member", "pending,member"),
        csv.replace("pro-workplace,true", "pro-workplace,false"),
        csv.replace("pro-workplace", "business-workplace"),
        csv.replace("2026-04-30,active", "2026-04-29,active"),
        csv.replace("aaaaaaaaaaaaaaaaaaaaa1", "bad-id"),
        csv.replace("aaaaaaaaaaaaaaaaaaaaa2", "aaaaaaaaaaaaaaaaaaaaa1"),
        csv.replace("licensed,true", "basic,true"),
    ] {
        assert!(check(&policy, bad.as_bytes()).is_err());
    }
    let mut modified = app.recommended_policy_for("pro-workplace").unwrap();
    modified.coverage_days = Some(120);
    modified.owner = Owner::Okta;
    assert_eq!(
        check(&modified, csv.as_bytes()).unwrap()[0].outcome,
        Outcome::Review
    );
    modified
        .licenses
        .get_mut("licensed")
        .unwrap()
        .premium_activity = None;
    assert!(scope.validate_policy(&modified).is_err());
    modified.licenses.get_mut("licensed").unwrap().inactive = Action::Unassign;
    modified.licenses.get_mut("licensed").unwrap().target = None;
    assert!(scope.validate_policy(&modified).is_err());
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    assert!(check(&app.recommended_policy_for("pro").unwrap(), csv.as_bytes()).is_err());

    let terms = "currency='USD'\nmodel='prepaid'\n\
        tiers.licensed={monthly_cents=1600,purchased=3,minimum=1}\n\
        tiers.basic={monthly_cents=0,unlimited=true}";
    let forecast = |terms: &str, data: &[u8], selected: Option<&[usize]>| {
        let contract = toml::from_str(terms).unwrap();
        let mut member = Mapped::new(scope, day, data, &policy);
        member.contract = Some(&contract);
        member.selected = selected;
        audit(&[member], &[])
    };
    let projected = forecast(terms, csv.as_bytes(), None).unwrap();
    let bill = projected.subscriptions[0].billing.as_ref().unwrap();
    assert_eq!(bill.next_month_savings_cents, 0);
    assert_eq!(bill.renewal_annual_savings_cents, 38400);
    let blocked = csv.replace("true,false,true,true", "true,true,true,true");
    assert!(forecast(terms, blocked.as_bytes(), Some(&[2])).is_err());
    let held = forecast(terms, blocked.as_bytes(), None).unwrap();
    assert_eq!(
        held.subscriptions[0]
            .billing
            .as_ref()
            .unwrap()
            .renewal_annual_savings_cents,
        19200
    );
    for invalid in [
        terms.replace("minimum=1", "minimum=0"),
        terms.replace("unlimited=true", "purchased=1"),
    ] {
        assert!(forecast(&invalid, csv.as_bytes(), None).is_err());
    }

    for plan in [
        "pro-workplace",
        "business-workplace",
        "enterprise-workplace",
    ] {
        let mut host = app.host_period_policy(plan).unwrap();
        host.coverage_days = Some(120);
        let seat_list = roster.replace("pro-workplace", plan);
        let (spec, pin) = scope.collector_spec(&host).unwrap();
        let template = scope
            .bound_template(&host, seat_list.as_bytes(), day, 120)
            .unwrap();
        let template_pin = digest(&template);
        let exchange = seatwise::apps::collector::Exchange {
            spec: &spec,
            spec_sha256: &pin,
            template: &template,
            template_sha256: &template_pin,
        };
        let report = String::from_utf8(template.clone()).unwrap();
        let request = exchange.request(day, 120).unwrap();
        assert!(matches!(
            request.history(),
            seatwise::apps::ActivityHistory::PositiveIntervals {
                signal: "last_host_period_end",
                interval_days: 24,
                period_days: 120,
                ..
            }
        ));
        for (end, valid) in [
            ("2026-04-06", true),
            ("2026-04-05", false),
            ("2025-12-31", false),
        ] {
            let response = report.replacen(",,,\n", &format!(",,{end},\n"), 1);
            let built = request.respond(|field| {
                Ok((field.column == "last_host_period_end").then(|| end.parse().unwrap()))
            });
            assert_eq!(built.is_ok(), valid);
            assert_eq!(exchange.check(response.as_bytes(), day, 120).is_ok(), valid);
            assert_eq!(
                scope
                    .import_bound(&host, seat_list.as_bytes(), response.as_bytes(), day, 120)
                    .is_ok(),
                valid
            );
        }
        let reader = scope
            .sources(&host)
            .unwrap()
            .into_iter()
            .find(|s| s.kind == SourceKind::Api)
            .unwrap();
        assert!(reader.roster.contains(&"basic_ready"));
        let dated = csv
            .replace("pro-workplace", plan)
            .replace("last_hosted", "last_host_period_end")
            .replace("2026-04-20", "2026-04-30");
        assert_eq!(
            check(&host, dated.as_bytes()).unwrap()[0].outcome,
            Outcome::Propose(Action::Downgrade)
        );
        let inconsistent = dated.replace("2026-04-25", "2026-04-06");
        assert_eq!(
            check(&host, inconsistent.as_bytes()).unwrap()[0].outcome,
            Outcome::Review
        );
    }
}

#[test]
fn mural_counts_every_internal_member_and_requires_complete_full_feature_evidence() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Classification, Outcome, Owner},
        find,
    };
    let app = find("mural").unwrap();
    let scope = Scope {
        application: "mural",
        workspace: "design",
        account: Some("studio"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    for plan in ["free", "team-plus", "business", "enterprise", "unknown"] {
        assert!(app.recommended_policy_for(plan).is_err());
        assert!(app.capabilities(plan).pricing_models.is_empty());
    }
    let mut policy = app.recommended_policy_for("enterprise-tiered").unwrap();
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    let roster = "email,license,assigned_on,protected,account,user_id,product_scope,snapshot_date,member_status,member_role,trial,pending_invites,full_count,limited_count,activity_through,limited_ready\n\
        lee@example.com,full,2025-01-01,false,studio,m1,enterprise-tiered,2026-12-20,active,member,false,0,2,1,2026-12-20,true\n\
        pat@example.com,full,2025-01-01,true,studio,m2,enterprise-tiered,2026-12-20,active,company-admin,false,0,2,1,,false\n\
        sam@example.com,limited,2025-01-01,false,studio,m3,enterprise-tiered,2026-12-20,active,member,false,0,2,1,,false\n";
    let report = String::from_utf8(
        scope
            .template(&policy, roster.as_bytes(), day, 120)
            .unwrap(),
    )
    .unwrap()
    .replace(
        "m1,lee@example.com,full,,",
        "m1,lee@example.com,full,2026-12-15,2026-07-01",
    );
    let joined = scope
        .import(&policy, roster.as_bytes(), report.as_bytes(), day, 120)
        .unwrap();
    let rows = |policy: &_, data: &[u8]| scope.evaluate(data, policy, day, None).unwrap();
    assert_eq!(rows(&policy, &joined)[0].outcome, Outcome::Review);
    policy.coverage_days = Some(120);
    let findings = rows(&policy, &joined);
    assert_eq!(findings[0].outcome, Outcome::Propose(Action::Downgrade));
    assert_eq!(findings[0].classification, Classification::Underutilized);
    assert_eq!(findings[0].target.as_deref(), Some("limited"));
    assert!(findings[1..].iter().all(|r| r.outcome == Outcome::Keep));
    let terms = "currency='USD'\nmodel='prepaid'\nfixed_monthly_cents=5000\n\
        tiers.full={monthly_cents=2000,purchased=3,minimum=1}\n\
        tiers.limited={monthly_cents=0,unlimited=true}";
    let forecast = |terms: &str, selected: Option<&[usize]>| {
        use seatwise::apps::portfolio::{Mapped, audit};
        let contract = toml::from_str(terms).unwrap();
        let mut member = Mapped::new(scope, day, &joined, &policy);
        member.contract = Some(&contract);
        member.selected = selected;
        audit(&[member], &[])
    };
    let proposed = forecast(terms, None).unwrap();
    let bill = proposed.subscriptions[0].billing.as_ref().unwrap();
    assert_eq!(bill.current_monthly_cents, 11000);
    assert_eq!(bill.next_month_savings_cents, 0);
    assert_eq!(bill.renewal_annual_savings_cents, 48000);
    let held = forecast(terms, Some(&[])).unwrap();
    assert_eq!(
        held.subscriptions[0]
            .billing
            .as_ref()
            .unwrap()
            .renewal_annual_savings_cents,
        24000
    );
    assert!(forecast(&terms.replace("5000", "0"), None).is_err());
    assert!(forecast(&terms.replace("unlimited=true", "purchased=1"), None).is_err());
    let joined = String::from_utf8(joined).unwrap();
    for incomplete in [
        joined.replace("2026-12-20,true,", "2026-12-18,true,"),
        joined.replace("2026-12-20,true,", "2026-12-20,false,"),
        joined.replace("2026-12-15", "2026-06-30"),
        joined.replace("2026-07-01", ""),
        joined.replace("2026-07-01", "2026-12-21"),
        joined.replace("2026-07-01", "2024-12-31"),
    ] {
        let held = &rows(&policy, incomplete.as_bytes())[0];
        assert_eq!(held.outcome, Outcome::Review);
        assert_eq!(held.target, None);
    }
    for invalid in [
        roster.replace("limited,", "guest,"),
        roster.replace("company-admin", "member"),
        roster.replace("true,studio,m2", "false,studio,m2"),
        roster.replace("member,false,0", "member,true,0"),
        roster.replace("member,false,0", "member,false,1"),
        roster.replace("2,1,", "1,2,"),
        roster.replace("m3,", "m2,"),
        roster
            .replace("sam@example.com,limited", "lee@example.com,limited")
            .replace("m3,", "m1,"),
        roster.replace(
            "enterprise-tiered,2026-12-20",
            "enterprise-tiered,2026-12-19",
        ),
        roster.replace("enterprise-tiered,", "enterprise,"),
        roster.lines().take(3).collect::<Vec<_>>().join("\n"),
    ] {
        assert!(
            scope
                .evaluate(invalid.as_bytes(), &policy, day, None)
                .is_err()
        );
    }
    policy.owner = Owner::Okta;
    assert_eq!(rows(&policy, joined.as_bytes())[0].outcome, Outcome::Review);
    policy.licenses.get_mut("full").unwrap().premium_activity = None;
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn airtable_checks_every_permission_surface_and_separates_organization_seats() {
    use seatwise::apps::{
        NativeReport,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };

    let app = find("airtable").unwrap();
    let scope = Scope {
        application: "airtable",
        workspace: "ops",
        account: Some("wspSample"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    for plan in ["free", "business", "unknown"] {
        assert!(app.recommended_policy_for(plan).is_err());
    }
    let csv = "email,license,assigned_on,protected,account,user_id,member_status,workspace_permission,base_permission,interface_permission,admin,active_seats,pending_invites,product_scope,last_content_activity,last_paid_work\n\
        jo@example.com,seat,2025-01-01,true,wspSample,usrJo,active,owner,none,none,false,2,0,workspace-no-portals,,\n\
        lee@example.com,seat,2025-01-01,false,wspSample,usrLee,active,read-only,none,editor,false,2,0,workspace-no-portals,2026-08-31,2026-08-30\n";
    for plan in ["team", "business-self-serve"] {
        let mut p = app.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(180);
        let run = |input: &str| scope.evaluate(input.as_bytes(), &p, date, None);
        let rows = run(csv).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[1].outcome, Outcome::Review);
        for permissions in [
            "commenter,none,none",
            "none,commenter,none",
            "none,none,commenter",
        ] {
            assert_eq!(
                run(&csv.replace("read-only,none,editor", permissions)).is_ok(),
                plan == "team"
            );
        }
        assert!(run(&csv.replace("read-only,none,editor", "none,creator,read-only")).is_ok());
        for bad in [
            csv.replace("read-only,none,editor", "read-only,none,none"),
            csv.replace("read-only,none,editor", "none,owner,none"),
            csv.replace("read-only,none,editor", "none,none,creator"),
            csv.replace("owner,none", "editor,none"),
            csv.replace("true,wsp", "false,wsp"),
            csv.replace("editor,false", "editor,true"),
            csv.replace("usrLee", "usrJo"),
            csv.replace("usrLee", "recLee"),
            csv.replace(",2,0,", ",1,0,"),
            csv.replace(",2,0,", ",2,1,"),
            csv.replace("workspace-no-portals", "organization"),
        ] {
            assert!(run(&bad).is_err(), "{bad}");
        }
        assert!(
            Scope {
                account: Some("entSample"),
                ..scope
            }
            .validate_policy(&p)
            .is_err()
        );
        p.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&p).is_err());
    }
    let org = Scope {
        account: Some("entSample"),
        ..scope
    };
    let csv = "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,active_viewers,portal_editors,active_users,pending_invites,product_scope,last_content_activity,last_paid_work\n\
        lee@example.com,seat,2025-01-01,false,entSample,usrLee,active,member,editor,1,3,1,5,0,organization,2026-12-01,2026-08-30\n";
    for plan in ["business-sales-led", "enterprise-scale"] {
        let mut p = app.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(180);
        assert!(scope.validate_policy(&p).is_err());
        let caps = app.capabilities(plan);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(
            caps.native_format,
            (plan == "enterprise-scale").then_some(NativeReport::Airtable)
        );
        let run = |input: &str| org.evaluate(input.as_bytes(), &p, date, None);
        assert!(run(csv).unwrap()[0].reason.contains("paid work"));
        assert_eq!(
            run(&csv.replace("2026-08-30", "2026-11-30")).unwrap()[0].outcome,
            Outcome::Keep
        );
        for bad in [
            csv.replace(",editor,", ",portalEditor,"),
            csv.replace(",member,", ",admin,"),
            csv.replace(",member,", ",owner,"),
            csv.replace(",5,0,", ",4,0,"),
            csv.replace(",organization,", ",unit,"),
        ] {
            assert!(run(&bad).is_err());
        }
    }
}

#[test]
fn jetbrains_named_licenses_bind_current_assignees_and_keep_offline_use_uncertain() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    use serde_json::{Value, json};
    let app = find("jetbrains").unwrap();
    let format = NativeReport::JetbrainsLicenses;
    let scope = Scope {
        application: app.id,
        workspace: "ideas",
        account: Some("7351"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("idea-ultimate").unwrap();
    policy.coverage_days = Some(120);
    let capabilities = app.capabilities(&policy.plan);
    assert_eq!(capabilities.native_format, Some(format));
    assert_eq!(capabilities.pool_report, Some("jetbrains-usage"));
    assert_eq!(capabilities.changes, Support::Unsupported);
    assert!(capabilities.pricing_models.is_empty());
    assert!(app.recommended_policy_for("vault").is_err());
    let sources = scope.sources(&policy).unwrap();
    let native = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert_eq!(native.supplied, ["last_license_seen"]);
    assert_eq!(native.roster_activity, ["last_ide_work"]);
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,product_scope,offline_code,jetbrains_license_id,last_ide_work\n\
        kit@example.com,seat,2025-03-01,false,7351,u7,active,user,2,II,false,DEMO-A,2026-09-01\n\
        ren@example.com,seat,2025-03-01,true,7351,u2,active,admin,2,II,false,DEMO-B,\n";
    let license = |id: &str, email: &str| {
        json!({
            "licenseId":id,"product":{"code":"II"},"assignee":{"type":"USER","email":email},
            "isAvailableToAssign":false,"isSuspended":false,"isTrial":false,
            "subscription":{"isOutdated":false,"validUntilDate":"2027-04-01T00:00:00Z"},
            "lastSeen":{"isOfflineCodeGenerated":false,"lastAssignmentDate":"2025-03-01T12:00:00Z",
                        "lastSeenDate":"2026-09-01T23:50:00-04:00"}
        })
    };
    let export = json!({
        "customer_code":"7351","as_of":"2026-12-20","assigned":true,"product_code":"II","per_page":1,
        "pages":[{"page":1,"total_count":2,"licenses":[license("DEMO-B","ren@example.com")]},
                 {"page":2,"total_count":2,"licenses":[license("DEMO-A","KIT@example.com")]}]
    });
    let import = |csv: &str, report: &Value| {
        format.import(
            scope,
            &policy,
            csv.as_bytes(),
            report.to_string().as_bytes(),
            date,
            120,
        )
    };
    let audit = |csv: &str, report: &Value| {
        let joined = import(csv, report).unwrap();
        assert!(!std::str::from_utf8(&joined).unwrap().contains("DEMO-"));
        scope
            .evaluate(joined.as_slice(), &policy, date, None)
            .unwrap()
    };
    let rows = audit(roster, &export);
    assert_eq!(rows[0].outcome, Outcome::Review);
    assert_eq!(rows[0].classification, Classification::Inactive);
    assert_eq!(rows[0].last_active, Some(jiff::civil::date(2026, 9, 2)));
    assert_eq!(rows[1].outcome, Outcome::Keep);
    for seen in [
        Value::Null,
        json!("2025-03-01T11:59:59Z"),
        json!("2026-12-19T12:00:00Z"),
    ] {
        let mut report = export.clone();
        report["pages"][1]["licenses"][0]["lastSeen"]["lastSeenDate"] = seen;
        assert_eq!(
            audit(roster, &report)[0].classification,
            Classification::InsufficientEvidence
        );
    }
    let mut offline = export.clone();
    offline["pages"][1]["licenses"][0]["lastSeen"]["isOfflineCodeGenerated"] = json!(true);
    assert!(import(roster, &offline).is_err());
    let offline_roster = roster.replace("false,DEMO-A", "true,DEMO-A");
    assert_eq!(
        audit(&offline_roster, &offline)[0].classification,
        Classification::InsufficientEvidence
    );
    assert_eq!(
        audit(&roster.replace("2026-09-01", "2026-12-15"), &export)[0].outcome,
        Outcome::Keep
    );
    for (path, value) in [
        ("/customer_code", json!("7352")),
        ("/as_of", json!("2026-12-19")),
        ("/assigned", json!(false)),
        ("/product_code", json!("OTHER")),
        ("/per_page", json!(0)),
        ("/pages", json!([export["pages"][0]])),
        ("/pages/1/page", json!(1)),
        ("/pages/0/total_count", json!(1)),
        ("/pages/0/licenses/0/licenseId", json!("DEMO-A")),
        (
            "/pages/0/licenses/0/assignee/email",
            json!("kit@example.com"),
        ),
        ("/pages/0/licenses/0/assignee/type", json!("LICENSE_KEY")),
        (
            "/pages/0/licenses/0/assignee",
            json!(["USER", "ren@example.com"]),
        ),
        ("/pages/0/licenses/0/product/code", json!("OTHER")),
        ("/pages/0/licenses/0/isTrial", json!(true)),
        ("/pages/0/licenses/0/isSuspended", json!(true)),
        ("/pages/0/licenses/0/isAvailableToAssign", json!(true)),
        ("/pages/0/licenses/0/subscription/isOutdated", json!(true)),
        (
            "/pages/0/licenses/0/subscription/validUntilDate",
            json!("2026-12-20T23:59:59Z"),
        ),
        (
            "/pages/0/licenses/0/lastSeen/lastAssignmentDate",
            json!("2025-03-02T00:00:00Z"),
        ),
        (
            "/pages/0/licenses/0/lastSeen/lastSeenDate",
            json!("2026-12-21T00:00:00Z"),
        ),
    ] {
        let mut report = export.clone();
        *report.pointer_mut(path).unwrap() = value;
        assert!(import(roster, &report).is_err(), "{path}");
    }
    let mut extra = export.clone();
    extra["pages"][0]["licenses"][0]["assignee"]["name"] = json!("not required");
    assert!(import(roster, &extra).is_err());
    for bad in [
        roster.replace("u7", "u2"),
        roster.replace("u7", "DEMO-B"),
        roster.replace("DEMO-A", "DEMO-B"),
        roster.replace("DEMO-A", " DEMO-A"),
        roster.replace("active,user", "invited,user"),
        roster.replace("true,7351", "false,7351"),
        roster.replace(",2,II,", ",3,II,"),
        roster.replace(",2,II,", ",2,PACK,"),
    ] {
        assert!(import(&bad, &export).is_err(), "{bad}");
    }
}

#[test]
fn jetbrains_collectors_require_product_evidence_and_never_offer_revocation() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Classification, Rule},
        find,
    };
    let scope = Scope {
        application: "jetbrains",
        workspace: "ideas",
        account: Some("7351"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let mut policy = find("jetbrains")
        .unwrap()
        .recommended_policy_for("idea-ultimate")
        .unwrap();
    policy.coverage_days = Some(120);
    for account in [None, Some("team-123")] {
        assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
    }
    let collector = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,product_scope,offline_code\n\
        kit@example.com,seat,2025-03-01,false,7351,u7,active,user,1,II,true\n";
    let template = scope
        .template(&policy, collector.as_bytes(), date, 120)
        .unwrap();
    let filled = String::from_utf8(template)
        .unwrap()
        .replace("seat,,", "seat,2026-09-01,2026-09-02");
    let joined = scope
        .import(&policy, collector.as_bytes(), filled.as_bytes(), date, 120)
        .unwrap();
    let row = &scope
        .evaluate(joined.as_slice(), &policy, date, None)
        .unwrap()[0];
    assert!(row.reason.contains("offline activation"));
    assert_eq!(row.classification, Classification::InsufficientEvidence);
    for action in [Action::Unassign, Action::Deactivate] {
        policy.licenses.insert("seat".into(), Rule::new(action));
        assert!(scope.validate_policy(&policy).is_err());
    }
    policy
        .licenses
        .insert("seat".into(), Rule::new(Action::Review));
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn docusign_reconciles_the_whole_account_and_reviews_only_senders() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("docusign").unwrap();
    let account = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let scope = Scope {
        application: app.id,
        workspace: "esign",
        account: Some(account),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let format = NativeReport::Docusign;
    let report = "Email,User Status,Sender User ID,Templates Created,Envelopes Sent,Last Envelope Sent\n\
        JO@example.com,Active,22222222-2222-4222-8222-222222222222,1,2,2026-08-23T00:00:00Z\n\
        pat@example.com,Active,33333333-3333-4333-8333-333333333333,0,0,\n\
        ops@example.com,Active,11111111-1111-4111-8111-111111111111,0,0,\n";
    for plan in ["unknown", "personal", "enhanced"] {
        assert!(app.recommended_policy_for(plan).is_err());
        assert!(app.capabilities(plan).native_format.is_none());
        assert_eq!(app.capabilities(plan).changes, Support::Unsupported);
    }
    for plan in ["standard", "business-pro"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let sources = scope.sources(&policy).unwrap();
        let source = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert_eq!(source.supplied, ["last_envelope_sent"]);
        assert_eq!(source.roster_activity, ["last_other_work"]);
        assert!(app.capabilities(plan).pricing_models.is_empty());
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,integration_owner,active_seats,purchased_seats,pending_invites,product_scope,last_other_work\n\
             ops@example.com,seat,2025-01-01,true,{account},11111111-1111-4111-8111-111111111111,active,admin,false,3,4,0,{plan},\n\
             jo@example.com,seat,2025-01-01,false,{account},22222222-2222-4222-8222-222222222222,active,sender,false,3,4,0,{plan},2026-09-01\n\
             pat@example.com,seat,2025-01-01,true,{account},33333333-3333-4333-8333-333333333333,active,viewer,false,3,4,0,{plan},2026-12-19\n"
        );
        let import = |input: &str, file: &str| {
            format.import(scope, &policy, input.as_bytes(), file.as_bytes(), date, 120)
        };
        let audit = |bytes: &[u8]| scope.evaluate(bytes, &policy, date, None);
        let csv = String::from_utf8(import(&roster, report).unwrap()).unwrap();
        assert!(!csv.contains("Templates Created") && !csv.contains("00:00:00"));
        let rows = audit(csv.as_bytes()).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[2].outcome, Outcome::Keep);
        assert!(audit(csv.replace(",120,2026-08-23", ",120,2026-08-22").as_bytes()).is_err());
        for (send, work, class) in [
            (
                "2,2026-12-20T23:59:59+00:00",
                "2026-09-01",
                Classification::Retained,
            ),
            ("0,", "2026-09-01", Classification::InsufficientEvidence),
            ("2,2026-08-23", "", Classification::InsufficientEvidence),
            (
                "2,2026-08-23",
                "2026-12-19",
                Classification::InsufficientEvidence,
            ),
        ] {
            let joined = import(
                &roster.replace("2026-09-01", work),
                &report.replace("2,2026-08-23T00:00:00Z", send),
            )
            .unwrap();
            assert_eq!(audit(&joined).unwrap()[1].classification, class);
        }
        for bad in [
            roster.replace(account, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"),
            roster.replace(
                "22222222-2222-4222-8222-222222222222",
                "00000000-0000-0000-0000-000000000000",
            ),
            roster.replace(",active,", ",closed,"),
            roster.replace(",admin,", ",sender,"),
            roster.replace(",sender,", ",custom,"),
            roster.replace(",sender,false,", ",sender,true,"),
            roster.replacen(",true,", ",false,", 1),
            roster.replace(
                "pat@example.com,seat,2025-01-01,true",
                "pat@example.com,seat,2025-01-01,false",
            ),
            roster.replace(",3,4,0,", ",4,4,0,"),
            roster.replace(",3,4,0,", ",3,2,0,"),
            roster.replace(",3,4,0,", ",3,51,0,"),
            roster.replacen(",3,4,0,", ",3,5,0,", 1),
            roster.replace(",3,4,0,", ",3,4,1,"),
            roster.replace(&format!(",{plan},"), ",other,"),
            roster.replace(",last_other_work", ",other"),
        ] {
            assert!(audit(bad.as_bytes()).is_err(), "{bad}");
        }
        for bad in [
            report.replace("Active", "Closed"),
            report.replace("22222222-", "22222221-"),
            report.replace("JO@", "other@"),
            report.replace("JO@", "pat@"),
            report
                .lines()
                .filter(|s| !s.starts_with("pat@"))
                .collect::<Vec<_>>()
                .join("\n"),
            report.replace("User Status", "User Status,Name"),
            report.replace("1,2,2026", "-1,2,2026"),
            report.replace("1,2,2026", "1,0,2026"),
            report.replace("2026-08-23T00:00:00Z", ""),
            report.replace("2026-08-23", "2026-08-22"),
            report.replace("2026-08-23", "2026-12-21"),
            report.replace("00Z", "00-05:00"),
        ] {
            assert!(import(&roster, &bad).is_err(), "{bad}");
        }
        assert!(import(&roster.replace("2026-09-01", "2026-08-22"), report).is_err());
        assert!(
            Scope {
                account: Some("123"),
                ..scope
            }
            .validate_policy(&policy)
            .is_err()
        );
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

#[test]
fn slack_enterprise_counts_reads_but_not_blank_history_or_access_logs() {
    use seatwise::apps::{
        ActivityHistory, NativeReport, SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    use serde_json::{Value, json};
    let (roster, report) = documented_evidence("### Slack Enterprise+ member activity");
    let day = jiff::civil::date(2026, 12, 20);
    let scope = Scope {
        application: "slack",
        workspace: "org-chat",
        account: Some("E77"),
    };
    let app = find("slack").unwrap();
    let mut policy = app.recommended_policy_for("enterprise-plus").unwrap();
    policy.coverage_days = Some(90);
    let format = NativeReport::SlackActivity;
    let paths = |policy: &_| {
        scope
            .sources(policy)
            .unwrap()
            .into_iter()
            .filter(|s| matches!(s.kind, SourceKind::Api | SourceKind::Native(_)))
            .map(|s| (s.kind, s.history))
            .collect::<Vec<_>>()
    };
    let sources = paths(&policy);
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|(_, history)| matches!(
        history,
        ActivityHistory::BoundedEvents {
            first_stale_period: None,
            maximum_days: Some(90),
            ..
        }
    )));
    policy.days = 91;
    assert!(paths(&policy).is_empty());
    policy.days = 30;
    let import = |csv: &str, body: &str| {
        format.import(scope, &policy, csv.as_bytes(), body.as_bytes(), day, 90)
    };
    let joined = import(roster, report).unwrap();
    let evaluate = |data: &[u8]| scope.evaluate(data, &policy, day, None).unwrap();
    let rows = evaluate(&joined);
    assert!(rows.iter().all(|r| r.billing_eligible.is_none()));
    assert_eq!(rows[1].outcome, Outcome::Keep);
    assert_eq!(rows[1].last_active, Some(day));
    assert!(rows[1].reason.contains("read or post"));
    assert_eq!(rows[2].classification, Classification::Inactive);
    assert_eq!(rows[2].outcome, Outcome::Review);
    assert_eq!(rows[3].classification, Classification::InsufficientEvidence);
    assert_eq!(rows[3].last_active, None);
    let other = import(&roster.replace("2026-11-10", "2026-12-18"), report).unwrap();
    let independent = evaluate(&other);
    assert_eq!(independent[3].outcome, Outcome::Keep);
    assert_eq!(
        independent[3].last_active,
        Some(jiff::civil::date(2026, 12, 18))
    );
    let invalid = import(
        &roster.replacen(
            "member,false,4,2026-12-20,",
            "member,false,4,2026-12-20,2026-12-31",
            1,
        ),
        report,
    )
    .unwrap();
    assert_eq!(evaluate(&invalid)[1].outcome, Outcome::Review);
    let incomplete = import(&roster.replace(",4,2026-12-20,", ",4,2026-12-19,"), report).unwrap();
    assert_eq!(
        evaluate(&incomplete)[2].classification,
        Classification::InsufficientEvidence
    );
    let recent = import(roster, &report.replace("1795132800", "1795219200")).unwrap();
    assert_eq!(evaluate(&recent)[2].outcome, Outcome::Keep);
    let reassigned = import(
        &roster.replace(
            "jo@example.com,seat,2025-01-01",
            "jo@example.com,seat,2026-11-21",
        ),
        report,
    )
    .unwrap();
    assert_eq!(evaluate(&reassigned)[2].last_active, None);
    for malformed in [
        roster.replace("primary-owner", "admin"),
        roster.replace("member,false", "admin,false"),
        roster.replace("member,false", "member,true"),
        roster.replace(",4,", ",5,"),
        roster.replace("U72", "U71"),
        roster.replace("member,false", "multi-channel-guest,false"),
        roster.replace("last_other_use", "last_access"),
        roster.replace("2025-01-01", "2018-01-01"),
    ] {
        assert!(import(&malformed, report).is_err());
    }
    let original: Value = serde_json::from_str(report).unwrap();
    for (pointer, value) in [
        ("/metadata/0/ok", json!(false)),
        ("/metadata/0/response_metadata", Value::Null),
        (
            "/metadata/0/members/0",
            json!(["kim@example.com", "U71", "E77", "E77", 1600000000]),
        ),
        ("/metadata/0/members/1/email", json!("other@example.com")),
        ("/metadata/0/members/1/email", Value::Null),
        ("/metadata/0/members/0/user_id", json!("W74")),
        ("/metadata/0/response_metadata/next_cursor", json!("other")),
        ("/metadata/1/total_count", json!(3)),
        ("/metadata/1/cursor", json!("")),
        ("/activity/0/members/0/team_id", json!("T77")),
        ("/activity/0/members/1/enterprise_id", json!("E78")),
        ("/activity/0/members/1/date_created", json!(1600000001)),
        ("/activity/0/members/1/is_admin", json!(true)),
        ("/activity/0/members/1/is_restricted", json!(true)),
        ("/activity/0/members/1/active_day_count", json!(2)),
        ("/activity/0/members/1/active_day_count", json!(0)),
        ("/activity/0/members/2/message_count", json!(1)),
        ("/activity/0/members/2/date_last_active", json!(1789948800)),
        ("/activity/0/members/2/date_last_active", json!(1797811200)),
        ("/activity/0/date", json!("2026-12-19")),
        (
            "/activity/0/available_date_range/start_date",
            json!("2026-09-23"),
        ),
        (
            "/activity/0/available_date_range/end_date",
            json!("2026-12-21"),
        ),
    ] {
        let mut bad = original.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(import(roster, &bad.to_string()).is_err(), "{pointer}");
    }
    for bad in [
        report.replacen("\"user_id\":", "\"user_id\":\"U71\",\"user_id\":", 1),
        report.replacen("\"email\":", "\"phone\":\"private\",\"email\":", 1),
        report.replace(
            "\"active_day_count\":1",
            "\"active_day_count\":0,\"active_day_count\":1",
        ),
    ] {
        assert!(import(roster, &bad).is_err());
    }
    let too_old = String::from_utf8(joined)
        .unwrap()
        .replace("2026-11-20", "2026-09-21");
    assert!(
        scope
            .evaluate(too_old.as_bytes(), &policy, day, None)
            .is_err()
    );
    assert!(
        NativeReport::SlackBilling
            .import(
                scope,
                &policy,
                roster.as_bytes(),
                report.as_bytes(),
                day,
                90
            )
            .is_err()
    );
    policy.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn slack_fair_billing_is_neither_access_nor_an_invoice() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
        portfolio::{Mapped, audit},
    };
    let app = find("slack").unwrap();
    let date = jiff::civil::date(2026, 12, 20);
    let scope = Scope {
        application: app.id,
        workspace: "chat",
        account: Some("T77"),
    };
    for plan in ["pro-fair", "business-plus-fair"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let sources = scope.sources(&policy).unwrap();
        let native = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(NativeReport::SlackBilling))
            .unwrap();
        assert!(native.supplied.is_empty());
        assert_eq!(native.roster_activity, ["last_access", "last_active"]);
        assert!(
            sources
                .iter()
                .any(|s| s.kind == SourceKind::Api && s.supplied == ["last_access"])
        );
        assert_eq!(app.capabilities(plan).activity_import, Support::Unsupported);
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,billing_active,billable_members,activity_through,last_access,last_active\n\
             kim@example.com,seat,2025-01-01,true,T77,U1,2026-12-20,{plan},active,primary-owner,true,4,true,3,2026-12-20,,\n\
             jo@example.com,seat,2025-01-01,false,T77,U2,2026-12-20,{plan},active,member,false,4,true,3,2026-12-20,2026-09-02,2026-09-01\n\
             lee@example.com,seat,2025-01-01,false,T77,U3,2026-12-20,{plan},active,member,false,4,false,3,2026-12-20,2026-09-02,2026-09-01\n\
             kit@example.com,seat,2025-01-01,false,T77,W4,2026-12-20,{plan},active,multi-channel-guest,false,4,true,3,2026-12-20,2026-12-18,2026-09-01\n"
        );
        let evaluate = |input: &str| scope.evaluate(input.as_bytes(), &policy, date, None);
        let rows = evaluate(&roster).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert!(rows[1].reason.contains("billing lag"));
        assert_eq!(rows[2].outcome, Outcome::Keep);
        assert_eq!(rows[2].billing_eligible, Some(false));
        assert_eq!(rows[3].outcome, Outcome::Review);
        assert!(rows[3].reason.contains("API traffic"));
        let none_eligible = roster
            .replace(",4,true,3,", ",4,false,0,")
            .replace(",4,false,3,", ",4,false,0,");
        let none = evaluate(&none_eligible).unwrap();
        assert!(none.iter().all(|r| r.billing_eligible == Some(false)));
        assert_eq!(none[1].outcome, Outcome::Keep);
        assert_eq!(none[3].outcome, Outcome::Review);
        let recent = evaluate(&roster.replace("2026-09-01", "2026-12-18")).unwrap();
        assert!(recent.iter().all(|r| r.outcome == Outcome::Keep));
        for incomplete in [
            roster.replace(",3,2026-12-20,", ",3,2026-12-19,"),
            roster.replace("2026-09-01", ""),
        ] {
            assert!(
                evaluate(&incomplete).unwrap()[1..]
                    .iter()
                    .all(|r| r.classification == Classification::InsufficientEvidence
                        && r.outcome == Outcome::Review)
            );
        }
        for invalid in [
            roster.replace(",U2,", ",U1,"),
            roster.replace(",U2,", ",T2,"),
            roster.replace(plan, "pro"),
            roster.replace("2026-12-20,", "2026-12-19,"),
            roster.replace(",active,", ",invited,"),
            roster.replace("primary-owner", "owner"),
            roster.replace("multi-channel-guest", "single-channel-guest"),
            roster.replace("multi-channel-guest", "bot"),
            roster.replace(",member,", ",admin,"),
            roster.replace("member,false", "member,true"),
            roster.replace(",4,true,", ",4,yes,"),
            roster.replace(",4,false,", ",4,true,"),
            roster.replace(",4,", ",5,"),
            roster.replacen(",3,", ",4,", 1),
        ] {
            assert!(evaluate(&invalid).is_err(), "{invalid}");
        }
        let terms = toml::from_str(
            "currency='USD'\nmodel='prepaid'\ntiers.seat={purchased=4,monthly_cents=2000}",
        )
        .unwrap();
        let mut input = Mapped::new(scope, date, roster.as_bytes(), &policy);
        assert_eq!(audit(&[input], &[]).unwrap().totals.without_estimate, 1);
        assert!(
            audit(
                &[Mapped {
                    selected: Some(&[3]),
                    ..input
                }],
                &[]
            )
            .is_err()
        );
        input.contract = Some(&terms);
        assert!(matches!(audit(&[input], &[]), Err(e) if e.contains("Fair Billing")));
        for account in [None, Some("E77"), Some("T"), Some("T 1")] {
            assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
        }
        policy.coverage_days = Some(30);
        let short = scope
            .evaluate(roster.as_bytes(), &policy, date, None)
            .unwrap();
        assert!(short[1..3].iter().all(|r| r.outcome == Outcome::Review
            && r.classification == Classification::InsufficientEvidence));
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

#[test]
fn slack_billing_joins_complete_pages_by_id_and_refuses_unexplained_exclusions() {
    use seatwise::apps::{NativeReport, collector::Scope, find};
    let scope = Scope {
        application: "slack",
        workspace: "chat",
        account: Some("T77"),
    };
    let mut policy = find("slack")
        .unwrap()
        .recommended_policy_for("pro-fair")
        .unwrap();
    policy.coverage_days = Some(120);
    let date = jiff::civil::date(2026, 12, 20);
    let roster = b"email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,billing_active,billable_members,activity_through,last_access,last_active\n\
        kim@example.com,seat,2025-01-01,true,T77,U1,2026-12-20,pro-fair,active,primary-owner,false,2,true,1,2026-12-20,,\n\
        jo@example.com,seat,2025-01-01,false,T77,U2,2026-12-20,pro-fair,active,member,false,2,false,1,2026-12-20,2026-09-02,2026-09-01\n";
    let report = r#"{"team_id":"T77","as_of":"2026-12-20","all_users":true,"excluded_user_ids":["U3"],"pages":[
        {"cursor":"","ok":true,"billable_info":{"U2":{"billing_active":false}},"response_metadata":{"next_cursor":"a"}},
        {"cursor":"a","ok":true,"billable_info":{},"response_metadata":{"next_cursor":"b"}},
        {"cursor":"b","ok":true,"billable_info":{"U1":{"billing_active":true},"U3":{"billing_active":false}},"response_metadata":{"next_cursor":""}}
    ]}"#;
    let import = |data: &str| {
        NativeReport::SlackBilling.import(scope, &policy, roster, data.as_bytes(), date, 120)
    };
    let checked = String::from_utf8(import(report).unwrap()).unwrap();
    assert!(!checked.contains("U3") && !checked.contains("cursor"));
    let rows = scope
        .evaluate(checked.as_bytes(), &policy, date, None)
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].billing_eligible, Some(false));
    for invalid in [
        report.replace("T77", "T78"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("\"all_users\":true", "\"all_users\":false"),
        report.replace("\"ok\":true", "\"ok\":false"),
        report.replace("\"cursor\":\"a\"", "\"cursor\":\"c\""),
        report.replace("\"b\"", "\"a\""),
        report.replace("\"next_cursor\":\"\"", "\"next_cursor\":\"more\""),
        report.replace("\"U1\":", "\"U1\":{\"billing_active\":false},\"U1\":"),
        report.replace("\"U2\":", "\"U1\":"),
        report.replace("\"U2\":", "\"U9\":"),
        report.replace(
            "\"U3\":{\"billing_active\":false}",
            "\"U3\":{\"billing_active\":true}",
        ),
        report.replace("[\"U3\"]", "[]"),
        report.replace("[\"U3\"]", "[\"U3\",\"U3\"]"),
        report.replace("{\"billing_active\":false}", "[false]"),
        report.replace("\"billing_active\":true", "\"billing_active\":1"),
        report.replace("\"billing_active\":true", "\"billing_active\":false"),
        report.replace("\"ok\":true", "\"ok\":true,\"user\":\"U1\""),
    ] {
        assert!(import(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn gong_foundation_counts_core_seats_not_free_collaborators_or_addons() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("gong").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "calls",
        account: Some("company42"),
    };
    let mut policy = app.recommended_policy_for("foundation").unwrap();
    policy.coverage_days = Some(120);
    let date = jiff::civil::date(2026, 12, 20);
    let sources = scope.sources(&policy).unwrap();
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    let roster = "email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,application_seat,active_seats,purchased_seats,collaborators,team_members,activity_through\n\
        kim@example.com,seat,2025-01-01,true,company42,11,2026-12-20,foundation,active,admin,false,false,2,3,4,6,2026-12-20\n\
        jo@example.com,seat,2025-01-01,false,company42,22,2026-12-20,foundation,active,user,false,false,2,3,4,6,2026-12-20\n";
    let collect = |inventory: &str| scope.template(&policy, inventory.as_bytes(), date, 120);
    let blank = String::from_utf8(collect(roster).unwrap()).unwrap();
    let audit = |input: &str, dates: &str| {
        let report = blank.replace(
            "jo@example.com,seat,,",
            &format!("jo@example.com,seat,{dates}"),
        );
        let joined = scope
            .import(&policy, input.as_bytes(), report.as_bytes(), date, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, date, None).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert!(matches!(rows[1].outcome, Outcome::Keep | Outcome::Review));
        rows[1].classification
    };
    let stale = "2026-09-01,2026-09-02";
    assert_eq!(audit(roster, stale), Classification::Inactive);
    assert_eq!(
        audit(roster, "2026-09-01,2026-12-19"),
        Classification::Retained
    );
    assert_eq!(
        audit(roster, ",2026-09-02"),
        Classification::InsufficientEvidence
    );
    for held in [
        roster.replace("user,false,false", "user,false,true"),
        roster.replace("6,2026-12-20", "6,2026-12-19"),
    ] {
        assert_eq!(audit(&held, stale), Classification::InsufficientEvidence);
    }
    for invalid in [
        roster.replace(",22,", ",022,"),
        roster.replace(",22,", ",11,"),
        roster.replace(",foundation,", ",engage,"),
        roster.replace("2026-12-20,foundation", "2026-12-19,foundation"),
        roster.replace(",active,", ",disabled,"),
        roster.replace(",user,", ",collaborator,"),
        roster.replace(",user,", ",service,"),
        roster.replace("user,false,false", "user,true,false"),
        roster.replace("user,false,false", "user,false,"),
        roster.replace("2,3,4,6", "2,1,4,6"),
        roster.replace("2,3,4,6", "2,3,4,5"),
        roster.replace("2,3,4,6", "3,3,4,7"),
        roster.replacen("2,3,4,6", "2,3,5,7", 1),
        roster.replacen("2,3,4,6", "2,4,4,6", 1),
    ] {
        assert!(collect(&invalid).is_err(), "{invalid}");
    }
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    for action in [Action::Deactivate, Action::Unassign, Action::RemoveAddon] {
        policy.licenses.get_mut("seat").unwrap().inactive = action;
        assert!(scope.validate_policy(&policy).is_err());
    }
    policy.licenses.get_mut("seat").unwrap().inactive = Action::Review;
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn navigator_checks_activated_contract_seats_without_treating_permissions_as_usage() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("linkedin-sales-navigator").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "sales",
        account: Some("57201"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let format = NativeReport::NavigatorLicenses;
    let report = "invited_email_address,seat_id,sales_license_current_status,teamlink_extend_license_current_status,admin_permission\n\
        lee@example.com,S3,active,inactive,\n\
        ren@example.com,S2,Active,Inactive,\n\
        KIM@example.com,S1,active,inactive,reporting\n";
    for plan in ["advanced", "advanced-plus"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let sources = scope.sources(&policy).unwrap();
        let native = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert!(native.supplied.is_empty());
        assert_eq!(native.roster_activity, ["last_navigator_work"]);
        let caps = app.capabilities(plan);
        assert_eq!(caps.inventory, Support::Supported);
        assert_eq!(caps.activity_import, Support::Unsupported);
        assert_eq!(caps.activity_api, Support::Unsupported);
        assert_eq!(caps.changes, Support::Unsupported);
        assert!(caps.pricing_models.is_empty());
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,billing_owner,integration_owner,active_seats,purchased_seats,pending_invites,onboarded,activity_through,last_navigator_work\n\
             kim@example.com,seat,2025-01-01,true,57201,S1,2026-12-20,{plan},active,reporting,false,false,3,4,0,true,2026-12-20,\n\
             ren@example.com,seat,2025-01-01,false,57201,S2,2026-12-20,{plan},active,user,false,false,3,4,0,true,2026-12-20,2026-09-01\n\
             lee@example.com,seat,2025-01-01,false,57201,S3,2026-12-20,{plan},active,user,false,false,3,4,0,false,,\n"
        );
        let import = |data: &str| {
            format.import(
                scope,
                &policy,
                roster.as_bytes(),
                data.as_bytes(),
                date,
                120,
            )
        };
        let joined = String::from_utf8(import(report).unwrap()).unwrap();
        let audit = |data: &str| scope.evaluate(data.as_bytes(), &policy, date, None);
        let rows = audit(&joined).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert!(rows[2].reason.contains("onboarding"));
        let base = roster
            .lines()
            .map(|line| line.rsplit_once(',').unwrap().0)
            .collect::<Vec<_>>()
            .join("\n");
        let template =
            String::from_utf8(scope.template(&policy, base.as_bytes(), date, 120).unwrap())
                .unwrap();
        let work = template.replace(
            "S2,ren@example.com,seat,",
            "S2,ren@example.com,seat,2026-09-01",
        );
        let collect =
            |data: &str| scope.import(&policy, base.as_bytes(), data.as_bytes(), date, 120);
        let collected = String::from_utf8(collect(&work).unwrap()).unwrap();
        assert_eq!(
            audit(&collected).unwrap()[1].classification,
            Classification::Inactive
        );
        assert!(collect(&work.replace("57201", "57202")).is_err());
        assert!(collect(&work.replace("last_navigator_work", "Days Active")).is_err());
        assert_eq!(
            audit(&joined.replace("2026-09-01", "2026-12-19")).unwrap()[1].outcome,
            Outcome::Keep
        );
        for invalid in [
            joined.replace("2026-09-01", ""),
            joined.replace("2026-09-01", "2026-12-21"),
            joined.replace("2026-09-01", "5"),
            joined.replace("2026-09-01", "2024-12-31"),
            joined.replace(",true,2026-12-20,", ",true,2026-12-19,"),
        ] {
            assert_eq!(
                audit(&invalid).unwrap()[1].classification,
                Classification::InsufficientEvidence
            );
        }
        for bad in [
            report.replace("S3,active", "S2,active"),
            report.replace("S2,Active", "S2,Inactive"),
            report.replace("S3,active,inactive", "S3,active,active"),
            report.replace("reporting", "admin"),
            report
                .replace("ren@", "temp@")
                .replace("lee@", "ren@")
                .replace("temp@", "lee@"),
            report.replace("admin_permission", "admin_permission,groups"),
            report.lines().take(3).collect::<Vec<_>>().join("\n"),
        ] {
            assert!(import(&bad).is_err(), "{bad}");
        }
        for bad in [
            roster.replace("true,57201", "false,57201"),
            roster.replace(",user,", ",admin,"),
            roster.replace(",user,false,false,", ",user,true,false,"),
            roster.replace(",user,false,false,", ",user,false,true,"),
            roster.replace(",active,", ",invited,"),
            roster.replace(",seat,", ",teamlink,"),
            roster.replace(",S2,", ",S-2,"),
            roster.replace(",3,4,0,", ",4,4,0,"),
            roster.replace(",3,4,0,", ",3,2,0,"),
            roster.replace(",3,4,0,", ",3,4,1,"),
            roster.replacen(",3,4,0,", ",3,5,0,", 1),
            roster.replace("S2,2026-12-20", "S2,2026-12-19"),
            roster.replacen(plan, "teamlink", 1),
            roster.replace("57201", "57202"),
            roster.replace(",S2,", ",S3,"),
        ] {
            assert!(audit(&bad).is_err(), "{bad}");
        }
        assert!(
            Scope {
                account: Some("company"),
                ..scope
            }
            .validate_policy(&policy)
            .is_err()
        );
        policy.signals[0] = "days_active".into();
        assert!(scope.validate_policy(&policy).is_err());
        policy.signals[0] = "last_navigator_work".into();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
        policy.plan = "unknown".into();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Review;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

const SUITE_ROSTER: &str = include_str!("../examples/microsoft-365.roster.csv");
const SUITE_REPORT: &str = include_str!("../examples/microsoft-365.licenses.json");
const SUITE_USAGE: &str = include_str!("../examples/microsoft-365.usage.csv");
const SUITE_SCOPE: seatwise::apps::collector::Scope<'static> = seatwise::apps::collector::Scope {
    application: "microsoft-365",
    workspace: "productivity",
    account: Some("10000000-0000-0000-0000-000000000001"),
};

fn suite_edition(input: &str, plan: &str) -> String {
    match plan {
        "spe-e3" => input.to_owned(),
        "spe-e5" => input.replace("SPE_E3", "SPE_E5").replace(
            "05e9a617-0261-4cee-bb44-138d3ef5d965",
            "06ebc4ee-1bb5-47dd-8120-11324bc54e06",
        ),
        _ => unreachable!(),
    }
}

#[test]
fn microsoft_suite_counts_people_not_paths_and_keeps_work_outside_graph() {
    use seatwise::apps::{
        NativeReport, SourceKind,
        evidence::{Action, Classification, Microsoft365, Outcome},
        find,
        portfolio::{Mapped, audit},
    };
    let day = jiff::civil::date(2026, 12, 20);
    let scope = SUITE_SCOPE;
    let app = find(scope.application).unwrap();
    let format = NativeReport::MicrosoftLicenses;
    assert!(app.capabilities("unknown").inventory_reader.is_none());
    for plan in ["spe-e3", "spe-e5"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let sources = scope.sources(&policy).unwrap();
        let native = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert_eq!(native.inventory_reader, Some("microsoft-licenses"));
        assert_eq!(
            app.capabilities(plan).inventory_reader,
            native.inventory_reader
        );
        assert_eq!(
            sources
                .iter()
                .filter(|s| s.inventory_reader.is_some())
                .count(),
            1
        );
        let collector = sources
            .iter()
            .find(|s| s.kind == SourceKind::Collector)
            .unwrap();
        assert!(native.supplied.is_empty() && collector.roster_activity.is_empty());
        assert_eq!(native.roster_activity, collector.supplied);
        assert_eq!(native.roster_activity, policy.signals);
        let roster = suite_edition(SUITE_ROSTER, plan);
        let report = suite_edition(SUITE_REPORT, plan);
        let join = |kind: NativeReport, period| {
            kind.import(
                scope,
                &policy,
                roster.as_bytes(),
                report.as_bytes(),
                day,
                period,
            )
        };
        assert!(join(NativeReport::Graph, 180).is_err());
        assert!(join(format, 89).is_err());
        let joined = join(format, 120).unwrap();
        for bytes in [roster.as_bytes(), joined.as_slice()] {
            let result = scope.evaluate_inventory(bytes, &policy, day, None).unwrap();
            assert_eq!(
                result.microsoft_365,
                Some(Microsoft365 {
                    enabled_units: 8,
                    direct_only: 2,
                    group_only: 2,
                    multiple_paths: 1,
                })
            );
            let rows = result.rows;
            assert_eq!(rows.len(), 5);
            assert_eq!(rows[0].outcome, Outcome::Keep);
            assert_eq!(rows[0].last_active, Some(day.yesterday().unwrap()));
            assert_eq!(rows[1].classification, Classification::Inactive);
            assert!(rows[1].reason.contains("retention"));
            assert!(rows[2].reason.contains("multiple"));
            assert!(rows[3].reason.contains("disabled Entra"));
            assert!(rows[1..4].iter().all(|r| r.outcome == Outcome::Review));
            assert_eq!(rows[4].outcome, Outcome::Keep);
        }
        let other = app
            .recommended_policy_for(if plan == "spe-e3" { "spe-e5" } else { "spe-e3" })
            .unwrap();
        assert!(
            scope
                .evaluate(joined.as_slice(), &other, day, None)
                .is_err()
        );
        let mut input = Mapped::new(scope, day, &joined, &policy);
        assert_eq!(audit(&[input], &[]).unwrap().totals.without_estimate, 1);
        let contract = toml::from_str(
            "currency='USD'\nmodel='prepaid'\ntiers.seat={purchased=8,monthly_cents=2000}",
        )
        .unwrap();
        input.contract = Some(&contract);
        assert!(audit(&[input], &[]).unwrap_err().contains("enabled units"));
        for action in [Action::Unassign, Action::Deactivate] {
            policy.licenses.get_mut("seat").unwrap().inactive = action;
            assert!(scope.validate_policy(&policy).is_err());
        }
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Review;
        policy.signals.pop();
        assert!(scope.validate_policy(&policy).is_err());
    }
}

const SUITE_PROFILE: &str = "version=1\napplication='microsoft-365'\nworkspace='productivity'\n\
        account='10000000-0000-0000-0000-000000000001'\n\
        [policy]\nplan='spe-e3'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
        signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']";

#[test]
fn microsoft_suite_compares_disabled_services_per_grant_and_counts_each_holder_once() {
    use seatwise::apps::{ConnectorInput, NativeReport, SourceKind};
    use serde_json::{Value, json};
    let settings = workspace(&[("seatwise.d/office.toml", SUITE_PROFILE)]).unwrap();
    let roster = SUITE_ROSTER.replace(
        "direct+30000000-0000-0000-0000-000000000001,false,",
        "direct+30000000-0000-0000-0000-000000000001,true,",
    );
    let mut reference: Value = serde_json::from_str(SUITE_REPORT).unwrap();
    let a = "40000000-0000-0000-0000-000000000001";
    let b = "40000000-0000-0000-0000-000000000002";
    reference["users"][0]["licenseAssignmentStates"][0]["disabledPlans"] = json!([a, b]);
    let compare = |candidate: &Value, period| {
        settings.compare_connector(
            "office",
            ConnectorInput::Report {
                kind: SourceKind::Native(NativeReport::MicrosoftLicenses),
                period,
            },
            roster.as_bytes(),
            &serde_json::to_vec(&reference).unwrap(),
            &serde_json::to_vec(candidate).unwrap(),
            jiff::civil::date(2026, 12, 20),
        )
    };
    let mut candidate = reference.clone();
    candidate["users"].as_array_mut().unwrap().reverse();
    let paths = &mut candidate["users"][4]["licenseAssignmentStates"];
    paths.as_array_mut().unwrap().reverse();
    paths[1]["disabledPlans"] = json!([b, a]);
    assert!(compare(&candidate, 120).unwrap().matches());
    assert!(compare(&candidate, 30).is_err());
    candidate["users"][0]["licenseAssignmentStates"][0]["disabledPlans"] = json!([b]);
    assert_eq!(
        compare(&candidate, 120).unwrap().json()["changed_assignments"],
        1
    );
    let paths = &mut candidate["users"][4]["licenseAssignmentStates"];
    paths[0]["disabledPlans"] = json!([b, a]);
    paths[1]["disabledPlans"] = json!([]);
    assert_eq!(
        compare(&candidate, 120).unwrap().json()["changed_assignments"],
        2
    );
    candidate["users"][4]["licenseAssignmentStates"][0]["disabledPlans"] = json!([b, b]);
    assert!(compare(&candidate, 120).is_err());
}

#[test]
fn microsoft_suite_compares_normalized_graph_activity_for_every_licensed_principal() {
    let settings = workspace(&[("seatwise.d/office.toml", SUITE_PROFILE)]).unwrap();
    let blank = SUITE_ROSTER.replace("2026-09-01,2026-09-02,2026-09-03,2026-09-04,", ",,,,");
    let compare = |roster: &str, licenses: &str, a: &str, b: &str, period| {
        settings.compare_microsoft_usage(
            "office",
            roster.as_bytes(),
            licenses.as_bytes(),
            [a.as_bytes(), b.as_bytes()],
            jiff::civil::date(2026, 12, 20),
            period,
        )
    };
    let (header, rows) = SUITE_USAGE.split_once('\n').unwrap();
    let reordered = format!(
        "{header}\n{}",
        rows.lines().rev().collect::<Vec<_>>().join("\n")
    );
    assert!(
        compare(&blank, SUITE_REPORT, SUITE_USAGE, &reordered, 180)
            .unwrap()
            .matches()
    );
    let protected = SUITE_USAGE.replace(
        "True,False,True,True,,,,,",
        "True,False,True,True,2026-12-16,,,,",
    );
    let changed = protected.replacen("2026-09-01,2026-09-04", ",2026-09-05", 1);
    for (candidate, count) in [(&protected, 1), (&changed, 2)] {
        let result = compare(&blank, SUITE_REPORT, SUITE_USAGE, candidate, 180).unwrap();
        assert!(!result.matches());
        assert_eq!(result.json()["changed_assignments"], count);
    }
    let missing = SUITE_USAGE.replace("lou@", "other@");
    for (a, b) in [(&missing[..], SUITE_USAGE), (SUITE_USAGE, &missing[..])] {
        assert!(compare(&blank, SUITE_REPORT, a, b, 180).is_err());
    }
    assert!(compare(SUITE_ROSTER, SUITE_REPORT, SUITE_USAGE, &changed, 180).is_err());
    assert!(compare(&blank, SUITE_REPORT, SUITE_USAGE, SUITE_USAGE, 120).is_err());
    let wrong_sku = SUITE_REPORT.replace("SPE_E3", "SPE_E5");
    assert!(compare(&blank, &wrong_sku, SUITE_USAGE, SUITE_USAGE, 180).is_err());
}

#[test]
fn microsoft_suite_joins_graph_workloads_without_losing_other_use_or_license_checks() {
    use seatwise::apps::{NativeReport, SourceKind, evidence::Classification, find};
    let day = jiff::civil::date(2026, 12, 20);
    let settings = workspace(&[("seatwise.d/office.toml", SUITE_PROFILE)]).unwrap();
    let source = SourceKind::Native(NativeReport::MicrosoftLicenses);
    let sources = settings.sources("office").unwrap();
    let native = sources.iter().find(|s| s.kind == source).unwrap();
    assert_eq!(native.graph_usage_periods, [90, 180]);
    let service_dates = "2026-09-01,2026-09-02,2026-09-03,2026-09-04,";
    let blank = SUITE_ROSTER.replace(service_dates, ",,,,");
    let join = |roster: &str, licenses: &str, usage: &str, period| {
        settings.import_microsoft_suite(
            "office",
            roster.as_bytes(),
            licenses.as_bytes(),
            usage.as_bytes(),
            day,
            period,
        )
    };
    let original = settings
        .import_report(
            "office",
            source,
            SUITE_ROSTER.as_bytes(),
            SUITE_REPORT.as_bytes(),
            day,
            180,
        )
        .unwrap();
    for roster in [&blank[..], SUITE_ROSTER] {
        assert_eq!(
            join(roster, SUITE_REPORT, SUITE_USAGE, 180).unwrap(),
            original
        );
    }
    let extra = format!(
        "{}\n{}\n",
        SUITE_USAGE.trim_end(),
        SUITE_USAGE.lines().nth(1).unwrap().replace("jo@", "other@")
    );
    assert_eq!(join(&blank, SUITE_REPORT, &extra, 180).unwrap(), original);
    let mut policy = find("microsoft-365")
        .unwrap()
        .recommended_policy_for("spe-e3")
        .unwrap();
    policy.coverage_days = Some(180);
    for unknown in [
        SUITE_USAGE.replacen("True,True", "False,True", 1),
        SUITE_USAGE.replacen("2025-01-01", "2026-09-10", 1),
        SUITE_USAGE.replacen("2026-09-01", "", 1),
        SUITE_USAGE.replacen("False,,", "True,,", 1),
    ] {
        let csv = join(&blank, SUITE_REPORT, &unknown, 180).unwrap();
        let people = SUITE_SCOPE
            .evaluate(csv.as_slice(), &policy, day, None)
            .unwrap();
        assert_eq!(
            people[1].classification,
            Classification::InsufficientEvidence
        );
        assert!(join(SUITE_ROSTER, SUITE_REPORT, &unknown, 180).is_err());
    }
    for bad in [
        SUITE_USAGE.replace("lou@", "someone@"),
        SUITE_USAGE.replace("lou@", "KIT@"),
        SUITE_USAGE.replace("2026-12-20", "2026-12-19"),
        SUITE_USAGE.replace("Teams License Assign Date", "Unknown"),
        SUITE_USAGE.replace("Has Teams License", "Has OneDrive License"),
    ] {
        assert!(join(&blank, SUITE_REPORT, &bad, 180).is_err());
    }
    assert!(
        join(
            &blank,
            &SUITE_REPORT.replace("SPE_E3", "SPE_E5"),
            SUITE_USAGE,
            180
        )
        .is_err()
    );
    for period in [30, 120, 365] {
        assert!(join(&blank, SUITE_REPORT, SUITE_USAGE, period).is_err());
    }
    policy.signal_days.insert("last_other_use".into(), 181);
    assert!(
        SUITE_SCOPE
            .sources(&policy)
            .unwrap()
            .iter()
            .all(|s| s.graph_usage_periods.is_empty())
    );
}

#[test]
fn microsoft_suite_consolidates_only_distinct_same_day_native_editions() {
    use seatwise::apps::{NativeReport, SourceKind};
    let day = jiff::civil::date(2026, 12, 20);
    let profile = "version=1\napplication='microsoft-365'\nworkspace='east'\n\
        account='10000000-0000-0000-0000-000000000001'\ncsv='east.csv'\nas_of='2026-12-20'\n\
        [policy]\nplan='spe-e3'\ncoverage_days=120\nlicenses.seat.inactive='review'\n\
        signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']";
    let west = profile.replace("east", "west").replace("spe-e3", "spe-e5");
    let east_key = "seatwise.d/east.toml";
    let west_key = "seatwise.d/west.toml";
    let settings = workspace(&[(east_key, profile), (west_key, &west)]).unwrap();
    for row in settings.collection_plan().unwrap().profiles.values() {
        assert_eq!(row.required_import, Some("microsoft-licenses"));
        assert_eq!(row.formats, ["microsoft-licenses"]);
        assert_eq!(row.inventory_reader, Some("microsoft-licenses"));
        assert!(row.api_signal.is_none());
    }
    let import = |key, roster: &str, report: &str| {
        let bytes = settings
            .import_report(
                key,
                SourceKind::Native(NativeReport::MicrosoftLicenses),
                roster.as_bytes(),
                report.as_bytes(),
                day,
                120,
            )
            .unwrap();
        String::from_utf8(bytes).unwrap()
    };
    let east_csv = import("east", SUITE_ROSTER, SUITE_REPORT);
    let distinct = |text: &str| {
        suite_edition(text, "spe-e5")
            .replace("20000000-", "22000000-")
            .replace("@example.com", "@example.org")
    };
    let roster = distinct(SUITE_ROSTER);
    let west_csv = import("west", &roster, &distinct(SUITE_REPORT));
    let inputs = [
        (east_key, profile),
        (west_key, &west),
        ("east.csv", &east_csv),
        ("west.csv", &west_csv),
    ];
    let both = workspace(&inputs).unwrap();
    let totals = both.audit(day).unwrap().totals;
    assert_eq!(
        (totals.audited, totals.reviews, totals.keeps, totals.changes),
        (10, 6, 4, 0)
    );
    assert_eq!(totals.without_estimate, 2);
    assert!(
        both.billing_scope()
            .unwrap()
            .iter()
            .all(|s| s.currency.is_none())
    );
    assert_eq!(both.renewals(day, None).unwrap().missing.len(), 2);
    assert_eq!(both.contract_register().unwrap().without_pricing, 2);
    assert!(both.check_scheduled(day, None, None).unwrap().ready());
    let scheduled = both.scheduled(day).unwrap();
    assert!(scheduled.needs_attention && !scheduled.summary_json.contains(&b'@'));
    for conflict in [
        west_csv.replace(
            "22000000-0000-0000-0000-000000000005",
            "20000000-0000-0000-0000-000000000005",
        ),
        west_csv.replace("lou@example.org", "LOU@example.com"),
    ] {
        let mut files = inputs;
        files[3].1 = &conflict;
        let invalid = workspace(&files).unwrap();
        let error = invalid.audit(day).unwrap_err();
        assert!(error.contains("overlapping Microsoft 365") && !error.contains('@'));
        assert!(!invalid.check_scheduled(day, None, None).unwrap().ready());
        assert!(invalid.scheduled(day).is_err());
    }
    let older = west.replace("2026-12-20", "2026-12-19");
    let older_csv = west_csv.replace("2026-12-20", "2026-12-19");
    for (a, b, csv, reason) in [
        (
            SUITE_ROSTER,
            west.as_str(),
            west_csv.as_str(),
            "microsoft-licenses",
        ),
        (&east_csv, &west, &roster, "microsoft-licenses"),
        (&east_csv, &older, &older_csv, "same UTC"),
    ] {
        let invalid = workspace(&[
            (east_key, profile),
            (west_key, b),
            ("east.csv", a),
            ("west.csv", csv),
        ])
        .unwrap();
        assert!(invalid.audit(day).unwrap_err().contains(reason));
    }
    for invalid in [
        west.replace("spe-e5", "spe-e3"),
        west.replace("spe-e5", "unknown"),
        west.replace("workspace='west'", "workspace='east'"),
    ] {
        for pair in [
            [(east_key, profile), (west_key, invalid.as_str())],
            [(east_key, invalid.as_str()), (west_key, profile)],
        ] {
            assert!(
                workspace(&pair)
                    .err()
                    .unwrap()
                    .contains("duplicate subscription")
            );
        }
    }
}

#[test]
fn microsoft_suite_requires_complete_counts_and_distinct_assignment_evidence() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Classification, Outcome, Policy},
        find,
    };
    let day = jiff::civil::date(2026, 12, 20);
    let scope = SUITE_SCOPE;
    let app = find(scope.application).unwrap();
    let mut policy = app.recommended_policy_for("spe-e3").unwrap();
    policy.coverage_days = Some(120);
    for account in [
        None,
        Some("tenant-1"),
        Some("00000000-0000-0000-0000-000000000000"),
    ] {
        assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
    }
    let generic = Policy {
        signals: app.signals.iter().map(|s| s.to_string()).collect(),
        ..Policy::default()
    };
    assert!(
        scope
            .evaluate(SUITE_ROSTER.as_bytes(), &generic, day, None)
            .is_err()
    );
    let roster = SUITE_ROSTER;
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    let group = "30000000-0000-0000-0000-000000000001";
    let two = roster.replace("direct+", "30000000-0000-0000-0000-000000000002+");
    assert!(audit(&two).unwrap()[2].reason.contains("multiple"));
    for bad in [
        roster.replace("SPE_E3", "ENTERPRISEPACK"),
        roster.replace("2026-12-20,SPE", "2026-12-19,SPE"),
        roster.replace("20000000-", "2000000A-"),
        roster.replace("000000000005,", "000000000001,"),
        roster.replace("lou@example.com", "KIT@example.com"),
        roster.replace(",5,8,", ",6,8,"),
        roster.replace(",5,8,", ",5,4,"),
        roster.replacen(",5,8,", ",5,9,", 1),
        roster.replace("direct+", "direct+direct+"),
        roster.replace("direct+", &format!("{group}+")),
        roster.replace("direct+", "direct+ "),
        roster.replace(group, " direct"),
        roster.replace(",user,false,", ",service,false,"),
        roster.replace(",user,false,", ",user,true,"),
        roster.replace(",true,10000000-", ",false,10000000-"),
        roster.replace(",8,true,", ",8,,"),
        roster.replace(",direct,false,", ",direct,unknown,"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
    for uncertain in [
        roster.replace("2026-09-05", ""),
        roster.replace("2026-09-05", "2026-12-21"),
        roster.replace("2026-09-05", "2024-12-31"),
        roster.replace("2026-12-20,2026-09-01", "2026-12-19,2026-09-01"),
        roster.replace(&format!("{group},false,"), &format!("{group},true,")),
    ] {
        let rows = audit(&uncertain).unwrap();
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
    }
    let metadata = roster
        .lines()
        .map(|line| line.split(',').take(18).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\n");
    let blank = scope
        .template(&policy, metadata.as_bytes(), day, 120)
        .unwrap();
    let joined = scope
        .import(&policy, metadata.as_bytes(), &blank, day, 120)
        .unwrap();
    assert!(
        scope
            .evaluate(joined.as_slice(), &policy, day, None)
            .unwrap()
            .iter()
            .all(|r| r.classification != Classification::Inactive)
    );
}

#[test]
fn microsoft_suite_ownership_matches_independent_entra_paths_even_for_protected_users() {
    use seatwise::apps::{
        evidence::Owner,
        find,
        grants::{Blocker, Grants},
    };
    let day = jiff::civil::date(2026, 12, 20);
    let scope = SUITE_SCOPE;
    let tenant = scope.account.unwrap();
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("spe-e3")
        .unwrap();
    policy.owner = Owner::Entra;
    let mut grants = String::from(
        "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n",
    );
    for (n, name, kind, grant) in [
        (1, "kit", "direct", "a1"),
        (2, "jo", "group", "30000000-0000-0000-0000-000000000001"),
        (3, "ari", "direct", "a3"),
        (4, "ren", "direct", "a4"),
        (5, "lou", "group", "30000000-0000-0000-0000-000000000002"),
    ] {
        grants.push_str(&format!("2026-12-20,microsoft-365,productivity,{tenant},20000000-0000-0000-0000-00000000000{n},{name}@example.com,seat,entra,{kind},{tenant},{grant}\n"));
    }
    let compare = |csv: &str, roster: &str| {
        Grants::read_bound(csv.as_bytes(), scope.application, scope.workspace, day)
            .unwrap()
            .compare(scope, roster.as_bytes(), &policy, day)
            .unwrap()
    };
    let counts = compare(&grants, SUITE_ROSTER);
    assert_eq!(counts.blocked[&Blocker::Mismatch], 1);
    let single = SUITE_ROSTER.replace("direct+30000000-0000-0000-0000-000000000001", "direct");
    assert!(compare(&grants, &single).reconciled());
    for bad in [
        grants.replace(
            "30000000-0000-0000-0000-000000000002",
            "30000000-0000-0000-0000-000000000099",
        ),
        grants.replace("entra,direct", "entra,group"),
        grants.replace("group,10000000-", "group,10000001-"),
    ] {
        assert!(!compare(&bad, &single).reconciled());
    }
    let user = "20000000-0000-0000-0000-000000000002";
    let group = "30000000-0000-0000-0000-000000000001";
    let assignments = format!(
        "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n2026-12-20,{tenant},{group},entra,group,microsoft-365,productivity,seat\n"
    );
    let memberships = format!(
        "as_of,authority_id,grant_id,user_id,email,inherited\n2026-12-20,{tenant},{group},{user},jo@example.com,false\n"
    );
    let directory = Grants::from_directory(
        assignments.as_bytes(),
        memberships.as_bytes(),
        scope.application,
        scope.workspace,
        day,
    )
    .unwrap();
    let roster = format!(
        "{},authority_id,directory_user_id\n{},{tenant},{user}\n",
        SUITE_ROSTER.lines().next().unwrap(),
        SUITE_ROSTER
            .lines()
            .nth(2)
            .unwrap()
            .replace(",5,8,", ",1,8,")
    );
    assert!(
        directory
            .compare(scope, roster.as_bytes(), &policy, day)
            .unwrap()
            .reconciled()
    );
    let other = roster.replace(group, "30000000-0000-0000-0000-000000000009");
    assert!(
        !directory
            .compare(scope, other.as_bytes(), &policy, day)
            .unwrap()
            .reconciled()
    );
}

#[test]
fn microsoft_suite_rejects_ambiguous_or_partial_graph_assignments() {
    use seatwise::apps::{NativeReport, find};
    let day = jiff::civil::date(2026, 12, 20);
    let scope = SUITE_SCOPE;
    let policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("spe-e3")
        .unwrap();
    let join = |json: &str| {
        NativeReport::MicrosoftLicenses.import(
            scope,
            &policy,
            SUITE_ROSTER.as_bytes(),
            json.as_bytes(),
            day,
            120,
        )
    };
    let report = SUITE_REPORT;
    let original = join(report).unwrap();
    let mut reordered: serde_json::Value = serde_json::from_str(report).unwrap();
    reordered["users"][0]["licenseAssignmentStates"]
        .as_array_mut()
        .unwrap()
        .reverse();
    reordered["users"].as_array_mut().unwrap().reverse();
    assert_eq!(join(&reordered.to_string()).unwrap(), original);
    for (from, to) in [
        ("10000000-", "10000001-"),
        ("2026-12-20", "2026-12-19"),
        ("\"complete\": true", "\"complete\": false"),
        (
            "\"complete\": true",
            "\"complete\": false, \"complete\": true",
        ),
        ("\"SPE_E3\"", "\"SPE_E5\""),
        ("\"User\"", "\"Company\""),
        ("\"Enabled\"", "\"Suspended\""),
        ("\"warning\": 0", "\"warning\": 1"),
        ("\"lockedOut\": 0", "\"lockedOut\": 1"),
        ("\"suspended\": 0", "\"suspended\": 1"),
        ("\"consumedUnits\": 5", "\"consumedUnits\": 4"),
        ("\"enabled\": 8", "\"enabled\": 9"),
        ("000000000005\"", "000000000001\""),
        ("lou@example.com", "unrecognized@example.com"),
        ("kit@example.com", "concealed"),
        ("\"accountEnabled\": false", "\"accountEnabled\": true"),
        ("\"assignedByGroup\": null, ", ""),
        (
            "\"assignedByGroup\": null",
            "\"assignedByGroup\": \"direct\"",
        ),
        ("\"error\": null, ", ""),
        ("\"error\": null", "\"error\": \"CountViolation\""),
        ("\"Active\"", "\"ActiveWithError\""),
        ("\"Active\"", "\"Disabled\""),
        ("\"Active\"", "\"Error\""),
        ("\"Active\"", "\"Active\", \"extra\": 1"),
        ("\"30000000-0000-0000-0000-000000000001\"", "null"),
        ("\"disabledPlans\": []", "\"disabledPlans\": [\"invalid\"]"),
        ("[\"40000000-0000-0000-0000-000000000001\"]", "[]"),
        (
            "[\"40000000-0000-0000-0000-000000000001\"]",
            "[\"40000000-0000-0000-0000-000000000001\",\"40000000-0000-0000-0000-000000000001\"]",
        ),
        (
            "{\"enabled\": 8, \"lockedOut\": 0, \"suspended\": 0, \"warning\": 0}",
            "[8,0,0,0]",
        ),
    ] {
        let bad = report.replacen(from, to, 1);
        assert!(join(&bad).is_err(), "{from} -> {to}");
    }
    reordered["users"].as_array_mut().unwrap().pop();
    assert!(join(&reordered.to_string()).is_err());
}

#[test]
fn creative_cloud_counts_profile_allocations_separately_from_people_and_activity() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Classification, CreativeCloud, Outcome},
        find,
    };
    let app = find("adobe-creative-cloud").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "suite42",
        account: Some("org42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("enterprise-named").unwrap();
    policy.coverage_days = Some(120);
    let roster = "email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,product_key,member_status,member_role,integration_owner,active_seats,product_profiles,api_allocations,used_licenses,purchased_seats,activity_through\n\
        ari@example.com,seat,2025-01-01,true,org42,u71,2026-12-20,enterprise-named,suite42,active,admin,false,3,video,1,5,6,2026-12-20\n\
        ren@example.com,seat,2025-01-01,false,org42,u72,2026-12-20,enterprise-named,suite42,active,user,false,3,video,1,5,6,2026-12-20\n\
        kit@example.com,seat,2025-01-01,false,org42,u73,2026-12-20,enterprise-named,suite42,active,user,false,3,video+design,1,5,6,2026-12-20\n";
    let template = String::from_utf8(
        scope
            .template(&policy, roster.as_bytes(), day, 120)
            .unwrap(),
    )
    .unwrap();
    assert!(!template.contains("video") && !template.contains("allocations"));
    let audit = |roster: &str, desktop: &str, cloud: &str| {
        let report = template.replace(",seat,,", &format!(",seat,{desktop},{cloud}"));
        let joined = scope.import(&policy, roster.as_bytes(), report.as_bytes(), day, 120)?;
        scope.evaluate_inventory(joined.as_slice(), &policy, day, None)
    };
    let old = "2026-09-01";
    let new = "2026-12-19";
    let result = audit(roster, old, old).unwrap();
    assert_eq!(
        result.creative_cloud,
        Some(CreativeCloud {
            named_allocations: 4,
            api_allocations: 1,
            used_licenses: 5,
            purchased_seats: 6,
        })
    );
    assert_eq!(result.rows[0].outcome, Outcome::Keep);
    assert_eq!(result.rows[1].classification, Classification::Inactive);
    assert_eq!(result.rows[1].outcome, Outcome::Review);
    assert!(result.rows[2].reason.contains("overlapping"));
    assert_eq!(
        result.rows[2].classification,
        Classification::InsufficientEvidence
    );
    for (desktop, cloud) in [(new, old), (old, new)] {
        let rows = audit(roster, desktop, cloud).unwrap().rows;
        assert_eq!(rows[1].outcome, Outcome::Keep);
        assert_eq!(rows[2].outcome, Outcome::Review);
    }
    for rows in [
        audit(roster, "", old).unwrap().rows,
        audit(&roster.replace(",6,2026-12-20", ",6,2026-12-19"), old, old)
            .unwrap()
            .rows,
    ] {
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
    }
    for bad in [
        roster.replace("video+design", "video+video"),
        roster.replace("video+design", "video+"),
        roster.replace("video+design", "teams"),
        roster.replace(",1,5,6,", ",0,5,6,"),
        roster.replace(",1,5,6,", ",1,5,4,"),
        roster.replacen(",1,5,6,", ",1,5,7,", 1),
        roster.replacen(",1,5,6,", ",1,4,6,", 1),
        roster.replace(",1,5,6,", &format!(",{0},{0},{0},", usize::MAX)),
        roster.replace(",3,video", ",2,video"),
        roster.replace(",u71,", ",u72,"),
        roster.replace("suite42", "suite43"),
        roster.replacen("enterprise-named", "teams-pro", 1),
        roster.replace("2026-12-20,enterprise", "2026-12-19,enterprise"),
        roster.replace(",user,false", ",service,false"),
        roster.replace(",user,false", ",user,true"),
        roster.replace(",true,org42", ",false,org42"),
    ] {
        assert!(
            scope.evaluate(bad.as_bytes(), &policy, day, None).is_err(),
            "{bad}"
        );
    }
    let teams = roster
        .replace("enterprise-named", "teams-pro")
        .replace("video+design", "teams")
        .replace("video", "teams");
    let pro = app.recommended_policy_for("teams-pro").unwrap();
    assert!(scope.evaluate(teams.as_bytes(), &pro, day, None).is_err());
    let teams = teams.replace(",1,5,6,", ",0,3,6,");
    let totals = scope
        .evaluate_inventory(teams.as_bytes(), &pro, day, None)
        .unwrap()
        .creative_cloud
        .unwrap();
    assert_eq!((totals.named_allocations, totals.api_allocations), (3, 0));
    assert!(
        scope
            .evaluate(
                teams.replace(",teams,", ",video,").as_bytes(),
                &pro,
                day,
                None
            )
            .is_err()
    );
    for plan in ["teams-pro", "enterprise-named", "unknown", "shared-device"] {
        policy.plan = plan.into();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
        assert!(app.capabilities(plan).pricing_models.is_empty());
    }
}

fn documented_block(heading: &str, marker: &str) -> &'static str {
    let section = include_str!("../docs/applications.md")
        .split_once(heading)
        .unwrap()
        .1
        .split_once("\n### ")
        .unwrap()
        .0;
    section
        .split_once(marker)
        .unwrap()
        .1
        .split_once('\n')
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0
}

fn documented_evidence(heading: &str) -> (&'static str, &'static str) {
    (
        documented_block(heading, "```csv"),
        documented_block(heading, "```json"),
    )
}

#[test]
fn claude_enterprise_reconciles_capacity_but_only_reviews_dated_inactivity() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find, portfolio,
    };
    let app = find("claude").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "work",
        account: Some("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"),
    };
    let (roster, report) = documented_evidence("### Claude Enterprise activity");
    let day = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("enterprise-usage").unwrap();
    policy.coverage_days = Some(180);
    let caps = app.capabilities(&policy.plan);
    assert_eq!(caps.activity_import, Support::Conditional);
    assert_eq!(caps.changes, Support::Unsupported);
    assert!(caps.pricing_models.is_empty());
    for account in [
        None,
        Some("team"),
        Some("00000000-0000-0000-0000-000000000000"),
    ] {
        assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
    }
    let import = |csv: &str| {
        NativeReport::Claude.import(scope, &policy, csv.as_bytes(), report.as_bytes(), day, 180)
    };
    let joined = import(roster).unwrap();
    let evaluate = |data: &[u8]| scope.evaluate_inventory(data, &policy, day, None).unwrap();
    let result = evaluate(&joined);
    let seats = result.claude_enterprise.unwrap();
    assert_eq!(
        (
            seats.assigned,
            seats.pending_invites,
            seats.purchased,
            seats.available
        ),
        (5, 2, 20, 13)
    );
    let rows = result.rows;
    assert!(rows[..3].iter().all(|r| r.outcome == Outcome::Keep));
    assert_eq!(rows[1].last_active, Some(day));
    assert_eq!(rows[2].last_active, Some(jiff::civil::date(2026, 12, 17)));
    assert!(rows[3..].iter().all(|r| r.outcome == Outcome::Review));
    assert_eq!(rows[3].classification, Classification::Inactive);
    assert_eq!(rows[4].classification, Classification::InsufficientEvidence);
    assert_eq!(rows[4].last_active, None);
    let positive = import(&roster.replace("2026-09-01", "2026-12-01")).unwrap();
    assert_eq!(evaluate(&positive).rows[4].outcome, Outcome::Keep);
    for other in ["2026-01-01", "2026-12-21", "unknown"] {
        let input =
            import(&roster.replacen(",20,2026-12-20,", &format!(",20,2026-12-20,{other}"), 2))
                .unwrap();
        assert_eq!(
            evaluate(&input).rows[1].classification,
            Classification::InsufficientEvidence
        );
    }
    let lag = import(&roster.replace(",20,2026-12-20,", ",20,2026-12-19,")).unwrap();
    assert_eq!(
        evaluate(&lag).rows[3].classification,
        Classification::InsufficientEvidence
    );
    for malformed in [
        roster.replace("enterprise-usage", "enterprise"),
        roster.replace("2026-12-20,enterprise", "2026-12-19,enterprise"),
        roster.replace("2026-01-10", ""),
        roster.replace(",active,user,", ",invited,user,"),
        roster.replace(",user,false,", ",admin,false,"),
        roster.replace(",user,false,", ",custom,false,"),
        roster.replace(",user,false,", ",user,true,"),
        roster.replace(",user,false,", ",guest,false,"),
        roster.replace("user_ExampleA", "user_ExampleB"),
        roster.replace("user_ExampleA", "user_"),
        roster.replace(",5,2,20,", ",4,2,20,"),
        roster.replace(",5,2,20,", ",5,16,20,"),
        roster.replace(",5,2,20,", ",5,2,19,"),
        roster.replacen(",5,2,20,", ",5,3,20,", 1),
        roster.replacen(",5,2,20,", ",5,2,21,", 1),
    ] {
        assert!(
            scope
                .evaluate(malformed.as_bytes(), &policy, day, None)
                .is_err(),
            "{malformed}"
        );
    }
    let contract = toml::from_str(
        "currency='USD'\nmodel='prepaid'\ntiers.seat={monthly_cents=500,purchased=20}",
    )
    .unwrap();
    let priced = portfolio::Mapped {
        contract: Some(&contract),
        ..portfolio::Mapped::new(scope, day, &joined, &policy)
    };
    assert!(
        portfolio::audit(&[priced], &[])
            .unwrap_err()
            .contains("usage charges")
    );
    policy.coverage_days = None;
    assert_eq!(
        scope.evaluate(&joined[..], &policy, day, None).unwrap()[3].classification,
        Classification::InsufficientEvidence
    );
    policy.days = 367;
    let sources = scope.sources(&policy).unwrap();
    assert!(sources.iter().any(|s| s.kind == SourceKind::Mapped));
    assert!(
        !sources
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_) | SourceKind::Api))
    );
    policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
    assert!(scope.validate_policy(&policy).is_err());
    policy.licenses.get_mut("seat").unwrap().inactive = Action::Review;
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn claude_saved_reader_requires_the_same_completed_180_days_even_for_missing_dates() {
    use seatwise::apps::{Source, SourceKind, find};

    let app = find("claude").unwrap();
    for plan in ["team", "enterprise", "unknown"] {
        assert!(app.capabilities(plan).api_signal.is_none());
    }
    let (roster, report) = documented_evidence("### Claude Enterprise activity");
    let settings = "version=1\napplication='claude'\nworkspace='work'\naccount='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'\n\
                    [policy]\nplan='enterprise-usage'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
                    signals=['last_claude_activity','last_other_use']";
    let host = workspace(&[("seatwise.d/work.toml", settings)]).unwrap();
    let sources = host.sources("work").unwrap();
    let native = Source::reader_reference(&sources).unwrap();
    assert!(native.check_reader_period(180).is_ok());
    assert!(native.check_reader_period(181).is_err());
    assert!(native.periods.as_ref().unwrap().accepts(181));
    let mut lines = roster.lines();
    let mut saved = format!(
        "{},seatwise_app,seatwise_as_of,last_claude_activity\n",
        lines.next().unwrap()
    );
    for (line, activity) in lines.zip(["", "2026-12-20", "2026-07-03", "2026-06-24", ""]) {
        saved.push_str(&format!("{line},claude,2026-12-20,{activity}\n"));
    }
    let compare = |report: &str, csv: &str, days| {
        host.compare_native_to_reader(
            "work",
            roster.as_bytes(),
            report.as_bytes(),
            csv.as_bytes(),
            jiff::civil::date(2026, 12, 20),
            days,
        )
    };
    assert!(compare(report, &saved, 180).unwrap().matches());
    let earlier = report.replacen("2026-06-24", "2026-06-23", 1);
    assert!(compare(&earlier, &saved, 181).is_err());
    let changed = saved.replace("2026-07-03", "");
    assert_eq!(
        compare(report, &changed, 180).unwrap().json()["changed_assignments"],
        1
    );
    assert!(compare(report, &saved.replace("2026-06-24", "2026-06-23"), 180).is_err());
    let long = format!("{settings}\ndays=181");
    let host = workspace(&[("seatwise.d/work.toml", &long)]).unwrap();
    let sources = host.sources("work").unwrap();
    assert!(
        sources
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_)))
    );
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    assert!(Source::reader_reference(&sources).is_none());
}

#[test]
fn claude_analytics_requires_exact_members_individual_dates_and_complete_range_pages() {
    use seatwise::apps::{NativeReport, collector::Scope, find};
    use serde_json::{Value, json};
    let scope = Scope {
        application: "claude",
        workspace: "work",
        account: Some("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"),
    };
    let (roster, body) = documented_evidence("### Claude Enterprise activity");
    let report: Value = serde_json::from_str(body).unwrap();
    let day = jiff::civil::date(2026, 12, 20);
    let policy = find("claude")
        .unwrap()
        .recommended_policy_for("enterprise-usage")
        .unwrap();
    let import = |pages: &Value, period| {
        NativeReport::Claude.import(
            scope,
            &policy,
            roster.as_bytes(),
            pages.to_string().as_bytes(),
            day,
            period,
        )
    };
    let joined = String::from_utf8(import(&report, 180).unwrap()).unwrap();
    assert!(!joined.contains("example-next"));
    let invalid = joined.replace("2026-06-24", "2026-06-23");
    assert!(
        scope
            .evaluate(invalid.as_bytes(), &policy, day, None)
            .is_err()
    );
    let mut early = report.clone();
    early["starting_date"] = json!("2025-12-31");
    assert!(import(&early, 355).is_err());
    for (path, bad) in [
        (
            "/organization_id",
            json!("bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"),
        ),
        ("/starting_date", json!("2026-06-25")),
        ("/ending_date", json!("2026-12-20")),
        ("/pages/0/page", json!("unexpected")),
        ("/pages/0/next_page", Value::Null),
        ("/pages/1/page", json!("skipped")),
        ("/pages/1/next_page", json!("example-next")),
        ("/pages/1/next_page", json!("more")),
        ("/pages/0/data/0/user", Value::Null),
        (
            "/pages/0/data/0/user",
            json!(["user", "user_ExampleA", "jo@example.com"]),
        ),
        ("/pages/0/data/0/user/type", json!("group")),
        ("/pages/0/data/0/user/id", json!("user_Examplea")),
        ("/pages/0/data/0/user/id", json!("user_ExampleB")),
        (
            "/pages/1/data/0/user/email_address",
            json!("JO@example.com"),
        ),
        ("/pages/1/data/0/distinct_user_count", json!(1)),
        ("/pages/1/data/0/last_activity_date", json!("2026-06-23")),
        ("/pages/1/data/0/last_activity_date", json!("2026-12-21")),
        (
            "/pages/1/data/0/last_activity_date",
            json!("2026-12-01T00:00:00Z"),
        ),
    ] {
        let mut changed = report.clone();
        *changed.pointer_mut(path).unwrap() = bad;
        assert!(import(&changed, 180).is_err(), "{path}");
    }
    for (path, field) in [
        ("/pages/0", "page"),
        ("/pages/1", "next_page"),
        ("/pages/0/data/0", "last_activity_date"),
        ("/pages/0/data/0", "distinct_user_count"),
    ] {
        let mut changed = report.clone();
        changed
            .pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field)
            .unwrap();
        assert!(import(&changed, 180).is_err(), "{field}");
    }
    let mut filtered = report.clone();
    filtered["filter[]"] = json!(["user_id:user_ExampleA"]);
    assert!(import(&filtered, 180).is_err());
    let mut extra = report.clone();
    extra["pages"][0]["data"][0]["chat_metrics"] = json!({});
    assert!(import(&extra, 180).is_err());
    let duplicate = body.replacen("\"page\": null", "\"page\": null, \"page\": null", 1);
    assert!(
        NativeReport::Claude
            .import(
                scope,
                &policy,
                roster.as_bytes(),
                duplicate.as_bytes(),
                day,
                180
            )
            .is_err()
    );
    let mut missing = report;
    missing["pages"][1]["data"].as_array_mut().unwrap().pop();
    assert!(import(&missing, 180).is_err());
}

#[test]
fn lucid_suite_counts_protected_users_and_requires_work_evidence_in_both_products() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("lucidchart").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "diagrams",
        account: Some("815-12345678-abcd-4321-a123-123456789abc"),
    };
    let mut policy = app.recommended_policy_for("enterprise-suite").unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Lucidchart and Lucidspark");
    let format = NativeReport::LucidLicenses;
    let source = scope
        .sources(&policy)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert!(source.supplied.is_empty());
    assert_eq!(
        source.roster_activity,
        ["last_chart_work", "last_spark_work"]
    );
    let caps = app.capabilities(&policy.plan);
    assert_eq!(caps.inventory, Support::Supported);
    assert_eq!(caps.activity_import, Support::Unsupported);
    let csv = String::from_utf8(
        format
            .import(
                scope,
                &policy,
                roster.as_bytes(),
                report.as_bytes(),
                day,
                120,
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!csv.contains("account-owner") && !csv.contains("09:00:00"));
    let audit = |text: &str| scope.evaluate(text.as_bytes(), &policy, day, None);
    for text in [roster, &csv] {
        let rows = audit(text).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert!(rows[1].reason.contains("shape library"));
        assert_eq!(rows[2].outcome, Outcome::Keep);
        assert_eq!(rows[3].classification, Classification::InsufficientEvidence);
    }
    assert_eq!(
        audit(&csv.replace("2026-09-01", "2026-12-19")).unwrap()[1].outcome,
        Outcome::Keep
    );
    for bad in [
        csv.replace(",0,2026-12-20", ",0,2026-12-19"),
        csv.replace("2026-09-01", "2025-11-01"),
        csv.replace("2026-09-01", ""),
    ] {
        assert_eq!(
            audit(&bad).unwrap()[1].classification,
            Classification::InsufficientEvidence
        );
    }
    for (from, to) in [
        ("true,815-", "false,815-"),
        (",102,", ",101,"),
        (",102,", ",0102,"),
        (",4,7,0,", ",3,7,0,"),
        (",4,7,0,", ",4,2,0,"),
        (",4,7,0,", ",4,7,1,"),
        ("enterprise-suite", "team"),
        ("active,user", "inactive,user"),
        ("user,false,false,false", "user,true,false,false"),
        ("user,false,false,false", "user,false,true,false"),
        ("user,false,false,false", "user,false,false,true"),
        ("2026-12-20,enterprise", "2026-12-19,enterprise"),
    ] {
        assert!(audit(&csv.replace(from, to)).is_err(), "{from} -> {to}");
    }
    for account in [
        None,
        Some("815"),
        Some("815-0"),
        Some("0815-12345678-abcd-4321-a123-123456789abc"),
    ] {
        assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
    }
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
    policy.signals.push("last_spark_work".into());
    for plan in ["enterprise-suite", "unknown", "team"] {
        policy.plan = plan.into();
        assert!(app.capabilities(plan).pricing_models.is_empty());
        for action in [Action::Unassign, Action::RemoveAccess, Action::Deactivate] {
            policy.licenses.get_mut("seat").unwrap().inactive = action;
            assert!(scope.validate_policy(&policy).is_err());
        }
    }
}

#[test]
fn lucid_license_import_checks_every_grant_and_directory_identity_including_admins() {
    use seatwise::apps::{NativeReport, SourceKind};
    let saved = workspace(&[(
        "seatwise.d/diagrams.toml",
        r#"
version=1
application="lucidchart"
workspace="diagrams"
account="815-12345678-abcd-4321-a123-123456789abc"
[policy]
plan="enterprise-suite"
signals=["last_chart_work","last_spark_work"]
coverage_days=120
[policy.licenses.seat]
inactive="review"
"#,
    )])
    .unwrap();
    let (roster, report) = documented_evidence("### Lucidchart and Lucidspark");
    let import = |data: &str, days| {
        saved.import_report(
            "diagrams",
            SourceKind::Native(NativeReport::LucidLicenses),
            roster.as_bytes(),
            data.as_bytes(),
            jiff::civil::date(2026, 12, 20),
            days,
        )
    };
    assert!(import(report, 89).is_err());
    let original = import(report, 120).unwrap();
    let mut reordered: serde_json::Value = serde_json::from_str(report).unwrap();
    reordered["licenses"].as_array_mut().unwrap().reverse();
    reordered["users"].as_array_mut().unwrap().reverse();
    assert_eq!(import(&reordered.to_string(), 120).unwrap(), original);
    let capture = "2026-12-20T23:59:59Z";
    let start = "2026-01-01T00:00:00Z";
    let end = "2027-01-01T00:00:00Z";
    assert_eq!(
        import(
            &report
                .replace(start, capture)
                .replace("09:00:00Z", "09:00:00.001Z"),
            120
        )
        .unwrap(),
        original
    );
    assert!(import(&report.replace(end, capture), 120).is_err());
    for time in [
        "09Z",
        "09:00Z",
        "090000Z",
        "09:00:60Z",
        "09:00:00,123Z",
        "09:00:00.0000000001Z",
    ] {
        assert!(
            import(&report.replace("09:00:00Z", time), 120).is_err(),
            "{time}"
        );
    }
    for (from, to) in [
        ("\"complete\":true", "\"complete\":false"),
        ("enterprise-suite", "lucidchart"),
        ("2026-12-20T", "2026-12-19T"),
        ("2027-01-01T", "2026-12-20T"),
        ("2026-01-01T", "2026-12-21T"),
        ("\"trial\":false", "\"trial\":true"),
        ("\"licenseTotal\":7", "\"licenseTotal\":8"),
        ("\"licensesUsed\":4", "\"licensesUsed\":3"),
        ("\"subscriptionId\":\"1", "\"subscriptionId\":\"2"),
        ("\"id\":\"1", "\"id\":\"2"),
        ("2026-01-03T09:00:00Z", "2026-01-02T09:00:00Z"),
        ("2026-01-03T09:00:00Z", "2026-01-03T09:00:00"),
        ("\"userId\":101", "\"userId\":102"),
        ("\"accountId\":815", "\"accountId\":816"),
        (
            "\"userId\":101,\"enabled\":true",
            "\"userId\":101,\"enabled\":false",
        ),
        ("[\"account-owner\"]", "[]"),
        ("[\"account-owner\"]", "[\" \"]"),
        ("\"roles\":[]", "\"roles\":[\"group-admin\"]"),
        ("kit@example.com", "ren@example.com"),
        ("\"enabled\":true", "\"enabled\":true,\"enabled\":true"),
        ("\"roles\":[]", "\"roles\":[],\"name\":\"irrelevant\""),
    ] {
        assert!(
            import(&report.replacen(from, to, 1), 120).is_err(),
            "{from} -> {to}"
        );
    }
    for key in ["licenses", "users"] {
        let mut invalid = reordered.clone();
        invalid[key].as_array_mut().unwrap().pop();
        assert!(import(&invalid.to_string(), 120).is_err());
    }
    reordered["users"][0] = serde_json::json!([815, 104, true, "lee@example.com", []]);
    assert!(import(&reordered.to_string(), 120).is_err());
}

#[test]
fn canva_only_flags_inactivity_with_two_dated_signals_and_independent_coverage() {
    use seatwise::apps::{
        NativeReport, SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("canva").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "brand",
        account: Some("studio"),
    };
    let mut policy = app.recommended_policy_for("enterprise").unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (paid, pages) = documented_evidence("### Canva Enterprise");
    let joined = NativeReport::Canva
        .import(scope, &policy, paid.as_bytes(), pages.as_bytes(), day, 120)
        .unwrap();
    let csv = String::from_utf8(joined).unwrap();
    assert!(!csv.contains("U105") && !csv.contains("second"));
    let audit = |text: &str| scope.evaluate(text.as_bytes(), &policy, day, None);
    let rows = audit(&csv).unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].outcome, Outcome::Keep);
    assert_eq!(rows[1].outcome, Outcome::Review);
    assert_eq!(rows[1].classification, Classification::Inactive);
    assert_eq!(rows[2].outcome, Outcome::Keep);
    assert!(rows[3].reason.contains("login alone"));
    assert_eq!(rows[4].classification, Classification::InsufficientEvidence);
    for bad in [
        csv.replace("2026-09-01,2026-09-02", ",2026-09-02"),
        csv.replace("2026-09-01", "2025-01-09"),
        csv.replace(",0,2026-12-20", ",0,2026-12-19"),
    ] {
        assert_eq!(
            audit(&bad).unwrap()[1].classification,
            Classification::InsufficientEvidence
        );
    }
    assert!(audit(&csv.replace("2026-09-02", "2026-03-25")).is_err());
    let template =
        String::from_utf8(scope.template(&policy, paid.as_bytes(), day, 120).unwrap()).unwrap();
    let external = template.replace(
        "ren@example.com,seat,,",
        "ren@example.com,seat,2026-09-01,2026-09-02",
    );
    let collected = scope
        .import(&policy, paid.as_bytes(), external.as_bytes(), day, 120)
        .unwrap();
    assert_eq!(
        scope
            .evaluate(collected.as_slice(), &policy, day, None)
            .unwrap()[1]
            .classification,
        Classification::Inactive
    );
    for invalid in [
        paid.lines().take(5).collect::<Vec<_>>().join("\n"),
        paid.replacen(",5,6,", ",4,6,", 1),
        paid.replace(",5,6,0,", ",5,4,0,"),
        paid.replace(",5,6,0,", ",5,6,1,"),
        paid.replace(",true,5,", ",false,5,"),
        paid.replace("studio", "team"),
        paid.replace("enterprise", "pro"),
        paid.replace("U100", "U101"),
        paid.replace(",member,", ",admin,"),
        paid.replace(",member,", ",brand_designer,"),
        paid.replace(",member,", ",designer,"),
        paid.replace(",member,false,", ",member,true,"),
        paid.replace(",member,false,false,", ",member,false,true,"),
        paid.replace(",member,false,false,false,", ",member,false,false,true,"),
    ] {
        assert!(audit(&invalid).is_err(), "{invalid}");
    }
    policy.coverage_days = Some(60);
    assert_eq!(
        scope.evaluate(csv.as_bytes(), &policy, day, None).unwrap()[1].classification,
        Classification::InsufficientEvidence
    );
    policy.days = 271;
    assert!(
        !scope
            .sources(&policy)
            .unwrap()
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_)))
    );
    policy.days = 90;
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    policy.signals.remove(0);
    assert!(scope.validate_policy(&policy).is_err());
    policy.signals.insert(0, "last_active".into());
    for plan in ["enterprise", "unknown", "pro"] {
        policy.plan = plan.into();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
        assert!(app.capabilities(plan).pricing_models.is_empty());
    }
}

#[test]
fn canva_import_reconciles_all_pages_and_protected_users_before_comparing_dates() {
    use seatwise::apps::{ConnectorInput, NativeReport, SourceKind};
    let saved = workspace(&[(
        "seatwise.d/brand.toml",
        r#"
version=1
application="canva"
workspace="brand"
account="studio"
[policy]
plan="enterprise"
signals=["last_active","last_login"]
coverage_days=120
[policy.licenses.seat]
inactive="review"
"#,
    )])
    .unwrap();
    let kind = SourceKind::Native(NativeReport::Canva);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Canva Enterprise");
    let import = |candidate: &str, days| {
        saved.import_report(
            "brand",
            kind,
            roster.as_bytes(),
            candidate.as_bytes(),
            day,
            days,
        )
    };
    assert!(import(report, 271).is_err());
    assert!(import(&report.replace("1788307200", "1774483200"), 270).is_ok());
    for (from, to) in [
        ("studio", "other"),
        ("2026-12-20", "2026-12-19"),
        ("2026-08-18", "2025-08-18"),
        ("\"all_users\":true", "\"all_users\":false"),
        ("\"cursor\":\"second\"", "\"cursor\":\"third\""),
        ("\"continuation\":\"\"", "\"continuation\":\"more\""),
        ("[\"U105\"]", "[]"),
        ("[\"U105\"]", "[\"U105\",\"U105\"]"),
        (
            "{\"id\":\"U105\"}",
            "{\"id\":\"U105\",\"email\":\"extra@example.com\"}",
        ),
        ("{\"id\":\"U105\"}", "[\"U105\",null,null,null,null]"),
        ("\"U100\"", "\"U104\""),
        ("\"U100\"", "\"U106\""),
        ("ari@example.com", "ren@example.com"),
        ("\"admin\"", "\"member\""),
        (
            "\"role\":\"admin\"",
            "\"role\":\"admin\",\"saml_account\":{}",
        ),
        (
            "\"role\":\"admin\"",
            "\"role\":\"member\",\"role\":\"admin\"",
        ),
        ("1788307200", "1774396800"),
        ("1788220800", "0"),
        ("1788220800", "1788220800000"),
        ("1788220800", "1797811200"),
    ] {
        let changed = report.replacen(from, to, 1);
        assert_ne!(report, changed);
        assert!(import(&changed, 120).is_err(), "{from} -> {to}");
    }
    let compare = |candidate: &str| {
        saved.compare_connector(
            "brand",
            ConnectorInput::Report { kind, period: 120 },
            roster.as_bytes(),
            report.as_bytes(),
            candidate.as_bytes(),
            day,
        )
    };
    let mut reordered: serde_json::Value = serde_json::from_str(report).unwrap();
    reordered["pages"][0]["items"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert!(compare(&reordered.to_string()).unwrap().matches());
    let protected = report.replace(
        "\"role\":\"admin\"",
        "\"role\":\"admin\",\"last_active_at\":1797638400",
    );
    assert!(!compare(&protected).unwrap().matches());
}

#[test]
fn apollo_paid_seats_require_independent_counts_profiles_and_human_work() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("apollo").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "sales",
        account: Some("aaaaaaaaaaaaaaaaaaaaaaaa"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, _) = documented_evidence("### Apollo Organization");
    let mut policy = app.recommended_policy_for("organization").unwrap();
    policy.coverage_days = Some(120);
    for account in [None, Some("team"), Some("000000000000000000000000")] {
        assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
    }
    for bad in [
        roster.lines().take(4).collect::<Vec<_>>().join("\n"),
        roster.replace(",4,1,5,", ",4,6,10,"),
        roster.replace(",4,1,5,", ",4,1,4,"),
        roster.replacen(",4,1,5,", ",4,0,4,", 1),
        roster.replace(",5,0,0,", ",5,1,0,"),
        roster.replace(",5,0,0,", ",5,0,1,"),
        roster.replace("2026-12-20", "2026-12-19"),
        roster.replace("organization", "basic"),
        roster.replace("aaaaaaaaaaaaaaaaaaaaaaaa", "eeeeeeeeeeeeeeeeeeeeeeee"),
        roster.replace("100000000000000000000002", "100000000000000000000001"),
        roster.replace("bbbbbbbbbbbbbbbbbbbbbbbb", "cccccccccccccccccccccccc"),
        roster.replacen(",user,c", ",user, c", 1),
        roster.replace(",active,", ",pending,"),
        roster.replace(",false,true,4", ",false,false,4"),
        roster.replace(",false,true,4", ",true,true,4"),
        roster.replace(",user,", ",billing-manager,"),
        roster.replace(",user,", ",admin,"),
        roster.replace(",user,", ",custom,"),
        roster.replace(",user,", ",service,"),
    ] {
        assert!(
            scope.evaluate(bad.as_bytes(), &policy, day, None).is_err(),
            "{bad}"
        );
    }
    for (work, coverage) in [
        ("", Some(120)),
        ("2024-12-01", Some(120)),
        ("2026-12-21", Some(120)),
        ("2026-09-02", Some(60)),
        ("2026-09-02", None),
    ] {
        policy.coverage_days = coverage;
        let csv = roster.replace("2026-09-02", work);
        let rows = scope.evaluate(csv.as_bytes(), &policy, day, None).unwrap();
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
    }
    for plan in ["organization", "unknown", "basic"] {
        policy.plan = plan.into();
        let caps = app.capabilities(plan);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(caps.changes, Support::Unsupported);
        assert_eq!(caps.preset.is_some(), plan == "organization");
        for action in [Action::Unassign, Action::Deactivate, Action::RemoveAccess] {
            policy.licenses.get_mut("seat").unwrap().inactive = action;
            assert!(scope.validate_policy(&policy).is_err());
        }
    }
}

#[test]
fn apollo_user_pages_bind_paid_and_excluded_identities_without_importing_usage() {
    use seatwise::apps::{
        NativeReport, SourceKind,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    use serde_json::json;
    let scope = Scope {
        application: "apollo",
        workspace: "sales",
        account: Some("aaaaaaaaaaaaaaaaaaaaaaaa"),
    };
    let mut policy = find("apollo")
        .unwrap()
        .recommended_policy_for("organization")
        .unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Apollo Organization");
    let format = NativeReport::ApolloUsers;
    let sources = scope.sources(&policy).unwrap();
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    let native = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert!(native.supplied.is_empty());
    assert_eq!(native.roster_activity, ["last_access", "last_apollo_work"]);
    let import =
        |data: &str| format.import(scope, &policy, roster.as_bytes(), data.as_bytes(), day, 120);
    let checked = String::from_utf8(import(report).unwrap()).unwrap();
    assert!(!checked.contains("ops@example.com") && !checked.contains("dddddddddddddddddddddddd"));
    for csv in [roster, &checked] {
        let rows = scope.evaluate(csv.as_bytes(), &policy, day, None).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert!(rows[2].reason.contains("access alone"));
        assert_eq!(rows[3].outcome, Outcome::Keep);
    }
    let mut sample: serde_json::Value = serde_json::from_str(report).unwrap();
    let mut no_managers = sample.clone();
    no_managers["billing_managers"] = json!([]);
    let pages = no_managers["pages"].as_array_mut().unwrap();
    let last = pages[1]["users"].as_array_mut().unwrap().pop().unwrap();
    pages[0]["users"][0] = last;
    for page in pages {
        page["pagination"]["total_entries"] = json!(4);
    }
    let paid = roster.replace(",4,1,5,", ",4,0,4,");
    let joined = format
        .import(
            scope,
            &policy,
            paid.as_bytes(),
            no_managers.to_string().as_bytes(),
            day,
            120,
        )
        .unwrap();
    assert_eq!(joined, checked.replace(",4,1,5,", ",4,0,4,").as_bytes());
    sample["pages"][0]["users"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_eq!(import(&sample.to_string()).unwrap(), checked.as_bytes());
    for (path, value) in [
        ("/as_of", json!("2026-12-19")),
        ("/billing_managers", json!([])),
        ("/billing_managers/0/email", json!("ren@example.com")),
        ("/pages/0/pagination", json!(["1", "3", 5, 2])),
        ("/pages/1/pagination/page", json!("1")),
        ("/pages/1/pagination/total_entries", json!(4)),
        ("/pages/1/pagination/per_page", json!("2")),
        (
            "/pages/1/users/0/team_id",
            json!("eeeeeeeeeeeeeeeeeeeeeeee"),
        ),
        ("/pages/0/users/0/id", json!("100000000000000000000009")),
        ("/pages/0/users/0/deleted", json!(true)),
        ("/pages/0/users/0/current_email_verified", json!(false)),
        ("/pages/0/users/2/email", json!("tay@example.com")),
        (
            "/pages/1/users/0/permission_set_id",
            json!("bbbbbbbbbbbbbbbbbbbbbbbb"),
        ),
    ] {
        let mut invalid = sample.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(import(&invalid.to_string()).is_err(), "{path}");
    }
    for invalid in [
        report.replace("dddddddddddddddddddddddd", "cccccccccccccccccccccccc"),
        report.replacen("\"deleted\":false", "\"deleted\":true,\"deleted\":false", 1),
        report.replacen(
            "\"deleted\":false",
            "\"title\":\"private\",\"deleted\":false",
            1,
        ),
    ] {
        assert!(import(&invalid).is_err());
    }
    sample["pages"].as_array_mut().unwrap().pop();
    assert!(import(&sample.to_string()).is_err());
}

#[test]
fn salesloft_reconciles_paid_package_assignments_separately_from_registration_and_login() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("salesloft").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "sales",
        account: Some("team42"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let roster = "email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,paid,registered,active_seats,pending_invites\n\
        ari@example.com,seat,2025-01-01,true,team42,21,2026-12-20,premier,active,admin,true,true,true,3,0\n\
        ren@example.com,seat,2025-01-01,false,team42,22,2026-12-20,premier,active,user,false,true,true,3,0\n\
        kit@example.com,seat,2025-01-01,false,team42,23,2026-12-20,premier,active,user,false,true,false,3,0\n";
    let mut policy = app.recommended_policy_for("premier").unwrap();
    policy.coverage_days = Some(120);
    let sources = scope.sources(&policy).unwrap();
    assert_eq!(
        sources.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [
            SourceKind::Mapped,
            SourceKind::Collector,
            SourceKind::BoundCollector
        ]
    );
    let template = String::from_utf8(
        scope
            .template(&policy, roster.as_bytes(), date, 120)
            .unwrap(),
    )
    .unwrap();
    assert!(template.starts_with("format,application,workspace,account,as_of,period,user_id,email,license,last_login,last_salesloft_work\n"));
    assert!(!template.contains("admin") && !template.contains("registered"));
    let audit = |login: &str, work: &str, coverage| {
        let report = template.replace(
            "ren@example.com,seat,,",
            &format!("ren@example.com,seat,{login},{work}"),
        );
        let joined = scope
            .import(&policy, roster.as_bytes(), report.as_bytes(), date, 120)
            .unwrap();
        let mut p = app.recommended_policy_for("premier").unwrap();
        p.coverage_days = coverage;
        scope.evaluate(joined.as_slice(), &p, date, None).unwrap()
    };
    let old = "2026-09-01";
    let new = "2026-12-19";
    let rows = audit(old, old, Some(120));
    assert_eq!(rows[0].outcome, Outcome::Keep);
    assert_eq!(rows[1].classification, Classification::Inactive);
    assert_eq!(rows[1].outcome, Outcome::Review);
    assert_eq!(rows[2].classification, Classification::InsufficientEvidence);
    assert!(rows[2].reason.contains("unregistered"));
    assert_eq!(audit(old, new, Some(120))[1].outcome, Outcome::Keep);
    assert!(audit(new, old, Some(120))[1].reason.contains("login alone"));
    for (login, work, days) in [
        (old, old, None),
        (old, old, Some(60)),
        (new, "", Some(120)),
        (old, "2024-12-31", Some(120)),
    ] {
        let rows = audit(login, work, days);
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
        assert_eq!(rows[1].outcome, Outcome::Review);
    }
    for bad in [
        roster.lines().take(3).collect::<Vec<_>>().join("\n"),
        roster.replacen(",3,0", ",2,0", 1),
        roster.replace(",3,0", ",3,1"),
        roster.replace(",23,", ",22,"),
        roster.replace(",22,", ",022,"),
        roster.replace("team42", "team43"),
        roster.replace("2026-12-20", "2026-12-19"),
        roster.replacen("premier", "advanced", 1),
        roster.replace(",active,", ",inactive,"),
        roster.replace(",user,", ",admin,"),
        roster.replace(",user,", ",custom,"),
        roster.replace(",user,", ",service,"),
        roster.replace(",user,false,", ",user,true,"),
        roster.replace(",user,false,true,", ",user,false,false,"),
        roster.replace(",true,false,3", ",true,,3"),
    ] {
        assert!(
            scope.evaluate(bad.as_bytes(), &policy, date, None).is_err(),
            "{bad}"
        );
    }
    for plan in ["advanced", "premier", "unknown", "legacy"] {
        policy.plan = plan.into();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
        assert!(scope.validate_policy(&policy).is_err());
        assert!(app.capabilities(plan).pricing_models.is_empty());
    }
}

#[test]
fn isolated_collector_counts_shared_columns_per_assignment_and_checks_the_template() {
    use seatwise::apps::{
        collector::{Exchange, Scope},
        evidence::Policy,
    };
    let scope = Scope {
        application: "custom",
        workspace: "design",
        account: None,
    };
    let policy: Policy = toml::from_str(
        "licenses.pro = { inactive = 'review', premium_activity = 'editor', bundled_activity = ['drive'] }\n\
         licenses.extra = { inactive = 'review', bundled_activity = ['editor'], requires = 'pro' }\n\
         signal_days.editor = 100",
    ).unwrap();
    let roster = b"user_id,email,license,assigned_on,protected\n\
        u1,lee@example.com,extra,2025-01-01,true\n\
        u1,lee@example.com,pro,2025-01-01,true\n";
    let day = jiff::civil::date(2026, 12, 20);
    let (spec, pin) = scope.collector_spec(&policy).unwrap();
    let blank =
        String::from_utf8(scope.bound_template(&policy, roster, day, 120).unwrap()).unwrap();
    let template_pin = digest(&blank);
    let exchange = Exchange {
        spec: &spec,
        spec_sha256: &pin,
        template: blank.as_bytes(),
        template_sha256: &template_pin,
    };
    let request = exchange.request(day, 120).unwrap();
    let summary = request.summary();
    assert_eq!(
        (
            summary.ordinary_fields,
            summary.premium_fields,
            summary.bundled_fields
        ),
        (2, 1, 2)
    );
    let mut calls = 0;
    let built = request
        .respond(|field| {
            use seatwise::apps::evidence::SignalKind::*;
            calls += 1;
            assert_eq!((field.user_id, field.email), ("u1", "lee@example.com"));
            match (field.license, field.column, field.kind, field.window_days) {
                ("pro" | "extra", "last_active", Ordinary, 90) => Ok(Some(day)),
                ("extra", "editor", Bundled, 100) => Ok(None),
                ("pro", "editor", Premium, 100) | ("pro", "drive", Bundled, 90) => Ok(Some(day)),
                _ => panic!("unexpected date request"),
            }
        })
        .unwrap();
    assert_eq!(calls, 5);
    assert_eq!(exchange.check(&built, day, 120).unwrap().unknown_fields, 1);
    let joined = scope
        .import_bound(&policy, roster, &built, day, 120)
        .unwrap();
    let rows = scope
        .evaluate(joined.as_slice(), &policy, day, None)
        .unwrap();
    assert_eq!(
        rows[0].unresolved_activity().next().unwrap().column,
        "editor"
    );
    assert!(rows[1].unresolved_activity().next().is_none());
    for invalid in [jiff::civil::date(1970, 1, 1), day.tomorrow().unwrap()] {
        assert!(request.respond(|_| Ok(Some(invalid))).is_err());
    }
    assert_eq!(
        request
            .respond(|field| {
                if field.license == "pro" {
                    return Err("identity mismatch");
                }
                Ok(Some(day))
            })
            .unwrap_err(),
        "identity mismatch"
    );
    let check = |template: &str, report: &str, period| {
        Exchange {
            spec: &spec,
            spec_sha256: &pin,
            template: template.as_bytes(),
            template_sha256: &digest(template),
        }
        .check(report.as_bytes(), day, period)
    };
    let unknown = check(&blank, &blank, 120).unwrap();
    assert_eq!(
        (
            unknown.assignments,
            unknown.dated_fields,
            unknown.unknown_fields
        ),
        (2, 0, 5)
    );
    let dated = blank.replace(",,,\n", ",,,2026-12-19\n");
    assert_eq!(check(&blank, &dated, 120).unwrap().unknown_fields, 3);
    for invalid in [
        blank.replacen("u1,", "u2,", 1),
        blank.replacen("lee@", "pat@", 1),
        blank.replace("u1,", "=code,"),
        blank.replace(",pro,", ",extra,"),
        blank.lines().next().unwrap().to_owned(),
    ] {
        assert!(check(&invalid, &invalid, 120).is_err());
    }
    let short = blank.replace(",120,", ",99,");
    assert!(check(&short, &short, 99).is_err());
}

#[test]
fn external_collectors_check_human_dates_against_the_original_service_identity() {
    use seatwise::apps::{collector::Scope, find};
    let day = jiff::civil::date(2026, 12, 20);
    for (application, plan, account, heading) in [
        (
            "datadog",
            "incident-response",
            "us1-ops42",
            "### Datadog Incident Response",
        ),
        (
            "greenhouse",
            "plus",
            "hire42",
            "### Greenhouse Recruiting users",
        ),
        (
            "lever",
            "levertrm",
            "talent42",
            "### Lever users and sign-ins",
        ),
        ("marketo", "prime", "engage42", "### Marketo Engage users"),
        (
            "lastpass",
            "business",
            "company42",
            "### LastPass company licenses",
        ),
    ] {
        let scope = Scope {
            application,
            workspace: "staff",
            account: Some(account),
        };
        let mut policy = find(application)
            .unwrap()
            .recommended_policy_for(plan)
            .unwrap();
        policy.coverage_days = Some(120);
        let mut source = documented_block(heading, "```csv").to_owned();
        if application == "lever" {
            source = source.replace(
                ",true,false,8,1,false,false,true,",
                ",true,true,8,1,false,false,true,",
            );
        }
        let mut csv = csv::Reader::from_reader(source.as_bytes());
        let headers = csv.headers().unwrap().clone();
        let mut roster = csv::Writer::from_writer(Vec::new());
        for record in std::iter::once(Ok(headers.clone())).chain(csv.records()) {
            let record = record.unwrap();
            roster
                .write_record(record.iter().enumerate().filter_map(|(i, value)| {
                    (!policy.signals.iter().any(|s| s == &headers[i])).then_some(value)
                }))
                .unwrap();
        }
        let roster = roster.into_inner().unwrap();
        for (template, import) in [Scope::template, Scope::bound_template]
            .into_iter()
            .zip([Scope::import, Scope::import_bound])
        {
            let blank = template(&scope, &policy, &roster, day, 120).unwrap();
            let mut csv = csv::Reader::from_reader(blank.as_slice());
            let header = csv.headers().unwrap().clone();
            let rows = csv.records().collect::<Result<Vec<_>, _>>().unwrap();
            // The first two protected assignments are a person and a service.
            // Reverse the report so a positional join cannot pass.
            let report = |dated: usize| {
                let mut out = csv::Writer::from_writer(Vec::new());
                out.write_record(&header).unwrap();
                for (index, row) in rows.iter().enumerate().rev() {
                    let date = if index == dated { "2026-12-01" } else { "" };
                    out.write_record(row.iter().take(row.len() - 1).chain([date]))
                        .unwrap();
                }
                out.into_inner().unwrap()
            };
            let joined = import(&scope, &policy, &roster, &report(0), day, 120).unwrap();
            assert!(
                scope
                    .evaluate(joined.as_slice(), &policy, day, None)
                    .is_ok()
            );
            let service = report(1);
            if header.iter().any(|name| name == "spec_sha256") {
                let (spec, pin) = scope.collector_spec(&policy).unwrap();
                let exchange = seatwise::apps::collector::Exchange {
                    spec: &spec,
                    spec_sha256: &pin,
                    template: &blank,
                    template_sha256: &digest(&blank),
                };
                // Only the owner's roster distinguishes the two identities.
                assert_eq!(exchange.check(&service, day, 120).unwrap().dated_fields, 1);
                let generated = exchange
                    .request(day, 120)
                    .unwrap()
                    .respond(|field| Ok((field.user_id == &rows[1][6]).then_some(day)))
                    .unwrap();
                assert!(
                    import(&scope, &policy, &roster, &generated, day, 120)
                        .unwrap_err()
                        .contains("human activity")
                );
            }
            let error = import(&scope, &policy, &roster, &service, day, 120).unwrap_err();
            assert!(error.contains("human activity"), "{application}: {error}");
        }
    }
}

#[test]
fn datadog_reviews_bundle_use_without_disrupting_quiet_on_call_coverage() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find, portfolio,
    };
    let app = find("datadog").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "response",
        account: Some("us1-ops42"),
    };
    let (roster, report) = documented_evidence("### Datadog Incident Response");
    let day = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("incident-response").unwrap();
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    let unconfirmed = scope
        .evaluate(roster.as_bytes(), &policy, day, None)
        .unwrap();
    assert_eq!(
        unconfirmed[4].classification,
        Classification::InsufficientEvidence
    );
    policy.coverage_days = Some(120);
    let c = app.capabilities(&policy.plan);
    assert_eq!(c.inventory, Support::Supported);
    assert_eq!(c.activity_import, Support::Unsupported);
    assert_eq!(c.changes, Support::Unsupported);
    let format = NativeReport::DatadogSeats;
    let sources = scope.sources(&policy).unwrap();
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    let native = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert!(native.supplied.is_empty());
    assert_eq!(
        native.roster_activity,
        ["last_on_call_duty", "last_incident_action"]
    );
    let joined = format
        .import(
            scope,
            &policy,
            roster.as_bytes(),
            report.as_bytes(),
            day,
            120,
        )
        .unwrap();
    for inventory in [roster.as_bytes(), joined.as_slice()] {
        let result = scope
            .evaluate_inventory(inventory, &policy, day, None)
            .unwrap();
        let seats = result.incident_response.unwrap();
        assert_eq!(
            (seats.assigned, seats.committed, seats.above_commitment),
            (7, 5, 2)
        );
        let rows = result.rows;
        assert!(rows[..4].iter().all(|r| r.outcome == Outcome::Keep));
        assert!(rows[4..].iter().all(|r| r.outcome == Outcome::Review));
        assert!(rows[0].last_active.is_none());
        assert_eq!(rows[2].last_active, Some(jiff::civil::date(2026, 12, 10)));
        assert_eq!(rows[3].last_active, Some(jiff::civil::date(2026, 12, 11)));
        assert_eq!(rows[4].classification, Classification::Inactive);
        assert!(
            rows[5..]
                .iter()
                .all(|r| r.classification == Classification::InsufficientEvidence)
        );
        let mapped = portfolio::Mapped::new(scope, day, inventory, &policy);
        let totals = portfolio::audit(&[mapped], &[]).unwrap().totals;
        assert_eq!(totals.without_estimate, 1);
        assert_eq!(totals.changes, 0);
        let contract = toml::from_str(
            "currency='USD'\nmodel='prepaid'\ntiers.seat={monthly_cents=500,purchased=7}",
        )
        .unwrap();
        let priced = portfolio::Mapped {
            contract: Some(&contract),
            ..mapped
        };
        assert!(
            portfolio::audit(&[priced], &[])
                .unwrap_err()
                .contains("peak concurrent")
        );
        let second = portfolio::Mapped {
            scope: Scope {
                workspace: "other",
                ..scope
            },
            ..mapped
        };
        assert!(portfolio::audit(&[mapped, second], &[]).is_err());
    }
    let below = roster.replace(",7,5,", ",7,9,");
    let result = scope
        .evaluate_inventory(below.as_bytes(), &policy, day, None)
        .unwrap();
    assert_eq!(result.incident_response.unwrap().above_commitment, 0);
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    for invalid in ["unknown", "2026-12-21", "2026-01-31"] {
        let csv = roster.replace("2026-12-10,", &format!("2026-12-10,{invalid}"));
        let row = &audit(&csv).unwrap()[2];
        assert_eq!(row.outcome, Outcome::Review);
        assert_eq!(row.classification, Classification::InsufficientEvidence);
    }
    for csv in [
        roster.replace("2026-12-20,2026-09-02", "2026-12-19,2026-09-02"),
        roster.replace("2026-09-03", "2026-01-30"),
        roster.replace("2026-09-02", ""),
    ] {
        assert_eq!(
            audit(&csv).unwrap()[4].classification,
            Classification::InsufficientEvidence
        );
    }
    for flags in [
        "true,false,false,false",
        "false,true,false,false",
        "false,false,true,false",
        "false,false,false,true",
    ] {
        let csv = roster.replace(
            ",7,5,false,false,false,false,true,",
            &format!(",7,5,{flags},true,"),
        );
        assert!(audit(&csv).is_err(), "{flags}");
    }
    for bad in [
        roster.replacen("true,us1-ops42", "false,us1-ops42", 1),
        roster.replace("active,user,false", "active,admin,false"),
        roster.replace("active,user,false", "active,user,true"),
        roster.replace("active,user,false", "disabled,user,false"),
        roster.replace(",7,5,", ",6,5,"),
        roster.replacen(",7,5,", ",7,6,", 1),
        roster.replace(",7,5,", ",7,0,"),
        roster.replace(
            "2026-12-20,incident-response",
            "2026-12-19,incident-response",
        ),
        roster.replace("incident-response", "on-call"),
        roster.replace("2026-02-01,true", ",true"),
        roster.replace("000000000002", "000000000001"),
        roster.replace("2026-12-20,,", "2026-12-20,2026-11-01,"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
    policy.signals[0] = "last_login".into();
    assert!(scope.validate_policy(&policy).is_err());
    policy.signals[0] = "last_on_call_duty".into();
    for plan in [
        "incident-response",
        "on-call",
        "incident-management",
        "unknown",
    ] {
        policy.plan = plan.into();
        assert!(app.capabilities(plan).pricing_models.is_empty());
        if plan != "incident-response" {
            assert!(app.recommended_policy_for(plan).is_err());
            assert!(app.capabilities(plan).native_format.is_none());
            policy.licenses.get_mut("seat").unwrap().inactive = Action::Review;
            assert!(scope.validate_policy(&policy).is_err());
        }
        for action in [Action::Deactivate, Action::Unassign] {
            policy.licenses.get_mut("seat").unwrap().inactive = action;
            assert!(scope.validate_policy(&policy).is_err());
        }
    }
}

#[test]
fn datadog_seats_checks_every_page_and_protected_assignment_without_activity() {
    use seatwise::apps::{NativeReport, collector::Scope, find};
    let scope = Scope {
        application: "datadog",
        workspace: "response",
        account: Some("us1-ops42"),
    };
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("incident-response")
        .unwrap();
    policy.coverage_days = Some(120);
    let (roster, report) = documented_evidence("### Datadog Incident Response");
    let day = jiff::civil::date(2026, 12, 20);
    let import = |data: &str| {
        NativeReport::DatadogSeats.import(
            scope,
            &policy,
            roster.as_bytes(),
            data.as_bytes(),
            day,
            120,
        )
    };
    let csv = String::from_utf8(import(report).unwrap()).unwrap();
    assert!(!csv.contains("second") && !csv.contains("T08:"));
    for bad in [
        report.replace("us1-ops42", "us1-other"),
        report.replace("incident_response", "on_call"),
        report.replace("2026-12-20T", "2026-12-19T"),
        report.replace("\"cursor\":null", "\"cursor\":\"first\""),
        report.replace("\"cursor\":\"second\"", "\"cursor\":\"third\""),
        report.replace("\"next_cursor\":null", "\"next_cursor\":\"third\""),
        report.replace(",\"next_cursor\":null", ""),
        report.replace("\"limit\":4", "\"limit\":3"),
        report.replacen("\"limit\":4", "\"limit\":5", 1),
        report.replace("seat-users", "users"),
        report.replace("000000000002", "000000000001"),
        report.replace("000000000001", "000000000009"),
        report.replace("quiet@", "bridge@"),
        report.replace("quiet@", "unknown@"),
        report.replace("2026-02-01T08:00:00Z", "2026-02-01T08:00Z"),
        report.replace("2026-02-01T08:00:00Z", "2026-02-01T08:00:60Z"),
        report.replace("2026-02-01T08:00:00Z", "2026-02-01T08:00:00+00:00"),
        report.replace("2026-02-01T08:00:00Z", "2026-02-02T08:00:00Z"),
        report.replace(
            "\"email\":\"bridge@",
            "\"name\":\"private\",\"email\":\"bridge@",
        ),
    ] {
        assert!(import(&bad).is_err(), "{bad}");
    }
    let mut sample: serde_json::Value = serde_json::from_str(report).unwrap();
    let mut third = sample["pages"][1].clone();
    third["data"].as_array_mut().unwrap().truncate(1);
    sample["pages"][1]["data"].as_array_mut().unwrap().remove(0);
    sample["pages"][1]["meta"]["next_cursor"] = "third".into();
    third["meta"]["cursor"] = "third".into();
    sample["pages"].as_array_mut().unwrap().push(third);
    assert!(import(&sample.to_string()).is_ok());
    assert!(import(&sample.to_string().replace("third", "second")).is_err());
    let later = report.replace("2026-02-01T08:00:00Z", "2026-12-20T23:57:01Z");
    let roster = roster.replace(
        "bridge@example.com,seat,2026-02-01",
        "bridge@example.com,seat,2026-12-20",
    );
    let same_day = |data: &str| {
        NativeReport::DatadogSeats.import(
            scope,
            &policy,
            roster.as_bytes(),
            data.as_bytes(),
            day,
            120,
        )
    };
    assert!(same_day(&later).is_err());
    assert!(same_day(&later.replace("23:57:01Z", "23:57:00Z")).is_ok());
    let seat = &mut sample["pages"][0]["data"][0];
    seat["attributes"] = serde_json::json!(["bridge@example.com", "2026-02-01T08:00:00Z"]);
    assert!(import(&sample.to_string()).is_err());
    sample["pages"][0]["data"].as_array_mut().unwrap().remove(0);
    assert!(import(&sample.to_string()).is_err());
}

#[test]
fn lever_reconciles_active_roles_and_uses_only_successful_sign_ins_with_independent_work() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("lever").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "hiring",
        account: Some("talent42"),
    };
    let (roster, report) = documented_evidence("### Lever users and sign-ins");
    let format = NativeReport::LeverActivity;
    let day = jiff::civil::date(2026, 12, 20);
    for plan in ["basic", "levertrm", "levertrm-enterprise"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let capabilities = app.capabilities(plan);
        assert_eq!(capabilities.activity_import, Support::Conditional);
        assert_eq!(capabilities.changes, Support::Unsupported);
        assert!(capabilities.pricing_models.is_empty());
        let sources = scope.sources(&policy).unwrap();
        assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
        let native = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert_eq!(native.supplied, ["last_login"]);
        assert_eq!(native.roster_activity, ["last_recruiting_work"]);
        let csv = roster.replace(",levertrm,", &format!(",{plan},"));
        let joined = format
            .import(scope, &policy, csv.as_bytes(), report.as_bytes(), day, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, day, None).unwrap();
        assert!(rows[..4].iter().all(|row| row.outcome == Outcome::Keep));
        assert!(rows[4..].iter().all(|row| row.outcome == Outcome::Review));
        assert_eq!(rows[4].classification, Classification::Inactive);
        assert_eq!(
            rows[4].observations[0].last,
            Some(jiff::civil::date(2026, 8, 23))
        );
        assert_eq!(
            rows[5].observations[0].last,
            Some(jiff::civil::date(2026, 12, 4))
        );
        assert!(rows[5].reason.contains("login alone"));
        assert!(rows[6].observations[0].last.is_none());
        assert_eq!(rows[6].classification, Classification::InsufficientEvidence);
        assert!(rows[7].reason.contains("panel feedback"));
        let changed = String::from_utf8(joined)
            .unwrap()
            .replace("2026-08-23", "2026-08-22");
        assert!(
            scope
                .evaluate(changed.as_bytes(), &policy, day, None)
                .is_err()
        );
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
        assert!(scope.validate_policy(&policy).is_err());
    }
    assert!(app.recommended_policy_for("unknown").is_err());
    assert!(app.capabilities("unknown").native_format.is_none());
}

#[test]
fn lever_users_checks_protected_roles_but_never_supplies_login_dates() {
    use seatwise::apps::{
        ActivityHistory, EvidenceDate, NativeReport, SourceKind, collector::Scope,
        evidence::Classification, find,
    };
    let app = find("lever").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "hiring",
        account: Some("talent42"),
    };
    let (roster, report) = documented_evidence("### Lever users and sign-ins");
    let mut users: serde_json::Value = serde_json::from_str(report).unwrap();
    for key in ["from", "logins", "login_count"] {
        users.as_object_mut().unwrap().remove(key);
    }
    users["users"].as_array_mut().unwrap().reverse();
    let day = jiff::civil::date(2026, 12, 20);
    let format = NativeReport::LeverUsers;
    for plan in ["basic", "levertrm", "levertrm-enterprise"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        policy
            .signal_days
            .insert("last_recruiting_work".into(), 100);
        let sources = scope.sources(&policy).unwrap();
        let source = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert_eq!(source.date, EvidenceDate::Export);
        assert_eq!(source.history, ActivityHistory::OperatorDefined);
        assert!(source.supplied.is_empty());
        assert_eq!(
            source.roster_activity,
            ["last_login", "last_recruiting_work"]
        );
        assert!(!source.periods.as_ref().unwrap().accepts(99));
        let roster = roster.replace(",levertrm,", &format!(",{plan},"));
        let csv = roster
            .lines()
            .map(|line| {
                let login = match line.split(',').next().unwrap() {
                    "email" => "last_login",
                    "eli@example.com" => "2026-04-05",
                    _ => "",
                };
                format!("{line},{login}\n")
            })
            .collect::<String>();
        let import = |roster: &str, data: &str, period| {
            format.import(
                scope,
                &policy,
                roster.as_bytes(),
                data.as_bytes(),
                day,
                period,
            )
        };
        let data = users.to_string();
        let joined = String::from_utf8(import(&csv, &data, 120).unwrap()).unwrap();
        let rows = scope
            .evaluate(joined.as_bytes(), &policy, day, None)
            .unwrap();
        assert_eq!(
            rows[4].observations[0].last,
            Some(jiff::civil::date(2026, 4, 5))
        );
        assert!(rows[5].observations[0].last.is_none());
        assert_eq!(rows[4].classification, Classification::Inactive);
        assert_eq!(rows[5].classification, Classification::InsufficientEvidence);
        assert!(import(&roster, &data, 120).is_err());
        assert!(import(&joined, &data, 120).is_err());
        assert!(import(&csv, &data, 99).is_err());
        assert!(import(&csv, report, 120).is_err());
        assert!(
            NativeReport::LeverActivity
                .import(scope, &policy, roster.as_bytes(), data.as_bytes(), day, 120)
                .is_err()
        );
        for bad in [
            data.replace("super admin", "admin"),
            data.replace("admin@", "other@"),
            data.replace("talent42", "other"),
            data.replace("2026-12-20", "2026-12-19"),
            data.replace("000000000001\"", "000000000002\""),
            data.replace("\"complete\":true", "\"complete\":false"),
            data.replace("\"deactivatedAt\":null", "\"deactivatedAt\":1"),
            data.replace("\"deactivatedAt\":null,", ""),
        ] {
            assert!(import(&csv, &bad, 120).is_err(), "{bad}");
        }
        for altered in [
            joined.replacen(",lever-users", ",lever-activity", 1),
            joined.replacen(",lever-users", ",", 1),
            joined
                .replace(",seatwise_inventory_format", "")
                .replace(",lever-users", ""),
            joined.replace(",120,lever-users", ",99,lever-users"),
        ] {
            assert!(
                scope
                    .evaluate(altered.as_bytes(), &policy, day, None)
                    .is_err()
            );
        }
        policy.collector_spec_sha256 = Some(scope.collector_spec(&policy).unwrap().1);
        let pinned = scope.sources(&policy).unwrap();
        assert_eq!(pinned.len(), 1);
        assert_eq!(pinned[0].kind, SourceKind::BoundCollector);
        assert!(
            format
                .import(scope, &policy, csv.as_bytes(), data.as_bytes(), day, 120)
                .is_err()
        );
    }
    assert!(app.capabilities("unknown").inventory_alternative.is_none());
}

#[test]
fn lever_refuses_partial_or_misattributed_events_and_unprotected_responsibilities() {
    use seatwise::apps::{NativeReport, collector::Scope, find};
    let scope = Scope {
        application: "lever",
        workspace: "hiring",
        account: Some("talent42"),
    };
    let mut policy = find("lever")
        .unwrap()
        .recommended_policy_for("levertrm")
        .unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Lever users and sign-ins");
    let import = |csv: &str, data: &str| {
        NativeReport::LeverActivity.import(
            scope,
            &policy,
            csv.as_bytes(),
            data.as_bytes(),
            day,
            120,
        )
    };
    let original = import(roster, report).unwrap();
    let mut reordered: serde_json::Value = serde_json::from_str(report).unwrap();
    reordered["users"].as_array_mut().unwrap().reverse();
    reordered["logins"].as_array_mut().unwrap().reverse();
    assert_eq!(import(roster, &reordered.to_string()).unwrap(), original);
    for bad in [
        report.replace("talent42", "other"),
        report.replace("2026-08-23", "2026-08-24"),
        report.replace("\"complete\":true", "\"complete\":false"),
        report.replace("\"login_count\":5", "\"login_count\":6"),
        report.replace("super admin", "admin"),
        report.replace("admin@", "unmatched@"),
        report.replace(",\"deactivatedAt\":null", ""),
        report.replace("\"deactivatedAt\":null", "\"deactivatedAt\":1788134400000"),
        report.replace("authentication:succeeded", "authentication:failed"),
        report.replace("\"user_email\":\"noa@", "\"user_email\":\"rio@"),
        report.replace(
            "30000000-0000-4000-8000-000000000003",
            "30000000-0000-4000-8000-000000000004",
        ),
        report.replace("1787443200000", "1787443199999"),
        report.replace("1796342400000", "1797811200000"),
        report.replace("1788134400000", "1788134400"),
        report.replace("\"user_id\":", "\"target_id\":"),
    ] {
        assert!(import(roster, &bad).is_err(), "{bad}");
    }
    for bad in [
        roster.replace(",levertrm,", ",basic,"),
        roster.replace("2026-12-20,levertrm", "2026-12-19,levertrm"),
        roster.replace(",8,1,", ",8,2,"),
        roster.replace(",8,1,", ",7,1,"),
        roster.replace(
            "true,talent42,10000000-0000-4000-8000-000000000001",
            "false,talent42,10000000-0000-4000-8000-000000000001",
        ),
        roster
            .replace("000000000001,true,false,8", "000000000001,false,false,8")
            .replace(
                "true,talent42,10000000-0000-4000-8000-000000000002",
                "false,talent42,10000000-0000-4000-8000-000000000002",
            ),
        roster.replace("8,1,false,false,true", "8,1,true,false,true"),
        roster.replace("8,1,false,false,true", "8,1,false,true,true"),
        roster.replace("member,false,false,8", "member,true,false,8"),
        roster.replace("last_recruiting_work", "candidate_name"),
    ] {
        assert!(import(&bad, report).is_err(), "{bad}");
    }
}

#[test]
fn greenhouse_reviews_only_unprotected_basic_users_with_complete_job_coverage() {
    use seatwise::apps::{
        Availability, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("greenhouse").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "hiring",
        account: Some("hire42"),
    };
    let roster = documented_block("### Greenhouse Recruiting users", "```csv");
    let day = jiff::civil::date(2026, 12, 20);
    for plan in ["core", "plus", "pro"] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        let csv = roster.replace(",plus,", &format!(",{plan},"));
        let rows = scope.evaluate(csv.as_bytes(), &policy, day, None).unwrap();
        assert_ne!(rows[5].classification, Classification::Inactive);
        policy.coverage_days = Some(120);
        let rows = scope.evaluate(csv.as_bytes(), &policy, day, None).unwrap();
        assert!(rows[..5].iter().all(|r| r.outcome == Outcome::Keep));
        assert!(rows[5..].iter().all(|r| r.outcome == Outcome::Review));
        assert_eq!(rows[5].classification, Classification::Inactive);
        assert!(rows[6].reason.contains("login alone"));
        assert!(rows[7].reason.contains("all jobs"));
        assert_eq!(rows[7].classification, Classification::InsufficientEvidence);
        let capabilities = app.capabilities(plan);
        assert!(capabilities.pricing_models.is_empty());
        assert_eq!(capabilities.changes, Support::Unsupported);
        assert!(matches!(
            (plan, app.provisioning(plan).status),
            ("core", Availability::Unsupported) | ("plus" | "pro", Availability::Conditional)
        ));
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
    }
    assert!(app.recommended_policy_for("essential").is_err());
    assert!(app.capabilities("unknown").pricing_models.is_empty());
    let mut policy = app.recommended_policy_for("plus").unwrap();
    policy.coverage_days = Some(120);
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    for csv in [
        roster.replace("2026-09-02", ""),
        roster.replace("2026-12-20,2026-09-01", "2026-12-19,2026-09-01"),
    ] {
        assert_eq!(
            audit(&csv).unwrap()[5].classification,
            Classification::InsufficientEvidence
        );
    }
    for bad in [
        roster.replace("site-admin", "job-admin"),
        roster.replace("true,hire42,101", "false,hire42,101"),
        roster.replace("true,hire42,103", "false,hire42,103"),
        roster.replace("true,hire42,104", "false,hire42,104"),
        roster.replace("active,basic,true", "active,job-admin,true"),
        roster.replace("active,basic,true", "active,basic,false"),
        roster.replace("2026-12-20,,", "2026-12-20,,2026-12-01"),
        roster.replace(",8,1,", ",8,0,"),
        roster.replace(",8,1,", ",7,1,"),
        roster.replace(",106,", ",0106,"),
        roster.replace(",plus,", ",core,"),
        roster.replace("2026-12-20,plus", "2026-12-19,plus"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
}

#[test]
fn greenhouse_harvest_checks_both_active_populations_without_supplying_dates() {
    use seatwise::apps::{NativeReport, SourceKind, collector::Scope, find};
    let scope = Scope {
        application: "greenhouse",
        workspace: "hiring",
        account: Some("hire42"),
    };
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("plus")
        .unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Greenhouse Recruiting users");
    let format = NativeReport::GreenhouseUsers;
    let sources = scope.sources(&policy).unwrap();
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    let source = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert!(source.supplied.is_empty());
    assert_eq!(
        source.roster_activity,
        ["last_login", "last_recruiting_work"]
    );
    let import =
        |data: &str| format.import(scope, &policy, roster.as_bytes(), data.as_bytes(), day, 120);
    let checked = import(report).unwrap();
    let rows = scope
        .evaluate(checked.as_slice(), &policy, day, None)
        .unwrap();
    let expected = scope
        .evaluate(roster.as_bytes(), &policy, day, None)
        .unwrap();
    assert_eq!(rows.len(), expected.len());
    for (actual, original) in rows.iter().zip(expected) {
        assert_eq!(
            (actual.outcome, actual.reason),
            (original.outcome, original.reason)
        );
    }
    for bad in [
        report.replace("hire42", "other"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("[101,103", "[101,102,103"),
        report.replace("[101,103", "[101,101,103"),
        report.replace("[101,103", "[101,404,103"),
        report.replace("[101,103", "[103"),
        report.replace("sync@", "other@"),
        report.replace("\"id\":102", "\"id\":101"),
        report.replace("\"deactivated\":false", "\"deactivated\":true"),
        report.replace("\"site_admin\":true", "\"site_admin\":false"),
        report.replace("\"agency_id\":75", "\"agency_id\":null"),
        report.replace(",\"agency_id\":null", ""),
        report.replace(
            "\"agency_id\":75",
            "\"agency_id\":75,\"linked_candidate_ids\":[]",
        ),
    ] {
        assert!(import(&bad).is_err(), "{bad}");
    }
}

#[test]
fn marketo_counts_api_users_but_reviews_only_independent_human_activity() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Marketo, Outcome},
        find,
    };
    let app = find("marketo").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "marketing",
        account: Some("engage42"),
    };
    let roster = documented_block("### Marketo Engage users", "```csv");
    let day = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("prime").unwrap();
    policy.coverage_days = Some(120);
    let audit = |csv: &str| scope.evaluate_inventory(csv.as_bytes(), &policy, day, None);
    let result = audit(roster).unwrap();
    assert_eq!(
        result.marketo,
        Some(Marketo {
            api_only_users: 1,
            total_seats: 30,
            additional_packs: 1,
            unused_packs: 1,
        })
    );
    let rows = result.rows;
    assert!(rows[..3].iter().all(|r| r.outcome == Outcome::Keep));
    assert!(rows[3..].iter().all(|r| r.outcome == Outcome::Review));
    assert_eq!(rows[3].classification, Classification::Inactive);
    assert!(rows[4].reason.contains("login alone"));
    assert!(rows[5].reason.contains("outside Audit Trail"));
    assert!(
        rows[4..]
            .iter()
            .all(|r| r.classification == Classification::InsufficientEvidence)
    );
    for csv in [
        roster.replace(",2026-09-02", ","),
        roster.replace("true,2026-12-20,2026-09-01", "true,2026-12-19,2026-09-01"),
    ] {
        assert_eq!(
            audit(&csv).unwrap().rows[3].classification,
            Classification::InsufficientEvidence
        );
    }
    for (before, after) in [
        ("true,engage42,102", "false,engage42,102"),
        ("true,engage42,101", "false,engage42,101"),
        (",admin,true,", ",user,true,"),
        (",user,false,", ",user,true,"),
        (",user,false,", ",service,false,"),
        (",102,", ",101,"),
        (",102,", ",0102,"),
        (",active,", ",locked,"),
        (",prime,", ",select,"),
        (",engage42,", ",another,"),
        ("2026-12-20,prime", "2026-12-19,prime"),
        (",6,1,1,30,", ",5,1,1,30,"),
        (",6,1,1,30,", ",6,0,1,30,"),
        (",6,1,1,30,", ",6,1,0,30,"),
        (",6,1,1,30,", ",6,1,18446744073709551615,30,"),
        (",30,0,", ",30,1,"),
        (",30,0,false,,,", ",30,0,false,,2026-12-01,"),
    ] {
        assert!(
            audit(&roster.replace(before, after)).is_err(),
            "{before} -> {after}"
        );
    }
    assert!(audit(&roster.replacen(",1,30,", ",0,25,", 1)).is_err());
    let mut full = roster.to_owned();
    for n in 7..=26 {
        full.push_str(&format!("member{n}@example.com,seat,2026-01-01,false,engage42,2{n},2026-12-20,prime,active,user,false,6,1,1,30,0,true,2026-12-20,,\n"));
        if n >= 25 {
            let csv = full.replace(",6,1,1,30,", &format!(",{n},1,1,30,"));
            assert_eq!(
                audit(&csv).unwrap().marketo.unwrap().unused_packs,
                usize::from(n == 25)
            );
            assert_eq!(audit(&csv.replace(",1,30,", ",0,25,")).is_ok(), n == 25);
        }
    }
    for plan in ["select", "prime", "ultimate"] {
        let caps = app.capabilities(plan);
        assert_eq!(caps.changes, Support::Unsupported);
        assert!(caps.pricing_models.is_empty());
        let mut p = app.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(30);
        let csv = roster.replace(",prime,", &format!(",{plan},"));
        let rows = scope.evaluate(csv.as_bytes(), &p, day, None).unwrap();
        assert_eq!(rows[3].classification, Classification::InsufficientEvidence);
        p.licenses.get_mut("seat").unwrap().inactive = Action::Deactivate;
        assert!(scope.validate_policy(&p).is_err());
    }
    assert!(app.recommended_policy_for("growth").is_err());
    policy.plan = "unknown".into();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn marketo_inventory_checks_every_api_flag_and_identity_without_supplying_activity() {
    use seatwise::apps::{NativeReport, SourceKind, collector::Scope, find};
    let scope = Scope {
        application: "marketo",
        workspace: "marketing",
        account: Some("engage42"),
    };
    let mut policy = find("marketo")
        .unwrap()
        .recommended_policy_for("prime")
        .unwrap();
    policy.coverage_days = Some(120);
    let day = jiff::civil::date(2026, 12, 20);
    let (roster, report) = documented_evidence("### Marketo Engage users");
    let format = NativeReport::MarketoUsers;
    let sources = scope.sources(&policy).unwrap();
    assert!(!sources.iter().any(|s| s.kind == SourceKind::Api));
    let source = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(format))
        .unwrap();
    assert!(source.supplied.is_empty());
    assert_eq!(source.roster_activity, ["last_login", "last_marketo_work"]);
    let import =
        |data: &str| format.import(scope, &policy, roster.as_bytes(), data.as_bytes(), day, 120);
    let checked = import(report).unwrap();
    let original = scope
        .evaluate_inventory(roster.as_bytes(), &policy, day, None)
        .unwrap();
    let joined = scope
        .evaluate_inventory(checked.as_slice(), &policy, day, None)
        .unwrap();
    assert_eq!(joined.marketo, original.marketo);
    assert_eq!(joined.rows.len(), original.rows.len());
    for (row, expected) in joined.rows.iter().zip(original.rows) {
        assert_eq!(
            (row.outcome, row.reason),
            (expected.outcome, expected.reason)
        );
    }
    for bad in [
        report.replace("engage42", "other"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("sync@", "someone@"),
        report.replace("102", "101"),
        report.replace("102", "202"),
        report.replace(":true", ":false"),
        report.replace(":true", ":true,\"apiOnly\":true"),
        report.replace(":true", ":true,\"lastLoginAt\":null"),
        report.replace(
            r#"{"id":102,"emailAddress":"sync@example.com","apiOnly":true}"#,
            r#"[102,"sync@example.com",true]"#,
        ),
        report.replace(
            r#"{"id":102,"emailAddress":"sync@example.com","apiOnly":true},"#,
            "",
        ),
    ] {
        assert!(import(&bad).is_err(), "{bad}");
    }
}

#[test]
fn capacity_uses_the_contract_unit_not_administrator_assignments() {
    use seatwise::apps::{capacity::reconcile, collector::Scope, evidence::Policy};
    let heading = "### Compare contract quantities";
    let contract = documented_block(heading, "```toml");
    let statement = documented_block(heading, "```json");
    let day = jiff::civil::date(2026, 12, 20);
    for (app, plan, unit, purchase, observed, cumulative) in [
        (
            "jamf",
            "jamf-for-mac",
            "macos_device",
            40_u32,
            43_u32,
            false,
        ),
        ("jamf", "jamf-for-mobile", "mobile_device", 25, 0, false),
        ("crowdstrike", "falcon-go", "device", 100, 101, false),
        ("crowdstrike", "falcon-pro", "device", 200, 200, false),
        (
            "crowdstrike",
            "falcon-enterprise",
            "device",
            300,
            250,
            false,
        ),
        ("workday", "employee-count", "employee", 800, 775, false),
        ("workday", "flex-credits", "flex_credit", 1000, 1400, true),
    ] {
        let scope = |s: &str| {
            s.replace("\"jamf\"", &format!("\"{app}\""))
                .replace("jamf-for-mac", plan)
                .replace("macos_device", unit)
        };
        let terms = scope(contract).replace("purchased = 40", &format!("purchased = {purchase}"));
        let mut usage: serde_json::Value = serde_json::from_str(&scope(statement)).unwrap();
        usage["observed"] = observed.into();
        usage["cumulative"] = cumulative.into();
        let check = |input: &str, report: &serde_json::Value| {
            reconcile(
                app,
                input.as_bytes(),
                &serde_json::to_vec(report).unwrap(),
                day,
                day,
            )
        };
        let result = check(&terms, &usage).unwrap();
        assert_eq!((result.unit, result.cumulative), (unit, cumulative));
        assert_eq!((result.purchased, result.observed), (purchase, observed));
        assert_eq!(result.above_purchase, observed.saturating_sub(purchase));
        assert_eq!(result.below_purchase, purchase.saturating_sub(observed));
        if app == "jamf" || plan == "falcon-go" {
            let bad = if app == "jamf" { 24 } else { 101 };
            let bad = terms.replace(
                &format!("purchased = {purchase}"),
                &format!("purchased = {bad}"),
            );
            assert!(check(&bad, &usage).is_err());
        }
        usage["cumulative"] = (!cumulative).into();
        assert!(check(&terms, &usage).is_err());
        let named = Scope {
            application: app,
            workspace: "sample",
            account: Some("fleet42"),
        };
        let policy = Policy {
            plan: plan.into(),
            ..Policy::default()
        };
        assert!(named.sources(&policy).is_err());
        assert!(named.collector_spec(&policy).is_err());
    }
}

#[test]
fn capacity_batch_never_nets_contracts_or_counts_a_subscription_twice() {
    use jiff::civil::date;
    use seatwise::apps::capacity::{Batch, contract, template};

    let day = date(2025, 2, 27);
    let start = date(2024, 2, 29);
    let end = date(2025, 2, 28);
    let pair = |plan, account, observed: u32| {
        let terms = contract("jamf", plan, account, start, end, 40).unwrap();
        let blank = template("jamf", terms.as_bytes(), day, day).unwrap();
        let mut usage: serde_json::Value = serde_json::from_slice(&blank).unwrap();
        usage["observed"] = observed.into();
        usage["complete"] = true.into();
        (terms, serde_json::to_vec(&usage).unwrap())
    };
    let (west, over) = pair("jamf-for-mac", "fleet-west", 45);
    let (east, under) = pair("jamf-for-mac", "fleet-east", 35);
    let first = || {
        Batch::new(day, day)
            .with_statement("jamf", west.as_bytes(), &over)
            .unwrap()
    };
    let report = first()
        .with_statement("jamf", east.as_bytes(), &under)
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(report.contracts_above_purchase, 1);
    assert_eq!(report.contracts_below_purchase, 1);
    assert_eq!(report.contracts[0].comparison.above_purchase, 5);
    assert_eq!(report.contracts[1].comparison.below_purchase, 5);
    assert_eq!(report.contracts[0].covered_days_left, 1);
    assert!(!serde_json::to_string(&report).unwrap().contains("fleet-"));
    let (alias, other) = pair("jamf-for-mobile", "Fleet-West", 40);
    assert!(
        first()
            .with_statement("jamf", alias.as_bytes(), &other)
            .is_err()
    );
    assert!(
        first()
            .with_statement("jamf", east.as_bytes(), &over)
            .is_err()
    );
    assert!(Batch::new(day, day).finish().is_err());
}

#[test]
fn capacity_history_uses_signed_snapshot_differences_and_one_common_interval() {
    use jiff::civil::date;
    use seatwise::apps::capacity::{Batch, Movement};

    let heading = "### Compare contract quantities";
    let terms = documented_block(heading, "```toml");
    let current = documented_block(heading, "```json");
    let day = date(2026, 12, 20);
    let since = date(2026, 11, 30);
    let previous = current
        .replace("2026-12-20", "2026-11-30")
        .replace("43", "4294967295");
    let first = || {
        Batch::new(day, day)
            .with_history(
                "jamf",
                terms.as_bytes(),
                since,
                previous.as_bytes(),
                current.as_bytes(),
            )
            .unwrap()
    };
    let report = first().finish().unwrap();
    assert_eq!(
        report.contracts[0].movement,
        Some(Movement::Snapshot {
            previous_observed: u32::MAX,
            net_change: 43 - i64::from(u32::MAX),
        })
    );
    let east = terms.replace("fleet42", "east");
    let later = current.replace("fleet42", "east");
    let earlier = later.replace("2026-12-20", "2026-11-29");
    let single = |batch: Batch| batch.with_statement("jamf", east.as_bytes(), later.as_bytes());
    assert!(single(first()).is_err());
    assert!(
        single(Batch::new(day, day))
            .unwrap()
            .with_history(
                "jamf",
                terms.as_bytes(),
                since,
                previous.as_bytes(),
                current.as_bytes(),
            )
            .is_err()
    );
    let add = |batch: Batch| {
        batch.with_history(
            "jamf",
            east.as_bytes(),
            date(2026, 11, 29),
            earlier.as_bytes(),
            later.as_bytes(),
        )
    };
    assert!(add(Batch::new(day, day)).is_ok());
    assert!(add(first()).is_err());
}

#[test]
fn capacity_rejects_unverified_mixed_or_out_of_term_statements() {
    use seatwise::apps::capacity::reconcile;
    let heading = "### Compare contract quantities";
    let terms = documented_block(heading, "```toml");
    let report = documented_block(heading, "```json");
    let day = jiff::civil::date(2026, 12, 20);
    let check = |contract: &str, statement: &str, expected, today| {
        reconcile(
            "jamf",
            contract.as_bytes(),
            statement.as_bytes(),
            expected,
            today,
        )
    };
    assert!(check(terms, report, day, day).is_ok());
    let positional = r#"["capacity_statement",1,"jamf","fleet42","jamf-for-mac","macos_device","2026-01-01","2027-01-01","2026-12-20",false,true,43]"#;
    assert!(check(terms, positional, day, day).is_err());
    assert!(check(terms, report, day, day.yesterday().unwrap()).is_err());
    assert!(check(terms, report, day.yesterday().unwrap(), day).is_err());
    for (from, to) in [
        ("capacity_statement", "capacity_comparison"),
        ("\"version\": 1", "\"version\": 2"),
        ("fleet42", "other"),
        ("\"jamf\"", "\"workday\""),
        ("jamf-for-mac", "jamf-for-mobile"),
        ("macos_device", "device"),
        ("2026-01-01", "2026-01-02"),
        ("2027-01-01", "2026-12-31"),
        ("true", "false"),
        ("43", "-1"),
        ("43", "1.2"),
        ("43", "4294967296"),
        ("43", "43, \"observed\": 0"),
        ("43", "43, \"email\": \"operator@example.com\""),
    ] {
        assert!(
            check(terms, &report.replace(from, to), day, day).is_err(),
            "{from} -> {to}"
        );
    }
    for (from, to) in [
        ("version = 1", "version = 2"),
        ("fleet42", ""),
        ("jamf-for-mac", "unknown"),
        ("macos_device", "employee"),
        ("2027-01-01", "2027-02-01"),
        ("purchased = 40", "purchased = 0"),
        ("purchased = 40", "purchased = 40\nprice = 100"),
    ] {
        assert!(
            check(
                &terms.replace(from, to),
                &report.replace(from, to),
                day,
                day
            )
            .is_err()
        );
    }
    for (date, valid) in [
        ("2025-12-31", false),
        ("2026-01-01", true),
        ("2026-12-31", true),
        ("2027-01-01", false),
    ] {
        let dated = report.replace("2026-12-20", date);
        let date = date.parse().unwrap();
        assert_eq!(check(terms, &dated, date, date).is_ok(), valid);
    }
}

#[test]
fn itsm_compares_subscriptions_not_login_counts_and_never_proposes_removal() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Itsm, Outcome},
        find,
    };
    let app = find("servicenow").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "helpdesk",
        account: Some("desk42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let csv = documented_block("### ServiceNow ITSM Fulfiller Users", "```csv");
    let audit =
        |data: &str, policy: &_| scope.evaluate_inventory(data.as_bytes(), policy, day, None);
    let mut policy = app.recommended_policy_for("itsm-fulfiller").unwrap();
    assert_eq!(
        audit(csv, &policy).unwrap().rows[3].classification,
        Classification::InsufficientEvidence
    );
    policy.coverage_days = Some(120);
    let inventory = audit(csv, &policy).unwrap();
    assert_eq!(
        inventory.itsm.unwrap(),
        Itsm {
            allocated: 7,
            purchased: 5,
            over_allocated: 2
        }
    );
    let rows = inventory.rows;
    assert!(rows[..3].iter().all(|row| row.outcome == Outcome::Keep));
    assert!(rows[3..].iter().all(|row| row.outcome == Outcome::Review));
    assert_eq!(rows[3].classification, Classification::Inactive);
    assert!(rows[3].reason.contains("measured role"));
    assert!(rows[4].reason.contains("login alone"));
    assert!(rows[5].reason.contains("coverage"));
    assert!(
        rows[4..]
            .iter()
            .all(|row| row.classification == Classification::InsufficientEvidence)
    );
    let spare = csv.replace(",7,5,", ",7,8,");
    assert_eq!(
        audit(&spare, &policy).unwrap().itsm.unwrap().over_allocated,
        0
    );
    for (login, conflict) in [("2025-12-20", true), ("2025-12-21", false)] {
        let dated = csv.replace("2026-09-02", login);
        let result = audit(&dated, &policy).unwrap();
        assert_eq!(result.rows[3].reason.contains("365-day"), conflict);
        assert_eq!(
            result.rows[3].classification == Classification::Inactive,
            !conflict
        );
    }
    policy.signal_days.insert("last_fulfiller_work".into(), 120);
    assert_eq!(audit(csv, &policy).unwrap().rows[3].outcome, Outcome::Keep);
    let caps = app.capabilities("itsm-fulfiller");
    assert!(caps.pricing_models.is_empty() && caps.native_format.is_none());
    assert_eq!(caps.activity_api, Support::Unsupported);
    assert_eq!(caps.changes, Support::Unsupported);
    for plan in ["unknown", "stakeholder", "enterprise"] {
        assert!(app.recommended_policy_for(plan).is_err());
    }
    for action in [Action::Unassign, Action::RemoveAccess, Action::Deactivate] {
        policy.licenses.get_mut("seat").unwrap().inactive = action;
        assert!(scope.validate_policy(&policy).is_err());
    }
    let path = "seatwise.d/helpdesk.toml";
    let legacy = "version=1\napplication='servicenow'\nworkspace='support'\n\
                  policy.licenses.seat.inactive='unassign'";
    assert!(workspace(&[(path, legacy)]).is_err());
    let profile = "version=1\napplication='servicenow'\nworkspace='support'\naccount='desk42'\n\
                   policy.plan='itsm-fulfiller'\npolicy.signals=['last_login','last_fulfiller_work']\n\
                   policy.licenses.seat.inactive='review'\n";
    assert!(workspace(&[(path, profile)]).is_ok());
    for terms in [
        "model='per_assignment'",
        "model='prepaid'\ntiers.seat.purchased=7",
    ] {
        let priced =
            format!("{profile}[contract]\ncurrency='USD'\n{terms}\ntiers.seat.monthly_cents=1000");
        assert!(workspace(&[(path, &priced)]).is_err_and(|e| e.contains("ServiceNow Fulfiller")));
    }
}

#[test]
fn itsm_requires_one_refreshed_population_with_verified_rights_and_duties() {
    use seatwise::apps::{collector::Scope, find};
    let scope = Scope {
        application: "servicenow",
        workspace: "helpdesk",
        account: Some("desk42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let csv = documented_block("### ServiceNow ITSM Fulfiller Users", "```csv");
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("itsm-fulfiller")
        .unwrap();
    let audit = |s: &str| scope.evaluate(s.as_bytes(), &policy, day, None);
    assert!(audit(&csv.replace("fulfiller-admin,", "fulfiller,")).is_ok());
    for (from, to) in [
        ("desk42", "other"),
        ("2025-01-01", ""),
        ("aaaaaaa1,", "aaaaaaa2,"),
        ("aaaaaaa1,", "aaaaaaA1,"),
        (
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1",
            "00000000000000000000000000000000",
        ),
        ("2026-12-20,itsm", "2026-12-19,itsm"),
        (",itsm-fulfiller,", ",business-stakeholder,"),
        (",active,", ",disabled,"),
        (",fulfiller,", ",requester,"),
        (",group,", ",other,"),
        (",group,true,", ",group,false,"),
        (",group,true,true,", ",group,true,false,"),
        (",group,true,true,false,", ",group,true,true,true,"),
        (
            ",group,true,true,false,true,",
            ",group,true,true,false,false,",
        ),
        ("true,desk42,", "false,desk42,"),
        (
            "true,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2",
            "false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2",
        ),
        ("false,false,7,5,", "true,false,7,5,"),
        (",7,5,", ",7,6,"),
        ("last_fulfiller_work", "ticket_contents"),
    ] {
        assert!(audit(&csv.replacen(from, to, 1)).is_err(), "{from} -> {to}");
    }
    assert!(audit(&csv.replace(",7,5,", ",6,5,")).is_err());
    assert!(audit(&csv.replace(",7,5,", ",7,0,")).is_err());
    let roster = csv
        .lines()
        .map(|line| line.rsplitn(3, ',').last().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let pending = roster.replacen(",group,true,", ",group,false,", 1);
    for (template, import) in [Scope::template, Scope::bound_template]
        .into_iter()
        .zip([Scope::import, Scope::import_bound])
    {
        let blank = template(&scope, &policy, roster.as_bytes(), day, 120).unwrap();
        assert!(import(&scope, &policy, roster.as_bytes(), &blank, day, 120).is_ok());
        assert!(import(&scope, &policy, pending.as_bytes(), &blank, day, 120).is_err());
    }
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn recruiter_reviews_searcher_work_not_visits_or_unsettled_reports() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("linkedin-recruiter").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "recruiting",
        account: Some("hiring42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let roster = documented_block("### LinkedIn Recruiter Searchers", "```csv");
    let audit = |csv: &str, policy: &_| scope.evaluate(csv.as_bytes(), policy, day, None);
    let mut policy = app.recommended_policy_for("recruiter").unwrap();
    let caps = app.capabilities("recruiter");
    assert!(caps.pricing_models.is_empty() && caps.native_format.is_none());
    assert_eq!(caps.changes, Support::Unsupported);
    assert_eq!(caps.activity_api, Support::Unsupported);
    assert_eq!(
        audit(roster, &policy).unwrap()[3].classification,
        Classification::InsufficientEvidence
    );
    policy.coverage_days = Some(120);
    let rows = audit(roster, &policy).unwrap();
    assert!(rows[..3].iter().all(|r| r.outcome == Outcome::Keep));
    assert!(rows[3..].iter().all(|r| r.outcome == Outcome::Review));
    assert_eq!(rows[3].classification, Classification::Inactive);
    assert!(rows[3].reason.contains("projects"));
    assert!(rows[4].reason.contains("visits alone"));
    assert!(rows[5].reason.contains("48-hour"));
    assert!(
        rows[4..]
            .iter()
            .all(|r| r.classification == Classification::InsufficientEvidence)
    );
    let late = roster.replace("true,2026-12-20,2026-09-02", "true,2026-12-19,2026-09-02");
    assert!(
        audit(&late, &policy).unwrap()[3]
            .reason
            .contains("coverage")
    );
    policy.signal_days.insert("last_searcher_work".into(), 120);
    let extended = audit(roster, &policy).unwrap();
    assert_eq!(extended[3].outcome, Outcome::Keep);
    assert_eq!(extended[5].outcome, Outcome::Review);
    for action in [Action::Unassign, Action::RemoveAccess, Action::Deactivate] {
        policy.licenses.get_mut("seat").unwrap().inactive = action;
        assert!(scope.validate_policy(&policy).is_err());
    }
    for plan in ["unknown", "lite", "recruiter-plus"] {
        assert!(app.recommended_policy_for(plan).is_err());
    }
    let profile = "version=1\napplication='linkedin-recruiter'\nworkspace='recruiting'\n\
        account='hiring42'\npolicy.plan='recruiter'\npolicy.licenses.seat.inactive='review'\n\
        policy.signals=['last_recruiter_visit','last_searcher_work']\n";
    let path = "seatwise.d/recruiting.toml";
    assert!(workspace(&[(path, profile)]).is_ok());
    for terms in [
        "model='per_assignment'",
        "model='prepaid'\ntiers.seat.purchased=10",
    ] {
        let priced =
            format!("{profile}[contract]\ncurrency='USD'\n{terms}\ntiers.seat.monthly_cents=1000");
        assert!(
            workspace(&[(path, &priced)])
                .is_err_and(|e| e.contains("Recruiter Searcher assignments"))
        );
    }
    let legacy = "version=1\napplication='linkedin-recruiter'\nworkspace='recruiting'\n\
        policy.licenses.seat.inactive='unassign'";
    assert!(workspace(&[(path, legacy)]).is_err());
}

#[test]
fn recruiter_limits_inventory_to_one_complete_protected_searcher_population() {
    use seatwise::apps::{collector::Scope, find};
    let scope = Scope {
        application: "linkedin-recruiter",
        workspace: "recruiting",
        account: Some("hiring42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let roster = documented_block("### LinkedIn Recruiter Searchers", "```csv");
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("recruiter")
        .unwrap();
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    assert!(audit(&roster.replace(",creator-admin,", ",creator,")).is_ok());
    for bad in [
        roster.replacen("hiring42", "other42", 1),
        roster.replacen("2025-01-01", "", 1),
        roster.replace(",r4,", ",r3,"),
        roster.replace(",2026-12-20,recruiter,", ",2026-12-19,recruiter,"),
        roster.replace(",recruiter,", ",lite,"),
        roster.replacen(",active,", ",parked,", 1),
        roster.replacen(",active,", ",invited,", 1),
        roster.replacen(",creator,", ",collaborator,", 1),
        roster.replace(",recruiter-searcher,", ",pipeline-searcher,"),
        roster.replacen("searcher,false,", "searcher,true,", 1),
        roster.replace(",creator,", ",creator-admin,"),
        roster.replace("true,hiring42,r2", "false,hiring42,r2"),
        roster.replace("false,false,false,false,7", "false,true,false,false,7"),
        roster.replace("false,false,false,false,7", "false,false,true,false,7"),
        roster.replace(",7,10,", ",7,6,"),
        roster.replace(",7,10,", ",8,10,"),
        roster.replacen(",7,10,", ",7,11,", 1),
        roster.replace("last_searcher_work", "candidate_notes"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
    let trusted = roster
        .lines()
        .map(|line| line.rsplitn(3, ',').last().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let parked = trusted.replacen(",active,", ",parked,", 1);
    for (template, import) in [Scope::template, Scope::bound_template]
        .into_iter()
        .zip([Scope::import, Scope::import_bound])
    {
        let blank = template(&scope, &policy, trusted.as_bytes(), day, 120).unwrap();
        assert!(import(&scope, &policy, trusted.as_bytes(), &blank, day, 120).is_ok());
        assert!(import(&scope, &policy, parked.as_bytes(), &blank, day, 120).is_err());
    }
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn lastpass_separates_reservations_from_available_licenses_and_reviews_only_human_use() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("lastpass").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "staff",
        account: Some("company42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let roster = documented_block("### LastPass company licenses", "```csv");
    for plan in ["teams", "business", "business-max"] {
        let edition = roster.replace(",business,", &format!(",{plan},"));
        let mut policy = app.recommended_policy_for(plan).unwrap();
        let caps = app.capabilities(plan);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(caps.changes, Support::Unsupported);
        let evaluate =
            |csv: &str, policy: &_| scope.evaluate_inventory(csv.as_bytes(), policy, day, None);
        let incomplete = evaluate(&edition, &policy).unwrap();
        assert_eq!(
            incomplete.rows[4].classification,
            Classification::InsufficientEvidence
        );
        policy.coverage_days = Some(120);
        let result = evaluate(&edition, &policy).unwrap();
        let counts = result.lastpass.unwrap();
        assert_eq!(
            (
                counts.enrolled,
                counts.reserved,
                counts.consumed,
                counts.available,
                counts.purchased
            ),
            (7, 2, 9, 3, 12)
        );
        let rows = result.rows;
        assert!(rows[..4].iter().all(|r| r.outcome == Outcome::Keep));
        assert!(rows[4..].iter().all(|r| r.outcome == Outcome::Review));
        assert_eq!(rows[4].classification, Classification::Inactive);
        assert!(rows[4].reason.contains("recovery"));
        assert!(rows[5].reason.contains("login alone"));
        assert!(rows[6].reason.contains("offline use"));
        for n in [50, 51] {
            let adjusted = edition.replace(",9,3,12,", &format!(",9,{},{n},", n - 9));
            assert_eq!(
                evaluate(&adjusted, &policy).is_ok(),
                plan != "teams" || n <= 50
            );
        }
        for action in [Action::Unassign, Action::Deactivate, Action::Suspend] {
            policy.licenses.get_mut("seat").unwrap().inactive = action;
            assert!(scope.validate_policy(&policy).is_err());
        }
    }
    assert!(app.recommended_policy_for("unknown").is_err());
    let legacy = "version=1\napplication='lastpass'\nworkspace='staff'\n\
                  policy.licenses.seat.inactive='unassign'";
    assert!(workspace(&[("seatwise.d/staff.toml", legacy)]).is_err());
    let priced = "version=1\napplication='lastpass'\nworkspace='staff'\naccount='company42'\n\
                  policy.plan='business'\npolicy.signals=['last_login','last_vault_use']\n\
                  policy.licenses.seat.inactive='review'\n[contract]\ncurrency='USD'\n\
                  model='per_assignment'\ntiers.seat.monthly_cents=500";
    assert!(
        workspace(&[(
            "seatwise.d/staff.toml",
            priced.split("[contract]").next().unwrap()
        )])
        .is_ok()
    );
    assert!(workspace(&[("seatwise.d/staff.toml", priced)]).is_err());
}

#[test]
fn lastpass_requires_a_complete_protected_company_roster_and_matching_totals() {
    use seatwise::apps::{collector::Scope, evidence::Classification, find};
    let scope = Scope {
        application: "lastpass",
        workspace: "staff",
        account: Some("company42"),
    };
    let day = jiff::civil::date(2026, 12, 20);
    let roster = documented_block("### LastPass company licenses", "```csv");
    let mut policy = find("lastpass")
        .unwrap()
        .recommended_policy_for("business")
        .unwrap();
    policy.coverage_days = Some(120);
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    for bad in [
        roster.replace("p5,", "p4,"),
        roster.replace(",admin,", ",user,"),
        roster.replace(",active,", ",invited,"),
        roster.replace("true,company42,p3", "false,company42,p3"),
        roster.replace("user,false,false,false", "user,false,true,false"),
        roster.replace("user,false,false,false", "user,true,false,false"),
        roster.replace(
            "service,true,false,false,7,2,9,3,12,true,2026-12-20,,",
            "service,true,false,false,7,2,9,3,12,true,2026-12-20,2026-12-11,",
        ),
        roster.replace(",7,2,9,", ",7,0,9,"),
        roster.replace(",7,2,9,", ",6,3,9,"),
        roster.replace(",9,3,12,", ",9,5,12,"),
        roster.replacen(",9,3,12,", ",9,4,13,", 1),
        roster.replace(",2026-12-20,business,", ",2026-12-19,business,"),
        roster.replace(",business,", ",teams,"),
        roster.replace("last_vault_use", "vault_contents"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
    for gap in [
        roster.replace("2026-09-02", ""),
        roster.replace("2026-12-20,2026-09-01", "2026-12-19,2026-09-01"),
    ] {
        assert_eq!(
            audit(&gap).unwrap()[4].classification,
            Classification::InsufficientEvidence
        );
    }
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn semrush_distinguishes_the_included_owner_extra_slots_and_human_work() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("semrush").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "marketing",
        account: Some("market42"),
    };
    let roster = documented_block("### Semrush One seats", "```csv");
    let day = jiff::civil::date(2026, 12, 20);
    let mut policy = app.recommended_policy_for("one-pro-plus").unwrap();
    policy.coverage_days = Some(120);
    let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, day, None);
    let rows = audit(roster).unwrap();
    assert!(rows[..3].iter().all(|row| row.outcome == Outcome::Keep));
    assert!(rows[3..].iter().all(|row| row.outcome == Outcome::Review));
    assert_eq!(rows[3].classification, Classification::Inactive);
    assert!(rows[4].reason.contains("login alone"));
    assert!(rows[5].reason.contains("separately licensed"));
    for csv in [
        roster.replace("2026-09-02", ""),
        roster.replace("false,2026-12-20,2026-09-01", "false,2026-12-19,2026-09-01"),
    ] {
        assert_eq!(
            audit(&csv).unwrap()[3].classification,
            Classification::InsufficientEvidence
        );
    }
    for bad in [
        roster.replace(",owner,", ",admin,"),
        roster.replace(",admin,", ",owner,"),
        roster.replace("true,market42,u1", "false,market42,u1"),
        roster.replace("user,false,false", "user,true,false"),
        roster.replace(",u3,", ",u1,"),
        roster.replace(",6,7,6,0,", ",5,7,6,0,"),
        roster.replace(",6,7,6,0,", ",6,7,7,0,"),
        roster.replace(",6,7,6,0,", ",6,5,4,0,"),
        roster.replacen(",6,7,6,0,", ",6,8,7,0,", 1),
        roster.replace(",6,7,6,0,", ",6,7,6,1,"),
        roster.replace(",6,0,true,", ",6,0,,"),
        roster.replace("one-pro-plus", "one-advanced"),
        roster.replace("2026-12-20,one-", "2026-12-19,one-"),
        roster.replace("false,6,7,6,0", "true,6,7,6,0"),
    ] {
        assert!(audit(&bad).is_err(), "{bad}");
    }
    for plan in ["one-starter", "one-pro-plus", "one-advanced"] {
        let capabilities = app.capabilities(plan);
        assert!(capabilities.pricing_models.is_empty());
        assert_eq!(capabilities.changes, Support::Unsupported);
        let mut p = app.recommended_policy_for(plan).unwrap();
        let csv = roster.replace("one-pro-plus", plan);
        let rows = scope.evaluate(csv.as_bytes(), &p, day, None).unwrap();
        assert_ne!(rows[3].classification, Classification::Inactive);
        p.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&p).is_err());
    }
    assert!(app.recommended_policy_for("pro").is_err());
    policy.signals.pop();
    assert!(scope.validate_policy(&policy).is_err());
}

#[test]
fn mailchimp_checks_direct_seats_against_the_marketing_plan_and_protects_integrations() {
    use seatwise::apps::{
        Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("mailchimp").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "marketing",
        account: Some("sample123"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let audit = |plan: &str, csv: &str| {
        let mut policy = app.recommended_policy_for(plan)?;
        policy.coverage_days = Some(120);
        scope.evaluate(csv.as_bytes(), &policy, date, None)
    };
    let seats = |plan: &str, roles: &[&str]| {
        let mut csv = String::from(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,access_type,integration_owner,active_seats,pending_invites,product_scope,last_account_work\n",
        );
        for (i, role) in roles.iter().enumerate() {
            let protected = matches!(*role, "owner" | "admin" | "manager");
            csv.push_str(&format!(
                "u{i}@example.com,seat,2025-01-01,{protected},sample123,user{i},active,{role},direct,false,{},0,{plan},2026-09-01\n",
                roles.len()
            ));
        }
        csv
    };
    for (plan, limit) in [
        ("free", 1),
        ("essentials", 3),
        ("standard", 5),
        ("premium", 6),
    ] {
        let mut roles = vec!["admin"; limit];
        roles[0] = "owner";
        let rows = audit(plan, &seats(plan, &roles)).unwrap();
        assert!(rows.iter().all(|r| r.outcome == Outcome::Keep));
        roles.push("admin");
        assert_eq!(audit(plan, &seats(plan, &roles)).is_ok(), plan == "premium");
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.licenses.get_mut("seat").unwrap().inactive = Action::RemoveAccess;
        assert!(scope.validate_policy(&policy).is_err());
    }
    for plan in ["unknown", "legacy", "pay-as-you-go"] {
        assert!(app.recommended_policy_for(plan).is_err());
        assert_eq!(app.capabilities(plan).changes, Support::Unsupported);
        assert!(app.capabilities(plan).pricing_models.is_empty());
    }
    let standard = seats("standard", &["owner", "author", "viewer"]);
    let rows = audit("standard", &standard).unwrap();
    assert_eq!(rows[1].classification, Classification::Inactive);
    assert_eq!(rows[1].outcome, Outcome::Review);
    let recent = standard.replace("2026-09-01", "2026-12-19");
    assert_eq!(
        audit("standard", &recent).unwrap()[2].outcome,
        Outcome::Keep
    );
    let blank = standard.replace("2026-09-01", "");
    assert_eq!(
        audit("standard", &blank).unwrap()[2].classification,
        Classification::InsufficientEvidence
    );
    for bad in [
        standard.replace(",direct,", ",agency,"),
        standard.replace(",direct,false,", ",direct,true,"),
        standard.replace(",direct,false,", ",direct,,"),
        standard.replace("3,0,", "3,1,"),
        standard.replace("3,0,", "4,0,"),
        standard.replace("user2", "user1"),
        standard.replace(",owner,", ",admin,"),
        seats("standard", &["owner", "owner"]),
        seats("standard", &["owner", "manager"]),
        standard.replace("last_account_work", "last_login"),
        standard.replace(",standard,", ",premium,"),
    ] {
        assert!(audit("standard", &bad).is_err(), "{bad}");
    }
    assert!(audit("essentials", &seats("essentials", &["owner", "author"])).is_err());
    let premium = seats("premium", &["owner", "manager"]);
    assert_eq!(
        audit("premium", &premium).unwrap()[1].outcome,
        Outcome::Keep
    );
    assert!(
        audit(
            "premium",
            &premium.replace("true,sample123,user1", "false,sample123,user1")
        )
        .is_err()
    );
}

#[test]
fn intercom_reviews_only_accepted_full_assignments_with_independent_work() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("intercom").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "support",
        account: Some("sample123"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    for plan in ["unknown", "trial", "legacy"] {
        assert!(app.recommended_policy_for(plan).is_err());
        let caps = app.capabilities(plan);
        assert!(caps.native_format.is_none() && caps.pricing_models.is_empty());
        assert_eq!(caps.changes, Support::Unsupported);
    }
    for (plan, counts) in [
        ("essential", "0,0,3"),
        ("advanced", "1,20,4"),
        ("expert", "51,55,54"),
    ] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,lite_seats,lite_limit,team_members,product_scope\n\
            jo@example.com,seat,2025-01-01,true,sample123,101,active,owner,full,3,{counts},{plan}\n\
            lee@example.com,seat,2025-01-01,true,sample123,102,active,owner,full,3,{counts},{plan}\n\
            pat@example.com,seat,2025-01-01,false,sample123,103,active,member,full,3,{counts},{plan}\n"
        );
        assert!(
            Scope {
                account: None,
                ..scope
            }
            .validate_policy(&policy)
            .is_err()
        );
        let native = scope
            .sources(&policy)
            .unwrap()
            .into_iter()
            .find(|s| s.kind == SourceKind::Native(NativeReport::Intercom))
            .unwrap();
        assert_eq!(native.supplied, ["last_login"]);
        assert_eq!(native.roster_activity, ["last_full_work"]);
        let template = String::from_utf8(
            scope
                .template(&policy, roster.as_bytes(), date, 120)
                .unwrap(),
        )
        .unwrap();
        let activity = template.replace(",seat,,", ",seat,2026-12-10,2026-09-01");
        let joined = String::from_utf8(
            scope
                .import(&policy, roster.as_bytes(), activity.as_bytes(), date, 120)
                .unwrap(),
        )
        .unwrap();
        let audit = |csv: &str| scope.evaluate(csv.as_bytes(), &policy, date, None);
        let rows = audit(&joined).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[2].outcome, Outcome::Review);
        assert!(rows[2].reason.contains("login alone"));
        assert_eq!(
            audit(&joined.replace("2026-09-01", "")).unwrap()[2].classification,
            Classification::InsufficientEvidence
        );
        assert_eq!(
            audit(&joined.replace("2026-09-01", "2026-12-11")).unwrap()[2].outcome,
            Outcome::Keep
        );
        assert_eq!(
            audit(&joined.replace("2026-12-10", "2026-09-10")).unwrap()[2].classification,
            Classification::Inactive
        );
        for bad in [
            joined.lines().take(3).collect::<Vec<_>>().join("\n"),
            joined.replace("103,active", "101,active"),
            joined.replace("103,active", "0103,active"),
            joined.replace(",member,", ",admin,"),
            joined.replace(",member,", ",service,"),
            joined.replace(",true,", ",false,"),
            joined.replace(",active,", ",invited,"),
            joined.replace(",full,", ",lite,"),
            joined.replace(counts, "1,0,4"),
            joined.replace(counts, "1,20,3"),
            joined.replacen(counts, "0,17,3", 1),
            joined.replace(&format!(",{plan},signals-v1"), ",legacy,signals-v1"),
        ] {
            assert!(audit(&bad).is_err(), "{bad}");
        }
        if plan == "essential" {
            assert!(audit(&joined.replace(counts, "1,20,4")).is_err());
        }
        policy.licenses.get_mut("seat").unwrap().inactive = Action::RemoveAccess;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

#[test]
fn github_license_inventory_supplies_no_activity_or_permission_to_change_access() {
    use seatwise::apps::{
        ActivityHistory, NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("github").unwrap();
    let format = NativeReport::GithubLicenses;
    let scope = Scope {
        application: app.id,
        workspace: "code",
        account: Some("sample-cloud"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    assert!(app.capabilities("unknown").native_format.is_none());
    for (plan, role) in [
        ("cloud-personal", "Outside collaborator"),
        ("cloud-managed", "Repository collaborator"),
    ] {
        let caps = app.capabilities(plan);
        assert_eq!(caps.inventory, Support::Supported);
        assert_eq!(caps.activity_import, Support::Unsupported);
        assert_eq!(caps.changes, Support::Unsupported);
        assert!(caps.pricing_models.is_empty());
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let sources = scope.sources(&policy).unwrap();
        let native = sources
            .iter()
            .find(|s| s.kind == SourceKind::Native(format))
            .unwrap();
        assert!(native.supplied.is_empty());
        assert_eq!(native.roster_activity, ["last_enterprise_activity"]);
        assert_eq!(native.history, ActivityHistory::OperatorDefined);
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,collaborator_seats,pending_invites,product_scope,github_login,last_enterprise_activity\n\
             jo@example.com,seat,2025-01-01,false,sample-cloud,101,active,collaborator,2,1,0,{plan},sample-jo,\n\
             lee@example.com,seat,2025-01-01,false,sample-cloud,102,active,member,2,1,0,{plan},sample-lee,2026-08-01\n"
        );
        let report = format!(
            "GitHub com login,GitHub com verified domain emails,GitHub com member roles,GitHub com enterprise roles,GitHub com user,License type,Total user accounts,GitHub com orgs with pending invites,Enterprise server user,Enterprise server user ids,Visual studio subscription user,Ghe license active\n\
             sample-lee,LEE@example.com,\"org:Member,second:Member\",Member,true,Enterprise,1,,false,,false,false\n\
             SAMPLE-JO,jo@example.com,org/repo:Collaborator,{role},true,Enterprise,1,,false,,false,false\n"
        );
        let import = |input: &str, file: &str, days| {
            format.import(
                scope,
                &policy,
                input.as_bytes(),
                file.as_bytes(),
                date,
                days,
            )
        };
        let csv = String::from_utf8(import(&roster, &report, 120).unwrap()).unwrap();
        let collector = roster
            .lines()
            .map(|row| row.rsplit_once(',').unwrap().0)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            scope
                .template(&policy, collector.as_bytes(), date, 120)
                .is_err()
        );
        let without_logins = collector
            .lines()
            .map(|row| row.rsplit_once(',').unwrap().0)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            scope
                .template(&policy, without_logins.as_bytes(), date, 120)
                .is_ok()
        );
        assert!(
            !csv.contains("sample-jo")
                && !csv.contains("github_login")
                && !csv.contains("org/repo")
        );
        let findings = scope.evaluate(csv.as_bytes(), &policy, date, None).unwrap();
        assert_eq!(
            findings[0].classification,
            Classification::InsufficientEvidence
        );
        assert_eq!(findings[1].classification, Classification::Inactive);
        assert!(findings.iter().all(|row| row.outcome == Outcome::Review));
        assert!(import(&roster, &report, 89).is_err());
        for invalid in [
            report.replace("org:Member", "org:Owner"),
            report.replace("second:Member", "ORG:Member"),
            report.replace("SAMPLE-JO", "SAMPLE-LEE"),
            report.replace("LEE@example.com", "jo@example.com"),
            report.replace("Enterprise,1,,", "Enterprise,1,invited,"),
            report.replace("false,,false,false", "true,server-id,false,false"),
            report.replace("false,,false,false", "false,,true,false"),
            report.replace("Enterprise,1", "Enterprise,2"),
            report.replace(
                role,
                if plan == "cloud-personal" {
                    "Repository collaborator"
                } else {
                    "Outside collaborator"
                },
            ),
        ] {
            assert!(import(&roster, &invalid, 120).is_err(), "{invalid}");
        }
        for invalid in [
            roster.replace("102", "101"),
            roster.replace(",2,1,0,", ",2,0,0,"),
            roster.replace(",2,1,0,", ",2,1,1,"),
            roster.replace("sample-lee", "sample-jo"),
            roster.replace("last_enterprise_activity", "dormant"),
        ] {
            assert!(import(&invalid, &report, 120).is_err(), "{invalid}");
        }
        for invalid in [
            csv.lines().take(2).collect::<Vec<_>>().join("\n"),
            csv.replace(",2,1,0,", ",2,1,1,"),
            csv.replace(plan, "unknown"),
            csv.replace(",member,", ",owner,"),
        ] {
            assert!(
                scope
                    .evaluate(invalid.as_bytes(), &policy, date, None)
                    .is_err()
            );
        }
        policy.licenses.get_mut("seat").unwrap().inactive = Action::RemoveAccess;
        assert!(scope.evaluate(csv.as_bytes(), &policy, date, None).is_err());
    }
}

#[test]
fn workspace_editions_require_disjoint_native_assignments_even_for_held_seats() {
    use seatwise::apps::{
        NativeReport,
        collector::Scope,
        contracts::Contract,
        find,
        portfolio::{Mapped, audit},
    };
    let day = jiff::civil::date(2026, 12, 20);
    let app = find("google-workspace").unwrap();
    let office = Scope {
        application: app.id,
        workspace: "office",
        account: Some("C123"),
    };
    let field = Scope {
        workspace: "field",
        ..office
    };
    let business = app.recommended_policy_for("business-standard").unwrap();
    let enterprise = app.recommended_policy_for("enterprise-plus").unwrap();
    let import = |scope,
                  policy: &seatwise::apps::evidence::Policy,
                  id: &str,
                  email: &str,
                  protected: bool| {
        let roster = format!(
            "account,user_id,email,license,assigned_on,protected,licenses_assigned,last_active\n\
             C123,{id},{email},{},2025-01-01,{protected},1,\n",
            policy.plan
        );
        let report = serde_json::json!({
            "customer_id":"C123", "as_of":"2026-12-20",
            "pages":[{"items":[{"productId":"Google-Apps",
                "skuId":app.capabilities(&policy.plan).native_sku.unwrap(),"userId":email}]}],
            "users":[{"customerId":"C123","id":id,"primaryEmail":email,
                "isAdmin":protected,"isDelegatedAdmin":false,"suspended":false,"archived":false}]
        });
        NativeReport::GoogleWorkspace
            .import(
                scope,
                policy,
                roster.as_bytes(),
                report.to_string().as_bytes(),
                day,
                120,
            )
            .unwrap()
    };
    let first = import(office, &business, "101", "lee@example.com", true);
    let second = import(field, &enterprise, "102", "jo@example.com", false);
    let a = Mapped::new(office, day, &first, &business);
    let mut b = Mapped::new(field, day, &second, &enterprise);
    b.selected = Some(&[]);
    let totals = audit(&[a, b], &[]).unwrap().totals;
    assert_eq!((totals.keeps, totals.reviews, totals.changes), (1, 1, 0));
    for conflicting in [
        import(field, &enterprise, "101", "jo@example.com", false),
        import(field, &enterprise, "102", "LEE@example.com", false),
    ] {
        let other = Mapped {
            inventory: &conflicting,
            ..b
        };
        for inputs in [[a, other], [other, a]] {
            let error = audit(&inputs, &[]).unwrap_err();
            assert!(error.contains("overlapping Workspace") && !error.contains('@'));
        }
    }
    let older = String::from_utf8(second.clone())
        .unwrap()
        .replace("2026-12-20", "2026-12-19");
    let old = Mapped::new(
        field,
        day.yesterday().unwrap(),
        older.as_bytes(),
        &enterprise,
    );
    assert!(audit(&[a, old], &[]).unwrap_err().contains("same UTC"));
    let raw = b"account,user_id,email,license,assigned_on,protected,last_active,last_login\n\
        C123,102,jo@example.com,enterprise-plus,2025-01-01,false,,\n";
    let mapped = Mapped {
        inventory: raw,
        ..b
    };
    assert!(audit(&[mapped], &[]).is_ok());
    for pair in [[a, mapped], [mapped, a]] {
        assert!(audit(&pair, &[]).unwrap_err().contains("native Licensing"));
    }
    let extra: Contract = toml::from_str(
        "currency='USD'\nmodel='per_assignment'\n\
        tiers.enterprise-plus.monthly_cents=2200\ntiers.business-standard.monthly_cents=1200",
    )
    .unwrap();
    assert!(
        audit(
            &[
                a,
                Mapped {
                    contract: Some(&extra),
                    ..b
                }
            ],
            &[]
        )
        .is_err()
    );
}

#[test]
fn workspace_editions_share_one_invoice_and_notice_without_loading_licenses() {
    use seatwise::apps::contracts::invoices::{Snapshot, reconcile, reconcile_history};
    let day = jiff::civil::date(2026, 12, 20);
    let office = "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123a'\n\
        agreement='suite'\ncsv='office.csv'\nas_of='2026-12-20'\n\
        [policy]\nplan='business-standard'\nsignals=['last_login','last_active']\n\
        licenses.business-standard.inactive='review'\ncoverage_days=120\n\
        [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.business-standard.monthly_cents=1200";
    let field = office
        .replace("office", "field")
        .replace("business-standard", "enterprise-plus")
        .replace("1200", "2200");
    let terms = "id='suite'\nmembers=['google-workspace/office','google-workspace/field']\n\
        currency='USD'\nfixed_monthly_cents=300\nrenewal={date='2027-01-19',notice_days=30}";
    let profiles = [
        ("seatwise.d/office.toml", office),
        ("seatwise.d/field.toml", field.as_str()),
        ("seatwise.d/agreements/suite.toml", terms),
    ];
    let saved = workspace(&profiles).unwrap();
    assert!(
        saved
            .sources("office")
            .unwrap()
            .iter()
            .any(|s| s.kind == seatwise::apps::SourceKind::Api)
    );
    for row in saved.collection_plan().unwrap().profiles.values() {
        assert_eq!(row.required_import, Some("google-workspace"));
        assert_eq!(row.formats, ["google-workspace"]);
        assert!(row.api_signal.is_none() && row.shared_invoice && row.renewal);
        assert_eq!(row.google_licenses_limit, Some(1_000));
    }
    for row in saved
        .collection_calendar(day, None)
        .unwrap()
        .profiles
        .values()
    {
        let today = &row.dates["2026-12-20"];
        assert!(today.api_signal.is_none() && today.inventory_reader.is_none());
        assert_eq!(today.google_licenses_limit, Some(1_000));
        let yesterday = &row.dates["2026-12-19"];
        assert_eq!(yesterday.formats, ["google-workspace"]);
        assert!(yesterday.google_licenses_limit.is_none());
    }
    let (_, pin) = saved.collector_spec("office").unwrap();
    let pinned = office.replace(
        "[policy]",
        &format!("[policy]\ncollector_spec_sha256='{pin}'"),
    );
    let incompatible = workspace(&[(profiles[0].0, &pinned), profiles[1], profiles[2]]).unwrap();
    assert!(incompatible.collection_plan().is_err());
    let dates = saved.renewals(day, Some(0)).unwrap();
    assert_eq!((dates.profiles, dates.notices.len()), (2, 1));
    let register = saved.contract_register().unwrap();
    assert_eq!((register.profiles.len(), register.contracts), (2, 1));
    assert_eq!(
        register.agreements["suite"].notice_deadline.as_deref(),
        Some("2026-12-20")
    );
    assert!(saved.audit(day).is_err());
    let invoice = b"application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
        agreement,suite,2026-11,USD,3900,3700,true\n";
    let mut scope = saved.billing_scope().unwrap();
    let window = "2026-11"..="2026-11";
    let snapshot = Snapshot::capture(&scope, day, window.clone()).unwrap();
    let history = reconcile_history(&[snapshot], &invoice[..], day, window).unwrap();
    let usd = &history.months["2026-11"]["USD"];
    assert_eq!((usd.configured, usd.confirmed), (1, 1));
    assert_eq!(usd.amounts.as_ref().unwrap().realized_savings_cents, 200);
    for plan in ["business-standard", "custom"] {
        scope[0].plan = plan.to_owned();
        assert!(reconcile(&scope, &invoice[..], day, None).is_err());
    }
    for invalid in [
        field.replace("C123a", "C123A"),
        field.replace("enterprise-plus", "business-standard"),
        field.replace("enterprise-plus", "custom"),
        field.replace("inactive='review'", "inactive='unassign'"),
        field.replace("tiers.enterprise-plus", "tiers.different"),
    ] {
        assert!(workspace(&[profiles[0], (profiles[1].0, &invalid), profiles[2]]).is_err());
    }
    let first = "account,user_id,email,license,assigned_on,protected,licenses_assigned,last_active,seatwise_app,seatwise_workspace,seatwise_as_of,seatwise_period,last_login\n\
        C123a,101,lee@example.com,business-standard,2025-01-01,true,1,,google-workspace,office,2026-12-20,120,\n";
    let second = first
        .replace("office", "field")
        .replace("business-standard", "enterprise-plus")
        .replace("101,lee", "102,jo");
    let saved = workspace(&[
        profiles[0],
        profiles[1],
        profiles[2],
        ("office.csv", first),
        ("field.csv", &second),
    ])
    .unwrap();
    let totals = saved.preview(day, &[]).unwrap().totals;
    assert_eq!(totals.currencies["USD"].current_monthly_cents, 3700);
    assert_eq!(totals.changes, 0);
}

fn workspace_events() -> (&'static str, &'static str, serde_json::Value) {
    let (roster, licenses) = documented_evidence("### Google Workspace editions");
    let extra = documented_block("#### Add Google Workspace service events", "```json");
    let mut report: serde_json::Value = serde_json::from_str(licenses).unwrap();
    let mut extra: serde_json::Value = serde_json::from_str(extra).unwrap();
    report["service_events"] = extra["service_events"].take();
    (roster, licenses, report)
}

#[test]
fn workspace_service_events_are_positive_only_and_use_the_current_service_window() {
    use seatwise::apps::{
        ConnectorInput, NativeReport, SourceKind,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let (roster, licenses, report) = workspace_events();
    let profile = "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
        [policy]\nplan='business-standard'\nsignals=['last_login','last_active']\n\
        licenses.business-standard.inactive='review'\ncoverage_days=120";
    let host = workspace(&[("seatwise.d/office.toml", profile)]).unwrap();
    let kind = SourceKind::Native(NativeReport::GoogleWorkspace);
    let day = jiff::civil::date(2026, 12, 20);
    let import = |csv: &str, json: &str| {
        host.import_report("office", kind, csv.as_bytes(), json.as_bytes(), day, 120)
    };
    let scope = Scope {
        application: "google-workspace",
        workspace: "office",
        account: Some("C123"),
    };
    let mut policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("business-standard")
        .unwrap();
    policy.coverage_days = Some(120);
    let joined = import(roster, &report.to_string()).unwrap();
    let rows = scope.evaluate(&joined[..], &policy, day, None).unwrap();
    assert!(rows.iter().all(|r| r.outcome == Outcome::Keep));
    for (row, column, date) in [
        (0, "last_meet_call", 19),
        (1, "last_gmail_reply", 17),
        (2, "last_drive_work", 16),
    ] {
        let signal = &rows[row].observations[2];
        assert_eq!(signal.column, column);
        assert_eq!(signal.last, Some(jiff::civil::date(2026, 12, date)));
        assert_eq!(signal.recent, Some(true));
    }
    assert_eq!(rows[3].reason, "protected assignment");
    let mut reversed = report.clone();
    reversed["service_events"].as_array_mut().unwrap().reverse();
    reversed["service_events"][0]["events"][0]["parameters"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let compare = |other: &serde_json::Value| {
        host.compare_connector(
            "office",
            ConnectorInput::Report { kind, period: 120 },
            roster.as_bytes(),
            report.to_string().as_bytes(),
            other.to_string().as_bytes(),
            day,
        )
        .unwrap()
    };
    assert!(compare(&reversed).matches());
    reversed["service_events"][0]["id"]["time"] = "2026-12-18T01:00:00Z".into();
    assert_eq!(compare(&reversed).json()["changed_assignments"], 1);

    let unknown = roster.replace("2026-08-05", "");
    let missing = import(&unknown, licenses).unwrap();
    let audit = |csv: &[u8], policy: &seatwise::apps::evidence::Policy| {
        scope.evaluate(csv, policy, day, None).unwrap()
    };
    let mut empty = report.clone();
    empty["service_events"] = serde_json::json!([]);
    assert_eq!(
        audit(&import(&unknown, &empty.to_string()).unwrap(), &policy)[1].classification,
        Classification::InsufficientEvidence
    );
    let mut duplicate = report.clone();
    let mut earlier = report["service_events"][0].clone();
    earlier["id"]["time"] = "2026-12-14T08:00:00Z".into();
    duplicate["service_events"]
        .as_array_mut()
        .unwrap()
        .push(earlier);
    assert_eq!(import(roster, &duplicate.to_string()).unwrap(), joined);
    duplicate["service_events"][3]["id"]["time"] = "1797494400".into();
    assert!(import(roster, &duplicate.to_string()).is_err());
    assert_eq!(
        audit(&missing, &policy)[1].classification,
        Classification::InsufficientEvidence
    );
    let mut older = report.clone();
    older["service_events"][0]["id"]["time"] = "2026-09-21T10:00:00Z".into();
    let saved = import(&unknown, &older.to_string()).unwrap();
    let stale = audit(&saved, &policy);
    assert_eq!(
        stale[1].classification,
        Classification::InsufficientEvidence
    );
    assert_eq!(stale[1].observations[2].recent, Some(false));
    policy.signal_days.insert("last_active".into(), 91);
    assert_eq!(audit(&saved, &policy)[1].outcome, Outcome::Keep);
    let original = String::from_utf8(saved).unwrap();
    for date in ["2026-08-01", "2026-12-21", "bad"] {
        assert!(
            scope
                .evaluate(
                    original.replace("2026-09-21", date).as_bytes(),
                    &policy,
                    day,
                    None
                )
                .is_err()
        );
    }
    assert!(
        scope
            .evaluate(
                original
                    .replace("last_drive_work", "last_drive_view")
                    .as_bytes(),
                &policy,
                day,
                None
            )
            .is_err()
    );
    let absent_login = report
        .to_string()
        .replace("2026-08-02T00:00:00Z", "1970-01-01T00:00:00Z");
    assert_eq!(
        audit(&import(&unknown, &absent_login).unwrap(), &policy)[1].outcome,
        Outcome::Review
    );
    let epoch = report
        .to_string()
        .replace("2026-12-17T08:00:00Z", "1797494400");
    assert_eq!(import(roster, &epoch).unwrap(), joined);

    policy.assigned = "last_gmail_reply".into();
    let alias = roster.replace("assigned_on", &policy.assigned);
    let legacy = |data: &str| {
        NativeReport::GoogleWorkspace.import(
            scope,
            &policy,
            alias.as_bytes(),
            data.as_bytes(),
            day,
            120,
        )
    };
    let baseline = audit(&legacy(licenses).unwrap(), &policy);
    assert_eq!(baseline[1].classification, Classification::Inactive);
    assert!(legacy(&epoch).is_err());
}

#[test]
fn workspace_rejects_unattributed_or_ambiguous_service_events() {
    use seatwise::apps::{NativeReport, collector::Scope, find};
    use serde_json::json;
    let (roster, _, report) = workspace_events();
    let scope = Scope {
        application: "google-workspace",
        workspace: "office",
        account: Some("C123"),
    };
    let policy = find(scope.application)
        .unwrap()
        .recommended_policy_for("business-standard")
        .unwrap();
    let import = |csv: &str, input: &str| {
        NativeReport::GoogleWorkspace.import(
            scope,
            &policy,
            csv.as_bytes(),
            input.as_bytes(),
            jiff::civil::date(2026, 12, 20),
            120,
        )
    };
    let gmail = &report["service_events"][0];
    for (path, value) in [
        ("/service_events", json!(null)),
        ("/service_events", json!([gmail, gmail])),
        (
            "/service_events/0/actor",
            json!(["102", "jo@example.com", "USER"]),
        ),
        ("/service_events/0/actor/callerType", json!("KEY")),
        ("/service_events/0/actor/profileId", json!("101")),
        ("/service_events/0/actor/email", json!("sam@example.com")),
        ("/service_events/0/id/customerId", json!("C456")),
        ("/service_events/0/id/uniqueQualifier", json!("+71")),
        ("/service_events/0/id/applicationName", json!("drive")),
        ("/service_events/0/id/time", json!("2026-12-17T08:00:60Z")),
        ("/service_events/0/id/time", json!("2026-12-17T08:00Z")),
        ("/service_events/0/id/time", json!("2026-08-01T08:00:00Z")),
        ("/service_events/0/id/time", json!("2026-12-21T00:00:00Z")),
        ("/service_events/0/isAgenticAction", json!(true)),
        (
            "/service_events/0/events/0/parameters/0/messageValue/parameter/0/intValue",
            json!("2"),
        ),
        (
            "/service_events/1/events/0/parameters/0/boolValue",
            json!(false),
        ),
        ("/service_events/1/events/0/name", json!("view")),
        (
            "/service_events/2/events/0/parameters/1/value",
            json!("jo@example.com"),
        ),
        (
            "/service_events/2/events/0/parameters/2/boolValue",
            json!(true),
        ),
        (
            "/service_events/2/events/0/parameters/3/intValue",
            json!("0"),
        ),
        (
            "/service_events/2/events/0/parameters/4/value",
            json!("meet_hardware"),
        ),
        (
            "/service_events/2/events/0/parameters/4",
            json!({"name":"is_external","boolValue":false}),
        ),
    ] {
        let mut bad = report.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(import(roster, &bad.to_string()).is_err(), "{path}");
    }
    let mut other = report.clone();
    other["service_events"][1]["actor"]["applicationInfo"] = json!({"impersonation":true});
    assert!(import(roster, &other.to_string()).is_err());
    let mut failed = report.clone();
    failed["service_events"][1]["events"][0]["status"] = json!({"eventStatus":"FAILED"});
    assert!(import(roster, &failed.to_string()).is_err());
    let report = report.to_string();
    assert!(import(&roster.replace("2025-01-01", "2026-12-18"), &report).is_err());
    assert!(import(&roster.replace("last_active", "last_drive_work"), &report).is_err());
    assert!(
        import(
            roster,
            &report.replace(
                "\"boolValue\":true",
                "\"boolValue\":false,\"boolValue\":true"
            )
        )
        .is_err()
    );
}

#[test]
fn google_workspace_native_import_binds_each_edition_to_the_licensed_directory_population() {
    use seatwise::apps::{
        ActivityHistory, EvidenceDate, NativeReport, SourceKind,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    use serde_json::json;

    let app = find("google-workspace").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "office",
        account: Some("C123"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let format = NativeReport::GoogleWorkspace;
    assert!(app.recommended_policy_for("unknown").is_err());
    assert!(app.capabilities("business").native_format.is_none());
    for (plan, sku) in [
        ("business-starter", "1010020027"),
        ("business-standard", "1010020028"),
        ("business-plus", "1010020025"),
        ("enterprise-starter", "1010020029"),
        ("enterprise-standard", "1010020026"),
        ("enterprise-plus", "1010020020"),
    ] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        policy.signal_days.insert("last_active".into(), 120);
        assert_eq!(app.capabilities(plan).native_sku, Some(sku));
        let native = SourceKind::Native(format);
        let sources = scope.sources(&policy).unwrap();
        assert!(sources.iter().any(|s| s.kind == SourceKind::Api));
        let source = sources.iter().find(|s| s.kind == native).unwrap();
        assert_eq!(source.license, Some(plan));
        assert_eq!(source.supplied, ["last_login"]);
        assert_eq!(source.roster_activity, ["last_active"]);
        assert_eq!(source.date, EvidenceDate::Export);
        assert_eq!(source.history, ActivityHistory::LastSeen);
        assert!(!source.periods.as_ref().unwrap().accepts(119));
        for account in [None, Some("C"), Some("workspace")] {
            let sources = Scope { account, ..scope }.sources(&policy).unwrap();
            assert!(!sources.iter().any(|s| s.kind == native));
        }
        let roster = format!(
            "account,user_id,email,license,assigned_on,protected,licenses_assigned,last_active\n\
             C123,101,lee@example.com,{plan},2025-01-01,false,1,2026-06-01\n"
        );
        let snapshot = json!({
            "customer_id":"C123","as_of":"2026-12-20",
            "pages":[{"items":[{"productId":"Google-Apps","skuId":sku,"userId":"LEE@example.com"}]}],
            "users":[{"customerId":"C123","id":"101","primaryEmail":"lee@example.com",
                "isAdmin":false,"isDelegatedAdmin":false,"suspended":false,"archived":false,
                "lastLoginTime":"2026-01-01T00:30:00+02:00"}]
        });
        let report = serde_json::to_vec(&snapshot).unwrap();
        let joined = format
            .import(scope, &policy, roster.as_bytes(), &report, date, 120)
            .unwrap();
        let findings = scope.evaluate(&joined[..], &policy, date, None).unwrap();
        assert_eq!(
            findings[0].observations[0].last,
            Some(jiff::civil::date(2025, 12, 31))
        );
        assert_eq!(findings[0].classification, Classification::Inactive);
        assert_eq!(findings[0].outcome, Outcome::Review);
        let settings = format!(
            "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
             [policy]\nplan='{plan}'\nsignals=['last_login','last_active']\ncoverage_days=120\n\
             signal_days.last_active=120\nlicenses.{plan}.inactive='review'"
        );
        let host = workspace(&[("seatwise.d/office.toml", &settings)]).unwrap();
        let reader = format!(
            "account,user_id,email,license,assigned_on,protected,licenses_assigned,last_active,seatwise_app,seatwise_as_of,last_login\n\
             C123,101,lee@example.com,{plan},2025-01-01,false,1,2026-06-01,google-workspace,2026-12-20,2025-12-31\n"
        );
        let compare = |native: &[u8], saved: &str| {
            host.compare_native_to_reader(
                "office",
                roster.as_bytes(),
                native,
                saved.as_bytes(),
                date,
                120,
            )
        };
        assert!(compare(&report, &reader).unwrap().matches());
        let drift = reader.replace("false", "true").replace("2025-12-31", "");
        assert_eq!(
            compare(&report, &drift).unwrap().json()["changed_assignments"],
            1
        );
        let mut wrong_sku = snapshot.clone();
        wrong_sku["pages"][0]["items"][0]["skuId"] = json!("wrong");
        assert!(compare(&serde_json::to_vec(&wrong_sku).unwrap(), &reader).is_err());
        let mut with_events = snapshot;
        with_events["service_events"] = json!([]);
        let extra = serde_json::to_vec(&with_events).unwrap();
        assert!(
            format
                .import(scope, &policy, roster.as_bytes(), &extra, date, 120)
                .is_ok()
        );
        assert!(compare(&extra, &reader).is_err());
        let other = if plan == "enterprise-plus" {
            "business-plus"
        } else {
            "enterprise-plus"
        };
        let other_policy = app.recommended_policy_for(other).unwrap();
        assert!(
            scope
                .evaluate(&joined[..], &other_policy, date, None)
                .is_err()
        );
        assert!(
            format
                .import(scope, &policy, &joined, &report, date, 120)
                .is_err()
        );
        policy.licenses.get_mut(plan).unwrap().inactive = Action::Unassign;
        assert!(
            !scope
                .sources(&policy)
                .unwrap()
                .iter()
                .any(|s| s.kind == native)
        );
        assert!(scope.evaluate(&joined[..], &policy, date, None).is_err());
    }
}

#[test]
fn cursor_counts_paid_people_not_roles_and_requires_independent_paid_work() {
    use seatwise::apps::{
        NativeReport, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let app = find("cursor").unwrap();
    let scope = Scope {
        application: "cursor",
        workspace: "engineering",
        account: Some("7011"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let csv = "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,nonpaid_members,nonpaid_admins,team_members,pending_invites,product_scope,last_daily_activity,last_paid_work\n\
        jo@example.com,seat,2025-01-01,true,7011,101,active,admin,premium,2,1,1,3,0,single-human-team,,\n\
        lee@example.com,seat,2025-01-01,false,7011,102,active,member,premium,2,1,1,3,0,single-human-team,2026-09-01,2026-08-30\n";
    for plan in ["unknown", "teams", "free", "pro"] {
        assert!(app.recommended_policy_for(plan).is_err());
        assert!(app.capabilities(plan).native_format.is_none());
    }
    for (plan, tier) in [
        ("teams-legacy", "standard"),
        ("teams-x", "super"),
        ("enterprise", "contract-paid"),
    ] {
        let mut policy = app.recommended_policy_for(plan).unwrap();
        policy.coverage_days = Some(120);
        let caps = app.capabilities(plan);
        assert_eq!(caps.changes, Support::Unsupported);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(
            caps.native_format,
            (plan == "enterprise").then_some(NativeReport::Cursor)
        );
        for account in [None, Some("0"), Some("org")] {
            assert!(Scope { account, ..scope }.validate_policy(&policy).is_err());
        }
        let roster = csv.replace("premium", tier);
        let run = |input: &str| scope.evaluate(input.as_bytes(), &policy, date, None);
        let rows = run(&roster).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[1].outcome, Outcome::Review);
        let active = roster.replace("2026-09-01", "2026-12-10");
        assert!(run(&active).unwrap()[1].reason.contains("alone"));
        assert_eq!(
            run(&active.replace("2026-08-30", "2026-12-11")).unwrap()[1].outcome,
            Outcome::Keep
        );
        assert_eq!(run(csv).is_ok(), plan != "enterprise");
        let unpaid_admin = roster.replace("active,admin", "active,member");
        assert!(run(&unpaid_admin).is_ok());
        assert_eq!(
            run(&roster.replace(",2,1,1,3,", ",2,2,1,4,")).is_ok(),
            plan != "teams-legacy"
        );
        for invalid in [
            unpaid_admin.replace(",2,1,1,3,", ",2,0,0,2,"),
            roster.replace(tier, "free"),
            roster.replace(
                tier,
                if plan == "teams-x" {
                    "standard"
                } else {
                    "ultra"
                },
            ),
            roster.replace("true,7011", "false,7011"),
            roster.replace("active,member", "active,service"),
            roster.replace(",102,", ",user_102,"),
            roster.replace(",102,", ",101,"),
            roster.replace(",2,1,1,3,", ",3,1,1,4,"),
            roster.replace(",2,1,1,3,", ",2,1,2,3,"),
            roster.replace(",2,1,1,3,", ",2,1,1,2,"),
            roster.replacen(",2,1,1,3,", ",2,0,0,2,", 1),
            roster.replace(",0,single-human-team", ",1,single-human-team"),
            roster.replace("single-human-team", "organization"),
        ] {
            assert!(run(&invalid).is_err(), "{invalid}");
        }
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

#[test]
fn postman_counts_people_not_roles_or_support_accounts() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };

    let app = find("postman").unwrap();
    let scope = Scope {
        application: "postman",
        workspace: "api",
        account: Some("7009"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let csv = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,support_users,team_members,pending_invites,product_scope,last_workspace_activity,last_team_work\n\
        jo@example.com,seat,2025-01-01,true,7009,101,active,admin+developer+billing,2,2,4,0,team-members-only,,\n\
        lee@example.com,seat,2025-01-01,false,7009,102,active,developer,2,2,4,0,team-members-only,2026-09-01,2026-08-30\n";
    for plan in ["unknown", "free", "solo", "legacy"] {
        assert!(app.recommended_policy_for(plan).is_err());
    }
    for plan in ["team", "enterprise"] {
        let mut p = app.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(180);
        let caps = app.capabilities(plan);
        assert_eq!(caps.changes, Support::Unsupported);
        assert_eq!(caps.activity_api, Support::Unsupported);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(
            caps.native_format,
            (plan == "enterprise").then_some(NativeReport::Postman)
        );
        for account in [None, Some("0"), Some("name")] {
            assert!(Scope { account, ..scope }.validate_policy(&p).is_err());
        }
        let run = |input: &str| scope.evaluate(input.as_bytes(), &p, date, None);
        let rows = run(csv).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].classification, Classification::Inactive);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert!(
            run(&csv.replace("2026-09-01", "2026-12-09")).unwrap()[1]
                .reason
                .contains("alone")
        );
        assert_eq!(
            run(&csv.replace("2026-08-30", "2026-12-09")).unwrap()[1].outcome,
            Outcome::Keep
        );
        assert_eq!(
            run(&csv.replace("admin+developer+billing", "super-admin")).is_ok(),
            plan == "enterprise"
        );
        for invalid in [
            csv.replace("admin+developer+billing", "admin+billing"),
            csv.replace("admin+developer+billing", "developer+developer"),
            csv.replace("active,developer,", "active,security-manager+developer,"),
            csv.replace("active,developer,", "active,partner,"),
            csv.replace("active,developer,", "invited,developer,"),
            csv.replace("true,7009", "false,7009"),
            csv.replace(",102,", ",101,"),
            csv.replace(",102,", ",u2,"),
            csv.replace(",2,2,4,0,", ",2,3,5,0,"),
            csv.replace(",2,2,4,0,", ",3,1,4,0,"),
            csv.replace(",2,2,4,0,", ",2,2,5,0,"),
            csv.replacen(",2,2,4,0,", ",2,1,3,0,", 1),
            csv.replace(",0,team-members-only", ",1,team-members-only"),
            csv.replace("team-members-only", "organization"),
        ] {
            assert!(run(&invalid).is_err(), "{invalid}");
        }
        p.days = 181;
        assert!(
            scope
                .sources(&p)
                .unwrap()
                .iter()
                .all(|s| !matches!(s.kind, SourceKind::Native(_)))
        );
    }
}

#[test]
fn asana_requires_an_accepted_organization_roster_and_independent_work() {
    use seatwise::apps::{
        NativeReport, SourceKind, Support,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let product = find("asana").unwrap();
    let scope = Scope {
        application: "asana",
        workspace: "projects",
        account: Some("org-01"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,billing_owner,active_seats,active_guests,active_viewers,paused_seats,joined_users,pending_invites,product_scope\n\
        jo@example.com,seat,2025-01-01,true,org-01,0001,active,admin,false,3,2,0,1,6,0,organization\n\
        kim@example.com,seat,2025-01-01,true,org-01,0002,active,member,true,3,2,0,1,6,0,organization\n\
        lee@example.com,seat,2025-01-01,false,org-01,0003,active,member,false,3,2,0,1,6,0,organization\n";
    for plan in ["personal", "unknown", "legacy"] {
        assert!(product.recommended_policy_for(plan).is_err());
    }
    for plan in [
        "starter",
        "advanced",
        "enterprise",
        "enterprise-plus",
        "enterprise-compliance",
    ] {
        let mut p = product.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(120);
        let caps = product.capabilities(plan);
        assert!(caps.pricing_models.is_empty());
        assert_eq!(caps.changes, Support::Unsupported);
        assert_eq!(caps.activity_api, Support::Unsupported);
        let native = matches!(plan, "enterprise-plus" | "enterprise-compliance");
        assert_eq!(caps.native_format, native.then_some(NativeReport::Asana));
        assert!(
            Scope {
                account: None,
                ..scope
            }
            .validate_policy(&p)
            .is_err()
        );
        let mut long = product.recommended_policy_for(plan).unwrap();
        long.days = 91;
        assert!(
            scope
                .sources(&long)
                .unwrap()
                .iter()
                .all(|s| !matches!(s.kind, SourceKind::Native(_)))
        );
        let with_viewers = roster.replace(",2,0,1,6,", ",2,1,1,7,");
        assert_eq!(
            scope
                .template(&p, with_viewers.as_bytes(), date, 120)
                .is_ok(),
            plan.starts_with("enterprise")
        );
        let template =
            String::from_utf8(scope.template(&p, roster.as_bytes(), date, 120).unwrap()).unwrap();
        let activity = template.replace(",seat,,", ",seat,2026-09-01,2026-09-02");
        let csv = String::from_utf8(
            scope
                .import(&p, roster.as_bytes(), activity.as_bytes(), date, 120)
                .unwrap(),
        )
        .unwrap();
        let audit = |s: &str| {
            scope
                .evaluate(s.as_bytes(), &p, date, None)
                .unwrap()
                .remove(2)
        };
        assert_eq!(audit(&csv).classification, Classification::Inactive);
        let login_only = audit(&csv.replace("2026-09-01", "2026-12-01"));
        assert_eq!(login_only.outcome, Outcome::Review);
        assert!(login_only.reason.contains("login alone"));
        assert_eq!(
            audit(&csv.replace("2026-09-02", "2026-12-01")).outcome,
            Outcome::Keep
        );
        for bad in [
            csv.replace(",admin,", ",member,"),
            csv.replace(",true,org-01,0001,", ",false,org-01,0001,"),
            csv.replace(",true,org-01,0002,", ",false,org-01,0002,"),
            csv.replace("member,true,", "member,false,"),
            csv.replace("admin,false,", "admin,true,"),
            csv.replace("active,member", "invited,member"),
            csv.replace("active,member", "active,guest"),
            csv.replace(",0,organization", ",1,organization"),
            csv.replace("organization", "division"),
            csv.replace(",3,2,0,1,6,", ",3,2,0,1,7,"),
            csv.replace(",3,2,0,1,6,", ",4,2,0,1,7,"),
            csv.replacen(",3,2,0,1,6,", ",3,3,0,0,6,", 1),
            csv.replace("0003,", "0001,"),
            csv.replace("org-01", "org-02"),
        ] {
            assert!(
                scope.evaluate(bad.as_bytes(), &p, date, None).is_err(),
                "{bad}"
            );
        }
    }
}

#[test]
fn clickup_separates_member_usage_from_missing_or_out_of_membership_activity() {
    use seatwise::apps::{
        Source, SourceKind,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let scope = Scope {
        application: "clickup",
        workspace: "design",
        account: Some("7001"),
    };
    let app = find(scope.application).unwrap();
    let max = app.recommended_policy_for("max").unwrap();
    assert!(
        scope
            .sources(&max)
            .unwrap()
            .iter()
            .all(|s| !matches!(s.kind, SourceKind::Native(_) | SourceKind::Api))
    );
    let mut policy = app.recommended_policy_for("enterprise").unwrap();
    policy.coverage_days = Some(120);
    let native = app.capabilities(&policy.plan).native_format.unwrap();
    let sources = scope.sources(&policy).unwrap();
    let reference = Source::reader_reference(&sources).unwrap();
    assert_eq!(reference.kind, SourceKind::Native(native));
    let api = sources.iter().find(|s| s.kind == SourceKind::Api).unwrap();
    assert_eq!(api.roster, reference.roster);
    assert_eq!(api.supplied, ["last_active"]);
    assert_eq!(api.roster_activity, ["last_workspace_work"]);
    let date = jiff::civil::date(2026, 12, 20);
    let roster = b"account,user_id,email,license,protected,assigned_on,member_status,member_role,active_seats,guest_seats,last_workspace_work\n\
        7001,10,lee@example.com,seat,true,2025-01-01,active,owner,2,0,\n\
        7001,11,jo@example.com,seat,false,2025-01-01,active,member,2,0,2026-01-01\n";
    let snapshot = serde_json::json!({
        "team_id":"7001","as_of":"2026-12-20",
        "seats":{"members":{"filled_members_seats":2,"total_member_seats":2,"empty_member_seats":0},
                 "guests":{"filled_guest_seats":0}},
        "users":[{"member":{"user":{"id":10,"role":1,"email":"lee@example.com","date_joined":"1735689600000"}}},
                 {"member":{"user":{"id":11,"role":3,"email":"jo@example.com","date_joined":"1735689600000","last_active":"TIME"}}}]
    }).to_string();
    for invalid in ["1735689599999", "1797811200000", "1767225600", "invalid"] {
        let input = snapshot.replace("TIME", invalid);
        let inventory = native
            .import(scope, &policy, roster, input.as_bytes(), date, 120)
            .unwrap();
        let rows = scope
            .evaluate(inventory.as_slice(), &policy, date, None)
            .unwrap();
        assert_eq!(rows[1].observations[0].last, None);
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
        assert_eq!(rows[1].outcome, Outcome::Review);
    }
    let recent = snapshot.replace("TIME", "1797292800000");
    let rejoined = recent.replace("1735689600000", "1797292800000");
    assert!(
        native
            .import(scope, &policy, roster, rejoined.as_bytes(), date, 120)
            .is_err()
    );
    let inventory = native
        .import(scope, &policy, roster, recent.as_bytes(), date, 120)
        .unwrap();
    let rows = scope
        .evaluate(inventory.as_slice(), &policy, date, None)
        .unwrap();
    assert!(rows[1].reason.contains("alone does not confirm"));
    let mapped = String::from_utf8(inventory)
        .unwrap()
        .replace(",2026-01-01,", ",2026-12-15,");
    let rows = scope
        .evaluate(mapped.as_bytes(), &policy, date, None)
        .unwrap();
    assert_eq!(rows[1].outcome, Outcome::Keep);
}

#[test]
fn monday_counts_guest_blocks_and_reviews_uncertain_account_days() {
    use seatwise::apps::{
        Availability, SourceKind, Support,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let app = find("monday").unwrap();
    let scope = Scope {
        application: app.id,
        workspace: "work",
        account: Some("42"),
    };
    for plan in ["free", "unknown", "trial"] {
        assert!(app.recommended_policy_for(plan).is_err());
        assert_ne!(app.capabilities(plan).activity_api, Support::Conditional);
    }
    let date = jiff::civil::date(2026, 12, 20);
    for (plan, guests, used) in [
        ("basic", 0, 2),
        ("standard", 3, 2),
        ("standard", 4, 3),
        ("standard", 7, 3),
        ("standard", 8, 4),
        ("pro", 8, 2),
        ("enterprise", 8, 2),
    ] {
        let edition = app.plans().find(|p| p.plan == plan).unwrap();
        assert_eq!(
            matches!(edition.provisioning.status, Availability::Documented),
            plan == "enterprise"
        );
        assert_eq!(edition.capabilities.changes, Support::Unsupported);
        assert!(edition.capabilities.pricing_models.is_empty());
        let mut p = app.recommended_policy_for(plan).unwrap();
        p.coverage_days = Some(120);
        let sources = scope.sources(&p).unwrap();
        let api = sources.iter().find(|s| s.kind == SourceKind::Api).unwrap();
        assert_eq!(api.supplied, ["last_account_day"]);
        assert_eq!(api.roster_activity, ["last_board_work"]);
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,active_guests,active_viewers,seats_used,pending_invites,product_scope\n\
             jo@example.com,seat,2025-01-01,true,42,1,active,admin,2,{guests},1,{used},0,work-management-only\n\
             lee@example.com,seat,2025-01-01,false,42,2,active,member,2,{guests},1,{used},0,work-management-only\n"
        );
        let template =
            String::from_utf8(scope.template(&p, roster.as_bytes(), date, 120).unwrap()).unwrap();
        let report = template.replace(",seat,,", ",seat,2026-09-20,2026-01-01");
        let csv = String::from_utf8(
            scope
                .import(&p, roster.as_bytes(), report.as_bytes(), date, 120)
                .unwrap(),
        )
        .unwrap();
        let audit = |input: &str| {
            scope
                .evaluate(input.as_bytes(), &p, date, None)
                .unwrap()
                .remove(1)
        };
        let inactive = audit(&csv);
        assert_eq!(inactive.outcome, Outcome::Review);
        assert_eq!(inactive.classification, Classification::Inactive);
        for boundary in ["2026-09-21", "2026-09-22", "2025-01-01"] {
            let uncertain = audit(&csv.replace("2026-09-20", boundary));
            assert_eq!(uncertain.observations[0].recent, None);
            assert_eq!(
                uncertain.classification,
                Classification::InsufficientEvidence
            );
            assert!(uncertain.reason.contains("cutoff"));
        }
        assert_eq!(
            audit(&csv.replace("2026-01-01", "2026-12-01")).outcome,
            Outcome::Keep
        );
        let wrong_count = roster.replace(&format!(",{used},0,work-"), ",9,0,work-");
        assert!(
            scope
                .template(&p, wrong_count.as_bytes(), date, 120)
                .is_err()
        );
        if plan == "basic" {
            let mixed = roster.replace(",2,0,1,2,", ",2,1,1,2,");
            assert!(scope.template(&p, mixed.as_bytes(), date, 120).is_err());
        }
    }
}

#[test]
fn paid_workspaces_bind_collectors_to_the_complete_membership_not_just_active_people() {
    use seatwise::apps::{
        Availability, SourceKind, Support,
        collector::Scope,
        evidence::{Action, Classification, Outcome},
        find,
    };
    let date = jiff::civil::date(2026, 12, 20);
    for (app, role, counter, count) in [
        ("linear", "guest", "guest_seats", 1),
        ("calendly", "user", "pending_invites", 0),
    ] {
        let product = find(app).unwrap();
        let scope = Scope {
            application: app,
            workspace: "example",
            account: Some("studio"),
        };
        for plan in ["free", "unknown", "unlisted"] {
            assert!(product.recommended_policy_for(plan).is_err());
            assert!(product.capabilities(plan).pricing_models.is_empty());
        }
        let plan = product.plans().find(|p| p.plan == "enterprise").unwrap();
        assert!(matches!(plan.provisioning.status, Availability::Documented));
        assert_eq!(plan.capabilities.changes, Support::Unsupported);
        let mut policy = product.recommended_policy_for(plan.plan).unwrap();
        policy.coverage_days = Some(120);
        assert!(
            Scope {
                account: None,
                ..scope
            }
            .validate_policy(&policy)
            .is_err()
        );
        let sources = scope.sources(&policy).unwrap();
        assert_eq!(
            sources.iter().map(|s| s.kind).collect::<Vec<_>>(),
            [
                SourceKind::Mapped,
                SourceKind::Collector,
                SourceKind::BoundCollector
            ]
        );
        assert!(sources.iter().all(|s| s.license == Some("seat")
            && s.roster.contains(&counter)
            && s.roster.contains(&"user_id")));
        let roster = format!(
            "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,{counter}\n\
             jo@example.com,seat,2025-01-01,true,studio,u1,active,owner,2,{count}\n\
             lee@example.com,seat,2025-01-01,false,studio,u2,active,{role},2,{count}\n"
        );
        let template = String::from_utf8(
            scope
                .template(&policy, roster.as_bytes(), date, 120)
                .unwrap(),
        )
        .unwrap();
        assert!(!template.contains("member_role") && !template.contains(counter));
        let report = template.replace(",seat,,", ",seat,2026-09-01,2026-09-02");
        let joined = scope
            .import(&policy, roster.as_bytes(), report.as_bytes(), date, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, date, None).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[1].classification, Classification::Inactive);
        let joined = String::from_utf8(joined).unwrap();
        for invalid in [
            joined.replace(",true,", ",false,"),
            joined.replace(",owner,", ",admin,"),
            joined.replace(",active,", ",suspended,"),
            joined.replace(",u2,", ",u1,"),
            joined.replace(",studio,", ",elsewhere,"),
            joined.replace(",2,", ",3,"),
            joined.replace(",u2,", ",,"),
            joined.replace("member_status", "private_notes"),
        ] {
            assert!(
                scope
                    .evaluate(invalid.as_bytes(), &policy, date, None)
                    .is_err(),
                "{invalid}"
            );
        }
        policy.signal_days.insert(product.signals[0].into(), 130);
        let rows = scope
            .evaluate(roster.as_bytes(), &policy, date, None)
            .unwrap();
        assert_eq!(rows[1].classification, Classification::InsufficientEvidence);
        assert!(
            scope
                .template(&policy, roster.as_bytes(), date, 120)
                .is_err()
        );
        policy.licenses.get_mut("seat").unwrap().inactive = Action::Unassign;
        assert!(scope.validate_policy(&policy).is_err());
    }
}

#[test]
fn freshdesk_collector_checks_the_paid_roster_and_keeps_role_evidence_local() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let scope = Scope {
        application: "freshdesk",
        workspace: "desk",
        account: Some("help"),
    };
    let mut policy = find("freshdesk")
        .unwrap()
        .recommended_policy_for("enterprise")
        .unwrap();
    policy.coverage_days = Some(90);
    let sources = scope.sources(&policy).unwrap();
    assert_eq!(
        sources.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [
            SourceKind::Mapped,
            SourceKind::Collector,
            SourceKind::BoundCollector
        ]
    );
    let date = jiff::civil::date(2026, 12, 20);
    let roster = b"user_id,email,license,assigned_on,protected,account,agent_status,agent_role,full_time_used\n\
        u1,jo@example.com,full-time,2025-01-01,false,help,active,agent,2\n\
        u2,lee@example.com,full-time,2025-01-01,true,help,active,integration,2\n";
    let template = String::from_utf8(scope.template(&policy, roster, date, 90).unwrap()).unwrap();
    assert!(!template.contains("agent_role") && !template.contains("integration"));
    let report = template.replace(",full-time,,", ",full-time,2026-01-01,2026-02-01");
    let joined = scope
        .import(&policy, roster, report.as_bytes(), date, 90)
        .unwrap();
    let rows = scope.evaluate(&joined[..], &policy, date, None).unwrap();
    assert_eq!(rows[0].classification, Classification::Inactive);
    assert_eq!(rows[0].outcome, Outcome::Review);
    assert_eq!(rows[1].outcome, Outcome::Keep);
    policy.coverage_days = Some(89);
    let rows = scope.evaluate(&joined[..], &policy, date, None).unwrap();
    assert_eq!(rows[0].classification, Classification::InsufficientEvidence);
}

#[test]
fn docker_sources_keep_analytics_gaps_and_browser_only_activity_out_of_inactivity() {
    use seatwise::apps::{
        EvidenceDate, NativeReport, SourceKind,
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
    };
    let docker = find("docker").unwrap();
    let scope = Scope {
        application: "docker",
        workspace: "lab",
        account: Some("lab"),
    };
    let mut policy = docker.recommended_policy_for("business").unwrap();
    policy.coverage_days = Some(90);
    let sources = scope.sources(&policy).unwrap();
    let insights = sources
        .iter()
        .find(|s| s.kind == SourceKind::Native(NativeReport::Docker))
        .unwrap();
    assert_eq!(insights.date, EvidenceDate::Refresh);
    assert_eq!(insights.roster_activity, ["last_other_use"]);
    assert_eq!(insights.supplied, ["last_desktop", "last_browser_login"]);
    assert!(insights.roster.contains(&"docker_id"));
    assert!(
        Scope {
            account: None,
            ..scope
        }
        .validate_policy(&policy)
        .is_err()
    );
    policy.days = 93;
    assert!(
        !scope
            .sources(&policy)
            .unwrap()
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_)))
    );

    policy.plan = "team".into();
    policy.days = 90;
    assert!(
        !scope
            .sources(&policy)
            .unwrap()
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_)))
    );
    let date = jiff::civil::date(2026, 12, 20);
    let roster =
        b"user_id,email,license,assigned_on,protected,account,licenses_assigned,desktop_coverage\n\
        u1,jo@example.com,desktop,2025-01-01,false,lab,2,true\n\
        u2,lee@example.com,desktop,2025-01-01,false,lab,2,false\n";
    let data = b"format,application,workspace,account,as_of,period,user_id,email,license,last_desktop,last_browser_login,last_other_use\n\
        signals-v1,docker,lab,lab,2026-12-20,90,u1,jo@example.com,desktop,2026-01-01,2026-12-19,2026-01-01\n\
        signals-v1,docker,lab,lab,2026-12-20,90,u2,lee@example.com,desktop,2026-01-01,2026-01-01,2026-01-01\n";
    let joined = scope.import(&policy, roster, data, date, 90).unwrap();
    let findings = scope.evaluate(&joined[..], &policy, date, None).unwrap();
    assert!(findings.iter().all(|f| f.outcome == Outcome::Review
        && f.classification == Classification::InsufficientEvidence));
    assert!(findings[0].reason.contains("browser"));
    assert!(findings[1].reason.contains("coverage"));
}

#[test]
fn external_collector_v1_keeps_authority_and_costs_bound_to_the_roster() {
    use seatwise::apps::{
        SourceKind,
        collector::Scope,
        contracts::Contract,
        evidence::{Action, Outcome, Owner, Policy},
        grants::Grants,
        verification::{self, Status},
    };

    #[derive(serde::Deserialize)]
    struct Subscription {
        policy: Policy,
        contract: Contract,
    }
    let mut sample: Subscription = toml::from_str(include_str!("../examples/custom.toml")).unwrap();
    sample.policy.owner = Owner::Hybrid;
    let scope = Scope {
        application: "custom",
        workspace: "sample",
        account: None,
    };
    let date = jiff::civil::date(2026, 12, 20);
    let roster = b"user_id,email,license,assigned_on,protected,authority_id,directory_user_id\n\
        u1,lee@example.com,pro,2025-01-01,false,dir,d1\n\
        u2,jo@example.com,pro,2025-01-01,false,dir,d2\n";
    let header = "format,application,workspace,account,as_of,period,user_id,email,license,last_login,last_use,last_premium";
    let sources = scope.sources(&sample.policy).unwrap();
    let collector = sources
        .iter()
        .find(|s| s.kind == SourceKind::Collector)
        .unwrap();
    assert_eq!(
        collector.supplied,
        ["last_login", "last_use", "last_premium"]
    );
    assert!(collector.roster_activity.is_empty());
    assert_eq!(
        collector.collector_columns.as_ref().unwrap().join(","),
        header
    );
    let periods = collector.periods.as_ref().unwrap();
    for days in [29, 89, 90, 120] {
        assert_eq!(
            periods.accepts(days),
            scope.template(&sample.policy, roster, date, days).is_ok()
        );
    }
    let blank = scope.template(&sample.policy, roster, date, 120).unwrap();
    assert_eq!(
        String::from_utf8(blank).unwrap(),
        format!(
            "{header}\nsignals-v1,custom,sample,,2026-12-20,120,u1,lee@example.com,pro,,,\n\
         signals-v1,custom,sample,,2026-12-20,120,u2,jo@example.com,pro,,,\n"
        )
    );
    let report = format!(
        "{header}\nsignals-v1,custom,sample,,2026-12-20,120,u2,jo@example.com,pro,2026-09-01,2026-09-01,2026-09-01\n\
         signals-v1,custom,sample,,2026-12-20,120,u1,lee@example.com,pro,2026-12-19,2026-12-15,2026-09-01\n"
    );
    let joined = scope
        .import(&sample.policy, roster, report.as_bytes(), date, 120)
        .unwrap();
    let settings = include_str!("../examples/custom.toml").replace(
        "[policy]",
        "grants={assignments='groups.csv',memberships='members.csv'}\n[policy]",
    );
    let saved = workspace(&[("seatwise.d/ops.toml", &settings)]).unwrap();
    let join = |kind, roster: &[u8]| {
        saved.import_report("ops", kind, roster, report.as_bytes(), date, 120)
    };
    assert_eq!(join(SourceKind::Collector, roster).unwrap(), joined);
    let missing_ids = std::str::from_utf8(roster)
        .unwrap()
        .replace("directory_user_id", "unmapped");
    assert!(join(SourceKind::Collector, missing_ids.as_bytes()).is_err());
    for kind in [
        SourceKind::Mapped,
        SourceKind::Api,
        SourceKind::Native(seatwise::apps::NativeReport::Graph),
    ] {
        assert!(join(kind, roster).is_err());
    }
    assert!(saved.audit(date).is_err());
    let roles = b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,dir,g1,keycloak,group,custom,sample,pro\n\
        2026-12-20,dir,g2,keycloak,group,custom,sample,pro\n\
        2026-12-20,dir,g2,keycloak,group,zoom,other,licensed\n";
    let members = b"as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,dir,g1,d1,lee@example.com,false\n\
        2026-12-20,dir,g2,d2,jo@example.com,false\n";
    let routes =
        Grants::from_directory(&roles[..], &members[..], "custom", "sample", date).unwrap();
    let rows = scope
        .evaluate(&joined[..], &sample.policy, date, Some(&routes))
        .unwrap();
    assert_eq!(rows[0].owner, Some(Owner::Keycloak));
    assert_eq!(rows[0].outcome, Outcome::Propose(Action::Downgrade));
    assert_eq!(rows[0].observations[0].recent, Some(true));
    assert_eq!(rows[1].outcome, Outcome::Review);
    let bill = sample.contract.project(&rows).unwrap();
    assert_eq!(bill.inventory["pro"].projected, 1);
    assert_eq!(bill.inventory["basic"].projected, 1);
    assert_eq!(bill.next_month_savings_cents, 0);
    let checklist = verification::template(&rows, scope, date).unwrap();
    assert_eq!(
        std::str::from_utf8(&checklist).unwrap(),
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
         custom,sample,,2026-12-20,u1,,basic,,,\n\
         custom,sample,,2026-12-20,u1,,pro,,,\n"
    );
    assert!(verification::compare(&rows, &checklist[..], "custom", "sample", None, date).is_err());
    let columns = seatwise::apps::grants::schema::OBSERVATIONS
        .columns
        .join(",");
    let observed = format!(
        "{columns}\n\
        custom,sample,,2026-12-20,u1,lee@example.com,pro,false,true,false\n\
        custom,sample,,2026-12-20,u1,lee@example.com,basic,true,true,false\n"
    );
    let result =
        verification::compare(&rows, observed.as_bytes(), "custom", "sample", None, date).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[&2], Status::Matches);
    use verification::Coverage::WholeInventory;
    let complete = verification::template_for(&rows, scope, date, WholeInventory).unwrap();
    assert!(
        std::str::from_utf8(&complete)
            .unwrap()
            .contains("u2,,pro,,,")
    );
    let check = |text: &str| {
        verification::compare_for(&rows, text.as_bytes(), scope, date, WholeInventory).unwrap()
    };
    assert_eq!(check(&observed)[&3], Status::Incomplete);
    for (state, expected) in [
        ("pro,true,true,false", Status::Matches),
        ("pro,false,true,false", Status::Differs),
        ("pro,true,false,false", Status::Differs),
        ("pro,true,true,true", Status::Differs),
        ("unexpected,true,true,false", Status::Differs),
    ] {
        let data = format!("{observed}custom,sample,,2026-12-20,u2,jo@example.com,{state}\n");
        let full = check(&data);
        assert_eq!(full[&2], Status::Matches);
        assert_eq!(full[&3], expected);
        let selected =
            verification::compare(&rows, data.as_bytes(), "custom", "sample", None, date);
        assert_eq!(selected.is_ok(), expected == Status::Matches);
    }
}

const GROUP_EXAMPLE: &str = "### Verify a directory group downgrade";
const DIRECT_EXAMPLE: &str = "### Verify a direct IdP downgrade";
const ENTRA_EXAMPLE: &str = "### Compare direct Entra app roles";
const ENTRA_GROUPS: &str = "### Compare Entra assignment groups";
const OKTA_EXAMPLE: &str = "### Compare direct Okta app users";
const OKTA_GROUPS: &str = "### Compare Okta assignment groups";

#[test]
fn provider_reports_compare_personal_grants_account_links_and_group_bindings_without_a_roster() {
    use seatwise::apps::grants::ProviderReference;
    let day = jiff::civil::date(2026, 12, 20);
    let entra = documented_block("Save `art-map.toml`", "```toml");
    let okta = documented_block("Save `desk-map.toml`", "```toml");
    for (map, section, from, to, group) in [
        (entra, ENTRA_EXAMPLE, "grant-B", "new-grant", false),
        (entra, ENTRA_GROUPS, "link-A", "new-link", true),
        (okta, OKTA_EXAMPLE, "desk-2", "desk-3", false),
        (okta, OKTA_EXAMPLE, "PROVISIONED", "ACTIVE", false),
        (okta, OKTA_GROUPS, "\"priority\":1", "\"priority\":2", true),
    ] {
        let original = documented_block(section, "```json");
        let pinned = ProviderReference {
            map: map.as_bytes(),
            map_sha256: &digest(map),
            reference: original.as_bytes(),
            reference_sha256: &digest(original),
        };
        let compact: serde_json::Value = serde_json::from_str(original).unwrap();
        assert!(
            pinned
                .compare(day, compact.to_string().as_bytes())
                .unwrap()
                .reconciled()
        );
        let changed = original.replace(from, to);
        let counts = pinned.compare(day, changed.as_bytes()).unwrap();
        assert!(!counts.reconciled());
        assert_eq!(
            (counts.matched, counts.differs, counts.changed_groups),
            if group { (2, 0, 1) } else { (1, 1, 0) }
        );
        let later = day.tomorrow().unwrap();
        let delivered = changed.replace("2026-12-20", "2026-12-21");
        assert!(pinned.compare(day, delivered.as_bytes()).is_err());
        let history = pinned
            .compare_later(day, later, delivered.as_bytes())
            .unwrap();
        assert_eq!(history.counts.matched, counts.matched);
        assert_eq!(history.counts.changed_groups, counts.changed_groups);
        assert_eq!(
            history.changes.entra_group_assignments,
            usize::from(section == ENTRA_GROUPS)
        );
        assert_eq!(
            history.changes.okta_priorities,
            usize::from(section == OKTA_GROUPS)
        );
        assert_eq!(
            history.changes.entra_direct_assignments,
            usize::from(from == "grant-B")
        );
        assert_eq!(history.changes.okta_links, usize::from(from == "desk-2"));
        assert_eq!(
            history.changes.okta_statuses,
            usize::from(from == "PROVISIONED")
        );
        assert!(
            pinned
                .compare_later(day, later, original.as_bytes())
                .is_err()
        );
        assert!(pinned.compare_later(day, day, original.as_bytes()).is_err());
        assert!(
            pinned
                .compare_later(
                    day,
                    day.yesterday().unwrap(),
                    original.replace("2026-12-20", "2026-12-19").as_bytes()
                )
                .is_err()
        );
        assert!(
            ProviderReference {
                reference_sha256: &digest(&delivered),
                ..pinned
            }
            .compare_later(day, later, delivered.as_bytes())
            .is_err()
        );
        assert!(
            pinned
                .compare(day, original.replace("2026-12-20", "2026-12-19").as_bytes())
                .is_err()
        );
        assert!(
            ProviderReference {
                reference: changed.as_bytes(),
                ..pinned
            }
            .compare(day, changed.as_bytes())
            .is_err()
        );
        assert!(
            ProviderReference {
                map: format!("{map}\n").as_bytes(),
                ..pinned
            }
            .compare(day, original.as_bytes())
            .is_err()
        );
    }
}

#[test]
fn provider_history_counts_overlapping_changes_once_per_principal_and_group() {
    use seatwise::apps::grants::ProviderReference;
    let day = jiff::civil::date(2026, 12, 20);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let original = documented_block(OKTA_GROUPS, "```json");
    let pinned = ProviderReference {
        map: map.as_bytes(),
        map_sha256: &digest(map),
        reference: original.as_bytes(),
        reference_sha256: &digest(original),
    };
    let compare =
        |report: &str| pinned.compare_later(day, day.tomorrow().unwrap(), report.as_bytes());
    assert!(compare(&original.replacen("2026-12-20", "2026-12-21", 1)).is_err());
    let delivered = original.replace("2026-12-20", "2026-12-21");
    assert!(compare(&delivered).unwrap().counts.reconciled());
    let changed = delivered
        .replace("\"Basic\"", "\"Professional\"")
        .replace("\"priority\":1", "\"priority\":9")
        .replace("desk-2", "desk-3")
        .replace("PROVISIONED", "ACTIVE");
    let history = compare(&changed).unwrap();
    assert_eq!(
        (
            history.counts.matched,
            history.counts.differs,
            history.counts.changed_groups
        ),
        (1, 1, 1)
    );
    let fields = history.changes;
    assert_eq!(
        (
            fields.user_tiers,
            fields.memberships,
            fields.okta_links,
            fields.okta_statuses
        ),
        (1, 0, 1, 1)
    );
    assert_eq!((fields.group_tiers, fields.okta_priorities), (1, 1));
    let moved = compare(&delivered.replace("00gExamplePro", "00gExampleOther")).unwrap();
    assert_eq!(
        (
            moved.changes.memberships,
            moved.changes.entra_direct_assignments
        ),
        (1, 0)
    );
    assert_eq!(
        (moved.counts.missing_groups, moved.counts.unexpected_groups),
        (1, 1)
    );
}

#[test]
fn provider_reports_count_empty_groups_and_reject_inconsistent_or_mixed_inputs() {
    use seatwise::apps::grants::ProviderReference;
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let mut graph: Value = serde_json::from_str(documented_block(ENTRA_GROUPS, "```json")).unwrap();
    graph["groups"][0]["pages"][0]["value"] = json!([]);
    graph["groups"][0]["total"] = json!(0);
    let original = graph.to_string();
    let pinned = ProviderReference {
        map: map.as_bytes(),
        map_sha256: &digest(map),
        reference: original.as_bytes(),
        reference_sha256: &digest(&original),
    };
    let compare = |candidate: &str| pinned.compare(day, candidate.as_bytes());
    assert!(compare(documented_block(ENTRA_EXAMPLE, "```json")).is_err());
    assert!(compare(&original.replacen("link-A", "new-link", 1)).is_err());
    let counts = compare(&original.replace("link-A", "new-link")).unwrap();
    assert_eq!((counts.matched, counts.changed_groups), (1, 1));
    assert!(!counts.reconciled());
    let counts = compare(&original.replace("cccccccc-", "99999999-")).unwrap();
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (0, 1, 1)
    );
    let counts = compare(&original.replace("eeeeeeee-", "99999999-")).unwrap();
    assert_eq!(
        (
            counts.matched,
            counts.missing_groups,
            counts.unexpected_groups
        ),
        (1, 1, 1)
    );
    graph["groups"][1]["pages"][0]["value"] = json!([]);
    graph["groups"][1]["total"] = json!(0);
    let empty = graph.to_string();
    assert_eq!(compare(&empty).unwrap().missing, 1);
    let empty_reference = ProviderReference {
        reference: empty.as_bytes(),
        reference_sha256: &digest(&empty),
        ..pinned
    };
    assert!(empty_reference.compare(day, empty.as_bytes()).is_err());
}

fn group_csvs() -> [&'static str; 5] {
    directory_csvs(GROUP_EXAMPLE)
}

fn directory_csvs<const N: usize>(heading: &str) -> [&'static str; N] {
    let mut blocks = include_str!("../docs/applications.md")
        .split_once(heading)
        .unwrap()
        .1
        .split_once("\n### ")
        .unwrap()
        .0
        .split("```csv")
        .skip(1);
    std::array::from_fn(|_| {
        blocks
            .next()
            .unwrap()
            .split_once('\n')
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0
    })
}

fn entra_comparison(
    inventory: &str,
    map: &str,
    export: &str,
) -> Result<seatwise::apps::grants::EntraRoles, &'static str> {
    use seatwise::apps::{collector::Scope, evidence::Policy, grants::Grants};
    let day = jiff::civil::date(2026, 12, 20);
    let [_, roles, members] = directory_csvs(ENTRA_EXAMPLE);
    let grants =
        Grants::from_directory(roles.as_bytes(), members.as_bytes(), "custom", "art", day)?;
    let scope = Scope {
        application: "custom",
        workspace: "art",
        account: Some("art42"),
    };
    let profile = documented_block(ENTRA_EXAMPLE, "```toml");
    let policy: Policy = toml::from_str(profile.split_once("[policy]").unwrap().1).unwrap();
    grants.compare_entra_roles(
        scope,
        inventory.as_bytes(),
        &policy,
        day,
        map.as_bytes(),
        export.as_bytes(),
    )
}

fn compare_entra_groups(
    report: &str,
    assignments: &str,
    memberships: &str,
) -> Result<seatwise::apps::grants::EntraGroupComparison, &'static str> {
    let [people, _, _] = directory_csvs(ENTRA_EXAMPLE);
    let host = workspace(&[
        (
            "seatwise.d/art.toml",
            documented_block(ENTRA_EXAMPLE, "```toml"),
        ),
        ("art.csv", people),
        ("art-roles.csv", assignments),
        ("art-members.csv", memberships),
    ])
    .unwrap();
    host.compare_entra_groups(
        "art",
        jiff::civil::date(2026, 12, 20),
        documented_block("Save `art-map.toml`", "```toml").as_bytes(),
        report.as_bytes(),
    )
}

#[test]
fn entra_groups_check_protected_members_roles_and_empty_groups_independently() {
    use serde_json::{Value, json};
    let [assignments, memberships] = directory_csvs(ENTRA_GROUPS);
    let mut graph: Value = serde_json::from_str(documented_block(ENTRA_GROUPS, "```json")).unwrap();
    let compare =
        |data: &Value| compare_entra_groups(&data.to_string(), assignments, memberships).unwrap();
    graph["groups"][1]["pages"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"value":[], "has_more":true}));
    let counts = compare(&graph);
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);
    let mut changed = graph.clone();
    let role = graph["roles"]["service_principal"]["appRoles"][0]["id"].clone();
    changed["roles"]["pages"][0]["value"][0]["appRoleId"] = role.clone();
    changed["groups"][1]["appRoleAssignments"][0]["appRoleId"] = role;
    let counts = compare(&changed);
    assert!(!counts.reconciled());
    assert_eq!((counts.matched, counts.different_role), (1, 1));

    let mut moved = graph.clone();
    let member = moved["groups"][1]["pages"][1]["value"][0].take();
    moved["groups"][1]["pages"][1]["value"] = json!([]);
    moved["groups"][1]["total"] = json!(0);
    assert_eq!(compare(&moved).missing, 1);
    moved["groups"][0]["pages"][0]["value"]
        .as_array_mut()
        .unwrap()
        .push(member);
    moved["groups"][0]["total"] = json!(2);
    let counts = compare(&moved);
    assert_eq!(
        (
            counts.matched,
            counts.different_group,
            counts.different_role
        ),
        (1, 1, 0)
    );
    moved["groups"][0]["pages"][0]["value"][1]["id"] =
        json!("99999999-9999-9999-9999-999999999999");
    let counts = compare(&moved);
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
    moved["groups"].as_array_mut().unwrap().pop();
    moved["roles"]["pages"][0]["value"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    moved["roles"]["total"] = json!(1);
    assert_eq!(compare(&moved).missing_groups, 1);

    let mut extra = graph["groups"][0].clone();
    let id = json!("77777777-7777-7777-7777-777777777777");
    extra["properties"]["id"] = id.clone();
    extra["appRoleAssignments"][0]["principalId"] = id;
    extra["appRoleAssignments"][0]["id"] = json!("other-assignment");
    extra["total"] = json!(0);
    extra["pages"][0]["value"] = json!([]);
    graph["roles"]["pages"][0]["value"]
        .as_array_mut()
        .unwrap()
        .push(extra["appRoleAssignments"][0].clone());
    graph["roles"]["total"] = json!(3);
    graph["groups"].as_array_mut().unwrap().push(extra);
    let counts = compare(&graph);
    assert_eq!((counts.matched, counts.unexpected_groups), (2, 1));
    assert!(!counts.reconciled());
}

#[test]
fn entra_groups_reject_shared_indirect_incomplete_and_contradictory_evidence() {
    use serde_json::{Value, json};
    let [assignments, memberships] = directory_csvs(ENTRA_GROUPS);
    let export = documented_block(ENTRA_GROUPS, "```json");
    let graph: Value = serde_json::from_str(export).unwrap();
    let group = &graph["groups"][0];
    let grant = &group["appRoleAssignments"][0];
    for (pointer, bad) in [
        ("/roles/complete", json!(false)),
        ("/roles/total", json!(1)),
        ("/roles/as_of", json!("2026-12-19")),
        ("/roles/pages/0/value/1/principalType", json!("User")),
        ("/groups", json!([group])),
        ("/groups/1", group.clone()),
        ("/groups/0/complete", json!(false)),
        ("/groups/0/service_principals_checked", json!(false)),
        ("/groups/0/dedicated", json!(false)),
        ("/groups/0/memberOf", json!([{"id":"parent"}])),
        ("/groups/0/properties/assignedLicenses", json!([{}])),
        (
            "/groups/0/properties/groupTypes",
            json!(["DynamicMembership"]),
        ),
        ("/groups/0/properties/isAssignableToRole", json!(true)),
        ("/groups/0/properties/onPremisesSyncEnabled", json!(false)),
        ("/groups/0/properties/visibility", json!("HiddenMembership")),
        ("/groups/0/appRoleAssignments", json!([grant, grant])),
        ("/groups/0/appRoleAssignments/0/id", json!("changed")),
        (
            "/groups/0/appRoleAssignments/0/appRoleId",
            graph["groups"][1]["appRoleAssignments"][0]["appRoleId"].clone(),
        ),
        ("/groups/0/total", json!(0)),
        ("/groups/0/pages/0/has_more", json!(true)),
        (
            "/groups/0/pages/0/value/0/@odata.type",
            json!("#microsoft.graph.group"),
        ),
        (
            "/groups/0/pages/0/value/0/id",
            group["properties"]["id"].clone(),
        ),
        (
            "/groups/0/pages/0/value/0",
            graph["groups"][1]["pages"][0]["value"][0].clone(),
        ),
        (
            "/groups/0/pages/0/value/0",
            json!([
                "#microsoft.graph.user",
                "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
            ]),
        ),
    ] {
        let mut altered = graph.clone();
        *altered.pointer_mut(pointer).unwrap() = bad;
        assert!(
            compare_entra_groups(&altered.to_string(), assignments, memberships).is_err(),
            "{pointer}"
        );
    }
    for altered in [
        export.replace(
            "\"dedicated\":true",
            "\"dedicated\":false,\"dedicated\":true",
        ),
        export.replace("\"visibility\":null,", ""),
        export.replace(
            "\"visibility\":null",
            "\"visibility\":null,\"unknown\":null",
        ),
    ] {
        assert!(compare_entra_groups(&altered, assignments, memberships).is_err());
    }
    let [_, direct, users] = directory_csvs(ENTRA_EXAMPLE);
    assert!(compare_entra_groups(export, direct, users).is_err());
    assert!(
        compare_entra_groups(export, assignments, &memberships.replace(",false", ",true")).is_err()
    );
    let shared = format!(
        "{assignments}2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,entra,group,custom,other,pro\n"
    );
    assert!(compare_entra_groups(export, &shared, memberships).is_err());
}

#[test]
fn entra_roles_compare_protected_and_active_principals_by_grant_and_role_not_position() {
    use serde_json::{Value, json};
    let [people, _, _] = directory_csvs(ENTRA_EXAMPLE);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let mut graph: Value =
        serde_json::from_str(documented_block(ENTRA_EXAMPLE, "```json")).unwrap();
    graph["pages"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({"value":[], "has_more":true}));
    let compare = |data: &Value| entra_comparison(people, map, &data.to_string()).unwrap();
    let counts = compare(&graph);
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);
    let pro = graph["pages"][2]["value"][0]["appRoleId"].clone();
    graph["pages"][0]["value"][0]["appRoleId"] = pro;
    let counts = compare(&graph);
    assert!(!counts.reconciled());
    assert_eq!((counts.matched, counts.different_role), (1, 1));
    graph["pages"][0]["value"][0]["id"] = json!("grant-b");
    let counts = compare(&graph);
    assert_eq!((counts.replaced, counts.different_role), (1, 0));
    graph["pages"][0]["value"][0]["principalId"] = json!("eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee");
    let counts = compare(&graph);
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
}

#[test]
fn entra_roles_require_independent_scope_complete_pages_and_only_known_direct_grants() {
    use serde_json::{Value, json};
    let [people, _, _] = directory_csvs(ENTRA_EXAMPLE);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let export = documented_block(ENTRA_EXAMPLE, "```json");
    let graph: Value = serde_json::from_str(export).unwrap();
    let other = json!("eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee");
    for (pointer, replacement) in [
        ("/tenant_id", other.clone()),
        ("/as_of", json!("2026-12-19")),
        ("/complete", json!(false)),
        ("/total", json!(1)),
        ("/service_principal/id", other.clone()),
        ("/service_principal/appRoleAssignmentRequired", json!(false)),
        ("/service_principal/accountEnabled", json!(false)),
        (
            "/service_principal/appRoles/0/allowedMemberTypes",
            json!(["User", "Application"]),
        ),
        ("/service_principal/appRoles/1/isEnabled", json!(false)),
        ("/service_principal/appRoles/0/value", json!("Studio.Admin")),
        ("/pages/0/has_more", json!(false)),
        ("/pages/1/has_more", json!(true)),
        ("/pages/0/value/0/id", json!("grant-a")),
        ("/pages/0/value/0/principalType", json!("Group")),
        ("/pages/0/value/0/principalType", json!("ServicePrincipal")),
        (
            "/pages/0/value/0/principalId",
            graph["service_principal"]["id"].clone(),
        ),
        (
            "/pages/0/value/0/principalId",
            json!("BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB"),
        ),
        ("/pages/0/value/0/resourceId", other.clone()),
        ("/pages/0/value/0/appRoleId", other),
        (
            "/pages/0/value/0/appRoleId",
            json!("00000000-0000-0000-0000-000000000000"),
        ),
        (
            "/pages/0/value/0/deletedDateTime",
            json!("2026-12-20T12:00:00Z"),
        ),
        ("/pages/0", json!([true, graph["pages"][0]["value"]])),
    ] {
        let mut bad = graph.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            entra_comparison(people, map, &bad.to_string()).is_err(),
            "{pointer}"
        );
    }
    let repeated = export.replace(
        "\"complete\": true",
        "\"complete\": false, \"complete\": true",
    );
    assert!(entra_comparison(people, map, &repeated).is_err());
    assert!(
        entra_comparison(
            people,
            &map.replace("Studio.Pro", ".Studio.Pro"),
            &export.replace("Studio.Pro", ".Studio.Pro"),
        )
        .is_err()
    );
    for bad in [
        map.replace("{ id = ", "[")
            .replace(", value = ", ", ")
            .replace(" }", "]"),
        map.replace("art42", "art43"),
        map.replace("Studio.Basic", "Studio.Other"),
        map.replace("roles.pro", "roles.other"),
    ] {
        assert!(entra_comparison(people, &bad, export).is_err());
    }
    for bad in [
        people.replace("art-2", "ART-1"),
        people.replace("cccccccc-", "eeeeeeee-"),
        people.lines().take(2).collect::<Vec<_>>().join("\n"),
    ] {
        assert!(entra_comparison(&bad, map, export).is_err());
    }
}

fn okta_comparison(
    people: &str,
    assignments: &str,
    map: &str,
    report: &str,
) -> Result<seatwise::apps::grants::OktaUsers, &'static str> {
    use seatwise::apps::{collector::Scope, evidence::Policy, grants::Grants};
    let day = jiff::civil::date(2026, 12, 20);
    let [_, _, members] = directory_csvs(OKTA_EXAMPLE);
    let grants = Grants::from_directory(
        assignments.as_bytes(),
        members.as_bytes(),
        "custom",
        "desk",
        day,
    )?;
    let scope = Scope {
        application: "custom",
        workspace: "desk",
        account: Some("desk42"),
    };
    let profile = documented_block(OKTA_EXAMPLE, "```toml");
    let policy: Policy = toml::from_str(profile.split_once("[policy]").unwrap().1).unwrap();
    grants.compare_okta_users(
        scope,
        people.as_bytes(),
        &policy,
        day,
        map.as_bytes(),
        report.as_bytes(),
    )
}

#[test]
fn okta_groups_correlate_accounts_profiles_and_member_ids_independently() {
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let [people, _, _] = directory_csvs(OKTA_EXAMPLE);
    let [grants, members] = directory_csvs(OKTA_GROUPS);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_GROUPS, "```json");
    let original = documented_block(OKTA_EXAMPLE, "```toml");
    let host = workspace(&[
        ("seatwise.d/desk.toml", original),
        ("desk.csv", people),
        ("desk-grants.csv", grants),
        ("desk-members.csv", members),
    ])
    .unwrap();
    let check = |text: &str| {
        host.compare_okta_groups("desk", day, map.as_bytes(), text.as_bytes())
            .unwrap()
    };
    let counts = check(report);
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);
    let counts = check(&report.replace("00uExampleB", "00uExampleC"));
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
    let replacement = report.replace("00gExampleBasic", "00gOther");
    let counts = check(&replacement);
    assert_eq!(
        (
            counts.different_group,
            counts.missing_groups,
            counts.unexpected_groups
        ),
        (1, 1, 1)
    );
    let changed = report.replace("\"Basic\"", "\"Professional\"");
    let counts = check(&changed);
    assert_eq!((counts.matched, counts.different_tier), (1, 1));
    let counts = check(&changed.replace("desk-2", "other"));
    assert_eq!((counts.different_account, counts.different_tier), (1, 0));
    let mut data: Value = serde_json::from_str(report).unwrap();
    let mut swapped = data.clone();
    swapped["groups"][0]["pages"][0]["value"][0]["id"] = json!("00uExampleB");
    swapped["groups"][1]["pages"][0]["value"][0]["id"] = json!("00uExampleA");
    let profiles = &mut swapped["users"]["pages"][0]["value"];
    profiles[0]["profile"]["licenseTier"] = json!("Professional");
    profiles[1]["profile"]["licenseTier"] = json!("Basic");
    let counts = check(&swapped.to_string());
    assert_eq!(
        (
            counts.matched,
            counts.different_group,
            counts.different_tier
        ),
        (0, 2, 0)
    );
    let mut extra = data["groups"][0].clone();
    extra["id"] = json!("00gExtra");
    extra["total"] = json!(0);
    extra["pages"][0]["value"] = json!([]);
    data["groups"].as_array_mut().unwrap().push(extra);
    data["total"] = json!(3);
    data["pages"][1]["value"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":"00gExtra","priority":2,"profile":{"licenseTier":"Basic"}
        }));
    let counts = check(&data.to_string());
    assert_eq!((counts.matched, counts.unexpected_groups), (2, 1));
    assert!(!counts.reconciled());
}

#[test]
fn okta_groups_reject_shared_incomplete_or_contradictory_exports() {
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let [people, direct, personal] = directory_csvs(OKTA_EXAMPLE);
    let [assignments, members] = directory_csvs(OKTA_GROUPS);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_GROUPS, "```json");
    let original = documented_block(OKTA_EXAMPLE, "```toml");
    let compare = |text: &str, grants: &str, members: &str| {
        workspace(&[
            ("seatwise.d/desk.toml", original),
            ("desk.csv", people),
            ("desk-grants.csv", grants),
            ("desk-members.csv", members),
        ])
        .unwrap()
        .compare_okta_groups("desk", day, map.as_bytes(), text.as_bytes())
    };
    assert!(compare(report, direct, personal).is_err());
    let data: Value = serde_json::from_str(report).unwrap();
    for (pointer, replacement) in [
        ("/app_id", json!("0oaOther")),
        ("/domain", json!("elsewhere.okta.com")),
        ("/as_of", json!("2026-12-19")),
        ("/users/as_of", json!("2026-12-19")),
        ("/users/app/id", json!("0oaOther")),
        ("/users/pages/0/value/0/scope", json!("USER")),
        ("/users/pages/0/value/0/syncState", json!("OUT_OF_SYNC")),
        ("/users/pages/0/value/0/externalId", json!("desk-1")),
        (
            "/users/pages/0/value/0/profile/licenseTier",
            json!("Professional"),
        ),
        ("/complete", json!(false)),
        ("/total", json!(1)),
        ("/pages/0/has_more", json!(false)),
        ("/pages/0/value/0/priority", json!(0)),
        ("/pages/0/value/0/id", json!("00gExamplePro")),
        (
            "/pages/0/value/0/profile",
            json!({"licenseTier":"Basic","admin":false}),
        ),
        ("/groups/0/id", json!("00gExampleBasic")),
        ("/groups/0/type", json!("APP_GROUP")),
        ("/groups/0/dedicated", json!(false)),
        ("/groups/0/complete", json!(false)),
        ("/groups/0/total", json!(2)),
        ("/groups/0/apps", json!(["0oaExampleDesk", "0oaOther"])),
        ("/groups/0/roles", json!(["role"])),
        ("/groups/0/rules", json!(["rule"])),
        ("/groups/0/push_mappings", json!(["push"])),
        ("/groups/0/pages/0/has_more", json!(true)),
        ("/groups/0/pages/0/value/0/status", json!("SUSPENDED")),
        ("/groups/0/pages/0/value/0/rules", json!(["rule"])),
        ("/groups/0/pages/0/value/0/id", json!("00uExtra")),
        (
            "/groups/0/pages/0/value/0",
            json!(["00uExampleA", "ACTIVE", []]),
        ),
    ] {
        let mut invalid = data.clone();
        *invalid.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            compare(&invalid.to_string(), assignments, members).is_err(),
            "{pointer}"
        );
    }
    let duplicate = report.replace("\"priority\":", "\"priority\":2,\"priority\":");
    assert!(compare(&duplicate, assignments, members).is_err());
    let overlap = report.replace("\"Basic\"", "\"Professional\"").replace(
        "\"id\":\"00uExampleB\",\"status\":\"ACTIVE\"",
        "\"id\":\"00uExampleA\",\"status\":\"ACTIVE\"",
    );
    assert!(compare(&overlap, assignments, members).is_err());
    let mut partial = data;
    partial["groups"].as_array_mut().unwrap().pop();
    assert!(compare(&partial.to_string(), assignments, members).is_err());
}

#[test]
fn saved_okta_groups_guard_every_inventory_and_preserve_separate_diagnostics() {
    use seatwise::apps::grants::GroupComparison;
    use seatwise::apps::portfolio::{CheckBlocker, Schedule};
    let day = jiff::civil::date(2026, 12, 20);
    let [people, _, _] = directory_csvs(OKTA_EXAMPLE);
    let [grants, members] = directory_csvs(OKTA_GROUPS);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_GROUPS, "```json");
    let original = documented_block(OKTA_EXAMPLE, "```toml");
    let profile = format!(
        "{original}\n[group_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='groups.json'",
        digest(map)
    );
    let mut files = [
        ("seatwise.d/desk.toml", profile.as_str()),
        ("desk.csv", people),
        ("desk-grants.csv", grants),
        ("desk-members.csv", members),
        ("map.toml", map),
        ("groups.json", report),
    ];
    let good = workspace(&files).unwrap();
    assert!(good.scheduled(day).is_ok());
    let schedule = Schedule::default();
    let pin = good
        .check_schedule_with_ownership_pin(day, schedule, None)
        .unwrap()
        .ownership_pin
        .unwrap();
    for changed in [
        report.replace("\"priority\":1", "\"priority\":9"),
        report.replace("PROVISIONED", "ACTIVE"),
    ] {
        let mut inputs = files;
        inputs[5].1 = &changed;
        let updated = workspace(&inputs).unwrap();
        assert!(updated.scheduled(day).is_ok());
        let blocked = updated
            .check_schedule_with_ownership_pin(day, schedule, Some(&pin))
            .unwrap();
        assert_eq!(
            blocked.scheduled_attention,
            Err(CheckBlocker::GrantContinuity)
        );
        assert!(
            updated
                .run_schedule_with_ownership_pin(day, schedule, &pin)
                .is_err()
        );
    }
    let next = day.tomorrow().unwrap();
    let mut refreshed =
        files.map(|(path, data)| (path, data.replace("2026-12-20", &next.to_string())));
    let mut reordered: serde_json::Value = serde_json::from_str(&refreshed[5].1).unwrap();
    reordered["groups"].as_array_mut().unwrap().reverse();
    reordered["users"]["pages"][0]["value"]
        .as_array_mut()
        .unwrap()
        .reverse();
    refreshed[5].1 = reordered.to_string();
    let updated = Workspace::from_files(refreshed.iter().map(|(k, v)| (*k, v.as_bytes()))).unwrap();
    updated
        .run_schedule_with_ownership_pin(next, schedule, &pin)
        .unwrap();
    assert!(
        good.compare_saved_group_assignments("desk", day)
            .unwrap()
            .reconciled()
    );
    assert!(good.compare_saved_groups("desk", day).is_err());
    assert!(
        good.compare_okta_users("desk", day, map.as_bytes(), report.as_bytes())
            .unwrap_err()
            .contains("group_check")
    );
    assert!(
        good.compare_okta_groups(
            "desk",
            day,
            format!("{map}\n").as_bytes(),
            report.as_bytes()
        )
        .is_err()
    );
    let swapped = report
        .replace("desk-2", "other")
        .replace("desk-1", "desk-2")
        .replace("other", "desk-1");
    files[5].1 = &swapped;
    let drift = workspace(&files).unwrap();
    let GroupComparison::Okta(counts) = drift.compare_saved_group_assignments("desk", day).unwrap()
    else {
        panic!("expected Okta group comparison");
    };
    assert_eq!((counts.matched, counts.different_account), (0, 2));
    assert!(drift.ownership(day).is_err());
    assert!(drift.scheduled(day).is_err());
    assert!(drift.review(day).is_err());
    assert!(
        drift
            .compare_okta_groups("desk", day, map.as_bytes(), report.as_bytes())
            .unwrap()
            .reconciled()
    );
    assert!(drift.audit(day).is_err());
    files[0].1 = original;
    assert!(workspace(&files[..4]).unwrap().scheduled(day).is_ok());
}

#[test]
fn okta_users_match_by_directory_id_and_check_protected_account_before_tier() {
    let [people, grants, _] = directory_csvs(OKTA_EXAMPLE);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_EXAMPLE, "```json");
    let compare = |report: &str| okta_comparison(people, grants, map, report).unwrap();
    let counts = compare(report);
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);

    let changed = report.replace("\"Basic\"", "\"Professional\"");
    let counts = compare(&changed);
    assert!(!counts.reconciled());
    assert_eq!((counts.matched, counts.different_tier), (1, 1));
    let swapped = changed
        .replace("desk-2", "temp")
        .replace("desk-1", "desk-2")
        .replace("temp", "desk-1");
    let counts = compare(&swapped);
    assert_eq!(
        (
            counts.matched,
            counts.different_account,
            counts.different_tier
        ),
        (0, 2, 0)
    );
    let counts = compare(&report.replace("00uExampleB", "00uExampleC"));
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
    assert!(!counts.reconciled());
}

#[test]
fn okta_users_require_a_complete_one_to_one_direct_and_synchronized_population() {
    use serde_json::{Value, json};
    let [people, grants, _] = directory_csvs(OKTA_EXAMPLE);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_EXAMPLE, "```json");
    let export: Value = serde_json::from_str(report).unwrap();
    for (pointer, replacement) in [
        ("/as_of", json!("2026-12-19")),
        ("/domain", json!("other.okta.com")),
        ("/app/id", json!("0oaOther")),
        ("/app/status", json!("INACTIVE")),
        ("/app", json!(["0oaExampleDesk", "ACTIVE"])),
        ("/complete", json!(false)),
        ("/total", json!(3)),
        ("/pages/0/has_more", json!(false)),
        ("/pages/1/has_more", json!(true)),
        ("/pages/0/value/0/id", json!("00uExampleA")),
        ("/pages/0/value/0/id", json!("00uExamplea")),
        ("/pages/0/value/0/id", json!("00gGroup")),
        ("/pages/0/value/0/externalId", json!("DESK-1")),
        ("/pages/0/value/0/externalId", json!(null)),
        ("/pages/0/value/0/externalId", json!("")),
        ("/pages/0/value/0/status", json!("PENDING")),
        ("/pages/0/value/0/scope", json!("GROUP")),
        ("/pages/0/value/0/syncState", json!("OUT_OF_SYNC")),
        ("/pages/0/value/0/profile", json!({"licenseTier":"Unknown"})),
        ("/pages/0/value/0/profile", json!({"role":"Basic"})),
        (
            "/pages/0/value/0/profile",
            json!({"licenseTier":"Basic","name":"extra"}),
        ),
    ] {
        let mut bad = export.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            okta_comparison(people, grants, map, &bad.to_string()).is_err(),
            "{pointer}"
        );
    }
    let duplicate = report.replace(
        "\"licenseTier\":",
        "\"licenseTier\":\"Basic\",\"licenseTier\":",
    );
    assert!(okta_comparison(people, grants, map, &duplicate).is_err());
    for bad in [
        map.replace("desk42", "desk43"),
        map.replace("tiers.pro", "tiers.other"),
        map.replace("Professional", "basic"),
        map.replace("licenseTier", "other"),
    ] {
        assert!(okta_comparison(people, grants, &bad, report).is_err());
    }
    assert!(okta_comparison(people, &grants.replace(",direct,", ",group,"), map, report).is_err());
    for bad in [
        people.replace("desk-2", "DESK-1"),
        people.replace("00uExampleB", "00uExampleC"),
        people.lines().take(2).collect::<Vec<_>>().join("\n"),
    ] {
        assert!(okta_comparison(&bad, grants, map, report).is_err());
    }
}

#[test]
fn okta_users_distinguish_missing_users_from_an_invalid_page() {
    use serde_json::{Value, json};
    let [people, grants, _] = directory_csvs(OKTA_EXAMPLE);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let mut report: Value =
        serde_json::from_str(documented_block(OKTA_EXAMPLE, "```json")).unwrap();
    let mut user = report["pages"][0]["value"][0].take();
    report["pages"] = json!([{"has_more":false,"value":[]}]);
    let compare = |report: &Value| okta_comparison(people, grants, map, &report.to_string());
    report["total"] = json!(0);
    let counts = compare(&report).unwrap();
    assert!(!counts.reconciled());
    assert_eq!(counts.missing, 2);
    for i in 1..=501 {
        user["id"] = json!(format!("00uOther{i}"));
        user["externalId"] = json!(format!("other-{i}"));
        report["pages"][0]["value"]
            .as_array_mut()
            .unwrap()
            .push(user.clone());
        report["total"] = json!(i);
        if i == 500 {
            assert_eq!(compare(&report).unwrap().unexpected, 500);
        }
    }
    assert!(compare(&report).is_err());
}

#[test]
fn workspace_direct_comparisons_read_other_grants_but_not_unrelated_inventories() {
    let day = jiff::civil::date(2026, 12, 20);
    let [people, grants, members] = directory_csvs(OKTA_EXAMPLE);
    let profile = documented_block(OKTA_EXAMPLE, "```toml");
    let map = documented_block("Save `desk-map.toml`", "```toml").as_bytes();
    let report = documented_block(OKTA_EXAMPLE, "```json").as_bytes();
    let other = "version=1\napplication='custom'\nworkspace='other'\naccount='other41'\n\
        grants='other.csv'\n[policy]\nowner='okta'";
    let check = |profile: &str, authority: &str, scope: &str, today| {
        let flat = format!(
            "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
            2026-12-19,custom,{scope},other@example.com,pro,okta,group,{authority},second\n"
        );
        workspace(&[
            ("seatwise.d/desk.toml", profile),
            ("seatwise.d/other.toml", other),
            ("desk.csv", people),
            ("incoming/people-2026-12-20.csv", people),
            ("desk-grants.csv", grants),
            ("desk-members.csv", members),
            ("other.csv", &flat),
        ])
        .unwrap()
        .compare_okta_users("desk", today, map, report)
    };
    let later = jiff::civil::date(2026, 12, 22);
    assert!(
        check(profile, "second.okta.com", "other", later)
            .unwrap()
            .reconciled()
    );
    assert!(
        check(profile, "seatwise-example.okta.com", "other", day)
            .unwrap_err()
            .contains("inconsistent grant snapshots")
    );
    assert!(
        check(profile, "second.okta.com", "desk", day)
            .unwrap_err()
            .contains("incomplete grant coverage")
    );
    let inbox = profile.replace("\r\n", "\n").replace(
        "csv = \"desk.csv\"\nas_of = \"2026-12-20\"",
        "inbox = \"incoming\"",
    );
    assert!(
        check(&inbox, "second.okta.com", "other", day)
            .unwrap()
            .reconciled()
    );
    assert!(check(&inbox, "second.okta.com", "other", later).is_err());

    let [people, roles, members] = directory_csvs(ENTRA_EXAMPLE);
    let saved = workspace(&[
        (
            "seatwise.d/art.toml",
            documented_block(ENTRA_EXAMPLE, "```toml"),
        ),
        ("art.csv", people),
        ("art-roles.csv", roles),
        ("art-members.csv", members),
    ])
    .unwrap();
    let map = documented_block("Save `art-map.toml`", "```toml").as_bytes();
    let report = documented_block(ENTRA_EXAMPLE, "```json").as_bytes();
    assert!(
        saved
            .compare_entra_roles("art", day, map, report)
            .unwrap()
            .reconciled()
    );
    assert!(
        saved
            .compare_entra_roles("art", jiff::civil::date(2026, 12, 19), map, report)
            .is_err()
    );
    assert!(saved.compare_okta_users("art", day, map, report).is_err());
}

#[test]
fn saved_entra_groups_block_drift_and_bind_the_exact_review_inputs() {
    use seatwise::apps::portfolio::{CheckBlocker, MappedPin, Schedule, SchedulePins};
    let day = jiff::civil::date(2026, 12, 20);
    let [people, _, _] = directory_csvs(ENTRA_EXAMPLE);
    let [roles, members] = directory_csvs(ENTRA_GROUPS);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let report = documented_block(ENTRA_GROUPS, "```json");
    let original = documented_block(ENTRA_EXAMPLE, "```toml");
    let pin = digest(map);
    let profile = format!(
        "{original}\n[group_check]\nmap='map.toml'\nmap_sha256='{pin}'\nreport='groups.json'"
    );
    let mut files = [
        ("seatwise.d/art.toml", profile.as_str()),
        ("art.csv", people),
        ("art-roles.csv", roles),
        ("art-members.csv", members),
        ("map.toml", map),
        ("groups.json", report),
    ];
    let capture = SchedulePins {
        mapped: Some(MappedPin::Ownership(None)),
        settings: Some(None),
        ..Default::default()
    };
    let saved = workspace(&files).unwrap();
    assert!(saved.compare_saved_groups("art", day).unwrap().reconciled());
    assert!(saved.compare_saved_direct("art", day).is_err());
    assert!(saved.ownership(day).unwrap().mapped_reconciled());
    let captured = saved
        .check_schedule_with_pins(day, Schedule::default(), capture)
        .unwrap();
    let settings = captured.settings_pin.unwrap();
    let ownership = captured.ownership_pin.unwrap();
    let expected = SchedulePins {
        mapped: Some(MappedPin::Ownership(ownership.as_str())),
        settings: Some(settings.as_str()),
        ..Default::default()
    };
    let review_id = |host: &Workspace<'_>| {
        let audit: serde_json::Value =
            serde_json::from_slice(&host.records_audit(day, "art").unwrap()).unwrap();
        audit["review_id"].as_str().unwrap().to_owned()
    };
    let edited = format!("{report}\n");
    files[5].1 = &edited;
    let updated = workspace(&files).unwrap();
    assert_ne!(review_id(&saved), review_id(&updated));
    assert!(
        updated
            .run_schedule_with_pins(day, Schedule::default(), expected)
            .is_ok()
    );

    let replaced = report.replace("link-A", "new-link");
    files[5].1 = &replaced;
    let replacement = workspace(&files).unwrap();
    assert!(
        replacement
            .compare_saved_groups("art", day)
            .unwrap()
            .reconciled()
    );
    let blocked = replacement
        .check_schedule_with_pins(day, Schedule::default(), expected.expectations())
        .unwrap();
    assert_eq!(
        blocked.scheduled_attention,
        Err(CheckBlocker::GrantContinuity)
    );
    assert_eq!(blocked.json()["mapped_reconciled"], true);
    assert!(
        replacement
            .run_schedule_with_pins(day, Schedule::default(), expected)
            .is_err()
    );

    let changed = report.replace(
        "cccccccc-cccc-cccc-cccc-cccccccccccc",
        "99999999-9999-9999-9999-999999999999",
    );
    files[5].1 = &changed;
    let drift = workspace(&files).unwrap();
    let counts = drift.compare_saved_groups("art", day).unwrap();
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
    assert!(drift.ownership(day).is_err());
    assert!(drift.audit(day).is_err());
    assert!(drift.review(day).is_err());
    assert!(drift.scheduled(day).is_err());
    let blocked = drift
        .check_schedule_with_pins(day, Schedule::default(), capture)
        .unwrap();
    assert!(!blocked.ready() && blocked.settings_pin.is_none());
    assert!(
        drift
            .compare_entra_groups("art", day, map.as_bytes(), report.as_bytes())
            .unwrap()
            .reconciled()
    );
    assert!(drift.audit(day).is_err());

    files[0].1 = original;
    let unguarded = workspace(&files[..4]).unwrap();
    assert!(unguarded.scheduled(day).is_ok());
    assert!(
        unguarded
            .run_schedule_with_ownership_pin(day, Schedule::default(), &ownership)
            .is_err()
    );
    let settings_only = SchedulePins {
        mapped: None,
        ..expected
    };
    assert!(
        unguarded
            .run_schedule_with_pins(day, Schedule::default(), settings_only)
            .is_err()
    );
    files[0].1 = &profile;
    assert!(workspace(&files[..5]).unwrap().audit(day).is_err());
    let stale = report.replace("2026-12-20", "2026-12-19");
    files[5].1 = &stale;
    assert!(
        workspace(&files)
            .unwrap()
            .compare_saved_groups("art", day)
            .is_err()
    );
    let other = format!("{map}\n");
    files[4].1 = &other;
    files[5].1 = report;
    let wrong_map = workspace(&files).unwrap();
    assert!(wrong_map.audit(day).is_err());
    assert!(
        wrong_map
            .compare_entra_groups("art", day, other.as_bytes(), report.as_bytes())
            .unwrap_err()
            .contains("reviewed SHA-256")
    );
    for invalid in [
        profile.replace(&pin, "bad"),
        profile.replace("map.toml", "groups.json"),
        profile.replace("owner = \"entra\"", "owner = \"manual\""),
        format!("group_check=['map.toml','{pin}','groups.json']\n{original}"),
        format!(
            "{profile}\n[direct_check]\nmap='map.toml'\nmap_sha256='{pin}'\nreport='roles.json'"
        ),
    ] {
        assert!(workspace(&[("seatwise.d/art.toml", &invalid)]).is_err());
    }
}

#[test]
fn saved_okta_check_blocks_swapped_links_and_binds_reviews_but_not_future_deliveries() {
    use seatwise::apps::grants::DirectComparison;
    use seatwise::apps::portfolio::{Schedule, SchedulePins};

    let day = jiff::civil::date(2026, 12, 20);
    let [people, grants, members] = directory_csvs(OKTA_EXAMPLE);
    let map = documented_block("Save `desk-map.toml`", "```toml");
    let report = documented_block(OKTA_EXAMPLE, "```json");
    let original = documented_block(OKTA_EXAMPLE, "```toml");
    let profile = format!(
        "{original}\n[direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='users.json'",
        digest(map)
    );
    let mut files = [
        ("seatwise.d/desk.toml", profile.as_str()),
        ("desk.csv", people),
        ("desk-grants.csv", grants),
        ("desk-members.csv", members),
        ("map.toml", map),
        ("users.json", report),
    ];
    let capture = SchedulePins {
        settings: Some(None),
        ..Default::default()
    };
    let saved = workspace(&files).unwrap();
    assert!(saved.ownership(day).unwrap().mapped_reconciled());
    assert!(
        saved
            .compare_saved_direct("desk", day)
            .unwrap()
            .reconciled()
    );
    let pin = saved
        .check_schedule_with_pins(day, Schedule::default(), capture)
        .unwrap()
        .settings_pin
        .unwrap();
    let expected = SchedulePins {
        settings: Some(pin.as_str()),
        ..Default::default()
    };
    let review_id = |w: &Workspace<'_>| {
        let bytes = w.records_audit(day, "desk").unwrap();
        let audit: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        audit["review_id"].as_str().unwrap().to_owned()
    };
    let edited = format!("{report}\n");
    files[5].1 = &edited;
    let updated = workspace(&files).unwrap();
    assert_ne!(review_id(&saved), review_id(&updated));
    assert!(
        updated
            .run_schedule_with_pins(day, Schedule::default(), expected)
            .is_ok()
    );
    let next_day: Vec<_> = files
        .iter()
        .map(|(name, text)| (*name, text.replace("2026-12-20", "2026-12-21")))
        .collect();
    let next = Workspace::from_files(next_day.iter().map(|(name, text)| (*name, text.as_bytes())))
        .unwrap();
    assert!(
        next.run_schedule_with_pins(day.tomorrow().unwrap(), Schedule::default(), expected)
            .is_ok()
    );
    let swapped = report
        .replace("desk-2", "temp")
        .replace("desk-1", "desk-2")
        .replace("temp", "desk-1");
    files[5].1 = &swapped;
    let blocked = workspace(&files).unwrap();
    let check = blocked
        .check_schedule_with_pins(day, Schedule::default(), capture)
        .unwrap();
    assert!(!check.ready() && check.settings_pin.is_none());
    assert!(blocked.scheduled(day).is_err());
    assert!(blocked.review(day).is_err());
    assert!(blocked.ownership(day).is_err());
    assert!(blocked.audit(day).is_err());
    let DirectComparison::Okta(counts) = blocked.compare_saved_direct("desk", day).unwrap() else {
        panic!("expected an Okta comparison");
    };
    assert_eq!(counts.different_account, 2);
    assert!(!counts.reconciled());
    assert_eq!(
        blocked
            .compare_okta_users("desk", day, map.as_bytes(), swapped.as_bytes())
            .unwrap()
            .different_account,
        2
    );
    files[0].1 = original;
    let unguarded = workspace(&files).unwrap();
    assert!(unguarded.scheduled(day).is_ok());
    assert!(unguarded.compare_saved_direct("desk", day).is_err());
    assert!(
        unguarded
            .run_schedule_with_pins(day, Schedule::default(), expected)
            .is_err()
    );
}

#[test]
fn grant_inbox_requires_separate_roots_and_unique_portable_csv_names() {
    let valid = "version=1\napplication='custom'\nworkspace='ops'\ninbox='incoming'\n\
        grant_inbox='daily'\ngrants={assignments='roles.csv',memberships='users.csv',group_links='links.csv',flat='extra.csv'}\n\
        access_checks='impact.csv'\n[policy]";
    let parse = |profile: &str| workspace(&[("seatwise.d/ops.toml", profile)]).is_ok();
    assert!(parse(valid));
    for name in [
        "",
        "/roles.csv",
        "./roles.csv",
        "a/b.csv",
        "a\\b.csv",
        "C:roles.csv",
        "../a.csv",
        "nul.csv",
        "COM1.csv",
        "Users.csv",
        "users.csv",
        "extra.csv",
        "links.csv",
        "impact.csv",
        "roles.csv.",
    ] {
        assert!(!parse(&valid.replace("roles.csv", name)), "{name}");
    }
    for root in ["", ".", "../daily", "incoming", "./incoming"] {
        assert!(!parse(&valid.replace("'daily'", &format!("'{root}'"))));
    }
    assert!(!parse(
        "version=1\napplication='custom'\nworkspace='ops'\ngrant_inbox='daily'\n[policy]"
    ));
    assert!(!parse(
        "version=1\napplication='figma'\nworkspace='ops'\nconfig='policy.toml'\ngrant_inbox='daily'\ngrants='roles.csv'"
    ));
}

#[test]
fn grant_inbox_checks_each_subscription_date_without_opening_unrelated_rosters() {
    use seatwise::apps::portfolio::{Schedule, SchedulePins};
    let today = jiff::civil::date(2026, 12, 21);
    let [people, roles, members] = directory_csvs(ENTRA_EXAMPLE);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let report = documented_block(ENTRA_EXAMPLE, "```json");
    let original = documented_block(ENTRA_EXAMPLE, "```toml");
    let profile = format!(
        "grant_inbox='directory'\n{original}\n[direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport_inbox='daily'",
        digest(map)
    );
    for invalid in [
        profile.replace("'daily'", "'./directory'"),
        profile.replace("'map.toml'", "'directory/map.toml'"),
    ] {
        assert!(workspace(&[("seatwise.d/art.toml", &invalid)]).is_err());
    }
    let mut files = [
        ("seatwise.d/art.toml", profile.as_str()),
        ("art.csv", people),
        ("directory/2026-12-20/art-roles.csv", roles),
        ("directory/2026-12-20/art-members.csv", members),
        ("map.toml", map),
        ("daily/assignments-2026-12-20.json", report),
        ("directory/2026-12-21/art-roles.csv", "broken"),
    ];
    let saved = workspace(&files).unwrap();
    let capture = SchedulePins {
        settings: Some(None),
        ..Default::default()
    };
    let pin = saved
        .check_schedule_with_pins(today, Schedule::default(), capture)
        .unwrap()
        .settings_pin
        .unwrap();
    assert!(
        saved
            .compare_saved_direct("art", today)
            .unwrap()
            .reconciled()
    );
    let other = "version=1\napplication='custom'\nworkspace='other'\ninbox='second'\n\
        grant_inbox='another'\ngrants='art-roles.csv'\n[policy]\nowner='okta'";
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let flat = format!(
        "{header}2026-12-21,custom,other,other@example.org,pro,okta,group,tenant,group-one\n"
    );
    let compare = |bytes: &str| {
        let mut inputs = files.to_vec();
        inputs.extend([
            ("seatwise.d/other.toml", other),
            ("second/people-2026-12-21.csv", "not a roster"),
            ("another/2026-12-21/art-roles.csv", bytes),
        ]);
        workspace(&inputs)
            .unwrap()
            .compare_saved_direct("art", today)
    };
    assert!(compare(&flat).unwrap().reconciled());
    assert!(compare(&flat.replace("12-21", "12-20")).is_err());
    assert!(
        compare(&flat.replace("custom,other,", "custom,art,"))
            .unwrap_err()
            .contains("incomplete grant coverage")
    );
    let moved = profile.replace("'directory'", "'another'");
    files[0].1 = &moved;
    files[2].0 = "another/2026-12-20/art-roles.csv";
    files[3].0 = "another/2026-12-20/art-members.csv";
    let redirected = workspace(&files).unwrap();
    assert!(redirected.scheduled(today).is_ok());
    assert!(
        redirected
            .run_schedule_with_pins(
                today,
                Schedule::default(),
                SchedulePins {
                    settings: Some(&pin),
                    ..Default::default()
                }
            )
            .is_err()
    );
}

#[test]
fn dated_provider_reports_follow_the_inventory_not_the_clock_or_newest_file() {
    use seatwise::apps::portfolio::{Schedule, SchedulePins};

    let today = jiff::civil::date(2026, 12, 21);
    let [people, roles, members] = directory_csvs(ENTRA_EXAMPLE);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let original = documented_block(ENTRA_EXAMPLE, "```toml");
    let profile = format!(
        "{original}\n[direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport_inbox='daily'",
        digest(map)
    );
    let yesterday = documented_block(ENTRA_EXAMPLE, "```json");
    let advance = |text: &str| text.replace("2026-12-20", "2026-12-21");
    let current = advance(yesterday);
    let changed = current.replace("grant-B", "grant-new");
    let mut files = [
        ("seatwise.d/art.toml", profile.as_str()),
        ("art.csv", people),
        ("art-roles.csv", roles),
        ("art-members.csv", members),
        ("map.toml", map),
        ("daily/assignments-2026-12-20.json", yesterday),
        ("daily/assignments-2026-12-21.json", &changed),
    ];
    let capture = SchedulePins {
        settings: Some(None),
        ..Default::default()
    };
    let first = workspace(&files).unwrap();
    assert!(
        first
            .compare_saved_direct("art", today)
            .unwrap()
            .reconciled()
    );
    let pin = first
        .check_schedule_with_pins(today, Schedule::default(), capture)
        .unwrap()
        .settings_pin
        .unwrap();
    let expected = SchedulePins {
        settings: Some(pin.as_str()),
        ..Default::default()
    };
    let (next, assignments, users) = (advance(&profile), advance(roles), advance(members));
    files[0].1 = &next;
    files[2].1 = &assignments;
    files[3].1 = &users;
    let missing = workspace(&files[..6]).unwrap();
    assert!(missing.scheduled(today).is_err());
    let drift = workspace(&files).unwrap();
    assert!(
        !drift
            .compare_saved_direct("art", today)
            .unwrap()
            .reconciled()
    );
    assert!(drift.ownership(today).is_err());
    assert!(
        drift
            .check_schedule_with_pins(today, Schedule::default(), capture)
            .unwrap()
            .settings_pin
            .is_none()
    );
    files[6].1 = yesterday;
    assert!(workspace(&files).unwrap().audit(today).is_err());
    files[6].1 = &current;
    let ready = workspace(&files).unwrap();
    ready
        .run_schedule_with_pins(today, Schedule::default(), expected)
        .unwrap();
    assert!(ready.ownership(today).unwrap().mapped_reconciled());
    let audit = ready.records_audit(today, "art").unwrap();
    files[5].1 = "damaged prior report";
    assert_eq!(
        workspace(&files)
            .unwrap()
            .records_audit(today, "art")
            .unwrap(),
        audit
    );
    let formatted = format!("{current}\n");
    files[6].1 = &formatted;
    assert_ne!(
        workspace(&files)
            .unwrap()
            .records_audit(today, "art")
            .unwrap(),
        audit
    );
    files[6].1 = &current;
    let relocated = next.replace("'daily'", "'elsewhere'");
    files[0].1 = &relocated;
    files[6].0 = "elsewhere/assignments-2026-12-21.json";
    let redirected = workspace(&files).unwrap();
    assert!(redirected.scheduled(today).is_ok());
    assert!(
        redirected
            .run_schedule_with_pins(today, Schedule::default(), expected)
            .is_err()
    );
    files[6].0 = "daily/assignments-2026-12-21.json";
    let moved = next.replace(
        "report_inbox='daily'",
        "report='daily/assignments-2026-12-21.json'",
    );
    files[0].1 = &moved;
    let fixed = workspace(&files).unwrap();
    assert!(fixed.scheduled(today).is_ok());
    assert!(
        fixed
            .run_schedule_with_pins(today, Schedule::default(), expected)
            .is_err()
    );
    for invalid in [
        format!("{profile}\nreport='report.json'"),
        profile.replace("report_inbox='daily'", ""),
        profile.replace("'daily'", "''"),
        profile.replace("map='map.toml'", "map='daily/map.toml'"),
        profile
            .replace("csv = \"art.csv\"", "inbox='daily'")
            .replace("as_of = \"2026-12-20\"", ""),
    ] {
        assert!(workspace(&[("seatwise.d/art.toml", &invalid)]).is_err());
    }
}

#[test]
fn saved_entra_check_requires_the_reviewed_map_and_same_day_protected_grants() {
    use seatwise::apps::grants::DirectComparison;

    let day = jiff::civil::date(2026, 12, 20);
    let [people, roles, members] = directory_csvs(ENTRA_EXAMPLE);
    let map = documented_block("Save `art-map.toml`", "```toml");
    let report = documented_block(ENTRA_EXAMPLE, "```json");
    let original = documented_block(ENTRA_EXAMPLE, "```toml");
    let pin = digest(map);
    let profile = format!(
        "{original}\n[direct_check]\nmap='map.toml'\nmap_sha256='{pin}'\nreport='roles.json'"
    );
    let mut files = [
        ("seatwise.d/art.toml", profile.as_str()),
        ("art.csv", people),
        ("art-roles.csv", roles),
        ("art-members.csv", members),
        ("map.toml", map),
        ("roles.json", report),
    ];
    let saved = workspace(&files).unwrap();
    assert!(saved.scheduled(day).is_ok());
    let missing = workspace(&files[..5]).unwrap();
    assert!(missing.audit(day).is_err());
    assert!(missing.compare_saved_direct("art", day).is_err());
    for invalid in [
        profile.replace(&pin, "not-a-pin"),
        profile.replace("map.toml", "roles.json"),
        profile.replace("owner = \"entra\"", "owner = \"manual\""),
        format!("direct_check=['map.toml','{pin}','roles.json']\n{original}"),
    ] {
        assert!(workspace(&[("seatwise.d/art.toml", &invalid)]).is_err());
    }
    let replacement = report.replace("grant-B", "grant-new");
    let stale = report.replace("2026-12-20", "2026-12-19");
    files[5].1 = &replacement;
    let replaced = workspace(&files).unwrap();
    assert!(replaced.audit(day).is_err());
    let DirectComparison::Entra(counts) = replaced.compare_saved_direct("art", day).unwrap() else {
        panic!("expected an Entra comparison");
    };
    assert_eq!((counts.matched, counts.replaced), (1, 1));
    files[5].1 = &stale;
    let expired = workspace(&files).unwrap();
    assert!(expired.audit(day).is_err());
    assert!(expired.compare_saved_direct("art", day).is_err());
    let changed = format!("{map}\n");
    files[4].1 = &changed;
    files[5].1 = report;
    let drift = workspace(&files).unwrap();
    assert!(drift.scheduled(day).is_err());
    assert!(
        drift
            .compare_saved_direct("art", day)
            .unwrap_err()
            .contains("reviewed SHA-256")
    );
    assert!(
        drift
            .compare_entra_roles("art", day, changed.as_bytes(), report.as_bytes())
            .unwrap_err()
            .contains("reviewed SHA-256")
    );
}

fn direct_archive(
    people: &str,
    roles: &str,
    members: &str,
) -> Result<seatwise::apps::portfolio::decisions::DecisionArchive, String> {
    use seatwise::apps::portfolio::decisions::Decision;
    let day = jiff::civil::date(2026, 12, 20);
    let host = workspace(&[
        (
            "seatwise.d/studio.toml",
            documented_block(GROUP_EXAMPLE, "```toml"),
        ),
        ("studio.csv", people),
        ("studio-roles.csv", roles),
        ("studio-members.csv", members),
    ])?;
    let mut review = host.decision_template(day)?;
    review
        .sheet
        .record("studio", 2, Decision::Accepted, Some("direct-case"))?;
    let (reply, pin) = review.sheet.export()?;
    host.archive_direct_decisions(day, &review.audit_json, &reply, &pin, false)
}

#[test]
fn provider_review_rechecks_the_original_workspace_and_a_separate_entra_report() {
    use seatwise::apps::portfolio::decisions::Decision;
    use seatwise::apps::verification::Snapshot;
    let day = jiff::civil::date(2026, 12, 20);
    let [people, grants, members] = directory_csvs(ENTRA_EXAMPLE);
    let people = people.replace("2026-12-18", "2025-05-01");
    let map = documented_block("Save `art-map.toml`", "```toml");
    let saved = documented_block(ENTRA_EXAMPLE, "```json");
    let original = documented_block(ENTRA_EXAMPLE, "```toml").replace(
        "licenses.pro.inactive = \"review\"",
        "coverage_days=180\nlicenses.pro={inactive='downgrade',target='basic'}",
    );
    let profile = format!(
        "{original}\n[direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='roles.json'",
        digest(map)
    );
    let mut files = [
        ("seatwise.d/art.toml", profile.as_str()),
        ("art.csv", people.as_str()),
        ("art-roles.csv", grants),
        ("art-members.csv", members),
        ("map.toml", map),
        ("roles.json", saved),
    ];
    let host = workspace(&files).unwrap();
    let mut review = host.decision_template(day).unwrap();
    review
        .sheet
        .record("art", 2, Decision::Accepted, Some("art-case"))
        .unwrap();
    let (reply, pin) = review.sheet.export().unwrap();
    let archive = host
        .archive_direct_decisions(day, &review.audit_json, &reply, &pin, false)
        .unwrap();
    let snapshot = Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        day,
        day,
    )
    .unwrap();
    let observations = |input: &str| {
        input
            .replace("studio", "art")
            .replace("team42", "art42")
            .replace("app-1", "art-1")
            .replace("app-2", "art-2")
            .replace("okta", "entra")
            .replace("west", "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
            .replace("person-1", "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
            .replace("person-2", "cccccccc-cccc-cccc-cccc-cccccccccccc")
            .replace("grant-a", "grant-A")
            .replace("grant-b", "grant-B")
            .replace("SNAPSHOT_PIN", &archive.snapshot_sha256)
    };
    let before = observations(group_csvs()[4]);
    let directory = observations(documented_block(DIRECT_EXAMPLE, "```json"));
    let check = |workspace: &Workspace<'_>, date, app: &str, report: &str, pin: &str| {
        workspace.provider_review(
            date,
            &snapshot,
            app.as_bytes(),
            directory.as_bytes(),
            report.as_bytes(),
            pin,
        )
    };
    let fresh = format!("{saved}\n");
    let pin = digest(&fresh);
    assert_eq!(
        check(&host, day, &before, &fresh, &pin).unwrap(),
        snapshot
            .checked_direct_review(day, before.as_bytes(), directory.as_bytes())
            .unwrap()
    );
    assert!(check(&host, day, &before, saved, &pin).is_err());
    assert!(check(&host, day.tomorrow().unwrap(), &before, &fresh, &pin).is_err());
    assert!(check(&host, day, &observations(group_csvs()[3]), &fresh, &pin).is_err());
    for changed in [
        fresh.replace("grant-B", "replacement"),
        fresh.replace("2026-12-20", "2026-12-19"),
        documented_block(ENTRA_GROUPS, "```json").to_owned(),
    ] {
        assert!(check(&host, day, &before, &changed, &digest(&changed)).is_err());
    }
    // The fresh report is valid in its own right, but cannot replace the saved bytes.
    files[5].1 = &fresh;
    let updated = workspace(&files).unwrap();
    assert!(
        updated
            .compare_saved_direct("art", day)
            .unwrap()
            .reconciled()
    );
    assert!(
        check(&updated, day, &before, &fresh, &pin)
            .unwrap_err()
            .contains("reviewed evidence changed")
    );
    files[0].1 = &original;
    assert!(check(&workspace(&files[..4]).unwrap(), day, &before, &fresh, &pin).is_err());
}

fn replay_provider_downgrade(okta: bool, groups: bool) {
    use seatwise::apps::portfolio::decisions::Decision;
    use seatwise::apps::verification::{ProviderEvidence, Replay, Snapshot};
    use serde_json::{Value, json};

    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let (key, example, grouped, grant_file, mapping) = if okta {
        (
            "desk",
            OKTA_EXAMPLE,
            OKTA_GROUPS,
            "desk-grants.csv",
            "Save `desk-map.toml`",
        )
    } else {
        (
            "art",
            ENTRA_EXAMPLE,
            ENTRA_GROUPS,
            "art-roles.csv",
            "Save `art-map.toml`",
        )
    };
    let [people, direct, personal] = directory_csvs(example);
    let [roles, members] = if groups {
        directory_csvs(grouped)
    } else {
        [direct, personal]
    };
    let map = documented_block(mapping, "```toml");
    let before = documented_block(if groups { grouped } else { example }, "```json");
    let profile = documented_block(example, "```toml").replace(
        "licenses.pro.inactive = \"review\"",
        "coverage_days=180\nlicenses.pro={inactive='downgrade',target='basic'}",
    );
    let check = if groups {
        "group_check"
    } else {
        "direct_check"
    };
    let profile = format!(
        "{profile}\n[{check}]\nmap='map.toml'\nmap_sha256='{}'\nreport='provider.json'",
        digest(map)
    );
    let files = [
        (format!("seatwise.d/{key}.toml"), profile),
        (
            format!("{key}.csv"),
            people.replace("2026-12-18", "2025-05-01"),
        ),
        (grant_file.to_owned(), roles.to_owned()),
        (format!("{key}-members.csv"), members.to_owned()),
        ("map.toml".to_owned(), map.to_owned()),
        ("provider.json".to_owned(), before.to_owned()),
    ];
    let host =
        Workspace::from_files(files.iter().map(|(k, v)| (k.as_str(), v.as_bytes()))).unwrap();
    let mut review = host.decision_template(day).unwrap();
    review
        .sheet
        .record(key, 2, Decision::Accepted, Some("example-case"))
        .unwrap();
    let (reply, pin) = review.sheet.export().unwrap();
    let archive = if groups {
        host.archive_group_decisions(day, &review.audit_json, &reply, &pin, false)
    } else {
        host.archive_direct_decisions(day, &review.audit_json, &reply, &pin, false)
    }
    .unwrap();
    let parse = |date| {
        Snapshot::parse_pinned(
            &archive.snapshot_json,
            &archive.snapshot_sha256,
            &archive.worklist_json,
            None,
            date,
            date,
        )
        .unwrap()
    };
    let adapt = |text: &str| {
        let text = text
            .replace("SNAPSHOT_PIN", &archive.snapshot_sha256)
            .replace("studio", key)
            .replace("team42", &format!("{key}42"))
            .replace("app-", &format!("{key}-"));
        if okta {
            text.replace("lea@", "rio@")
                .replace("ira@", "ani@")
                .replace("west", "seatwise-example.okta.com")
                .replace("person-1", "00uExampleA")
                .replace("person-2", "00uExampleB")
                .replace("grant-a", "grant-one")
                .replace("grant-b", "grant-two")
                .replace("group-pro", "00gExamplePro")
                .replace("group-basic", "00gExampleBasic")
        } else {
            text.replace("okta", "entra")
                .replace("west", "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
                .replace("person-1", "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
                .replace("person-2", "cccccccc-cccc-cccc-cccc-cccccccccccc")
                .replace("grant-a", "grant-A")
                .replace("grant-b", "grant-B")
                .replace("group-pro", "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee")
                .replace("group-basic", "ffffffff-ffff-ffff-ffff-ffffffffffff")
        }
    };
    let later = |text: &str| text.replace("2026-12-20", "2026-12-21");
    let app = adapt(group_csvs()[4]);
    let actual = later(&adapt(group_csvs()[3]));
    let mut directory: Value = serde_json::from_str(documented_block(
        if groups {
            GROUP_EXAMPLE
        } else {
            DIRECT_EXAMPLE
        },
        "```json",
    ))
    .unwrap();
    let original = if groups {
        let mut prior = directory.clone();
        prior["observations"][0]["direct_groups"] = json!(["group-pro"]);
        prior["observations"][0]["effective_groups"] = json!(["group-pro"]);
        prior
    } else {
        let prior = directory.clone();
        directory["observations"][0]["direct_licenses"] = json!(["basic"]);
        directory["observations"][0]["effective_licenses"] = json!(["basic"]);
        prior
    };
    let original = adapt(&original.to_string());
    let observed = later(&adapt(&directory.to_string()));
    let route = |fresh: &str| {
        host.provider_handoff(
            day,
            &parse(day),
            app.as_bytes(),
            original.as_bytes(),
            fresh.as_bytes(),
            &digest(fresh),
        )
    };
    if groups || okta {
        let changed = match (okta, groups) {
            (true, true) => before.replace("\"priority\":1", "\"priority\":2"),
            (true, false) => before.replace("PROVISIONED", "ACTIVE"),
            _ => before.replace("link-A", "new-link"),
        };
        assert!(
            route(&changed)
                .unwrap_err()
                .contains("changed since review")
        );
    }
    let fresh = format!("{before}\n");
    let (routing, pins) = route(&fresh).unwrap();
    let review_pin = digest(serde_json::to_vec_pretty(&routing).unwrap());
    assert_eq!(review_pin, pins.review_sha256);
    let (same_route, other) = route(before).unwrap();
    assert_eq!(same_route, routing);
    assert_ne!(pins.handoff_sha256, other.handoff_sha256);
    let replay = |csv: &str| {
        let snapshot = parse(next);
        let comparison = if groups {
            snapshot.compare_groups(csv.as_bytes(), observed.as_bytes())
        } else {
            snapshot.compare_direct(csv.as_bytes(), observed.as_bytes())
        }
        .unwrap();
        let (receipt, pin) = comparison.export().unwrap();
        Replay::parse_pinned(
            &archive.snapshot_json,
            &archive.snapshot_sha256,
            &archive.worklist_json,
            &receipt,
            &pin,
            next.tomorrow().unwrap(),
        )
        .unwrap()
    };
    let run = |csv: &str, prior: &str, post: &str, pin: &str| {
        replay(csv).check_provider(
            csv.as_bytes(),
            observed.as_bytes(),
            app.as_bytes(),
            original.as_bytes(),
            &review_pin,
            ProviderEvidence {
                map: map.as_bytes(),
                map_sha256: pin,
                before: prior.as_bytes(),
                before_sha256: &digest(prior),
                after: post.as_bytes(),
                after_sha256: &digest(post),
            },
        )
    };
    let stale = later(before);
    let mut post: Value = serde_json::from_str(&stale).unwrap();
    if groups {
        let source = &mut post["groups"][0];
        source["total"] = json!(0);
        let member = source["pages"][0]["value"]
            .as_array_mut()
            .unwrap()
            .pop()
            .unwrap();
        let target = &mut post["groups"][1];
        target["total"] = json!(2);
        target["pages"][0]["value"]
            .as_array_mut()
            .unwrap()
            .push(member);
    }
    if okta {
        let user = if groups {
            &mut post["users"]["pages"][0]["value"][1]
        } else {
            &mut post["pages"][1]["value"][0]
        };
        user["profile"]["licenseTier"] = json!("Basic");
    } else if !groups {
        post["pages"][1]["value"][0]["appRoleId"] = json!("22222222-2222-2222-2222-222222222222");
    }
    let after = post.to_string();
    let bound = |prior: &str, mapping: &str, post: &str, pins| {
        replay(&actual).check_provider_handoff(
            actual.as_bytes(),
            observed.as_bytes(),
            app.as_bytes(),
            original.as_bytes(),
            pins,
            ProviderEvidence {
                map: mapping.as_bytes(),
                map_sha256: &digest(mapping),
                before: prior.as_bytes(),
                before_sha256: &digest(prior),
                after: post.as_bytes(),
                after_sha256: &digest(post),
            },
        )
    };
    assert!(bound(&fresh, map, &after, &pins).unwrap().exact_match());
    assert!(!bound(&fresh, map, &stale, &pins).unwrap().exact_match());
    for mismatch in [
        bound(before, map, &after, &pins),
        bound(&fresh, map, &after, &other),
        bound(&fresh, &format!("{map}\n"), &after, &pins),
    ] {
        assert!(mismatch.unwrap_err().contains("provider handoff"));
    }
    let check = |report: &str| run(&actual, before, report, &digest(map));
    let success = check(&after).unwrap();
    assert!(success.exact_match());
    if okta {
        // A real post-change transition is not a substitute pre-change report.
        let updated = after.replace("PROVISIONED", "ACTIVE");
        assert_ne!(updated, after);
        assert!(check(&updated).unwrap().exact_match());
        assert!(bound(&fresh, map, &updated, &pins).unwrap().exact_match());
    }
    assert_eq!(
        (
            success.before_provider.matched,
            success.after_provider.matched
        ),
        (2, 2)
    );
    let lingering = check(&stale).unwrap();
    assert_eq!(
        (
            lingering.effective.needs_review,
            lingering.after_provider.differs
        ),
        (0, 1)
    );
    assert!(!lingering.exact_match());
    let prior = after.replace("2026-12-21", "2026-12-20");
    let wrong = run(&actual, &prior, &after, &digest(map)).unwrap();
    assert_eq!(wrong.before_provider.differs, 1);
    assert!(!wrong.exact_match());
    let promoted = actual.replace("basic,true,true,false", "basic,true,true,true");
    assert!(
        !run(&promoted, before, &after, &digest(map))
            .unwrap()
            .exact_match()
    );
    assert!(check(before).is_err());
    assert!(run(&actual, before, &after, &digest("wrong map")).is_err());
    if groups {
        let mut changed = post.clone();
        if okta {
            changed["pages"][1]["value"][0]["priority"] = json!(2);
        } else {
            changed["roles"]["pages"][0]["value"][1]["id"] = json!("new-link");
            changed["groups"][0]["appRoleAssignments"][0]["id"] = json!("new-link");
        }
        let empty = check(&changed.to_string()).unwrap();
        assert_eq!(
            (
                empty.after_provider.matched,
                empty.after_provider.changed_groups
            ),
            (2, 1)
        );
        assert!(!empty.exact_match());
        let mut missing = post.clone();
        missing["groups"].as_array_mut().unwrap().remove(0);
        if okta {
            missing["total"] = json!(1);
            missing["pages"][1]["value"] = json!([]);
        } else {
            missing["roles"]["total"] = json!(1);
            missing["roles"]["pages"][0]["value"]
                .as_array_mut()
                .unwrap()
                .pop();
        }
        let missing = check(&missing.to_string()).unwrap();
        assert_eq!(missing.after_provider.matched, 2);
        assert_eq!(missing.after_provider.missing_groups, 1);
        assert!(!missing.exact_match());
        let replaced = if okta {
            after.replace("00gExamplePro", "00gExampleOther")
        } else {
            after.replace(
                "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
                "77777777-7777-7777-7777-777777777777",
            )
        };
        let replaced = check(&replaced).unwrap().after_provider;
        assert_eq!(
            (replaced.missing_groups, replaced.unexpected_groups),
            (1, 1)
        );
        let mut overlap = post.clone();
        overlap["groups"][0]["total"] = json!(1);
        overlap["groups"][0]["pages"][0]["value"] =
            json!([post["groups"][1]["pages"][0]["value"][1]]);
        assert!(check(&overlap.to_string()).is_err());
        post["groups"][0]["dedicated"] = json!(false);
        assert!(check(&post.to_string()).is_err());
    }
    let changed = if okta {
        after.replace("desk-2", "wrong-account")
    } else if groups {
        after.replace(
            "cccccccc-cccc-cccc-cccc-cccccccccccc",
            "99999999-9999-9999-9999-999999999999",
        )
    } else {
        after.replace("grant-B", "replacement")
    };
    let protected = check(&changed).unwrap();
    assert_eq!(protected.after_provider.matched, 1);
    assert!(!protected.exact_match());
}

#[test]
fn provider_replay_checks_personal_grants_and_downstream_accounts_across_dates() {
    replay_provider_downgrade(true, false);
    replay_provider_downgrade(false, false);
}

#[test]
fn provider_replay_retains_empty_group_bindings_and_rejects_unrelated_changes() {
    replay_provider_downgrade(true, true);
    replay_provider_downgrade(false, true);
}

#[test]
fn direct_capture_binds_personal_grants_including_the_protected_destination_holder() {
    let [people, groups, group_members, ..] = group_csvs();
    let [roles, members] = directory_csvs(DIRECT_EXAMPLE);
    let archive = direct_archive(people, roles, members).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&archive.snapshot_json).unwrap();
    let directory = &data["profiles"]["studio"]["directory"];
    assert_eq!(
        directory["direct_grants"],
        serde_json::json!({"app-1":"grant-a", "app-2":"grant-b"})
    );
    assert!(directory.get("groups").is_none());
    assert!(direct_archive(people, groups, group_members).is_err());
    for drift in [
        roles.replace("grant-b,okta,direct", "grant-b,okta,group"),
        roles.replace("grant-b,okta,direct", "grant-b,okta,dynamic"),
        format!("{roles}2026-12-20,west,grant-b,okta,direct,gong,sales,paid\n"),
    ] {
        assert!(direct_archive(people, &drift, members).is_err());
    }
    assert!(
        direct_archive(
            people,
            roles,
            &members.replace("ira@example.com,false", "ira@example.com,true")
        )
        .is_err()
    );
    assert!(direct_archive(&people.replace("person-2", "another-id"), roles, members).is_err());
    let first = |csv: &str| csv.lines().take(2).collect::<Vec<_>>().join("\n");
    assert!(direct_archive(&first(people), &first(roles), &first(members)).is_err());
    let extra = format!(
        "{people}team42,app-3,ali@example.com,pro,2025-01-01,false,west,person-3,2025-02-01\n"
    );
    let more = format!("{roles}2026-12-20,west,grant-c,okta,direct,custom,studio,pro\n");
    let expanded = format!("{members}2026-12-20,west,grant-c,person-3,ali@example.com,false\n");
    assert!(matches!(direct_archive(&extra, &more, &expanded), Err(e) if e.contains("pending")));
    let protected = extra.replace("false,west,person-3", "true,west,person-3");
    assert!(direct_archive(&protected, &more, &expanded).is_ok());
    assert!(direct_archive(&protected.replace("app-3", "APP-1"), &more, &expanded).is_err());
}

#[test]
fn direct_review_needs_unchanged_personal_assignments_and_independent_effective_tiers() {
    use seatwise::apps::verification::{Coverage, Replay, Snapshot};
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let next = day.tomorrow().unwrap();
    let [people, _, _, after, before] = group_csvs();
    let [roles, members] = directory_csvs(DIRECT_EXAMPLE);
    let archive = direct_archive(people, roles, members).unwrap();
    let parse = |date| {
        Snapshot::parse_pinned(
            &archive.snapshot_json,
            &archive.snapshot_sha256,
            &archive.worklist_json,
            None,
            date,
            date,
        )
        .unwrap()
    };
    let snapshot = parse(day);
    let raw = documented_block(DIRECT_EXAMPLE, "```json")
        .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
    let before = before.as_bytes();
    let original: Value = serde_json::from_str(&raw).unwrap();
    let check = |app: &[u8], report: &Value| {
        snapshot.checked_direct_review(day, app, report.to_string().as_bytes())
    };
    let review = snapshot
        .checked_direct_review(day, before, raw.as_bytes())
        .unwrap();
    let pin = digest(serde_json::to_vec_pretty(&review).unwrap());
    assert_eq!(review["grant_id"], "grant-a");
    assert_eq!(review["before_directory_sha256"], digest(&raw));
    for private in ["app-2", "grant-b", "person-2", "direct-case", "@"] {
        assert!(!review.to_string().contains(private));
    }
    let blank = snapshot.directory_template().unwrap();
    assert_eq!(blank["observations"][1]["user_id"], "app-2");
    assert!(!blank.to_string().contains("grant-a"));
    assert!(blank["observations"][0]["direct_licenses"].is_null());
    assert!(check(before, &blank).is_err());
    assert!(check(after.as_bytes(), &original).is_err());
    assert!(snapshot.templates(Coverage::Selection).is_err());
    assert!(snapshot.group_review(day).is_err());
    assert!(snapshot.compare_groups(before, raw.as_bytes()).is_err());
    for (path, value) in [
        ("/observations/0/directory_user_id", json!("person-2")),
        ("/observations/1/user_id", json!("app-1")),
        ("/observations/1/grant_ids", json!(["GRANT-A"])),
        ("/observations/1/direct_licenses", json!(["basic", "basic"])),
        (
            "/observations/1",
            json!([
                "app-2",
                "person-2",
                true,
                true,
                false,
                true,
                true,
                ["grant-b"],
                ["basic"],
                ["basic"]
            ]),
        ),
        ("/supports_in_place", json!(false)),
        ("/complete", json!(false)),
        ("/authority_id", json!("east")),
        ("/owner", json!("entra")),
        ("/account", json!("other")),
        ("/snapshot_sha256", json!(pin)),
        ("/as_of", json!("2026-12-21")),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(check(before, &invalid).is_err(), "{path}");
    }
    let later = parse(next);
    let app = after.replace("2026-12-20", "2026-12-21");
    let mut post = original.clone();
    post["as_of"] = json!("2026-12-21");
    post["observations"][0]["direct_licenses"] = json!(["basic"]);
    post["observations"][0]["effective_licenses"] = json!(["basic"]);
    let compare = |data: &Value| {
        later
            .compare_direct(app.as_bytes(), data.to_string().as_bytes())
            .unwrap()
    };
    assert_eq!(compare(&post).matched, 2);
    assert!(
        later
            .checked_direct_review(next, before, raw.as_bytes())
            .is_err()
    );
    for (path, value) in [
        ("/observations/0/grant_ids", json!(["replacement"])),
        ("/observations/0/grant_ids", json!(["grant-a", "other"])),
        ("/observations/0/direct_licenses", json!([])),
        (
            "/observations/0/effective_licenses",
            json!(["pro", "basic"]),
        ),
        ("/observations/0/direct_only", json!(false)),
        ("/observations/0/isolated", json!(false)),
        ("/observations/1/identity_active", json!(false)),
        ("/observations/1/app_assigned", json!(false)),
        ("/observations/1/admin", json!(true)),
    ] {
        let mut drift = original.clone();
        *drift.pointer_mut(path).unwrap() = value.clone();
        assert!(check(before, &drift).is_err(), "{path}");
        let mut wrong = post.clone();
        *wrong.pointer_mut(path).unwrap() = value;
        assert_eq!(compare(&wrong).needs_review, 1, "{path}");
    }
    let promoted = app.replace(
        "ira@example.com,basic,true,true,false",
        "ira@example.com,basic,true,true,true",
    );
    let mismatch = later
        .compare_direct(promoted.as_bytes(), post.to_string().as_bytes())
        .unwrap();
    let result = &mismatch.receipt["profiles"]["studio"];
    assert_eq!(result["directory_records"]["3"], "matches");
    assert_eq!(result["records"]["3"], "differs");
    post["observations"].as_array_mut().unwrap().pop();
    let (receipt, digest) = compare(&post).export().unwrap();
    let replay = Replay::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        &receipt,
        &digest,
        next.tomorrow().unwrap(),
    )
    .unwrap();
    let bytes = post.to_string();
    let reproduce = |text: &str, before_json: &str| {
        replay.check_direct_with_review(
            app.as_bytes(),
            text.as_bytes(),
            before,
            before_json.as_bytes(),
            &pin,
        )
    };
    let summary = reproduce(&bytes, &raw).unwrap();
    assert_eq!(
        summary.applications["custom"]
            .unselected
            .as_ref()
            .unwrap()
            .incomplete,
        1
    );
    assert!(reproduce(&bytes, &format!("{raw}\n")).is_err());
    assert!(reproduce(&format!("{bytes}\n"), &raw).is_err());
    assert!(
        replay
            .check_groups(app.as_bytes(), bytes.as_bytes())
            .is_err()
    );
}

#[test]
fn group_snapshot_requires_a_closed_review_and_a_dedicated_populated_destination() {
    use seatwise::apps::portfolio::decisions::Decision;
    let day = jiff::civil::date(2026, 12, 20);
    let profile = documented_block(GROUP_EXAMPLE, "```toml");
    let [people, roles, members, ..] = group_csvs();
    let capture = |profile: &str, people: &str, roles: &str, members: &str| {
        let host = workspace(&[
            ("seatwise.d/studio.toml", profile),
            ("studio.csv", people),
            ("studio-roles.csv", roles),
            ("studio-members.csv", members),
        ])
        .unwrap();
        let mut review = host.decision_template(day).unwrap();
        review
            .sheet
            .record("studio", 2, Decision::Accepted, Some("case-42"))
            .unwrap();
        let (reply, pin) = review.sheet.export().unwrap();
        host.archive_group_decisions(day, &review.audit_json, &reply, &pin, false)
    };
    let valid = capture(profile, people, roles, members).unwrap();
    for alternate in [
        format!("{roles}2026-12-20,west,group-basic,okta,group,gong,sales,paid\n"),
        roles.replace("group-basic,okta,group", "group-basic,okta,direct"),
        roles.replace("group-basic,okta,group", "group-basic,okta,dynamic"),
    ] {
        assert!(capture(profile, people, &alternate, members).is_err());
    }
    assert!(
        capture(
            profile,
            people,
            roles,
            &members.replace("ira@example.com,false", "ira@example.com,true")
        )
        .is_err()
    );
    assert!(
        capture(
            profile,
            &people.replace("person-2", "other"),
            roles,
            members
        )
        .is_err()
    );
    let extra = format!("{members}2026-12-20,west,group-pro,person-3,ali@example.com,false\n");
    let more = format!(
        "{people}team42,app-3,ali@example.com,pro,2025-01-01,false,west,person-3,2025-02-01\n"
    );
    assert!(matches!(capture(profile, &more, roles, &extra), Err(e) if e.contains("pending")));
    let split = format!("{roles}2026-12-20,west,other,okta,group,custom,studio,basic\n");
    assert!(
        capture(
            profile,
            &more.replace(",pro,2025-01", ",basic,2025-01"),
            &split,
            &extra.replace("group-pro,person-3", "other,person-3")
        )
        .is_err()
    );
    let empty = |csv: &str| csv.lines().take(2).collect::<Vec<_>>().join("\n");
    assert!(capture(profile, &empty(people), &empty(roles), &empty(members)).is_err());
    let release = profile.replace(
        "inactive = \"downgrade\", target = \"basic\"",
        "inactive = \"unassign\"",
    );
    assert!(capture(&release, people, roles, members).is_err());
    assert!(
        !String::from_utf8(valid.worklist_json)
            .unwrap()
            .contains("person-1")
    );
}

fn group_decisions(day: jiff::civil::Date) -> (Workspace<'static>, Vec<u8>, Vec<u8>, String) {
    use seatwise::apps::portfolio::decisions::Decision;
    let [people, roles, members, ..] = group_csvs();
    let host = workspace(&[
        (
            "seatwise.d/studio.toml",
            documented_block(GROUP_EXAMPLE, "```toml"),
        ),
        ("studio.csv", people),
        ("studio-roles.csv", roles),
        ("studio-members.csv", members),
    ])
    .unwrap();
    let mut review = host.decision_template(day).unwrap();
    review
        .sheet
        .record("studio", 2, Decision::Accepted, Some("case-42"))
        .unwrap();
    let (reply, pin) = review.sheet.export().unwrap();
    (host, review.audit_json, reply, pin)
}

#[test]
fn directory_template_requires_independent_bindings_and_people_even_after_sync() {
    use seatwise::apps::verification::Snapshot;
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let sync = day.tomorrow().unwrap();
    let (host, audit, reply, pin) = group_decisions(day);
    let archive = host
        .archive_group_decisions(day, &audit, &reply, &pin, false)
        .unwrap();
    let snapshot = Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        sync,
        sync,
    )
    .unwrap();
    let mut template = snapshot.directory_template().unwrap();
    let [_, _, _, after, _] = group_csvs();
    let app = after.replace("2026-12-20", "2026-12-21");
    let compare =
        |file: &Value| snapshot.compare_groups(app.as_bytes(), file.to_string().as_bytes());
    assert_eq!(template["as_of"], "2026-12-21");
    assert_eq!(template["complete"], false);
    assert!(compare(&template).is_err());
    let mut evidence: Value = serde_json::from_str(
        &documented_block(GROUP_EXAMPLE, "```json")
            .replace("SNAPSHOT_PIN", &archive.snapshot_sha256)
            .replace("2026-12-20", "2026-12-21"),
    )
    .unwrap();
    for (list, key) in [("bindings", "license"), ("observations", "user_id")] {
        let records = evidence[list].as_array_mut().unwrap();
        records.sort_by_key(|row| row[key].as_str().unwrap().to_owned());
        let blanks = template[list].as_array_mut().unwrap();
        assert_eq!(blanks.len(), records.len());
        for (blank, row) in blanks.iter_mut().zip(records) {
            assert_eq!(blank[key], row[key]);
            for (field, value) in blank.as_object_mut().unwrap() {
                if field != key {
                    assert_eq!(*value, json!(null));
                    *value = row[field.as_str()].clone();
                }
            }
        }
    }
    assert!(compare(&template).is_err());
    template["complete"] = json!(true);
    assert_eq!(template, evidence);
    assert_eq!(compare(&template).unwrap().matched, 2);
    template["observations"][1]["direct_groups"] = json!([]);
    assert_eq!(compare(&template).unwrap().needs_review, 1);
    template["observations"][1]["direct_groups"] = json!(null);
    assert!(compare(&template).is_err());
}

#[test]
fn checked_group_routing_requires_the_original_state_on_both_sides() {
    use seatwise::apps::verification::Snapshot;
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let (host, audit, reply, pin) = group_decisions(day);
    let archive = host
        .archive_group_decisions(day, &audit, &reply, &pin, false)
        .unwrap();
    let snapshot = Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        day,
        day,
    )
    .unwrap();
    let [_, _, _, after, before] = group_csvs();
    let post = documented_block(GROUP_EXAMPLE, "```json")
        .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
    let mut directory: Value = serde_json::from_str(&post).unwrap();
    for field in ["direct_groups", "effective_groups"] {
        directory["observations"][0][field] = json!(["group-pro"]);
    }
    let original = directory.to_string();
    let check = |app: &str, groups: &str| {
        snapshot.checked_group_review(day, app.as_bytes(), groups.as_bytes())
    };
    assert!(check(before, &snapshot.directory_template().unwrap().to_string()).is_err());
    let checked = check(before, &original).unwrap();
    let mut expected = snapshot.group_review(day).unwrap();
    expected["version"] = json!(2);
    expected["before_app_sha256"] = json!(digest(before));
    expected["before_directory_sha256"] = json!(digest(&original));
    assert_eq!(checked, expected);
    assert_eq!(
        snapshot
            .compare_groups(before.as_bytes(), original.as_bytes())
            .unwrap()
            .needs_review,
        1
    );
    assert!(check(after, &original).is_err());
    assert!(check(before, &post).is_err());
    assert!(
        snapshot
            .checked_group_review(
                day.tomorrow().unwrap(),
                before.as_bytes(),
                original.as_bytes()
            )
            .is_err()
    );
    for csv in [
        before
            .lines()
            .filter(|s| !s.contains("lea@example.com,basic"))
            .collect::<Vec<_>>()
            .join("\n"),
        before.replace("basic,false,true", "basic,true,true"),
        before.replace(
            "ira@example.com,basic,true,true,false",
            "ira@example.com,basic,true,true,true",
        ),
        before.replace("2026-12-20", "2026-12-19"),
    ] {
        assert!(check(&csv, &original).is_err());
    }
    for (path, value) in [
        (
            "/observations/0/effective_groups",
            json!(["group-pro", "group-basic"]),
        ),
        ("/observations/1/direct_groups", json!([])),
        ("/bindings/1/dedicated_static", json!(false)),
        ("/observations/1/group_only", json!(false)),
    ] {
        let mut changed = directory.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(check(before, &changed.to_string()).is_err(), "{path}");
    }
    directory["bindings"].as_array_mut().unwrap().pop();
    assert!(check(before, &directory.to_string()).is_err());
}

#[test]
fn group_overlap_requires_both_grants_and_only_the_destination_seat() {
    use seatwise::apps::verification::{GroupOverlap, Snapshot};
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let (host, audit, reply, pin) = group_decisions(day);
    let archive = host
        .archive_group_decisions(day, &audit, &reply, &pin, false)
        .unwrap();
    let snapshot = Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        day,
        day,
    )
    .unwrap();
    let [_, _, _, effective, before] = group_csvs();
    let final_groups = documented_block(GROUP_EXAMPLE, "```json")
        .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
    let mut groups: Value = serde_json::from_str(&final_groups).unwrap();
    for field in ["direct_groups", "effective_groups"] {
        groups["observations"][0][field] = json!(["group-pro"]);
    }
    let original = groups.to_string();
    let routing = snapshot
        .checked_group_review(day, before.as_bytes(), original.as_bytes())
        .unwrap();
    let review = digest(serde_json::to_vec_pretty(&routing).unwrap());
    groups["observations"][0]["direct_groups"] = json!(["group-basic", "group-pro"]);
    groups["observations"][0]["effective_groups"] = json!(["group-pro", "group-basic"]);
    let overlap = groups.to_string();
    let check = |today, csv: &str, directory: &str, review_sha256: &str| {
        snapshot.check_group_overlap(
            today,
            GroupOverlap {
                before_app: before.as_bytes(),
                before_directory: original.as_bytes(),
                review_sha256,
                overlap_app: csv.as_bytes(),
                overlap_directory: directory.as_bytes(),
            },
        )
    };
    let (bytes, pin) = check(day, effective, &overlap, &review.to_uppercase()).unwrap();
    assert_eq!(pin, digest(&bytes));
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({
            "kind":"directory_group_overlap_check", "version":1, "as_of":"2026-12-20",
            "assignments":2, "group_review_sha256":review,
            "overlap_app_sha256":digest(effective), "overlap_directory_sha256":digest(&overlap),
        })
    );
    assert_eq!(
        snapshot
            .compare_groups(effective.as_bytes(), overlap.as_bytes())
            .unwrap()
            .needs_review,
        1
    );
    assert!(
        snapshot
            .checked_group_review(day, before.as_bytes(), overlap.as_bytes())
            .is_err()
    );
    assert!(check(day, effective, &overlap, &pin).is_err());
    assert!(check(day.tomorrow().unwrap(), effective, &overlap, &review).is_err());
    assert!(check(day, effective, &original, &review).is_err());
    assert!(check(day, effective, &final_groups, &review).is_err());
    for csv in [
        before.to_owned(),
        effective.replace("pro,false", "pro,true"),
        effective.replace("2026-12-20", "2026-12-19"),
        effective.replace(
            "ira@example.com,basic,true,true",
            "ira@example.com,basic,true,false",
        ),
        effective
            .lines()
            .filter(|line| !line.contains(",pro,"))
            .collect::<Vec<_>>()
            .join("\n"),
    ] {
        assert!(check(day, &csv, &overlap, &review).is_err());
    }
    for (path, value) in [
        ("/observations/0/direct_groups", json!(["group-basic"])),
        ("/observations/0/effective_groups", json!(["group-pro"])),
        (
            "/observations/0/direct_groups",
            json!(["group-pro", "group-basic", "other"]),
        ),
        ("/observations/0/identity_active", json!(false)),
        (
            "/observations/1/effective_groups",
            json!(["group-basic", "group-pro"]),
        ),
        ("/observations/1/app_assigned", json!(false)),
        ("/observations/1/directory_user_id", json!("replacement")),
        ("/observations", json!([groups["observations"][0]])),
        ("/bindings/0/dedicated_static", json!(false)),
        ("/bindings", json!([groups["bindings"][0]])),
        ("/as_of", json!("2026-12-19")),
    ] {
        let mut changed = groups.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(
            check(day, effective, &changed.to_string(), &review).is_err(),
            "{path}"
        );
    }
}

#[test]
fn historical_group_routing_checks_capture_day_even_after_later_sync() {
    use seatwise::apps::verification::{Replay, Snapshot};
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let sync = day.tomorrow().unwrap();
    let (host, audit, reply, pin) = group_decisions(day);
    let archive = host
        .archive_group_decisions(day, &audit, &reply, &pin, false)
        .unwrap();
    let parse = |on| {
        Snapshot::parse_pinned(
            &archive.snapshot_json,
            &archive.snapshot_sha256,
            &archive.worklist_json,
            None,
            on,
            on,
        )
        .unwrap()
    };
    let [_, _, _, after, before] = group_csvs();
    let post = documented_block(GROUP_EXAMPLE, "```json")
        .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
    let mut pre: Value = serde_json::from_str(&post).unwrap();
    for field in ["direct_groups", "effective_groups"] {
        pre["observations"][0][field] = json!(["group-pro"]);
    }
    let pre = pre.to_string();
    let snapshot = parse(day);
    let checked = snapshot
        .checked_group_review(day, before.as_bytes(), pre.as_bytes())
        .unwrap();
    let proof = digest(serde_json::to_string_pretty(&checked).unwrap());
    let mut intermediate: Value = serde_json::from_str(&post).unwrap();
    for field in ["direct_groups", "effective_groups"] {
        intermediate["observations"][0][field] = json!(["group-pro", "group-basic"]);
    }
    let intermediate = intermediate.to_string();
    let during = after.as_bytes();
    let evidence = || seatwise::apps::verification::GroupOverlap {
        before_app: before.as_bytes(),
        before_directory: pre.as_bytes(),
        review_sha256: &proof,
        overlap_app: during,
        overlap_directory: intermediate.as_bytes(),
    };
    let (_, checkpoint) = snapshot.check_group_overlap(day, evidence()).unwrap();
    let after = after.replace("2026-12-20", "2026-12-21");
    let post = post.replace("2026-12-20", "2026-12-21");
    let next = parse(sync);
    assert!(next.check_group_overlap(day, evidence()).is_err());
    assert!(next.check_group_overlap(sync, evidence()).is_err());
    assert!(
        next.checked_group_review(day, before.as_bytes(), pre.as_bytes())
            .is_err()
    );
    let (receipt, receipt_pin) = next
        .compare_groups(after.as_bytes(), post.as_bytes())
        .unwrap()
        .export()
        .unwrap();
    let replay = Replay::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        &receipt,
        &receipt_pin,
        jiff::civil::date(2027, 3, 1),
    )
    .unwrap();
    let verify = |csv: &str, json: &str, pin: &str| {
        replay.check_groups_with_review(
            after.as_bytes(),
            post.as_bytes(),
            csv.as_bytes(),
            json.as_bytes(),
            pin,
        )
    };
    let summary = verify(before, &pre, &proof).unwrap();
    let full = |evidence, pin: &str| {
        replay.check_groups_with_overlap(after.as_bytes(), post.as_bytes(), evidence, pin)
    };
    assert_eq!(full(evidence(), &checkpoint).unwrap().matched, 2);
    assert!(full(evidence(), &proof).is_err());
    let mut edited = evidence();
    let changed = format!("{intermediate}\n");
    edited.overlap_directory = changed.as_bytes();
    assert!(full(edited, &checkpoint).is_err());
    let mut late = evidence();
    late.overlap_app = after.as_bytes();
    assert!(full(late, &checkpoint).is_err());
    assert_eq!((summary.matched, summary.needs_review), (2, 0));
    assert_eq!(summary.observed_date, "2026-12-21");
    let unchecked =
        digest(serde_json::to_string_pretty(&snapshot.group_review(day).unwrap()).unwrap());
    assert!(verify(before, &pre, &unchecked).is_err());
    assert!(verify(&format!("{before}\n"), &pre, &proof).is_err());
    assert!(verify(before, &format!("{pre}\n"), &proof).is_err());
    assert!(verify(before, &post, &proof).is_err());
    assert!(
        replay
            .check_groups_with_review(
                after.as_bytes(),
                format!("{post}\n").as_bytes(),
                before.as_bytes(),
                pre.as_bytes(),
                &proof,
            )
            .is_err()
    );
    // Even a pin for a correctly formatted route cannot excuse conflicting pre-change grants.
    let drift = pre.replacen(r#""group_only":true"#, r#""group_only":false"#, 1);
    let mut forged = checked;
    forged["before_directory_sha256"] = json!(digest(&drift));
    assert!(
        verify(
            before,
            &drift,
            &digest(serde_json::to_string_pretty(&forged).unwrap())
        )
        .is_err()
    );
}

#[test]
fn group_receipt_needs_both_exports_including_the_empty_source_and_protected_member() {
    use seatwise::apps::verification::{Coverage, Replay, Snapshot};
    use serde_json::{Value, json};
    let day = jiff::civil::date(2026, 12, 20);
    let later = jiff::civil::date(2027, 1, 10);
    let [_, _, _, effective, _] = group_csvs();
    let (host, audit, reply, pin) = group_decisions(day);
    let capture =
        |date, pin: &str, hold| host.archive_group_decisions(date, &audit, &reply, pin, hold);
    assert!(capture(day, &"0".repeat(64), false).is_err());
    assert!(capture(day, &pin, true).is_err());
    assert!(capture(day.tomorrow().unwrap(), &pin, false).is_err());
    let archive = capture(day, &pin, false).unwrap();
    let ordinary = host
        .archive_decisions(day, &audit, &reply, &pin, false)
        .unwrap();
    assert_eq!(archive.worklist_json, ordinary.worklist_json);
    let parse = |bytes: &[u8], pin: &str| {
        Snapshot::parse_pinned(bytes, pin, &archive.worklist_json, None, day, day).unwrap()
    };
    let snapshot = parse(&archive.snapshot_json, &archive.snapshot_sha256);
    let manual = parse(&ordinary.snapshot_json, &ordinary.snapshot_sha256);
    assert!(manual.group_review(day).is_err());
    assert!(manual.directory_template().is_err());
    assert!(snapshot.group_review(later).is_err());
    let route = snapshot.group_review(day).unwrap();
    assert_eq!(route["user_id"], "app-1");
    assert_eq!(route["directory_user_id"], "person-1");
    assert_eq!(route["source_group_id"], "group-pro");
    assert_eq!(route["target_group_id"], "group-basic");
    for field in [
        "app-2",
        "person-2",
        "@",
        "case-42",
        "last_active",
        "email_sha256",
    ] {
        assert!(!route.to_string().contains(field));
    }
    let actual = documented_block(GROUP_EXAMPLE, "```json")
        .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
    let app = effective.as_bytes();
    let files = std::collections::BTreeMap::from([("studio", app)]);
    assert!(snapshot.templates(Coverage::Selection).is_err());
    assert!(snapshot.compare(&files, Coverage::WholeInventory).is_err());
    assert!(manual.compare_groups(app, actual.as_bytes()).is_err());
    let success = snapshot.compare_groups(app, actual.as_bytes()).unwrap();
    assert_eq!((success.matched, success.needs_review), (2, 0));
    assert_eq!(
        success.receipt["profiles"]["studio"]["directory_sha256"],
        digest(&actual)
    );
    let bad_app = effective.replace("pro,false,true,false", "pro,true,true,false");
    let bad = snapshot
        .compare_groups(bad_app.as_bytes(), actual.as_bytes())
        .unwrap();
    assert_eq!(
        bad.receipt["profiles"]["studio"]["directory_records"]["2"],
        "matches"
    );
    assert_eq!(bad.needs_review, 1);
    let report: Value = serde_json::from_str(&actual).unwrap();
    let check = |value: &Value| snapshot.compare_groups(app, value.to_string().as_bytes());
    for (path, value) in [
        (
            "/observations/0/direct_groups",
            json!(["group-pro", "group-basic"]),
        ),
        ("/observations/0/effective_groups", json!(["group-pro"])),
        ("/observations/0/group_only", json!(false)),
        ("/observations/0/identity_active", json!(false)),
        ("/observations/0/app_assigned", json!(false)),
        ("/bindings/0/group_id", json!("replacement")),
        ("/bindings/0/dedicated_static", json!(false)),
    ] {
        let mut stale = report.clone();
        *stale.pointer_mut(path).unwrap() = value;
        let result = check(&stale).unwrap();
        assert_eq!((result.matched, result.needs_review), (1, 1), "{path}");
        assert_eq!(
            result.receipt["profiles"]["studio"]["application_records"]["2"],
            "matches"
        );
        assert_eq!(
            result.receipt["profiles"]["studio"]["directory_records"]["2"],
            "differs"
        );
    }
    let mut missing = report.clone();
    missing["bindings"].as_array_mut().unwrap().remove(0);
    assert_eq!(
        check(&missing).unwrap().receipt["profiles"]["studio"]["records"]["2"],
        "incomplete"
    );
    let conflict = snapshot
        .compare_groups(bad_app.as_bytes(), missing.to_string().as_bytes())
        .unwrap();
    assert_eq!(
        conflict.receipt["profiles"]["studio"]["records"]["2"],
        "differs"
    );
    let mut protected = report.clone();
    protected["observations"][1]["app_assigned"] = json!(false);
    assert_eq!(
        check(&protected).unwrap().receipt["profiles"]["studio"]["records"]["3"],
        "differs"
    );
    let mut shared = report.clone();
    shared["bindings"][1]["dedicated_static"] = json!(false);
    assert_eq!(check(&shared).unwrap().needs_review, 2);
    let mut partial = report.clone();
    partial["observations"].as_array_mut().unwrap().pop();
    let comparison = check(&partial).unwrap();
    let (receipt, receipt_pin) = comparison.export().unwrap();
    let replay = Replay::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        &receipt,
        &receipt_pin,
        later,
    )
    .unwrap();
    let repeated = replay
        .check_groups(app, partial.to_string().as_bytes())
        .unwrap();
    assert_eq!(repeated.receipt_version, 7);
    assert_eq!(
        repeated.applications["custom"]
            .unselected
            .as_ref()
            .unwrap()
            .incomplete,
        1
    );
    assert!(replay.check(&files).is_err());
    assert!(replay.check_groups(app, actual.as_bytes()).is_err());
    assert!(
        replay
            .check_groups(app, format!("{partial}\n").as_bytes())
            .is_err()
    );
    for (path, value) in [
        ("/observations/0/directory_user_id", json!("person-2")),
        ("/observations/1/user_id", json!("app-1")),
        ("/observations/1/direct_groups", json!(["a", "A"])),
        ("/bindings/0", json!(["pro", "group-pro", true])),
        ("/bindings/0/group_id", json!("group-basic")),
        ("/bindings/0/license", json!("basic")),
        ("/account", json!("team43")),
        ("/authority_id", json!("other")),
        ("/owner", json!("entra")),
        ("/as_of", json!("2026-12-19")),
        ("/complete", json!(false)),
        ("/snapshot_sha256", json!(ordinary.snapshot_sha256)),
    ] {
        let mut invalid = report.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(check(&invalid).is_err(), "{path}");
    }
}

#[test]
fn offline_submission_rechecks_held_inventories_and_prices_only_the_acceptance() {
    use seatwise::apps::{
        middleware::{Simulation, SubmissionInputs},
        portfolio::decisions::Decision,
    };
    use serde_json::json;

    let day = jiff::civil::date(2026, 12, 20);
    let profile = "version=1\napplication='custom'\nworkspace='ops'\naccount='orgA'\n\
        grants={bound='workflow.csv'}\ncsv='ops.csv'\nas_of='2026-12-20'\n\
        [policy]\nowner='middleware'\ncoverage_days=180\nlicenses.pro.inactive='unassign'\n\
        [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1500";
    let roster = "email,license,assigned_on,protected,account,user_id,last_active\n\
        lee@example.com,pro,2025-01-01,false,orgA,app-1,2025-03-01\n\
        jo@example.com,pro,2025-01-01,false,orgA,app-2,2025-03-01\n";
    let grants = "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        2026-12-20,custom,ops,orgA,app-1,lee@example.com,pro,middleware,middleware,workflow-A,rule-pro\n\
        2026-12-20,custom,ops,orgA,app-2,jo@example.com,pro,middleware,middleware,workflow-A,rule-pro\n";
    for held_date in ["2026-12-19", "2026-12-20"] {
        let figma = format!(
            "version=1\napplication='figma'\nworkspace='design'\n\
             config='policy.toml'\ncsv='people.csv'\nas_of='{held_date}'"
        );
        let files = [
            ("seatwise.d/ops.toml", profile),
            ("ops.csv", roster),
            ("workflow.csv", grants),
            ("seatwise.d/design.toml", &figma),
            ("policy.toml", EXAMPLE_CONFIG),
            ("people.csv", SAMPLE_PEOPLE),
        ];
        let host = workspace(&files).unwrap();
        let mut review = host.decision_template_holding_figma(day).unwrap();
        review
            .sheet
            .record("ops", 2, Decision::Accepted, Some("yes-1"))
            .unwrap();
        review
            .sheet
            .record("ops", 3, Decision::Declined, Some("no-2"))
            .unwrap();
        let (reply, pin) = review.sheet.export().unwrap();
        let (request, work_pin) = host
            .middleware_request(
                day,
                &review.audit_json,
                &reply,
                &pin,
                &host.records_audit(day, "ops").unwrap(),
            )
            .unwrap();
        let effects = documented_block("### Compare a middleware dry run", "```json")
            .replace("SHA256_OF_ORIGINAL_REQUEST", &work_pin);
        let archive = host
            .archive_middleware_decisions(
                day,
                &review.audit_json,
                &reply,
                &pin,
                Simulation {
                    worklist: &request,
                    dry_run: effects.as_bytes(),
                    dry_run_sha256: &digest(&effects),
                },
            )
            .unwrap();
        let route = documented_block("### Submit a request to local middleware", "```json")
            .replace("SNAPSHOT_PIN", &archive.snapshot_sha256);
        let mut inputs = SubmissionInputs {
            profile: "ops",
            audit_json: &review.audit_json,
            decisions: &reply,
            worklist: &request,
            dry_run: effects.as_bytes(),
            snapshot: &archive.snapshot_json,
            snapshot_sha256: &archive.snapshot_sha256,
            route: route.as_bytes(),
            route_sha256: &digest(&route),
            hold_figma: true,
        };
        let result = host.preview_submission(day, &inputs);
        if held_date == "2026-12-19" {
            assert!(result.err().unwrap().contains("inventories"));
            continue;
        }
        let (forecast, pin) = result.unwrap();
        assert_eq!(forecast.subscriptions.len(), 2);
        assert_eq!(forecast.totals.changes, 1);
        let usd = &forecast.totals.currencies["USD"];
        assert_eq!(
            (usd.current_monthly_cents, usd.next_month_savings_cents),
            (3000, 1500)
        );
        let key = br#"["seatwise-middleware-v1","2026-12-20","custom","orgA","app-1","pro"]"#;
        let expected = json!({
            "kind":"middleware_submission", "version":1, "request_id":digest(key),
            "as_of":"2026-12-20", "user_id":"app-1", "worklist_sha256":work_pin,
            "route_sha256":digest(&route), "route":serde_json::from_str::<serde_json::Value>(&route).unwrap(),
            "requires_receiver_approval":true
        });
        assert_eq!(pin, digest(serde_json::to_vec_pretty(&expected).unwrap()));
        let mut changed = files;
        changed[4].1 = "mode='audit_only'";
        assert!(
            workspace(&changed)
                .unwrap()
                .preview_submission(day, &inputs)
                .is_err()
        );
        inputs.hold_figma = false;
        assert!(host.preview_submission(day, &inputs).is_err());
    }
}

#[test]
fn middleware_simulations_compare_all_effects_against_the_exact_selection() {
    use seatwise::apps::{middleware::compare_dry_run, verification::Status};
    use serde_json::json;

    let day = jiff::civil::date(2026, 12, 20);
    let request = json!({
        "kind":"middleware_review_only","version":1,"review_id":"a".repeat(64),
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"workflow",
        "as_of":"2026-12-20","profile":"ops","instructions":"Dry run only",
        "items":[
            {"record":2,"user_id":"u1","grant_id":"g1","license":"pro","action":"downgrade","target":"basic"},
            {"record":7,"user_id":"u2","grant_id":"g2","license":"extra","action":"remove_addon","target":null}
        ]
    }).to_string();
    let mut response = json!({
        "kind":"middleware_dry_run","version":1,"complete":true,
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"workflow",
        "worklist_sha256":digest(&request),"as_of":"2026-12-20",
        "effects":[
            {"user_id":"u2","grant_id":"g2","license":"extra","action":"remove_addon","target":null,"access_active":true,"admin":false},
            {"user_id":"u1","grant_id":"g1","license":"pro","action":"downgrade","target":"basic","access_active":true,"admin":false}
        ]
    });
    let compare = |response: &serde_json::Value| {
        compare_dry_run(request.as_bytes(), response.to_string().as_bytes(), day)
    };
    assert!(compare(&response).unwrap().exact_match());
    let mut positional = response.clone();
    positional["effects"][0] = json!(["u2", "g2", "extra", "remove_addon", null, true, false]);
    assert!(compare(&positional).is_err());
    let mut alternative = response.clone();
    alternative["effects"][1]["action"] = json!({"downgrade":null});
    assert!(compare(&alternative).is_err());
    let alternate_request = request.replace(
        "\"action\":\"downgrade\"",
        "\"action\":{\"downgrade\":null}",
    );
    let mut rebound = response.clone();
    rebound["worklist_sha256"] = json!(digest(&alternate_request));
    assert!(
        compare_dry_run(
            alternate_request.as_bytes(),
            rebound.to_string().as_bytes(),
            day
        )
        .is_err()
    );
    assert!(
        compare_dry_run(
            format!("{request}\n").as_bytes(),
            response.to_string().as_bytes(),
            day
        )
        .is_err()
    );
    for (key, value) in [
        ("complete", json!(false)),
        ("authority_id", json!("Workflow")),
        ("account", json!("orgB")),
        ("workspace", json!("elsewhere")),
        ("application", json!("gong")),
        ("as_of", json!("2026-12-19")),
        ("version", json!(2)),
        ("unreported", json!(true)),
    ] {
        let mut changed = response.clone();
        changed[key] = value;
        assert!(compare(&changed).is_err(), "{key}");
    }
    let mut duplicate = response.clone();
    duplicate["effects"][0] = response["effects"][1].clone();
    assert!(compare(&duplicate).is_err());
    let mut missing = response.clone();
    missing["effects"][0]
        .as_object_mut()
        .unwrap()
        .remove("target");
    assert!(compare(&missing).is_err());
    for (key, value) in [
        ("action", json!("deactivate")),
        ("target", json!("free")),
        ("grant_id", json!("g2")),
        ("access_active", json!(false)),
        ("admin", json!(true)),
    ] {
        let mut changed = response.clone();
        changed["effects"][1][key] = value;
        let result = compare(&changed).unwrap();
        assert!(!result.exact_match());
        assert_eq!(result.records[&2], Status::Differs);
        assert_eq!(result.records[&7], Status::Matches);
    }
    response["effects"][0]["user_id"] = json!("U2");
    let result = compare(&response).unwrap();
    assert_eq!(result.records[&7], Status::Incomplete);
    assert_eq!(result.unexpected, [1]);
    response["effects"] = json!([]);
    let result = compare(&response).unwrap();
    assert!(!result.exact_match());
    assert!(
        result
            .records
            .values()
            .all(|status| *status == Status::Incomplete)
    );
}

#[test]
fn bound_flat_joins_application_subjects_across_licenses_and_directory_routes() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Outcome, Owner, Policy},
        grants::{Blocker, GrantKind, Grants, schema},
    };

    let scope = Scope {
        application: "custom",
        workspace: "ops",
        account: Some("orgA"),
    };
    let date = jiff::civil::date(2026, 12, 20);
    let policy: Policy =
        toml::from_str("owner='hybrid'\nlicenses.pro.inactive='unassign'").unwrap();
    let effects = format!(
        "{}\n{date},custom,ops,orgA,U1,LEE@example.com,pro,middleware,middleware,sync,rule1\n\
        {date},custom,ops,orgA,U1,lee@example.com,extra,middleware,middleware,sync,rule2\n\
        {date},custom,elsewhere,orgB,U1,pat@example.com,pro,middleware,middleware,sync,rule3\n",
        schema::BOUND_FLAT.columns.join(",")
    );
    let read = |text: &str| Grants::read_bound(text.as_bytes(), "custom", "ops", date);
    let grants = read(&effects).unwrap();
    assert!(
        grants
            .resolve(
                &seatwise::UserEmail::parse("lee@example.com").unwrap(),
                "pro"
            )
            .is_none()
    );
    assert!(Grants::read(effects.as_bytes(), "custom", "ops", date).is_err());
    for invalid in [
        effects.replace("orgB,U1", "orgB,"),
        effects.replace("orgA,U1", "orgA, U1"),
        effects.replace("orgA,U1,lee", "orgB,U1,lee"),
        effects.replace("orgA,U1", "orgA,lee@example.com"),
        effects.replace("user_id", "account"),
    ] {
        assert!(read(&invalid).is_err());
    }
    let copy = read(&effects.replace("LEE@", "lee@")).unwrap();
    Grants::check_consistency([&grants, &copy]).unwrap();
    for changed in [
        effects.replace("orgB", "orgC"),
        effects.replace("orgB,U1", "orgB,U2"),
    ] {
        assert!(Grants::check_consistency([&grants, &read(&changed).unwrap()]).is_err());
    }
    let directory = || {
        Grants::from_directory(
            &b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,dir,group1,okta,group,custom,ops,pro\n"[..],
            &b"as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,dir,group1,D1,jo@example.com,false\n"[..],
            "custom",
            "ops",
            date,
        )
        .unwrap()
    };
    let mixed = directory()
        .with_bound_flat_grants(effects.as_bytes())
        .unwrap();
    let csv = "account,user_id,email,license,assigned_on,protected,last_active,authority_id,directory_user_id\n\
        orgA,U1,lee@example.com,pro,2025-01-01,false,2026-01-01,,\n\
        orgA,U1,lee@example.com,extra,2025-01-01,true,,,\n\
        orgA,U2,jo@example.com,pro,2025-01-01,false,2026-01-01,dir,D1\n";
    let evaluate = |grants: &Grants| {
        scope
            .evaluate(csv.as_bytes(), &policy, date, Some(grants))
            .unwrap()
    };
    let rows = evaluate(&mixed);
    assert_eq!(rows[0].outcome, Outcome::Propose(Action::Unassign));
    assert_eq!(rows[2].owner, Some(Owner::Okta));
    assert_eq!(rows[2].grant, Some(GrantKind::Group));
    for replacement in [" orgA,U1", "orgA,U1 "] {
        let padded = csv.replace("orgA,U1", replacement);
        assert!(
            scope
                .evaluate(padded.as_bytes(), &policy, date, Some(&mixed))
                .is_err()
        );
    }
    let other = directory()
        .with_bound_flat_grants(effects.replace("custom,ops,", "custom,other,").as_bytes())
        .unwrap();
    let only_directory = "account,email,license,assigned_on,protected,last_active,authority_id,directory_user_id\n\
        orgA,jo@example.com,pro,2025-01-01,false,2026-01-01,dir,D1\n";
    assert!(
        scope
            .evaluate(only_directory.as_bytes(), &policy, date, Some(&other))
            .is_err()
    );
    assert!(
        scope
            .evaluate(only_directory.as_bytes(), &policy, date, Some(&directory()))
            .is_ok()
    );
    for account in [None, Some("orga")] {
        let wrong = Scope { account, ..scope };
        assert!(Grants::check_coverage([(wrong, Some(&mixed))]).is_err());
        assert!(mixed.compare(wrong, csv.as_bytes(), &policy, date).is_err());
    }
    // The protected add-on claims the directory user's application ID. Neither
    // person's grants can now be correlated even though both emails still match.
    let changed = effects.replace("orgA,U1,lee", "orgA,U2,lee");
    let conflict = directory()
        .with_bound_flat_grants(changed.as_bytes())
        .unwrap();
    let rows = evaluate(&conflict);
    assert_eq!(rows[0].outcome, Outcome::Review);
    assert_eq!(rows[1].outcome, Outcome::Keep);
    assert_eq!(rows[2].outcome, Outcome::Review);
    assert!(
        rows.iter()
            .all(|r| r.owner.is_none() && r.billing_limitation.is_some())
    );
    let counts = conflict
        .compare(scope, csv.as_bytes(), &policy, date)
        .unwrap();
    assert_eq!(counts.blocked[&Blocker::Mismatch], 3);
}

#[test]
fn flat_ownership_distinguishes_dedicated_groups_from_conflicting_grants() {
    use seatwise::apps::{
        collector::Scope,
        evidence::{Action, Outcome, Owner, Policy},
        grants::{Blocker, GrantKind, Grants, schema},
    };

    let scope = Scope {
        application: "custom",
        workspace: "east",
        account: None,
    };
    let day = jiff::civil::date(2026, 12, 20);
    let policy: Policy =
        toml::from_str("owner='hybrid'\nlicenses.pro.inactive='unassign'").unwrap();
    let inventory = b"email,license,assigned_on,protected,last_active\n\
        lee@example.com,pro,2025-01-01,false,2026-01-01\n\
        jo@example.com,pro,2025-01-01,true,2026-01-01\n";
    let read = |first: &str, second: &str| {
        let columns = schema::FLAT.columns.join(",");
        let data = format!(
            "{columns}\n\
             {day},custom,east,lee@example.com,pro,{first}\n\
             {day},custom,east,jo@example.com,pro,{second}\n\
             {day},custom,west,lee@example.com,extra,entra,direct,other,g1\n"
        );
        Grants::read(data.as_bytes(), "custom", "east", day).unwrap()
    };
    let group = "okta,group,dir,g1";
    let valid = read(group, group);
    let comparison = valid.compare(scope, &inventory[..], &policy, day).unwrap();
    assert!(comparison.reconciled());
    assert_eq!(comparison.matched[&Owner::Okta][&GrantKind::Group], 2);
    let rows = scope
        .evaluate(&inventory[..], &policy, day, Some(&valid))
        .unwrap();
    assert_eq!(rows[0].outcome, Outcome::Propose(Action::Unassign));
    assert_eq!(rows[1].outcome, Outcome::Keep);
    let user = seatwise::UserEmail::parse("lee@example.com").unwrap();
    for &owner in schema::DIRECTORY_OWNERS {
        for &route in schema::flat_routes(owner) {
            let pair = format!(
                "{},{},dir,g1",
                serde_json::json!(owner).as_str().unwrap(),
                serde_json::json!(route).as_str().unwrap()
            );
            let grants = read(&pair, "direct,direct,app,g2");
            assert_eq!(grants.resolve(&user, "pro"), Some((owner, route)));
        }
    }
    for incompatible in [
        "direct,group",
        "direct_scim,attribute",
        "middleware,direct",
        "okta,middleware",
    ] {
        let grants = read(&format!("{incompatible},dir,g1"), "direct,direct,app,g2");
        assert!(grants.resolve(&user, "pro").is_none());
    }
    for (first, second) in [
        ("okta,direct,dir,g1", "okta,direct,dir,g1"),
        (group, "okta,dynamic,dir,g1"),
        ("okta,dynamic,dir,g1", group),
        (group, "entra,group,dir,g1"),
        (group, "entra,group,dir,g2"),
        (group, "okta,group,dir,G1"),
        (group, "okta,group,DIR,g1"),
    ] {
        let grants = read(first, second);
        let counts = grants.compare(scope, &inventory[..], &policy, day).unwrap();
        assert!(!counts.reconciled());
        assert_eq!(
            counts.blocked[&Blocker::Conflicting],
            2,
            "{first} / {second}"
        );
        let rows = scope
            .evaluate(&inventory[..], &policy, day, Some(&grants))
            .unwrap();
        assert_eq!(rows[0].outcome, Outcome::Review);
        assert_eq!(rows[0].reason, Blocker::Conflicting.reason());
        assert_eq!(rows[1].outcome, Outcome::Keep);
    }
}

#[test]
fn mixed_grants_preserve_directory_identity_and_block_competing_routes() {
    use seatwise::apps::{
        collector::Scope,
        evidence::Owner,
        grants::{Blocker, GrantKind, GrantRecord, Grants},
    };
    let scope = Scope {
        application: "custom",
        workspace: "east",
        account: None,
    };
    let day = jiff::civil::date(2026, 12, 20);
    let directory = || {
        Grants::from_directory(
            &b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,dir,g1,entra,group,custom,east,pro\n"[..],
            &b"as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,dir,g1,d1,lee@example.com,false\n"[..],
            "custom",
            "east",
            day,
        )
        .unwrap()
    };
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let flat = format!("{header}2026-12-20,custom,east,jo@example.com,pro,direct,direct,app,g1\n");
    let inventory = "email,license,authority_id,directory_user_id\n\
        lee@example.com,pro,dir,d1\njo@example.com,pro,,\n";
    let policy = toml::from_str("owner='hybrid'").unwrap();
    let mixed = directory().with_flat_grants(flat.as_bytes()).unwrap();
    let counts = mixed
        .compare(scope, inventory.as_bytes(), &policy, day)
        .unwrap();
    assert!(counts.reconciled());
    assert_eq!(counts.matched[&Owner::Entra][&GrantKind::Group], 1);
    assert_eq!(counts.matched[&Owner::Direct][&GrantKind::Direct], 1);
    let paired = GrantRecord::Directory {
        assignment: 2,
        membership: 2,
    };
    for (roster, source) in [
        (inventory.replace("dir,d1", "dir,d2"), paired),
        (
            inventory.replace("pro,,", "pro,dir,d2"),
            GrantRecord::Flat { grant: 2 },
        ),
    ] {
        let (counts, records) = mixed
            .compare_records(scope, roster.as_bytes(), &policy, day)
            .unwrap();
        assert_eq!(counts.blocked[&Blocker::Mismatch], 1);
        assert_eq!(records.blocked[0].source, Some(source));
    }
    let duplicate =
        format!("{flat}2026-12-20,custom,east,lee@example.com,pro,direct,direct,app,g2\n");
    let both = directory().with_flat_grants(duplicate.as_bytes()).unwrap();
    let (counts, records) = both
        .compare_records(scope, inventory.as_bytes(), &policy, day)
        .unwrap();
    assert_eq!(counts.blocked[&Blocker::Conflicting], 1);
    assert_eq!(records.blocked[0].source, Some(paired));
    let west = format!("{flat}2026-12-20,custom,west,pat@example.com,pro,direct,direct,app,g3\n");
    let complete = directory().with_flat_grants(west.as_bytes()).unwrap();
    let other = Scope {
        workspace: "west",
        ..scope
    };
    assert!(Grants::check_coverage([(other, None), (scope, Some(&complete))]).is_err());
    for invalid in [
        flat.replace(",app,", ",DIR,"),
        flat.replace("12-20", "12-19"),
    ] {
        assert!(directory().with_flat_grants(invalid.as_bytes()).is_err());
    }
    assert!(mixed.with_flat_grants(flat.as_bytes()).is_err());
}

#[test]
fn nested_directory_grants_require_consistent_effective_membership_on_every_path() {
    use seatwise::UserEmail;
    use seatwise::apps::{
        evidence::Owner,
        grants::{Blocker, GrantKind, GrantRecord, Grants},
    };

    let roles = b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,dir,leaf,keycloak,group,custom,sample,pro\n\
        2026-12-20,dir,root,keycloak,group,zoom,west,licensed\n\
        2026-12-20,dir,other,keycloak,group,gong,sales,paid\n\
        2026-12-20,dir,a1,keycloak,direct,custom,sample,pro\n\
        2026-12-20,second,leaf,google,group,custom,sample,pro\n";
    let people = "as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,dir,leaf,u1,lee@example.com,false\n\
        2026-12-20,dir,middle,u1,lee@example.com,true\n\
        2026-12-20,dir,root,u1,lee@example.com,true\n\
        2026-12-20,dir,root,u2,jo@example.com,false\n\
        2026-12-20,dir,other,u1,lee@example.com,true\n\
        2026-12-20,dir,a1,u3,pat@example.com,false\n\
        2026-12-20,second,leaf,u1,kim@example.com,false\n";
    let links = "as_of,authority_id,child_group_id,parent_group_id\n\
        2026-12-20,dir,middle,root\n\
        2026-12-20,dir,leaf,middle\n\
        2026-12-20,dir,leaf,other\n";
    let read = |members: &str, edges: &str, app: &str, workspace: &str| {
        Grants::from_directory_with_links(
            &roles[..],
            members.as_bytes(),
            edges.as_bytes(),
            app,
            workspace,
            jiff::civil::date(2026, 12, 20),
        )
    };
    let user = |name| UserEmail::parse(&format!("{name}@example.com")).unwrap();
    let app = read(people, links, "custom", "sample").unwrap();
    let scope = seatwise::apps::collector::Scope {
        application: "custom",
        workspace: "sample",
        account: None,
    };
    let day = jiff::civil::date(2026, 12, 20);
    let policy = toml::from_str("owner='hybrid'").unwrap();
    let inventory = b"email,license,authority_id,directory_user_id\n\
        pat@example.com,pro,dir,u3\n\
        kim@example.com,pro,second,u1\n";
    let (counts, records) = app
        .compare_records(scope, &inventory[..], &policy, day)
        .unwrap();
    assert_eq!(counts.grant_only, 1);
    assert!(counts.blocked.is_empty());
    assert!(!counts.reconciled());
    assert_eq!(
        records.grant_only,
        [GrantRecord::Directory {
            assignment: 2,
            membership: 2
        }]
    );
    let changed = b"email,license,authority_id,directory_user_id,note\n\
        lee@example.com,pro,dir,u1,\"two\nlines\"\n\
        pat@example.com,pro,dir,u3,\n\
        kim@example.com,pro,second,wrong,\n";
    let (_, records) = app
        .compare_records(scope, &changed[..], &policy, day)
        .unwrap();
    assert!(records.grant_only.is_empty());
    assert_eq!(records.blocked.len(), 2);
    assert_eq!(records.blocked[0].reason, Blocker::Nested);
    assert_eq!(records.blocked[1].inventory, 4);
    assert_eq!(records.blocked[1].reason, Blocker::Mismatch);
    assert_eq!(
        records.blocked[1].source,
        Some(GrantRecord::Directory {
            assignment: 6,
            membership: 8
        })
    );
    assert!(
        scope
            .evaluate(&inventory[..], &policy, day, Some(&app))
            .is_err()
    );
    assert_eq!(app.resolve(&user("lee"), "pro"), None);
    assert_eq!(
        app.resolve(&user("kim"), "pro"),
        Some((Owner::Google, GrantKind::Group))
    );
    assert_eq!(
        app.resolve(&user("pat"), "pro"),
        Some((Owner::Keycloak, GrantKind::Direct))
    );
    let parent = read(people, links, "zoom", "west").unwrap();
    Grants::check_consistency([&app, &parent]).unwrap();
    let mut reordered = std::str::from_utf8(roles)
        .unwrap()
        .lines()
        .collect::<Vec<_>>();
    reordered[1..].reverse();
    let reordered = Grants::from_directory_with_links(
        reordered.join("\n").as_bytes(),
        people.as_bytes(),
        links.as_bytes(),
        "custom",
        "sample",
        day,
    )
    .unwrap();
    Grants::check_consistency([&app, &reordered]).unwrap();
    let (_, relocated) = reordered
        .compare_records(scope, &changed[..], &policy, day)
        .unwrap();
    assert_eq!(
        relocated.blocked[1].source,
        Some(GrantRecord::Directory {
            assignment: 2,
            membership: 8
        })
    );
    let partial = Grants::read(
        &b"as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        2026-12-20,custom,sample,lee@example.com,pro,okta,direct,elsewhere,a1\n"[..],
        "custom",
        "sample",
        day,
    )
    .unwrap();
    for pair in [[&partial, &parent], [&parent, &partial]] {
        assert!(
            Grants::check_consistency(pair)
                .unwrap_err()
                .contains("incomplete grant coverage")
        );
    }
    for changed in [
        read(&people.replace("u2,jo@", "u4,jo@"), links, "zoom", "west").unwrap(),
        read(
            people,
            &links.replace("2026-12-20,dir,leaf,other\n", ""),
            "zoom",
            "west",
        )
        .unwrap(),
    ] {
        assert!(Grants::check_consistency([&app, &changed]).is_err());
    }
    assert_eq!(parent.resolve(&user("lee"), "licensed"), None);
    assert_eq!(
        parent.resolve(&user("jo"), "licensed"),
        Some((Owner::Keycloak, GrantKind::Group))
    );
    for bad in [
        links.replace("dir,leaf,other", "dir,leaf,a1"),
        links.replace("dir,middle,root", "dir,middle,absent"),
        links.replace("dir,leaf,middle", "dir,Leaf,middle"),
        links.replace("dir,", "DIR,"),
        links.replace("2026-12-20", "2026-12-19"),
        format!("{links}2026-12-20,dir,leaf,other\n"),
        format!("{links}2026-12-20,dir,middle,leaf\n"),
        links.lines().next().unwrap().to_owned(),
    ] {
        assert!(read(people, &bad, "custom", "sample").is_err(), "{bad}");
    }
    for bad in [
        people.replace("true", "false"),
        people.replace("2026-12-20,dir,root,u1,lee@example.com,true\n", ""),
        people.replace("2026-12-20,dir,middle,u1,lee@example.com,true\n", ""),
        format!("{people}2026-12-20,dir,leaf,u1,lee@example.com,false\n"),
    ] {
        assert!(read(&bad, links, "custom", "sample").is_err(), "{bad}");
    }
}

#[test]
fn shared_forecast_reprices_the_complete_inventory_and_only_selected_proposals() {
    use seatwise::apps::{
        collector::Scope,
        contracts::{Agreement, AgreementMember, Contract, RenewalSplit},
        evidence::Policy,
        portfolio::{self, Mapped},
    };

    let terms: Agreement = toml::from_str(
        "id='suite'\ncurrency='USD'\nmembers=['custom/east','custom/west']\n\
         minimum_monthly_cents=6800\nfixed_monthly_cents=500",
    )
    .unwrap();
    let prepaid: Contract = toml::from_str(
        "currency='USD'\nmodel='prepaid'\ntiers.pro={monthly_cents=2000,purchased=3}\n\
         tiers.basic={monthly_cents=500,purchased=0}",
    )
    .unwrap();
    let variable: Contract =
        toml::from_str("currency='USD'\nmodel='per_assignment'\ntiers.standard.monthly_cents=3000")
            .unwrap();
    let downgrade: Policy = toml::from_str(
        "licenses.pro={inactive='downgrade',target='basic'}\nlicenses.basic.inactive='keep'",
    )
    .unwrap();
    let unassign: Policy = toml::from_str("licenses.standard.inactive='unassign'").unwrap();
    let east = AgreementMember {
        scope: Scope {
            application: "custom",
            workspace: "east",
            account: Some("east"),
        },
        inventory: b"account,email,license,protected,assigned_on,last_active\n\
                    east,jo@example.com,pro,false,2020-01-01,2020-02-02\n\
                    east,pat@example.com,pro,true,2020-01-01,2020-02-02\n",
        as_of: jiff::civil::date(2025, 1, 1),
        contract: &prepaid,
        policy: &downgrade,
        grants: None,
        required_by: &[],
        selected: None,
    };
    let west = AgreementMember {
        scope: Scope {
            workspace: "west",
            account: Some("west"),
            ..east.scope
        },
        inventory: b"account,email,license,protected,assigned_on,last_active\n\
                    west,kim@example.com,standard,false,2020-01-01,2020-02-02\n",
        contract: &variable,
        policy: &unassign,
        ..east
    };
    let all = terms.forecast(&[west, east]).unwrap();
    let first = Mapped::shared(east, &terms);
    let second = Mapped::shared(west, &terms);
    let report = portfolio::audit(&[first, second], &[]).unwrap();
    assert_eq!(
        report.totals.agreements["suite"].billing.as_ref(),
        Some(&all)
    );
    assert_eq!(
        report.totals.currencies["USD"].current_monthly_cents,
        all.current_monthly_cents
    );
    assert!(report.subscriptions.iter().all(|s| s.billing.is_none()));
    let partial = portfolio::audit(&[first], &[]).unwrap();
    assert_eq!(partial.totals.without_estimate, 1);
    assert!(partial.totals.currencies.is_empty());
    assert!(
        portfolio::audit(
            &[
                first,
                Mapped {
                    agreement: None,
                    ..second
                }
            ],
            &[]
        )
        .is_err()
    );
    let cad =
        toml::from_str("currency='CAD'\nmodel='per_assignment'\ntiers.standard.monthly_cents=1000")
            .unwrap();
    let separate = portfolio::audit(
        &[
            Mapped {
                agreement: None,
                ..first
            },
            Mapped {
                agreement: None,
                contract: Some(&cad),
                ..second
            },
        ],
        &[],
    )
    .unwrap();
    assert_eq!(
        separate.totals.currencies["USD"].current_monthly_cents,
        6000
    );
    assert_eq!(
        separate.totals.currencies["CAD"].current_monthly_cents,
        1000
    );
    let snapshot = |workspace: &str, rows: &str| {
        seatwise::apps::grants::Grants::read(
            format!(
                "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
                     {rows}"
            )
            .as_bytes(),
            "custom",
            workspace,
            east.as_of,
        )
        .unwrap()
    };
    let jo = "2025-01-01,custom,east,jo@example.com,pro,okta,group,dir,shared\n";
    let kim = "2025-01-01,custom,west,kim@example.com,standard,okta,group,dir,shared\n";
    let east_grants = snapshot("east", jo);
    let west_grants = snapshot("west", kim);
    let shared = snapshot("west", &format!("{jo}{kim}"));
    let with_grants = AgreementMember {
        grants: Some(&shared),
        ..west
    };
    for members in [[east, with_grants], [with_grants, east]] {
        assert!(
            terms
                .forecast(&members)
                .unwrap_err()
                .contains("incomplete grant coverage")
        );
    }
    assert!(
        terms
            .forecast(&[
                AgreementMember {
                    grants: Some(&east_grants),
                    ..east
                },
                AgreementMember {
                    grants: Some(&west_grants),
                    ..west
                },
            ])
            .unwrap_err()
            .contains("inconsistent grant snapshots")
    );
    assert_eq!(all.current_monthly_cents, 9500);
    assert_eq!(all.next_month_savings_cents, 2200);
    assert_eq!(all.renewal_annual_savings_cents, 26400);
    assert_eq!(
        all.renewal_split,
        RenewalSplit {
            without_changes_cents: 24000,
            from_changes_cents: 2400
        }
    );
    let hold = AgreementMember {
        selected: Some(&[]),
        ..west
    };
    let selected = terms
        .forecast(&[
            AgreementMember {
                selected: Some(&[2]),
                ..east
            },
            hold,
        ])
        .unwrap();
    assert_eq!(selected.next_month_savings_cents, -500);
    assert_eq!(selected.renewal_split, all.renewal_split);
    let retained = terms
        .forecast(&[
            hold,
            AgreementMember {
                selected: Some(&[]),
                ..east
            },
        ])
        .unwrap();
    assert_eq!(retained.next_month_savings_cents, 0);
    assert_eq!(retained.renewal_annual_savings_cents, 24000);
    let mut pooled = terms.clone();
    pooled.minimum_monthly_cents = 0;
    pooled.commitment = Some(toml::from_str(
        "tiers=['custom/east/pro','custom/west/standard']\nminimum=4\nmaximum=4\nshortfall_monthly_cents=1001",
    ).unwrap());
    let with_minimum: Contract = toml::from_str(
        "currency='USD'\nmodel='prepaid'\ntiers.pro={monthly_cents=2000,purchased=3,minimum=2}\n\
         tiers.basic={monthly_cents=500,purchased=0}",
    )
    .unwrap();
    let discounted: Contract = toml::from_str(
        "currency='USD'\nmodel='per_assignment'\ndiscount_bps=1000\n\
         tiers.standard={monthly_cents=3000,bands=[{after=1,monthly_cents=1112}]}",
    )
    .unwrap();
    let members = [
        AgreementMember {
            contract: &with_minimum,
            ..east
        },
        AgreementMember {
            contract: &discounted,
            ..west
        },
    ];
    assert!(
        pooled
            .forecast(&members)
            .unwrap_err()
            .contains("discounted marginal rate")
    );
    pooled.commitment.as_mut().unwrap().shortfall_monthly_cents = 1000;
    let bill = pooled.forecast(&members).unwrap();
    assert_eq!(bill.current_monthly_cents, 9200);
    assert_eq!(bill.next_month_savings_cents, 1200);
    assert_eq!(
        bill.renewal_split,
        RenewalSplit {
            without_changes_cents: 12000,
            from_changes_cents: 14400
        }
    );
    let pool = bill.pool.unwrap();
    assert_eq!(
        (pool.current, pool.next, pool.retained, pool.renewal),
        (4, 3, 3, 2)
    );
    pooled
        .commitment
        .as_mut()
        .unwrap()
        .tiers
        .push("custom/east/basic".into());
    pooled.commitment.as_mut().unwrap().shortfall_monthly_cents = 500;
    assert!(
        pooled
            .forecast(&[east, hold])
            .unwrap_err()
            .contains("allocation cap")
    );
    assert!(pooled.forecast(&[east, west]).is_ok());
    assert!(terms.forecast(&[east]).is_err());
    assert!(terms.forecast(&[east, east]).is_err());
    for records in [&[2, 2][..], &[3], &[1], &[9]] {
        assert!(
            terms
                .forecast(&[
                    AgreementMember {
                        selected: Some(records),
                        ..east
                    },
                    west
                ])
                .is_err()
        );
    }
    let mut wrong_price: Contract =
        toml::from_str("currency='EUR'\nmodel='per_assignment'\ntiers.standard.monthly_cents=3000")
            .unwrap();
    for invalid in [
        AgreementMember {
            scope: Scope {
                workspace: "south",
                ..west.scope
            },
            ..west
        },
        AgreementMember {
            as_of: jiff::civil::date(2025, 1, 2),
            ..west
        },
        AgreementMember {
            contract: &wrong_price,
            ..west
        },
        AgreementMember {
            inventory: b"",
            ..west
        },
        AgreementMember {
            scope: Scope {
                account: None,
                ..west.scope
            },
            ..east
        },
        AgreementMember {
            scope: Scope {
                account: Some("EAST"),
                ..west.scope
            },
            ..west
        },
    ] {
        assert!(terms.forecast(&[east, invalid]).is_err());
    }
    wrong_price.currency = "USD".into();
    wrong_price.fixed_monthly_cents = 1;
    assert!(
        terms
            .forecast(&[
                east,
                AgreementMember {
                    contract: &wrong_price,
                    ..west
                }
            ])
            .is_err()
    );
    let docker = Agreement {
        members: vec!["custom/east".into(), "docker/west".into()],
        ..terms
    };
    let unsupported = AgreementMember {
        scope: Scope {
            application: "docker",
            ..west.scope
        },
        ..west
    };
    assert!(
        docker
            .forecast(&[east, unsupported])
            .unwrap_err()
            .contains("Docker product assignments")
    );
}

#[test]
fn shared_forecast_keeps_linked_bases_even_when_the_addon_is_also_proposed() {
    use seatwise::apps::{
        Dependent,
        collector::Scope,
        contracts::{Agreement, AgreementMember},
        portfolio::{self, Mapped},
    };

    let terms: Agreement = toml::from_str(
        "id='suite'\ncurrency='USD'\nmembers=['microsoft-365/suite','microsoft-365-copilot/ai']",
    )
    .unwrap();
    let links = [Dependent {
        application: "microsoft-365-copilot".into(),
        workspace: "ai".into(),
        license: "copilot".into(),
        base: "pro".into(),
    }];
    let base = AgreementMember {
        scope: Scope {
            application: "microsoft-365",
            workspace: "suite",
            account: Some("tenant-1"),
        },
        as_of: jiff::civil::date(2026, 1, 1),
        inventory: b"account,user_id,email,license,protected,assigned_on,last_active\n\
                    tenant-1,u1,lee@example.com,pro,false,2020-01-01,2021-01-01\n\
                    tenant-1,u2,jo@example.com,pro,false,2020-01-01,2021-01-01\n",
        policy: &toml::from_str("licenses.pro.inactive='unassign'").unwrap(),
        contract: &toml::from_str(
            "currency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=3000",
        )
        .unwrap(),
        grants: None,
        required_by: &links,
        selected: None,
    };
    let extra = AgreementMember {
        scope: Scope {
            application: "microsoft-365-copilot",
            workspace: "ai",
            ..base.scope
        },
        inventory: b"account,user_id,email,license,protected,assigned_on,last_active\n\
                    tenant-1,u1,LEE@example.com,copilot,false,2020-01-01,2021-01-01\n",
        policy: &toml::from_str("licenses.copilot.inactive='remove_addon'").unwrap(),
        contract: &toml::from_str(
            "currency='USD'\nmodel='per_assignment'\ntiers.copilot.monthly_cents=1000",
        )
        .unwrap(),
        required_by: &[],
        ..base
    };
    let forecast = terms.forecast(&[extra, base]).unwrap();
    let standalone = |m| Mapped {
        agreement: None,
        ..Mapped::shared(m, &terms)
    };
    let suite = standalone(base);
    let ai = standalone(extra);
    let combined = portfolio::audit(&[suite, ai], &[]).unwrap();
    assert_eq!(combined.subscriptions[0].reviews, 1);
    assert_eq!(
        combined.totals.currencies["USD"].next_month_savings_cents,
        4000
    );
    assert!(portfolio::audit(&[suite], &[]).is_err());
    assert!(
        portfolio::audit(
            &[
                suite,
                Mapped {
                    as_of: ai.as_of.yesterday().unwrap(),
                    ..ai
                }
            ],
            &[]
        )
        .is_err()
    );
    assert!(
        portfolio::audit(
            &[
                Mapped {
                    selected: Some(&[2]),
                    ..suite
                },
                ai
            ],
            &[]
        )
        .is_err()
    );
    assert_eq!(forecast.current_monthly_cents, 7000);
    assert_eq!(forecast.next_month_savings_cents, 4000);
    assert!(
        terms
            .forecast(&[
                AgreementMember {
                    selected: Some(&[2]),
                    ..base
                },
                extra
            ])
            .is_err()
    );
    let held = AgreementMember {
        selected: Some(&[]),
        ..extra
    };
    assert_eq!(
        terms
            .forecast(&[base, held])
            .unwrap()
            .next_month_savings_cents,
        3000
    );
    for invalid in [
        AgreementMember { scope: Scope { account: None, ..extra.scope }, ..extra },
        AgreementMember { required_by: &links, ..extra },
        AgreementMember { inventory: b"account,user_id,email,license,protected,assigned_on,last_active\n\
                                      tenant-1,u2,lee@example.com,copilot,false,2020-01-01,2021-01-01\n", ..extra },
    ] {
        assert!(terms.forecast(&[base, invalid]).is_err());
    }
}

#[test]
fn invoice_scope_counts_each_agreement_once_and_rejects_ambiguous_bindings() {
    use seatwise::apps::contracts::{
        Agreement,
        invoices::{Subscription, reconcile},
    };

    let terms: Agreement =
        toml::from_str("id='suite'\ncurrency='USD'\nmembers=['custom/east','custom/west']")
            .unwrap();
    let member = |name: &str| Subscription {
        application: "custom".into(),
        workspace: name.into(),
        account: Some(name.into()),
        plan: "unknown".into(),
        currency: Some("USD".into()),
        agreement: Some(terms.clone()),
    };
    let check = |subscriptions: &[Subscription]| {
        let csv = b"application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
                    agreement,suite,2025-01,USD,19000,16000,true\n";
        reconcile(subscriptions, &csv[..], jiff::civil::date(2025, 2, 1), None)
    };
    let report = check(&[member("east"), member("west")]).unwrap();
    let month = &report.months["2025-01"]["USD"];
    assert_eq!((month.configured, month.confirmed), (1, 1));
    assert_eq!(month.amounts.as_ref().unwrap().realized_savings_cents, 3000);
    assert!(check(&[member("east")]).is_err());
    assert!(check(&[member("east"), member("east")]).is_err());
    for invalid in [
        Subscription {
            currency: None,
            ..member("west")
        },
        Subscription {
            currency: Some("CAD".into()),
            ..member("west")
        },
        Subscription {
            account: Some("EAST".into()),
            ..member("west")
        },
        Subscription {
            agreement: None,
            ..member("west")
        },
        Subscription {
            agreement: Some(Agreement {
                fixed_monthly_cents: 1,
                ..terms.clone()
            }),
            ..member("west")
        },
    ] {
        assert!(check(&[member("east"), invalid]).is_err());
    }
    let extra = Subscription {
        application: "docker".into(),
        plan: "business".into(),
        agreement: None,
        ..member("other")
    };
    assert!(check(&[member("east"), member("west"), extra]).is_err());
}

#[test]
fn replay_preserves_prior_catalog_billing_without_enabling_new_pricing() {
    use seatwise::apps::contracts::invoices::{
        Snapshot, Subscription, reconcile, reconcile_history,
    };

    // Captured by catalog 29, before Linear required a recognized paid plan.
    let saved = r#"{
        "kind":"billing_scope","version":1,"from":"2025-01","through":"2025-01",
        "subscriptions":[{"application":"linear","workspace":"linear","plan":"legacy",
                          "currency":"USD","agreement":null}],
        "sha256":"4e34d31b258d5ca01b12884d91fa0cd6817c2d9022e73b430b1a603bdd58dd32"
    }"#;
    let today = jiff::civil::date(2025, 2, 1);
    let window = "2025-01"..="2025-01";
    let input = "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
                 linear,linear,2025-01,USD,2400,1200,true\n";
    let replay = |data: &str| {
        let snapshot: Snapshot = serde_json::from_str(data).unwrap();
        reconcile_history(&[snapshot], input.as_bytes(), today, window.clone())
    };
    let report = replay(saved).unwrap();
    let usd = &report.period.currencies["USD"];
    assert_eq!(usd.amounts.as_ref().unwrap().realized_savings_cents, 1200);
    assert!(replay(&saved.replace("legacy", "business")).is_err());

    let current = [Subscription {
        application: "linear".into(),
        workspace: "linear".into(),
        account: None,
        plan: "legacy".into(),
        currency: Some("USD".into()),
        agreement: None,
    }];
    assert!(Snapshot::capture(&current, today, window.clone()).is_err());
    assert!(reconcile(&current, input.as_bytes(), today, Some(window)).is_err());
}

#[test]
fn invoice_snapshots_require_contiguous_complete_billing_history() {
    use seatwise::apps::contracts::invoices::{Snapshot, Subscription, reconcile_history};

    let today = jiff::civil::date(2025, 3, 1);
    let window = "2024-12"..="2025-02";
    let subscription = |key: &str, account: &str, currency: Option<&str>| Subscription {
        application: "custom".into(),
        workspace: key.into(),
        account: Some(account.into()),
        currency: currency.map(str::to_owned),
        plan: "unknown".into(),
        agreement: None,
    };
    let old = [
        subscription("east", "private-east", Some("USD")),
        subscription("west", "private-west", None),
    ];
    let new = [subscription("east", "private-east", Some("CAD"))];
    let snapshot = |start, end| Snapshot::capture(&old, today, start..=end).unwrap();
    let header = "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n";
    let read = |scopes: &[Snapshot], input: &str| {
        reconcile_history(scopes, input.as_bytes(), today, window.clone())
    };
    for bad in [
        vec![],
        vec![snapshot("2025-01", "2025-02")],
        vec![snapshot("2024-12", "2025-01")],
        vec![
            snapshot("2024-12", "2024-12"),
            snapshot("2025-02", "2025-02"),
        ],
        vec![
            snapshot("2024-12", "2025-01"),
            snapshot("2025-01", "2025-02"),
        ],
    ] {
        assert!(read(&bad, header).is_err());
    }
    assert!(Snapshot::capture(&old, today, "2025-02"..="2025-03").is_err());
    assert!(Snapshot::capture(&old[1..], today, window.clone()).is_err());
    let duplicates = [
        subscription("one", "same", Some("USD")),
        subscription("two", "SAME", Some("USD")),
    ];
    assert!(Snapshot::capture(&duplicates, today, window.clone()).is_err());

    let saved = serde_json::to_string(&snapshot("2024-12", "2025-01")).unwrap();
    assert!(!saved.contains("private-"));
    let scopes = [
        Snapshot::capture(&new, today, "2025-02"..="2025-02").unwrap(),
        serde_json::from_str(&saved).unwrap(),
    ];
    let missing = read(&scopes, header).unwrap();
    assert_eq!(missing.period.currencies["USD"].missing, 2);
    assert_eq!(missing.period.currencies["CAD"].missing, 1);
    let data = format!(
        "{header}custom,east,2025-02,CAD,700,800,true\ncustom,east,2024-12,USD,900,100,false\n"
    );
    assert!(read(&scopes, &data.replace("CAD", "USD")).is_err());
    let result = read(&scopes, &data).unwrap();
    assert_eq!(result.scopes[0].unpriced, 1);
    assert_eq!(result.scopes[1].unpriced, 0);
    assert!(!result.months["2025-01"].contains_key("CAD"));
    assert!(!result.months["2025-02"].contains_key("USD"));
    let usd = &result.period.currencies["USD"];
    assert_eq!((usd.configured, usd.pending, usd.missing), (2, 1, 1));
    assert!(usd.amounts.is_none());
    let cad = &result.period.currencies["CAD"];
    assert_eq!(cad.amounts.as_ref().unwrap().realized_savings_cents, -100);
}

#[test]
fn explicit_invoice_window_requires_a_valid_header_and_separates_missing_currencies() {
    use seatwise::apps::contracts::invoices::{Subscription, reconcile};

    let scope = |key: &str, currency: &str| Subscription {
        application: "custom".into(),
        workspace: key.into(),
        account: None,
        plan: "unknown".into(),
        currency: Some(currency.into()),
        agreement: None,
    };
    let subscriptions = [scope("east", "USD"), scope("west", "CAD")];
    let today = jiff::civil::date(2024, 3, 1);
    let window = Some("2024-02"..="2024-02");
    let header = "month,application,workspace,currency,paid_cents,baseline_cents,confirmed\n";
    for bad in ["", "not,an,invoice\n", &header.replace("currency", "month")] {
        assert!(reconcile(&subscriptions, bad.as_bytes(), today, window.clone()).is_err());
    }
    for invalid in [
        None,
        Some("2024-02"..="2024-03"),
        Some("2024-00"..="2024-02"),
    ] {
        assert!(reconcile(&subscriptions, header.as_bytes(), today, invalid).is_err());
    }
    let missing = reconcile(&subscriptions, header.as_bytes(), today, window.clone()).unwrap();
    assert_eq!(missing.months.len(), 1);
    assert_eq!(missing.months["2024-02"]["USD"].missing, 1);
    let csv = format!("{header}2024-02,custom,east,USD,1200,1200,true\n");
    let report = reconcile(&subscriptions, csv.as_bytes(), today, window).unwrap();
    let totals = report.period.unwrap().currencies;
    assert_eq!(
        totals["USD"]
            .amounts
            .as_ref()
            .unwrap()
            .realized_savings_cents,
        0
    );
    assert_eq!(totals["CAD"].missing, 1);
    assert!(totals["CAD"].amounts.is_none());

    let long_history = ["USD", "CAD", "EUR", "GBP", "AUD"]
        .map(|currency| scope(&currency.to_lowercase(), currency));
    let oversized = reconcile(
        &long_history,
        header.as_bytes(),
        today,
        Some("0300-01"..="2024-02"),
    );
    assert!(matches!(oversized, Err(message) if message.contains("split the period")));
}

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
fn figma_scenarios_keep_unselected_stock_without_serializing_people() {
    use seatwise::report::{Impact, Report, Summary};

    let people = read_people(SAMPLE_PEOPLE.as_bytes()).unwrap();
    let terms = Config::from_toml_str(
        r#"[billing]
        model = "prepaid"
        currency = "USD"
        monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
        purchased = { full = 7, dev = 2, collab = 2 }"#,
    )
    .unwrap();
    let date = jiff::civil::date(2026, 12, 20);
    let all = Report::audit(&people, &terms, date, false);
    let selected = Report::for_records(&people, &terms, date, false, |n| n == 6);
    assert_eq!(selected.records[0].0, 6);
    assert_eq!(selected.summary.excluded, 11);
    assert_eq!(
        selected.summary.usage[0].paid(),
        all.summary.usage[0].paid()
    );
    assert_eq!(selected.summary.seats[0].assigned, 7);
    assert_eq!(selected.summary.seats[0].projected, 6);
    assert!(matches!(
        selected.summary.billing.as_ref().unwrap().impact,
        Impact::Prepaid {
            immediate_savings_cents: 0,
            additional_monthly_cost_cents: 0,
            annual_renewal_savings_cents: 29400,
            ..
        }
    ));
    let aggregate = serde_json::to_string(&selected.summary).unwrap();
    assert!(!aggregate.contains('@') && !aggregate.contains("2026-05-04"));
    let limited = Config::from_toml_str("[safety]\nmax_changes_per_run=1").unwrap();
    assert!(Summary::for_selection(&people, &limited, date, &[6, 7]).is_err());
    let selected = Summary::for_selection(&people, &limited, date, &[6]).unwrap();
    assert_eq!(
        (selected.changes, selected.reviews, selected.keeps),
        (1, 4, 7)
    );
    assert_eq!(selected.non_scim_changes, 1);
    assert_eq!(selected.transitions.len(), 1);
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
