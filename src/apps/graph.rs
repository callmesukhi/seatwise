//! Graph v1.0 reports. The administrator's roster stays authoritative.

#[cfg(feature = "cli")]
pub(super) mod live;

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::evidence;
use super::reports::{Usage, column};
use crate::UserEmail;

type Result<T> = std::result::Result<T, &'static str>;

pub(crate) const SUITE_USAGE: &str = "microsoft-usage";
const SUITE: &[(&str, Option<&str>)] = &[
    ("Exchange Last Activity Date", Some("Has Exchange License")),
    ("Teams Last Activity Date", Some("Has Teams License")),
    (
        "SharePoint Last Activity Date",
        Some("Has SharePoint License"),
    ),
    ("OneDrive Last Activity Date", Some("Has OneDrive License")),
];
pub(super) const SUITE_SIGNALS: [&str; SUITE.len()] = [
    "last_exchange",
    "last_teams",
    "last_sharepoint",
    "last_onedrive",
];
const TEAMS: &[(&str, Option<&str>)] = &[("Last Activity Date", Some("Is Licensed"))];
const COPILOT: &[(&str, Option<&str>)] = &[("Last Activity Date", None)];

pub(super) fn periods(app: &str, minimum: u32) -> Vec<u32> {
    let monthly = if app == "microsoft-365-copilot" {
        28
    } else {
        30
    };
    [7, monthly, 90, 180]
        .into_iter()
        .filter(|d| *d >= minimum)
        .collect()
}

pub(super) fn parse(
    app: &str,
    report: &[u8],
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    read(app, report, date, period, false)
}

fn read(
    app: &str,
    report: &[u8],
    date: Date,
    period: u32,
    check_service_assignments: bool,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let columns = match app {
        "microsoft-365" => SUITE,
        "microsoft-teams" => TEAMS,
        "microsoft-365-copilot" => COPILOT,
        _ => return Err("unknown Graph report"),
    };
    let copilot = app == "microsoft-365-copilot";
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(report);
    let headers = csv.headers().map_err(|_| "cannot read Graph report")?;
    if headers.iter().any(str::is_empty)
        || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
    {
        return Err("missing or duplicate Graph headers");
    }
    let index = |name: &str| column(headers, name);
    let upn = index("User Principal Name")?;
    let refresh = index("Report Refresh Date")?;
    let deletion = if copilot {
        index("Word Copilot Last Activity Date")?;
        index("Microsoft Teams Copilot Last Activity Date")?;
        None
    } else {
        Some((index("Is Deleted")?, index("Deleted Date")?))
    };
    let feature_dates: Vec<_> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| copilot && h.ends_with(" Last Activity Date"))
        .map(|(i, _)| i)
        .collect();
    let counts: Vec<_> = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            copilot
                && (h.starts_with("Prompts submitted for ")
                    || h.starts_with("Active Usage Days for "))
        })
        .map(|(i, _)| i)
        .collect();
    let stable_id = (app == "microsoft-teams")
        .then(|| index("User Id"))
        .transpose()?;
    let report_period = if app != "microsoft-365" || headers.iter().any(|h| h == "Report Period") {
        Some(index("Report Period")?)
    } else {
        None
    };
    let signals = columns
        .iter()
        .map(|(activity, license)| {
            let assigned = if check_service_assignments {
                let name = activity.replace(" Last Activity Date", " License Assign Date");
                Some(index(&name)?)
            } else {
                None
            };
            Ok((index(activity)?, license.map(index).transpose()?, assigned))
        })
        .collect::<Result<Vec<_>>>()?;
    let stamp = date.to_string();
    let days = period.to_string();
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed Graph record")?;
        if row[refresh] != stamp || report_period.is_some_and(|i| row[i] != days) {
            return Err("Graph refresh date or period does not match the declared inventory");
        }
        let email =
            UserEmail::parse(&row[upn]).map_err(|_| "expected unobscured user principal names")?;
        let active = deletion.is_none_or(|(deleted, when)| {
            row[deleted].eq_ignore_ascii_case("false") && row[when].is_empty()
        });
        let dates = signals
            .iter()
            .map(|&(activity, license, assigned)| {
                let last = evidence::date(&row[activity], date)?;
                if let Some(i) = assigned {
                    if evidence::date(&row[i], date)? > last {
                        return None;
                    }
                }
                let consistent = feature_dates.iter().all(|&i| {
                    row[i].is_empty() || evidence::date(&row[i], date).is_some_and(|d| d <= last)
                });
                let counts_agree = counts.iter().all(|&i| {
                    row[i].is_empty()
                        || row[i]
                            .parse::<u64>()
                            .is_ok_and(|n| n == 0 || crate::audit::recent(last, date, period))
                });
                (active
                    && consistent
                    && counts_agree
                    && license.is_none_or(|i| row[i].eq_ignore_ascii_case("true")))
                .then_some(last)
            })
            .collect();
        let id = stable_id.map(|i| row[i].to_ascii_lowercase());
        if id
            .as_ref()
            .is_some_and(|id| id.is_empty() || !ids.insert(id.clone()))
            || users.insert(email, Usage { id, dates }).is_some()
        {
            return Err("missing or ambiguous Graph identity");
        }
    }
    Ok(users)
}

// The license import already matched every UPN to an immutable Entra ID.
// Graph usage covers the whole tenant, not just the selected SKU.
pub(super) fn supplement_suite(
    inventory: &[u8],
    policy: &evidence::Policy,
    report: &[u8],
    date: Date,
    period: u32,
) -> Result<Vec<u8>> {
    let usage = read("microsoft-365", report, date, period, true)?;
    let mut input = csv::Reader::from_reader(inventory);
    let fields = input.headers().map_err(|_| "invalid suite inventory")?;
    let upn = column(fields, &policy.email)?;
    let services = SUITE_SIGNALS
        .iter()
        .map(|name| column(fields, name))
        .collect::<Result<Vec<_>>>()?;
    let failed = "cannot encode Microsoft 365 activity";
    let mut output = csv::Writer::from_writer(Vec::new());
    output.write_record(fields).map_err(|_| failed)?;
    for row in input.records() {
        let row = row.map_err(|_| "invalid suite inventory")?;
        let principal = UserEmail::parse(&row[upn]).map_err(|_| "invalid suite principal")?;
        let user = usage
            .get(&principal)
            .ok_or("licensed principal missing from Graph usage")?;
        let mut joined = row.iter().map(str::to_owned).collect::<Vec<_>>();
        for (&i, date) in services.iter().zip(&user.dates) {
            let value = date.map(|d| d.to_string()).unwrap_or_default();
            if !row[i].is_empty() && row[i] != value {
                return Err("Microsoft 365 roster activity conflicts with Graph usage");
            }
            joined[i] = value;
        }
        output.write_record(joined).map_err(|_| failed)?;
    }
    output.into_inner().map_err(|_| failed)
}
