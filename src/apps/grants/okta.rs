//! Compare Okta app users with independent directory and application inventories.

mod groups;
pub use groups::OktaGroupComparison;
#[cfg(feature = "cli")]
mod live;
#[cfg(feature = "cli")]
pub(crate) use live::OktaReader;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::provider::{Entitlement, ProviderAssignments};
use super::{GrantKind, Grants, Owner, Policy, Scope, direct, distinct_ids, valid_key};
use crate::config::{valid_okta_domain, valid_okta_id};

const INVALID: &str =
    "expected a complete, minimized okta_app_users v1 export for this org, app and date";
const MAPPING: &str =
    "check the Okta org domain, app ID and one distinct profile value per license";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    version: u8,
    application: String,
    workspace: String,
    account: String,
    domain: String,
    app_id: String,
    attribute: String,
    tiers: BTreeMap<String, String>,
}

impl Mapping {
    fn parse(
        bytes: &[u8],
        scope: Scope<'_>,
        policy: Option<&Policy>,
    ) -> Result<Self, &'static str> {
        let map: Self = toml::from_str(std::str::from_utf8(bytes).map_err(|_| MAPPING)?)
            .map_err(|_| MAPPING)?;
        let mut values = BTreeSet::new();
        if map.version != 1
            || map.application != scope.application
            || map.workspace != scope.workspace
            || Some(map.account.as_str()) != scope.account
            || !direct::supports(scope.application)
            || !valid_okta_domain(&map.domain)
            || !valid_okta_id(&map.app_id, "0oa")
            || !(1..=128).contains(&map.attribute.len())
            || !map
                .attribute
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || policy.is_some_and(|p| map.tiers.keys().ne(p.licenses.keys()))
            || map.tiers.keys().any(|tier| !valid_key(tier))
            || map.tiers.values().any(|value| {
                value.is_empty()
                    || value.len() > 256
                    || value.trim() != value
                    || value.chars().any(char::is_control)
                    || !values.insert(value.to_lowercase())
            })
        {
            return Err(MAPPING);
        }
        Ok(map)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    kind: String,
    version: u8,
    as_of: String,
    domain: String,
    app: App,
    complete: bool,
    total: usize,
    pages: Vec<direct::Page<AppUser>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    id: String,
    status: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct AppUser {
    id: String,
    external_id: String,
    scope: String,
    status: String,
    sync_state: String,
    #[serde(deserialize_with = "attribute")]
    profile: (String, String),
}

// Keep the vendor's actual attribute name. A map would collapse duplicate keys.
fn attribute<'de, D: de::Deserializer<'de>>(d: D) -> Result<(String, String), D::Error> {
    struct Attribute;
    impl<'de> Visitor<'de> for Attribute {
        type Value = (String, String);

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("one Okta app profile attribute")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let entry = map
                .next_entry()?
                .ok_or_else(|| de::Error::invalid_length(0, &self))?;
            if map.next_key::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::invalid_length(2, &self));
            }
            Ok(entry)
        }
    }
    d.deserialize_map(Attribute)
}

impl Export {
    fn named(raw: &serde_json::Value) -> bool {
        raw["app"].is_object() && direct::named_pages(raw)
    }

    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if !Self::named(&raw) {
            return Err(INVALID);
        }
        drop(raw);
        serde_json::from_slice(bytes).map_err(|_| INVALID)
    }

    fn users(
        self,
        map: &Mapping,
        date: Date,
        scope: &str,
    ) -> Result<BTreeMap<String, AppUser>, &'static str> {
        if self.kind != "okta_app_users"
            || self.version != 1
            || !self.complete
            || self.as_of != date.to_string()
            || self.domain != map.domain
            || self.app.id != map.app_id
            || self.app.status != "ACTIVE"
            || self.pages.iter().any(|page| page.value.len() > 500)
        {
            return Err(INVALID);
        }
        let values: BTreeSet<_> = map.tiers.values().collect();
        let mut users = BTreeMap::new();
        for user in direct::records(self.pages, self.total).ok_or(INVALID)? {
            if user.scope != scope
                || !matches!(user.status.as_str(), "ACTIVE" | "PROVISIONED")
                || user.sync_state != "SYNCHRONIZED"
            {
                return Err(
                    "check Okta assignment scope, synchronization and ACTIVE or PROVISIONED status",
                );
            }
            if user.profile.0 != map.attribute || !values.contains(&user.profile.1) {
                return Err(MAPPING);
            }
            if !valid_okta_id(&user.id, "00u") || users.insert(user.id.clone(), user).is_some() {
                return Err(INVALID);
            }
        }
        if !distinct_ids(users.keys()) || !distinct_ids(users.values().map(|u| &u.external_id)) {
            return Err("expected unique Okta user IDs and linked application accounts");
        }
        Ok(users)
    }
}

