use std::collections::{BTreeSet, HashMap};
use std::io::Read;

use csv::{ReaderBuilder, StringRecord, Trim};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use thiserror::Error;

use super::{
    DATE_ADDED, EMAIL, HeaderError, HeaderReport, NAME, PAID_SEAT_DATE_ASSIGNED, ROLE,
    SCIM_PROVISIONED, SEAT_TYPE, column_name, validate_header,
};
use crate::{EvidenceGap, Product, Seat, UserEmail};

/// A People export with unique identities, in input order.
#[derive(Debug)]
pub struct People {
    header: HeaderReport,
    rows: Vec<Person>,
    quarantined: Vec<QuarantinedRow>,
}

impl People {
    /// Activity schema issues affecting the whole export.
    pub fn header(&self) -> &HeaderReport {
        &self.header
    }

    /// Identifiable people, including anyone whose evidence needs review.
    pub fn rows(&self) -> &[Person] {
        &self.rows
    }

    /// Records that must not produce recommendations.
    pub fn quarantined(&self) -> &[QuarantinedRow] {
        &self.quarantined
    }
}

/// Organization role, independent of seat or SCIM status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Organization administrator.
    Admin,
    /// Organization member.
    Member,
    /// External guest.
    Guest,
}

/// Recorded UTC dates for one product. A blank cell is not evidence of inactivity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// Product described by these columns.
    pub product: Product,
    /// Most recent recorded use.
    pub last_seen: Option<Date>,
    /// Most recent recorded edit, if the product has an edit column.
    pub last_edit: Option<Date>,
}

/// A normalized People record. Unusable evidence is retained as gaps, not guessed.
#[derive(Debug)]
pub struct Person {
    /// One-based CSV record number, counting the header as record 1.
    pub record: usize,
    /// Display name, never used to match identities.
    pub name: String,
    /// Normalized, unique email address.
    pub email: UserEmail,
    /// Assigned seat.
    pub seat: Seat,
    /// Organization role, if recognized.
    pub role: Option<Role>,
    /// Day the person joined the organization.
    pub date_added: Option<Date>,
    /// Day the paid seat was assigned, if applicable.
    pub paid_seat_date_assigned: Option<Date>,
    /// Provisioning status, not proof of who manages this person's seat.
    pub scim_provisioned: Option<bool>,
    /// Activity for every known product.
    pub usage: [Usage; Product::ALL.len()],
    /// Missing or malformed values specific to this record.
    pub gaps: Vec<EvidenceGap>,
}

impl Person {
    pub(crate) fn membership(&self, date: Date) -> Result<(Date, Role, bool), &'static str> {
        Ok((
            self.date_added
                .filter(|day| *day <= date)
                .ok_or("missing, invalid or future organization join day in People evidence")?,
            self.role
                .ok_or("unknown organization role in People evidence")?,
            self.scim_provisioned
                .ok_or("unknown provisioning status in People evidence")?,
        ))
    }
}

/// A record excluded from evaluation, without its raw personal data.
#[derive(Debug, PartialEq, Eq)]
pub struct QuarantinedRow {
    /// One-based CSV record number, including the header.
    pub record: usize,
    /// Why this row cannot be audited safely.
    pub reason: RowError,
}

/// A problem with one record, not the whole export.
#[derive(Debug, PartialEq, Eq, Error)]
pub enum RowError {
    /// The fields cannot be aligned with the header.
    #[error("expected {expected} fields but found {found}")]
    WrongWidth {
        /// Number of header columns.
        expected: usize,
        /// Number of fields in this record.
        found: usize,
    },
    /// Missing or malformed email.
    #[error("invalid email address")]
    InvalidEmail,
    /// Unrecognized or missing seat.
    #[error("invalid seat type")]
    InvalidSeat,
    /// The normalized email appears in multiple records.
    #[error("duplicate email address")]
    DuplicateEmail,
}

