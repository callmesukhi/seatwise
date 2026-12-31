//! Standalone License Vault Cloud usage, separate from named assignments and billing.
//! See <https://www.jetbrains.com/help/license-vault-cloud/Reports.html>.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Serialize;

use super::grants::valid_user_id;
use super::reports::{column, report_headers};

/// Observed product use for a single `allocated_license` in one vault.
/// Durations are rounded down to whole seconds after aggregation.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Matching product session rows, including simultaneous use on multiple machines.
    pub sessions: usize,
    /// Matching sessions still running at export, clipped to the reporting boundary.
    pub open_sessions: usize,
    /// Distinct allocation IDs observed, not unique people or purchased licenses.
    pub allocations: usize,
    /// Maximum simultaneous allocation IDs with products running.
    pub peak_concurrent: usize,
    /// Total product use across allocations, counting overlaps within each ID once.
    pub allocation_seconds: u64,
    /// Total wall-clock time at the observed concurrency peak.
    pub peak_seconds: u64,
}

fn valid_license(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && !name.chars().any(char::is_control)
}

/// Analyze the Active users usage CSV for an exact, case-sensitive license name.
/// Supply the export's inclusive completed UTC days and the current instant.
/// `exported_at` must come from the actual export, not the file modification
/// time. It is required if any product was still running at export.
/// Verify vault, date coverage and completeness independently. The CSV contains
/// no vault identifier or proof that all sessions were included.
pub fn analyze(
    csv: &[u8],
    license: &str,
    days: RangeInclusive<Date>,
    exported_at: Option<Timestamp>,
    now: Timestamp,
) -> Result<Usage, &'static str> {
    let midnight = |day: Date| {
        TimeZone::UTC
            .to_timestamp(day.at(0, 0, 0, 0))
            .map_err(|_| "invalid UTC usage range")
    };
    let start = midnight(*days.start())?;
    let end = midnight(
        days.end()
            .tomorrow()
            .map_err(|_| "invalid UTC usage range")?,
    )?;
    if start >= end || end > now {
        return Err("choose an inclusive range of completed UTC days");
    }
    if exported_at.is_some_and(|at| at < end || at > now) {
        return Err("the export must cover the last UTC day and cannot be in the future");
    }
    if !valid_license(license) {
        return Err("specify the exact allocated license name");
    }
    let mut reader = csv::Reader::from_reader(csv);
    let headers = report_headers(&mut reader)?;
    let id = column(headers, "allocation_id")?;
    let name = column(headers, "allocated_license")?;
    let user = column(headers, "external_id")?;
    let from = column(headers, "used_from")?;
    let to = column(headers, "used_to")?;
    let mut bindings = BTreeMap::new();
    let mut events = Vec::new();
    let mut depth = Vec::new();
    let mut open_sessions = 0;
    for row in reader.records() {
        let row = row.map_err(|_| "malformed License Vault usage row")?;
        if !valid_license(&row[name])
            || [id, user]
                .iter()
                .any(|&i| !valid_user_id(&row[i]) || row[i].eq_ignore_ascii_case("unknown"))
        {
            return Err("expected an allocation ID, external user ID and allocated license");
        }
        let (owner, product, index) = bindings.entry(row[id].to_owned()).or_insert_with(|| {
            let index = (&row[name] == license).then(|| {
                depth.push(0_usize);
                depth.len() - 1
            });
            (row[user].to_owned(), row[name].to_owned(), index)
        });
        if owner != &row[user] || product != &row[name] {
            return Err("an allocation ID has conflicting users or licenses");
        }
        let timestamp = |value: &str| {
            value
                .parse::<Timestamp>()
                .map_err(|_| "expected an ISO 8601 session timestamp with a UTC offset")
        };
        let began = timestamp(&row[from])?;
        let open = row[to].is_empty();
        let stopped = if open {
            exported_at
                .ok_or("open sessions require the actual export timestamp (--exported-at)")?
        } else {
            timestamp(&row[to])?
        };
        let left = began.max(start);
        let right = stopped.min(end);
        if stopped > exported_at.unwrap_or(now) || left >= right {
            return Err(
                "expected a positive session overlapping the selected UTC period, with no timestamp after export",
            );
        }
        if let Some(index) = index {
            open_sessions += usize::from(open);
            events.push((left, true, *index));
            events.push((right, false, *index));
        }
    }
    if events.is_empty() {
        return Err("no usage for this allocated license; check the export and license name");
    }

    // Half-open sessions: close before opening at a tie. Concurrent products
    // and machines sharing one allocation contribute only one unit of usage.
    let sessions = events.len() / 2;
    events.sort_unstable();
    let mut previous = start;
    let mut active = 0_usize;
    let mut peak = 0;
    let mut allocation_ns = 0;
    let mut peak_ns = 0;
    for (time, opening, index) in events {
        let elapsed = time.as_nanosecond() - previous.as_nanosecond();
        allocation_ns += elapsed * active as i128;
        if active > peak {
            peak = active;
            peak_ns = elapsed;
        } else if active == peak {
            peak_ns += elapsed;
        }
        previous = time;
        if opening {
            active += usize::from(depth[index] == 0);
            depth[index] += 1;
        } else {
            depth[index] -= 1;
            active -= usize::from(depth[index] == 0);
        }
    }
    let seconds =
        |ns: i128| u64::try_from(ns / 1_000_000_000).map_err(|_| "usage exceeds reporting range");
    Ok(Usage {
        sessions,
        open_sessions,
        allocations: depth.len(),
        peak_concurrent: peak,
        allocation_seconds: seconds(allocation_ns)?,
        peak_seconds: seconds(peak_ns)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const HEADER: &str = "external_id,allocated_license,allocation_id,used_from,used_to\n";

    fn check(rows: &str) -> Result<Usage, &'static str> {
        let day = date(2026, 1, 10);
        analyze(
            format!("{HEADER}{rows}").as_bytes(),
            "Pack",
            day..=day,
            Some("2026-01-11T00:30:00Z".parse().unwrap()),
            "2026-01-11T01:00:00Z".parse().unwrap(),
        )
    }

    #[test]
    fn an_old_open_session_does_not_prove_use_after_the_export() {
        let day = date(2026, 1, 10);
        let now = "2026-01-15T12:00:00Z".parse().unwrap();
        let csv = format!("{HEADER}u,Pack,a,2025-01-01T12:00:00Z,\n");
        let run = |at| analyze(csv.as_bytes(), "Pack", day..=day, at, now);
        assert!(run(None).is_err());
        for at in [
            "2025-01-02T00:00:00Z",
            "2026-01-11T00:59:59+01:00",
            "2026-01-15T12:00:01Z",
        ] {
            assert!(run(Some(at.parse().unwrap())).is_err());
        }
        let cutoff = "2026-01-11T01:00:00+01:00".parse().unwrap();
        assert_eq!(run(Some(cutoff)).unwrap().allocation_seconds, 86_400);
        let later = format!("{csv}v,Another,b,2026-01-10T23:00:00Z,2026-01-11T00:00:01Z\n");
        assert!(analyze(later.as_bytes(), "Pack", day..=day, Some(cutoff), now).is_err());
    }

    #[test]
    fn concurrent_use_counts_allocations_not_people_or_session_rows() {
        let usage = check(
            "person,Pack,b,2026-01-10T00:00:02Z,2026-01-10T00:00:04Z\n\
             person,Pack,a,2026-01-10T01:00:01+01:00,2026-01-10T00:00:03Z\n\
             person,Pack,a,2026-01-09T23:00:00Z,2026-01-10T00:00:02.5Z\n\
             other,Pack,c,2026-01-10T00:00:04Z,2026-01-10T00:00:05Z\n\
             other,Pack,c,2026-01-10T23:59:59Z,\n\
             person,Pack,a,2026-01-10T23:59:59Z,2026-01-11T00:00:10Z\n\
             other,Another,d,2026-01-10T00:00:00Z,\n",
        )
        .unwrap();
        assert_eq!(
            usage,
            Usage {
                sessions: 6,
                open_sessions: 1,
                allocations: 3,
                peak_concurrent: 2,
                allocation_seconds: 8,
                peak_seconds: 2,
            }
        );
    }

    #[test]
    fn touching_intervals_do_not_overlap_and_fractional_use_accumulates() {
        let usage = check(
            "a,Pack,a1,2026-01-10T00:00:00Z,2026-01-10T00:00:00.6Z\n\
             b,Pack,b1,2026-01-10T00:00:00.6Z,2026-01-10T00:00:01.2Z\n",
        )
        .unwrap();
        assert_eq!(
            (
                usage.peak_concurrent,
                usage.allocation_seconds,
                usage.peak_seconds
            ),
            (1, 1, 1)
        );
    }

    #[test]
    fn incomplete_or_contradictory_vault_data_never_produces_partial_usage() {
        let row = "p,Pack,id,2026-01-10T09:00:00Z,2026-01-10T10:00:00Z\n";
        for other in [
            row.replace("p,", "other,"),
            row.replace("Pack", "Other"),
            row.replace("id,", ","),
            row.replace("p,", "unknown,"),
            row.replace("09:00:00Z", "09:00:00"),
            row.replace("10:00:00Z", "09:00:00Z"),
            row.replace("09:00:00Z", "11:00:00Z"),
            row.replace("2026-01-10", "2026-01-09"),
            row.replace("2026-01-10T10", "2026-01-12T10"),
            row.replace("10:00:00Z", "invalid"),
        ] {
            assert!(check(&format!("{row}{other}")).is_err(), "{other}");
        }
        assert!(check("").is_err());
        assert!(check(&row.replace("Pack", "pack")).is_err());
        let day = date(2026, 1, 10);
        let now = "2026-01-11T01:00:00Z".parse().unwrap();
        let csv = format!("{HEADER}{row}");
        assert!(
            analyze(
                csv.as_bytes(),
                "Pack",
                day..=day.tomorrow().unwrap(),
                None,
                now
            )
            .is_err()
        );
        assert!(
            analyze(
                csv.as_bytes(),
                "Pack",
                day..=day.yesterday().unwrap(),
                None,
                now
            )
            .is_err()
        );
        for changed in [
            csv.replace("used_to", "used_from"),
            csv.replace("external_id", "user_email"),
        ] {
            assert!(analyze(changed.as_bytes(), "Pack", day..=day, None, now).is_err());
        }
    }
}
