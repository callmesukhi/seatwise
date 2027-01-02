//! Reproduce offline decisions, not historical provider eligibility.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{civil::Date, tz::TimeZone};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{Continuity, IdpPlan, ReplaySummary, Review, ReviewedBatch, observations::csv_pin};
use crate::audit::audit_records;
use crate::directory::FileActivity;
use crate::people::Role;
use crate::seat_requirements::MAPPING_VERSION;
use crate::{
    ChangeDirection, Config, Decision, FigmaPlan, ManagementMode, Seat, UserEmail, hex_digest,
    read_people,
};

// The v1 live preview and offline replay must hash the same effective inputs.
// Billing is report-only. Switching off dry run must not invalidate a preview.
pub(crate) fn policy_hash(config: &Config) -> Result<String, &'static str> {
    let p = config.policies();
    let protected: BTreeSet<_> = p.protected_users().iter().map(UserEmail::as_str).collect();
    let mut policy = json!({
        "mode": config.mode().as_str(),
        "ownership": config.ownership,
        "figma_plan": config.figma_plan().map(|v| v.as_str()),
        "figma_direct": config.figma_direct(),
        "okta": config.okta(),
        "entra": config.entra(),
        "providers": config.providers(),
        "max_changes_per_run": config.safety().max_changes_per_run(),
        "inactivity_days": config.inactivity_days(),
        "new_hire_grace_days": p.new_hire_grace_days(),
        "new_paid_seat_grace_days": p.new_paid_seat_grace_days(),
        "guest_handling": p.guest_handling(),
        "protect_admins": p.protect_admins(),
        "protected_users": protected,
        "protected_groups": p.protected_groups(),
        "department_floors": p.minimum_seat_by_department(),
        "directory": config.directory.evidence().collect::<Vec<_>>(),
        "activity_sha256": config.activity.as_ref().map(|a| &a.digest),
        "apply_upgrades": p.may_apply(ChangeDirection::Upgrade),
        "apply_downgrades": p.may_apply(ChangeDirection::Downgrade),
    });
    policy.sort_all_objects();
    let bytes = serde_json::to_vec(&policy).map_err(|_| "cannot encode review policy")?;
    Ok(hex_digest(Sha256::digest(bytes)))
}

/// Original audit inputs. Do not substitute the later observation directory
/// or today's configuration for the material used to prepare the plan.
#[derive(Clone, Copy)]
pub struct PolicyInputs<'a> {
    /// Original validated policy TOML, up to 1 MiB.
    pub config: &'a str,
    /// Exact original People CSV, up to 64 MiB.
    pub people: &'a [u8],
    /// Original directory CSV, only if used at preview (up to 64 MiB).
    pub directory: Option<&'a [u8]>,
    /// Exact Activity Logs extract used at preview (up to 16 MiB).
    pub activity: Option<&'a [u8]>,
}

impl PolicyInputs<'_> {
    fn parse(self, date: Date) -> Result<Config, &'static str> {
        if crate::artifact::check_settings_size(self.config.as_bytes()).is_err()
            || self.directory.is_some_and(|b| b.len() > 64 * 1024 * 1024)
        {
            return Err("expected a policy up to 1 MiB and directory up to 64 MiB");
        }
        let mut config =
            Config::from_toml_str(self.config).map_err(|_| "invalid original policy")?;
        if let Some(directory) = self.directory {
            config = config
                .with_directory(directory)
                .map_err(|_| "invalid original policy directory")?;
        }
        if let Some(bytes) = self.activity {
            let activity = FileActivity::parse(&config, bytes, date)?;
            if self.directory.is_none() || activity.through != date {
                return Err(
                    "original activity requires the directory and must end on the export day",
                );
            }
            config.activity = Some(activity);
        }
        Ok(config)
    }
}

/// Original policy outcomes, independent of execution or later observations.
#[derive(Debug, Default, Serialize)]
pub struct PolicySummary {
    /// Checked proposals in the approved selection.
    pub selected: Continuity,
    /// Checked proposals omitted from the approved selection.
    pub excluded: Continuity,
    /// Offline proposals outside this provider preview. Live checks can block
    /// them, so their absence alone is not a discrepancy.
    pub other_proposals: usize,
}

impl PolicySummary {
    /// A reviewed proposal was missing or could not be reproduced exactly.
    pub fn needs_review(&self) -> bool {
        self.selected.needs_review() || self.excluded.needs_review()
    }
}

impl IdpPlan {
    fn matches_groups<'a>(&self, group: impl Fn(Seat) -> &'a str) -> bool {
        Seat::ALL.into_iter().all(|seat| {
            self.groups
                .get(seat.as_str())
                .is_none_or(|id| id == group(seat))
        })
    }
}

