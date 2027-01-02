//! Scheduled audit diagnostics shared by in-memory and filesystem hosts.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Agreement, Finding, Grants, History, ScheduleGuard, Scope, ScopeChange, Totals, document::Entry,
};
use crate::apps::{CATALOG_VERSION, Profile, grants::ProviderAssignments};

/// Additional requirements for [`super::Workspace::check_schedule`] and
/// [`super::Workspace::run_schedule`]. The default requires fresh exports
/// matching any per-profile `scheduled_day` and `scheduled_roster_sha256`.
#[derive(Clone, Copy, Default)]
pub struct Schedule<'a> {
    /// Require this exact export date in addition to any per-profile day.
    pub expected_date: Option<Date>,
    /// Match the application/workspace pairs in this trusted history.
    pub reference: Option<&'a History>,
    /// Also match the latest reference's audited, excluded and quarantined counts.
    /// An error without a reference.
    pub expect_counts: bool,
    /// Require at least one mapped subscription and independently reconciled
    /// grants for every mapped assignment, including keeps. Figma is separate.
    pub require_ownership: bool,
}

impl Schedule<'_> {
    pub(crate) fn guard<'a>(
        &self,
        today: Date,
        profiles: impl Iterator<Item = Scope<'a>>,
    ) -> Result<Option<ScheduleGuard>, &'static str> {
        match self.reference {
            Some(history) => history.guard(today, profiles, self.expect_counts).map(Some),
            None if self.expect_counts => Err("inventory count checks require a trusted summary"),
            None => Ok(None),
        }
    }
}

/// Mapped continuity to check independently or alongside other pins. Use `None` inside
/// a variant only for explicit capture during a readiness check.
#[derive(Clone, Copy)]
pub enum MappedPin<T> {
    /// Bind every mapped assignment.
    Assignments(T),
    /// Also bind every mapped upstream grant and any required provider evidence.
    Ownership(T),
}

/// Independent continuity requirements on one complete scheduled evaluation.
/// Leave a field absent to skip that guard. For [`super::Workspace::check_schedule_with_pins`],
/// an inner `None` requests capture and `Some(pin)` requires a match. Actual
/// jobs accept only reviewed values, never capture requests.
#[derive(Clone, Copy, Default)]
pub struct SchedulePins<T> {
    /// Every mapped assignment, optionally including its upstream grant.
    pub mapped: Option<MappedPin<T>>,
    /// Every Figma assignment and its protections.
    pub figma: Option<T>,
    /// All profile settings, Figma policy files and shared agreement terms.
    pub settings: Option<T>,
}

impl<'a> SchedulePins<&'a str> {
    /// Rehearse exactly the same pins as a job, without requesting new digests.
    pub fn expectations(self) -> SchedulePins<Option<&'a str>> {
        SchedulePins {
            mapped: self.mapped.map(|pin| match pin {
                MappedPin::Assignments(value) => MappedPin::Assignments(Some(value)),
                MappedPin::Ownership(value) => MappedPin::Ownership(Some(value)),
            }),
            figma: self.figma.map(Some),
            settings: self.settings.map(Some),
        }
    }
}

struct PinSet {
    domain: &'static [u8],
    subscriptions: BTreeSet<[u8; 32]>,
    expected: Option<String>,
}

const MAPPED: &[u8] = b"seatwise-mapped-assignments-v1\0";
const FIGMA: &[u8] = b"seatwise-figma-assignments-v1\0";

impl PinSet {
    fn new(domain: &'static [u8], expected: Option<&str>) -> Result<Self, &'static str> {
        if expected.is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("provide the full reviewed SHA-256 for the selected pin");
        }
        Ok(Self {
            domain,
            subscriptions: BTreeSet::new(),
            expected: expected.map(str::to_owned),
        })
    }

    fn digest(&self) -> String {
        Self::hash(self.domain, &self.subscriptions)
    }

