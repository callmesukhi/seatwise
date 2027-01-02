//! Reconcile Show Many Users responses with independently counted paid seats.
//! <https://developer.zendesk.com/api-reference/ticketing/users/users/#show-many-users>

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column};
use crate::UserEmail;

pub(in crate::apps) const BATCH_SIZE: usize = 100;

pub(in crate::apps) fn subdomain(id: &str) -> bool {
    super::super::collector::valid_account(id)
        && id.len() <= 63
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.bytes().any(|b| b.is_ascii_uppercase())
}

pub(in crate::apps) fn reader_assignment(protected: &str, assigned: Option<Date>) -> Result<()> {
    if !matches!(protected, "true" | "false") || assigned.is_none() {
        return Err("confirm protection and assignment date for every paid Zendesk agent");
    }
    Ok(())
}

#[derive(Deserialize)]
pub(in crate::apps) struct Batch {
    pub(in crate::apps) users: Vec<User>,
}

#[derive(Deserialize)]
pub(in crate::apps) struct User {
    pub(in crate::apps) id: u64,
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

impl User {
    pub(in crate::apps) fn observation(
        self,
        account: &str,
        suspended: bool,
        protected: bool,
        date: Date,
    ) -> Result<(UserEmail, Option<Date>)> {
        // Match the full vendor resource, never follow the supplied URL.
        let url = format!("https://{account}.zendesk.com/api/v2/users/{}", self.id);
        if self.url.strip_suffix(".json").unwrap_or(&self.url) != url
            || !self.active
            || self.shared
            || self.shared_agent
            || !matches!(self.role.as_str(), "agent" | "admin")
            || self.suspended != suspended
        {
            return Err("check Zendesk account, user ID, local staff role and suspension status");
        }
        if !protected
            && (self.role == "admin"
                || self.chat_only
                || self.role_type.is_some()
                || self.custom_role_id.is_some())
        {
            return Err("protect Zendesk admins and special roles; verify all product assignments");
        }
        let email =
            UserEmail::parse(&self.email).map_err(|_| "invalid Zendesk notification email")?;
        let login = self
            .last_login_at
            .and_then(|value| value.parse::<Timestamp>().ok())
            .map(|t| TimeZone::UTC.to_datetime(t).date())
            .filter(|day| *day > jiff::civil::date(1970, 1, 1) && *day <= date);
        Ok((email, login))
    }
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
        if !(1..=BATCH_SIZE).contains(&batch.users.len()) {
            return Err("expected 1 to 100 Zendesk users per response");
        }
        for user in batch.users {
            let id = user.id.to_string();
            let (suspended, protected) = seats
                .remove(&id)
                .ok_or("duplicate or unexpected Zendesk agent ID")?;
            let (email, login) = user.observation(account, suspended, protected, date)?;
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
