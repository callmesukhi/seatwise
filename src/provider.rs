//! Read-only provider SDK. Map existing group IDs, then compare an upstream
//! account with its verified Figma identity. A matching group is **not**
//! proof that the group controls the seat or that removing it is safe.
//!
//! Implement [`Source`] in Rust or supply a versioned [`Export`] to the
//! `provider custom` command. Neither route gives an extension a write handle
//! or access to Seatwise's credential store.

#[cfg(feature = "cli")]
mod api;
mod export;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{Seat, UserEmail};

#[cfg(feature = "cli")]
pub(crate) use api::Api;
pub use export::{Export, Local};

/// Failures surfaced by directory readers. Never pass through raw provider responses.
#[derive(Debug, Error)]
pub enum Error {
    /// Invalid token format; no request was sent.
    #[error("invalid directory credential")]
    Token,
    /// Transport failure.
    #[error("directory request failed; check connectivity and TLS")]
    Transport,
    /// A non-success status, including throttling and permission errors.
    #[error("directory returned HTTP {0}; check access, IDs and rate limits")]
    Status(u16),
    /// Missing, truncated or contradictory provider evidence.
    #[error(
        "inconsistent or incomplete directory response; check directory, group IDs and permissions"
    )]
    Invalid,
    /// Invalid, stale or wrongly scoped custom inventory.
    #[error(
        "expected a fresh version 1 inventory for this directory, Figma tenant and export date"
    )]
    Inventory,
}

/// An upstream directory reader. All IDs are immutable, case-sensitive and
/// scoped to one directory. Validate untrusted IDs before using them in URLs.
pub trait Source {
    /// Look up a mapped group or role. Missing groups must fail the mapping.
    fn group(&self, id: &str) -> Result<Group, Error>;
    /// Look up one Figma SCIM `externalId`. Return `None` for a missing identity,
    /// not for a failed request, missing permissions or incomplete pagination.
    fn user(&self, id: &str, groups: &SeatGroups) -> Result<Option<User>, Error>;
}

/// Four distinct administrator-selected assignment IDs. Names are never keys.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "RawGroups")]
pub struct SeatGroups {
    full: String,
    dev: String,
    collab: String,
    view: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGroups {
    full: String,
    dev: String,
    collab: String,
    view: String,
}

impl TryFrom<RawGroups> for SeatGroups {
    type Error = Error;

    fn try_from(raw: RawGroups) -> Result<Self, Error> {
        Self::new(raw.full, raw.dev, raw.collab, raw.view)
    }
}

pub(crate) fn opaque_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl SeatGroups {
    /// Require four distinct, non-empty single-segment IDs.
    pub fn new(full: String, dev: String, collab: String, view: String) -> Result<Self, Error> {
        let ids = Self {
            full,
            dev,
            collab,
            view,
        };
        let mut seen = BTreeSet::new();
        if ids.iter().any(|(_, id)| !opaque_id(id) || !seen.insert(id)) {
            return Err(Error::Invalid);
        }
        Ok(ids)
    }

    /// ID assigned by the operator to this seat.
    pub fn id(&self, seat: Seat) -> &str {
        match seat {
            Seat::Full => &self.full,
            Seat::Dev => &self.dev,
            Seat::Collab => &self.collab,
            Seat::View => &self.view,
        }
    }

    /// All four mappings, highest tier first.
    pub fn iter(&self) -> impl Iterator<Item = (Seat, &str)> {
        Seat::ALL
            .into_iter()
            .rev()
            .map(|seat| (seat, self.id(seat)))
    }
}

/// Who determines membership, as reported by the directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// Explicit membership.
    Static,
    /// Computed by a rule or a query.
    Dynamic,
    /// Another system controls this group.
    External,
    /// The reader cannot establish control.
    Unknown,
}

/// Live group or assignment role metadata.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Immutable upstream ID.
    pub id: String,
    /// Display only. Never used to resolve identity.
    pub name: String,
    /// How membership is administered.
    pub control: Control,
}