    fn hash<'a>(domain: &[u8], pins: impl IntoIterator<Item = &'a [u8; 32]>) -> String {
        let mut hash = Sha256::new();
        hash.update(domain);
        for pin in pins {
            hash.update(pin);
        }
        crate::hex_digest(hash.finalize())
    }

    fn changed(&self) -> bool {
        self.expected
            .as_ref()
            .is_some_and(|expected| !self.digest().eq_ignore_ascii_case(expected))
    }

    fn capture(&self) -> Option<String> {
        self.expected.is_none().then(|| self.digest())
    }
}

struct Roster {
    expected: Option<String>,
    observed: Option<String>,
}

impl Roster {
    fn matches(&self) -> bool {
        self.observed.is_some() && (self.expected.is_none() || self.expected == self.observed)
    }
}

/// Observe the same rows used for pricing. Never reread inputs or retain findings.
#[derive(Default)]
pub(crate) struct ScheduleChecks {
    require_ownership: bool,
    pin_ownership: bool,
    mapped: bool,
    unresolved: BTreeSet<(String, String)>,
    unidentified: BTreeSet<(String, String)>,
    unbound: BTreeSet<(String, String)>,
    pins: Option<PinSet>,
    figma: Option<PinSet>,
    settings: Option<PinSet>,
    incomplete_figma: BTreeSet<String>,
    rosters: BTreeMap<(String, String), Roster>,
}

