//! Settings-only source selection before the first portfolio audit.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use jiff::civil::Date;
use serde::Serialize;

use super::{SubscriptionIndex, figma_tenant, workspace::Bindings};
use crate::apps::{CATALOG_VERSION, EvidenceDate, Profile, SourceKind, evidence::Owner};
use crate::people::ScheduledDay;
use crate::{Config, config::BillingModel};

/// Private setup summary. No credentials, inventory contents or vendor permissions are checked.
#[derive(Debug, Serialize)]
pub struct CollectionPlan<'a> {
    kind: &'static str,
    version: u8,
    #[serde(skip)]
    date_rules: BTreeMap<&'a str, BTreeMap<&'static str, EvidenceDate>>,
    /// Capability revision used to determine local eligibility.
    pub catalog_version: u32,
    /// Subscription settings by local profile key, not vendor account.
    pub profiles: BTreeMap<&'a str, ProfileSources<'a>>,
}

/// Collection choices for one subscription in a complete workspace.
#[derive(Debug, Serialize)]
pub struct ProfileSources<'a> {
    /// Application catalog key.
    pub application: &'a str,
    /// Operator declaration, not a verified subscription.
    pub plan: &'a str,
    /// Mapped assignment owner, not an authorization to change access.
    pub owner: Option<Owner>,
    /// Native management mode, only for Figma.
    pub figma_mode: Option<&'static str>,
    /// Saved inventory location type (`csv`, `inbox`) or no source yet.
    pub inventory: Option<&'static str>,
    /// Eligible file formats: `people`, `mapped` or `app import` format keys.
    pub formats: Vec<&'static str>,
    /// A collector pin or multiple editions in one account require this format.
    pub required_import: Option<&'static str>,
    /// Optional assignment-only reader command. Not an activity reader.
    pub inventory_reader: Option<&'static str>,
    /// Maximum licensed users for explicit Directory reads with local Google SKU pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_licenses_limit: Option<usize>,
    /// Signal supplied by `app fetch`, when eligible. Other activity remains independent.
    pub api_signal: Option<&'a str>,
    /// Independent assignment and access evidence layouts, not filenames.
    pub grant_inputs: Vec<&'static str>,
    /// Other required evidence by setting name, without paths or account identifiers.
    pub supplements: Vec<&'static str>,
    /// Configured local pricing model, not a quote or an estimate.
    pub billing: Option<BillingModel>,
    /// Pricing is part of a shared invoice, not a standalone estimate.
    pub shared_invoice: bool,
    /// Whether this subscription or its shared invoice has renewal terms.
    pub renewal: bool,
}

/// Settings-only UTC date choices, not a check of any saved inventories.
#[derive(Debug, Serialize)]
pub struct CollectionCalendar<'a> {
    kind: &'static str,
    version: u8,
    /// Catalog used for this projection.
    pub catalog_version: u32,
    /// UTC run date.
    pub run_date: String,
    /// Additional exact date required by the scheduler, if any.
    pub expected_date: Option<String>,
    /// Date choices by local profile key.
    pub profiles: BTreeMap<&'a str, ProfileCalendar<'a>>,
}

/// Date constraints for a single subscription.
#[derive(Debug, Serialize)]
pub struct ProfileCalendar<'a> {
    /// Application catalog key.
    pub application: &'a str,
    /// Local day requirement, before applying other profiles' constraints.
    pub scheduled_day: Option<ScheduledDay>,
    /// Profiles with the same non-null group must use one date. The group
    /// name is their first local profile key in sorted order.
    pub same_day_group: Option<&'a str>,
    /// Dates shared by this invoice's members, or None for standalone profiles.
    /// An empty list prevents a shared estimate but need not block an audit.
    pub shared_invoice_dates: Option<Vec<String>>,
    /// Date rule for an eligible activity reader, even if it cannot run for these dates.
    pub api_date: Option<EvidenceDate>,
    /// Date rule for an eligible inventory reader, separate from a saved report's date.
    pub inventory_date: Option<EvidenceDate>,
    /// UTC inventory dates allowed by all required profiles. Empty on conflict.
    pub dates: BTreeMap<String, CollectionDay<'a>>,
}

