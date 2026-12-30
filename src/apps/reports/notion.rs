//! Notion Admin API user activity reports, not AI or content analytics.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::{Result, Usage, column, report_headers, user_dates};
use crate::{UserEmail, apps::evidence};

pub(super) fn valid_id(id: &str) -> bool {
    crate::user::nonzero_uuid(id) && !id.bytes().any(|b| b.is_ascii_uppercase())
}

pub(super) fn check_end(date: Date) -> Result<()> {
    if date >= crate::people::today() {
        return Err("use a Notion report ending on a completed UTC day");
    }
    Ok(())
}

pub(super) fn parse(
    report: &[u8],
    account: &str,
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_end(date)?;
    let mut csv = csv::Reader::from_reader(report);
    let headers = report_headers(&mut csv)?;
    let index = |name| column(headers, name);
    let workspace = index("workspace_id")?;
    let start = index("start_date")?;
    let end = index("end_date")?;
    let zone = headers.iter().position(|h| h == "time_zone");
    let id = index("user_id")?;
    let email = index("email")?;
    let role = index("current_role")?;
    let views = index("page_views")?;
    let edits = index("page_edits")?;
    let days = index("active_days")?;
    let last = index("last_recorded_activity_at")?;
    let mut guests = BTreeSet::new();
    let mut users = user_dates(csv, id, email, |row| {
        let first = evidence::date(&row[start], date).ok_or("invalid Notion range start")?;
        if &row[workspace] != account
            || zone.is_some_and(|i| &row[i] != "UTC")
            || !valid_id(&row[id])
            || evidence::date(&row[end], date) != Some(date)
            || i64::from((date - first).get_days()) + 1 != i64::from(period)
        {
            return Err("Notion workspace, user UUID or inclusive UTC range mismatch");
        }
        if &row[role] == "page_guest" {
            guests.insert(row[id].to_owned());
        }
        let activity = || {
            let timestamp = row[last].parse::<Timestamp>().ok()?;
            let day = TimeZone::UTC.to_datetime(timestamp).date();
            let count = row[views]
                .parse::<u64>()
                .ok()?
                .checked_add(row[edits].parse().ok()?)?;
            let active = row[days].parse::<u64>().ok()?;
            let elapsed = u64::try_from((day - first).get_days()).ok()? + 1;
            (&row[role] == "member"
                && day <= date
                && active > 0
                && active <= elapsed
                && active <= count)
                .then_some(day)
        };
        Ok(activity())
    })?;
    // Check identities across the entire export before excluding non-billable guests.
    users.retain(|_, usage| !usage.id.as_ref().is_some_and(|id| guests.contains(id)));
    Ok(users)
}