impl ScheduleChecks {
    // Outer None disables a guard. Inner None requests capture, never a match.
    pub(crate) fn new(
        require_ownership: bool,
        requests: SchedulePins<Option<&str>>,
    ) -> Result<Self, &'static str> {
        let pin_ownership = matches!(requests.mapped, Some(MappedPin::Ownership(_)));
        let pins = match requests.mapped {
            Some(MappedPin::Assignments(value)) => Some(PinSet::new(MAPPED, value)?),
            Some(MappedPin::Ownership(value)) => {
                Some(PinSet::new(b"seatwise-mapped-ownership-v1\0", value)?)
            }
            None => None,
        };
        Ok(Self {
            require_ownership: require_ownership || pin_ownership,
            pin_ownership,
            pins,
            figma: requests
                .figma
                .map(|value| PinSet::new(FIGMA, value))
                .transpose()?,
            settings: requests
                .settings
                .map(|value| PinSet::new(b"seatwise-portfolio-settings-v1\0", value))
                .transpose()?,
            ..Self::default()
        })
    }

    // Workspace prepares every profile before any rows are evaluated. Capture
    // must never replace a saved expectation for that same subscription.
    pub(crate) fn track_roster(&mut self, profile: &Profile, capture: bool) {
        if capture || profile.scheduled_roster_sha256.is_some() {
            self.rosters
                .entry((profile.application.clone(), profile.workspace.clone()))
                .or_insert_with(|| Roster {
                    expected: profile.scheduled_roster_sha256.clone(),
                    observed: None,
                });
        }
    }

    pub(crate) fn observe_settings(
        &mut self,
        key: &str,
        profile: &Profile,
        agreement: Option<&Agreement>,
        figma_policy: Option<&[u8]>,
    ) -> Result<(), &'static str> {
        let Some(pins) = &mut self.settings else {
            return Ok(());
        };
        if profile.config.is_some() != figma_policy.is_some()
            || profile.agreement.is_some() != agreement.is_some()
        {
            return Err("missing or unexpected settings for scheduled audit");
        }
        // Bind new profile fields by default. Only the delivery date rolls
        // forward; configured paths, renewal dates and contract terms stay fixed.
        let mut settings = serde_json::to_value(profile).map_err(|_| "cannot encode profile")?;
        settings["as_of"] = Value::Null;
        settings.sort_all_objects();
        let bytes = serde_json::to_vec(&(
            env!("CARGO_PKG_VERSION"),
            CATALOG_VERSION,
            crate::seat_requirements::MAPPING_VERSION,
            key,
            settings,
            agreement,
            figma_policy.map(|bytes| crate::hex_digest(Sha256::digest(bytes))),
        ))
        .map_err(|_| "cannot encode scheduled settings")?;
        pins.subscriptions.insert(Sha256::digest(bytes).into());
        Ok(())
    }

    pub(crate) fn observe_provider<B: AsRef<[u8]>>(
        &mut self,
        date: Date,
        evidence: Option<(B, B)>,
    ) -> Result<(), &'static str> {
        if let (Some(pins), Some((map, report))) =
            (self.pins.as_mut().filter(|_| self.pin_ownership), evidence)
        {
            pins.subscriptions
                .insert(ProviderAssignments::ownership_pin(
                    date,
                    map.as_ref(),
                    report.as_ref(),
                )?);
        }
        Ok(())
    }

    pub(crate) fn observe(
        &mut self,
        scope: Scope<'_>,
        plan: &str,
        rows: &[Finding],
        grants: Option<&Grants>,
    ) {
        // The audit already rejects grant-only assignments and conflicting
        // authority exports. A declared owner alone never supplies a grant.
        self.mapped = true;
        if self.require_ownership
            && (grants.is_none()
                || rows.is_empty()
                || rows.iter().any(|r| r.corroborated_route().is_none()))
        {
            self.unresolved
                .insert((scope.application.to_owned(), scope.workspace.to_owned()));
            return;
        }
        if self.pins.is_none() && self.rosters.is_empty() {
            return;
        }
        let key = (scope.application.to_owned(), scope.workspace.to_owned());
        let roster = self.rosters.get_mut(&key);
        if self.pins.is_none() && roster.is_none() {
            return;
        }
        if scope.account.is_none() || crate::apps::collector::identities(rows).is_err() {
            self.unidentified.insert(key);
            return;
        }
        let assignments = if roster.is_some() || !self.pin_ownership {
            assignment_pin(scope, plan, rows, None)
        } else {
            None
        };
        if let (Some(pin), Some(roster)) = (&assignments, roster) {
            roster.observed = Some(PinSet::hash(MAPPED, [pin]));
        }
        if let Some(pins) = &mut self.pins {
            let pin = if self.pin_ownership {
                assignment_pin(scope, plan, rows, grants)
            } else {
                assignments
            };
            if let Some(pin) = pin {
                pins.subscriptions.insert(pin);
            } else {
                self.unbound.insert(key);
            }
        }
    }

    pub(crate) fn observe_figma(
        &mut self,
        workspace: &str,
        tenant: Option<&str>,
        date: Date,
        config: &crate::Config,
        people: &crate::People,
    ) {
        if self.figma.is_none() && self.rosters.is_empty() {
            return;
        }
        let key = ("figma".to_owned(), workspace.to_owned());
        let roster = self.rosters.get_mut(&key);
        if self.figma.is_none() && roster.is_none() {
            return;
        }
        if let Some(pin) = figma_pin(workspace, tenant, date, config, people) {
            if let Some(roster) = roster {
                roster.observed = Some(PinSet::hash(FIGMA, [&pin]));
            }
            if let Some(pins) = &mut self.figma {
                pins.subscriptions.insert(pin);
            }
        } else {
            self.incomplete_figma.insert(workspace.to_owned());
        }
    }

    pub(crate) fn roster_pin(&self, profile: &Profile) -> Result<String, &'static str> {
        self.validate().map_err(|(_, message)| message)?;
        self.rosters
            .get(&(profile.application.clone(), profile.workspace.clone()))
            .and_then(|r| r.observed.clone())
            .ok_or("expected one identified subscription for the roster pin")
    }

    pub(crate) fn validate(&self) -> Result<(), (CheckBlocker, &'static str)> {
        if self.require_ownership && !self.mapped {
            return Err((
                CheckBlocker::Ownership,
                super::ownership::NO_MAPPED_PROFILES,
            ));
        }
        if !self.unresolved.is_empty() {
            return Err((
                CheckBlocker::Ownership,
                "unresolved mapped ownership; run `seatwise app ownership --all` before scheduling",
            ));
        }
        if (self.pins.is_some() && !self.mapped) || !self.unidentified.is_empty() {
            return Err((
                CheckBlocker::Assignments,
                "pinning requires mapped profiles with verified account and unique, stable user_id values",
            ));
        }
        if !self.unbound.is_empty() {
            return Err((
                CheckBlocker::GrantContinuity,
                "ownership pins require directory or bound-flat grants for every mapped assignment",
            ));
        }
        if self.pins.as_ref().is_some_and(PinSet::changed) {
            if self.pin_ownership {
                return Err((
                    CheckBlocker::GrantContinuity,
                    "mapped assignments or grants changed; review rosters, assignment sources and required provider reports before replacing the ownership pin",
                ));
            }
            return Err((
                CheckBlocker::Assignments,
                "mapped assignments changed; review the complete rosters before replacing the pin",
            ));
        }
        if self
            .figma
            .as_ref()
            .is_some_and(|pins| pins.subscriptions.is_empty())
            || !self.incomplete_figma.is_empty()
        {
            return Err((
                CheckBlocker::FigmaContinuity,
                "Figma pins require a bound tenant, verified directory and complete membership and seat evidence for every pinned Figma profile",
            ));
        }
        if self.figma.as_ref().is_some_and(PinSet::changed) {
            return Err((
                CheckBlocker::FigmaContinuity,
                "Figma assignments or protections changed; review People, directory and policy before replacing the pin",
            ));
        }
        if let Some(((application, _), _)) = self.rosters.iter().find(|(_, r)| !r.matches()) {
            let blocker = if application == "figma" {
                CheckBlocker::FigmaContinuity
            } else {
                CheckBlocker::Assignments
            };
            return Err((
                blocker,
                "saved roster pin mismatch; verify assignments with `seatwise app check --all`",
            ));
        }
        if self
            .settings
            .as_ref()
            .is_some_and(|pins| pins.subscriptions.is_empty() || pins.changed())
        {
            return Err((
                CheckBlocker::Settings,
                "scheduled settings changed; review all profiles, policies, agreements and version changes before replacing the settings pin",
            ));
        }
        Ok(())
    }
}

