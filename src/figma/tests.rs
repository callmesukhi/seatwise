use jiff::civil::date;
use serde_json::{Value, json};

use super::mock::{FIGMA, POLICY, client, inactive, list, response, user, users};
use super::scim::Error;
use super::*;
use crate::snapshot::Verification;
use crate::{Seat, UserEmail, read_people};

const ADA: &str = "ada@example.com";
const SAMPLE: &str = include_str!("../../examples/people.sample.csv");

fn policy() -> Config {
    Config::from_toml_str(POLICY).unwrap()
}

#[test]
fn direct_recovery_checks_native_ids_ownership_and_eligibility_without_writing() {
    use Verification::{AtSource, Review, Verified};
    let dry = Config::from_toml_str(&POLICY.replace("dry_run = false", "")).unwrap();
    let records = [("42", 2), ("43", 4), ("44", 6), ("45", 8)].map(|(id, record)| {
        json!({"record":record, "user_id":id, "previous_seat":"Full", "target_seat":"View"})
    });
    let snapshot = json!({
        "version":1, "provider":"figma_direct", "tenant_id":"123",
        "created_at":"2001-01-02T00:00:00Z", "export_date":"2001-01-01", "changes": records,
    });
    let direct = Direct::new(&dry).unwrap();
    let parse = |data: &Value| parse_snapshot(data.to_string().as_bytes(), direct);
    let records = parse(&snapshot).unwrap();
    let mut admin = user("44", "cy@example.com", "View");
    admin[FIGMA]["figmaAdmin"] = json!(true);
    let (reader, requests) = client(
        &dry,
        [
            users(&[
                user("43", "bea@example.com", "Full"),
                user("42", ADA, "View"),
                user("45", "dee@example.com", "View"),
                admin,
            ]),
            users(&[user("42", ADA, "Dev")]),
            response(403, Value::Null),
        ],
    );
    assert_eq!(
        reader.verify(&records).unwrap(),
        [(2, Verified), (4, AtSource), (6, Review), (8, Review)]
    );
    assert_eq!(
        reader.verify(&records).unwrap(),
        [(2, Review), (4, Review), (6, Review), (8, Review)]
    );
    assert!(matches!(reader.verify(&records), Err(Error::Access)));
    assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));

    for (pointer, value) in [
        ("/tenant_id", json!("999")),
        ("/provider", json!("entra")),
        ("/changes/0/user_id", json!("042")),
        ("/changes/0/target_seat", json!("Full")),
        ("/changes/1/record", json!(2)),
        ("/changes/1/user_id", json!("42")),
    ] {
        let mut altered = snapshot.clone();
        *altered.pointer_mut(pointer).unwrap() = value;
        assert!(parse(&altered).is_err(), "{pointer}");
    }
}

