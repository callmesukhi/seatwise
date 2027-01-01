use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{ConfigIssue, valid_figma_id};
use crate::Seat;

/// How to present an administrator-supplied Okta token. There is no fallback.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OktaAuth {
    /// Scoped OAuth 2.0 access token from the org authorization server.
    #[default]
    OAuth,
    /// An explicitly enabled Okta API token.
    Ssws,
}

/// Non-secret settings for one Okta app and its downstream Figma tenant.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Okta {
    domain: String,
    app_id: String,
    figma_tenant_id: String,
    #[serde(default)]
    auth: OktaAuth,
    groups: Option<OktaGroups>,
}

/// Immutable Okta group IDs, not display names or Group Push mappings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OktaGroups {
    full: String,
    dev: String,
    collab: String,
    view: String,
}

impl OktaGroups {
    /// The administrator-confirmed assignment group for this seat.
    #[must_use]
    pub fn id(&self, seat: Seat) -> &str {
        match seat {
            Seat::Full => &self.full,
            Seat::Dev => &self.dev,
            Seat::Collab => &self.collab,
            Seat::View => &self.view,
        }
    }
}

impl Okta {
    /// Canonical Okta org hostname without a scheme, port or path.
    #[must_use]
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The existing Figma application instance in Okta.
    #[must_use]
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// Figma tenant for read-only SCIM verification.
    #[must_use]
    pub fn figma_tenant_id(&self) -> &str {
        &self.figma_tenant_id
    }

    /// Authentication scheme for Okta, independent of Figma's SCIM token.
    #[must_use]
    pub const fn auth(&self) -> OktaAuth {
        self.auth
    }

    /// Omit the mapping for discovery only. Preview and apply require it.
    #[must_use]
    pub const fn groups(&self) -> Option<&OktaGroups> {
        self.groups.as_ref()
    }

    pub(super) fn validate(&self, issues: &mut Vec<ConfigIssue>) {
        if !valid_domain(&self.domain) {
            issues.push(ConfigIssue::InvalidOkta(
                "domain must be a lowercase org hostname under okta.com, okta-emea.com or oktapreview.com",
            ));
        }
        if !valid_okta_id(&self.app_id, "0oa") {
            issues.push(ConfigIssue::InvalidOkta("app_id must be an Okta app ID"));
        }
        if !valid_figma_id(&self.figma_tenant_id) {
            issues.push(ConfigIssue::InvalidOkta(
                "figma_tenant_id must be a positive decimal Figma tenant ID",
            ));
        }
        if let Some(groups) = &self.groups {
            let ids = Seat::ALL.map(|seat| groups.id(seat));
            if !ids.iter().all(|id| valid_okta_id(id, "00g")) || BTreeSet::from(ids).len() != 4 {
                issues.push(ConfigIssue::InvalidOkta(
                    "groups must contain four distinct Okta group IDs",
                ));
            }
        }
    }
}

// Only canonical Okta org hosts may receive credentials; not custom domains
// or the Admin Console alias. https://developer.okta.com/docs/concepts/okta-organizations/
pub(crate) fn valid_domain(domain: &str) -> bool {
    let Some((org, suffix)) = domain.split_once('.') else {
        return false;
    };
    matches!(suffix, "okta.com" | "okta-emea.com" | "oktapreview.com")
        && (1..=63).contains(&org.len())
        && !org.starts_with('-')
        && !org.ends_with('-')
        && !org.ends_with("-admin")
        && org
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn valid_okta_id(id: &str, prefix: &str) -> bool {
    id.starts_with(prefix)
        && id.len() > prefix.len()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    const ORG: &str = r#"
        mode = "identity_provider"
        figma_plan = "enterprise"
        [okta]
        domain = "seatwise-example.okta.com"
        app_id = "0oaExample"
        figma_tenant_id = "123"
    "#;
    const GROUPS: &str = r#"
        [okta.groups]
        full = "00gFull"
        dev = "00gDev"
        collab = "00gCollab"
        view = "00gView"
    "#;

    #[test]
    fn discovery_defaults_to_oauth_and_cannot_share_a_direct_policy() {
        let config = Config::from_toml_str(ORG).unwrap();
        let okta = config.okta().unwrap();
        assert_eq!(okta.auth(), OktaAuth::OAuth);
        assert!(okta.groups().is_none());
        let config = Config::from_toml_str(&format!("{ORG}auth = 'ssws'\n{GROUPS}")).unwrap();
        let okta = config.okta().unwrap();
        assert_eq!(okta.auth(), OktaAuth::Ssws);
        assert_eq!(okta.groups().unwrap().id(Seat::View), "00gView");
        for extra in [
            "token = 'example'",
            "auth = 'basic'",
            "[figma_direct]\ntenant_id = '123'",
        ] {
            assert!(Config::from_toml_str(&format!("{ORG}{extra}")).is_err());
        }
    }

    #[test]
    fn only_canonical_hosts_and_complete_unambiguous_id_mappings_are_accepted() {
        for suffix in ["okta-emea.com", "oktapreview.com"] {
            Config::from_toml_str(&ORG.replace("okta.com", suffix)).unwrap();
        }
        for host in [
            "https://example.okta.com",
            "example.okta.com.example.com",
            "foo.example.okta.com",
            "example-admin.okta.com",
            "example.okta.com:443",
            "example.okta.com/x",
            "example@other.okta.com",
            ".okta.com",
            "example.com",
        ] {
            assert!(
                Config::from_toml_str(&ORG.replace("seatwise-example.okta.com", host)).is_err()
            );
        }
        let full = format!("{ORG}{GROUPS}");
        for invalid in [
            full.replace("0oaExample", "0oaA/users"),
            full.replace("123", "0123"),
            full.replace("00gView", "View"),
            full.replace("00gDev", "00gFull"),
            full.replace("00gCollab", "00gCollab?filter"),
            full.replace("view = \"00gView\"", ""),
            full.replace("full =", "admin ="),
        ] {
            assert!(Config::from_toml_str(&invalid).is_err());
        }
    }
}
