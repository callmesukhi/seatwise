//! Redacted Audit Log API pages. The request supplies the organization and
//! query bounds, not the event body. Never accept raw SAML or client details.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Finding, Result, Usage, identities};
use crate::{UserEmail, apps::grants::valid_user_id, audit::recent};

pub(super) const MAX_DAYS: u32 = 90;

pub(super) fn check_period(end: Date, period: u32) -> Result<()> {
    let available = (end - jiff::civil::date(2021, 10, 8)).get_days();
    if end >= crate::people::today() || i64::from(available) < i64::from(period) - 1 {
        return Err(
            "use completed UTC days of Asana audit logs starting no earlier than 2021-10-08",
        );
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Log {
    workspace_gid: String,
    start_at: String,
    end_at: String,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    offset: Option<String>,
    next_page: Option<Next>,
    data: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Next {
    offset: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    gid: String,
    created_at: String,
    event_type: String,
    actor: Actor,
    resource: Resource,
    context: Context,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Actor {
    actor_type: String,
    gid: String,
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resource {
    resource_type: String,
    gid: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    context_type: String,
}

pub(super) fn parse(
    report: &[u8],
    account: &str,
    people: &[Finding],
    end: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_period(end, period)?;
    let log: Log = serde_json::from_slice(report)
        .map_err(|_| "expected redacted Asana login pages without names, details or client data")?;
    let start = log
        .start_at
        .strip_suffix("T00:00:00Z")
        .and_then(|s| super::evidence::date(s, end))
        .ok_or("expected an inclusive UTC midnight start_at")?;
    let until = end.tomorrow().map_err(|_| "invalid Asana period end")?;
    if log.workspace_gid != account
        || log.end_at != format!("{until}T00:00:00Z")
        || i64::from((end - start).get_days()) + 1 != i64::from(period)
    {
        return Err("Asana organization or UTC query bounds do not match the roster and period");
    }

    let ids = identities(people)?;
    let mut users: BTreeMap<_, _> = people
        .iter()
        .map(|p| {
            (
                p.email.clone(),
                Usage {
                    id: p.user_id.clone(),
                    dates: vec![None],
                },
            )
        })
        .collect();
    let mut offsets = BTreeSet::new();
    let mut events = BTreeSet::new();
    let mut expected = None;
    let mut previous = None;
    let mut complete = false;
    for page in log.pages {
        if complete || page.offset != expected {
            return Err("unexpected Asana audit log page or offset");
        }
        // A terminal polling cursor need not advance. Only follow nonempty pages.
        complete = page.data.is_empty();
        expected = page.next_page.map(|next| next.offset);
        if let Some(offset) = &expected {
            if offset.trim().is_empty() || (!complete && !offsets.insert(offset.clone())) {
                return Err("invalid or repeated Asana page offset");
            }
        } else if !complete {
            return Err("missing Asana page offset");
        }
        for event in page.data {
            let actor = event.actor;
            if event.event_type != "user_login_succeeded"
                || actor.actor_type != "user"
                || !valid_user_id(&actor.gid)
                || event.resource.resource_type != "user"
                || event.resource.gid != actor.gid
                || !matches!(
                    event.context.context_type.as_str(),
                    "web" | "desktop" | "mobile"
                )
            {
                return Err("expected individual Asana logins with matching actor and user GIDs");
            }
            let stamp = event
                .created_at
                .parse::<Timestamp>()
                .map_err(|_| "invalid Asana login timestamp")?;
            let day = TimeZone::UTC.to_datetime(stamp).date();
            if !valid_user_id(&event.gid)
                || !events.insert(event.gid)
                || previous.is_some_and(|last| stamp < last)
                || !recent(day, end, period)
            {
                return Err("duplicate, invalid, unordered or out-of-period Asana login");
            }
            previous = Some(stamp);
            let email = UserEmail::parse(&actor.email).map_err(|_| "invalid Asana login email")?;
            match users.get_mut(&email) {
                Some(user) if user.id.as_deref() == Some(&actor.gid) => user.dates[0] = Some(day),
                None if !ids.contains_key(actor.gid.as_str()) => continue,
                _ => return Err("Asana user GID and email disagree with the paid roster"),
            }
        }
    }
    if !complete {
        return Err("include the final empty Asana audit log page");
    }
    Ok(users)
}