fn figma_pin(
    workspace: &str,
    tenant: Option<&str>,
    date: Date,
    config: &crate::Config,
    people: &crate::People,
) -> Option<[u8; 32]> {
    use crate::EvidenceGap;
    use crate::people::{PAID_SEAT_DATE_ASSIGNED, Role};

    let tenant = tenant.filter(|id| crate::config::valid_figma_id(id))?;
    // The complete same-day join is checked before observing a saved profile.
    config.profile_directory_sha256?;
    let policies = config.policies();
    let mut assignments: Vec<[u8; 32]> = Vec::with_capacity(people.rows().len());
    for row in people.rows() {
        let id = config.directory.verified_id(&row.email, date)?;
        let entry = config.directory.entry(&row.email, date)?;
        let (joined, role, provisioned) = row.membership(date).ok()?;
        let paid = row.paid_seat_date_assigned;
        let invalid_paid_date = row.gaps.iter().any(|gap| {
            matches!(gap, EvidenceGap::ValueInvalid { column, .. } if column == PAID_SEAT_DATE_ASSIGNED)
        });
        if invalid_paid_date
            || (row.seat.is_paid() && paid.is_none())
            || paid.is_some_and(|day| day < joined || day > date)
            || (!policies.protected_groups().is_empty() && entry.groups.is_none())
            || (!policies.minimum_seat_by_department().is_empty() && entry.department.is_none())
        {
            return None;
        }
        let role = match role {
            Role::Admin => "admin",
            Role::Member => "member",
            Role::Guest => "guest",
        };
        let binding = serde_json::to_vec(&(
            id,
            row.email.as_str(),
            row.seat,
            joined.to_string(),
            paid.map(|day| day.to_string()),
            role,
            provisioned,
            &entry.department,
            &entry.groups,
        ))
        .ok()?;
        assignments.push(Sha256::digest(binding).into());
    }
    assignments.sort_unstable();
    let protected: BTreeSet<_> = policies
        .protected_users()
        .iter()
        .map(|email| email.as_str())
        .collect();
    let scope = serde_json::to_vec(&(
        workspace,
        tenant,
        config.figma_plan().map(|plan| plan.as_str()),
        config
            .activity
            .as_ref()
            .and(config.activity_org_id.as_deref()),
        policies.guest_handling(),
        policies.protect_admins(),
        protected,
        policies.protected_groups(),
        policies.minimum_seat_by_department(),
        policies.new_hire_grace_days(),
        policies.new_paid_seat_grace_days(),
    ))
    .ok()?;
    let mut hash = Sha256::new();
    hash.update(scope);
    hash.update(assignments.as_flattened());
    Some(hash.finalize().into())
}

