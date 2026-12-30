//! Offline vendor usage reports joined to an independent assignment roster.

use csv::StringRecord;
use jiff::civil::Date;
use serde::Serialize;

use super::collector::{Scope, identities};
use super::evidence::{self, Policy};
use super::{find, graph};

mod chatgpt;

type Result<T> = std::result::Result<T, &'static str>;

/// Native CSV formats, distinct from normalized external collector files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeReport {
    /// Microsoft 365, Teams or licensed Microsoft 365 Copilot usage detail.
    Graph,
    /// ChatGPT Enterprise or Edu workspace analytics user report.
    Chatgpt,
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

pub(super) fn validate(scope: Scope<'_>, policy: &Policy, period: u32) -> Result<NativeReport> {
    let app = find(scope.application).ok_or("unknown application")?;
    let format = app
        .capabilities(&policy.plan)
        .native_format
        .ok_or("no native activity import for this application and plan")?;
    if policy.signals != app.signals || period < policy.days {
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
        NativeReport::Chatgpt if scope.account.is_none() => {
            return Err("configure the ChatGPT workspace account ID before import");
        }
        NativeReport::Chatgpt => {}
    }
    Ok(format)
}

impl NativeReport {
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
        let (users, supplied) = match self {
            Self::Graph => (
                graph::parse(scope.application, report, date, period)?,
                policy.signals.as_slice(),
            ),
            Self::Chatgpt => {
                column(fields, "last_active")?;
                let account = scope.account.ok_or("missing workspace account")?;
                let users = chatgpt::parse(report, account, date, period)?;
                if identities(&people)?.len() != people.len()
                    || users.len() != people.len()
                    || people.iter().any(|p| p.license != "chatgpt")
                {
                    return Err("expected exactly one ChatGPT seat per workspace report user");
                }
                (users, &policy.signals[..1])
            }
        };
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
                    .chain([
                        "seatwise_app",
                        "seatwise_workspace",
                        "seatwise_as_of",
                        "seatwise_period",
                    ])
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
                    Self::Chatgpt => stable == id,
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
