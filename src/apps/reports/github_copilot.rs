//! GitHub's organization activity CSV has logins, not immutable IDs or emails.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::{Finding, Policy, Result, Usage, column, report_headers};
use crate::{UserEmail, apps::usage::COPILOT_RETENTION, audit::recent};

pub(super) fn login(value: &str) -> Result<String> {
    if !(1..=39).contains(&value.len())
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || !value.as_bytes()[0].is_ascii_alphanumeric()
        || !value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
    {
        return Err("expected a GitHub user login");
    }
    Ok(value.to_ascii_lowercase())
}

fn utc(value: &str) -> Option<Timestamp> {
    if !value.ends_with('Z') && !value.ends_with("+00:00") {
        return None;
    }
    value.parse().ok()
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    policy: &Policy,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let generated = column(fields, "report_time")?;
    let user = column(fields, "login")?;
    let activity = column(fields, "last_activity_at")?;
    column(fields, "last_authenticated_at")?;
    column(fields, "last_surface_used")?;
    let mut report_time = None;
    let mut logins = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed GitHub Copilot activity report")?;
        let stamp = utc(&row[generated]).ok_or("expected UTC report_time")?;
        if TimeZone::UTC.to_datetime(stamp).date() != date
            || report_time
                .replace(stamp)
                .is_some_and(|previous| previous != stamp)
        {
            return Err("use one GitHub Copilot report generated on the roster date");
        }
        let last = utc(&row[activity])
            .filter(|&time| time <= stamp)
            .map(|time| TimeZone::UTC.to_datetime(time).date())
            .filter(|&day| recent(day, date, COPILOT_RETENTION));
        if logins.insert(login(&row[user])?, last).is_some() {
            return Err("duplicate GitHub Copilot report login");
        }
    }

    // Only the independent roster can bind a login to a billed identity.
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid roster")?;
    let name = column(fields, "github_login")?;
    let pending = column(fields, "pending_cancellation")?;
    let assigned = column(fields, &policy.assigned)?;
    let mut users = BTreeMap::new();
    for (row, person) in input.records().zip(people) {
        let row = row.map_err(|_| "invalid roster")?;
        let last = logins
            .remove(&login(&row[name])?)
            .ok_or("missing or duplicate GitHub login in the roster or report")?
            .filter(|&day| {
                &row[pending] == "false"
                    && super::evidence::date(&row[assigned], date).is_some_and(|start| start <= day)
            });
        users.insert(
            person.email.clone(),
            Usage {
                id: None,
                dates: vec![last],
            },
        );
    }
    if !logins.is_empty() {
        return Err("GitHub Copilot report contains users outside the roster");
    }
    Ok(users)
}
