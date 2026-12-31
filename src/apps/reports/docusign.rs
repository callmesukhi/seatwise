//! One account's minimized eSignature User Activity Report, not envelope details.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{Finding, Result, Usage, column, report_headers, user_dates, utc_activity};
use crate::{UserEmail, audit::recent};

pub(super) fn check_period(end: Date, days: u32) -> Result<()> {
    let available = (end - jiff::civil::date(1970, 1, 1)).get_days();
    if end >= crate::people::today() || i64::from(available) < i64::from(days) {
        return Err("use completed UTC days for the Docusign User Activity Report");
    }
    Ok(())
}

fn count(value: &str) -> Result<u64> {
    value
        .parse()
        .ok()
        .filter(|_| value.bytes().all(|b| b.is_ascii_digit()))
        .ok_or("expected nonnegative Docusign activity counts")
}

pub(super) fn parse(
    report: &[u8],
    people: &[Finding],
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_period(date, period)?;
    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let id = column(fields, "Sender User ID")?;
    let email = column(fields, "Email")?;
    let status = column(fields, "User Status")?;
    let templates = column(fields, "Templates Created")?;
    let sent = column(fields, "Envelopes Sent")?;
    let last = column(fields, "Last Envelope Sent")?;
    if fields.len() != 6 {
        return Err("keep only the six required Docusign User Activity columns");
    }
    let other_work: BTreeMap<_, _> = people
        .iter()
        .filter_map(|p| Some((p.user_id.as_deref()?, p.observations[1].last?)))
        .collect();
    user_dates(csv, id, email, |row| {
        if &row[status] != "Active" {
            return Err("Docusign User Status must match the active roster");
        }
        // A count can contradict a dated observation, but cannot supply one.
        if count(&row[templates])? > 0
            && other_work
                .get(&row[id])
                .is_some_and(|&day| !recent(day, date, period))
        {
            return Err("Docusign templates conflict with last_other_work; verify the latest date");
        }
        if count(&row[sent])? == 0 {
            return row[last]
                .is_empty()
                .then_some(None)
                .ok_or("zero Docusign sends require a blank last send");
        }
        let day = utc_activity(&row[last], date)
            .filter(|&d| recent(d, date, period))
            .ok_or("expected a Docusign send date inside the verified UTC report period")?;
        Ok(Some(day))
    })
}
