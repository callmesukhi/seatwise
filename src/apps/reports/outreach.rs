//! Reconcile counted Outreach users pages against the entire independent roster.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column, evidence};
use crate::{UserEmail, apps::grants::valid_user_id};

pub(in crate::apps) fn validate(account: Option<&str>, policy: &Policy) -> Result<()> {
    if account.is_none_or(str::is_empty)
        || policy.licenses.values().any(|rule| {
            !matches!(
                rule.inactive,
                evidence::Action::Keep | evidence::Action::Review
            ) || rule.requires.is_some()
        })
    {
        return Err(
            "Outreach users require an account and only keep or review rules for standalone seats",
        );
    }
    Ok(())
}

#[derive(Deserialize)]
struct Page {
    data: Vec<User>,
    meta: Meta,
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Meta {
    count: usize,
    count_truncated: bool,
}

#[derive(Deserialize)]
struct Links {
    next: Option<String>,
}

#[derive(Deserialize)]
struct User {
    id: u64,
    #[serde(rename = "type")]
    kind: String,
    attributes: Attributes,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attributes {
    user_guid: String,
    email: String,
    locked: bool,
    current_sign_in_at: Option<String>,
    last_sign_in_at: Option<String>,
}

impl Attributes {
    fn latest(&self, assigned: Option<Date>, date: Date) -> Option<Date> {
        let current = self
            .current_sign_in_at
            .as_ref()?
            .parse::<Timestamp>()
            .ok()?;
        // lastSignInAt is the previous sign-in, never a fallback for the latest.
        if let Some(previous) = &self.last_sign_in_at {
            if previous.parse::<Timestamp>().ok()? > current {
                return None;
            }
        }
        let day = TimeZone::UTC.to_datetime(current).date();
        (assigned? <= day && day <= date).then_some(day)
    }
}

type Roster = BTreeMap<String, (UserEmail, Option<Date>)>;
const INVALID: &str = "invalid Outreach users JSON; include count and required attributes";

pub(in crate::apps) struct Snapshot {
    date: Date,
    remaining: Roster,
    verified: Roster,
    resources: BTreeSet<u64>,
    more: bool,
}

impl Snapshot {
    pub(in crate::apps) fn new(date: Date, remaining: Roster) -> Self {
        Self {
            date,
            remaining,
            verified: BTreeMap::new(),
            resources: BTreeSet::new(),
            more: true,
        }
    }

    #[cfg(feature = "cli")]
    pub(in crate::apps) fn page(&mut self, bytes: &[u8]) -> Result<Option<String>> {
        self.accept(serde_json::from_slice(bytes).map_err(|_| INVALID)?, bytes)
    }

    fn accept(&mut self, raw: serde_json::Value, bytes: &[u8]) -> Result<Option<String>> {
        // Require named records, then decode the original bytes to reject duplicate fields.
        if raw.get("errors").is_some()
            || !raw["meta"].is_object()
            || raw.get("links").is_some_and(|v| !v.is_object())
            || !raw["data"]
                .as_array()
                .ok_or(INVALID)?
                .iter()
                .all(|u| u["attributes"].is_object())
        {
            return Err(INVALID);
        }
        drop(raw);
        let page: Page = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if !self.more
            || page.data.is_empty()
            || page.meta.count_truncated
            || page.meta.count != self.remaining.len() + self.verified.len()
        {
            return Err("expected complete counted Outreach pages matching all unlocked seats");
        }
        let next = page.links.and_then(|l| l.next);
        for user in page.data {
            let a = user.attributes;
            if user.kind != "user"
                || user.id == 0
                || !self.resources.insert(user.id)
                || a.locked
                || !valid_user_id(&a.user_guid)
            {
                return Err("expected distinct unlocked Outreach users with stable IDs");
            }
            let (email, assigned) = self
                .remaining
                .remove(&a.user_guid)
                .ok_or("unexpected or duplicate Outreach user GUID")?;
            if UserEmail::parse(&a.email).map_err(|_| "invalid Outreach user email")? != email {
                return Err("Outreach GUID and roster email do not match");
            }
            let last = a.latest(assigned, self.date);
            self.verified.insert(a.user_guid, (email, last));
        }
        self.more = !self.remaining.is_empty();
        if self.more != next.is_some() {
            return Err("Outreach pagination disagrees with the unlocked roster");
        }
        Ok(next)
    }

    pub(in crate::apps) fn finish(self) -> Result<Roster> {
        if self.more {
            return Err("incomplete Outreach users snapshot");
        }
        Ok(self.verified)
    }
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid roster")?;
    let id = column(fields, "user_id")?;
    let assigned = column(fields, &policy.assigned)?;
    let email = column(fields, &policy.email)?;
    let mut seats = BTreeMap::new();
    for row in input.records() {
        let row = row.map_err(|_| "invalid roster")?;
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid roster email")?;
        seats.insert(
            row[id].to_owned(),
            (principal, evidence::date(&row[assigned], date)),
        );
    }
    let mut snapshot = Snapshot::new(date, seats);
    let mut pages = serde_json::Deserializer::from_slice(report).into_iter::<serde_json::Value>();
    let mut start = 0;
    while let Some(page) = pages.next() {
        let end = pages.byte_offset();
        snapshot.accept(page.map_err(|_| INVALID)?, &report[start..end])?;
        start = end;
    }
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
