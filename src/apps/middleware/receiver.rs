//! Explicit, experimental execution in a trusted workflow host. No built-in
//! transport, credentials or approval service. Never run from a file
//! watcher: both the complete reviewed workspace and separate approval are required.

mod journal;

use std::collections::BTreeMap;

pub use jiff::civil::Date;
pub use journal::{Journal, LocalJournal, ReceiverJournal};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{ReceivedSubmission, SubmissionEvidence, SubmissionInputs, hex_digest};
use crate::apps::{
    grants::workflow_transition,
    portfolio::{Portfolio, Workspace, decisions::MAX_SIZE},
    verification::{Coverage, Replay, Snapshot},
};

/// Fresh independent exports. Retain the original bytes privately for review.
pub struct State {
    /// Complete `bound-flat` CSV including dependencies in other subscriptions.
    pub grants: Vec<u8>,
    /// Whole-inventory application `observations` CSV, not just the selected user.
    pub access: Vec<u8>,
}

impl State {
    fn bounded(&self) -> bool {
        self.grants.len() <= MAX_SIZE && self.access.len() <= MAX_SIZE
    }
}

/// Private start record. The deduplication key is **only** `request_id`.
#[derive(Serialize)]
pub struct Attempt {
    /// UTC date of the reviewed inputs and fresh observations.
    pub as_of: String,
    /// Daily key independent of the chosen route and approval.
    pub request_id: String,
    /// Digest of the exact envelope independently approved at the receiver.
    pub submission_sha256: String,
    /// Digest of the complete pre-change grant export.
    pub grants_sha256: String,
    /// Digest of the complete pre-change application observations.
    pub access_sha256: String,
}

impl Attempt {
    pub(in crate::apps) fn check(
        request: &ReceivedSubmission,
        snapshot: &Snapshot,
        submission_sha256: String,
        grants: &[u8],
        access: &[u8],
    ) -> Result<(Self, crate::apps::grants::Grants), &'static str> {
        if grants.len() > MAX_SIZE || access.len() > MAX_SIZE {
            return Err("pre-change exports must each be at most 64 MiB");
        }
        let attempt = Self {
            as_of: request.day().to_string(),
            request_id: request.request_id().into(),
            submission_sha256,
            grants_sha256: digest(grants),
            access_sha256: digest(access),
        };
        let current = request
            .checked_grants(grants, &attempt.grants_sha256)?
            .ok_or("current workflow grants do not match")?;
        snapshot.check_before_access(request.day(), access)?;
        snapshot.check_before_grants(&current)?;
        Ok((attempt, current))
    }
}

/// The confirmed state of both systems, not proof of realized savings.
pub struct Verified {
    /// Private whole-inventory v6 application comparison, suitable for [`Replay`].
    pub receipt: Vec<u8>,
    /// Retain separately from the receipt.
    pub receipt_sha256: String,
    /// Digest of the fresh post-change application observations.
    pub access_sha256: String,
    /// Digest of the fresh post-change bound grants.
    pub grants_sha256: String,
    /// Digest of the independent `middleware_observations` v1 report.
    pub workflow_sha256: String,
}

/// One conditional write, available only after approval and durable reservation.
/// Consumed by [`Host::apply_if_current`]; inspection alone cannot construct it.
pub struct Change<'a> {
    request: &'a ReceivedSubmission,
    before: &'a State,
    day: Date,
}

impl Change<'_> {
    /// The only assignment the workflow may change.
    pub fn request(&self) -> &ReceivedSubmission {
        self.request
    }

    /// Expected state to recheck atomically at the write boundary.
    pub fn before(&self) -> &State {
        self.before
    }

    /// Stop if the UTC day has changed.
    pub fn day(&self) -> Date {
        self.day
    }
}

/// A failure is never a retry instruction. Reconcile any prior start first.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// This invocation stopped before reserving a write.
    #[error("workflow blocked: {0}")]
    Blocked(&'static str),
    /// The request might already be recorded or executed.
    #[error("cannot reserve workflow request; check existing starts and outcomes")]
    Reservation,
    /// The start is durable but no write was requested.
    #[error("UTC day changed after reservation; stopped before the workflow write")]
    Expired,
    /// The host could not confirm the conditional write.
    #[error("workflow write outcome unknown; reconcile independently, do not retry")]
    Uncertain,
    /// The write returned success but the observations did not confirm it.
    #[error("workflow outcome not verified; inspect both systems, do not retry")]
    Unverified,
    /// A start exists without a confirmed final record.
    #[error("workflow result not durably recorded; reconcile independently, do not retry")]
    Journal,
}

/// Trusted receiver boundary. Implement only for a workflow that can perform
/// **one atomic conditional** assignment change. Host errors stay private.
pub trait Host {
    /// Host-specific fault. Record sensitive details only in the host's private log.
    type Fault;

    /// Actual UTC date, read anew on each call.
    fn today(&self) -> Date;

    /// Authenticate the sender, check prior outcomes (including earlier days),
    /// scope, dedicated rules, protections and continued access. Obtain independent
    /// operator approval of this exact request and price. Retain it privately.
    /// Return the separately authenticated submission digest on approval,
    /// `None` on cancellation.
    fn approve(
        &mut self,
        request: &ReceivedSubmission,
        forecast: &Portfolio,
    ) -> Result<Option<String>, Self::Fault>;

    /// Read both authoritative systems independently. Never use the simulation,
    /// cached inputs, intended state or write response to populate either file.
    /// Archive both exports privately before returning.
    fn observe(&mut self, request: &ReceivedSubmission) -> Result<State, Self::Fault>;

