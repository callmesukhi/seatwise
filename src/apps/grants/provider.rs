//! Facts observable in an independent provider export, without today's roster or policy.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Owner, Scope, entra, okta};
use crate::hex_digest;

/// Independently retained provider map and complete reference export for one UTC day.
/// The two lowercase SHA-256 pins must come from a trusted source.
pub struct ProviderReference<'a> {
    /// Reviewed Okta profile map or Entra role map, in TOML.
    pub map: &'a [u8],
    /// Digest of the reviewed map.
    pub map_sha256: &'a str,
    /// Trusted direct or group assignment report, in minimized Seatwise JSON.
    pub reference: &'a [u8],
    /// Digest of the exact reference report.
    pub reference_sha256: &'a str,
}

/// Per-principal and separate group binding counts for one provider export.
#[derive(Debug, Default, Serialize)]
pub struct ProviderOutcomes {
    /// Original principals with the expected assignments and account links.
    pub matched: usize,
    /// Original principals with conflicting assignments, links or compared Okta statuses.
    pub differs: usize,
    /// Original principals absent from this export.
    pub missing: usize,
    /// Provider principals outside the original population.
    pub unexpected: usize,
    /// Wrong tier, or a changed Entra assignment ID or Okta group priority.
    pub changed_groups: usize,
    /// Original groups not reported, including emptied groups.
    pub missing_groups: usize,
    /// Additional groups, even if empty.
    pub unexpected_groups: usize,
}

impl ProviderOutcomes {
    /// All people and group bindings agree with the expected state.
    pub fn reconciled(&self) -> bool {
        self.matched > 0
            && self.differs == 0
            && self.missing == 0
            && self.unexpected == 0
            && self.changed_groups == 0
            && self.missing_groups == 0
            && self.unexpected_groups == 0
    }
}

impl ProviderReference<'_> {
    pub(in crate::apps) fn check_inputs(&self, candidate: &[u8]) -> Result<(), &'static str> {
        if self.map.len() > 1024 * 1024
            || self.reference.len() > 16 * 1024 * 1024
            || candidate.len() > 16 * 1024 * 1024
        {
            return Err("maximum provider map 1 MiB and each report 16 MiB");
        }
        if hex_digest(Sha256::digest(self.map)) != self.map_sha256
            || hex_digest(Sha256::digest(self.reference)) != self.reference_sha256
        {
            return Err("provider map or report differs from its independently retained SHA-256");
        }
        Ok(())
    }

    /// Compare all assignments and group bindings from the same frozen input.
    /// Confirm the date, account, authority, and reference coverage independently.
    /// This neither reconciles the application roster nor authorizes changes.
    pub fn compare(&self, date: Date, candidate: &[u8]) -> Result<ProviderOutcomes, &'static str> {
        self.check_inputs(candidate)?;
        ProviderAssignments::compare_reviewed(date, self.map, self.reference, candidate)
    }
}

