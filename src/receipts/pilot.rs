//! Check one expected move against the original decisions and independent observations.

use std::str::FromStr;

use jiff::Timestamp;
use serde::Serialize;

use super::{ObservationSummary, Observations, PolicyInputs, ReplaySummary, ReviewedBatch, State};
use crate::{ChangeDirection, Seat};

/// Expected provider and move from the pilot plan, for example `okta:Full:View`.
/// This is a comparison target, not an instruction to change a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PilotCase {
    provider: &'static str,
    from: Seat,
    to: Seat,
}

impl FromStr for PilotCase {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (provider, movement) = text.split_once(':').ok_or("expected PROVIDER:FROM:TO")?;
        let provider = match provider {
            "figma_direct" => "figma_direct",
            "okta" => "okta",
            "entra" => "entra",
            _ => return Err("expected figma_direct, okta or entra"),
        };
        let (from, to) = movement
            .split_once(':')
            .ok_or("expected PROVIDER:FROM:TO")?;
        let seat = |s: &str| {
            s.parse::<Seat>()
                .map_err(|_| "expected Full, Dev, Collab or View")
        };
        let (from, to) = (seat(from)?, seat(to)?);
        if from == to {
            return Err("expected two different seats");
        }
        Ok(Self { provider, from, to })
    }
}

impl PilotCase {
    /// IdP pilots require independent observations of the entire provider preview.
    pub fn requires_idp(self) -> bool {
        self.provider != "figma_direct"
    }

    /// The expected source and destination, not observed access.
    pub fn transition(self) -> (Seat, Seat) {
        (self.from, self.to)
    }
}

/// Controls in the reviewed policy, not a claim about the current workspace.
#[derive(Debug, Serialize)]
pub struct PilotSafeguards {
    /// Even a larger preview could authorize at most one change per run.
    pub limit_is_one: bool,
    /// Administrator protection was enabled.
    pub admins_protected: bool,
    /// Only upgrades or only downgrades were enabled, matching the expected move.
    pub expected_direction_only: bool,
}

/// Offline evidence for a single selected transition. A match does not prove
/// authorization, sign-in, isolation from other applications or recovery.
#[derive(Debug, Serialize)]
pub struct PilotReport {
    kind: &'static str,
    version: u8,
    /// The independently specified case matched by the pinned snapshot.
    pub expected: PilotCase,
    /// Whether the reviewed policy limited the pilot as intended.
    pub safeguards: PilotSafeguards,
    /// Historical receipt and the replay of every original proposal.
    pub execution: ReplaySummary,
    /// Whole Figma population and, for an IdP, the full upstream preview.
    pub observations: ObservationSummary,
    /// A missing safeguard, skip, incomplete run or conflicting evidence needs investigation.
    pub needs_review: bool,
    /// Checks that always remain outside this offline result, even on agreement.
    pub administrator_checks: &'static [&'static str],
}

impl ReviewedBatch {
    /// Check a single selected move, not just a matching end state. Supply
    /// `Some((json, pin))` exactly for Okta and Entra. Missing required evidence
    /// is an error. Inspect [`PilotReport::needs_review`] even on success.
    pub fn check_pilot(
        &self,
        expected: PilotCase,
        policy: PolicyInputs<'_>,
        files: Observations<'_>,
        idp: Option<(&[u8], &str)>,
        now: Timestamp,
    ) -> Result<PilotReport, &'static str> {
        let [selected] = self.batch.changes.as_slice() else {
            return Err("a pilot requires exactly one selected move");
        };
        if expected.provider != self.batch.provider
            || expected.transition() != (selected.from, selected.to)
        {
            return Err("snapshot does not match the expected pilot provider and seat transition");
        }
        if expected.requires_idp() && idp.is_none() {
            return Err("Okta and Entra pilots require independent IdP observations and their pin");
        }
        let (execution, config) = self.replay_with_config(policy)?;
        let policies = config.policies();
        let upgrade = expected.to.cost_rank() > expected.from.cost_rank();
        let safeguards = PilotSafeguards {
            limit_is_one: config.safety().max_changes_per_run() == 1,
            admins_protected: policies.protect_admins(),
            expected_direction_only: policies.may_apply(ChangeDirection::Upgrade) == upgrade
                && policies.may_apply(ChangeDirection::Downgrade) != upgrade,
        };
        drop(config);
        let observations = self.compare_observations(files, idp, now)?;
        let needs_review = !safeguards.limit_is_one
            || !safeguards.admins_protected
            || !safeguards.expected_direction_only
            || execution.state != State::Completed
            || selected.status != "verified"
            || execution.policy.as_ref().is_none_or(|p| p.needs_review())
            || observations.needs_review();
        Ok(PilotReport {
            kind: "native_pilot_check",
            version: 1,
            expected,
            safeguards,
            execution,
            observations,
            needs_review,
            administrator_checks: &[
                "authorization",
                "tenant_isolation",
                "write_attribution",
                "sign_in",
                "other_app_access",
                "recovery",
                "credential_revocation",
            ],
        })
    }
}
