//! `seatwise.toml` configuration.
//!
//! A [`Config`] can only be created by parsing and validating TOML (or from
//! [`Config::default`]), so an invalid or unsafe configuration cannot exist.
//! Unknown keys are rejected: credentials never belong in this file, and a typo
//! must not silently fall back to a default.
//!
//! Approval of changes is always required. There is deliberately no setting to
//! turn it off.

mod entra;
mod okta;
mod provider;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::change::ChangeDirection;
use crate::directory::{Directory, label};
use crate::product::Product;
use crate::seat::Seat;
use crate::user::{InvalidEmail, UserEmail};

pub(crate) use entra::ObjectId;
pub use entra::{Entra, EntraGroups};
pub use okta::{Okta, OktaAuth, OktaGroups};
pub(crate) use okta::{valid_domain as valid_okta_domain, valid_okta_id};
pub use provider::{Connection, ProviderKind};

/// Conventional configuration file name.
pub const DEFAULT_FILE_NAME: &str = "seatwise.toml";
/// Configuration format version this release reads.
pub const CURRENT_VERSION: u32 = 1;
/// Default inactivity window per product, in days.
pub const DEFAULT_INACTIVITY_DAYS: u32 = 90;
/// Allowed inactivity window, in days.
pub const INACTIVITY_DAYS_MIN: u32 = 30;
/// Allowed inactivity window, in days.
pub const INACTIVITY_DAYS_MAX: u32 = 730;
/// Default grace period, in days.
pub const DEFAULT_GRACE_DAYS: u32 = 30;
/// Longest allowed grace period, in days.
pub const GRACE_DAYS_MAX: u32 = 365;
/// Default limit on changes applied in one run.
pub const DEFAULT_MAX_CHANGES_PER_RUN: u32 = 25;
/// Highest allowed limit on changes applied in one run.
pub const MAX_CHANGES_PER_RUN_LIMIT: u32 = 500;

/// How the organization manages Figma seats, and therefore how approved changes
/// would be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ManagementMode {
    /// Analyze and report only. Administrators make changes themselves.
    AuditOnly,
    /// Update seats through Figma's SCIM API, for people whose seats no
    /// identity provider controls.
    FigmaDirect,
    /// Change identity-provider group membership and let the existing SCIM sync
    /// update Figma.
    IdentityProvider,
    /// Route disjoint sets of Figma IDs to explicitly selected seat owners.
    Hybrid,
}

impl ManagementMode {
    /// The value used in `seatwise.toml`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ManagementMode::AuditOnly => "audit_only",
            ManagementMode::FigmaDirect => "figma_direct",
            ManagementMode::IdentityProvider => "identity_provider",
            ManagementMode::Hybrid => "hybrid",
        }
    }

    /// Whether this mode can ever apply changes.
    #[must_use]
    pub const fn can_apply_changes(self) -> bool {
        !matches!(self, ManagementMode::AuditOnly)
    }
}

impl fmt::Display for ManagementMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The organization's Figma plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FigmaPlan {
    /// Professional (also used by most higher-education teams).
    Professional,
    /// Organization.
    Organization,
    /// Enterprise.
    Enterprise,
    /// Figma for Government.
    Government,
    /// Figma for Education, K-12 (Enterprise-based).
    EducationK12,
}

impl FigmaPlan {
    /// The value used in `seatwise.toml`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            FigmaPlan::Professional => "professional",
            FigmaPlan::Organization => "organization",
            FigmaPlan::Enterprise => "enterprise",
            FigmaPlan::Government => "government",
            FigmaPlan::EducationK12 => "education_k12",
        }
    }

    /// Whether admins can download the People CSV. Figma documents it for the
    /// Organization and Enterprise plans; Professional does not have it.
    #[must_use]
    pub const fn has_people_csv_export(self) -> bool {
        !matches!(self, FigmaPlan::Professional)
    }

    /// Whether Figma supports managing seat types through SCIM on this plan.
    #[must_use]
    pub const fn supports_scim_seat_management(self) -> bool {
        matches!(
            self,
            FigmaPlan::Enterprise | FigmaPlan::Government | FigmaPlan::EducationK12
        )
    }
}

impl fmt::Display for FigmaPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Non-secret settings for a single Figma SCIM tenant.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FigmaDirect {
    tenant_id: String,
    allowed_user_ids: BTreeSet<String>,
}

impl FigmaDirect {
    /// The tenant from Figma's SAML settings, not a URL.
    #[must_use]
    pub fn tenant_id(&self) -> &str {
        &self.tenant_id
    }

    /// Figma user IDs whose seats an administrator confirmed are not IdP-managed.
    /// An empty set permits inventory and previews, but no changes.
    #[must_use]
    pub fn allowed_user_ids(&self) -> &BTreeSet<String> {
        &self.allowed_user_ids
    }
}

// IDs are opaque decimal strings, never URL fragments or floating-point values.
pub(crate) fn valid_figma_id(id: &str) -> bool {
    (1..=20).contains(&id.len())
        && !id.starts_with('0')
        && id.bytes().all(|byte| byte.is_ascii_digit())
}

