//! Compare assignment evidence before a portfolio audit, without pricing it.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::civil::Date;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::SubscriptionIndex;
use crate::apps::{
    Profile, evidence,
    grants::{Grants, Ownership, OwnershipRecords},
};

pub(super) const NO_MAPPED_PROFILES: &str =
    "ownership requires at least one mapped profile; check Figma separately";

/// One independently checked inventory. Record numbers refer to these files only.
#[derive(Debug)]
pub struct AssignmentComparison {
    /// UTC inventory and grant export date.
    pub as_of: Date,
    /// Matched routes and discrepancies in both directions.
    pub counts: Ownership,
    /// Private source locations, never selections or approvals.
    pub records: OwnershipRecords,
}

/// Independent assignment coverage by local profile key. No prices or proposals.
#[derive(Debug, Default)]
pub struct PortfolioOwnership {
    /// Profiles with grant exports, including those with unresolved assignments.
    pub checked: BTreeMap<String, AssignmentComparison>,
    /// Mapped profiles without independent grant sources. No inventory inspected.
    pub unconfigured: Vec<String>,
    /// Figma profiles use a separate provider workflow and are not checked.
    pub figma: Vec<String>,
}

impl PortfolioOwnership {
    /// At least one mapped profile, all independently checked and reconciled.
    /// This does not establish completeness, permissions or safe execution.
    pub fn mapped_reconciled(&self) -> bool {
        !self.checked.is_empty()
            && self.unconfigured.is_empty()
            && self.checked.values().all(|c| c.counts.reconciled())
    }

    /// `app ownership --all --json`. Only explicitly include CSV record numbers
    /// for local troubleshooting. Neither version identifies individual users.
    pub fn json(&self, show_records: bool) -> Value {
        let mut checked = BTreeMap::new();
        for (key, comparison) in &self.checked {
            let mut entry = json!({
                "as_of": comparison.as_of.to_string(),
                "reconciled": comparison.counts.reconciled(),
                "counts": comparison.counts,
            });
            if show_records {
                entry["records"] = json!(comparison.records);
            }
            checked.insert(key, entry);
        }
        json!({
            "kind": "portfolio_ownership", "version": if show_records { 2 } else { 1 },
            "mapped_reconciled": self.mapped_reconciled(), "checked": checked,
            "unconfigured": self.unconfigured, "figma": self.figma,
        })
    }

    pub(crate) fn compare<'p, B: AsRef<[u8]>>(
        profiles: impl Iterator<Item = (&'p str, &'p Profile)>,
        inventory: impl Fn(&Profile) -> Result<(Date, B), &'static str>,
        mut file: impl FnMut(&Path) -> Result<B, &'static str>,
    ) -> Result<Self, String> {
        let mut result = Self::default();
        let mut subscriptions = SubscriptionIndex::default();
        let mut authorities = Vec::new();
        for (key, p) in profiles {
            let Some(policy) = &p.policy else {
                result.figma.push(key.to_owned());
                continue;
            };
            let at = |e: &'static str| format!("profile {key}: {e}");
            let scope = p.scope();
            subscriptions
                .include_profile(scope, Some(policy), p.contract.as_ref())
                .map_err(at)?;
            let Some(source) = &p.grants else {
                result.unconfigured.push(key.to_owned());
                authorities.push((scope, None));
                continue;
            };
            let (as_of, bytes) = inventory(p).map_err(at)?;
            let bytes = bytes.as_ref();
            subscriptions
                .inventory(scope.application, Sha256::digest(bytes).into())
                .map_err(at)?;
            let grants = source
                .parse(
                    file(source.assignments()).map_err(at)?.as_ref(),
                    scope.application,
                    scope.workspace,
                    as_of,
                    &mut file,
                )
                .map_err(at)?;
            let (evaluated, keys) =
                evidence::inspect(bytes, policy, as_of, Some(scope), Some(&grants)).map_err(at)?;
            subscriptions
                .check_editions(scope, as_of, &evaluated)
                .map_err(at)?;
            let (counts, records) = grants.ownership(evaluated.rows, &keys);
            result.checked.insert(
                key.to_owned(),
                AssignmentComparison {
                    as_of,
                    counts,
                    records,
                },
            );
            authorities.push((scope, Some(grants)));
        }
        if authorities.is_empty() {
            return Err(NO_MAPPED_PROFILES.into());
        }
        // Include declarations without exports: another authority may claim them.
        Grants::check_coverage(authorities.iter().map(|(s, g)| (*s, g.as_ref())))?;
        Ok(result)
    }
}
