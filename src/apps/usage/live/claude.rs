//! Unfiltered Claude Enterprise activity. Seat assignments come from the roster.

use super::{
    Agent, Deserialize, HeaderValue, Result, Roster, TRANSPORT, Usage, Users, http, pages,
    successful,
};
use crate::apps::{
    reports::claude::User,
    usage::{CLAUDE_DAYS, CLAUDE_PAGE_SIZE},
};

const ENDPOINT: &str = "https://api.anthropic.com/v1/organizations/analytics/users";
const INVALID: &str = "expected ungrouped Claude Analytics with last_activity_date enabled";
const MISMATCH: &str = "Claude Analytics users do not match the complete seat roster";

#[derive(Deserialize)]
struct Page {
    data: Vec<Row>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next_page: Option<String>,
}

// Unlike the minimized offline capture, live rows also include product metrics.
#[derive(Deserialize)]
struct Row {
    user: User,
    #[serde(rename = "distinct_user_count")]
    _ungrouped: (),
    #[serde(deserialize_with = "Deserialize::deserialize")]
    last_activity_date: Option<String>,
}

fn decode(bytes: &[u8]) -> Result<Page> {
    // Reject positional records and grouped dimensions, even null ones.
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let rows = raw["data"].as_array().ok_or(INVALID)?;
    if !(1..=CLAUDE_PAGE_SIZE).contains(&rows.len())
        || rows.iter().any(|row| {
            !row["user"].is_object()
                || row.get("rbac_group_id").is_some()
                || row.get("rbac_group_name").is_some()
        })
    {
        return Err(INVALID);
    }
    drop(raw);
    let page: Page = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if page.next_page.as_ref().is_some_and(|c| c.trim().is_empty()) {
        return Err("empty Claude page cursor; expected null at the end");
    }
    Ok(page)
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let end = roster.as_of;
    let start = end
        .checked_sub(jiff::Span::new().days(CLAUDE_DAYS - 1))
        .map_err(|_| "invalid Claude period start")?;
    let until = end.tomorrow().map_err(|_| "invalid Claude period end")?;
    let mut users = Users::new();
    let mut remaining = 64_usize * 1024 * 1024;
    pages(|cursor| {
        let mut request = agent
            .get(ENDPOINT)
            .header("x-api-key", auth.clone())
            .header("anthropic-version", "2026-10-21")
            .header("Cache-Control", "no-cache, no-store")
            .query("starting_date", start.to_string())
            .query("ending_date", until.to_string())
            .query("limit", CLAUDE_PAGE_SIZE.to_string());
        if let Some(cursor) = cursor {
            request = request.query("page", cursor);
        }
        let response = successful(request.call().map_err(|_| TRANSPORT)?)?;
        let mut orgs = response
            .headers()
            .get_all("anthropic-organization-id")
            .iter();
        if orgs.next().is_none_or(|org| org != account) || orgs.next().is_some() {
            return Err("expected the configured Claude organization ID once on every response");
        }
        let bytes = http::json_bytes(response).map_err(|_| INVALID)?;
        remaining = remaining
            .checked_sub(bytes.len())
            .ok_or("Claude Analytics exceeded 64 MiB; use a minimized offline import")?;
        let page = decode(&bytes)?;
        for row in page.data {
            let (id, email, last) = row.user.observation(row.last_activity_date, start, end)?;
            if roster.ids.get(&id) != Some(&email) || users.contains_key(&id) {
                return Err(MISMATCH);
            }
            users.insert(
                id,
                Usage {
                    email: Some(email),
                    last,
                    protected: false,
                },
            );
        }
        Ok(page.next_page)
    })?;
    if users.len() != roster.ids.len() {
        return Err(MISMATCH);
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{Profile, evidence::Classification, usage::Adapter};
    use crate::figma::mock::{Reply, Requests, agent, response};
    use jiff::civil::date;
    use serde_json::{Value, json};

    const ORG: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const HEADER: &str = "anthropic-organization-id";
    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,pending_invites,purchased_seats,activity_through,last_other_use\n\
        aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_A,lee@example.com,seat,true,2026-01-01,2026-12-20,enterprise-usage,active,owner,true,2,1,20,2026-12-20,\n\
        aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_B,kim@example.com,seat,false,2026-01-01,2026-12-20,enterprise-usage,active,user,false,2,1,20,2026-12-20,2026-08-01\n";

    fn profile() -> Profile {
        Profile::parse(
            "ai",
            &format!(
                "version=1\napplication='claude'\nworkspace='ai'\naccount='{ORG}'\n\
                 [policy]\nplan='enterprise-usage'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
                 signals=['last_claude_activity','last_other_use']"
            ),
        )
        .unwrap()
    }

    fn rows() -> [Value; 2] {
        [
            json!({"user":{"type":"user","id":"user_A","email_address":"lee@example.com"},
                   "distinct_user_count":null,"last_activity_date":null}),
            json!({"user":{"type":"user","id":"user_B","email_address":"KIM@example.com"},
                   "distinct_user_count":null,"last_activity_date":"2026-06-24"}),
        ]
    }

    fn page(body: Value) -> Reply {
        let mut reply = response(200, body)?;
        reply
            .headers_mut()
            .insert(HEADER, HeaderValue::from_static(ORG));
        Ok(reply)
    }

    #[test]
    fn claude_reads_only_the_range_and_checks_every_assignment_against_the_reference() {
        let profile = profile();
        let policy = profile.policy.as_ref().unwrap();
        let adapter = Adapter::for_policy("claude", ORG, policy).unwrap();
        let day = date(2026, 12, 20);
        let [owner, mut user] = rows();
        let report = json!({
            "organization_id":ORG, "starting_date":"2026-06-24", "ending_date":"2026-12-21",
            "pages":[{"page":null,"data":[owner,user],"next_page":null}]
        });
        let mut roster = adapter
            .prepare("ai", policy, ROSTER.as_bytes(), day)
            .unwrap();
        roster
            .require_report(&profile, report.to_string().as_bytes(), 180)
            .unwrap();
        user["chat_metrics"] = json!({"ignored":"private"});
        let requests = Requests::default();
        let client = agent(
            "api.anthropic.com",
            "sample",
            [
                page(json!({"data":[user],"next_page":"opaque+&="})),
                page(json!({"data":[owner],"next_page":null})),
            ],
            &requests,
        );
        let csv = String::from_utf8(roster.enrich(&client, "sample").unwrap()).unwrap();
        assert!(!csv.contains("private") && !csv.contains("opaque"));
        assert!(csv.lines().nth(1).unwrap().ends_with(",claude,2026-12-20,"));
        let evaluate = |input: &str| {
            profile
                .scope()
                .evaluate(input.as_bytes(), policy, day, None)
                .unwrap()[1]
                .classification
        };
        assert_eq!(evaluate(&csv), Classification::Inactive);
        assert_eq!(
            evaluate(&csv.replace("2026-01-01", "2026-07-01")),
            Classification::InsufficientEvidence
        );
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 2);
        for (i, req) in sent.iter().enumerate() {
            assert_eq!(req.method(), "GET");
            assert!(req.body().is_empty() && !req.headers().contains_key("authorization"));
            assert_eq!(req.headers()["anthropic-version"], "2026-10-21");
            let cursor = if i == 0 { "" } else { "&page=opaque%2B%26%3D" };
            assert_eq!(
                req.uri().to_string(),
                format!(
                    "{ENDPOINT}?starting_date=2026-06-24&ending_date=2026-12-21&limit=100{cursor}"
                )
            );
        }
        let mut roster = adapter
            .prepare("ai", policy, ROSTER.as_bytes(), day)
            .unwrap();
        roster
            .require_report(&profile, report.to_string().as_bytes(), 180)
            .unwrap();
        user["last_activity_date"] = json!("2026-12-20");
        let client = agent(
            "api.anthropic.com",
            "sample",
            [page(json!({"data":[owner,user],"next_page":null}))],
            &Requests::default(),
        );
        assert!(
            roster
                .enrich(&client, "sample")
                .unwrap_err()
                .contains("disagree")
        );
    }

    #[test]
    fn claude_rejects_partial_or_mixed_organizations_and_bad_cursors_without_disclosure() {
        let policy = profile().policy.unwrap();
        let adapter = Adapter::for_policy("claude", ORG, &policy).unwrap();
        let day = date(2026, 12, 20);
        let [owner, user] = rows();
        let first = || page(json!({"data":[owner],"next_page":"next"}));
        let last = json!({"data":[user],"next_page":null});
        let reject = |replies: Vec<Reply>| {
            let client = agent("api.anthropic.com", "sample", replies, &Requests::default());
            let error = adapter
                .enrich(&client, "sample", &policy, ROSTER.as_bytes(), day)
                .unwrap_err();
            assert!(!error.contains("private") && !error.contains('@') && !error.contains(ORG));
        };
        for ids in [vec![], vec![ORG, ORG], vec!["other"], vec![ORG, "other"]] {
            let mut wrong = response(200, last.clone()).unwrap();
            for id in ids {
                wrong
                    .headers_mut()
                    .append(HEADER, HeaderValue::from_static(id));
            }
            reject(vec![first(), Ok(wrong)]);
        }
        for status in [401, 403, 429, 500] {
            reject(vec![first(), response(status, json!({"error":"private"}))]);
        }
        for cursor in ["", " ", "next", &"x".repeat(4097)] {
            reject(vec![
                first(),
                page(json!({"data":[user],"next_page":cursor})),
            ]);
        }
        reject(vec![page(last.clone())]);
        reject(vec![page(
            json!({"data":[owner,user,user],"next_page":null}),
        )]);
        reject(vec![first(), page(json!({"data":[],"next_page":null}))]);
        reject(vec![first(), page(json!({"data":[user]}))]);
        for key in ["last_activity_date", "distinct_user_count"] {
            let mut omitted = last.clone();
            omitted["data"][0].as_object_mut().unwrap().remove(key);
            reject(vec![first(), page(omitted)]);
        }
        for (field, wrong) in [
            ("user", Value::Null),
            ("user", json!(["user", "user_B", "kim@example.com"])),
            (
                "user",
                json!({"type":"user","id":"user_C","email_address":"kim@example.com"}),
            ),
            (
                "user",
                json!({"type":"user","id":"user_B","email_address":"other@example.com"}),
            ),
            ("distinct_user_count", json!(1)),
            ("rbac_group_id", Value::Null),
            ("rbac_group_name", json!("private")),
            ("last_activity_date", json!("2026-06-23")),
            ("last_activity_date", json!("2026-12-21")),
        ] {
            let mut body = last.clone();
            body["data"][0][field] = wrong;
            reject(vec![first(), page(body)]);
        }
        let duplicate = last
            .to_string()
            .replace("\"next_page\":", "\"next_page\":null,\"next_page\":");
        assert!(decode(duplicate.as_bytes()).is_err());
        assert!(decode(b"private").is_err());
    }
}
