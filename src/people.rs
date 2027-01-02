//! Figma People CSV schema.
//!
//! Column names follow Figma's "View members and guests" documentation. Figma
//! adds columns over time and asks automation to use the exact names in the
//! downloaded file, so:
//!
//! * the core identity and seat columns are required;
//! * activity columns are expected, but a missing one is reported (it becomes
//!   an evidence gap) rather than treated as fatal;
//! * unrecognized activity columns require review; unrelated extras are ignored.
//!
//! [`read_people`] normalizes the export without applying any seat policy.

mod import;

pub use import::{ImportError, People, Person, QuarantinedRow, Role, RowError, Usage, read_people};

use std::collections::BTreeSet;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use thiserror::Error;

use crate::product::Product;
use crate::recommendation::EvidenceGap;

pub(crate) fn today() -> Date {
    TimeZone::UTC.to_datetime(Timestamp::now()).date()
}

pub(crate) fn fresh_export(exported: Date, today: Date) -> bool {
    (0..=1).contains(&(today - exported).get_days())
}

/// Required UTC inventory day relative to a scheduled audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScheduledDay {
    /// The UTC date of the run.
    Today,
    /// The preceding UTC date.
    Yesterday,
}

#[derive(Clone, Copy)]
pub(crate) enum InventoryWindow {
    Historical,
    Fresh {
        expected: Option<Date>,
        day: Option<ScheduledDay>,
    },
}

impl InventoryWindow {
    pub(crate) fn check(self, exported: Date, today: Date) -> Result<(), &'static str> {
        match self {
            Self::Historical if exported > today => Err("future inventory date"),
            Self::Fresh { .. } if !fresh_export(exported, today) => {
                Err("use an inventory from today or yesterday (UTC)")
            }
            Self::Fresh {
                expected: Some(day),
                ..
            } if day != exported => Err("inventory does not match the expected UTC export date"),
            Self::Fresh {
                day: Some(ScheduledDay::Today),
                ..
            } if exported != today => {
                Err("this profile requires today's UTC inventory for scheduled audits")
            }
            Self::Fresh {
                day: Some(ScheduledDay::Yesterday),
                ..
            } if exported == today => {
                Err("this profile requires yesterday's UTC inventory for scheduled audits")
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn parse_export_date(value: &str) -> Result<Date, &'static str> {
    value
        .parse::<Date>()
        .ok()
        .filter(|date| value.len() == 10 && date.to_string() == value)
        .ok_or("enter the UTC export date as YYYY-MM-DD, for example 2026-12-20")
}

pub(crate) fn delivery_date(name: &str) -> Result<Option<Date>, &'static str> {
    name.strip_prefix("people-")
        .and_then(|s| s.strip_suffix(".csv"))
        .map(parse_export_date)
        .transpose()
        .map_err(|_| "expected people-YYYY-MM-DD.csv in the delivery directory")
}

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
    unknown_activity_columns: Vec<String>,
}

impl HeaderReport {
    /// Activity columns absent from the export. People whose seat depends on
    /// them must be reviewed manually.
    #[must_use]
    pub fn missing_activity_columns(&self) -> &[&'static str] {
        &self.missing_activity_columns
    }

    /// Evidence to flag for manual review, including activity from new products
    /// that the current seat mapping cannot interpret.
    pub fn activity_gaps(&self) -> impl Iterator<Item = EvidenceGap> + '_ {
        self.missing_activity_columns
            .iter()
            .map(|&column| EvidenceGap::ColumnMissing {
                column: column.to_owned(),
            })
            .chain(
                self.unknown_activity_columns
                    .iter()
                    .cloned()
                    .map(|column| EvidenceGap::UnknownActivityColumn { column }),
            )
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

fn column_name(column: &str) -> &str {
    column.trim_start_matches('\u{feff}').trim()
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
    let mut unknown_activity_columns = Vec::new();
    for column in columns {
        let name = column_name(column);
        if !present.insert(name) {
            return Err(HeaderError::Duplicate(name.to_owned()));
        }
        if (name.starts_with("last_seen_") || name.starts_with("last_edit_"))
            && !activity_columns().any(|known| known == name)
        {
            unknown_activity_columns.push(name.to_owned());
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
        unknown_activity_columns,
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
        assert!(report.activity_gaps().next().is_none());
    }

    #[test]
    fn new_product_activity_is_flagged_even_when_all_known_columns_are_present() {
        let mut header = full_header();
        header.extend(["last_seen_future", "teams", " last_edit_future "]);
        let report = validate_header(header).unwrap();
        assert_eq!(
            report.activity_gaps().collect::<Vec<_>>(),
            [
                EvidenceGap::UnknownActivityColumn {
                    column: "last_seen_future".into(),
                },
                EvidenceGap::UnknownActivityColumn {
                    column: "last_edit_future".into(),
                },
            ]
        );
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
