//! Reconcile one paid Google Workspace SKU. Licensing userId is an email,
//! not the immutable Directory id used by the independent roster.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::{MARKERS, Policy, Result, Scope, Usage, column, evidence};
use crate::{
    UserEmail,
    apps::{WORKSPACE_SIGNALS, usage, workspace_sku},
};

mod services;

pub(in crate::apps) const LOOKUP_LIMIT: usize = 1_000;

pub(in crate::apps) const SERVICES: [&str; 3] =
    ["last_gmail_reply", "last_drive_work", "last_meet_call"];

pub(in crate::apps) fn event_in_period(day: Date, as_of: Date, period: u32) -> bool {
    crate::audit::recent(day, as_of, period.min(180))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    customer_id: String,
    as_of: String,
    pages: Vec<Page>,
    users: Vec<usage::DirectoryUser>,
    service_events: Option<Vec<services::Activity>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Page {
    page_token: Option<String>,
    items: Vec<Assignment>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Assignment {
    product_id: String,
    sku_id: String,
    user_id: String,
}

fn mapped(policy: &Policy) -> [&str; 4] {
    [
        policy.email.as_str(),
        &policy.license,
        &policy.assigned,
        &policy.protected,
    ]
}

// Existing licensing-only profiles may already use a new date name as a roster alias.
pub(in crate::apps) fn service_columns(policy: &Policy) -> Option<&'static [&'static str]> {
    (!mapped(policy).iter().any(|name| SERVICES.contains(name))).then_some(&SERVICES)
}

pub(super) fn requirements(scope: Scope<'_>, policy: &Policy) -> Result<()> {
    if mapped(policy).contains(&"licenses_assigned") {
        return Err("reserve licenses_assigned for the Workspace edition total");
    }
    if workspace_sku(&policy.plan).is_none()
        || !scope.account.is_some_and(usage::google_customer)
        || policy.licenses.len() != 1
        || policy.licenses.get(&policy.plan).is_none_or(|rule| {
            !matches!(
                rule.inactive,
                evidence::Action::Keep | evidence::Action::Review
            ) || rule.requires.is_some()
                || rule.extra_signals().next().is_some()
        })
    {
        return Err(
            "Google Workspace imports need a customer ID and one keep or review rule keyed by edition",
        );
    }
    Ok(())
}

pub(in crate::apps) fn check_fields(fields: &csv::StringRecord, policy: &Policy) -> Result<bool> {
    let mapped = mapped(policy);
    let optional = service_columns(policy).unwrap_or_default();
    if fields.iter().any(|name| {
        !mapped.contains(&name)
            && !MARKERS.contains(&name)
            && !WORKSPACE_SIGNALS.contains(&name)
            && !optional.contains(&name)
            && !matches!(
                name,
                "account"
                    | "user_id"
                    | "licenses_assigned"
                    | "owner"
                    | "authority_id"
                    | "directory_user_id"
            )
    }) {
        return Err("unexpected Workspace column; use only the edition starter roster");
    }
    let with_events = fields.iter().any(|name| optional.contains(&name));
    if with_events && !fields.iter().any(|h| h == "seatwise_period") {
        return Err("omit Workspace event columns from the assignment roster");
    }
    Ok(with_events)
}

fn check_pages(report: &[u8], invalid: &'static str) -> Result<serde_json::Value> {
    // Derived struct deserializers also accept positional arrays. Require named
    // protection flags and distinguish absent pagination markers from nulls.
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| invalid)?;
    for page in raw["pages"].as_array().ok_or(invalid)? {
        if ["pageToken", "nextPageToken"]
            .iter()
            .any(|key| page.get(key).is_some_and(|v| !v.is_string()))
            || !page["items"]
                .as_array()
                .ok_or(invalid)?
                .iter()
                .all(|v| v.is_object())
        {
            return Err(invalid);
        }
    }
    Ok(raw)
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected redacted Workspace license pages and Directory users";
    let raw = check_pages(report, INVALID)?;
    if !raw["users"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .all(|v| v.is_object())
    {
        return Err(INVALID);
    }
    // Decode the original bytes so duplicate fields are still rejected.
    let snapshot: Snapshot = serde_json::from_slice(report).map_err(|_| INVALID)?;
    if let Some(events) = raw.get("service_events") {
        let typed = snapshot.service_events.as_ref().ok_or(INVALID)?;
        for (item, original) in typed.iter().zip(events.as_array().ok_or(INVALID)?) {
            if &serde_json::to_value(item).map_err(|_| INVALID)? != original {
                return Err("expected named, minimized Workspace service events");
            }
        }
    }
    Ok(snapshot)
}

fn licensed(
    customer_id: &str,
    as_of: &str,
    pages: &[Page],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeSet<UserEmail>> {
    if customer_id != account || as_of != date.to_string() {
        return Err("Workspace customer or snapshot date does not match");
    }
    let expected = workspace_sku(&policy.plan).ok_or("unsupported Workspace SKU")?;
    let mut licensed = BTreeSet::new();
    let mut tokens = BTreeSet::new();
    let mut next = None;
    for (index, page) in pages.iter().enumerate() {
        if (index != 0 && next.is_none())
            || page.page_token.as_ref() != next
            || page.items.is_empty()
        {
            return Err("expected consecutive nonempty Workspace license pages");
        }
        next = page.next_page_token.as_ref();
        if next.is_some_and(|token| token.trim().is_empty() || !tokens.insert(token)) {
            return Err("invalid or repeated Workspace page marker");
        }
        for item in &page.items {
            let email =
                UserEmail::parse(&item.user_id).map_err(|_| "invalid Workspace license email")?;
            if item.product_id != "Google-Apps"
                || item.sku_id != expected
                || !licensed.insert(email)
            {
                return Err("expected unique Google-Apps assignments for the configured edition");
            }
        }
    }
    if licensed.is_empty() || next.is_some() {
        return Err("complete Workspace licenses and Directory users must match");
    }
    Ok(licensed)
}

#[cfg(feature = "cli")]
pub(in crate::apps) fn license_export(
    report: &[u8],
    scope: Scope<'_>,
    policy: &Policy,
    date: Date,
    period: u32,
) -> Result<(serde_json::Value, BTreeSet<UserEmail>)> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Licenses {
        customer_id: String,
        as_of: String,
        pages: Vec<Page>,
    }
    const INVALID: &str = "expected only customer_id, as_of and redacted Workspace license pages";
    super::validate(scope, policy, super::NativeReport::GoogleWorkspace, period)?;
    let raw = check_pages(report, INVALID)?;
    let export: Licenses = serde_json::from_slice(report).map_err(|_| INVALID)?;
    let emails = licensed(
        &export.customer_id,
        &export.as_of,
        &export.pages,
        policy,
        scope.account.ok_or("missing Google customer ID")?,
        date,
    )?;
    Ok((raw, emails))
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    account: &str,
    date: Date,
    period: u32,
) -> Result<(BTreeMap<UserEmail, Usage>, bool)> {
    let snapshot = snapshot(report)?;
    let mut licensed = licensed(
        &snapshot.customer_id,
        &snapshot.as_of,
        &snapshot.pages,
        policy,
        account,
        date,
    )?;
    let total = licensed.len();
    if snapshot.users.len() != total {
        return Err("complete Workspace licenses and Directory users must match");
    }

    let mut users = BTreeMap::new();
    for user in snapshot.users {
        let email = user.principal(account)?;
        if !licensed.remove(&email) || users.insert(user.id.clone(), (email, user)).is_some() {
            return Err(
                "expected one Directory user per licensed primary email and unique Directory IDs",
            );
        }
    }
    let events = snapshot
        .service_events
        .map(|items| services::index(items, &users, account, date, period))
        .transpose()?;
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Workspace roster")?;
    let id = column(fields, "user_id")?;
    let count = column(fields, "licenses_assigned")?;
    let start = column(fields, &policy.assigned)?;
    let protected = column(fields, &policy.protected)?;
    let mut result = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Workspace assignment")?;
        check_count(&row[count], total)?;
        let (email, user) = users
            .remove(&row[id])
            .ok_or("missing licensed Workspace user")?;
        check_protection(&user, &row[protected])?;
        let mut dates = vec![user.login(date)?];
        if let Some(index) = &events {
            let mut latest = [None; SERVICES.len()];
            if let Some(work) = index.get(&user.id) {
                let since = evidence::date(&row[start], date)
                    .ok_or("verify the license assignment date before using Workspace events")?;
                for &(service, day) in work {
                    if day < since {
                        return Err("Workspace event predates the current license assignment");
                    }
                    latest[service] = latest[service].max(Some(day));
                }
            }
            dates.extend(latest);
        }
        result.insert(
            email,
            Usage {
                dates,
                id: Some(user.id),
            },
        );
    }
    if !users.is_empty() {
        return Err("Workspace roster omits licensed users");
    }
    Ok((result, events.is_some()))
}

pub(in crate::apps) fn check_count(value: &str, total: usize) -> Result<()> {
    if value.parse::<usize>().ok() != Some(total) {
        return Err("Workspace assignments do not match the independent edition total");
    }
    Ok(())
}

pub(in crate::apps) fn check_protection(user: &usage::DirectoryUser, value: &str) -> Result<()> {
    if user.protected() && value != "true" {
        return Err("protect Google admins, delegated admins, suspended and archived users");
    }
    Ok(())
}
