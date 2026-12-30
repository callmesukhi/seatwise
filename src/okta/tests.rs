use serde_json::{Value, json};

use super::api::Error as ApiError;
use super::mock::*;
use super::*;
use crate::Seat::{Collab, Dev, Full, View};
use crate::figma::mock::{self as http, Reply, Requests, inactive, response};
use crate::snapshot::Verification;

fn old_snapshot(config: &Config, users: &[Person]) -> Value {
    let preview = preview(config, users, Full);
    let (reader, _) = client(config, vec![], []);
    let mut saved = reader.snapshot_data(&preview.eligible.iter().collect::<Vec<_>>());
    saved["version"] = json!(1);
    saved["created_at"] = json!("2001-01-02T00:00:00Z");
    saved["export_date"] = json!("2001-01-01");
    saved
}

#[test]
fn recovery_rejects_different_orgs_invalid_identities_and_group_drift() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let snapshot = old_snapshot(&config, &[ADA, BEA]);
    let policy = Policy::new(&config).unwrap();
    let parse = |data: &Value| parse_snapshot(data.to_string().as_bytes(), policy);
    assert_eq!(parse(&snapshot).unwrap().len(), 2);
    for (pointer, value) in [
        ("/provider", json!("figma_direct")),
        ("/domain", json!("other.okta.com")),
        ("/app_id", json!("0oaOther")),
        ("/figma_tenant_id", json!("124")),
        ("/changes/0/record", json!(1)),
        ("/changes/1/okta_user_id", json!("00u42")),
        ("/changes/0/okta_user_id", json!("00u42/other")),
        ("/changes/1/figma_user_id", json!("42")),
        ("/changes/0/previous_group_id", json!("00gDev")),
        ("/changes/0/target_group_id", json!("00gOther")),
        ("/changes/0/previous_seat", json!("Admin")),
    ] {
        let mut altered = snapshot.clone();
        *altered.pointer_mut(pointer).unwrap() = value;
        assert!(parse(&altered).is_err(), "{pointer}");
    }
    let mut extra = snapshot;
    extra["changes"][0]["active"] = json!(false);
    assert!(parse(&extra).is_err());
}

