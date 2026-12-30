use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Candidate, Client, Direct, ScimError};
use crate::Seat;
use crate::snapshot::{Verification, valid_batch};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    record: usize,
    user_id: String,
    previous_seat: Seat,
    target_seat: Seat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    provider: String,
    created_at: String,
    export_date: String,
    tenant_id: String,
    changes: Vec<Record>,
}

pub(crate) fn parse_snapshot(
    bytes: &[u8],
    direct: Direct<'_>,
) -> Result<Vec<Record>, &'static str> {
    const INVALID: &str = "invalid Figma Direct snapshot; use an unmodified pre-change JSON file";
    let data: Snapshot = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if data.provider != "figma_direct"
        || !valid_batch(
            data.version,
            &data.created_at,
            &data.export_date,
            data.changes.iter().map(|r| (r.record, r.user_id.as_str())),
        )
        || data
            .changes
            .iter()
            .any(|r| r.previous_seat == r.target_seat)
    {
        return Err(INVALID);
    }
    if data.tenant_id != direct.settings.tenant_id() {
        return Err("snapshot does not match the configured Figma Direct tenant");
    }
    Ok(data.changes)
}

impl Client<'_> {
    pub(crate) fn snapshot_data(&self, batch: &[&Candidate]) -> Value {
        let changes: Vec<_> = batch
            .iter()
            .map(|c| Record {
                record: c.record,
                user_id: c.user_id().to_owned(),
                previous_seat: c.change.current(),
                target_seat: c.change.target(),
            })
            .collect();
        json!({
            "provider": "figma_direct", "tenant_id": self.direct.settings.tenant_id(),
            "changes": changes,
        })
    }

    pub(crate) fn verify(
        &self,
        records: &[Record],
    ) -> Result<Vec<(usize, Verification)>, ScimError> {
        // Direct snapshots retain native IDs, not usernames. Inventory rejects
        // duplicate IDs and checks the primary email against the live username.
        let live = self.inventory()?;
        let seats: BTreeMap<_, _> = live
            .values()
            .filter(|user| self.direct.settings.allowed_user_ids().contains(&user.id))
            .filter_map(|user| Some((user.id.as_str(), user.checked_seat().ok()?)))
            .collect();
        Ok(records
            .iter()
            .map(|row| {
                let status = match seats.get(row.user_id.as_str()) {
                    Some(&seat) if seat == row.target_seat => Verification::Verified,
                    Some(&seat) if seat == row.previous_seat => Verification::AtSource,
                    _ => Verification::Review,
                };
                (row.record, status)
            })
            .collect())
    }
}
