//! Desktop Insights is not an assignment or billing export.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::{Policy, Result, Usage, column, evidence, report_headers};
use crate::UserEmail;

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    policy: &Policy,
    date: Date,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = csv.headers().map_err(|_| "invalid Docker roster")?;
    let username = column(fields, "docker_id")?;
    let email = column(fields, &policy.email)?;
    let protection = column(fields, &policy.protected)?;
    let coverage = column(fields, "desktop_coverage")?;
    let mut expected = BTreeMap::new();
    let mut names = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "invalid Docker roster")?;
        let name = &row[username];
        if name.is_empty() || !names.insert(name.to_ascii_lowercase()) {
            return Err("missing or duplicate Docker ID on the roster");
        }
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid Docker roster email")?;
        expected.insert(
            principal,
            (
                name.to_owned(),
                &row[protection] == "true",
                &row[coverage] == "true",
            ),
        );
    }

    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let email = column(fields, "Email")?;
    let username = column(fields, "Username")?;
    let kind = column(fields, "Type")?;
    let role = column(fields, "Role")?;
    let seen = column(fields, "Last Seen Date")?;
    let browser = column(fields, "Last Logged-in Date")?;
    let opt_out = column(fields, "Opted Out Analytics")?;
    let mut users = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed Docker Desktop Insights CSV")?;
        let principal =
            UserEmail::parse(&row[email]).map_err(|_| "invalid Docker Insights email")?;
        let (name, protected, covered) = expected
            .remove(&principal)
            .ok_or("duplicate or unexpected user in Docker Desktop Insights")?;
        if name != row[username] || !row[kind].eq_ignore_ascii_case("member") {
            return Err("expected the matching Docker ID and a member, not an invitation");
        }
        if !protected && !row[role].eq_ignore_ascii_case("member") {
            return Err("protect Docker owners and other non-member roles");
        }
        // Only an explicit opt-in plus independently verified continuous
        // coverage can support a conclusion from the last Desktop date.
        let desktop = if covered && row[opt_out].eq_ignore_ascii_case("false") {
            evidence::date(&row[seen], date)
        } else {
            None
        };
        users.insert(
            principal,
            Usage {
                id: None,
                dates: vec![desktop, evidence::date(&row[browser], date)],
            },
        );
    }
    Ok(users)
}
