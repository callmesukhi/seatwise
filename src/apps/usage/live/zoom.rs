//! Zoom reports host counts for a range, not timestamps or paid-feature use.

use super::super::zoom::{HOSTS, valid_id};
use super::{
    Agent, BTreeMap, BTreeSet, Date, Deserialize, HeaderValue, INVALID, Result, TRANSPORT, Usage,
    UserEmail, Users, http, pages, read,
};
use jiff::Span;

#[derive(Deserialize)]
struct Caller {
    id: String,
    account_number: u64,
    timezone: String,
    #[serde(default, deserialize_with = "http::present")]
    license_info_list: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Page {
    from: String,
    to: String,
    total_records: usize,
    next_page_token: String,
    users: Vec<Host>,
}

#[derive(Deserialize)]
struct Host {
    id: String,
    email: String,
    #[serde(rename = "type")]
    kind: u8,
    meetings: u64,
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    as_of: Date,
    roster: &BTreeMap<String, UserEmail>,
) -> Result<Users> {
    let caller: Caller = read(
        agent
            .get("https://api.zoom.us/v2/users/me")
            .header("Authorization", auth.clone())
            .call()
            .map_err(|_| TRANSPORT)?,
    )?;
    if caller.account_number.to_string() != account
        || !valid_id(&caller.id)
        || !matches!(
            caller.timezone.as_str(),
            "UTC" | "Etc/UTC" | "GMT" | "Etc/GMT"
        )
    {
        return Err("Zoom requires the matching account number and an authenticated user in UTC");
    }
    if caller.license_info_list.is_some() {
        return Err("Zoom duplicate subscription plans require a separately mapped inventory");
    }
    let mut users = Users::new();
    let emails: BTreeSet<_> = roster.values().collect();
    let mut requests = 0;
    for bucket in 0..HOSTS.period_days / HOSTS.interval_days {
        let end = as_of
            .checked_sub(Span::new().days(bucket * HOSTS.interval_days))
            .map_err(|_| INVALID)?;
        let from = HOSTS.start(end).ok_or(INVALID)?.to_string();
        let to = end.to_string();
        let mut seen = BTreeSet::new();
        for kind in ["active", "inactive"] {
            let mut total = None;
            let mut count = 0;
            pages(|cursor| {
                if requests == 100 {
                    return Err("Zoom host reports exceed 100 pages; use mapped CSV");
                }
                http::pause(requests);
                requests += 1;
                let mut req = agent
                    .get("https://api.zoom.us/v2/report/users")
                    .header("Authorization", auth.clone())
                    .query("type", kind)
                    .query("from", &from)
                    .query("to", &to)
                    .query("page_size", "100");
                if let Some(cursor) = cursor {
                    req = req.query("next_page_token", cursor);
                }
                let page: Page = read(req.call().map_err(|_| TRANSPORT)?)?;
                count += page.users.len();
                if page.from != from
                    || page.to != to
                    || total
                        .replace(page.total_records)
                        .is_some_and(|n| n != page.total_records)
                    || count > page.total_records
                    || page.users.len() > 100
                    || (page.users.is_empty() && page.total_records != 0)
                    || (count == page.total_records) != page.next_page_token.is_empty()
                {
                    return Err(INVALID);
                }
                for host in page.users {
                    if !valid_id(&host.id)
                        || !seen.insert(host.id.clone())
                        || (host.meetings > 0) != (kind == "active")
                    {
                        return Err(INVALID);
                    }
                    let email = UserEmail::parse(&host.email).map_err(|_| INVALID)?;
                    if !roster.contains_key(&host.id)
                        && !emails.contains(&email)
                        && matches!(host.kind, 1 | 4)
                    {
                        continue;
                    }
                    if host.kind != 2 || roster.get(&host.id) != Some(&email) {
                        return Err("Zoom host identity or license differs from the paid roster");
                    }
                    let protected = host.id == caller.id;
                    let user = users.entry(host.id).or_insert_with(|| Usage {
                        email: Some(email),
                        last: None,
                        protected,
                    });
                    if host.meetings > 0 && user.last.is_none() {
                        user.last = Some(end);
                    }
                }
                Ok(Some(page.next_page_token))
            })?;
        }
        if !roster.keys().all(|id| seen.contains(id)) {
            return Err("incomplete Zoom host reports; every paid user must appear in each period");
        }
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{
        collector::Scope,
        evidence::{Action, Classification, Outcome, Policy, Rule},
        find,
        usage::Adapter,
    };
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::{Value, json};

    const DATE: Date = jiff::civil::date(2026, 4, 30);
    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,last_active,last_paid_feature\n\
        12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2025-01-01,2025-12-01,2025-12-10\n\
        12345,aaaaaaaaaaaaaaaaaaaaa2,jo@example.com,licensed,false,2025-01-01,2025-12-01,2025-12-10\n\
        12345,aaaaaaaaaaaaaaaaaaaaa3,cal@example.com,licensed,false,2025-01-01,2025-12-01,2025-12-10\n\
        12345,aaaaaaaaaaaaaaaaaaaaa4,sky@example.com,licensed,false,2025-01-01,2026-04-01,2026-04-01\n\
        12345,aaaaaaaaaaaaaaaaaaaaa5,mia@example.com,licensed,false,2026-01-02,2026-01-03,2026-01-03\n\
        12345,aaaaaaaaaaaaaaaaaaaaa6,admin@example.com,licensed,false,2025-01-01,2025-12-01,2025-12-10\n";

    fn policy() -> Policy {
        let app = find("zoom").unwrap();
        let mut p = app.host_period_policy("pro").unwrap();
        p.coverage_days = Some(120);
        p
    }

    fn reports() -> Vec<Value> {
        let mut data =
            vec![json!({"id":"aaaaaaaaaaaaaaaaaaaaa6","account_number":12345,"timezone":"UTC"})];
        for (from, to, hosted) in [
            ("2026-04-07", "2026-04-30", &[1, 4][..]),
            ("2026-03-14", "2026-04-06", &[]),
            ("2026-02-18", "2026-03-13", &[]),
            ("2026-01-25", "2026-02-17", &[]),
            ("2026-01-01", "2026-01-24", &[1, 3, 5, 6]),
        ] {
            let (mut active, mut inactive) = (vec![], vec![]);
            for (i, name) in ["lee", "jo", "cal", "sky", "mia", "admin"]
                .iter()
                .enumerate()
            {
                let id = i + 1;
                let used = hosted.contains(&id);
                let list = if used { &mut active } else { &mut inactive };
                list.push(json!({"id":format!("aaaaaaaaaaaaaaaaaaaaa{id}"), "type":2,
                    "email":format!("{name}@example.com"), "meetings":u8::from(used), "dept":"private"}));
            }
            let page = |users: &[Value], total, token: &str| {
                json!({
                    "from":from, "to":to, "total_records":total, "next_page_token":token, "users":users
                })
            };
            if to == "2026-04-30" {
                data.push(page(&active[..1], 2, "more"));
                data.push(page(&active[1..], 2, ""));
            } else {
                data.push(page(&active, active.len(), ""));
            }
            data.push(page(&inactive, inactive.len(), ""));
        }
        data
    }

    fn fetch_pages(pages: Vec<Value>, requests: &Requests) -> Result<Vec<u8>> {
        let client = agent(
            "api.zoom.us",
            "Bearer sample",
            pages.into_iter().map(|p| response(200, p)),
            requests,
        );
        let p = policy();
        Adapter::for_policy("zoom", "12345", &p)?.enrich(
            &client,
            "sample",
            &p,
            ROSTER.as_bytes(),
            DATE,
        )
    }

    #[test]
    fn host_buckets_do_not_invent_dates_or_prove_paid_feature_use() {
        let requests = Requests::default();
        let csv = String::from_utf8(fetch_pages(reports(), &requests).unwrap()).unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 12);
        assert_eq!(requests[0].uri().path(), "/v2/users/me");
        assert!(
            requests[2]
                .uri()
                .query()
                .unwrap()
                .contains("next_page_token=more")
        );
        for request in &requests[1..] {
            assert_eq!(request.method(), "GET");
            assert_eq!(request.uri().path(), "/v2/report/users");
            assert!(request.body().is_empty());
            let query = request.uri().query().unwrap();
            assert!(
                !query.contains("example")
                    && !query.contains("aaaaaaaa")
                    && !query.contains("12345")
            );
        }
        assert!(
            requests[1]
                .uri()
                .query()
                .unwrap()
                .contains("type=active&from=2026-04-07&to=2026-04-30")
        );
        assert!(
            requests[11]
                .uri()
                .query()
                .unwrap()
                .contains("type=inactive&from=2026-01-01&to=2026-01-24")
        );
        assert!(!csv.contains("private") && !csv.contains("more"));
        let p = policy();
        let scope = Scope {
            application: "zoom",
            workspace: "calls",
            account: Some("12345"),
        };
        let audit = |s: &str| scope.evaluate(s.as_bytes(), &p, DATE, None);
        let rows = audit(&csv).unwrap();
        assert_eq!(rows[0].observations[1].last, Some(DATE));
        assert_eq!(rows[0].classification, Classification::Underutilized);
        assert_eq!(rows[0].outcome, Outcome::Propose(Action::Downgrade));
        assert_eq!(
            rows[2].observations[1].last,
            Some(jiff::civil::date(2026, 1, 24))
        );
        assert_eq!(rows[2].classification, Classification::Inactive);
        assert_eq!(rows[2].target.as_deref(), Some("basic"));
        for i in [1, 4] {
            assert_eq!(rows[i].observations[1].last, None);
            assert_eq!(rows[i].outcome, Outcome::Review);
        }
        assert_eq!(rows[3].outcome, Outcome::Keep);
        assert_eq!(rows[5].reason, "protected assignment");
        let profile = crate::apps::Profile::parse(
            "calls",
            "version=1\napplication='zoom'\nworkspace='calls'\naccount='12345'\n\
                [policy]\nplan='pro'\ncoverage_days=120\nsignals=['last_active','last_host_period_end']\n\
                licenses.licensed={inactive='downgrade',target='basic',premium_activity='last_paid_feature'}\n\
                licenses.basic.inactive='keep'",
        )
        .unwrap();
        let compare = |other: &str| {
            profile.compare_reader(
                ROSTER.as_bytes(),
                csv.as_bytes(),
                other.as_bytes(),
                DATE,
                None,
            )
        };
        assert!(compare(&csv).unwrap().matches());
        assert!(compare(&csv.replacen(",false,", ",true,", 1)).is_err());
        for changed in [
            csv.replace("2026-01-24", "2026-01-23"),
            csv.replace("2026-01-24", "2025-12-31"),
            csv.replace("2025-12-10", "2024-12-10"),
            csv.replace("last_paid_feature", "something_else"),
            csv.replace(",licensed,", ",basic,"),
        ] {
            assert!(audit(&changed).is_err());
            assert!(compare(&changed).is_err());
        }
    }

    #[test]
    fn workplace_checks_the_paid_roster_before_requests_and_keeps_eligibility_after_join() {
        let mut p = policy();
        p.plan = "business-workplace".into();
        let adapter = Adapter::for_policy("zoom", "12345", &p).unwrap();
        let requests = Requests::default();
        let client = agent(
            "api.zoom.us",
            "Bearer sample",
            reports().into_iter().map(|page| response(200, page)),
            &requests,
        );
        let mut roster = ROSTER.lines().next().unwrap().to_owned();
        roster.push_str(",product_scope,single_paid_plan,snapshot_date,member_status,member_role,licenses_assigned,pending_invites,activity_through,basic_ready,dependent_addons,meetings_cleared,recordings_cleared\n");
        for row in ROSTER.lines().skip(1) {
            roster.push_str(&row.replace("2025-12-01", "2026-04-29"));
            roster.push_str(",business-workplace,true,2026-04-30,active,member,6,0,2026-04-30,true,false,true,true\n");
        }
        let fetch = |s: &str| adapter.enrich(&client, "sample", &p, s.as_bytes(), DATE);
        assert!(fetch(&roster.replace("member,6", "member,7")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        let joined =
            fetch(&roster.replacen("true,false,true,true", "true,true,true,true", 1)).unwrap();
        let scope = Scope {
            application: "zoom",
            workspace: "calls",
            account: Some("12345"),
        };
        let rows = scope.evaluate(&joined[..], &p, DATE, None).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Review);
        assert!(rows[0].reason.contains("dependent Zoom licenses"));
        assert_eq!(rows[2].outcome, Outcome::Propose(Action::Downgrade));
        assert_eq!(rows[5].reason, "protected assignment");
    }

    #[test]
    fn mapped_and_collected_zoom_periods_keep_the_same_bounds_and_policy_checks() {
        let mut p = policy();
        let scope = Scope {
            application: "zoom",
            workspace: "calls",
            account: Some("12345"),
        };
        let roster = "account,user_id,email,license,protected,assigned_on\n\
            12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2026-01-01\n";
        let inventory = "account,user_id,email,license,protected,assigned_on,last_active,last_host_period_end,last_paid_feature\n\
            12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2026-01-01,2026-04-10,2026-02-17,2026-01-10\n";
        let template = scope.template(&p, roster.as_bytes(), DATE, 120).unwrap();
        let filled = String::from_utf8(template)
            .unwrap()
            .replace("licensed,,,", "licensed,2026-04-10,2026-02-17,2026-01-10");
        let collected = scope
            .import(&p, roster.as_bytes(), filled.as_bytes(), DATE, 120)
            .unwrap();
        for input in [inventory.as_bytes(), &collected] {
            let audit = |p: &Policy| scope.evaluate(input, p, DATE, None).unwrap().remove(0);
            let row = audit(&p);
            assert_eq!(row.outcome, Outcome::Review);
            assert_eq!(row.observations[1].recent, None);
            assert_eq!(
                row.observations[1].period_start,
                Some(jiff::civil::date(2026, 1, 25))
            );
            let mut aligned = policy();
            aligned.signal_days.insert(HOSTS.signal.into(), 96);
            assert_eq!(audit(&aligned).observations[1].recent, Some(true));
            aligned.signal_days.insert(HOSTS.signal.into(), 72);
            assert_eq!(audit(&aligned).observations[1].recent, Some(false));
        }
        assert!(
            Scope {
                account: None,
                ..scope
            }
            .validate_policy(&p)
            .is_err()
        );
        p.plan = "basic".into();
        assert!(scope.validate_policy(&p).is_err());
    }

    #[test]
    fn reject_inconsistent_scope_pagination_coverage_and_membership() {
        for (index, field, value) in [
            (0, "/account_number", json!(99999)),
            (0, "/timezone", json!("Europe/Paris")),
            (1, "/from", json!("2026-04-01")),
            (1, "/next_page_token", json!("")),
            (2, "/total_records", json!(1)),
            (2, "/users/0/type", json!(1)),
            (2, "/users/0/meetings", json!(0)),
            (3, "/users/0/email", json!("other@example.com")),
            (3, "/users/0/id", json!("aaaaaaaaaaaaaaaaaaaaa1")),
            (11, "/users/0/meetings", json!(1)),
        ] {
            let mut pages = reports();
            *pages[index].pointer_mut(field).unwrap() = value;
            let requests = Requests::default();
            assert!(fetch_pages(pages, &requests).is_err(), "{field}");
            assert_eq!(requests.lock().unwrap().len(), index + 1);
        }
        let mut pages = reports();
        pages[0]["license_info_list"] = json!([{}]);
        let requests = Requests::default();
        assert!(fetch_pages(pages, &requests).is_err());
        assert_eq!(requests.lock().unwrap().len(), 1);
        let mut pages = reports();
        pages[3]["users"].as_array_mut().unwrap().pop();
        pages[3]["total_records"] = json!(3);
        assert!(fetch_pages(pages, &Requests::default()).is_err());
        let mut p = policy();
        let valid = |p: &Policy| Adapter::for_policy("zoom", "12345", p).is_ok();
        p.days = 96;
        assert!(valid(&p));
        p.days = 97;
        assert!(!valid(&p));
        p.days = 90;
        p.licenses.get_mut("licensed").unwrap().premium_activity = None;
        assert!(!valid(&p));
        p.licenses.clear();
        p.licenses
            .insert("licensed".into(), Rule::new(Action::Deactivate));
        assert!(!valid(&p));
    }
}
