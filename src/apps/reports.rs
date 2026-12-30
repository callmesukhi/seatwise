//! Offline vendor usage reports joined to an independent assignment roster.

use std::collections::{BTreeMap, BTreeSet};

use csv::StringRecord;
use jiff::civil::Date;
use serde::Serialize;

use super::collector::{Scope, identities};
use super::evidence::{self, Finding, Policy};
use super::{find, graph};
use crate::UserEmail;

mod atlassian;
mod chatgpt;
mod notion;

type Result<T> = std::result::Result<T, &'static str>;

const MARKERS: [&str; 4] = [
    "seatwise_app",
    "seatwise_workspace",
    "seatwise_as_of",
    "seatwise_period",
];

/// Native CSV formats, distinct from normalized external collector files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeReport {
    /// Microsoft 365, Teams or licensed Microsoft 365 Copilot usage detail.
    Graph,
    /// ChatGPT Enterprise or Edu workspace analytics user report.
    Chatgpt,
    /// Notion Enterprise Admin API user activity CSV.
    Notion,
    /// Atlassian Cloud directory export for a specific Jira or Confluence site.
    Atlassian,
}

pub(super) struct Usage {
    pub id: Option<String>,
    pub dates: Vec<Option<Date>>,
}

pub(super) fn column(headers: &StringRecord, key: &str) -> Result<usize> {
    headers
        .iter()
        .position(|h| h == key)
        .ok_or("missing required report or roster column")
}

fn report_headers<'a>(csv: &'a mut csv::Reader<&[u8]>) -> Result<&'a StringRecord> {
    let headers = csv.headers().map_err(|_| "cannot read user report")?;
    if headers.iter().any(|h| h.is_empty() || h.trim() != h)
        || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
    {
        return Err("invalid or duplicate user report headers");
    }
    Ok(headers)
}

fn user_dates(
    mut csv: csv::Reader<&[u8]>,
    id: usize,
    email: usize,
    mut activity: impl FnMut(&StringRecord) -> Result<Option<Date>>,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed user report")?;
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid report email")?;
        if !super::grants::valid_user_id(&row[id])
            || !ids.insert(row[id].to_owned())
            || users.contains_key(&principal)
        {
            return Err("missing or ambiguous report identity");
        }
        users.insert(
            principal,
            Usage {
                id: Some(row[id].to_owned()),
                dates: vec![activity(&row)?],
            },
        );
    }
    Ok(users)
}

fn validate(scope: Scope<'_>, policy: &Policy, period: u32) -> Result<NativeReport> {
    let app = find(scope.application).ok_or("unknown application")?;
    let format = app
        .capabilities(&policy.plan)
        .native_format
        .ok_or("no native activity import for this application and plan")?;
    if policy.signals != app.signals || period < format.required_days(policy) {
        return Err("use the exact catalog signals and a period covering the policy window");
    }
    match format {
        NativeReport::Graph => {
            let monthly = if app.id == "microsoft-365-copilot" {
                28
            } else {
                30
            };
            if !matches!(period, 7 | 90 | 180) && period != monthly {
                return Err("unsupported Graph report period for this application");
            }
        }
        NativeReport::Notion if !scope.account.is_some_and(notion::valid_id) || period > 365 => {
            return Err(
                "Notion requires a lowercase workspace UUID and at most 365 completed UTC days",
            );
        }
        NativeReport::Chatgpt if scope.account.is_none() => {
            return Err("configure the ChatGPT workspace account ID before import");
        }
        NativeReport::Atlassian if scope.account.is_none() => {
            return Err("configure the exact Atlassian site label as the account before import");
        }
        NativeReport::Chatgpt | NativeReport::Notion | NativeReport::Atlassian => {}
    }
    Ok(format)
}

pub(super) fn check_join(
    scope: Scope<'_>,
    policy: &Policy,
    date: Date,
    period: u32,
    fields: &StringRecord,
    people: &[Finding],
) -> Result<()> {
    let format = validate(scope, policy, period)?;
    let supplied = format.supplied(scope, policy, fields, people)?;
    let offset = fields.len().saturating_sub(MARKERS.len() + supplied.len());
    if !fields.iter().skip(offset).eq(MARKERS
        .into_iter()
        .chain(supplied.iter().map(String::as_str)))
    {
        return Err("native report columns do not match the current profile; import again");
    }
    if format == NativeReport::Notion {
        notion::check_end(date)?;
    }
    // A range export cannot report an event before the range. Last-seen
    // snapshots, in contrast, may legitimately predate the requested coverage.
    if matches!(format, NativeReport::Notion | NativeReport::Chatgpt)
        && people.iter().any(|person| {
            person.observations[0]
                .last
                .is_some_and(|day| !crate::audit::recent(day, date, period))
        })
    {
        return Err("native activity date precedes the report period; import again");
    }
    Ok(())
}

