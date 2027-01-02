//! Independent workflow state for an already reproduced whole-inventory receipt.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Review, hex_digest, parse, valid_key, valid_user_id};

/// Assignment counts from the workflow owner's export, not application outcomes.
#[derive(Debug, Default, Serialize)]
pub struct GrantSummary {
    /// Selected source grants released with the expected destination and access.
    pub matched: usize,
    /// Selected assignments with conflicting grants, access or privileges.
    pub differs: usize,
    /// Selected assignments missing from the independent export.
    pub incomplete: usize,
    /// Reported effects outside the selected user and source license pairs.
    pub unexpected: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    kind: String,
    version: u8,
    receipt_sha256: String,
    application: String,
    workspace: String,
    account: String,
    authority_id: String,
    as_of: String,
    complete: bool,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    user_id: String,
    grant_id: String,
    license: String,
    source_grants: Vec<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    target: Option<String>,
    target_grants: Vec<String>,
    identity_active: bool,
    access_active: bool,
    admin: bool,
    dedicated: bool,
}

impl Review {
    pub(crate) fn compare_grants(
        &self,
        bytes: &[u8],
        pin: &str,
        receipt_sha256: &str,
        observed_date: &str,
        route: Option<&super::Route>,
    ) -> Result<GrantSummary, &'static str> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("middleware observations exceed 16 MiB");
        }
        if !hex_digest(Sha256::digest(bytes)).eq_ignore_ascii_case(pin) {
            return Err("middleware observations differ from the expected SHA-256");
        }
        let report: Report = parse(
            bytes,
            &["observations"],
            "expected named middleware observations with explicit grant lists",
        )?;
        if report.kind != "middleware_observations"
            || report.version != 1
            || !report.complete
            || report.receipt_sha256 != receipt_sha256
            || report.application != self.application
            || report.workspace != self.workspace
            || report.account != self.account
            || report.authority_id != self.authority_id
            || report.as_of != observed_date
        {
            return Err("expected complete workflow evidence for this receipt, authority and date");
        }

        let mut selected = BTreeMap::new();
        let mut sources = BTreeSet::new();
        for item in &self.items {
            selected.insert((&item.user_id, &item.license), item);
            sources.insert(item.grant_id.to_ascii_lowercase());
        }
        let mut observed = BTreeMap::new();
        let mut destinations = BTreeMap::new();
        for row in &report.observations {
            let key = (&row.user_id, &row.license);
            if !valid_user_id(&row.user_id)
                || !valid_user_id(&row.grant_id)
                || !valid_key(&row.license)
                || row.target.as_deref().is_some_and(|t| !valid_key(t))
                || observed.insert(key, row).is_some()
            {
                return Err("invalid or duplicate workflow assignment");
            }
            for grants in [&row.source_grants, &row.target_grants] {
                let mut ids = BTreeSet::new();
                if grants
                    .iter()
                    .any(|id| !valid_user_id(id) || !ids.insert(id.to_ascii_lowercase()))
                {
                    return Err("invalid or duplicate observed grant");
                }
            }
            // A rule can serve many users, but not multiple license tiers.
            if let Some(tier) = &row.target {
                for grant in &row.target_grants {
                    let binding = Some((grant, tier));
                    let entry = destinations
                        .entry(grant.to_ascii_lowercase())
                        .or_insert(binding);
                    if *entry != binding {
                        *entry = None;
                    }
                }
            }
        }
        let mut counts = GrantSummary::default();
        for (key, item) in selected {
            let Some(row) = observed.remove(&key) else {
                counts.incomplete += 1;
                continue;
            };
            let destination_ok = match (&row.target, row.target_grants.as_slice()) {
                (None, []) => true,
                (Some(_), [grant]) => {
                    let id = grant.to_ascii_lowercase();
                    !sources.contains(&id)
                        && destinations[&id].is_some()
                        && route.is_none_or(|r| r.target_grant_id.as_ref() == Some(grant))
                }
                _ => false,
            };
            if row.grant_id == item.grant_id
                && row.source_grants.is_empty()
                && row.target == item.target
                && destination_ok
                && row.identity_active
                && row.access_active
                && !row.admin
                && row.dedicated
            {
                counts.matched += 1;
            } else {
                counts.differs += 1;
            }
        }
        counts.unexpected = observed.len();
        Ok(counts)
    }
}