fn assignment_pin(
    scope: Scope<'_>,
    plan: &str,
    rows: &[Finding],
    grants: Option<&Grants>,
) -> Option<[u8; 32]> {
    fn fields(values: &[&str]) -> Sha256 {
        let mut hash = Sha256::new();
        for value in values {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value);
        }
        hash
    }
    let account = scope.account?;
    let mut assignments: Vec<[u8; 32]> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut hash = fields(&[row.user_id.as_deref()?, row.email.as_str(), &row.license]);
        if let Some(grants) = grants {
            let (layout, subject) = grants.bound_grant(row)?;
            let route = row.corroborated_route()?;
            // Bind the grant to this assignment before sorting. Hashing separate
            // sets would miss two people trading direct assignments.
            hash.update(
                serde_json::to_vec(&(
                    layout,
                    route,
                    &subject.authority_id,
                    &subject.grant_id,
                    &subject.user_id,
                ))
                .ok()?,
            );
        }
        assignments.push(hash.finalize().into());
    }
    assignments.sort_unstable();
    let mut hash = fields(&[scope.application, scope.workspace, account, plan]);
    hash.update(assignments.as_flattened());
    Some(hash.finalize().into())
}

/// Status of a saved profile in a scheduled input check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum InputStatus {
    /// The input was evaluated without findings or a due notice.
    Checked,
    /// Findings, evidence gaps, a pricing limitation or a due notice.
    Attention,
    /// A fresh inventory was available but reconciliation was incomplete.
    InputOnly,
    /// The host could not load the profile declaration.
    InvalidProfile,
    /// Neither a dated CSV nor an inbox is configured.
    MissingSource,
    /// No usable fresh delivery, or a malformed or future delivery name.
    InboxUnavailable,
    /// The inventory date is stale, future or not the required day.
    InvalidDate,
    /// The saved file could not be read or wasn't supplied.
    Unreadable,
    /// The profile's inventory, policy or dependencies failed reconciliation.
    InvalidEvidence,
    /// Audited, excluded or quarantined counts differ from the trusted summary.
    CountMismatch,
    /// Independent grants are missing or do not resolve every assignment.
    UnresolvedOwnership,
    /// A mapped roster has no bound account or lacks reliable user IDs.
    UnidentifiedAssignments,
    /// A matched route lacks a bound subject and grant ID for continuity.
    UnboundGrant,
    /// A Figma profile lacks a tenant, saved directory or required membership evidence.
    IncompleteFigma,
    /// Assignments differ from this profile's independently reviewed roster.
    RosterMismatch,
}

/// Why a scheduled check could not predict the outcome of a complete audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CheckBlocker {
    /// Subscriptions differ from the trusted reference.
    Scope,
    /// At least one subscription's inventory counts changed.
    Counts,
    /// No mapped profiles or at least one unresolved assignment.
    Ownership,
    /// The mapped assignment set is not identifiable or differs from the reviewed pin.
    Assignments,
    /// Mapped assignments or grant bindings changed or lack stable grant evidence.
    GrantContinuity,
    /// Figma assignments or protection evidence are incomplete or changed.
    FigmaContinuity,
    /// The reviewed profile settings, commercial terms or version bindings changed.
    Settings,
    /// An input or a cross-subscription check failed.
    Inputs,
    /// Combined pricing or aggregate validation failed.
    Totals,
}

