//! Private review sheets for external reviewers. No inventory, credentials or
//! authority to change access. The originating operator must recheck the result
//! against the exact audit and fresh sources before using any selection.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    Baseline, Baselines, Details, Finding, Mapped, Portfolio, Summary, Workspace,
    handoff::{Disclosure, bundle, manual_worklist},
};
use crate::apps::{
    evidence::{Action, Owner},
    middleware, valid_key,
    verification::snapshot::{self, DecisionBinding, DirectoryMode, Entry},
};
use crate::people::{fresh_export, parse_export_date};

const KIND: &str = "manual_review_decisions";
const INVALID: &str = "invalid decision sheet";
pub(crate) const MAX_SIZE: usize = 64 * 1024 * 1024;

/// A recorded business decision, not authorization or an execution result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Leave this assignment unchanged while awaiting review.
    Pending,
    /// Retain this assignment.
    Declined,
    /// Include a proposed change that preserves application access.
    Accepted,
    /// Include separately reviewed access loss. Still requires explicit acknowledgement.
    AcceptedAccessLoss,
}

/// The fields a reviewer must match to independently supplied evidence.
#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    /// Local profile key, not an account identifier.
    pub profile: String,
    /// Original logical CSV record, counting the header as 1.
    pub record: usize,
    /// Source license key.
    pub license: String,
    /// Proposed operation on this application only.
    pub action: Action,
    /// Destination key for a downgrade, null otherwise.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub target: Option<String>,
    /// Responsible management system.
    pub owner: Owner,
    /// Whether this action may remove access to the application.
    pub access_loss_review: bool,
}

impl Movement {
    pub(crate) fn from_proposal(
        profile: &str,
        proposal: super::Proposal,
    ) -> Result<Self, &'static str> {
        let super::Proposal::Mapped {
            record,
            license,
            action,
            target,
            owner,
            access_loss_review,
            ..
        } = proposal
        else {
            return Err("expected a mapped proposal");
        };
        Ok(Self {
            profile: profile.to_owned(),
            record,
            license,
            action,
            target,
            owner,
            access_loss_review,
        })
    }

    fn key(&self) -> (&str, usize) {
        (&self.profile, self.record)
    }

    fn validate(&self, decision: Decision, reference: Option<&str>) -> Result<(), &'static str> {
        if !valid_key(&self.profile)
            || self.record < 2
            || !valid_key(&self.license)
            || matches!(self.action, Action::Keep | Action::Review)
            || self.owner == Owner::Hybrid
            || self.action.access_risk() != self.access_loss_review
            || (self.action == Action::Downgrade) != self.target.is_some()
            || self
                .target
                .as_ref()
                .is_some_and(|t| !valid_key(t) || *t == self.license)
        {
            return Err(INVALID);
        }
        if decision == Decision::Pending {
            return reference
                .is_none()
                .then_some(())
                .ok_or("pending decisions require a null reference");
        }
        if !reference.is_some_and(valid_key) {
            return Err(
                "use a private reference key such as review-42 for each completed decision",
            );
        }
        if decision != Decision::Declined
            && (decision == Decision::AcceptedAccessLoss) != self.access_loss_review
        {
            return Err(
                "use accepted_access_loss only for separately reviewed access loss; use accepted for other proposals",
            );
        }
        Ok(())
    }
}

/// A proposal and its externally recorded disposition.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// Original proposal. Do not match by position alone.
    pub proposal: Movement,
    /// Pending until an external review is recorded.
    pub decision: Decision,
    /// Opaque local key for the external decision. Never a name, email or URL.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub reference: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    kind: String,
    version: u8,
    audit_sha256: String,
    items: Vec<Item>,
}

/// A minimized `manual_review_decisions` v1 document. Record numbers can
/// identify people with the original roster. The format has no signature.
#[derive(Serialize)]
#[serde(transparent)]
pub struct DecisionSheet(Document);

/// Aggregate dispositions in one checked sheet. Accepted counts are disjoint.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct DecisionCounts {
    /// Cases still awaiting a decision.
    pub pending: usize,
    /// Proposals the reviewer declined.
    pub declined: usize,
    /// Accepted proposals that preserve application access.
    pub accepted: usize,
    /// Separately accepted proposals that can remove application access.
    pub accepted_access_loss: usize,
}

