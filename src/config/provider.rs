use serde::{Deserialize, Serialize};

use super::{ConfigIssue, ObjectId, valid_figma_id, valid_host};
use crate::provider::{SeatGroups, opaque_id};

/// Additional directory sources. These can reconcile but cannot apply changes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum), value(rename_all = "lower"))]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Google Workspace Admin SDK.
    Google,
    /// OneLogin assignment roles.
    OneLogin,
    /// JumpCloud user groups.
    JumpCloud,
    /// PingOne environment groups.
    PingOne,
    /// Keycloak realm groups.
    Keycloak,
    /// A trusted local export from a custom connector.
    Custom,
}

impl ProviderKind {
    /// TOML key, hybrid owner and command-line identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::OneLogin => "onelogin",
            Self::JumpCloud => "jumpcloud",
            Self::PingOne => "pingone",
            Self::Keycloak => "keycloak",
            Self::Custom => "custom",
        }
    }

    pub(crate) fn valid_object(self, id: &str) -> bool {
        match self {
            Self::Google => {
                (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
            }
            Self::OneLogin => id
                .parse::<u64>()
                .is_ok_and(|n| n > 0 && n.to_string() == id),
            Self::JumpCloud => {
                id.len() == 24
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }
            Self::PingOne | Self::Keycloak => {
                ObjectId::try_from(id.to_owned()).is_ok_and(|v| v.as_str() == id)
            }
            Self::Custom => opaque_id(id),
        }
    }
}

/// Validated provider scope and the existing group or role mapping.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    directory_id: String,
    host: Option<String>,
    figma_tenant_id: String,
    groups: SeatGroups,
}

impl Connection {
    /// Customer ID, subdomain, organization ID, environment ID, realm or custom scope.
    pub fn directory_id(&self) -> &str {
        &self.directory_id
    }

    /// Downstream Figma SAML tenant ID.
    pub fn figma_tenant_id(&self) -> &str {
        &self.figma_tenant_id
    }

    /// Four existing, distinct group IDs (role IDs for OneLogin).
    pub fn groups(&self) -> &SeatGroups {
        &self.groups
    }

    pub(crate) fn endpoint(&self, kind: ProviderKind) -> Option<String> {
        let id = self.directory_id();
        let host = self.host.as_deref();
        use ProviderKind::*;
        match kind {
            Google
                if host.is_none()
                    && id.starts_with('C')
                    && id.len() > 1
                    && kind.valid_object(id) =>
            {
                Some("https://admin.googleapis.com/admin/directory/v1".into())
            }
            OneLogin
                if host.is_none()
                    && !id.contains('.')
                    && valid_host(&format!("{id}.onelogin.com")) =>
            {
                Some(format!("https://{id}.onelogin.com/api/2"))
            }
            JumpCloud if kind.valid_object(id) => {
                let domain = host.unwrap_or("console.jumpcloud.com");
                matches!(
                    domain,
                    "console.jumpcloud.com"
                        | "console.eu.jumpcloud.com"
                        | "console.in.jumpcloud.com"
                )
                .then(|| format!("https://{domain}/api"))
            }
            PingOne if kind.valid_object(id) => {
                let domain = host.unwrap_or("api.pingone.com");
                matches!(
                    domain.strip_prefix("api.pingone.")?,
                    "com" | "ca" | "eu" | "com.au" | "sg" | "asia"
                )
                .then(|| format!("https://{domain}/v1/environments/{id}"))
            }
            Keycloak if opaque_id(id) && valid_host(host?) => {
                Some(format!("https://{}/admin/realms/{id}", host?))
            }
            _ => None,
        }
    }

    pub(super) fn validate(&self, kind: ProviderKind, issues: &mut Vec<ConfigIssue>) {
        let scoped = if kind == ProviderKind::Custom {
            self.host.is_none() && opaque_id(self.directory_id())
        } else {
            self.endpoint(kind).is_some()
        };
        if !scoped || !valid_figma_id(self.figma_tenant_id()) {
            issues.push(ConfigIssue::InvalidProvider(
                kind,
                "invalid directory_id, host or figma_tenant_id",
            ));
        }
        if self.groups.iter().any(|(_, id)| !kind.valid_object(id)) {
            issues.push(ConfigIssue::InvalidProvider(
                kind,
                "expected immutable group or role IDs",
            ));
        }
    }
}
