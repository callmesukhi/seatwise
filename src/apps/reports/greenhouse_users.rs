//! Offline reconciliation of two minimized active-user listings.
//! <https://harvestdocs.greenhouse.io/reference/get_v3-users>

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use jiff::civil::Date;
use serde::Deserialize;

use super::{Finding, Result, Usage, column};
use crate::UserEmail;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    account: String,
    as_of: String,
    users: Vec<User>,
    non_service_ids: Vec<NonZeroU64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct User {
    id: NonZeroU64,
    primary_email: String,
    deactivated: bool,
    site_admin: bool,
    // Explicit null means no agency; an omitted field proves nothing.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    agency_id: Option<NonZeroU64>,
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let snapshot: Snapshot = crate::apps::parse_named_report(
        report,
        &["users"],
        "expected minimized Greenhouse Harvest v3 users and non_service_ids",
    )?;
    if snapshot.account != account
        || snapshot.as_of != date.to_string()
        || snapshot.users.len() != people.len()
    {
        return Err(
            "verify the Greenhouse organization, export date and complete active user count",
        );
    }
    let mut users = BTreeMap::new();
    for user in snapshot.users {
        if user.deactivated || users.insert(user.id.to_string(), user).is_some() {
            return Err("expected unique, active Greenhouse users including service accounts");
        }
    }
    let mut human = BTreeSet::new();
    for id in snapshot.non_service_ids {
        if !users.contains_key(&id.to_string()) || !human.insert(id) {
            return Err("unknown or duplicate Greenhouse non-service user");
        }
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let header = csv.headers().map_err(|_| "invalid Greenhouse roster")?;
    let role = column(header, "member_role")?;
    let agency = column(header, "agency_user")?;
    let service = column(header, "service_account")?;
    let mut usage = BTreeMap::new();
    for (row, person) in csv.records().zip(people) {
        let row = row.map_err(|_| "invalid Greenhouse roster")?;
        let id = person
            .user_id
            .as_ref()
            .ok_or("missing Greenhouse user ID")?;
        let user = users.remove(id).ok_or("missing Greenhouse user")?;
        if user.primary_email.trim() != user.primary_email
            || UserEmail::parse(&user.primary_email).ok().as_ref() != Some(&person.email)
            || user.site_admin != (&row[role] == "site-admin")
            || user.agency_id.is_some() != (&row[agency] == "true")
            || human.contains(&user.id) != (&row[service] == "false")
        {
            return Err(
                "reconcile Greenhouse IDs, primary emails, Site Admin, agency and service flags",
            );
        }
        usage.insert(
            person.email.clone(),
            Usage {
                id: Some(id.clone()),
                dates: Vec::new(),
            },
        );
    }
    Ok(usage)
}
