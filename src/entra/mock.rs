//! Synthetic Graph and Figma responses. Both agents share one ordered request log.

use serde_json::{Value, json};

use super::{Assignment, Client, Graph, Policy, Preview, today};
use crate::Seat::{Collab, Dev, Full, View};
use crate::figma::mock::{self, Reply, Requests, response, users};
use crate::{Config, Seat};

pub(crate) const POLICY: &str = r#"
    mode = "identity_provider"
    figma_plan = "enterprise"
    [safety]
    dry_run = false
    max_changes_per_run = 2
    [policies]
    apply_upgrades = true
    apply_downgrades = true
    [entra]
    tenant_id = "11111111-1111-1111-1111-111111111111"
    service_principal_id = "22222222-2222-2222-2222-222222222222"
    figma_tenant_id = "123"
    [entra.groups]
    full = "33333333-3333-3333-3333-333333333333"
    dev = "44444444-4444-4444-4444-444444444444"
    collab = "55555555-5555-5555-5555-555555555555"
    view = "66666666-6666-6666-6666-666666666666"
"#;

pub(crate) const TENANT: &str = "11111111-1111-1111-1111-111111111111";
pub(crate) const APP: &str = "22222222-2222-2222-2222-222222222222";
pub(crate) type Person = (&'static str, &'static str);
pub(crate) const ADA: Person = ("42", "ada@example.com");
pub(crate) const BEA: Person = ("43", "bea@example.com");

pub(crate) fn group(seat: Seat) -> &'static str {
    match seat {
        Full => "33333333-3333-3333-3333-333333333333",
        Dev => "44444444-4444-4444-4444-444444444444",
        Collab => "55555555-5555-5555-5555-555555555555",
        View => "66666666-6666-6666-6666-666666666666",
    }
}

pub(crate) fn role(seat: Seat) -> &'static str {
    match seat {
        Full => "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
        Dev => "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
        Collab => "cccccccc-cccc-cccc-cccc-cccccccccccc",
        View => "dddddddd-dddd-dddd-dddd-dddddddddddd",
    }
}

pub(crate) fn uid((id, _): Person) -> String {
    format!("eeeeeeee-eeee-eeee-eeee-{id:0>12}")
}

pub(crate) fn ok(data: Value) -> Reply {
    response(200, data)
}

pub(crate) fn accepted() -> Reply {
    response(204, Value::Null)
}

pub(crate) fn intercept(graph: &mut Graph<'_>, replies: Vec<Reply>, requests: &Requests) {
    graph.intercept(mock::agent(
        "graph.microsoft.com",
        "Bearer graph-example",
        replies,
        requests,
    ));
}

pub(crate) fn client(
    config: &Config,
    graph: Vec<Reply>,
    figma: impl IntoIterator<Item = Reply>,
) -> (Client<'_>, Requests) {
    let policy = Policy::new(config).unwrap();
    let mut client = Client::new(policy, "graph-example", "example-only").unwrap();
    let (reader, requests) = mock::reader("123", figma);
    client.figma = reader;
    intercept(&mut client.graph, graph, &requests);
    (client, requests)
}

pub(crate) fn counted(values: &[Value]) -> Value {
    json!({"@odata.count": values.len(), "value": values})
}

pub(crate) fn grant(seat: Seat) -> Value {
    json!({
        "principalType": "Group", "principalId": group(seat),
        "resourceId": APP, "appRoleId": role(seat),
    })
}

