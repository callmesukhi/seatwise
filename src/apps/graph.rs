//! Graph v1.0 usage CSVs. The administrator's roster stays authoritative.

use std::collections::{BTreeMap, BTreeSet};

use csv::StringRecord;
use jiff::civil::Date;

use super::{Profile, evidence, find};
use crate::UserEmail;

type Result<T> = std::result::Result<T, &'static str>;

const SUITE: &[(&str, Option<&str>)] = &[
    ("Exchange Last Activity Date", Some("Has Exchange License")),
    ("Teams Last Activity Date", Some("Has Teams License")),
    (
        "SharePoint Last Activity Date",
        Some("Has SharePoint License"),
    ),
    ("OneDrive Last Activity Date", Some("Has OneDrive License")),
];
const TEAMS: &[(&str, Option<&str>)] = &[("Last Activity Date", Some("Is Licensed"))];
const COPILOT: &[(&str, Option<&str>)] = &[("Last Activity Date", None)];

pub(super) fn validate(application: &str, policy: &evidence::Policy, period: u32) -> Result<()> {
    let app = find(application).ok_or("unknown application")?;
    let supported = match app.id {
        "microsoft-365" | "microsoft-teams" => matches!(period, 7 | 30 | 90 | 180),
        "microsoft-365-copilot" => matches!(period, 7 | 28 | 90 | 180),
        _ => false,
    };
    if !supported || policy.signals != app.signals || period < policy.days {
        return Err(
            "use a Microsoft 365, Teams or Microsoft 365 Copilot profile with catalog signals and a supported Graph period covering the policy window",
        );
    }
    Ok(())
}

fn column(headers: &StringRecord, key: &str) -> Result<usize> {
    headers
        .iter()
        .position(|h| h == key)
        .ok_or("missing required report or roster column")
}

pub(super) struct Usage {
    pub id: Option<String>,
    pub dates: Vec<Option<Date>>,
}

pub(super) fn parse(
    app: &str,
    report: &[u8],
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let columns = match app {
        "microsoft-365" => SUITE,
        "microsoft-teams" => TEAMS,
        "microsoft-365-copilot" => COPILOT,
        _ => return Err("unknown Graph report"),
    };
    let copilot = app == "microsoft-365-copilot";
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(report);
    let headers = csv.headers().map_err(|_| "cannot read Graph report")?;
    if headers.iter().any(str::is_empty)
        || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
    {
        return Err("missing or duplicate Graph headers");
    }
    let index = |name| column(headers, name);
    let upn = index("User Principal Name")?;
    let refresh = index("Report Refresh Date")?;
    let deletion = if copilot {
        index("Word Copilot Last Activity Date")?;
        index("Microsoft Teams Copilot Last Activity Date")?;
        None
    } else {
        Some((index("Is Deleted")?, index("Deleted Date")?))
    };
    let feature_dates: Vec<_> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| copilot && h.ends_with(" Last Activity Date"))
        .map(|(i, _)| i)
        .collect();
    let counts: Vec<_> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            copilot
                && (h.starts_with("Prompts submitted for ")
                    || h.starts_with("Active Usage Days for "))
        })
        .map(|(i, _)| i)
        .collect();
    let stable_id = (app == "microsoft-teams")
        .then(|| index("User Id"))
        .transpose()?;
    let report_period = if app != "microsoft-365" || headers.iter().any(|h| h == "Report Period") {
        Some(index("Report Period")?)
    } else {
        None
    };
    let signals = columns
        .iter()
        .map(|(activity, license)| Ok((index(activity)?, license.map(index).transpose()?)))
        .collect::<Result<Vec<_>>>()?;
    let stamp = date.to_string();
    let days = period.to_string();
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed Graph record")?;
        if row[refresh] != stamp || report_period.is_some_and(|i| row[i] != days) {
            return Err("Graph refresh date or period does not match the declared inventory");
        }
        let email =
            UserEmail::parse(&row[upn]).map_err(|_| "expected unobscured user principal names")?;
        let active = deletion.is_none_or(|(deleted, when)| {
            row[deleted].eq_ignore_ascii_case("false") && row[when].is_empty()
        });
        let dates = signals
            .iter()
            .map(|&(activity, license)| {
                let last = evidence::date(&row[activity], date)?;
                let consistent = feature_dates.iter().all(|&i| {
                    row[i].is_empty() || evidence::date(&row[i], date).is_some_and(|d| d <= last)
                });
                let counts_agree = counts.iter().all(|&i| {
                    row[i].is_empty()
                        || row[i]
                            .parse::<u64>()
                            .is_ok_and(|n| n == 0 || crate::audit::recent(last, date, period))
                });
                (active
                    && consistent
                    && counts_agree
                    && license.is_none_or(|i| row[i].eq_ignore_ascii_case("true")))
                .then_some(last)
            })
            .collect();
        let id = stable_id.map(|i| row[i].to_ascii_lowercase());
        if id
            .as_ref()
            .is_some_and(|id| id.is_empty() || !ids.insert(id.clone()))
            || users.insert(email, Usage { id, dates }).is_some()
        {
            return Err("missing or ambiguous Graph identity");
        }
    }
    Ok(users)
}

pub(crate) fn import(
    profile: &Profile,
    roster: &[u8],
    report: &[u8],
    date: Date,
    period: u32,
) -> Result<Vec<u8>> {
    let policy = profile.policy.as_ref().ok_or("missing policy")?;
    validate(&profile.application, policy, period)?;
    let people = evidence::evaluate(roster, policy, date)?;
    let users = parse(&profile.application, report, date, period)?;
    let stamp = date.to_string();
    let days = period.to_string();
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid roster")?;
    let account = profile
        .account
        .as_deref()
        .map(|id| column(fields, "account").map(|index| (index, id)))
        .transpose()?;
    let roster_id = (profile.application == "microsoft-teams")
        .then(|| column(fields, "user_id"))
        .transpose()?;
    if fields.iter().any(|h| policy.signals.iter().any(|s| s == h)) {
        return Err("omit the activity columns supplied by Graph from the roster");
    }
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
                .chain(policy.signals.iter().map(String::as_str)),
        )
        .map_err(|_| failed)?;
    for (row, person) in input.records().zip(people) {
        let row = row.map_err(|_| "invalid inventory")?;
        if account.is_some_and(|(i, expected)| &row[i] != expected) {
            return Err("inventory account does not match the configured account");
        }
        let usage = users
            .get(&person.email)
            .ok_or("roster principal missing from Graph report")?;
        if let (Some(id), Some(expected)) = (&usage.id, roster_id) {
            if !id.eq_ignore_ascii_case(&row[expected]) {
                return Err("Teams ID and roster principal do not match");
            }
        }
        let values = usage
            .dates
            .iter()
            .map(|d| d.map(|v| v.to_string()).unwrap_or_default());
        output
            .write_record(
                row.iter()
                    .chain([
                        profile.application.as_str(),
                        profile.workspace.as_str(),
                        &stamp,
                        &days,
                    ])
                    .map(str::to_owned)
                    .chain(values),
            )
            .map_err(|_| failed)?;
    }
    output.into_inner().map_err(|_| failed)
}
