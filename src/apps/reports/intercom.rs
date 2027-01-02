//! Minimized Intercom v2.19 GET /admins and POST /admins/activity_logs/search.
//! Inbox access corroborates, but never replaces, independent Full-seat evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Result, Usage, column};
use crate::{UserEmail, apps::grants::valid_user_id, apps::usage::numeric_id};

pub(super) const MAX_DAYS: u32 = 365;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    app_id: String,
    as_of: String,
    intercom_version: String,
    teammates: Teammates,
    query: Query,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Teammates {
    r#type: String,
    admins: Vec<Admin>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Admin {
    r#type: String,
    id: String,
    email: String,
    has_inbox_seat: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    created_at_after: i64,
    created_at_before: i64,
    event_types: [String; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    r#type: String,
    pages: Pagination,
    activity_logs: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pagination {
    page: usize,
    per_page: usize,
    total_pages: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    r#type: String,
    id: String,
    performed_by: Actor,
    created_at: i64,
    activity_type: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Actor {
    r#type: String,
    id: String,
    email: String,
}

pub(super) fn check_period(end: Date, period: u32) -> Result<Range<i64>> {
    let until = (i64::from((end - jiff::civil::date(1970, 1, 1)).get_days()) + 1) * 86_400;
    let start = until - i64::from(period) * 86_400;
    if end >= crate::people::today() || start <= 0 {
        return Err("use completed UTC days for the Intercom login search");
    }
    Ok(start..until)
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected redacted Intercom admins and login pages without IP addresses, descriptions or metadata";
    // Refuse positional records, including anonymous arrays of identity and seat fields.
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    if !raw["query"].is_object()
        || !raw["teammates"]["admins"]
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .all(|a| a.is_object())
    {
        return Err(INVALID);
    }
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        if !page["pages"].is_object()
            || !page["activity_logs"]
                .as_array()
                .ok_or(INVALID)?
                .iter()
                .all(|e| e["performed_by"].is_object())
        {
            return Err(INVALID);
        }
    }
    drop(raw);
    serde_json::from_slice(report).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    account: &str,
    end: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let range = check_period(end, period)?;
    let export = snapshot(report)?;
    let query = export.query;
    if export.app_id != account
        || export.as_of != end.to_string()
        || export.intercom_version != "2.19"
        || export.teammates.r#type != "admin.list"
        || query.created_at_after != range.start - 1
        || query.created_at_before != range.end
        || !query.event_types.iter().any(|t| t == "admin_login_success")
        || !query
            .event_types
            .iter()
            .any(|t| t == "admin_mobile_login_success")
    {
        return Err(
            "check Intercom version 2.19, workspace, UTC bounds and both successful login types",
        );
    }
    // The roster evaluator checked that every row carries the same population.
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let count = column(
        csv.headers().map_err(|_| "invalid Intercom roster")?,
        "team_members",
    )?;
    let first = csv
        .records()
        .next()
        .ok_or("empty Intercom roster")?
        .map_err(|_| "invalid Intercom roster")?;
    if first[count].parse().ok() != Some(export.teammates.admins.len()) {
        return Err("Intercom admins must cover all accepted Full and Lite teammates");
    }
    let mut ids = BTreeSet::new();
    let mut users = BTreeMap::new();
    for admin in export.teammates.admins {
        let email =
            UserEmail::parse(&admin.email).map_err(|_| "invalid Intercom teammate email")?;
        if admin.r#type != "admin"
            || !numeric_id(&admin.id)
            || !ids.insert(admin.id.clone())
            || users.contains_key(&email)
        {
            return Err("invalid or duplicate Intercom teammate identity");
        }
        users.insert(email, (admin.id, admin.has_inbox_seat, None::<Date>));
    }
    let pages = export.pages.len();
    let size = export
        .pages
        .first()
        .ok_or("missing Intercom login pages")?
        .pages
        .per_page;
    let mut events = BTreeSet::new();
    for (index, page) in export.pages.into_iter().enumerate() {
        if page.r#type != "activity_log.list"
            || !(1..=250).contains(&size)
            || page.pages.page != index + 1
            || page.pages.total_pages != pages
            || page.pages.per_page != size
            || page.activity_logs.len() > size
            || (index + 1 < pages && page.activity_logs.len() != size)
            || (pages > 1 && page.activity_logs.is_empty())
        {
            return Err(
                "expected complete consecutive Intercom login pages with a fixed page size",
            );
        }
        for event in page.activity_logs {
            let actor = event.performed_by;
            if event.r#type != "admin_activity_log_event"
                || actor.r#type != "admin"
                || !query.event_types.contains(&event.activity_type)
                || !range.contains(&event.created_at)
                || !valid_user_id(&event.id)
                || !events.insert(event.id)
            {
                return Err("invalid, repeated or out-of-period Intercom login");
            }
            let email =
                UserEmail::parse(&actor.email).map_err(|_| "invalid Intercom actor email")?;
            let (id, _, last) = users
                .get_mut(&email)
                .ok_or("unknown Intercom login actor")?;
            if actor.id != *id {
                return Err("Intercom login ID and email do not match the teammate");
            }
            let stamp =
                Timestamp::from_second(event.created_at).map_err(|_| "invalid login timestamp")?;
            let day = TimeZone::UTC.to_datetime(stamp).date();
            *last = (*last).max(Some(day));
        }
    }
    Ok(users
        .into_iter()
        .filter_map(|(email, (id, paid, last))| {
            paid.then_some((
                email,
                Usage {
                    id: Some(id),
                    dates: vec![last],
                },
            ))
        })
        .collect())
}
