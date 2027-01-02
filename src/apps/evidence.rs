//! Read-only CSV evidence for a single subscription. No provider write handles.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{
    collector::{self, Scope},
    grants::{GrantKind, Grants},
    reports::workspace,
    valid_key,
};
use crate::UserEmail;
use crate::audit::recent;

/// A policy response to inactivity. None of these values authorizes execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Explicitly retain a tier, e.g. a free license.
    Keep,
    /// Flag inactivity for investigation without proposing a license change.
    Review,
    /// Move to a configured lower tier.
    Downgrade,
    /// Reclaim a license while retaining the account.
    Unassign,
    /// Reclaim an independently assigned add-on.
    RemoveAddon,
    /// Revoke application access, not the organization-wide identity.
    RemoveAccess,
    /// Application suspension for administrator review.
    Suspend,
    /// Application deactivation for administrator review.
    Deactivate,
}

impl Action {
    /// Policy file spelling of this action.
    pub fn key(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Review => "review",
            Self::Downgrade => "downgrade",
            Self::Unassign => "unassign",
            Self::RemoveAddon => "remove_addon",
            Self::RemoveAccess => "remove_access",
            Self::Suspend => "suspend",
            Self::Deactivate => "deactivate",
        }
    }

    /// Potential loss of application access requires a separate review.
    pub const fn access_risk(self) -> bool {
        matches!(self, Self::RemoveAccess | Self::Suspend | Self::Deactivate)
    }
}

/// A single authority for an assignment. Hybrid is resolved per CSV record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    /// Administrator must first establish the source of truth.
    Manual,
    /// Managed within the application.
    Direct,
    /// Managed by an independent, application-specific SCIM provisioning client.
    #[serde(rename = "direct_scim")]
    DirectScim,
    /// Okta app or dedicated group.
    Okta,
    /// Microsoft Entra enterprise application or dedicated group.
    Entra,
    /// PingOne assignment.
    PingOne,
    /// Google Workspace assignment.
    Google,
    /// OneLogin assignment.
    OneLogin,
    /// JumpCloud assignment.
    JumpCloud,
    /// Keycloak assignment.
    Keycloak,
    /// Other identity provider.
    Idp,
    /// Existing script or provisioning workflow.
    Middleware,
    /// Read the authoritative owner of each grant from the roster.
    Hybrid,
}

impl Owner {
    pub(crate) const CHOICES: &str = "Choose one owner: manual, direct, direct_scim, okta, entra, pingone, google, onelogin, jumpcloud, keycloak, idp, middleware, hybrid";
}

impl std::str::FromStr for Owner {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(value))
            .map_err(|_| Self::CHOICES)
    }
}

/// One operator-defined license rule. Rules are scoped to one subscription.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Action proposed when all configured activity is old.
    pub inactive: Action,
    /// Required for downgrade. Must point to a different, retained tier.
    pub target: Option<String>,
    /// Recent general use but stale use of this feature can trigger review or downgrade.
    pub premium_activity: Option<String>,
    /// Additional last-use columns for services lost on leaving this tier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundled_activity: Vec<String>,
    /// A separately assigned base license required by this add-on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
}

impl Rule {
    /// Start a manual recommendation rule. Set `target` for a downgrade, then
    /// validate the complete policy against the subscription with [`Scope::validate_policy`].
    pub fn new(inactive: Action) -> Self {
        Self {
            inactive,
            target: None,
            premium_activity: None,
            bundled_activity: vec![],
            requires: None,
        }
    }

    pub(crate) fn extra_signals(&self) -> impl Iterator<Item = &String> {
        self.premium_activity.iter().chain(&self.bundled_activity)
    }

    pub(super) fn extra_kind(&self, column: &str) -> Option<SignalKind> {
        if self.premium_activity.as_deref() == Some(column) {
            Some(SignalKind::Premium)
        } else if self.bundled_activity.iter().any(|s| s == column) {
            Some(SignalKind::Bundled)
        } else {
            None
        }
    }
}

/// Header mappings and audit rules. Values are column names, not column positions.
#[derive(Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// Subscription edition; never confers permission to use an API.
    pub plan: String,
    /// Declared management route for manual work.
    pub owner: Owner,
    /// Maximum proposals to include in one manual handoff.
    pub max_changes: usize,
    /// Known continuous coverage through the export day, if bounded by retention.
    pub coverage_days: Option<u32>,
    /// Require `signals-v2` inventories matching this independently reviewed
    /// [`Scope::collector_spec`] digest. Unset permits other evidence sources.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collector_spec_sha256: Option<String>,
    /// Email column.
    pub email: String,
    /// Entitlement key column.
    pub license: String,
    /// Boolean protection flag including administrators and other exclusions.
    pub protected: String,
    /// License assignment date column.
    pub assigned: String,
    /// UTC last-use columns. Every signal must be known for an inactivity proposal.
    pub signals: Vec<String>,
    /// Number of days to consider recent, including the export day.
    pub days: u32,
    /// Optional window overrides keyed by ordinary, premium or bundled date column.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub signal_days: BTreeMap<String, u32>,
    /// Minimum time to hold a new license.
    pub grace_days: u32,
    /// Exact entitlement keys, not a universal ordering of tiers.
    pub licenses: BTreeMap<String, Rule>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            plan: "unknown".into(),
            owner: Owner::Manual,
            max_changes: 25,
            coverage_days: None,
            collector_spec_sha256: None,
            email: "email".into(),
            license: "license".into(),
            protected: "protected".into(),
            assigned: "assigned_on".into(),
            signals: vec!["last_active".into()],
            days: 90,
            signal_days: BTreeMap::new(),
            grace_days: 30,
            licenses: BTreeMap::new(),
        }
    }
}

pub(crate) const RESERVED_HEADERS: [&str; 10] = [
    "owner",
    "user_id",
    "account",
    "directory_user_id",
    "authority_id",
    "seatwise_app",
    "seatwise_as_of",
    "seatwise_workspace",
    "seatwise_period",
    "seatwise_collector",
];

impl Policy {
    /// Effective inactivity window for a date column, including the inventory day.
    pub fn window_for(&self, column: &str) -> u32 {
        self.signal_days.get(column).copied().unwrap_or(self.days)
    }

    pub(crate) fn columns(&self) -> impl Iterator<Item = &String> {
        self.signals
            .iter()
            .chain(self.licenses.values().flat_map(Rule::extra_signals))
    }

    pub(crate) fn windows(&self) -> BTreeMap<&str, u32> {
        self.columns()
            .map(|s| (s.as_str(), self.window_for(s)))
            .collect()
    }

    /// Minimum continuous coverage for a collector supplying every configured date.
    pub fn required_days(&self) -> u32 {
        self.columns()
            .map(|s| self.window_for(s))
            .max()
            .unwrap_or(self.days)
    }

    fn short_coverage(&self, license: &str) -> bool {
        self.coverage_days.is_some_and(|coverage| {
            self.signals
                .iter()
                .chain(
                    self.licenses
                        .get(license)
                        .into_iter()
                        .flat_map(Rule::extra_signals),
                )
                .any(|s| coverage < self.window_for(s))
        })
    }

    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if !valid_key(&self.plan) || !(1..=500).contains(&self.max_changes) {
            return Err("use a lowercase plan key and a handoff limit of 1-500");
        }
        if !(30..=730).contains(&self.days) || self.grace_days > 365 || self.signals.is_empty() {
            return Err("expected activity signals, 30-730 inactivity days and 0-365 grace days");
        }
        let mut headers = BTreeSet::from(RESERVED_HEADERS);
        for h in [&self.email, &self.license, &self.protected, &self.assigned]
            .into_iter()
            .chain(&self.signals)
        {
            if h.is_empty()
                || h.trim() != h
                || h.chars().any(char::is_control)
                || !headers.insert(h.as_str())
            {
                return Err("mapped column names must be trimmed, distinct and nonempty");
            }
        }
        for (name, rule) in &self.licenses {
            if !valid_key(name) {
                return Err("use lowercase license keys");
            }
            if rule.inactive == Action::Downgrade {
                if !rule
                    .target
                    .as_ref()
                    .and_then(|t| self.licenses.get(t))
                    .is_some_and(|r| r.inactive == Action::Keep && r.requires.is_none())
                {
                    return Err("downgrade requires an independent target with a keep rule");
                }
            } else if rule.target.is_some()
                || (rule.premium_activity.is_some() && rule.inactive != Action::Review)
            {
                return Err(
                    "only downgrades accept a target; premium activity requires downgrade or review",
                );
            }
            let mut extra = BTreeSet::new();
            if rule.extra_signals().any(|h| {
                h.is_empty()
                    || h.trim() != h
                    || h.chars().any(char::is_control)
                    || headers.contains(h.as_str())
                    || !extra.insert(h)
            }) {
                return Err("premium and bundled activity require separate nonempty date columns");
            }
            if let Some(base) = &rule.requires {
                if !matches!(
                    rule.inactive,
                    Action::RemoveAddon | Action::Keep | Action::Review
                ) || !self
                    .licenses
                    .get(base)
                    .is_some_and(|r| r.requires.is_none() && r.inactive != Action::RemoveAddon)
                {
                    return Err(
                        "an add-on requires a separate base rule and keep, review or remove_addon",
                    );
                }
            }
        }
        if !self.signal_days.is_empty() {
            let columns = self.columns().collect::<BTreeSet<_>>();
            if self
                .signal_days
                .iter()
                .any(|(name, days)| !columns.contains(name) || !(30..=730).contains(days))
            {
                return Err(
                    "signal_days must name configured activity columns with windows of 30-730 days; clear unused overrides before remapping",
                );
            }
        }
        Ok(())
    }
}