/// File formats and explicit reads whose date rules fit one inventory date.
#[derive(Debug, Serialize)]
pub struct CollectionDay<'a> {
    /// File choices, including previously obtained reports.
    pub formats: Vec<&'static str>,
    /// Activity signal collectible on the run day for this date, if any.
    pub api_signal: Option<&'a str>,
    /// Assignment-only collection command usable on the run day for this date.
    pub inventory_reader: Option<&'static str>,
    /// Maximum licensed users for `--google-licenses` when available on this date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_licenses_limit: Option<usize>,
}

impl CollectionCalendar<'_> {
    /// Whether at least one profile has no date compatible with its dependencies.
    pub fn has_conflicts(&self) -> bool {
        self.profiles.values().any(|p| p.dates.is_empty())
    }
}

fn supplements(profile: &Profile) -> Vec<&'static str> {
    [
        ("figma_directory", profile.figma_directory.is_some()),
        ("figma_activity", profile.figma_activity.is_some()),
        ("direct_check", profile.direct_check.is_some()),
        ("group_check", profile.group_check.is_some()),
        ("required_by", !profile.required_by.is_empty()),
        ("usage", profile.usage.is_some()),
    ]
    .into_iter()
    .filter_map(|(key, required)| required.then_some(key))
    .collect()
}

impl<'a> CollectionPlan<'a> {
    pub(crate) fn from_profiles(
        settings: &'a Bindings,
        config: impl Fn(&Path) -> Result<Config, &'static str>,
    ) -> Result<Self, &'static str> {
        let mut profiles = BTreeMap::new();
        let mut date_rules = BTreeMap::new();
        let mut index = SubscriptionIndex::default();
        for (key, (p, agreement)) in settings {
            let native = p.config.as_deref().map(&config).transpose()?;
            let mut scope = p.scope();
            if let Some(cfg) = &native {
                scope.account = figma_tenant(cfg, scope.account)?;
                p.check_figma_activity(cfg)?;
            }
            index.include_profile(scope, p.policy.as_ref(), p.contract.as_ref())?;
            for (addon, link) in &p.required_by {
                let (dependent, _) = settings.get(addon).ok_or("missing linked add-on profile")?;
                p.dependent_settings(link, dependent)?;
            }
            let policy = p.policy.as_ref();
            let mut row = ProfileSources {
                application: &p.application,
                plan: policy
                    .map(|p| p.plan.as_str())
                    .or_else(|| native.as_ref()?.figma_plan().map(|plan| plan.as_str()))
                    .unwrap_or("unknown"),
                owner: policy.map(|p| p.owner),
                figma_mode: native.as_ref().map(|cfg| cfg.mode().as_str()),
                inventory: p.inventory_source(),
                formats: Vec::new(),
                required_import: policy
                    .filter(|p| p.collector_spec_sha256.is_some())
                    .map(|_| SourceKind::BoundCollector.key()),
                inventory_reader: None,
                google_licenses_limit: None,
                api_signal: None,
                grant_inputs: p.grant_inputs().iter().map(|input| input.key).collect(),
                supplements: supplements(p),
                billing: p
                    .contract
                    .as_ref()
                    .map(|c| c.model)
                    .or_else(|| native.as_ref()?.billing().map(|b| b.model())),
                shared_invoice: agreement.is_some(),
                renewal: p.renewal.is_some()
                    || agreement.as_ref().is_some_and(|a| a.renewal.is_some()),
            };
            let mut rules = BTreeMap::new();
            if native.is_some() {
                row.formats.push("people");
                rules.insert("people", EvidenceDate::Export);
            } else {
                for source in p.sources()? {
                    rules.insert(source.kind.key(), source.date);
                    if source.kind == SourceKind::Api {
                        row.api_signal = source.supplied.first().copied();
                    } else {
                        row.formats.push(source.kind.key());
                        row.inventory_reader = row.inventory_reader.or(source.inventory_reader);
                        row.google_licenses_limit =
                            row.google_licenses_limit.or(source.google_licenses_limit);
                    }
                }
            }
            date_rules.insert(key.as_str(), rules);
            profiles.insert(key.as_str(), row);
        }

