//! Reconcile mapped assignments against a complete, trusted authority export.
//! This does not establish that a group can be modified safely.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{evidence::Owner, valid_key};
use crate::UserEmail;

/// How access reaches the application, independent of the directory vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantKind {
    /// An application-specific direct assignment.
    Direct,
    /// Membership of an operator-verified static group.
    Group,
    /// An attribute on a provisioning rule.
    Attribute,
    /// A workflow owned outside the application.
    Middleware,
    /// Computed membership is never a proposed manual group edit.
    Dynamic,
    /// Inherited access needs upstream investigation.
    Inherited,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    as_of: String,
    application: String,
    workspace: String,
    email: String,
    license: String,
    owner: Owner,
    kind: GrantKind,
    authority_id: String,
    grant_id: String,
}

/// Per-subscription view of an organization-wide assignment export.
pub struct Grants {
    pub(super) date: Date,
    assignments: BTreeMap<(UserEmail, String), Option<(Owner, GrantKind)>>,
}

impl Grants {
    /// Read all dependencies before selecting the subscription, so filtering the
    /// portfolio cannot hide another application that uses the same group.
    pub fn read(
        reader: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        let mut input = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(reader);
        let mut scopes = BTreeMap::<_, BTreeSet<_>>::new();
        let mut selected = Vec::new();
        let stamp = date.to_string();
        for row in input.deserialize::<Row>() {
            let row = row.map_err(|_| "invalid assignment dependency export")?;
            if row.as_of != stamp
                || !valid_key(&row.application)
                || !valid_key(&row.workspace)
                || !valid_key(&row.license)
                || [row.authority_id.as_str(), row.grant_id.as_str()]
                    .iter()
                    .any(|s| {
                        s.is_empty()
                            || s.len() > 256
                            || s.chars().any(char::is_whitespace)
                            || s.chars().any(char::is_control)
                    })
            {
                return Err("check dependency date, application, workspace and stable grant IDs");
            }
            let email = UserEmail::parse(&row.email).map_err(|_| "invalid dependency principal")?;
            let selected_scope = row.application == application && row.workspace == workspace;
            let key = (
                row.authority_id.to_ascii_lowercase(),
                row.grant_id.to_ascii_lowercase(),
            );
            scopes.entry(key.clone()).or_default().insert((
                row.application,
                row.workspace,
                row.license.clone(),
            ));
            if selected_scope {
                selected.push(((email, row.license), key, row.owner, row.kind));
            }
        }
        let mut assignments = BTreeMap::new();
        for (assignment, key, owner, kind) in selected {
            let compatible = match kind {
                GrantKind::Group | GrantKind::Attribute => matches!(
                    owner,
                    Owner::Okta | Owner::Entra | Owner::PingOne | Owner::Idp
                ),
                GrantKind::Middleware => owner == Owner::Middleware,
                GrantKind::Direct => {
                    !matches!(owner, Owner::Hybrid | Owner::Manual | Owner::Middleware)
                }
                GrantKind::Dynamic | GrantKind::Inherited => false,
            };
            let route = (compatible && scopes[&key].len() == 1).then_some((owner, kind));
            assignments
                .entry(assignment)
                .and_modify(|v| *v = None)
                .or_insert(route);
        }
        Ok(Self { date, assignments })
    }

    /// Return only a single unshared, non-dynamic authority for this entitlement.
    pub fn resolve(&self, email: &UserEmail, license: &str) -> Option<(Owner, GrantKind)> {
        self.assignments
            .get(&(email.clone(), license.to_owned()))
            .copied()
            .flatten()
    }
}
