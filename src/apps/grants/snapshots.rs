//! Compare complete exports before relying on a scoped grant. Hash typed rows
//! so column and row order do not matter, but retain duplicate occurrences.

use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::Grants;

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
}

// Remember disagreements, but don't block an independent directory just
// because two unselected sources disagree with each other.
#[derive(Default)]
pub(crate) struct Authorities(BTreeMap<String, Option<[u8; 32]>>);

impl Authorities {
    pub(crate) fn record(&mut self, grants: &Grants) {
        for (id, snapshot) in &grants.authorities {
            let prior = self.0.entry(id.clone()).or_insert(Some(*snapshot));
            if prior.as_ref() != Some(snapshot) {
                *prior = None;
            }
        }
    }

    pub(crate) fn check(&self, grants: &Grants) -> Result<(), &'static str> {
        if grants.authorities.iter().any(|(id, snapshot)| {
            self.0
                .get(id)
                .is_some_and(|prior| prior.as_ref() != Some(snapshot))
        }) {
            return Err(
                "inconsistent grant snapshots; use one complete dated export per authority across profiles",
            );
        }
        Ok(())
    }
}
