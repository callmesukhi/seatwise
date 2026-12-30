use serde_json::{Value, json};

use super::api::Error as GraphError;
use super::mock::*;
use super::*;
use crate::Seat::{Collab, Dev, Full, View};
use crate::figma::Outcome;
use crate::figma::mock::{self as http, Requests, inactive, response, users};
use crate::http::READ_ATTEMPTS;
use crate::snapshot::Verification;

fn writes(requests: &Requests) -> Vec<String> {
    requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.method() != "GET")
        .map(|r| r.method().to_string())
        .collect()
}

#[test]
fn discovery_checks_the_directory_app_and_all_four_graph_grants_without_a_figma_token() {
    let config = Config::from_toml_str(POLICY.split("[entra.groups]").next().unwrap()).unwrap();
    let policy = Policy::new(&config).unwrap();
    assert!(policy.groups().is_err());
    assert!(matches!(
        Graph::new(policy.settings, "a\nb"),
        Err(GraphError::InvalidToken)
    ));
    let mut graph = Graph::new(policy.settings, "graph-example").unwrap();
    let log = Requests::default();
    intercept(&mut graph, discovered(), &log);
    let mapping = graph.discover().unwrap();
    let requests = log.lock().unwrap();
    assert_eq!(requests[0].uri().path(), "/v1.0/organization");
    let app = format!("/v1.0/servicePrincipals/{APP}");
    assert_eq!(requests[1].uri().path(), app);
    assert_eq!(
        requests[2].uri().path(),
        format!("{app}/synchronization/jobs")
    );
    assert_eq!(
        requests[3].uri().path(),
        format!("{app}/synchronization/jobs/FigmaOutDelta.example-1/schema")
    );
    assert_eq!(requests[4].uri().path(), format!("{app}/appRoleAssignedTo"));
    for seat in Seat::ALL {
        let grant = mapping.grant(seat);
        assert_eq!(grant.group_id.as_str(), group(seat));
        assert_eq!(grant.role_id.as_str(), role(seat));
        for suffix in [
            "",
            "/appRoleAssignments",
            "/memberOf",
            "/members/microsoft.graph.group",
        ] {
            let path = format!("/v1.0/groups/{}{suffix}", group(seat));
            assert!(requests.iter().any(|r| r.uri().path() == path), "{path}");
        }
    }
    for r in requests.iter() {
        assert_eq!(r.method(), "GET");
        assert_eq!(r.headers()["Cache-Control"], "no-cache, no-store");
        assert!(r.body().is_empty());
    }
}

#[test]
fn graph_preserves_opaque_continuations_and_consistency_across_empty_pages() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let next = "https://graph.microsoft.com/v1.0/groups?$skiptoken=abc%2FX%3D";
    let first = |link: &str| ok(json!({"value":[], "@odata.nextLink":link, "@odata.count":2}));
    let path = "groups?$count=true";
    let (connection, requests) =
        client(&config, vec![first(next), ok(json!({"value":[1, 2]}))], []);
    assert_eq!(connection.graph.list::<usize>(path).unwrap(), [1, 2]);
    let requests = requests.lock().unwrap();
    assert_eq!(requests[1].uri().to_string(), next);
    for request in requests.iter() {
        assert_eq!(request.headers()["ConsistencyLevel"], "eventual");
    }
    for invalid in [
        next.replace("https:", "http:"),
        next.replace(".com", ".com.example.org"),
        next.replace("/groups", "/users"),
        next.replace("/groups", "/groups/extra"),
        format!("{next}#fragment"),
        next.split('?').next().unwrap().to_owned(),
    ] {
        let (client, requests) = client(&config, vec![first(&invalid)], []);
        assert!(matches!(
            client.graph.list::<usize>(path),
            Err(GraphError::Pagination)
        ));
        assert_eq!(requests.lock().unwrap().len(), 1);
    }
    for replies in [
        vec![first(next), first(next)],
        vec![first(next), ok(json!({"value":[1]}))],
        vec![first(next), ok(json!({"value":[1,2], "@odata.count":3}))],
        vec![ok(json!({"value":[]}))],
        vec![ok(
            json!({"value":[], "@odata.count":0, "@odata.nextLink":null}),
        )],
    ] {
        let (client, _) = client(&config, replies, []);
        assert!(client.graph.list::<usize>(path).is_err());
    }
}