#[test]
fn recovery_reads_both_systems_and_never_completes_partial_moves() {
    use Verification::{AtSource, Overlap, Pending, Review, Verified};
    let config = Config::from_toml_str(POLICY).unwrap();
    let saved = old_snapshot(&config, &[ADA]).to_string();
    let dry = Config::from_toml_str(
        &POLICY
            .replace("dry_run = false", "")
            .replace("apply_downgrades = true", ""),
    )
    .unwrap();
    let records = parse_snapshot(saved.as_bytes(), Policy::new(&dry).unwrap()).unwrap();
    for (app, memberships, figma, expected) in [
        (View, &[View][..], View, Verified),
        (View, &[View], Full, Pending),
        (Full, &[View], Full, Pending),
        (Full, &[Full], Full, AtSource),
        (Full, &[Full, View], Full, Overlap),
        (Full, &[Full], View, Review),
        (View, &[View], Dev, Review),
        (View, &[View, Dev], View, Review),
        (View, &[], View, Review),
    ] {
        let mut pages: Vec<_> = discovery().into_iter().map(ok).collect();
        pages.extend(state(ADA, app, memberships));
        pages.extend(memberships.iter().map(|_| ok(json!([]))));
        let (reader, requests) = client(&dry, pages, [scim(ADA, figma)]);
        assert_eq!(reader.verify(&records).unwrap(), [(2, expected)]);
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
    let mut syncing = app_user(ADA, View);
    syncing["syncState"] = json!("SYNCING");
    for (account, rules, downstream, expected) in [
        (syncing, json!([]), ADA, Pending),
        (app_user(BEA, View), json!([]), ADA, Review),
        (app_user(ADA, View), json!([]), BEA, Review),
        (
            app_user(ADA, View),
            json!([{"id":"0prExample"}]),
            ADA,
            Review,
        ),
    ] {
        let mut pages: Vec<_> = discovery().into_iter().map(ok).collect();
        let [_, groups] = state(ADA, View, &[View]);
        pages.extend([ok(account), groups, ok(rules)]);
        let (reader, requests) = client(&dry, pages, [scim(downstream, View)]);
        assert_eq!(reader.verify(&records).unwrap(), [(2, expected)]);
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
    let (denied, _) = client(&dry, vec![response(403, Value::Null)], []);
    assert!(matches!(
        denied.verify(&records),
        Err(Error::Okta(ApiError::Access))
    ));
    let (failed, requests) = client(
        &dry,
        before_add(ADA, View),
        [Err(ureq::Error::BadUri(ADA.1.into()))],
    );
    assert!(matches!(
        failed.verify(&records),
        Err(Error::Figma(figma::ScimError::Transport))
    ));
    assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
}

#[test]
fn discovery_uses_the_selected_auth_scheme_and_returns_prioritized_immutable_ids() {
    let discovery_only = POLICY.split("[okta.groups]").next().unwrap();
    for (config, auth) in [
        (discovery_only.to_owned(), "Bearer example"),
        (format!("{discovery_only}auth='ssws'"), "SSWS example"),
    ] {
        let config = Config::from_toml_str(&config).unwrap();
        let policy = Policy::new(&config).unwrap();
        assert!(policy.groups().is_err());
        assert!(matches!(
            Api::new(policy.settings, "a\nb"),
            Err(ApiError::InvalidToken)
        ));
        let mut api = Api::new(policy.settings, "example").unwrap();
        let mut pages = discovery();
        pages[1].as_array_mut().unwrap().reverse();
        let requests = Requests::default();
        api.intercept(http::agent(
            "seatwise-example.okta.com",
            auth,
            pages.into_iter().map(ok),
            &requests,
        ));
        let groups = api.discover().unwrap();
        let mapping: Vec<_> = groups
            .iter()
            .map(|g| (g.seat, g.id.as_str(), g.priority))
            .collect();
        assert_eq!(
            mapping,
            [
                (Full, "00gFull", 0),
                (Dev, "00gDev", 1),
                (Collab, "00gCollab", 2),
                (View, "00gView", 3)
            ]
        );
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0].uri().path(), "/api/v1/apps/0oaExample");
        assert_eq!(requests[1].uri().path(), "/api/v1/apps/0oaExample/groups");
        assert_eq!(requests[1].uri().query(), Some("expand=group&limit=200"));
        assert_eq!(requests[2].uri().path(), "/api/v1/groups/rules");
        assert_eq!(
            requests[3].uri().path(),
            "/api/v1/apps/0oaExample/group-push/mappings"
        );
        for request in requests.iter() {
            assert_eq!(request.method(), "GET");
            assert_eq!(request.headers()["Accept"], "application/json");
            assert_eq!(request.headers()["Cache-Control"], "no-cache, no-store");
        }
        for group in groups {
            for resource in ["roles", "apps"] {
                let path = format!("/api/v1/groups/{}/{resource}", group.id);
                assert!(requests.iter().any(|r| r.uri().path() == path));
            }
        }
    }
}

fn linked(link: &str) -> Reply {
    let mut reply = ok(json!([1]))?;
    reply.headers_mut().append("link", link.parse().unwrap());
    Ok(reply)
}

