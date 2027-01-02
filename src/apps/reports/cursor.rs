//! Paginated Cursor daily usage for a stable team. The response omits the
//! team ID, so the operator must bind the export to its source independently.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use jiff::civil::{Date, date};
use serde::Deserialize;

use super::{Result, Usage, column, evidence};
use crate::UserEmail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    team_id: String,
    day_basis: String,
    nonpaid_user_ids: Vec<u64>,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    period: Period,
    pagination: Pagination,
    data: Vec<Day>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Period {
    start_date: i64,
    end_date: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pagination {
    page: usize,
    page_size: usize,
    total_users: usize,
    total_pages: usize,
    has_next_page: bool,
    has_previous_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Day {
    user_id: u64,
    day: String,
    date: i64,
    email: Option<String>,
    is_active: Option<bool>,
}

const DAY: i64 = 86_400_000;

fn midnight(day: Date) -> i64 {
    i64::from((day - date(1970, 1, 1)).get_days()) * DAY
}

pub(super) fn check_period(end: Date, period: u32) -> Result<Range<i64>> {
    let until = midnight(end) + DAY;
    let start = until - i64::from(period) * DAY;
    if end >= crate::people::today() || start <= 0 {
        return Err("use only completed UTC days of Cursor activity");
    }
    Ok(start..until)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &evidence::Policy,
    account: &str,
    end: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let range = check_period(end, period)?;
    let export: Export = serde_json::from_slice(report)
        .map_err(|_| "expected redacted Cursor daily usage with pagination for every window")?;
    if export.team_id != account || export.day_basis != "UTC" {
        return Err("confirm the Cursor team ID and UTC day basis");
    }
    let excluded: BTreeSet<_> = export.nonpaid_user_ids.iter().copied().collect();
    if excluded.contains(&0) || excluded.len() != export.nonpaid_user_ids.len() {
        return Err("invalid or duplicate nonpaid Cursor user ID");
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Cursor roster")?;
    let id = column(fields, "user_id")?;
    let email = column(fields, &policy.email)?;
    let nonpaid = column(fields, "nonpaid_members")?;
    let mut paid = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Cursor assignment")?;
        let user = row[id]
            .parse::<u64>()
            .map_err(|_| "invalid Cursor user ID")?;
        let address = UserEmail::parse(&row[email]).map_err(|_| "invalid Cursor email")?;
        if row[nonpaid].parse().ok() != Some(excluded.len())
            || excluded.contains(&user)
            || paid.insert(user, (address, None::<Date>)).is_some()
        {
            return Err("reconcile Cursor paid assignments with the independent nonpaid IDs");
        }
    }

    check_windows(export.windows, range, &excluded, &mut paid, end)?;
    Ok(paid
        .into_iter()
        .map(|(id, (email, last))| {
            (
                email,
                Usage {
                    id: Some(id.to_string()),
                    dates: vec![last],
                },
            )
        })
        .collect())
}

fn check_windows(
    windows: Vec<Window>,
    range: Range<i64>,
    excluded: &BTreeSet<u64>,
    paid: &mut BTreeMap<u64, (UserEmail, Option<Date>)>,
    end: Date,
) -> Result<()> {
    let total = paid.len() + excluded.len();
    let mut start = range.start;
    for window in windows {
        let first = window.pages.first().ok_or("missing Cursor pages")?;
        let bounds = &first.period;
        let until = bounds.end_date;
        if bounds.start_date != start
            || until <= start
            || until > range.end
            || until % DAY != 0
            || until - start > 30 * DAY
        {
            return Err(
                "expected consecutive Cursor windows of at most 30 UTC days with an exclusive midnight end",
            );
        }
        let size = first.pagination.page_size;
        if size == 0 || window.pages.len() != total.div_ceil(size) {
            return Err("incomplete Cursor pagination");
        }
        let mut seen = BTreeSet::new();
        for (i, page) in window.pages.iter().enumerate() {
            let p = &page.pagination;
            if page.period != *bounds
                || p.page != i + 1
                || p.page_size != size
                || p.total_users != total
                || p.total_pages != window.pages.len()
                || p.has_previous_page != (i != 0)
                || p.has_next_page != (p.page < p.total_pages)
            {
                return Err("inconsistent Cursor period, page sequence or team count");
            }
            // Cursor paginates by user, not by user-day. Require a complete
            // set of daily rows for each user on exactly one page per window.
            let mut days = BTreeMap::<u64, BTreeSet<Date>>::new();
            for row in &page.data {
                let day = evidence::date(&row.day, end).ok_or("invalid Cursor activity day")?;
                if !(start..until).contains(&row.date)
                    || row.date != midnight(day)
                    || !days.entry(row.user_id).or_default().insert(day)
                {
                    return Err("duplicate or inconsistent Cursor day or epoch milliseconds");
                }
                if excluded.contains(&row.user_id) {
                    if row.email.is_some() || row.is_active.is_some() {
                        return Err("redact email and activity for nonpaid Cursor members");
                    }
                    continue;
                }
                let (address, last) = paid.get_mut(&row.user_id).ok_or("unexpected Cursor user")?;
                if row
                    .email
                    .as_deref()
                    .and_then(|e| UserEmail::parse(e).ok())
                    .as_ref()
                    != Some(address)
                {
                    return Err("Cursor user ID and email do not match the paid roster");
                }
                if row
                    .is_active
                    .ok_or("missing Cursor isActive; use paginated data")?
                {
                    *last = Some(last.map_or(day, |d| d.max(day)));
                }
            }
            if days.len() != size.min(total - seen.len())
                || days.iter().any(|(&id, dates)| {
                    !seen.insert(id) || dates.len() != ((until - start) / DAY) as usize
                })
            {
                return Err("expected every Cursor team member and every day exactly once");
            }
        }
        start = until;
    }
    if start != range.end {
        return Err("missing Cursor usage windows through the roster date");
    }
    Ok(())
}