        // A second SKU can disqualify otherwise valid single-profile paths.
        for (key, row) in &mut profiles {
            if let Some(format) = index.required_import(settings[*key].0.scope())? {
                row.formats.retain(|&key| key == format.key());
                if row.formats.is_empty() {
                    return Err(
                        "multiple editions require native imports compatible with each policy",
                    );
                }
                row.required_import = Some(format.key());
                row.api_signal = None;
            }
        }
        Ok(Self {
            kind: "collection_plan",
            version: 1,
            catalog_version: CATALOG_VERSION,
            date_rules,
            profiles,
        })
    }

    pub(crate) fn calendar(
        self,
        settings: &'a Bindings,
        today: Date,
        expected: Option<Date>,
    ) -> Result<CollectionCalendar<'a>, &'static str> {
        let yesterday = today.yesterday().map_err(|_| "invalid schedule date")?;
        let mut links = same_day_links(settings);
        let mut profiles = BTreeMap::new();
        let mut invoices = BTreeMap::new();
        for &first in self.profiles.keys() {
            if profiles.contains_key(first) {
                continue;
            }
            let mut group = BTreeSet::new();
            let mut pending = vec![first];
            while let Some(key) = pending.pop() {
                if group.insert(key) {
                    pending.extend(links.remove(key).unwrap_or_default());
                }
            }
            let same_day_group = (group.len() > 1).then_some(first);
            let allowed: Vec<_> = [today, yesterday]
                .into_iter()
                .filter(|&date| {
                    group.iter().all(|&key| {
                        settings[key]
                            .0
                            .scheduled_window(expected)
                            .check(date, today)
                            .is_ok()
                    })
                })
                .collect();
            for key in group {
                let profile = &settings[key].0;
                let row = &self.profiles[key];
                let rules = &self.date_rules[key];
                let api_date = row.api_signal.map(|_| rules[SourceKind::Api.key()]);
                let inventory_date = row.inventory_reader.map(|_| EvidenceDate::Today);
                let mut dates = BTreeMap::new();
                for &date in &allowed {
                    let available = |rule: EvidenceDate| rule.allows_collection(date, today);
                    let formats = row
                        .formats
                        .iter()
                        .copied()
                        .filter(|&key| available(rules[key]))
                        .collect();
                    dates.insert(
                        date.to_string(),
                        CollectionDay {
                            formats,
                            api_signal: api_date
                                .filter(|&rule| available(rule))
                                .and(row.api_signal),
                            inventory_reader: inventory_date
                                .filter(|&rule| available(rule))
                                .and(row.inventory_reader),
                            google_licenses_limit: row
                                .google_licenses_limit
                                .filter(|_| available(EvidenceDate::Today)),
                        },
                    );
                }
                if let Some(id) = &profile.agreement {
                    let common = invoices
                        .entry(id)
                        .or_insert_with(|| dates.keys().cloned().collect::<Vec<_>>());
                    common.retain(|date| dates.contains_key(date));
                }
                profiles.insert(
                    key,
                    ProfileCalendar {
                        application: row.application,
                        scheduled_day: profile.scheduled_day,
                        same_day_group,
                        shared_invoice_dates: None,
                        api_date,
                        inventory_date,
                        dates,
                    },
                );
            }
        }
        // A pricing conflict withholds an estimate, not the underlying audit.
        for (key, row) in &mut profiles {
            if let Some(id) = &settings[*key].0.agreement {
                row.shared_invoice_dates = Some(invoices[id].clone());
            }
        }
        Ok(CollectionCalendar {
            kind: "collection_calendar",
            version: 1,
            catalog_version: self.catalog_version,
            run_date: today.to_string(),
            expected_date: expected.map(|date| date.to_string()),
            profiles,
        })
    }
}

// Linked add-ons and editions may constrain one another transitively.
fn same_day_links(settings: &Bindings) -> BTreeMap<&str, Vec<&str>> {
    let mut links: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut editions = BTreeMap::new();
    for (key, (profile, _)) in settings {
        let key = key.as_str();
        let mut connect = |other| {
            links.entry(key).or_default().push(other);
            links.entry(other).or_default().push(key);
        };
        for addon in profile.required_by.keys() {
            connect(addon.as_str());
        }
        // The subscription index permits repeated accounts only for distinct SKUs.
        if let Some(account) = profile.account.as_deref() {
            if let Some(other) = editions.insert((&profile.application, account), key) {
                connect(other);
            }
        }
    }
    links
}
