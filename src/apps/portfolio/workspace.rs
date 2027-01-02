//! Saved CLI settings and evidence supplied by the host, never read from disk.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{
    Agreement, BySubscription, CheckBlocker, Details, EvaluationError, Figma, FollowUps, History,
    InputStatus, Mapped, MappedPin, Portfolio, PortfolioOwnership, Review, Schedule,
    ScheduleChecks, SchedulePins, ScheduledCheck, SubscriptionIndex,
    document::{Document, Entry, ReviewId, notice_deadline},
    figma_tenant,
};
use crate::Config;
use crate::apps::collector::Scope;
use crate::apps::contracts::invoices::Subscription;
use crate::apps::verification::{ProviderHandoff, Snapshot, snapshot::DirectoryMode};
use crate::apps::{
    ConnectorComparison, ConnectorEvidence, ConnectorExports, ConnectorInput, ConnectorReplay,
    Profile, ReaderCoverage, Source, SourceKind,
    evidence::Policy,
    grants::{
        Authorities, DirectComparison, EntraGroupComparison, EntraRoles, Grants, GroupComparison,
        OktaGroupComparison, OktaUsers, read_grant_file, schema,
    },
    relative, valid_key,
};
use crate::people::{InventoryWindow, delivery_date, fresh_export, parse_export_date};

pub(crate) const ROOT: &str = "seatwise.d";
pub(crate) type Bindings = BTreeMap<String, (Profile, Option<Agreement>)>;
type Inventories<'a> = BTreeMap<&'a str, (Date, &'a [u8])>;

// Check both directions so an omitted profile binding cannot turn a shared
// invoice into a standalone bill, even for a filtered CLI audit.
#[derive(Default)]
pub(crate) struct Agreements {
    pub(crate) terms: BTreeMap<String, Agreement>,
    pub(crate) members: BTreeMap<String, String>,
}

impl Agreements {
    pub(crate) fn insert(&mut self, key: &str, text: &str) -> Result<(), String> {
        let terms: Agreement = toml::from_str(text)
            .map_err(|_| format!("invalid agreement {key}: check TOML and keys"))?;
        terms.validate()?;
        if terms.id != key {
            return Err(format!("agreement ID must match filename {key}.toml"));
        }
        for member in &terms.members {
            if self
                .members
                .insert(member.clone(), key.to_owned())
                .is_some()
            {
                return Err("a subscription cannot belong to two agreements".into());
            }
        }
        self.terms.insert(key.to_owned(), terms);
        Ok(())
    }

    pub(crate) fn resolve(&self, profile: &Profile) -> Result<Option<Agreement>, String> {
        let scope = format!("{}/{}", profile.application, profile.workspace);
        let id = self.members.get(&scope);
        if id != profile.agreement.as_ref() {
            return Err(format!(
                "check shared agreement and profile binding for {scope}"
            ));
        }
        let Some(id) = id else {
            return Ok(None);
        };
        let terms = &self.terms[id];
        let contract = profile
            .contract
            .as_ref()
            .filter(|c| c.currency == terms.currency)
            .ok_or("agreement currency does not match the profile")?;
        terms.check_member(&scope, contract)?;
        Ok(Some(terms.clone()))
    }

    pub(crate) fn bind(&self, profiles: BTreeMap<String, Profile>) -> Result<Bindings, String> {
        let mut index = SubscriptionIndex::default();
        let mut bindings = BTreeMap::new();
        let mut members = 0;
        for (key, profile) in profiles {
            index.include_profile(
                profile.scope(),
                profile.policy.as_ref(),
                profile.contract.as_ref(),
            )?;
            let terms = self.resolve(&profile)?;
            members += usize::from(terms.is_some());
            bindings.insert(key, (profile, terms));
        }
        if members != self.members.len() {
            return Err(
                "missing shared agreement member; check every application/workspace binding".into(),
            );
        }
        Ok(bindings)
    }
}

impl Profile {
    pub(super) fn declared_plan(&self, native: Option<&Config>) -> &str {
        self.policy
            .as_ref()
            .map(|p| p.plan.as_str())
            .or_else(|| native?.figma_plan().map(|plan| plan.as_str()))
            .unwrap_or("unknown")
    }

    pub(super) fn check_saved_links(
        &self,
        settings: &Bindings,
        native: Option<&Config>,
    ) -> Result<(), &'static str> {
        if let Some(cfg) = native {
            self.check_figma_activity(cfg)?;
        }
        for (addon, link) in &self.required_by {
            let (dependent, _) = settings.get(addon).ok_or("missing linked add-on profile")?;
            self.dependent_settings(link, dependent)?;
        }
        Ok(())
    }
}

impl SubscriptionIndex {
    pub(super) fn include_settings<'a>(
        &mut self,
        profile: &'a Profile,
        native: Option<&'a Config>,
    ) -> Result<Scope<'a>, &'static str> {
        let mut scope = profile.scope();
        if let Some(settings) = native {
            scope.account = figma_tenant(settings, scope.account)?;
        }
        self.include_profile(scope, profile.policy.as_ref(), profile.contract.as_ref())?;
        Ok(scope)
    }
}

pub(crate) fn billing_scope<E: From<&'static str>>(
    profiles: &Bindings,
    config: impl Fn(&Path) -> Result<Config, E>,
) -> Result<Vec<Subscription>, E> {
    let mut index = SubscriptionIndex::default();
    let mut subscriptions = Vec::with_capacity(profiles.len());
    for (profile, agreement) in profiles.values() {
        let native = profile.config.as_deref().map(&config).transpose()?;
        let scope = index.include_settings(profile, native.as_ref())?;
        let currency = if let Some(settings) = &native {
            settings.billing().map(|b| b.currency().to_owned())
        } else {
            profile.contract.as_ref().map(|c| c.currency.clone())
        };
        subscriptions.push(Subscription {
            application: profile.application.clone(),
            workspace: profile.workspace.clone(),
            account: scope.account.map(str::to_owned),
            plan: profile
                .policy
                .as_ref()
                .map_or_else(|| "unknown".into(), |p| p.plan.clone()),
            currency,
            agreement: agreement.clone(),
        });
    }
    Ok(subscriptions)
}

/// A private in-memory snapshot of saved profiles and their input files.
///
/// Paths are only keys into the supplied bytes. No file, credential, environment
/// variable or service is consulted. The host must supply the whole workspace,
/// verify source trust and use the actual UTC date when evaluating freshness.
/// Use [`super::History::compare_scope`] with a trusted summary to detect
/// missing or unexpected subscriptions, even when no other profile refers to them.
pub struct Workspace<'a> {
    files: BTreeMap<&'a Path, &'a [u8]>,
    profiles: Bindings,
}

struct DirectoryInputs<'a> {
    profile: &'a Profile,
    inventory: &'a [u8],
    policy: &'a Policy,
    grants: Grants,
}

/// A completed, read-only portfolio run. No file has been written.
pub struct ScheduledAudit {
    /// Private aggregate JSON for `seatwise app history`. No individual records
    /// or review bindings. The host is responsible for safe, create-new storage.
    pub summary_json: Vec<u8>,
    /// Equivalent to exit 3 after a successful `audit --all --scheduled` save.
    /// Includes findings, evidence gaps, withheld quotes and notices due within
    /// 90 days, including overdue notices. This is not an execution error.
    pub needs_attention: bool,
}

enum Run<'a> {
    Audit,
    Pricing(&'a mut super::pricing::Offer, &'a mut ScheduleChecks),
    Scheduled(Option<Date>, &'a mut ScheduleChecks),
    Preview(
        BTreeMap<&'a str, &'a [usize]>,
        Option<Details<'a>>,
        Option<&'a mut ScheduleChecks>,
    ),
    Review(Details<'a>, Option<&'a mut BTreeMap<String, String>>),
}

