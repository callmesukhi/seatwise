//! Receiver-supplied binding for one decision-backed, access-preserving request.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Action, Grants, Item, Review, Scope, Simulation, hex_digest, valid_user_id};
use crate::apps::{
    portfolio::decisions::{DecisionSheet, MAX_SIZE},
    verification::{Snapshot, snapshot::DecisionBinding},
};

/// Private sender evidence for [`crate::apps::portfolio::Workspace::preview_submission`].
/// Supply original bytes and two independently confirmed pins, never digests
/// calculated from the files at the point of use.
pub struct SubmissionInputs<'a> {
    /// Selected local profile.
    pub profile: &'a str,
    /// Original proposal-only portfolio audit.
    pub audit_json: &'a [u8],
    /// Complete response, with no pending items.
    pub decisions: &'a [u8],
    /// Private simulation request, not the queued envelope.
    pub worklist: &'a [u8],
    /// Complete workflow simulation, not its comparison receipt.
    pub dry_run: &'a [u8],
    /// Today's decision-bound middleware snapshot v2.
    pub snapshot: &'a [u8],
    /// Independent SHA-256 of the snapshot.
    pub snapshot_sha256: &'a str,
    /// Receiver-supplied dedicated route v1.
    pub route: &'a [u8],
    /// Independent SHA-256 of the route.
    pub route_sha256: &'a str,
    /// Required exactly when the portfolio includes Figma. Never selects Figma.
    pub hold_figma: bool,
}

// These bindings still require a complete current portfolio and grant check.
pub(crate) struct Bindings {
    pub(crate) snapshot: Snapshot,
    pub(crate) sheet: DecisionSheet,
    pub(crate) decisions: DecisionBinding,
    pub(crate) worklist_sha256: String,
    pub(crate) dry_run_sha256: String,
    pub(crate) route: Route,
    pub(crate) envelope: (String, Vec<u8>),
}

impl SubmissionInputs<'_> {
    pub(crate) fn bindings(&self, today: Date) -> Result<Bindings, &'static str> {
        let snapshot = Snapshot::parse_pinned(
            self.snapshot,
            self.snapshot_sha256,
            self.worklist,
            Some(self.profile),
            today,
            today,
        )?;
        let (sheet_pin, simulation_pin) = snapshot.submission_pins()?;
        let review = Review::parse(self.worklist)?;
        let route = review.route(
            self.route,
            self.route_sha256,
            &self.snapshot_sha256.to_ascii_lowercase(),
            &today.to_string(),
        )?;
        let dry_run_sha256 = Simulation {
            worklist: self.worklist,
            dry_run: self.dry_run,
            dry_run_sha256: simulation_pin,
        }
        .check(today)?;
        let sheet = DecisionSheet::parse_pinned(self.decisions, sheet_pin)?;
        if self.audit_json.len() > MAX_SIZE
            || sheet.audit_sha256() != hex_digest(Sha256::digest(self.audit_json))
        {
            return Err(
                "expected the original proposal audit matching the decision sheet (up to 64 MiB)",
            );
        }
        let counts = sheet.counts();
        if counts.pending != 0 || counts.accepted != 1 || counts.accepted_access_loss != 0 {
            return Err("finish all decisions and accept exactly one proposal without access loss");
        }
        let worklist_sha256 = hex_digest(Sha256::digest(self.worklist));
        let envelope = review.submission(&route, self.route_sha256, &worklist_sha256)?;
        Ok(Bindings {
            decisions: DecisionBinding {
                audit_sha256: sheet.audit_sha256().into(),
                sheet_sha256: sheet_pin.into(),
            },
            snapshot,
            sheet,
            worklist_sha256,
            dry_run_sha256,
            route,
            envelope,
        })
    }
}

/// Independently retained inputs for an offline receiver. The workflow owner
/// should already have the simulation request and route, not the full roster.
pub struct SubmissionEvidence<'a> {
    /// Original private request supplied for simulation.
    pub worklist: &'a [u8],
    /// Separately confirmed digest of that request.
    pub worklist_sha256: &'a str,
    /// Receiver's original `middleware_route` v1, not the re-encoded nested object.
    pub route: &'a [u8],
    /// Independently confirmed digest of the receiver route.
    pub route_sha256: &'a str,
    /// Trusted digest of the decision-bound pre-change snapshot.
    pub snapshot_sha256: &'a str,
}

