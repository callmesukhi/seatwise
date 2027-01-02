//! Graph group properties shared by the live Figma reader and saved exports.

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use crate::config::ObjectId;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Group {
    pub(crate) id: ObjectId,
    security_enabled: bool,
    mail_enabled: bool,
    group_types: Vec<String>,
    assigned_licenses: Vec<IgnoredAny>,
    // Selected properties can legitimately be null, but not absent.
    is_assignable_to_role: Value,
    is_management_restricted: Value,
    visibility: Value,
    on_premises_sync_enabled: Value,
    on_premises_security_identifier: Value,
    membership_rule: Value,
    membership_rule_processing_state: Value,
}

impl Group {
    pub(crate) const FIELDS: &str = "id,securityEnabled,mailEnabled,groupTypes,assignedLicenses,isAssignableToRole,isManagementRestricted,visibility,onPremisesSyncEnabled,onPremisesSecurityIdentifier,membershipRule,membershipRuleProcessingState";

    pub(crate) fn is_dedicated(&self) -> bool {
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