/// Per-entitlement outcome, never an execution command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No license change.
    Keep,
    /// Evidence is insufficient or the policy calls for investigation only.
    Review,
    /// An administrator must review the action and its effects.
    Propose(Action),
}

/// How a signal contributes to an entitlement decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// General use of the product.
    Ordinary,
    /// A feature specific to the current tier.
    Premium,
    /// An included service lost by relinquishing this tier.
    Bundled,
}

/// One dated observation. An absent or invalid value is unknown, never stale.
pub struct Observation {
    /// Mapped CSV column.
    pub column: String,
    /// One-based position in this inventory, or `None` if the column is absent.
    pub csv_column: Option<usize>,
    /// The role of this observation in the policy.
    pub kind: SignalKind,
    /// Effective inactivity threshold for this column.
    pub window_days: u32,
    /// Inclusive lower bound when a report only identifies a period of activity.
    pub period_start: Option<Date>,
    /// UTC activity date, or the inclusive upper bound if `period_start` is present.
    pub last: Option<Date>,
    /// `None` for missing evidence, use before assignment or a period crossing the cutoff.
    pub recent: Option<bool>,
}

/// Private record, not part of aggregate serialization.
pub struct Finding {
    /// CSV record number including the header.
    pub record: usize,
    /// Normalized identity, not sufficient for live operations.
    pub email: UserEmail,
    /// Optional stable application identifier. Never included in audit reports.
    pub user_id: Option<String>,
    /// Source entitlement.
    pub license: String,
    /// Resolved authority, absent for missing or inconsistent ownership.
    pub owner: Option<Owner>,
    /// Optional corroborated assignment path; never a write handle.
    pub grant: Option<GrantKind>,
    /// Policy interpretation, independent of the proposed operation.
    pub classification: Classification,
    /// Destination for an explicit downgrade.
    pub target: Option<String>,
    /// Most recent qualifying activity when an exact date can be established.
    pub last_active: Option<Date>,
    /// Most recent premium activity if requested.
    pub premium: Option<Date>,
    /// Only the activity columns relevant to this assignment.
    pub observations: Vec<Observation>,
    /// Unresolved identity or billing state that prevents pricing the entire subscription.
    pub billing_limitation: Option<&'static str>,
    /// Last reported Slack Fair Billing eligibility, not a charge or activity signal.
    pub billing_eligible: Option<bool>,
    /// Evidence-based result.
    pub outcome: Outcome,
    /// Explanation without personal information.
    pub reason: &'static str,
}

impl Finding {
    /// Signals whose recency cannot be established for this assignment.
    pub fn unresolved_activity(&self) -> impl Iterator<Item = &Observation> {
        self.observations.iter().filter(|s| s.recent.is_none())
    }

    pub(super) fn corroborated_route(&self) -> Option<(Owner, GrantKind)> {
        self.owner.zip(self.grant)
    }
}

/// Why a particular entitlement is retained, flagged or proposed for review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    /// Kept by policy, grace, protection or recent activity.
    Retained,
    /// All required signals were outside their window.
    Inactive,
    /// Recent ordinary use without recent premium use.
    Underutilized,
    /// Evidence, coverage, ownership or the proposed transition needs review.
    InsufficientEvidence,
}

pub(super) fn date(value: &str, as_of: Date) -> Option<Date> {
    value
        .parse::<Date>()
        .ok()
        .filter(|d| *d > jiff::civil::date(1970, 1, 1) && *d <= as_of && d.to_string() == value)
}

// Keep the full inventory for pricing, even when a member is held unchanged.
pub(crate) fn retain_proposals(
    rows: &mut [Finding],
    records: &[usize],
    limit: usize,
) -> Result<(), &'static str> {
    let selected = crate::selected_records(records, limit)?;
    for &record in &selected {
        let row = record
            .checked_sub(2)
            .and_then(|i| rows.get(i))
            .filter(|r| r.record == record)
            .ok_or("record not present in reviewed inventory")?;
        if !matches!(row.outcome, Outcome::Propose(_)) {
            return Err("select only proposed records from this audit");
        }
    }
    for row in rows {
        if matches!(row.outcome, Outcome::Propose(_)) && !selected.contains(&row.record) {
            row.outcome = Outcome::Keep;
        }
    }
    Ok(())
}

// An add-on remains assigned until a later inventory confirms its removal.
pub(crate) fn protect_base(
    rows: &mut [Finding],
    link: &super::Dependent,
    addons: &[Finding],
) -> Result<(), &'static str> {
    super::collector::identities(rows)?;
    super::collector::identities(addons)?;
    let mut required = BTreeMap::new();
    for addon in addons {
        if addon.license != link.license {
            return Err("linked inventory must contain only the specified add-on");
        }
        required.insert(&addon.email, &addon.user_id);
    }
    for row in rows.iter_mut().filter(|r| r.license == link.base) {
        if let Some(id) = required.remove(&row.email) {
            if id != &row.user_id {
                return Err("linked add-on and base identities disagree");
            }
            if matches!(row.outcome, Outcome::Propose(_)) {
                row.outcome = Outcome::Review;
                row.classification = Classification::InsufficientEvidence;
                row.reason =
                    "linked add-on requires this base license; re-audit after verified removal";
                row.target = None;
            }
        }
    }
    if !required.is_empty() {
        return Err("incomplete roster: a linked add-on is missing its matching base assignment");
    }
    Ok(())
}

/// Evaluate a complete assignment inventory up to 64 MiB. Reject malformed or ambiguous identities
/// rather than projecting savings from a partially imported file.
///
/// # Errors
/// Returns a non-personal diagnostic for invalid policy, headers, identities or duplicate grants.
pub fn evaluate(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
) -> Result<Vec<Finding>, &'static str> {
    Ok(evaluate_for(reader, policy, as_of, None, None)?.rows)
}

/// Audit a normalized roster with independent, organization-wide grant evidence.
/// This derives the account from the grants. Use [`Scope::evaluate`] with an
/// independently configured account for bound exports, including mixed sources.
pub fn evaluate_with_grants(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    grants: &Grants,
) -> Result<Vec<Finding>, &'static str> {
    grants.scope().evaluate(reader, policy, as_of, Some(grants))
}

/// Single-tier Claude Enterprise seat capacity, separate from usage charges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaudeEnterprise {
    /// Active named assignments, including protected members.
    pub assigned: usize,
    /// Pending invitations that reserve seats but have no activity to review.
    pub pending_invites: usize,
    /// Current purchased allocation.
    pub purchased: usize,
    /// Seats remaining after assignments and invitations, not invoice savings.
    pub available: usize,
}

/// Reconciled Creative Cloud license consumption for one named-user product.
/// The number of people reviewed can be smaller than `named_allocations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreativeCloud {
    /// One per Teams user, or one per distinct Enterprise user and product profile.
    pub named_allocations: usize,
    /// Used licenses attributed to API credentials, not user accounts.
    pub api_allocations: usize,
    /// Independently reported product total, including API allocations.
    pub used_licenses: usize,
    /// Independently confirmed purchased quantity, not a savings estimate.
    pub purchased_seats: usize,
}

/// Datadog Incident Response bundle at capture, not the billing-period peak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncidentResponse {
    /// Current assignments, including protected and service users.
    pub assigned: usize,
    /// Independently confirmed bundle commitment.
    pub committed: usize,
    /// Assignments above the commitment now, not the invoiced on-demand quantity.
    pub above_commitment: usize,
}

/// One ITSM Fulfiller User subscription, not a bill or a compliance finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Itsm {
    /// Distinct active subscribed users, including protected users.
    pub allocated: usize,
    /// Independently confirmed purchased subscriptions for this meter.
    pub purchased: usize,
    /// Allocations exceeding purchases at capture, or zero.
    pub over_allocated: usize,
}

/// LastPass company capacity at capture. Neither reservations nor spare
/// licenses are estimates of invoice savings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPass {
    /// All enabled, enrolled users, regardless of recent use.
    pub enrolled: usize,
    /// Licenses consumed by staged or invited users not yet enrolled.
    pub reserved: usize,
    /// Reported consumption, including reservations.
    pub consumed: usize,
    /// Licenses available for assignment.
    pub available: usize,
    /// Purchased company capacity.
    pub purchased: usize,
}