impl SubmissionEvidence<'_> {
    /// Reconstruct today's exact v1 envelope and return its private deduplication
    /// key. Supply the actual UTC day and a submission digest obtained outside
    /// the queue. This cannot check current grants, delivery history, who sent
    /// the file, or whether a change is authorized. Never execute on match alone.
    pub fn check(
        &self,
        today: Date,
        submission: &[u8],
        submission_sha256: &str,
    ) -> Result<String, &'static str> {
        Ok(self.inspect(today, submission, submission_sha256)?.id)
    }

    /// Reproduce the same envelope as [`Self::check`] and retain the private
    /// assignment for independent receiver-side checks. Not authorization.
    pub fn inspect(
        &self,
        today: Date,
        submission: &[u8],
        submission_sha256: &str,
    ) -> Result<ReceivedSubmission, &'static str> {
        if submission.len() > 1024 * 1024
            || !hex_digest(Sha256::digest(submission)).eq_ignore_ascii_case(submission_sha256)
        {
            return Err("workflow submission exceeds 1 MiB or differs from the expected SHA-256");
        }
        if self.worklist.len() > MAX_SIZE
            || !hex_digest(Sha256::digest(self.worklist)).eq_ignore_ascii_case(self.worklist_sha256)
        {
            return Err("workflow request exceeds 64 MiB or differs from the expected SHA-256");
        }
        crate::apps::verification::snapshot::parse_worklist(self.worklist)?;
        let review = Review::parse(self.worklist)?;
        let route = review.route(
            self.route,
            self.route_sha256,
            &self.snapshot_sha256.to_ascii_lowercase(),
            &today.to_string(),
        )?;
        let (id, expected) = review.submission(
            &route,
            self.route_sha256,
            &self.worklist_sha256.to_ascii_lowercase(),
        )?;
        if submission != expected {
            return Err("submission does not reproduce the reviewed request and receiver route");
        }
        review.received(id, today, route)
    }
}

impl Review {
    pub(in crate::apps) fn received(
        &self,
        id: String,
        day: Date,
        route: Route,
    ) -> Result<ReceivedSubmission, &'static str> {
        let [item] = self.items.as_slice() else {
            return Err("expected one assignment");
        };
        Ok(ReceivedSubmission {
            id,
            day,
            route,
            item: item.clone(),
        })
    }
}

/// A reproduced, same-day workflow request for private review. The receiver
/// still authenticates the sender, deduplicates and approves independently.
pub struct ReceivedSubmission {
    id: String,
    day: Date,
    route: Route,
    item: Item,
}

impl ReceivedSubmission {
    pub(super) fn day(&self) -> Date {
        self.day
    }

    /// Private deduplication key, without the filename prefix or extension.
    pub fn request_id(&self) -> &str {
        &self.id
    }

    /// Reviewed application, workspace and vendor account.
    pub fn scope(&self) -> Scope<'_> {
        Scope {
            application: &self.route.application,
            workspace: &self.route.workspace,
            account: Some(&self.route.account),
        }
    }

    /// Immutable application user ID, not a directory ID or email.
    pub fn user_id(&self) -> &str {
        &self.item.user_id
    }

    /// Workflow responsible for both rules.
    pub fn authority_id(&self) -> &str {
        &self.route.authority_id
    }

    /// Proposed action, never an access-loss action.
    pub fn action(&self) -> Action {
        self.item.action
    }

    /// Original (license, grant ID).
    pub fn source(&self) -> (&str, &str) {
        (&self.item.license, &self.item.grant_id)
    }

    /// Destination (license, grant ID) for a downgrade only.
    pub fn destination(&self) -> Option<(&str, &str)> {
        self.item
            .target
            .as_deref()
            .zip(self.route.target_grant_id.as_deref())
    }

    /// Compare a separately pinned, complete `bound-flat` export from the same
    /// UTC day. False means stop: the original assignment or dedicated routing
    /// is not corroborated. This cannot prove completeness or effective access.
    pub fn matches_grants(&self, bytes: &[u8], sha256: &str) -> Result<bool, &'static str> {
        Ok(self.checked_grants(bytes, sha256)?.is_some())
    }

    /// Check the same grants as [`Self::matches_grants`] plus independent
    /// same-day `observations` for this user only. Require every granted tier,
    /// explicit destination absence and active, non-admin application access.
    /// A match does not establish permission to make a change.
    pub fn matches_current_access(
        &self,
        grants: &[u8],
        grants_sha256: &str,
        observations: &[u8],
        observations_sha256: &str,
    ) -> Result<bool, &'static str> {
        if observations.len() > MAX_SIZE
            || !hex_digest(Sha256::digest(observations)).eq_ignore_ascii_case(observations_sha256)
        {
            return Err("current access exceeds 64 MiB or differs from the expected SHA-256");
        }
        let Some(current) = self.checked_grants(grants, grants_sha256)? else {
            return Ok(false);
        };
        crate::apps::verification::matches_current_access(
            &current,
            self.user_id(),
            self.item.record,
            self.item.target.as_deref(),
            observations,
        )
    }

    pub(super) fn checked_grants(
        &self,
        bytes: &[u8],
        sha256: &str,
    ) -> Result<Option<Grants>, &'static str> {
        if bytes.len() > MAX_SIZE || !hex_digest(Sha256::digest(bytes)).eq_ignore_ascii_case(sha256)
        {
            return Err("current grants exceed 64 MiB or differ from the expected SHA-256");
        }
        let scope = self.scope();
        let grants = Grants::read_bound(bytes, scope.application, scope.workspace, self.day)?;
        let matches = grants.matches_workflow(
            &self.route.account,
            self.user_id(),
            self.authority_id(),
            self.source(),
            self.destination(),
        )?;
        Ok(matches.then_some(grants))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Route {
    kind: String,
    version: u8,
    snapshot_sha256: String,
    application: String,
    workspace: String,
    account: String,
    authority_id: String,
    grant_id: String,
    license: String,
    action: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    target: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub(super) target_grant_id: Option<String>,
    dedicated: bool,
    preserves_access: bool,
}