impl<'a> Workspace<'a> {
    /// Load versioned `seatwise.d/KEY.toml` and `seatwise.d/agreements/ID.toml`
    /// from unique, relative names. Include the CSVs, Figma policy and all
    /// dependencies under their configured names. For a `grant_inbox`, supply
    /// `DIR/YYYY-MM-DD/NAME.csv` for each grant and impact file. Profile scopes and shared
    /// invoice bindings must be complete. Evidence is read at audit time.
    /// Profiles, agreements and Figma policies are limited to 1 MiB each.
    /// Each inventory and grant CSV is limited to 64 MiB.
    pub fn from_files(
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self, String> {
        let mut inputs = BTreeMap::new();
        let mut profiles = BTreeMap::new();
        let mut agreements = Agreements::default();
        let root = Path::new(ROOT);
        let shared = root.join("agreements");
        for (name, bytes) in files {
            let path = relative(Path::new(name));
            if path.as_os_str().is_empty()
                || !path.components().all(|c| matches!(c, Component::Normal(_)))
                || inputs.insert(path, bytes).is_some()
            {
                return Err("expected unique relative workspace file names".into());
            }
            if path.extension().is_none_or(|e| e != "toml")
                || !matches!(path.parent(), Some(p) if p == root || p == shared)
            {
                continue;
            }
            let key = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|k| valid_key(k))
                .ok_or("invalid profile or agreement filename")?;
            crate::artifact::check_settings_size(bytes)?;
            let text =
                std::str::from_utf8(bytes).map_err(|_| "expected UTF-8 workspace settings")?;
            if path.parent() == Some(root) {
                profiles.insert(key.to_owned(), Profile::parse(key, text)?);
            } else {
                agreements.insert(key, text)?;
            }
        }
        if profiles.is_empty() {
            return Err("no application profiles in seatwise.d".into());
        }
        Ok(Self {
            files: inputs,
            profiles: agreements.bind(profiles)?,
        })
    }

    /// Local keys and declared subscription scopes in key order. Keep account IDs
    /// private. Figma policies can supply a tenant not present in the profile.
    pub fn profiles(&self) -> impl Iterator<Item = (&str, Scope<'_>)> {
        self.profiles
            .iter()
            .map(|(key, (p, _))| (key.as_str(), p.scope()))
    }

    /// Plan evidence collection across all profiles, including Figma policies
    /// and shared edition restrictions. Does not open any inventories.
    pub fn collection_plan(&self) -> Result<super::CollectionPlan<'_>, &'static str> {
        super::CollectionPlan::from_profiles(&self.profiles, |path| self.figma_config(path))
    }

    /// Plan the inventory dates and collection options for a scheduled audit.
    /// Pass the UTC run date and optionally the exact export day required by
    /// the job. Does not inspect deliveries or establish audit readiness.
    pub fn collection_calendar(
        &self,
        today: Date,
        expected: Option<Date>,
    ) -> Result<super::CollectionCalendar<'_>, &'static str> {
        self.collection_plan()?
            .calendar(&self.profiles, today, expected)
    }

    /// Mapped source choices with the saved ownership and linked-ID requirements.
    /// Figma requires the separate People workflow.
    pub fn sources(&self, key: &str) -> Result<Vec<Source<'_>>, &'static str> {
        let (p, _) = self.profiles.get(key).ok_or("unknown profile")?;
        p.sources()
    }

