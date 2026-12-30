//! Entra assigns groups to app roles. Names and assignment order do not
//! identify a seat, and an unrelated group grant can change other access.

use std::collections::BTreeSet;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{Error, Graph, Result};
use crate::Seat;
use crate::config::{EntraGroups, ObjectId};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    pub(crate) seat: Seat,
    pub(crate) group_id: ObjectId,
    pub(crate) role_id: ObjectId,
}

pub(crate) struct Mapping {
    pub(crate) grants: Vec<Grant>,
}

impl Mapping {
    pub(crate) fn matches(&self, groups: &EntraGroups) -> bool {
        self.grants
            .iter()
            .all(|g| g.group_id.as_str() == groups.id(g.seat))
    }

    pub(super) fn grant(&self, seat: Seat) -> &Grant {
        self.grants
            .iter()
            .find(|g| g.seat == seat)
            .expect("validated four-seat mapping")
    }
}

#[derive(Deserialize)]
struct Directory {
    id: ObjectId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct App {
    id: ObjectId,
    account_enabled: bool,
    service_principal_type: String,
    preferred_single_sign_on_mode: Option<String>,
    app_role_assignment_required: bool,
    app_roles: Vec<Role>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Role {
    id: ObjectId,
    value: Option<String>,
    is_enabled: bool,
    allowed_member_types: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RoleAssignment {
    principal_type: String,
    principal_id: ObjectId,
    resource_id: ObjectId,
    app_role_id: ObjectId,
}

pub(super) const ROLE_FIELDS: &str = "$select=principalId,principalType,resourceId,appRoleId";

impl RoleAssignment {
    pub(super) fn matches(&self, app: &str, grant: &Grant) -> bool {
        self.principal_type == "Group"
            && self.resource_id.as_str() == app
            && self.principal_id == grant.group_id
            && self.app_role_id == grant.role_id
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    id: ObjectId,
    security_enabled: bool,
    mail_enabled: bool,
    group_types: Vec<String>,
    assigned_licenses: Vec<IgnoredAny>,
    // These selected properties can legitimately be null, but not absent.
    is_assignable_to_role: Value,
    is_management_restricted: Value,
    visibility: Value,
    on_premises_sync_enabled: Value,
    on_premises_security_identifier: Value,
    membership_rule: Value,
    membership_rule_processing_state: Value,
}

impl Group {
    fn is_dedicated(&self) -> bool {
        self.security_enabled
            && !self.mail_enabled
            && self.group_types.is_empty()
            && self.assigned_licenses.is_empty()
            && matches!(self.is_assignable_to_role, Value::Null | Value::Bool(false))
            && matches!(
                self.is_management_restricted,
                Value::Null | Value::Bool(false)
            )
            && (self.visibility.is_null() || self.visibility == "Private")
            && self.on_premises_sync_enabled.is_null()
            && self.on_premises_security_identifier.is_null()
            && self.membership_rule.is_null()
            && self.membership_rule_processing_state.is_null()
    }
}

impl Graph<'_> {
    pub(crate) fn discover(&self) -> Result<Mapping> {
        let orgs = self.list::<Directory>("organization?$select=id")?;
        if !matches!(orgs.as_slice(), [org] if org.id.as_str() == self.settings.tenant_id()) {
            return Err(Error::Tenant);
        }
        let app = self.settings.service_principal_id();
        let instance: App = self.get(&format!(
            "servicePrincipals/{app}?$select=id,accountEnabled,servicePrincipalType,preferredSingleSignOnMode,appRoleAssignmentRequired,appRoles"
        ))?;
        if instance.id.as_str() != app
            || !instance.account_enabled
            || instance.service_principal_type != "Application"
            || instance.preferred_single_sign_on_mode.as_deref() != Some("saml")
            || !instance.app_role_assignment_required
        {
            return Err(Error::Application);
        }
        self.check_provisioning()?;
        let rows = self.list::<RoleAssignment>(&format!(
            "servicePrincipals/{app}/appRoleAssignedTo?{ROLE_FIELDS}"
        ))?;
        let mut groups = BTreeSet::new();
        let mut roles = BTreeSet::new();
        if rows.len() != Seat::ALL.len() || instance.app_roles.iter().any(|r| !roles.insert(&r.id))
        {
            return Err(Error::Assignments);
        }
        let mut grants = Vec::new();
        for seat in Seat::ALL.into_iter().rev() {
            let mut matches = instance
                .app_roles
                .iter()
                .filter(|r| r.value.as_deref() == Some(seat.as_str()));
            let role = matches.next().ok_or(Error::Assignments)?;
            if matches.next().is_some() || !role.is_enabled || role.allowed_member_types != ["User"]
            {
                return Err(Error::Assignments);
            }
            let row = rows
                .iter()
                .find(|r| r.app_role_id == role.id)
                .ok_or(Error::Assignments)?;
            if row.principal_type != "Group"
                || row.resource_id.as_str() != app
                || !groups.insert(&row.principal_id)
            {
                return Err(Error::Assignments);
            }
            grants.push(Grant {
                seat,
                group_id: row.principal_id.clone(),
                role_id: role.id.clone(),
            });
        }
        // Dynamic memberOf rules can grant access elsewhere based on a static
        // group's membership, without making that group their direct parent.
        let path = "groups?$filter=groupTypes/any(c:c%20eq%20%27DynamicMembership%27)&$select=membershipRule&$count=true";
        for rule in self.list::<Value>(path)? {
            let text = rule["membershipRule"]
                .as_str()
                .ok_or(Error::Ownership)?
                .to_ascii_lowercase();
            if groups.iter().any(|id| text.contains(id.as_str())) {
                return Err(Error::Ownership);
            }
        }
        for grant in &grants {
            self.check_group(grant)?;
        }
        Ok(Mapping { grants })
    }

    fn check_group(&self, grant: &Grant) -> Result<()> {
        let id = &grant.group_id;
        let group: Group = self.get(&format!(
            "groups/{id}?$select=id,securityEnabled,mailEnabled,groupTypes,assignedLicenses,isAssignableToRole,isManagementRestricted,visibility,onPremisesSyncEnabled,onPremisesSecurityIdentifier,membershipRule,membershipRuleProcessingState"
        ))?;
        if group.id != *id || !group.is_dedicated() {
            return Err(Error::Ownership);
        }
        let apps =
            self.list::<RoleAssignment>(&format!("groups/{id}/appRoleAssignments?{ROLE_FIELDS}"))?;
        if !matches!(apps.as_slice(), [row] if row.matches(self.settings.service_principal_id(), grant))
            || !self
                .list::<IgnoredAny>(&format!("groups/{id}/memberOf?$select=id"))?
                .is_empty()
            || !self
                .list::<IgnoredAny>(&format!(
                    "groups/{id}/members/microsoft.graph.group?$select=id&$count=true"
                ))?
                .is_empty()
        {
            return Err(Error::Ownership);
        }
        Ok(())
    }

    pub(super) fn check_mapping(&self, groups: &EntraGroups) -> Result<Mapping> {
        let mapping = self.discover()?;
        if !mapping.matches(groups) {
            return Err(Error::Mapping);
        }
        Ok(mapping)
    }
}