#[test]
fn pagination_follows_only_an_opaque_cursor_on_the_same_collection() {
    const BASE: &str = "https://seatwise-example.okta.com/api/v1/groups/rules";
    let config = Config::from_toml_str(POLICY).unwrap();
    let next = format!("<{BASE}?after=Ab%2FC%3D&limit=2>; rel=\"next\"");
    let first = linked(&format!("<{BASE}>; rel=\"self\", {next}"));
    let (connection, requests) = client(&config, vec![first, ok(json!([2]))], []);
    assert_eq!(
        connection.api.list::<usize>("groups/rules").unwrap(),
        [1, 2]
    );
    assert_eq!(
        requests.lock().unwrap()[1].uri().query(),
        Some("after=Ab%2FC%3D&limit=2")
    );
    for invalid in [
        next.replace("https:", "http:"),
        next.replace("okta.com", "okta.com.example.org"),
        next.replace("groups/rules", "users"),
        next.replace("groups/rules", "groups/rules/extra"),
        format!("{next}, {next}"),
        format!("<{BASE}>; rel=\"next\""),
        "<missing relation>".into(),
    ] {
        let (client, requests) = client(&config, vec![linked(&invalid)], []);
        assert!(matches!(
            client.api.list::<usize>("groups/rules"),
            Err(ApiError::Pagination)
        ));
        assert_eq!(requests.lock().unwrap().len(), 1);
    }
    let (client, _) = client(&config, vec![linked(&next), linked(&next)], []);
    assert!(matches!(
        client.api.list::<usize>("groups/rules"),
        Err(ApiError::Pagination)
    ));
}

#[test]
fn access_throttling_redirects_and_bad_responses_stop_without_leaking_or_retrying() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (status, message) in [
        (401, "denied"),
        (403, "denied"),
        (429, "rate limit"),
        (302, "302"),
        (200, "invalid"),
    ] {
        let reply = response(status, json!({"private": "okta-example ada@example.com"}));
        let (client, requests) = client(&config, vec![reply], []);
        let error = client
            .api
            .list::<Value>("groups/rules")
            .unwrap_err()
            .to_string();
        assert!(error.contains(message), "{error}");
        assert!(!error.contains('@') && !error.contains("okta-example"));
        assert_eq!(requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn unsafe_app_or_group_configuration_never_reaches_people_or_writes() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let mut extra = discovery()[1].clone();
    extra
        .as_array_mut()
        .unwrap()
        .push(discovery()[1][0].clone());
    for (page, field, value) in [
        (0, "/id", json!("0oaOther")),
        (0, "/status", json!("INACTIVE")),
        (0, "/signOnMode", json!("BOOKMARK")),
        (0, "/features", json!(["SSO", "PUSH_NEW_USERS"])),
        (0, "/features", json!(["PUSH_PROFILE_UPDATES"])),
        (0, "/features", Value::Null),
        (1, "", json!([])),
        (1, "", extra),
        (1, "/0/priority", json!(1)),
        (1, "/0/priority", json!(4)),
        (
            1,
            "/0/profile",
            json!({"seatType":"Full","figmaAdmin":true}),
        ),
        (1, "/0/profile/seatType", json!("View")),
        (1, "/0/_embedded/group/type", json!("APP_GROUP")),
        (1, "/2/_embedded/group/type", json!("BUILT_IN")),
        (1, "/0/id", json!("00gOther")),
        (
            2,
            "/0/actions/assignUserToGroups/groupIds/0",
            json!("00gView"),
        ),
        (
            2,
            "/0/conditions/expression/value",
            json!("isMemberOfAnyGroup(\"00gOther\", \"00gDev\")"),
        ),
        (2, "/0/conditions/people/groups/exclude", json!(["00gFull"])),
        (2, "/0/conditions", Value::Null),
        (2, "/0/actions", json!({})),
        (3, "/0/sourceGroupId", json!("00gFull")),
        (3, "/0/sourceGroupId", Value::Null),
        (4, "", json!([{"id":"0oaExample"},{"id":"0oaOther"}])),
        (4, "", json!([])),
        (5, "", json!([{"type":"APP_ADMIN"}])),
    ] {
        let mut pages = discovery();
        *pages[page].pointer_mut(field).unwrap() = value;
        let (client, requests) = client(&config, pages.into_iter().map(ok).collect(), []);
        assert!(
            client.api.inventory(client.groups).is_err(),
            "{page} {field}"
        );
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
    let mismatched = Config::from_toml_str(&POLICY.replace("00gView", "00gAnother")).unwrap();
    let (client, _) = client(&mismatched, discovery().into_iter().map(ok).collect(), []);
    assert!(matches!(
        client.api.inventory(client.groups),
        Err(ApiError::Mapping)
    ));
}

#[test]
fn only_a_single_active_synchronized_group_assignment_linked_by_ids_and_email_can_pass() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let people = inactive(&[ADA.1]);
    for (field, value) in [
        ("/externalId", json!("43")),
        ("/externalId", Value::Null),
        ("/scope", json!("USER")),
        ("/status", json!("SUSPENDED")),
        ("/syncState", json!("SYNCING")),
        ("/syncState", json!("DISABLED")),
        ("/credentials/userName", json!("ada@other.example.com")),
        ("/profile/email", json!("bea@example.com")),
        ("/profile/seatType", json!("Dev")),
        ("/profile", json!({"seatType":"Full","figmaAdmin":true})),
        ("/_embedded/user/status", json!("SUSPENDED")),
        ("/_embedded/user/id", json!("00u43")),
        ("/_embedded/user/profile/email", json!("other@example.com")),
        (
            "/_embedded/user/profile",
            json!({"email":ADA.1, "emailVerified":false}),
        ),
    ] {
        let mut ada = app_user(ADA, Full);
        *ada.pointer_mut(field).unwrap() = value;
        let (client, _) = client(&config, inventory(&[ada], &[Full]), [scim(ADA, Full)]);
        let (plan, _) = client.preview(&people, today()).unwrap();
        assert!(
            plan.eligible.is_empty() && plan.blocked.len() == 1,
            "{field}"
        );
    }
    for seats in [&[][..], &[Dev], &[Full, View]] {
        let (client, _) = client(
            &config,
            inventory(&[app_user(ADA, Full)], seats),
            [scim(ADA, Full)],
        );
        let (plan, _) = client.preview(&people, today()).unwrap();
        assert!(plan.eligible.is_empty() && plan.blocked.len() == 1);
    }
    let plan = preview(&config, &[ADA], Full);
    let candidate = &plan.eligible[0];
    assert_eq!(candidate.assignment.user_id, "00u42");
    assert_eq!(candidate.user_id(), "42");
    assert_eq!(candidate.assignment.source, "00gFull");
    assert_eq!(candidate.assignment.destination, "00gView");
}

#[test]
fn duplicate_upstream_or_downstream_identities_fail_closed() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (path, value) in [
        ("/id", "00u42"),
        ("/externalId", "42"),
        ("/credentials/userName", "ADA@example.com"),
        ("/profile/email", "ada@EXAMPLE.com"),
        ("/_embedded/user/profile/email", "ada@example.com"),
    ] {
        let mut other = app_user(BEA, Full);
        *other.pointer_mut(path).unwrap() = json!(value);
        let (client, _) = client(
            &config,
            inventory(&[app_user(ADA, Full), other], &[Full]),
            [],
        );
        assert!(matches!(
            client.api.inventory(client.groups),
            Err(ApiError::Duplicate)
        ));
    }
}