/// How guests are treated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GuestHandling {
    /// Include guests in reports, but never apply changes to them.
    #[default]
    ReportOnly,
    /// Leave guests out of the audit entirely.
    Exclude,
    /// Treat guests like members.
    Include,
}

/// Safety limits for applying changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Safety {
    dry_run: bool,
    max_changes_per_run: u32,
}

impl Safety {
    /// Whether runs only show what would change. Defaults to `true`.
    #[must_use]
    pub const fn dry_run(self) -> bool {
        self.dry_run
    }

    /// Most changes a single run may apply; larger batches stop for review.
    #[must_use]
    pub const fn max_changes_per_run(self) -> u32 {
        self.max_changes_per_run
    }
}

/// Inactivity window per product, in days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct InactivityDays {
    design: u32,
    dev_mode: u32,
    figjam: u32,
    slides: u32,
    make: u32,
    sites: u32,
    buzz: u32,
    weave: u32,
}

impl InactivityDays {
    /// Days without activity after which `product` counts as unused.
    #[must_use]
    pub const fn for_product(self, product: Product) -> u32 {
        match product {
            Product::Design => self.design,
            Product::DevMode => self.dev_mode,
            Product::FigJam => self.figjam,
            Product::Slides => self.slides,
            Product::Make => self.make,
            Product::Sites => self.sites,
            Product::Buzz => self.buzz,
            Product::Weave => self.weave,
        }
    }
}

/// Audit policies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policies {
    new_hire_grace_days: u32,
    new_paid_seat_grace_days: u32,
    guest_handling: GuestHandling,
    protect_admins: bool,
    protected_users: Vec<UserEmail>,
    protected_groups: BTreeSet<String>,
    minimum_seat_by_department: BTreeMap<String, Seat>,
    apply_upgrades: bool,
    apply_downgrades: bool,
}

impl Policies {
    /// Days after `date_added` during which a person is not recommended for a
    /// change.
    #[must_use]
    pub const fn new_hire_grace_days(&self) -> u32 {
        self.new_hire_grace_days
    }

    /// Days after `paid_seat_date_assigned` during which a paid seat is not
    /// recommended for a change.
    #[must_use]
    pub const fn new_paid_seat_grace_days(&self) -> u32 {
        self.new_paid_seat_grace_days
    }

    /// How guests are treated.
    #[must_use]
    pub const fn guest_handling(&self) -> GuestHandling {
        self.guest_handling
    }

    /// Whether organization admins are never recommended for a change.
    #[must_use]
    pub const fn protect_admins(&self) -> bool {
        self.protect_admins
    }

    /// People who are never recommended for a change.
    #[must_use]
    pub fn protected_users(&self) -> &[UserEmail] {
        &self.protected_users
    }

    /// Whether `user` is listed in `protected_users`.
    #[must_use]
    pub fn is_protected(&self, user: &UserEmail) -> bool {
        self.protected_users.contains(user)
    }

    /// Normalized directory groups whose members keep their current seats.
    pub fn protected_groups(&self) -> &BTreeSet<String> {
        &self.protected_groups
    }

    /// Seat floors keyed by normalized department name.
    pub fn minimum_seat_by_department(&self) -> &BTreeMap<String, Seat> {
        &self.minimum_seat_by_department
    }

    /// Whether approved changes in `direction` may be applied at all. Both are
    /// off by default, so a new configuration can only report.
    #[must_use]
    pub const fn may_apply(&self, direction: ChangeDirection) -> bool {
        match direction {
            ChangeDirection::Upgrade => self.apply_upgrades,
            ChangeDirection::Downgrade => self.apply_downgrades,
        }
    }
}

/// Contract terms for estimating the effect of proposed changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingModel {
    /// Unassigned licenses can be reused, not refunded.
    Prepaid,
    /// The next full month is billed on actual assignments.
    PerAssignment,
}

/// All three paid tiers must be explicit: an omitted price or quantity isn't zero.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct PaidTiers {
    full: u32,
    dev: u32,
    collab: u32,
}

impl PaidTiers {
    fn get(&self, seat: Seat) -> Option<u32> {
        match seat {
            Seat::Full => Some(self.full),
            Seat::Dev => Some(self.dev),
            Seat::Collab => Some(self.collab),
            Seat::View => None,
        }
    }
}

/// Optional organization-wide contract inputs. Never inferred from a Figma plan.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Billing {
    model: BillingModel,
    currency: String,
    monthly_price_cents: PaidTiers,
    purchased: Option<PaidTiers>,
}

impl Billing {
    /// When fewer assignments can affect a bill.
    #[must_use]
    pub const fn model(&self) -> BillingModel {
        self.model
    }

    /// Three-letter currency code for all prices.
    #[must_use]
    pub fn currency(&self) -> &str {
        &self.currency
    }

    /// Monthly equivalent in hundredths of the configured currency. View is free.
    #[must_use]
    pub fn monthly_price_cents(&self, seat: Seat) -> u32 {
        self.monthly_price_cents.get(seat).unwrap_or(0)
    }

