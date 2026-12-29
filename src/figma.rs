//! Figma Direct eligibility is stricter than the provider-independent audit.

mod scim;
#[cfg(test)]
mod tests;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use thiserror::Error;

use crate::audit::audit_records;
use crate::config::FigmaDirect;
use crate::people::{Person, Role};
use crate::{
    ChangeDirection, Confidence, Config, Decision, FigmaPlan, ManagementMode, People, Reason,
    SeatChange,
};

#[cfg(test)]
pub(crate) use scim::mock;
pub(crate) use scim::{Client, Inventory, validate_token};

#[derive(Clone, Copy)]
pub(crate) struct Direct<'a> {
    config: &'a Config,
    pub(crate) settings: &'a FigmaDirect,
}

pub(crate) fn today() -> Date {
    TimeZone::UTC.to_datetime(Timestamp::now()).date()
}

impl<'a> Direct<'a> {
    pub(crate) fn new(config: &'a Config) -> Result<Self, &'static str> {
        if config.mode() != ManagementMode::FigmaDirect {
            return Err("Figma commands require mode = \"figma_direct\"");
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
        if self.config.safety().dry_run() {
            return Err("safety.dry_run is enabled; use `seatwise figma preview`");
        }
        if !(0..=1).contains(&(today - as_of).get_days()) {
            return Err("applying changes requires an export from today or yesterday (UTC)");
        }
        if self.settings.allowed_user_ids().is_empty() {
            return Err("no direct seat owners confirmed in figma_direct.allowed_user_ids");
        }
        let policies = self.config.policies();
        if !policies.may_apply(ChangeDirection::Upgrade)
            && !policies.may_apply(ChangeDirection::Downgrade)
        {
            return Err("both apply_upgrades and apply_downgrades are disabled");
        }
        Ok(())
    }

    pub(crate) fn limit(&self) -> usize {
        self.config.safety().max_changes_per_run() as usize
    }

    pub(crate) fn preview(&self, people: &People, as_of: Date, live: &Inventory) -> Preview {
        let mut preview = Preview {
            as_of,
            ..Preview::default()
        };
        for (person, rec) in audit_records(people, self.config, as_of) {
            match rec.decision() {
                Decision::Keep { .. } => preview.kept += 1,
                Decision::NeedsReview { .. } => preview.reviews += 1,
                Decision::Change { change, confidence } => {
                    match self.eligible_id(person, change, live) {
                        Ok(id) => preview.eligible.push(Candidate {
                            record: person.record,
                            user_id: id.to_owned(),
                            change: change.clone(),
                            reason: rec.reason().clone(),
                            confidence: *confidence,
                        }),
                        Err(reason) => {
                            preview
                                .blocked
                                .push((person.record, change.clone(), reason))
                        }
                    }
                }
            }
        }
        preview
    }

    fn eligible_id<'b>(
        &self,
        person: &Person,
        change: &SeatChange,
        live: &'b Inventory,
    ) -> Result<&'b str, Block> {
        // Membership of GET Users alone is insufficient: also require affirmative
        // provisioning in the People export, even if SCIM omits the active flag.
        if person.role != Some(Role::Member) || person.scim_provisioned != Some(true) {
            return Err(Block::Membership);
        }
        let account = live.get(change.user()).ok_or(Block::NoMatch)?;
        let seat = account.checked_seat()?;
        if !self.settings.allowed_user_ids().contains(&account.id) {
            return Err(Block::Ownership);
        }
        if seat == change.target() {
            return Err(Block::AlreadyAtTarget);
        }
        if seat != change.current() {
            return Err(Block::Stale);
        }
        if !self.config.policies().may_apply(change.direction()) {
            return Err(Block::Direction);
        }
        Ok(&account.id)
    }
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
    #[error("already at the target seat")]
    AlreadyAtTarget,
    #[error("SCIM seat differs from the export")]
    Stale,
    #[error("change direction disabled by policy")]
    Direction,
}

#[derive(Default)]
pub(crate) struct Preview {
    pub(crate) as_of: Date,
    pub(crate) eligible: Vec<Candidate>,
    pub(crate) blocked: Vec<(usize, SeatChange, Block)>,
    pub(crate) reviews: usize,
    pub(crate) kept: usize,
}

pub(crate) struct Candidate {
    pub(crate) record: usize,
    user_id: String,
    pub(crate) change: SeatChange,
    pub(crate) reason: Reason,
    pub(crate) confidence: Confidence,
}

impl Candidate {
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
    #[error("PATCH outcome unknown: {0}. Check Figma before retrying")]
    Unknown(scim::Error),
    #[error("PATCH accepted but not verified: {0}. Check Figma before retrying")]
    Unverified(scim::Error),
    #[error("PATCH accepted but the target seat is not yet visible. Check Figma before retrying")]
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
