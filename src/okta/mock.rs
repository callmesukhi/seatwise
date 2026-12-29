//! Synthetic Okta and downstream SCIM fixtures, sharing one request log.

use serde_json::{Value, json};

use super::{Assignment, Client, Policy, Preview, today};
use crate::figma::mock::{self, Reply, Requests, response, users};
use crate::{Config, Seat};

pub(crate) const POLICY: &str = r#"
    mode = "identity_provider"
    figma_plan = "enterprise"
    [safety]
    dry_run = false
    max_changes_per_run = 2
    [policies]
    apply_downgrades = true
    apply_upgrades = true
    [okta]
    domain = "seatwise-example.okta.com"
    app_id = "0oaExample"
    figma_tenant_id = "123"
    [okta.groups]
    full = "00gFull"
    dev = "00gDev"
    collab = "00gCollab"
    view = "00gView"
"#;

pub(crate) type Person = (&'static str, &'static str);
pub(crate) const ADA: Person = ("42", "ada@example.com");
pub(crate) const BEA: Person = ("43", "bea@example.com");

pub(crate) fn client(
    config: &Config,
    okta: Vec<Reply>,
    figma: impl IntoIterator<Item = Reply>,
) -> (Client<'_>, Requests) {
    let policy = Policy::new(config).unwrap();
    let mut client = Client::new(policy, "okta-example", "example-only").unwrap();
    let (reader, requests) = mock::reader("123", figma);
    client.figma = reader;
    client.api.intercept(mock::agent(
        "seatwise-example.okta.com",
        "Bearer okta-example",
        okta,
        &requests,
    ));
    (client, requests)
}

pub(crate) fn ok(data: Value) -> Reply {
    response(200, data)
}

pub(crate) fn accepted() -> Reply {
    response(204, Value::Null)
}

pub(crate) fn discovery() -> Vec<Value> {
    let mut pages = vec![
        json!({
            "id":"0oaExample", "status":"ACTIVE", "signOnMode":"SAML_2_0",
            "features":["SSO", "PUSH_NEW_USERS", "PUSH_PROFILE_UPDATES"]
        }),
        json!([]),
        json!([{
            "conditions": {
                "people": {"groups": {"exclude": []}},
                "expression": {"value": "isMemberOfGroup(\"00gOtherSource\")"}
            },
            "actions": {"assignUserToGroups": {"groupIds":["00gOther"]}}
        }]),
        json!([{"sourceGroupId":"00gWorkspace"}]),
    ];
    for (priority, seat) in ["Full", "Dev", "Collab", "View"].into_iter().enumerate() {
        let id = format!("00g{seat}");
        pages[1].as_array_mut().unwrap().push(json!({
            "id":id, "priority":priority, "profile":{"seatType":seat},
            "_embedded":{"group":{"id":id, "type":"OKTA_GROUP"}}
        }));
        pages.push(json!([{"id":"0oaExample"}]));
        pages.push(json!([]));
    }
    pages
}

pub(crate) fn app_user((id, email): Person, seat: Seat) -> Value {
    let uid = format!("00u{id}");
    json!({
        "id":uid, "externalId":id, "scope":"GROUP", "status":"PROVISIONED",
        "syncState":"SYNCHRONIZED", "credentials":{"userName":email},
        "profile":{"seatType":seat, "email":email},
        "_embedded":{"user":{"id":uid, "status":"ACTIVE","profile":{"email":email}}}
    })
}

pub(crate) fn scim((id, email): Person, seat: Seat) -> Reply {
    users(&[mock::user(id, email, seat.as_str())])
}

pub(crate) fn inventory(accounts: &[Value], memberships: &[Seat]) -> Vec<Reply> {
    let mut replies: Vec<_> = discovery().into_iter().map(ok).collect();
    replies.push(ok(json!(accounts)));
    for seat in Seat::ALL {
        let mut members = Vec::new();
        if memberships.contains(&seat) {
            for account in accounts {
                members.push(json!({"id":account["id"]}));
            }
        }
        replies.push(ok(json!(members)));
    }
    replies
}

pub(crate) fn preview(config: &Config, people: &[Person], initial: Seat) -> Preview<Assignment> {
    let emails: Vec<_> = people.iter().map(|p| p.1).collect();
    let accounts: Vec<_> = people.iter().map(|&p| app_user(p, initial)).collect();
    let figma: Vec<_> = people
        .iter()
        .map(|&(id, email)| mock::user(id, email, initial.as_str()))
        .collect();
    let (client, _) = client(config, inventory(&accounts, &[initial]), [users(&figma)]);
    let date = today();
    let people = if initial == Seat::View {
        mock::people(&emails, "View", &date.to_string())
    } else {
        mock::inactive(&emails)
    };
    client.preview(&people, date).unwrap().0
}

pub(crate) fn state(person: Person, app_seat: Seat, memberships: &[Seat]) -> [Reply; 2] {
    let groups: Vec<_> = memberships
        .iter()
        .map(|seat| json!({"id":format!("00g{seat}"), "type":"OKTA_GROUP"}))
        .collect();
    [ok(app_user(person, app_seat)), ok(json!(groups))]
}

pub(crate) fn before_add(person: Person, source: Seat) -> Vec<Reply> {
    let mut replies: Vec<_> = discovery().into_iter().map(ok).collect();
    replies.extend(state(person, source, &[source]));
    replies.push(ok(json!([])));
    replies
}

pub(crate) fn before_removal(
    person: Person,
    source: Seat,
    target: Seat,
    winner: Seat,
) -> Vec<Reply> {
    let mut replies = before_add(person, source);
    replies.push(accepted());
    replies.extend(state(person, winner, &[source, target]));
    replies.extend(discovery().into_iter().map(ok));
    replies.extend([ok(json!([])), ok(json!([]))]);
    replies.extend(state(person, winner, &[source, target]));
    replies
}
