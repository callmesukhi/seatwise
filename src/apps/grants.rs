//! Reconcile mapped assignments against a complete, trusted authority export.
//! This does not establish that a group can be modified safely.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{evidence::Owner, valid_key};
use crate::UserEmail;

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Source {
    Flat(PathBuf),
    Directory {
        assignments: PathBuf,
        memberships: PathBuf,
    },
}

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    as_of: String,
    authority_id: String,
    grant_id: String,
    owner: Owner,
    kind: GrantKind,
    application: String,
    workspace: String,
    license: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    as_of: String,
    authority_id: String,
    grant_id: String,
    user_id: String,
    email: String,
    inherited: bool,
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

type Key = (UserEmail, String);

/// Per-subscription view of an organization-wide assignment export.
pub struct Grants {
    pub(super) date: Date,
    assignments: BTreeMap<Key, Option<(Owner, GrantKind)>>,
    directory_ids: BTreeMap<Key, (String, String)>,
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
                || !valid_id(&row.authority_id)
                || !valid_id(&row.grant_id)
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
        Ok(Self {
            date,
            assignments,
            directory_ids: BTreeMap::new(),
        })
    }

    /// Join directory grants to effective members. Both exports must cover the entire
    /// directory, including assignments outside the selected subscription.
    pub fn from_directory(
        assignments: impl Read,
        memberships: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        let stamp = date.to_string();
        let mut sources = BTreeMap::<_, Vec<Assignment>>::new();
        let mut owners = BTreeMap::new();
        let key = |authority: &str, grant: &str| {
            (authority.to_ascii_lowercase(), grant.to_ascii_lowercase())
        };
        for assignment in csv::Reader::from_reader(assignments).deserialize::<Assignment>() {
            let a = assignment.map_err(|_| "invalid directory assignment export")?;
            if a.as_of != stamp
                || !valid_id(&a.authority_id)
                || !valid_id(&a.grant_id)
                || !valid_key(&a.application)
                || !valid_key(&a.workspace)
                || !valid_key(&a.license)
                || !matches!(
                    a.kind,
                    GrantKind::Direct | GrantKind::Group | GrantKind::Dynamic
                )
                || !matches!(
                    a.owner,
                    Owner::Okta | Owner::Entra | Owner::PingOne | Owner::Idp
                )
                || owners
                    .insert(a.authority_id.to_ascii_lowercase(), a.owner)
                    .is_some_and(|owner| owner != a.owner)
            {
                return Err("check directory assignment date, owner, scope, kind and stable IDs");
            }
            let routes = sources
                .entry(key(&a.authority_id, &a.grant_id))
                .or_default();
            if routes.first().is_some_and(|prior| {
                prior.kind != a.kind
                    || prior.grant_id != a.grant_id
                    || prior.authority_id != a.authority_id
            }) {
                return Err("inconsistent directory grant identifiers or kinds");
            }
            routes.push(a);
        }
        let mut result = Self {
            date,
            assignments: BTreeMap::new(),
            directory_ids: BTreeMap::new(),
        };
        let mut seen = BTreeSet::new();
        let mut users = BTreeMap::new();
        let mut principals = BTreeMap::new();
        for membership in csv::Reader::from_reader(memberships).deserialize::<Membership>() {
            let m = membership.map_err(|_| "invalid directory membership export")?;
            let grant = key(&m.authority_id, &m.grant_id);
            let routes = sources.get(&grant).ok_or("unknown membership grant")?;
            let email = UserEmail::parse(&m.email).map_err(|_| "invalid directory principal")?;
            let identity = (m.authority_id.clone(), m.user_id.clone());
            let first = &routes[0];
            if m.as_of != stamp
                || !valid_id(&m.user_id)
                || first.authority_id != m.authority_id
                || first.grant_id != m.grant_id
                || users
                    .insert(identity.clone(), email.clone())
                    .is_some_and(|e| e != email)
                || principals
                    .insert((m.authority_id, email.clone()), m.user_id.clone())
                    .is_some_and(|id| id != m.user_id)
                || (!seen.insert(grant) && first.kind == GrantKind::Direct)
            {
                return Err("conflicting directory membership, identity or date");
            }
            for a in routes
                .iter()
                .filter(|a| a.application == application && a.workspace == workspace)
            {
                let entitlement = (email.clone(), a.license.clone());
                // A second binding is a dependency even when its app is not in this audit.
                let route = (routes.len() == 1 && !m.inherited && a.kind != GrantKind::Dynamic)
                    .then_some((a.owner, a.kind));
                result
                    .directory_ids
                    .insert(entitlement.clone(), identity.clone());
                result
                    .assignments
                    .entry(entitlement)
                    .and_modify(|v| *v = None)
                    .or_insert(route);
            }
        }
        if sources.is_empty() || seen.len() != sources.len() {
            return Err("incomplete directory membership coverage");
        }
        Ok(result)
    }

    pub(super) fn matches_identity(
        &self,
        email: &UserEmail,
        license: &str,
        authority: &str,
        user: &str,
    ) -> bool {
        self.directory_ids
            .get(&(email.clone(), license.to_owned()))
            .is_none_or(|(expected, id)| expected == authority && id == user)
    }

    /// Return only a single unshared, non-dynamic authority for this entitlement.
    pub fn resolve(&self, email: &UserEmail, license: &str) -> Option<(Owner, GrantKind)> {
        self.assignments
            .get(&(email.clone(), license.to_owned()))
            .copied()
            .flatten()
    }
}
