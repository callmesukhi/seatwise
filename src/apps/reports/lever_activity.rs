//! Active users and minimized sign-ins from the Lever Audit Events add-on.
//! <https://hire.lever.co/developer/documentation#list-all-audit-events>

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date};
use serde::Deserialize;

use super::{Finding, Result, Usage, column, evidence};
use crate::{UserEmail, apps::usage, audit::recent, user::lowercase_uuid};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    account: String,
    as_of: String,
    from: String,
    complete: bool,
    users: Vec<User>,
    login_count: usize,
    logins: Vec<Login>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct User {
    id: String,
    email: String,
    access_role: String,
    // Lever returns explicit null for active users. Omission is not sufficient.
    #[serde(rename = "deactivatedAt")]
    _deactivated_at: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "createdAt")]
    created_at: i64,
    user_id: String,
    user_email: String,
}

fn email(value: &str) -> Result<UserEmail> {
    if value.trim() != value {
        return Err("unexpected whitespace in Lever email");
    }
    UserEmail::parse(value).map_err(|_| "invalid Lever user email")
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    account: &str,
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    super::check_completed_period(date, period)?;
    let snapshot: Snapshot = crate::apps::parse_named_report(
        report,
        &["users", "logins"],
        "expected minimized active Lever users and successful login events",
    )?;
    let start = evidence::date(&snapshot.from, date).ok_or("invalid Lever start date")?;
    if snapshot.account != account
        || snapshot.as_of != date.to_string()
        || i64::from((date - start).get_days()) + 1 != i64::from(period)
        || !snapshot.complete
        || snapshot.users.len() != people.len()
        || snapshot.logins.len() != snapshot.login_count
    {
        return Err("verify the Lever account, period, active population and login count");
    }
    let mut users = BTreeMap::new();
    for user in snapshot.users {
        if users
            .insert(
                user.id,
                (email(&user.email)?, user.access_role, None::<Date>),
            )
            .is_some()
        {
            return Err("duplicate Lever user");
        }
    }
    let mut seen = BTreeSet::new();
    for event in snapshot.logins {
        let (actor, _, latest) = users.get_mut(&event.user_id).ok_or("unknown Lever actor")?;
        if event.kind != "user.authentication:succeeded"
            || !lowercase_uuid(&event.id)
            || !seen.insert(event.id)
            || *actor != email(&event.user_email)?
        {
            return Err("expected unique successful Lever sign-ins matching the active users");
        }
        let instant = Timestamp::from_millisecond(event.created_at)
            .map_err(|_| "invalid Lever login timestamp")?;
        let day = usage::utc(instant, date)?
            .filter(|&d| recent(d, date, period))
            .ok_or("expected Lever event milliseconds within the report period")?;
        *latest = (*latest).max(Some(day));
    }

    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let header = csv.headers().map_err(|_| "invalid Lever roster")?;
    let role = column(header, "member_role")?;
    let service = column(header, "service_account")?;
    let mut usage = BTreeMap::new();
    for (row, person) in csv.records().zip(people) {
        let row = row.map_err(|_| "invalid Lever roster")?;
        let id = person.user_id.as_ref().ok_or("missing Lever user ID")?;
        let (email, access, last) = users.remove(id).ok_or("missing active Lever user")?;
        if email != person.email
            || access != row[role]
            || (last.is_some() && &row[service] == "true")
        {
            return Err("reconcile Lever identities, roles and human sign-ins with the roster");
        }
        usage.insert(
            email,
            Usage {
                id: Some(id.clone()),
                dates: vec![last],
            },
        );
    }
    Ok(usage)
}
