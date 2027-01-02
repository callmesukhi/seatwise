//! Compare Entra grants with independently collected Graph v1.0 app roles.

mod groups;
pub use groups::EntraGroupComparison;
#[cfg(feature = "cli")]
mod live;
#[cfg(feature = "cli")]
pub(crate) use live::EntraReader;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::provider::{Entitlement, ProviderAssignments};
use super::{GrantKind, Grants, Owner, Policy, Scope, direct, distinct_ids, valid_key};
use crate::config::ObjectId;
use crate::user::lowercase_uuid;

const INVALID: &str = "expected a complete, minimized entra_app_roles v1 export";
const MAPPING: &str = "check the Entra tenant, enterprise application and one role per license";
const DIRECT: &str =
    "reconcile one direct Entra directory assignment per person, including protected users";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    version: u8,
    application: String,
    workspace: String,
    account: String,
    tenant_id: ObjectId,
    service_principal_id: ObjectId,
    roles: BTreeMap<String, Role>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Role {
    id: ObjectId,
    value: String,
}

impl Mapping {
    fn parse(
        bytes: &[u8],
        scope: Scope<'_>,
        policy: Option<&Policy>,
    ) -> Result<Self, &'static str> {
        let table: toml::Table = toml::from_str(std::str::from_utf8(bytes).map_err(|_| MAPPING)?)
            .map_err(|_| MAPPING)?;
        // Serde also accepts a positional array for a struct. Require named role fields.
        let roles = table
            .get("roles")
            .and_then(toml::Value::as_table)
            .ok_or(MAPPING)?;
        if !roles.values().all(toml::Value::is_table) {
            return Err(MAPPING);
        }
        let mapping: Self = table.try_into().map_err(|_| MAPPING)?;
        let mut ids = BTreeSet::new();
        let mut values = BTreeSet::new();
        if mapping.version != 1
            || mapping.application != scope.application
            || mapping.workspace != scope.workspace
            || Some(mapping.account.as_str()) != scope.account
            || mapping.service_principal_id == mapping.tenant_id
            || policy.is_some_and(|p| mapping.roles.keys().ne(p.licenses.keys()))
            || mapping.roles.keys().any(|tier| !valid_key(tier))
            || mapping.roles.values().any(|role| {
                role.value.is_empty()
                    || role.value.starts_with('.')
                    || role.value.len() > 120
                    || !role
                        .value
                        .bytes()
                        .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'))
                    || !values.insert(role.value.to_ascii_lowercase())
                    || !ids.insert(&role.id)
            })
            || !direct::supports(scope.application)
        {
            return Err(MAPPING);
        }
        Ok(mapping)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    kind: String,
    version: u8,
    tenant_id: ObjectId,
    as_of: String,
    complete: bool,
    total: usize,
    service_principal: Resource,
    pages: Vec<direct::Page<Assignment>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Resource {
    id: ObjectId,
    service_principal_type: String,
    account_enabled: bool,
    app_role_assignment_required: bool,
    app_roles: Vec<Definition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Definition {
    id: ObjectId,
    value: String,
    is_enabled: bool,
    allowed_member_types: Vec<String>,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Assignment {
    id: String,
    principal_id: ObjectId,
    principal_type: String,
    resource_id: ObjectId,
    app_role_id: ObjectId,
    #[serde(rename = "deletedDateTime")]
    _not_deleted: (),
}

/// Disjoint counts by directory principal. No identities, routing or approval.
#[derive(Debug, Default, Serialize)]
pub struct EntraRoles {
    /// Same principal, assignment ID and mapped role in both sources.
    pub matched: usize,
    /// Same principal but another assignment ID, regardless of role.
    pub replaced: usize,
    /// Same principal and assignment ID but a different mapped role.
    pub different_role: usize,
    /// Expected principals absent from Graph.
    pub missing: usize,
    /// Graph principals absent from the reconciled inventory.
    pub unexpected: usize,
}

impl EntraRoles {
    /// All supplied grants agree. Does not establish effective access or safe mutation.
    pub fn reconciled(&self) -> bool {
        self.matched > 0
            && self.replaced == 0
            && self.different_role == 0
            && self.missing == 0
            && self.unexpected == 0
    }
}

impl Resource {
    fn validate(&self, mapping: &Mapping) -> Result<BTreeSet<&ObjectId>, &'static str> {
        if self.id != mapping.service_principal_id
            || self.service_principal_type != "Application"
            || !self.account_enabled
            || !self.app_role_assignment_required
        {
            return Err(INVALID);
        }
        let expected: BTreeMap<_, _> = mapping.roles.values().map(|r| (&r.id, &r.value)).collect();
        let mut ids = BTreeSet::new();
        for role in &self.app_roles {
            if !role.is_enabled
                || role.allowed_member_types != ["User"]
                || !ids.insert(&role.id)
                || expected.get(&role.id).copied() != Some(&role.value)
            {
                return Err(MAPPING);
            }
        }
        if ids.len() != expected.len() {
            return Err(MAPPING);
        }
        Ok(ids)
    }
}

impl Export {
    fn named(raw: &serde_json::Value) -> bool {
        raw["service_principal"]["appRoles"]
            .as_array()
            .is_some_and(|roles| roles.iter().all(|role| role.is_object()))
            && direct::named_pages(raw)
    }

    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        // Reject positional records at every level, then check duplicate fields
        // against the original bytes, not a reserialized JSON object.
        let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if !Self::named(&raw) {
            return Err(INVALID);
        }
        drop(raw);
        serde_json::from_slice(bytes).map_err(|_| INVALID)
    }

    fn assignments(
        self,
        mapping: &Mapping,
        date: Date,
        principal_type: &str,
    ) -> Result<BTreeMap<String, Assignment>, &'static str> {
        let resource = self.service_principal;
        if self.kind != "entra_app_roles"
            || self.version != 1
            || self.as_of != date.to_string()
            || !self.complete
            || self.tenant_id != mapping.tenant_id
        {
            return Err(INVALID);
        }
        let definitions = resource.validate(mapping)?;
        let mut observed = BTreeMap::new();
        for grant in direct::records(self.pages, self.total).ok_or(INVALID)? {
            if grant.principal_type != principal_type
                || grant.resource_id != resource.id
                || grant.principal_id == resource.id
                || grant.principal_id == self.tenant_id
                || !definitions.contains(&grant.app_role_id)
                || observed
                    .insert(grant.principal_id.to_string(), grant)
                    .is_some()
            {
                return Err(
                    "expected one grant per principal of the selected type for the mapped enterprise application",
                );
            }
        }
        if !distinct_ids(observed.values().map(|grant| &grant.id)) {
            return Err(INVALID);
        }
        Ok(observed)
    }
}

