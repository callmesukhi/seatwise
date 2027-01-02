//! ClickUp v2 has one Get User request per member, not a dated roster endpoint.

use super::{Agent, HeaderValue, Result, Roster, TRANSPORT, Usage, Users, column, evidence, read};
use crate::apps::reports::clickup::{Response, Seats};

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let role = column(&roster.headers, "member_role")?;
    let guests = column(&roster.headers, "guest_seats")?;
    let work = column(&roster.headers, "last_workspace_work")?;
    let base = format!("https://api.clickup.com/api/v2/team/{account}");
    let get = |path: &str| {
        agent
            .get(format!("{base}/{path}"))
            .header("Authorization", auth.clone())
            .header("Cache-Control", "no-cache")
            .call()
            .map_err(|_| TRANSPORT)
    };
    let seats: Seats = read(get("seats")?)?;
    seats.check_members(roster.records.len())?;
    let mut users = Users::new();
    for row in &roster.records {
        seats.check_guests(&row[guests])?;
        let id = &row[roster.id];
        let response: Response = read(get(&format!("user/{id}?include_shared=false"))?)?;
        let (email, last) = response.activity(
            id,
            &row[role],
            evidence::date(&row[work], roster.as_of),
            roster.as_of,
        )?;
        if roster.ids.get(id) != Some(&email) {
            return Err("ClickUp member ID and email do not match the roster");
        }
        users.insert(
            id.to_owned(),
            Usage {
                last,
                email: Some(email),
                protected: false,
            },
        );
    }
    // The per-member reads are not an atomic snapshot. Reject visible population drift.
    if read::<Seats>(get("seats")?)? != seats {
        return Err("ClickUp seat counts changed during collection; check the complete roster");
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use crate::apps::{Profile, collector::Scope, evidence::Outcome, usage::Adapter};
    use crate::figma::mock::{Requests, agent, response};
    use jiff::civil::date;
    use serde_json::{Value, json};

    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,member_status,member_role,active_seats,guest_seats,last_workspace_work\n\
        7001,101,lee@example.com,seat,true,2025-01-01,active,owner,2,1,\n\
        7001,102,jo@example.com,seat,false,2025-01-01,active,member,2,1,2026-01-01\n";

    fn profile() -> Profile {
        Profile::parse(
            "tasks",
            "version=1\napplication='clickup'\nworkspace='tasks'\naccount='7001'\n\
             [policy]\nplan='enterprise'\ncoverage_days=120\nlicenses.seat.inactive='review'\n\
             signals=['last_active','last_workspace_work']",
        )
        .unwrap()
    }

    fn snapshot() -> Value {
        json!({
            "team_id":"7001","as_of":"2026-12-20",
            "seats":{"members":{"filled_members_seats":2,"empty_member_seats":1,"total_member_seats":3},
                     "guests":{"filled_guest_seats":1,"total_guest_seats":"Infinity"}},
            "users":[
                {"member":{"user":{"id":102,"role":3,"email":"JO@example.com","date_joined":"1735689600000","last_active":"1797292800000"}}},
                {"member":{"user":{"id":101,"role":1,"email":"lee@example.com","date_joined":"1735689600000","last_active":null,"username":"private"}}}
            ]
        })
    }

    #[test]
    fn checks_each_requested_member_and_matches_independent_saved_reports() {
        let profile = profile();
        let policy = profile.policy.as_ref().unwrap();
        let day = date(2026, 12, 20);
        let adapter = Adapter::for_policy("clickup", "7001", policy).unwrap();
        let saved = snapshot();
        let report = saved.to_string();
        let seats = &saved["seats"];
        let users = &saved["users"];
        let requests = Requests::default();
        let fetch = |reference: &str| {
            let mut prepared = adapter.prepare("tasks", policy, ROSTER.as_bytes(), day)?;
            prepared.require_report(&profile, reference.as_bytes(), 120)?;
            let client = agent(
                "api.clickup.com",
                "Bearer sample",
                [seats, &users[1], &users[0], seats].map(|v| response(200, v.clone())),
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
                .ends_with(",clickup,2026-12-20,")
        );
        assert!(text.ends_with(",clickup,2026-12-20,2026-12-15\n"));
        assert!(!text.contains("private"));
        let scope = Scope {
            application: "clickup",
            workspace: "tasks",
            account: Some("7001"),
        };
        let rows = scope
            .evaluate(output.as_slice(), policy, day, None)
            .unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert!(
            profile
                .compare_reader(
                    ROSTER.as_bytes(),
                    report.as_bytes(),
                    &output,
                    day,
                    Some(120)
                )
                .unwrap()
                .matches()
        );
        {
            let sent = requests.lock().unwrap();
            assert_eq!(sent.len(), 4);
            for (request, suffix) in sent.iter().zip([
                "seats",
                "user/101?include_shared=false",
                "user/102?include_shared=false",
                "seats",
            ]) {
                assert_eq!(request.method(), "GET");
                assert!(request.body().is_empty());
                assert_eq!(
                    request.uri().to_string(),
                    format!("https://api.clickup.com/api/v2/team/7001/{suffix}")
                );
            }
        }
        // Even a protected owner's activity must agree before any output is returned.
        let different = report.replace("null", "\"1767225600000\"");
        assert!(fetch(&different).unwrap_err().contains("disagree"));
    }

    #[test]
    fn stops_on_disputed_membership_rate_limits_and_seat_drift() {
        let policy = profile().policy.unwrap();
        let adapter = Adapter::for_policy("clickup", "7001", &policy).unwrap();
        let day = date(2026, 12, 20);
        let saved = snapshot();
        let seats = &saved["seats"];
        let owner = &saved["users"][1];
        let member = &saved["users"][0];
        let mut drift = seats.clone();
        drift["members"]["total_member_seats"] = json!(4);
        drift["members"]["empty_member_seats"] = json!(2);
        let mut guests = seats.clone();
        guests["guests"]["filled_guest_seats"] = json!(2);
        let mut custom = member.clone();
        custom["member"]["user"]["custom_role"] = json!({"id":42});
        let mut rejoined = member.clone();
        rejoined["member"]["user"]["date_joined"] = json!("1797292800000");
        for replies in [
            vec![(200, &guests)],
            vec![(200, seats), (200, member)],
            vec![(200, seats), (200, owner), (200, &custom)],
            vec![(200, seats), (200, owner), (200, &rejoined)],
            vec![(200, seats), (200, owner), (429, member)],
            vec![(200, seats), (200, owner), (200, member), (200, &drift)],
        ] {
            let requests = Requests::default();
            let client = agent(
                "api.clickup.com",
                "Bearer sample",
                replies.iter().map(|&(code, v)| response(code, v.clone())),
                &requests,
            );
            let err = adapter
                .enrich(&client, "sample", &policy, ROSTER.as_bytes(), day)
                .unwrap_err();
            assert!(!err.contains('@') && !err.contains("private"));
            assert_eq!(requests.lock().unwrap().len(), replies.len(), "{err}");
            if replies.last().unwrap().0 == 429 {
                assert!(err.contains("rate limit"));
            }
        }
    }

    #[test]
    fn rejects_personal_tokens_and_oversized_rosters_before_connecting() {
        let policy = profile().policy.unwrap();
        let day = date(2026, 12, 20);
        let adapter = Adapter::for_policy("clickup", "7001", &policy).unwrap();
        let client = agent("api.clickup.com", "Bearer sample", [], &Requests::default());
        assert!(
            adapter
                .enrich(&client, "pk_example", &policy, ROSTER.as_bytes(), day)
                .unwrap_err()
                .contains("OAuth")
        );
        let mut roster = ROSTER.replace(",2,1,", ",1001,1,");
        for id in 103..=1101 {
            roster.push_str(&format!(
                "7001,{id},u{id}@example.com,seat,false,2025-01-01,active,member,1001,1,\n"
            ));
        }
        assert!(
            adapter
                .enrich(&client, "sample", &policy, roster.as_bytes(), day)
                .unwrap_err()
                .contains("1,000")
        );
    }
}