#[test]
fn rejects_foreign_apps_extra_grants_and_non_dedicated_security_groups() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (page, pointer, value) in [
        (0, "/value/0/id", json!(APP)),
        (1, "/accountEnabled", json!(false)),
        (1, "/preferredSingleSignOnMode", json!(null)),
        (1, "/appRoleAssignmentRequired", json!(false)),
        (1, "/appRoles/0/allowedMemberTypes", json!(["Application"])),
        (1, "/appRoles/0/isEnabled", json!(false)),
        (1, "/appRoles/0/value", json!("dev")),
        (1, "/appRoles/0/value", json!("View")),
        (1, "/appRoles/0/id", json!(role(Full))),
        (4, "/value/0/principalType", json!("User")),
        (4, "/value/0/principalId", json!(group(Full))),
        (4, "/value/0/resourceId", json!(TENANT)),
        (
            4,
            "/value",
            json!([
                grant(Full),
                grant(Dev),
                grant(Collab),
                grant(View),
                grant(Dev)
            ]),
        ),
        (
            5,
            "/value/0/membershipRule",
            json!(format!(
                "user.memberOf -any (group.objectId -in ['{}'])",
                group(View)
            )),
        ),
        (6, "/groupTypes", json!(["DynamicMembership"])),
        (
            6,
            "/membershipRule",
            json!("user.department -eq \"Example\""),
        ),
        (6, "/mailEnabled", json!(true)),
        (6, "/securityEnabled", json!(false)),
        (6, "/assignedLicenses", json!([{}])),
        (6, "/isAssignableToRole", json!(true)),
        (6, "/isManagementRestricted", json!(true)),
        (6, "/visibility", json!("HiddenMembership")),
        (6, "/onPremisesSyncEnabled", json!(true)),
        (6, "/onPremisesSyncEnabled", json!(false)),
        (7, "/value", json!([grant(Full), grant(Dev)])),
        (8, "/value", json!([{"id":TENANT}])),
        (9, "", counted(&[json!({"id":group(View)})])),
    ] {
        let mut pages = discovery();
        *pages[page].pointer_mut(pointer).unwrap() = value;
        let (client, requests) = client(&config, pages.into_iter().map(ok).collect(), []);
        assert!(client.graph.discover().is_err(), "page {page}: {pointer}");
        assert!(writes(&requests).is_empty());
    }
    let mut pages = discovery();
    pages[6]
        .as_object_mut()
        .unwrap()
        .remove("onPremisesSyncEnabled");
    let (client, _) = client(&config, pages.into_iter().map(ok).collect(), []);
    assert!(matches!(client.graph.discover(), Err(GraphError::Invalid)));
}

#[test]
fn provisioning_requires_a_healthy_job_and_unambiguous_user_mapping() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (field, value) in [
        ("id", json!("../other")),
        ("schedule", json!({"state":"Disabled"})),
        (
            "status",
            json!({"code":"Active","countSuccessiveCompleteFailures":0,"lastExecution":{"state":"EntryLevelErrors"}}),
        ),
        (
            "synchronizationJobSettings",
            json!([{"name":"SyncAll", "value":"true"}]),
        ),
    ] {
        let mut pages = discovery();
        pages[2]["value"][0][field] = value;
        let (client, requests) = client(&config, pages.into_iter().map(ok).collect(), []);
        assert!(matches!(client.graph.discover(), Err(GraphError::Job)));
        assert_eq!(requests.lock().unwrap().len(), 3);
    }
    for (pointer, value) in [
        ("/enabled", json!(false)),
        ("/flowTypes", json!("Add, Delete")),
        (
            "/scope",
            json!({"groups":[{}],"categoryFilterGroups":[],"inputFilterGroups":[]}),
        ),
        ("/attributeMappings/0/flowType", json!("ObjectAddOnly")),
        (
            "/attributeMappings/0/source/expression",
            json!("SingleAppRoleAssignment([appRoleAssignments])"),
        ),
        ("/attributeMappings/1/source/name", json!("mail")),
        (
            "/attributeMappings/2/source/expression",
            json!("Not([accountEnabled])"),
        ),
        (
            "/attributeMappings/3/targetAttributeName",
            json!("urn:example:User:figmaAdmin"),
        ),
        (
            "/attributeMappings/3/targetAttributeName",
            json!("roles.value"),
        ),
        (
            "/attributeMappings/3/targetAttributeName",
            json!("externalId"),
        ),
    ] {
        let mut pages = discovery();
        let mapping = &mut pages[3]["synchronizationRules"][0]["objectMappings"][0];
        *mapping.pointer_mut(pointer).unwrap() = value;
        let (client, _) = client(&config, pages.into_iter().map(ok).collect(), []);
        assert!(
            matches!(client.graph.discover(), Err(GraphError::Schema)),
            "{pointer}"
        );
    }
    let mut single = discovery();
    single[3]["directories"][0]["objects"][0]["attributes"][0]["multivalued"] = json!(false);
    let mut fallback = discovery();
    fallback[3]["synchronizationRules"][0]["objectMappings"][0]["attributeMappings"][2]["defaultValue"] =
        json!("false");
    let mut filtered = discovery();
    filtered[3]["synchronizationRules"][0]["groupFilter"] = json!({"groups":[{}]});
    let mut extra = discovery();
    let objects = extra[3]["synchronizationRules"][0]["objectMappings"]
        .as_array_mut()
        .unwrap();
    let mut second = objects[0].clone();
    second["sourceObjectName"] = json!("Group");
    objects.push(second);
    for pages in [single, extra, fallback, filtered] {
        let (client, _) = client(&config, pages.into_iter().map(ok).collect(), []);
        assert!(matches!(client.graph.discover(), Err(GraphError::Schema)));
    }
}

