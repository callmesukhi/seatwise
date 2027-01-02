//! Okta owns the seat. Figma SCIM is used only for identity and seat reads.

mod api;
mod assignments;
#[cfg(test)]
pub(crate) mod mock;
mod snapshot;
#[cfg(test)]
mod tests;

use jiff::civil::Date;
use thiserror::Error;

use crate::config::{Okta, OktaGroups};
use crate::figma::{self, Candidate, Outcome, Preview, Reader, today};
use crate::http::{READ_ATTEMPTS, WriteFailure, pause};
use crate::{ChangeDirection, Config, FigmaPlan, ManagementMode, People, Seat};

pub(crate) use api::{Api, next_page};
use assignments::Membership;
pub(crate) use snapshot::parse_snapshot;

#[derive(Clone, Copy)]
pub(crate) struct Policy<'a> {
    config: &'a Config,
    pub(crate) settings: &'a Okta,
}

impl<'a> Policy<'a> {
    pub(crate) fn new(config: &'a Config) -> Result<Self, &'static str> {
        if !matches!(
            config.mode(),
            ManagementMode::IdentityProvider | ManagementMode::Hybrid
        ) {
            return Err("Okta commands require mode = \"identity_provider\" or \"hybrid\"");
        }
        if config.figma_plan() != Some(FigmaPlan::Enterprise) {
            return Err("Okta currently supports commercial Figma Enterprise tenants only");
        }
        Ok(Self {
            config,
            settings: config
                .okta()
                .ok_or("configure [okta] for this organization")?,
        })
    }

    pub(crate) fn groups(self) -> Result<&'a OktaGroups, &'static str> {
        self.settings
            .groups()
            .ok_or("configure [okta.groups] after reviewing `seatwise okta groups`")
    }

    pub(crate) fn check_apply(self, as_of: Date) -> Result<(), &'static str> {
        figma::check_apply(self.config, as_of, today())?;
        self.groups()?;
        Ok(())
    }

    pub(crate) fn limit(self) -> usize {
        self.config.safety().max_changes_per_run() as usize
    }
}

pub(crate) struct Assignment {
    pub(crate) user_id: String,
    pub(crate) source: String,
    pub(crate) destination: String,
}

pub(crate) type Change = Candidate<Assignment>;

enum Transition {
    AddDestination,
    RemoveSource,
}

pub(crate) struct Client<'a> {
    pub(crate) policy: Policy<'a>,
    groups: &'a OktaGroups,
    api: Api<'a>,
    figma: Reader,
}

#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Okta(#[from] api::Error),
    #[error(transparent)]
    Figma(#[from] figma::ScimError),
    #[error("{0}")]
    Policy(&'static str),
    #[error("seat, group membership or synchronization state differs from the approved change")]
    Drift,
    #[error("destination membership and effective assignment not confirmed; sync may be pending")]
    Overlap,
}

#[derive(Debug, Error)]
pub(crate) enum ApplyError {
    #[error("no membership change sent: {0}")]
    Preflight(Error),
    #[error(
        "destination add {outcome}: {error}. No source removal sent; check Okta before retrying"
    )]
    Add {
        outcome: WriteFailure,
        error: api::Error,
    },
    #[error(
        "destination add accepted but source removal NOT sent: {0}. Check both groups before retrying"
    )]
    Retained(Error),
    #[error(
        "destination added, source removal {outcome}: {error}. Check both groups before retrying"
    )]
    Remove {
        outcome: WriteFailure,
        error: api::Error,
    },
    #[error(
        "membership updates accepted but not verified: {0}. Check Okta and Figma before retrying"
    )]
    Unverified(Error),
    #[error(
        "destination-only membership confirmed; seat sync pending. Recheck with `seatwise okta verify --snapshot <PATH>`"
    )]
    Pending,
}

impl<'a> Client<'a> {
    pub(crate) fn new(
        policy: Policy<'a>,
        okta_token: &str,
        figma_token: &str,
    ) -> Result<Self, Error> {
        Ok(Self {
            policy,
            groups: policy.groups().map_err(Error::Policy)?,
            api: Api::new(policy.settings, okta_token)?,
            figma: Reader::new(policy.settings.figma_tenant_id(), figma_token)?
                .with_directory(&policy.config.directory),
        })
    }

    pub(crate) fn preview(
        &self,
        people: &People,
        as_of: Date,
    ) -> Result<(Preview<Assignment>, usize), Error> {
        let inventory = self.api.inventory(self.groups)?;
        let live = self.figma.inventory()?;
        let preview = figma::reconcile(
            people,
            self.policy.config,
            as_of,
            &live,
            "okta",
            |id, change, seat| inventory.owner(self.groups, id, change, seat),
        );
        Ok((preview, live.len()))
    }

    fn figma_seat(&self, candidate: &Change) -> Result<Seat, Error> {
        Ok(self
            .figma
            .current_seat(candidate.change.user(), candidate.user_id(), None)?)
    }