impl ProviderAssignments {
    // Derive the parser only from the reviewed map and reference. Both reports
    // must still pass the full provider-specific checks on the original bytes.
    fn reviewed_reader<'a>(
        date: Date,
        map: &'a [u8],
        reference: &[u8],
    ) -> Result<impl Fn(&[u8]) -> Result<Self, &'static str> + 'a, &'static str> {
        #[derive(Deserialize)]
        struct Target {
            application: String,
            workspace: String,
            account: String,
            tenant_id: Option<String>,
            domain: Option<String>,
        }
        #[derive(Deserialize)]
        struct Header {
            kind: String,
        }
        let target: Target =
            toml::from_str(std::str::from_utf8(map).map_err(|_| "expected a UTF-8 provider map")?)
                .map_err(|_| "check the reviewed provider map")?;
        let header: Header = serde_json::from_slice(reference)
            .map_err(|_| "expected a provider reference report")?;
        let (owner, groups, authority) = match header.kind.as_str() {
            "entra_app_roles" => (Owner::Entra, false, target.tenant_id),
            "entra_groups" => (Owner::Entra, true, target.tenant_id),
            "okta_app_users" => (Owner::Okta, false, target.domain),
            "okta_groups" => (Owner::Okta, true, target.domain),
            _ => return Err("expected a direct or group Entra or Okta report"),
        };
        let authority = authority.ok_or("provider reference and map must agree")?;
        Ok(move |report: &[u8]| {
            let scope = Scope {
                application: &target.application,
                workspace: &target.workspace,
                account: Some(&target.account),
            };
            if scope.validate()?.collection == crate::apps::Collection::People {
                return Err("use the native Figma People workflow");
            }
            Self::read(owner, groups, scope, &authority, date, map, report)
        })
    }

    pub(in crate::apps) fn ownership_pin(
        date: Date,
        map: &[u8],
        report: &[u8],
    ) -> Result<[u8; 32], &'static str> {
        let observed = Self::reviewed_reader(date, map, report)?(report)?;
        // The pinned map binds the workspace, account, provider app and tier
        // mapping. Sorted assignments omit page order and the rolling date.
        let mut hash = Sha256::new();
        hash.update(b"seatwise-provider-ownership-v1\0");
        hash.update(Sha256::digest(map));
        hash.update(
            serde_json::to_vec(&(observed.users, observed.groups))
                .map_err(|_| "cannot encode provider ownership")?,
        );
        Ok(hash.finalize().into())
    }

    pub(in crate::apps) fn compare_reviewed(
        date: Date,
        map: &[u8],
        reference: &[u8],
        candidate: &[u8],
    ) -> Result<ProviderOutcomes, &'static str> {
        let read = Self::reviewed_reader(date, map, reference)?;
        let original = read(reference)?;
        if original.users.is_empty() {
            return Err("expected a provider reference with at least one principal");
        }
        let observed = read(candidate)?;
        let mut counts = ProviderOutcomes::default();
        for (id, prior) in &original.users {
            match observed.users.get(id) {
                None => counts.missing += 1,
                Some(current) if current == prior => counts.matched += 1,
                Some(_) => counts.differs += 1,
            }
        }
        counts.unexpected = observed.users.len() - counts.matched - counts.differs;
        for (id, prior) in &original.groups {
            match observed.groups.get(id) {
                None => counts.missing_groups += 1,
                Some(current) if current != prior => counts.changed_groups += 1,
                Some(_) => {}
            }
        }
        counts.unexpected_groups =
            observed.groups.len() - (original.groups.len() - counts.missing_groups);
        Ok(counts)
    }
}

pub(in crate::apps) struct ProviderAssignments {
    /// Directory principal -> observed entitlement.
    pub users: BTreeMap<String, Entitlement>,
    /// Group ID -> (tier, Entra assignment ID or Okta priority), even for empty groups.
    pub groups: BTreeMap<String, (String, String)>,
}

#[derive(PartialEq, Eq, Serialize)]
pub(in crate::apps) struct Entitlement {
    pub tier: String,
    // Only Okta exposes the downstream account. Its direct app user ID
    // identifies the principal, not an immutable assignment.
    pub application_user: Option<String>,
    // Expect the same status until a change. A later receipt checks effective
    // access separately and can accept either ACTIVE or PROVISIONED.
    pub okta_status: Option<String>,
    pub grant: Option<String>,
}

impl ProviderAssignments {
    pub fn read(
        owner: Owner,
        groups: bool,
        scope: Scope<'_>,
        authority: &str,
        date: Date,
        map: &[u8],
        report: &[u8],
    ) -> Result<Self, &'static str> {
        match owner {
            Owner::Okta => okta::read_assignments(groups, scope, authority, date, map, report),
            Owner::Entra => entra::read_assignments(groups, scope, authority, date, map, report),
            _ => Err("provider replay requires an Okta or Entra directory snapshot"),
        }
    }
}