#[test]
fn preview_requires_the_same_member_email_object_id_and_single_direct_seat() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let csv = inactive(&[ADA.1]);
    let blocked = |user: Value, scim: Value, memberships: &[Seat]| {
        let (client, requests) = client(&config, roster(&[user], memberships), [users(&[scim])]);
        let (plan, _) = client.preview(&csv, today()).unwrap();
        assert!(plan.eligible.is_empty());
        assert_eq!(plan.blocked.len(), 1);
        assert!(writes(&requests).is_empty());
        assert!(
            !requests
                .lock()
                .unwrap()
                .iter()
                .any(|r| r.uri().path().contains("/users/"))
        );
    };
    for (field, value) in [
        ("accountEnabled", json!(false)),
        ("userType", json!("Guest")),
        ("externalUserState", json!("Accepted")),
        ("mail", json!(null)),
        ("mail", json!(BEA.1)),
        ("userPrincipalName", json!(BEA.1)),
    ] {
        let mut user = profile(ADA);
        user[field] = value;
        blocked(user, linked(ADA, Full), &[Full]);
    }
    for (field, value) in [
        ("externalId", json!(null)),
        ("externalId", json!("invalid")),
        ("externalId", json!(uid(BEA))),
        ("active", json!(false)),
        (http::FIGMA, json!({})),
        (http::FIGMA, json!({"figmaAdmin":true})),
        (
            "roles",
            json!([{"type":"seatType","value":"Dev"},{"type":"seatType","value":"Full"}]),
        ),
    ] {
        let mut user = linked(ADA, Full);
        user[field] = value;
        blocked(profile(ADA), user, &[Full]);
    }
    for seats in [&[][..], &[Dev], &[Full, View]] {
        blocked(profile(ADA), linked(ADA, Full), seats);
    }
}

#[test]
fn duplicate_links_or_normalized_addresses_stop_the_inventory() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let mut wrong_email = profile(BEA);
    wrong_email["userPrincipalName"] = json!(ADA.1);
    let mut wrong_id = linked(BEA, Full);
    wrong_id["externalId"] = json!(uid(ADA));
    for (profiles, accounts) in [
        (
            [profile(ADA), wrong_email],
            [linked(ADA, Full), linked(BEA, Full)],
        ),
        ([profile(ADA), profile(BEA)], [linked(ADA, Full), wrong_id]),
    ] {
        let (client, _) = client(&config, roster(&profiles, &[Full]), [users(&accounts)]);
        assert!(matches!(
            client.preview(&inactive(&[ADA.1]), today()),
            Err(Error::Graph(GraphError::Duplicate))
        ));
    }
}