pub(super) fn read_assignments(
    grouped: bool,
    scope: Scope<'_>,
    authority: &str,
    date: Date,
    mapping: &[u8],
    report: &[u8],
) -> Result<ProviderAssignments, &'static str> {
    let map = Mapping::parse(mapping, scope, None)?;
    if map.tenant_id.as_str() != authority {
        return Err(MAPPING);
    }
    let tiers: BTreeMap<_, _> = map.roles.iter().map(|(k, v)| (&v.id, k)).collect();
    let mut users = BTreeMap::new();
    let mut bindings = BTreeMap::new();
    if grouped {
        let observed = groups::Observed::read(report, &map, date)?;
        for (user, group) in observed.members {
            users.insert(
                user,
                Entitlement {
                    tier: tiers[&observed.assignments[&group].app_role_id].clone(),
                    application_user: None,
                    okta_status: None,
                    grant: Some(group),
                },
            );
        }
        for (group, grant) in observed.assignments {
            bindings.insert(group, (tiers[&grant.app_role_id].clone(), grant.id));
        }
    } else {
        for (user, grant) in Export::parse(report)?.assignments(&map, date, "User")? {
            users.insert(
                user,
                Entitlement {
                    tier: tiers[&grant.app_role_id].clone(),
                    application_user: None,
                    okta_status: None,
                    grant: Some(grant.id),
                },
            );
        }
    }
    Ok(ProviderAssignments {
        owner: Owner::Entra,
        users,
        groups: bindings,
    })
}

impl Grants {
    /// Compare a complete application inventory and independent directory CSVs
    /// with a reviewed TOML role map and minimized Graph `appRoleAssignedTo` JSON.
    /// Confirm the nonfuture UTC date and actual tenant independently. Does not
    /// establish commercial entitlement, user status, isolation or in-place support.
    pub fn compare_entra_roles(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<EntraRoles, &'static str> {
        if mapping_toml.len() > 1024 * 1024 || report_json.len() > 16 * 1024 * 1024 {
            return Err("maximum Entra role map 1 MiB and report 16 MiB");
        }
        let mapping = Mapping::parse(mapping_toml, scope, Some(policy))?;
        let rows = self.directory_users(
            scope,
            inventory,
            policy,
            date,
            (Owner::Entra, GrantKind::Direct),
            mapping.tenant_id.as_str(),
        )?;
        let mut observed = Export::parse(report_json)?.assignments(&mapping, date, "User")?;
        let mut result = EntraRoles::default();
        for (row, subject) in rows {
            if !lowercase_uuid(&subject.user_id)
                || subject.user_id == mapping.service_principal_id.as_str()
                || subject.user_id == subject.authority_id
            {
                return Err(DIRECT);
            }
            let expected = mapping.roles.get(&row.license).ok_or(MAPPING)?;
            match observed.remove(&subject.user_id) {
                None => result.missing += 1,
                Some(g) if g.id != subject.grant_id => result.replaced += 1,
                Some(g) if g.app_role_id != expected.id => result.different_role += 1,
                Some(_) => result.matched += 1,
            }
        }
        result.unexpected = observed.len();
        Ok(result)
    }
}
