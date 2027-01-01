//! Minimized Lucid REST v1 subscription, assignment and directory records.
//! <https://developer.lucid.co/reference/listsubscriptionlicenses>

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column};
use crate::UserEmail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    captured_at: String,
    product_scope: String,
    complete: bool,
    subscription: Subscription,
    licenses: Vec<License>,
    users: Vec<User>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Subscription {
    id: String,
    license_total: usize,
    licenses_used: usize,
    trial: bool,
    start: String,
    end: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct License {
    user_id: u64,
    subscription_id: String,
    created: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct User {
    account_id: u64,
    user_id: u64,
    enabled: bool,
    email: String,
    roles: Vec<String>,
}

fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected minimized Lucid subscription, licenses and users JSON";
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if !raw["subscription"].is_object()
        || !["users", "licenses"].iter().all(|key| {
            raw[key]
                .as_array()
                .is_some_and(|items| items.iter().all(serde_json::Value::is_object))
        })
    {
        return Err(INVALID);
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

fn utc(value: &str) -> Result<Timestamp> {
    const INVALID: &str = "expected a Lucid UTC timestamp with seconds ending in Z";
    // Jiff also accepts partial times and normalizes :60 to :59. Neither
    // establishes an exact instant for an assignment or term boundary.
    let body = value.strip_suffix('Z').ok_or(INVALID)?;
    let seconds = match body.split_once('.') {
        Some((seconds, digits))
            if (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            seconds
        }
        Some(_) => return Err(INVALID),
        None => body,
    };
    let bytes = seconds.as_bytes();
    if bytes.len() != 19
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[17] > b'5'
    {
        return Err(INVALID);
    }
    value.parse().map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    binding: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let export = snapshot(report)?;
    let captured = utc(&export.captured_at)?;
    let sub = export.subscription;
    let (account, subscription) = binding.split_once('-').ok_or("missing Lucid account")?;
    if !export.complete
        || export.product_scope != policy.plan
        || sub.id != subscription
        || sub.trial
        || sub.licenses_used != export.licenses.len()
        || sub.licenses_used != export.users.len()
        || sub.licenses_used > sub.license_total
        || TimeZone::UTC.to_datetime(captured).date() != date
        || !(utc(&sub.start)?..utc(&sub.end)?).contains(&captured)
    {
        return Err(
            "verify the current paid Lucid Suite subscription, date and complete population",
        );
    }

    let mut grants = BTreeMap::new();
    for grant in export.licenses {
        let created = utc(&grant.created)?;
        let day = TimeZone::UTC.to_datetime(created).date();
        if grant.subscription_id != sub.id
            || created > captured
            || grants.insert(grant.user_id.to_string(), day).is_some()
        {
            return Err("verify each Lucid license grant, subscription ID and assignment date");
        }
    }
    let mut users = BTreeMap::new();
    for user in export.users {
        if user
            .roles
            .iter()
            .any(|role| role.is_empty() || role.trim() != role || role.contains(char::is_control))
        {
            return Err("expected nonempty Lucid administrative role names");
        }
        if user.account_id.to_string() != account
            || !user.enabled
            || user.email.trim() != user.email
            || users.insert(user.user_id.to_string(), user).is_some()
        {
            return Err("expected unique enabled Lucid users for the configured account");
        }
    }

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Lucid roster")?;
    let id = column(fields, "user_id")?;
    let role = column(fields, "member_role")?;
    let assigned = column(fields, &policy.assigned)?;
    let capacity = column(fields, "license_total")?;
    let mut usage = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Lucid roster")?;
        let user = users.remove(&row[id]).ok_or("missing Lucid user")?;
        let day = grants.remove(&row[id]).ok_or("missing Lucid grant")?;
        if row[capacity].parse() != Ok(sub.license_total)
            || row[assigned] != day.to_string()
            || user.roles.is_empty() != (&row[role] == "user")
        {
            return Err("match Lucid capacity, grant dates and administrative roles to the roster");
        }
        let email = UserEmail::parse(&user.email).map_err(|_| "invalid Lucid email")?;
        let item = Usage {
            id: Some(row[id].to_owned()),
            dates: Vec::new(),
        };
        if usage.insert(email, item).is_some() {
            return Err("duplicate Lucid email");
        }
    }
    if !grants.is_empty() || !users.is_empty() {
        return Err("include every assigned Lucid user in the roster");
    }
    Ok(usage)
}
