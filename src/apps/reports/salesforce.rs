//! An active Salesforce user's profile determines their base user license.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::{Finding, Policy, Result, Scope, Usage, column, evidence, report_headers, user_dates};
use crate::{UserEmail, apps::evidence::Action};

fn record_id(id: &str) -> bool {
    if id.len() != 18 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    // The API suffix encodes uppercase positions in each five-character block.
    let (key, suffix) = id.as_bytes().split_at(15);
    key.chunks_exact(5).zip(suffix).all(|(block, &expected)| {
        let mask = block.iter().enumerate().fold(0, |mask, (i, c)| {
            mask | (usize::from(c.is_ascii_uppercase()) << i)
        });
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZ012345"[mask] == expected
    })
}

pub(super) fn user_id(id: &str) -> bool {
    id.starts_with("005") && record_id(id)
}

pub(super) fn requirements(scope: Scope<'_>, policy: &Policy) -> Result<()> {
    if !scope
        .account
        .is_some_and(|id| id.starts_with("00D") && record_id(id))
    {
        return Err("expected an 18-character Salesforce organization ID");
    }
    if policy
        .licenses
        .values()
        .any(|r| !matches!(r.inactive, Action::Keep | Action::Review) || r.requires.is_some())
    {
        return Err("Salesforce User exports support only keep or review for base licenses");
    }
    Ok(())
}

fn last_login(value: &str, assigned: Option<Date>, date: Date) -> Option<Date> {
    if !value.ends_with('Z') && !value.ends_with("+00:00") && !value.ends_with("+0000") {
        return None;
    }
    let login = TimeZone::UTC
        .to_datetime(value.parse::<Timestamp>().ok()?)
        .date();
    (assigned? <= login && login <= date).then_some(login)
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    policy: &Policy,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid roster")?;
    let license = column(fields, "salesforce_license_id")?;
    let assigned = column(fields, &policy.assigned)?;
    let mut bindings = BTreeMap::new();
    let mut tiers = BTreeMap::new();
    let mut licenses = BTreeMap::new();
    for (row, person) in input.records().zip(people) {
        let row = row.map_err(|_| "invalid roster")?;
        let id = &row[license];
        if !record_id(id)
            || tiers
                .insert(id.to_owned(), &person.license)
                .is_some_and(|tier| tier != &person.license)
            || licenses
                .insert(&person.license, id.to_owned())
                .is_some_and(|old| old != id)
        {
            return Err("expected one distinct Salesforce UserLicense ID per normalized base tier");
        }
        let user = person
            .user_id
            .as_deref()
            .ok_or("missing Salesforce user ID")?;
        bindings.insert(user, (id.to_owned(), evidence::date(&row[assigned], date)));
    }

    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let id = column(fields, "Id")?;
    let email = column(fields, "Email")?;
    let active = column(fields, "IsActive")?;
    let verified = column(fields, "HasUserVerifiedEmail")?;
    let license = column(fields, "Profile.UserLicenseId")?;
    let status = column(fields, "Profile.UserLicense.Status")?;
    let last = column(fields, "LastLoginDate")?;
    user_dates(csv, id, email, |row| {
        let (expected, assigned) = bindings.get(&row[id]).ok_or("unknown Salesforce user ID")?;
        if &row[active] != "true" || &row[status] != "Active" || &row[license] != expected {
            return Err("expected active Salesforce users with matching active base licenses");
        }
        if &row[verified] != "true" {
            return Ok(None);
        }
        Ok(last_login(&row[last], *assigned, date))
    })
}
