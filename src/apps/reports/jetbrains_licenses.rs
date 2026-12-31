//! Minimized JetBrains Account GET /api/v1/customer/licenses pages.
//! <https://account.jetbrains.com/openapi/specs/public.swagger.jba-api.json>

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;

use super::{Finding, Policy, Result, Usage, column, evidence, identities};
use crate::{UserEmail, apps::grants::valid_user_id, apps::membership::IDEA_PRODUCT};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    customer_code: String,
    as_of: String,
    product_code: String,
    assigned: bool,
    per_page: usize,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    page: usize,
    total_count: usize,
    licenses: Vec<License>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct License {
    license_id: String,
    product: Product,
    assignee: Assignee,
    is_available_to_assign: bool,
    is_suspended: bool,
    is_trial: bool,
    subscription: Subscription,
    last_seen: Contact,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Product {
    code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignee {
    r#type: String,
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Subscription {
    is_outdated: bool,
    valid_until_date: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Contact {
    is_offline_code_generated: bool,
    last_assignment_date: String,
    last_seen_date: Option<String>,
}

fn snapshot(bytes: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected only redacted JetBrains customer license pages, never license keys or activation codes";
    // Struct deserialization alone accepts positional arrays in place of named fields.
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        for item in page["licenses"].as_array().ok_or(INVALID)? {
            for field in ["assignee", "product", "subscription", "lastSeen"] {
                if !item[field].is_object() {
                    return Err(INVALID);
                }
            }
        }
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| INVALID)
}

fn timestamp(value: &str) -> Result<Timestamp> {
    value
        .parse()
        .map_err(|_| "expected a JetBrains timestamp with an explicit UTC offset")
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let export = snapshot(report)?;
    let size = export.per_page;
    if export.customer_code != account
        || export.as_of != date.to_string()
        || !export.assigned
        || export.product_code != IDEA_PRODUCT
        || !(1..=200).contains(&size)
        || export.pages.len() != people.len().div_ceil(size)
    {
        return Err("check JetBrains customer, UTC date and complete assigned product II query");
    }
    let ids = identities(people)?;
    let mut licenses = BTreeMap::new();
    for (i, page) in export.pages.into_iter().enumerate() {
        if page.page != i + 1
            || page.total_count != people.len()
            || page.licenses.len() != size.min(people.len() - i * size)
        {
            return Err("reconcile ordered JetBrains pages and X-Total-Count with all named seats");
        }
        for license in page.licenses {
            let until = timestamp(&license.subscription.valid_until_date)?;
            if license.assignee.r#type != "USER"
                || license.product.code != IDEA_PRODUCT
                || license.is_available_to_assign
                || license.is_suspended
                || license.is_trial
                || license.subscription.is_outdated
                || TimeZone::UTC.to_datetime(until).date() <= date
            {
                return Err(
                    "expected active, non-trial IntelliJ IDEA Ultimate user subscriptions valid through the export day",
                );
            }
            let id = license.license_id;
            if !valid_user_id(&id)
                || ids.contains_key(id.as_str())
                || licenses
                    .insert(id, (license.assignee, license.last_seen))
                    .is_some()
            {
                return Err("use distinct JetBrains license IDs, separate from stable user IDs");
            }
        }
    }

    // The API identifies the assignee by email, not a stable person ID. Bind the
    // particular license and assignment date before attributing license contact.
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid JetBrains roster")?;
    let id = column(fields, "jetbrains_license_id")?;
    let assigned = column(fields, &policy.assigned)?;
    let offline = column(fields, "offline_code")?;
    let mut users = BTreeMap::new();
    for (row, person) in input.records().zip(people) {
        let row = row.map_err(|_| "invalid JetBrains roster")?;
        let (assignee, contact) = licenses
            .remove(&row[id])
            .ok_or("missing or repeated JetBrains license ID in roster")?;
        let email = UserEmail::parse(&assignee.email).map_err(|_| "invalid JetBrains assignee")?;
        let start = timestamp(&contact.last_assignment_date)?;
        if email != person.email
            || evidence::date(row[assigned].trim(), date)
                != Some(TimeZone::UTC.to_datetime(start).date())
            || row[offline].trim().parse().ok() != Some(contact.is_offline_code_generated)
        {
            return Err(
                "JetBrains assignee, assignment date and offline code status must match the roster",
            );
        }
        let seen = contact
            .last_seen_date
            .as_deref()
            .map(timestamp)
            .transpose()?;
        let last = seen
            .filter(|&t| t >= start)
            .map(|t| TimeZone::UTC.to_datetime(t).date());
        if last.is_some_and(|day| day > date) {
            return Err("JetBrains license contact follows the export day");
        }
        users.insert(
            email,
            Usage {
                id: None,
                dates: vec![last],
            },
        );
    }
    Ok(users)
}