impl NativeReport {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Chatgpt => "chatgpt",
            Self::Notion => "notion",
            Self::Atlassian => "atlassian",
        }
    }

    pub(crate) fn available(self, scope: Scope<'_>, policy: &Policy) -> bool {
        let period = match self {
            Self::Graph => 180,
            Self::Chatgpt | Self::Atlassian => self.required_days(policy),
            Self::Notion => 365,
        };
        validate(scope, policy, period) == Ok(self)
    }

    pub(crate) fn required_days(self, policy: &Policy) -> u32 {
        match self {
            Self::Graph => policy
                .signals
                .iter()
                .map(|s| policy.window_for(s))
                .max()
                .unwrap_or(policy.days),
            Self::Chatgpt | Self::Notion | Self::Atlassian => policy.window_for(&policy.signals[0]),
        }
    }

    fn supplied<'a>(
        self,
        scope: Scope<'_>,
        policy: &'a Policy,
        fields: &StringRecord,
        people: &[Finding],
    ) -> Result<&'a [String]> {
        match self {
            Self::Graph => {
                if scope.application == "microsoft-teams" {
                    identities(people)?;
                }
                Ok(&policy.signals)
            }
            Self::Chatgpt | Self::Notion | Self::Atlassian => {
                column(fields, "last_active")?;
                let ids = identities(people)?;
                let license = if self == Self::Notion {
                    if !ids.keys().all(|id| notion::valid_id(id)) {
                        return Err("expected lowercase Notion user UUIDs");
                    }
                    "member"
                } else if self == Self::Atlassian {
                    "user"
                } else {
                    "chatgpt"
                };
                if ids.len() != people.len() || people.iter().any(|p| p.license != license) {
                    return Err("expected one standard workspace assignment per user");
                }
                Ok(&policy.signals[..1])
            }
        }
    }

    /// Import a vendor report using the roster's actual UTC evidence date. This
    /// checks identity and scope, but callers must establish trust in both inputs.
    pub fn import(
        self,
        scope: Scope<'_>,
        policy: &Policy,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        scope.validate_policy(policy)?;
        if validate(scope, policy, period)? != self {
            return Err("report format does not match the application");
        }
        let people = evidence::evaluate(roster, policy, date)?;
        let mut input = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(roster);
        let fields = input.headers().map_err(|_| "invalid roster")?;
        let account = scope
            .account
            .map(|id| column(fields, "account").map(|index| (index, id)))
            .transpose()?;
        let supplied = self.supplied(scope, policy, fields, &people)?;
        let users = match self {
            Self::Graph => graph::parse(scope.application, report, date, period)?,
            Self::Chatgpt => chatgpt::parse(
                report,
                scope.account.ok_or("missing workspace account")?,
                date,
                period,
            )?,
            Self::Notion => notion::parse(
                report,
                scope.account.ok_or("missing workspace UUID")?,
                date,
                period,
            )?,
            Self::Atlassian => atlassian::parse(
                report,
                scope.application,
                scope.account.ok_or("missing Atlassian site label")?,
                date,
            )?,
        };
        if matches!(self, Self::Chatgpt | Self::Notion) && users.len() != people.len() {
            return Err("roster must match all workspace members in the report");
        }
        if fields.iter().any(|h| supplied.iter().any(|s| s == h)) {
            return Err("omit the activity columns supplied by the report from the roster");
        }
        let stamp = date.to_string();
        let days = period.to_string();
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot encode imported roster";
        output
            .write_record(
                fields
                    .iter()
                    .chain(MARKERS)
                    .chain(supplied.iter().map(String::as_str)),
            )
            .map_err(|_| failed)?;
        for (row, person) in input.records().zip(people) {
            let row = row.map_err(|_| "invalid inventory")?;
            if account.is_some_and(|(i, expected)| &row[i] != expected) {
                return Err("inventory account does not match the configured account");
            }
            let usage = users
                .get(&person.email)
                .ok_or("roster principal missing from usage report")?;
            if let Some(id) = &usage.id {
                let matches = person.user_id.as_ref().is_some_and(|stable| match self {
                    Self::Graph => id.eq_ignore_ascii_case(stable),
                    Self::Chatgpt | Self::Notion | Self::Atlassian => stable == id,
                });
                if !matches {
                    return Err("report user ID and roster principal do not match");
                }
            }
            let values = usage
                .dates
                .iter()
                .map(|d| d.map(|v| v.to_string()).unwrap_or_default());
            output
                .write_record(
                    row.iter()
                        .chain([scope.application, scope.workspace, &stamp, &days])
                        .map(str::to_owned)
                        .chain(values),
                )
                .map_err(|_| failed)?;
        }
        output.into_inner().map_err(|_| failed)
    }
}
