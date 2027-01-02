use super::*;
use crate::config::ProviderKind::{self, *};
#[cfg(feature = "cli")]
use crate::figma::mock::{Requests, agent, response};
use crate::{Config, people::today};
use serde_json::{Value, json};

const UUIDS: [&str; 4] = [
    "11111111-1111-1111-1111-111111111111",
    "22222222-2222-2222-2222-222222222222",
    "33333333-3333-3333-3333-333333333333",
    "44444444-4444-4444-4444-444444444444",
];
#[cfg(feature = "cli")]
const USER: &str = "55555555-5555-5555-5555-555555555555";
const ENV: &str = "66666666-6666-6666-6666-666666666666";
const JC: &str = "0123456789abcdef01234567";
const EMAIL: &str = "lee@example.com";

fn policy(kind: ProviderKind) -> String {
    let (directory, host, groups) = match kind {
        Google => ("C123", "", ["g1", "g2", "g3", "g4"]),
        OneLogin => ("example", "", ["100", "200", "300", "400"]),
        JumpCloud => (
            JC,
            "host='console.eu.jumpcloud.com'",
            [
                "111111111111111111111111",
                "222222222222222222222222",
                "333333333333333333333333",
                "444444444444444444444444",
            ],
        ),
        PingOne => (ENV, "host='api.pingone.ca'", UUIDS),
        Keycloak => ("example", "host='sso.example.com'", UUIDS),
        Custom => ("trusted", "", ["paid", "dev", "collab", "free"]),
    };
    let [a, b, c, d] = groups;
    format!(
        "mode='identity_provider'\nfigma_plan='enterprise'\n[providers.{}]\ndirectory_id='{directory}'\nfigma_tenant_id='123'\n{host}\ngroups={{full='{a}', dev='{b}', collab='{c}', view='{d}'}}\n",
        kind.as_str()
    )
}

#[cfg(feature = "cli")]
fn check(
    kind: ProviderKind,
    host: &str,
    user: &str,
    replies: Vec<Value>,
) -> (Comparison, Requests) {
    let config = Config::from_toml_str(&policy(kind)).unwrap();
    let settings = &config.providers()[&kind];
    let mut api = Api::new(kind, settings, "example-only").unwrap();
    assert!(api.agent.config().https_only() && api.agent.config().max_redirects() == 0);
    let groups = settings.groups().iter().map(|(_, id)| {
        let group = match kind {
            JumpCloud => json!({"id":id,"name":"Group","type":"user_group",
                "membershipMethod":"STATIC","organizationObjectId":JC}),
            PingOne => json!({"id":id,"name":"Group","isAdmin":false,"environment":{"id":ENV}}),
            OneLogin => json!({"id":id.parse::<u64>().unwrap(),"name":"Role"}),
            _ => json!({"id":id,"name":"Group"}),
        };
        response(200, group)
    });
    let requests = Requests::default();
    let auth = if kind == JumpCloud {
        "example-only"
    } else {
        "Bearer example-only"
    };
    api.agent = agent(
        host,
        auth,
        groups.chain(replies.into_iter().map(|v| response(200, v))),
        &requests,
    );
    let mapping = Mapping::inspect(&api, settings.groups()).unwrap();
    let result = mapping
        .compare(user, &EMAIL.parse().unwrap(), Seat::Full)
        .unwrap();
    assert!(
        requests
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.method() == "GET" && r.body().is_empty())
    );
    (result, requests)
}

#[cfg(feature = "cli")]
#[test]
fn google_checks_nested_members_and_onelogin_uses_roles_not_group_id() {
    let (result, requests) = check(
        Google,
        "admin.googleapis.com",
        "56",
        vec![
            json!({"id":"56","customerId":"C123","primaryEmail":EMAIL,"suspended":false,"archived":false}),
            json!({"isMember":true}),
            json!({"id":"56","email":EMAIL,"role":"OWNER","type":"USER","status":"ACTIVE"}),
            json!({"isMember":false}),
            json!({"isMember":false}),
            json!({"isMember":false}),
        ],
    );
    assert_eq!(result, Comparison::Managed);
    let log = requests.lock().unwrap();
    assert_eq!(
        log[5].uri().path(),
        "/admin/directory/v1/groups/g1/hasMember/56"
    );
    assert_eq!(
        log[6].uri().path(),
        "/admin/directory/v1/groups/g1/members/56"
    );
    let (result, requests) = check(
        OneLogin,
        "example.onelogin.com",
        "56",
        vec![json!({"id":56,"email":EMAIL,"group_id":100,"role_ids":[200],"status":1,"state":1})],
    );
    assert_eq!(result, Comparison::Drift);
    let log = requests.lock().unwrap();
    assert_eq!(log[0].uri().path(), "/api/2/roles/100");
    assert_eq!(log[4].uri().path(), "/api/2/users/56");
}

