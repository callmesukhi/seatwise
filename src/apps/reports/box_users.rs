//! Managed accounts from a Box User Details snapshot, not a login report.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::{Result, Usage, column, report_headers, user_dates};
use crate::{UserEmail, apps::evidence};

fn last_activity(value: &str, date: Date) -> Option<Date> {
    if let Some(day) = evidence::date(value, date) {
        return Some(day);
    }
    if !value.ends_with('Z') && !value.ends_with("+00:00") {
        return None;
    }
    let day = TimeZone::UTC
        .to_datetime(value.parse::<Timestamp>().ok()?)
        .date();
    (day > jiff::civil::date(1970, 1, 1) && day <= date).then_some(day)
}

pub(super) fn parse(report: &[u8], date: Date) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let id = column(fields, "User ID")?;
    let email = match (column(fields, "Email"), column(fields, "User Email")) {
        (Ok(i), Err(_)) | (Err(_), Ok(i)) => i,
        _ => return Err("expected exactly one primary email column in Box User Details"),
    };
    let role = column(fields, "User Type")?;
    let status = column(fields, "Status")?;
    let co_admin = column(fields, "Co-admin Permissions")?;
    let group_admin = column(fields, "Group Admin Permissions")?;
    let last = column(fields, "Last Activity")?;
    user_dates(csv, id, email, |row| {
        if !matches!(&row[role], "Managed User" | "Admin" | "Co-admin") {
            return Err("expected a managed-only Box User Details report");
        }
        if &row[role] != "Managed User"
            || &row[status] != "Active"
            || !row[co_admin].is_empty()
            || !row[group_admin].is_empty()
        {
            return Ok(None);
        }
        Ok(last_activity(&row[last], date))
    })
}