/// Private, minimized diagnostics. An individual checked profile never implies
/// that the whole portfolio is ready. This is not an audit or an approval.
#[derive(Debug)]
pub struct ScheduledCheck {
    /// Local profile keys only, not account IDs, filenames or assignments.
    pub profiles: BTreeMap<String, InputStatus>,
    /// Counts when a trusted reference could be compared.
    pub scope: Option<ScopeChange>,
    /// `Ok(true)` predicts findings or notices; `Err` means no complete forecast.
    pub scheduled_attention: Result<bool, CheckBlocker>,
    today: Date,
    scope_requested: bool,
    counts_requested: bool,
    ownership_requested: bool,
    pin_requested: bool,
    ownership_pin_requested: bool,
    figma_pin_requested: bool,
    settings_pin_requested: bool,
    /// Private whole-portfolio mapped assignment digest. Only present after an
    /// explicit capture on a ready check. Never returned during comparison.
    pub mapped_pin: Option<String>,
    /// Private mapped assignment and grant digest, only on successful explicit capture.
    pub ownership_pin: Option<String>,
    /// Private Figma identity, assignment and protection digest, only on successful explicit capture.
    pub figma_pin: Option<String>,
    /// Private portfolio settings digest, only on successful explicit capture.
    pub settings_pin: Option<String>,
    /// Local profile key requested for single-subscription capture, even when blocked.
    pub roster_profile: Option<String>,
    /// Private assignment digest for just `roster_profile`, only on a ready check.
    pub roster_pin: Option<String>,
}

impl ScheduledCheck {
    /// Whether a complete audit could be evaluated, even if it needs attention.
    pub fn ready(&self) -> bool {
        self.scheduled_attention.is_ok()
    }