#[test]
fn preview_requires_the_effective_grant_to_come_from_the_matching_group() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let mut direct = grant(Full);
    direct["principalType"] = json!("User");
    direct["principalId"] = json!(uid(ADA));
    let mut wrong = grant(Full);
    wrong["appRoleId"] = json!(role(Dev));
    for grants in [
        vec![],
        vec![direct],
        vec![wrong],
        vec![grant(Dev)],
        vec![grant(Full), grant(Full)],
        vec![grant(Full), grant(View)],
    ] {
        let mut replies = roster(&[profile(ADA), profile(BEA)], &[Full]);
        replies.extend([ok(counted(&grants)), ok(counted(&[grant(Full)]))]);
        let (client, requests) = client(
            &config,
            replies,
            [users(&[linked(ADA, Full), linked(BEA, Full)])],
        );
        let (plan, _) = client.preview(&inactive(&[ADA.1, BEA.1]), today()).unwrap();
        assert_eq!(plan.blocked[0].0, 2);
        assert_eq!(plan.eligible.len(), 1);
        let candidate = &plan.eligible[0];
        assert_eq!(candidate.record, 3);
        assert_eq!(candidate.assignment.user_id.as_str(), uid(BEA));
        assert_eq!(candidate.user_id(), BEA.0);
        let requests = requests.lock().unwrap();
        let last = requests.last().unwrap();
        assert_eq!(
            last.uri().path(),
            format!("/v1.0/users/{}/appRoleAssignments", uid(BEA))
        );
        assert!(
            last.uri()
                .query()
                .unwrap()
                .contains(&format!("resourceId%20eq%20{APP}"))
        );
        assert_eq!(last.headers()["ConsistencyLevel"], "eventual");
    }
}

#[test]
fn moves_only_membership_references_in_order_regardless_of_the_overlap_winner() {
    let config = Config::from_toml_str(POLICY).unwrap();
    for (source, target) in [(Full, View), (View, Dev)] {
        let plan = preview(&config, &[ADA], source);
        let candidate = &plan.eligible[0];
        assert_eq!(candidate.change.target(), target);
        for winner in [source, target] {
            let mut replies = after_removal(source, target);
            replies.extend(state(ADA, &[target], &[target]));
            let (client, requests) = client(
                &config,
                replies,
                [source, winner, winner, target].map(|s| scim(ADA, s)),
            );
            assert!(matches!(
                client.apply_one(candidate, today()),
                Ok(Outcome::Verified)
            ));
            let requests = requests.lock().unwrap();
            let mut events = Vec::new();
            for r in requests.iter() {
                let uri = r.uri();
                if uri.host() == Some("www.figma.com") {
                    assert_eq!(r.method(), "GET");
                    assert_eq!(uri.path(), "/scim/v2/123/Users");
                    let query = uri.query().unwrap();
                    assert!(query.contains("filter=externalId") && query.contains(&uid(ADA)));
                    events.push("Figma");
                    continue;
                }
                assert_eq!(uri.host(), Some("graph.microsoft.com"));
                match r.method().as_str() {
                    "GET" if uri.path().ends_with("/organization") => events.push("directory"),
                    "GET" if uri.path() == format!("/v1.0/users/{}/memberOf", uid(ADA)) => {
                        events.push("groups")
                    }
                    "GET"
                        if uri.path() == format!("/v1.0/users/{}/appRoleAssignments", uid(ADA)) =>
                    {
                        events.push("grants")
                    }
                    "GET" => assert!(r.body().is_empty()),
                    "POST" => {
                        assert_eq!(
                            uri.path_and_query().unwrap().as_str(),
                            format!("/v1.0/groups/{}/members/$ref", group(target))
                        );
                        assert_eq!(r.headers()["Content-Type"], "application/json");
                        assert_eq!(
                            serde_json::from_str::<Value>(r.body()).unwrap(),
                            json!({
                                "@odata.id": format!("https://graph.microsoft.com/v1.0/directoryObjects/{}", uid(ADA))
                            })
                        );
                        events.push("add");
                    }
                    "DELETE" => {
                        assert_eq!(
                            uri.path_and_query().unwrap().as_str(),
                            format!("/v1.0/groups/{}/members/{}/$ref", group(source), uid(ADA))
                        );
                        assert!(r.body().is_empty());
                        events.push("remove");
                    }
                    _ => panic!("unexpected Graph write"),
                }
            }
            assert_eq!(
                events,
                [
                    "directory",
                    "grants",
                    "Figma",
                    "groups",
                    "add",
                    "grants",
                    "Figma",
                    "groups",
                    "directory",
                    "grants",
                    "Figma",
                    "groups",
                    "remove",
                    "directory",
                    "grants",
                    "Figma",
                    "groups",
                ]
            );
        }
    }
}

