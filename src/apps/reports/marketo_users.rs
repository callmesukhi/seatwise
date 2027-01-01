//! Minimized Get Users records across all pages of a single Marketo instance.
//! <https://experienceleague.adobe.com/en/docs/marketo-developer/marketo/rest/user-management>

use std::collections::BTreeMap;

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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct User {
    id: u64,
    email_address: String,
    api_only: bool,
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
        "expected minimized Marketo Get Users JSON with id, emailAddress and apiOnly",
    )?;
    if snapshot.account != account
        || snapshot.as_of != date.to_string()
        || snapshot.users.len() != people.len()
    {
        return Err("verify the Marketo instance, export date and complete user count");
    }
    let mut users = BTreeMap::new();
    for user in snapshot.users {
        if user.id == 0 || users.insert(user.id.to_string(), user).is_some() {
            return Err("expected distinct positive Marketo user IDs");
        }
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let role = column(
        csv.headers().map_err(|_| "invalid Marketo roster")?,
        "member_role",
    )?;
    let mut usage = BTreeMap::new();
    for (row, person) in csv.records().zip(people) {
        let row = row.map_err(|_| "invalid Marketo roster")?;
        let id = person.user_id.as_ref().ok_or("missing Marketo user ID")?;
        let user = users.remove(id).ok_or("missing Marketo user")?;
        if user.email_address.trim() != user.email_address
            || UserEmail::parse(&user.email_address).ok().as_ref() != Some(&person.email)
            || user.api_only != (&row[role] == "api-only")
        {
            return Err("reconcile Marketo IDs, email addresses and API-only status");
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
