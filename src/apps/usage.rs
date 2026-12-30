//! Optional activity readers enrich a trusted local roster; they never infer licenses.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use ureq::{
    Agent, Body,
    http::{HeaderValue, Response},
};

use super::evidence::{self, Policy};
use crate::{UserEmail, http};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "incomplete or inconsistent application response";
const TRANSPORT: &str = "activity request failed; check connectivity and TLS";

pub(crate) enum Adapter<'a> {
    Google(&'a str),
    Slack(&'a str),
}

#[derive(Default)]
struct Usage {
    email: Option<UserEmail>,
    last: Option<Date>,
    protected: bool,
}

type Users = BTreeMap<String, Usage>;

fn read<T: serde::de::DeserializeOwned>(response: Response<Body>) -> Result<T> {
    match response.status().as_u16() {
        200 => http::read_json(response).map_err(|_| INVALID),
        401 | 403 => Err("activity access denied; check token, plan and permissions"),
        429 => Err("activity service rate limit reached; retry later"),
        _ => Err("activity service did not return a successful response"),
    }
}

fn utc(t: Timestamp, today: Date) -> Result<Option<Date>> {
    let date = TimeZone::UTC.to_datetime(t).date();
    if date > today {
        return Err("activity occurs after the inventory date");
    }
    Ok((t.as_second() > 0).then_some(date))
}

fn pages(mut visit: impl FnMut(Option<&str>) -> Result<Option<String>>) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut cursor = None::<String>;
    for _ in 0..100 {
        cursor = visit(cursor.as_deref())?;
        match &cursor {
            None => return Ok(()),
            Some(value) if value.is_empty() => return Ok(()),
            Some(value) if value.len() > 4096 || !seen.insert(value.clone()) => {
                return Err(INVALID);
            }
            _ => {}
        }
    }
    Err("activity pagination limit exceeded; no partial output")
}

fn google(agent: &Agent, auth: &HeaderValue, account: &str, today: Date) -> Result<Users> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        users: Vec<User>,
        #[serde(default, deserialize_with = "http::present")]
        next_page_token: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct User {
        id: String,
        customer_id: String,
        primary_email: String,
        last_login_time: Option<String>,
        is_admin: bool,
        is_delegated_admin: bool,
        suspended: bool,
        #[serde(default)]
        archived: bool,
    }
    let mut users = Users::new();
    pages(|token| {
        let mut req=agent.get("https://admin.googleapis.com/admin/directory/v1/users")
            .header("Authorization",auth.clone()).query("customer",account).query("maxResults","500")
            .query("fields","nextPageToken,users(id,customerId,primaryEmail,lastLoginTime,isAdmin,isDelegatedAdmin,suspended,archived)");
        if let Some(token) = token {
            req = req.query("pageToken", token);
        }
        let page: Page = read(req.call().map_err(|_| TRANSPORT)?)?;
        for user in page.users {
            if user.customer_id != account || user.id.is_empty() {
                return Err(INVALID);
            }
            let usage = Usage {
                email: Some(UserEmail::parse(&user.primary_email).map_err(|_| INVALID)?),
                last: match user.last_login_time {
                    Some(t) => utc(t.parse().map_err(|_| INVALID)?, today)?,
                    None => None,
                },
                protected: user.is_admin
                    || user.is_delegated_admin
                    || user.suspended
                    || user.archived,
            };
            if users.insert(user.id, usage).is_some() {
                return Err(INVALID);
            }
        }
        Ok(page.next_page_token)
    })?;
    Ok(users)
}

fn slack(agent: &Agent, auth: &HeaderValue, team: &str, today: Date) -> Result<Users> {
    #[derive(Deserialize)]
    struct Identity {
        ok: bool,
        team_id: String,
    }
    #[derive(Deserialize)]
    struct Page {
        ok: bool,
        logins: Vec<Access>,
        response_metadata: Metadata,
    }
    #[derive(Deserialize)]
    struct Access {
        user_id: String,
        date_last: i64,
    }
    #[derive(Deserialize)]
    struct Metadata {
        next_cursor: String,
    }
    let identity: Identity = read(
        agent
            .post("https://slack.com/api/auth.test")
            .header("Authorization", auth.clone())
            .send_empty()
            .map_err(|_| TRANSPORT)?,
    )?;
    if !identity.ok || identity.team_id != team {
        return Err("Slack token does not match this workspace");
    }
    let mut users = Users::new();
    pages(|cursor| {
        let mut req = agent
            .get("https://slack.com/api/team.accessLogs")
            .header("Authorization", auth.clone())
            .query("limit", "500")
            .query("team_id", team);
        if let Some(c) = cursor {
            req = req.query("cursor", c);
        }
        let page: Page = read(req.call().map_err(|_| TRANSPORT)?)?;
        if !page.ok {
            return Err(INVALID);
        }
        for item in page.logins {
            if item.user_id.is_empty() {
                return Err(INVALID);
            }
            let last = utc(
                Timestamp::from_second(item.date_last).map_err(|_| INVALID)?,
                today,
            )?;
            let user = users.entry(item.user_id).or_default();
            user.last = user.last.max(last);
        }
        Ok(Some(page.response_metadata.next_cursor))
    })?;
    Ok(users)
}