impl Review {
    fn matches_owner(&self, provider: &str, config: &Config) -> bool {
        use ManagementMode::{FigmaDirect, Hybrid, IdentityProvider};
        if config.figma_plan() != Some(FigmaPlan::Enterprise) {
            return false;
        }
        let Some(idp) = &self.idp else {
            return matches!(config.mode(), FigmaDirect | Hybrid)
                && config.figma_direct().is_some_and(|direct| {
                    direct.tenant_id() == self.tenant
                        && self
                            .proposals
                            .iter()
                            .all(|p| direct.allowed_user_ids().contains(&p.id))
                });
        };
        if !matches!(config.mode(), IdentityProvider | Hybrid) {
            return false;
        }
        match provider {
            "okta" => config.okta().is_some_and(|o| {
                o.figma_tenant_id() == self.tenant
                    && o.domain() == idp.directory
                    && o.app_id() == idp.application_id
                    && o.groups()
                        .is_some_and(|g| idp.matches_groups(|seat| g.id(seat)))
            }),
            "entra" => config.entra().is_some_and(|e| {
                e.figma_tenant_id() == self.tenant
                    && e.tenant_id() == idp.directory
                    && e.service_principal_id() == idp.application_id
                    && e.groups()
                        .is_some_and(|g| idp.matches_groups(|seat| g.id(seat)))
            }),
            _ => false,
        }
    }
}

impl ReviewedBatch {
    /// Re-evaluate every previewed record on the original export day, even
    /// those later excluded. The pinned plan supplies the expected input hashes.
    /// No current files, credentials, clock or provider reads are involved.
    /// This cannot establish live identity, eligibility or preview completeness.
    /// Check both the returned state and [`PolicySummary::needs_review`].
    pub fn replay_policy(&self, inputs: PolicyInputs<'_>) -> Result<ReplaySummary, &'static str> {
        self.replay_with_config(inputs).map(|(summary, _)| summary)
    }

    pub(super) fn replay_with_config(
        &self,
        inputs: PolicyInputs<'_>,
    ) -> Result<(ReplaySummary, Config), &'static str> {
        let review = &self.review;
        if review.mapping_version != MAPPING_VERSION {
            return Err("use a Seatwise build with the original product mapping");
        }
        if csv_pin(inputs.people)? != review.csv_sha256 {
            return Err("original People CSV differs from the reviewed plan");
        }
        let config = inputs.parse(review.export_date)?;
        if policy_hash(&config)? != review.policy_sha256 {
            return Err("original policy, directory or activity differs from the reviewed plan");
        }
        if !review.matches_owner(&self.batch.provider, &config)
            || self.batch.changes.len() > config.safety().max_changes_per_run() as usize
        {
            return Err("reviewed assignments conflict with the original owner or batch limit");
        }
        let people = read_people(inputs.people).map_err(|_| "invalid original People export")?;
        if !people.quarantined().is_empty() {
            return Err("cannot corroborate policy with quarantined People records");
        }
        let mut pending: BTreeMap<_, _> = review
            .proposals
            .iter()
            .map(|p| (p.change.record, p))
            .collect();
        let selected: BTreeSet<_> = self.batch.changes.iter().map(|c| c.record).collect();
        let approved = TimeZone::UTC.to_datetime(self.batch.at).date();
        let mut result = PolicySummary::default();
        for (person, rec) in audit_records(&people, &config, review.export_date) {
            let Some(proposal) = pending.remove(&person.record) else {
                result.other_proposals += usize::from(rec.proposed_change().is_some());
                continue;
            };
            let counts = if selected.contains(&person.record) {
                &mut result.selected
            } else {
                &mut result.excluded
            };
            match rec.decision() {
                Decision::Change { change, confidence }
                    if person.role == Some(Role::Member)
                        && person.scim_provisioned == Some(true)
                        && config.directory.consistent_with(
                            &person.email,
                            &proposal.id,
                            approved,
                        )
                        && config.routes_to(&self.batch.provider, &proposal.id)
                        && config.policies().may_apply(change.direction())
                        && change.current() == proposal.change.from
                        && change.target() == proposal.change.to
                        && rec.reason().as_str() == proposal.reason
                        && format!("{confidence:?}") == proposal.confidence =>
                {
                    counts.matched += 1
                }
                _ => counts.differs += 1,
            }
        }
        for record in pending.keys() {
            if selected.contains(record) {
                result.selected.missing += 1;
            } else {
                result.excluded.missing += 1;
            }
        }
        let mut summary = self.summary();
        summary.policy = Some(result);
        Ok((summary, config))
    }
}