    /// Committed quantity for a prepaid tier. View has no purchased capacity.
    #[must_use]
    pub fn purchased(&self, seat: Seat) -> Option<u32> {
        self.purchased.as_ref()?.get(seat)
    }
}

/// A validated Seatwise configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub(crate) directory: Directory,
    pub(crate) profile_directory_sha256: Option<[u8; 32]>,
    pub(crate) webhook_url: Option<String>,
    pub(crate) activity_org_id: Option<String>,
    pub(crate) activity: Option<crate::directory::FileActivity>,
    pub(crate) ownership: BTreeMap<String, String>,
    mode: ManagementMode,
    figma_plan: Option<FigmaPlan>,
    figma_direct: Option<FigmaDirect>,
    okta: Option<Okta>,
    entra: Option<Entra>,
    providers: BTreeMap<ProviderKind, Connection>,
    safety: Safety,
    inactivity_days: InactivityDays,
    policies: Policies,
    billing: Option<Billing>,
}

impl Config {
    /// The unique owner of an explicitly assigned Figma ID in hybrid mode.
    /// Unassigned IDs remain report-only.
    pub fn owner_for(&self, figma_id: &str) -> Option<&str> {
        self.ownership.get(figma_id).map(String::as_str)
    }

    pub(crate) fn routes_to(&self, provider: &str, id: &str) -> bool {
        self.mode != ManagementMode::Hybrid || self.owner_for(id) == Some(provider)
    }

    /// Parses and validates `seatwise.toml` content.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Parse`] for malformed TOML, unknown keys or wrong
    /// value types, and [`ConfigError::Invalid`] listing every rule the values
    /// break.
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let raw: RawConfig = toml::from_str(text)?;
        validate(raw).map_err(ConfigError::Invalid)
    }

    /// Reads, parses and validates a regular UTF-8 configuration file up to 1 MiB.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Read`] if the file cannot be read, otherwise the
    /// errors of [`Config::from_toml_str`].
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let text = crate::artifact::read_settings(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml_str(&text)
    }

    /// How seats are managed.
    #[must_use]
    pub const fn mode(&self) -> ManagementMode {
        self.mode
    }

    /// The organization's Figma plan, if configured.
    #[must_use]
    pub const fn figma_plan(&self) -> Option<FigmaPlan> {
        self.figma_plan
    }

    /// Optional tenant settings. Local audits do not require or use them.
    #[must_use]
    pub const fn figma_direct(&self) -> Option<&FigmaDirect> {
        self.figma_direct.as_ref()
    }

    /// Optional Okta assignment settings. Local audits do not use them.
    #[must_use]
    pub const fn okta(&self) -> Option<&Okta> {
        self.okta.as_ref()
    }

    /// Optional Microsoft Entra ID settings. Local audits do not use them.
    #[must_use]
    pub const fn entra(&self) -> Option<&Entra> {
        self.entra.as_ref()
    }

    /// Read-only directory connectors. Local audits never contact them.
    pub fn providers(&self) -> &BTreeMap<ProviderKind, Connection> {
        &self.providers
    }

    /// Safety limits.
    #[must_use]
    pub const fn safety(&self) -> Safety {
        self.safety
    }

    /// Inactivity windows.
    #[must_use]
    pub const fn inactivity_days(&self) -> InactivityDays {
        self.inactivity_days
    }

    /// Audit policies.
    #[must_use]
    pub const fn policies(&self) -> &Policies {
        &self.policies
    }

    /// Contract terms for reports, if supplied. These never affect recommendations.
    #[must_use]
    pub const fn billing(&self) -> Option<&Billing> {
        self.billing.as_ref()
    }
}

impl Default for Config {
    fn default() -> Self {
        validate(RawConfig::default()).expect("built-in defaults are valid")
    }
}

/// Errors from loading a configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The file could not be read.
    #[error("could not read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The TOML is malformed, has unknown keys, or has values of the wrong type.
    #[error("could not parse configuration: {0}")]
    Parse(#[from] toml::de::Error),
    /// Values break one or more rules.
    #[error("invalid configuration:{}", bullet_list(.0))]
    Invalid(Vec<ConfigIssue>),
}

fn bullet_list(issues: &[ConfigIssue]) -> String {
    issues
        .iter()
        .map(|issue| format!("\n  - {issue}"))
        .collect()
}

