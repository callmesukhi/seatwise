//! Optional activity readers enrich a trusted local roster; they never infer licenses.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use ureq::{
    Agent, Body,
    http::{HeaderValue, Response},
};

use super::evidence::{self, Policy};
use super::reports::column;
use crate::config::ObjectId;
use crate::{UserEmail, http};

mod gong;
mod miro;
mod monday;
pub(super) mod zoom;

#[derive(Clone, Copy)]
pub(super) struct ActivityInterval {
    pub signal: &'static str,
    pub interval_days: u32,
    pub period_days: u32,
}

impl ActivityInterval {
    pub(super) fn start(self, end: Date) -> Option<Date> {
        end.checked_sub(jiff::Span::new().days(self.interval_days - 1))
            .ok()
    }

    pub(super) fn check_dates(
        self,
        as_of: Date,
        assigned: Option<Date>,
        signals: &[evidence::Observation],
    ) -> Result<()> {
        for signal in signals {
            let Some(day) = signal.last else { continue };
            if signal.column == self.signal {
                if !crate::audit::recent(day, as_of, self.period_days)
                    || (as_of - day).get_days() % self.interval_days as i32 != 0
                    || assigned.is_none_or(|start| self.start(day).is_none_or(|d| d < start))
                {
                    return Err("activity requires a complete reporting interval after assignment");
                }
            } else if assigned.is_some_and(|start| day < start) {
                return Err("roster activity predates assignment; leave uncertain dates blank");
            }
        }
        Ok(())
    }
}

impl super::collector::Scope<'_> {
    pub(super) fn activity_interval(&self, policy: &Policy) -> Option<ActivityInterval> {
        (self.application == "zoom" && policy.columns().any(|s| s == zoom::HOSTS.signal))
            .then_some(zoom::HOSTS)
    }
}

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "incomplete or inconsistent application response";
const TRANSPORT: &str = "activity request failed; check connectivity and TLS";