    fn preflight(&self, candidate: &Change) -> Result<Seat, Error> {
        let change = &candidate.change;
        if self.groups.id(change.current()) != candidate.assignment.source
            || !self.policy.config.routes_to("okta", candidate.user_id())
            || self.groups.id(change.target()) != candidate.assignment.destination
            || !self.policy.config.policies().may_apply(change.direction())
        {
            return Err(Error::Drift);
        }
        self.api.check_mapping(self.groups)?;
        let seat = self.figma_seat(candidate)?;
        let state = self.api.current(self.groups, candidate)?;
        if !state.synced || state.seat != seat {
            return Err(Error::Drift);
        }
        match state.membership {
            Membership::Source if seat == change.current() => {
                self.api.check_membership(
                    &candidate.assignment.source,
                    &candidate.assignment.user_id,
                )?;
            }
            Membership::Destination if seat == change.target() => {}
            _ => return Err(Error::Drift),
        }
        Ok(seat)
    }

    fn confirm_overlap(&self, candidate: &Change) -> Result<(), Error> {
        let change = &candidate.change;
        // The higher priority group wins during overlap. For downgrades the
        // old seat must still be effective until its membership is removed.
        let winner = match change.direction() {
            ChangeDirection::Upgrade => change.target(),
            ChangeDirection::Downgrade => change.current(),
        };
        for attempt in 0..READ_ATTEMPTS {
            pause(attempt);
            let seat = self.figma_seat(candidate)?;
            let state = self.api.current(self.groups, candidate)?;
            if state.membership == Membership::Destination
                || ![change.current(), winner].contains(&state.seat)
                || ![change.current(), winner].contains(&seat)
            {
                return Err(Error::Drift);
            }
            if state.membership == Membership::Both
                && state.synced
                && state.seat == winner
                && seat == winner
            {
                // Never depend on an app mapping cached before the add or
                // the sync wait. Reconfirm the grant that will retain access.
                self.api.check_mapping(self.groups)?;
                let assignment = &candidate.assignment;
                self.api
                    .check_membership(&assignment.source, &assignment.user_id)?;
                self.api
                    .check_membership(&assignment.destination, &assignment.user_id)?;
                let seat = self.figma_seat(candidate)?;
                let final_state = self.api.current(self.groups, candidate)?;
                if final_state.membership != Membership::Both
                    || !final_state.synced
                    || final_state.seat != winner
                    || seat != winner
                {
                    return Err(Error::Drift);
                }
                return Ok(());
            }
        }
        Err(Error::Overlap)
    }

    fn verify_move(&self, candidate: &Change) -> Result<Outcome, ApplyError> {
        let change = &candidate.change;
        let expected = [change.current(), change.target()];
        for attempt in 0..READ_ATTEMPTS {
            pause(attempt);
            let state = self
                .api
                .current(self.groups, candidate)
                .map_err(|e| ApplyError::Unverified(e.into()))?;
            if state.membership == Membership::Source || !expected.contains(&state.seat) {
                return Err(ApplyError::Unverified(Error::Drift));
            }
            let seat = self.figma_seat(candidate).map_err(ApplyError::Unverified)?;
            if !expected.contains(&seat) {
                return Err(ApplyError::Unverified(Error::Drift));
            }
            if state.membership == Membership::Destination {
                if state.synced && state.seat == change.target() && seat == change.target() {
                    return Ok(Outcome::Verified);
                }
                if attempt + 1 == READ_ATTEMPTS {
                    return Err(ApplyError::Pending);
                }
            }
        }
        Err(ApplyError::Unverified(Error::Drift))
    }

    pub(crate) fn apply_one(&self, candidate: &Change, as_of: Date) -> Result<Outcome, ApplyError> {
        if self.preflight(candidate).map_err(ApplyError::Preflight)? == candidate.change.target() {
            return Ok(Outcome::AlreadyAtTarget);
        }
        self.policy
            .check_apply(as_of)
            .map_err(|e| ApplyError::Preflight(Error::Policy(e)))?;
        self.api
            .membership(candidate, Transition::AddDestination)
            .map_err(|error| ApplyError::Add {
                outcome: write_outcome(&error),
                error,
            })?;
        self.confirm_overlap(candidate)
            .map_err(ApplyError::Retained)?;
        self.policy
            .check_apply(as_of)
            .map_err(|e| ApplyError::Retained(Error::Policy(e)))?;
        self.api
            .membership(candidate, Transition::RemoveSource)
            .map_err(|error| ApplyError::Remove {
                outcome: write_outcome(&error),
                error,
            })?;
        self.verify_move(candidate)
    }
}

fn write_outcome(error: &api::Error) -> WriteFailure {
    if error.uncertain_write() {
        WriteFailure::Unknown
    } else {
        WriteFailure::Rejected
    }
}