#[cfg(feature = "cli")]
#[test]
fn jumpcloud_and_keycloak_follow_offsets_and_detect_overlap_and_inheritance() {
    let uid = "aaaaaaaaaaaaaaaaaaaaaaaa";
    let (result, requests) = check(
        JumpCloud,
        "console.eu.jumpcloud.com",
        uid,
        vec![
            json!({"_id":uid,"organization":JC,"email":EMAIL,"activated":true,"suspended":false,
            "state":"ACTIVATED","account_locked":false}),
            json!([{"type":"user_group","id":"111111111111111111111111","paths":[[
                {"to":{"id":"888888888888888888888888","type":"user_group"}},
                {"to":{"id":"111111111111111111111111","type":"user_group"}}
            ]]}]),
            json!([]),
        ],
    );
    assert_eq!(result, Comparison::Managed);
    let log = requests.lock().unwrap();
    assert!(
        log.iter()
            .all(|r| r.headers()["x-org-id"] == JC && !r.headers().contains_key("Authorization"))
    );
    assert_eq!(log[4].uri().path(), format!("/api/systemusers/{uid}"));
    assert_eq!(log[6].uri().query(), Some("limit=100&skip=1"));
    let (result, requests) = check(
        Keycloak,
        "sso.example.com",
        USER,
        vec![
            json!({"id":USER,"enabled":true,"emailVerified":true,"email":EMAIL}),
            json!([{"id":UUIDS[0],"path":"/paid"}]),
            json!([{"id":UUIDS[3],"path":"/free"}]),
            json!([]),
        ],
    );
    assert_eq!(result, Comparison::Ambiguous);
    let log = requests.lock().unwrap();
    assert_eq!(
        log[6].uri().path(),
        format!("/admin/realms/example/users/{USER}/groups")
    );
    assert_eq!(log[6].uri().query(), Some("first=1&max=100"));
}

#[cfg(feature = "cli")]
#[test]
fn pingone_checks_environment_verified_address_and_membership_type() {
    for (verified, origin, expected) in [
        (false, "DIRECT", Comparison::Identity),
        (true, "DIRECT", Comparison::Direct),
        (true, "DYNAMIC", Comparison::Managed),
    ] {
        let (result, requests) = check(
            PingOne,
            "api.pingone.ca",
            USER,
            vec![
                json!({"id":USER,"environment":{"id":ENV},"enabled":true,"emailVerified":verified,
                "account":{"status":"OK"},"email":EMAIL,"memberOfGroupIDs":[UUIDS[0]]}),
                json!({"id":UUIDS[0],"environment":{"id":ENV},"type":origin}),
            ],
        );
        assert_eq!(result, expected);
        let log = requests.lock().unwrap();
        assert_eq!(log[4].uri().query(), Some("include=memberOfGroupIDs"));
        assert_eq!(
            log[5].uri().path(),
            format!(
                "/v1/environments/{ENV}/users/{USER}/memberOfGroups/{}",
                UUIDS[0]
            )
        );
    }
}

#[test]
fn providers_are_bound_to_one_tenant_and_reject_ambiguous_hosts_ids_and_routes() {
    let hybrid = format!(
        "{}\n[ownership]\nonelogin=['42']\n[figma_direct]\ntenant_id='123'\nallowed_user_ids=['43']",
        policy(OneLogin).replace("identity_provider", "hybrid")
    );
    assert_eq!(
        Config::from_toml_str(&hybrid).unwrap().owner_for("42"),
        Some("onelogin")
    );
    for bad in [
        hybrid.replace("['43']", "['42']"),
        hybrid.replace("figma_tenant_id='123'", "figma_tenant_id='124'"),
        hybrid.replace("onelogin=['42']", "google=['42']"),
        policy(Google).replace("'g1'", "'g4'"),
        policy(Keycloak).replace("sso.example.com", "sso.example.com@other.example.com"),
        policy(Keycloak).replace("'example'", "'../other'"),
        policy(PingOne).replace("api.pingone.ca", "api.pingone.ca.example.com"),
        policy(JumpCloud).replace("console.eu.jumpcloud.com", "redirect.example.com"),
        policy(OneLogin).replace("'100'", "'0100'"),
        policy(Google) + "token='example-only'",
    ] {
        assert!(Config::from_toml_str(&bad).is_err());
    }
}

