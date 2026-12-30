//! Live Figma eligibility shared by seat owners, and Figma Direct updates.

mod scim;
mod snapshot;
#[cfg(test)]
mod tests;

use jiff::civil::Date;
use thiserror::Error;

use crate::audit::audit_records;
use crate::config::FigmaDirect;
use crate::people::{Role, fresh_export};
use crate::{
    ChangeDirection, Confidence, Config, Decision, FigmaPlan, ManagementMode, People, Reason, Seat,
    SeatChange,
};

#[cfg(test)]
pub(crate) use scim::mock;
pub(crate) use scim::{Client, Error as ScimError, Inventory, Reader};
pub(crate) use snapshot::parse_snapshot;

#[derive(Clone, Copy)]
pub(crate) struct Direct<'a> {
    config: &'a Config,
    pub(crate) settings: &'a FigmaDirect,
}

pub(crate) use crate::people::today;

pub(crate) fn check_apply(config: &Config, as_of: Date, today: Date) -> Result<(), &'static str> {
    if config.safety().dry_run() {
        return Err("safety.dry_run is enabled; use preview instead of apply");
    }
    if !fresh_export(as_of, today) {
        return Err("applying changes requires an export from today or yesterday (UTC)");
    }
    let policies = config.policies();
    if !policies.may_apply(ChangeDirection::Upgrade)
        && !policies.may_apply(ChangeDirection::Downgrade)
    {
        return Err("both apply_upgrades and apply_downgrades are disabled");
    }
    Ok(())
}

impl<'a> Direct<'a> {
    pub(crate) fn new(config: &'a Config) -> Result<Self, &'static str> {
        if !matches!(
            config.mode(),
            ManagementMode::FigmaDirect | ManagementMode::Hybrid
        ) {
            return Err("Figma commands require mode = \"figma_direct\" or \"hybrid\"");
        }
        if config.figma_plan() != Some(FigmaPlan::Enterprise) {
            return Err("Figma Direct currently supports commercial Enterprise tenants only");
        }
        let settings = config
            .figma_direct()
            .ok_or("configure [figma_direct] with a tenant_id")?;
        Ok(Self { config, settings })
    }

    pub(crate) fn check_apply(&self, as_of: Date, today: Date) -> Result<(), &'static str> {
        check_apply(self.config, as_of, today)?;
        if self.settings.allowed_user_ids().is_empty() {
            return Err("no direct seat owners confirmed in figma_direct.allowed_user_ids");
        }
        Ok(())
    }

    pub(crate) fn limit(&self) -> usize {
        self.config.safety().max_changes_per_run() as usize
    }

    pub(crate) fn preview(&self, people: &People, as_of: Date, live: &Inventory) -> Preview {
        reconcile(
            people,
            self.config,
            as_of,
            live,
            "figma_direct",
            |id, _, _| {
                self.settings
                    .allowed_user_ids()
                    .contains(id)
                    .then_some(())
                    .ok_or(Block::Ownership)
            },
        )
    }
}