/// Private operator output for mapped proposals. Send only the necessary
/// sheet to the reviewer, never the financial audit or original inventories.
pub struct DecisionReview {
    /// Exact `audit --all --report-details proposals` JSON for this workspace.
    /// Keep these bytes intact for subsequent comparison and CLI handoff.
    pub audit_json: Vec<u8>,
    /// Pending mapped proposals in profile and original CSV order. Never Figma.
    pub sheet: DecisionSheet,
}

/// A private, accepted-only forecast and original assignments for later
/// comparison. Not a CLI archive, worklist, approval or execution result.
pub struct DecisionCapture {
    /// Forecast for the complete portfolio, holding all other assignments unchanged.
    pub portfolio: Portfolio,
    /// All assignments in each selected profile, including protected users.
    /// Keys are local profile names. Never includes Figma.
    pub baselines: BTreeMap<String, Baseline>,
    /// Lowercase SHA-256 of the exact original proposal audit.
    pub audit_sha256: String,
    /// Lowercase SHA-256 of the exact response, not a reserialized sheet.
    pub sheet_sha256: String,
}

/// Private CLI-compatible files for an accepted-only manual or middleware review.
/// Neither file authorizes a change. Keep the original evidence and obtain
/// independent approval before acting.
pub struct DecisionArchive {
    /// Forecast including held subscriptions and shared agreements.
    pub portfolio: Portfolio,
    /// Minimized manual bundle v2 or the original private middleware request v1.
    pub worklist_json: Vec<u8>,
    /// Lowercase SHA-256 of the exact worklist bytes, also bound into the snapshot.
    pub worklist_sha256: String,
    /// Assignment snapshot v2 (v3 for groups, v4 for direct IdP grants), including stable IDs and linkable
    /// email digests for all assignments of the selected subscriptions.
    pub snapshot_json: Vec<u8>,
    /// Retain separately for [`crate::apps::verification::Snapshot::parse_pinned`].
    pub snapshot_sha256: String,
}

enum Handoff {
    Manual {
        include_access_loss: bool,
    },
    Directory {
        mode: DirectoryMode,
        hold_figma: bool,
    },
    Request,
    Middleware {
        worklist_sha256: String,
        dry_run_sha256: String,
    },
}

pub(super) struct ArchiveBuilder {
    handoff: Handoff,
    pub(super) submission: Option<(middleware::Route, bool)>,
    bindings: BTreeMap<(String, String), (String, String)>,
    profiles: BTreeMap<String, Entry>,
    worklists: BTreeMap<String, serde_json::Value>,
}

impl ArchiveBuilder {
    pub(super) fn strict_hold(&self) -> Option<bool> {
        match self.handoff {
            Handoff::Directory { hold_figma, .. } => Some(hold_figma),
            _ => self.submission.as_ref().map(|(_, hold)| *hold),
        }
    }

    fn new(handoff: Handoff) -> Self {
        Self {
            handoff,
            submission: None,
            bindings: BTreeMap::new(),
            profiles: BTreeMap::new(),
            worklists: BTreeMap::new(),
        }
    }

    pub(super) fn bind(&mut self, key: &str, summary: &Summary, review_id: &str) {
        self.bindings.insert(
            (summary.application.clone(), summary.workspace.clone()),
            (key.into(), review_id.into()),
        );
    }