    /// Private `signals-v2` collection specification bytes and SHA-256, without
    /// opening a roster. See [`Scope::collector_spec`] and [`Self::sources`].
    pub fn collector_spec(&self, key: &str) -> Result<(Vec<u8>, String), &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.collector_spec()
    }

    /// Configured [`grants-v1`](schema::FORMAT) layouts for a mapped profile,
    /// including separate access checks but never post-change observations.
    /// An empty list means no independent grants are configured, not that
    /// the application is free of upstream dependencies.
    pub fn grant_inputs(&self, key: &str) -> Result<Vec<schema::Input>, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        if profile.policy.is_none() {
            return Err("use the native Figma People workflow");
        }
        Ok(profile.grant_inputs())
    }

    /// Compare all independently managed mapped assignments with their grant
    /// exports and any required direct IdP reports. Supply all profiles, including
    /// those without independent evidence.
    /// Dated CSVs may be historical; inboxes must be fresh. No impact checks,
    /// Figma policies, commercial evidence or proposed changes are evaluated.
    pub fn ownership(&self, today: Date) -> Result<PortfolioOwnership, String> {
        PortfolioOwnership::compare(
            self.profiles.iter().map(|(key, (p, _))| (key.as_str(), p)),
            |p| {
                self.inventory(p, today, InventoryWindow::Historical)
                    .map_err(|(_, e)| e)
            },
            |path, _| self.file(path),
        )
    }

    /// Check one saved inventory against [direct Entra roles](Grants::compare_entra_roles).
    /// Include every profile and grant source, even those outside the subscription.
    /// Dated inventories may be historical; inboxes must be fresh as of `today` UTC.
    pub fn compare_entra_roles(
        &self,
        key: &str,
        today: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<EntraRoles, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs.profile.check_direct_map(mapping_toml)?;
        inputs.grants.compare_entra_roles(
            inputs.profile.scope(),
            inputs.inventory,
            inputs.policy,
            inputs.grants.date,
            mapping_toml,
            report_json,
        )
    }

    /// Check [Entra group assignments](Grants::compare_entra_groups) and direct
    /// members. The same scope and freshness rules as [`Self::compare_entra_roles`]
    /// apply. A group report cannot replace a required personal assignment check.
    pub fn compare_entra_groups(
        &self,
        key: &str,
        today: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<EntraGroupComparison, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs.profile.check_group_map(mapping_toml)?;
        inputs.grants.compare_entra_groups(
            inputs.profile.scope(),
            inputs.inventory,
            inputs.policy,
            inputs.grants.date,
            mapping_toml,
            report_json,
        )
    }

    /// Check one saved inventory against [direct Okta app users](Grants::compare_okta_users).
    /// The same scope and freshness requirements as [`Self::compare_entra_roles`] apply.
    pub fn compare_okta_users(
        &self,
        key: &str,
        today: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<OktaUsers, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs.profile.check_direct_map(mapping_toml)?;
        inputs.grants.compare_okta_users(
            inputs.profile.scope(),
            inputs.inventory,
            inputs.policy,
            inputs.grants.date,
            mapping_toml,
            report_json,
        )
    }

    /// Check [Okta group assignments](Grants::compare_okta_groups) and linked
    /// accounts. The same scope and freshness requirements as
    /// [`Self::compare_okta_users`] apply. A group report cannot replace a direct check.
    pub fn compare_okta_groups(
        &self,
        key: &str,
        today: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<OktaGroupComparison, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs.profile.check_group_map(mapping_toml)?;
        inputs.grants.compare_okta_groups(
            inputs.profile.scope(),
            inputs.inventory,
            inputs.policy,
            inputs.grants.date,
            mapping_toml,
            report_json,
        )
    }

    /// Diagnose the exact map and report required by a saved `direct_check`.
    /// Like [`Self::compare_entra_roles`], check all grant sources. Disagreement
    /// returns counts; absent settings, invalid evidence or a bad pin return an error.
    pub fn compare_saved_direct(
        &self,
        key: &str,
        today: Date,
    ) -> Result<DirectComparison, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs
            .profile
            .compare_saved_direct(&inputs.grants, inputs.inventory, |path, _| self.file(path))
    }

    /// Diagnose a saved `group_check` using the pinned role map and same-day
    /// Entra group report. Return counts even when disagreement blocks an audit.
    /// As with [`Self::compare_entra_groups`], supply all profiles and grant sources.
    pub fn compare_saved_groups(
        &self,
        key: &str,
        today: Date,
    ) -> Result<EntraGroupComparison, &'static str> {
        match self.compare_saved_group_assignments(key, today)? {
            GroupComparison::Entra(counts) => Ok(counts),
            GroupComparison::Okta(_) => Err("use compare_saved_group_assignments for Okta"),
        }
    }

    /// Diagnose the configured `group_check` for either Entra or Okta. Like
    /// [`Self::compare_saved_direct`], return counts even when disagreement
    /// blocks an audit. Supply all profiles, inventories and grant exports.
    pub fn compare_saved_group_assignments(
        &self,
        key: &str,
        today: Date,
    ) -> Result<GroupComparison, &'static str> {
        let inputs = self.directory_inputs(key, today)?;
        inputs
            .profile
            .compare_saved_groups(&inputs.grants, inputs.inventory, |path, _| self.file(path))
    }

    /// Prepare private group or direct routing after also checking an independently
    /// pinned Okta or Entra report for everyone. Supply the original guarded
    /// workspace, today's pinned directory snapshot and three fresh exports.
    /// Provider bindings and app-user statuses must still match the original report.
    /// The routing bytes retain the two-export format for replay. Keep the provider
    /// report and its lowercase SHA-256 separately. No access change is authorized.
    /// Use [`Self::provider_handoff`] to retain a combined evidence pin as well.
    pub fn provider_review(
        &self,
        today: Date,
        snapshot: &Snapshot,
        before_app: &[u8],
        before_directory: &[u8],
        before_provider: &[u8],
        provider_sha256: &str,
    ) -> Result<serde_json::Value, String> {
        self.provider_handoff(
            today,
            snapshot,
            before_app,
            before_directory,
            before_provider,
            provider_sha256,
        )
        .map(|(routing, _)| routing)
    }

    /// Run [`Self::provider_review`] and return the same portable routing with
    /// separate pins for the routing and its exact provider evidence. Record
    /// both pins independently before handing the routing to an administrator.
    pub fn provider_handoff(
        &self,
        today: Date,
        snapshot: &Snapshot,
        before_app: &[u8],
        before_directory: &[u8],
        before_provider: &[u8],
        provider_sha256: &str,
    ) -> Result<(serde_json::Value, ProviderHandoff), String> {
        let (key, original, mode) =
            snapshot.provider_binding(today, before_provider, provider_sha256)?;
        let mut ids = BTreeMap::new();
        self.review_with_ids(today, Some(&mut ids))?;
        if ids.get(key).map(String::as_str) != Some(original) {
            return Err("the directory profile or its reviewed evidence changed".into());
        }
        let inputs = self.directory_inputs(key, today)?;
        let map_sha256 = mode.require_provider_before(
            inputs.profile,
            &inputs.grants,
            inputs.inventory,
            before_provider,
            |path, _| self.file(path),
        )?;
        let routing = match mode {
            DirectoryMode::Groups => {
                snapshot.checked_group_review(today, before_app, before_directory)?
            }
            DirectoryMode::Direct => {
                snapshot.checked_direct_review(today, before_app, before_directory)?
            }
        };
        let pins = ProviderHandoff::new(&routing, map_sha256, provider_sha256)?;
        Ok((routing, pins))
    }

    pub(in crate::apps) fn reviewed_workflow_grants(
        &self,
        key: &str,
        today: Date,
    ) -> Result<Grants, &'static str> {
        use crate::apps::grants::{FlatSource, Source};
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        let Some(source @ Source::Flat(FlatSource::Bound { .. })) = &profile.grants else {
            return Err("workflow execution requires a bound-flat profile");
        };
        if profile.access_checks.is_some() {
            return Err(
                "workflow execution requires a bound-flat profile without other grant sources",
            );
        }
        source.read_export(
            Some(profile.scope()),
            today,
            profile.grant_inbox.as_deref(),
            |path, _| self.file(path),
        )
    }

    fn directory_inputs(
        &self,
        key: &str,
        today: Date,
    ) -> Result<DirectoryInputs<'_>, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        let policy = profile
            .policy
            .as_ref()
            .ok_or("use the native Figma People workflow")?;
        let source = profile.grants.as_ref().ok_or("missing grant evidence")?;
        let (date, inventory) = self
            .inventory(profile, today, InventoryWindow::Historical)
            .map_err(|(_, e)| e)?;
        let scope = profile.scope();
        let inbox = profile.grant_inbox.as_deref();
        let grants = source.read_export(Some(scope), date, inbox, |path, _| self.file(path))?;
        let index = self.other_authorities(today, date, |_, p, day| {
            p.grants.as_ref() == Some(source) && p.grant_inbox.as_deref() == inbox && day == date
        })?;
        index.check(scope, Some(&grants))?;
        Ok(DirectoryInputs {
            profile,
            inventory,
            policy,
            grants,
        })
    }

    // A separate export can still claim the subscription under review.
    // Check it without requiring the other application's roster or billing.
    fn other_authorities(
        &self,
        today: Date,
        date: Date,
        included: impl Fn(&str, &Profile, Date) -> bool,
    ) -> Result<Authorities, &'static str> {
        let mut index = Authorities::default();
        let mut seen = BTreeSet::new();
        for (key, (p, _)) in &self.profiles {
            let Some(other) = &p.grants else { continue };
            let other_day = p.coverage_day(date, |dir| {
                Ok(self
                    .latest_delivery(relative(dir), today)?
                    .map(|(day, _)| day))
            })?;
            let dir = p.grant_inbox.as_deref();
            if !included(key, p, other_day) && seen.insert((other, dir, other_day)) {
                index.record(&other.read_export(None, other_day, dir, |path, _| self.file(path))?);
            }
        }
        Ok(index)
    }

    /// Join a collector or native file from [`Self::sources`] to a trusted roster
    /// and recheck the resulting inventory against the saved mapping. The host
    /// must confirm the actual nonfuture UTC date, period, source and account.
    /// Returns private CSV bytes for a new snapshot; never updates this one.
    /// The roster, report and resulting inventory must each fit within 64 MiB.
    /// Does not check independent grants, other profiles or scheduling freshness.
    pub fn import_report(
        &self,
        key: &str,
        kind: SourceKind,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        let csv = profile.import_report(kind, roster, report, date, period)?;
        profile.check_import(&csv, date)?;
        Ok(csv)
    }

    /// Reconcile a Microsoft 365 E3 or E5 license export and a Graph active
    /// user detail CSV against one roster. Check tenant, principal continuity
    /// and actual coverage independently. All three inputs must cover `date`.
    /// Each file, including the joined inventory, is limited to 64 MiB.
    /// Leave the four service dates blank or supply matching values. Other
    /// suite use always comes from the roster. See [`Source::graph_usage_periods`].
    pub fn import_microsoft_suite(
        &self,
        key: &str,
        roster: &[u8],
        licenses: &[u8],
        usage: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.import_microsoft_suite(roster, licenses, usage, date, period)
    }

    /// Compare Graph active user detail CSVs `[reference, candidate]` for one
    /// frozen Microsoft 365 E3 or E5 roster and license JSON. Both reports must
    /// meet [`Self::import_microsoft_suite`] requirements. Only normalized
    /// fields for licensed users are compared, including protected users.
    pub fn compare_microsoft_usage(
        &self,
        key: &str,
        roster: &[u8],
        licenses: &[u8],
        reports: [&[u8]; 2],
        date: Date,
        period: u32,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_microsoft_usage(roster, licenses, reports, date, period)
    }

    /// Compare offline connector outputs for one profile against an independently
    /// trusted reference from the same snapshot. Supply the original roster and
    /// real UTC export date. Saved inventories, grant paths and other profiles
    /// are not consulted. No individual evidence is returned.
    pub fn compare_connector(
        &self,
        key: &str,
        input: ConnectorInput,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_connector(input, roster, reference, candidate, date)
    }

    /// Capture or require a frozen reference when repeating a connector comparison.
    /// Supply `None` to capture, or a separately reviewed SHA-256 to fail closed on
    /// changes to the roster, reference, common evidence, scope or mapped policy.
    /// Only the candidate may change. Neither export is authenticated.
    pub fn replay_connector(
        &self,
        key: &str,
        roster: &[u8],
        exports: ConnectorExports<'_>,
        date: Date,
        expected_reference: Option<&str>,
    ) -> Result<ConnectorReplay, &'static str> {
        let (replay, _) =
            self.replay_connector_with_coverage(key, roster, exports, date, expected_reference)?;
        Ok(replay)
    }

    /// Like [`Self::replay_connector`], with counts of known and missing observations
    /// for `api` and `native-to-api`. Other comparisons return `None` for coverage.
    /// Equal exports can have no known activity dates.
    pub fn replay_connector_with_coverage(
        &self,
        key: &str,
        roster: &[u8],
        exports: ConnectorExports<'_>,
        date: Date,
        expected_reference: Option<&str>,
    ) -> Result<(ConnectorReplay, Option<ReaderCoverage>), &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        exports.replay(profile, roster, date, expected_reference)
    }

    /// Capture or check the exact connector inputs **and** aggregate findings.
    /// To freeze a new candidate, pass a reviewed reference pin if available and
    /// `None` for `expected_comparison`. To reproduce it, pass the independently
    /// retained comparison pin. A match does not authenticate either export.
    pub fn connector_evidence(
        &self,
        key: &str,
        roster: &[u8],
        exports: ConnectorExports<'_>,
        date: Date,
        expected_reference: Option<&str>,
        expected_comparison: Option<&str>,
    ) -> Result<ConnectorEvidence, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        exports.evidence(
            profile,
            roster,
            date,
            expected_reference,
            expected_comparison,
        )
    }

    /// Compare two saved `app fetch` CSVs from the same snapshot and original
    /// roster, including protected assignments. Supply the original UTC export
    /// date, not today's date for an older snapshot. Neither file is authenticated;
    /// verify the workspace, coverage and reference independently. No live reads.
    pub fn compare_reader(
        &self,
        key: &str,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_reader(roster, reference, candidate, date, None)
    }

    /// Compare an independent native report with a saved `app fetch` CSV for
    /// the same UTC snapshot. Use [`Source::reader_reference`] to select the
    /// common roster and report format, then [`Source::check_reader_period`]
    /// to check the required coverage. No vendor requests.
    /// Excludes Workspace service events and pending GitHub Copilot cancellations.
    pub fn compare_native_to_reader(
        &self,
        key: &str,
        roster: &[u8],
        report: &[u8],
        candidate: &[u8],
        date: Date,
        period: u32,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_reader(roster, report, candidate, date, Some(period))
    }

    /// Compare a trusted `signals-v1` reference against a `signals-v2` candidate
    /// before pinning the profile. Both must cover the same original roster,
    /// UTC date and period. Only the validated version marker is excluded.
    /// A match cannot establish how the legacy collector interpreted each date.
    pub fn compare_collector_upgrade(
        &self,
        key: &str,
        roster: &[u8],
        reference: &[u8],
        candidate: &[u8],
        date: Date,
        period: u32,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_collector_upgrade(roster, reference, candidate, date, period)
    }

    /// Compare two complete directory connector outputs for one frozen roster.
    /// Key each map by the configured [`Self::grant_inputs`] layout names, without
    /// extensions, excluding access checks. Include unselected subscriptions,
    /// nested groups and any configured flat supplement. The host must supply
    /// the actual nonfuture UTC date and independently check the reference.
    pub fn compare_directory<B: AsRef<[u8]>>(
        &self,
        key: &str,
        roster: &[u8],
        reference: &BTreeMap<&str, B>,
        candidate: &BTreeMap<&str, B>,
        date: Date,
    ) -> Result<ConnectorComparison, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        profile.compare_directory(roster, reference, candidate, date)
    }

    /// List saved commercial terms without inventories, usage or account IDs.
    /// Supply all Figma policies to check the effective subscription scope.
    pub fn contract_register(&self) -> Result<super::ContractRegister<'_>, &'static str> {
        super::ContractRegister::from_profiles(&self.profiles, |path| self.figma_config(path))
    }

    /// Prepare private TOML for [`Self::compare_pricing`] from saved rates
    /// without inventories. Set `agreement` to copy shared charges and any
    /// quantity pool instead of one member's rates. Never includes the policy.
    pub fn pricing_template(&self, key: &str, agreement: bool) -> Result<String, &'static str> {
        super::pricing::Offer::template(&self.profiles, key, agreement, |path| {
            self.figma_config(path)
        })
        .map(|(text, _)| text)
    }

    /// Compare replacement `[contract]`, Figma `[billing]` or shared `[agreement]`
    /// pricing TOML for one profile. Shared offers require the existing ID and
    /// currency, both monthly amounts and any proposed quantity commitment.
    /// Use the saved invoice group, meter readings, inventories and all proposals.
    /// Fixed inventories may be historical. Supply every invoice member's evidence
    /// plus linked add-ons, same-account editions and configured grant exports.
    /// Unrelated inventories and other invoices' usage statements are not required.
    /// No terms are saved.
    pub fn compare_pricing(
        &self,
        today: Date,
        key: &str,
        terms: &str,
    ) -> Result<super::ContractComparison, String> {
        self.price_offer(today, key, terms, false)
    }

    /// Compare the same offers as [`Self::compare_pricing`] but retain every
    /// assignment. Unused prepaid stock can still be resized at renewal.
    pub fn compare_pricing_unchanged(
        &self,
        today: Date,
        key: &str,
        terms: &str,
    ) -> Result<super::ContractComparison, String> {
        self.price_offer(today, key, terms, true)
    }

    /// Compare historical peak charges on one vendor CSV (up to 64 MiB), without
    /// inventories. The replacement `[contract]` must retain the currency, term
    /// start, frequency and true-up tiers. Only overages are priced here; use
    /// [`Self::compare_pricing`] separately for recurring costs.
    pub fn compare_peak_pricing(
        &self,
        today: Date,
        key: &str,
        terms: &str,
        statement: &[u8],
    ) -> Result<super::PeakComparison, &'static str> {
        crate::apps::check_evidence_size(statement)?;
        super::pricing::Offer::parse(&self.profiles, key, terms, true)?.compare_peaks(
            &self.profiles,
            today,
            statement,
        )
    }

    /// Rebuild a complete fresh proposal audit and compare invoice prices for
    /// accepted decisions only. Pending, declined and Figma assignments stay
    /// unchanged. Recheck all evidence, including subscriptions on other bills.
    /// This returns a forecast, not an approval or a worklist.
    pub fn compare_decision_pricing(
        &self,
        today: Date,
        key: &str,
        terms: &str,
        review: super::PricingReview<'_>,
    ) -> Result<super::ContractComparison, String> {
        let sheet =
            super::decisions::DecisionSheet::parse_pinned(review.response, review.sheet_sha256)?;
        if self.profiles().any(|(_, s)| s.application == "figma") != review.hold_figma {
            return Err("hold Figma unchanged exactly when the workspace includes Figma".into());
        }
        let mut offer = super::pricing::Offer::parse(&self.profiles, key, terms, false)?;
        let portfolio = self.decision_scenario(
            today,
            review.audit_json,
            &sheet,
            review.include_access_loss,
            Some(Details::Pricing(&mut offer)),
        )?;
        Ok(offer
            .reviewed(&sheet, review.sheet_sha256, review.hold_figma)
            .finish(&portfolio.subscriptions)?)
    }

    fn price_offer(
        &self,
        today: Date,
        key: &str,
        terms: &str,
        unchanged: bool,
    ) -> Result<super::ContractComparison, String> {
        let mut offer = super::pricing::Offer::parse(&self.profiles, key, terms, unchanged)?;
        let mut checks = ScheduleChecks::default();
        let portfolio = self.evaluate(today, Run::Pricing(&mut offer, &mut checks))?;
        checks.validate().map_err(|(_, message)| message)?;
        Ok(offer.finish(&portfolio.subscriptions)?)
    }

    /// Private inputs for [`crate::apps::contracts::invoices::reconcile`] or
    /// [`crate::apps::contracts::invoices::Snapshot::capture`]. Includes effective
    /// vendor account identifiers. Reads Figma policies but not inventories.
    pub fn billing_scope(&self) -> Result<Vec<Subscription>, &'static str> {
        billing_scope(&self.profiles, |path| self.figma_config(path))
    }

    /// Notice dates from profile and agreement settings only. `None` includes
    /// every deadline. A window always includes overdue and due-today notices.
    pub fn renewals(
        &self,
        today: Date,
        within: Option<u16>,
    ) -> Result<super::Notices, &'static str> {
        super::Notices::from_profiles(&self.profiles, today, within)
    }

    /// Capture a private notice pin with `None`, or require the reviewed pin
    /// with `Some`. Covers all profiles and shared renewal terms, even outside
    /// the window. Does not read inventories or follow Figma policy paths.
    pub fn renewals_with_pin(
        &self,
        today: Date,
        within_days: u16,
        expected: Option<&str>,
    ) -> Result<super::Notices, &'static str> {
        super::Notices::with_pin(&self.profiles, today, within_days, expected)
    }

    /// Recheck the original audit and full response as in [`Self::preview_decisions`],
    /// retaining notice dates for [`super::DecisionForecast::renewal_outlook`].
    /// Verify the response bytes independently. No access or billing changes are made.
    pub fn decision_forecast(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &super::decisions::DecisionSheet,
        include_access_loss: bool,
    ) -> Result<super::DecisionForecast, String> {
        let portfolio = self.preview_decisions(today, audit_json, sheet, include_access_loss)?;
        Ok(super::DecisionForecast(
            self.summary_document(portfolio, today)?,
        ))
    }

    /// Recheck the full proposal audit and decision sheet, then vary only the
    /// accepted changes for one mapped profile and source tier. Requires a priced
    /// invoice and no accepted access loss. Figma always stays unchanged. Verify
    /// the response independently; these estimates do not change the sheet.
    pub fn compare_quantities(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &super::decisions::DecisionSheet,
        key: &str,
        license: &str,
    ) -> Result<super::QuantityComparison, String> {
        let mix = self.compare_quantity_mix(today, audit_json, sheet, key, &[license])?;
        mix.require_all()?;
        Ok(mix.single()?.comparison)
    }

    /// Recheck the same inputs as [`Self::compare_quantities`], but report
    /// quantities above allocation limits separately. Holding this tier at
    /// zero must be feasible. Any other pricing failure stops the comparison.
    /// This never selects people, edits decisions or approves changes.
    pub fn compare_feasible_quantities(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &super::decisions::DecisionSheet,
        key: &str,
        license: &str,
    ) -> Result<super::FeasibleQuantities, String> {
        Ok(self
            .compare_quantity_mix(today, audit_json, sheet, key, &[license])?
            .single()?)
    }

    /// Vary accepted counts on distinct source tiers of one mapped profile together.
    /// Rechecks the same evidence as [`Self::compare_feasible_quantities`]. Each
    /// tier needs an acceptance. At most 4096 combinations, including all zeros,
    /// are allowed. Counts follow `licenses` order. No changes are authorized.
    pub fn compare_quantity_mix(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &super::decisions::DecisionSheet,
        key: &str,
        licenses: &[&str],
    ) -> Result<super::QuantityMix, String> {
        Ok(self
            .compare_invoice_mix(today, audit_json, sheet, &[(key, licenses)])?
            .comparison)
    }

    /// Compare accepted counts across subscriptions on one complete invoice.
    ///
    /// Supply distinct profile keys with their source tiers in the desired order.
    /// Multiple profiles must share an agreement. The 4096-combination limit and
    /// review checks in [`Self::compare_quantity_mix`] apply to the entire request.
    /// Counts never move prepaid seats between subscriptions or select people.
    pub fn compare_invoice_mix(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &super::decisions::DecisionSheet,
        requested: &[(&str, &[&str])],
    ) -> Result<super::InvoiceMix, String> {
        let mut inputs = BTreeMap::new();
        for &(key, _) in requested {
            let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
            inputs.insert(
                (profile.application.clone(), profile.workspace.clone()),
                None,
            );
        }
        let portfolio = self.decision_scenario(
            today,
            audit_json,
            sheet,
            false,
            Some(Details::Quantities(&mut inputs)),
        )?;
        let mut members = Vec::new();
        for &(key, licenses) in requested {
            let profile = &self.profiles[key].0;
            let summary = portfolio
                .subscriptions
                .iter()
                .find(|s| s.application == profile.application && s.workspace == profile.workspace)
                .ok_or("missing subscription")?;
            members.push(super::QuantityMember {
                key,
                licenses: licenses.to_vec(),
                contract: profile
                    .contract
                    .as_ref()
                    .ok_or("expected a mapped profile with a contract")?,
                accepted: inputs[&(profile.application.clone(), profile.workspace.clone())]
                    .as_ref()
                    .ok_or("expected a mapped subscription")?,
                summary,
            });
        }
        Ok(super::InvoiceMix::checked(
            &members,
            sheet,
            portfolio.subscriptions.iter(),
        )?)
    }

    /// Audit every saved subscription. Fixed exports may be historical; inboxes
    /// require a delivery on the supplied UTC day or the preceding day.
    pub fn audit(&self, today: Date) -> Result<Portfolio, String> {
        self.evaluate(today, Run::Audit)
    }

    /// Produce the CLI's aggregate scheduled report from a complete snapshot.
    /// All inventories must be from today or yesterday UTC and match any
    /// `scheduled_day` and `scheduled_roster_sha256` set on the profile. Invalid inputs fail the whole run;
    /// no partial report or manual worklist is returned.
    pub fn scheduled(&self, today: Date) -> Result<ScheduledAudit, String> {
        self.run_schedule(today, Schedule::default())
    }

    /// Like [`Self::scheduled`], but every selected export must also match
    /// `expected` (today or yesterday UTC). An inbox still selects its newest
    /// fresh delivery; a mismatch never causes fallback to an older file.
    pub fn scheduled_for(&self, today: Date, expected: Date) -> Result<ScheduledAudit, String> {
        self.run_schedule(
            today,
            Schedule {
                expected_date: Some(expected),
                ..Schedule::default()
            },
        )
    }

    /// Require the latest trusted summary's subscription set and exact audited,
    /// excluded and quarantined counts per subscription. Does not compare identities.
    /// The optional date further restricts the allowed fresh inventories.
    pub fn scheduled_with_counts(
        &self,
        today: Date,
        expected: Option<Date>,
        reference: &History,
    ) -> Result<ScheduledAudit, String> {
        self.run_schedule(
            today,
            Schedule {
                expected_date: expected,
                reference: Some(reference),
                expect_counts: true,
                ..Schedule::default()
            },
        )
    }

    /// Check saved inputs without returning an audit. Supply the actual UTC day,
    /// optionally one required export date and a trusted nonempty scope history.
    /// Check every delivery before joining any evidence. A failed join leaves
    /// other fresh inputs unconfirmed, never evaluated as a smaller portfolio.
    /// Invalid profile declarations already fail [`Self::from_files`].
    pub fn check_scheduled(
        &self,
        today: Date,
        expected: Option<Date>,
        reference: Option<&History>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule(
            today,
            Schedule {
                expected_date: expected,
                reference,
                ..Schedule::default()
            },
        )
    }

    /// Rehearse [`Self::scheduled_with_counts`] without returning a portfolio.
    /// A mismatch identifies the local profile but never discloses its counts.
    pub fn check_scheduled_counts(
        &self,
        today: Date,
        expected: Option<Date>,
        reference: &History,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule(
            today,
            Schedule {
                expected_date: expected,
                reference: Some(reference),
                expect_counts: true,
                ..Schedule::default()
            },
        )
    }

    /// Rehearse the same fresh inventory, reference and assignment requirements
    /// as [`Self::run_schedule`]. No forecasts or personal records are returned.
    pub fn check_schedule(
        &self,
        today: Date,
        schedule: Schedule<'_>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule_with_pins(today, schedule, SchedulePins::default())
    }

    /// Rehearse a schedule with mapped assignment continuity. Pass `None` to
    /// obtain a private [`ScheduledCheck::mapped_pin`] for independently reviewed
    /// inputs, or `Some(pin)` to compare without revealing a replacement.
    /// All mapped profiles need bound accounts and stable user IDs. Excludes Figma.
    pub fn check_schedule_with_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: Option<&str>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped: Some(MappedPin::Assignments(expected)),
                ..Default::default()
            },
        )
    }

    /// Pin both mapped assignments and their independently reconciled grants.
    /// Pass `None` to capture [`ScheduledCheck::ownership_pin`] or `Some(pin)`
    /// to compare. Requires directory or bound-flat evidence, even for keeps.
    /// Configured provider checks also bind the map and normalized assignments.
    /// Like [`Self::check_schedule_with_pin`], this excludes Figma.
    pub fn check_schedule_with_ownership_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: Option<&str>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped: Some(MappedPin::Ownership(expected)),
                ..Default::default()
            },
        )
    }

    /// Check every Figma subscription against a reviewed digest, or pass `None`
    /// to capture [`ScheduledCheck::figma_pin`]. Requires verified same-day
    /// directories, bound tenants and known membership, seat and protection data.
    /// Optionally check or capture mapped continuity on the very same inputs.
    pub fn check_schedule_with_figma_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: Option<&str>,
        mapped: Option<MappedPin<Option<&str>>>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped,
                figma: Some(expected),
                ..Default::default()
            },
        )
    }

    /// Check or capture any combination of settings, Figma and mapped pins.
    /// For example, `SchedulePins { settings: Some(None), ..Default::default() }`
    /// captures a private [`ScheduledCheck::settings_pin`] only if ready.
    /// Settings include configured paths and exact Figma policy bytes, but
    /// not daily inventory dates, usage, directory or assignment evidence.
    pub fn check_schedule_with_pins(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        pins: SchedulePins<Option<&str>>,
    ) -> Result<ScheduledCheck, &'static str> {
        self.check_inputs(today, schedule, pins, None)
    }

    /// Request one subscription's private assignment pin from a complete
    /// scheduled check. An unrelated profile need not have stable IDs unless
    /// a separate guard requires them. Never adopt a pin without independent review.
    pub fn check_schedule_with_roster_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        pins: SchedulePins<Option<&str>>,
        key: &str,
    ) -> Result<ScheduledCheck, &'static str> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown roster profile")?;
        self.check_inputs(today, schedule, pins, Some((key, profile)))
    }

    fn check_inputs(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        pins: SchedulePins<Option<&str>>,
        roster: Option<(&str, &Profile)>,
    ) -> Result<ScheduledCheck, &'static str> {
        let mut checks = ScheduleChecks::new(schedule.require_ownership, pins)?;
        if let Some((_, p)) = roster {
            checks.track_roster(p, true);
        }
        let guard = schedule.guard(today, self.profiles().map(|(_, scope)| scope))?;
        let expected = schedule.expected_date;
        let mut profiles = BTreeMap::new();
        let mut inventories = Inventories::new();
        for (key, (profile, _)) in &self.profiles {
            let status = match self.inventory(profile, today, profile.scheduled_window(expected)) {
                Ok(input) => {
                    inventories.insert(key, input);
                    InputStatus::InputOnly
                }
                Err((status, _)) => status,
            };
            profiles.insert(key.clone(), status);
        }
        let scheduled_attention = if guard.as_ref().is_some_and(|g| !g.scope.matches()) {
            Err(CheckBlocker::Scope)
        } else if inventories.len() != profiles.len() {
            Err(CheckBlocker::Inputs)
        } else {
            match self.evaluate_inputs(today, &inventories, Run::Scheduled(expected, &mut checks)) {
                Ok(portfolio) => {
                    let report = self.summary_document(portfolio, today)?;
                    for (key, entry) in report.reports {
                        let status =
                            ScheduledCheck::status(&entry, today, guard.as_ref(), &checks)?;
                        profiles.insert(key, status);
                    }
                    ScheduledCheck::attention(&profiles, &report.totals, &checks)
                }
                Err(error) => {
                    if let Some(key) = self.failed_profile(&error) {
                        profiles.insert(key.to_owned(), InputStatus::InvalidEvidence);
                    }
                    Err(error.blocker)
                }
            }
        };
        ScheduledCheck::new(
            today,
            profiles,
            guard,
            schedule.reference.map(|_| schedule.expect_counts),
            &checks,
            scheduled_attention,
            roster,
        )
    }

    /// Run one offline scheduled audit with all supplied requirements on the
    /// same evidence. An unmet requirement returns no partial report.
    pub fn run_schedule(
        &self,
        today: Date,
        schedule: Schedule<'_>,
    ) -> Result<ScheduledAudit, String> {
        self.run_schedule_with_pins(today, schedule, SchedulePins::default())
    }

    /// Run the schedule only if every mapped assignment still matches a
    /// previously reviewed [`Self::check_schedule_with_pin`] digest. This does
    /// not pin Figma People, activity evidence, policy rules or grant ownership.
    pub fn run_schedule_with_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: &str,
    ) -> Result<ScheduledAudit, String> {
        self.run_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped: Some(MappedPin::Assignments(expected)),
                ..Default::default()
            },
        )
    }

    /// Require both assignments and grants to match the independently reviewed
    /// [`Self::check_schedule_with_ownership_pin`] digest before returning a report.
    pub fn run_schedule_with_ownership_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: &str,
    ) -> Result<ScheduledAudit, String> {
        self.run_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped: Some(MappedPin::Ownership(expected)),
                ..Default::default()
            },
        )
    }

    /// Require Figma continuity and optionally mapped continuity before returning
    /// a report. Supply independently reviewed pins, not newly calculated ones.
    pub fn run_schedule_with_figma_pin(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        expected: &str,
        mapped: Option<MappedPin<&str>>,
    ) -> Result<ScheduledAudit, String> {
        self.run_schedule_with_pins(
            today,
            schedule,
            SchedulePins {
                mapped,
                figma: Some(expected),
                ..Default::default()
            },
        )
    }

    /// Recheck every supplied digest on the actual scheduled inputs. A failed
    /// guard returns no forecast. Keep the reviewed pins separate from deliveries.
    pub fn run_schedule_with_pins(
        &self,
        today: Date,
        schedule: Schedule<'_>,
        pins: SchedulePins<&str>,
    ) -> Result<ScheduledAudit, String> {
        let guard = schedule.guard(today, self.profiles().map(|(_, scope)| scope))?;
        if guard.as_ref().is_some_and(|g| !g.scope.matches()) {
            return Err("portfolio scope changed".into());
        }
        let mut checks = ScheduleChecks::new(schedule.require_ownership, pins.expectations())?;
        let portfolio =
            self.evaluate(today, Run::Scheduled(schedule.expected_date, &mut checks))?;
        if guard.is_some_and(|g| portfolio.subscriptions.iter().any(|s| g.count_mismatch(s))) {
            return Err(
                "subscription inventory counts changed; verify the complete rosters".into(),
            );
        }
        checks.validate().map_err(|(_, message)| message)?;
        let report = self.summary_document(portfolio, today)?;
        let summary_json =
            serde_json::to_vec_pretty(&report).map_err(|_| "cannot encode portfolio summary")?;
        if summary_json.len() > super::document::SUMMARY_LIMIT {
            return Err("portfolio summary exceeds 16 MiB".into());
        }
        Ok(ScheduledAudit {
            needs_attention: report.needs_attention(today)?,
            summary_json,
        })
    }

    /// List proposals without exposing emails, user IDs or activity dates.
    /// Historical audits are allowed. Only pass records to [`Self::preview`]
    /// on this same snapshot; the preview checks freshness and selection limits.
    pub fn review(&self, today: Date) -> Result<Review, String> {
        self.review_with_ids(today, None)
    }

    /// Produce the private `audit --app KEY --report-details records` JSON.
    /// Recheck the complete fresh workspace, but disclose individual activity
    /// only for this mapped profile, without emails. Review and store the exact
    /// bytes privately before using [`Self::middleware_request`].
    pub fn records_audit(&self, today: Date, key: &str) -> Result<Vec<u8>, String> {
        let (profile, _) = self.profiles.get(key).ok_or("unknown profile")?;
        if profile.policy.is_none() {
            return Err("Figma requires separate approvals".into());
        }
        let scope = profile.scope();
        let mut ids = BTreeMap::new();
        let mut records = Vec::new();
        let portfolio = self.evaluate(
            today,
            Run::Review(Details::Records(scope, &mut records), Some(&mut ids)),
        )?;
        let summary = portfolio
            .subscriptions
            .iter()
            .find(|s| s.application == scope.application && s.workspace == scope.workspace)
            .ok_or("missing subscription summary")?;
        let id = ids.get(key).ok_or("missing review binding")?;
        let report = super::handoff::records_report(summary, id, records);
        let bytes =
            serde_json::to_vec_pretty(&report).map_err(|_| "cannot encode records audit")?;
        if bytes.len() > super::decisions::MAX_SIZE {
            return Err("records audit exceeds 64 MiB".into());
        }
        Ok(bytes)
    }

    /// Investigate manual reviews without exposing emails, IDs or activity dates.
    /// Like [`Self::review`], allows historical fixed inventories. Correct the
    /// source evidence and audit again; these cases cannot be selected.
    pub fn follow_ups(&self, today: Date) -> Result<FollowUps, String> {
        let mut by_scope = BySubscription::new();
        let portfolio =
            self.evaluate(today, Run::Review(Details::FollowUps(&mut by_scope), None))?;
        Ok(FollowUps {
            portfolio,
            cases: self.by_profile(by_scope)?,
        })
    }

    fn review_with_ids(
        &self,
        today: Date,
        ids: Option<&mut BTreeMap<String, String>>,
    ) -> Result<Review, String> {
        let mut by_scope = BySubscription::new();
        let portfolio =
            self.evaluate(today, Run::Review(Details::Proposals(&mut by_scope), ids))?;
        Ok(Review {
            portfolio,
            proposals: self.by_profile(by_scope)?,
        })
    }

    fn by_profile<T>(
        &self,
        mut by_scope: BySubscription<T>,
    ) -> Result<BTreeMap<String, Vec<T>>, String> {
        let mut entries = BTreeMap::new();
        for (key, (profile, _)) in &self.profiles {
            let scope = (profile.application.clone(), profile.workspace.clone());
            let rows = by_scope
                .remove(&scope)
                .ok_or("missing reviewed subscription")?;
            entries.insert(key.clone(), rows);
        }
        Ok(entries)
    }

    /// Model only the specified proposals against **all** subscriptions, including
    /// unchanged profiles and shared invoices. Require fresh inventories throughout.
    /// An empty selection models the current assignments. No approval is created.
    pub fn preview(
        &self,
        today: Date,
        selections: &[(&str, &[usize])],
    ) -> Result<Portfolio, String> {
        self.preview_with_details(today, selections, None)
    }

    pub(super) fn preview_with_details(
        &self,
        today: Date,
        selections: &[(&str, &[usize])],
        details: Option<Details<'_>>,
    ) -> Result<Portfolio, String> {
        let mut selected = BTreeMap::new();
        for &(key, records) in selections {
            if !self.profiles.contains_key(key) || selected.insert(key, records).is_some() {
                return Err("select each known profile at most once".into());
            }
        }
        let mut checks = matches!(details, Some(Details::Pricing(_))).then(ScheduleChecks::default);
        let portfolio = self.evaluate(today, Run::Preview(selected, details, checks.as_mut()))?;
        if let Some(checks) = checks {
            checks.validate().map_err(|(_, message)| message)?;
        }
        Ok(portfolio)
    }

    fn file(&self, path: &Path) -> Result<&'a [u8], &'static str> {
        self.files
            .get(relative(path))
            .copied()
            .ok_or("missing workspace input")
    }

    fn policy_bytes(&self, path: &Path) -> Result<&'a [u8], &'static str> {
        let bytes = self.file(path)?;
        crate::artifact::check_settings_size(bytes)?;
        Ok(bytes)
    }

    fn figma_config(&self, path: &Path) -> Result<Config, &'static str> {
        let text = std::str::from_utf8(self.policy_bytes(path)?)
            .map_err(|_| "expected UTF-8 Figma policy")?;
        Config::from_toml_str(text).map_err(|_| "invalid Figma policy")
    }

    fn inventory(
        &self,
        p: &Profile,
        today: Date,
        window: InventoryWindow,
    ) -> Result<(Date, &'a [u8]), (InputStatus, &'static str)> {
        let invalid = |message| (InputStatus::InvalidDate, message);
        let (date, bytes) = if let (Some(csv), Some(date)) = (&p.csv, &p.as_of) {
            let date = parse_export_date(date).map_err(invalid)?;
            window.check(date, today).map_err(invalid)?;
            let bytes = self.file(csv).map_err(|e| (InputStatus::Unreadable, e))?;
            (date, bytes)
        } else {
            let dir = p
                .inbox
                .as_deref()
                .filter(|d| !d.as_os_str().is_empty())
                .map(relative)
                .ok_or((
                    InputStatus::MissingSource,
                    "save a dated CSV or inbox for each profile",
                ))?;
            let input = self
                .latest_delivery(dir, today)
                .and_then(|delivery| {
                    delivery
                        .ok_or("no people-YYYY-MM-DD.csv delivered for today or yesterday (UTC)")
                })
                .map_err(|e| (InputStatus::InboxUnavailable, e))?;
            window.check(input.0, today).map_err(invalid)?;
            input
        };
        crate::apps::check_evidence_size(bytes).map_err(|e| (InputStatus::Unreadable, e))?;
        Ok((date, bytes))
    }

    fn latest_delivery(
        &self,
        dir: &Path,
        today: Date,
    ) -> Result<Option<(Date, &'a [u8])>, &'static str> {
        let mut latest = None;
        for (&path, &bytes) in &self.files {
            if path.parent() != Some(dir) {
                continue;
            }
            let Some(date) = delivery_date(
                path.file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("invalid inbox file")?,
            )?
            else {
                continue;
            };
            if date > today {
                return Err("future delivery in export directory");
            }
            if fresh_export(date, today) && latest.is_none_or(|(d, _)| d < date) {
                latest = Some((date, bytes));
            }
        }
        Ok(latest)
    }

    fn grants(
        &self,
        p: &Profile,
        date: Date,
        inventory: &[u8],
        mut binding: Option<&mut ReviewId>,
        checks: Option<&mut ScheduleChecks>,
    ) -> Result<Option<Grants>, &'static str> {
        let Some(source) = &p.grants else {
            return Ok(None);
        };
        let mut dependency = |path: &Path, _: Option<crate::apps::grants::DirectoryFile>| {
            let bytes = self.file(path)?;
            if let Some(id) = &mut binding {
                id.dependency(Sha256::digest(bytes).into());
            }
            Ok(bytes)
        };
        let inbox = p.grant_inbox.as_deref();
        let grants = source.read_export(Some(p.scope()), date, inbox, &mut dependency)?;
        let provider = p.require_directory(&grants, inventory, |path, kind| {
            dependency(path, Some(kind))
        })?;
        if let Some(checks) = checks {
            checks.observe_provider(date, provider)?;
        }
        Ok(Some(match &p.access_checks {
            Some(path) => {
                grants.with_access_checks(read_grant_file(path, inbox, date, dependency)?)?
            }
            None => grants,
        }))
    }

    fn failed_profile(&self, error: &EvaluationError) -> Option<&str> {
        let (app, workspace) = error.subscription.as_ref()?;
        self.profiles()
            .find(|(_, scope)| scope.application == app && scope.workspace == workspace)
            .map(|(key, _)| key)
    }

    fn evaluate(&self, today: Date, run: Run<'_>) -> Result<Portfolio, String> {
        let mut inventories = Inventories::new();
        for (key, (p, _)) in &self.profiles {
            let window = match run {
                Run::Pricing(ref offer, _) if !offer.includes(key) => continue,
                Run::Audit | Run::Review(_, None) | Run::Pricing(..) => InventoryWindow::Historical,
                Run::Scheduled(expected, _) => p.scheduled_window(expected),
                Run::Preview(..) | Run::Review(_, Some(_)) => InventoryWindow::Fresh {
                    expected: None,
                    day: None,
                },
            };
            let input = self
                .inventory(p, today, window)
                .map_err(|(_, e)| format!("profile {key}: {e}"))?;
            inventories.insert(key, input);
        }
        self.evaluate_inputs(today, &inventories, run)
            .map_err(|error| match self.failed_profile(&error) {
                Some(key) => format!("profile {key}: {}", error.message),
                None => error.message.to_owned(),
            })
    }

    fn evaluate_inputs(
        &self,
        today: Date,
        inventories: &Inventories<'_>,
        run: Run<'_>,
    ) -> Result<Portfolio, EvaluationError> {
        let scoped = matches!(run, Run::Pricing(..));
        let (selected, details, mut ids, mut checks) = match run {
            Run::Audit => (None, None, None, None),
            Run::Pricing(offer, checks) => (
                offer.unchanged.then(BTreeMap::new),
                Some(Details::Pricing(offer)),
                None,
                Some(checks),
            ),
            Run::Scheduled(_, checks) => (None, None, None, Some(checks)),
            Run::Preview(records, details, checks) => (Some(records), details, None, checks),
            Run::Review(rows, ids) => (None, Some(rows), ids, None),
        };
        let mut mapped = Vec::new();
        let mut people = Vec::new();
        let mut external = None;
        // A reviewed preview already includes every subscription and authority.
        let scoped_offer = match &details {
            Some(Details::Pricing(offer)) if scoped => Some(&**offer),
            _ => None,
        };
        for (&key, &(as_of, inventory)) in inventories {
            let (p, terms) = self.profiles.get(key).ok_or("unknown inventory profile")?;
            let price = scoped_offer.is_none_or(|offer| offer.bills(key));
            let at = |message| EvaluationError::at(p.scope(), message);
            if let Some(check) = &mut checks {
                check.track_roster(p, false);
                let policy = p
                    .config
                    .as_deref()
                    .map(|path| self.policy_bytes(path))
                    .transpose()
                    .map_err(at)?;
                check
                    .observe_settings(key, p, terms.as_ref(), policy)
                    .map_err(at)?;
            }
            let records = selected
                .as_ref()
                .map(|s| s.get(key).copied().unwrap_or_default());
            if let Some(path) = &p.config {
                let mut config = self.figma_config(path).map_err(at)?;
                if let Some(directory) = &p.figma_directory {
                    let activity = p
                        .figma_activity
                        .as_deref()
                        .map(|path| self.file(path))
                        .transpose()
                        .map_err(at)?;
                    config = config
                        .with_profile_evidence(self.file(directory).map_err(at)?, activity, as_of)
                        .map_err(at)?;
                }
                if let Some(ids) = &mut ids {
                    ids.insert(
                        key.to_owned(),
                        ReviewId::figma(
                            key,
                            p,
                            as_of,
                            self.policy_bytes(path)?,
                            &config,
                            inventory,
                        )?,
                    );
                }
                people.push((p, as_of, inventory, config, records));
                continue;
            }
            let mut binding = ids
                .as_ref()
                .map(|_| ReviewId::new(p, as_of, terms.as_ref()))
                .transpose()?;
            let grants = self
                .grants(p, as_of, inventory, binding.as_mut(), checks.as_deref_mut())
                .map_err(at)?;
            if let Some(offer) = scoped_offer {
                let index = match &external {
                    Some(index) => index,
                    None => external.insert(
                        self.other_authorities(today, as_of, |k, _, _| offer.includes(k))
                            .map_err(at)?,
                    ),
                };
                index.check(p.scope(), grants.as_ref()).map_err(at)?;
            }
            for (addon, link) in &p.required_by {
                let (dependent, _) = self
                    .profiles
                    .get(addon)
                    .ok_or_else(|| at("missing linked add-on profile"))?;
                p.dependent_policy(link, dependent).map_err(at)?;
                if let Some(id) = &mut binding {
                    let &(stamp, bytes) = inventories
                        .get(addon.as_str())
                        .ok_or_else(|| at("missing linked inventory"))?;
                    if dependent.requires_directory_check() {
                        self.grants(dependent, stamp, bytes, Some(id), None)
                            .map_err(at)?;
                    }
                    let settings = serde_json::to_vec(dependent)
                        .map_err(|_| "cannot encode linked settings")?;
                    id.linked(
                        Sha256::digest(settings).into(),
                        Sha256::digest(bytes).into(),
                    );
                }
            }
            let links: Vec<_> = p.required_by.values().cloned().collect();
            let usage = p
                .usage
                .as_ref()
                .filter(|_| price)
                .map(|path| self.file(path))
                .transpose()
                .map_err(at)?;
            if let (Some(ids), Some(binding)) = (&mut ids, binding) {
                ids.insert(key.to_owned(), binding.finish(usage, inventory));
            }
            let policy = p.policy.as_ref().ok_or("expected a mapped policy")?;
            let entry = Mapped {
                selected: records,
                contract: p.contract.as_ref().filter(|_| price),
                usage,
                agreement: terms.as_ref().filter(|_| price),
                ..Mapped::new(p.scope(), as_of, inventory, policy)
            };
            mapped.push((entry, grants, links));
        }
        let inputs: Vec<_> = mapped
            .iter()
            .map(|(entry, grants, links)| Mapped {
                grants: grants.as_ref(),
                required_by: links,
                ..*entry
            })
            .collect();
        let native: Vec<_> = people
            .iter()
            .map(|(p, date, csv, config, records)| Figma {
                workspace: &p.workspace,
                account: p.account.as_deref(),
                as_of: *date,
                inventory: csv,
                config,
                selected: *records,
            })
            .collect();
        super::evaluate(&inputs, &native, details, checks)
    }

    fn summary_document(
        &self,
        portfolio: Portfolio,
        run_date: Date,
    ) -> Result<Document<&'static str>, &'static str> {
        let (version, _) = super::report_versions(portfolio.subscriptions.iter());
        let mut reports = BTreeMap::new();
        // The engine groups by connector, while audit files use local key order.
        let mut summaries: BTreeMap<_, _> = portfolio
            .subscriptions
            .into_iter()
            .map(|s| ((s.application.clone(), s.workspace.clone()), s))
            .collect();
        for (key, (profile, _)) in &self.profiles {
            let summary = summaries
                .remove(&(profile.application.clone(), profile.workspace.clone()))
                .ok_or("missing subscription summary")?;
            if parse_export_date(&summary.as_of)? > run_date {
                return Err("audit does not match the current inventory scope or date");
            }
            reports.insert(
                key.clone(),
                Entry {
                    version: 1,
                    notice_deadline: notice_deadline(profile, &summary)?,
                    summary,
                    detail_level: "summary",
                    review_id: None,
                    records: None,
                },
            );
        }
        Ok(Document {
            version,
            kind: "portfolio".into(),
            run_date: run_date.to_string(),
            detail_level: "summary",
            reports,
            totals: portfolio.totals,
        })
    }

    pub(super) fn decision_review(
        &self,
        today: Date,
        run_date: Date,
        mut archive: Option<&mut super::decisions::ArchiveBuilder>,
    ) -> Result<super::decisions::DecisionReview, String> {
        use super::decisions::{Decision, DecisionReview, DecisionSheet, Item, MAX_SIZE, Movement};
        let mut ids = BTreeMap::new();
        let Review {
            portfolio,
            mut proposals,
        } = self.review_with_ids(today, Some(&mut ids))?;
        let mut audit = self.summary_document(portfolio, run_date)?;
        if let Some(hold_figma) = archive.as_ref().and_then(|a| a.strict_hold()) {
            audit.check_same_day_handoff(today, hold_figma)?;
        }
        audit.detail_level = "proposals";
        let mut pending = Vec::new();
        let mut held = 0;
        for (key, entry) in &mut audit.reports {
            let rows = proposals
                .remove(key)
                .ok_or("missing reviewed subscription")?;
            let mut records = Vec::with_capacity(rows.len());
            for proposal in rows {
                records.push(proposal.audit_record());
                if matches!(proposal, super::Proposal::Figma { .. }) {
                    held += 1;
                    continue;
                }
                pending.push(Item {
                    proposal: Movement::from_proposal(key, proposal)?,
                    decision: Decision::Pending,
                    reference: None,
                });
            }
            entry.detail_level = audit.detail_level;
            let review_id = ids.remove(key).ok_or("missing review binding")?;
            if let Some(archive) = &mut archive {
                archive.bind(key, &entry.summary, &review_id);
            }
            entry.review_id = Some(review_id);
            entry.records = Some(records);
        }
        if pending.is_empty() || pending.len() + held != audit.totals.changes {
            return Err("expected a complete set of mapped proposals to review".into());
        }
        let audit_json =
            serde_json::to_vec_pretty(&audit).map_err(|_| "cannot encode proposal audit")?;
        if audit_json.len() > MAX_SIZE {
            return Err("proposal audit exceeds 64 MiB".into());
        }
        let sheet = DecisionSheet::pending(crate::hex_digest(Sha256::digest(&audit_json)), pending);
        Ok(DecisionReview { audit_json, sheet })
    }
}
