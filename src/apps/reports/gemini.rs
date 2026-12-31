//! Workspace feature events cover more people than the paid add-on roster.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Finding, Result, Usage};
use crate::{UserEmail, audit::recent};

pub(super) const MAX_DAYS: u32 = 180;

pub(super) fn customer_id(id: &str) -> bool {
    id.starts_with('C') && id.len() > 1 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub(super) fn profile_id(id: &str) -> bool {
    // Reports API reserves this placeholder for actors without a Workspace profile.
    id != "105250506097979753968"
        && !id.is_empty()
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn check_period(end: Date, period: u32) -> Result<()> {
    let available = (end - jiff::civil::date(2025, 6, 20)).get_days();
    if end >= crate::people::today() || i64::from(available) < i64::from(period) - 1 {
        return Err(
            "use completed UTC days of Gemini activity beginning no earlier than 2025-06-20",
        );
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    kind: Option<String>,
    items: Vec<Activity>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Activity {
    kind: Option<String>,
    id: Id,
    actor: Actor,
    events: Vec<Event>,
    #[serde(default)]
    is_agentic_action: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Id {
    time: String,
    unique_qualifier: String,
    application_name: String,
    customer_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Actor {
    profile_id: String,
    email: String,
    caller_type: String,
    application_info: Option<ApplicationInfo>,
    agent_attribution_info: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct ApplicationInfo {
    #[serde(default)]
    impersonation: bool,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    status: Option<Status>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    event_status: Option<String>,
    http_status_code: Option<u16>,
    error_code: Option<String>,
    error_message: Option<String>,
}

impl Event {
    fn qualifies(&self) -> bool {
        self.kind == "ai_usage_event"
            && self.name == "feature_utilization"
            && self.status.as_ref().is_none_or(|s| {
                matches!(s.event_status.as_deref(), None | Some("" | "SUCCEEDED"))
                    && s.http_status_code.is_none_or(|c| (200..300).contains(&c))
                    && s.error_code.as_ref().is_none_or(String::is_empty)
                    && s.error_message.as_ref().is_none_or(String::is_empty)
            })
    }
}

pub(super) fn parse(
    report: &[u8],
    account: &str,
    people: &[Finding],
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_period(date, period)?;
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for person in people {
        ids.insert(
            person
                .user_id
                .as_deref()
                .ok_or("missing Google profile ID")?,
        );
        users.insert(
            person.email.clone(),
            Usage {
                id: person.user_id.clone(),
                dates: vec![None],
            },
        );
    }
    let mut tokens = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut more = true;
    for page in serde_json::Deserializer::from_slice(report).into_iter::<Page>() {
        let page =
            page.map_err(|_| "invalid Gemini Reports API JSON; include actor, id and events")?;
        if !more
            || page.items.is_empty()
            || !matches!(
                page.kind.as_deref(),
                None | Some(
                    "reports#activities" | "reports#auditActivities" | "admin#reports#activities"
                )
            )
        {
            return Err("expected consecutive nonempty Gemini activity pages");
        }
        more = page.next_page_token.is_some();
        if let Some(token) = page.next_page_token {
            if token.trim().is_empty() || !tokens.insert(token) {
                return Err("invalid or repeated Gemini page token");
            }
        }
        for item in page.items {
            let id = item.id;
            let actor = item.actor;
            if !matches!(
                item.kind.as_deref(),
                None | Some("audit#activity" | "admin#reports#activity")
            ) || id.customer_id != account
                || id.application_name != "gemini_in_workspace_apps"
                || !item.events.iter().any(Event::qualifies)
            {
                return Err(
                    "expected Gemini feature utilization for the configured Google customer",
                );
            }
            if actor.caller_type != "USER"
                || !profile_id(&actor.profile_id)
                || item.is_agentic_action
                || actor.agent_attribution_info.is_some()
                || actor.application_info.is_some_and(|a| a.impersonation)
            {
                return Err("Gemini activity must be attributable to an individual Workspace user");
            }
            // The API reference describes epoch seconds; Google's examples use RFC 3339.
            let stamp = match id.time.parse::<i64>() {
                Ok(seconds) => Timestamp::from_second(seconds),
                Err(_) => id.time.parse::<Timestamp>(),
            }
            .map_err(|_| "invalid Gemini activity timestamp")?;
            let qualifier = id
                .unique_qualifier
                .parse::<i64>()
                .map_err(|_| "invalid Gemini activity qualifier")?;
            let day = TimeZone::UTC.to_datetime(stamp).date();
            if !recent(day, date, period) || !seen.insert((stamp, qualifier)) {
                return Err(
                    "duplicate Gemini activity or timestamp outside the declared UTC period",
                );
            }
            let email = UserEmail::parse(&actor.email).map_err(|_| "invalid Gemini actor email")?;
            match users.get_mut(&email) {
                Some(user) if user.id.as_deref() == Some(&actor.profile_id) => {
                    user.dates[0] = user.dates[0].max(Some(day));
                }
                None if !ids.contains(actor.profile_id.as_str()) => continue,
                _ => return Err("Google profile ID and email disagree with the add-on roster"),
            }
        }
    }
    if more {
        return Err("incomplete Gemini activity report");
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_cannot_begin_before_logging_or_include_today() {
        let first_window = jiff::civil::date(2025, 9, 17);
        assert!(check_period(first_window, 90).is_ok());
        assert!(check_period(first_window, 91).is_err());
        assert!(check_period(crate::people::today(), 90).is_err());
    }
}
