//! Synthetic provider responses. The middleware never calls the network continuation.

use std::io::Read;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use ureq::http::Request;
use ureq::middleware::MiddlewareNext;
use ureq::{Body, SendBody};

use super::{Agent, Client, Direct, LIST, Reader, Response, USER};
use crate::people::{REQUIRED_COLUMNS, activity_columns};
use crate::{Config, People, read_people};

pub(crate) const POLICY: &str = r#"
    mode = "figma_direct"
    figma_plan = "enterprise"
    [figma_direct]
    tenant_id = "123"
    allowed_user_ids = ["42", "43", "44"]
    [safety]
    dry_run = false
    max_changes_per_run = 2
    [policies]
    apply_downgrades = true
"#;
pub(crate) const FIGMA: &str = "urn:ietf:params:scim:schemas:extension:figma:enterprise:2.0:User";

pub(crate) fn inactive(emails: &[&str]) -> People {
    people(emails, "Full", "2000-02-01")
}

pub(crate) fn people(emails: &[&str], seat: &str, dev_mode: &str) -> People {
    read_people(people_csv(emails, seat, dev_mode).as_slice()).unwrap()
}

pub(crate) fn people_csv(emails: &[&str], seat: &str, dev_mode: &str) -> Vec<u8> {
    let mut csv = csv::Writer::from_writer(Vec::new());
    csv.write_record(REQUIRED_COLUMNS.into_iter().chain(activity_columns()))
        .unwrap();
    for &email in emails {
        let person = [
            "Example",
            email,
            "member",
            "2000-01-01",
            seat,
            "2000-01-01",
            "true",
        ];
        let dates = activity_columns().map(|name| {
            if name == "last_seen_dev_mode" {
                dev_mode
            } else {
                ""
            }
        });
        csv.write_record(person.into_iter().chain(dates)).unwrap();
    }
    csv.into_inner().unwrap()
}

pub(crate) fn user(id: &str, email: &str, seat: &str) -> Value {
    json!({
        "schemas": [USER, FIGMA],
        "id": id, "userName": email,
        "emails": {"value": email, "primary": "true", "verified": true},
        "roles": [{"type": "seatType", "value": seat}],
        (FIGMA): {"figmaAdmin": false}
    })
}

pub(crate) fn list(users: &[Value]) -> Value {
    json!({"schemas": [LIST], "totalResults": users.len(), "Resources": users})
}

pub(crate) type Reply = std::result::Result<Response<Body>, ureq::Error>;
pub(crate) type Requests = Arc<Mutex<Vec<Request<String>>>>;

pub(crate) fn response(status: u16, data: Value) -> Reply {
    Ok(Response::builder()
        .status(status)
        .body(Body::builder().data(data.to_string()))
        .unwrap())
}

pub(crate) fn users(users: &[Value]) -> Reply {
    response(200, list(users))
}

pub(crate) fn client<const N: usize>(
    config: &Config,
    replies: [Reply; N],
) -> (Client<'_>, Requests) {
    let direct = Direct::new(config).unwrap();
    let (reader, requests) = reader(direct.settings.tenant_id(), replies);
    (
        Client {
            direct,
            reader: reader.for_direct(direct),
        },
        requests,
    )
}

pub(crate) fn reader(tenant: &str, replies: impl IntoIterator<Item = Reply>) -> (Reader, Requests) {
    let mut reader = Reader::new(tenant, "example-only").unwrap();
    assert!(reader.agent.config().https_only());
    assert_eq!(reader.agent.config().max_redirects(), 0);
    let requests = Requests::default();
    reader.agent = agent("www.figma.com", "Bearer example-only", replies, &requests);
    (reader, requests)
}

pub(crate) fn agent(
    host: &str,
    authorization: &str,
    replies: impl IntoIterator<Item = Reply>,
    requests: &Requests,
) -> Agent {
    let captured = requests.clone();
    let replies = Mutex::new(
        replies
            .into_iter()
            .collect::<std::collections::VecDeque<_>>(),
    );
    let host = host.to_owned();
    let authorization = authorization.to_owned();
    Agent::config_builder()
        .middleware(
            move |request: Request<SendBody<'_>>, _: MiddlewareNext<'_>| {
                assert_eq!(request.uri().scheme_str(), Some("https"));
                assert_eq!(request.uri().authority().unwrap().as_str(), host);
                let header = if host.ends_with(".jumpcloud.com") || host == "api.anthropic.com" {
                    "x-api-key"
                } else {
                    "Authorization"
                };
                let auth = &request.headers()[header];
                assert!(auth.is_sensitive());
                assert_eq!(auth, authorization.as_str());
                let (parts, body) = request.into_parts();
                let mut text = String::new();
                body.into_reader().read_to_string(&mut text).unwrap();
                captured
                    .lock()
                    .unwrap()
                    .push(Request::from_parts(parts, text));
                replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected provider request")
            },
        )
        .build()
        .new_agent()
}
