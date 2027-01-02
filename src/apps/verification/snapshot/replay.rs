//! Historical receipts are reproducible evidence, not fresh observations.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    Coverage, GroupOverlap, MAX_SIZE, ProviderEvidence, ProviderHandoff, ProviderOutcomes,
    Receipts, Snapshot, Status, hex_digest, parse_export_date,
};
use crate::apps::middleware;
use crate::apps::middleware::receiver::{Attempt, ReceiverJournal, Verified};

/// A pinned historical comparison. The private snapshot cannot be reused to
/// create templates or issue new receipts for expired observation dates.
pub struct Replay {
    snapshot: Snapshot,
    coverage: Coverage,
    version: u8,
    digest: String,
    workflow: Option<middleware::Review>,
}

/// Assignment counts, not distinct people, changes made or money saved.
#[derive(Default, Debug, Serialize)]
pub struct Outcomes {
    /// Observations agree with the expected assignment and access.
    pub matched: usize,
    /// At least one required tier was not reported.
    pub incomplete: usize,
    /// Conflicting assignment, administrator or access evidence.
    pub differs: usize,
    /// Access loss still requires a separate investigation.
    pub access_review: usize,
}

/// Separate the selected changes from other original assignments.
#[derive(Default, Debug, Serialize)]
pub struct ApplicationOutcomes {
    /// Original records selected in the worklist.
    pub selected: Outcomes,
    /// Other original records, absent for selection-only comparisons.
    pub unselected: Option<Outcomes>,
}

/// Minimized results returned only after reproducing the exact original receipt.
#[derive(Debug, Serialize)]
pub struct ReplaySummary {
    /// UTC day of the independent observations, not the replay date.
    pub observed_date: String,
    /// Original comparison format, including its decision and simulation bindings.
    pub receipt_version: u8,
    /// Whether the comparison included every original assignment.
    pub coverage: Coverage,
    /// Number of original records consistent with their observations.
    pub matched: usize,
    /// All nonmatching records, including unresolved access loss.
    pub needs_review: usize,
    /// Grouped by catalog key, without profile names or individual records.
    pub applications: BTreeMap<String, ApplicationOutcomes>,
}

/// Original joint receipt plus separately collected Okta or Entra evidence.
#[derive(Debug, Serialize)]
pub struct ProviderReplay {
    /// Reproduced application and normalized directory outcomes.
    pub effective: ReplaySummary,
    /// All provider assignments against the original snapshot.
    pub before_provider: ProviderOutcomes,
    /// All provider assignments against only the selected downgrade.
    pub after_provider: ProviderOutcomes,
}

impl ProviderReplay {
    /// Agreement requires both provider exports and the whole joint receipt.
    pub fn exact_match(&self) -> bool {
        self.effective.needs_review == 0
            && self.before_provider.reconciled()
            && self.after_provider.reconciled()
    }
}

/// Separate evidence about application access and the rules controlling it.
#[derive(Debug, Serialize)]
pub struct WorkflowReplay {
    /// Exact reproduction of the original whole-inventory comparison.
    pub effective: ReplaySummary,
    /// Independently observed workflow effects, not a simulation.
    pub middleware: middleware::GrantSummary,
}

impl WorkflowReplay {
    /// Neither layer may override an unresolved outcome in the other.
    pub fn exact_match(&self) -> bool {
        self.effective.needs_review == 0
            && self.middleware.matched > 0
            && self.middleware.incomplete == 0
            && self.middleware.differs == 0
            && self.middleware.unexpected == 0
    }
}

