//! Current Sales Navigator licenses, not historical Usage Reporting rows.
//! <https://www.linkedin.com/help/sales-navigator/answer/a7762565>

use std::collections::BTreeMap;

use super::{Result, Usage, column, report_headers};
use crate::UserEmail;

pub(super) fn parse(report: &[u8], roster: &[u8]) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let headers = input
        .headers()
        .map_err(|_| "invalid Sales Navigator roster")?;
    let id = column(headers, "user_id")?;
    let role = column(headers, "member_role")?;
    let mut roles = BTreeMap::new();
    for row in input.records() {
        let row = row.map_err(|_| "invalid Sales Navigator roster")?;
        roles.insert(row[id].to_owned(), row[role].to_owned());
    }

    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let email = column(fields, "invited_email_address")?;
    let seat = column(fields, "seat_id")?;
    let sales = column(fields, "sales_license_current_status")?;
    let extend = column(fields, "teamlink_extend_license_current_status")?;
    let permission = column(fields, "admin_permission")?;
    if fields.len() != 5 {
        return Err("keep only the five required LinkedIn Admin Center columns");
    }
    let mut users = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed LinkedIn Admin Center CSV")?;
        if !matches!(&row[sales], "active" | "Active")
            || !matches!(&row[extend], "inactive" | "Inactive")
        {
            return Err("expected active Sales Navigator licenses without TeamLink Extend");
        }
        let expected = match &row[permission] {
            "" => "user",
            "admin" => "admin",
            "reporting" => "reporting",
            _ => return Err("unsupported LinkedIn Admin Center permission"),
        };
        if roles.remove(&row[seat]).as_deref() != Some(expected) {
            return Err("match each Sales Navigator Seat ID and permission to the roster once");
        }
        let address = UserEmail::parse(&row[email]).map_err(|_| "invalid invited email address")?;
        let usage = Usage {
            id: Some(row[seat].to_owned()),
            dates: Vec::new(),
        };
        if users.insert(address, usage).is_some() {
            return Err("duplicate Sales Navigator invited email address");
        }
    }
    Ok(users)
}
