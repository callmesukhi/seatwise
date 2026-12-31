//! Operator-redacted Enterprise Scale snapshots for a single non-Hub account.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Result, Usage, column};
use crate::{UserEmail, apps::membership::airtable_id};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    as_of: String,
    enterprise: Enterprise,
    batches: Vec<Batch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Enterprise {
    id: String,
    root_enterprise_account_id: String,
    descendant_enterprise_account_ids: Vec<String>,
    user_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Batch {
    enterprise_account_id: String,
    users: Vec<User>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct User {
    id: String,
    state: String,
    license_type: String,
    is_service_account: bool,
    #[serde(default)]
    is_agent_user: bool,
    is_admin: Option<bool>,
    email: Option<String>,
    #[serde(default)]
    last_activity_time: Activity,
}

// Editors must retain the field, including explicit nulls. Redact it for everyone else.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Activity {
    Recorded(String),
    Unknown,
    #[default]
    #[serde(skip)]
    Redacted,
}

impl Activity {
    fn day(&self, date: Date) -> Result<Option<Date>> {
        let value = match self {
            Self::Recorded(value) => value,
            Self::Unknown => return Ok(None),
            Self::Redacted => return Err("retain lastActivityTime for every Airtable Editor"),
        };
        let instant = value
            .parse::<Timestamp>()
            .map_err(|_| "invalid Airtable activity timestamp")?;
        let day = TimeZone::UTC.to_datetime(instant).date();
        if day > date {
            return Err("Airtable activity follows the export date");
        }
        Ok(Some(day))
    }
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let snapshot: Snapshot = serde_json::from_slice(report)
        .map_err(|_| "expected redacted Airtable enterprise and user batches")?;
    let org = snapshot.enterprise;
    if org.id != account
        || org.root_enterprise_account_id != account
        || !org.descendant_enterprise_account_ids.is_empty()
        || snapshot.as_of != date.to_string()
    {
        return Err("check Airtable export date and non-Hub root account");
    }
    let mut remaining = BTreeSet::new();
    for id in &org.user_ids {
        if !airtable_id(id, "usr") || !remaining.insert(id.as_str()) {
            return Err("invalid or duplicate Airtable enterprise user ID");
        }
    }
    let mut editors = BTreeMap::new();
    let mut viewers = 0;
    let mut portals = 0;
    for batch in snapshot.batches {
        if batch.enterprise_account_id != account || batch.users.is_empty() {
            return Err("empty Airtable user batch or wrong request account");
        }
        for user in batch.users {
            if !remaining.remove(user.id.as_str())
                || user.state != "provisioned"
                || user.is_service_account
                || user.is_agent_user
            {
                return Err(
                    "expected each provisioned Airtable person exactly once, without service or agent accounts",
                );
            }
            if user.license_type != "editor"
                && (user.email.is_some()
                    || user.is_admin.is_some()
                    || !matches!(user.last_activity_time, Activity::Redacted))
            {
                return Err("redact Airtable email, admin status and activity for non-Editors");
            }
            match user.license_type.as_str() {
                "viewer" | "viewerRestricted" => viewers += 1,
                "portalEditor" => portals += 1,
                "editor" => {
                    editors.insert(user.id.clone(), user);
                }
                _ => return Err("unsupported Airtable license type; reconcile the billing model"),
            }
        }
    }
    if !remaining.is_empty() {
        return Err("missing Airtable enterprise users");
    }

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Airtable roster")?;
    let id = column(fields, "user_id")?;
    let role = column(fields, "member_role")?;
    let viewer_count = column(fields, "active_viewers")?;
    let portal_count = column(fields, "portal_editors")?;
    let mut usage = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Airtable assignment")?;
        let user = editors.remove(&row[id]).ok_or("missing Airtable Editor")?;
        if user.is_admin != Some(&row[role] == "admin")
            || row[viewer_count].parse::<usize>().ok() != Some(viewers)
            || row[portal_count].parse::<usize>().ok() != Some(portals)
        {
            return Err("Airtable admin status, Viewer or Portal Editor count does not match");
        }
        let email = UserEmail::parse(user.email.as_deref().unwrap_or_default())
            .map_err(|_| "missing or invalid Airtable Editor email")?;
        let last = user.last_activity_time.day(date)?;
        if usage
            .insert(
                email,
                Usage {
                    id: Some(user.id),
                    dates: vec![last],
                },
            )
            .is_some()
        {
            return Err("duplicate Airtable Editor email");
        }
    }
    if !editors.is_empty() {
        return Err("Airtable Editors missing from the independent roster");
    }
    Ok(usage)
}