impl Replay {
    /// Check independently retained snapshot and receipt digests, then read the
    /// original scope, coverage and date. Use [`Self::check`] to reproduce the
    /// receipt before relying on any results. Neither digest authenticates the sender.
    pub fn parse_pinned(
        snapshot: &[u8],
        snapshot_sha256: &str,
        worklist: &[u8],
        receipt: &[u8],
        receipt_sha256: &str,
        today: Date,
    ) -> Result<Self, &'static str> {
        // Only route from this header. The entire document, including nested
        // results and all digests, must match the regenerated CLI encoding.
        #[derive(Deserialize)]
        struct Header {
            version: u8,
            kind: String,
            profile: Option<String>,
            snapshot_sha256: String,
            observed_date: String,
            coverage: Coverage,
        }
        if receipt.len() > MAX_SIZE {
            return Err("comparison receipt exceeds 64 MiB");
        }
        let digest = hex_digest(Sha256::digest(receipt));
        if !digest.eq_ignore_ascii_case(receipt_sha256) {
            return Err("receipt differs from the expected SHA-256");
        }
        let header: Header = serde_json::from_slice(receipt)
            .map_err(|_| "expected a snapshot comparison receipt")?;
        let profile = match (header.kind.as_str(), header.profile.as_deref()) {
            ("manual_evidence_comparison", Some(key)) => Some(key),
            ("manual_portfolio_comparison", None) => None,
            _ => return Err("expected a single or portfolio snapshot comparison"),
        };
        let date = parse_export_date(&header.observed_date)?;
        if date > today {
            return Err("future observation date; check the UTC date");
        }
        if !(3..=8).contains(&header.version)
            || !header.snapshot_sha256.eq_ignore_ascii_case(snapshot_sha256)
        {
            return Err("receipt does not reference the expected assignment snapshot");
        }
        let snapshot = Snapshot::load(snapshot, snapshot_sha256, worklist, profile, date)?;
        if (header.version == 7) != (snapshot.archive.version == 3)
            || (header.version == 8) != (snapshot.archive.version == 4)
            || (header.version >= 7 && header.coverage != Coverage::WholeInventory)
        {
            return Err(
                "directory snapshots require a whole-inventory receipt (v7 groups, v8 direct)",
            );
        }
        let workflow = snapshot
            .archive
            .dry_run_sha256
            .as_ref()
            .map(|_| middleware::Review::parse(worklist))
            .transpose()?;
        Ok(Self {
            snapshot,
            coverage: header.coverage,
            version: header.version,
            digest,
            workflow,
        })
    }

    /// Exact private observation keys to supply. Not for public display.
    pub fn profiles(&self) -> impl Iterator<Item = &str> {
        self.snapshot.profiles()
    }

    /// Whether the original comparison used a directory of profile CSVs.
    pub fn is_portfolio(&self) -> bool {
        self.snapshot.archive.all
    }

    /// Recompute the entire comparison from the original CSV bytes. An exact
    /// replay can still contain unresolved outcomes; inspect `needs_review`.
    pub fn check(&self, observations: &BTreeMap<&str, &[u8]>) -> Result<ReplaySummary, String> {
        if !self.profiles().eq(observations.keys().copied()) {
            return Err("expected observations for exactly the snapshot profiles".into());
        }
        self.check_with(None, |key| Ok(observations[key]))
    }

    /// Reproduce a joint v7 receipt using both original independent exports.
    /// A matching application seat cannot clear a directory discrepancy.
    pub fn check_groups(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<ReplaySummary, String> {
        if self.version != 7 {
            return Err("group verification requires a joint v7 receipt".into());
        }
        self.check_with(Some(directory_json), |_| Ok(application_csv))
    }

    /// Reproduce a joint v8 receipt for a direct in-place assignment.
    pub fn check_direct(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
    ) -> Result<ReplaySummary, String> {
        if self.version != 8 {
            return Err("direct verification requires a joint v8 receipt".into());
        }
        self.check_with(Some(directory_json), |_| Ok(application_csv))
    }

    /// Also reconstruct the pinned direct routing on the original capture day.
    /// No historical routing is returned. Inspect `needs_review` on success.
    pub fn check_direct_with_review(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        before_application_csv: &[u8],
        before_directory_json: &[u8],
        review_sha256: &str,
    ) -> Result<ReplaySummary, String> {
        self.check_direct_pin(before_application_csv, before_directory_json, review_sha256)?;
        self.check_direct(application_csv, directory_json)
    }

    pub(crate) fn check_direct_pin(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        pin: &str,
    ) -> Result<(), &'static str> {
        if self.version != 8 {
            return Err("checked direct routing requires a joint v8 receipt");
        }
        let captured = parse_export_date(&self.snapshot.archive.captured_on)?;
        let review =
            self.snapshot
                .reconstruct_direct_review(captured, application_csv, directory_json)?;
        let bytes =
            serde_json::to_vec_pretty(&review).map_err(|_| "cannot encode direct routing")?;
        if !hex_digest(Sha256::digest(bytes)).eq_ignore_ascii_case(pin) {
            return Err(
                "original observations did not reproduce the checked direct review SHA-256",
            );
        }
        Ok(())
    }

    /// Reconstruct the checked v2 routing against its independently saved digest,
    /// then reproduce the joint v7 receipt. Pre-change evidence is from capture
    /// day; the original outcome may have been observed later. Never returns
    /// historical routing for reuse. Inspect `needs_review` even on success.
    pub fn check_groups_with_review(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        before_application_csv: &[u8],
        before_directory_json: &[u8],
        review_sha256: &str,
    ) -> Result<ReplaySummary, String> {
        self.check_review_pin(before_application_csv, before_directory_json, review_sha256)?;
        self.check_groups(application_csv, directory_json)
    }

    pub(crate) fn check_review_pin(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        pin: &str,
    ) -> Result<(), &'static str> {
        if self.version != 7 {
            return Err("checked group routing requires a joint v7 receipt");
        }
        let captured = parse_export_date(&self.snapshot.archive.captured_on)?;
        self.snapshot
            .reproduce_group_review(captured, application_csv, directory_json, pin)?;
        Ok(())
    }

    /// Reproduce both the checked routing and intermediate checkpoint on capture
    /// day, then the final joint receipt on its own observation day. A verified
    /// checkpoint cannot excuse a remaining source grant in the final result.
    pub fn check_groups_with_overlap(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        evidence: GroupOverlap<'_>,
        overlap_sha256: &str,
    ) -> Result<ReplaySummary, String> {
        self.check_overlap_pin(evidence, overlap_sha256)?;
        self.check_groups(application_csv, directory_json)
    }

    pub(crate) fn check_overlap_pin(
        &self,
        evidence: GroupOverlap<'_>,
        pin: &str,
    ) -> Result<(), &'static str> {
        if self.version != 7 {
            return Err("group overlap requires a joint v7 receipt");
        }
        let captured = parse_export_date(&self.snapshot.archive.captured_on)?;
        let (_, digest) = self
            .snapshot
            .reconstruct_group_overlap(captured, evidence)?;
        if !digest.eq_ignore_ascii_case(pin) {
            return Err("original observations did not reproduce the group overlap SHA-256");
        }
        Ok(())
    }

    /// Reproduce checked routing and a joint receipt (v7 groups or v8 direct),
    /// then compare independently pinned provider exports for both dates.
    /// This cannot establish their provenance or whether a check ran at handoff.
    pub fn check_provider(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        before_application_csv: &[u8],
        before_directory_json: &[u8],
        review_sha256: &str,
        evidence: ProviderEvidence<'_>,
    ) -> Result<ProviderReplay, String> {
        let effective = match self.version {
            7 => self.check_groups_with_review(
                application_csv,
                directory_json,
                before_application_csv,
                before_directory_json,
                review_sha256,
            )?,
            8 => self.check_direct_with_review(
                application_csv,
                directory_json,
                before_application_csv,
                before_directory_json,
                review_sha256,
            )?,
            _ => return Err("provider replay requires a joint v7 or v8 receipt".into()),
        };
        self.with_provider(effective, evidence)
    }

    /// As [`Self::check_provider`], also requiring the exact map and pre-change
    /// provider report bound to the independently retained handoff. A successful
    /// replay can still report discrepancies. Check [`ProviderReplay::exact_match`].
    pub fn check_provider_handoff(
        &self,
        application_csv: &[u8],
        directory_json: &[u8],
        before_application_csv: &[u8],
        before_directory_json: &[u8],
        pins: &ProviderHandoff,
        evidence: ProviderEvidence<'_>,
    ) -> Result<ProviderReplay, String> {
        pins.check_binding(&evidence)?;
        self.check_provider(
            application_csv,
            directory_json,
            before_application_csv,
            before_directory_json,
            &pins.review_sha256,
            evidence,
        )
    }

    pub(crate) fn with_provider(
        &self,
        effective: ReplaySummary,
        evidence: ProviderEvidence<'_>,
    ) -> Result<ProviderReplay, String> {
        let (before_provider, after_provider) = self.snapshot.provider_outcomes(evidence)?;
        Ok(ProviderReplay {
            effective,
            before_provider,
            after_provider,
        })
    }

    /// Reproduce a whole-inventory middleware receipt (v4 or v6) from its
    /// original application CSV, then check a separately pinned, same-day
    /// `middleware_observations` v1 export. This does not prove who acted.
    pub fn check_with_middleware(
        &self,
        application_csv: &[u8],
        workflow_json: &[u8],
        workflow_sha256: &str,
    ) -> Result<WorkflowReplay, String> {
        self.compare_workflow(application_csv, workflow_json, workflow_sha256, None, None)
    }

    /// Additionally require the exact independently pinned receiver route used
    /// for one decision-bound request. A correct tier from a different workflow
    /// rule is a mismatch. This does not establish delivery or receiver approval.
    pub fn check_with_route(
        &self,
        application_csv: &[u8],
        workflow_json: &[u8],
        workflow_sha256: &str,
        route_json: &[u8],
        route_sha256: &str,
    ) -> Result<WorkflowReplay, String> {
        self.compare_workflow(
            application_csv,
            workflow_json,
            workflow_sha256,
            Some((route_json, route_sha256)),
            None,
        )
    }

    /// Reproduce a completed local receiver journal from independently retained
    /// historical evidence. A failed, interrupted or mismatched journal is an
    /// error, never approval to retry. No current workspace or host is used.
    pub fn check_receiver(
        &self,
        application_csv: &[u8],
        workflow_json: &[u8],
        workflow_sha256: &str,
        route_json: &[u8],
        route_sha256: &str,
        evidence: ReceiverJournal<'_>,
    ) -> Result<WorkflowReplay, String> {
        self.compare_workflow(
            application_csv,
            workflow_json,
            workflow_sha256,
            Some((route_json, route_sha256)),
            Some(evidence),
        )
    }

    fn compare_workflow(
        &self,
        application_csv: &[u8],
        workflow_json: &[u8],
        workflow_sha256: &str,
        route: Option<(&[u8], &str)>,
        journal: Option<ReceiverJournal<'_>>,
    ) -> Result<WorkflowReplay, String> {
        let review = self
            .workflow
            .as_ref()
            .filter(|_| matches!(self.version, 4 | 6) && self.coverage == Coverage::WholeInventory)
            .ok_or("use a whole-inventory middleware receipt (v4 or v6)")?;
        let (effective, receipt) = self.reproduce(None, |_| Ok(application_csv))?;
        let route = match route {
            None => None,
            Some((bytes, pin)) if self.version == 6 => Some((
                review.route(
                    bytes,
                    pin,
                    &self.snapshot.sha256,
                    &self.snapshot.archive.captured_on,
                )?,
                pin,
            )),
            Some(_) => return Err("a workflow route requires a decision-bound v6 receipt".into()),
        };
        let middleware = review.compare_grants(
            workflow_json,
            workflow_sha256,
            &self.digest,
            &effective.observed_date,
            route.as_ref().map(|(route, _)| route),
        )?;
        let outcome = WorkflowReplay {
            effective,
            middleware,
        };
        if let Some(evidence) = journal {
            let (route, pin) = route.ok_or("receiver journal requires a dedicated route")?;
            let day = self.snapshot.as_of;
            self.snapshot.submission_pins()?;
            if !outcome.exact_match() || evidence.after_grants.len() > MAX_SIZE {
                return Err("receiver verification requires complete matching evidence".into());
            }
            let (id, envelope) =
                review.submission(&route, pin, &self.snapshot.archive.worklist_sha256)?;
            let request = review.received(id, day, route)?;
            let (attempt, _) = Attempt::check(
                &request,
                &self.snapshot,
                hex_digest(Sha256::digest(envelope)),
                evidence.before_grants,
                evidence.before_app,
            )?;
            if !crate::apps::grants::workflow_transition(
                &request,
                evidence.before_grants,
                evidence.after_grants,
            )? {
                return Err("the recorded workflow grant change differs from the selection".into());
            }
            evidence.check(
                &attempt,
                &Verified {
                    receipt,
                    receipt_sha256: self.digest.clone(),
                    access_sha256: hex_digest(Sha256::digest(application_csv)),
                    grants_sha256: hex_digest(Sha256::digest(evidence.after_grants)),
                    workflow_sha256: workflow_sha256.to_ascii_lowercase(),
                },
            )?;
        }
        Ok(outcome)
    }

    pub(crate) fn check_with<T: AsRef<[u8]>>(
        &self,
        directory: Option<&[u8]>,
        read: impl FnMut(&str) -> Result<T, String>,
    ) -> Result<ReplaySummary, String> {
        self.reproduce(directory, read).map(|(summary, _)| summary)
    }

    fn reproduce<T: AsRef<[u8]>>(
        &self,
        directory: Option<&[u8]>,
        mut read: impl FnMut(&str) -> Result<T, String>,
    ) -> Result<(ReplaySummary, Vec<u8>), String> {
        if (self.version >= 7) != directory.is_some() {
            return Err(
                "supply --directory-observed exactly for directory receipts (v7 or v8)".into(),
            );
        }
        let archive = &self.snapshot.archive;
        let mut receipts = Receipts::new(
            self.snapshot.as_of,
            self.coverage,
            &archive.worklist_sha256,
            Some(&self.snapshot),
        );
        let mut applications = BTreeMap::<String, ApplicationOutcomes>::new();
        for (key, entry) in &archive.profiles {
            let results = receipts
                .add(key, entry, read(key)?.as_ref(), directory)
                .map_err(|_| "cannot compare the original observations; check scope, date, coverage and identity")?;
            let app = applications
                .entry(entry.baseline.scope().application.to_owned())
                .or_default();
            if self.coverage == Coverage::WholeInventory {
                app.unselected.get_or_insert_default();
            }
            let selected = entry.baseline.selection();
            for (record, status) in results {
                let counts = if selected.contains_key(&record) {
                    &mut app.selected
                } else {
                    app.unselected
                        .as_mut()
                        .ok_or("unexpected unselected record")?
                };
                match status {
                    Status::Matches => counts.matched += 1,
                    Status::Incomplete => counts.incomplete += 1,
                    Status::Differs => counts.differs += 1,
                    Status::AccessReview => counts.access_review += 1,
                }
            }
        }
        let comparison = receipts.finish(archive.all)?;
        let (receipt, digest) = comparison.export()?;
        if digest != self.digest {
            return Err("original observations did not reproduce the exact receipt".into());
        }
        Ok((
            ReplaySummary {
                observed_date: self.snapshot.as_of.to_string(),
                receipt_version: self.version,
                coverage: self.coverage,
                matched: comparison.matched,
                needs_review: comparison.needs_review,
                applications,
            },
            receipt,
        ))
    }
}
