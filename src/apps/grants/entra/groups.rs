//! Cross-check both directions of each group grant and its direct membership.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Assignment, Export, GrantKind, Grants, Mapping, Owner, Policy, Scope, direct};
use crate::config::ObjectId;
use crate::entra_group::Group;
use crate::user::lowercase_uuid;

const INVALID: &str = "expected a complete, minimized entra_groups v1 export";
const UNSAFE_GROUP: &str =
    "check dedicated static groups, their sole app assignments and complete direct memberships";
const DIRECTORY: &str = "expected one Entra security group per tier and distinct user object IDs";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    kind: String,
    version: u8,
    roles: Export,
    groups: Vec<Evidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    properties: Group,
    #[serde(rename = "appRoleAssignments")]
    assignments: Vec<Assignment>,
    #[serde(rename = "memberOf")]
    parents: Vec<IgnoredAny>,
    dedicated: bool,
    service_principals_checked: bool,
    complete: bool,
    total: usize,
    pages: Vec<direct::Page<Member>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    #[serde(rename = "@odata.type")]
    kind: String,
    id: ObjectId,
}

/// Aggregate comparison of directory CSVs with Entra groups and their direct users.
/// Group counts include empty groups. User counts are disjoint, including protected people.
#[derive(Debug, Default, Serialize)]
pub struct EntraGroupComparison {
    /// Same directory user, group and mapped role.
    pub matched: usize,
    /// Directory user now in a different group, regardless of role.
    pub different_group: usize,
    /// Same directory user and group, but another role.
    pub different_role: usize,
    /// Expected users absent from all reported groups.
    pub missing: usize,
    /// Reported users absent from the reconciled inventory.
    pub unexpected: usize,
    /// Groups in the directory CSVs but not assigned in Graph.
    pub missing_groups: usize,
    /// Groups assigned in Graph but not in the directory CSVs.
    pub unexpected_groups: usize,
}

impl EntraGroupComparison {
    /// All supplied assignments and members agree. This is not change authorization.
    pub fn reconciled(&self) -> bool {
        self.matched > 0
            && self.different_group == 0
            && self.different_role == 0
            && self.missing == 0
            && self.unexpected == 0
            && self.missing_groups == 0
            && self.unexpected_groups == 0
    }
}

impl Report {
    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if !Export::named(&raw["roles"])
            || !raw["groups"].as_array().is_some_and(|groups| {
                groups.iter().all(|g| {
                    // Live Graph responses may include annotations; saved evidence may not.
                    g["properties"].as_object().is_some_and(|fields| {
                        fields
                            .keys()
                            .all(|k| Group::FIELDS.split(',').any(|f| f == k))
                    }) && g["appRoleAssignments"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().all(Value::is_object))
                        && direct::named_pages(g)
                })
            })
        {
            return Err(INVALID);
        }
        drop(raw);
        let report: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if report.kind != "entra_groups" || report.version != 1 {
            return Err(INVALID);
        }
        Ok(report)
    }
}

impl Grants {
    /// Compare one Entra group per tier against a reviewed role map and independent
    /// `entra_groups` JSON. Supply the full directory and confirm the UTC date,
    /// tenant, isolation and member coverage independently. No effective app access,
    /// Microsoft 365 license or permission to change membership is inferred.
    pub fn compare_entra_groups(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<EntraGroupComparison, &'static str> {
        if mapping_toml.len() > 1024 * 1024 || report_json.len() > 16 * 1024 * 1024 {
            return Err("maximum Entra role map 1 MiB and report 16 MiB");
        }
        let map = Mapping::parse(mapping_toml, scope, Some(policy))?;
        let rows = self.directory_users(
            scope,
            inventory,
            policy,
            date,
            (Owner::Entra, GrantKind::Group),
            map.tenant_id.as_str(),
        )?;
        let mut tiers = BTreeMap::new();
        let valid = |id: &str| {
            lowercase_uuid(id)
                && id != map.tenant_id.as_str()
                && id != map.service_principal_id.as_str()
        };
        for (row, subject) in &rows {
            if !valid(&subject.grant_id)
                || !valid(&subject.user_id)
                || !map.roles.contains_key(&row.license)
                || tiers
                    .insert(&row.license, subject.grant_id.as_str())
                    .is_some_and(|prior| prior != subject.grant_id)
            {
                return Err(DIRECTORY);
            }
        }
        let expected: BTreeSet<_> = tiers.into_values().collect();
        let Observed {
            assignments: incoming,
            members: mut users,
        } = Observed::read(report_json, &map, date)?;
        let observed: BTreeSet<_> = incoming.keys().map(String::as_str).collect();
        let mut result = EntraGroupComparison {
            missing_groups: expected.difference(&observed).count(),
            unexpected_groups: observed.difference(&expected).count(),
            ..EntraGroupComparison::default()
        };
        let group_id = |id: &str| expected.contains(id) || observed.contains(id);
        if users.keys().any(|user| expected.contains(user.as_str())) {
            return Err(UNSAFE_GROUP);
        }
        for (row, subject) in rows {
            if group_id(&subject.user_id) {
                return Err(DIRECTORY);
            }
            match users.remove(subject.user_id.as_str()) {
                None => result.missing += 1,
                Some(group) if group != subject.grant_id => result.different_group += 1,
                Some(group) if incoming[&group].app_role_id != map.roles[&row.license].id => {
                    result.different_role += 1
                }
                Some(_) => result.matched += 1,
            }
        }
        result.unexpected = users.len();
        Ok(result)
    }
}

pub(super) struct Observed {
    pub assignments: BTreeMap<String, Assignment>,
    pub members: BTreeMap<String, String>,
}

impl Observed {
    pub(super) fn read(bytes: &[u8], map: &Mapping, date: Date) -> Result<Self, &'static str> {
        let report = Report::parse(bytes)?;
        let incoming = report.roles.assignments(map, date, "Group")?;
        let mut users = BTreeMap::new();
        let mut checked = BTreeSet::new();
        for group in report.groups {
            let grant = incoming.get(group.properties.id.as_str()).ok_or(INVALID)?;
            if !checked.insert(&grant.principal_id)
                || !group.complete
                || !group.dedicated
                || !group.service_principals_checked
                || !group.properties.is_dedicated()
                || !group.parents.is_empty()
                || group.assignments.as_slice() != std::slice::from_ref(grant)
            {
                return Err(UNSAFE_GROUP);
            }
            for member in direct::records(group.pages, group.total).ok_or(INVALID)? {
                let user = member.id.as_str();
                if member.kind != "#microsoft.graph.user"
                    || !lowercase_uuid(user)
                    || user == map.tenant_id.as_str()
                    || user == map.service_principal_id.as_str()
                    || incoming.contains_key(user)
                    || users
                        .insert(user.to_owned(), grant.principal_id.to_string())
                        .is_some()
                {
                    return Err(UNSAFE_GROUP);
                }
            }
        }
        if checked.len() != incoming.len() {
            return Err(INVALID);
        }
        Ok(Self {
            assignments: incoming,
            members: users,
        })
    }
}
