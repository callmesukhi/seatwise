//! Reconcile mapped assignments against a complete, trusted authority export.
//! This does not establish that a group can be modified safely.

mod direct;
mod entra;
mod history;
mod links;
mod okta;
mod provider;
pub mod schema;
mod snapshots;

#[cfg(feature = "cli")]
pub(crate) use direct::check_reader_count;
#[cfg(feature = "cli")]
pub(super) use direct::get as directory_get;
pub use direct::{DirectComparison, GroupComparison};
pub(crate) use direct::{DirectoryCheck, DirectoryFile};
#[cfg(feature = "cli")]
pub(crate) use entra::EntraReader;
pub use entra::{EntraGroupComparison, EntraRoles};
pub use history::{ExportChanges, ExportHistory};
#[cfg(feature = "cli")]
pub(crate) use okta::OktaReader;
pub use okta::{OktaGroupComparison, OktaUsers};
pub(super) use provider::ProviderAssignments;
pub use provider::{ProviderChanges, ProviderHistory, ProviderOutcomes, ProviderReference};
pub(crate) use snapshots::Authorities;
use snapshots::Records;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{
    collector::Scope,
    evidence::{self, Action, Finding, Owner, Policy},
    valid_key,
};
use crate::UserEmail;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Source {
    Flat(FlatSource),
    Directory {
        assignments: PathBuf,
        memberships: PathBuf,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_links: Option<PathBuf>,
        #[serde(skip_serializing_if = "Option::is_none")]
        flat: Option<FlatSource>,
    },
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum FlatSource {
    Legacy(PathBuf),
    Bound { bound: PathBuf },
}

pub(crate) fn read_grant_file<B: AsRef<[u8]>>(
    path: &Path,
    inbox: Option<&Path>,
    day: Date,
    mut read: impl FnMut(&Path, Option<DirectoryFile>) -> Result<B, &'static str>,
) -> Result<B, &'static str> {
    let Some(dir) = inbox else {
        return read(path, None);
    };
    let bytes = read(
        &dir.join(day.to_string()).join(path),
        Some(DirectoryFile::DatedGrant),
    )?;
    if bytes.as_ref().len() > 64 * 1024 * 1024 {
        return Err("dated assignment file exceeds 64 MiB");
    }
    Ok(bytes)
}

impl super::Profile {
    // Coverage needs the other subscription's grant day, not its roster.
    // Before its first inventory, require exports for the day under review.
    pub(crate) fn coverage_day(
        &self,
        day: Date,
        latest: impl FnOnce(&Path) -> Result<Option<Date>, &'static str>,
    ) -> Result<Date, &'static str> {
        if self.grant_inbox.is_some() {
            if let Some(date) = &self.as_of {
                return crate::people::parse_export_date(date);
            }
            if let Some(dir) = &self.inbox {
                return Ok(latest(dir)?.unwrap_or(day));
            }
        }
        Ok(day)
    }
}

impl Source {
    pub(crate) fn bound(&self) -> bool {
        matches!(
            self,
            Self::Flat(FlatSource::Bound { .. })
                | Self::Directory {
                    flat: Some(FlatSource::Bound { .. }),
                    ..
                }
        )
    }

