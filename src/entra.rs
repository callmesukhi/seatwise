//! Microsoft Entra ID owns the group memberships. Only its existing
//! provisioning service writes to Figma.

mod api;
mod assignments;
mod mapping;
#[cfg(test)]
pub(crate) mod mock;
mod provisioning;
mod snapshot;
#[cfg(test)]
mod tests;
mod transition;

use jiff::civil::Date;
use thiserror::Error;

use crate::config::{Entra, EntraGroups};
use crate::figma::{self, Block, Candidate, Preview, Reader, today};
use crate::{Config, FigmaPlan, ManagementMode, People, Seat, UserEmail};

pub(crate) use api::Graph;
pub(crate) use assignments::Assignment;
use assignments::Position;
use mapping::Mapping;
pub(crate) use snapshot::parse_snapshot;
pub(crate) use transition::ApplyError;

#[derive(Clone, Copy)]
pub(crate) struct Policy<'a> {
    config: &'a Config,
    pub(crate) settings: &'a Entra,
}

impl<'a> Policy<'a> {
    pub(crate) fn new(config: &'a Config) -> Result<Self, &'static str> {
        if !matches!(
            config.mode(),
            ManagementMode::IdentityProvider | ManagementMode::Hybrid
        ) {
            return Err("Entra commands require mode = \"identity_provider\" or \"hybrid\"");
        }
        if config.figma_plan() != Some(FigmaPlan::Enterprise) {
            return Err("Entra currently supports commercial Figma Enterprise tenants only");
        }
        Ok(Self {
            config,
            settings: config
                .entra()
                .ok_or("configure [entra] for this organization")?,
        })
    }

    pub(crate) fn groups(self) -> Result<&'a EntraGroups, &'static str> {
        self.settings
            .groups()
            .ok_or("configure [entra.groups] after reviewing `seatwise entra groups`")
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

pub(crate) type Change = Candidate<Assignment>;

pub(crate) struct Client<'a> {
    pub(crate) policy: Policy<'a>,
    groups: &'a EntraGroups,
    graph: Graph<'a>,
    figma: Reader,
}

#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Graph(#[from] api::Error),
    #[error(transparent)]
    Figma(#[from] figma::ScimError),
    #[error("{0}")]
    Policy(&'static str),
    #[error("the identity, seat, membership or app role differs from the approved change")]
    Drift,
    #[error("both group memberships and both app roles not confirmed; propagation may be pending")]
    Overlap,
}

struct Evidence {
    membership: Position,
    grants: Position,
    seat: Seat,
}

impl Evidence {
    fn confirmed(&self, position: Position) -> bool {
        self.membership == position && self.grants == position
    }
}

impl<'a> Client<'a> {
    pub(crate) fn new(
        policy: Policy<'a>,
        graph_token: &str,
        figma_token: &str,
    ) -> Result<Self, Error> {
        Ok(Self {
            policy,
            groups: policy.groups().map_err(Error::Policy)?,
            graph: Graph::new(policy.settings, graph_token)?,
            figma: Reader::new(policy.settings.figma_tenant_id(), figma_token)?
                .with_directory(&policy.config.directory),
        })
    }

    pub(crate) fn preview(
        &self,
        people: &People,
        as_of: Date,
    ) -> Result<(Preview<Assignment>, usize), Error> {
        let mapping = self.graph.check_mapping(self.groups)?;
        let live = self.figma.inventory()?;
        let roster = self.graph.roster(&mapping, &live)?;
        let mut plan = figma::reconcile(
            people,
            self.policy.config,
            as_of,
            &live,
            "entra",
            |id, change, seat| roster.owner(&mapping, id, change, seat),
        );
        // Only query individual role grants for otherwise eligible proposals.
        for candidate in std::mem::take(&mut plan.eligible) {
            match self.graph.grants(&candidate.assignment) {
                Ok(Position::Source) => plan.eligible.push(candidate),
                Ok(_) | Err(api::Error::Grants) => plan.blocked.push((
                    candidate.record,
                    candidate.change,
                    Block::Assignment("missing or conflicting Entra app role grants"),
                )),
                Err(error) => return Err(error.into()),
            }
        }
        Ok((plan, live.len()))
    }

    fn observe(
        &self,
        mapping: &Mapping,
        assignment: &Assignment,
        figma_id: &str,
        expected_email: Option<&UserEmail>,
    ) -> Result<Evidence, Error> {
        if !assignment.matches(mapping) {
            return Err(api::Error::Mapping.into());
        }
        let email = self.graph.user(&assignment.user_id)?;
        if expected_email.is_some_and(|expected| expected != &email) {
            return Err(Error::Drift);
        }
        let grants = self.graph.grants(assignment)?;
        let seat = self
            .figma
            .current_seat(&email, figma_id, Some(assignment.user_id.as_str()))?;
        // Entra does not specify a priority during overlap. A third seat or
        // ambiguous Figma response is never evidence that access is retained.
        if seat != assignment.source.seat && seat != assignment.destination.seat {
            return Err(Error::Drift);
        }
        let membership = self.graph.memberships(assignment, mapping)?;
        Ok(Evidence {
            membership,
            grants,
            seat,
        })
    }
}
