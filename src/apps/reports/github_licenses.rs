//! GitHub.com Enterprise license usage, not Copilot or a dormancy report.
//! <https://docs.github.com/en/enterprise-cloud@latest/billing/reference/license-reports>

use std::collections::{BTreeMap, BTreeSet};

use super::{Finding, Result, Usage, column, github_copilot::login, report_headers};
use crate::{UserEmail, apps::usage::github_org};

fn role(enterprise: &str, memberships: &str, plan: &str) -> Result<&'static str> {
    let mut member = false;
    let mut owner = false;
    let mut seen = BTreeSet::new();
    for entry in memberships.split(',') {
        let (scope, role) = entry
            .trim()
            .split_once(':')
            .ok_or("missing GitHub organization or repository role")?;
        if !seen.insert(scope.to_ascii_lowercase()) {
            return Err("repeated GitHub membership scope");
        }
        match role {
            "Member" | "Owner" if github_org(scope) => {
                member = true;
                owner |= role == "Owner";
            }
            "Collaborator"
                if scope.split_once('/').is_some_and(|(org, repo)| {
                    github_org(org)
                        && !repo.is_empty()
                        && repo
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                }) => {}
            _ => return Err("unrecognized GitHub membership role or scope"),
        }
    }
    match (enterprise, member, plan) {
        ("Owner", true, _) => Ok("owner"),
        ("Member", true, _) if owner => Ok("owner"),
        ("Member", true, _) => Ok("member"),
        ("Outside collaborator", false, "cloud-personal")
        | ("Repository collaborator", false, "cloud-managed") => Ok("collaborator"),
        _ => Err("GitHub enterprise role conflicts with the membership or account model"),
    }
}

pub(super) fn parse(
    report: &[u8],
    roster: &[u8],
    people: &[Finding],
    plan: &str,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let fields = report_headers(&mut csv)?;
    let user = column(fields, "GitHub com login")?;
    let address = column(fields, "GitHub com verified domain emails")?;
    let memberships = column(fields, "GitHub com member roles")?;
    let enterprise = column(fields, "GitHub com enterprise roles")?;
    let required = [
        (column(fields, "GitHub com user")?, "true"),
        (column(fields, "License type")?, "Enterprise"),
        (column(fields, "Total user accounts")?, "1"),
        (column(fields, "GitHub com orgs with pending invites")?, ""),
        (column(fields, "Enterprise server user")?, "false"),
        (column(fields, "Enterprise server user ids")?, ""),
        (column(fields, "Visual studio subscription user")?, "false"),
        (column(fields, "Ghe license active")?, "false"),
    ];
    let mut licenses = BTreeMap::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed GitHub license report")?;
        if required.iter().any(|&(i, value)| &row[i] != value) {
            return Err(
                "expected GitHub.com Enterprise seats only, without pending invitations, Server, GHE.com or Visual Studio accounts",
            );
        }
        let email = UserEmail::parse(&row[address])
            .map_err(|_| "expected one verified domain email per GitHub license")?;
        let role = role(&row[enterprise], &row[memberships], plan)?;
        if licenses.insert(login(&row[user])?, (email, role)).is_some() {
            return Err("duplicate GitHub license login");
        }
    }

    // The CSV has neither numeric Cloud IDs nor work dates. Only the trusted roster
    // can bind the current login and verified address to a person's work.
    let mut input = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(roster);
    let fields = input.headers().map_err(|_| "invalid GitHub roster")?;
    let name = column(fields, "github_login")?;
    let member = column(fields, "member_role")?;
    let mut users = BTreeMap::new();
    for (row, person) in input.records().zip(people) {
        let row = row.map_err(|_| "invalid GitHub roster")?;
        let (email, role) = licenses
            .remove(&login(&row[name])?)
            .ok_or("missing or repeated GitHub license login in roster")?;
        if email != person.email || role != &row[member] {
            return Err("GitHub login, verified email and effective role must match the roster");
        }
        users.insert(
            email,
            Usage {
                id: None,
                dates: Vec::new(),
            },
        );
    }
    if !licenses.is_empty() {
        return Err("GitHub license report contains assignments outside the roster");
    }
    Ok(users)
}
