//! Periodic Fair Billing eligibility, not actual charges or recent activity.
//! <https://docs.slack.dev/reference/methods/team.billableInfo/>

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};

use super::{Finding, Result, Usage};
use crate::UserEmail;

fn slack_id(id: &str) -> bool {
    id.len() > 1
        && id
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub(in crate::apps) fn user_id(id: &str) -> bool {
    id.starts_with(['U', 'W']) && slack_id(id)
}

pub(in crate::apps) fn team_id(id: &str) -> bool {
    id.starts_with('T') && slack_id(id)
}

pub(in crate::apps) fn enterprise_id(id: &str) -> bool {
    id.starts_with('E') && slack_id(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    team_id: String,
    as_of: String,
    all_users: bool,
    excluded_user_ids: Vec<String>,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    cursor: String,
    ok: bool,
    #[serde(deserialize_with = "entries")]
    billable_info: Vec<(String, Status)>,
    response_metadata: Metadata,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    billing_active: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    next_cursor: String,
}

// Preserve repeated user keys so the cross-page uniqueness check sees them.
fn entries<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<(String, Status)>, D::Error> {
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<(String, Status)>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("billing status by Slack user ID")
        }

        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut users = Vec::new();
            while let Some(entry) = map.next_entry()? {
                users.push(entry);
            }
            Ok(users)
        }
    }
    d.deserialize_map(Entries)
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected redacted Slack team.billableInfo pages with named fields";
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        if !page["response_metadata"].is_object()
            || !page["billable_info"]
                .as_object()
                .ok_or(INVALID)?
                .values()
                .all(|s| s.is_object())
        {
            return Err(INVALID);
        }
    }
    drop(raw);
    serde_json::from_slice(report).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    people: &[Finding],
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let export = snapshot(report)?;
    if !export.all_users || export.team_id != account || export.as_of != date.to_string() {
        return Err("confirm the unfiltered Slack workspace billing snapshot and UTC date");
    }
    let mut statuses = BTreeMap::new();
    let mut cursors = BTreeSet::new();
    let mut cursor = String::new();
    for page in export.pages {
        if !page.ok
            || page.cursor != cursor
            || !cursors.insert(page.cursor)
            || page.billable_info.len() > 1000
        {
            return Err("check Slack billing page status, size and cursor chain");
        }
        cursor = page.response_metadata.next_cursor;
        for (id, status) in page.billable_info {
            if !user_id(&id) || statuses.insert(id, status.billing_active).is_some() {
                return Err("invalid or duplicate Slack billing user ID");
            }
        }
    }
    if !cursor.is_empty() || statuses.is_empty() {
        return Err("expected every Slack billing page through the final empty cursor");
    }

    // A false flag can also belong to an enabled paid role. Require an
    // independent exclusion list rather than inferring roles from the flag.
    for id in export.excluded_user_ids {
        if statuses.remove(&id) != Some(false) {
            return Err("confirm each excluded Slack ID is present once and not billing eligible");
        }
    }
    let mut users = BTreeMap::new();
    for person in people {
        let id = person.user_id.as_deref().ok_or("missing Slack user ID")?;
        if person.billing_eligible.is_none() || statuses.remove(id) != person.billing_eligible {
            return Err("match every Slack paid-role ID and billing_active flag to the roster");
        }
        users.insert(
            person.email.clone(),
            Usage {
                id: Some(id.to_owned()),
                dates: Vec::new(),
            },
        );
    }
    if !statuses.is_empty() {
        return Err("reconcile every Slack ID against paid roles and verified exclusions");
    }
    Ok(users)
}