#[test]
fn preflight_only_skips_a_confirmed_target_and_never_replays_partial_moves() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let candidate = &plan.eligible[0];
    let (done, requests) = client(&config, before_add(View), [scim(ADA, View)]);
    assert!(matches!(
        done.apply_one(candidate, today()),
        Ok(Outcome::AlreadyAtTarget)
    ));
    assert!(writes(&requests).is_empty());

    let mut relinked = linked(ADA, Full);
    relinked["externalId"] = json!(uid(BEA));
    let mut changed_id = linked(ADA, Full);
    changed_id["id"] = json!(BEA.0);
    for (graph, figma) in [
        (state(ADA, &[Full, View], &[Full, View]), scim(ADA, Full)),
        (state(ADA, &[Full, Dev], &[Full]), scim(ADA, Full)),
        (state(ADA, &[View], &[View]), scim(ADA, Full)),
        (state(ADA, &[Full], &[View]), scim(ADA, View)),
        (state(ADA, &[], &[Full]), scim(ADA, Full)),
        (state(ADA, &[Full], &[Full]), scim(ADA, Dev)),
        (state(ADA, &[Full], &[Full]), users(&[relinked])),
        (state(ADA, &[Full], &[Full]), users(&[changed_id])),
        (state(BEA, &[Full], &[Full]), scim(ADA, Full)),
    ] {
        let mut pages = discovered();
        pages.extend(graph);
        let (client, requests) = client(&config, pages, [figma]);
        assert!(matches!(
            client.apply_one(candidate, today()),
            Err(ApplyError::Preflight(_))
        ));
        assert!(writes(&requests).is_empty());
    }
    for (policy, date) in [
        (POLICY.to_owned(), jiff::civil::date(2000, 1, 1)),
        (POLICY.replace("dry_run = false", "dry_run = true"), today()),
        (POLICY.replace("apply_downgrades = true", ""), today()),
    ] {
        let config = Config::from_toml_str(&policy).unwrap();
        let (client, requests) = client(&config, before_add(Full), [scim(ADA, Full)]);
        assert!(matches!(
            client.apply_one(candidate, date),
            Err(ApplyError::Preflight(_))
        ));
        assert!(writes(&requests).is_empty());
    }
}

#[test]
fn failed_or_uncertain_writes_are_not_retried_or_echoed() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    for remove in [false, true] {
        for (failure, message) in [
            (response(403, json!(ADA.1)), "rejected"),
            (response(429, json!(ADA.1)), "rejected"),
            (response(503, json!(ADA.1)), "outcome unknown"),
            (response(200, json!(ADA.1)), "outcome unknown"),
            (Err(ureq::Error::BadUri(ADA.1.into())), "outcome unknown"),
        ] {
            let mut pages = if remove {
                before_removal(Full, View)
            } else {
                before_add(Full)
            };
            pages.push(failure);
            let (client, requests) = client(&config, pages, (0..3).map(|_| scim(ADA, Full)));
            let err = client.apply_one(&plan.eligible[0], today()).err().unwrap();
            assert!(matches!(
                (&err, remove),
                (ApplyError::Add { .. }, false) | (ApplyError::Remove { .. }, true)
            ));
            assert!(err.to_string().contains(message) && !err.to_string().contains('@'));
            assert_eq!(writes(&requests).len(), if remove { 2 } else { 1 });
        }
    }
}

#[test]
fn retain_source_if_grants_lag_or_the_final_ownership_and_overlap_checks_fail() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let both = &[Full, View];
    let mut lag = before_add(Full);
    lag.push(accepted());
    for _ in 0..READ_ATTEMPTS {
        lag.extend(state(ADA, both, &[Full]));
    }
    let mut lost = before_removal(Full, View);
    *lost.last_mut().unwrap() = ok(memberships(&[Full]));
    let mut remapped = before_add(Full);
    remapped.push(accepted());
    remapped.extend(state(ADA, both, both));
    let mut changed = discovery();
    changed[6]["assignedLicenses"] = json!([{}]);
    remapped.extend(changed.into_iter().map(ok));
    for graph in [lag, lost, remapped] {
        let (client, requests) =
            client(&config, graph, (0..=READ_ATTEMPTS).map(|_| scim(ADA, Full)));
        assert!(matches!(
            client.apply_one(&plan.eligible[0], today()),
            Err(ApplyError::Retained(_))
        ));
        assert_eq!(writes(&requests), ["POST"]);
    }
    let (client, requests) = client(
        &config,
        before_removal(Full, View),
        [scim(ADA, Full), scim(ADA, View), scim(ADA, Collab)],
    );
    assert!(matches!(
        client.apply_one(&plan.eligible[0], today()),
        Err(ApplyError::Retained(Error::Drift))
    ));
    assert_eq!(writes(&requests), ["POST"]);
}

