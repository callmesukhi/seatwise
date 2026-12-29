//! Synthetic Figma responses. The middleware never calls the network continuation.

use std::io::Read;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use ureq::http::Request;
use ureq::middleware::MiddlewareNext;
use ureq::{Body, SendBody};

use super::{Agent, Client, Direct, LIST, Response, USER};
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
    let mut csv = csv::Writer::from_writer(Vec::new());
    csv.write_record(REQUIRED_COLUMNS.into_iter().chain(activity_columns()))
        .unwrap();
    for &email in emails {
        let person = [
            "Example",
            email,
            "member",
            "2000-01-01",
            "Full",
            "2000-01-01",
            "true",
        ];
        let dates = activity_columns().map(|name| {
            if name == "last_seen_dev_mode" {
                "2000-02-01"
            } else {
                ""
            }
        });
        csv.write_record(person.into_iter().chain(dates)).unwrap();
    }
    read_people(csv.into_inner().unwrap().as_slice()).unwrap()
}

pub(crate) fn user(id: &str, email: &str, seat: &str) -> Value {
    json!({
        "schemas": [USER, FIGMA],
        "id": id, "userName": email,
        "emails": {"value": email, "primary": "true"},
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
    let mut client = Client::new(Direct::new(config).unwrap(), "example-only").unwrap();
    assert!(client.agent.config().https_only());
    assert_eq!(client.agent.config().max_redirects(), 0);
    let requests = Requests::default();
    let captured = requests.clone();
    let replies = Mutex::new(replies.into_iter());
    client.agent = Agent::config_builder()
        .middleware(
            move |request: Request<SendBody<'_>>, _: MiddlewareNext<'_>| {
                assert_eq!(request.uri().scheme_str(), Some("https"));
                assert_eq!(request.uri().authority().unwrap().as_str(), "www.figma.com");
                let auth = &request.headers()["Authorization"];
                assert!(auth.is_sensitive());
                assert_eq!(auth, "Bearer example-only");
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
                    .next()
                    .expect("unexpected SCIM request")
            },
        )
        .build()
        .new_agent();
    (client, requests)
}
