use jiff::civil::Date;

use super::{Change, Client, Error, Evidence, Mapping, Position, api};
use crate::figma::Outcome;
use crate::http::{READ_ATTEMPTS, WriteFailure, pause};

#[derive(Debug, thiserror::Error)]
pub(crate) enum ApplyError {
    #[error("no membership change sent: {0}")]
    Preflight(Error),
    #[error(
        "destination add {outcome}: {error}. No source removal sent; check Entra before retrying"
    )]
    Add {
        outcome: WriteFailure,
        error: api::Error,
    },
    #[error(
        "destination add accepted but source removal NOT sent: {0}. Review both groups; do not replay the move"
    )]
    Retained(Error),
    #[error(
        "destination added, source removal {outcome}: {error}. Check both groups before retrying"
    )]
    Remove {
        outcome: WriteFailure,
        error: api::Error,
    },
    #[error("membership updates accepted but not verified: {0}. Review Entra and Figma")]
    Unverified(Error),
    #[error(
        "destination-only membership confirmed; synchronization pending. Recheck with `seatwise entra verify --snapshot <PATH>`"
    )]
    Pending,
}

impl Client<'_> {
    fn current(&self, mapping: &Mapping, candidate: &Change) -> Result<Evidence, Error> {
        self.observe(
            mapping,
            &candidate.assignment,
            candidate.user_id(),
            Some(candidate.change.user()),
        )
    }

    fn preflight(&self, candidate: &Change) -> Result<(Mapping, bool), Error> {
        let change = &candidate.change;
        if candidate.assignment.source.seat != change.current()
            || !self.policy.config.routes_to("entra", candidate.user_id())
            || candidate.assignment.destination.seat != change.target()
            || !self.policy.config.policies().may_apply(change.direction())
        {
            return Err(Error::Drift);
        }
        let mapping = self.graph.check_mapping(self.groups)?;
        let state = self.current(&mapping, candidate)?;
        if state.confirmed(Position::Destination) && state.seat == change.target() {
            return Ok((mapping, true));
        }
        if !state.confirmed(Position::Source) || state.seat != change.current() {
            return Err(Error::Drift);
        }
        Ok((mapping, false))
    }

    fn confirm_overlap(&self, mapping: &Mapping, candidate: &Change) -> Result<(), Error> {
        for attempt in 0..READ_ATTEMPTS {
            pause(attempt);
            let state = self.current(mapping, candidate)?;
            if state.membership == Position::Destination || state.grants == Position::Destination {
                return Err(Error::Drift);
            }
            if state.confirmed(Position::Both) {
                // Recheck ownership after waiting. Both direct edges and both
                // effective grants must still be present just before removal.
                let fresh = self.graph.check_mapping(self.groups)?;
                if !self.current(&fresh, candidate)?.confirmed(Position::Both) {
                    return Err(Error::Drift);
                }
                return Ok(());
            }
        }
        Err(Error::Overlap)
    }

    fn verify_move(&self, candidate: &Change) -> Result<Outcome, ApplyError> {
        let mapping = self
            .graph
            .check_mapping(self.groups)
            .map_err(|error| ApplyError::Unverified(error.into()))?;
        for attempt in 0..READ_ATTEMPTS {
            pause(attempt);
            let state = self
                .current(&mapping, candidate)
                .map_err(ApplyError::Unverified)?;
            if state.membership == Position::Source || state.grants == Position::Source {
                return Err(ApplyError::Unverified(Error::Drift));
            }
            if state.confirmed(Position::Destination) && state.seat == candidate.change.target() {
                return Ok(Outcome::Verified);
            }
            if attempt + 1 == READ_ATTEMPTS && state.membership == Position::Destination {
                return Err(ApplyError::Pending);
            }
        }
        Err(ApplyError::Unverified(Error::Drift))
    }

    pub(crate) fn apply_one(&self, candidate: &Change, as_of: Date) -> Result<Outcome, ApplyError> {
        let (mapping, already_at_target) =
            self.preflight(candidate).map_err(ApplyError::Preflight)?;
        if already_at_target {
            return Ok(Outcome::AlreadyAtTarget);
        }
        self.policy
            .check_apply(as_of)
            .map_err(|e| ApplyError::Preflight(Error::Policy(e)))?;
        self.graph
            .add_destination(candidate)
            .map_err(|error| ApplyError::Add {
                outcome: error.write_outcome(),
                error,
            })?;
        self.confirm_overlap(&mapping, candidate)
            .map_err(ApplyError::Retained)?;
        self.policy
            .check_apply(as_of)
            .map_err(|e| ApplyError::Retained(Error::Policy(e)))?;
        self.graph
            .remove_source(candidate)
            .map_err(|error| ApplyError::Remove {
                outcome: error.write_outcome(),
                error,
            })?;
        self.verify_move(candidate)
    }
}