impl<'a> Adapter<'a> {
    pub fn for_policy(app: &str, account: &'a str, p: &Policy) -> Result<Self> {
        let adapter = match (app, p.plan.as_str()) {
            ("google-workspace", _) if account.starts_with('C') => Self::Google(account),
            ("slack", "pro" | "business-plus") if account.starts_with('T') => Self::Slack(account),
            _ => {
                return Err(
                    "no live reader for this application, plan or account; use a mapped CSV",
                );
            }
        };
        let signal = adapter.signal();
        if !p.signals.iter().any(|s| s == signal) || p.signals.len() < 2 {
            return Err("configure the API signal and at least one independent activity column");
        }
        Ok(adapter)
    }

    fn signal(&self) -> &'static str {
        match self {
            Self::Google(_) => "last_login",
            Self::Slack(_) => "last_access",
        }
    }

    pub fn enrich(
        &self,
        agent: &Agent,
        token: &str,
        p: &Policy,
        input: &[u8],
        today: Date,
    ) -> Result<Vec<u8>> {
        let original = evidence::evaluate(input, p, today)?;
        let mut csv = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(input);
        let headers = csv.headers().map_err(|_| "invalid roster")?.clone();
        let index = |column: &str| {
            headers
                .iter()
                .position(|h| h == column)
                .ok_or("missing required roster column")
        };
        let id = index("user_id")?;
        let tenant = index("account")?;
        let protected = index(&p.protected)?;
        let account = match self {
            Self::Google(a) | Self::Slack(a) => *a,
        };
        if headers.iter().any(|h| h == self.signal())
            || p.signals
                .iter()
                .any(|h| h != self.signal() && index(h).is_err())
        {
            return Err("omit the API column and include independent signals in the input roster");
        }
        let mut records = vec![];
        let mut ids = BTreeMap::new();
        let mut emails = BTreeMap::new();
        for (row, source) in csv.records().zip(&original) {
            let row = row.map_err(|_| "invalid roster")?;
            let user = &row[id];
            if &row[tenant] != account
                || user.is_empty()
                || !user.bytes().all(|b| b.is_ascii_alphanumeric())
                || ids
                    .insert(user.to_owned(), &source.email)
                    .is_some_and(|v| v != &source.email)
                || emails
                    .insert(&source.email, user.to_owned())
                    .is_some_and(|v| v != user)
            {
                return Err("missing, conflicting or out-of-scope vendor identity");
            }
            records.push(row);
        }
        let auth = http::authorization("Bearer", token).ok_or("invalid application credential")?;
        let users = match self {
            Self::Google(a) => google(agent, &auth, a, today)?,
            Self::Slack(a) => slack(agent, &auth, a, today)?,
        };
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot encode activity CSV";
        output
            .write_record(headers.iter().chain([self.signal()]))
            .map_err(|_| failed)?;
        for (row, source) in records.iter().zip(original) {
            let usage = users.get(&row[id]);
            if usage
                .and_then(|u| u.email.as_ref())
                .is_some_and(|e| e != &source.email)
            {
                return Err("vendor ID and email do not match");
            }
            let date = usage
                .and_then(|u| u.last)
                .map(|d| d.to_string())
                .unwrap_or_default();
            let fields = row.iter().enumerate().map(|(i, s)| {
                if i == protected && usage.is_some_and(|u| u.protected) {
                    "true"
                } else {
                    s
                }
            });
            output
                .write_record(fields.chain([date.as_str()]))
                .map_err(|_| failed)?;
        }
        output.into_inner().map_err(|_| failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::json;

    #[test]
    fn directory_binds_identity_and_protects_admins() {
        let requests = Requests::default();
        let user = json!({"id":"42","primaryEmail":"lee@example.com","customerId":"C123","isAdmin":true,
            "isDelegatedAdmin":false,"suspended":false,"lastLoginTime":"2026-02-05T01:00:00+02:00"});
        let client = agent(
            "admin.googleapis.com",
            "Bearer sample",
            [
                response(200, json!({"users":[],"nextPageToken":"after"})),
                response(200, json!({"users":[user]})),
            ],
            &requests,
        );
        let policy = Policy {
            signals: vec!["last_login".into(), "last_active".into()],
            ..Policy::default()
        };
        let input=b"account,user_id,email,license,protected,assigned_on,last_active\nC123,42,lee@example.com,paid,false,2025-01-01,2026-02-10\n";
        let out = Adapter::Google("C123")
            .enrich(
                &client,
                "sample",
                &policy,
                input,
                "2026-12-01".parse().unwrap(),
            )
            .unwrap();
        let csv = String::from_utf8(out).unwrap();
        assert!(csv.contains("paid,true,2025-01-01,2026-02-10,2026-02-04"));
        assert!(
            requests.lock().unwrap()[1]
                .uri()
                .query()
                .unwrap()
                .contains("pageToken=after")
        );
    }

    #[test]
    fn slack_checks_tenant_and_rejects_a_cyclic_cursor() {
        let requests = Requests::default();
        let identity = json!({"ok":true,"team_id":"T1"});
        let page = json!({"ok":true,"logins":[],"response_metadata":{"next_cursor":"again"}});
        let client = agent(
            "slack.com",
            "Bearer sample",
            [
                response(200, identity.clone()),
                response(200, identity),
                response(200, page.clone()),
                response(200, page),
            ],
            &requests,
        );
        let date = "2026-12-20".parse().unwrap();
        let auth = http::authorization("Bearer", "sample").unwrap();
        assert!(slack(&client, &auth, "T2", date).is_err());
        assert_eq!(requests.lock().unwrap().len(), 1);
        assert!(slack(&client, &auth, "T1", date).is_err());
        assert_eq!(requests.lock().unwrap().len(), 4);
    }
}