#[test]
fn upgrades_and_view_downgrades_verify_the_overlap_before_removing_only_the_source() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (source, target, winner) in [(Full, View, Full), (View, Dev, Dev)] {
        let plan = preview(&config, &[ADA], source);
        let candidate = &plan.eligible[0];
        assert_eq!(candidate.change.target(), target);
        let mut replies = before_removal(ADA, source, target, winner);
        replies.push(accepted());
        replies.extend(state(ADA, target, &[target]));
        let (client, requests) = client(
            &config,
            replies,
            [
                scim(ADA, source),
                scim(ADA, winner),
                scim(ADA, winner),
                scim(ADA, target),
            ],
        );
        assert!(matches!(
            client.apply_one(candidate, plan.as_of),
            Ok(Outcome::Verified)
        ));
        let requests = requests.lock().unwrap();
        let events: Vec<_> = requests
            .iter()
            .filter_map(|r| {
                if r.uri().host() == Some("www.figma.com") {
                    assert_eq!(r.method(), "GET");
                    assert_eq!(r.uri().path(), "/scim/v2/123/Users");
                    assert!(r.uri().query().unwrap().contains("filter=userName"));
                    return Some("Figma");
                }
                assert!(r.body().is_empty());
                match r.method().as_str() {
                    "PUT" => {
                        assert_eq!(
                            r.uri().path(),
                            format!("/api/v1/groups/00g{target}/users/00u42")
                        );
                        assert_eq!(r.headers()["content-length"], "0");
                        Some("add")
                    }
                    "DELETE" => {
                        assert_eq!(
                            r.uri().path(),
                            format!("/api/v1/groups/00g{source}/users/00u42")
                        );
                        Some("remove")
                    }
                    "GET" => match r.uri().path() {
                        "/api/v1/users/00u42/groups" => Some("memberships"),
                        "/api/v1/apps/0oaExample/users/00u42" => Some("app user"),
                        _ => None,
                    },
                    _ => panic!("unexpected write"),
                }
            })
            .collect();
        assert_eq!(
            events,
            [
                "Figma",
                "app user",
                "memberships",
                "add",
                "Figma",
                "app user",
                "memberships",
                "Figma",
                "app user",
                "memberships",
                "remove",
                "app user",
                "memberships",
                "Figma",
            ]
        );
    }
}

