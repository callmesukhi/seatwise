//! A single Microsoft 365 SKU, not Office 365 or similarly named variants.
//! <https://learn.microsoft.com/entra/identity/users/licensing-service-plan-reference>

#[cfg(feature = "cli")]
pub(crate) mod live;

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::{Finding, NativeReport, Result, Usage, column, evidence};
use crate::apps::{ConnectorComparison, Profile, collector};
use crate::{UserEmail, user::lowercase_uuid};

pub(in crate::apps) fn sku(plan: &str) -> Option<(&'static str, &'static str)> {
    match plan {
        "spe-e3" => Some(("SPE_E3", "05e9a617-0261-4cee-bb44-138d3ef5d965")),
        "spe-e5" => Some(("SPE_E5", "06ebc4ee-1bb5-47dd-8120-11324bc54e06")),
        _ => None,
    }
}

fn paths(value: &str) -> Result<BTreeSet<&str>> {
    let mut unique = BTreeSet::new();
    for path in value.split('+') {
        if (path != "direct" && !lowercase_uuid(path)) || !unique.insert(path) {
            return Err(
                "list direct and each distinct assigning Entra group GUID once, joined by +",
            );
        }
    }
    Ok(unique)
}

impl evidence::Microsoft365 {
    pub(in crate::apps) fn record<'a>(
        &mut self,
        plan: &str,
        total: usize,
        date: Date,
        get: impl Fn(&str) -> &'a str,
    ) -> Result<Option<&'static str>> {
        if sku(plan) != Some((get("sku_part_number"), get("sku_id")))
            || evidence::date(get("snapshot_date"), date) != Some(date)
            || !lowercase_uuid(get("user_id"))
        {
            return Err(
                "verify the Microsoft 365 SKU pair, snapshot date and Entra user object GUIDs",
            );
        }
        self.enabled_units = get("enabled_units")
            .parse()
            .map_err(|_| "confirm Microsoft 365 enabled units separately from consumed units")?;
        if total > self.enabled_units || total == 0 {
            return Err("reconcile Microsoft 365 consumed units against enabled units");
        }
        let assignments = paths(get("assignment_paths"))?;
        if assignments.len() > 1 {
            self.multiple_paths += 1;
        } else if assignments.contains("direct") {
            self.direct_only += 1;
        } else {
            self.group_only += 1;
        }
        let enabled: bool = get("account_enabled")
            .parse()
            .map_err(|_| "confirm Entra account_enabled separately from license status")?;
        let disabled: bool = get("services_disabled")
            .parse()
            .map_err(|_| "confirm services_disabled across all Microsoft 365 assignment paths")?;
        Ok(if !enabled {
            Some("disabled Entra account still holds a license; check retention and dependencies")
        } else if assignments.len() > 1 {
            Some("reconcile multiple Microsoft 365 assignment paths; one user consumes one unit")
        } else if disabled {
            Some("verify disabled Microsoft 365 service plans before interpreting usage")
        } else if evidence::date(get("activity_through"), date) != Some(date) {
            Some("verify all Microsoft 365 workload coverage through the inventory date")
        } else {
            None
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    tenant_id: String,
    as_of: String,
    complete: bool,
    sku: Sku,
    users: Vec<User>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Sku {
    sku_part_number: String,
    sku_id: String,
    applies_to: String,
    capability_status: String,
    consumed_units: usize,
    prepaid_units: Units,
}

#[derive(Deserialize, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Units {
    enabled: usize,
    locked_out: usize,
    suspended: usize,
    warning: usize,
}

fn enabled_user_sku(applies_to: &str, status: &str, units: &Units) -> bool {
    applies_to == "User"
        && status == "Enabled"
        && (units.locked_out, units.suspended, units.warning) == (0, 0, 0)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct User {
    id: String,
    user_principal_name: String,
    account_enabled: bool,
    license_assignment_states: Vec<Assignment>,
}

impl User {
    fn services(self) -> BTreeMap<Option<String>, Vec<String>> {
        self.license_assignment_states
            .into_iter()
            .map(|mut path| {
                path.disabled_plans.sort_unstable();
                (path.assigned_by_group, path.disabled_plans)
            })
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Assignment {
    sku_id: String,
    state: String,
    assigned_by_group: Option<String>,
    error: Option<String>,
    disabled_plans: Vec<String>,
}

fn snapshot(report: &[u8]) -> Result<Snapshot> {
    const INVALID: &str = "expected minimized Microsoft 365 SKU and user assignment JSON with explicit group and null error fields";
    // An omitted assignedByGroup is not a direct grant. Reject positional
    // records too, then deserialize the original bytes to catch repeated keys.
    let raw: serde_json::Value = serde_json::from_slice(report).map_err(|_| INVALID)?;
    if !raw["sku"]["prepaidUnits"].is_object() {
        return Err(INVALID);
    }
    for user in raw["users"].as_array().ok_or(INVALID)? {
        for state in user["licenseAssignmentStates"].as_array().ok_or(INVALID)? {
            if state.get("assignedByGroup").is_none() || state.get("error").is_none() {
                return Err(INVALID);
            }
        }
    }
    drop(raw);
    serde_json::from_slice(report).map_err(|_| INVALID)
}

// The roster records only whether any service was disabled. Compare the actual
// plan IDs per grant before discarding that detail for the joined inventory.
pub(in crate::apps) fn compare(
    profile: &Profile,
    roster: &[u8],
    reference: &[u8],
    candidate: &[u8],
    date: Date,
    period: u32,
) -> Result<ConnectorComparison> {
    let policy = profile.policy.as_ref().ok_or("missing suite policy")?;
    if policy.collector_spec_sha256.is_some() {
        return Err(collector::PIN_REQUIRED);
    }
    let format = NativeReport::MicrosoftLicenses;
    super::validate(profile.scope(), policy, format, period)?;
    let people = inventory(profile, roster, date)?.rows;
    let tenant = profile
        .account
        .as_deref()
        .ok_or("missing Microsoft 365 tenant ID")?;
    let read = |report| reconcile(report, roster, &people, &policy.plan, tenant, date);
    let before = read(reference)?.into_iter().map(User::services);
    let after = read(candidate)?.into_iter().map(User::services);
    Ok(ConnectorComparison::Report {
        format: format.key(),
        assignments: people.len(),
        changed_assignments: before.zip(after).filter(|(a, b)| a != b).count(),
    })
}

fn inventory(profile: &Profile, roster: &[u8], day: Date) -> Result<evidence::Evaluated> {
    profile.check_mapped_headers(roster)?;
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid roster")?;
    let format = NativeReport::MicrosoftLicenses;
    format.check_original(fields)?;
    let policy = profile.policy.as_ref().ok_or("missing suite policy")?;
    let scope = profile.scope();
    let inventory = scope.evaluate_inventory(roster, policy, day, None)?;
    format.supplied(scope, policy, fields, &inventory.rows)?;
    Ok(inventory)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    plan: &str,
    account: &str,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let users = reconcile(report, roster, people, plan, account, date)?;
    Ok(people
        .iter()
        .zip(users)
        .map(|(person, user)| {
            (
                person.email.clone(),
                Usage {
                    id: Some(user.id),
                    dates: Vec::new(),
                },
            )
        })
        .collect())
}

// Return users in trusted roster order, independent of directory page order.
fn reconcile(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    plan: &str,
    account: &str,
    date: Date,
) -> Result<Vec<User>> {
    let export = snapshot(report)?;
    let product = export.sku;
    let units = product.prepaid_units;
    if !export.complete || export.tenant_id != account || export.as_of != date.to_string() {
        return Err("confirm the complete Microsoft 365 tenant snapshot and UTC date");
    }
    if sku(plan) != Some((&product.sku_part_number, &product.sku_id))
        || !enabled_user_sku(&product.applies_to, &product.capability_status, &units)
        || product.consumed_units != people.len()
        || export.users.len() != people.len()
    {
        return Err(
            "match the enabled Microsoft 365 user SKU and all consumed units to the roster",
        );
    }
    let mut by_id = BTreeMap::new();
    for user in export.users {
        if by_id.insert(user.id.clone(), user).is_some() {
            return Err("duplicate Microsoft 365 user");
        }
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Microsoft 365 roster")?;
    let enabled = column(fields, "enabled_units")?;
    let account_enabled = column(fields, "account_enabled")?;
    let disabled = column(fields, "services_disabled")?;
    let sources = column(fields, "assignment_paths")?;
    let mut users = Vec::with_capacity(people.len());
    for (row, person) in csv.records().zip(people) {
        let row = row.map_err(|_| "invalid Microsoft 365 roster")?;
        let id = person.user_id.as_deref().ok_or("missing Entra user ID")?;
        let user = by_id
            .remove(id)
            .ok_or("unknown Microsoft 365 roster user ID")?;
        if user.user_principal_name.trim() != user.user_principal_name
            || UserEmail::parse(&user.user_principal_name).as_ref().ok() != Some(&person.email)
            || row[account_enabled] != user.account_enabled.to_string()
            || row[enabled] != units.enabled.to_string()
        {
            return Err("match Entra user IDs, principal names, sign-in status and enabled units");
        }
        let mut expected = paths(&row[sources])?;
        let mut any_disabled = false;
        for assignment in &user.license_assignment_states {
            let path = match assignment.assigned_by_group.as_deref() {
                Some(group) if lowercase_uuid(group) => group,
                Some(_) => return Err("expected a lowercase assigning group GUID or null"),
                None => "direct",
            };
            let mut services = BTreeSet::new();
            if assignment.sku_id != product.sku_id
                || assignment.state != "Active"
                || assignment.error.is_some()
                || !expected.remove(path)
                || !assignment
                    .disabled_plans
                    .iter()
                    .all(|id| lowercase_uuid(id) && services.insert(id))
            {
                return Err(
                    "reconcile every active Microsoft 365 assignment and its service plans",
                );
            }
            any_disabled |= !assignment.disabled_plans.is_empty();
        }
        if !expected.is_empty() || row[disabled] != any_disabled.to_string() {
            return Err("match every assignment path and disabled-service flag to the roster");
        }
        users.push(user);
    }
    if !by_id.is_empty() {
        return Err("incomplete Microsoft 365 roster");
    }
    Ok(users)
}
