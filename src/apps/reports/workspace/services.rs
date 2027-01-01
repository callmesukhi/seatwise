//! Positive evidence only, projected from Reports v1 activities.list.
//! <https://developers.google.com/workspace/admin/reports/reference/rest/v1/activities/list>

use std::collections::{BTreeMap, BTreeSet, HashSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

use super::{Result, UserEmail, event_in_period, usage};
use crate::apps::reports::exact_utc;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Activity {
    id: Id,
    actor: Actor,
    is_agentic_action: bool,
    events: [Event; 1],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Id {
    time: String,
    unique_qualifier: String,
    application_name: String,
    customer_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Actor {
    profile_id: String,
    email: String,
    caller_type: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    r#type: String,
    name: String,
    parameters: Vec<Parameter>,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "name",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Parameter {
    EventInfo { message_value: MailInfo },
    PrimaryEvent { bool_value: bool },
    Identifier { value: String },
    IdentifierType { value: String },
    IsExternal { bool_value: bool },
    DurationSeconds { int_value: String },
    DeviceType { value: String },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MailInfo {
    parameter: [MailType; 1],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MailType {
    name: String,
    int_value: String,
}

impl Event {
    fn service(&self, app: &str, actor: &UserEmail) -> Result<usize> {
        use Parameter::*;
        let params = &self.parameters;
        let matches = match (app, self.r#type.as_str(), self.name.as_str()) {
            // A delivery record can also mean received, auto-forwarded or API access.
            ("gmail", "delivery_type", "delivery") => matches!(params.as_slice(),
                [EventInfo { message_value: MailInfo { parameter: [mail] } }]
                if mail.name == "mail_event_type" && mail.int_value == "9"
            )
            .then_some(0),
            ("drive", "access", "create" | "edit") => {
                matches!(params.as_slice(), [PrimaryEvent { bool_value: true }]).then_some(1)
            }
            ("meet", "call", "call_ended") => {
                // Match the actual participant, not the organizer or a room device.
                let mut fields = HashSet::new();
                for p in params {
                    let valid = match p {
                        Identifier { value } => {
                            UserEmail::parse(value).is_ok_and(|email| email == *actor)
                        }
                        IdentifierType { value } => value == "email_address",
                        IsExternal { bool_value } => !bool_value,
                        DurationSeconds { int_value } => int_value
                            .parse::<i64>()
                            .is_ok_and(|n| n > 0 && n.to_string() == *int_value),
                        DeviceType { value } => matches!(value.as_str(), "web" | "android" | "ios"),
                        _ => false,
                    };
                    if !valid || !fields.insert(std::mem::discriminant(p)) {
                        return Err("verify the internal Workspace Meet participant and duration");
                    }
                }
                (fields.len() == 5).then_some(2)
            }
            _ => None,
        };
        matches.ok_or(
            "expected a Gmail first reply, primary Drive edit or creation, or internal Meet call",
        )
    }
}

pub(super) fn index(
    items: Vec<Activity>,
    users: &BTreeMap<String, (UserEmail, usage::DirectoryUser)>,
    account: &str,
    as_of: Date,
    period: u32,
) -> Result<BTreeMap<String, Vec<(usize, Date)>>> {
    let mut result = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for item in items {
        let id = item.id;
        let actor = item.actor;
        let email = UserEmail::parse(&actor.email).map_err(|_| "invalid Workspace actor email")?;
        if id.customer_id != account
            || actor.caller_type != "USER"
            || item.is_agentic_action
            || !usage::google_profile_id(&actor.profile_id)
            || users
                .get(&actor.profile_id)
                .is_none_or(|(primary, _)| *primary != email)
        {
            return Err(
                "match each Workspace service event to a licensed Directory user and customer",
            );
        }
        let service = item.events[0].service(&id.application_name, &email)?;
        let stamp = if id.time.bytes().all(|b| b.is_ascii_digit()) {
            id.time
                .parse()
                .ok()
                .and_then(|s| Timestamp::from_second(s).ok())
        } else {
            exact_utc(&id.time)
        }
        .ok_or("invalid Workspace event timestamp")?;
        let day = TimeZone::UTC.to_datetime(stamp).date();
        let qualifier = id
            .unique_qualifier
            .parse::<i64>()
            .map_err(|_| "invalid Workspace event qualifier")?;
        if qualifier.to_string() != id.unique_qualifier {
            return Err("invalid Workspace event qualifier");
        }
        if !event_in_period(day, as_of, period)
            || !seen.insert((id.application_name, stamp, qualifier))
        {
            return Err("duplicate Workspace event or timestamp outside the UTC report period");
        }
        result
            .entry(actor.profile_id)
            .or_insert_with(Vec::new)
            .push((service, day));
    }
    Ok(result)
}
