//! Read locally saved users pages. Never follow links from the supplied JSON.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column, evidence};
use crate::{UserEmail, apps::grants::valid_user_id};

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
    let mut seats = BTreeMap::new();
    for row in input.records() {
        let row = row.map_err(|_| "invalid roster")?;
        seats.insert(row[id].to_owned(), evidence::date(&row[assigned], date));
    }
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut more = true;
    let total = seats.len();
    for page in serde_json::Deserializer::from_slice(report).into_iter::<Page>() {
        let page =
            page.map_err(|_| "invalid Outreach users JSON; include count and required attributes")?;
        if !more || page.data.is_empty() || page.meta.count_truncated || page.meta.count != total {
            return Err("expected complete counted Outreach pages matching all unlocked seats");
        }
        more = page.links.and_then(|l| l.next).is_some();
        for user in page.data {
            let a = user.attributes;
            if user.kind != "user"
                || user.id == 0
                || !ids.insert(user.id)
                || a.locked
                || !valid_user_id(&a.user_guid)
            {
                return Err("expected distinct unlocked Outreach users with stable IDs");
            }
            let assigned = seats
                .remove(&a.user_guid)
                .ok_or("unexpected or duplicate Outreach user GUID")?;
            let email = UserEmail::parse(&a.email).map_err(|_| "invalid Outreach user email")?;
            let usage = Usage {
                dates: vec![a.latest(assigned, date)],
                id: Some(a.user_guid),
            };
            if users.insert(email, usage).is_some() {
                return Err("duplicate Outreach user email");
            }
        }
    }
    if more || !seats.is_empty() {
        return Err("incomplete Outreach users snapshot");
    }
    Ok(users)
}
