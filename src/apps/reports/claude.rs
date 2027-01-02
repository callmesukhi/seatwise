//! Minimized, unfiltered Enterprise Analytics rollups. Organization and range
//! come from the collector; activity rows never establish seat ownership.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::{Result, Usage};
use crate::UserEmail;

pub(super) const MAX_DAYS: u32 = 366;

pub(in crate::apps) fn check_period(end: Date, period: u32) -> Result<()> {
    let available = (end - jiff::civil::date(2026, 1, 1)).get_days();
    if end >= crate::people::today() || i64::from(available) + 1 < i64::from(period) {
        return Err(
            "use completed UTC days of Claude activity starting no earlier than 2026-01-01",
        );
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    organization_id: String,
    starting_date: String,
    ending_date: String,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    // Require explicit null at the two ends of the cursor chain.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    page: Option<String>,
    data: Vec<Activity>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next_page: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Activity {
    user: User,
    #[serde(rename = "distinct_user_count")]
    _ungrouped: (),
    // An omitted field can mean last-activity reporting is unavailable.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    last_activity_date: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::apps) struct User {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    email_address: String,
}

impl User {
    pub(in crate::apps) fn observation(
        self,
        last: Option<String>,
        start: Date,
        end: Date,
    ) -> Result<(String, UserEmail, Option<Date>)> {
        if self.kind != "user" {
            return Err("expected individual Claude users, not groups");
        }
        let email =
            UserEmail::parse(&self.email_address).map_err(|_| "invalid Claude user email")?;
        let day = last
            .map(|value| {
                super::evidence::date(&value, end)
                    .filter(|&day| day >= start)
                    .ok_or("invalid Claude activity date or outside the requested UTC range")
            })
            .transpose()?;
        Ok((self.id, email, day))
    }
}

fn snapshot(bytes: &[u8]) -> Result<Report> {
    const INVALID: &str =
        "expected minimized Claude per-user pages with explicit last_activity_date and cursors";
    // Reject positional structs, then decode the original bytes to catch duplicate fields.
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        for row in page["data"].as_array().ok_or(INVALID)? {
            if !row["user"].is_object() {
                return Err(INVALID);
            }
        }
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    account: &str,
    end: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_period(end, period)?;
    let report = snapshot(report)?;
    let start =
        super::evidence::date(&report.starting_date, end).ok_or("invalid Claude starting_date")?;
    let until = end.tomorrow().map_err(|_| "invalid Claude period end")?;
    if report.organization_id != account
        || report.ending_date != until.to_string()
        || i64::from((end - start).get_days()) + 1 != i64::from(period)
    {
        return Err("Claude organization or UTC bounds do not match the roster and period");
    }

    let mut users = BTreeMap::new();
    let mut cursors = BTreeSet::new();
    let mut expected = None;
    for page in report.pages {
        if (!users.is_empty() && expected.is_none())
            || page.page != expected
            || !(1..=1000).contains(&page.data.len())
        {
            return Err("expected consecutive Claude Analytics pages of 1 to 1000 users");
        }
        expected = page.next_page;
        if let Some(cursor) = &expected {
            if cursor.trim().is_empty() || !cursors.insert(cursor.clone()) {
                return Err("invalid or repeated Claude page cursor");
            }
        }
        for row in page.data {
            let (id, email, day) = row.user.observation(row.last_activity_date, start, end)?;
            let usage = Usage {
                id: Some(id),
                dates: vec![day],
            };
            if users.insert(email, usage).is_some() {
                return Err("duplicate Claude user in activity rollup");
            }
        }
    }
    if users.is_empty() || expected.is_some() {
        return Err("incomplete Claude Analytics report");
    }
    Ok(users)
}