#[test]
fn delayed_overlap_and_final_sync_retry_reads_only() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    let both = &[Full, View];
    let mut pages = before_add(Full);
    pages.push(accepted());
    pages.extend(state(ADA, both, &[Full]));
    pages.extend(state(ADA, both, both));
    pages.extend(discovered());
    pages.extend(state(ADA, both, both));
    pages.push(accepted());
    pages.extend(discovered());
    pages.extend(state(ADA, &[View], both));
    pages.extend(state(ADA, &[View], &[View]));
    pages.extend(state(ADA, &[View], &[View]));
    let (client, requests) = client(
        &config,
        pages,
        [Full, Full, Full, Full, View, Full, View].map(|s| scim(ADA, s)),
    );
    assert!(matches!(
        client.apply_one(&plan.eligible[0], today()),
        Ok(Outcome::Verified)
    ));
    assert_eq!(writes(&requests), ["POST", "DELETE"]);
}

#[test]
fn an_accepted_removal_is_not_success_if_access_or_the_linked_identity_changed() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    for (graph, figma) in [
        (state(ADA, &[], &[View]), scim(ADA, View)),
        (state(ADA, &[View], &[View]), scim(ADA, Collab)),
        (state(ADA, &[View], &[View]), scim(BEA, View)),
        (state(ADA, &[View], &[Full]), scim(ADA, View)),
    ] {
        let mut pages = after_removal(Full, View);
        pages.extend(graph);
        let (client, requests) = client(
            &config,
            pages,
            [scim(ADA, Full), scim(ADA, Full), scim(ADA, Full), figma],
        );
        assert!(matches!(
            client.apply_one(&plan.eligible[0], today()),
            Err(ApplyError::Unverified(_))
        ));
        assert_eq!(writes(&requests), ["POST", "DELETE"]);
    }
}

fn old_snapshot(config: &Config, people: &[Person]) -> Value {
    let plan = preview(config, people, Full);
    let (client, _) = client(config, vec![], []);
    let mut data = client.snapshot_data(&plan.eligible.iter().collect::<Vec<_>>());
    data["version"] = json!(1);
    data["export_date"] = json!("2001-01-01");
    data["created_at"] = json!("2001-01-02T00:00:00Z");
    data
}

#[test]
fn snapshots_require_the_original_provider_tenants_safe_ids_and_unambiguous_bindings() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let policy = Policy::new(&config).unwrap();
    let original = old_snapshot(&config, &[ADA, BEA]);
    let parse = |data: &Value| parse_snapshot(data.to_string().as_bytes(), policy);
    assert_eq!(parse(&original).unwrap().len(), 2);
    for (pointer, value) in [
        ("/version", json!(2)),
        ("/provider", json!("okta")),
        ("/tenant_id", json!(APP)),
        ("/service_principal_id", json!(TENANT)),
        ("/figma_tenant_id", json!("124")),
        ("/created_at", json!("bad")),
        ("/export_date", json!("2000-12-31")),
        ("/export_date", json!("2001-01-03")),
        ("/changes", json!([])),
        ("/changes/0/record", json!(1)),
        ("/changes/1/record", json!(2)),
        ("/changes/1/figma_user_id", json!("42")),
        ("/changes/1/figma_user_id", json!("042")),
        (
            "/changes/1/assignment/entra_user_id",
            json!(uid(ADA).to_ascii_uppercase()),
        ),
        ("/changes/1/assignment/entra_user_id", json!("../other")),
        ("/changes/0/assignment/source/seat", json!("Admin")),
        ("/changes/0/assignment/source/group_id", json!(group(Dev))),
        ("/changes/0/assignment/source/role_id", json!(role(Dev))),
        (
            "/changes/0/assignment/destination",
            original["changes"][0]["assignment"]["source"].clone(),
        ),
    ] {
        let mut data = original.clone();
        *data.pointer_mut(pointer).unwrap() = value;
        assert!(parse(&data).is_err(), "{pointer}");
    }
    let mut extra = original.clone();
    extra["changes"][0]["assignment"]["active"] = json!(false);
    assert!(parse(&extra).is_err());
    let mut same_role = original;
    for row in same_role["changes"].as_array_mut().unwrap() {
        row["assignment"]["source"]["role_id"] = json!(role(View));
    }
    assert!(parse(&same_role).is_err());
}

