//! Offline interchange for external activity collectors. No plugin code or credentials
//! are loaded. Callers establish source trust and supply the actual UTC evidence date.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use csv::StringRecord;
use jiff::civil::Date;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::evidence::{self, Finding, Policy};
use super::grants::{Grants, valid_user_id};
use super::{ActivityHistory, find, valid_key};
use crate::{UserEmail, hex_digest};

mod exchange;
pub use exchange::{Exchange, ExchangeSummary, Field, Request, RequestSummary};

/// Version of the offline collector CSV, independent of the application catalog.
pub const FORMAT: &str = "signals-v1";
/// Activity report carrying the SHA-256 of the exact collection specification.
pub const BOUND_FORMAT: &str = "signals-v2";
/// Comparison only: an unbound reference and a separately collected bound candidate.
pub const UPGRADE: &str = "signals-v1-to-v2";
pub(super) const SPEC_COLUMN: &str = "spec_sha256";
pub(crate) const PIN_REQUIRED: &str =
    "this policy requires signals-v2 with the reviewed collector specification";

const FIELDS: [&str; 9] = [
    "format",
    "application",
    "workspace",
    "account",
    "as_of",
    "period",
    "user_id",
    "email",
    "license",
];
pub(super) const MARKERS: [&str; 5] = [
    "seatwise_collector",
    "seatwise_app",
    "seatwise_workspace",
    "seatwise_as_of",
    "seatwise_period",
];

type Result<T> = std::result::Result<T, &'static str>;

/// External activity CSV layout. This describes the protocol, not whether a
/// particular subscription accepts it. Use [`Scope::sources`] for that.
#[derive(Debug, Serialize)]
pub struct Format {
    /// Value of the `format` column on every row.
    pub format: &'static str,
    /// Exact ordered prefix before the profile-specific activity columns.
    pub fixed_columns: Vec<&'static str>,
    /// Private mapping required for bound reports, absent for legacy files.
    pub specification: Option<Specification>,
    /// Whether the importer rejects dates for other tiers' activity columns.
    pub enforces_tier_blanks: bool,
}

/// Mapping document referenced by each assignment in a bound collector CSV.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Specification {
    /// JSON document discriminator.
    pub kind: &'static str,
    /// Document schema version, independent of the CSV and application catalog.
    pub version: u8,
    /// Column containing lowercase SHA-256 of the original exported JSON bytes.
    pub sha256_column: &'static str,
}

const SPEC: Specification = Specification {
    kind: "collector_spec",
    version: 1,
    sha256_column: SPEC_COLUMN,
};

/// Supported external file formats without reading a profile or roster.
/// [`UPGRADE`] compares two files and is not a report format.
pub fn formats() -> [Format; 2] {
    [(FORMAT, None), (BOUND_FORMAT, Some(SPEC))].map(|(format, specification)| Format {
        format,
        fixed_columns: columns(&[], specification.is_some()),
        specification,
        enforces_tier_blanks: specification.is_some(),
    })
}

/// The `collector_formats` v1 document printed by `app collector-formats --json`.
/// This describes the interchange, not a subscription's eligible sources or full header.
pub fn formats_json() -> serde_json::Value {
    json!({
        "kind": "collector_formats", "version": 1, "formats": formats(),
        "assignment_key": ["user_id", "license"],
        "period": "continuous_days_through_as_of",
        "activity_order": ["ordinary_in_policy_order", "distinct_premium_and_bundled_sorted"],
        "utc_date": "YYYY-MM-DD", "unknown_date": "",
    })
}

pub(super) fn columns<'a>(signals: &[&'a str], bound: bool) -> Vec<&'a str> {
    FIELDS
        .into_iter()
        .chain(bound.then_some(SPEC_COLUMN))
        .chain(signals.iter().copied())
        .collect()
}

pub(crate) fn activity_columns(policy: &Policy) -> Vec<&str> {
    let mut names: Vec<_> = policy.signals.iter().map(String::as_str).collect();
    let extra: BTreeSet<_> = policy
        .licenses
        .values()
        .flat_map(|rule| rule.extra_signals().map(String::as_str))
        .collect();
    names.extend(extra);
    names
}

pub(super) fn signals(policy: &Policy) -> Result<Vec<&str>> {
    let names = activity_columns(policy);
    if names.iter().any(|s| FIELDS.contains(s) || s.trim() != *s) {
        return Err(
            "collector signal names must be trimmed and distinct from identity and scope columns",
        );
    }
    Ok(names)
}

pub(super) fn check_columns<'p>(
    headers: &StringRecord,
    policy: &'p Policy,
) -> Result<Vec<&'p str>> {
    let columns = signals(policy)?;
    let offset = headers.len().saturating_sub(MARKERS.len() + columns.len());
    if !headers
        .iter()
        .skip(offset)
        .eq(MARKERS.into_iter().chain(columns.iter().copied()))
    {
        return Err("collector columns do not match the current policy; import again");
    }
    Ok(columns)
}

// Resolve the expected marker only once per file. Never accept a mixture of
// bound and legacy rows, even when their activity column names are identical.
pub(super) fn check_marker(
    expected: &mut Option<String>,
    scope: Scope<'_>,
    policy: &Policy,
    marker: &str,
) -> Result<bool> {
    if expected.is_none() {
        *expected = Some(if let Some(pin) = &policy.collector_spec_sha256 {
            // Scope validation already compared the pin with the current mapping.
            format!("{BOUND_FORMAT}:{pin}")
        } else if marker == FORMAT {
            FORMAT.to_owned()
        } else {
            let (_, pin) = scope.collector_spec(policy)?;
            format!("{BOUND_FORMAT}:{pin}")
        });
    }
    if expected.as_deref() != Some(marker) {
        return Err(
            "collector format or specification changed; review the mapping and collect again",
        );
    }
    Ok(marker != FORMAT)
}