    pub(crate) fn check_names(&self, impact: Option<&Path>) -> Result<(), &'static str> {
        let mut names = BTreeSet::new();
        for path in self
            .inputs()
            .into_iter()
            .map(|(_, path)| path)
            .chain(impact)
        {
            if !path
                .to_str()
                .and_then(|s| s.strip_suffix(".csv"))
                .is_some_and(valid_key)
                || !names.insert(path)
            {
                return Err(
                    "use distinct lowercase key.csv filenames without paths in grant_inbox",
                );
            }
        }
        Ok(())
    }

    fn assignments(&self) -> &Path {
        match self {
            Self::Flat(FlatSource::Legacy(path) | FlatSource::Bound { bound: path }) => path,
            Self::Directory { assignments, .. } => assignments,
        }
    }

    // For unselected sources keep all authority claims, without selecting
    // anyone. Fixed exports still carry their own date.
    pub(crate) fn read_export<B: AsRef<[u8]>>(
        &self,
        selected: Option<Scope<'_>>,
        day: Date,
        inbox: Option<&Path>,
        mut read: impl FnMut(&Path, Option<DirectoryFile>) -> Result<B, &'static str>,
    ) -> Result<Grants, &'static str> {
        let mut file = |path: &Path| read_grant_file(path, inbox, day, &mut read);
        let assignments = file(self.assignments())?;
        let bytes = assignments.as_ref();
        let (app, workspace, date) = match selected {
            Some(scope) => (scope.application, scope.workspace, day),
            None if inbox.is_some() => ("", "", day),
            None => ("", "", export_date(bytes)?),
        };
        self.parse_inputs(bytes, app, workspace, date, |path, _| file(path))
    }

    pub(crate) fn parse_directory<B: AsRef<[u8]>>(
        &self,
        files: &BTreeMap<&str, B>,
        scope: Scope<'_>,
        date: Date,
    ) -> Result<Grants, &'static str> {
        let invalid = "provide exactly the configured directory grant layouts";
        if !matches!(self, Self::Directory { .. }) || files.len() != self.inputs().len() {
            return Err(invalid);
        }
        let get = |input: schema::Input| files.get(input.key).map(AsRef::as_ref).ok_or(invalid);
        self.parse_inputs(
            get(schema::ASSIGNMENTS)?,
            scope.application,
            scope.workspace,
            date,
            |_, input| get(input),
        )
    }

    fn parse_inputs<B: AsRef<[u8]>>(
        &self,
        assignments: &[u8],
        application: &str,
        workspace: &str,
        date: Date,
        mut dependency: impl FnMut(&Path, schema::Input) -> Result<B, &'static str>,
    ) -> Result<Grants, &'static str> {
        match self {
            Self::Flat(FlatSource::Legacy(_)) => {
                Grants::read(assignments, application, workspace, date)
            }
            Self::Flat(FlatSource::Bound { .. }) => {
                Grants::read_bound(assignments, application, workspace, date)
            }
            Self::Directory {
                memberships,
                group_links,
                flat,
                ..
            } => {
                let members = dependency(memberships, schema::MEMBERSHIPS)?;
                let directory = match group_links {
                    None => Grants::from_directory(
                        assignments,
                        members.as_ref(),
                        application,
                        workspace,
                        date,
                    )?,
                    Some(path) => Grants::from_directory_with_links(
                        assignments,
                        members.as_ref(),
                        dependency(path, schema::GROUP_LINKS)?.as_ref(),
                        application,
                        workspace,
                        date,
                    )?,
                };
                match flat {
                    Some(FlatSource::Legacy(path)) => {
                        directory.with_flat_grants(dependency(path, schema::FLAT)?.as_ref())
                    }
                    Some(FlatSource::Bound { bound }) => directory
                        .with_bound_flat_grants(dependency(bound, schema::BOUND_FLAT)?.as_ref()),
                    None => Ok(directory),
                }
            }
        }
    }
}

// The full parser checks every row against this stamp.
fn export_date(input: &[u8]) -> Result<Date, &'static str> {
    #[derive(Deserialize)]
    struct Stamp {
        as_of: String,
    }
    let first = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input)
        .deserialize::<Stamp>()
        .next()
        .ok_or("empty assignment dependency export")?
        .map_err(|_| "cannot read assignment dependency date")?;
    crate::people::parse_export_date(&first.as_of)
}

/// How access reaches the application, independent of the directory vendor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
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

/// Why an assignment cannot be attributed to a single authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocker {
    /// The inventory assignment has no corresponding grant.
    Missing,
    /// The grant has more than one entitlement or subscription binding.
    Shared,
    /// This group also feeds a parent group.
    Nested,
    /// Dynamic or inherited membership cannot establish a direct route.
    Indirect,
    /// Multiple grants, a reused direct assignment or incompatible routing evidence.
    Conflicting,
    /// The roster's identity is ambiguous or its directory identity or owner disagrees.
    Mismatch,
}

impl Blocker {
    /// Non-personal explanation suitable for a review.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Missing => "no independent grant for this assignment",
            Self::Shared => "shared grant also supplies another entitlement",
            Self::Nested => "nested group also feeds a parent group; review all dependent grants",
            Self::Indirect => "dynamic or inherited membership; check the upstream assignment",
            Self::Conflicting => "conflicting or duplicate grants; verify the assignment authority",
            Self::Mismatch => {
                "check the application user_id, declared owner and directory identity"
            }
        }
    }
}

/// Aggregate ownership evidence, not approval or a claim of vendor permissions.
#[derive(Default, Debug, Serialize)]
pub struct Ownership {
    /// Number of distinct application assignments, including protected users.
    pub inventory: usize,
    /// Corroborated assignment counts by authority and delivery method.
    pub matched: BTreeMap<Owner, BTreeMap<GrantKind, usize>>,
    /// One primary explanation per unmatched inventory assignment.
    pub blocked: BTreeMap<Blocker, usize>,
    /// Distinct entitlements in the scoped grant export but absent from inventory.
    pub grant_only: usize,
}

impl Ownership {
    /// Every assignment has a corroborated route, with no grant-only assignments.
    pub fn reconciled(&self) -> bool {
        self.inventory > 0 && self.blocked.is_empty() && self.grant_only == 0
    }
}

/// Aggregate `grants-v1` file checks without an inventory or a policy.
/// Even an empty blocker map does not establish coverage or ownership.
#[derive(Debug, Serialize)]
pub struct ExportSummary {
    kind: &'static str,
    version: u8,
    format: &'static str,
    /// Distinct authorities across all supplied subscriptions.
    pub authorities: usize,
    /// Application and workspace pairs across the complete export.
    pub subscriptions: usize,
    /// Distinct email and license pairs in the selected subscription.
    pub assignments: usize,
    /// One primary routing or identity problem per affected scoped assignment.
    pub blocked: BTreeMap<Blocker, usize>,
}