/// Standard Marketo Engage user allowance, independent of contact-based spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marketo {
    /// Counted API-only accounts, never candidates for inactivity review.
    pub api_only_users: usize,
    /// Confirmed purchased packs of five additional Marketing Users.
    pub additional_packs: usize,
    /// Included users plus purchased packs.
    pub total_seats: usize,
    /// Whole additional packs not needed at current usage, not invoice savings.
    pub unused_packs: usize,
}

/// Microsoft 365 assignments by effective user, not the number of assignment paths.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Microsoft365 {
    /// Enabled units of the selected SKU across this tenant, not an invoice.
    pub enabled_units: usize,
    /// Users with only a direct assignment.
    pub direct_only: usize,
    /// Users inheriting the SKU from exactly one group and not assigned directly.
    pub group_only: usize,
    /// Users with multiple groups or both direct and inherited assignments.
    pub multiple_paths: usize,
}

/// A validated mapped roster and any separate license counts for that product.
pub struct Evaluated {
    /// Private assignment findings in original CSV order.
    pub rows: Vec<Finding>,
    /// Present only for reconciled single-tier Claude Enterprise seats.
    pub claude_enterprise: Option<ClaudeEnterprise>,
    /// Present only for a reconciled Creative Cloud named-user bundle.
    pub creative_cloud: Option<CreativeCloud>,
    /// Present only for a reconciled Datadog Incident Response bundle.
    pub incident_response: Option<IncidentResponse>,
    /// Present only for a reconciled ITSM Fulfiller User subscription.
    pub itsm: Option<Itsm>,
    /// Present only for a reconciled LastPass company roster.
    pub lastpass: Option<LastPass>,
    /// Present only for a reconciled standard Marketo Engage instance.
    pub marketo: Option<Marketo>,
    /// Present only for a reconciled Microsoft 365 suite SKU.
    pub microsoft_365: Option<Microsoft365>,
    pub(super) native: Option<super::NativeReport>,
}

pub(super) fn evaluate_for(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    profile: Option<Scope<'_>>,
    dependencies: Option<&Grants>,
) -> Result<Evaluated, &'static str> {
    let (evaluated, inventory) = inspect(reader, policy, as_of, profile, dependencies)?;
    if dependencies.is_some_and(|map| map.grant_only(&inventory).next().is_some()) {
        return Err(
            "grant export includes assignments absent from this inventory; reconcile with `seatwise app ownership PROFILE`",
        );
    }
    Ok(evaluated)
}

type InventoryKeys = BTreeSet<(UserEmail, String)>;

pub(super) fn inspect(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    profile: Option<Scope<'_>>,
    dependencies: Option<&Grants>,
) -> Result<(Evaluated, InventoryKeys), &'static str> {
    inspect_csv(
        reader,
        policy,
        as_of,
        profile,
        dependencies,
        Input::Inventory,
    )
}

enum Input {
    Inventory,
    CollectorRoster,
}

pub(crate) fn inventory_reader(reader: impl Read) -> csv::Reader<impl Read> {
    csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(crate::artifact::evidence_reader(reader))
}

pub(crate) fn header_index(
    headers: &csv::StringRecord,
) -> Result<BTreeMap<String, usize>, &'static str> {
    let mut index = BTreeMap::new();
    for (i, h) in headers.iter().enumerate() {
        if h.is_empty() || index.insert(h.to_owned(), i).is_some() {
            return Err("empty or duplicate CSV header");
        }
    }
    Ok(index)
}

// The roster is not the audit input: it must be inspected *before* adding
// the bound activity. Only the collector join uses this intermediate result.
pub(super) fn collector_roster(
    roster: &[u8],
    policy: &Policy,
    as_of: Date,
    scope: Scope<'_>,
) -> Result<Vec<Finding>, &'static str> {
    let (evaluated, _) = inspect_csv(
        roster,
        policy,
        as_of,
        Some(scope),
        None,
        Input::CollectorRoster,
    )?;
    Ok(evaluated.rows)
}

