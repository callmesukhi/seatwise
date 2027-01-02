//! Product access and last seen from a single Atlassian Cloud directory export.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{Result, Usage, column, report_headers, user_dates};
use crate::{UserEmail, apps::evidence};

fn last_seen(value: &str, date: Date) -> Option<Date> {
    if let Some(day) = evidence::date(value, date) {
        return Some(day);
    }
    let day = Date::strptime("%d %b %Y", value).ok()?;
    let canonical = day.strftime("%d %b %Y").to_string();
    (day > jiff::civil::date(1970, 1, 1)
        && day <= date
        && (value == canonical || value == canonical.trim_start_matches('0')))
    .then_some(day)
}

pub(super) fn parse(
    report: &[u8],
    application: &str,
    site: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let product = match application {
        "jira" => "Jira",
        "confluence" => "Confluence",
        _ => return Err("unsupported Atlassian application"),
    };
    let mut csv = csv::Reader::from_reader(report);
    let headers = report_headers(&mut csv)?;
    if headers
        .iter()
        .any(|h| matches!(h, "Group name" | "Group id"))
    {
        return Err("export Atlassian users without pivoting group memberships");
    }
    let id = column(headers, "User id")?;
    let email = column(headers, "email")?;
    let status = column(headers, "User status")?;
    let org = column(headers, "Org role")?;
    let access = column(headers, &format!("{product} - {site}"))?;
    let last = column(headers, &format!("Last seen in {product} - {site}"))?;
    user_dates(csv, id, email, |row| {
        if &row[status] != "Active" || &row[org] != "None" || &row[access] != "User" {
            return Ok(None);
        }
        Ok(last_seen(&row[last], date))
    })
}