impl Review {
    pub(crate) fn route(
        &self,
        bytes: &[u8],
        pin: &str,
        snapshot_sha256: &str,
        captured_on: &str,
    ) -> Result<Route, &'static str> {
        let [item] = self.items.as_slice() else {
            return Err("a workflow route requires exactly one accepted assignment");
        };
        if bytes.len() > 1024 * 1024 || !hex_digest(Sha256::digest(bytes)).eq_ignore_ascii_case(pin)
        {
            return Err("workflow route exceeds 1 MiB or differs from the expected SHA-256");
        }
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err("expected a workflow route object");
        }
        let route: Route = serde_json::from_slice(bytes).map_err(|_| "invalid workflow route")?;
        if route.kind != "middleware_route"
            || route.version != 1
            || !route.dedicated
            || !route.preserves_access
            || !crate::valid_pin(snapshot_sha256)
            || route.snapshot_sha256 != snapshot_sha256
            || self.as_of != captured_on
            || route.application != self.application
            || route.workspace != self.workspace
            || route.account != self.account
            || route.authority_id != self.authority_id
            || route.grant_id != item.grant_id
            || route.license != item.license
            || route.action != item.action.key()
            || route.target != item.target
            || route.target_grant_id.is_some() != item.target.is_some()
            || route.target_grant_id.as_deref().is_some_and(|grant| {
                !valid_user_id(grant) || grant.eq_ignore_ascii_case(&item.grant_id)
            })
        {
            return Err(
                "expected a dedicated, access-preserving route for this exact same-day snapshot and assignment",
            );
        }
        Ok(route)
    }
}

impl Route {
    pub(crate) fn check_grants(
        &self,
        grants: Option<&super::Grants>,
        rows: &[super::Finding],
    ) -> Result<(), &'static str> {
        let grants = grants.ok_or("workflow submission requires bound grants")?;
        if rows.iter().any(|row| grants.bound_grant(row).is_none()) {
            return Err(
                "reconcile ownership of every assignment in this profile before submission",
            );
        }
        let Some(target) = self.target_grant_id.as_ref() else {
            return Ok(());
        };
        // Require an existing, unambiguous binding in the complete grant export.
        // A receiver's assertion alone cannot establish that a rule is dedicated.
        if !rows.iter().any(|row| {
            Some(&row.license) == self.target.as_ref()
                && grants
                    .middleware_subject(row)
                    .is_some_and(|s| s.authority_id == self.authority_id && s.grant_id == *target)
        }) {
            return Err(
                "destination rule is not independently confirmed for this tier and workflow",
            );
        }
        Ok(())
    }
}

impl Review {
    pub(crate) fn submission(
        &self,
        route: &Route,
        route_sha256: &str,
        worklist_sha256: &str,
    ) -> Result<(String, Vec<u8>), &'static str> {
        let [item] = self.items.as_slice() else {
            return Err("expected a single workflow assignment");
        };
        // Rebuilding a sheet or choosing another rule must not queue a
        // second request for the same entitlement in the same UTC day.
        let key = serde_json::to_vec(&[
            "seatwise-middleware-v1",
            &self.as_of,
            &self.application,
            &self.account,
            &item.user_id,
            &item.license,
        ])
        .map_err(|_| "cannot encode workflow identity")?;
        let id = hex_digest(Sha256::digest(key));
        let mut contents = serde_json::json!({
            "kind": "middleware_submission", "version": 1, "request_id": id,
            "as_of": self.as_of, "user_id": item.user_id,
            "worklist_sha256": worklist_sha256,
            "route_sha256": route_sha256.to_ascii_lowercase(),
            "route": route, "requires_receiver_approval": true,
        });
        contents.sort_all_objects();
        let bytes = serde_json::to_vec_pretty(&contents)
            .map_err(|_| "cannot encode workflow submission")?;
        Ok((id, bytes))
    }
}