#[test]
fn preflight_skips_an_effective_target_but_never_resumes_a_partial_or_changed_assignment() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let candidate = &plan.eligible[0];
    let mut replies: Vec<_> = discovery().into_iter().map(ok).collect();
    replies.extend(state(ADA, View, &[View]));
    let (already, requests) = client(&config, replies, [scim(ADA, View)]);
    assert!(matches!(
        already.apply_one(candidate, today()),
        Ok(Outcome::AlreadyAtTarget)
    ));
    assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));

    let mut admin = http::user(ADA.0, ADA.1, "Full");
    admin[http::FIGMA]["figmaAdmin"] = json!(true);
    for (assignment, figma) in [
        (state(ADA, Full, &[View, Full]), scim(ADA, Full)),
        (state(ADA, Full, &[Full, Dev]), scim(ADA, Full)),
        (state(ADA, Full, &[]), scim(ADA, Full)),
        (state(ADA, View, &[View]), scim(ADA, Full)),
        (state(ADA, Full, &[Full]), scim(ADA, Dev)),
        (state(ADA, Full, &[Full]), http::users(&[admin])),
        (state(BEA, Full, &[Full]), scim(ADA, Full)),
    ] {
        let mut replies: Vec<_> = discovery().into_iter().map(ok).collect();
        replies.extend(assignment);
        let (client, requests) = client(&config, replies, [figma]);
        assert!(matches!(
            client.apply_one(candidate, today()),
            Err(ApplyError::Preflight(_))
        ));
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
    let mut inherited = before_add(ADA, Full);
    *inherited.last_mut().unwrap() = ok(json!([{"id":"0prExample"}]));
    let (client, _) = client(&config, inherited, [scim(ADA, Full)]);
    assert!(matches!(
        client.apply_one(candidate, today()),
        Err(ApplyError::Preflight(Error::Okta(ApiError::Ownership)))
    ));
}

#[test]
fn rejected_or_uncertain_additions_and_removals_are_not_retried() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    for remove in [false, true] {
        for (failure, message) in [
            (response(403, json!(ADA.1)), "rejected"),
            (response(503, json!(ADA.1)), "outcome unknown"),
            (response(200, json!(ADA.1)), "outcome unknown"),
            (Err(ureq::Error::BadUri(ADA.1.into())), "outcome unknown"),
        ] {
            let mut replies = if remove {
                before_removal(ADA, Full, View, Full)
            } else {
                before_add(ADA, Full)
            };
            replies.push(failure);
            let (client, requests) = client(
                &config,
                replies,
                [scim(ADA, Full), scim(ADA, Full), scim(ADA, Full)],
            );
            let error = client.apply_one(&plan.eligible[0], today()).err().unwrap();
            assert!(matches!(
                (&error, remove),
                (ApplyError::Add { .. }, false) | (ApplyError::Remove { .. }, true)
            ));
            assert!(error.to_string().contains(message) && !error.to_string().contains('@'));
            assert_eq!(
                requests
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|r| r.method() != "GET")
                    .count(),
                if remove { 2 } else { 1 }
            );
        }
    }
}

