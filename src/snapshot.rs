//! Common checks for pre-change selections. Recovery observes the original
//! identities and targets, independent of current write permissions.

use std::collections::BTreeSet;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::Seat;
use crate::config::{MAX_CHANGES_PER_RUN_LIMIT, ObjectId, valid_figma_id};
use crate::people::fresh_export;

#[cfg(feature = "cli")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verification {
    Verified,
    Pending,
    AtSource,
    Overlap,
    Review,
}

// The offline receipt reader and provider-specific verification clients must
// agree on the saved v1 identities. Only a client checks the current mapping.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectRecord {
    pub record: usize,
    pub user_id: String,
    pub previous_seat: Seat,
    pub target_seat: Seat,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectSnapshot {
    pub version: u8,
    pub provider: String,
    pub created_at: String,
    pub export_date: String,
    pub tenant_id: String,
    pub changes: Vec<DirectRecord>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OktaRecord {
    pub record: usize,
    pub figma_user_id: String,
    pub okta_user_id: String,
    pub previous_seat: Seat,
    pub target_seat: Seat,
    pub previous_group_id: String,
    pub target_group_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OktaSnapshot {
    pub version: u8,
    pub provider: String,
    pub created_at: String,
    pub export_date: String,
    pub domain: String,
    pub app_id: String,
    pub figma_tenant_id: String,
    pub changes: Vec<OktaRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntraGrant {
    pub seat: Seat,
    pub group_id: ObjectId,
    pub role_id: ObjectId,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntraAssignment {
    #[serde(rename = "entra_user_id")]
    pub user_id: ObjectId,
    pub source: EntraGrant,
    pub destination: EntraGrant,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntraRecord {
    pub record: usize,
    pub figma_user_id: String,
    pub assignment: EntraAssignment,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntraSnapshot {
    pub version: u8,
    pub provider: String,
    pub created_at: String,
    pub export_date: String,
    pub tenant_id: ObjectId,
    pub service_principal_id: ObjectId,
    pub figma_tenant_id: String,
    pub changes: Vec<EntraRecord>,
}

pub(crate) fn valid_batch<'a>(
    version: u8,
    created_at: &str,
    export_date: &str,
    rows: impl ExactSizeIterator<Item = (usize, &'a str)>,
) -> bool {
    let (Ok(created), Ok(exported)) =
        (created_at.parse::<Timestamp>(), export_date.parse::<Date>())
    else {
        return false;
    };
    version == 1
        && created.to_string() == created_at
        && exported.to_string() == export_date
        && fresh_export(exported, TimeZone::UTC.to_datetime(created).date())
        && (1..=MAX_CHANGES_PER_RUN_LIMIT as usize).contains(&rows.len())
        && valid_records(rows)
}

// A preview may include more candidates than a single approved batch.
pub(crate) fn valid_records<'a>(mut rows: impl Iterator<Item = (usize, &'a str)>) -> bool {
    let mut records = BTreeSet::new();
    let mut users = BTreeSet::new();
    rows.all(|(record, id)| {
        record >= 2 && records.insert(record) && valid_figma_id(id) && users.insert(id)
    })
}
