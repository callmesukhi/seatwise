//! Reconcile mapped assignments against a complete, trusted authority export.
//! This does not establish that a group can be modified safely.

mod links;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{
    evidence::{Action, Finding, Owner},
    valid_key,
};
use crate::UserEmail;

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Source {
    Flat(PathBuf),
    Directory {
        assignments: PathBuf,
        memberships: PathBuf,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_links: Option<PathBuf>,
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

pub(super) fn valid_user_id(id: &str) -> bool {
    valid_id(id) && !id.contains('@')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessCheck {
    as_of: String,
    application: String,
    workspace: String,
    account: String,
    user_id: String,
    email: String,
    license: String,
    owner: Owner,
    action: Action,
    releases_license: bool,
    data_preserved: bool,
    ownership_resolved: bool,
    restorable: bool,
    reactivation_prevented: bool,
    isolated: bool,
}

type Key = (UserEmail, String);
type GrantId = (String, String);

fn grant_key(authority: &str, grant: &str) -> GrantId {
    (authority.to_ascii_lowercase(), grant.to_ascii_lowercase())
}

/// Per-subscription view of an organization-wide assignment export.
pub struct Grants {
    pub(super) date: Date,
    application: String,
    workspace: String,
    assignments: BTreeMap<Key, Option<(Owner, GrantKind)>>,
    directory_ids: BTreeMap<Key, (String, String)>,
    nested: BTreeSet<Key>,
    checks: BTreeMap<Key, AccessCheck>,
}

impl Grants {
    pub(super) fn scope(&self) -> super::collector::Scope<'_> {
        super::collector::Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: None,
        }
    }

    fn empty(application: &str, workspace: &str, date: Date) -> Self {
        Self {
            date,
            application: application.to_owned(),
            workspace: workspace.to_owned(),
            assignments: BTreeMap::new(),
            directory_ids: BTreeMap::new(),
            nested: BTreeSet::new(),
            checks: BTreeMap::new(),
        }
    }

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
            let key = grant_key(&row.authority_id, &row.grant_id);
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
                GrantKind::Group | GrantKind::Attribute => owner.is_idp(),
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
            assignments,
            ..Self::empty(application, workspace, date)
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
        Self::directory(assignments, memberships, None, application, workspace, date)
    }

    /// Check direct child-to-parent group links against effective membership
    /// in the same dated directory exports. Include intermediate groups in the
    /// membership export and mark all indirect memberships as inherited.
    /// A child grant is never eligible, even when its parent serves another app.
    pub fn from_directory_with_links(
        assignments: impl Read,
        memberships: impl Read,
        mut group_links: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        Self::directory(
            assignments,
            memberships,
            Some(&mut group_links),
            application,
            workspace,
            date,
        )
    }

    fn directory(
        assignments: impl Read,
        memberships: impl Read,
        group_links: Option<&mut dyn Read>,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        let stamp = date.to_string();
        let mut sources = BTreeMap::<_, Vec<Assignment>>::new();
        let mut owners = BTreeMap::new();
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
                || !a.owner.is_idp()
                || owners
                    .insert(
                        a.authority_id.to_ascii_lowercase(),
                        (a.authority_id.clone(), a.owner),
                    )
                    .is_some_and(|(id, owner)| id != a.authority_id || owner != a.owner)
            {
                return Err("check directory assignment date, owner, scope, kind and stable IDs");
            }
            let routes = sources
                .entry(grant_key(&a.authority_id, &a.grant_id))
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
        let mut links = match group_links {
            Some(input) => links::Groups::read(input, &stamp, &sources, &owners)?,
            None => links::Groups::default(),
        };
        let mut result = Self::empty(application, workspace, date);
        let mut seen = BTreeSet::new();
        let mut users = BTreeMap::new();
        let mut principals = BTreeMap::new();
        for membership in csv::Reader::from_reader(memberships).deserialize::<Membership>() {
            let m = membership.map_err(|_| "invalid directory membership export")?;
            let grant = grant_key(&m.authority_id, &m.grant_id);
            let email = UserEmail::parse(&m.email).map_err(|_| "invalid directory principal")?;
            let identity = (m.authority_id.clone(), m.user_id.clone());
            if m.as_of != stamp
                || !valid_id(&m.user_id)
                || users
                    .insert(identity.clone(), email.clone())
                    .is_some_and(|e| e != email)
                || principals
                    .insert((m.authority_id.clone(), email.clone()), m.user_id.clone())
                    .is_some_and(|id| id != m.user_id)
            {
                return Err("conflicting directory membership, identity or date");
            }
            let child = links.record(&grant, &m)?;
            let Some(routes) = sources.get(&grant) else {
                if child {
                    continue; // Intermediate or leaf group without its own application grant.
                }
                return Err("unknown membership grant");
            };
            let first = &routes[0];
            if first.authority_id != m.authority_id
                || first.grant_id != m.grant_id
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
                if child {
                    result.nested.insert(entitlement.clone());
                }
                let route =
                    (routes.len() == 1 && !child && !m.inherited && a.kind != GrantKind::Dynamic)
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
        links.validate()?;
        Ok(result)
    }

    pub(super) fn nested(&self, email: &UserEmail, license: &str) -> bool {
        !self.nested.is_empty() && self.nested.contains(&(email.clone(), license.to_owned()))
    }

    /// Attach same-day, application-specific impact attestations for manual access-loss
    /// review. This never grants permission to perform the action.
    pub fn with_access_checks(mut self, reader: impl Read) -> Result<Self, &'static str> {
        if !self.checks.is_empty() || self.application == "figma" {
            return Err("expected one impact assessment for a mapped subscription");
        }
        let stamp = self.date.to_string();
        let mut ids = BTreeSet::new();
        for row in csv::Reader::from_reader(reader).deserialize::<AccessCheck>() {
            let check = row.map_err(|_| "invalid access impact evidence")?;
            let email = UserEmail::parse(&check.email).map_err(|_| "invalid access principal")?;
            if check.as_of != stamp
                || check.application != self.application
                || check.workspace != self.workspace
                || !valid_key(&check.license)
                || !check.action.access_risk()
                || !valid_user_id(&check.user_id)
                || !ids.insert(check.user_id.clone())
                || self
                    .checks
                    .insert((email, check.license.clone()), check)
                    .is_some()
            {
                return Err("check access evidence scope, date, action and unique identities");
            }
        }
        if ids.is_empty() {
            return Err("empty access impact evidence");
        }
        Ok(self)
    }

    pub(super) fn permits_review(
        &self,
        row: &Finding,
        action: Action,
        account: Option<&str>,
    ) -> bool {
        self.checks
            .get(&(row.email.clone(), row.license.clone()))
            .is_some_and(|check| {
                row.grant.is_some()
                    && row.owner == Some(check.owner)
                    && row.user_id.as_ref() == Some(&check.user_id)
                    && check.account == account.unwrap_or_default()
                    && check.action == action
                    && check.releases_license
                    && check.data_preserved
                    && check.ownership_resolved
                    && check.restorable
                    && check.reactivation_prevented
                    && check.isolated
            })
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