    pub(super) fn capture(
        &mut self,
        scope: (String, String),
        input: &Mapped<'_>,
        rows: &[Finding],
        scenario: &Summary,
    ) -> Result<(), &'static str> {
        let (key, review_id) = self
            .bindings
            .remove(&scope)
            .ok_or("missing review binding")?;
        let work = match self.handoff {
            Handoff::Manual { .. } | Handoff::Directory { .. } => manual_worklist(
                &key,
                &review_id,
                input.policy,
                scenario,
                rows,
                Disclosure::Proposals,
                matches!(
                    self.handoff,
                    Handoff::Manual {
                        include_access_loss: true
                    }
                ),
            )?,
            Handoff::Request | Handoff::Middleware { .. } => {
                if !self.worklists.is_empty() {
                    return Err(
                        "middleware requests require all accepted decisions to be for one profile",
                    );
                }
                if let Some((route, _)) = &self.submission {
                    route.check_grants(input.grants, rows)?;
                }
                middleware::Review::selected(
                    &key,
                    &review_id,
                    input.scope,
                    input.policy,
                    input.grants,
                    rows,
                )?
            }
        };
        if !matches!(self.handoff, Handoff::Request) {
            let mut entry = Entry {
                review_id,
                inventory_date: input.as_of.to_string(),
                baseline: Baseline::capture(rows, input.scope)?,
                directory: None,
            };
            if let Handoff::Directory { mode, .. } = self.handoff {
                entry.bind_directory(mode, input.policy, input.grants, rows)?;
            }
            self.profiles.insert(key.clone(), entry);
        }
        self.worklists.insert(key, work);
        Ok(())
    }

    fn encode(work: &serde_json::Value) -> Result<(Vec<u8>, String), &'static str> {
        let bytes = serde_json::to_vec_pretty(work).map_err(|_| "cannot encode worklist")?;
        if bytes.len() > MAX_SIZE {
            return Err("worklist exceeds 64 MiB");
        }
        let digest = crate::hex_digest(Sha256::digest(&bytes));
        Ok((bytes, digest))
    }

    fn finish(
        self,
        portfolio: Portfolio,
        today: Date,
        binding: DecisionBinding,
    ) -> Result<DecisionArchive, &'static str> {
        if self.worklists.is_empty() {
            return Err("no accepted proposals to capture");
        }
        let (profile, work, simulation) = match self.handoff {
            Handoff::Manual { .. } | Handoff::Directory { .. } => {
                (None, bundle(self.worklists, Disclosure::Proposals), None)
            }
            Handoff::Request => return Err("a middleware snapshot requires an exact simulation"),
            Handoff::Middleware {
                worklist_sha256,
                dry_run_sha256,
            } => {
                let (key, work) = self
                    .worklists
                    .into_iter()
                    .next()
                    .ok_or("missing middleware request")?;
                (Some(key), work, Some((worklist_sha256, dry_run_sha256)))
            }
        };
        let (worklist_json, worklist_sha256) = Self::encode(&work)?;
        let dry_run_sha256 = match simulation {
            Some((original, _)) if original != worklist_sha256 => {
                return Err("middleware request does not match the accepted decisions");
            }
            Some((_, digest)) => Some(digest),
            None => None,
        };
        let snapshot_json = snapshot::encode(
            &snapshot::verification_entries(profile.as_deref(), &work)?,
            self.profiles,
            today,
            profile.is_none(),
            worklist_sha256.clone(),
            dry_run_sha256,
            Some(binding),
        )?;
        Ok(DecisionArchive {
            portfolio,
            worklist_json,
            worklist_sha256,
            snapshot_sha256: crate::hex_digest(Sha256::digest(&snapshot_json)),
            snapshot_json,
        })
    }
}