/// Scope of a mapped subscription. No file paths, live clients or terminal state.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    /// Catalog key, including `custom`. Figma uses its native People workflow.
    pub application: &'a str,
    /// Local subscription key.
    pub workspace: &'a str,
    /// Exact account identifier, if configured.
    pub account: Option<&'a str>,
}

impl Scope<'_> {
    fn prefix<'a>(&'a self, bound: bool, day: &'a str, days: &'a str) -> [&'a str; 6] {
        [
            if bound { BOUND_FORMAT } else { FORMAT },
            self.application,
            self.workspace,
            self.account.unwrap_or_default(),
            day,
            days,
        ]
    }

    /// Export private `collector_spec` v1 JSON and the SHA-256 to include on
    /// every `signals-v2` row. Includes subscription identifiers, not people,
    /// grants, prices or proposed actions. The digest is not authentication.
    /// The specification must fit within 1 MiB.
    pub fn collector_spec(&self, policy: &Policy) -> Result<(Vec<u8>, String)> {
        self.validate_mapping(policy)?;
        self.specification(policy)
    }

    fn specification(&self, policy: &Policy) -> Result<(Vec<u8>, String)> {
        let signals = signals(policy)?;
        if signals.contains(&SPEC_COLUMN) {
            return Err("signals-v2 reserves spec_sha256; rename the activity column");
        }
        let history = self
            .interval_history(policy)
            .unwrap_or(ActivityHistory::OperatorDefined);
        let licenses: BTreeMap<_, _> = policy
            .licenses
            .iter()
            .map(|(key, rule)| {
                let mut bundled = rule.bundled_activity.iter().collect::<Vec<_>>();
                bundled.sort_unstable();
                (
                    key,
                    json!({"premium_activity":rule.premium_activity,"bundled_activity":bundled}),
                )
            })
            .collect();
        let mut document = json!({
            "kind": SPEC.kind, "version": SPEC.version, "format": BOUND_FORMAT,
            "application": self.application, "workspace": self.workspace, "account": self.account,
            "plan": policy.plan, "columns": columns(&signals, true), "history": history,
            "mapping": {
                "email": policy.email, "license": policy.license,
                "assigned_on": policy.assigned, "protected": policy.protected,
            },
            "ordinary_activity": policy.signals, "licenses": licenses,
            "window_days": policy.windows(), "coverage_days": policy.coverage_days,
            "minimum_period_days": policy.required_days(),
        });
        document.sort_all_objects();
        let bytes = serde_json::to_vec_pretty(&document)
            .map_err(|_| "cannot encode collector specification")?;
        if bytes.len() > 1024 * 1024 {
            return Err("collector specification exceeds 1 MiB");
        }
        let digest = hex_digest(Sha256::digest(&bytes));
        if policy
            .collector_spec_sha256
            .as_ref()
            .is_some_and(|pin| *pin != digest)
        {
            return Err(
                "the collector specification does not match the reviewed SHA-256; check the policy and scope",
            );
        }
        Ok((bytes, digest))
    }

    pub(super) fn dropbox_team(&self, policy: &Policy) -> bool {
        self.application == "dropbox" && super::DROPBOX_TEAMS.contains(&policy.plan.as_str())
    }

    pub(super) fn smartsheet_members(&self, policy: &Policy) -> bool {
        self.application == "smartsheet" && super::SMARTSHEET_PLANS.contains(&policy.plan.as_str())
    }

    pub(super) fn hubspot_seats(&self, policy: &Policy) -> bool {
        self.application == "hubspot" && super::hubspot::PLANS.contains(&policy.plan.as_str())
    }

    pub(super) fn mural_tiered(&self, policy: &Policy) -> bool {
        self.application == "mural" && policy.plan == super::mural::TIERED
    }

    pub(super) fn onepassword_business(&self, policy: &Policy) -> bool {
        self.application == "onepassword" && policy.plan == "business"
    }

    pub(super) fn zendesk_agents(&self, policy: &Policy) -> bool {
        self.application == "zendesk" && super::ZENDESK_PLANS.contains(&policy.plan.as_str())
    }

    pub(super) fn freshdesk_agents(&self, policy: &Policy) -> bool {
        self.application == "freshdesk" && super::FRESHDESK_PLANS.contains(&policy.plan.as_str())
    }

    pub(super) fn docker_licenses(&self, policy: &Policy) -> bool {
        self.application == "docker" && super::DOCKER_PLANS.contains(&policy.plan.as_str())
    }

    pub(super) fn validate(&self) -> Result<&'static super::Application> {
        let app = find(self.application).ok_or("expected a catalog application")?;
        if app.collection == super::Collection::Capacity {
            return Err(super::capacity::NO_ASSIGNMENTS);
        }
        if !valid_key(self.workspace) {
            return Err("expected a catalog application and a lowercase workspace key");
        }
        if self.account.is_some_and(|id| !valid_account(id)) {
            return Err("invalid vendor account identifier");
        }
        Ok(app)
    }

    /// Check application restrictions, column mappings and policy consistency
    /// before reading a roster. This does not verify vendor permissions or coverage.
    ///
    /// ```
    /// use seatwise::apps::{collector::Scope, evidence::{Action, Policy, Rule}};
    ///
    /// let scope = Scope { application: "custom", workspace: "training", account: None };
    /// let mut policy = Policy::default();
    /// let mut downgrade = Rule::new(Action::Downgrade);
    /// downgrade.target = Some("basic".into());
    /// policy.licenses.insert("pro".into(), downgrade);
    /// assert!(scope.validate_policy(&policy).is_err()); // Missing destination rule
    /// policy.licenses.insert("basic".into(), Rule::new(Action::Keep));
    /// scope.validate_policy(&policy)?;
    /// # Ok::<(), &'static str>(())
    /// ```
    pub fn validate_policy(&self, policy: &Policy) -> Result<()> {
        self.validate_mapping(policy)?;
        if policy.collector_spec_sha256.is_some() {
            self.specification(policy)?;
        }
        Ok(())
    }

    fn validate_mapping(&self, policy: &Policy) -> Result<()> {
        let app = self.validate()?;
        policy.validate()?;
        if self.application == "webex"
            && policy
                .licenses
                .values()
                .any(|rule| rule.inactive == evidence::Action::Review)
            && policy.signals != app.signals
        {
            return Err(
                "Webex review requires last_service_access and independent last_paid_feature",
            );
        }
        let uses_reserved = |reserved: &[&str]| {
            policy
                .columns()
                .chain([
                    &policy.email,
                    &policy.license,
                    &policy.assigned,
                    &policy.protected,
                ])
                .any(|name| reserved.contains(&name.as_str()))
        };
        let invalid_fixed_mapping = |reserved: &[&str]| {
            uses_reserved(reserved)
                || app
                    .fixed_signals(&policy.plan)
                    .is_none_or(|columns| policy.signals != columns)
                || policy
                    .licenses
                    .values()
                    .any(|r| r.extra_signals().next().is_some() || r.requires.is_some())
        };
        if let Some(product) =
            super::membership::Membership::for_plan(self.application, &policy.plan)
        {
            if product == super::membership::Membership::Lever
                && uses_reserved(&[super::reports::INVENTORY_FORMAT])
            {
                return Err("reserve seatwise_inventory_format for Lever imports");
            }
            if product == super::membership::Membership::Apollo
                && !self.account.is_some_and(super::membership::apollo_id)
            {
                return Err("bind the Apollo team_id with --account (24 lowercase hex digits)");
            }
            if product == super::membership::Membership::Microsoft365
                && !self.account.is_some_and(crate::user::lowercase_uuid)
            {
                return Err("bind the lowercase Microsoft 365 tenant GUID with --account");
            }
            if product == super::membership::Membership::Claude
                && !self.account.is_some_and(crate::user::lowercase_uuid)
            {
                return Err("bind the lowercase Claude organization UUID with --account");
            }
            if product == super::membership::Membership::Slack
                && !self
                    .account
                    .is_some_and(super::reports::slack_billing::team_id)
            {
                return Err("bind the Slack workspace ID starting with T, not an Enterprise ID");
            }
            if product == super::membership::Membership::SlackEnterprise
                && !self
                    .account
                    .is_some_and(super::reports::slack_billing::enterprise_id)
            {
                return Err("bind the Slack Enterprise+ organization ID starting with E");
            }
            if product == super::membership::Membership::Navigator
                && !self.account.is_some_and(super::usage::numeric_id)
            {
                return Err("bind one numeric Sales Navigator contract ID with --account");
            }
            if product == super::membership::Membership::Lucid
                && !self.account.is_some_and(|id| {
                    id.split_once('-').is_some_and(|(account, subscription)| {
                        super::usage::numeric_id(account)
                            && crate::user::lowercase_uuid(subscription)
                    })
                })
            {
                return Err(
                    "bind the numeric Lucid account ID and lowercase subscription UUID with --account NUMBER-UUID",
                );
            }
            if product == super::membership::Membership::Jetbrains
                && (!self.account.is_some_and(super::usage::numeric_id)
                    || uses_reserved(&["jetbrains_license_id"]))
            {
                return Err(
                    "bind the numeric JetBrains customer code and reserve jetbrains_license_id for imports",
                );
            }
            if product == super::membership::Membership::Docusign
                && !self.account.is_some_and(crate::user::lowercase_uuid)
            {
                return Err("bind the lowercase Docusign API account GUID, not an account number");
            }
            if product == super::membership::Membership::Intercom
                && !self.account.is_some_and(|id| {
                    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
                })
            {
                return Err("bind the Intercom workspace app ID, not a URL or display name");
            }
            if product == super::membership::Membership::Github
                && (!self.account.is_some_and(super::usage::github_org)
                    || uses_reserved(&["github_login"]))
            {
                return Err("bind the GitHub enterprise slug and reserve github_login for imports");
            }
            if let Some(prefix) = product.airtable_prefix() {
                if !self
                    .account
                    .is_some_and(|id| super::membership::airtable_id(id, prefix))
                {
                    return Err(
                        "bind an Airtable workspace (wsp) for self-serve or root enterprise account (ent) for sales-led plans",
                    );
                }
            }
            if product == super::membership::Membership::Clickup
                && !self.account.is_some_and(super::usage::numeric_id)
            {
                return Err("bind the numeric ClickUp Workspace ID with --account");
            }
            if product == super::membership::Membership::Monday
                && !self.account.is_some_and(super::usage::numeric_id)
            {
                return Err("bind the numeric monday.com account ID with --account");
            }
            if product == super::membership::Membership::Postman
                && !self.account.is_some_and(super::usage::numeric_id)
            {
                return Err("bind the numeric Postman team ID with --account");
            }
            if product == super::membership::Membership::Cursor
                && !self.account.is_some_and(super::usage::numeric_id)
            {
                return Err("bind the numeric Cursor team ID with --account");
            }
            if self.account.is_none() {
                return Err("bind the workspace or organization with --account");
            }
            if invalid_fixed_mapping(product.fields()) {
                return Err(
                    "use the required activity dates and reserve the membership fields shown by app roster",
                );
            }
        }
        if self.docker_licenses(policy) {
            if self.account.is_none() {
                return Err("bind the Docker organization with --account");
            }
            if invalid_fixed_mapping(&["licenses_assigned", "desktop_coverage", "docker_id"]) {
                return Err(
                    "use last_desktop, last_browser_login and last_other_use; reserve licenses_assigned, desktop_coverage and docker_id for the Docker roster",
                );
            }
        }
        if self.freshdesk_agents(policy) {
            if self.account.is_none() {
                return Err("bind the Freshdesk helpdesk with --account");
            }
            if invalid_fixed_mapping(super::FRESHDESK_FIELDS) {
                return Err(
                    "use last_reply_or_note and last_other_work; reserve agent_status, agent_role and full_time_used for the Freshdesk roster",
                );
            }
        }
        if self.zendesk_agents(policy) {
            if !self.account.is_some_and(super::reports::zendesk::subdomain) {
                return Err("bind the lowercase Zendesk subdomain with --account");
            }
            if invalid_fixed_mapping(&["suspended", "seats_used"]) {
                return Err(
                    "use last_login_or_api and last_agent_work; reserve suspended and seats_used for the Zendesk roster",
                );
            }
        }
        if self.onepassword_business(policy) {
            if self.account.is_none() {
                return Err("bind the 1Password Business account with --account");
            }
            if invalid_fixed_mapping(&super::onepassword::FIELDS) {
                return Err(
                    "map only 1Password Adoption Report last_sign_in_or_use and reserve team_status, member_count and guest_count",
                );
            }
        }
        if super::zoom_workplace(self.application, &policy.plan) {
            if !self.account.is_some_and(super::usage::numeric_id)
                || uses_reserved(super::usage::zoom::FIELDS)
            {
                return Err(
                    "bind the numeric Zoom account number and reserve the Workplace roster fields",
                );
            }
            super::usage::zoom::validate_workplace(policy)?;
        }
        if self.mural_tiered(policy) {
            if self.account.is_none() || uses_reserved(super::mural::FIELDS) {
                return Err(
                    "bind the Mural company with --account and reserve the company roster fields",
                );
            }
            let full = policy.licenses.get("full");
            let dates_match = match full.and_then(|r| r.premium_activity.as_deref()) {
                Some("last_full_work") => policy.signals == ["last_activity"],
                Some(_) => false,
                None => {
                    policy.signals == app.signals
                        || (full.is_none_or(|r| r.inactive == evidence::Action::Keep)
                            && policy.signals == ["last_activity"])
                }
            };
            if !dates_match
                || policy
                    .licenses
                    .values()
                    .any(|r| !r.bundled_activity.is_empty() || r.requires.is_some())
            {
                return Err(
                    "Mural downgrades require last_activity and independent last_full_work",
                );
            }
        }
        if self.hubspot_seats(policy) {
            if uses_reserved(&super::hubspot::FIELDS) {
                return Err(
                    "reserve hubspot_status, super_admin and view_only_ready for HubSpot eligibility",
                );
            }
            super::hubspot::validate_policy(app, policy)?;
        }
        if self.dropbox_team(policy) && uses_reserved(&["team_status", "licenses_used"]) {
            return Err("reserve team_status and licenses_used for the Dropbox team roster");
        }
        if self.smartsheet_members(policy) {
            if uses_reserved(&["assigned_members"]) {
                return Err("reserve assigned_members for the current Smartsheet Member total");
            }
            if policy
                .licenses
                .get("member")
                .is_some_and(|rule| rule.inactive == evidence::Action::Review)
                && !super::reports::smartsheet::report_policy(policy)
            {
                return Err("Smartsheet review requires last_activity and last_paid_activity");
            }
        }
        if self.activity_interval(policy).is_some() {
            let account = self
                .account
                .ok_or("host reports require a Zoom account number")?;
            super::usage::Adapter::for_policy(app.id, account, policy)?;
        }
        let manual = app
            .manual_policy(&policy.plan)
            .ok_or("use the Figma People workflow instead")?;
        for (license, rule) in &policy.licenses {
            if !manual.for_license(license).any(|option| {
                option.action == rule.inactive
                    && option
                        .target
                        .is_none_or(|t| rule.target.as_deref() == Some(t))
            }) {
                return Err(
                    "proposal or destination not allowed for this plan and license; see `seatwise app catalog KEY --plan PLAN`",
                );
            }
        }
        Ok(())
    }

    /// Evaluate a raw or enriched inventory up to 64 MiB with application rules and optional scoped grants.
    pub fn evaluate(
        &self,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        grants: Option<&Grants>,
    ) -> Result<Vec<Finding>> {
        Ok(self
            .evaluate_inventory(inventory, policy, date, grants)?
            .rows)
    }

    /// Like [`Self::evaluate`], retaining product-level counts that cannot be
    /// inferred from the number of assignments alone.
    pub fn evaluate_inventory(
        &self,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        grants: Option<&Grants>,
    ) -> Result<evidence::Evaluated> {
        evidence::evaluate_for(inventory, policy, date, Some(*self), grants)
    }

    /// Produce a private collector CSV with blank dates and one row per trusted assignment.
    /// Formula-like cells are refused. Use [`Self::import`] directly for machine-generated
    /// reports that must preserve those values. Each CSV is limited to 64 MiB.
    pub fn template(
        &self,
        policy: &Policy,
        roster: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, None, date, period, false)
    }

    /// As [`Self::template`], with a `signals-v2` specification digest on each row.
    pub fn bound_template(
        &self,
        policy: &Policy,
        roster: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, None, date, period, true)
    }

    /// Join a complete, versioned activity file to the original roster. A blank date
    /// means unknown; a missing assignment rejects the entire join. The roster,
    /// report and resulting inventory are each limited to 64 MiB.
    pub fn import(
        &self,
        policy: &Policy,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, Some(report), date, period, false)
    }

    /// Join only `signals-v2` reports matching [`Self::collector_spec`].
    /// Subsequent scoped audits recheck the binding in the joined CSV.
    pub fn import_bound(
        &self,
        policy: &Policy,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, Some(report), date, period, true)
    }

    fn combine(
        &self,
        policy: &Policy,
        roster: &[u8],
        report: Option<&[u8]>,
        date: Date,
        period: u32,
        bound: bool,
    ) -> Result<Vec<u8>> {
        super::check_evidence_size(roster)?;
        if let Some(report) = report {
            super::check_evidence_size(report)?;
        }
        let pin = if bound {
            Some(self.collector_spec(policy)?.1)
        } else if policy.collector_spec_sha256.is_some() {
            return Err(PIN_REQUIRED);
        } else {
            self.validate_policy(policy)?;
            None
        };
        if period < policy.required_days() {
            return Err("collector coverage must span the activity policy window");
        }
        let mut input = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(roster);
        let headers = input.headers().map_err(|_| "invalid roster")?.clone();
        if headers.iter().any(|h| MARKERS.contains(&h)) {
            return Err("use the original roster without previously imported evidence");
        }
        if self.application == "jetbrains"
            && super::membership::JETBRAINS.contains(&policy.plan.as_str())
            && headers.iter().any(|h| h == "jetbrains_license_id")
        {
            return Err(
                "omit jetbrains_license_id from the collector roster; use it only for jetbrains-licenses",
            );
        }
        if self.application == "github"
            && super::membership::GITHUB.contains(&policy.plan.as_str())
            && headers.iter().any(|h| h == "github_login")
        {
            return Err(
                "omit github_login from the collector roster; use it only for github-licenses",
            );
        }
        let rows = evidence::collector_roster(roster, policy, date, *self)?;
        let account = headers.iter().position(|h| h == "account");
        let membership = super::membership::Membership::for_plan(self.application, &policy.plan);
        let role = headers.iter().position(|h| h == "member_role");
        let service = headers.iter().position(|h| h == "service_account");
        let signals = signals(policy)?;
        if signals.iter().any(|s| headers.iter().any(|h| h == *s)) {
            return Err("use distinct collector signal names and omit them from the roster");
        }
        let date_text = date.to_string();
        let days = period.to_string();
        let marker = pin
            .as_ref()
            .map(|digest| format!("{BOUND_FORMAT}:{digest}"));
        let scope = self.prefix(bound, &date_text, &days);
        let fields = StringRecord::from(columns(&signals, bound));
        let mut output = super::EvidenceCsv::new();
        let mut activity = if let Some(report) = report {
            let activity = read_activity(report, &fields, scope, pin.as_deref(), rows.len())?;
            output.write_record(headers.iter().chain(MARKERS).chain(signals.iter().copied()))?;
            activity
        } else {
            if fields.iter().chain(scope).any(crate::formula_like)
                || rows.iter().any(|row| {
                    row.user_id.as_deref().is_some_and(crate::formula_like)
                        || crate::formula_like(row.email.as_str())
                })
            {
                return Err(
                    "cannot export formula-like collector fields; supply the report directly without a template",
                );
            }
            output.write_record(&fields)?;
            BTreeMap::new()
        };
        identities(&rows)?;
        let interval = self.activity_interval(policy);
        for (record, row) in input.records().zip(&rows) {
            let record = record.map_err(|_| "invalid roster")?;
            if account.and_then(|i| record.get(i)).unwrap_or_default()
                != self.account.unwrap_or_default()
            {
                return Err("inventory account does not match the collector scope");
            }
            let id = row.user_id.as_deref().ok_or("missing user_id")?;
            if report.is_some() {
                let facts = activity
                    .remove(&(id.to_owned(), row.license.clone()))
                    .ok_or("missing collector assignment")?;
                if UserEmail::parse(&facts[7]).as_ref().ok() != Some(&row.email) {
                    return Err("collector principal does not match the roster");
                }
                let dates = facts.iter().skip(FIELDS.len() + usize::from(bound));
                if check_activity(&facts, policy, &signals, bound, date, interval)? > 0 {
                    if let Some(product) = membership {
                        let field = |index: Option<usize>| {
                            index.and_then(|i| record.get(i)).unwrap_or_default()
                        };
                        product.check_human_activity(field(role), field(service))?;
                    }
                    if self.onepassword_business(policy)
                        && (row.license == "guest" || row.billing_limitation.is_some())
                    {
                        return Err(super::onepassword::MEMBERS_ONLY);
                    }
                }
                output.write_record(
                    record
                        .iter()
                        .chain([
                            marker.as_deref().unwrap_or(FORMAT),
                            self.application,
                            self.workspace,
                            &date_text,
                            &days,
                        ])
                        .chain(dates),
                )?;
            } else {
                output.write_record(
                    scope
                        .into_iter()
                        .chain([id, row.email.as_str(), &row.license])
                        .chain(pin.as_deref())
                        .chain(std::iter::repeat_n("", signals.len())),
                )?;
            }
        }
        output.finish()
    }
}