pub(crate) fn discovery() -> Vec<Value> {
    let roles = [Dev, View, Full, Collab].map(|s| {
        json!({
            "id": role(s), "value": s, "allowedMemberTypes": ["User"], "isEnabled": true,
        })
    });
    let mut pages = vec![
        json!({"value": [{"id": TENANT}]}),
        json!({
            "id": APP, "accountEnabled": true, "servicePrincipalType": "Application",
            "preferredSingleSignOnMode": "saml", "appRoleAssignmentRequired": true,
            "appRoles": roles,
        }),
        json!({"value": [{
            "id": "FigmaOutDelta.example-1", "schedule": {"state": "Active"},
            "status": {"code": "Active", "countSuccessiveCompleteFailures": 0,
                "lastExecution": {"state": "Succeeded"}},
        }]}),
        json!({
            "directories": [{"name":"Figma", "objects":[{"name":"User", "attributes": [
                {"name":"roles", "type":"String", "multivalued":true}
            ]}]}],
            "synchronizationRules": [{
                "sourceDirectoryName": "Azure Active Directory", "targetDirectoryName": "Figma",
                "objectMappings": [{
                    "sourceObjectName":"User", "targetObjectName":"User", "enabled":true,
                    "flowTypes":"Add, Update, Delete", "scope":null,
                    "attributeMappings": [
                        {"targetAttributeName":"roles", "flowType":"Always",
                            "source":{"type":"Function", "name":"AppRoleAssignmentsComplex",
                                "expression":"AppRoleAssignmentsComplex([appRoleAssignments])"}},
                        {"targetAttributeName":"externalId", "flowType":"Always",
                            "source":{"type":"Attribute", "name":"objectId", "expression":"[objectId]"}},
                        {"targetAttributeName":"active", "flowType":"Always",
                            "source":{"type":"Function", "name":"Not", "expression":"Not([IsSoftDeleted])"}},
                        {"targetAttributeName":"userName", "flowType":"Always",
                            "source":{"type":"Attribute", "name":"mail", "expression":"[mail]"}}
                    ]
                }]
            }]
        }),
        json!({"value": Seat::ALL.map(grant)}),
        counted(&[json!({"membershipRule":"user.department -eq \"Sample\""})]),
    ];
    for seat in [Full, Dev, Collab, View] {
        pages.extend([
            json!({
                "id":group(seat), "securityEnabled":true, "mailEnabled":false,
                "groupTypes":[], "assignedLicenses":[], "isAssignableToRole":null,
                "isManagementRestricted":false, "visibility":"Private",
                "onPremisesSyncEnabled":null, "onPremisesSecurityIdentifier":null,
                "membershipRule":null, "membershipRuleProcessingState":null,
            }),
            json!({"value": [grant(seat)]}),
            json!({"value": []}),
            counted(&[]),
        ]);
    }
    pages
}

pub(crate) fn discovered() -> Vec<Reply> {
    discovery().into_iter().map(ok).collect()
}

pub(crate) fn profile(person: Person) -> Value {
    json!({
        "id":uid(person), "accountEnabled":true, "userType":"Member",
        "externalUserState":null, "mail":person.1, "userPrincipalName":person.1.to_ascii_uppercase(),
    })
}

pub(crate) fn linked(person: Person, seat: Seat) -> Value {
    let mut account = mock::user(person.0, person.1, seat.as_str());
    account["externalId"] = json!(uid(person).to_ascii_uppercase());
    account
}

pub(crate) fn scim(person: Person, seat: Seat) -> Reply {
    users(&[linked(person, seat)])
}

pub(crate) fn roster(profiles: &[Value], seats: &[Seat]) -> Vec<Reply> {
    let mut pages = discovered();
    for seat in [Full, Dev, Collab, View] {
        pages.push(ok(counted(if seats.contains(&seat) {
            profiles
        } else {
            &[]
        })));
    }
    pages
}

pub(crate) fn inventory(people: &[Person], seat: Seat) -> Vec<Reply> {
    let profiles: Vec<_> = people.iter().copied().map(profile).collect();
    let mut pages = roster(&profiles, &[seat]);
    pages.extend(people.iter().map(|_| ok(counted(&[grant(seat)]))));
    pages
}

pub(crate) fn preview(config: &Config, people: &[Person], initial: Seat) -> Preview<Assignment> {
    let emails: Vec<_> = people.iter().map(|p| p.1).collect();
    let figma: Vec<_> = people.iter().map(|&p| linked(p, initial)).collect();
    let (client, _) = client(config, inventory(people, initial), [users(&figma)]);
    let date = today();
    let csv = if initial == View {
        mock::people(&emails, "View", &date.to_string())
    } else {
        mock::inactive(&emails)
    };
    client.preview(&csv, date).unwrap().0
}

pub(crate) fn memberships(seats: &[Seat]) -> Value {
    let groups: Vec<_> = seats
        .iter()
        .map(|&seat| {
            json!({
                "@odata.type": "#microsoft.graph.group", "id":group(seat)
            })
        })
        .collect();
    json!({"value":groups})
}

pub(crate) fn state(person: Person, groups: &[Seat], grants: &[Seat]) -> [Reply; 3] {
    let rows: Vec<_> = grants.iter().copied().map(grant).collect();
    [
        ok(profile(person)),
        ok(counted(&rows)),
        ok(memberships(groups)),
    ]
}

pub(crate) fn before_add(source: Seat) -> Vec<Reply> {
    let mut pages = discovered();
    pages.extend(state(ADA, &[source], &[source]));
    pages
}

pub(crate) fn before_removal(source: Seat, destination: Seat) -> Vec<Reply> {
    let mut pages = before_add(source);
    let both = &[source, destination];
    pages.push(accepted());
    pages.extend(state(ADA, both, both));
    pages.extend(discovered());
    pages.extend(state(ADA, both, both));
    pages
}

pub(crate) fn after_removal(source: Seat, destination: Seat) -> Vec<Reply> {
    let mut pages = before_removal(source, destination);
    pages.push(accepted());
    pages.extend(discovered());
    pages
}
