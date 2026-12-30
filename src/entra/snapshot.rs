//! A pre-change snapshot is a list of identities to recheck, not a receipt
//! and never a source of candidates or authorization to write.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Assignment, Change, Client, Error, Policy, Position, api};
use crate::config::{MAX_CHANGES_PER_RUN_LIMIT, ObjectId, valid_figma_id};
use crate::figma::ScimError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) record: usize,
    figma_user_id: String,
    assignment: Assignment,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    provider: String,
    created_at: String,
    export_date: String,
    tenant_id: ObjectId,
    service_principal_id: ObjectId,
    figma_tenant_id: String,
    changes: Vec<Record>,
}

const INVALID: &str = "invalid Entra snapshot; use an unmodified pre-change JSON file";
const MISMATCH: &str =
    "snapshot does not match the configured Entra directory, app, groups or Figma tenant";

pub(crate) fn parse_snapshot(
    bytes: &[u8],
    policy: Policy<'_>,
) -> Result<Vec<Record>, &'static str> {
    let groups = policy.groups()?;
    let data: Snapshot = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let created = data.created_at.parse::<Timestamp>().map_err(|_| INVALID)?;
    let exported = data.export_date.parse::<Date>().map_err(|_| INVALID)?;
    if data.version != 1
        || data.provider != "entra"
        || created.to_string() != data.created_at
        || exported.to_string() != data.export_date
        || !(0..=1).contains(&(TimeZone::UTC.to_datetime(created).date() - exported).get_days())
        || data.changes.is_empty()
        || data.changes.len() > MAX_CHANGES_PER_RUN_LIMIT as usize
    {
        return Err(INVALID);
    }
    let settings = policy.settings;
    if data.tenant_id.as_str() != settings.tenant_id()
        || data.service_principal_id.as_str() != settings.service_principal_id()
        || data.figma_tenant_id != settings.figma_tenant_id()
    {
        return Err(MISMATCH);
    }
    let mut records = BTreeSet::new();
    let mut figma = BTreeSet::new();
    let mut users = BTreeSet::new();
    let mut roles = BTreeMap::new();
    for row in &data.changes {
        let assignment = &row.assignment;
        if row.record < 2
            || !records.insert(row.record)
            || !valid_figma_id(&row.figma_user_id)
            || !figma.insert(&row.figma_user_id)
            || !users.insert(&assignment.user_id)
            || assignment.source.seat == assignment.destination.seat
        {
            return Err(INVALID);
        }
        for grant in [&assignment.source, &assignment.destination] {
            if grant.group_id.as_str() != groups.id(grant.seat) {
                return Err(MISMATCH);
            }
            if roles
                .insert(grant.seat.as_str(), &grant.role_id)
                .is_some_and(|r| r != &grant.role_id)
            {
                return Err(INVALID);
            }
        }
    }
    if roles.values().collect::<BTreeSet<_>>().len() != roles.len() {
        return Err(INVALID);
    }
    Ok(data.changes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verification {
    Verified,
    Pending,
    AtSource,
    Overlap,
    Review,
}

impl Client<'_> {
    pub(crate) fn snapshot_data(&self, batch: &[&Change]) -> Value {
        let settings = self.policy.settings;
        let changes: Vec<_> = batch
            .iter()
            .map(|c| {
                json!({
                    "record": c.record, "figma_user_id": c.user_id(), "assignment": c.assignment,
                })
            })
            .collect();
        json!({
            "provider": "entra", "tenant_id": settings.tenant_id(),
            "service_principal_id": settings.service_principal_id(),
            "figma_tenant_id": settings.figma_tenant_id(), "changes": changes,
        })
    }

    pub(crate) fn verify(&self, records: &[Record]) -> Result<Vec<Verification>, Error> {
        let mapping = self.graph.check_mapping(self.groups)?;
        if records.iter().any(|r| !r.assignment.matches(&mapping)) {
            return Err(api::Error::Mapping.into());
        }
        let mut results = Vec::new();
        for row in records {
            let assignment = &row.assignment;
            let outcome = match self.observe(&mapping, assignment, &row.figma_user_id, None) {
                Ok(state)
                    if state.confirmed(Position::Destination)
                        && state.seat == assignment.destination.seat =>
                {
                    Verification::Verified
                }
                Ok(state)
                    if state.confirmed(Position::Source)
                        && state.seat == assignment.source.seat =>
                {
                    Verification::AtSource
                }
                Ok(state) if state.membership == Position::Both => Verification::Overlap,
                Ok(state)
                    if state.membership == Position::Destination
                        && state.grants != Position::Source =>
                {
                    Verification::Pending
                }
                Ok(_)
                | Err(
                    Error::Drift
                    | Error::Figma(ScimError::Changed)
                    | Error::Graph(
                        api::Error::Identity
                        | api::Error::Status(404)
                        | api::Error::Membership
                        | api::Error::Grants,
                    ),
                ) => Verification::Review,
                Err(error) => return Err(error),
            };
            results.push(outcome);
        }
        Ok(results)
    }
}
