//! Join saved Show Many Users responses to independently counted paid seats.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column};
use crate::UserEmail;

#[derive(Deserialize)]
struct Batch {
    users: Vec<User>,
}

#[derive(Deserialize)]
struct User {
    id: u64,
    url: String,
    email: String,
    active: bool,
    suspended: bool,
    role: String,
    role_type: Option<u64>,
    custom_role_id: Option<u64>,
    #[serde(default)]
    chat_only: bool,
    #[serde(default)]
    shared: bool,
    #[serde(default)]
    shared_agent: bool,
    last_login_at: Option<String>,
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid Zendesk roster")?;
    let id = column(fields, "user_id")?;
    let suspended = column(fields, "suspended")?;
    let protected = column(fields, &policy.protected)?;
    let mut seats = BTreeMap::new();
    for row in input.records() {
        let row = row.map_err(|_| "invalid Zendesk assignment")?;
        seats.insert(
            row[id].to_owned(),
            (&row[suspended] == "true", &row[protected] == "true"),
        );
    }

    let mut users = BTreeMap::new();
    for batch in serde_json::Deserializer::from_slice(report).into_iter::<Batch>() {
        let batch = batch.map_err(|_| "invalid Zendesk Show Many Users JSON")?;
        if !(1..=100).contains(&batch.users.len()) {
            return Err("expected 1 to 100 Zendesk users per response");
        }
        for user in batch.users {
            let id = user.id.to_string();
            let (suspended, protected) = seats
                .remove(&id)
                .ok_or("duplicate or unexpected Zendesk agent ID")?;
            // Match the full vendor resource, never follow the supplied URL.
            let url = format!("https://{account}.zendesk.com/api/v2/users/{id}");
            if user.url.strip_suffix(".json").unwrap_or(&user.url) != url
                || !user.active
                || user.shared
                || user.shared_agent
                || !matches!(user.role.as_str(), "agent" | "admin")
                || user.suspended != suspended
            {
                return Err(
                    "check Zendesk account, user ID, local staff role and suspension status",
                );
            }
            if !protected
                && (user.role == "admin"
                    || user.chat_only
                    || user.role_type.is_some()
                    || user.custom_role_id.is_some())
            {
                return Err(
                    "protect Zendesk admins and special roles; verify all product assignments",
                );
            }
            let email =
                UserEmail::parse(&user.email).map_err(|_| "invalid Zendesk notification email")?;
            let login = user
                .last_login_at
                .and_then(|value| value.parse::<Timestamp>().ok())
                .map(|t| TimeZone::UTC.to_datetime(t).date())
                .filter(|day| *day <= date);
            let usage = Usage {
                id: Some(id),
                dates: vec![login],
            };
            if users.insert(email, usage).is_some() {
                return Err("duplicate Zendesk notification email");
            }
        }
    }
    if !seats.is_empty() {
        return Err("missing Zendesk users; include all paid seats in the saved responses");
    }
    Ok(users)
}
