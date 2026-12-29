//! Figma People CSV schema.
//!
//! Column names follow Figma's "View members and guests" documentation. Figma
//! adds columns over time and asks automation to use the exact names in the
//! downloaded file, so:
//!
//! * the core identity and seat columns are required;
//! * activity columns are expected, but a missing one is reported (it becomes
//!   an evidence gap) rather than treated as fatal;
//! * unknown extra columns are ignored.
//!
//! This module only checks the header row. Reading rows comes in a later release.

use std::collections::BTreeSet;

use thiserror::Error;

use crate::product::Product;

/// Person's name.
pub const NAME: &str = "name";
/// Person's email address.
pub const EMAIL: &str = "email";
/// Organization role, such as admin or member.
pub const ROLE: &str = "role";
/// Date the person was added to the organization.
pub const DATE_ADDED: &str = "date_added";
/// Assigned seat type.
pub const SEAT_TYPE: &str = "seat_type";
/// Date a paid seat was assigned.
pub const PAID_SEAT_DATE_ASSIGNED: &str = "paid_seat_date_assigned";
/// Whether the person was provisioned through SCIM.
pub const SCIM_PROVISIONED: &str = "scim_provisioned";

/// Columns Seatwise cannot work without.
pub const REQUIRED_COLUMNS: [&str; 7] = [
    NAME,
    EMAIL,
    ROLE,
    DATE_ADDED,
    SEAT_TYPE,
    PAID_SEAT_DATE_ASSIGNED,
    SCIM_PROVISIONED,
];

/// Every activity column for the products Seatwise knows about.
pub fn activity_columns() -> impl Iterator<Item = &'static str> {
    Product::ALL.into_iter().flat_map(|product| {
        std::iter::once(product.last_seen_column()).chain(product.last_edit_column())
    })
}

/// Result of a header check that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderReport {
    missing_activity_columns: Vec<&'static str>,
}

impl HeaderReport {
    /// Activity columns absent from the export. People whose seat depends on
    /// them must be reviewed manually.
    #[must_use]
    pub fn missing_activity_columns(&self) -> &[&'static str] {
        &self.missing_activity_columns
    }
}

/// Reasons a header row is unusable.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HeaderError {
    /// Required columns are missing.
    #[error("the People CSV is missing required columns: {}", .0.join(", "))]
    MissingRequired(Vec<&'static str>),
    /// A column name appears more than once.
    #[error("the People CSV has more than one `{0}` column")]
    Duplicate(String),
}

/// Checks a People CSV header row.
///
/// Column names are trimmed, and a leading byte-order mark is ignored.
///
/// # Errors
///
/// Returns [`HeaderError`] if a column is duplicated or required columns are
/// missing.
pub fn validate_header<'a, I>(columns: I) -> Result<HeaderReport, HeaderError>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut present = BTreeSet::new();
    for column in columns {
        let name = column.trim_start_matches('\u{feff}').trim();
        if !present.insert(name) {
            return Err(HeaderError::Duplicate(name.to_owned()));
        }
    }

    let missing_required: Vec<_> = REQUIRED_COLUMNS
        .into_iter()
        .filter(|column| !present.contains(column))
        .collect();
    if !missing_required.is_empty() {
        return Err(HeaderError::MissingRequired(missing_required));
    }

    Ok(HeaderReport {
        missing_activity_columns: activity_columns()
            .filter(|column| !present.contains(column))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_header() -> Vec<&'static str> {
        REQUIRED_COLUMNS
            .into_iter()
            .chain(activity_columns())
            .collect()
    }

    #[test]
    fn knows_every_documented_activity_column() {
        let columns: Vec<_> = activity_columns().collect();
        assert_eq!(columns.len(), 15);
        assert!(columns.contains(&"last_seen_dev_mode"));
        assert!(columns.contains(&"last_edit_weave"));
    }

    #[test]
    fn accepts_a_complete_header_with_extra_columns() {
        let mut header = full_header();
        header.push("2fa_enabled");
        let report = validate_header(header).unwrap();
        assert!(report.missing_activity_columns().is_empty());
    }

    #[test]
    fn missing_activity_columns_are_reported_not_fatal() {
        let header = full_header().into_iter().filter(|c| !c.ends_with("_weave"));
        let report = validate_header(header).unwrap();
        assert_eq!(
            report.missing_activity_columns(),
            ["last_seen_weave", "last_edit_weave"]
        );
    }

    #[test]
    fn missing_required_columns_are_fatal() {
        let header = full_header()
            .into_iter()
            .filter(|c| *c != EMAIL && *c != SEAT_TYPE);
        assert_eq!(
            validate_header(header),
            Err(HeaderError::MissingRequired(vec![EMAIL, SEAT_TYPE]))
        );
    }

    #[test]
    fn duplicate_columns_are_fatal() {
        let mut header = full_header();
        header.push(" email ");
        assert_eq!(
            validate_header(header),
            Err(HeaderError::Duplicate("email".into()))
        );
    }

    #[test]
    fn ignores_byte_order_mark_and_whitespace() {
        let mut header: Vec<String> = full_header().into_iter().map(str::to_owned).collect();
        header[0] = format!("\u{feff}{}", header[0]);
        header[1] = format!(" {} ", header[1]);
        assert!(validate_header(header.iter().map(String::as_str)).is_ok());
    }
}
