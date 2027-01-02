//! Production My Domain only. A query locator is a path segment, never a new origin.

use serde::{Deserialize, de::DeserializeOwned};
use std::collections::BTreeMap;

use super::{
    Agent, HeaderValue, INVALID, Result, Roster, TRANSPORT, Usage, Users, column, evidence, http,
    pages, successful,
};
use crate::UserEmail;
use crate::apps::{reports::salesforce, usage::SalesforceDomain};

const QUERY: &str = "/services/data/v63.0/query";
const ORGANIZATION: &str = "SELECT Id, IsSandbox FROM Organization";
const LICENSES: &str = "SELECT Id, Status, UsedLicenses FROM UserLicense";
const USERS: &str = "SELECT Id, Email, IsActive, HasUserVerifiedEmail, Profile.UserLicenseId, Profile.UserLicense.Status, LastLoginDate FROM User WHERE IsActive = true";
const COUNTS: &str = "reconcile Salesforce UserLicense counts with every active user";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    total_size: usize,
    done: bool,
    #[serde(default, deserialize_with = "http::present")]
    next_records_url: Option<String>,
    records: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Organization {
    id: String,
    is_sandbox: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct License {
    id: String,
    status: String,
    used_licenses: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct User {
    id: String,
    email: String,
    is_active: bool,
    has_user_verified_email: bool,
    profile: Profile,
    #[serde(deserialize_with = "Option::deserialize")]
    last_login_date: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Profile {
    user_license_id: String,
    user_license: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    status: String,
}

struct Client<'a> {
    agent: &'a Agent,
    auth: &'a HeaderValue,
    endpoint: String,
    remaining: usize,
}

impl Client<'_> {
    fn query<T: DeserializeOwned>(
        &mut self,
        statement: &'static str,
        limit: usize,
        mut accept: impl FnMut(T) -> Result<()>,
    ) -> Result<()> {
        let mut total = None;
        let mut count = 0;
        pages(|cursor| {
            let request = match cursor {
                None => self.agent.get(&self.endpoint).query("q", statement),
                Some(locator) => self.agent.get(format!("{}/{locator}", self.endpoint)),
            };
            let response = request
                .header("Authorization", self.auth.clone())
                .header("Accept", "application/json")
                .header("Cache-Control", "no-store")
                .call()
                .map_err(|_| TRANSPORT)?;
            let bytes = http::json_bytes(successful(response)?).map_err(|_| INVALID)?;
            self.remaining = self.remaining.checked_sub(bytes.len()).ok_or(INVALID)?;
            let page: Page<T> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
            count += page.records.len();
            if page.records.is_empty()
                || page.total_size > limit
                || total
                    .replace(page.total_size)
                    .is_some_and(|n| n != page.total_size)
                || count > page.total_size
                || page.done != (count == page.total_size)
                || page.done == page.next_records_url.is_some()
            {
                return Err(INVALID);
            }
            for record in page.records {
                accept(record)?;
            }
            let Some(path) = page.next_records_url else {
                return Ok(None);
            };
            let locator = path
                .strip_prefix(QUERY)
                .and_then(|s| s.strip_prefix('/'))
                .ok_or(INVALID)?;
            if locator.is_empty()
                || !locator
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(INVALID);
            }
            Ok(Some(locator.to_owned()))
        })
    }

    fn licenses(&mut self, expected: &BTreeMap<&str, usize>) -> Result<BTreeMap<String, String>> {
        let mut statuses = BTreeMap::new();
        let mut remaining = expected.clone();
        self.query(LICENSES, 10_000, |license: License| {
            let count = remaining.remove(license.id.as_str()).unwrap_or(0);
            if !salesforce::record_id(&license.id)
                || license.used_licenses != count
                || !(license.status == "Active" || (count == 0 && license.status == "Disabled"))
                || statuses.insert(license.id, license.status).is_some()
            {
                return Err(COUNTS);
            }
            Ok(())
        })?;
        if !remaining.is_empty() {
            return Err(COUNTS);
        }
        Ok(statuses)
    }
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    domain: &SalesforceDomain,
    account: &str,
    roster: &Roster<'_>,
) -> Result<Users> {
    let license = column(&roster.headers, "salesforce_license_id")?;
    let mut counts = BTreeMap::new();
    let mut expected = BTreeMap::new();
    for row in &roster.records {
        *counts.entry(&row[license]).or_default() += 1;
        expected.insert(&row[roster.id], row);
    }
    let mut client = Client {
        agent,
        auth,
        endpoint: format!("https://{}{QUERY}", domain.host()),
        remaining: 128 * 1024 * 1024,
    };
    client.query(ORGANIZATION, 1, |org: Organization| {
        if org.is_sandbox || org.id != account {
            return Err("Salesforce production organization does not match the profile");
        }
        Ok(())
    })?;
    let before = client.licenses(&counts)?;
    let mut users = Users::new();
    client.query(USERS, expected.len(), |user: User| {
        let row = expected.remove(user.id.as_str()).ok_or(INVALID)?;
        let email = UserEmail::parse(&user.email).map_err(|_| INVALID)?;
        if !user.is_active
            || user.profile.user_license.status != "Active"
            || user.profile.user_license_id != row[license]
            || roster.ids.get(&user.id) != Some(&email)
        {
            return Err("Salesforce active users or base licenses do not match the trusted roster");
        }
        let last = user
            .last_login_date
            .as_deref()
            .filter(|_| user.has_user_verified_email)
            .and_then(|value| {
                let assigned = evidence::date(&row[roster.assigned], roster.as_of);
                salesforce::last_login(value, assigned, roster.as_of)
            });
        users.insert(
            user.id,
            Usage {
                email: Some(email),
                last,
                protected: false,
            },
        );
        Ok(())
    })?;
    if !expected.is_empty() || client.licenses(&counts)? != before {
        return Err(COUNTS);
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{Profile as Subscription, evidence::Outcome, usage::Adapter};
    use crate::figma::mock::{Requests, agent, response};
    use jiff::civil::{Date, date};
    use serde_json::{Value, json};

    const ORG: &str = "00D000000000001EAA";
    const DAY: Date = date(2026, 12, 20);
    const ROSTER: &str = "account,user_id,salesforce_license_id,email,license,protected,assigned_on,last_active\n\
        00D000000000001EAA,005000000000001AAA,100000000000001AAA,lee@example.com,salesforce,false,2025-01-01,2026-01-10\n\
        00D000000000001EAA,00500000000000BAAQ,100000000000001AAA,jo@example.com,salesforce,false,2025-01-01,2026-12-19\n";
    const REPORT: &str = "Id,Email,IsActive,HasUserVerifiedEmail,Profile.UserLicenseId,Profile.UserLicense.Status,LastLoginDate\n\
        005000000000001AAA,lee@example.com,true,true,100000000000001AAA,Active,2026-04-02T01:00:00Z\n\
        00500000000000BAAQ,jo@example.com,true,true,100000000000001AAA,Active,2026-04-01T01:00:00Z\n";

    fn subscription() -> Subscription {
        Subscription::parse(
            "crm",
            "version=1\napplication='salesforce'\nworkspace='not-a-host'\naccount='00D000000000001EAA'\n\
             salesforce_domain='example-crm'\n[policy]\nplan='enterprise'\ncoverage_days=90\n\
             signals=['last_login','last_active']\nlicenses.salesforce.inactive='review'",
        ).unwrap()
    }

    fn replies() -> [Value; 5] {
        let organization =
            json!({"totalSize":1,"done":true,"records":[{"Id":ORG,"IsSandbox":false}]});
        let licenses = json!({"totalSize":2,"done":true,"records":[
            {"Id":"100000000000001AAA","Status":"Active","UsedLicenses":2},
            {"Id":"100000000000002AAA","Status":"Disabled","UsedLicenses":0}
        ]});
        let user = |id, email, login| {
            json!({
                "Id":id,"Email":email,"IsActive":true,"HasUserVerifiedEmail":true,
                "Profile":{"UserLicenseId":"100000000000001AAA","UserLicense":{"Status":"Active"}},
                "LastLoginDate":login,"attributes":{"url":"private"}
            })
        };
        let first = json!({"totalSize":2,"done":false,"nextRecordsUrl":"/services/data/v63.0/query/01gEXAMPLE-1",
            "records":[user("00500000000000BAAQ","JO@example.com","2026-04-01T01:00:00Z")]});
        let second = json!({"totalSize":2,"done":true,
            "records":[user("005000000000001AAA","lee@example.com","2026-04-02T01:00:00.000+0000")]});
        [organization, licenses.clone(), first, second, licenses]
    }

    fn run(
        requests: &Requests,
        replies: [Value; 5],
        roster: &str,
        reference: Option<&str>,
    ) -> Result<Vec<u8>> {
        let profile = subscription();
        let policy = profile.policy.as_ref().unwrap();
        let reader = Adapter::for_policy("salesforce", ORG, policy)?;
        let mut prepared = reader.prepare(&profile.workspace, policy, roster.as_bytes(), DAY)?;
        if let Some(csv) = reference {
            prepared.require_report(&profile, csv.as_bytes(), 90)?;
        }
        let client = agent(
            "example-crm.my.salesforce.com",
            "Bearer sample",
            replies.map(|v| response(200, v)),
            requests,
        );
        prepared.enrich_from(&client, "sample", profile.salesforce_domain.as_ref())
    }

    #[test]
    fn reads_only_fixed_queries_and_agrees_with_the_original_soql_export() {
        let requests = Requests::default();
        let csv = run(&requests, replies(), ROSTER, Some(REPORT)).unwrap();
        let text = std::str::from_utf8(&csv).unwrap();
        assert!(!text.contains("private") && !text.contains("example-crm"));
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .ends_with(",salesforce,2026-12-20,2026-04-02")
        );
        let profile = subscription();
        assert!(
            profile
                .compare_reader(ROSTER.as_bytes(), REPORT.as_bytes(), &csv, DAY, Some(90))
                .unwrap()
                .matches()
        );
        let result = profile
            .scope()
            .evaluate(csv.as_slice(), profile.policy.as_ref().unwrap(), DAY, None)
            .unwrap();
        assert_eq!(result[0].outcome, Outcome::Review);
        assert_eq!(result[1].outcome, Outcome::Keep);
        let captured = requests.lock().unwrap();
        assert_eq!(captured.len(), 5);
        for (request, query) in captured.iter().zip([
            Some(ORGANIZATION),
            Some(LICENSES),
            Some(USERS),
            None,
            Some(LICENSES),
        ]) {
            assert_eq!(request.method(), "GET");
            assert!(request.body().is_empty());
            if let Some(query) = query {
                assert_eq!(request.uri().path(), "/services/data/v63.0/query");
                let params = request
                    .uri()
                    .query()
                    .unwrap()
                    .replace("%20", " ")
                    .replace('+', " ")
                    .replace("%2C", ",")
                    .replace("%3D", "=");
                assert_eq!(params, format!("q={query}"));
            } else {
                assert_eq!(
                    request.uri().path(),
                    "/services/data/v63.0/query/01gEXAMPLE-1"
                );
                assert!(request.uri().query().is_none());
            }
        }
        let different = REPORT.replace("2026-04-02", "2026-04-03");
        assert!(
            run(&Requests::default(), replies(), ROSTER, Some(&different))
                .unwrap_err()
                .contains("disagree")
        );
    }

    #[test]
    fn refuses_incomplete_coverage_drift_and_foreign_pagination() {
        for (page, field, value) in [
            (0, "/records/0/Id", json!("00D000000000002EAA")),
            (0, "/records/0/IsSandbox", json!(true)),
            (0, "/totalSize", json!(2)),
            (1, "/records/0/UsedLicenses", json!(1)),
            (1, "/records/1/UsedLicenses", json!(1)),
            (1, "/records/1/Id", json!("100000000000001AAA")),
            (2, "/done", json!(true)),
            (2, "/records", json!([])),
            (2, "/nextRecordsUrl", Value::Null),
            (
                2,
                "/nextRecordsUrl",
                json!("https://example.com/services/data/v63.0/query/other"),
            ),
            (
                2,
                "/nextRecordsUrl",
                json!("/services/data/v63.0/query/../other"),
            ),
            (2, "/nextRecordsUrl", json!("/services/data/v63.0/query/")),
            (
                2,
                "/nextRecordsUrl",
                json!("/services/data/v63.0/query/other?secret"),
            ),
            (
                2,
                "/nextRecordsUrl",
                json!("/services/data/v64.0/query/other"),
            ),
            (2, "/records/0/Email", json!("private@example.com")),
            (2, "/records/0/Profile", Value::Null),
            (
                2,
                "/records/0/Profile/UserLicense/Status",
                json!("Disabled"),
            ),
            (
                2,
                "/records/0/Profile/UserLicenseId",
                json!("100000000000002AAA"),
            ),
            (2, "/records/0/IsActive", json!(false)),
            (2, "/records/0/Id", json!("005000000000002AAA")),
            (3, "/records/0/Id", json!("00500000000000BAAQ")),
            (3, "/totalSize", json!(3)),
            (3, "/done", json!(false)),
            (4, "/records/0/UsedLicenses", json!(3)),
            (4, "/records/1/Status", json!("Active")),
        ] {
            let mut data = replies();
            *data[page].pointer_mut(field).unwrap() = value;
            let requests = Requests::default();
            let err = run(&requests, data, ROSTER, None).unwrap_err();
            assert!(!err.contains('@') && !err.contains("private") && !err.contains("secret"));
            assert_eq!(requests.lock().unwrap().len(), page + 1, "{field}");
        }
        for field in ["nextRecordsUrl", "records", "done", "totalSize"] {
            let mut data = replies();
            data[2].as_object_mut().unwrap().remove(field);
            assert!(run(&Requests::default(), data, ROSTER, None).is_err());
        }
        let mut data = replies();
        data[3]["records"][0]
            .as_object_mut()
            .unwrap()
            .remove("LastLoginDate");
        assert!(run(&Requests::default(), data, ROSTER, None).is_err());
    }

    #[test]
    fn stops_at_a_repeated_locator_or_redirect_without_changing_origin() {
        let page = json!({"totalSize":3,"done":false,"nextRecordsUrl":"/services/data/v63.0/query/01gEXAMPLE-1",
            "records":[{"Id":"100000000000001AAA","Status":"Active","UsedLicenses":2}]});
        for responses in [
            vec![response(200, page.clone()), response(200, page.clone())],
            vec![response(302, json!({"private":"example"}))],
        ] {
            let requests = Requests::default();
            let expected = responses.len();
            let agent = agent(
                "example-crm.my.salesforce.com",
                "Bearer sample",
                responses,
                &requests,
            );
            let auth = http::authorization("Bearer", "sample").unwrap();
            let mut client = Client {
                agent: &agent,
                auth: &auth,
                endpoint: format!("https://example-crm.my.salesforce.com{QUERY}"),
                remaining: 1024,
            };
            assert!(client.query(LICENSES, 3, |_: License| Ok(())).is_err());
            assert_eq!(requests.lock().unwrap().len(), expected);
        }
    }

    #[test]
    fn unusable_sign_ins_stay_unknown_and_protections_survive() {
        for (field, value) in [
            ("HasUserVerifiedEmail", json!(false)),
            ("LastLoginDate", Value::Null),
            ("LastLoginDate", json!("invalid")),
            ("LastLoginDate", json!("2024-12-31T23:59:59Z")),
            ("LastLoginDate", json!("2026-12-21T00:00:00Z")),
            ("LastLoginDate", json!("2026-04-01T01:00:00-01:00")),
        ] {
            let mut data = replies();
            data[3]["records"][0][field] = value;
            let roster = ROSTER.replacen(",false,", ",true,", 1);
            let csv = run(&Requests::default(), data, &roster, None).unwrap();
            let text = std::str::from_utf8(&csv).unwrap();
            assert!(
                text.lines()
                    .nth(1)
                    .unwrap()
                    .ends_with(",true,2025-01-01,2026-01-10,salesforce,2026-12-20,")
            );
        }
    }
}
