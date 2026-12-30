use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Assignment, Change, Client, Error, Membership, Policy, api};
use crate::Seat;
use crate::config::valid_okta_id;
use crate::figma::ScimError;
use crate::snapshot::{Verification, valid_batch};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    record: usize,
    figma_user_id: String,
    okta_user_id: String,
    previous_seat: Seat,
    target_seat: Seat,
    previous_group_id: String,
    target_group_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    provider: String,
    created_at: String,
    export_date: String,
    domain: String,
    app_id: String,
    figma_tenant_id: String,
    changes: Vec<Record>,
}

pub(crate) fn parse_snapshot(
    bytes: &[u8],
    policy: Policy<'_>,
) -> Result<Vec<Record>, &'static str> {
    const INVALID: &str = "invalid Okta snapshot; use an unmodified pre-change JSON file";
    let groups = policy.groups()?;
    let data: Snapshot = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let mut users = BTreeSet::new();
    if data.provider != "okta"
        || !valid_batch(
            data.version,
            &data.created_at,
            &data.export_date,
            data.changes
                .iter()
                .map(|r| (r.record, r.figma_user_id.as_str())),
        )
        || data.changes.iter().any(|row| {
            !valid_okta_id(&row.okta_user_id, "00u")
                || !users.insert(&row.okta_user_id)
                || row.previous_seat == row.target_seat
        })
    {
        return Err(INVALID);
    }
    let settings = policy.settings;
    if data.domain != settings.domain()
        || data.app_id != settings.app_id()
        || data.figma_tenant_id != settings.figma_tenant_id()
        || data.changes.iter().any(|row| {
            groups.id(row.previous_seat) != row.previous_group_id
                || groups.id(row.target_seat) != row.target_group_id
        })
    {
        return Err("snapshot does not match the configured Okta org, app, groups or Figma tenant");
    }
    Ok(data.changes)
}

impl Client<'_> {
    pub(crate) fn snapshot_data(&self, batch: &[&Change]) -> Value {
        let settings = self.policy.settings;
        let changes: Vec<_> = batch
            .iter()
            .map(|c| Record {
                record: c.record,
                figma_user_id: c.user_id().to_owned(),
                okta_user_id: c.assignment.user_id.clone(),
                previous_seat: c.change.current(),
                target_seat: c.change.target(),
                previous_group_id: c.assignment.source.clone(),
                target_group_id: c.assignment.destination.clone(),
            })
            .collect();
        json!({
            "provider": "okta", "domain": settings.domain(), "app_id": settings.app_id(),
            "figma_tenant_id": settings.figma_tenant_id(), "changes": changes,
        })
    }

    pub(crate) fn verify(&self, records: &[Record]) -> Result<Vec<(usize, Verification)>, Error> {
        self.api.check_mapping(self.groups)?;
        records
            .iter()
            .map(|row| {
                let status = match self.verify_record(row) {
                    Err(
                        Error::Okta(
                            api::Error::Changed | api::Error::Status(404) | api::Error::Ownership,
                        )
                        | Error::Figma(ScimError::Changed),
                    ) => Verification::Review,
                    other => other?,
                };
                Ok((row.record, status))
            })
            .collect()
    }

    fn verify_record(&self, row: &Record) -> Result<Verification, Error> {
        if !self.policy.config.routes_to("okta", &row.figma_user_id) {
            return Ok(Verification::Review);
        }
        let assignment = Assignment {
            user_id: row.okta_user_id.clone(),
            source: row.previous_group_id.clone(),
            destination: row.target_group_id.clone(),
        };
        let state = self
            .api
            .observe(self.groups, &assignment, &row.figma_user_id, None)?;
        if state.membership != Membership::Destination {
            self.api
                .check_membership(&assignment.source, &assignment.user_id)?;
        }
        if state.membership != Membership::Source {
            self.api
                .check_membership(&assignment.destination, &assignment.user_id)?;
        }
        let seat = self
            .figma
            .current_seat(&state.email, &row.figma_user_id, None)?;
        let expected = [row.previous_seat, row.target_seat];
        if !expected.contains(&seat) || !expected.contains(&state.seat) {
            return Ok(Verification::Review);
        }
        let synchronized = state.synced && seat == state.seat;
        Ok(match state.membership {
            Membership::Destination if synchronized && seat == row.target_seat => {
                Verification::Verified
            }
            Membership::Destination => Verification::Pending,
            Membership::Source if synchronized && seat == row.previous_seat => {
                Verification::AtSource
            }
            Membership::Source => Verification::Review,
            Membership::Both => Verification::Overlap,
        })
    }
}