    pub(crate) fn new(
        today: Date,
        profiles: BTreeMap<String, InputStatus>,
        guard: Option<ScheduleGuard>,
        reference_counts: Option<bool>,
        checks: &ScheduleChecks,
        scheduled_attention: Result<bool, CheckBlocker>,
        roster: Option<(&str, &Profile)>,
    ) -> Result<Self, &'static str> {
        let capture = |pins: &Option<PinSet>| {
            pins.as_ref()
                .filter(|_| scheduled_attention.is_ok())
                .and_then(PinSet::capture)
        };
        let pin = capture(&checks.pins);
        let (mapped_pin, ownership_pin) = if checks.pin_ownership {
            (None, pin)
        } else {
            (pin, None)
        };
        Ok(Self {
            today,
            profiles,
            scope: guard.map(|g| g.scope),
            scope_requested: reference_counts.is_some(),
            counts_requested: reference_counts == Some(true),
            ownership_requested: checks.require_ownership,
            pin_requested: checks.pins.is_some() && !checks.pin_ownership,
            ownership_pin_requested: checks.pin_ownership,
            figma_pin_requested: checks.figma.is_some(),
            figma_pin: capture(&checks.figma),
            settings_pin_requested: checks.settings.is_some(),
            settings_pin: capture(&checks.settings),
            mapped_pin,
            ownership_pin,
            scheduled_attention,
            roster_profile: roster.map(|(key, _)| key.to_owned()),
            roster_pin: roster
                .filter(|_| scheduled_attention.is_ok())
                .map(|(_, p)| checks.roster_pin(p))
                .transpose()?,
        })
    }

    /// The `app check --all --json` format (v9 for one roster, v8 with a settings pin,
    /// v7 with a Figma pin, v6 with an ownership pin, v5 with an assignment pin,
    /// v4 with ownership, v3 with counts, v2 with scope alone, else v1).
    pub fn json(&self) -> Value {
        let mut report = json!({
            "kind":"portfolio_check", "version":1, "run_date":self.today.to_string(),
            "ready":self.ready(), "blocked_at":self.scheduled_attention.err(),
            "scheduled_attention":self.scheduled_attention.ok(), "profiles":self.profiles,
        });
        if self.scope_requested {
            report["version"] = json!(2);
            report["scope"] = json!(self.scope);
        }
        if self.counts_requested {
            report["version"] = json!(3);
            report["counts_match"] = match self.scheduled_attention {
                Ok(_)
                | Err(
                    CheckBlocker::Ownership
                    | CheckBlocker::Assignments
                    | CheckBlocker::GrantContinuity
                    | CheckBlocker::FigmaContinuity
                    | CheckBlocker::Settings,
                ) => json!(true),
                Err(CheckBlocker::Counts) => json!(false),
                Err(_) => Value::Null,
            };
        }
        if self.ownership_requested {
            report["version"] = json!(4);
            report["mapped_reconciled"] = match self.scheduled_attention {
                Ok(_)
                | Err(
                    CheckBlocker::Assignments
                    | CheckBlocker::GrantContinuity
                    | CheckBlocker::FigmaContinuity
                    | CheckBlocker::Settings,
                ) => {
                    json!(true)
                }
                Err(CheckBlocker::Ownership) => json!(false),
                Err(_) => Value::Null,
            };
        }
        if self.pin_requested {
            report["version"] = json!(5);
            report["mapped_pin"] = json!(self.mapped_pin);
        }
        if self.ownership_pin_requested {
            report["version"] = json!(6);
            report["ownership_pin"] = json!(self.ownership_pin);
        }
        if self.figma_pin_requested {
            report["version"] = json!(7);
            report["figma_pin"] = json!(self.figma_pin);
        }
        if self.settings_pin_requested {
            report["version"] = json!(8);
            report["settings_pin"] = json!(self.settings_pin);
        }
        if let Some(key) = &self.roster_profile {
            report["version"] = json!(9);
            report["roster_profile"] = json!(key);
            report["roster_pin"] = json!(self.roster_pin);
        }
        report
    }

    pub(crate) fn status<L>(
        entry: &Entry<L>,
        today: Date,
        guard: Option<&ScheduleGuard>,
        checks: &ScheduleChecks,
    ) -> Result<InputStatus, &'static str> {
        let scope = (
            entry.summary.application.clone(),
            entry.summary.workspace.clone(),
        );
        Ok(if guard.is_some_and(|g| g.count_mismatch(&entry.summary)) {
            InputStatus::CountMismatch
        } else if checks.unresolved.contains(&scope) {
            InputStatus::UnresolvedOwnership
        } else if checks.unidentified.contains(&scope) {
            InputStatus::UnidentifiedAssignments
        } else if checks.unbound.contains(&scope) {
            InputStatus::UnboundGrant
        } else if scope.0 == "figma" && checks.incomplete_figma.contains(&scope.1) {
            InputStatus::IncompleteFigma
        } else if checks.rosters.get(&scope).is_some_and(|r| !r.matches()) {
            InputStatus::RosterMismatch
        } else if entry.needs_attention(today)? {
            InputStatus::Attention
        } else {
            InputStatus::Checked
        })
    }

    pub(crate) fn attention(
        profiles: &BTreeMap<String, InputStatus>,
        totals: &Totals,
        checks: &ScheduleChecks,
    ) -> Result<bool, CheckBlocker> {
        if profiles.values().any(|s| *s == InputStatus::CountMismatch) {
            return Err(CheckBlocker::Counts);
        }
        checks.validate().map_err(|(blocker, _)| blocker)?;
        Ok(profiles.values().any(|s| *s == InputStatus::Attention)
            || totals.agreements.values().any(|a| a.billing.is_none()))
    }
}

// Cross-subscription failures need not have a single responsible profile.
pub(in crate::apps) struct EvaluationError {
    pub(in crate::apps) message: &'static str,
    pub(super) subscription: Option<(String, String)>,
    pub(super) blocker: CheckBlocker,
}

impl From<&'static str> for EvaluationError {
    fn from(message: &'static str) -> Self {
        Self {
            message,
            subscription: None,
            blocker: CheckBlocker::Inputs,
        }
    }
}

impl EvaluationError {
    pub(super) fn at(scope: Scope<'_>, message: &'static str) -> Self {
        Self {
            subscription: Some((scope.application.to_owned(), scope.workspace.to_owned())),
            ..message.into()
        }
    }

    pub(super) fn totals(message: &'static str) -> Self {
        Self {
            blocker: CheckBlocker::Totals,
            ..message.into()
        }
    }
}