#[test]
fn verification_uses_the_global_batch_ceiling_not_the_current_write_limit() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let policy = Policy::new(&config).unwrap();
    let mut snapshot = old_snapshot(&config, &[ADA]);
    let template = &snapshot["changes"][0];
    let limit = crate::config::MAX_CHANGES_PER_RUN_LIMIT;
    let rows: Vec<_> = (1..=limit + 1)
        .map(|n| {
            let mut row = template.clone();
            row["record"] = json!(n + 1);
            row["figma_user_id"] = json!(n.to_string());
            row["assignment"]["entra_user_id"] = json!(format!("eeeeeeee-eeee-eeee-eeee-{n:012}"));
            row
        })
        .collect();
    snapshot["changes"] = Value::Array(rows);
    assert!(parse_snapshot(snapshot.to_string().as_bytes(), policy).is_err());
    snapshot["changes"].as_array_mut().unwrap().pop();
    let records = parse_snapshot(snapshot.to_string().as_bytes(), policy).unwrap();
    assert_eq!(records.len(), limit as usize);
}

#[test]
fn verify_classifies_current_state_long_after_approval_without_writing() {
    use Verification::{AtSource, Overlap, Pending, Review, Verified};
    let config = Config::from_toml_str(POLICY).unwrap();
    let snapshot = old_snapshot(&config, &[ADA]);
    let dry_run = Config::from_toml_str(
        &POLICY
            .replace("dry_run = false", "")
            .replace("apply_downgrades = true", ""),
    )
    .unwrap();
    let policy = Policy::new(&dry_run).unwrap();
    let records = parse_snapshot(snapshot.to_string().as_bytes(), policy).unwrap();
    let both = &[View, Full];
    for (graph, figma, expected) in [
        (state(ADA, &[View], &[View]), scim(ADA, View), Verified),
        (state(ADA, &[View], &[View]), scim(ADA, Full), Pending),
        (state(ADA, &[View], both), scim(ADA, View), Pending),
        (state(ADA, &[Full], &[Full]), scim(ADA, Full), AtSource),
        (state(ADA, both, both), scim(ADA, Full), Overlap),
        (state(ADA, &[View], &[View]), scim(ADA, Dev), Review),
        (state(ADA, &[View], &[View]), scim(BEA, View), Review),
        (state(ADA, &[], &[View]), scim(ADA, View), Review),
        (state(ADA, &[View], &[]), scim(ADA, View), Review),
        (state(BEA, &[View], &[View]), scim(ADA, View), Review),
    ] {
        let mut pages = discovered();
        pages.extend(graph);
        let (client, requests) = client(&dry_run, pages, [figma]);
        assert_eq!(client.verify(&records).unwrap(), [(2, expected)]);
        assert!(writes(&requests).is_empty());
    }
    let mut pages = discovered();
    pages.push(response(403, json!(ADA.1)));
    let (denied, _) = client(&dry_run, pages, []);
    assert!(matches!(
        denied.verify(&records),
        Err(Error::Graph(GraphError::Access))
    ));
    let (failed, requests) = client(
        &dry_run,
        before_add(View),
        [Err(ureq::Error::BadUri(ADA.1.into()))],
    );
    assert!(matches!(
        failed.verify(&records),
        Err(Error::Figma(figma::ScimError::Transport))
    ));
    assert!(writes(&requests).is_empty());

    let mut remapped = snapshot;
    remapped["changes"][0]["assignment"]["source"]["role_id"] = json!(role(Dev));
    let records = parse_snapshot(remapped.to_string().as_bytes(), policy).unwrap();
    let (client, requests) = client(&dry_run, discovered(), []);
    assert!(matches!(
        client.verify(&records),
        Err(Error::Graph(GraphError::Mapping))
    ));
    assert!(writes(&requests).is_empty());
}