impl Workspace<'_> {
    /// Create a CLI-compatible audit and pending decisions for every mapped
    /// profile. Requires fresh inventories and at least one proposal. Figma
    /// keeps its separate approval workflow, even when it has no proposals.
    pub fn decision_template(&self, today: Date) -> Result<DecisionReview, String> {
        if self.profiles().any(|(_, s)| s.application == "figma") {
            return Err("Figma uses separate approvals; use decision_template_holding_figma for a mixed workspace".into());
        }
        self.decision_review(today, today, None)
    }

    /// Prepare mapped decisions while retaining Figma subscriptions in the
    /// audit and forecast. Requires at least one Figma profile and one mapped
    /// proposal. The sheet binds the entire audit but cannot select Figma.
    pub fn decision_template_holding_figma(&self, today: Date) -> Result<DecisionReview, String> {
        if !self.profiles().any(|(_, s)| s.application == "figma") {
            return Err("expected a Figma profile to hold unchanged".into());
        }
        self.decision_review(today, today, None)
    }

    /// Rebuild the exact original proposal audit against the complete current
    /// workspace and forecast accepted items only. Figma inputs must still match,
    /// but every Figma assignment stays unchanged. Recombine team replies into
    /// a full sheet first. Set `include_access_loss` only after separate review.
    /// The caller verifies the source and exact response bytes independently.
    /// This does not authorize or execute any operation.
    pub fn preview_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &DecisionSheet,
        include_access_loss: bool,
    ) -> Result<Portfolio, String> {
        self.decision_scenario(today, audit_json, sheet, include_access_loss, None)
    }

    /// Recheck the entire audit and a separately pinned full response, then
    /// capture the assignments used to price accepted changes. Requires at
    /// least one acceptance and stable IDs throughout each selected inventory.
    /// Figma stays unchanged. Acknowledge access loss only after separate review.
    /// The host must protect these baselines and bind any external worklist.
    pub fn capture_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        include_access_loss: bool,
    ) -> Result<DecisionCapture, String> {
        let sheet = DecisionSheet::parse_pinned(response, expected_sha256)?;
        let mut by_scope = Baselines::new();
        let portfolio = self.decision_scenario(
            today,
            audit_json,
            &sheet,
            include_access_loss,
            Some(Details::Baselines(&mut by_scope)),
        )?;
        if by_scope.is_empty() {
            return Err("no accepted proposals to capture".into());
        }
        let mut baselines = BTreeMap::new();
        for (key, scope) in self.profiles() {
            if let Some(baseline) =
                by_scope.remove(&(scope.application.into(), scope.workspace.into()))
            {
                baselines.insert(key.to_owned(), baseline);
            }
        }
        if !by_scope.is_empty() {
            return Err("missing profile for captured assignments".into());
        }
        Ok(DecisionCapture {
            portfolio,
            baselines,
            audit_sha256: sheet.audit_sha256().into(),
            sheet_sha256: expected_sha256.to_ascii_lowercase(),
        })
    }

    /// Recheck a full, pinned response as in [`Self::capture_decisions`] and
    /// generate both files for `verify --all` from the same forecast. Pass
    /// `true` only after separate access-loss review. Figma is always held.
    /// Store the exact bytes privately without overwriting earlier evidence.
    /// This does not read or verify a pre-existing handoff, or execute it.
    pub fn archive_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        include_access_loss: bool,
    ) -> Result<DecisionArchive, String> {
        self.archive(
            today,
            audit_json,
            response,
            expected_sha256,
            Handoff::Manual {
                include_access_loss,
            },
        )
    }

    /// Capture a private directory group snapshot v3 and manual bundle v2.
    /// Requires today's complete audit, a closed pinned sheet and exactly one
    /// accepted downgrade between dedicated populated groups. Set `hold_figma`
    /// exactly when Figma is in scope. No group change is authorized or sent.
    pub fn archive_group_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        hold_figma: bool,
    ) -> Result<DecisionArchive, String> {
        self.archive(
            today,
            audit_json,
            response,
            expected_sha256,
            Handoff::Directory {
                mode: DirectoryMode::Groups,
                hold_figma,
            },
        )
    }

    /// Like [`Self::archive_group_decisions`], but for one downgrade in place
    /// on a personal direct IdP grant. Snapshot v4 binds every principal and
    /// grant ID. Never use for removal, reassignment or shared access.
    pub fn archive_direct_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        hold_figma: bool,
    ) -> Result<DecisionArchive, String> {
        self.archive(
            today,
            audit_json,
            response,
            expected_sha256,
            Handoff::Directory {
                mode: DirectoryMode::Direct,
                hold_figma,
            },
        )
    }

    /// Prepare a private `middleware_review_only` v1 request and its SHA-256.
    /// Requires the full pinned response, the original proposal audit, and a
    /// separately reviewed [`Self::records_audit`] for the one accepted profile.
    /// All accepted assignments must preserve access and share a corroborated
    /// workflow authority. Figma stays unchanged. Keep the exact bytes private:
    /// they identify application users and grants. Nothing is sent or authorized.
    pub fn middleware_request(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        records_json: &[u8],
    ) -> Result<(Vec<u8>, String), String> {
        if records_json.len() > MAX_SIZE {
            return Err("records audit exceeds 64 MiB".into());
        }
        let sheet = DecisionSheet::parse_pinned(response, expected_sha256)?;
        let mut request = ArchiveBuilder::new(Handoff::Request);
        self.decision_scenario(
            today,
            audit_json,
            &sheet,
            false,
            Some(Details::Archive(&mut request)),
        )?;
        let (key, work) = request
            .worklists
            .first_key_value()
            .ok_or("no accepted proposals")?;
        if self.records_audit(today, key)? != records_json {
            return Err("expected the exact records audit for the accepted profile".into());
        }
        Ok(ArchiveBuilder::encode(work)?)
    }

    /// Recheck a complete pinned decision sheet against a separately prepared
    /// private middleware request and today's independently pinned simulation.
    /// All acceptances must match that single profile, workflow and selection.
    /// Rechecks held subscriptions, including Figma, and never permits access
    /// loss. Keep the returned snapshot and its digest separately for later
    /// comparison. This neither sends the request nor authorizes execution.
    pub fn archive_middleware_decisions(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        simulation: middleware::Simulation<'_>,
    ) -> Result<DecisionArchive, String> {
        let dry_run_sha256 = simulation.check(today)?;
        self.archive(
            today,
            audit_json,
            response,
            expected_sha256,
            Handoff::Middleware {
                worklist_sha256: crate::hex_digest(Sha256::digest(simulation.worklist)),
                dry_run_sha256,
            },
        )
    }

    /// Preview one same-day local middleware submission using the complete
    /// supplied workspace, including declined proposals and held subscriptions.
    /// Returns the accepted-only forecast and expected SHA-256 of the private
    /// envelope, never its contents or an approval. Supply the actual UTC day.
    /// This cannot inspect a queue, detect prior delivery or authorize a send.
    pub fn preview_submission(
        &self,
        today: Date,
        inputs: &middleware::SubmissionInputs<'_>,
    ) -> Result<(Portfolio, String), String> {
        let (forecast, pin, _) = self.checked_submission(today, inputs)?;
        Ok((forecast, pin))
    }

    pub(in crate::apps) fn checked_submission(
        &self,
        today: Date,
        inputs: &middleware::SubmissionInputs<'_>,
    ) -> Result<(Portfolio, String, snapshot::Snapshot), String> {
        let checked = inputs.bindings(today)?;
        let mut archive = ArchiveBuilder::new(Handoff::Middleware {
            worklist_sha256: checked.worklist_sha256,
            dry_run_sha256: checked.dry_run_sha256,
        });
        archive.submission = Some((checked.route, inputs.hold_figma));
        let portfolio = self.decision_scenario(
            today,
            inputs.audit_json,
            &checked.sheet,
            false,
            Some(Details::Archive(&mut archive)),
        )?;
        let rebuilt = archive.finish(portfolio, today, checked.decisions)?;
        if rebuilt.snapshot_json != inputs.snapshot {
            return Err("current assignments no longer reproduce the reviewed snapshot".into());
        }
        let (_, bytes) = checked.envelope;
        Ok((
            rebuilt.portfolio,
            crate::hex_digest(Sha256::digest(bytes)),
            checked.snapshot,
        ))
    }

    fn archive(
        &self,
        today: Date,
        audit_json: &[u8],
        response: &[u8],
        expected_sha256: &str,
        handoff: Handoff,
    ) -> Result<DecisionArchive, String> {
        let sheet = DecisionSheet::parse_pinned(response, expected_sha256)?;
        if matches!(handoff, Handoff::Directory { .. }) {
            sheet.check_directory_selection()?;
        }
        let include_access_loss = matches!(
            handoff,
            Handoff::Manual {
                include_access_loss: true
            }
        );
        let mut archive = ArchiveBuilder::new(handoff);
        let portfolio = self.decision_scenario(
            today,
            audit_json,
            &sheet,
            include_access_loss,
            Some(Details::Archive(&mut archive)),
        )?;
        Ok(archive.finish(
            portfolio,
            today,
            DecisionBinding {
                audit_sha256: sheet.audit_sha256().into(),
                sheet_sha256: expected_sha256.to_ascii_lowercase(),
            },
        )?)
    }

    pub(super) fn decision_scenario(
        &self,
        today: Date,
        audit_json: &[u8],
        sheet: &DecisionSheet,
        include_access_loss: bool,
        mut details: Option<Details<'_>>,
    ) -> Result<Portfolio, String> {
        #[derive(Deserialize)]
        struct Stamp {
            run_date: String,
        }
        if audit_json.len() > MAX_SIZE {
            return Err("proposal audit exceeds 64 MiB".into());
        }
        let stamp: Stamp =
            serde_json::from_slice(audit_json).map_err(|_| "invalid proposal audit")?;
        let run_date = parse_export_date(&stamp.run_date)?;
        if !fresh_export(run_date, today) {
            return Err("expected a proposal audit from today or yesterday UTC".into());
        }
        let archive = match &mut details {
            Some(Details::Archive(archive)) => Some(&mut **archive),
            _ => None,
        };
        let original = self.decision_review(today, run_date, archive)?;
        if original.audit_json != audit_json || original.sheet.check_response(sheet).is_err() {
            return Err("decision sheet or audit does not match the current workspace".into());
        }
        let mut accepted: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for item in sheet.items() {
            match item.decision {
                Decision::Pending | Decision::Declined => continue,
                Decision::AcceptedAccessLoss if !include_access_loss => {
                    return Err("application access loss requires separate acknowledgement".into());
                }
                Decision::Accepted | Decision::AcceptedAccessLoss => {
                    accepted
                        .entry(&item.proposal.profile)
                        .or_default()
                        .push(item.proposal.record);
                }
            }
        }
        let selections: Vec<_> = accepted
            .iter()
            .map(|(&key, records)| (key, records.as_slice()))
            .collect();
        self.preview_with_details(today, &selections, details)
    }
}

