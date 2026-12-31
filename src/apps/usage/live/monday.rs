//! Account-wide monday.com users, not product entitlements or board contents.

use super::{
    Agent, BTreeMap, BTreeSet, Deserialize, HeaderValue, INVALID, Result, Roster, TRANSPORT, Usage,
    UserEmail, Users, column, evidence, numeric_id, read,
};
use serde::de::IgnoredAny;
use serde_json::json;

const VERSION: &str = "2026-10";
const LIMIT: usize = 200;
const QUERY: &str = "query SeatwiseUsers($page: Int!, $limit: Int!) {
    version { value }
    users(page: $page, limit: $limit, status: [ACTIVE, PENDING],
          sort: [{field: CREATED_AT, direction: ASC}]) {
        id account_id email status is_deleted is_email_confirmed user_config { kind } last_activity
    }
}";

#[derive(Deserialize)]
struct Page {
    data: Data,
    #[serde(default)]
    errors: Vec<IgnoredAny>,
    #[serde(default)]
    extensions: Extensions,
}

#[derive(Default, Deserialize)]
struct Extensions {
    #[serde(default)]
    warnings: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct Data {
    version: Version,
    users: Vec<User>,
}

#[derive(Deserialize)]
struct Version {
    value: String,
}

#[derive(Deserialize)]
struct User {
    id: String,
    account_id: String,
    email: String,
    status: String,
    is_deleted: bool,
    is_email_confirmed: bool,
    user_config: Config,
    last_activity: Option<String>,
}

#[derive(Deserialize)]
struct Config {
    kind: String,
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let role = column(&roster.headers, "member_role")?;
    let mut expected: BTreeMap<_, _> = roster
        .records
        .iter()
        .map(|row| (&row[roster.id], &row[role]))
        .collect();
    let count = |name| {
        let index = column(&roster.headers, name)?;
        roster.records.first().ok_or(INVALID)?[index]
            .parse::<usize>()
            .map_err(|_| INVALID)
    };
    let mut guests = count("active_guests")?;
    let mut viewers = count("active_viewers")?;
    let mut ids = BTreeSet::new();
    let mut emails = BTreeSet::new();
    let mut users = Users::new();
    for page in 1..=100 {
        let request = json!({"query":QUERY, "variables":{"page":page,"limit":LIMIT}});
        let response: Page = read(
            agent
                .post("https://api.monday.com/v2")
                .header("Authorization", auth.clone())
                .header("API-Version", VERSION)
                .header("Content-Type", "application/json")
                .send(request.to_string())
                .map_err(|_| TRANSPORT)?,
        )?;
        let data = response.data;
        if !response.errors.is_empty()
            || !response.extensions.warnings.is_empty()
            || data.version.value != VERSION
            || data.users.len() > LIMIT
        {
            return Err(
                "check monday.com API version, visibility and query errors; no partial results",
            );
        }
        let last_page = data.users.len() < LIMIT;
        for user in data.users {
            if user.account_id != account
                || !numeric_id(&user.id)
                || user.status != "ACTIVE"
                || user.is_deleted
                || !user.is_email_confirmed
            {
                return Err(
                    "expected confirmed, active monday.com users from one account without pending invites",
                );
            }
            let email = UserEmail::parse(&user.email).map_err(|_| INVALID)?;
            if !ids.insert(user.id.clone()) || !emails.insert(email.clone()) {
                return Err("duplicate monday.com user across account results");
            }
            match user.user_config.kind.as_str() {
                "guest" if guests > 0 => guests -= 1,
                "view_only" if viewers > 0 => viewers -= 1,
                kind @ ("member" | "admin") if expected.remove(user.id.as_str()) == Some(kind) => {
                    let last = user
                        .last_activity
                        .as_deref()
                        .and_then(|s| s.strip_suffix("T00:00:00"))
                        .and_then(|s| evidence::date(s, roster.as_of));
                    users.insert(
                        user.id,
                        Usage {
                            email: Some(email),
                            last,
                            protected: kind == "admin",
                        },
                    );
                }
                _ => return Err("monday.com roles or counts differ from the trusted roster"),
            }
        }
        if last_page {
            if !expected.is_empty() || guests != 0 || viewers != 0 {
                return Err(
                    "incomplete monday.com membership; check account visibility and counts",
                );
            }
            return Ok(users);
        }
    }
    Err("monday.com pagination limit exceeded; no partial results")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{
        collector::Scope,
        evidence::{Classification, Outcome},
        find,
        usage::Adapter,
    };
    use crate::figma::mock::{Requests, agent, response};
    use jiff::civil::date;
    use serde_json::Value;

    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,member_status,member_role,active_seats,active_guests,active_viewers,seats_used,pending_invites,product_scope,last_board_work\n\
        42,1,u1@example.com,seat,true,2025-01-01,active,admin,3,4,1,4,0,work-management-only,\n\
        42,2,u2@example.com,seat,false,2025-01-01,active,member,3,4,1,4,0,work-management-only,2026-01-01\n\
        42,3,u3@example.com,seat,false,2025-01-01,active,member,3,4,1,4,0,work-management-only,2026-01-01\n";
    const SCOPE: Scope<'_> = Scope {
        application: "monday",
        workspace: "projects",
        account: Some("42"),
    };