/// Disjoint comparisons by Okta user, including protected people. No identifiers.
#[derive(Debug, Default, Serialize)]
pub struct OktaUsers {
    /// Same Okta user, linked application ID and mapped tier.
    pub matched: usize,
    /// The linked application ID differs, regardless of tier.
    pub different_account: usize,
    /// Same user and application ID but a different known profile value.
    pub different_tier: usize,
    /// Roster principals absent from Okta.
    pub missing: usize,
    /// Okta app users absent from the reconciled roster.
    pub unexpected: usize,
}

impl OktaUsers {
    /// All supplied links and tiers agree, not proof of access or assignment continuity.
    pub fn reconciled(&self) -> bool {
        self.matched > 0
            && self.different_account == 0
            && self.different_tier == 0
            && self.missing == 0
            && self.unexpected == 0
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
    if map.domain != authority {
        return Err(MAPPING);
    }
    let tiers: BTreeMap<_, _> = map.tiers.iter().map(|(k, v)| (v, k)).collect();
    let mut bindings = BTreeMap::new();
    let mut members = BTreeMap::new();
    let observed = if grouped {
        let observed = groups::Observed::read(report, &map, date)?;
        for (group, (value, priority)) in observed.assignments {
            bindings.insert(group, (tiers[&value].clone(), priority.to_string()));
        }
        members = observed.members;
        observed.users
    } else {
        Export::parse(report)?.users(&map, date, "USER")?
    };
    let mut users = BTreeMap::new();
    for (id, user) in observed {
        let grant = members.remove(&id);
        users.insert(
            id,
            Entitlement {
                tier: tiers[&user.profile.1].clone(),
                application_user: Some(user.external_id),
                okta_status: Some(user.status),
                grant,
            },
        );
    }
    Ok(ProviderAssignments {
        owner: Owner::Okta,
        users,
        groups: bindings,
    })
}

impl Grants {
    /// Compare independently collected, minimized Okta app users with the full
    /// application roster and direct directory grants. Verify the source, day and
    /// profile mapping independently. Okta's user ID is not an assignment ID.
    pub fn compare_okta_users(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<OktaUsers, &'static str> {
        if mapping_toml.len() > 1024 * 1024 || report_json.len() > 16 * 1024 * 1024 {
            return Err("maximum Okta profile map 1 MiB and report 16 MiB");
        }
        let map = Mapping::parse(mapping_toml, scope, Some(policy))?;
        let rows = self.directory_users(
            scope,
            inventory,
            policy,
            date,
            (Owner::Okta, GrantKind::Direct),
            &map.domain,
        )?;
        let mut observed = Export::parse(report_json)?.users(&map, date, "USER")?;
        let mut result = OktaUsers::default();
        for (row, subject) in rows {
            if !valid_okta_id(&subject.user_id, "00u") {
                return Err("expected Okta user IDs in directory memberships");
            }
            let expected = map.tiers.get(&row.license).ok_or(MAPPING)?;
            match observed.remove(&subject.user_id) {
                None => result.missing += 1,
                Some(u) if Some(&u.external_id) != row.user_id.as_ref() => {
                    result.different_account += 1
                }
                Some(u) if &u.profile.1 != expected => result.different_tier += 1,
                Some(_) => result.matched += 1,
            }
        }
        result.unexpected = observed.len();
        Ok(result)
    }
}