fn read_activity(
    report: &[u8],
    fields: &StringRecord,
    scope: [&str; 6],
    pin: Option<&str>,
    maximum: usize,
) -> Result<BTreeMap<(String, String), StringRecord>> {
    let mut file = csv::Reader::from_reader(report);
    if file.headers().map_err(|_| "invalid collector file")? != fields {
        return Err("expected the exact headers for the selected collector format");
    }
    let mut activity = BTreeMap::new();
    for record in file.records() {
        let record = record.map_err(|_| "malformed collector row")?;
        if !record.iter().take(scope.len()).eq(scope) || activity.len() >= maximum {
            return Err("collector scope, date, coverage or assignment count mismatch");
        }
        if pin.is_some() && record.get(FIELDS.len()) != pin {
            return Err("collector specification changed; review the mapping and collect again");
        }
        let key = (record[6].to_owned(), record[8].to_owned());
        if activity.insert(key, record).is_some() {
            return Err("duplicate collector assignment");
        }
    }
    Ok(activity)
}

fn check_activity(
    record: &StringRecord,
    policy: &Policy,
    signals: &[&str],
    bound: bool,
    date: Date,
    interval: Option<super::usage::ActivityInterval>,
) -> Result<usize> {
    let dates = record.iter().skip(FIELDS.len() + usize::from(bound));
    if bound {
        check_tier(policy, &record[8], signals, dates.clone())?;
    }
    let mut count = 0;
    for (&column, value) in signals.iter().zip(dates) {
        if value.is_empty() {
            continue;
        }
        let day = evidence::date(value, date)
            .ok_or("use a valid nonfuture activity date or leave it blank for review")?;
        if interval.is_some_and(|i| i.signal == column && !i.accepts_end(date, day)) {
            return Err("activity requires a valid reporting interval end");
        }
        count += 1;
    }
    Ok(count)
}

