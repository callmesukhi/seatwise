//! Offline Graph v1.0 usage reports. The administrator's roster stays authoritative.

use std::collections::{BTreeMap, BTreeSet};

use csv::StringRecord;
use jiff::civil::Date;

use super::{Profile, evidence, find};
use crate::UserEmail;

type Result<T> = std::result::Result<T, &'static str>;

const SUITE: &[(&str, &str)] = &[
    ("Exchange Last Activity Date", "Has Exchange License"),
    ("Teams Last Activity Date", "Has Teams License"),
    ("SharePoint Last Activity Date", "Has SharePoint License"),
    ("OneDrive Last Activity Date", "Has OneDrive License"),
];
const TEAMS: &[(&str, &str)] = &[("Last Activity Date", "Is Licensed")];

pub(super) fn validate(profile: &Profile, period: u32) -> Result<()> {
    let app = find(&profile.application).ok_or("unknown application")?;
    let policy = profile.policy.as_ref().ok_or("expected a mapped profile")?;
    if !matches!(app.id, "microsoft-365" | "microsoft-teams")
        || policy.signals != app.signals
        || !matches!(period, 7 | 30 | 90 | 180)
        || period < policy.days
    {
        return Err(
            "use a Microsoft 365 or Teams profile with the catalog signals and a Graph period covering the policy window",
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

pub(crate) fn import(
    profile: &Profile,
    roster: &[u8],
    report: &[u8],
    date: Date,
    period: u32,
) -> Result<Vec<u8>> {
    validate(profile, period)?;
    let policy = profile.policy.as_ref().ok_or("missing policy")?;
    let people = evidence::evaluate(roster, policy, date)?;
    let teams = profile.application == "microsoft-teams";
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
    let deleted = index("Is Deleted")?;
    let deleted_date = index("Deleted Date")?;
    let stable_id = teams.then(|| index("User Id")).transpose()?;
    let report_period = if teams || headers.iter().any(|h| h == "Report Period") {
        Some(index("Report Period")?)
    } else {
        None
    };
    let columns = if teams { TEAMS } else { SUITE };
    let signals = columns
        .iter()
        .map(|(activity, license)| Ok((index(activity)?, index(license)?)))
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
        if stable_id.is_some_and(|i| row[i].is_empty() || !ids.insert(row[i].to_ascii_lowercase()))
            || users.insert(email, row).is_some()
        {
            return Err("missing or ambiguous Graph identity");
        }
    }
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid roster")?;
    let roster_id = teams.then(|| column(fields, "user_id")).transpose()?;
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
        let usage = users
            .get(&person.email)
            .ok_or("roster principal missing from Graph report")?;
        if let (Some(id), Some(expected)) = (stable_id, roster_id) {
            if !usage[id].eq_ignore_ascii_case(&row[expected]) {
                return Err("Teams ID and roster principal do not match");
            }
        }
        let active_account =
            usage[deleted].eq_ignore_ascii_case("false") && usage[deleted_date].is_empty();
        let values = signals.iter().map(|&(activity, license)| {
            let value = &usage[activity];
            if active_account
                && usage[license].eq_ignore_ascii_case("true")
                && evidence::date(value, date).is_some()
            {
                value
            } else {
                ""
            }
        });
        output
            .write_record(
                row.iter()
                    .chain([
                        profile.application.as_str(),
                        profile.workspace.as_str(),
                        &stamp,
                        &days,
                    ])
                    .chain(values),
            )
            .map_err(|_| failed)?;
    }
    output.into_inner().map_err(|_| failed)
}
