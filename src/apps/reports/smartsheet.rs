//! Smartsheet's Seat type report may lag behind the current paid roster.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{
    civil::{Date, DateTime},
    tz::TimeZone,
};

use super::{Policy, Result, Usage, column, report_headers};
use crate::{
    UserEmail,
    apps::{SMARTSHEET_SIGNALS, usage},
};

pub(in crate::apps) fn report_policy(policy: &Policy) -> bool {
    match policy
        .licenses
        .get("member")
        .and_then(|rule| rule.premium_activity.as_deref())
    {
        Some("last_paid_activity") => policy.signals == ["last_activity"],
        None => policy.signals == SMARTSHEET_SIGNALS,
        Some(_) => false,
    }
}

fn activity(value: &str, date: Date) -> Result<Option<Date>> {
    if value.is_empty() {
        return Ok(None);
    }
    let stamp = if value.ends_with('Z') || value.ends_with("+00:00") {
        value.parse()
    } else {
        DateTime::strptime("%Y-%m-%d %H:%M:%S", value).and_then(|dt| TimeZone::UTC.to_timestamp(dt))
    }
    .map_err(|_| "expected an ISO timestamp in the Smartsheet UTC activity columns")?;
    usage::utc(stamp, date)
}

pub(super) fn parse(report: &[u8], date: Date) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let headers = report_headers(&mut csv)?;
    let id = column(headers, "UserID")?;
    let email = column(headers, "Email")?;
    let status = column(headers, "User Status")?;
    let seat = column(headers, "Seat Type")?;
    let billing = column(headers, "Billing")?;
    let admin = column(headers, "System Admin")?;
    let group = column(headers, "Group Admin")?;
    let last = column(headers, "Last Activity (UTC)")?;
    let paid = column(headers, "Last Paid Activity (UTC)")?;
    let mut ids = BTreeSet::new();
    let mut emails = BTreeSet::new();
    let mut users = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed Smartsheet Seat type report")?;
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid Smartsheet email")?;
        if !usage::numeric_id(&row[id])
            || !ids.insert(row[id].to_owned())
            || !emails.insert(principal.clone())
        {
            return Err("invalid or duplicate Smartsheet identity");
        }
        match (&row[seat], &row[billing]) {
            ("Member", "Paid") => {}
            ("Contributor" | "Guest" | "Provisional Member" | "", "Free") | ("", "") => continue,
            ("Provisional Member", billing)
                if matches!(
                    billing
                        .strip_prefix("Converts to paid ")
                        .or_else(|| billing.strip_prefix("Converts ")),
                    Some("this cycle" | "next cycle" | "this review cycle" | "next review cycle")
                ) =>
            {
                continue;
            }
            _ => return Err("unknown or conflicting Smartsheet seat and billing status"),
        }
        let dates = if &row[status] == "Active" && &row[admin] == "N" && &row[group] == "N" {
            vec![activity(&row[last], date)?, activity(&row[paid], date)?]
        } else {
            vec![None, None]
        };
        users.insert(
            principal,
            Usage {
                id: Some(row[id].to_owned()),
                dates,
            },
        );
    }
    Ok(users)
}