/// How the account gained a membership.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Ordinary, directly assigned membership.
    Direct,
    /// Nested, federated or rule-based membership.
    Indirect,
    /// Manager or owner, not an ordinary member.
    Privileged,
    /// The provider does not expose provenance.
    Unknown,
}

/// One effective group or role membership.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Membership {
    /// Group or role ID.
    pub group_id: String,
    /// Assignment source.
    pub origin: Origin,
}

/// Independent directory evidence for one account.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    /// Immutable account ID; must match Figma SCIM `externalId`.
    pub id: String,
    /// Primary email, not an alias or username prefix.
    pub email: String,
    /// Explicit verification if available. False always prevents a match.
    pub email_verified: Option<bool>,
    /// Whether the provider confirms this account is enabled.
    pub active: bool,
    /// All memberships relevant to the four mapped groups, including conflicts.
    pub memberships: Vec<Membership>,
}

/// Comparison results are diagnostic only. No result authorizes a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Error)]
pub enum Comparison {
    /// Matches a single explicit group.
    #[error("matches one direct assignment")]
    Direct,
    /// ID and seat agree, but the source cannot be proven.
    #[error("matches one group; membership control unconfirmed")]
    Unconfirmed,
    /// No corresponding user or contradictory email/ID.
    #[error("missing or conflicting directory identity")]
    Identity,
    /// Directory account is not confirmed active.
    #[error("inactive or restricted directory user")]
    Inactive,
    /// No assignment or multiple assignments.
    #[error("missing or conflicting mapped memberships")]
    Ambiguous,
    /// A single membership disagrees with Figma.
    #[error("mapped seat differs from the effective Figma seat")]
    Drift,
    /// Not an ordinary direct membership.
    #[error("dynamic, inherited, external or privileged assignment")]
    Managed,
}

/// A group map checked against one live source, reusable across a roster.
pub struct Mapping<'a, S: Source + ?Sized> {
    source: &'a S,
    ids: &'a SeatGroups,
    groups: Vec<(Seat, Group)>,
}

impl<'a, S: Source + ?Sized> Mapping<'a, S> {
    /// Verify that all four lookups return exactly the requested objects.
    pub fn inspect(source: &'a S, ids: &'a SeatGroups) -> Result<Self, Error> {
        let mut groups = Vec::new();
        for (seat, id) in ids.iter() {
            let group = source.group(id)?;
            if group.id != id
                || group.name.trim().is_empty()
                || group.name.chars().any(char::is_control)
            {
                return Err(Error::Invalid);
            }
            groups.push((seat, group));
        }
        Ok(Self {
            source,
            ids,
            groups,
        })
    }

    /// The resolved group names and controls for explicit operator inspection.
    pub fn groups(&self) -> &[(Seat, Group)] {
        &self.groups
    }

    /// Compare a unique external ID, verified Figma email and effective seat.
    /// The caller must independently verify the Figma identity and owner first.
    pub fn compare(&self, id: &str, email: &UserEmail, seat: Seat) -> Result<Comparison, Error> {
        if !opaque_id(id) {
            return Ok(Comparison::Identity);
        }
        let Some(user) = self.source.user(id, self.ids)? else {
            return Ok(Comparison::Identity);
        };
        if user.id != id
            || user.email_verified == Some(false)
            || UserEmail::parse(&user.email).as_ref() != Ok(email)
        {
            return Ok(Comparison::Identity);
        }
        if !user.active {
            return Ok(Comparison::Inactive);
        }
        let mut matches = user.memberships.iter().filter_map(|membership| {
            let (tier, group) = self
                .groups
                .iter()
                .find(|(_, g)| g.id == membership.group_id)?;
            Some((*tier, group.control, membership.origin))
        });
        let (Some((mapped, control, origin)), None) = (matches.next(), matches.next()) else {
            return Ok(Comparison::Ambiguous);
        };
        Ok(if mapped != seat {
            Comparison::Drift
        } else if matches!(control, Control::Dynamic | Control::External)
            || matches!(origin, Origin::Indirect | Origin::Privileged)
        {
            Comparison::Managed
        } else if control == Control::Static && origin == Origin::Direct {
            Comparison::Direct
        } else {
            Comparison::Unconfirmed
        })
    }
}
