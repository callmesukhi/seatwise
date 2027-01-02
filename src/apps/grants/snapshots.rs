//! Compare complete exports before relying on a scoped grant. Hash typed rows
//! so column and row order do not matter, but retain duplicate occurrences.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Grants, Scope};

// Every row is checked against the snapshot day on ingestion. Only historical
// comparisons may compare the content alone, never coverage or routing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Snapshot {
    day: Date,
    pub(super) content: [u8; 32],
}

#[derive(Default)]
pub(super) struct Records(BTreeMap<String, Vec<[u8; 32]>>);

impl Records {
    pub(super) fn record(
        &mut self,
        authority: &str,
        row: &impl Serialize,
    ) -> Result<(), &'static str> {
        let bytes = serde_json::to_vec(row).map_err(|_| "cannot compare assignment exports")?;
        self.0
            .entry(authority.to_ascii_lowercase())
            .or_default()
            .push(Sha256::digest(bytes).into());
        Ok(())
    }

    pub(super) fn finish(self) -> BTreeMap<String, [u8; 32]> {
        self.0
            .into_iter()
            .map(|(id, mut rows)| {
                rows.sort_unstable();
                (id, Sha256::digest(rows.as_flattened()).into())
            })
            .collect()
    }

    pub(super) fn dated(self, day: Date) -> BTreeMap<String, Snapshot> {
        self.finish()
            .into_iter()
            .map(|(id, content)| (id, Snapshot { day, content }))
            .collect()
    }
}

// Remember disagreements, but don't block an independent directory just
// because two unselected sources disagree with each other.
#[derive(Default)]
pub(crate) struct Authorities {
    snapshots: BTreeMap<String, Option<Snapshot>>,
    by_subscription: BTreeMap<(String, String), BTreeSet<String>>,
}

impl Authorities {
    pub(crate) fn record(&mut self, grants: &Grants) {
        for (id, snapshot) in &grants.authorities {
            let prior = self.snapshots.entry(id.clone()).or_insert(Some(*snapshot));
            if prior.as_ref() != Some(snapshot) {
                *prior = None;
            }
        }
        self.record_claims(grants);
    }

    fn record_claims(&mut self, grants: &Grants) {
        for (subscription, ids) in &grants.claims {
            self.by_subscription
                .entry(subscription.clone())
                .or_default()
                .extend(ids.iter().cloned());
        }
    }

    // Inventory delivery may lead a peer by one day. Only shared authorities
    // need a staged copy; independent subscriptions can stay on their own day.
    #[cfg(feature = "cli")]
    pub(crate) fn record_delivery(
        &mut self,
        selected: &Grants,
        prior: &Grants,
        staged: impl FnOnce() -> Result<Grants, &'static str>,
    ) -> Result<(), &'static str> {
        let mut shared = prior
            .authorities
            .keys()
            .filter(|id| selected.authorities.contains_key(*id))
            .peekable();
        if shared.peek().is_none() {
            self.record(prior);
        } else {
            let next = staged()?;
            if shared.any(|id| !next.authorities.contains_key(id)) {
                return Err("the staged grant export omits a shared authority");
            }
            self.record_claims(prior);
            self.record(&next);
        }
        Ok(())
    }

    pub(crate) fn check(
        &self,
        scope: Scope<'_>,
        grants: Option<&Grants>,
    ) -> Result<(), &'static str> {
        if let Some(grants) = grants {
            if !grants.matches_scope(scope) {
                return Err("grant snapshot does not match the subscription");
            }
            if grants.authorities.iter().any(|(id, snapshot)| {
                self.snapshots
                    .get(id)
                    .is_some_and(|prior| prior.as_ref() != Some(snapshot))
            }) {
                return Err(
                    "inconsistent grant snapshots; use one complete dated export per authority across profiles",
                );
            }
        }
        let subscription = (scope.application.to_owned(), scope.workspace.to_owned());
        let Some(required) = self.by_subscription.get(&subscription) else {
            return Ok(());
        };
        let supplied = grants.and_then(|g| g.claims.get(&subscription));
        if supplied.is_none_or(|ids| !required.is_subset(ids)) {
            return Err(
                "incomplete grant coverage; include every authority assigning this application and workspace in the profile's grant export",
            );
        }
        Ok(())
    }
}
