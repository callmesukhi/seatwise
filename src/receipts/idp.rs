//! Independent upstream observations for a plan-backed Figma batch.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Continuity, IdpPlan, ObservationSummary, Observations, ReviewedBatch, decode};
use crate::{Seat, config::valid_okta_id, hex_digest, user::lowercase_uuid};

/// Observed IdP assignments for the complete original preview, not the entire directory.
#[derive(Debug, Default, Serialize)]
pub struct IdpSummary {
    /// Approved records, compared with destination groups and entitlements.
    pub selected: Continuity,
    /// Proposals left out of the batch, compared with their original assignments.
    pub excluded: Continuity,
}

impl IdpSummary {
    /// A missing principal or any conflicting assignment needs investigation.
    pub fn needs_review(&self) -> bool {
        self.selected.needs_review() || self.excluded.needs_review()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    version: u8,
    provider: String,
    directory: String,
    application_id: String,
    figma_tenant_id: String,
    receipt_sha256: String,
    observations_sha256: String,
    observed_at: String,
    subjects: Vec<Subject>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Subject {
    figma_user_id: String,
    directory_user_id: String,
    account_active: bool,
    app_active: bool,
    dedicated: bool,
    group_ids: Vec<String>,
    grants: Vec<Grant>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    seat: Seat,
    group_id: String,
    role_id: Option<String>,
}

impl Subject {
    fn valid_ids(&self, provider: &str) -> bool {
        match provider {
            "okta" => {
                valid_okta_id(&self.directory_user_id, "00u")
                    && self.group_ids.iter().all(|id| valid_okta_id(id, "00g"))
                    && self
                        .grants
                        .iter()
                        .all(|g| valid_okta_id(&g.group_id, "00g") && g.role_id.is_none())
            }
            "entra" => {
                lowercase_uuid(&self.directory_user_id)
                    && self.group_ids.iter().all(|id| lowercase_uuid(id))
                    && self.grants.iter().all(|g| {
                        lowercase_uuid(&g.group_id)
                            && g.role_id.as_deref().is_some_and(lowercase_uuid)
                    })
            }
            _ => false,
        }
    }

    fn matches(&self, plan: &IdpPlan, record: usize, seat: Seat) -> bool {
        let ([group], [grant]) = (self.group_ids.as_slice(), self.grants.as_slice()) else {
            return false;
        };
        self.account_active
            && self.app_active
            && self.dedicated
            && plan.people.get(&record) == Some(&self.directory_user_id)
            && plan.groups.get(seat.as_str()) == Some(group)
            && grant.group_id == *group
            && grant.seat == seat
            && plan.roles.get(seat.as_str()) == grant.role_id.as_ref()
    }
}

impl ReviewedBatch {
    /// As for [`Self::compare`], additionally check independent Okta or Entra
    /// observations for all previewed identities. Supply the exact minimized
    /// v1 JSON and its separately retained SHA-256. The collector must establish
    /// completeness, group exclusivity and the actual observation time. A match
    /// neither attributes a write nor changes the recorded execution state.
    pub fn compare_with_idp(
        &self,
        files: Observations<'_>,
        evidence: &[u8],
        evidence_sha256: &str,
        now: Timestamp,
    ) -> Result<ObservationSummary, &'static str> {
        let plan = self
            .review
            .idp
            .as_ref()
            .ok_or("expected an Okta or Entra review plan")?;
        if evidence.len() as u64 > super::PLAN_MIB * 1024 * 1024
            || !hex_digest(Sha256::digest(evidence)).eq_ignore_ascii_case(evidence_sha256)
        {
            return Err("expected pinned IdP observations up to 16 MiB");
        }
        let data: Evidence = decode(evidence).ok_or("invalid IdP observation file")?;
        if data.version != 1
            || data.provider != self.batch.provider
            || data.directory != plan.directory
            || data.application_id != plan.application_id
            || data.figma_tenant_id != self.review.tenant
            || data.receipt_sha256 != self.receipt_sha256
            || data.observations_sha256 != files.manifest_sha256.to_ascii_lowercase()
        {
            return Err(
                "IdP observations do not match this deployment, receipt and Figma manifest",
            );
        }
        let observed = self.observation_time(&data.observed_at, now)?;
        let mut summary = self.compare(files, now)?;
        if TimeZone::UTC.to_datetime(observed).date().to_string() != summary.observed_date {
            return Err("collect IdP and Figma observations on the same UTC day");
        }
        let mut subjects = BTreeMap::new();
        let mut principals = BTreeSet::new();
        for row in &data.subjects {
            if !row.valid_ids(&data.provider)
                || !principals.insert(&row.directory_user_id)
                || subjects.insert(&row.figma_user_id, row).is_some()
            {
                return Err(
                    "check IdP group and role IDs and distinct directory and Figma identities",
                );
            }
        }
        let approved: BTreeSet<_> = self.batch.changes.iter().map(|c| c.record).collect();
        let mut idp = IdpSummary::default();
        for proposal in &self.review.proposals {
            let change = &proposal.change;
            let (counts, seat) = if approved.contains(&change.record) {
                (&mut idp.selected, change.to)
            } else {
                (&mut idp.excluded, change.from)
            };
            match subjects.remove(&proposal.id) {
                None => counts.missing += 1,
                Some(row) if row.matches(plan, change.record, seat) => counts.matched += 1,
                Some(_) => counts.differs += 1,
            }
        }
        if !subjects.is_empty() {
            return Err("unexpected IdP subjects outside the original preview");
        }
        summary.idp = Some(idp);
        Ok(summary)
    }
}
