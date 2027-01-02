//! Explicit Graph inventory only. Never infer usage from a license or sign-in status.
//! <https://learn.microsoft.com/graph/api/subscribedsku-list?view=graph-rest-1.0>
//! <https://learn.microsoft.com/graph/api/user-list?view=graph-rest-1.0>

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;

use super::{BTreeSet, Date, Finding, Result, Units, enabled_user_sku, parse, sku};
use crate::apps::graph::live::{BASE, Client, MAX_PAGES, PAGES, Page, RESPONSE, cursor};
use crate::apps::{NativeReport, Profile, SourceKind};
use crate::config::ObjectId;

const FIELDS: &str = "id,userPrincipalName,accountEnabled,assignedLicenses,licenseAssignmentStates";
const SIZE: &str = "Microsoft 365 directory or report exceeds reader limits; use offline import";
const COUNT: &str = "reconcile Microsoft 365 effective licenses, assignment paths and roster count";

// Live resources include annotations and additional properties. Only these
// fields may pass into the strict offline format.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Product {
    #[serde(skip_serializing)]
    id: String,
    sku_part_number: String,
    sku_id: ObjectId,
    applies_to: String,
    capability_status: String,
    consumed_units: usize,
    prepaid_units: Units,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct License {
    sku_id: ObjectId,
    disabled_plans: Vec<ObjectId>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    sku_id: ObjectId,
    state: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    assigned_by_group: Option<ObjectId>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    error: Option<String>,
    disabled_plans: Vec<ObjectId>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Principal {
    id: ObjectId,
    user_principal_name: String,
    account_enabled: bool,
    #[serde(skip_serializing)]
    assigned_licenses: Vec<License>,
    license_assignment_states: Vec<State>,
}

impl Principal {
    fn select(&mut self, sku: &ObjectId) -> Result<bool> {
        let mut licenses = std::mem::take(&mut self.assigned_licenses)
            .into_iter()
            .filter(|license| &license.sku_id == sku);
        let paths = &mut self.license_assignment_states;
        paths.retain(|state| &state.sku_id == sku);
        let Some(license) = licenses.next() else {
            return if paths.is_empty() {
                Ok(false)
            } else {
                Err(COUNT)
            };
        };
        if paths.is_empty() || licenses.next().is_some() {
            return Err(COUNT);
        }
        // Do not infer which grant wins when paths disagree. Every effective
        // restriction must have a source, and unanimous restrictions must match.
        let effective: BTreeSet<_> = license.disabled_plans.iter().collect();
        let mut disabled = std::collections::BTreeMap::new();
        for path in paths.iter() {
            for plan in &path.disabled_plans {
                *disabled.entry(plan).or_insert(0usize) += 1;
            }
        }
        if effective.len() != license.disabled_plans.len()
            || effective.iter().any(|plan| !disabled.contains_key(plan))
            || disabled
                .iter()
                .any(|(plan, count)| *count == paths.len() && !effective.contains(plan))
        {
            return Err(
                "reconcile effective disabled services with Microsoft 365 assignment paths",
            );
        }
        Ok(true)
    }
}

#[derive(Serialize)]
struct Report<'a> {
    tenant_id: &'a str,
    as_of: String,
    complete: bool,
    sku: Product,
    users: Vec<Principal>,
}

pub(crate) struct SuiteReader<'a> {
    profile: &'a Profile,
    tenant: &'a str,
    plan: &'a str,
    part: &'static str,
    id: &'static str,
}

impl<'a> SuiteReader<'a> {
    pub(crate) fn new(profile: &'a Profile) -> Result<Self> {
        const PROFILE: &str = "use a tenant-bound Microsoft 365 spe-e3 or spe-e5 profile eligible for microsoft-licenses";
        if !profile
            .sources()?
            .iter()
            .any(|source| source.kind == SourceKind::Native(NativeReport::MicrosoftLicenses))
        {
            return Err(PROFILE);
        }
        let plan = profile.policy.as_ref().ok_or(PROFILE)?.plan.as_str();
        let (part, id) = sku(plan).ok_or(PROFILE)?;
        Ok(Self {
            profile,
            tenant: profile.account.as_deref().ok_or(PROFILE)?,
            plan,
            part,
            id,
        })
    }

    pub(crate) fn account(&self) -> String {
        format!("{} / {}", self.tenant, self.part)
    }

    pub(crate) fn prepare<'r>(&'r self, roster: &'r [u8], day: Date) -> Result<Prepared<'r>> {
        self.profile.check_mapped_headers(roster)?;
        let mut csv = csv::ReaderBuilder::new()
            .trim(csv::Trim::Headers)
            .from_reader(roster);
        let fields = csv.headers().map_err(|_| "invalid roster")?;
        let format = NativeReport::MicrosoftLicenses;
        format.check_original(fields)?;
        let policy = self.profile.policy.as_ref().ok_or("missing suite policy")?;
        let scope = self.profile.scope();
        let inventory = scope.evaluate_inventory(roster, policy, day, None)?;
        let enabled = inventory.microsoft_365.ok_or(COUNT)?.enabled_units;
        let people = inventory.rows;
        if !(1..=50_000).contains(&people.len()) {
            return Err(SIZE);
        }
        format.supplied(scope, policy, fields, &people)?;
        Ok(Prepared {
            reader: self,
            roster,
            day,
            people,
            enabled,
        })
    }
}

