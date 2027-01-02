//! Enterprise+ member analytics, not individual workspace access logs or billing.

use super::{
    Agent, Deserialize, HeaderValue, Result, Roster, TRANSPORT, Usage, Users, column, pages, read,
};
use crate::apps::reports::slack_activity::{Activity, Page, Profile, Snapshot};

const METADATA: &str = "https://slack.com/api/admin.analytics.members.metadata";
const ACTIVITY: &str = "https://slack.com/api/admin.analytics.members.activity";
const MEMBERS: &str = "regular_members,org_owners,org_admins,workspace_owners,workspace_admins";

#[derive(Deserialize)]
struct Caller {
    ok: bool,
    enterprise_id: String,
    team_id: Option<String>,
    bot_id: Option<String>,
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let mut snapshot = Snapshot::new(account, roster.as_of)?;
    let role = column(&roster.headers, "member_role")?;
    for row in &roster.records {
        let id = &row[roster.id];
        snapshot.add(
            id,
            roster.ids[id].clone(),
            &row[roster.assigned],
            &row[role],
        )?;
    }
    let caller: Caller = read(
        agent
            .post("https://slack.com/api/auth.test")
            .header("Authorization", auth.clone())
            .send_empty()
            .map_err(|_| TRANSPORT)?,
    )?;
    if !caller.ok
        || caller.enterprise_id != account
        || caller.bot_id.is_some()
        || caller.team_id.is_some_and(|team| team != account)
    {
        return Err("use a Slack organization user token for this Enterprise ID");
    }
    let date = roster.as_of.to_string();
    let request = |endpoint: &str, parameter: &str, cursor: Option<&str>| {
        let mut req = agent
            .get(endpoint)
            .header("Authorization", auth.clone())
            .query(parameter, &date)
            .query("member_types", MEMBERS)
            .query("limit", "500");
        if let Some(cursor) = cursor {
            // Tier 2 allows 20 requests per minute per method.
            if !cfg!(test) {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            req = req.query("cursor", cursor);
        }
        req.call().map_err(|_| TRANSPORT)
    };
    pages(|cursor| {
        let page: Page<Profile> = read(request(METADATA, "include_deactivated_since", cursor)?)?;
        snapshot.metadata(page, None)
    })?;
    pages(|cursor| {
        let page: Page<Activity> = read(request(ACTIVITY, "date", cursor)?)?;
        snapshot.activity(page, None)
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
    use crate::apps::{collector::Scope, evidence::Outcome, find};
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::json;

    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,activity_through,last_other_use\n\
        E77,W2,lee@example.com,seat,false,2025-01-01,2026-12-20,enterprise-plus,active,member,false,2,2026-12-20,\n\
        E77,U1,kim@example.com,seat,true,2025-01-01,2026-12-20,enterprise-plus,active,primary-owner,false,2,2026-12-20,\n";

    #[test]
    fn slack_enterprise_joins_independent_pages_without_sending_the_roster_or_saving_profile_data()
    {
        let policy = find("slack")
            .unwrap()
            .recommended_policy_for("enterprise-plus")
            .unwrap();
        let adapter = Adapter::for_policy("slack", "E77", &policy).unwrap();
        let date = jiff::civil::date(2026, 12, 20);
        let caller = json!({"ok":true,"enterprise_id":"E77"});
        let profiles = json!({"ok":true,"total_count":2,"members":[
            {"user_id":"U1","email":"kim@example.com","team_id":"E77","enterprise_id":"E77","date_created":1600000000},
            {"user_id":"W2","email":"LEE@example.com","team_id":"E77","enterprise_id":"E77","date_created":1600000000,
             "workspaces":{"T22":"private"},"department":"private"}
        ]});
        let page = |id: &str, owner: bool| {
            json!({
                "ok":true,"total_count":2,"date":"2026-12-20",
                "available_date_range":{"start_date":"2026-01-01","end_date":"2026-12-20"},
                "members":[{"user_id":id,"team_id":"E77","enterprise_id":"E77","date_created":1600000000,
                "account_type":"member","is_admin":owner,"is_owner":owner,"is_primary_owner":owner,
                "is_restricted":false,"is_ultra_restricted":false,"active_day_count":1,
                "message_count":0,"reaction_count":3}]
            })
        };
        let mut first = page("U1", true);
        first["response_metadata"] = json!({"next_cursor":"opaque="});
        let last = page("W2", false);
        let requests = Requests::default();
        let client = agent(
            "slack.com",
            "Bearer sample",
            [
                response(200, caller.clone()),
                response(200, profiles.clone()),
                response(200, first.clone()),
                response(200, last.clone()),
            ],
            &requests,
        );
        let fetch = |agent: &Agent, roster: &str| {
            adapter.enrich(agent, "sample", &policy, roster.as_bytes(), date)
        };
        assert!(fetch(&client, &ROSTER.replace("primary-owner", "member")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        let joined = String::from_utf8(fetch(&client, ROSTER).unwrap()).unwrap();
        assert!(!joined.contains("private") && !joined.contains("opaque"));
        let scope = Scope {
            application: "slack",
            account: Some("E77"),
            workspace: "org-chat",
        };
        let rows = scope
            .evaluate(joined.as_bytes(), &policy, date, None)
            .unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[0].last_active, Some(date));
        let profile = crate::apps::Profile::parse(
            "org-chat",
            "version=1\napplication='slack'\nworkspace='org-chat'\naccount='E77'\n\
             [policy]\nplan='enterprise-plus'\ncoverage_days=90\nlicenses.seat.inactive='review'\n\
             signals=['last_read_or_post','last_other_use']",
        )
        .unwrap();
        let mut report = json!({
            "enterprise_id":"E77", "as_of":"2026-12-20",
            "metadata":[profiles], "activity":[first, last]
        });
        report["metadata"][0]["cursor"] = json!("");
        let member = report["metadata"][0]["members"][1].as_object_mut().unwrap();
        member.remove("department");
        member.remove("workspaces");
        for (i, cursor) in ["", "opaque="].into_iter().enumerate() {
            let page = &mut report["activity"][i];
            page["cursor"] = json!(cursor);
            page["members"][0]
                .as_object_mut()
                .unwrap()
                .remove("reaction_count");
        }
        let compare = |report: &serde_json::Value, period| {
            profile.compare_reader(
                ROSTER.as_bytes(),
                report.to_string().as_bytes(),
                joined.as_bytes(),
                date,
                Some(period),
            )
        };
        assert!(compare(&report, 90).unwrap().matches());
        assert!(compare(&report, 89).is_err());
        report["activity"][0]["members"][0]["active_day_count"] = json!(0);
        assert_eq!(
            compare(&report, 90).unwrap().json()["changed_assignments"],
            1
        );
        let mut guarded = adapter
            .prepare("org-chat", &policy, ROSTER.as_bytes(), date)
            .unwrap();
        guarded
            .require_report(&profile, report.to_string().as_bytes(), 90)
            .unwrap();
        let client = agent(
            "slack.com",
            "Bearer sample",
            [
                response(200, caller.clone()),
                response(200, profiles.clone()),
                response(200, first.clone()),
                response(200, last.clone()),
            ],
            &Requests::default(),
        );
        assert!(
            guarded
                .enrich(&client, "sample")
                .unwrap_err()
                .contains("disagree")
        );
        report["activity"][1]["cursor"] = json!("wrong");
        assert!(compare(&report, 90).is_err());
        assert!(
            scope
                .evaluate(
                    joined
                        .replace(
                            ",slack,2026-12-20,2026-12-20",
                            ",slack,2026-12-20,2026-09-21"
                        )
                        .as_bytes(),
                    &policy,
                    date,
                    None
                )
                .is_err()
        );
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[0].method(), "POST");
        assert_eq!(sent[0].uri().path(), "/api/auth.test");
        for (i, request) in sent[1..].iter().enumerate() {
            assert_eq!(request.method(), "GET");
            assert!(request.body().is_empty());
            let uri = request.uri().to_string();
            assert!(uri.starts_with(if i == 0 {
                "https://slack.com/api/admin.analytics.members.metadata?include_deactivated_since=2026-12-20&"
            } else {
                "https://slack.com/api/admin.analytics.members.activity?date=2026-12-20&"
            }));
            assert!(uri.contains("member_types=regular_members") && uri.contains("limit=500"));
            assert_eq!(uri.contains("cursor=opaque%3D"), i == 2);
            for private in ["user_ids", "team_id", "example.com", "W2", "U1", "sample"] {
                assert!(!uri.contains(private));
            }
        }
        drop(sent);
        for invalid in [
            json!({"ok":true,"enterprise_id":"E78"}),
            json!({"ok":true,"enterprise_id":"E77","team_id":"T77"}),
            json!({"ok":true,"enterprise_id":"E77","bot_id":"B1"}),
        ] {
            let denied = agent(
                "slack.com",
                "Bearer sample",
                [response(200, invalid)],
                &requests,
            );
            assert!(fetch(&denied, ROSTER).is_err());
        }
        for failure in [
            response(429, json!({"error":"private"})),
            response(200, json!({"ok":false,"error":"incomplete_analytics"})),
            response(200, first.clone()),
        ] {
            let denied = agent(
                "slack.com",
                "Bearer sample",
                [
                    response(200, caller.clone()),
                    response(200, profiles.clone()),
                    response(200, first.clone()),
                    failure,
                ],
                &requests,
            );
            assert!(!fetch(&denied, ROSTER).unwrap_err().contains("private"));
        }
    }
}