/// Two same-day assignment exports checked without the application roster.
#[derive(Debug)]
pub struct ExportComparison {
    /// Independently trusted export, including any existing blockers.
    pub reference: ExportSummary,
    /// Proposed replacement export.
    pub candidate: ExportSummary,
    /// Added, missing or changed authorities across all supplied subscriptions.
    pub changed_authorities: usize,
}

impl ExportComparison {
    /// Both exports agree and neither has scoped blockers. This cannot establish coverage.
    pub fn passed(&self) -> bool {
        self.changed_authorities == 0
            && self.reference.blocked.is_empty()
            && self.candidate.blocked.is_empty()
    }

    /// Aggregate `app check-grants --reference --json` output, without identifiers.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": "grant_export_comparison", "version": 1, "format": schema::FORMAT,
            "assignments": self.reference.assignments,
            "changed_authorities": self.changed_authorities,
            "reference_blocked": self.reference.blocked,
            "candidate_blocked": self.candidate.blocked,
            "passed": self.passed(),
        })
    }
}

/// First matching source for a scoped entitlement, counting the CSV header as record 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(untagged)]
pub enum GrantRecord {
    /// One row of the flat export.
    Flat {
        /// Record in the grants CSV.
        grant: usize,
    },
    /// The two rows that produced an effective assignment.
    Directory {
        /// Record in the assignments CSV.
        assignment: usize,
        /// Record in the effective memberships CSV.
        membership: usize,
    },
}

/// A blocked inventory assignment and a starting point for investigating it.
#[derive(Debug, Serialize)]
pub struct BlockedRecord {
    /// Record in the original inventory, counting the header as 1.
    pub inventory: usize,
    /// Primary explanation included in the aggregate counts.
    pub reason: Blocker,
    /// First matching source, absent for a missing grant. Check all related rows.
    pub source: Option<GrantRecord>,
}

/// Discrepancy locations valid only for these exact input files, never for selection.
#[derive(Debug, Default, Serialize)]
pub struct OwnershipRecords {
    /// Blocked assignments in inventory order.
    pub blocked: Vec<BlockedRecord>,
    /// First source per distinct assignment missing from the inventory, in source order.
    pub grant_only: Vec<GrantRecord>,
}

type Route = Result<(Owner, GrantKind), Blocker>;

struct Binding {
    route: Route,
    source: GrantRecord,
}

impl Binding {
    fn checked_route(&self, email: &UserEmail, unresolved: &BTreeSet<UserEmail>) -> Route {
        let route = self.route?;
        if unresolved.contains(email) {
            return Err(Blocker::Mismatch);
        }
        Ok(route)
    }
}

pub(crate) struct Subject {
    pub(crate) user_id: String,
    pub(crate) authority_id: String,
    pub(crate) grant_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    #[serde(skip_serializing)]
    as_of: String,
    application: String,
    workspace: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_id: Option<String>,
    email: String,
    license: String,
    owner: Owner,
    kind: GrantKind,
    authority_id: String,
    grant_id: String,
}

struct FlatGrant {
    id: String,
    kind: GrantKind,
    scope: (String, String, String),
    blocker: Option<Blocker>,
}

impl Row {
    fn route(&self) -> Route {
        if schema::INDIRECT.contains(&self.kind) {
            return Err(Blocker::Indirect);
        }
        schema::flat_routes(self.owner)
            .contains(&self.kind)
            .then_some((self.owner, self.kind))
            .ok_or(Blocker::Conflicting)
    }
}

// The before export has already passed read_bound and matches_workflow.
// Compare all rows, even dependencies outside the selected subscription.
pub(super) fn workflow_transition(
    request: &super::middleware::ReceivedSubmission,
    before: &[u8],
    after: &[u8],
) -> Result<bool, &'static str> {
    let scope = request.scope();
    let mut expected = Records::default();
    let mut observed = Records::default();
    let mut moved = 0;
    for (input, project, records) in [(before, true, &mut expected), (after, false, &mut observed)]
    {
        for row in schema::BOUND_FLAT.reader(input)?.deserialize::<Row>() {
            let mut row = row.map_err(|_| "invalid workflow grant export")?;
            row.email = UserEmail::parse(&row.email)
                .map_err(|_| "invalid workflow principal")?
                .as_str()
                .to_owned();
            if project
                && row.application == scope.application
                && row.workspace == scope.workspace
                && row.account.as_deref() == scope.account
                && row.user_id.as_deref() == Some(request.user_id())
                && row.authority_id == request.authority_id()
                && (row.license.as_str(), row.grant_id.as_str()) == request.source()
            {
                moved += 1;
                let Some((tier, rule)) = request.destination() else {
                    continue;
                };
                tier.clone_into(&mut row.license);
                rule.clone_into(&mut row.grant_id);
            }
            // These raw observations have not both passed dated grant ingestion.
            records.record(&row.authority_id, &(&row.as_of, &row))?;
        }
    }
    Ok(moved == 1 && expected.finish() == observed.finish())
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    // Location is not part of the authority fingerprint.
    #[serde(skip)]
    record: usize,
    #[serde(skip_serializing)]
    as_of: String,
    authority_id: String,
    grant_id: String,
    owner: Owner,
    kind: GrantKind,
    application: String,
    workspace: String,
    license: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    #[serde(skip_serializing)]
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

