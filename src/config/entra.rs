use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ConfigIssue, valid_figma_id};
use crate::Seat;

// Entra IDs from configuration, Graph, SCIM and snapshots must compare the
// same way and be safe as a single path segment. The nil GUID is Default Access.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(crate) struct ObjectId(String);

impl TryFrom<String> for ObjectId {
    type Error = &'static str;

    fn try_from(mut id: String) -> Result<Self, Self::Error> {
        if id.len() != 36
            || id == "00000000-0000-0000-0000-000000000000"
            || !id.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
        {
            return Err("expected a nonzero Entra object GUID");
        }
        id.make_ascii_lowercase();
        Ok(Self(id))
    }
}

impl ObjectId {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One Microsoft Entra directory, its Figma enterprise app and downstream tenant.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entra {
    tenant_id: ObjectId,
    service_principal_id: ObjectId,
    figma_tenant_id: String,
    groups: Option<EntraGroups>,
}

/// Administrator-confirmed security group object IDs, not names or role IDs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EntraGroups {
    full: ObjectId,
    dev: ObjectId,
    collab: ObjectId,
    view: ObjectId,
}

impl EntraGroups {
    /// The dedicated security group for this seat.
    #[must_use]
    pub fn id(&self, seat: Seat) -> &str {
        match seat {
            Seat::Full => &self.full,
            Seat::Dev => &self.dev,
            Seat::Collab => &self.collab,
            Seat::View => &self.view,
        }
        .as_str()
    }
}

impl Entra {
    /// Entra directory ID to verify against Microsoft Graph.
    #[must_use]
    pub fn tenant_id(&self) -> &str {
        self.tenant_id.as_str()
    }

    /// Figma enterprise application object ID, not the application (client) ID.
    #[must_use]
    pub fn service_principal_id(&self) -> &str {
        self.service_principal_id.as_str()
    }

    /// Figma tenant for read-only SCIM verification.
    #[must_use]
    pub fn figma_tenant_id(&self) -> &str {
        &self.figma_tenant_id
    }

    /// The four reviewed group IDs. Omit for discovery and credential setup.
    #[must_use]
    pub const fn groups(&self) -> Option<&EntraGroups> {
        self.groups.as_ref()
    }

    pub(super) fn validate(&self, issues: &mut Vec<ConfigIssue>) {
        if !valid_figma_id(&self.figma_tenant_id) {
            issues.push(ConfigIssue::InvalidEntra(
                "figma_tenant_id must be a positive decimal Figma tenant ID",
            ));
        }
        let mut ids = BTreeSet::from([self.tenant_id(), self.service_principal_id()]);
        if ids.len() != 2
            || self.groups().is_some_and(|groups| {
                Seat::ALL
                    .into_iter()
                    .any(|seat| !ids.insert(groups.id(seat)))
            })
        {
            issues.push(ConfigIssue::InvalidEntra(
                "tenant, service principal and group IDs must be distinct",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Config;

    const ORG: &str = r#"
        mode = "identity_provider"
        figma_plan = "enterprise"
        [entra]
        tenant_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
        service_principal_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
        figma_tenant_id = "123"
    "#;
    const GROUPS: &str = r#"
        [entra.groups]
        full = "cccccccc-cccc-cccc-cccc-cccccccccccc"
        dev = "dddddddd-dddd-dddd-dddd-dddddddddddd"
        collab = "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"
        view = "ffffffff-ffff-ffff-ffff-ffffffffffff"
    "#;

    #[test]
    fn discovery_needs_no_groups_but_never_accepts_another_provider_or_a_secret() {
        let config = Config::from_toml_str(ORG).unwrap();
        assert!(config.entra().unwrap().groups().is_none());
        for extra in [
            "token = 'example'",
            "graph_url = 'https://example.com'",
            "[figma_direct]\ntenant_id = '123'",
            "[okta]\ndomain = 'seatwise-example.okta.com'\napp_id = '0oaExample'\nfigma_tenant_id = '123'",
        ] {
            assert!(Config::from_toml_str(&format!("{ORG}{extra}")).is_err());
        }
    }

    #[test]
    fn directory_and_group_ids_are_canonical_distinct_guids() {
        let policy = format!("{ORG}{GROUPS}");
        Config::from_toml_str(&policy).unwrap();
        for invalid in [
            policy.replace("123", "0123"),
            policy.replace("aaaaaaaa-", "aaaa/aaa-"),
            policy.replace("bbbbbbbb-", "bbbbbbbb?"),
            policy.replace("dddddddd-dddd-dddd-dddd-dddddddddddd", "Dev"),
            policy.replace(
                "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
                "CCCCCCCC-CCCC-CCCC-CCCC-CCCCCCCCCCCC",
            ),
            policy.replace(
                "ffffffff-ffff-ffff-ffff-ffffffffffff",
                "00000000-0000-0000-0000-000000000000",
            ),
            policy.replace("view =", "admin ="),
            policy.replace("view = \"ffffffff-ffff-ffff-ffff-ffffffffffff\"", ""),
        ] {
            assert!(Config::from_toml_str(&invalid).is_err());
        }
    }
}