    fn user(id: usize, kind: &str) -> Value {
        json!({"id":id.to_string(), "account_id":"42", "email":format!("U{id}@example.com"),
            "status":"ACTIVE", "is_deleted":false, "is_email_confirmed":true,
            "user_config":{"kind":kind}, "last_activity":"2026-01-01T00:00:00"})
    }

    fn page(rows: &[Value]) -> Value {
        json!({"data":{"version":{"value":"2026-10"}, "users":rows}, "extensions":{"request_id":"private"}})
    }

    fn population() -> Vec<Value> {
        let mut rows = vec![
            user(1, "admin"),
            user(2, "member"),
            user(3, "member"),
            user(4, "view_only"),
        ];
        rows.extend((5..=8).map(|id| user(id, "guest")));
        rows
    }

    fn fetch(input: &str, replies: Vec<Value>, requests: &Requests) -> Result<Vec<u8>> {
        let policy = find("monday").unwrap().recommended_policy_for("standard")?;
        let client = agent(
            "api.monday.com",
            "Bearer sample",
            replies.into_iter().map(|v| response(200, v)),
            requests,
        );
        Adapter::for_policy("monday", "42", &policy)?
            .prepare(
                SCOPE.workspace,
                &policy,
                input.as_bytes(),
                date(2026, 12, 20),
            )?
            .enrich(&client, "sample")
    }

    #[test]
    fn read_only_pages_match_every_role_without_sending_the_roster() {
        let mut rows = population();
        rows[2]["last_activity"] = json!("2026-12-19T00:00:00");
        rows.extend((9..=201).map(|id| user(id, "view_only")));
        rows.swap(0, 200);
        let input = ROSTER.replace(",4,1,4,", ",4,194,4,");
        let requests = Requests::default();
        let data = fetch(
            &input,
            vec![page(&rows[..200]), page(&rows[200..])],
            &requests,
        )
        .unwrap();
        let calls = requests.lock().unwrap();
        assert_eq!(calls.len(), 2);
        for (i, call) in calls.iter().enumerate() {
            assert_eq!(call.method(), "POST");
            assert_eq!(call.uri().to_string(), "https://api.monday.com/v2");
            assert_eq!(call.headers()["API-Version"], "2026-10");
            let body: Value = serde_json::from_str(call.body()).unwrap();
            assert_eq!(body["variables"], json!({"limit":200, "page":i + 1}));
            let query = body["query"].as_str().unwrap();
            assert!(query.starts_with("query ") && query.contains("[ACTIVE, PENDING]"));
            assert!(!call.body().contains('@') && !query.contains("mutation"));
        }
        let output = std::str::from_utf8(&data).unwrap();
        assert_eq!(output.lines().count(), 4);
        assert!(!output.contains("private") && !output.contains("U4@"));
        let mut policy = find("monday")
            .unwrap()
            .recommended_policy_for("standard")
            .unwrap();
        policy.coverage_days = Some(120);
        let audit = |csv: &str| SCOPE.evaluate(csv.as_bytes(), &policy, date(2026, 12, 20), None);
        let result = audit(output).unwrap();
        assert_eq!(result[0].outcome, Outcome::Keep);
        assert_eq!(result[1].classification, Classification::Inactive);
        assert_eq!(result[2].outcome, Outcome::Review);
        assert!(result[2].reason.contains("board work"));
        for bad in [
            output.replace(",4,194,4,", ",4,194,3,"),
            output.replace("true", "false"),
            output.replace("monday,2026-", "other,2026-"),
        ] {
            assert!(audit(&bad).is_err());
        }
        rows[200] = rows[0].clone();
        assert!(
            fetch(
                &input,
                vec![page(&rows[..200]), page(&rows[200..])],
                &Requests::default()
            )
            .is_err()
        );
    }

    #[test]
    fn partial_or_conflicting_responses_never_emit_activity() {
        let rows = population();
        let mut errors = page(&rows);
        errors["errors"] = json!([{"message":"private"}]);
        let mut warning = page(&rows);
        warning["extensions"]["warnings"] = json!([{"message":"private"}]);
        let mut version = page(&rows);
        version["data"]["version"]["value"] = json!("2027-01");
        let mut invalid = vec![errors, warning, version, page(&rows[..7]), page(&rows[1..])];
        for (index, field, value) in [
            (0, "user_config", json!({"kind":"member"})),
            (1, "user_config", json!({"kind":"agent_member"})),
            (1, "email", json!("wrong@example.com")),
            (2, "id", json!("03")),
            (3, "account_id", json!("43")),
            (4, "status", json!("PENDING")),
            (5, "is_deleted", json!(true)),
            (6, "is_email_confirmed", json!(false)),
            (7, "id", json!("4")),
            (7, "email", json!("u1@example.com")),
        ] {
            let mut changed = rows.clone();
            changed[index][field] = value;
            invalid.push(page(&changed));
        }
        for reply in invalid {
            let err = fetch(ROSTER, vec![reply], &Requests::default()).unwrap_err();
            assert!(!err.contains("private") && !err.contains('@'));
        }
        for value in [
            json!(null),
            json!("2026-01-01T13:00:00"),
            json!("2026-12-21T00:00:00"),
        ] {
            let mut missing = rows.clone();
            missing[1]["last_activity"] = value;
            let data = fetch(ROSTER, vec![page(&missing)], &Requests::default()).unwrap();
            assert!(
                std::str::from_utf8(&data)
                    .unwrap()
                    .lines()
                    .nth(2)
                    .unwrap()
                    .ends_with(",monday,2026-12-20,")
            );
        }
    }
}
