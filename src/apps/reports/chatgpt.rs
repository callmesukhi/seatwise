//! Only the Date Range user export, not GPT, project, cost or API reports.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use super::{Result, Usage, column};
use crate::UserEmail;
use crate::apps::{evidence, grants::valid_user_id};

pub(super) fn parse(
    report: &[u8],
    account: &str,
    date: Date,
    period: u32,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut csv = csv::Reader::from_reader(report);
    let headers = csv.headers().map_err(|_| "cannot read ChatGPT report")?;
    if headers.iter().any(|h| h.is_empty() || h.trim() != h)
        || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
    {
        return Err("invalid or duplicate ChatGPT headers");
    }
    let index = |key| column(headers, key);
    let cadence = index("cadence")?;
    let start = index("period_start")?;
    let end = index("period_end")?;
    let workspace = index("account_id")?;
    let id = index("public_id")?;
    let email = index("email")?;
    let role = index("user_role")?;
    let status = index("user_status")?;
    let seat = headers.iter().position(|h| h == "seat_type");
    let active = index("is_active")?;
    let first = index("first_day_active_in_period")?;
    let last = index("last_day_active_in_period")?;
    let messages = index("messages")?;
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed ChatGPT user report")?;
        let first_day = evidence::date(&row[start], date).ok_or("invalid ChatGPT period start")?;
        if &row[cadence] != "Date Range"
            || &row[workspace] != account
            || evidence::date(&row[end], date) != Some(date)
            || i64::from((date - first_day).get_days()) + 1 != i64::from(period)
        {
            return Err("expected one matching ChatGPT workspace and inclusive UTC date range");
        }
        if seat.is_some_and(|i| !row[i].eq_ignore_ascii_case("ChatGPT")) {
            return Err("only standard ChatGPT seats are supported by this importer");
        }
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid workspace email")?;
        if !valid_user_id(&row[id])
            || !ids.insert(row[id].to_owned())
            || users.contains_key(&principal)
        {
            return Err("missing or ambiguous ChatGPT identity");
        }
        // The onboarding `role` is not a workspace permission. Unknown roles,
        // statuses and contradictory message evidence must not enable a proposal.
        let activity = match (
            evidence::date(&row[first], date),
            evidence::date(&row[last], date),
            row[messages].parse::<u64>(),
        ) {
            (Some(a), Some(b), Ok(n))
                if row[role].eq_ignore_ascii_case("member")
                    && row[status].eq_ignore_ascii_case("active")
                    && row[active].eq_ignore_ascii_case("true")
                    && first_day <= a
                    && a <= b
                    && n > 0
                    && (a == b || n >= 2) =>
            {
                Some(b)
            }
            _ => None,
        };
        users.insert(
            principal,
            Usage {
                id: Some(row[id].to_owned()),
                dates: vec![activity],
            },
        );
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn only_consistent_member_activity_yields_a_message_date() {
        let read = |fields: &str| {
            let csv = format!(
                "cadence,account_id,period_start,period_end,public_id,email,role,user_role,user_status,is_active,first_day_active_in_period,last_day_active_in_period,messages\n\
                Date Range,work,2024-02-01,2024-03-01,u1,jo@example.com,Member,{fields}\n"
            );
            parse(csv.as_bytes(), "work", date(2024, 3, 1), 30)
                .unwrap()
                .into_values()
                .next()
                .unwrap()
                .dates[0]
        };
        let valid = "Member,Active,True,2024-02-01,2024-02-29,2";
        assert_eq!(read(valid), Some(date(2024, 2, 29)));
        for unknown in [
            valid.replace("Member", "Admin"),
            valid.replace("Member", "Owner"),
            valid.replace("Active", "Pending"),
            valid.replace("True", "false"),
            valid.replace("2024-02-01", "2024-01-31"),
            valid.replace("2024-02-01", "2024-03-01"),
            valid.replace("2024-02-29", "2024-03-02"),
            valid.replace("2024-02-29", ""),
            valid.replace("29,2", "29,1"),
            "Member,Active,false,,,0".to_string(),
        ] {
            assert_eq!(read(&unknown), None, "{unknown}");
        }
    }
}