impl DecisionSheet {
    pub(crate) fn check_directory_selection(&self) -> Result<(), &'static str> {
        let counts = self.counts();
        if counts.pending != 0 || counts.accepted != 1 || counts.accepted_access_loss != 0 {
            return Err(
                "directory review requires one acceptance, no access loss and no pending decisions",
            );
        }
        Ok(())
    }

    /// Check the exact file bytes against a separately confirmed response or
    /// template SHA-256 before parsing. This is not the original audit digest.
    pub fn parse_pinned(bytes: &[u8], expected_sha256: &str) -> Result<Self, &'static str> {
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        if !expected_sha256.eq_ignore_ascii_case(&crate::hex_digest(Sha256::digest(bytes))) {
            return Err("decision sheet differs from the expected SHA-256");
        }
        Self::parse(bytes)
    }

    /// Check the file format, item order, references and access-loss flags.
    /// This cannot establish the origin, completeness or freshness of the audit.
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        let doc: Document = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if doc.kind != KIND
            || doc.version != 1
            || doc.audit_sha256.len() != 64
            || !doc
                .audit_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || doc.items.is_empty()
        {
            return Err(INVALID);
        }
        // Serde also accepts positional structs and {"accepted":null} for
        // unit variants. Only named objects with explicit strings are valid here.
        let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        for item in raw["items"].as_array().ok_or(INVALID)? {
            if !item["decision"].is_string()
                || !item["proposal"]["action"].is_string()
                || !item["proposal"]["owner"].is_string()
            {
                return Err(INVALID);
            }
        }
        let mut previous = None;
        for item in &doc.items {
            let key = item.proposal.key();
            if previous.is_some_and(|prev| prev >= key) {
                return Err("expected unique decision items in profile and record order");
            }
            previous = Some(key);
            item.proposal
                .validate(item.decision, item.reference.as_deref())?;
        }
        Ok(Self(doc))
    }

    /// Lowercase SHA-256 of the exact original portfolio file. Compare this
    /// with the expected value from an independent trusted source.
    pub fn audit_sha256(&self) -> &str {
        &self.0.audit_sha256
    }

    /// All proposals in profile and original CSV record order.
    pub fn items(&self) -> &[Item] {
        &self.0.items
    }

    /// Count decisions without exposing case keys, profiles or individual actions.
    pub fn counts(&self) -> DecisionCounts {
        let mut counts = DecisionCounts::default();
        for item in self.items() {
            match item.decision {
                Decision::Pending => counts.pending += 1,
                Decision::Declined => counts.declined += 1,
                Decision::Accepted => counts.accepted += 1,
                Decision::AcceptedAccessLoss => counts.accepted_access_loss += 1,
            }
        }
        counts
    }

    /// Compare a reply with the exact sheet sent, including earlier completed
    /// decisions when resuming. Only pending cases may change. An unchanged
    /// response is valid. Returns totals for the entire reply, not a delta.
    ///
    /// Use [`Self::parse_pinned`] for each input. This checks the exchange,
    /// not reviewer authority, the current audit, or permission to act.
    pub fn check_response(&self, response: &Self) -> Result<DecisionCounts, &'static str> {
        if self.audit_sha256() != response.audit_sha256()
            || self.items().len() != response.items().len()
            || self.items().iter().zip(response.items()).any(|(a, b)| {
                a.proposal != b.proposal
                    || (a.decision != Decision::Pending
                        && (a.decision != b.decision || a.reference != b.reference))
            })
        {
            return Err(
                "reply must preserve the original audit, all proposals and every completed decision and reference",
            );
        }
        Ok(response.counts())
    }

    /// Narrow a pending template to one profile without disclosing any other
    /// proposals. The audit digest still identifies the complete portfolio.
    pub fn into_profile(mut self, profile: &str) -> Result<Self, &'static str> {
        self.0.items.retain(|i| i.proposal.profile == profile);
        if self.0.items.is_empty() || self.0.items.iter().any(|i| i.decision != Decision::Pending) {
            return Err("expected a profile with proposals awaiting review");
        }
        Ok(self)
    }

    /// Copy a complete single-profile response into the operator's sheet.
    /// Supply the independently expected profile, not one inferred from the
    /// response. Never overwrite a completed decision or apply a partial match.
    /// The caller must verify the response's provenance and recheck the audit.
    pub fn merge_profile(&mut self, profile: &str, response: Self) -> Result<(), &'static str> {
        let rows = &mut self.0.items;
        let start = rows.partition_point(|i| i.proposal.profile.as_str() < profile);
        let end = rows.partition_point(|i| i.proposal.profile.as_str() <= profile);
        let original = &mut rows[start..end];
        if self.0.audit_sha256 != response.0.audit_sha256
            || original.len() != response.0.items.len()
            || original
                .iter()
                .zip(response.items())
                .any(|(a, b)| a.decision != Decision::Pending || a.proposal != b.proposal)
        {
            return Err(
                "expected one complete response for the pending profile and original audit",
            );
        }
        for (item, returned) in original.iter_mut().zip(response.0.items) {
            *item = returned;
        }
        Ok(())
    }

    /// Record one decision by profile and original record. Supply a private
    /// key such as `review-42` for completed decisions and `None` for pending.
    /// Invalid edits leave the original item unchanged.
    pub fn record(
        &mut self,
        profile: &str,
        record: usize,
        decision: Decision,
        reference: Option<&str>,
    ) -> Result<(), &'static str> {
        let index = self
            .0
            .items
            .binary_search_by(|item| item.proposal.key().cmp(&(profile, record)))
            .map_err(|_| "no such proposal in this decision sheet")?;
        let item = &mut self.0.items[index];
        item.proposal.validate(decision, reference)?;
        item.decision = decision;
        item.reference = reference.map(str::to_owned);
        Ok(())
    }

    /// Return private JSON for the originating operator to recheck with
    /// `review --all --from AUDIT --decisions SHEET --preview`. Add `--hold-figma`
    /// for a mixed audit. No files are written.
    pub fn to_json(&self) -> Result<Vec<u8>, &'static str> {
        let bytes = serde_json::to_vec(self).map_err(|_| INVALID)?;
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        Ok(bytes)
    }

    /// Export the same pretty JSON as the CLI and its lowercase SHA-256.
    /// Send the digest separately over a trusted channel. For received bytes
    /// use [`Self::parse_pinned`] instead; re-encoding can change their digest.
    pub fn export(&self) -> Result<(Vec<u8>, String), &'static str> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| INVALID)?;
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        let digest = crate::hex_digest(Sha256::digest(&bytes));
        Ok((bytes, digest))
    }

    pub(crate) fn pending(audit_sha256: String, items: Vec<Item>) -> Self {
        Self(Document {
            kind: KIND.into(),
            version: 1,
            audit_sha256,
            items,
        })
    }
}
