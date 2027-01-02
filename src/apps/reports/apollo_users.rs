//! Offline identity check for <https://docs.apollo.io/reference/get-a-list-of-users>.
//! The users endpoint does not establish paid status, role semantics or work.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::{Finding, Result, Usage, column};
use crate::{UserEmail, apps::membership::apollo_id};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    as_of: String,
    billing_managers: Vec<Manager>,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manager {
    id: String,
    email: String,
    permission_set_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    pagination: Pagination,
    users: Vec<User>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pagination {
    page: String,
    per_page: String,
    total_entries: usize,
    total_pages: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct User {
    id: String,
    team_id: String,
    email: String,
    permission_set_id: String,
    deleted: bool,
    current_email_verified: bool,
}

fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected minimized Apollo users JSON, not raw responses";
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    // Serde also accepts positional structs. Require named objects and then
    // decode the original bytes so duplicate fields cannot be collapsed.
    let objects = |v: &serde_json::Value| {
        v.as_array()
            .is_some_and(|items| items.iter().all(serde_json::Value::is_object))
    };
    if !objects(&raw["billing_managers"])
        || !raw["pages"].as_array().is_some_and(|pages| {
            pages
                .iter()
                .all(|p| p["pagination"].is_object() && objects(&p["users"]))
        })
    {
        return Err(INVALID);
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    team: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let snapshot = snapshot(report)?;
    let managers = snapshot.billing_managers.len();
    if snapshot.as_of != date.to_string() || managers > 5 {
        return Err("verify the Apollo snapshot day and Billing and Seat Manager count");
    }
    let total = people.len() + managers;
    let size = snapshot
        .pages
        .first()
        .and_then(|p| p.pagination.per_page.parse::<usize>().ok())
        .filter(|&n| n != 0)
        .ok_or("missing Apollo pages or page size")?;
    let pages = total.div_ceil(size);
    if snapshot.pages.len() != pages {
        return Err("include every Apollo users page");
    }
    let mut users = BTreeMap::new();
    let mut emails = BTreeSet::new();
    for (index, page) in snapshot.pages.into_iter().enumerate() {
        let p = page.pagination;
        if p.page != (index + 1).to_string()
            || p.per_page != size.to_string()
            || p.total_entries != total
            || p.total_pages != pages
            || page.users.len() != size.min(total - users.len())
        {
            return Err("reconcile complete, ordered Apollo pages against all active users");
        }
        for user in page.users {
            let email = UserEmail::parse(&user.email).map_err(|_| "invalid Apollo user email")?;
            if user.team_id != team
                || user.deleted
                || !user.current_email_verified
                || user.email.trim() != user.email
                || !apollo_id(&user.id)
                || !apollo_id(&user.permission_set_id)
                || !emails.insert(email.clone())
                || users
                    .insert(user.id, (email, user.permission_set_id))
                    .is_some()
            {
                return Err("verify distinct Apollo users, team, permission profiles and emails");
            }
        }
    }
    let mut manager_profiles = BTreeSet::new();
    for manager in snapshot.billing_managers {
        let (email, profile) = users.remove(&manager.id).ok_or("missing Apollo manager")?;
        if manager.email.trim() != manager.email
            || UserEmail::parse(&manager.email).ok().as_ref() != Some(&email)
            || profile != manager.permission_set_id
        {
            return Err("reconcile Apollo Billing and Seat Managers independently");
        }
        manager_profiles.insert(profile);
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Apollo roster")?;
    let count = column(fields, "billing_managers")?;
    let permission = column(fields, "permission_set_id")?;
    let mut usage = BTreeMap::new();
    for (row, person) in csv.records().zip(people) {
        let row = row.map_err(|_| "invalid Apollo roster")?;
        let id = person.user_id.as_ref().ok_or("missing Apollo user ID")?;
        let (email, profile) = users.remove(id).ok_or("missing paid Apollo user")?;
        if email != person.email
            || row[count].parse() != Ok(managers)
            || row[permission] != profile
            || manager_profiles.contains(&profile)
        {
            return Err("reconcile paid Apollo identities, manager count and permission profiles");
        }
        usage.insert(
            email,
            Usage {
                id: Some(id.clone()),
                dates: Vec::new(),
            },
        );
    }
    if !users.is_empty() {
        return Err("unexpected Apollo users outside the paid roster and billing managers");
    }
    Ok(usage)
}
