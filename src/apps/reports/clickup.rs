//! Reconcile Workspace seats and Enterprise Get User responses. Saved reports
//! need the Workspace ID and UTC date because the responses omit both.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, de::IgnoredAny};

use super::{Result, Usage, column};
use crate::UserEmail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    team_id: String,
    as_of: String,
    seats: Seats,
    users: Vec<Response>,
}

#[derive(Deserialize, PartialEq, Eq)]
pub(in crate::apps) struct Seats {
    members: Members,
    guests: Guests,
}

#[derive(Deserialize, PartialEq, Eq)]
struct Members {
    filled_members_seats: u32,
    total_member_seats: u32,
    empty_member_seats: u32,
}

#[derive(Deserialize, PartialEq, Eq)]
struct Guests {
    filled_guest_seats: u32,
}

#[derive(Deserialize)]
pub(in crate::apps) struct Response {
    member: Member,
}

#[derive(Deserialize)]
struct Member {
    user: User,
}

#[derive(Deserialize)]
struct User {
    id: u64,
    email: String,
    role: u8,
    custom_role: Option<IgnoredAny>,
    role_subtype: Option<IgnoredAny>,
    date_joined: String,
    last_active: Option<String>,
}

fn instant(value: &str) -> Option<Timestamp> {
    // Reject Unix seconds rather than dating recent usage to 1970.
    if value.len() != 13 || value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Timestamp::from_millisecond(value.parse().ok()?).ok()
}

impl Seats {
    pub(in crate::apps) fn check_members(&self, count: usize) -> Result<()> {
        let seats = &self.members;
        if seats
            .filled_members_seats
            .checked_add(seats.empty_member_seats)
            != Some(seats.total_member_seats)
            || count != seats.filled_members_seats as usize
        {
            return Err(
                "reconcile ClickUp filled, empty and total member seats with Get User responses",
            );
        }
        Ok(())
    }

    pub(in crate::apps) fn check_guests(&self, count: &str) -> Result<()> {
        if count.parse::<u32>().ok() != Some(self.guests.filled_guest_seats) {
            return Err("ClickUp filled guest seats do not match the independent count");
        }
        Ok(())
    }
}

impl Response {
    pub(in crate::apps) fn activity(
        self,
        id: &str,
        expected: &str,
        work: Option<Date>,
        date: Date,
    ) -> Result<(UserEmail, Option<Date>)> {
        let user = self.member.user;
        if user.id.to_string() != id {
            return Err("ClickUp response does not match the requested member");
        }
        let role = match user.role {
            1 => "owner",
            2 => "admin",
            3 => "member",
            _ => return Err("unsupported ClickUp member role"),
        };
        if expected != role || user.custom_role.is_some() || user.role_subtype.is_some() {
            return Err("expected unique ClickUp IDs and matching standard Workspace roles");
        }
        let email = UserEmail::parse(&user.email).map_err(|_| "invalid ClickUp email")?;
        let joined = instant(&user.date_joined)
            .filter(|t| TimeZone::UTC.to_datetime(*t).date() <= date)
            .ok_or("verify ClickUp membership and date joined; do not include invitations")?;
        if work.is_some_and(|day| day < TimeZone::UTC.to_datetime(joined).date()) {
            return Err(
                "ClickUp work predates Workspace membership; check the source or leave it blank",
            );
        }
        let last = user
            .last_active
            .as_deref()
            .and_then(instant)
            .filter(|t| *t >= joined)
            .map(|t| TimeZone::UTC.to_datetime(t).date())
            .filter(|day| *day <= date);
        Ok((email, last))
    }
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let snapshot: Snapshot = serde_json::from_slice(report)
        .map_err(|_| "expected a ClickUp seats snapshot and joined Get User responses")?;
    if snapshot.team_id != account || snapshot.as_of != date.to_string() {
        return Err("ClickUp Workspace ID or export date does not match");
    }
    snapshot.seats.check_members(snapshot.users.len())?;

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid ClickUp roster")?;
    let id = column(fields, "user_id")?;
    let role = column(fields, "member_role")?;
    let guests = column(fields, "guest_seats")?;
    let work = column(fields, "last_workspace_work")?;
    let mut assignments = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid ClickUp assignment")?;
        snapshot.seats.check_guests(&row[guests])?;
        assignments.insert(
            row[id].to_owned(),
            (
                row[role].to_owned(),
                super::evidence::date(&row[work], date),
            ),
        );
    }

    let mut users = BTreeMap::new();
    for response in snapshot.users {
        let id = response.member.user.id.to_string();
        let (expected, work) = assignments
            .remove(&id)
            .ok_or("duplicate or unexpected ClickUp user ID")?;
        let (email, last) = response.activity(&id, &expected, work, date)?;
        let usage = Usage {
            id: Some(id),
            dates: vec![last],
        };
        if users.insert(email, usage).is_some() {
            return Err("duplicate ClickUp email");
        }
    }
    if !assignments.is_empty() {
        return Err("missing ClickUp member responses");
    }
    Ok(users)
}
