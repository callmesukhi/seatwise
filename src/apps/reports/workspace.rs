//! Reconcile one paid Google Workspace SKU. Licensing userId is an email,
//! not the immutable Directory id used by the independent roster.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::{MARKERS, NativeReport, Policy, Result, Scope, Usage, column, evidence};
use crate::{
    UserEmail,
    apps::{WORKSPACE_SIGNALS, usage, workspace_sku},
};

// https://knowledge.workspace.google.com/admin/billing/how-licensing-works
// Google allows several editions per customer. Only consolidate disjoint rosters.
#[derive(Default)]
pub(in crate::apps) struct Editions {
    skus: BTreeSet<&'static str>,
    mapped_only: bool,
    date: Option<Date>,
    ids: BTreeSet<String>,
    emails: BTreeSet<UserEmail>,
}

impl Editions {
    const NEED_IMPORTS: &str =
        "multiple Workspace editions require native Licensing and Directory imports";

    pub(in crate::apps) fn include(&mut self, sku: &'static str) -> Result<bool> {
        // The CLI can read one inventory before registering the next profile.
        if self.mapped_only {
            return Err(Self::NEED_IMPORTS);
        }
        Ok(self.skus.insert(sku))
    }

    pub(in crate::apps) fn check_inventory(
        &mut self,
        date: Date,
        inventory: &evidence::Evaluated,
    ) -> Result<()> {
        if inventory.native != Some(NativeReport::GoogleWorkspace) {
            if self.skus.len() > 1 {
                return Err(Self::NEED_IMPORTS);
            }
            self.mapped_only = true;
            return Ok(());
        }
        if self.date.replace(date).is_some_and(|prior| prior != date) {
            return Err("Workspace editions require the same UTC inventory date");
        }
        for row in &inventory.rows {
            let id = row
                .user_id
                .as_ref()
                .ok_or("missing Workspace Directory ID")?;
            if !self.ids.insert(id.clone()) || !self.emails.insert(row.email.clone()) {
                return Err(
                    "overlapping Workspace editions; reconcile Directory IDs and primary emails",
                );
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    customer_id: String,
    as_of: String,
    pages: Vec<Page>,
    users: Vec<usage::DirectoryUser>,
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

pub(super) fn requirements(scope: Scope<'_>, policy: &Policy) -> Result<()> {
    if [
        &policy.email,
        &policy.license,
        &policy.assigned,
        &policy.protected,
    ]
    .iter()
    .any(|name| name.as_str() == "licenses_assigned")
    {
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

pub(super) fn check_fields(fields: &csv::StringRecord, policy: &Policy) -> Result<()> {
    let mapped = [
        policy.email.as_str(),
        &policy.license,
        &policy.assigned,
        &policy.protected,
    ];
    if fields.iter().any(|name| {
        !mapped.contains(&name)
            && !MARKERS.contains(&name)
            && !WORKSPACE_SIGNALS.contains(&name)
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
    Ok(())
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected redacted Workspace license pages and Directory users";
    // Derived struct deserializers also accept positional arrays. Require named
    // protection flags and distinguish absent pagination markers from nulls.
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    for page in raw["pages"].as_array().ok_or(INVALID)? {
        if ["pageToken", "nextPageToken"]
            .iter()
            .any(|key| page.get(key).is_some_and(|v| !v.is_string()))
            || !page["items"]
                .as_array()
                .ok_or(INVALID)?
                .iter()
                .all(|v| v.is_object())
        {
            return Err(INVALID);
        }
    }
    if !raw["users"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .all(|v| v.is_object())
    {
        return Err(INVALID);
    }
    drop(raw);
    // Decode the original bytes so duplicate fields are still rejected.
    serde_json::from_slice(report).map_err(|_| INVALID)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let snapshot = snapshot(report)?;
    if snapshot.customer_id != account || snapshot.as_of != date.to_string() {
        return Err("Workspace customer or snapshot date does not match");
    }
    let expected = workspace_sku(&policy.plan).ok_or("unsupported Workspace SKU")?;
    let mut licensed = BTreeSet::new();
    let mut tokens = BTreeSet::new();
    let mut next = None;
    for (index, page) in snapshot.pages.iter().enumerate() {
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
    let total = licensed.len();
    if total == 0 || next.is_some() || snapshot.users.len() != total {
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
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Workspace roster")?;
    let id = column(fields, "user_id")?;
    let assigned = column(fields, "licenses_assigned")?;
    let protected = column(fields, &policy.protected)?;
    let mut result = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Workspace assignment")?;
        if row[assigned].parse::<usize>().ok() != Some(total) {
            return Err("Workspace assignments do not match the independent edition total");
        }
        let (email, user) = users
            .remove(&row[id])
            .ok_or("missing licensed Workspace user")?;
        if user.protected() && &row[protected] != "true" {
            return Err("protect Google admins, delegated admins, suspended and archived users");
        }
        result.insert(
            email,
            Usage {
                dates: vec![user.login(date)?],
                id: Some(user.id),
            },
        );
    }
    if !users.is_empty() {
        return Err("Workspace roster omits licensed users");
    }
    Ok(result)
}