    /// Revalidate the date, approval, protections and exact before state under
    /// the host's concurrency control. Apply only this assignment once, using the
    /// request ID for idempotency. Never retry, revoke access or change identity.
    fn apply_if_current(&mut self, change: Change<'_>) -> Result<(), Self::Fault>;

    /// Independently inspect the workflow and identity after synchronization.
    /// Archive and return a complete `middleware_observations` v1 report for this receipt.
    fn workflow_observations(
        &mut self,
        request: &ReceivedSubmission,
        receipt_sha256: &str,
    ) -> Result<Vec<u8>, Self::Fault>;
}

fn digest(bytes: &[u8]) -> String {
    hex_digest(Sha256::digest(bytes))
}

/// Reproduce a same-day submission, obtain receiver approval, then attempt a
/// single access-preserving operation. This calls the host's **write** method.
/// Supply the original trusted workspace and sender inputs independently of
/// the queued envelope. No CLI command, scheduled job or preview calls this.
pub fn execute(
    workspace: &Workspace<'_>,
    inputs: &SubmissionInputs<'_>,
    submission: &[u8],
    host: &mut impl Host,
    journal: &mut impl Journal,
) -> Result<Verified, Error> {
    use Error::Blocked;
    let day = host.today();
    let (forecast, pin, snapshot) = workspace
        .checked_submission(day, inputs)
        .map_err(|_| Blocked("cannot reproduce the reviewed submission and forecast"))?;
    if forecast.totals.changes != 1 || forecast.totals.without_estimate != 0 {
        return Err(Blocked(
            "require one accepted change and a fully priced portfolio",
        ));
    }
    let request = SubmissionEvidence {
        worklist: inputs.worklist,
        worklist_sha256: &digest(inputs.worklist),
        route: inputs.route,
        route_sha256: inputs.route_sha256,
        snapshot_sha256: inputs.snapshot_sha256,
    }
    .inspect(day, submission, &pin)
    .map_err(Blocked)?;
    let reviewed = workspace
        .reviewed_workflow_grants(inputs.profile, day)
        .map_err(Blocked)?;
    let approved = host
        .approve(&request, &forecast)
        .map_err(|_| Blocked("receiver authorization failed"))?;
    if !approved.is_some_and(|sha| sha.eq_ignore_ascii_case(&pin)) || host.today() != day {
        return Err(Blocked(
            "require separate same-day approval of this exact submission",
        ));
    }
    let before = host
        .observe(&request)
        .map_err(|_| Blocked("cannot observe current access and grants"))?;
    let (attempt, current) =
        Attempt::check(&request, &snapshot, pin, &before.grants, &before.access)
            .map_err(Blocked)?;
    if reviewed.changed_authorities(&current) != 0 {
        return Err(Blocked(
            "current grants differ from the reviewed workflow export",
        ));
    }
    drop((reviewed, current));
    if host.today() != day {
        return Err(Blocked("UTC day changed during evidence checks"));
    }
    let entry = journal.start(&attempt).map_err(|_| Error::Reservation)?;
    // After start, never return early without giving the journal the outcome.
    let change = Change {
        request: &request,
        before: &before,
        day,
    };
    let result = if host.today() != day {
        Err(Error::Expired)
    } else if host.apply_if_current(change).is_err() {
        Err(Error::Uncertain)
    } else {
        verify(host, &request, inputs, &snapshot, day, &before)
    };
    journal.finish(entry, &result).map_err(|_| Error::Journal)?;
    result
}

fn verify(
    host: &mut impl Host,
    request: &ReceivedSubmission,
    inputs: &SubmissionInputs<'_>,
    snapshot: &Snapshot,
    day: Date,
    before: &State,
) -> Result<Verified, Error> {
    use Error::Unverified;
    if host.today() != day {
        return Err(Unverified);
    }
    let after = host.observe(request).map_err(|_| Unverified)?;
    if !after.bounded()
        || !workflow_transition(request, &before.grants, &after.grants).map_err(|_| Unverified)?
    {
        return Err(Unverified);
    }
    let comparison = snapshot
        .compare(
            &BTreeMap::from([(inputs.profile, after.access.as_slice())]),
            Coverage::WholeInventory,
        )
        .map_err(|_| Unverified)?;
    if comparison.needs_review != 0 || host.today() != day {
        return Err(Unverified);
    }
    let (receipt, receipt_sha256) = comparison.export().map_err(|_| Unverified)?;
    let workflow = host
        .workflow_observations(request, &receipt_sha256)
        .map_err(|_| Unverified)?;
    if workflow.len() > 16 * 1024 * 1024 {
        return Err(Unverified);
    }
    let workflow_sha256 = digest(&workflow);
    let replay = Replay::parse_pinned(
        inputs.snapshot,
        inputs.snapshot_sha256,
        inputs.worklist,
        &receipt,
        &receipt_sha256,
        day,
    )
    .map_err(|_| Unverified)?;
    let outcome = replay
        .check_with_route(
            &after.access,
            &workflow,
            &workflow_sha256,
            inputs.route,
            inputs.route_sha256,
        )
        .map_err(|_| Unverified)?;
    if !outcome.exact_match() || host.today() != day {
        return Err(Unverified);
    }
    Ok(Verified {
        receipt,
        receipt_sha256,
        access_sha256: digest(&after.access),
        grants_sha256: digest(&after.grants),
        workflow_sha256,
    })
}
