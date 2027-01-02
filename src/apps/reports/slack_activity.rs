//! Slack Enterprise+ organization analytics. Join the two independent pagers by ID.
//! <https://docs.slack.dev/reference/methods/admin.analytics.members.activity/>
//! <https://docs.slack.dev/reference/methods/admin.analytics.members.metadata/>

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Deserializer, de::IgnoredAny};

use super::{Policy, Result, Usage, column, evidence};
use crate::{UserEmail, apps::usage::utc};

pub(in crate::apps) const DAYS: u32 = 90;
const INVALID: &str = "expected minimized Slack organization metadata and activity pages";
const ROSTER: &str = "Slack members must match the complete verified full-member roster";
const HISTORY: &str = "expected the latest completed Slack analytics day with 90 days available";

pub(in crate::apps) fn completed(day: Date) -> Result<()> {
    if day >= crate::people::today() {
        return Err(HISTORY);
    }
    Ok(())
}

// Slack omits absent fields, including the final cursor. Null is not a terminal page.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    enterprise_id: String,
    as_of: String,
    metadata: Vec<Page<Profile>>,
    activity: Vec<Page<Activity>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::apps) struct Page<T> {
    #[serde(default, deserialize_with = "present")]
    cursor: Option<String>,
    ok: bool,
    total_count: usize,
    members: Vec<T>,
    #[serde(default, deserialize_with = "present")]
    response_metadata: Option<Next>,
    #[serde(default, deserialize_with = "present")]
    date: Option<String>,
    #[serde(default, deserialize_with = "present")]
    available_date_range: Option<Range>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Next {
    next_cursor: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Range {
    start_date: String,
    end_date: String,
}

#[derive(Deserialize)]
struct Identity {
    user_id: String,
    enterprise_id: String,
    team_id: String,
    date_created: i64,
    // The live endpoints have no field selection. Never save unrelated profile data.
    #[serde(flatten)]
    extra: BTreeMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
pub(in crate::apps) struct Profile {
    email: String,
    #[serde(flatten)]
    identity: Identity,
}

#[derive(Deserialize)]
pub(in crate::apps) struct Activity {
    account_type: String,
    is_restricted: bool,
    is_ultra_restricted: bool,
    is_primary_owner: bool,
    is_owner: bool,
    is_admin: bool,
    active_day_count: u8,
    message_count: u64,
    #[serde(default, deserialize_with = "present")]
    date_last_active: Option<i64>,
    #[serde(flatten)]
    identity: Identity,
}

fn day(seconds: i64, end: Date) -> Result<Date> {
    utc(Timestamp::from_second(seconds).map_err(|_| INVALID)?, end)?.ok_or(INVALID)
}

impl Activity {
    fn role(&self) -> Result<&'static str> {
        if self.account_type != "member" || self.is_restricted || self.is_ultra_restricted {
            return Err(ROSTER);
        }
        Ok(if self.is_primary_owner {
            "primary-owner"
        } else if self.is_owner {
            "owner"
        } else if self.is_admin {
            "admin"
        } else {
            "member"
        })
    }

    fn last(&self, end: Date, assigned: Date) -> Result<Option<Date>> {
        let last = self.date_last_active.map(|t| day(t, end)).transpose()?;
        if let Some(date) = last {
            if !crate::audit::recent(date, end, DAYS)
                || date < day(self.identity.date_created, end)?
            {
                return Err("Slack Last active is outside the verified member history");
            }
        }
        match self.active_day_count {
            // Reading without posting also counts. Never turn a zero into a dated event.
            1 if last.is_none_or(|d| d == end) => Ok(Some(end)),
            0 if self.message_count == 0 && last != Some(end) => {
                Ok(last.filter(|&d| d >= assigned))
            }
            _ => Err("Slack active day, messages and Last active disagree"),
        }
    }
}

struct Seat {
    email: UserEmail,
    assigned: Date,
    role: String,
    created: Option<i64>,
}

type Verified = BTreeMap<String, (UserEmail, Option<Date>)>;

pub(in crate::apps) struct Snapshot<'a> {
    account: &'a str,
    date: Date,
    seats: BTreeMap<String, Seat>,
    profiles: usize,
    verified: Verified,
    range: Option<Range>,
}

impl<'a> Snapshot<'a> {
    pub(in crate::apps) fn new(account: &'a str, date: Date) -> Result<Self> {
        completed(date)?;
        Ok(Self {
            account,
            date,
            seats: BTreeMap::new(),
            profiles: 0,
            verified: Verified::new(),
            range: None,
        })
    }

    pub(in crate::apps) fn add(
        &mut self,
        id: &str,
        email: UserEmail,
        assigned: &str,
        role: &str,
    ) -> Result<()> {
        let seat = Seat {
            email,
            assigned: evidence::date(assigned, self.date).ok_or(ROSTER)?,
            role: role.to_owned(),
            created: None,
        };
        if self.seats.insert(id.to_owned(), seat).is_some() {
            return Err(ROSTER);
        }
        Ok(())
    }

    fn check_scope(&self, member: &Identity, offline: bool) -> Result<()> {
        if member.enterprise_id != self.account || member.team_id != self.account {
            return Err(
                "expected organization-wide Slack analytics for the configured Enterprise ID",
            );
        }
        if offline && !member.extra.is_empty() {
            return Err(INVALID);
        }
        Ok(())
    }

    pub(in crate::apps) fn metadata(
        &mut self,
        page: Page<Profile>,
        cursor: Option<&str>,
    ) -> Result<Option<String>> {
        if page.date.is_some() || page.available_date_range.is_some() {
            return Err(INVALID);
        }
        let next = page.check(self.seats.len(), cursor)?;
        let end = self.date;
        for member in page.members {
            let identity = member.identity;
            self.check_scope(&identity, cursor.is_some())?;
            let seat = self.seats.get_mut(&identity.user_id).ok_or(ROSTER)?;
            if seat.created.replace(identity.date_created).is_some()
                || day(identity.date_created, end)? > seat.assigned
                || UserEmail::parse(&member.email).map_err(|_| ROSTER)? != seat.email
            {
                return Err(ROSTER);
            }
            self.profiles += 1;
        }
        if next.is_some() != (self.profiles < self.seats.len()) {
            return Err(ROSTER);
        }
        Ok(next)
    }

    pub(in crate::apps) fn activity(
        &mut self,
        page: Page<Activity>,
        cursor: Option<&str>,
    ) -> Result<Option<String>> {
        let next = page.check(self.profiles, cursor)?;
        let end = self.date;
        let range = page.available_date_range.ok_or(HISTORY)?;
        let start = evidence::date(&range.start_date, end).ok_or(HISTORY)?;
        if page.date.as_ref() != Some(&range.end_date)
            || range.end_date != end.to_string()
            || crate::audit::recent(start, end, DAYS - 1)
            || self
                .range
                .as_ref()
                .is_some_and(|previous| previous != &range)
        {
            return Err(HISTORY);
        }
        self.range = Some(range);
        for member in page.members {
            self.check_scope(&member.identity, cursor.is_some())?;
            let seat = self.seats.remove(&member.identity.user_id).ok_or(ROSTER)?;
            if seat.created != Some(member.identity.date_created) || member.role()? != seat.role {
                return Err(ROSTER);
            }
            let last = member.last(end, seat.assigned)?;
            self.verified
                .insert(member.identity.user_id, (seat.email, last));
        }
        if next.is_some() == self.seats.is_empty() {
            return Err(ROSTER);
        }
        Ok(next)
    }

    pub(in crate::apps) fn finish(self) -> Result<Verified> {
        if !self.seats.is_empty() || self.verified.is_empty() {
            return Err(ROSTER);
        }
        Ok(self.verified)
    }
}

impl<T> Page<T> {
    fn check(&self, count: usize, cursor: Option<&str>) -> Result<Option<String>> {
        if !self.ok
            || self.cursor.as_deref() != cursor
            || self.total_count != count
            || !(1..=500).contains(&self.members.len())
        {
            return Err(ROSTER);
        }
        let next = self
            .response_metadata
            .as_ref()
            .map(|m| m.next_cursor.clone());
        if next.as_ref().is_some_and(|c| {
            c.is_empty() || c.len() > 512 || !c.bytes().all(|b| b.is_ascii_graphic())
        }) {
            return Err("invalid Slack analytics cursor");
        }
        Ok(next)
    }
}

fn replay<T>(
    pages: Vec<Page<T>>,
    mut accept: impl FnMut(Page<T>, Option<&str>) -> Result<Option<String>>,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut cursor = Some(String::new());
    for page in pages {
        let current = cursor.ok_or(INVALID)?;
        cursor = accept(page, Some(&current))?;
        if !seen.insert(current) {
            return Err(INVALID);
        }
    }
    if cursor.is_some() {
        return Err("incomplete Slack analytics pages");
    }
    Ok(())
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    // Serde also accepts positional structs. Require named records before decoding
    // the original bytes, so duplicate keys cannot be collapsed by a JSON map.
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    for name in ["metadata", "activity"] {
        for page in raw[name].as_array().ok_or(INVALID)? {
            if !page.is_object()
                || !page["members"]
                    .as_array()
                    .is_some_and(|members| members.iter().all(serde_json::Value::is_object))
                || page
                    .get("response_metadata")
                    .is_some_and(|m| !m.is_object())
                || page
                    .get("available_date_range")
                    .is_some_and(|r| !r.is_object())
            {
                return Err(INVALID);
            }
        }
    }
    drop(raw);
    let export: Export = serde_json::from_slice(report).map_err(|_| INVALID)?;
    if export.enterprise_id != account || export.as_of != date.to_string() {
        return Err("Slack analytics organization or snapshot date does not match");
    }
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let headers = input.headers().map_err(|_| ROSTER)?;
    let id = column(headers, "user_id")?;
    let email = column(headers, &policy.email)?;
    let assigned = column(headers, &policy.assigned)?;
    let role = column(headers, "member_role")?;
    let mut snapshot = Snapshot::new(account, date)?;
    for row in input.records() {
        let row = row.map_err(|_| ROSTER)?;
        snapshot.add(
            &row[id],
            UserEmail::parse(&row[email]).map_err(|_| ROSTER)?,
            &row[assigned],
            &row[role],
        )?;
    }
    replay(export.metadata, |page, cursor| {
        snapshot.metadata(page, cursor)
    })?;
    replay(export.activity, |page, cursor| {
        snapshot.activity(page, cursor)
    })?;
    Ok(snapshot
        .finish()?
        .into_iter()
        .map(|(id, (email, last))| {
            (
                email,
                Usage {
                    id: Some(id),
                    dates: vec![last],
                },
            )
        })
        .collect())
}
