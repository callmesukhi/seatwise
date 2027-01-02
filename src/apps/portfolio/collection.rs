//! Settings-only source selection before the first portfolio audit.

use std::{collections::BTreeMap, path::Path};

use serde::Serialize;

use super::{SubscriptionIndex, figma_tenant, workspace::Bindings};
use crate::apps::{CATALOG_VERSION, Profile, SourceKind, evidence::Owner};
use crate::{Config, config::BillingModel};

/// Private setup summary. No credentials, inventory contents or vendor permissions are checked.
#[derive(Debug, Serialize)]
pub struct CollectionPlan<'a> {
    kind: &'static str,
    version: u8,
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
            if native.is_some() {
                row.formats.push("people");
            } else {
                for source in p.sources()? {
                    if source.kind == SourceKind::Api {
                        row.api_signal = source.supplied.first().copied();
                    } else {
                        row.formats.push(source.kind.key());
                        row.inventory_reader = row.inventory_reader.or(source.inventory_reader);
                    }
                }
            }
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
            profiles,
        })
    }
}
