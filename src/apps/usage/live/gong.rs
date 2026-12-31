//! Gong Stats returns company-local day buckets, not individual action timestamps.

use super::super::{GONG_PERIOD as PERIOD, gong_account, gong_id};
use super::{
    Agent, BTreeMap, Date, Deserialize, HeaderValue, INVALID, Result, TRANSPORT, TimeZone,
    Timestamp, Usage, UserEmail, Users, http, pages, read,
};
use jiff::Span;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    records: Records,
    users_aggregate_activity: Vec<Member>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Records {
    total_records: usize,
    current_page_size: usize,
    current_page_number: usize,
    #[serde(default, deserialize_with = "http::present")]
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    user_id: String,
    user_email_address: String,
    user_aggregate_activity: Vec<Day>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Day {
    from_date: String,
    to_date: String,
    calls_as_host: u32,
    calls_gave_feedback: u32,
    calls_requested_feedback: u32,
    own_calls_listened_to: u32,
    others_calls_listened_to: u32,
    calls_shared_internally: u32,
    calls_shared_externally: u32,
    calls_scorecards_filled: u32,
    calls_attended: u32,
    calls_comments_given: u32,
    calls_marked_as_feedback_given: u32,
}

impl Day {
    // Someone else's comment, scorecard or feedback isn't this user's action.
    fn used(&self) -> bool {
        self.calls_as_host > 0
            || self.calls_gave_feedback > 0
            || self.calls_requested_feedback > 0
            || self.own_calls_listened_to > 0
            || self.others_calls_listened_to > 0
            || self.calls_shared_internally > 0
            || self.calls_shared_externally > 0
            || self.calls_scorecards_filled > 0
            || self.calls_attended > 0
            || self.calls_comments_given > 0
            || self.calls_marked_as_feedback_given > 0
    }
}

fn last_use(days: &[Day], first: Date, as_of: Date) -> Result<Option<Date>> {
    let mut expected = first;
    let mut previous = None;
    let mut last = None;
    if days.len() != PERIOD as usize {
        return Err(INVALID);
    }
    for day in days {
        let start: Timestamp = day.from_date.parse().map_err(|_| INVALID)?;
        let end: Timestamp = day.to_date.parse().map_err(|_| INVALID)?;
        let duration = end.as_second() - start.as_second();
        let next = expected.tomorrow().map_err(|_| INVALID)?;
        if previous.is_some_and(|t| t != start)
            || TimeZone::UTC.to_datetime(start).date() != expected
            || TimeZone::UTC.to_datetime(end).date() != next
            || !(23 * 3600..=25 * 3600).contains(&duration)
        {
            return Err("incomplete Gong days or unsupported company time zone; use a mapped CSV");
        }
        expected = next;
        previous = Some(end);
        if day.used() {
            // Use the latest possible UTC day. A positive bucket straddling
            // the inventory cutoff cannot establish when the activity happened.
            let latest = end
                .checked_sub(Span::new().nanoseconds(1))
                .map_err(|_| INVALID)?;
            let date = TimeZone::UTC.to_datetime(latest).date();
            last = (date <= as_of).then_some(date);
        }
    }
    Ok(last)
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    company: &str,
    as_of: Date,
    roster: &BTreeMap<&UserEmail, &str>,
) -> Result<Users> {
    if !gong_account(company) {
        return Err("invalid Gong company API label");
    }
    let url = format!("https://{company}.api.gong.io/v2/stats/activity/aggregate-by-period");
    let end = as_of.tomorrow().map_err(|_| INVALID)?;
    let first = end
        .checked_sub(Span::new().days(i64::from(PERIOD)))
        .map_err(|_| INVALID)?;
    let mut request = json!({
        "aggregationPeriod": "DAY",
        "filter": {"fromDate":first.to_string(), "toDate":end.to_string()}
    });
    let mut users = Users::new();
    let mut number = 0;
    let mut total = None;
    pages(|cursor| {
        if let Some(cursor) = cursor {
            request["cursor"] = json!(cursor);
            http::pause(number);
        }
        let page: Page = read(
            agent
                .post(&url)
                .header("Authorization", auth.clone())
                .header("Content-Type", "application/json")
                .send(request.to_string())
                .map_err(|_| TRANSPORT)?,
        )?;
        let r = page.records;
        if total
            .replace(r.total_records)
            .is_some_and(|t| t != r.total_records)
            || r.current_page_number != number
            || !(1..=100).contains(&r.current_page_size)
            || r.current_page_size != page.users_aggregate_activity.len()
            || r.total_records > 10_000
        {
            return Err(INVALID);
        }
        for member in page.users_aggregate_activity {
            let email = UserEmail::parse(&member.user_email_address).map_err(|_| INVALID)?;
            if !gong_id(&member.user_id)
                || roster.get(&email).is_some_and(|&id| id != member.user_id)
            {
                return Err("inconsistent Gong user identity");
            }
            let usage = Usage {
                email: Some(email),
                last: last_use(&member.user_aggregate_activity, first, as_of)?,
                protected: false,
            };
            if users.insert(member.user_id, usage).is_some() {
                return Err(INVALID);
            }
        }
        number += 1;
        if users.len() > r.total_records
            || r.cursor.as_deref() == Some("")
            || (users.len() < r.total_records) != r.cursor.is_some()
        {
            return Err(INVALID);
        }
        Ok(r.cursor)
    })?;
    if !roster.values().any(|&id| users.contains_key(id)) {
        return Err("no Gong users matched the roster; verify company and assignment IDs");
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{evidence::Policy, usage::Adapter};
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::Value;

    fn daily(offset: &str) -> Vec<Value> {
        let mut date = jiff::civil::date(2026, 1, 1);
        (0..120).map(|_| {
            let next = date.tomorrow().unwrap();
            let day = json!({
                "fromDate":format!("{date}T00:00:00{offset}"), "toDate":format!("{next}T00:00:00{offset}"),
                "callsAsHost":0, "callsGaveFeedback":0, "callsRequestedFeedback":0,
                "ownCallsListenedTo":0, "othersCallsListenedTo":0, "callsSharedInternally":0,
                "callsSharedExternally":0, "callsScorecardsFilled":0, "callsAttended":0,
                "callsCommentsGiven":0, "callsMarkedAsFeedbackGiven":0, "callsCommentsReceived":3
            });
            date = next;
            day
        }).collect()
    }

    #[test]
    fn daily_buckets_cover_utc_window_and_never_infer_an_action_from_received_feedback() {
        let last = |days: &[Value]| {
            let parsed: Vec<Day> = serde_json::from_value(json!(days)).unwrap();
            last_use(
                &parsed,
                jiff::civil::date(2026, 1, 1),
                jiff::civil::date(2026, 4, 30),
            )
        };
        let mut days = daily("-08:00");
        assert_eq!(last(&days), Ok(None));
        days[0]["callsAsHost"] = json!(1);
        assert_eq!(last(&days), Ok(Some(jiff::civil::date(2026, 1, 2))));
        days[119]["callsGaveFeedback"] = json!(1);
        assert_eq!(last(&days), Ok(None));
        assert!(last(&daily("+01:00")).is_err());
        assert!(last(&days[..119]).is_err());
        days.swap(4, 5);
        assert!(last(&days).is_err());
    }

    #[test]
    fn foundation_checks_the_full_roster_before_reading_call_activity() {
        use crate::apps::{collector::Scope, evidence::Classification, find};
        let mut policy = find("gong")
            .unwrap()
            .recommended_policy_for("foundation")
            .unwrap();
        policy.coverage_days = Some(120);
        let adapter = Adapter::for_policy("gong", "us-12345", &policy).unwrap();
        let roster = "account,user_id,email,license,protected,assigned_on,last_active,snapshot_date,product_scope,member_status,member_role,integration_owner,application_seat,active_seats,purchased_seats,collaborators,team_members,activity_through\n\
            us-12345,22,jo@example.com,seat,false,2025-01-01,2025-12-01,2026-04-30,foundation,active,user,false,false,1,2,1,2,2026-04-30\n";
        let date = jiff::civil::date(2026, 4, 30);
        let mut days = daily("Z");
        days[110]["othersCallsListenedTo"] = json!(1);
        let page = json!({
            "records":{"currentPageSize":1,"currentPageNumber":0,"totalRecords":1},
            "usersAggregateActivity":[{"userId":"22","userEmailAddress":"jo@example.com","userAggregateActivity":days}]
        });
        let requests = Requests::default();
        let client = agent(
            "us-12345.api.gong.io",
            "Bearer sample",
            [response(200, page)],
            &requests,
        );
        let fetch = |csv: &str| adapter.enrich(&client, "sample", &policy, csv.as_bytes(), date);
        assert!(fetch(&roster.replace(",1,2,1,2,", ",2,2,1,3,")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        let csv = fetch(roster).unwrap();
        let scope = Scope {
            application: "gong",
            workspace: "sales",
            account: Some("us-12345"),
        };
        let rows = scope.evaluate(&csv[..], &policy, date, None).unwrap();
        assert_eq!(rows[0].classification, Classification::Retained);
    }

    #[test]
    fn stats_read_checks_identity_and_paging_without_sending_the_roster() {
        let policy = Policy {
            signals: vec!["last_gong_activity".into(), "last_active".into()],
            ..Policy::default()
        };
        for bad in ["us-", "us-west", "us-1.api.gong.io", "us-1/2", "1"] {
            assert!(Adapter::for_policy("gong", bad, &policy).is_err());
        }
        let adapter = Adapter::for_policy("gong", "us-12345", &policy).unwrap();
        let input = "account,user_id,email,license,protected,assigned_on,last_active\n\
            us-12345,99999999999999999999,jo@example.com,paid,false,2025-01-01,2025-12-01\n\
            us-12345,22,lee@example.com,paid,true,2025-01-01,2025-10-01\n\
            us-12345,33,kim@example.com,paid,false,2025-01-01,2025-10-01\n";
        let mut days = daily("Z");
        days[8]["othersCallsListenedTo"] = json!(1);
        let page = |number, id: &str, email: &str| {
            let mut records =
                json!({"currentPageSize":1,"currentPageNumber":number,"totalRecords":2});
            if number == 0 {
                records["cursor"] = json!("next");
            }
            json!({"records":records,"usersAggregateActivity":[{
                "userId":id, "userEmailAddress":email, "userAggregateActivity":days
            }]})
        };
        let first = page(0, "99999999999999999999", "jo@example.com");
        let second = page(1, "22", "lee@example.com");
        let mut incomplete = first.clone();
        incomplete["records"]
            .as_object_mut()
            .unwrap()
            .remove("cursor");
        let mut missing_count = first.clone();
        missing_count["usersAggregateActivity"][0]["userAggregateActivity"][8]
            .as_object_mut()
            .unwrap()
            .remove("othersCallsListenedTo");
        let requests = Requests::default();
        let client = agent(
            "us-12345.api.gong.io",
            "Bearer sample",
            [
                response(404, json!({})),
                response(429, json!({})),
                response(200, incomplete),
                response(200, missing_count),
                response(200, page(0, "44", "jo@example.com")),
                response(200, first.clone()),
                response(200, first.clone()),
                response(200, first.clone()),
                response(200, page(1, "22", "other@example.com")),
                response(200, first),
                response(200, second),
            ],
            &requests,
        );
        let date = jiff::civil::date(2026, 4, 30);
        let fetch =
            |input: &str| adapter.enrich(&client, "sample", &policy, input.as_bytes(), date);
        assert!(fetch(&input.replace("us-12345", "us-12346")).is_err());
        assert!(fetch(&input.replace(",22,", ",022,")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        for _ in 0..7 {
            assert!(fetch(input).is_err());
        }
        let output = String::from_utf8(fetch(input).unwrap()).unwrap();
        let rows: Vec<_> = output.lines().skip(1).collect();
        assert!(rows[0].ends_with(",gong,2026-04-30,2026-01-09"));
        assert!(rows[1].contains(",paid,true,"));
        assert!(rows[2].ends_with(",gong,2026-04-30,"));
        let scope = crate::apps::collector::Scope {
            application: "gong",
            workspace: "sales",
            account: Some("us-12345"),
        };
        let audit = |day: &str| {
            scope.evaluate(
                output.replace("2026-01-09", day).as_bytes(),
                &policy,
                date,
                None,
            )
        };
        assert!(audit("2026-01-01").is_ok());
        assert!(audit("2025-12-31").is_err());
        let requests = requests.lock().unwrap();
        for (i, r) in requests.iter().enumerate() {
            assert_eq!(r.method(), "POST");
            assert_eq!(
                r.uri().path_and_query().unwrap().as_str(),
                "/v2/stats/activity/aggregate-by-period"
            );
            let mut expected = json!({"aggregationPeriod":"DAY","filter":{"fromDate":"2026-01-01","toDate":"2026-05-01"}});
            if matches!(i, 6 | 8 | 10) {
                expected["cursor"] = json!("next");
            }
            assert_eq!(serde_json::from_str::<Value>(r.body()).unwrap(), expected);
        }
    }
}