pub(crate) enum Adapter<'a> {
    Google(&'a str),
    Slack(&'a str),
    Copilot(&'a str),
    MicrosoftCopilot(&'a str),
    Gitlab(&'a str),
    Gong(&'a str),
    Miro(&'a str),
    Monday(&'a str),
    Zoom(&'a str),
}

#[derive(Default)]
struct Usage {
    email: Option<UserEmail>,
    last: Option<Date>,
    protected: bool,
}

type Users = BTreeMap<String, Usage>;

/// The exact roster checked offline, retained until the explicit read.
pub(crate) struct Roster<'a> {
    adapter: &'a Adapter<'a>,
    as_of: Date,
    headers: csv::StringRecord,
    records: Vec<csv::StringRecord>,
    ids: BTreeMap<String, UserEmail>,
    id: usize,
    protected: usize,
    license: usize,
    assigned: usize,
    pub(crate) missing_activity: usize,
}

fn successful(response: Response<Body>) -> Result<Response<Body>> {
    match response.status().as_u16() {
        200 => Ok(response),
        401 | 403 => Err("activity access denied; check token, plan and permissions"),
        429 => Err("activity service rate limit reached; retry later"),
        _ => Err("activity service did not return a successful response"),
    }
}

fn read<T: serde::de::DeserializeOwned>(response: Response<Body>) -> Result<T> {
    http::read_json(successful(response)?).map_err(|_| INVALID)
}

pub(super) fn utc(t: Timestamp, today: Date) -> Result<Option<Date>> {
    let date = TimeZone::UTC.to_datetime(t).date();
    if date > today {
        return Err("activity occurs after the inventory date");
    }
    Ok((date > jiff::civil::date(1970, 1, 1)).then_some(date))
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
        archived: bool,
    }
    let mut users = Users::new();
    pages(|token| {
        let fields = "nextPageToken,users(id,customerId,primaryEmail,lastLoginTime,isAdmin,isDelegatedAdmin,suspended,archived)";
        let mut req = agent
            .get("https://admin.googleapis.com/admin/directory/v1/users")
            .header("Authorization", auth.clone())
            .query("customer", account)
            .query("maxResults", "500")
            .query("fields", fields);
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
        enterprise_id: Option<String>,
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
    if identity.enterprise_id.is_some() {
        return Err("Slack Enterprise workspaces require a mapped CSV");
    }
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

pub(super) const COPILOT_RETENTION: u32 = 90;

pub(super) fn github_org(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

fn copilot(agent: &Agent, auth: &HeaderValue, org: &str, today: Date) -> Result<Users> {
    #[derive(Deserialize)]
    struct Page {
        total_seats: usize,
        seats: Vec<Seat>,
    }
    #[derive(Deserialize)]
    struct Seat {
        assignee: Assignee,
        last_activity_at: Option<String>,
        pending_cancellation_date: Option<String>,
    }
    #[derive(Deserialize)]
    struct Assignee {
        id: u64,
    }
    let mut users = Users::new();
    let mut total = None;
    let url = format!("https://api.github.com/orgs/{org}/copilot/billing/seats");
    for number in 1..=100 {
        let page: Page = read(
            agent
                .get(&url)
                .header("Authorization", auth.clone())
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "seatwise")
                .header("X-GitHub-Api-Version", "2026-03-10")
                .query("per_page", "100")
                .query("page", number.to_string())
                .call()
                .map_err(|_| TRANSPORT)?,
        )?;
        if total
            .replace(page.total_seats)
            .is_some_and(|n| n != page.total_seats)
            || page.seats.len() != page.total_seats.saturating_sub(users.len()).min(100)
        {
            return Err(INVALID);
        }
        for seat in page.seats {
            let usage = Usage {
                last: match seat.last_activity_at {
                    Some(t) => utc(t.parse().map_err(|_| INVALID)?, today)?
                        .filter(|&day| crate::audit::recent(day, today, COPILOT_RETENTION)),
                    None => None,
                },
                protected: seat.pending_cancellation_date.is_some(),
                email: None,
            };
            if seat.assignee.id == 0 || users.insert(seat.assignee.id.to_string(), usage).is_some()
            {
                return Err(INVALID);
            }
        }
        if users.len() == page.total_seats {
            return Ok(users);
        }
    }
    Err("Copilot pagination limit exceeded; no partial output")
}

pub(super) fn numeric_id(id: &str) -> bool {
    id.parse::<u64>()
        .is_ok_and(|n| n != 0 && n.to_string() == id)
}

fn gitlab(
    agent: &Agent,
    auth: &HeaderValue,
    group: &str,
    today: Date,
    expected: usize,
) -> Result<Users> {
    #[derive(Deserialize)]
    struct Member {
        id: u64,
        email: Option<String>,
        state: String,
        membership_type: String,
        removable: bool,
        last_activity_on: Option<String>,
        last_login_at: Option<String>,
    }
    if !(1..=10_000).contains(&expected) {
        return Err("expected 1-10000 billed GitLab users; otherwise use a mapped CSV");
    }
    let mut users = Users::new();
    let url = format!("https://gitlab.com/api/v4/groups/{group}/billable_members");
    let pages = expected.div_ceil(100);
    for page in 1..=pages {
        let response = successful(
            agent
                .get(&url)
                .header("Authorization", auth.clone())
                .query("per_page", "100")
                .query("page", page.to_string())
                .call()
                .map_err(|_| TRANSPORT)?,
        )?;
        // Do not follow remote URLs. Require the server's counts and page sequence
        // to corroborate the independently supplied billing roster on every page.
        let header = |name: &str| {
            let mut values = response.headers().get_all(name).iter();
            let value = values
                .next()
                .ok_or(INVALID)?
                .to_str()
                .map_err(|_| INVALID)?;
            if values.next().is_some() {
                return Err(INVALID);
            }
            Ok(value)
        };
        let next = if page < pages {
            (page + 1).to_string()
        } else {
            String::new()
        };
        if header("x-total")? != expected.to_string()
            || header("x-page")? != page.to_string()
            || header("x-next-page")? != next
        {
            return Err("GitLab billing roster or pagination mismatch");
        }
        let members: Vec<Member> = http::read_json(response).map_err(|_| INVALID)?;
        if members.len() != (expected - users.len()).min(100) {
            return Err(INVALID);
        }
        for member in members {
            let activity = member
                .last_activity_on
                .as_deref()
                .and_then(|date| evidence::date(date, today));
            let login = member
                .last_login_at
                .map(|t| utc(t.parse().map_err(|_| INVALID)?, today))
                .transpose()?
                .flatten();
            let usage = Usage {
                email: member
                    .email
                    .as_deref()
                    .map(UserEmail::parse)
                    .transpose()
                    .map_err(|_| INVALID)?,
                last: activity.map(|day| login.map_or(day, |login| login.max(day))),
                protected: member.state != "active"
                    || !member.removable
                    || member.membership_type != "group_member",
            };
            if member.id == 0 || users.insert(member.id.to_string(), usage).is_some() {
                return Err(INVALID);
            }
        }
    }
    Ok(users)
}

fn microsoft_copilot(
    agent: &Agent,
    auth: &HeaderValue,
    account: &str,
    roster: &BTreeMap<String, UserEmail>,
    as_of: Date,
) -> Result<Users> {
    const BASE: &str = "https://graph.microsoft.com/v1.0";
    const USERS: &str = "https://graph.microsoft.com/v1.0/users?";
    #[derive(Deserialize)]
    struct Page<T> {
        value: Vec<T>,
        #[serde(
            rename = "@odata.nextLink",
            default,
            deserialize_with = "http::present"
        )]
        next: Option<String>,
    }
    #[derive(Deserialize)]
    struct Organization {
        id: ObjectId,
    }
    #[derive(Deserialize)]
    struct User {
        id: ObjectId,
        #[serde(rename = "userPrincipalName")]
        principal: String,
    }
    let get = |url: &str| {
        agent
            .get(url)
            .header("Authorization", auth.clone())
            .header("Cache-Control", "no-store")
            .call()
            .map_err(|_| TRANSPORT)
    };
    let orgs: Page<Organization> = read(get(&format!("{BASE}/organization?$select=id"))?)?;
    if orgs.next.is_some() || !matches!(orgs.value.as_slice(), [org] if org.id.as_str() == account)
    {
        return Err("Graph tenant does not match the configured directory");
    }
    let mut response = successful(get(&format!(
        "{BASE}/copilot/reports/getMicrosoft365CopilotUsageUserDetail(period='D180')"
    ))?)?;
    let csv = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| INVALID)?;
    let mut report = super::graph::parse("microsoft-365-copilot", &csv, as_of, 180)?;
    if report.len() != roster.len() || !roster.values().all(|email| report.contains_key(email)) {
        return Err("licensed Copilot principals do not match the trusted roster");
    }
    // The usage CSV has no immutable ID. Check each UPN independently against the directory.
    let mut users = Users::new();
    let first = format!("{USERS}$select=id,userPrincipalName&$top=999");
    pages(|cursor| {
        let page: Page<User> = read(get(cursor.unwrap_or(&first))?)?;
        for user in page.value {
            let Some(expected) = roster.get(user.id.as_str()) else {
                continue;
            };
            let email = UserEmail::parse(&user.principal).map_err(|_| INVALID)?;
            if &email != expected {
                return Err("Entra object ID and roster principal do not match");
            }
            let usage = report.remove(&email).ok_or(INVALID)?;
            users.insert(
                user.id.to_string(),
                Usage {
                    email: Some(email),
                    last: usage.dates[0],
                    protected: false,
                },
            );
        }
        if page.next.as_ref().is_some_and(|url| {
            !url.starts_with(USERS) || url.len() == USERS.len() || url.contains('#')
        }) {
            return Err(INVALID);
        }
        Ok(page.next)
    })?;
    if !report.is_empty() {
        return Err("incomplete Entra identity coverage for Copilot users");
    }
    Ok(users)
}

impl<'a> Adapter<'a> {
    pub fn for_policy(app: &str, account: &'a str, p: &Policy) -> Result<Self> {
        use super::Collection;
        let application = super::find(app).ok_or("unknown application")?;
        if application.capabilities(&p.plan).activity_api != super::Support::Conditional {
            return Err("no live reader for this application or plan; use a mapped CSV");
        }
        let adapter = match application.collection {
            Collection::Directory if account.starts_with('C') => Self::Google(account),
            Collection::AccessLogs if account.starts_with('T') => Self::Slack(account),
            Collection::GitlabMembers if numeric_id(account) => Self::Gitlab(account),
            Collection::MiroMembers if numeric_id(account) => Self::Miro(account),
            Collection::MondayUsers if numeric_id(account) => Self::Monday(account),
            Collection::ZoomHosts if numeric_id(account) => {
                zoom::validate_policy(p)?;
                Self::Zoom(account)
            }
            Collection::GongDaily => {
                if !gong::valid_account(account)
                    || p.window_for("last_gong_activity") > gong::MAX_DAYS
                {
                    return Err(
                        "use the Gong us-<digits> company API label and at most 118 inactivity days, or use mapped CSV",
                    );
                }
                Self::Gong(account)
            }
            Collection::CopilotReport => {
                if ObjectId::try_from(account.to_owned())?.as_str() != account
                    || p.window_for("last_copilot_activity") > 180
                {
                    return Err(
                        "use a lowercase Entra tenant GUID and at most 180 days for Copilot activity",
                    );
                }
                Self::MicrosoftCopilot(account)
            }
            Collection::CopilotSeats => {
                if !github_org(account) || p.window_for("last_copilot_activity") > COPILOT_RETENTION
                {
                    return Err(
                        "use a GitHub organization login and at most 90 days for Copilot activity",
                    );
                }
                Self::Copilot(account)
            }
            _ => {
                return Err(
                    "no live reader for this application, plan or account; use a mapped CSV",
                );
            }
        };
        let signal = adapter.signal();
        if !p.signals.iter().any(|s| s == signal)
            || p.signals.len() < 2
            || p.signals
                .iter()
                .any(|s| matches!(s.as_str(), "user_id" | "account"))
        {
            return Err("configure the API signal and at least one independent activity column");
        }
        Ok(adapter)
    }

    pub(crate) fn signal(&self) -> &'static str {
        match self {
            Self::Google(_) => "last_login",
            Self::Slack(_) => "last_access",
            Self::Gitlab(_) => "last_gitlab_activity",
            Self::Gong(_) => "last_gong_activity",
            Self::Miro(_) => "last_miro_activity",
            Self::Monday(_) => "last_account_day",
            Self::Zoom(_) => zoom::HOSTS.signal,
            Self::Copilot(_) | Self::MicrosoftCopilot(_) => "last_copilot_activity",
        }
    }

    pub(crate) fn event_period(&self) -> Option<u32> {
        match self {
            Self::Copilot(_) => Some(COPILOT_RETENTION),
            Self::Gong(_) => Some(gong::PERIOD),
            _ => None,
        }
    }

    fn application(&self) -> &'static str {
        match self {
            Self::Google(_) => "google-workspace",
            Self::Slack(_) => "slack",
            Self::Gitlab(_) => "gitlab",
            Self::Gong(_) => "gong",
            Self::Miro(_) => "miro",
            Self::Monday(_) => "monday",
            Self::Zoom(_) => "zoom",
            Self::Copilot(_) => "github-copilot",
            Self::MicrosoftCopilot(_) => "microsoft-365-copilot",
        }
    }

    fn columns(&self) -> [&'static str; 3] {
        ["seatwise_app", "seatwise_as_of", self.signal()]
    }

    fn check_identities(&self, rows: &[evidence::Finding]) -> Result<()> {
        let ids = super::collector::identities(rows)?;
        if matches!(
            self,
            Self::Gitlab(_)
                | Self::MicrosoftCopilot(_)
                | Self::Copilot(_)
                | Self::Miro(_)
                | Self::Monday(_)
                | Self::Zoom(_)
        ) && ids.len() != rows.len()
        {
            return Err("expected one billed assignment per user");
        }
        for &id in ids.keys() {
            let valid = match self {
                Self::MicrosoftCopilot(_) => ObjectId::try_from(id.to_owned())?.as_str() == id,
                Self::Gitlab(_) | Self::Copilot(_) | Self::Miro(_) | Self::Monday(_) => {
                    numeric_id(id)
                }
                Self::Gong(_) => gong::valid_id(id),
                Self::Zoom(_) => zoom::valid_id(id),
                Self::Slack(_) | Self::Google(_) => id.bytes().all(|b| b.is_ascii_alphanumeric()),
            };
            if !valid {
                return Err("invalid vendor user ID");
            }
        }
        if matches!(self, Self::Miro(_)) && rows.iter().any(|r| !miro::valid_license(&r.license)) {
            return Err("use exact Miro API license keys with hyphens, or use a mapped CSV");
        }
        if matches!(self, Self::Zoom(_)) && rows.iter().any(|r| r.license != "licensed") {
            return Err("Zoom host reports require one licensed assignment per paid host");
        }
        Ok(())
    }

    pub(super) fn check_join(
        &self,
        policy: &Policy,
        as_of: Date,
        headers: &csv::StringRecord,
        rows: &[evidence::Finding],
    ) -> Result<()> {
        let columns = self.columns();
        let offset = headers.len().saturating_sub(columns.len());
        if !headers.iter().skip(offset).eq(columns)
            || policy
                .signals
                .iter()
                .chain([&policy.protected])
                .any(|name| !headers.iter().any(|h| h == name))
        {
            return Err("reader columns do not match the profile; fetch again");
        }
        if self.event_period().is_some_and(|period| {
            rows.iter().any(|row| {
                row.observations.iter().any(|s| {
                    s.column == self.signal()
                        && s.last
                            .is_some_and(|d| !crate::audit::recent(d, as_of, period))
                })
            })
        }) {
            return Err("activity outside the reader's reporting period; fetch again");
        }
        if matches!(self, Self::Zoom(_)) {
            for name in policy.columns().chain([&policy.assigned]) {
                column(headers, name)?;
            }
        }
        self.check_identities(rows)
    }

    pub(crate) fn prepare(
        &self,
        workspace: &str,
        p: &Policy,
        input: &[u8],
        as_of: Date,
    ) -> Result<Roster<'_>> {
        let mut csv = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(input);
        let headers = csv.headers().map_err(|_| "invalid roster")?.clone();
        let id = column(&headers, "user_id")?;
        column(&headers, "account")?;
        let protected = column(&headers, &p.protected)?;
        let license = column(&headers, &p.license)?;
        let assigned = column(&headers, &p.assigned)?;
        let account = match self {
            Self::Google(a)
            | Self::Miro(a)
            | Self::Monday(a)
            | Self::Zoom(a)
            | Self::Gong(a)
            | Self::Slack(a)
            | Self::Copilot(a)
            | Self::MicrosoftCopilot(a)
            | Self::Gitlab(a) => *a,
        };
        if headers
            .iter()
            .any(|h| h == self.signal() || super::collector::MARKERS.contains(&h))
            || p.columns()
                .any(|h| h != self.signal() && column(&headers, h).is_err())
        {
            return Err("omit the API column and include independent signals in the input roster");
        }
        let scope = super::collector::Scope {
            application: self.application(),
            workspace,
            account: Some(account),
        };
        let original = scope.evaluate(input, p, as_of, None)?;
        let mut records = vec![];
        self.check_identities(&original)?;
        let mut ids = BTreeMap::new();
        let mut missing_activity = 0;
        for (row, person) in csv.records().zip(original) {
            let row = row.map_err(|_| "invalid roster")?;
            if person
                .observations
                .iter()
                .any(|s| s.column != self.signal() && s.recent.is_none())
            {
                missing_activity += 1;
            }
            ids.insert(person.user_id.ok_or("missing user ID")?, person.email);
            records.push(row);
        }
        Ok(Roster {
            adapter: self,
            as_of,
            headers,
            records,
            ids,
            id,
            protected,
            license,
            assigned,
            missing_activity,
        })
    }

    #[cfg(test)]
    fn enrich(
        &self,
        agent: &Agent,
        token: &str,
        p: &Policy,
        input: &[u8],
        as_of: Date,
    ) -> Result<Vec<u8>> {
        self.prepare(self.application(), p, input, as_of)?
            .enrich(agent, token)
    }
}

impl Roster<'_> {
    pub(crate) fn require_columns(&self, columns: &[&str]) -> Result<()> {
        for name in columns {
            column(&self.headers, name)
                .map_err(|_| "missing ownership columns; see `seatwise app check PROFILE`")?;
        }
        Ok(())
    }

    pub(crate) fn assignments(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn enrich(self, agent: &Agent, token: &str) -> Result<Vec<u8>> {
        let Self {
            adapter,
            as_of,
            ref headers,
            ref records,
            ref ids,
            id,
            protected,
            license,
            assigned,
            ..
        } = self;
        let auth = http::authorization("Bearer", token).ok_or("invalid application credential")?;
        let users = match adapter {
            Adapter::Google(a) => google(agent, &auth, a, as_of)?,
            Adapter::Slack(a) => slack(agent, &auth, a, as_of)?,
            Adapter::Zoom(a) => zoom::fetch(agent, &auth, a, as_of, ids)?,
            Adapter::Monday(a) => monday::fetch(agent, &auth, a, &self)?,
            Adapter::Miro(a) => {
                let roster = records
                    .iter()
                    .map(|row| (&row[id], (&row[license], &row[assigned])))
                    .collect();
                miro::fetch(agent, &auth, a, as_of, roster)?
            }
            Adapter::Gong(a) => {
                let emails = ids.iter().map(|(id, email)| (email, id.as_str())).collect();
                gong::fetch(agent, &auth, a, as_of, &emails)?
            }
            Adapter::Gitlab(a) => {
                let billed = gitlab(agent, &auth, a, as_of, ids.len())?;
                if !ids.keys().eq(billed.keys()) {
                    return Err("GitLab billable members do not match the trusted roster");
                }
                billed
            }
            Adapter::MicrosoftCopilot(a) => microsoft_copilot(agent, &auth, a, ids, as_of)?,
            Adapter::Copilot(a) => {
                let seats = copilot(agent, &auth, a, as_of)?;
                if !ids.keys().eq(seats.keys()) {
                    return Err("Copilot assignments do not match the trusted roster");
                }
                seats
            }
        };
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot encode activity CSV";
        let stamp = as_of.to_string();
        output
            .write_record(headers.iter().chain(adapter.columns()))
            .map_err(|_| failed)?;
        for row in records {
            let usage = users.get(&row[id]);
            if usage
                .and_then(|u| u.email.as_ref())
                .is_some_and(|e| ids.get(&row[id]) != Some(e))
            {
                return Err("vendor ID and email do not match");
            }
            let date = usage
                .and_then(|u| u.last)
                .filter(|&day| match adapter {
                    Adapter::Copilot(_) => {
                        evidence::date(&row[assigned], as_of).is_some_and(|start| start <= day)
                    }
                    Adapter::Zoom(_) => evidence::date(&row[assigned], as_of)
                        .is_some_and(|start| zoom::HOSTS.start(day).is_some_and(|d| d >= start)),
                    _ => true,
                })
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
                .write_record(fields.chain([adapter.application(), stamp.as_str(), date.as_str()]))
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
    fn gitlab_cross_checks_billed_ids_and_protects_indirect_members() {
        let mut policy = Policy {
            signals: vec!["last_gitlab_activity".into(), "last_active".into()],
            plan: "free".into(),
            ..Policy::default()
        };
        assert!(Adapter::for_policy("gitlab", "42", &policy).is_err());
        policy.plan = "premium".into();
        for invalid in ["0", "0042", "group", "1/2"] {
            assert!(Adapter::for_policy("gitlab", invalid, &policy).is_err());
        }
        let adapter = Adapter::for_policy("gitlab", "42", &policy).unwrap();
        let date = jiff::civil::date(2026, 12, 1);
        let mut input =
            "account,user_id,email,license,protected,assigned_on,last_active\n".to_string();
        let mut members = Vec::new();
        for id in 1..=101 {
            input.push_str(&format!(
                "42,{id},member{id}@example.com,paid,false,2025-01-01,2025-10-01\n"
            ));
            members.push(json!({
                "id":id, "state":"active", "membership_type":"group_member", "removable":true,
                "last_activity_on":"2026-01-01", "last_login_at":"2026-03-01T23:10:00-05:00"
            }));
        }
        members[0]["membership_type"] = json!("group_invite");
        members[1]["removable"] = json!(false);
        members[2]["last_activity_on"] = json!(null);
        members[3]["state"] = json!("blocked");
        let page = |number: usize, next: &str, data: serde_json::Value| {
            let mut r = response(200, data).unwrap();
            r.headers_mut().insert("x-page", number.into());
            r.headers_mut().insert("x-next-page", next.parse().unwrap());
            r.headers_mut().insert("x-total", "101".parse().unwrap());
            Ok(r)
        };
        let first = || page(1, "2", json!(&members[..100]));
        let mut wrong = members[100].clone();
        wrong["email"] = json!("mismatch@example.com");
        let requests = Requests::default();
        let client = agent(
            "gitlab.com",
            "Bearer sample",
            [
                response(429, json!({})),
                response(302, json!({})),
                response(200, json!([])),
                page(1, "3", json!(&members[..100])),
                page(1, "2", json!(&members[..99])),
                first(),
                page(2, "", json!([members[0]])),
                first(),
                page(2, "", json!([wrong])),
                first(),
                page(2, "", json!([members[100]])),
            ],
            &requests,
        );
        let fetch =
            |input: &str| adapter.enrich(&client, "sample", &policy, input.as_bytes(), date);
        assert!(fetch(&input.replace("42,1,", "41,1,")).is_err());
        assert!(fetch(&input.replace("42,1,", "42,01,")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        for _ in 0..7 {
            assert!(fetch(&input).is_err());
        }
        let output = String::from_utf8(fetch(&input).unwrap()).unwrap();
        let rows = output.lines().skip(1).collect::<Vec<_>>();
        assert_eq!(rows.len(), 101);
        for i in [0, 1, 3] {
            assert!(rows[i].contains(",paid,true,"));
        }
        assert!(rows[2].ends_with(",gitlab,2026-12-01,"));
        assert!(
            rows[100].ends_with(",paid,false,2025-01-01,2025-10-01,gitlab,2026-12-01,2026-03-02")
        );
        let requests = requests.lock().unwrap();
        assert!(requests.iter().all(|r| r.method() == "GET"
            && r.body().is_empty()
            && r.uri().path() == "/api/v4/groups/42/billable_members"
            && matches!(
                r.uri().query(),
                Some("per_page=100&page=1" | "per_page=100&page=2")
            )));
    }

    #[test]
    fn graph_copilot_requires_tenant_refresh_exact_roster_and_directory_proof() {
        let tenant = "11111111-1111-4111-8111-111111111111";
        let id = "22222222-2222-4222-8222-222222222222";
        let csv = "Report Refresh Date,Report Period,User Principal Name,Last Activity Date,Word Copilot Last Activity Date,Microsoft Teams Copilot Last Activity Date\n\
            2026-12-01,180,lee@example.com,2026-08-10,,2026-08-09\n";
        let roster = format!(
            "account,user_id,email,license,protected,assigned_on,last_active\n{tenant},{id},lee@example.com,copilot,false,2025-01-01,2026-07-10\n"
        );
        let date = "2026-12-01".parse().unwrap();
        let policy = Policy {
            signals: vec!["last_copilot_activity".into(), "last_active".into()],
            ..Policy::default()
        };
        let adapter = Adapter::for_policy("microsoft-365-copilot", tenant, &policy).unwrap();
        let requests = Requests::default();
        let report = |text: &str| {
            Ok(Response::builder()
                .status(200)
                .body(Body::builder().data(text.to_owned()))
                .unwrap())
        };
        let org = || response(200, json!({"value":[{"id": tenant}]}));
        let users = |principal: &str| {
            response(
                200,
                json!({"value":[{"id":id,"userPrincipalName":principal}]}),
            )
        };
        let client = agent(
            "graph.microsoft.com",
            "Bearer sample",
            [
                response(200, json!({"value":[{"id": id}]})),
                org(),
                response(302, json!({})),
                org(),
                report(&csv.replace("2026-12-01", "2026-11-30")),
                org(),
                report(&csv.replace("lee@", "someone@")),
                org(),
                report(csv),
                users("other@example.com"),
                org(),
                report(csv),
                response(
                    200,
                    json!({"value":[],"@odata.nextLink":"https://other.example.com/v1.0/users?next=2"}),
                ),
                org(),
                report(csv),
                response(200, json!({"value":[]})),
                org(),
                report(csv),
                response(
                    200,
                    json!({"value":[],"@odata.nextLink":"https://graph.microsoft.com/v1.0/users?$skiptoken=after"}),
                ),
                users("LEE@example.com"),
            ],
            &requests,
        );
        let fetch =
            |input: &str| adapter.enrich(&client, "sample", &policy, input.as_bytes(), date);
        assert!(fetch(&roster.replace(id, "wrong")).is_err());
        assert!(requests.lock().unwrap().is_empty());
        for _ in 0..7 {
            assert!(fetch(&roster).is_err());
        }
        let output = String::from_utf8(fetch(&roster).unwrap()).unwrap();
        assert!(output.ends_with(",microsoft-365-copilot,2026-12-01,2026-08-10\n"));
        let requests = requests.lock().unwrap();
        assert!(requests.iter().all(|r| r.method() == "GET"
            && r.body().is_empty()
            && !r.uri().to_string().contains(id)
            && !r.uri().to_string().contains("lee")));
        assert_eq!(requests[0].uri().path(), "/v1.0/organization");
        assert_eq!(
            requests[2].uri().path(),
            "/v1.0/copilot/reports/getMicrosoft365CopilotUsageUserDetail(period='D180')"
        );
        assert_eq!(
            requests.last().unwrap().uri().query(),
            Some("$skiptoken=after")
        );
    }

    #[test]
    fn copilot_requires_exact_roster_and_does_not_guess_missing_telemetry() {
        let mut policy = Policy {
            plan: "enterprise".into(),
            signals: vec!["last_copilot_activity".into(), "last_active".into()],
            days: 91,
            ..Policy::default()
        };
        assert!(Adapter::for_policy("github-copilot", "example", &policy).is_err());
        policy.days = 90;
        let reader = Adapter::for_policy("github-copilot", "example", &policy).unwrap();
        let requests = Requests::default();
        let seat = json!({"assignee":{"id":42},"last_activity_at":null});
        let activity = |time: &str| {
            response(
                200,
                json!({
                    "total_seats":1,"seats":[{"assignee":{"id":42},"last_activity_at":time}]
                }),
            )
        };
        let client = agent(
            "api.github.com",
            "Bearer sample",
            [
                response(200, json!({"total_seats":1,"seats":[seat]})),
                activity("2026-09-02T23:00:00Z"),
                activity("2026-09-03T00:00:00Z"),
                response(
                    200,
                    json!({"total_seats":1,"seats":[{"assignee":{"id":43}}]}),
                ),
                response(200, json!({"total_seats":2,"seats":[seat]})),
                response(200, json!({"total_seats":2,"seats":[seat,seat]})),
                response(403, json!({"message":"sensitive"})),
            ],
            &requests,
        );
        let input=b"account,user_id,email,license,protected,assigned_on,last_active\nexample,42,lee@example.com,paid,false,2025-01-01,2026-02-10\n";
        let fetch = || {
            reader.enrich(
                &client,
                "sample",
                &policy,
                input,
                "2026-12-01".parse().unwrap(),
            )
        };
        for _ in 0..2 {
            assert!(
                String::from_utf8(fetch().unwrap())
                    .unwrap()
                    .ends_with("github-copilot,2026-12-01,\n")
            );
        }
        let joined = String::from_utf8(fetch().unwrap()).unwrap();
        assert!(joined.ends_with("github-copilot,2026-12-01,2026-09-03\n"));
        let scope = crate::apps::collector::Scope {
            application: "github-copilot",
            workspace: "dev",
            account: Some("example"),
        };
        let audit = |csv: &str| {
            scope.evaluate(csv.as_bytes(), &policy, "2026-12-01".parse().unwrap(), None)
        };
        assert!(audit(&joined).is_ok());
        assert!(audit(&joined.replace("2026-09-03", "2026-09-02")).is_err());
        for _ in 0..4 {
            assert!(!fetch().unwrap_err().contains("sensitive"));
        }
        let captured = requests.lock().unwrap();
        assert!(captured.iter().all(
            |r| r.method() == "GET" && r.uri().path() == "/orgs/example/copilot/billing/seats"
        ));
    }

    #[test]
    fn directory_binds_identity_and_protects_admins() {
        let requests = Requests::default();
        let user = json!({"id":"42","primaryEmail":"lee@example.com","customerId":"C123","isAdmin":true,
            "isDelegatedAdmin":false,"suspended":false,"archived":false,"lastLoginTime":"2026-02-05T01:00:00+02:00"});
        let mut incomplete = user.clone();
        incomplete.as_object_mut().unwrap().remove("archived");
        let client = agent(
            "admin.googleapis.com",
            "Bearer sample",
            [
                response(200, json!({"users":[],"nextPageToken":"after"})),
                response(200, json!({"users":[user]})),
                response(200, json!({"users":[incomplete]})),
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
        assert!(
            Adapter::Google("C123")
                .enrich(
                    &client,
                    "sample",
                    &policy,
                    input,
                    "2026-12-01".parse().unwrap()
                )
                .is_err()
        );
        assert!(
            csv.contains("paid,true,2025-01-01,2026-02-10,google-workspace,2026-12-01,2026-02-04")
        );
        assert!(
            requests.lock().unwrap()[1]
                .uri()
                .query()
                .unwrap()
                .contains("pageToken=after")
        );
    }

    #[test]
    fn slack_keeps_latest_access_without_device_data_and_binds_the_export() {
        let requests = Requests::default();
        let client = agent(
            "slack.com",
            "Bearer sample",
            [
                response(200, json!({"ok":true,"team_id":"T1"})),
                response(
                    200,
                    json!({"ok":true,"logins":[{"user_id":"U1","date_last":1735689600,"ip":"192.0.2.1"}],"response_metadata":{"next_cursor":"next"}}),
                ),
                response(
                    200,
                    json!({"ok":true,"logins":[{"user_id":"U1","date_last":1704067200,"user_agent":"private"}],"response_metadata":{"next_cursor":""}}),
                ),
            ],
            &requests,
        );
        let profile: super::super::Profile = toml::from_str(
            r#"
            version=1
            application="slack"
            workspace="example"
            account="T1"
            [policy]
            plan="pro"
            signals=["last_access","last_active"]
            licenses.pro={ inactive="unassign" }
        "#,
        )
        .unwrap();
        let p = profile.policy.as_ref().unwrap();
        let input=b"account,user_id,email,license,protected,assigned_on,last_active\nT1,U1,lee@example.com,pro,false,2024-01-01,2025-01-01\nT1,U2,jo@example.com,pro,false,2024-01-01,2025-01-01\n";
        let date = jiff::civil::date(2026, 12, 1);
        let out = Adapter::for_policy("slack", "T1", p)
            .unwrap()
            .enrich(&client, "sample", p, input, date)
            .unwrap();
        let rows = profile
            .scope()
            .evaluate(out.as_slice(), p, date, None)
            .unwrap();
        assert_eq!(rows[0].last_active, Some(jiff::civil::date(2025, 1, 1)));
        assert_eq!(rows[1].outcome, evidence::Outcome::Review);
        assert!(
            profile
                .scope()
                .evaluate(out.as_slice(), p, date.yesterday().unwrap(), None)
                .is_err()
        );
        let data = String::from_utf8(out).unwrap();
        assert!(!data.contains("192.0.2.1") && !data.contains("private"));
        for edited in [
            data.replace("T1", "T2"),
            data.replace("U1", "U2"),
            data.replace("user_id", "old_id"),
            data.replace("last_active", "last_login"),
            data.replace("last_access", "old_access"),
            data.replace("protected", "unused"),
            data.replace("seatwise_as_of,last_access", "last_access,seatwise_as_of"),
        ] {
            assert!(
                profile
                    .scope()
                    .evaluate(edited.as_bytes(), p, date, None)
                    .is_err()
            );
        }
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
                response(200, json!({"ok":true,"team_id":"T1","enterprise_id":"E1"})),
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
        assert_eq!(requests.lock().unwrap().len(), 2);
        assert!(slack(&client, &auth, "T1", date).is_err());
        assert_eq!(requests.lock().unwrap().len(), 5);
    }
}
