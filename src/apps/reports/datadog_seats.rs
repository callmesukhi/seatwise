//! Minimized Datadog Seats v2 pages, not an activity or billing report.
//! <https://docs.datadoghq.com/api/latest/seats/get-users-with-seats/>

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use jiff::{civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Policy, Result, Usage, column, exact_utc};
use crate::{UserEmail, apps::membership::DATADOG_SKU};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    account: String,
    captured_at: String,
    product_code: String,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    data: Vec<Seat>,
    meta: Meta,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    limit: NonZeroUsize,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    cursor: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seat {
    id: String,
    r#type: String,
    attributes: Attributes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attributes {
    email: String,
    assigned_at: String,
}

fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    const INVALID: &str =
        "expected minimized Datadog Seats pages with named fields and cursor metadata";
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        if !page["meta"].is_object()
            || page["data"]
                .as_array()
                .ok_or(INVALID)?
                .iter()
                .any(|seat| !seat["attributes"].is_object())
        {
            return Err(INVALID);
        }
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let export = snapshot(report)?;
    let captured =
        exact_utc(&export.captured_at).ok_or("expected a UTC Datadog capture timestamp")?;
    if export.account != account
        || export.product_code != DATADOG_SKU
        || TimeZone::UTC.to_datetime(captured).date() != date
    {
        return Err(
            "check the Datadog organization, Incident Response product code and capture day",
        );
    }

    let pages = &export.pages;
    let limit = pages
        .first()
        .ok_or("missing Datadog seat pages")?
        .meta
        .limit;
    let mut cursors = BTreeSet::new();
    let mut expected = None;
    let mut assignments = BTreeMap::new();
    for (index, page) in pages.iter().enumerate() {
        let next = page.meta.next_cursor.as_deref();
        if page.meta.cursor.as_deref() != expected
            || next.is_some() != (index + 1 < pages.len())
            || next.is_some_and(|key| !crate::apps::valid_key(key) || !cursors.insert(key))
            || page.meta.limit != limit
            || !(1..=limit.get()).contains(&page.data.len())
        {
            return Err("expected every Datadog seat page in order with matching cursor labels");
        }
        expected = next;
        for seat in &page.data {
            let attrs = &seat.attributes;
            let assigned =
                exact_utc(&attrs.assigned_at).ok_or("invalid Datadog assignment timestamp")?;
            if seat.r#type != "seat-users"
                || assigned > captured
                || attrs.email.trim() != attrs.email
                || assignments
                    .insert(
                        seat.id.as_str(),
                        (&attrs.email, TimeZone::UTC.to_datetime(assigned).date()),
                    )
                    .is_some()
            {
                return Err("verify unique Datadog seat users and assignment times at capture");
            }
        }
    }

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Datadog roster")?;
    let id = column(fields, "user_id")?;
    let assigned = column(fields, &policy.assigned)?;
    let mut users = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Datadog roster")?;
        let (email, day) = assignments
            .remove(&row[id])
            .ok_or("missing Datadog seat user")?;
        if row[assigned] != day.to_string() {
            return Err("reconcile Datadog assignment dates against Seat Management");
        }
        let email = UserEmail::parse(email).map_err(|_| "invalid Datadog seat email")?;
        let usage = Usage {
            id: Some(row[id].to_owned()),
            dates: Vec::new(),
        };
        if users.insert(email, usage).is_some() {
            return Err("duplicate Datadog seat email");
        }
    }
    if !assignments.is_empty() {
        return Err("include every Datadog bundle seat in the independent roster");
    }
    Ok(users)
}