pub(super) fn distinct_ids(mut ids: impl Iterator<Item = impl AsRef<str>>) -> bool {
    let mut seen = BTreeSet::new();
    ids.all(|id| valid_user_id(id.as_ref()) && seen.insert(id.as_ref().to_ascii_lowercase()))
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

#[derive(PartialEq)]
enum Layout {
    Flat { bound: bool },
    Directory,
    Mixed { bound: bool },
}

/// Per-subscription view of an organization-wide assignment export.
pub struct Grants {
    pub(super) date: Date,
    layout: Layout,
    application: String,
    workspace: String,
    bound_account: Option<String>,
    subjects: BTreeMap<Key, Subject>,
    assignments: BTreeMap<Key, Binding>,
    directory_ids: BTreeMap<Key, Subject>,
    checks: BTreeMap<Key, AccessCheck>,
    authorities: BTreeMap<String, snapshots::Snapshot>,
    claims: BTreeMap<(String, String), BTreeSet<String>>,
}

impl Grants {
    pub(super) fn scope(&self) -> super::collector::Scope<'_> {
        super::collector::Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: self.bound_account.as_deref(),
        }
    }

    fn empty(application: &str, workspace: &str, date: Date, layout: Layout) -> Self {
        Self {
            date,
            layout,
            application: application.to_owned(),
            workspace: workspace.to_owned(),
            bound_account: None,
            subjects: BTreeMap::new(),
            assignments: BTreeMap::new(),
            directory_ids: BTreeMap::new(),
            checks: BTreeMap::new(),
            authorities: BTreeMap::new(),
            claims: BTreeMap::new(),
        }
    }

    // Keep the scope of every assignment, even in an unselected directory.
    fn claim(&mut self, application: &str, workspace: &str, authority: &str) {
        self.claims
            .entry((application.to_owned(), workspace.to_owned()))
            .or_default()
            .insert(authority.to_ascii_lowercase());
    }

    /// Read all dependencies before selecting the subscription, so filtering the
    /// portfolio cannot hide another application that uses the same group.
    pub fn read(
        reader: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        Self::flat(reader, application, workspace, date, false)
    }

    /// Read a complete `bound-flat` export. Check the account against an independent
    /// [`Scope`] and the application IDs against the roster with [`Self::compare`]
    /// or [`Scope::evaluate`]. An email-only grant never satisfies this layout.
    pub fn read_bound(
        reader: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
    ) -> Result<Self, &'static str> {
        Self::flat(reader, application, workspace, date, true)
    }

    fn flat(
        reader: impl Read,
        application: &str,
        workspace: &str,
        date: Date,
        bound: bool,
    ) -> Result<Self, &'static str> {
        let file = if bound {
            schema::BOUND_FLAT
        } else {
            schema::FLAT
        };
        let mut input = file.reader(reader)?;
        let mut authorities = BTreeMap::new();
        let mut records = Records::default();
        let mut grants = BTreeMap::<GrantId, FlatGrant>::new();
        let mut selected = Vec::new();
        let stamp = date.to_string();
        let mut result = Self::empty(application, workspace, date, Layout::Flat { bound });
        for (index, row) in input.deserialize::<Row>().enumerate() {
            let mut row = row.map_err(|_| "invalid assignment dependency export")?;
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
            email.as_str().clone_into(&mut row.email);
            if bound
                && (!row
                    .account
                    .as_deref()
                    .is_some_and(super::collector::valid_account)
                    || !row.user_id.as_deref().is_some_and(valid_user_id))
            {
                return Err(
                    "bound-flat requires a vendor account and application user_id on every grant",
                );
            }
            records.record(&row.authority_id, &row)?;
            result.claim(&row.application, &row.workspace, &row.authority_id);
            let key = grant_key(&row.authority_id, &row.grant_id);
            let authority = authorities
                .entry(key.0.clone())
                .or_insert_with(|| Some((row.authority_id.clone(), row.owner)));
            if authority
                .as_ref()
                .is_some_and(|(id, owner)| *id != row.authority_id || *owner != row.owner)
            {
                *authority = None;
            }
            if row.application == application && row.workspace == workspace {
                let assignment = (email, row.license.clone());
                if let (Some(account), Some(user_id)) = (row.account.take(), row.user_id.take()) {
                    if result
                        .bound_account
                        .as_ref()
                        .is_some_and(|prior| *prior != account)
                    {
                        return Err("bound grants disagree on the application account");
                    }
                    result.bound_account = Some(account);
                    if result
                        .subjects
                        .get(&assignment)
                        .is_some_and(|prior| prior.user_id != user_id)
                    {
                        return Err("conflicting application user_id values for one assignment");
                    }
                    result.subjects.insert(
                        assignment.clone(),
                        Subject {
                            user_id,
                            authority_id: row.authority_id.clone(),
                            grant_id: row.grant_id.clone(),
                        },
                    );
                }
                selected.push((assignment, key.clone(), row.route(), index + 2));
            }
            let scope = (row.application, row.workspace, row.license);
            grants
                .entry(key)
                .and_modify(|grant| {
                    // A direct assignment identifies one person, unlike a group or rule.
                    if grant.kind != row.kind
                        || grant.id != row.grant_id
                        || row.kind == GrantKind::Direct
                    {
                        grant.blocker = Some(Blocker::Conflicting);
                    } else if grant.scope != scope {
                        grant.blocker.get_or_insert(Blocker::Shared);
                    }
                })
                .or_insert(FlatGrant {
                    id: row.grant_id,
                    kind: row.kind,
                    scope,
                    blocker: None,
                });
        }
        if authorities.is_empty() {
            return Err("empty assignment dependency export");
        }
        for (assignment, key, route, grant) in selected {
            let route = if authorities[&key.0].is_none() {
                Err(Blocker::Conflicting)
            } else {
                grants[&key].blocker.map_or(route, Err)
            };
            result.bind(assignment, route, GrantRecord::Flat { grant });
        }
        result.authorities = records.dated(date);
        Ok(result)
    }

    fn bind(&mut self, key: Key, route: Route, source: GrantRecord) {
        self.assignments
            .entry(key)
            .and_modify(|binding| binding.route = Err(Blocker::Conflicting))
            .or_insert(Binding { route, source });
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
        let mut records = Records::default();
        let mut result = Self::empty(application, workspace, date, Layout::Directory);
        for (index, assignment) in schema::ASSIGNMENTS
            .reader(assignments)?
            .deserialize::<Assignment>()
            .enumerate()
        {
            let mut a = assignment.map_err(|_| "invalid directory assignment export")?;
            a.record = index + 2;
            records.record(&a.authority_id, &a)?;
            if a.as_of != stamp
                || !valid_id(&a.authority_id)
                || !valid_id(&a.grant_id)
                || !valid_key(&a.application)
                || !valid_key(&a.workspace)
                || !valid_key(&a.license)
                || !schema::DIRECTORY_KINDS.contains(&a.kind)
                || !schema::DIRECTORY_OWNERS.contains(&a.owner)
                || owners
                    .insert(
                        a.authority_id.to_ascii_lowercase(),
                        (a.authority_id.clone(), a.owner),
                    )
                    .is_some_and(|(id, owner)| id != a.authority_id || owner != a.owner)
            {
                return Err("check directory assignment date, owner, scope, kind and stable IDs");
            }
            result.claim(&a.application, &a.workspace, &a.authority_id);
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
            Some(input) => links::Groups::read(input, &stamp, &sources, &owners, &mut records)?,
            None => links::Groups::default(),
        };
        let mut seen = BTreeSet::new();
        let mut users = BTreeMap::new();
        let mut principals = BTreeMap::new();
        for (index, membership) in schema::MEMBERSHIPS
            .reader(memberships)?
            .deserialize::<Membership>()
            .enumerate()
        {
            let mut m = membership.map_err(|_| "invalid directory membership export")?;
            let grant = grant_key(&m.authority_id, &m.grant_id);
            let email = UserEmail::parse(&m.email).map_err(|_| "invalid directory principal")?;
            email.as_str().clone_into(&mut m.email);
            records.record(&m.authority_id, &m)?;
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
                let route = if child {
                    Err(Blocker::Nested)
                } else if routes.len() != 1 {
                    Err(Blocker::Shared)
                } else if m.inherited || a.kind == GrantKind::Dynamic {
                    Err(Blocker::Indirect)
                } else {
                    Ok((a.owner, a.kind))
                };
                result.directory_ids.insert(
                    entitlement.clone(),
                    Subject {
                        authority_id: m.authority_id.clone(),
                        user_id: m.user_id.clone(),
                        grant_id: m.grant_id.clone(),
                    },
                );
                result.bind(
                    entitlement,
                    route,
                    GrantRecord::Directory {
                        assignment: a.record,
                        membership: index + 2,
                    },
                );
            }
        }
        if sources.is_empty() || seen.len() != sources.len() {
            return Err("incomplete directory membership coverage");
        }
        links.validate()?;
        result.authorities = records.dated(date);
        Ok(result)
    }

    /// Supplement a directory snapshot with one complete, same-day flat export
    /// from other authorities. Do this before attaching impact checks. A second
    /// route to the same entitlement blocks it, regardless of the owner.
    pub fn with_flat_grants(mut self, reader: impl Read) -> Result<Self, &'static str> {
        self.supplement(reader, false)?;
        Ok(self)
    }

    /// As [`Self::with_flat_grants`], requiring `bound-flat` identity evidence.
    pub fn with_bound_flat_grants(mut self, reader: impl Read) -> Result<Self, &'static str> {
        self.supplement(reader, true)?;
        Ok(self)
    }

    fn supplement(&mut self, reader: impl Read, bound: bool) -> Result<(), &'static str> {
        if self.layout != Layout::Directory || !self.checks.is_empty() {
            return Err("add flat grants once to a directory snapshot before impact checks");
        }
        let flat = Self::flat(reader, &self.application, &self.workspace, self.date, bound)?;
        self.bound_account = flat.bound_account;
        self.subjects = flat.subjects;
        for (id, snapshot) in flat.authorities {
            if self.authorities.insert(id, snapshot).is_some() {
                return Err("an authority cannot appear in both directory and flat grants");
            }
        }
        for (scope, ids) in flat.claims {
            self.claims.entry(scope).or_default().extend(ids);
        }
        for (key, binding) in flat.assignments {
            self.bind(key, binding.route, binding.source);
        }
        self.layout = Layout::Mixed { bound };
        Ok(())
    }

    /// Check that every occurrence of an authority comes from the same complete
    /// dated export. Include unselected subscriptions before filtering an audit.
    /// Row order may differ, but do not mix flat and directory representations
    /// of one authority. This cannot detect dependencies absent from every export.
    /// Use [`Self::check_coverage`] if any subscription has no grant source.
    pub fn check_consistency<'a>(
        snapshots: impl IntoIterator<Item = &'a Self>,
    ) -> Result<(), &'static str> {
        Self::check_coverage(snapshots.into_iter().map(|g| (g.scope(), Some(g))))
    }

    /// Check all mapped subscriptions before filtering. Each scoped snapshot
    /// must include every authority known to assign that application/workspace.
    /// Pass `None` only where no supplied export claims the subscription.
    pub fn check_coverage<'a>(
        subscriptions: impl IntoIterator<Item = (Scope<'a>, Option<&'a Self>)>,
    ) -> Result<(), &'static str> {
        let subscriptions: Vec<_> = subscriptions.into_iter().collect();
        let mut authorities = Authorities::default();
        for grants in subscriptions.iter().filter_map(|(_, grants)| *grants) {
            authorities.record(grants);
        }
        for (scope, grants) in subscriptions {
            scope.validate()?;
            authorities.check(scope, grants)?;
        }
        Ok(())
    }

    pub(super) fn changed_authorities(&self, other: &Self) -> usize {
        self.authority_differences(other, |a, b| a != b)
    }

    fn authority_differences(
        &self,
        other: &Self,
        differs: impl Fn(&snapshots::Snapshot, &snapshots::Snapshot) -> bool,
    ) -> usize {
        let changed_or_removed = self
            .authorities
            .iter()
            .filter(|(id, snapshot)| {
                other
                    .authorities
                    .get(*id)
                    .is_none_or(|next| differs(snapshot, next))
            })
            .count();
        changed_or_removed
            + other
                .authorities
                .keys()
                .filter(|id| !self.authorities.contains_key(*id))
                .count()
    }

    /// Check a connector's export before handing it to an inventory owner.
    /// Parse all authorities for the agreed date first, including other subscriptions.
    /// Supply an independent nonzero assignment count, and an account only for
    /// `bound-flat` exports. Directory IDs are not application account evidence.
    /// The owner must still use [`Self::compare`] with the original roster.
    pub fn preflight(
        &self,
        scope: Scope<'_>,
        expected: usize,
    ) -> Result<ExportSummary, &'static str> {
        Ok(self.checked_export(scope, expected)?.0)
    }

    fn checked_export(
        &self,
        scope: Scope<'_>,
        expected: usize,
    ) -> Result<(ExportSummary, BTreeSet<UserEmail>), &'static str> {
        if scope.validate()?.collection == super::Collection::People {
            return Err("use the native Figma People workflow");
        }
        if !self.matches_scope(scope)
            || self.requires_subjects() != scope.account.is_some()
            || self.bound_account.as_deref() != scope.account
        {
            return Err("check the subscription and supply a matching account only for bound-flat");
        }
        if expected == 0 || self.assignments.len() != expected {
            return Err("expected a nonzero matching count of distinct subscription assignments");
        }
        let unresolved = super::collector::index_identities(&[], self.subjects())?.unresolved;
        let mut blocked = BTreeMap::new();
        for ((email, _), binding) in &self.assignments {
            if let Err(reason) = binding.checked_route(email, &unresolved) {
                *blocked.entry(reason).or_default() += 1;
            }
        }
        let summary = ExportSummary {
            kind: "grant_export_check",
            version: 1,
            format: schema::FORMAT,
            authorities: self.authorities.len(),
            subscriptions: self.claims.len(),
            assignments: self.assignments.len(),
            blocked,
        };
        Ok((summary, unresolved))
    }

    /// Compare this reference with a second complete export for the same date and scope.
    /// Check both against one independent assignment count. Include dependencies outside
    /// the selected subscription, but not access-impact attestations. As with [`Self::preflight`],
    /// the application owner must still independently reconcile the roster.
    pub fn compare_export(
        &self,
        candidate: &Self,
        scope: Scope<'_>,
        expected: usize,
    ) -> Result<ExportComparison, &'static str> {
        if self.date != candidate.date {
            return Err("compare grant exports with the same UTC date and layout");
        }
        self.check_export_pair(candidate)?;
        Ok(ExportComparison {
            reference: self.preflight(scope, expected)?,
            candidate: candidate.preflight(scope, expected)?,
            changed_authorities: self.changed_authorities(candidate),
        })
    }

    fn check_export_pair(&self, candidate: &Self) -> Result<(), &'static str> {
        if self.layout != candidate.layout {
            return Err("compare grant exports with the same layout");
        }
        if !self.checks.is_empty() || !candidate.checks.is_empty() {
            return Err("compare assignment exports before adding impact checks");
        }
        Ok(())
    }

    /// Compare both directions of a dated application inventory and a grant snapshot.
    /// Unlike an audit this can report extra grants, but it returns no proposals.
    pub fn compare(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
    ) -> Result<Ownership, &'static str> {
        self.compare_records(scope, inventory, policy, date)
            .map(|(counts, _)| counts)
    }

    /// Compare both directions and locate unresolved assignments without disclosing
    /// identities. Record numbers are local to each unmodified CSV, not physical lines.
    pub fn compare_records(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
    ) -> Result<(Ownership, OwnershipRecords), &'static str> {
        let (evaluated, inventory) =
            evidence::inspect(inventory, policy, date, Some(scope), Some(self))?;
        Ok(self.ownership(evaluated.rows, &inventory))
    }

    pub(super) fn ownership(
        &self,
        rows: Vec<Finding>,
        inventory: &BTreeSet<Key>,
    ) -> (Ownership, OwnershipRecords) {
        let mut records = OwnershipRecords {
            grant_only: self.grant_only(inventory).collect(),
            ..OwnershipRecords::default()
        };
        let mut summary = Ownership {
            inventory: rows.len(),
            grant_only: records.grant_only.len(),
            ..Ownership::default()
        };
        for row in rows {
            match row.corroborated_route() {
                Some((owner, kind)) => {
                    *summary
                        .matched
                        .entry(owner)
                        .or_default()
                        .entry(kind)
                        .or_default() += 1;
                }
                None => {
                    let (reason, source) = self.blocked_source((row.email, row.license));
                    *summary.blocked.entry(reason).or_default() += 1;
                    records.blocked.push(BlockedRecord {
                        inventory: row.record,
                        reason,
                        source,
                    });
                }
            }
        }
        records.grant_only.sort_unstable();
        (summary, records)
    }

    pub(super) fn grant_only(
        &self,
        inventory: &BTreeSet<Key>,
    ) -> impl Iterator<Item = GrantRecord> {
        self.assignments
            .iter()
            .filter(move |(key, _)| !inventory.contains(*key))
            .map(|(_, binding)| binding.source)
    }

    pub(super) fn blocker(&self, row: &Finding) -> Blocker {
        self.blocked_source((row.email.clone(), row.license.clone()))
            .0
    }

    fn blocked_source(&self, key: Key) -> (Blocker, Option<GrantRecord>) {
        match self.assignments.get(&key) {
            None => (Blocker::Missing, None),
            Some(binding) => (
                binding.route.err().unwrap_or(Blocker::Mismatch),
                Some(binding.source),
            ),
        }
    }

    /// Attach same-day, application-specific impact attestations for manual access-loss
    /// review. This never grants permission to perform the action.
    pub fn with_access_checks(mut self, reader: impl Read) -> Result<Self, &'static str> {
        if !self.checks.is_empty() || self.application == "figma" {
            return Err("expected one impact assessment for a mapped subscription");
        }
        let stamp = self.date.to_string();
        let mut ids = BTreeSet::new();
        for row in schema::ACCESS_CHECKS
            .reader(reader)?
            .deserialize::<AccessCheck>()
        {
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
        match self.directory_ids.get(&(email.clone(), license.to_owned())) {
            Some(subject) => subject.authority_id == authority && subject.user_id == user,
            None => {
                !matches!(self.layout, Layout::Mixed { .. })
                    || (authority.is_empty() && user.is_empty())
            }
        }
    }

    pub(super) fn requires_subjects(&self) -> bool {
        matches!(
            self.layout,
            Layout::Flat { bound: true } | Layout::Mixed { bound: true }
        )
    }

    pub(super) fn matches_scope(&self, scope: Scope<'_>) -> bool {
        self.application == scope.application
            && self.workspace == scope.workspace
            && (self.bound_account.is_none() || self.bound_account.as_deref() == scope.account)
    }

    pub(super) fn subjects(&self) -> impl Iterator<Item = (&UserEmail, &str)> {
        self.subjects
            .iter()
            .map(|((email, _), s)| (email, s.user_id.as_str()))
    }

    pub(super) fn bound_assignments(&self) -> impl Iterator<Item = (&UserEmail, &str, &str)> {
        self.subjects
            .iter()
            .map(|((email, tier), s)| (email, s.user_id.as_str(), tier.as_str()))
    }

    pub(super) fn bound_licenses<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Iterator<Item = (&'a UserEmail, &'a str)> {
        self.subjects
            .iter()
            .filter(move |(_, subject)| subject.user_id == user_id)
            .map(|((email, tier), _)| (email, tier.as_str()))
    }

    // Directory subjects identify the upstream person, not the application user.
    pub(super) fn bound_grant(&self, row: &Finding) -> Option<(&'static str, &Subject)> {
        let key = (row.email.clone(), row.license.clone());
        if self.assignments.get(&key)?.route.ok()? != row.corroborated_route()? {
            return None;
        }
        if let Some(subject) = self.directory_ids.get(&key) {
            return Some(("directory", subject));
        }
        let subject = self.subjects.get(&key)?;
        (row.user_id.as_ref() == Some(&subject.user_id)).then_some(("bound-flat", subject))
    }

    pub(crate) fn middleware_subject(&self, row: &Finding) -> Option<&Subject> {
        let key = (row.email.clone(), row.license.clone());
        let binding = self.assignments.get(&key)?;
        let subject = self.subjects.get(&key)?;
        (binding.route == Ok((Owner::Middleware, GrantKind::Middleware))
            && row.owner == Some(Owner::Middleware)
            && row.grant == Some(GrantKind::Middleware)
            && row.user_id.as_deref() == Some(&subject.user_id))
        .then_some(subject)
    }

    pub(super) fn matches_workflow(
        &self,
        account: &str,
        user_id: &str,
        authority_id: &str,
        (license, grant_id): (&str, &str),
        target: Option<(&str, &str)>,
    ) -> Result<bool, &'static str> {
        if self.bound_account.as_deref() != Some(account)
            || !super::collector::index_identities(&[], self.subjects())?
                .unresolved
                .is_empty()
        {
            return Ok(false);
        }
        let mut source_found = false;
        let mut destination_found = target.is_none();
        for (key, subject) in &self.subjects {
            let Some(route) = self
                .assignments
                .get(key)
                .and_then(|binding| binding.route.ok())
            else {
                return Ok(false);
            };
            let tier = key.1.as_str();
            let same_user = subject.user_id == user_id;
            let workflow = route == (Owner::Middleware, GrantKind::Middleware)
                && subject.authority_id == authority_id;
            if same_user && tier == license {
                source_found = workflow && subject.grant_id == grant_id;
            }
            if let Some((destination, rule)) = target {
                // Require an independent holder, not a duplicate or a partial move.
                if tier == destination && same_user {
                    return Ok(false);
                }
                destination_found |= workflow && tier == destination && subject.grant_id == rule;
            }
        }
        Ok(source_found && destination_found)
    }

    pub(super) fn route(
        &self,
        email: &UserEmail,
        license: &str,
        suite: Option<(&str, &str, &str)>,
    ) -> Option<(Owner, GrantKind)> {
        let key = (email.clone(), license.to_owned());
        let route = self.assignments.get(&key)?.route.ok()?;
        if let Some((tenant, user, paths)) = suite {
            // A single grant cannot corroborate overlapping Graph assignments.
            let subject = self
                .directory_ids
                .get(&key)
                .or_else(|| self.subjects.get(&key))?;
            if subject.authority_id != tenant || subject.user_id != user {
                return None;
            }
            let matches_path = match route {
                (Owner::Direct | Owner::Entra, GrantKind::Direct) => paths == "direct",
                (Owner::Entra, GrantKind::Group) => {
                    crate::user::lowercase_uuid(paths) && paths == subject.grant_id
                }
                _ => false,
            };
            if !matches_path {
                return None;
            }
        }
        Some(route)
    }

    /// Look up an unshared, non-dynamic route. An email alone cannot resolve a
    /// bound assignment; use [`Self::compare`] or [`Scope::evaluate`] instead.
    pub fn resolve(&self, email: &UserEmail, license: &str) -> Option<(Owner, GrantKind)> {
        let key = (email.clone(), license.to_owned());
        if self.subjects.contains_key(&key) {
            return None;
        }
        self.assignments.get(&key)?.route.ok()
    }
}