/// Failures that make the entire input unusable.
#[derive(Debug, Error)]
pub enum ImportError {
    /// An I/O or encoding error while reading the CSV.
    #[error("could not read People CSV: {0}")]
    Csv(#[from] csv::Error),
    /// The People schema could not be identified.
    #[error(transparent)]
    Header(#[from] HeaderError),
    /// A header alone is not a usable export.
    #[error("the People CSV contains no data records")]
    Empty,
}

/// Reads a UTF-8 Figma People CSV up to 64 MiB, honoring quotes, embedded newlines and column order.
///
/// Inspect [`People::quarantined`] as well as [`People::rows`]. All occurrences
/// of a duplicate email are quarantined, even if one also has an invalid seat.
///
/// # Errors
///
/// Returns [`ImportError`] for an unreadable stream, invalid header or empty export.
pub fn read_people(reader: impl Read) -> Result<People, ImportError> {
    let mut csv = ReaderBuilder::new()
        .trim(Trim::All)
        .flexible(true)
        .from_reader(crate::artifact::evidence_reader(reader));
    let headers = csv.headers()?.clone();
    let header = validate_header(&headers)?;
    let columns: HashMap<_, _> = headers.iter().map(column_name).zip(0..).collect();
    let mut rows = Vec::new();
    let mut quarantined = Vec::new();
    let mut seen = BTreeSet::new();
    let mut duplicates = BTreeSet::new();

    for (index, result) in csv.records().enumerate() {
        let row = result?;
        let record = index + 2;
        // Count identities before filtering seats or roles. A malformed second
        // record must not leave the first occurrence eligible for a change.
        let email = row
            .get(columns[EMAIL])
            .and_then(|s| UserEmail::parse(s).ok());
        if let Some(email) = &email {
            if !seen.insert(email.clone()) {
                duplicates.insert(email.clone());
            }
        }
        let reason = if row.len() != headers.len() {
            RowError::WrongWidth {
                expected: headers.len(),
                found: row.len(),
            }
        } else if let Some(email) = email {
            if let Ok(seat) = row[columns[SEAT_TYPE]].parse() {
                rows.push(parse_person(&row, &columns, record, email, seat));
                continue;
            }
            RowError::InvalidSeat
        } else {
            RowError::InvalidEmail
        };
        quarantined.push(QuarantinedRow { record, reason });
    }

    if rows.is_empty() && quarantined.is_empty() {
        return Err(ImportError::Empty);
    }
    rows.retain(|person| {
        if duplicates.contains(&person.email) {
            quarantined.push(QuarantinedRow {
                record: person.record,
                reason: RowError::DuplicateEmail,
            });
            return false;
        }
        true
    });
    quarantined.sort_unstable_by_key(|row| row.record);
    Ok(People {
        header,
        rows,
        quarantined,
    })
}

fn parse_person(
    row: &StringRecord,
    columns: &HashMap<&str, usize>,
    record: usize,
    email: UserEmail,
    seat: Seat,
) -> Person {
    let mut gaps = Vec::new();
    let role = match row[columns[ROLE]].to_ascii_lowercase().as_str() {
        "admin" | "organization admin" => Some(Role::Admin),
        "member" => Some(Role::Member),
        "guest" => Some(Role::Guest),
        _ => {
            gaps.push(bad_value(ROLE, &row[columns[ROLE]]));
            None
        }
    };
    let scim_provisioned = match row[columns[SCIM_PROVISIONED]].to_ascii_lowercase().as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => {
            gaps.push(bad_value(SCIM_PROVISIONED, &row[columns[SCIM_PROVISIONED]]));
            None
        }
    };
    let mut date = |column: &'static str| {
        let value = &row[*columns.get(column)?];
        if value.is_empty() {
            return None;
        }
        let parsed = parse_date(value);
        if parsed.is_none() {
            gaps.push(bad_value(column, value));
        }
        parsed
    };
    let date_added = date(DATE_ADDED);
    let paid_seat_date_assigned = date(PAID_SEAT_DATE_ASSIGNED);
    let usage = Product::ALL.map(|product| Usage {
        product,
        last_seen: date(product.last_seen_column()),
        last_edit: product.last_edit_column().and_then(&mut date),
    });
    Person {
        record,
        name: row[columns[NAME]].to_owned(),
        email,
        seat,
        role,
        date_added,
        paid_seat_date_assigned,
        scim_provisioned,
        usage,
        gaps,
    }
}

fn bad_value(column: &str, value: &str) -> EvidenceGap {
    if value.is_empty() {
        EvidenceGap::ValueMissing {
            column: column.into(),
        }
    } else {
        EvidenceGap::ValueInvalid {
            column: column.into(),
            value: value.into(),
        }
    }
}

fn parse_date(value: &str) -> Option<Date> {
    if value.len() == 10 {
        return value.parse().ok();
    }
    // Figma specifies UTC for timestamps without an explicit offset.
    let timestamp: Timestamp = value
        .parse()
        .or_else(|_| {
            let utc = value.strip_suffix(" UTC").unwrap_or(value);
            format!("{utc}Z").parse()
        })
        .ok()?;
    Some(TimeZone::UTC.to_datetime(timestamp).date())
}