// An owner returns the provider-specific identity to bind to this approval.
// A candidate for one provider cannot be passed to the other's write path.
pub(crate) fn reconcile<T>(
    people: &People,
    config: &Config,
    as_of: Date,
    live: &Inventory,
    provider: &str,
    owner: impl Fn(&str, &SeatChange, Seat) -> Result<T, Block>,
) -> Preview<T> {
    // Include kept, review and excluded rows. An identity match is not approval.
    let unmatched = people
        .rows()
        .iter()
        .filter_map(|person| {
            let account = live.get(&person.email).ok_or(Block::NoMatch);
            let seat = account.and_then(|account| account.checked_seat());
            match seat {
                Ok(seat) if seat == person.seat => None,
                Ok(_) => Some((person.record, Block::Stale)),
                Err(reason) => Some((person.record, reason)),
            }
        })
        .collect();
    let mut preview = Preview {
        as_of,
        unmatched,
        eligible: Vec::new(),
        blocked: Vec::new(),
        reviews: 0,
        kept: 0,
    };
    for (person, rec) in audit_records(people, config, as_of) {
        match rec.decision() {
            Decision::Keep { .. } => preview.kept += 1,
            Decision::NeedsReview { .. } => preview.reviews += 1,
            Decision::Change { change, confidence } => {
                let candidate = || {
                    // SCIM membership alone is insufficient when active is omitted.
                    if person.role != Some(Role::Member) || person.scim_provisioned != Some(true) {
                        return Err(Block::Membership);
                    }
                    let account = live.get(change.user()).ok_or(Block::NoMatch)?;
                    let seat = account.checked_seat()?;
                    if !config.routes_to(provider, &account.id) {
                        return Err(Block::Route);
                    }
                    let assignment = owner(&account.id, change, seat)?;
                    if seat == change.target() {
                        return Err(Block::AlreadyAtTarget);
                    }
                    if seat != change.current() {
                        return Err(Block::Stale);
                    }
                    if !config.policies().may_apply(change.direction()) {
                        return Err(Block::Direction);
                    }
                    Ok(Candidate {
                        record: person.record,
                        user_id: account.id.clone(),
                        assignment,
                        change: change.clone(),
                        reason: rec.reason().clone(),
                        confidence: *confidence,
                    })
                };
                match candidate() {
                    Ok(candidate) => preview.eligible.push(candidate),
                    Err(reason) => preview
                        .blocked
                        .push((person.record, change.clone(), reason)),
                }
            }
        }
    }
    preview
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Error)]
pub(crate) enum Block {
    #[error("not a SCIM-provisioned, non-admin member in the CSV")]
    Membership,
    #[error("no matching SCIM user name")]
    NoMatch,
    #[error("missing, unverified or conflicting primary email")]
    Email,
    #[error("inactive SCIM user")]
    Inactive,
    #[error("SCIM administrator or unknown admin status")]
    Admin,
    #[error("unknown or ambiguous SCIM seat role")]
    UnknownSeat,
    #[error("direct ownership not confirmed by user ID")]
    Ownership,
    #[error("not assigned to this provider in hybrid mode")]
    Route,
    #[error("{0}")]
    Assignment(&'static str),
    #[error("already at the target seat")]
    AlreadyAtTarget,
    #[error("SCIM seat differs from the export")]
    Stale,
    #[error("change direction disabled by policy")]
    Direction,
}

pub(crate) struct Preview<T = ()> {
    pub(crate) as_of: Date,
    pub(crate) unmatched: Vec<(usize, Block)>,
    pub(crate) eligible: Vec<Candidate<T>>,
    pub(crate) blocked: Vec<(usize, SeatChange, Block)>,
    pub(crate) reviews: usize,
    pub(crate) kept: usize,
}

pub(crate) struct Candidate<T = ()> {
    pub(crate) record: usize,
    user_id: String,
    pub(crate) assignment: T,
    pub(crate) change: SeatChange,
    pub(crate) reason: Reason,
    pub(crate) confidence: Confidence,
}

impl<T> Candidate<T> {
    pub(crate) fn user_id(&self) -> &str {
        &self.user_id
    }
}

pub(crate) enum Outcome {
    AlreadyAtTarget,
    Verified,
}

#[derive(Debug, Error)]
pub(crate) enum ApplyError {
    #[error("not sent: {0}")]
    Preflight(scim::Error),
    #[error("not sent: {0}")]
    Policy(&'static str),
    #[error("PATCH rejected: {0}")]
    Rejected(scim::Error),
    #[error("PATCH outcome unknown: {0}. Recheck with `seatwise figma verify --snapshot <PATH>`")]
    Unknown(scim::Error),
    #[error(
        "PATCH accepted but not verified: {0}. Recheck with `seatwise figma verify --snapshot <PATH>`"
    )]
    Unverified(scim::Error),
    #[error(
        "PATCH accepted but the target seat is not yet visible. Recheck with `seatwise figma verify --snapshot <PATH>`"
    )]
    Pending,
}

impl Client<'_> {
    pub(crate) fn apply_one(
        &self,
        candidate: &Candidate,
        as_of: Date,
    ) -> Result<Outcome, ApplyError> {
        // Figma does not advertise ETags. Recheck the specific identity and
        // assignment immediately before each PATCH, not just before the batch.
        if !self
            .direct
            .settings
            .allowed_user_ids()
            .contains(candidate.user_id())
            || !self
                .direct
                .config
                .routes_to("figma_direct", candidate.user_id())
            || !self
                .direct
                .config
                .policies()
                .may_apply(candidate.change.direction())
        {
            return Err(ApplyError::Policy(
                "ownership or change direction not confirmed",
            ));
        }
        let current = self
            .current_seat(candidate)
            .map_err(ApplyError::Preflight)?;
        if current == candidate.change.target() {
            return Ok(Outcome::AlreadyAtTarget);
        }
        if current != candidate.change.current() {
            return Err(ApplyError::Preflight(scim::Error::Changed));
        }
        self.direct
            .check_apply(as_of, today())
            .map_err(ApplyError::Policy)?;
        self.replace_seat(candidate).map_err(|error| {
            if error.uncertain_write() {
                ApplyError::Unknown(error)
            } else {
                ApplyError::Rejected(error)
            }
        })?;
        let actual = self
            .current_seat(candidate)
            .map_err(ApplyError::Unverified)?;
        if actual != candidate.change.target() {
            return Err(ApplyError::Pending);
        }
        Ok(Outcome::Verified)
    }
}
