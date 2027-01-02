use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{Error, Group, SeatGroups, Source, User, opaque_id};
use crate::UserEmail;
use crate::config::Connection;
use crate::people::{fresh_export, today};

/// A private, versioned, read-only interchange file for custom connectors.
/// Serialize as JSON. This contains personal data; never upload it as a report.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    /// Format version, currently 1.
    pub version: u8,
    /// UTC collection date in YYYY-MM-DD format.
    pub as_of: String,
    /// Directory scope, matching `providers.custom.directory_id`.
    pub directory_id: String,
    /// Downstream Figma SAML tenant.
    pub figma_tenant_id: String,
    /// Mapped assignment groups.
    pub groups: Vec<Group>,
    /// Complete relevant accounts and their memberships.
    pub users: Vec<User>,
}

/// A validated, read-only directory export for offline comparisons.
pub struct Local {
    groups: BTreeMap<String, Group>,
    users: BTreeMap<String, User>,
}

impl Local {
    /// Check the directory, Figma tenant, identities, memberships and UTC date.
    /// The export must be from today or yesterday even without an expected date.
    pub fn parse(
        bytes: &[u8],
        settings: &Connection,
        expected: Option<Date>,
    ) -> Result<Self, Error> {
        let data: Export = serde_json::from_slice(bytes).map_err(|_| Error::Inventory)?;
        let date = data.as_of.parse::<Date>().map_err(|_| Error::Inventory)?;
        if data.version != 1
            || data.directory_id != settings.directory_id()
            || data.figma_tenant_id != settings.figma_tenant_id()
            || date.to_string() != data.as_of
            || !fresh_export(date, today())
            || expected.is_some_and(|d| d != date)
        {
            return Err(Error::Inventory);
        }
        let mut groups = BTreeMap::new();
        for group in data.groups {
            if !opaque_id(&group.id) || groups.insert(group.id.clone(), group).is_some() {
                return Err(Error::Inventory);
            }
        }
        let mut users = BTreeMap::new();
        let mut emails = BTreeSet::new();
        for user in data.users {
            let email = UserEmail::parse(&user.email).map_err(|_| Error::Inventory)?;
            if !opaque_id(&user.id)
                || !emails.insert(email)
                || user
                    .memberships
                    .iter()
                    .any(|m| !groups.contains_key(&m.group_id))
                || users.insert(user.id.clone(), user).is_some()
            {
                return Err(Error::Inventory);
            }
        }
        Ok(Self { groups, users })
    }
}

impl Source for Local {
    fn group(&self, id: &str) -> Result<Group, Error> {
        self.groups.get(id).cloned().ok_or(Error::Inventory)
    }

    fn user(&self, id: &str, _: &SeatGroups) -> Result<Option<User>, Error> {
        Ok(self.users.get(id).cloned())
    }
}
