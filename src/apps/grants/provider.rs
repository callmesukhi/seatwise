//! Facts observable in an independent provider export, without today's roster or policy.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{Owner, Scope, entra, okta};

pub(in crate::apps) struct ProviderAssignments {
    /// Directory principal -> observed entitlement.
    pub users: BTreeMap<String, Entitlement>,
    /// Group ID -> (tier, Entra assignment ID or Okta priority), even for empty groups.
    pub groups: BTreeMap<String, (String, String)>,
}

pub(in crate::apps) struct Entitlement {
    pub tier: String,
    // Only Okta exposes the downstream account. Its direct app user ID
    // identifies the principal, not an immutable assignment.
    pub application_user: Option<String>,
    pub grant: Option<String>,
}

impl ProviderAssignments {
    pub fn read(
        owner: Owner,
        groups: bool,
        scope: Scope<'_>,
        authority: &str,
        date: Date,
        map: &[u8],
        report: &[u8],
    ) -> Result<Self, &'static str> {
        match owner {
            Owner::Okta => okta::read_assignments(groups, scope, authority, date, map, report),
            Owner::Entra => entra::read_assignments(groups, scope, authority, date, map, report),
            _ => Err("provider replay requires an Okta or Entra directory snapshot"),
        }
    }
}
