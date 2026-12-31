//! Only explicit fetches use the network. An absent event never proves inactivity.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::credential::Credential;
use super::managed::{hex_digest, read_artifact};
use super::{Config, Result, Terminal, parse_date, today, write_private_file};
use crate::config::valid_figma_id;
use crate::directory::FileActivity;
use crate::http;
use crate::people::fresh_export;

/// Separate, explicitly requested Figma Activity Logs operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum ActivityCommand {
    /// Store a scoped OAuth access token in the native credential store.
    Login,
    /// Forget the local token without revoking it.
    Logout,
    /// Fetch file creation and duplication events, not an export of edits.
    Fetch {
        /// First UTC day to include.
        #[arg(long, value_parser = parse_date)]
        from: Date,
        /// UTC People export date. Defaults to today.
        #[arg(long, value_parser = parse_date)]
        through: Option<Date>,
        /// New private JSON file.
        #[arg(long)]
        out: PathBuf,
    },
}

pub(super) fn pickup(dir: &Path, today: Date) -> Result<(PathBuf, Date)> {
    latest_delivery(dir, today)?
        .ok_or_else(|| "no people-YYYY-MM-DD.csv delivered for today or yesterday (UTC)".into())
}

pub(super) fn trusted_inbox(dir: &Path) -> Result<PathBuf> {
    // A trailing separator or "/." can cause lstat to follow a directory link.
    let dir: PathBuf = dir.components().collect();
    if !dir.symlink_metadata()?.is_dir() {
        return Err("use a trusted delivery directory, not a symlink".into());
    }
    Ok(dir)
}

pub(super) fn latest_delivery(dir: &Path, today: Date) -> Result<Option<(PathBuf, Date)>> {
    let mut latest = None;
    for entry in fs::read_dir(trusted_inbox(dir)?)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(date) = crate::people::delivery_date(name)? else {
            continue;
        };
        if date > today || !entry.file_type()?.is_file() {
            return Err("future or non-regular delivery; check the export directory".into());
        }
        if fresh_export(date, today) && latest.as_ref().is_none_or(|&(_, d)| d < date) {
            latest = Some((entry.path(), date));
        }
    }
    Ok(latest)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extract {
    version: u8,
    org_id: String,
    from: String,
    through: String,
    // Keep only the last positive signal per native ID. No file names, IPs or emails.
    file_activity: Vec<(String, String)>,
}

const INVALID: &str = "invalid or inconsistent activity evidence; collect a new extract";
const PAGE_SIZE: usize = 1000;

pub(super) fn load(config: &Config, path: &Path) -> Result<FileActivity> {
    let bytes = read_artifact(path, "activity evidence", 16)?;
    let data: Extract = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    let from = parse_date(&data.from)?;
    let through = parse_date(&data.through)?;
    if data.version != 1
        || config.activity_org_id.as_ref() != Some(&data.org_id)
        || from > through
        || through > today()
    {
        return Err(INVALID.into());
    }
    let mut latest = BTreeMap::new();
    for (id, day) in data.file_activity {
        let day = parse_date(&day)?;
        if !valid_figma_id(&id)
            || !(from..=through).contains(&day)
            || latest.insert(id, day).is_some()
        {
            return Err(INVALID.into());
        }
    }
    Ok(FileActivity {
        latest,
        digest: hex_digest(Sha256::digest(&bytes)),
        through,
    })
}

pub(super) fn check_date(config: &Config, date: Date) -> Result<()> {
    if config.activity.as_ref().is_some_and(|a| a.through != date) {
        return Err("activity through date must match the People export date".into());
    }
    Ok(())
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &ActivityCommand) -> Result<()> {
    let org = config
        .activity_org_id
        .as_deref()
        .ok_or("configure activity_org_id and figma_plan = \"enterprise\"")?;
    let auth = Credential {
        service: "seatwise.activity",
        account: org.to_owned(),
        label: "Figma Activity Logs OAuth",
        login: "activity login",
    };
    match command {
        ActivityCommand::Login => {
            auth.save(ui, "Use `activity fetch` to collect supplemental signals.")
        }
        ActivityCommand::Logout => auth.forget(ui),
        ActivityCommand::Fetch { from, through, out } => {
            let through = through.unwrap_or_else(today);
            if *from > through || through > today() || out.try_exists()? {
                return Err(
                    "choose an ordered range ending by today (UTC) and a new output file".into(),
                );
            }
            let data = fetch(&http::agent(), &auth.read()?, org, *from, through)?;
            let bytes = serde_json::to_vec(&data)?;
            if bytes.len() > 16 * 1024 * 1024 {
                return Err("activity extract exceeds 16 MiB; narrow the requested range".into());
            }
            write_private_file(out, "activity extract", |mut f| Ok(f.write_all(&bytes)?))?;
            writeln!(
                ui.out,
                "Saved file activity for {} actors. Supplemental evidence only; no seats changed.",
                data.file_activity.len()
            )?;
            Ok(())
        }
    }
}

#[derive(Deserialize)]
struct Page {
    status: u16,
    error: bool,
    meta: Meta,
}

#[derive(Deserialize)]
struct Meta {
    activity_logs: Vec<Event>,
    #[serde(default, deserialize_with = "http::present")]
    next_page: Option<bool>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    actor: Option<Actor>,
    context: Context,
    timestamp: i64,
    action: Action,
}

#[derive(Deserialize)]
struct Actor {
    id: Option<String>,
}

#[derive(Deserialize)]
struct Context {
    org_id: String,
    is_figma_support_team_action: bool,
}

#[derive(Deserialize)]
struct Action {
    r#type: String,
}