pub(crate) struct Prepared<'a> {
    reader: &'a SuiteReader<'a>,
    roster: &'a [u8],
    day: Date,
    people: Vec<Finding>,
    enabled: usize,
}

impl Prepared<'_> {
    pub(crate) fn count(&self) -> usize {
        self.people.len()
    }

    fn product(&self, client: &Client<'_>) -> Result<Product> {
        let bytes = client.get(&format!(
            "{BASE}/subscribedSkus?$select=id,skuPartNumber,skuId,appliesTo,capabilityStatus,consumedUnits,prepaidUnits"
        ))?;
        let page: Page<Product> =
            named_page(&bytes, |product| complete_object(&product["prepaidUnits"]))?;
        if page.next.is_some() || page.count.is_some_and(|n| n != page.value.len()) {
            return Err("expected a complete single page of subscribed SKUs");
        }
        let mut matches = page.value.into_iter().filter(|p| {
            p.sku_id.as_str() == self.reader.id
                || p.sku_part_number.eq_ignore_ascii_case(self.reader.part)
        });
        let product = matches.next().ok_or("Microsoft 365 SKU not found")?;
        if matches.next().is_some()
            || product.id.trim().is_empty()
            || product.sku_id.as_str() != self.reader.id
            || product.sku_part_number != self.reader.part
            || !enabled_user_sku(
                &product.applies_to,
                &product.capability_status,
                &product.prepaid_units,
            )
            || product.consumed_units != self.count()
            || product.prepaid_units.enabled != self.enabled
        {
            return Err("expected one enabled Microsoft 365 SKU matching both roster totals");
        }
        Ok(product)
    }

    pub(crate) fn fetch(&self, agent: &Agent, token: &str) -> Result<Vec<u8>> {
        let client = Client::connect(agent, token, self.reader.tenant)?;
        let product = self.product(&client)?;
        let collection = format!("{BASE}/users?");
        let mut url = format!("{collection}$select={FIELDS}");
        let mut cursors = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut total = None;
        let mut size = 0;
        let mut users = Vec::new();
        loop {
            let bytes = client.get(&url)?;
            size += bytes.len();
            if size > 128 * 1024 * 1024 {
                return Err(SIZE);
            }
            let page: Page<Principal> = named_page(&bytes, |user| {
                for field in ["assignedLicenses", "licenseAssignmentStates"] {
                    for record in user[field].as_array().ok_or(RESPONSE)? {
                        complete_object(record)?;
                    }
                }
                Ok(())
            })?;
            if let Some(count) = page.count {
                if total.replace(count).is_some_and(|old| old != count) {
                    return Err(PAGES);
                }
            }
            for mut user in page.value {
                if !seen.insert(user.id.clone()) {
                    return Err("duplicate Entra user across Microsoft 365 pages");
                }
                if !user.select(&product.sku_id)? {
                    continue;
                }
                if users.len() >= self.count() {
                    return Err(COUNT);
                }
                users.push(user);
            }
            let Some(next) = page.next else { break };
            if cursors.len() + 1 >= MAX_PAGES
                || !cursors.insert(cursor(&next, &collection, FIELDS)?.to_owned())
            {
                return Err(PAGES);
            }
            url = next;
        }
        if total.is_some_and(|n| n != seen.len()) || users.len() != self.count() {
            return Err(COUNT);
        }
        if self.product(&client)? != product {
            return Err("Microsoft 365 subscription changed during collection");
        }
        let report = serde_json::to_vec(&Report {
            tenant_id: self.reader.tenant,
            as_of: self.day.to_string(),
            complete: true,
            sku: product,
            users,
        })
        .map_err(|_| RESPONSE)?;
        if report.len() > 64 * 1024 * 1024 {
            return Err(SIZE);
        }
        parse(
            &report,
            self.roster,
            &self.people,
            self.reader.plan,
            self.reader.tenant,
            self.day,
        )?;
        Ok(report)
    }
}

fn named_page<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    check: impl Fn(&Value) -> Result<()>,
) -> Result<Page<T>> {
    let raw: Value = serde_json::from_slice(bytes).map_err(|_| RESPONSE)?;
    for item in raw["value"].as_array().ok_or(RESPONSE)? {
        complete_object(item)?;
        check(item)?;
    }
    drop(raw);
    serde_json::from_slice(bytes).map_err(|_| RESPONSE)
}

// Serde also accepts positional structs. A page cursor cannot complete a
// truncated collection within a single user.
fn complete_object(value: &Value) -> Result<()> {
    for (key, annotation) in value.as_object().ok_or(RESPONSE)? {
        if key.ends_with("@odata.nextLink") {
            return Err(PAGES);
        }
        if let Some(field) = key.strip_suffix("@odata.count") {
            let length = value[field].as_array().ok_or(PAGES)?.len();
            if annotation.as_u64() != Some(length as u64) {
                return Err(PAGES);
            }
        }
    }
    Ok(())
}
