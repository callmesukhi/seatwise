//! Scoped Postman Enterprise Active users responses, not Team members sign-ins.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use serde_json::Value;

use super::{Finding, Result, Usage, evidence};
use crate::{UserEmail, audit::recent};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    as_of: String,
    day_basis: String,
    query: Query,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Query {
    team_id: String,
    resource: String,
    metrics: String,
    view: String,
    workspace_type: String,
    duration: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    data: Data,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    summary: Summary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    pagination: Pagination,
    schema: Schema,
    rows: Vec<Vec<Value>>,
}

#[derive(Deserialize)]
struct Pagination {
    offset: usize,
    limit: usize,
    total: usize,
    has_more: bool,
}

#[derive(Deserialize)]
struct Schema {
    columns: Vec<Column>,
}

#[derive(Deserialize, PartialEq)]
struct Column {
    name: String,
    r#type: String,
}

impl Schema {
    fn positions(&self) -> Result<(usize, usize, usize)> {
        let mut seen = BTreeSet::new();
        for column in &self.columns {
            if column.name.is_empty() || !seen.insert(&column.name) {
                return Err("empty or duplicate Postman Analytics column");
            }
        }
        let find = |name: &str, kind: &str| {
            self.columns
                .iter()
                .position(|c| c.name == name && c.r#type == kind)
                .ok_or(
                    "expected Postman Active users ID, joining date and activity timestamp columns",
                )
        };
        Ok((
            find("user_id", "STRING")?,
            find("team_joining_date", "DATE")?,
            find("last_active_ts", "TIMESTAMP")?,
        ))
    }
}

pub(super) fn check_end(end: Date) -> Result<()> {
    if end >= crate::people::today() {
        return Err("use the last completed UTC day covered by Postman Analytics");
    }
    Ok(())
}

pub(super) fn parse(
    report: &[u8],
    account: &str,
    people: &[Finding],
    end: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    check_end(end)?;
    let export: Export = serde_json::from_slice(report)
        .map_err(|_| "expected a Postman Active users query and Analytics pages")?;
    let query = export.query;
    if query.team_id != account
        || query.resource != "user"
        || query.metrics != "active_users"
        || query.view != "detailed"
        || query.workspace_type != "all"
        || query.duration != format!("last_{period}_days")
        || export.as_of != end.to_string()
        || export.day_basis != "UTC"
    {
        return Err("confirm Postman team, all workspaces, detailed Active users and UTC period");
    }
    // Roster validation already established one paid assignment per immutable ID.
    let mut members = BTreeMap::new();
    for person in people {
        let id = person.user_id.as_deref().ok_or("missing Postman user ID")?;
        members.insert(id, person);
    }
    let first = &export
        .pages
        .first()
        .ok_or("missing Postman pages")?
        .data
        .summary;
    let (id, joined, active) = first.schema.positions()?;
    let total = first.pagination.total;
    let mut dates = BTreeMap::new();
    for (index, page) in export.pages.iter().enumerate() {
        let summary = &page.data.summary;
        let p = &summary.pagination;
        let n = summary.rows.len();
        if p.total != total
            || p.offset != dates.len()
            || p.limit == 0
            || n > p.limit
            || (n == 0 && total != 0)
            || p.offset + n > total
            || p.has_more != (p.offset + n < total)
            || p.has_more != (index + 1 < export.pages.len())
            || summary.schema.columns != first.schema.columns
        {
            return Err("incomplete or inconsistent Postman Analytics pages");
        }
        for row in &summary.rows {
            if row.len() != summary.schema.columns.len() {
                return Err("Postman row does not match the Analytics schema");
            }
            let user = row[id].as_str().ok_or("invalid Postman user ID")?;
            let person = members
                .get(user)
                .ok_or("reconcile every Postman Analytics user ID against the paid roster")?;
            let start = row[joined]
                .as_str()
                .and_then(|s| evidence::date(s, end))
                .ok_or("invalid Postman team joining day")?;
            if person
                .observations
                .iter()
                .any(|s| s.last.is_some_and(|day| day < start))
            {
                return Err(
                    "Postman team work predates membership; check the date or leave it blank",
                );
            }
            // The vendor example uses a calendar date even though the column is TIMESTAMP.
            let day = match &row[active] {
                Value::Null => None,
                Value::String(s) => {
                    let day = evidence::date(s, end)
                        .or_else(|| {
                            s.parse::<Timestamp>()
                                .ok()
                                .map(|t| TimeZone::UTC.to_datetime(t).date())
                        })
                        .ok_or("invalid Postman activity date")?;
                    if day < start || !recent(day, end, period) {
                        return Err(
                            "Postman activity precedes membership or falls outside the report",
                        );
                    }
                    Some(day)
                }
                _ => return Err("invalid Postman activity value"),
            };
            if dates.insert(user, day).is_some() {
                return Err("duplicate Postman Analytics user ID");
            }
        }
    }
    Ok(members
        .into_iter()
        .map(|(id, person)| {
            (
                person.email.clone(),
                Usage {
                    id: Some(id.to_owned()),
                    dates: vec![dates.get(id).copied().flatten()],
                },
            )
        })
        .collect())
}