pub(super) fn check_tier<'a>(
    policy: &Policy,
    license: &str,
    signals: &[&str],
    dates: impl Iterator<Item = &'a str>,
) -> Result<()> {
    let rule = policy.licenses.get(license);
    for (column, value) in signals.iter().zip(dates).skip(policy.signals.len()) {
        if !value.is_empty() && rule.and_then(|r| r.extra_kind(column)).is_none() {
            return Err("leave unrelated tier activity blank in signals-v2");
        }
    }
    Ok(())
}

pub(super) fn valid_account(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(super) struct IdentityIndex<'a> {
    users: BTreeMap<&'a str, &'a UserEmail>,
    pub(super) unresolved: BTreeSet<UserEmail>,
}

// An application user can hold several licenses, but the ID and normalized
// email must identify each other across the entire inventory, including keeps.
pub(super) fn index_identities<'a>(
    rows: &'a [Finding],
    additional: impl Iterator<Item = (&'a UserEmail, &'a str)>,
) -> Result<IdentityIndex<'a>> {
    let mut users = BTreeMap::new();
    let mut ids = BTreeMap::new();
    let mut unresolved = BTreeSet::new();
    let inventory = rows.iter().map(|row| (&row.email, row.user_id.as_deref()));
    for (email, id) in inventory.chain(additional.map(|(email, id)| (email, Some(id)))) {
        let id = id.ok_or("original inventory needs stable user_id values")?;
        let previous = ids.insert(email, id);
        if !valid_user_id(id) || previous.is_some_and(|prior| prior != id) {
            unresolved.insert(email.clone());
        }
        if let Some(other) = users.insert(id, email) {
            if other != email {
                unresolved.insert(other.clone());
                unresolved.insert(email.clone());
            }
        }
    }
    Ok(IdentityIndex { users, unresolved })
}