#[test]
fn write_window_is_two_utc_dates_and_cannot_override_safety_defaults() {
    let config = policy();
    let direct = Direct::new(&config).unwrap();
    let now = date(2027, 1, 1);
    assert!(direct.check_apply(now, now).is_ok());
    assert!(direct.check_apply(date(2026, 12, 31), now).is_ok());
    assert!(direct.check_apply(date(2026, 12, 30), now).is_err());
    assert!(direct.check_apply(date(2027, 1, 2), now).is_err());
    for disabled in [
        POLICY.replace("dry_run = false", ""),
        POLICY.replace(r#"allowed_user_ids = ["42", "43", "44"]"#, ""),
        POLICY.replace("apply_downgrades = true", ""),
    ] {
        let config = Config::from_toml_str(&disabled).unwrap();
        assert!(Direct::new(&config).unwrap().check_apply(now, now).is_err());
    }
}

#[test]
fn inventory_advances_by_returned_records_and_accepts_both_email_shapes() {
    let config = policy();
    let mut first = list(&[user("42", "ADA@example.com", "Dev")]);
    first["totalResults"] = json!(2);
    let mut other = user("43", "bea@example.com", "Collab");
    other["emails"] = json!([
        {"value": "alias@example.com", "primary": false},
        {"value": "Bea@example.com", "primary": true, "verified": true}
    ]);
    other["active"] = json!(true);
    let mut second = list(&[other]);
    second["totalResults"] = json!(2);
    second["itemsPerPage"] = json!(1);
    second["startIndex"] = json!(2);
    let (client, requests) = client(&config, [response(200, first), response(200, second)]);
    let live = client.inventory().unwrap();
    assert_eq!(
        live[&UserEmail::parse(ADA).unwrap()].checked_seat(),
        Ok(Seat::Dev)
    );
    assert_eq!(
        live[&UserEmail::parse("bea@example.com").unwrap()].checked_seat(),
        Ok(Seat::Collab)
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for (index, request) in requests.iter().enumerate() {
        assert_eq!(request.method(), "GET");
        assert_eq!(request.uri().path(), "/scim/v2/123/Users");
        assert_eq!(
            request.uri().query().unwrap(),
            format!("count=500&startIndex={}", index + 1)
        );
    }
}

#[test]
fn duplicate_identities_and_inconsistent_pages_abort_the_inventory() {
    let config = policy();
    let ada = user("42", ADA, "Full");
    for duplicate in [
        user("43", " ADA@EXAMPLE.COM ", "Full"),
        user("42", "bea@example.com", "Dev"),
    ] {
        let (client, _) = client(&config, [users(&[ada.clone(), duplicate])]);
        assert!(matches!(client.inventory(), Err(Error::Duplicate)));
    }
    for (field, value) in [
        ("totalResults", json!(0)),
        ("startIndex", json!(2)),
        ("itemsPerPage", json!(2)),
        ("Resources", json!([])),
        ("schemas", json!([])),
    ] {
        let mut page = list(std::slice::from_ref(&ada));
        page[field] = value;
        let (client, _) = client(&config, [response(200, page)]);
        assert!(matches!(client.inventory(), Err(Error::Incomplete)));
    }
    let mut first = list(&[ada]);
    first["totalResults"] = json!(3);
    let mut last = list(&[user("43", "bea@example.com", "View")]);
    last["totalResults"] = json!(2);
    let (client, _) = client(&config, [response(200, first), response(200, last)]);
    assert!(matches!(client.inventory(), Err(Error::Incomplete)));
}

#[test]
fn malformed_flags_ids_and_responses_fail_closed_without_echoing_values() {
    for token in ["", "example only", "example\nonly"] {
        assert!(matches!(
            Reader::new("123", token),
            Err(Error::InvalidToken)
        ));
    }
    let config = policy();
    for (field, value) in [
        ("active", Value::Null),
        ("active", json!("true")),
        ("id", json!("42/extra")),
        ("userName", json!("not-an-email")),
        ("schemas", json!([])),
    ] {
        let mut resource = user("42", ADA, "Full");
        resource[field] = value;
        let (client, _) = client(&config, [users(&[resource])]);
        assert!(matches!(client.inventory(), Err(Error::Invalid)));
    }
    for (status, message) in [
        (401, "denied"),
        (403, "denied"),
        (429, "rate limit"),
        (302, "302"),
        (200, "invalid"),
    ] {
        let (client, _) = client(
            &config,
            [response(
                status,
                json!({"detail": "example-only ada@example.com"}),
            )],
        );
        let error = client.inventory().err().unwrap().to_string();
        assert!(error.contains(message), "{error}");
        assert!(!error.contains("example-only") && !error.contains('@'));
    }
}

#[test]
fn preview_tracks_original_records_and_separates_policy_from_eligibility() {
    let csv = SAMPLE
        .replacen('\n', "\nshort,row\n", 1)
        .replace("blake@example.com,member", "blake@example.com,guest");
    let people = read_people(csv.as_bytes()).unwrap();
    let policy = format!("{POLICY}\nguest_handling = 'exclude'\n").replace("dry_run = false", "");
    let config = Config::from_toml_str(&policy).unwrap();
    let (client, _) = client(&config, [users(&[user("42", "CASEY@example.com", "Full")])]);
    let live = client.inventory().unwrap();
    let date = date(2026, 12, 20);
    let preview = client.direct.preview(&people, date, &live);
    assert_eq!((preview.kept, preview.reviews), (3, 4));
    assert_eq!(preview.eligible.len(), 1);
    let casey = &preview.eligible[0];
    assert_eq!(
        (casey.record, casey.user_id(), casey.change.target()),
        (5, "42", Seat::Dev)
    );
    assert!(casey.reason.as_str().contains("Dev Mode"));
    assert_eq!(preview.blocked.len(), 2);
    assert!(
        preview
            .blocked
            .iter()
            .all(|(_, _, reason)| *reason == Block::Membership)
    );

    let protected =
        Config::from_toml_str(&format!("{policy}protected_users = ['CASEY@example.com']")).unwrap();
    let protected = Direct::new(&protected)
        .unwrap()
        .preview(&people, date, &live);
    assert!(protected.eligible.is_empty());
    assert_eq!(protected.kept, 4);
    let upgrades_only =
        Config::from_toml_str(&policy.replace("apply_downgrades", "apply_upgrades")).unwrap();
    let blocked = Direct::new(&upgrades_only)
        .unwrap()
        .preview(&people, date, &live);
    assert!(blocked.eligible.is_empty());
    assert_eq!(blocked.blocked[0].2, Block::Direction);
}

#[test]
fn a_csv_admin_or_guest_is_not_writable_even_when_included_in_audit() {
    let config = Config::from_toml_str(&format!(
        "{POLICY}protect_admins = false\nguest_handling = 'include'"
    ))
    .unwrap();
    let (client, _) = client(&config, [users(&[user("42", "casey@example.com", "Full")])]);
    let live = client.inventory().unwrap();
    for role in ["admin", "guest"] {
        let csv = SAMPLE.replace(
            "casey@example.com,member",
            &format!("casey@example.com,{role}"),
        );
        let people = read_people(csv.as_bytes()).unwrap();
        let preview = client.direct.preview(&people, date(2026, 12, 20), &live);
        assert!(preview.eligible.is_empty());
        assert_eq!(
            (preview.blocked[0].0, preview.blocked[0].2),
            (4, Block::Membership)
        );
    }
}

#[test]
fn hybrid_routes_only_the_named_population_and_counts_non_proposals() {
    use crate::okta::mock as okta;
    let text = format!(
        "{}\n[figma_direct]\ntenant_id='123'\nallowed_user_ids=['42']\n[ownership]\nokta=['43']",
        okta::POLICY.replace("identity_provider", "hybrid")
    );
    let config = Config::from_toml_str(&text).unwrap();
    let people = [okta::ADA, okta::BEA, ("44", "cy@example.com")];
    let preview = okta::preview(&config, &people, Seat::Full);
    assert_eq!(preview.eligible.len(), 1);
    assert_eq!(preview.eligible[0].user_id(), "43");
    assert_eq!(preview.blocked.len(), 2);
    assert!(preview.blocked.iter().all(|b| b.2 == Block::Route));
    let (client, _) = client(&config, [users(&[user("42", "casey@example.com", "Full")])]);
    let export = read_people(SAMPLE.as_bytes()).unwrap();
    let direct = client
        .direct
        .preview(&export, date(2026, 12, 20), &client.inventory().unwrap());
    assert_eq!(direct.unmatched.len(), 11);
    assert_eq!(direct.eligible.len(), 1);
    assert_eq!(direct.eligible[0].user_id(), "42");
}

#[test]
fn omitted_verification_requires_an_independent_fresh_binding_and_never_overrides_false() {
    let mut account = user("42", ADA, "Full");
    account["emails"] = json!({"primary":true,"value":ADA});
    let check = |config: &Config, account: &Value| {
        let (client, _) = client(config, [users(std::slice::from_ref(account))]);
        client.inventory().unwrap()[&UserEmail::parse(ADA).unwrap()].checked_seat()
    };
    assert_eq!(check(&policy(), &account), Err(Block::Email));
    let directory = |date, id, verified| {
        policy().with_directory(format!(
            "as_of,email,figma_user_id,email_verified,department,groups\n{date},ADA@example.com,{id},{verified},Design,-\n"
        ).as_bytes()).unwrap()
    };
    let config = directory(today(), "42", true);
    assert_eq!(check(&config, &account), Ok(Seat::Full));
    for conflict in [
        directory(today(), "43", true),
        directory(today(), "42", false),
        directory(date(2001, 1, 1), "42", true),
    ] {
        assert_eq!(check(&conflict, &account), Err(Block::Email));
    }
    account["emails"]["verified"] = json!(false);
    assert_eq!(check(&config, &account), Err(Block::Email));
    account["emails"]["verified"] = json!(true);
    account["externalId"] = json!("upstream");
    assert!(matches!(
        check(&config, &account),
        Err(Block::Assignment(_))
    ));
}

#[test]
fn preview_rejects_unsafe_or_ambiguous_live_matches() {
    let config = policy();
    let people = inactive(&[ADA]);
    for (field, value, reason) in [
        ("userName", json!("other@example.com"), Block::NoMatch),
        ("id", json!("99"), Block::Ownership),
        (
            "emails",
            json!({"value": "other@example.com", "primary": true}),
            Block::Email,
        ),
        ("emails", json!({"value": ADA}), Block::Email),
        (
            "emails",
            json!({"value": ADA, "primary": true, "verified": false}),
            Block::Email,
        ),
        (
            "emails",
            json!([{"value": ADA, "primary": true}, {"value": ADA, "primary": "true"}]),
            Block::Email,
        ),
        ("active", json!(false), Block::Inactive),
        (FIGMA, json!({"figmaAdmin": true}), Block::Admin),
        (FIGMA, json!({}), Block::Admin),
        (FIGMA, Value::Null, Block::Admin),
        ("roles", json!([]), Block::UnknownSeat),
        (
            "roles",
            json!([{"type":"seatType","value":"Other"}]),
            Block::UnknownSeat,
        ),
        (
            "roles",
            json!([{"type":"seatType","value":"Full"},{"type":"other","value":"Other"}]),
            Block::UnknownSeat,
        ),
        (
            "roles",
            json!([{"type":"seatType","value":"Dev"}]),
            Block::Stale,
        ),
        (
            "roles",
            json!([{"type":"seatType","value":"View"}]),
            Block::AlreadyAtTarget,
        ),
    ] {
        let mut resource = user("42", ADA, "Full");
        resource[field] = value;
        let (client, _) = client(&config, [users(&[resource])]);
        let preview = client
            .direct
            .preview(&people, today(), &client.inventory().unwrap());
        assert!(preview.eligible.is_empty(), "{field}");
        assert_eq!(preview.blocked[0].2, reason, "{field}");
    }
}

fn candidate(config: &Config, email: &str) -> Candidate {
    let (client, _) = client(config, [users(&[user("42", email, "Full")])]);
    client
        .direct
        .preview(&inactive(&[email]), today(), &client.inventory().unwrap())
        .eligible
        .pop()
        .unwrap()
}

#[test]
fn moving_to_view_only_replaces_the_seat_role_and_checks_the_filtered_identity_twice() {
    let config = policy();
    let email = "a+b\"c&d@example.com";
    let candidate = candidate(&config, email);
    let (client, requests) = client(
        &config,
        [
            users(&[user("42", email, "Full")]),
            response(204, Value::Null),
            users(&[user("42", email, "View")]),
        ],
    );
    assert!(matches!(
        client.apply_one(&candidate, today()),
        Ok(Outcome::Verified)
    ));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    for get in [&requests[0], &requests[2]] {
        assert_eq!(get.method(), "GET");
        assert_eq!(get.uri().path(), "/scim/v2/123/Users");
        assert_eq!(get.headers()["Cache-Control"], "no-cache, no-store");
        let query = get.uri().query().unwrap();
        assert!(
            query.contains("filter=userName%20eq%20%22a%2Bb%5C%22c%26d"),
            "{query}"
        );
    }
    let patch = &requests[1];
    assert_eq!(patch.method(), "PATCH");
    assert_eq!(
        patch.uri().path_and_query().unwrap().as_str(),
        "/scim/v2/123/Users/42"
    );
    assert_eq!(patch.headers()["Content-Type"], "application/json");
    assert_eq!(
        serde_json::from_str::<Value>(patch.body()).unwrap(),
        json!({
            "schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
            "Operations": [{"op":"replace", "path":"roles", "value":[{"type":"seatType","value":"View"}]}]
        })
    );
}

#[test]
fn preflight_stops_on_drift_and_skips_an_already_effective_change() {
    let config = policy();
    let candidate = candidate(&config, ADA);
    let mut admin = user("42", ADA, "Full");
    admin[FIGMA]["figmaAdmin"] = json!(true);
    for result in [
        users(&[]),
        users(&[user("43", ADA, "Full")]),
        users(&[user("42", "other@example.com", "Full")]),
        users(&[user("42", ADA, "Dev")]),
        users(&[admin]),
        users(&[user("42", ADA, "Full"), user("43", ADA, "Full")]),
    ] {
        let (client, _) = client(&config, [result]);
        assert!(matches!(
            client.apply_one(&candidate, today()),
            Err(ApplyError::Preflight(Error::Changed))
        ));
    }
    let (client, requests) = client(&config, [users(&[user("42", ADA, "View")])]);
    assert!(matches!(
        client.apply_one(&candidate, today()),
        Ok(Outcome::AlreadyAtTarget)
    ));
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn accepted_patch_is_not_verification_and_uncertain_writes_are_not_retried() {
    let config = policy();
    let candidate = candidate(&config, ADA);
    let before = || users(&[user("42", ADA, "Full")]);
    let accepted = || response(200, user("42", ADA, "View"));
    let (pending, _) = client(&config, [before(), accepted(), before()]);
    assert!(matches!(
        pending.apply_one(&candidate, today()),
        Err(ApplyError::Pending)
    ));
    for verification in [
        users(&[user("43", ADA, "View")]),
        response(403, Value::Null),
    ] {
        let (client, _) = client(&config, [before(), accepted(), verification]);
        assert!(matches!(
            client.apply_one(&candidate, today()),
            Err(ApplyError::Unverified(_))
        ));
    }
    for failed in [
        response(500, Value::Null),
        response(408, Value::Null),
        Err(ureq::Error::BadUri(ADA.into())),
    ] {
        let (client, _) = client(&config, [before(), failed]);
        let error = client.apply_one(&candidate, today()).err().unwrap();
        assert!(matches!(error, ApplyError::Unknown(_)));
        assert!(!error.to_string().contains(ADA));
    }
    let (denied, _) = client(&config, [before(), response(429, Value::Null)]);
    assert!(matches!(
        denied.apply_one(&candidate, today()),
        Err(ApplyError::Rejected(Error::Throttled))
    ));
}
