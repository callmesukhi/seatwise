//! Show Many Users checks only the requested IDs, not the paid seat population.

use std::collections::BTreeMap;

use super::{
    Agent, HeaderValue, INVALID, Result, Roster, TRANSPORT, Usage, Users, column, http, successful,
};
use crate::apps::{
    parse_named_report,
    reports::zendesk::{BATCH_SIZE, Batch},
};

impl Roster<'_> {
    pub(crate) fn zendesk_requests(&self) -> usize {
        self.assignments().div_ceil(BATCH_SIZE)
    }
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let suspended = column(&roster.headers, "suspended")?;
    let url = format!("https://{account}.zendesk.com/api/v2/users/show_many");
    let mut users = Users::new();
    let mut remaining = 64 * 1024 * 1024;
    for rows in roster.records.chunks(BATCH_SIZE) {
        let ids: Vec<_> = rows.iter().map(|row| &row[roster.id]).collect();
        let mut expected: BTreeMap<_, _> = ids.iter().copied().zip(rows).collect();
        let response = agent
            .get(&url)
            .header("Authorization", auth.clone())
            .header("Cache-Control", "no-cache")
            .query("ids", ids.join(","))
            .call()
            .map_err(|_| TRANSPORT)?;
        let bytes = http::json_bytes(successful(response)?).map_err(|_| INVALID)?;
        if bytes.len() > remaining {
            return Err("Zendesk responses exceeded 64 MiB; use a complete offline import");
        }
        remaining -= bytes.len();
        let batch: Batch = parse_named_report(&bytes, &["users"], INVALID)?;
        if batch.users.len() != rows.len() {
            return Err("expected all requested Zendesk agents in each response");
        }
        for user in batch.users {
            let id = user.id.to_string();
            let row = expected
                .remove(id.as_str())
                .ok_or("duplicate or unexpected Zendesk agent ID in batch")?;
            let (email, last) = user.observation(
                account,
                &row[suspended] == "true",
                &row[roster.protected] == "true",
                roster.as_of,
            )?;
            if roster.ids.get(&id) != Some(&email) {
                return Err("Zendesk agent ID and notification email do not match the roster");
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
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use crate::apps::{Profile, usage::Adapter};
    use crate::figma::mock::{Requests, agent, response};
    use jiff::civil::date;
    use serde_json::{Value, json};
    use std::fmt::Write;

    fn profile() -> Profile {
        Profile::parse(
            "desk",
            "version=1\napplication='zendesk'\nworkspace='desk'\naccount='example'\n\
             [policy]\nplan='suite'\ncoverage_days=120\nlicenses.agent.inactive='review'\n\
             signals=['last_login_or_api','last_agent_work']",
        )
        .unwrap()
    }

    fn roster(count: usize) -> String {
        let mut csv = String::from(
            "account,user_id,email,license,protected,assigned_on,suspended,seats_used,last_agent_work\n",
        );
        for id in 1..=count {
            writeln!(
                csv,
                "example,{id},staff{id}@example.com,agent,{},2025-01-01,{},{count},2026-02-01",
                id == 1,
                id == 2
            )
            .unwrap();
        }
        csv
    }

    fn user(id: usize) -> Value {
        json!({
            "id": id, "email": format!("STAFF{id}@example.com"),
            "url": format!("https://example.zendesk.com/api/v2/users/{id}.json"),
            "role": if id == 1 { "admin" } else { "agent" },
            "active": true, "suspended": id == 2, "notes": "private",
            "last_login_at": "2026-12-17T23:00:00-05:00"
        })
    }

    #[test]
    fn reads_exact_id_batches_and_checks_every_login_against_saved_evidence() {
        let profile = profile();
        let policy = profile.policy.as_ref().unwrap();
        let adapter = Adapter::for_policy("zendesk", "example", policy).unwrap();
        let day = date(2026, 12, 20);
        let csv = roster(101);
        let first = json!({"users": (1..=100).rev().map(user).collect::<Vec<_>>()});
        let mut second = json!({"users":[user(101)]});
        second["users"][0]["last_login_at"] = Value::Null;
        let report = format!("{second}\n{first}");
        let requests = Requests::default();
        let fetch = |saved: &str| {
            let mut prepared = adapter.prepare("desk", policy, csv.as_bytes(), day)?;
            assert_eq!(prepared.zendesk_requests(), 2);
            prepared.require_report(&profile, saved.as_bytes(), 120)?;
            let client = agent(
                "example.zendesk.com",
                "Bearer sample",
                [response(200, first.clone()), response(200, second.clone())],
                &requests,
            );
            prepared.enrich(&client, "sample")
        };
        let output = fetch(&report).unwrap();
        let text = std::str::from_utf8(&output).unwrap();
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .ends_with(",zendesk,2026-12-20,2026-12-18")
        );
        assert!(text.ends_with(",zendesk,2026-12-20,\n"));
        assert!(!text.contains("private") && !text.contains("https://"));
        assert!(
            profile
                .compare_reader(csv.as_bytes(), report.as_bytes(), &output, day, Some(120))
                .unwrap()
                .matches()
        );
        assert!(
            profile
                .compare_reader(csv.as_bytes(), &output, &output, day, None)
                .unwrap()
                .matches()
        );
        for (field, invalid) in [("agent,true,", "agent,unknown,"), ("2025-01-01", "")] {
            let roster = csv.replace(field, invalid);
            let changed = text.replace(field, invalid);
            let error = profile.compare_reader(
                roster.as_bytes(),
                changed.as_bytes(),
                changed.as_bytes(),
                day,
                None,
            );
            assert!(
                matches!(error, Err(message) if message.contains("protection and assignment date"))
            );
        }
        {
            let sent = requests.lock().unwrap();
            assert_eq!(sent.len(), 2);
            let ids: Vec<_> = (1..=101).map(|i| i.to_string()).collect();
            for (request, batch) in sent.iter().zip(ids.chunks(100)) {
                assert_eq!(request.method(), "GET");
                assert!(request.body().is_empty());
                assert_eq!(request.uri().path(), "/api/v2/users/show_many");
                assert_eq!(
                    request.uri().query().unwrap(),
                    format!("ids={}", batch.join("%2C"))
                );
            }
        }
        let mut changed = first.clone();
        changed["users"][99]["last_login_at"] = Value::Null;
        assert!(
            fetch(&format!("{changed}\n{second}"))
                .unwrap_err()
                .contains("disagree")
        );
    }

    #[test]
    fn rejects_missing_swapped_disputed_and_incomplete_responses() {
        let policy = profile().policy.unwrap();
        let adapter = Adapter::for_policy("zendesk", "example", &policy).unwrap();
        let day = date(2026, 12, 20);
        let input = roster(101);
        let mut first: Vec<_> = (1..=100).map(user).collect();
        let check = |batch: Value, count| {
            let requests = Requests::default();
            let client = agent(
                "example.zendesk.com",
                "Bearer sample",
                [
                    response(200, batch),
                    response(429, json!({"error":"private"})),
                ],
                &requests,
            );
            let err = adapter
                .enrich(&client, "sample", &policy, input.as_bytes(), day)
                .unwrap_err();
            assert!(!err.contains('@') && !err.contains("private"));
            assert_eq!(requests.lock().unwrap().len(), count);
            err
        };
        assert!(check(json!({"users":first}), 2).contains("rate limit"));
        for (key, value) in [
            ("role", json!("admin")),
            ("role", json!("end-user")),
            ("suspended", json!(true)),
            ("shared", json!(true)),
            ("shared_agent", json!(true)),
            ("role_type", json!(0)),
            ("custom_role_id", json!(7)),
            ("chat_only", json!(true)),
            ("active", json!(false)),
            ("email", json!("staff4@example.com")),
            ("url", json!("https://another.zendesk.com/api/v2/users/3")),
        ] {
            let mut changed = first.clone();
            changed[2][key] = value;
            check(json!({"users":changed}), 1);
        }
        first[0] = user(101);
        check(json!({"users":first}), 1);
        first[0] = user(2);
        check(json!({"users":first}), 1);
        check(json!({"users":first[1..].to_vec()}), 1);
    }

    #[test]
    fn treats_unusable_logins_as_unknown_and_rejects_ambiguous_replies() {
        let policy = profile().policy.unwrap();
        let adapter = Adapter::for_policy("zendesk", "example", &policy).unwrap();
        let day = date(2026, 12, 20);
        let csv = roster(1);
        let fetch = |status, body: String| {
            let requests = Requests::default();
            let reply = ureq::http::Response::builder()
                .status(status)
                .body(ureq::Body::builder().data(body))
                .unwrap();
            let client = agent(
                "example.zendesk.com",
                "Bearer sample",
                [Ok(reply)],
                &requests,
            );
            adapter.enrich(&client, "sample", &policy, csv.as_bytes(), day)
        };
        let mut record = user(1);
        record.as_object_mut().unwrap().remove("last_login_at");
        let batch = json!({"users":[record]}).to_string();
        assert!(
            fetch(200, batch.clone())
                .unwrap()
                .ends_with(b"2026-12-20,\n")
        );
        for login in ["invalid", "1970-01-01T00:00:00Z", "2026-12-21T00:00:00Z"] {
            record["last_login_at"] = json!(login);
            let output = fetch(200, json!({"users":[record]}).to_string()).unwrap();
            assert!(output.ends_with(b"2026-12-20,\n"));
        }
        for body in [
            batch.replace("\"id\":1", "\"id\":2,\"id\":1"),
            format!("[[{}]]", user(1)),
            json!({"users":[user(1),user(2)]}).to_string(),
        ] {
            assert!(fetch(200, body).is_err());
        }
        for status in [301, 401, 403] {
            assert!(fetch(status, batch.clone()).is_err());
        }
    }

    #[test]
    fn validates_subdomain_roster_and_limits_before_sending_ids() {
        let policy = profile().policy.unwrap();
        for bad in [
            "",
            "A",
            "example.com",
            "-desk",
            "desk-",
            "x:443",
            "u@desk",
            "x/y",
            &"a".repeat(64),
        ] {
            assert!(Adapter::for_policy("zendesk", bad, &policy).is_err());
        }
        let adapter = Adapter::for_policy("zendesk", "example", &policy).unwrap();
        let day = date(2026, 12, 20);
        let limit = roster(10_000);
        assert_eq!(
            adapter
                .prepare("desk", &policy, limit.as_bytes(), day)
                .unwrap()
                .zendesk_requests(),
            100
        );
        for invalid in [
            roster(2).replace("agent,true,", "agent,,"),
            roster(2).replace("2025-01-01", "2027-01-01"),
            roster(2).replace("example,1,", "example, 1,"),
            roster(2).replace("false,2,", "false,3,"),
            roster(10_001),
        ] {
            assert!(
                adapter
                    .prepare("desk", &policy, invalid.as_bytes(), day)
                    .is_err()
            );
        }
    }
}