pub(super) fn identities(rows: &[Finding]) -> Result<BTreeMap<&str, &UserEmail>> {
    let index = index_identities(rows, std::iter::empty())?;
    if !index.unresolved.is_empty() {
        return Err("missing or ambiguous original user_id");
    }
    Ok(index.users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use evidence::Action;
    use jiff::civil::date;

    #[test]
    fn generated_evidence_checks_the_last_buffer_including_the_record_terminator() {
        use crate::apps::{EVIDENCE_LIMIT, EvidenceCsv};
        let finish = |prefix: usize| {
            let mut output = EvidenceCsv(csv::Writer::from_writer(vec![0; prefix]));
            output.write_record(["a"]).unwrap();
            output.finish().map(|bytes| bytes.len())
        };
        assert_eq!(finish(EVIDENCE_LIMIT - 2), Ok(EVIDENCE_LIMIT));
        assert_eq!(
            finish(EVIDENCE_LIMIT - 1),
            Err("generated evidence CSV exceeds 64 MiB")
        );
    }

    #[test]
    fn onepassword_collector_only_supplies_active_member_adoption_dates() {
        let scope = Scope {
            application: "onepassword",
            workspace: "example",
            account: Some("team-1"),
        };
        let mut policy = find("onepassword")
            .unwrap()
            .recommended_policy_for("business")
            .unwrap();
        policy.coverage_days = Some(90);
        let day = date(2026, 12, 20);
        let roster = b"user_id,email,license,assigned_on,protected,account,team_status,member_count,guest_count\n\
                       a,lee@example.com,member,2025-01-01,false,team-1,active,2,1\n\
                       b,pat@example.com,member,2025-01-01,true,team-1,suspended,2,1\n\
                       c,jo@example.com,guest,2025-01-01,true,team-1,active,2,1\n";
        let template =
            String::from_utf8(scope.template(&policy, roster, day, 90).unwrap()).unwrap();
        let report = template.replace(
            "lee@example.com,member,",
            "lee@example.com,member,2026-07-01",
        );
        let import = |csv: &str| scope.import(&policy, roster, csv.as_bytes(), day, 90);
        let saved = import(&report).unwrap();
        let rows = scope
            .evaluate(saved.as_slice(), &policy, day, None)
            .unwrap();
        assert_eq!(rows[0].classification, evidence::Classification::Inactive);
        assert_eq!(rows[0].outcome, evidence::Outcome::Review);
        assert!(rows[1].billing_limitation.is_some());
        assert_eq!(rows[2].outcome, evidence::Outcome::Keep);
        for suffix in ["pat@example.com,member,", "jo@example.com,guest,"] {
            assert!(import(&report.replace(suffix, &format!("{suffix}2026-07-01"))).is_err());
        }
        let drift = std::str::from_utf8(&saved)
            .unwrap()
            .replace("active,2,1,", "active,3,1,");
        assert!(
            scope
                .evaluate(drift.as_bytes(), &policy, day, None)
                .is_err()
        );
        policy.coverage_days = None;
        let rows = scope
            .evaluate(saved.as_slice(), &policy, day, None)
            .unwrap();
        assert_eq!(
            rows[0].classification,
            evidence::Classification::InsufficientEvidence
        );
    }

    #[test]
    fn smartsheet_collectors_recheck_member_count_and_paid_evidence() {
        let scope = Scope {
            application: "smartsheet",
            workspace: "sheets",
            account: Some("team-1"),
        };
        let mut policy = find("smartsheet")
            .unwrap()
            .recommended_policy_for("business")
            .unwrap();
        policy.coverage_days = Some(90);
        let day = date(2026, 12, 20);
        let roster = b"user_id,email,license,assigned_on,protected,account,assigned_members\n\
                       111,lee@example.com,member,2025-01-01,false,team-1,1\n";
        let template =
            String::from_utf8(scope.template(&policy, roster, day, 90).unwrap()).unwrap();
        let report = template.replace("member,,", "member,2026-12-01,2026-07-01");
        let saved = scope
            .import(&policy, roster, report.as_bytes(), day, 90)
            .unwrap();
        let rows = scope.evaluate(&saved[..], &policy, day, None).unwrap();
        assert_eq!(rows[0].outcome, evidence::Outcome::Review);
        assert_eq!(
            rows[0].classification,
            evidence::Classification::Underutilized
        );
        let drift = String::from_utf8(saved)
            .unwrap()
            .replace("team-1,1,", "team-1,2,");
        assert!(
            scope
                .evaluate(drift.as_bytes(), &policy, day, None)
                .is_err()
        );
        policy.licenses.get_mut("member").unwrap().premium_activity = None;
        assert!(scope.validate_policy(&policy).is_err());
    }

    #[test]
    fn dropbox_counts_billed_members_before_collecting_and_after_import() {
        let scope = Scope {
            application: "dropbox",
            workspace: "files",
            account: None,
        };
        let mut policy = find("dropbox")
            .unwrap()
            .recommended_policy_for("advanced")
            .unwrap();
        policy.coverage_days = Some(120);
        let date = date(2026, 12, 20);
        let roster = "user_id,email,license,assigned_on,protected,team_status,licenses_used\n\
                      u1,lee@example.com,team,2025-01-01,false,suspended,1\n";
        let incomplete = roster.replace("suspended,1", "suspended,2");
        assert!(
            scope
                .template(&policy, incomplete.as_bytes(), date, 120)
                .is_err()
        );
        let template = scope
            .template(&policy, roster.as_bytes(), date, 120)
            .unwrap();
        let saved = scope
            .import(&policy, roster.as_bytes(), &template, date, 120)
            .unwrap();
        let rows = scope.evaluate(&saved[..], &policy, date, None).unwrap();
        assert_eq!(rows[0].outcome, evidence::Outcome::Review);
        assert!(rows[0].reason.contains("suspended"));
        let bad = String::from_utf8(saved)
            .unwrap()
            .replace("suspended,1", "suspended,2");
        assert!(scope.evaluate(bad.as_bytes(), &policy, date, None).is_err());
    }

    #[test]
    fn collector_preserves_bundled_dates_and_separate_add_on_decisions() {
        let scope = Scope {
            application: "custom",
            workspace: "training",
            account: None,
        };
        let policy: Policy = toml::from_str(
            "licenses.pro = { inactive='downgrade', target='basic', premium_activity='editor', bundled_activity=['mail','drive'] }\n\
             licenses.basic.inactive='keep'\n\
             licenses.extra = { inactive='remove_addon', requires='pro', bundled_activity=['mail'] }",
        ).unwrap();
        let day = date(2026, 12, 20);
        let roster = b"user_id,email,license,assigned_on,protected\n\
            u1,lee@example.com,extra,2025-01-01,false\n\
            u1,lee@example.com,pro,2025-01-01,false\n\
            u2,jo@example.com,pro,2025-01-01,false\n";
        let blank = String::from_utf8(scope.template(&policy, roster, day, 120).unwrap()).unwrap();
        let header = blank.lines().next().unwrap();
        assert!(header.ends_with("last_active,drive,editor,mail"));
        let report = format!(
            "{header}\n\
            signals-v1,custom,training,,2026-12-20,120,u2,jo@example.com,pro,2026-09-10,2026-12-19,2026-09-07,2026-09-01\n\
            signals-v1,custom,training,,2026-12-20,120,u1,lee@example.com,pro,2026-09-10,2026-09-01,2026-09-07,2026-09-01\n\
            signals-v1,custom,training,,2026-12-20,120,u1,lee@example.com,extra,2026-09-10,,,2026-09-01\n"
        );
        let joined = scope
            .import(&policy, roster, report.as_bytes(), day, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, day, None).unwrap();
        assert_eq!(
            rows[0].outcome,
            evidence::Outcome::Propose(Action::RemoveAddon)
        );
        assert_eq!(rows[1].outcome, evidence::Outcome::Review);
        assert_eq!(rows[2].outcome, evidence::Outcome::Keep);
        assert_eq!(rows[2].last_active, Some(date(2026, 12, 19)));
        let earlier = report.replace("extra,2026-09-10", "extra,2024-09-10");
        let joined = scope
            .import(&policy, roster, earlier.as_bytes(), day, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, day, None).unwrap();
        assert_eq!(rows[0].outcome, evidence::Outcome::Review);
        assert!(rows[0].reason.contains("predates"));
    }

    #[test]
    fn bound_spec_preserves_shared_signals_and_does_not_reserve_new_v1_headers() {
        let scope = Scope {
            application: "custom",
            workspace: "workshop",
            account: None,
        };
        let mut policy: Policy = toml::from_str(
            "licenses.pro = { inactive='review', premium_activity='export', bundled_activity=['mail','calendar'] }\n\
             licenses.plus = { inactive='review', bundled_activity=['export'] }\n\
             signal_days.export = 150",
        ).unwrap();
        let (spec, pin) = scope.collector_spec(&policy).unwrap();
        let data: serde_json::Value = serde_json::from_slice(&spec).unwrap();
        assert_eq!(data["licenses"]["pro"]["premium_activity"], "export");
        assert_eq!(
            data["licenses"]["plus"]["bundled_activity"],
            json!(["export"])
        );
        assert_eq!(data["minimum_period_days"], 150);
        assert_eq!(data["window_days"]["export"], 150);
        policy
            .licenses
            .get_mut("pro")
            .unwrap()
            .bundled_activity
            .reverse();
        policy.max_changes = 1;
        assert_eq!(scope.collector_spec(&policy).unwrap().1, pin);
        policy.signals = vec![SPEC_COLUMN.into()];
        let day = date(2026, 1, 31);
        let roster = b"user_id,email,license,assigned_on,protected\n\
                       u1,lee@example.com,pro,2025-01-01,false\n";
        let legacy = scope.template(&policy, roster, day, 150).unwrap();
        assert!(scope.import(&policy, roster, &legacy, day, 150).is_ok());
        assert!(scope.collector_spec(&policy).is_err());
        assert!(scope.bound_template(&policy, roster, day, 150).is_err());
    }

    #[test]
    fn collector_rechecks_policy_period_and_grant_scope_on_audit() {
        let scope = Scope {
            application: "custom",
            workspace: "west",
            account: Some("T1"),
        };
        let mut policy: Policy = toml::from_str("licenses.pro.inactive='unassign'").unwrap();
        let day = date(2026, 1, 1);
        let roster = b"account,user_id,email,license,assigned_on,protected,other_date\n\
            T1,u1,lee@example.com,pro,2025-01-01,false,2025-01-01\n\
            T1,u1,lee@example.com,extra,2025-01-01,false,2025-01-01\n";
        let file = scope.template(&policy, roster, day, 120).unwrap();
        let joined = scope.import(&policy, roster, &file, day, 120).unwrap();
        assert_eq!(
            scope
                .evaluate(&joined[..], &policy, day, None)
                .unwrap()
                .len(),
            2
        );
        let other = Scope {
            workspace: "east",
            ..scope
        };
        assert!(other.evaluate(&joined[..], &policy, day, None).is_err());
        let grants = Grants::read(
            &b"as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
            2026-01-01,custom,east,lee@example.com,pro,okta,group,dir,g1\n"[..],
            "custom",
            "east",
            day,
        )
        .unwrap();
        assert!(
            scope
                .evaluate(&joined[..], &policy, day, Some(&grants))
                .is_err()
        );
        let mixed = String::from_utf8(joined.clone())
            .unwrap()
            .replacen(",120,", ",110,", 1);
        assert!(
            scope
                .evaluate(mixed.as_bytes(), &policy, day, None)
                .is_err()
        );
        policy.days = 121;
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
        policy.days = 90;
        policy.signal_days.insert("last_active".into(), 121);
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
        assert!(scope.template(&policy, roster, day, 120).is_err());
        policy.signal_days.clear();
        policy.signals = vec!["other_date".into()];
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
    }

    #[test]
    fn collector_never_normalizes_roster_ids_before_grant_reconciliation() {
        let scope = Scope {
            application: "custom",
            workspace: "workshop",
            account: Some("demo-team"),
        };
        let policy = Policy::default();
        let day = date(2026, 1, 31);
        let roster = "account,user_id,email,license,protected,authority_id,directory_user_id\n\
            demo-team,app-7,kit@example.com,pro,true,demo-idp,person-4\n";
        let report = scope
            .template(&policy, roster.as_bytes(), day, 120)
            .unwrap();
        for id in ["demo-team", "app-7", "demo-idp", "person-4"] {
            let padded = roster.replace(id, &format!("{id} "));
            let result = scope.import(&policy, padded.as_bytes(), &report, day, 120);
            assert_eq!(
                result.unwrap_err(),
                "roster IDs must not contain surrounding whitespace"
            );
            assert!(
                scope
                    .template(&policy, padded.as_bytes(), day, 120)
                    .is_err()
            );
        }
        let spaced = roster.replace(",pro,true,", ", pro , true ,");
        assert!(
            scope
                .import(&policy, spaced.as_bytes(), &report, day, 120)
                .is_ok()
        );
    }

    #[test]
    fn collector_refuses_formula_like_template_cells_but_preserves_machine_input() {
        let day = date(2026, 1, 1);
        for (account, id, email, signal) in [
            ("T1", "=1+1", "jo@example.com", "last_use"),
            ("T1", "\u{ff0b}1", "jo@example.com", "last_use"),
            ("T1", "u-1", "+jo@example.com", "last_use"),
            ("-1", "u-1", "jo@example.com", "last_use"),
            ("T1", "u-1", "jo@example.com", "@use"),
        ] {
            let scope = Scope {
                application: "custom",
                workspace: "west",
                account: Some(account),
            };
            let policy = Policy {
                signals: vec![signal.into()],
                ..Policy::default()
            };
            let roster = format!("account,user_id,email,license\n{account},{id},{email},pro\n");
            let error = scope
                .template(&policy, roster.as_bytes(), day, 90)
                .unwrap_err();
            assert!(error.contains("formula-like") && !error.contains(email));
            let report = format!(
                "format,application,workspace,account,as_of,period,user_id,email,license,{signal}\n\
                 signals-v1,custom,west,{account},{day},90,{id},{email},pro,2025-12-01\n"
            );
            let saved = scope
                .import(&policy, roster.as_bytes(), report.as_bytes(), day, 90)
                .unwrap();
            let rows = scope
                .evaluate(saved.as_slice(), &policy, day, None)
                .unwrap();
            assert_eq!(rows[0].user_id.as_deref(), Some(id));
            assert_eq!(rows[0].email.as_str(), email);
        }
    }

    #[test]
    fn collector_rejects_conflicting_ids_and_never_bypasses_product_action_limits() {
        let scope = Scope {
            application: "custom",
            workspace: "test",
            account: None,
        };
        let policy: Policy = toml::from_str("licenses.pro.inactive='deactivate'").unwrap();
        let day = date(2026, 1, 1);
        let roster = "user_id,email,license\nu1,lee@example.com,pro\n";
        for application in ["figma", "gitlab", "microsoft-365-copilot", "github-copilot"] {
            let restricted = Scope {
                application,
                ..scope
            };
            assert!(
                restricted
                    .template(&policy, roster.as_bytes(), day, 90)
                    .is_err()
            );
            assert!(
                restricted
                    .evaluate(roster.as_bytes(), &policy, day, None)
                    .is_err()
            );
        }
        for extra in [
            "u1,jo@example.com,pro",
            "u2,lee@example.com,extra",
            ",jo@example.com,pro",
        ] {
            assert!(
                scope
                    .template(&policy, format!("{roster}{extra}").as_bytes(), day, 90)
                    .is_err()
            );
        }
    }
}
