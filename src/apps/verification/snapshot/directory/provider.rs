//! Check independent provider evidence at capture and after synchronization.

use sha2::{Digest, Sha256};

use super::{Baseline, Directory, SCOPE, Snapshot, distinct_ids, hex_digest};
use crate::apps::evidence::Owner;
pub use crate::apps::grants::ProviderOutcomes;
use crate::apps::grants::{ProviderAssignments, ProviderReference};
use crate::apps::verification::Phase;
use crate::people::parse_export_date;

/// Archived, minimized Okta or Entra exports. Retain all three lowercase
/// digests independently. Portable directory snapshots do not contain them.
pub struct ProviderEvidence<'a> {
    /// Reviewed TOML mapping used for both reports.
    pub map: &'a [u8],
    /// Digest recorded when the mapping was reviewed.
    pub map_sha256: &'a str,
    /// Independent provider JSON from the snapshot day, before the change.
    pub before: &'a [u8],
    /// Digest of the exact pre-change report.
    pub before_sha256: &'a str,
    /// Independent provider JSON from the receipt observation day.
    pub after: &'a [u8],
    /// Digest of the exact post-change report.
    pub after_sha256: &'a str,
}

impl Directory {
    fn compare_provider(
        &self,
        baseline: &Baseline,
        observed: &ProviderAssignments,
        phase: Phase,
        original: &ProviderAssignments,
    ) -> Result<ProviderOutcomes, &'static str> {
        let mut result = ProviderOutcomes::default();
        for (user, principal) in &self.subjects {
            let [row] = baseline.users[user].assignments.as_slice() else {
                return Err(SCOPE);
            };
            let tier = match phase {
                Phase::Before => &row.license,
                Phase::After => row.target.as_ref().unwrap_or(&row.license),
            };
            let grant = if !self.groups.is_empty() {
                Some(&self.groups[tier])
            } else if self.owner == Owner::Entra {
                Some(&self.direct_grants[user])
            } else {
                None
            };
            match observed.users.get(principal) {
                None => result.missing += 1,
                Some(link)
                    if link.tier == *tier
                        && link.grant.as_ref() == grant
                        && link.application_user.as_ref()
                            == (self.owner == Owner::Okta).then_some(user) =>
                {
                    result.matched += 1;
                }
                Some(_) => result.differs += 1,
            }
        }
        result.unexpected = observed.users.len() - result.matched - result.differs;
        // A tier can lose its last member. Compare the bindings themselves
        // rather than inferring them from the post-change roster.
        for (tier, id) in &self.groups {
            match observed.groups.get(id) {
                None => result.missing_groups += 1,
                Some((actual, link))
                    if actual != tier
                        || original
                            .groups
                            .get(id)
                            .is_some_and(|(_, prior)| link != prior) =>
                {
                    result.changed_groups += 1;
                }
                Some(_) => {}
            }
        }
        result.unexpected_groups =
            observed.groups.len() - (self.groups.len() - result.missing_groups);
        Ok(result)
    }
}

impl Snapshot {
    pub(in crate::apps::verification::snapshot) fn provider_outcomes(
        &self,
        evidence: ProviderEvidence<'_>,
    ) -> Result<(ProviderOutcomes, ProviderOutcomes), &'static str> {
        let entry = self.archive.profiles.values().next().ok_or(SCOPE)?;
        let directory = entry.directory.as_ref().ok_or(SCOPE)?;
        if !distinct_ids(directory.subjects.keys()) {
            return Err(SCOPE);
        }
        ProviderReference {
            map: evidence.map,
            map_sha256: evidence.map_sha256,
            reference: evidence.before,
            reference_sha256: evidence.before_sha256,
        }
        .check_inputs(evidence.after)?;
        if hex_digest(Sha256::digest(evidence.after)) != evidence.after_sha256 {
            return Err("provider map or report differs from its independently retained SHA-256");
        }
        let read = |day, report: &[u8]| {
            ProviderAssignments::read(
                directory.owner,
                !directory.groups.is_empty(),
                entry.baseline.scope(),
                &directory.authority_id,
                day,
                evidence.map,
                report,
            )
        };
        let before = read(
            parse_export_date(&self.archive.captured_on)?,
            evidence.before,
        )?;
        let after = read(self.as_of, evidence.after)?;
        Ok((
            directory.compare_provider(&entry.baseline, &before, Phase::Before, &before)?,
            directory.compare_provider(&entry.baseline, &after, Phase::After, &before)?,
        ))
    }
}