#[test]
fn missing_destination_lost_assignment_or_mapping_drift_never_removes_the_source() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let mut changed = discovery();
    changed[1][3]["profile"]["seatType"] = json!("Full");
    let mut drift = state(ADA, Full, &[Full, View])
        .into_iter()
        .collect::<Vec<_>>();
    drift.extend(changed.into_iter().map(ok));
    let mut lost = before_removal(ADA, Full, View, Full);
    *lost.last_mut().unwrap() = ok(json!([{"id":"00gFull","type":"OKTA_GROUP"}]));
    let mut not_added = before_add(ADA, Full);
    not_added.push(accepted());
    for _ in 0..READ_ATTEMPTS {
        not_added.extend(state(ADA, Full, &[Full]));
    }
    let mut unassigned = before_add(ADA, Full);
    unassigned.extend([accepted(), response(404, Value::Null)]);
    let mut remapped = before_add(ADA, Full);
    remapped.push(accepted());
    remapped.extend(drift);
    for replies in [not_added, lost, unassigned, remapped] {
        let (client, requests) = client(
            &config,
            replies,
            (0..=READ_ATTEMPTS).map(|_| scim(ADA, Full)),
        );
        let result = client.apply_one(&plan.eligible[0], today());
        assert!(matches!(result, Err(ApplyError::Retained(_))));
        let requests = requests.lock().unwrap();
        assert_eq!(requests.iter().filter(|r| r.method() == "PUT").count(), 1);
        assert!(!requests.iter().any(|r| r.method() == "DELETE"));
    }
}

#[test]
fn a_delayed_upgrade_keeps_the_original_group_until_figma_confirms_the_winner() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], View);
    let mut replies = before_add(ADA, View);
    replies.push(accepted());
    for _ in 0..READ_ATTEMPTS {
        replies.extend(state(ADA, Dev, &[View, Dev]));
    }
    let (client, requests) = client(
        &config,
        replies,
        (0..=READ_ATTEMPTS).map(|_| scim(ADA, View)),
    );
    assert!(matches!(
        client.apply_one(&plan.eligible[0], today()),
        Err(ApplyError::Retained(Error::Overlap))
    ));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.method() == "PUT").count(), 1);
    assert!(!requests.iter().any(|r| r.method() == "DELETE"));
}

#[test]
fn verification_waits_for_both_systems_and_stops_on_inconsistent_evidence() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let start = || {
        let mut replies = before_removal(ADA, Full, View, Full);
        replies.push(accepted());
        replies
    };
    let mut replies = start();
    let mut syncing = app_user(ADA, View);
    syncing["syncState"] = json!("SYNCING");
    replies.extend([
        ok(syncing),
        ok(json!([{"id":"00gView","type":"OKTA_GROUP"}])),
    ]);
    replies.extend(state(ADA, View, &[View]));
    replies.extend(state(ADA, View, &[View]));
    let figma = [Full, Full, Full, Full, Full, View].map(|seat| scim(ADA, seat));
    let (delayed, requests) = client(&config, replies, figma);
    assert!(matches!(
        delayed.apply_one(&plan.eligible[0], today()),
        Ok(Outcome::Verified)
    ));
    assert_eq!(
        requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.method() != "GET")
            .count(),
        2
    );
    for (observed, figma) in [
        (state(ADA, View, &[Full]), scim(ADA, View)),
        (state(ADA, View, &[View]), scim(ADA, Collab)),
        (state(ADA, View, &[View]), scim(BEA, View)),
        (state(ADA, View, &[View]), response(429, Value::Null)),
    ] {
        let mut replies = start();
        replies.extend(observed);
        let (client, _) = client(
            &config,
            replies,
            [scim(ADA, Full), scim(ADA, Full), scim(ADA, Full), figma],
        );
        assert!(matches!(
            client.apply_one(&plan.eligible[0], today()),
            Err(ApplyError::Unverified(_))
        ));
    }
}