#[test]
fn sdk_inventory_binds_live_identity_and_rejects_duplicate_or_wrongly_scoped_data() {
    let config = Config::from_toml_str(&policy(Custom)).unwrap();
    let settings = &config.providers()[&Custom];
    let groups: Vec<_> = settings
        .groups()
        .iter()
        .map(|(_, id)| json!({"id":id,"name":"Example","control":"static"}))
        .collect();
    let mut document = json!({"version":1,"directory_id":"trusted","figma_tenant_id":"123",
        "as_of":today().to_string(),"groups":groups,"users":[{"id":"u1","email":EMAIL,"active":true,
        "email_verified":true,"memberships":[{"group_id":"paid","origin":"direct"}]}]});
    let parse = |data: &Value| Local::parse(data.to_string().as_bytes(), settings, Some(today()));
    let source = parse(&document).unwrap();
    let mapping = Mapping::inspect(&source, settings.groups()).unwrap();
    assert_eq!(
        mapping
            .compare("u1", &EMAIL.parse().unwrap(), Seat::Full)
            .unwrap(),
        Comparison::Direct
    );
    assert_eq!(
        mapping
            .compare("u1", &"other@example.com".parse().unwrap(), Seat::Full)
            .unwrap(),
        Comparison::Identity
    );
    document["directory_id"] = json!("other");
    assert!(parse(&document).is_err());
    document["directory_id"] = json!("trusted");
    let duplicate = document["users"][0].clone();
    document["users"].as_array_mut().unwrap().push(duplicate);
    assert!(parse(&document).is_err());
}

#[cfg(feature = "cli")]
#[test]
fn rejects_bad_ids_responders_and_truncated_membership_reads_without_disclosing_bodies() {
    let config = Config::from_toml_str(&policy(Keycloak)).unwrap();
    let settings = &config.providers()[&Keycloak];
    let mut api = Api::new(Keycloak, settings, "example-only").unwrap();
    let requests = Requests::default();
    let account = || {
        response(
            200,
            json!({"id":USER,"enabled":true,"emailVerified":true,"email":EMAIL}),
        )
    };
    let page = || response(200, json!([{"id":UUIDS[0],"path":"/full"}]));
    api.agent = agent(
        "sso.example.com",
        "Bearer example-only",
        [
            response(200, json!({"id":UUIDS[2],"name":"Wrong group"})),
            response(403, json!({"detail":EMAIL})),
            response(404, json!({})),
            account(),
            response(404, json!({})),
            account(),
            page(),
            page(),
        ],
        &requests,
    );
    let groups = settings.groups();
    assert!(api.user("../users", groups).unwrap().is_none());
    assert!(Mapping::inspect(&api, groups).is_err());
    let denied = api.user(USER, groups).unwrap_err();
    assert!(matches!(denied, Error::Status(403)));
    assert!(!denied.to_string().contains(EMAIL));
    assert!(api.user(USER, groups).unwrap().is_none());
    for _ in 0..2 {
        assert!(matches!(api.user(USER, groups), Err(Error::Invalid)));
    }
    assert_eq!(requests.lock().unwrap().len(), 8);
}

#[cfg(feature = "cli")]
#[test]
fn a_disabled_or_different_user_never_matches_even_with_the_expected_role() {
    for (id, status, expected) in [(56, 2, Comparison::Inactive), (55, 1, Comparison::Identity)] {
        let (comparison, _) = check(
            OneLogin,
            "example.onelogin.com",
            "56",
            vec![json!({"id":id,"email":EMAIL,"role_ids":[100],"status":status,"state":1})],
        );
        assert_eq!(comparison, expected);
    }
}
