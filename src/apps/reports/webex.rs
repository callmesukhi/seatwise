//! Control Hub reports service access across Webex, not use of a specific paid feature.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::{Result, Usage, column, report_headers};
use crate::{UserEmail, apps::usage};

pub(super) fn parse(report: &[u8], site: &str, date: Date) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let email = column(fields, "User ID/Email (Required)")?;
    let status = column(fields, "User Status")?;
    let last = column(fields, "Last Service Accessed Time")?;
    let suite = match (
        column(fields, &format!("{site} - WebEx Suite")),
        column(fields, &format!("{site}.webex.com - WebEx Suite")),
    ) {
        (Ok(i), Err(_)) | (Err(_), Ok(i)) => i,
        _ => return Err("expected exactly one WebEx Suite column for the configured site"),
    };
    let mut seen = BTreeSet::new();
    let mut users = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed Webex user management CSV")?;
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid Webex email")?;
        if !seen.insert(principal.clone()) {
            return Err("duplicate Webex email in Control Hub export");
        }
        match &row[suite] {
            "FALSE" => continue,
            "TRUE" => {}
            _ => return Err("expected TRUE or FALSE for each Webex Suite assignment"),
        }
        let accessed = if &row[status] == "Active" && !row[last].is_empty() {
            let time = row[last]
                .parse()
                .map_err(|_| "invalid Webex access timestamp")?;
            usage::utc(time, date)?
        } else {
            None
        };
        // Control Hub identifies users by email. Only the trusted roster supplies a stable ID.
        users.insert(
            principal,
            Usage {
                id: None,
                dates: vec![accessed],
            },
        );
    }
    Ok(users)
}
