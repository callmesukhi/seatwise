//! Minimized Canva Admin API List users pages, not team membership or billing.
//! <https://www.canva.dev/docs/admin/api-reference/users/list-users/>

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Result, Usage, column};
use crate::{UserEmail, apps::grants::valid_user_id};

pub(super) const LOGIN_DAYS: u32 = 270;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    organization: String,
    as_of: String,
    api_version: String,
    all_users: bool,
    excluded_user_ids: Vec<String>,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    cursor: String,
    continuation: String,
    items: Vec<User>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct User {
    id: String,
    email: Option<String>,
    role: Option<String>,
    last_active_at: Option<i64>,
    last_login_at: Option<i64>,
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str =
        "expected minimized Canva user pages with named fields, without names or SAML details";
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        if !page["items"]
            .as_array()
            .ok_or(INVALID)?
            .iter()
            .all(|user| user.is_object())
        {
            return Err(INVALID);
        }
    }
    drop(raw);
    serde_json::from_slice(report).map_err(|_| INVALID)
}

fn day(seconds: Option<i64>, as_of: Date) -> Result<Option<Date>> {
    let Some(seconds) = seconds else {
        return Ok(None);
    };
    let stamp = Timestamp::from_second(seconds).map_err(|_| "expected Canva Unix seconds")?;
    let day = TimeZone::UTC.to_datetime(stamp).date();
    if day <= jiff::civil::date(1970, 1, 1) || day > as_of {
        return Err("invalid or future Canva activity timestamp");
    }
    Ok(Some(day))
}

pub(super) fn check_login(login: Option<Date>, as_of: Date) -> Result<()> {
    if login.is_some_and(|d| !crate::audit::recent(d, as_of, LOGIN_DAYS)) {
        return Err("Canva last_login_at exceeds the 270-day sign-in history");
    }
    Ok(())
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let export = snapshot(report)?;
    if !export.all_users
        || export.api_version != "2026-08-18"
        || export.organization != account
        || export.as_of != date.to_string()
    {
        return Err("check the unfiltered Canva organization, API version and UTC date");
    }
    let mut users = BTreeMap::new();
    let mut cursors = BTreeSet::new();
    let mut cursor = String::new();
    for page in export.pages {
        if page.cursor != cursor
            || !cursors.insert(page.cursor)
            || page.continuation.trim() != page.continuation
            || !(1..=100).contains(&page.items.len())
        {
            return Err("check Canva page size and continuation chain");
        }
        cursor = page.continuation;
        for user in page.items {
            if !valid_user_id(&user.id) || users.insert(user.id.clone(), user).is_some() {
                return Err("invalid or duplicate Canva user ID");
            }
        }
    }
    if !cursor.is_empty() || users.is_empty() {
        return Err("include all Canva pages through the final empty continuation");
    }
    let total = users.len();
    for id in export.excluded_user_ids {
        let user = users
            .remove(&id)
            .ok_or("invalid or repeated Canva exclusion")?;
        if user.email.is_some()
            || user.role.is_some()
            || user.last_active_at.is_some()
            || user.last_login_at.is_some()
        {
            return Err("retain only the ID for excluded Canva users");
        }
    }

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Canva roster")?;
    let id = column(fields, "user_id")?;
    let role = column(fields, "member_role")?;
    let count = column(fields, "org_users")?;
    let mut usage = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Canva roster")?;
        let user = users.remove(&row[id]).ok_or("missing paid Canva user ID")?;
        if row[count].parse::<usize>().ok() != Some(total)
            || user.role.as_deref() != Some(&row[role])
        {
            return Err("match the Canva organization count and roles to the paid roster");
        }
        let email = UserEmail::parse(user.email.as_deref().ok_or("missing Canva email")?)
            .map_err(|_| "invalid Canva email")?;
        let active = day(user.last_active_at, date)?;
        let login = day(user.last_login_at, date)?;
        check_login(login, date)?;
        let record = Usage {
            id: Some(user.id),
            dates: vec![active, login],
        };
        if usage.insert(email, record).is_some() {
            return Err("duplicate Canva email");
        }
    }
    if !users.is_empty() {
        return Err("reconcile all Canva users against paid seats and verified exclusions");
    }
    Ok(usage)
}