fn fetch(
    agent: &ureq::Agent,
    token: &str,
    org: &str,
    from: Date,
    through: Date,
) -> Result<Extract> {
    let auth = http::authorization("Bearer", token).ok_or("invalid activity token")?;
    let start = format!("{from}T00:00:00Z")
        .parse::<Timestamp>()?
        .as_second();
    let end = format!("{through}T23:59:59Z")
        .parse::<Timestamp>()?
        .min(Timestamp::now())
        .as_second();
    let mut latest = BTreeMap::new();
    let mut cursor = None;
    let mut seen = BTreeSet::new();
    let mut previous = start;
    for _ in 0..1000 {
        let mut req = agent
            .get("https://api.figma.com/v1/activity_logs")
            .header("Authorization", auth.clone())
            .query("events", "fig_file_create,fig_file_duplicate")
            .query("start_time", start.to_string())
            .query("end_time", end.to_string())
            .query("order", "asc")
            .query("limit", PAGE_SIZE.to_string());
        if let Some(value) = cursor {
            req = req.query("cursor", value);
        }
        let response = req.call().map_err(|_| "Activity Logs request failed")?;
        if response.status() != 200 {
            return Err(
                format!("Activity Logs returned HTTP {}", response.status().as_u16()).into(),
            );
        }
        let page: Page = http::read_json(response).map_err(|_| INVALID)?;
        let meta = page.meta;
        if page.status != 200 || page.error || meta.activity_logs.len() > PAGE_SIZE {
            return Err(INVALID.into());
        }
        // Figma documents next_page:true for continuation. Without the flag,
        // only a short page with no cursor is unambiguously terminal.
        let next = match meta.next_page {
            Some(false) => None,
            None if meta.cursor.is_none() && meta.activity_logs.len() < PAGE_SIZE => None,
            Some(true) if !meta.activity_logs.is_empty() => {
                let value = meta
                    .cursor
                    .filter(|s| !s.trim().is_empty() && s.len() <= 4096)
                    .ok_or(INVALID)?;
                if !seen.insert(value.clone()) {
                    return Err(INVALID.into());
                }
                Some(value)
            }
            _ => return Err(INVALID.into()),
        };
        for event in meta.activity_logs {
            if event.context.org_id != org
                || !(previous..=end).contains(&event.timestamp)
                || !matches!(
                    event.action.r#type.as_str(),
                    "fig_file_create" | "fig_file_duplicate"
                )
            {
                return Err(INVALID.into());
            }
            previous = event.timestamp;
            if event.context.is_figma_support_team_action {
                continue;
            }
            if let Some(id) = event.actor.and_then(|a| a.id) {
                if !valid_figma_id(&id) {
                    return Err(INVALID.into());
                }
                let stamp = Timestamp::from_second(event.timestamp)?;
                latest.insert(id, TimeZone::UTC.to_datetime(stamp).date().to_string());
            }
        }
        if next.is_none() {
            return Ok(Extract {
                version: 1,
                org_id: org.into(),
                from: from.to_string(),
                through: through.to_string(),
                file_activity: latest.into_iter().collect(),
            });
        }
        cursor = next;
    }
    Err("activity pagination limit reached; narrow the requested range".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::json;

    #[test]
    fn collection_minimizes_data_and_rejects_wrong_org_or_stuck_cursor() {
        let date = parse_date("2020-01-01").unwrap();
        let page = |org: &str, next: bool| {
            response(
                200,
                json!({
                    "status":200, "error":false, "meta": {"next_page":next,"cursor":"a=/b",
                        "activity_logs":[{"timestamp":1577836800, "actor":{"id":"42","email":"test@example.com"},
                            "action":{"type":"fig_file_create"}, "context":{"org_id":org,"is_figma_support_team_action":false}}]
                    }
                }),
            )
        };
        for (org, next, valid) in [
            ("12", false, true),
            ("12", true, false),
            ("13", false, false),
        ] {
            let requests = Requests::default();
            let api = agent(
                "api.figma.com",
                "Bearer example-only",
                [page("12", true), page(org, next)],
                &requests,
            );
            let data = fetch(&api, "example-only", "12", date, date);
            assert_eq!(data.is_ok(), valid);
            if let Ok(data) = data {
                assert_eq!(data.file_activity, [("42".into(), "2020-01-01".into())]);
                assert!(!serde_json::to_string(&data).unwrap().contains('@'));
            }
            let log = requests.lock().unwrap();
            assert_eq!(log.len(), 2);
            assert!(log[1].uri().query().unwrap().contains("cursor="));
        }
    }

    #[test]
    fn unpaginated_activity_is_valid_but_an_ambiguous_continuation_is_not() {
        let date = parse_date("2020-01-01").unwrap();
        let event = json!({
            "timestamp":1577836800, "actor":{"id":"42"}, "action":{"type":"fig_file_duplicate"},
            "context":{"org_id":"12","is_figma_support_team_action":false}
        });
        let get = |meta| {
            let page = response(200, json!({"status":200, "error":false, "meta":meta}));
            let api = agent(
                "api.figma.com",
                "Bearer example-only",
                [page],
                &Requests::default(),
            );
            fetch(&api, "example-only", "12", date, date)
        };
        assert_eq!(
            get(json!({"activity_logs":[event]})).unwrap().file_activity,
            [("42".into(), "2020-01-01".into())]
        );
        for invalid in [
            json!({"activity_logs":[event],"next_page":true}),
            json!({"activity_logs":[event],"next_page":true,"cursor":" "}),
            json!({"activity_logs":[],"next_page":true,"cursor":"a"}),
            json!({"activity_logs":[],"next_page":null}),
            json!({"activity_logs":[],"next_page":"false"}),
            json!({"activity_logs":[event],"cursor":"a"}),
            json!({"activity_logs":vec![event; PAGE_SIZE]}),
        ] {
            assert!(get(invalid).is_err());
        }
    }
}