fn inspect_csv(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    profile: Option<Scope<'_>>,
    dependencies: Option<&Grants>,
    input: Input,
) -> Result<(Evaluated, InventoryKeys), &'static str> {
    if let Some(scope) = profile {
        scope.validate_policy(policy)?;
        if dependencies.is_some_and(|g| !g.matches_scope(scope)) {
            return Err("grant evidence belongs to a different subscription");
        }
    } else {
        policy.validate()?;
    }
    if dependencies.is_some_and(|map| map.date != as_of) {
        return Err("assignment authority export date does not match inventory");
    }
    let bound = dependencies.is_some_and(Grants::requires_subjects);
    let mut csv = inventory_reader(reader);
    let headers = header_index(csv.headers().map_err(|_| "cannot read CSV headers")?)?;
    if !headers.contains_key(&policy.email) || !headers.contains_key(&policy.license) {
        return Err("missing mapped identity or license column");
    }
    if bound && (profile.and_then(|p| p.account).is_none() || !headers.contains_key("user_id")) {
        return Err(
            "bound-flat grants require a scoped account and a roster with stable user_id values",
        );
    }
    let collector = headers.contains_key("seatwise_collector");
    if matches!(input, Input::Inventory) && policy.collector_spec_sha256.is_some() && !collector {
        return Err(collector::PIN_REQUIRED);
    }
    let collector_signals = if collector {
        Some(collector::check_columns(
            csv.headers().map_err(|_| "invalid inventory")?,
            policy,
        )?)
    } else {
        None
    };
    let imported = collector
        || headers.contains_key("seatwise_period")
        || headers.contains_key("seatwise_workspace");
    let enriched =
        imported || headers.contains_key("seatwise_app") || headers.contains_key("seatwise_as_of");
    let mut reader_adapter = None;
    let binding = if enriched {
        let profile = profile.ok_or("use a matching application profile for enriched data")?;
        if !imported {
            let account = profile
                .account
                .ok_or("enriched data requires a vendor account")?;
            reader_adapter = Some(super::usage::Adapter::for_policy(
                profile.application,
                account,
                policy,
            )?);
        }
        Some((profile, as_of.to_string()))
    } else {
        None
    };
    let mut grants = BTreeSet::new();
    let mut required_bases = BTreeSet::new();
    let mut grant_counts = BTreeMap::new();
    let mut destinations = BTreeMap::new();
    let mut result = Vec::new();
    let mut report_period = None;
    let mut collector_marker = None;
    let required_days = policy.required_days();
    let account = reader_adapter
        .as_ref()
        .map(super::usage::Adapter::account)
        .or_else(|| profile.and_then(|p| p.account));
    let interval = profile.and_then(|p| p.activity_interval(policy));
    let workspace_import =
        imported && !collector && profile.is_some_and(|p| p.application == "google-workspace");
    let workspace_events = workspace_import
        && workspace::service_columns(policy).is_some()
        && headers.contains_key(workspace::SERVICES[0]);
    let workspace_edition = profile.is_some_and(|p| p.application == "google-workspace")
        && super::WORKSPACE_PLANS.contains(&policy.plan.as_str())
        && policy.signals == super::WORKSPACE_SIGNALS;
    let dropbox_team = profile.is_some_and(|p| p.dropbox_team(policy));
    let smartsheet_members = profile.is_some_and(|p| p.smartsheet_members(policy));
    let zendesk = profile.is_some_and(|p| p.zendesk_agents(policy));
    let freshdesk = profile.is_some_and(|p| p.freshdesk_agents(policy));
    let docker = profile.is_some_and(|p| p.docker_licenses(policy));
    let hubspot = profile.is_some_and(|p| p.hubspot_seats(policy));
    let workplace = profile.is_some_and(|p| super::zoom_workplace(p.application, &policy.plan));
    if !workplace
        && profile.is_some_and(|p| p.application == "zoom")
        && [
            "basic_ready",
            "dependent_addons",
            "meetings_cleared",
            "recordings_cleared",
        ]
        .iter()
        .any(|field| headers.contains_key(*field))
    {
        return Err("use a Zoom -workplace profile to evaluate Meetings Basic and add-on evidence");
    }
    let membership =
        profile.and_then(|p| super::membership::Membership::for_plan(p.application, &policy.plan));
    let datadog = membership == Some(super::membership::Membership::Datadog);
    let claude = membership == Some(super::membership::Membership::Claude);
    let lever_inventory = membership == Some(super::membership::Membership::Lever)
        && imported
        && !collector
        && headers.contains_key(super::reports::INVENTORY_FORMAT);
    if membership.is_none()
        && profile.is_some_and(|p| p.application == "microsoft-365")
        && (headers.contains_key("assignment_paths")
            || (headers.contains_key("enabled_units") && headers.contains_key("services_disabled")))
    {
        return Err("use a spe-e3 or spe-e5 profile for Microsoft 365 assignment evidence");
    }
    let mut population = super::membership::Population::default();
    let mut mural = profile
        .filter(|p| p.mural_tiered(policy))
        .map(|_| super::mural::Population::default());
    let mut business = profile
        .filter(|p| p.onepassword_business(policy))
        .map(|_| super::onepassword::Population::default());
    if business.is_some()
        || zendesk
        || freshdesk
        || docker
        || membership.is_some()
        || mural.is_some()
        || workplace
    {
        let fields: &[&str] = if let Some(product) = membership {
            product.fields()
        } else if workplace {
            super::usage::zoom::FIELDS
        } else if mural.is_some() {
            super::mural::FIELDS
        } else if docker {
            &["licenses_assigned", "desktop_coverage", "docker_id"]
        } else if zendesk {
            &["suspended", "seats_used"]
        } else if freshdesk {
            super::FRESHDESK_FIELDS
        } else {
            &super::onepassword::FIELDS
        };
        let mapped = [
            &policy.email,
            &policy.license,
            &policy.assigned,
            &policy.protected,
        ];
        for header in headers.keys() {
            if !matches!(
                header.as_str(),
                "account" | "user_id" | "owner" | "authority_id" | "directory_user_id"
            ) && !mapped.contains(&header)
                && !policy.signals.contains(header)
                && !(mural.is_some() && header == "last_full_work")
                && !(workplace && header == "last_paid_feature")
                && !fields.contains(&header.as_str())
                && !(membership == Some(super::membership::Membership::Github)
                    && !enriched
                    && header == "github_login")
                && !(membership == Some(super::membership::Membership::Jetbrains)
                    && !enriched
                    && header == "jetbrains_license_id")
                && !(lever_inventory && header == super::reports::INVENTORY_FORMAT)
                && !super::collector::MARKERS.contains(&header.as_str())
            {
                return Err(if workplace {
                    "unexpected Zoom column; use only roster and activity fields, never meeting or recording details"
                } else if mural.is_some() {
                    "unexpected Mural column; map only the required roster and activity evidence"
                } else if claude {
                    "unexpected Claude column; use only the starter roster, never conversations or prompts"
                } else if membership == Some(super::membership::Membership::LastPass) {
                    "unexpected LastPass column; use only the starter roster, never vault contents or raw events"
                } else if membership == Some(super::membership::Membership::Recruiter) {
                    "unexpected Recruiter column; use only the starter roster, never candidate data or messages"
                } else if membership == Some(super::membership::Membership::Itsm) {
                    "unexpected ServiceNow column; use only the starter roster, never ticket contents"
                } else if membership.is_some() {
                    "unexpected workspace column; use only the starter roster, never issue or meeting contents"
                } else if docker {
                    "unexpected Docker column; use only the starter roster"
                } else if zendesk {
                    "unexpected Zendesk column; use only the starter roster, never ticket data"
                } else if freshdesk {
                    "unexpected Freshdesk column; use only the starter roster, never ticket data"
                } else {
                    "unexpected 1Password column; use only the starter roster, never vault or item data"
                });
            }
        }
    }
    // Imports evaluate the original roster before independent grants are loaded.
    // A normalized ID here could falsely match a different assignment later.
    let suite = membership == Some(super::membership::Membership::Microsoft365);
    let salesforce_reader = matches!(reader_adapter, Some(super::usage::Adapter::Salesforce(_)));
    let ids: Vec<_> = headers
        .iter()
        .filter(|(h, _)| {
            matches!(
                h.as_str(),
                "account" | "user_id" | "authority_id" | "directory_user_id"
            ) || (suite
                && matches!(
                    h.as_str(),
                    "assignment_paths" | "sku_id" | "sku_part_number"
                ))
                || (membership == Some(super::membership::Membership::Apollo)
                    && h.as_str() == "permission_set_id")
                || (salesforce_reader && h.as_str() == "salesforce_license_id")
        })
        .map(|(_, &index)| index)
        .collect();
    let mut licenses_used = None;
    let mut salesforce_licenses =
        salesforce_reader.then(super::reports::salesforce::LicenseMap::default);
    for (i, row) in csv.records().enumerate() {
        let mut row = row.map_err(|_| "malformed application CSV record")?;
        if ids.iter().any(|&i| row[i].trim() != &row[i]) {
            return Err("roster IDs must not contain surrounding whitespace");
        }
        row.trim();
        let get = |h: &str| headers.get(h).and_then(|idx| row.get(*idx)).unwrap_or("");
        if lever_inventory
            && get(super::reports::INVENTORY_FORMAT) != super::NativeReport::LeverUsers.key()
        {
            return Err("expected a consistent Lever users-only import");
        }
        if account.is_some_and(|account| get("account") != account) {
            return Err("inventory account does not match the configured account");
        }
        if membership == Some(super::membership::Membership::Adobe)
            && profile.is_some_and(|scope| get("product_key") != scope.workspace)
        {
            return Err("bind the Creative Cloud product key to the configured workspace");
        }
        if let Some((profile, stamp)) = &binding {
            if get("seatwise_app") != profile.application || get("seatwise_as_of") != stamp {
                return Err(
                    "enriched inventory does not match application, account or export date",
                );
            }
            if imported {
                let period = get("seatwise_period")
                    .parse()
                    .map_err(|_| "missing report period")?;
                if report_period
                    .replace(period)
                    .is_some_and(|previous| previous != period)
                {
                    return Err("inconsistent activity report periods");
                }
                if let Some(signals) = &collector_signals {
                    if period < required_days
                        || get("account") != profile.account.unwrap_or_default()
                    {
                        return Err("invalid collector format, identity, account or coverage");
                    }
                    if collector::check_marker(
                        &mut collector_marker,
                        *profile,
                        policy,
                        get("seatwise_collector"),
                    )? {
                        collector::check_tier(
                            policy,
                            get(&policy.license),
                            signals,
                            signals.iter().map(|s| get(s)),
                        )?;
                    }
                }
                if get("seatwise_workspace") != profile.workspace {
                    return Err("activity report belongs to another workspace");
                }
            }
        }
        let email = UserEmail::parse(get(&policy.email)).map_err(|_| "invalid assignment email")?;
        let license = get(&policy.license);
        if let Some(licenses) = &mut salesforce_licenses {
            licenses.record(get("salesforce_license_id"), license)?;
        }
        let status_review = if let Some(product) = membership {
            if policy.signals.iter().any(|column| !get(column).is_empty()) {
                product.check_human_activity(get("member_role"), get("service_account"))?;
            }
            population.record(
                product,
                &policy.plan,
                license,
                get(&policy.protected),
                as_of,
                get,
            )?
        } else if workplace {
            super::usage::zoom::workplace_assignment(policy, as_of, &mut licenses_used, get)?
        } else if let Some(population) = &mut mural {
            population.record(license, get(&policy.protected), as_of, get)?
        } else if let Some(population) = &mut business {
            if (license != "member" || get("team_status") != "active")
                && !get("last_sign_in_or_use").is_empty()
            {
                return Err(super::onepassword::MEMBERS_ONLY);
            }
            population.record(
                license,
                get("team_status"),
                get("member_count"),
                get("guest_count"),
            )?
        } else if workspace_import {
            let total = get("licenses_assigned")
                .parse::<usize>()
                .map_err(|_| "include the assigned Workspace edition total on every row")?;
            if licenses_used.replace(total).is_some_and(|n| n != total) {
                return Err("inconsistent Workspace edition totals");
            }
            None
        } else if docker {
            let total = get("licenses_assigned")
                .parse::<usize>()
                .map_err(|_| "include the assigned Docker product license count on every row")?;
            if license != "desktop" || licenses_used.replace(total).is_some_and(|n| n != total) {
                return Err(
                    "expected one Docker desktop license per user and one licenses_assigned total",
                );
            }
            match get("desktop_coverage") {
                "true" => None,
                "false" => Some("Docker Desktop usage coverage is not verified"),
                _ => return Err("expected true or false for Docker desktop_coverage"),
            }
        } else if freshdesk {
            let used = get("full_time_used")
                .parse::<usize>()
                .map_err(|_| "include the confirmed Freshdesk full_time_used count on every row")?;
            if license != "full-time"
                || get("agent_status") != "active"
                || licenses_used.replace(used).is_some_and(|n| n != used)
            {
                return Err(
                    "expected active full-time Freshdesk support agents and one full_time_used total",
                );
            }
            match get("agent_role") {
                "agent" => {}
                "privileged" | "integration" if get(&policy.protected) == "true" => {}
                "privileged" | "integration" => {
                    return Err("protect privileged Freshdesk agents and integrations");
                }
                _ => {
                    return Err(
                        "expected agent, privileged or integration for the Freshdesk agent_role",
                    );
                }
            }
            None
        } else if zendesk {
            let used = get("seats_used")
                .parse::<usize>()
                .map_err(|_| "include the Zendesk Admin Center seats_used total on every row")?;
            if license != "agent"
                || !super::usage::numeric_id(get("user_id"))
                || licenses_used.replace(used).is_some_and(|n| n != used)
            {
                return Err(
                    "expected paid Zendesk agent seats, numeric user IDs and one seats_used total",
                );
            }
            match get("suspended") {
                "false" => None,
                "true" => {
                    Some("suspended Zendesk agent still consumes a seat; check product roles")
                }
                _ => return Err("expected true or false for Zendesk suspended status"),
            }
        } else if smartsheet_members {
            let count = get("assigned_members").parse::<usize>().map_err(
                |_| "include the current Smartsheet assigned_members total on every row",
            )?;
            if license != "member"
                || !super::usage::numeric_id(get("user_id"))
                || licenses_used.replace(count).is_some_and(|n| n != count)
            {
                return Err(
                    "expected paid Smartsheet Members, numeric user IDs and one assigned_members total",
                );
            }
            None
        } else if dropbox_team {
            let used = get("licenses_used")
                .parse::<usize>()
                .map_err(|_| "include the Dropbox dashboard licenses_used total on every row")?;
            if license != "team" || licenses_used.replace(used).is_some_and(|n| n != used) {
                return Err(
                    "expected only Dropbox team licenses and one consistent licenses_used total",
                );
            }
            match get("team_status") {
                "active" => None,
                "invited" => Some("pending invitation still uses a Dropbox team license"),
                "suspended" => Some("suspended member still uses a Dropbox team license"),
                _ => return Err("expected active, invited or suspended Dropbox team_status"),
            }
        } else {
            None
        };
        if email.as_str().chars().any(char::is_control) || !valid_key(license) {
            return Err("expected an email and a normalized license key on every record");
        }
        if !grants.insert((email.clone(), license.to_owned())) {
            return Err("duplicate email and license assignment");
        }
        *grant_counts.entry(email.clone()).or_insert(0usize) += 1;
        let route = dependencies
            .filter(|map| {
                map.matches_identity(
                    &email,
                    license,
                    get("authority_id"),
                    get("directory_user_id"),
                )
            })
            .and_then(|map| {
                let assignment =
                    suite.then(|| (get("account"), get("user_id"), get("assignment_paths")));
                map.route(&email, license, assignment)
            });
        let declared = match policy.owner {
            Owner::Hybrid if !headers.contains_key("owner") => route.map(|(owner, _)| owner),
            Owner::Hybrid => get("owner")
                .parse()
                .ok()
                .filter(|o| !matches!(o, Owner::Hybrid | Owner::Manual)),
            fixed if headers.contains_key("owner") && get("owner").parse().ok() != Some(fixed) => {
                None
            }
            fixed => Some(fixed),
        };
        let owner = declared.filter(|owner| {
            dependencies.is_none() || route.is_some_and(|(actual, _)| actual == *owner)
        });
        let status_review = if suite && dependencies.is_some() && owner.is_none() {
            status_review.or(Some(
                "check the Entra tenant, user and assignment path against the independent grants",
            ))
        } else {
            status_review
        };
        let slack_enterprise = membership == Some(super::membership::Membership::SlackEnterprise);
        let assigned = date(get(&policy.assigned), as_of);
        if zendesk && reader_adapter.is_some() {
            super::reports::zendesk::reader_assignment(get(&policy.protected), assigned)?;
        }
        if datadog && assigned.is_none() {
            return Err("confirm every Datadog bundle seat assignment date");
        }
        if claude && assigned.is_none() {
            return Err("confirm every current Claude Enterprise seat assignment date");
        }
        if membership == Some(super::membership::Membership::Recruiter) && assigned.is_none() {
            return Err("confirm every current Recruiter Searcher permission assignment date");
        }
        if membership == Some(super::membership::Membership::Itsm) && assigned.is_none() {
            return Err("confirm the current ITSM Fulfiller allocation date for every user");
        }
        if slack_enterprise && assigned.is_none() {
            return Err("confirm the current assignment date of every Slack Enterprise+ member");
        }
        let rule = policy.licenses.get(license);
        if let Some(base) = rule.and_then(|r| r.requires.as_ref()) {
            required_bases.insert((email.clone(), base.clone()));
        }
        let observe = |column: &str, kind, window_days| {
            let last = date(get(column), as_of);
            let period_start = interval
                .filter(|i| column == i.signal)
                .and_then(|i| i.start(last?));
            let recent = last
                .filter(|&day| assigned.is_none_or(|start| day >= start))
                .filter(|&day| {
                    membership != Some(super::membership::Membership::Monday)
                        || column != "last_account_day"
                        || super::membership::unambiguous_day(day, assigned, as_of, window_days)
                })
                .map(|day| recent(day, as_of, window_days))
                .filter(|&within| {
                    period_start.is_none_or(|day| recent(day, as_of, window_days) == within)
                });
            Observation {
                column: column.to_owned(),
                csv_column: headers.get(column).map(|index| index + 1),
                kind,
                window_days,
                period_start,
                last,
                recent,
            }
        };
        let mapped = |column: &String, kind| observe(column, kind, policy.window_for(column));
        let mut observations: Vec<_> = policy
            .signals
            .iter()
            .map(|c| mapped(c, SignalKind::Ordinary))
            .collect();
        let bundle = rule.map_or(&[][..], |r| r.bundled_activity.as_slice());
        observations.extend(bundle.iter().map(|c| mapped(c, SignalKind::Bundled)));
        let premium_signal = rule
            .and_then(|r| r.premium_activity.as_ref())
            .map(|c| mapped(c, SignalKind::Premium));
        let premium = premium_signal.as_ref().and_then(|s| s.recent.and(s.last));
        let activity = |kind| {
            let mut latest = None::<Date>;
            let mut active = false;
            for signal in observations.iter().filter(|s| s.kind == kind) {
                let day = signal.last?;
                latest = Some(latest.map_or(day, |d| d.max(day)));
                active |= signal.recent?;
            }
            latest.map(|day| (day, active))
        };
        let ordinary = activity(SignalKind::Ordinary);
        let bundled = activity(SignalKind::Bundled);
        let mut last_active = if bundle.is_empty() {
            ordinary.map(|(day, _)| day)
        } else {
            ordinary.zip(bundled).map(|((a, _), (b, _))| a.max(b))
        };
        // Sparse audit events can corroborate recent work, never inactivity.
        // Keep them separate from the mandatory login and independent service dates.
        let mut recent_work = false;
        if workspace_events {
            let window_days = policy.window_for("last_active");
            for column in workspace::SERVICES {
                if get(column).is_empty() {
                    continue;
                }
                if !super::usage::google_profile_id(get("user_id")) {
                    return Err("Workspace service events require an individual Google profile ID");
                }
                let event = observe(column, SignalKind::Ordinary, window_days);
                if !event.last.is_some_and(|day| {
                    assigned.is_some_and(|start| day >= start)
                        && report_period.is_some_and(|n| workspace::event_in_period(day, as_of, n))
                }) {
                    return Err(
                        "check Workspace service dates against the assignment and report period",
                    );
                }
                recent_work |= event.recent == Some(true);
                observations.push(event);
            }
            recent_work &= ordinary.is_some()
                || (get("last_active").is_empty()
                    && observations
                        .iter()
                        .any(|s| s.column == "last_login" && s.recent.is_some()));
            if recent_work || ordinary.is_some() {
                last_active = observations.iter().filter_map(|s| s.last).max();
            }
        }
        let billing_eligible = (membership == Some(super::membership::Membership::Slack))
            .then(|| get("billing_active") == "true");
        let active = ordinary.is_some_and(|(_, active)| active);
        let (outcome, reason) = match (
            get(&policy.protected),
            assigned,
            rule,
            last_active,
            status_review,
        ) {
            ("true", ..) => (Outcome::Keep, "protected assignment"),
            ("false", _, Some(r), _, Some(reason)) if r.inactive == Action::Review => {
                (Outcome::Review, reason)
            }
            ("false", Some(day), ..) if recent(day, as_of, policy.grace_days) => {
                (Outcome::Keep, "assignment in grace period")
            }
            ("false", Some(_), Some(r), ..) if r.inactive == Action::Keep => {
                (Outcome::Keep, "retained tier")
            }
            ("false", Some(start), Some(_), ..)
                if observations
                    .iter()
                    .chain(&premium_signal)
                    .any(|s| s.last.is_some_and(|day| day < start)) =>
            {
                (
                    Outcome::Review,
                    "activity predates the current license assignment",
                )
            }
            ("false", Some(_), Some(_), ..) if !bundle.is_empty() && bundled.is_none() => (
                Outcome::Review,
                "missing or invalid bundled service activity",
            ),
            ("false", Some(_), Some(_), ..) if recent_work => {
                (Outcome::Keep, "recent Google Workspace service event")
            }
            ("false", Some(_), Some(_), ..)
                if (slack_enterprise || datadog || claude)
                    && observations
                        .iter()
                        .all(|s| s.last.is_some() || get(&s.column).is_empty())
                    && observations.iter().any(|s| s.recent == Some(true)) =>
            {
                last_active = observations.iter().filter_map(|s| s.last).max();
                let reason = if claude {
                    "recent Claude Enterprise use"
                } else if datadog {
                    "recent Datadog on-call duty or qualifying incident action"
                } else if observations
                    .iter()
                    .any(|s| s.column == "last_read_or_post" && s.recent == Some(true))
                {
                    "recent Slack message read or post"
                } else {
                    "recent independently verified Slack use"
                };
                (Outcome::Keep, reason)
            }
            ("false", Some(_), Some(r), Some(_), _) => {
                if bundled.is_some_and(|(_, active)| active) {
                    (Outcome::Keep, "recent bundled service activity")
                } else if premium_signal.is_some() && premium.is_none() {
                    (Outcome::Review, "missing or invalid premium evidence")
                } else if premium_signal
                    .as_ref()
                    .is_some_and(|s| s.recent == Some(true))
                {
                    (Outcome::Keep, "recent premium activity")
                } else if !active
                    && billing_eligible == Some(false)
                    && policy.coverage_days.is_some()
                    && !policy.short_coverage(license)
                {
                    (
                        Outcome::Keep,
                        "Slack last reported this member as not billing eligible",
                    )
                } else if !active {
                    (
                        Outcome::Propose(r.inactive),
                        "all configured activity outside window",
                    )
                } else if workspace_edition
                    && license == policy.plan
                    && r.inactive == Action::Review
                    && observations
                        .iter()
                        .any(|s| s.column == "last_active" && s.recent == Some(false))
                {
                    (
                        Outcome::Review,
                        "recent Google login alone does not establish Workspace service use",
                    )
                } else if docker
                    && observations
                        .iter()
                        .all(|s| s.column == "last_browser_login" || s.recent == Some(false))
                {
                    (
                        Outcome::Review,
                        "Docker browser sign-in alone does not establish Desktop or other product use",
                    )
                } else if let Some(reason) = membership.and_then(|m| m.work_review(&observations)) {
                    (Outcome::Review, reason)
                } else if zendesk
                    && observations
                        .iter()
                        .any(|s| s.column == "last_agent_work" && s.recent == Some(false))
                {
                    (
                        Outcome::Review,
                        "recent Zendesk access may be API token traffic; check agent work",
                    )
                } else if profile.is_some_and(|p| p.application == "webex")
                    && observations
                        .iter()
                        .any(|s| s.column == "last_paid_feature" && s.recent == Some(false))
                {
                    (
                        Outcome::Review,
                        "recent Webex service access may be automatic; check paid feature use",
                    )
                } else if premium_signal.is_some() {
                    (
                        Outcome::Propose(r.inactive),
                        "active without recent premium activity",
                    )
                } else {
                    (Outcome::Keep, "recent activity")
                }
            }
            ("false", Some(_), None, ..) => (Outcome::Review, "no rule for this license"),
            ("false", Some(_), _, None, _)
                if membership == Some(super::membership::Membership::Monday)
                    && observations.iter().any(|s| {
                        s.column == "last_account_day" && s.last.is_some() && s.recent.is_none()
                    }) =>
            {
                (
                    Outcome::Review,
                    "monday.com account day may cross the assignment or inactivity cutoff",
                )
            }
            ("false", Some(_), _, None, _)
                if observations
                    .iter()
                    .any(|s| s.period_start.is_some() && s.recent.is_none()) =>
            {
                (
                    Outcome::Review,
                    "reported activity period crosses the inactivity cutoff",
                )
            }
            ("false", Some(_), _, None, _) => {
                (Outcome::Review, "missing, invalid or future activity")
            }
            ("false", None, ..) => (
                Outcome::Review,
                "missing, invalid or future assignment date",
            ),
            _ => (Outcome::Review, "missing or invalid protection evidence"),
        };
        let eligibility = if hubspot {
            super::hubspot::eligibility(
                account,
                policy.coverage_days,
                get("hubspot_status"),
                get("super_admin"),
                get("view_only_ready"),
            )
        } else if workplace {
            status_review
        } else if mural.is_some() {
            status_review.or_else(|| {
                policy
                    .coverage_days
                    .is_none()
                    .then_some("confirm continuous Mural activity coverage")
            })
        } else {
            None
        };
        let (outcome, reason) = match (outcome, eligibility) {
            (Outcome::Propose(Action::Downgrade), Some(blocker)) => (Outcome::Review, blocker),
            _ => (outcome, reason),
        };
        if outcome == Outcome::Propose(Action::Downgrade) {
            let target = rule
                .and_then(|r| r.target.clone())
                .ok_or("missing destination")?;
            *destinations
                .entry((email.clone(), target))
                .or_insert(0usize) += 1;
        }
        observations.extend(premium_signal);
        if let Some(interval) = interval {
            interval.check_dates(as_of, assigned, &observations)?;
        }
        // An upper bound is not a dated event, even when its recency is certain.
        let last_active = last_active.filter(|&latest| {
            interval.is_none()
                || observations.iter().any(|s| {
                    s.kind != SignalKind::Premium
                        && s.period_start.is_none()
                        && s.last == Some(latest)
                })
        });
        result.push(Finding {
            record: i + 2,
            email,
            user_id: headers.get("user_id").map(|&idx| row[idx].to_owned()),
            license: license.to_owned(),
            owner,
            grant: route.filter(|_| owner.is_some()).map(|(_, kind)| kind),
            classification: match outcome {
                Outcome::Keep => Classification::Retained,
                Outcome::Review => Classification::InsufficientEvidence,
                Outcome::Propose(_) if active => Classification::Underutilized,
                Outcome::Propose(_) => Classification::Inactive,
            },
            target: rule.and_then(|r| r.target.clone()),
            last_active,
            premium,
            observations,
            billing_limitation: business.as_ref().and(status_review),
            billing_eligible,
            outcome,
            reason,
        });
    }
    if result.is_empty() {
        return Err("empty assignment inventory");
    }
    if licenses_used.is_some_and(|n| n != result.len()) {
        if workplace {
            return Err("Zoom roster must match licenses_assigned, including protected paid users");
        }
        if workspace_import {
            return Err("Workspace roster does not match the assigned edition total; import again");
        }
        if docker {
            return Err(
                "Docker roster must match assigned product licenses, not organization seats",
            );
        }
        if zendesk {
            return Err(
                "Zendesk roster does not match seats_used; include suspended agents and all paid product roles",
            );
        }
        if freshdesk {
            return Err(
                "Freshdesk roster does not match full_time_used; check the active support agent population",
            );
        }
        if smartsheet_members {
            return Err(
                "Smartsheet roster does not match assigned_members; reconcile current paid seats",
            );
        }
        return Err(
            "Dropbox roster does not match licenses_used; include pending invitations and suspended members",
        );
    }
    if !required_bases.is_subset(&grants) {
        return Err("incomplete roster: an add-on is missing its required base license");
    }
    let mut native = None;
    if let Some(adapter) = reader_adapter {
        adapter.check_join(
            policy,
            as_of,
            csv.headers().map_err(|_| "invalid inventory")?,
            &result,
        )?;
    } else if let (false, Some((scope, _)), Some(period)) = (collector, binding, report_period) {
        native = Some(super::reports::check_join(
            scope,
            policy,
            as_of,
            period,
            csv.headers().map_err(|_| "invalid inventory")?,
            &result,
        )?);
    }
    let strict_ids = !required_bases.is_empty()
        || collector
        || docker
        || zendesk
        || freshdesk
        || smartsheet_members
        || workplace
        || hubspot
        || mural.is_some()
        || membership.is_some()
        || business.is_some();
    if strict_ids {
        let identities = super::collector::identities(&result)?;
        if let Some(population) = business {
            population.reconcile(identities.len())?;
        }
        if let Some(population) = &mural {
            population.reconcile(identities.len())?;
        }
        if let Some(product) = membership {
            if let Some(reason) = population.reconcile(product, &policy.plan, identities.len())? {
                for row in &mut result {
                    row.billing_limitation = Some(reason);
                }
            }
        }
    }
    if dependencies.is_some_and(|g| g.scope().account.is_some())
        || (!strict_ids && headers.contains_key("user_id"))
    {
        let subjects = dependencies.into_iter().flat_map(Grants::subjects);
        let unresolved = super::collector::index_identities(&result, subjects)?.unresolved;
        for item in result.iter_mut().filter(|r| unresolved.contains(&r.email)) {
            let reason = "missing or ambiguous application user_id; reconcile the inventory";
            item.billing_limitation = Some(reason);
            item.owner = None;
            item.grant = None;
            if item.outcome != Outcome::Keep {
                item.outcome = Outcome::Review;
                item.classification = Classification::InsufficientEvidence;
                item.reason = reason;
            }
        }
    }
    for item in &mut result {
        if let Outcome::Propose(action) = item.outcome {
            if action == Action::Review {
                item.outcome = Outcome::Review;
                if policy.coverage_days.is_none() || policy.short_coverage(&item.license) {
                    item.classification = Classification::InsufficientEvidence;
                    item.reason = "usage review requires coverage for every activity window";
                } else if item.classification == Classification::Underutilized {
                    item.reason = "active without recent premium activity; review license need";
                } else if item.billing_eligible == Some(true) {
                    item.reason = "inactive by local policy but last reported billing eligible; verify Slack credits and billing lag";
                } else if suite {
                    item.reason = "inactive by policy; check Microsoft 365 security, device, add-on and retention needs";
                } else if membership == Some(super::membership::Membership::Lucid) {
                    item.reason = "inactive across Lucid Suite; check document and shape library transfers and automatic licensing";
                } else if membership == Some(super::membership::Membership::Apollo) {
                    item.reason = "inactive by policy; check Apollo sequences, deals, scheduled messages and mailbox ownership";
                } else if membership == Some(super::membership::Membership::Marketo) {
                    item.reason = "inactive by policy; review Marketo campaigns, scheduled programs and separate add-ons";
                } else if membership == Some(super::membership::Membership::Greenhouse) {
                    item.reason = "inactive by policy; check Greenhouse interviews, referrals and upcoming hiring responsibilities";
                } else if membership == Some(super::membership::Membership::Lever) {
                    item.reason = "inactive by policy; check Lever approval chains, opportunity ownership and upcoming interviews";
                } else if membership == Some(super::membership::Membership::Itsm) {
                    item.reason = "inactive by policy; check ITSM service duties and all measured role paths before reviewing allocation";
                } else if membership == Some(super::membership::Membership::Recruiter) {
                    item.reason = "inactive by policy; check Recruiter projects, jobs and conversations before considering any transfer";
                } else if membership == Some(super::membership::Membership::LastPass) {
                    item.reason = "inactive by policy; verify LastPass recovery, shared access and SSO needs without disabling access";
                } else if datadog {
                    item.reason = "inactive by policy; verify Datadog response coverage, automatic seat claims and peak billing";
                } else if claude {
                    item.reason = "inactive by policy; check Claude coverage, provisioning and renewal terms before reviewing access";
                } else if membership == Some(super::membership::Membership::SlackEnterprise) {
                    item.reason =
                        "inactive by policy; verify other Slack use and Enterprise+ contract terms";
                } else {
                    item.reason = "inactive by policy; investigate without changing the license";
                }
                continue;
            }
            // Never rely on another proposal being selected or successfully completed.
            let conflict = if hubspot && grant_counts[&item.email] > 1 {
                Some("resolve multiple HubSpot seat assignments before considering View-Only")
            } else if (hubspot || mural.is_some() || workplace)
                && dependencies.is_none()
                && item
                    .owner
                    .is_some_and(|o| !matches!(o, Owner::Manual | Owner::Direct))
            {
                Some(if workplace {
                    "verify upstream Zoom grants and Basic permissions before a downgrade"
                } else if hubspot {
                    "verify upstream HubSpot grants and permission sets before considering View-Only"
                } else {
                    "verify upstream Mural grants before considering Limited membership"
                })
            } else if !required_bases.is_empty()
                && required_bases.contains(&(item.email.clone(), item.license.clone()))
            {
                Some("assigned add-on requires this base license; re-audit after verified removal")
            } else if item.owner.is_none() {
                Some(
                    dependencies.map_or("missing or ambiguous assignment owner", |map| {
                        map.blocker(item).reason()
                    }),
                )
            } else if policy.short_coverage(&item.license) {
                Some("activity coverage shorter than policy window")
            } else if action.access_risk() && grant_counts[&item.email] > 1 {
                Some("other assignments may depend on application access")
            } else if action.access_risk()
                && (policy.coverage_days.is_none()
                    || !dependencies.is_some_and(|map| map.permits_review(item, action, account)))
            {
                Some(
                    "access loss requires verified coverage, unique identity, grant and impact checks",
                )
            } else if item.target.as_ref().is_some_and(|t| {
                let key = (item.email.clone(), t.clone());
                grants.contains(&key) || destinations.get(&key).is_some_and(|n| *n > 1)
            }) {
                Some("destination already assigned or proposed more than once")
            } else {
                None
            };
            if let Some(reason) = conflict {
                item.outcome = Outcome::Review;
                item.classification = Classification::InsufficientEvidence;
                item.reason = reason;
            }
        }
        if item.outcome != Outcome::Propose(Action::Downgrade) {
            item.target = None;
        }
    }
    Ok((
        Evaluated {
            rows: result,
            claude_enterprise: population.claude_enterprise,
            creative_cloud: population.creative_cloud,
            incident_response: population.incident_response,
            itsm: population.itsm,
            lastpass: population.lastpass,
            marketo: population.marketo,
            microsoft_365: population.microsoft_365,
            native,
        },
        grants,
    ))
}

