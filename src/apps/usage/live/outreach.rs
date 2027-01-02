//! Read only unlocked users. Never follow a returned URL with the operator's token.

use super::{
    Agent, HeaderValue, INVALID, Result, Roster, TRANSPORT, Usage, Users, evidence, pages,
    successful,
};
use crate::apps::reports::outreach::Snapshot;

const USERS: &str = "https://api.outreach.io/api/v2/users";
const MEDIA: &str = "application/vnd.api+json";

fn after(link: &str) -> Result<String> {
    let query = link
        .strip_prefix(USERS)
        .and_then(|s| s.strip_prefix('?'))
        .ok_or(INVALID)?;
    if query.contains('#') {
        return Err(INVALID);
    }
    let mut cursor = None;
    for field in query.split('&') {
        let (key, value) = field.split_once('=').ok_or(INVALID)?;
        if key == "page[after]" || key.eq_ignore_ascii_case("page%5Bafter%5D") {
            if cursor.is_some()
                || value.is_empty()
                || value.len() > 4096
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                return Err(INVALID);
            }
            cursor = Some(value);
        }
    }
    cursor.map(str::to_owned).ok_or(INVALID)
}

pub(super) fn fetch(agent: &Agent, auth: &HeaderValue, roster: &Roster<'_>) -> Result<Users> {
    let seats = roster
        .records
        .iter()
        .map(|row| {
            let id = &row[roster.id];
            let assigned = evidence::date(&row[roster.assigned], roster.as_of);
            (id.to_owned(), (roster.ids[id].clone(), assigned))
        })
        .collect();
    let mut snapshot = Snapshot::new(roster.as_of, seats);
    pages(|cursor| {
        let mut request = agent
            .get(USERS)
            .header("Authorization", auth.clone())
            .header("Content-Type", MEDIA)
            .header("Accept", MEDIA)
            .query("filter[locked]", "false")
            .query(
                "fields[user]",
                "userGuid,email,locked,currentSignInAt,lastSignInAt",
            )
            .query("count", "true")
            .query("page[size]", "50");
        if let Some(cursor) = cursor {
            request = request.query("page[after]", cursor);
        }
        let response = successful(request.call().map_err(|_| TRANSPORT)?)?;
        let body = crate::http::json_bytes(response).map_err(|_| INVALID)?;
        snapshot.page(&body)?.as_deref().map(after).transpose()
    })?;
    Ok(snapshot
        .finish()?
        .into_iter()
        .map(|(id, (email, last))| {
            (
                id,
                Usage {
                    email: Some(email),
                    last,
                    protected: false,
                },
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::Adapter;
    use super::*;
    use crate::apps::{NativeReport, collector::Scope, evidence::Outcome, find};
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::{Value, json};

    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,last_outreach_activity\n\
        sales,g1,lee@example.com,seat,false,2025-01-01,2026-02-10\n\
        sales,g2,jo@example.com,seat,false,2025-01-01,2026-02-10\n";

    fn page(id: u64, email: &str, next: Option<&str>) -> Value {
        json!({
            "meta":{"count":2,"count_truncated":false}, "links":{"next":next},
            "data":[{"type":"user","id":id, "attributes":{
                "userGuid":format!("g{id}"), "email":email, "locked":false,
                "currentSignInAt":"2026-12-18T23:05:00-05:00",
                "lastSignInAt":"2026-02-01T00:00:00Z", "title":"private"
            }}]
        })
    }

    #[test]
    fn only_the_cursor_is_reused_and_saved_sign_ins_agree_with_the_offline_import() {
        let mut policy = find("outreach").unwrap().recommended_policy().unwrap();
        policy.coverage_days = Some(120);
        let adapter = Adapter::for_policy("outreach", "sales", &policy).unwrap();
        let day = jiff::civil::date(2026, 12, 20);
        let scope = Scope {
            application: "outreach",
            account: Some("sales"),
            workspace: "reps",
        };
        let first = page(
            2,
            "JO@example.com",
            Some(&format!(
                "{USERS}?page%5Bafter%5D=opaque_1-Y&include=private"
            )),
        );
        let mut last = page(1, "lee@example.com", None);
        last["data"][0]["attributes"]["currentSignInAt"] = Value::Null;
        let requests = Requests::default();
        let client = agent(
            "api.outreach.io",
            "Bearer sample",
            [response(200, first.clone()), response(200, last.clone())],
            &requests,
        );
        let fetch = |input: &str| adapter.enrich(&client, "sample", &policy, input.as_bytes(), day);
        for bad in [
            ROSTER.replace("sales,", "elsewhere,"),
            ROSTER.replace(",seat,", ",other,"),
            ROSTER.replace("g1,", "g2,"),
            ROSTER.replace("last_outreach_activity", "last_sign_in"),
        ] {
            assert!(fetch(&bad).is_err());
        }
        assert!(requests.lock().unwrap().is_empty());
        let output = String::from_utf8(fetch(ROSTER).unwrap()).unwrap();
        assert!(
            output
                .lines()
                .nth(1)
                .unwrap()
                .ends_with(",outreach,2026-12-20,")
        );
        assert!(
            output
                .lines()
                .nth(2)
                .unwrap()
                .ends_with(",outreach,2026-12-20,2026-12-19")
        );
        assert!(!output.contains("private") && !output.contains("opaque"));
        let report = format!("{first}\n{last}");
        let profile = crate::apps::Profile::parse(
            "reps",
            "version=1\napplication='outreach'\nworkspace='reps'\naccount='sales'\n\
             [policy]\nplan='enterprise'\ncoverage_days=120\nlicenses.seat.inactive='review'\n\
             signals=['last_sign_in','last_outreach_activity']",
        )
        .unwrap();
        let compare = |native: &str| {
            profile.compare_reader(
                ROSTER.as_bytes(),
                native.as_bytes(),
                output.as_bytes(),
                day,
                Some(120),
            )
        };
        assert!(compare(&report).unwrap().matches());
        let mut guarded = adapter
            .prepare("reps", &policy, ROSTER.as_bytes(), day)
            .unwrap();
        let utc = report.replace("2026-12-18T23:05:00-05:00", "2026-12-19T04:05:00Z");
        guarded
            .require_report(&profile, utc.as_bytes(), 120)
            .unwrap();
        let client = agent(
            "api.outreach.io",
            "Bearer sample",
            [response(200, first.clone()), response(200, last)],
            &Requests::default(),
        );
        assert_eq!(
            guarded.enrich(&client, "sample").unwrap(),
            output.as_bytes()
        );
        assert!(compare(&first.to_string()).is_err());
        assert!(
            !compare(&report.replace("23:05:00", "18:05:00"))
                .unwrap()
                .matches()
        );
        let imported = NativeReport::Outreach
            .import(
                scope,
                &policy,
                ROSTER.as_bytes(),
                report.as_bytes(),
                day,
                120,
            )
            .unwrap();
        for input in [output.as_bytes(), &imported] {
            let rows = scope.evaluate(input, &policy, day, None).unwrap();
            assert_eq!(rows[0].outcome, Outcome::Review);
            assert_eq!(rows[1].outcome, Outcome::Keep);
        }
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 2);
        for (request, suffix) in sent.iter().zip(["", "&page%5Bafter%5D=opaque_1-Y"]) {
            assert_eq!(request.method(), "GET");
            assert_eq!(request.headers()["Content-Type"], MEDIA);
            assert!(request.body().is_empty());
            assert_eq!(
                request.uri().to_string(),
                format!(
                    "{USERS}?filter%5Blocked%5D=false&fields%5Buser%5D=userGuid%2Cemail%2Clocked%2CcurrentSignInAt%2ClastSignInAt&count=true&page%5Bsize%5D=50{suffix}"
                )
            );
        }
    }

    #[test]
    fn every_page_includes_protected_users_and_repeated_cursors_abort() {
        let policy = find("outreach").unwrap().recommended_policy().unwrap();
        let adapter = Adapter::for_policy("outreach", "sales", &policy).unwrap();
        let day = jiff::civil::date(2026, 12, 20);
        let roster = format!("{ROSTER}sales,g3,kim@example.com,seat,true,2025-01-01,\n");
        let link = format!("{USERS}?page[after]=again");
        let mut first = page(1, "lee@example.com", Some(&link));
        let mut second = page(2, "jo@example.com", Some(&link));
        first["meta"]["count"] = json!(3);
        second["meta"]["count"] = json!(3);
        let requests = Requests::default();
        let client = agent(
            "api.outreach.io",
            "Bearer sample",
            [response(200, first.clone()), response(200, second.clone())],
            &requests,
        );
        let fetch =
            |client: &Agent| adapter.enrich(client, "sample", &policy, roster.as_bytes(), day);
        assert_eq!(fetch(&client).unwrap_err(), INVALID);
        assert_eq!(requests.lock().unwrap().len(), 2);
        second["links"]["next"] = Value::Null;
        second["data"]
            .as_array_mut()
            .unwrap()
            .push(page(3, "kim@example.com", None)["data"][0].clone());
        let client = agent(
            "api.outreach.io",
            "Bearer sample",
            [response(200, first), response(200, second)],
            &requests,
        );
        let output = String::from_utf8(fetch(&client).unwrap()).unwrap();
        assert!(
            output
                .lines()
                .last()
                .unwrap()
                .starts_with("sales,g3,kim@example.com,seat,true,")
        );
    }

    #[test]
    fn inconsistent_unlocked_users_stop_before_requesting_any_more_pages() {
        let policy = find("outreach").unwrap().recommended_policy().unwrap();
        let adapter = Adapter::for_policy("outreach", "sales", &policy).unwrap();
        let day = jiff::civil::date(2026, 12, 20);
        let first = page(
            1,
            "lee@example.com",
            Some(&format!("{USERS}?page[after]=next")),
        );
        let last = page(2, "jo@example.com", None);
        let attempts = |replies: Vec<_>| {
            let requests = Requests::default();
            let client = agent("api.outreach.io", "Bearer sample", replies, &requests);
            let error = adapter
                .enrich(&client, "sample", &policy, ROSTER.as_bytes(), day)
                .unwrap_err();
            assert!(!error.contains('@') && !error.contains("private"));
        };
        for (path, value) in [
            ("/meta/count_truncated", json!(true)),
            ("/meta/count", json!(1)),
            ("/data/0/attributes/locked", json!(true)),
            ("/data/0/attributes/email", json!("jo@example.com")),
            ("/data/0/attributes/userGuid", json!("replacement")),
            ("/links/next", Value::Null),
            (
                "/links/next",
                json!("https://example.org/api/v2/users?page[after]=next"),
            ),
            (
                "/links/next",
                json!(format!("{USERS}?page[after]=a&page%5Bafter%5D=b")),
            ),
            ("/links/next", json!(format!("{USERS}?page[after]="))),
        ] {
            let mut invalid = first.clone();
            *invalid.pointer_mut(path).unwrap() = value;
            attempts(vec![response(200, invalid)]);
        }
        for status in [302, 403, 429] {
            attempts(vec![
                response(200, first.clone()),
                response(status, last.clone()),
            ]);
        }
        let mut duplicate = last;
        duplicate["data"][0]["id"] = json!(1);
        attempts(vec![response(200, first), response(200, duplicate)]);
    }
}
