//! Common checks for pre-change selections. Recovery observes the original
//! identities and targets, independent of current write permissions.

use std::collections::BTreeSet;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use crate::config::{MAX_CHANGES_PER_RUN_LIMIT, valid_figma_id};
use crate::people::fresh_export;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verification {
    Verified,
    Pending,
    AtSource,
    Overlap,
    Review,
}

pub(crate) fn valid_batch<'a>(
    version: u8,
    created_at: &str,
    export_date: &str,
    mut rows: impl ExactSizeIterator<Item = (usize, &'a str)>,
) -> bool {
    let (Ok(created), Ok(exported)) =
        (created_at.parse::<Timestamp>(), export_date.parse::<Date>())
    else {
        return false;
    };
    let mut records = BTreeSet::new();
    let mut users = BTreeSet::new();
    version == 1
        && created.to_string() == created_at
        && exported.to_string() == export_date
        && fresh_export(exported, TimeZone::UTC.to_datetime(created).date())
        && (1..=MAX_CHANGES_PER_RUN_LIMIT as usize).contains(&rows.len())
        && rows.all(|(record, id)| {
            record >= 2 && records.insert(record) && valid_figma_id(id) && users.insert(id)
        })
}