/// A rule a configuration value breaks.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigIssue {
    /// `version` is not one this release understands.
    #[error("version = {found} is not supported; this release reads version {CURRENT_VERSION}")]
    UnsupportedVersion {
        /// The version in the file.
        found: u32,
    },
    /// Hybrid routing cannot choose one owner safely.
    #[error(
        "hybrid requires one Figma tenant, configured owners and disjoint Figma IDs in [ownership] and figma_direct.allowed_user_ids"
    )]
    InvalidOwnership,
    /// A number is outside its allowed range.
    #[error("{key} = {value} is outside the allowed range {min}..={max}")]
    OutOfRange {
        /// The setting.
        key: String,
        /// The configured value.
        value: u32,
        /// Smallest allowed value.
        min: u32,
        /// Largest allowed value.
        max: u32,
    },
    /// `dry_run = false` in a mode that never changes anything.
    #[error("safety.dry_run = false has no effect in audit_only mode, which never changes seats")]
    DryRunOffInAuditOnly,
    /// The plan has no People CSV export.
    #[error(
        "figma_plan = \"{0}\" has no People CSV export, which Seatwise needs; Figma offers it on Organization and Enterprise plans"
    )]
    NoPeopleCsvExport(FigmaPlan),
    /// A mode that applies changes needs to know the plan.
    #[error(
        "mode = \"{0}\" requires figma_plan, so Seatwise can check that your plan supports SCIM seat management"
    )]
    PlanRequired(ManagementMode),
    /// The plan does not support SCIM seat management.
    #[error(
        "mode = \"{mode}\" needs SCIM seat management, which Figma offers on Enterprise, Government and Education (K-12) plans, not \"{plan}\""
    )]
    NoScimSeatManagement {
        /// The configured mode.
        mode: ManagementMode,
        /// The configured plan.
        plan: FigmaPlan,
    },
    /// The tenant cannot be used as a Figma SCIM path segment.
    #[error("figma_direct.tenant_id must be a positive decimal ID (1-20 digits, no leading zero)")]
    InvalidTenantId,
    /// Activity Logs require a separate Enterprise organization identifier.
    #[error(
        "activity_org_id requires a positive decimal Figma organization ID and figma_plan = \"enterprise\""
    )]
    InvalidActivityOrg,
    /// An aggregate notification endpoint must not include credentials.
    #[error(
        "webhook_url must use https://, a lowercase DNS name and a simple non-secret path; no credentials, query or fragment"
    )]
    InvalidWebhook,
    /// The ownership allowlist contains invalid or repeated IDs.
    #[error(
        "figma_direct.allowed_user_ids must contain unique positive decimal IDs (1-20 digits, no leading zeros)"
    )]
    InvalidAllowedUserIds,
    /// Two providers would claim seat ownership in the same policy.
    #[error("configure only one seat owner outside hybrid mode; [ownership] requires hybrid mode")]
    ConflictingProviders,
    /// Invalid non-secret Okta connection or assignment settings.
    #[error("okta.{0}")]
    InvalidOkta(&'static str),
    /// Invalid non-secret Microsoft Entra ID connection or assignment settings.
    #[error("entra.{0}")]
    InvalidEntra(&'static str),
    /// Invalid directory scope, host or immutable assignment IDs.
    #[error("providers.{name}: {1}", name = .0.as_str())]
    InvalidProvider(ProviderKind, &'static str),
    /// An entry in `protected_users` is not an email address.
    #[error("policies.protected_users: {0}")]
    InvalidProtectedUser(InvalidEmail),
    /// An entry in `protected_users` appears more than once.
    #[error("policies.protected_users lists {0} more than once")]
    DuplicateProtectedUser(UserEmail),
    /// Organization policy keys must be distinct after normalization.
    #[error("invalid or duplicate group or department in [policies]")]
    InvalidOrganizationPolicy,
    /// The billing currency is not a three-letter code.
    #[error("billing.currency must be three uppercase letters, for example USD")]
    InvalidCurrency,
    /// A prepaid contract needs a commitment for every paid seat type.
    #[error("prepaid billing requires billing.purchased quantities for full, dev and collab")]
    MissingPurchased,
    /// Per-assignment contracts don't have prepaid capacity.
    #[error("remove billing.purchased for per_assignment billing")]
    UnexpectedPurchased,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    version: Option<u32>,
    webhook_url: Option<String>,
    activity_org_id: Option<String>,
    #[serde(default)]
    mode: RawMode,
    figma_plan: Option<FigmaPlan>,
    figma_direct: Option<RawFigmaDirect>,
    ownership: Option<BTreeMap<String, Vec<String>>>,
    okta: Option<Okta>,
    entra: Option<Entra>,
    #[serde(default)]
    providers: BTreeMap<ProviderKind, Connection>,
    #[serde(default)]
    safety: RawSafety,
    #[serde(default)]
    inactivity_days: RawInactivityDays,
    #[serde(default)]
    policies: RawPolicies,
    billing: Option<Billing>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFigmaDirect {
    tenant_id: String,
    #[serde(default)]
    allowed_user_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawMode {
    #[default]
    AuditOnly,
    FigmaDirect,
    IdentityProvider,
    Hybrid,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawSafety {
    dry_run: bool,
    max_changes_per_run: u32,
}

impl Default for RawSafety {
    fn default() -> Self {
        Self {
            dry_run: true,
            max_changes_per_run: DEFAULT_MAX_CHANGES_PER_RUN,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawInactivityDays {
    design: u32,
    dev_mode: u32,
    figjam: u32,
    slides: u32,
    make: u32,
    sites: u32,
    buzz: u32,
    weave: u32,
}

impl Default for RawInactivityDays {
    fn default() -> Self {
        Self {
            design: DEFAULT_INACTIVITY_DAYS,
            dev_mode: DEFAULT_INACTIVITY_DAYS,
            figjam: DEFAULT_INACTIVITY_DAYS,
            slides: DEFAULT_INACTIVITY_DAYS,
            make: DEFAULT_INACTIVITY_DAYS,
            sites: DEFAULT_INACTIVITY_DAYS,
            buzz: DEFAULT_INACTIVITY_DAYS,
            weave: DEFAULT_INACTIVITY_DAYS,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RawPolicies {
    new_hire_grace_days: u32,
    new_paid_seat_grace_days: u32,
    guest_handling: GuestHandling,
    protect_admins: bool,
    protected_users: Vec<String>,
    protected_groups: Vec<String>,
    minimum_seat_by_department: BTreeMap<String, Seat>,
    apply_upgrades: bool,
    apply_downgrades: bool,
}

impl Default for RawPolicies {
    fn default() -> Self {
        Self {
            new_hire_grace_days: DEFAULT_GRACE_DAYS,
            new_paid_seat_grace_days: DEFAULT_GRACE_DAYS,
            guest_handling: GuestHandling::default(),
            protect_admins: true,
            protected_users: Vec::new(),
            protected_groups: Vec::new(),
            minimum_seat_by_department: BTreeMap::new(),
            apply_upgrades: false,
            apply_downgrades: false,
        }
    }
}

fn check_range(issues: &mut Vec<ConfigIssue>, key: String, value: u32, min: u32, max: u32) {
    if !(min..=max).contains(&value) {
        issues.push(ConfigIssue::OutOfRange {
            key,
            value,
            min,
            max,
        });
    }
}

pub(crate) fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_lowercase()))
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn valid_webhook(url: &str) -> bool {
    url.len() <= 200
        && url
            .strip_prefix("https://")
            .and_then(|s| s.split_once('/'))
            .is_some_and(|(host, path)| {
                valid_host(host)
                    && path.split('/').all(|p| {
                        !p.is_empty()
                            && p.bytes().all(|b| {
                                b.is_ascii_lowercase()
                                    || b.is_ascii_digit()
                                    || matches!(b, b'-' | b'_')
                            })
                    })
            })
}

fn validate(raw: RawConfig) -> Result<Config, Vec<ConfigIssue>> {
    let mut issues = Vec::new();

    if let Some(found) = raw.version.filter(|v| *v != CURRENT_VERSION) {
        issues.push(ConfigIssue::UnsupportedVersion { found });
    }

    let mode = match raw.mode {
        RawMode::AuditOnly => ManagementMode::AuditOnly,
        RawMode::FigmaDirect => ManagementMode::FigmaDirect,
        RawMode::IdentityProvider => ManagementMode::IdentityProvider,
        RawMode::Hybrid => ManagementMode::Hybrid,
    };

    if let Some(plan) = raw.figma_plan.filter(|plan| !plan.has_people_csv_export()) {
        issues.push(ConfigIssue::NoPeopleCsvExport(plan));
    }
    if raw
        .webhook_url
        .as_ref()
        .is_some_and(|url| !valid_webhook(url))
    {
        issues.push(ConfigIssue::InvalidWebhook);
    }
    if raw
        .activity_org_id
        .as_ref()
        .is_some_and(|id| !valid_figma_id(id) || raw.figma_plan != Some(FigmaPlan::Enterprise))
    {
        issues.push(ConfigIssue::InvalidActivityOrg);
    }
    if mode.can_apply_changes() {
        match raw.figma_plan {
            None => issues.push(ConfigIssue::PlanRequired(mode)),
            Some(plan) if !plan.supports_scim_seat_management() => {
                issues.push(ConfigIssue::NoScimSeatManagement { mode, plan });
            }
            Some(_) => {}
        }
    }

    let figma_direct = raw.figma_direct.map(|direct| {
        if !valid_figma_id(&direct.tenant_id) {
            issues.push(ConfigIssue::InvalidTenantId);
        }
        let count = direct.allowed_user_ids.len();
        let allowed_user_ids: BTreeSet<_> = direct.allowed_user_ids.into_iter().collect();
        if allowed_user_ids.len() != count || !allowed_user_ids.iter().all(|id| valid_figma_id(id))
        {
            issues.push(ConfigIssue::InvalidAllowedUserIds);
        }
        FigmaDirect {
            tenant_id: direct.tenant_id,
            allowed_user_ids,
        }
    });

    let mut tenants = BTreeMap::new();
    if let Some(okta) = &raw.okta {
        tenants.insert("okta", okta.figma_tenant_id());
    }
    if let Some(entra) = &raw.entra {
        tenants.insert("entra", entra.figma_tenant_id());
    }
    for (&kind, settings) in &raw.providers {
        tenants.insert(kind.as_str(), settings.figma_tenant_id());
        settings.validate(kind, &mut issues);
    }
    let mut ownership = BTreeMap::new();
    if mode == ManagementMode::Hybrid {
        let routes = raw.ownership.unwrap_or_default();
        let mut valid = tenants
            .keys()
            .copied()
            .eq(routes.keys().map(String::as_str));
        if let Some(direct) = &figma_direct {
            tenants.insert("figma_direct", direct.tenant_id());
            for id in direct.allowed_user_ids() {
                ownership.insert(id.clone(), "figma_direct".to_owned());
            }
        }
        for (provider, ids) in routes {
            for id in ids {
                valid &= valid_figma_id(&id) && ownership.insert(id, provider.clone()).is_none();
            }
        }
        if !valid || tenants.values().collect::<BTreeSet<_>>().len() != 1 {
            issues.push(ConfigIssue::InvalidOwnership);
        }
    } else if raw.ownership.is_some() || tenants.len() + usize::from(figma_direct.is_some()) > 1 {
        issues.push(ConfigIssue::ConflictingProviders);
    }
    if let Some(okta) = &raw.okta {
        okta.validate(&mut issues);
    }
    if let Some(entra) = &raw.entra {
        entra.validate(&mut issues);
    }

    if mode == ManagementMode::AuditOnly && !raw.safety.dry_run {
        issues.push(ConfigIssue::DryRunOffInAuditOnly);
    }
    check_range(
        &mut issues,
        "safety.max_changes_per_run".into(),
        raw.safety.max_changes_per_run,
        1,
        MAX_CHANGES_PER_RUN_LIMIT,
    );

    let inactivity_days = InactivityDays {
        design: raw.inactivity_days.design,
        dev_mode: raw.inactivity_days.dev_mode,
        figjam: raw.inactivity_days.figjam,
        slides: raw.inactivity_days.slides,
        make: raw.inactivity_days.make,
        sites: raw.inactivity_days.sites,
        buzz: raw.inactivity_days.buzz,
        weave: raw.inactivity_days.weave,
    };
    for product in Product::ALL {
        check_range(
            &mut issues,
            format!("inactivity_days.{}", product.config_key()),
            inactivity_days.for_product(product),
            INACTIVITY_DAYS_MIN,
            INACTIVITY_DAYS_MAX,
        );
    }

    let policies = raw.policies;
    for (key, value) in [
        ("policies.new_hire_grace_days", policies.new_hire_grace_days),
        (
            "policies.new_paid_seat_grace_days",
            policies.new_paid_seat_grace_days,
        ),
    ] {
        check_range(&mut issues, key.into(), value, 0, GRACE_DAYS_MAX);
    }

    let mut protected_users = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in &policies.protected_users {
        match UserEmail::parse(entry) {
            Ok(email) if !seen.insert(email.clone()) => {
                issues.push(ConfigIssue::DuplicateProtectedUser(email));
            }
            Ok(email) => protected_users.push(email),
            Err(err) => issues.push(ConfigIssue::InvalidProtectedUser(err)),
        }
    }

    let mut protected_groups = BTreeSet::new();
    let mut minimum_seat_by_department = BTreeMap::new();
    for group in &policies.protected_groups {
        if !label(group).is_some_and(|key| protected_groups.insert(key)) {
            issues.push(ConfigIssue::InvalidOrganizationPolicy);
        }
    }
    for (department, seat) in policies.minimum_seat_by_department {
        if !label(&department)
            .is_some_and(|key| minimum_seat_by_department.insert(key, seat).is_none())
        {
            issues.push(ConfigIssue::InvalidOrganizationPolicy);
        }
    }

    if let Some(billing) = &raw.billing {
        if billing.currency.len() != 3 || !billing.currency.bytes().all(|b| b.is_ascii_uppercase())
        {
            issues.push(ConfigIssue::InvalidCurrency);
        }
        match (billing.model, &billing.purchased) {
            (BillingModel::Prepaid, None) => issues.push(ConfigIssue::MissingPurchased),
            (BillingModel::PerAssignment, Some(_)) => issues.push(ConfigIssue::UnexpectedPurchased),
            _ => {}
        }
    }

    if issues.is_empty() {
        Ok(Config {
            directory: Directory::default(),
            profile_directory_sha256: None,
            webhook_url: raw.webhook_url,
            activity_org_id: raw.activity_org_id,
            activity: None,
            ownership,
            mode,
            figma_plan: raw.figma_plan,
            figma_direct,
            okta: raw.okta,
            entra: raw.entra,
            providers: raw.providers,
            safety: Safety {
                dry_run: raw.safety.dry_run,
                max_changes_per_run: raw.safety.max_changes_per_run,
            },
            inactivity_days,
            billing: raw.billing,
            policies: Policies {
                new_hire_grace_days: policies.new_hire_grace_days,
                new_paid_seat_grace_days: policies.new_paid_seat_grace_days,
                guest_handling: policies.guest_handling,
                protect_admins: policies.protect_admins,
                protected_users,
                protected_groups,
                minimum_seat_by_department,
                apply_upgrades: policies.apply_upgrades,
                apply_downgrades: policies.apply_downgrades,
            },
        })
    } else {
        Err(issues)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issues(text: &str) -> Vec<ConfigIssue> {
        match Config::from_toml_str(text) {
            Err(ConfigError::Invalid(issues)) => issues,
            other => panic!("expected validation issues, got {other:?}"),
        }
    }

    fn parse_error(text: &str) -> String {
        match Config::from_toml_str(text) {
            Err(ConfigError::Parse(err)) => err.to_string(),
            other => panic!("expected a parse error, got {other:?}"),
        }
    }

    #[test]
    fn empty_file_uses_safe_defaults() {
        let config = Config::from_toml_str("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.mode(), ManagementMode::AuditOnly);
        assert_eq!(config.figma_plan(), None);
        assert!(config.billing().is_none());
        assert!(config.safety().dry_run());
        assert_eq!(config.safety().max_changes_per_run(), 25);
        for product in Product::ALL {
            assert_eq!(config.inactivity_days().for_product(product), 90);
        }
        let policies = config.policies();
        assert_eq!(policies.new_hire_grace_days(), 30);
        assert_eq!(policies.new_paid_seat_grace_days(), 30);
        assert_eq!(policies.guest_handling(), GuestHandling::ReportOnly);
        assert!(policies.protect_admins());
        assert!(policies.protected_users().is_empty());
        assert!(!policies.may_apply(ChangeDirection::Upgrade));
        assert!(!policies.may_apply(ChangeDirection::Downgrade));
    }

    #[test]
    fn billing_requires_explicit_and_consistent_contract_terms() {
        let assignment = r#"
            [billing]
            model = "per_assignment"
            currency = "USD"
            monthly_price_cents = { full = 2450, dev = 1000, collab = 0 }
        "#;
        let prepaid = assignment.replace("per_assignment", "prepaid");
        let counts = "purchased = { full = 0, dev = 2, collab = 1 }";
        assert_eq!(issues(&prepaid), [ConfigIssue::MissingPurchased]);
        assert_eq!(
            issues(&format!("{assignment}{counts}")),
            [ConfigIssue::UnexpectedPurchased]
        );
        assert_eq!(
            issues(&assignment.replace("USD", "us")),
            [ConfigIssue::InvalidCurrency]
        );
        for bad in [
            "",
            ", view = 1",
            ", collab = -1",
            ", collab = 1.50",
            ", collab = 0, extra = 5",
        ] {
            parse_error(&assignment.replace(", collab = 0", bad));
        }
        parse_error(&format!("{prepaid}purchased = {{ full = 1, dev = 2 }}"));
        let config = Config::from_toml_str(&format!("{prepaid}{counts}")).unwrap();
        let billing = config.billing().unwrap();
        assert_eq!(billing.purchased(Seat::Full), Some(0));
        assert_eq!(billing.purchased(Seat::View), None);
    }

    #[test]
    fn parses_a_figma_direct_configuration() {
        let config = Config::from_toml_str(
            r#"
            version = 1
            mode = "figma_direct"
            figma_plan = "enterprise"

            [safety]
            dry_run = false
            max_changes_per_run = 10

            [inactivity_days]
            dev_mode = 60

            [policies]
            guest_handling = "exclude"
            protected_users = ["Ada@Example.com"]
            apply_downgrades = true
            "#,
        )
        .unwrap();
        assert_eq!(config.mode(), ManagementMode::FigmaDirect);
        assert_eq!(config.figma_plan(), Some(FigmaPlan::Enterprise));
        assert!(!config.safety().dry_run());
        assert_eq!(config.safety().max_changes_per_run(), 10);
        assert_eq!(config.inactivity_days().for_product(Product::DevMode), 60);
        assert_eq!(config.inactivity_days().for_product(Product::Design), 90);
        let policies = config.policies();
        assert_eq!(policies.guest_handling(), GuestHandling::Exclude);
        assert!(policies.is_protected(&UserEmail::parse("ada@example.com").unwrap()));
        assert!(policies.may_apply(ChangeDirection::Downgrade));
        assert!(!policies.may_apply(ChangeDirection::Upgrade));
        assert!(config.figma_direct().is_none());
    }

    #[test]
    fn direct_ownership_defaults_to_no_one_and_requires_unambiguous_ids() {
        let settings = "mode = 'figma_direct'\nfigma_plan = 'enterprise'\n[figma_direct]\n";
        let tenant = format!("{settings}tenant_id = '123'\n");
        let config = Config::from_toml_str(&tenant).unwrap();
        assert!(config.figma_direct().unwrap().allowed_user_ids().is_empty());
        for id in [
            "",
            "0",
            "012",
            "12/Users",
            "1?x",
            "../1",
            " 1",
            "\u{0661}",
            "123456789012345678901",
        ] {
            assert_eq!(
                issues(&format!("{settings}tenant_id = '{id}'")),
                [ConfigIssue::InvalidTenantId]
            );
            assert_eq!(
                issues(&format!("{tenant}allowed_user_ids = ['{id}']")),
                [ConfigIssue::InvalidAllowedUserIds]
            );
        }
        assert_eq!(
            issues(&format!("{tenant}allowed_user_ids = ['42', '42']")),
            [ConfigIssue::InvalidAllowedUserIds]
        );
        for field in [
            "token = 'example'",
            "base_url = 'https://example.com'",
            "allowed_user_ids = [42]",
        ] {
            parse_error(&format!("{tenant}{field}"));
        }
    }

    #[test]
    fn rejects_unknown_keys_including_secrets() {
        assert!(parse_error(r#"api_token = "not-a-real-token""#).contains("api_token"));
        assert!(parse_error("[safety]\nmax_changes = 5").contains("max_changes"));
        assert!(parse_error("[inactivity_days]\nphotoshop = 90").contains("photoshop"));
    }

    #[test]
    fn approval_cannot_be_turned_off() {
        assert!(parse_error("[policies]\nrequire_approval = false").contains("require_approval"));
        assert!(parse_error("require_approval = false").contains("require_approval"));
    }

    #[test]
    fn rejects_wrong_value_types() {
        parse_error("[safety]\nmax_changes_per_run = -1");
        parse_error(
            r#"[safety]
dry_run = "no""#,
        );
        parse_error(r#"mode = "delete_users""#);
        parse_error(r#"figma_plan = "starter""#);
    }

    #[test]
    fn hybrid_routes_disjoint_native_ids_and_rejects_ambiguous_owners() {
        let text = r#"mode = "hybrid"
            figma_plan = "enterprise"
            [figma_direct]
            tenant_id = "123"
            allowed_user_ids = ["42"]
            [okta]
            domain = "example.okta.com"
            app_id = "0oaExample"
            figma_tenant_id = "123"
            [ownership]
            okta = ["43"]
        "#;
        let config = Config::from_toml_str(text).unwrap();
        assert_eq!(config.owner_for("42"), Some("figma_direct"));
        assert!(config.routes_to("okta", "43"));
        assert!(!config.routes_to("figma_direct", "43"));
        assert!(!config.routes_to("okta", "44"));
        for bad in [
            text.replace("43", "42"),
            text.replace("43", "043"),
            text.replace("okta =", "entra ="),
            text.replace("figma_tenant_id = \"123\"", "figma_tenant_id = \"456\""),
            text.replace("hybrid", "identity_provider"),
            text.replace("okta = [\"43\"]", ""),
        ] {
            assert!(Config::from_toml_str(&bad).is_err());
        }
    }

    #[test]
    fn rejects_unsupported_versions() {
        assert_eq!(
            issues("version = 2"),
            [ConfigIssue::UnsupportedVersion { found: 2 }]
        );
    }

    #[test]
    fn reports_every_out_of_range_value() {
        let found = issues(
            r#"
            [safety]
            max_changes_per_run = 0
            [inactivity_days]
            design = 7
            weave = 731
            [policies]
            new_hire_grace_days = 366
            "#,
        );
        let keys: Vec<_> = found
            .iter()
            .map(|issue| match issue {
                ConfigIssue::OutOfRange { key, .. } => key.as_str(),
                other => panic!("unexpected issue {other:?}"),
            })
            .collect();
        assert_eq!(
            keys,
            [
                "safety.max_changes_per_run",
                "inactivity_days.design",
                "inactivity_days.weave",
                "policies.new_hire_grace_days",
            ]
        );
        assert!(!issues("[safety]\nmax_changes_per_run = 501").is_empty());
    }

    #[test]
    fn dry_run_cannot_be_disabled_in_audit_only_mode() {
        assert_eq!(
            issues("[safety]\ndry_run = false"),
            [ConfigIssue::DryRunOffInAuditOnly]
        );
    }

    #[test]
    fn enforces_plan_capabilities() {
        assert_eq!(
            issues(r#"figma_plan = "professional""#),
            [ConfigIssue::NoPeopleCsvExport(FigmaPlan::Professional)]
        );
        assert_eq!(
            issues(r#"mode = "figma_direct""#),
            [ConfigIssue::PlanRequired(ManagementMode::FigmaDirect)]
        );
        assert_eq!(
            issues("mode = \"identity_provider\"\nfigma_plan = \"organization\""),
            [ConfigIssue::NoScimSeatManagement {
                mode: ManagementMode::IdentityProvider,
                plan: FigmaPlan::Organization,
            }]
        );
        for plan in ["enterprise", "government", "education_k12"] {
            let text = format!("mode = \"identity_provider\"\nfigma_plan = \"{plan}\"");
            assert!(
                Config::from_toml_str(&text).is_ok(),
                "{plan} supports SCIM seats"
            );
        }
        assert!(Config::from_toml_str(r#"figma_plan = "organization""#).is_ok());
    }

    #[test]
    fn validates_protected_users() {
        let found = issues(
            r#"
            [policies]
            protected_users = ["ada@example.com", "not-an-email", "ADA@example.com"]
            "#,
        );
        assert_eq!(found.len(), 2);
        assert!(matches!(found[0], ConfigIssue::InvalidProtectedUser(_)));
        assert_eq!(
            found[1],
            ConfigIssue::DuplicateProtectedUser(UserEmail::parse("ada@example.com").unwrap())
        );
    }

    #[test]
    fn invalid_configuration_lists_every_issue() {
        let err = Config::from_toml_str("mode = \"hybrid\"\nversion = 3").unwrap_err();
        let message = err.to_string();
        assert!(message.contains("version = 3"), "{message}");
        assert!(message.contains("hybrid"), "{message}");
    }
}