#[cfg(test)]
pub(crate) fn access_review_fixture() -> Vec<Finding> {
    let date = jiff::civil::date(2026, 1, 1);
    let policy: Policy =
        toml::from_str("owner='direct'\ncoverage_days=90\nlicenses.pro.inactive='deactivate'")
            .unwrap();
    let grants = b"as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-01,custom,west,lee@example.com,pro,direct,direct,west,member1\n";
    let checks = b"as_of,application,workspace,account,user_id,email,license,owner,action,releases_license,data_preserved,ownership_resolved,restorable,reactivation_prevented,isolated\n\
        2026-01-01,custom,west,,u1,lee@example.com,pro,direct,deactivate,true,true,true,true,true,true\n";
    let input = b"user_id,email,license,protected,assigned_on,last_active\n\
        u1,lee@example.com,pro,false,2024-01-01,2024-02-01\n\
        u2,protected@example.com,pro,true,2024-01-01,2024-02-01\n";
    let map = Grants::read(&grants[..], "custom", "west", date)
        .unwrap()
        .with_access_checks(&checks[..])
        .unwrap();
    evaluate_with_grants(&input[..], &policy, date, &map).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_application_ids_must_agree_across_every_license() {
        let policy: Policy = toml::from_str(
            "licenses.pro={inactive='downgrade',target='free'}\nlicenses.free.inactive='keep'",
        )
        .unwrap();
        let run = |id: &str| {
            let data = format!(
                "user_id,email,license,assigned_on,protected,last_active\n\
                 first,lee@example.com,pro,2024-01-01,false,2024-02-01\n\
                 {id},LEE@example.com,extra,2024-01-01,true,2024-02-01\n\
                 other,jo@example.com,pro,2024-01-01,false,2024-02-01\n"
            );
            evaluate(data.as_bytes(), &policy, jiff::civil::date(2026, 1, 1)).unwrap()
        };
        for id in ["", "second", "lee@example.com", "not valid"] {
            let rows = run(id);
            assert_eq!(rows[0].outcome, Outcome::Review);
            assert_eq!(rows[0].classification, Classification::InsufficientEvidence);
            assert_eq!(rows[0].target, None);
            assert!(rows[0].reason.contains("user_id"));
            assert_eq!(rows[1].outcome, Outcome::Keep);
            assert_eq!(rows[2].outcome, Outcome::Propose(Action::Downgrade));
        }
        let rows = run("first");
        assert_eq!(rows[0].outcome, Outcome::Propose(Action::Downgrade));
        assert!(rows.iter().all(|r| r.billing_limitation.is_none()));
    }

    #[test]
    fn earlier_assignments_cannot_establish_inactivity_or_missing_premium_use() {
        let policy: Policy = toml::from_str(
            "licenses.pro={inactive='downgrade',target='free',premium_activity='editor',bundled_activity=['mail']}\n\
             licenses.free.inactive='keep'",
        ).unwrap();
        let day = jiff::civil::date(2026, 12, 20);
        let evaluate_dates = |dates| {
            let input = format!(
                "email,license,assigned_on,protected,last_active,editor,mail\n\
                                 lee@example.com,pro,2026-09-01,false,{dates}\n"
            );
            evaluate(input.as_bytes(), &policy, day).unwrap().remove(0)
        };
        for dates in [
            "2026-08-31,2026-09-01,2026-09-01",
            "2026-12-17,2026-08-31,2026-09-01",
            "2026-09-01,2026-09-01,2026-08-31",
        ] {
            let row = evaluate_dates(dates);
            assert_eq!(row.outcome, Outcome::Review);
            assert_eq!(row.classification, Classification::InsufficientEvidence);
            assert!(row.observations.iter().any(|s| s.recent.is_none()));
            assert!(row.reason.contains("predates"));
        }
        let valid = evaluate_dates("2026-12-17,2026-09-01,2026-09-02");
        assert_eq!(valid.outcome, Outcome::Propose(Action::Downgrade));
    }

    #[test]
    fn review_only_requires_coverage_and_never_proposes_recovery() {
        let mut policy: Policy = toml::from_str(
            "licenses.pro = { inactive='review', bundled_activity=['files'] }\nsignal_days.files=120",
        )
        .unwrap();
        let input = b"email,license,assigned_on,protected,last_active,files\n\
            old@example.com,pro,2024-01-01,false,2025-01-01,2025-02-01\n\
            recent@example.com,pro,2024-01-01,false,2025-01-01,2025-12-25\n\
            missing@example.com,pro,2024-01-01,false,,2025-02-01\n\
            protected@example.com,pro,2024-01-01,true,2025-01-01,2025-02-01\n";
        for coverage in [None, Some(119), Some(120)] {
            policy.coverage_days = coverage;
            let rows = evaluate(&input[..], &policy, jiff::civil::date(2026, 1, 1)).unwrap();
            assert_eq!(rows[0].outcome, Outcome::Review);
            assert_eq!(
                rows[0].classification,
                if coverage == Some(120) {
                    Classification::Inactive
                } else {
                    Classification::InsufficientEvidence
                }
            );
            assert_eq!(rows[1].outcome, Outcome::Keep);
            assert_eq!(rows[2].classification, Classification::InsufficientEvidence);
            assert_eq!(rows[3].outcome, Outcome::Keep);
        }
    }

    #[test]
    fn reviewing_premium_use_does_not_offer_a_downgrade() {
        let mut policy: Policy = toml::from_str(
            "licenses.pro = { inactive='review', premium_activity='editor' }\nsignal_days.editor=120",
        )
        .unwrap();
        let input = b"email,license,assigned_on,protected,last_active,editor\n\
            lee@example.com,pro,2025-01-01,false,2025-12-30,2025-08-01\n\
            jo@example.com,pro,2025-01-01,false,2025-12-30,2025-10-01\n\
            kim@example.com,pro,2025-01-01,false,2025-12-30,\n";
        let day = jiff::civil::date(2026, 1, 1);
        for coverage in [None, Some(119), Some(120)] {
            policy.coverage_days = coverage;
            let rows = evaluate(&input[..], &policy, day).unwrap();
            assert_eq!(rows[0].outcome, Outcome::Review);
            assert_eq!(rows[0].target, None);
            assert_eq!(
                rows[0].classification,
                if coverage == Some(120) {
                    Classification::Underutilized
                } else {
                    Classification::InsufficientEvidence
                }
            );
            assert_eq!(rows[1].outcome, Outcome::Keep);
            assert_eq!(rows[2].classification, Classification::InsufficientEvidence);
        }
        let rule = policy.licenses.get_mut("pro").unwrap();
        rule.target = Some("free".into());
        assert!(policy.validate().is_err());
        let rule = policy.licenses.get_mut("pro").unwrap();
        rule.target = None;
        rule.inactive = Action::Unassign;
        assert!(policy.validate().is_err());
    }

    #[test]
    fn each_signal_has_its_own_boundary_and_only_relevant_gaps_block_a_tier() {
        let mut policy: Policy = toml::from_str(
            "signals=['login','meeting']\nsignal_days={login=30,meeting=120,editor=60,mail=180}\n\
             licenses.pro={inactive='downgrade',target='free',premium_activity='editor',bundled_activity=['mail']}\n\
             licenses.free.inactive='keep'\nlicenses.extra.inactive='remove_addon'",
        ).unwrap();
        let day = jiff::civil::date(2026, 7, 1);
        let ago = |age: i64| day.checked_sub(jiff::Span::new().days(age)).unwrap();
        let row = |id, tier, login, meeting, editor, mail| {
            format!(
                "u{id}@example.com,{tier},2025-01-01,false,{},{},{},{}\n",
                ago(login),
                ago(meeting),
                ago(editor),
                ago(mail)
            )
        };
        let csv = String::from("email,license,assigned_on,protected,login,meeting,editor,mail\n")
            + &row(1, "pro", 30, 120, 60, 180)
            + &row(2, "pro", 31, 119, 60, 180)
            + &row(3, "pro", 30, 120, 59, 180)
            + &row(4, "pro", 30, 120, 60, 179)
            + &row(5, "extra", 30, 120, 0, 0);
        let rows = evaluate(csv.as_bytes(), &policy, day).unwrap();
        assert_eq!(rows[0].classification, Classification::Inactive);
        assert_eq!(rows[1].classification, Classification::Underutilized);
        assert_eq!(rows[1].last_active, Some(ago(31)));
        assert_eq!(rows[1].observations[0].recent, Some(false));
        assert_eq!(rows[1].observations[1].recent, Some(true));
        assert_eq!(rows[4].observations.len(), 2);
        assert_eq!(rows[2].outcome, Outcome::Keep);
        assert_eq!(rows[3].outcome, Outcome::Keep);
        policy.coverage_days = Some(120);
        let rows = evaluate(csv.as_bytes(), &policy, day).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Review);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[4].outcome, Outcome::Propose(Action::RemoveAddon));
    }

    #[test]
    fn bundled_services_must_all_be_known_and_stale_before_downgrading() {
        let policy: Policy = toml::from_str(
            "licenses.pro = { inactive='downgrade', target='free', premium_activity='editor', bundled_activity=['drive','mail'] }\n\
             licenses.free.inactive='keep'",
        ).unwrap();
        let csv = "email,license,assigned_on,protected,last_active,editor,drive,mail\n\
            lee@example.com,pro,2024-01-01,false,2025-12-30,2025-01-01,2025-12-23,2025-01-01\n\
            sam@example.com,pro,2024-01-01,false,2025-01-01,2025-01-01,,2025-01-01\n\
            jo@example.com,pro,2024-01-01,false,2025-01-01,2025-01-01,2025-01-01,2026-01-02\n\
            ali@example.com,pro,2024-01-01,false,2025-12-30,2025-01-01,2025-01-01,2025-01-01\n";
        let rows = evaluate(csv.as_bytes(), &policy, jiff::civil::date(2026, 1, 1)).unwrap();
        assert_eq!(rows[0].outcome, Outcome::Keep);
        assert_eq!(rows[1].outcome, Outcome::Review);
        assert_eq!(rows[2].outcome, Outcome::Review);
        let invalid = rows[2]
            .observations
            .iter()
            .find(|s| s.column == "mail")
            .unwrap();
        assert_eq!(invalid.kind, SignalKind::Bundled);
        assert_eq!((invalid.last, invalid.recent), (None, None));
        assert_eq!(rows[3].outcome, Outcome::Propose(Action::Downgrade));
        assert_eq!(rows[3].classification, Classification::Underutilized);
    }

    #[test]
    fn reject_ambiguous_dependencies_and_reused_activity_columns() {
        for rules in [
            "signal_days.last_active=29",
            "signal_days.last_active=731",
            "signal_days.unmapped=90",
            "signal_days.email=120",
            "licenses.addon = {inactive='remove_addon', requires='missing'}",
            "licenses.base = {inactive='keep', requires='base'}",
            "licenses.base = {inactive='keep', requires='addon'}\nlicenses.addon = {inactive='keep', requires='base'}",
            "licenses.pro = {inactive='downgrade', target='extra'}\nlicenses.extra = {inactive='keep', requires='pro'}",
            "licenses.pro = {inactive='unassign', bundled_activity=['last_active']}",
            "licenses.pro = {inactive='unassign', bundled_activity=['mail','mail']}",
            "licenses.pro = {inactive='unassign', bundled_activity=['user_id']}",
        ] {
            let policy: Policy = toml::from_str(rules).unwrap();
            assert!(policy.validate().is_err(), "{rules}");
        }
    }

    #[test]
    fn conflicting_grants_and_short_retention_cannot_create_savings() {
        let mut policy: Policy = toml::from_str(
            r#"
            licenses.pro = { inactive = "downgrade", target = "basic" }
            licenses.team = { inactive = "downgrade", target = "basic" }
            licenses.basic = { inactive = "keep" }
            licenses.admin = { inactive = "remove_access" }
        "#,
        )
        .unwrap();
        let input = "email,license,protected,assigned_on,last_active\n\
            jo@example.com,pro,false,2024-01-01,2025-01-02\n\
            jo@example.com,team,false,2024-01-01,2025-01-02\n\
            jo@example.com,admin,false,2024-01-01,2025-01-02\n\
            lee@example.com,team,false,2024-01-01,1970-01-01\n\
            sam@example.com,team,false,2024-01-01,2025-01-02";
        let run =
            |p: &Policy| evaluate(input.as_bytes(), p, jiff::civil::date(2026, 1, 1)).unwrap();
        let rows = run(&policy);
        assert!(
            rows[..4]
                .iter()
                .all(|r| r.outcome == Outcome::Review && r.target.is_none())
        );
        assert_eq!(rows[4].outcome, Outcome::Propose(Action::Downgrade));
        policy.coverage_days = Some(30);
        assert!(run(&policy).iter().all(|r| r.outcome == Outcome::Review));
    }
}
