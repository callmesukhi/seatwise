//! Persist approval and each attempt before execution. An unmatched start
//! means the outcome is unknown, not that a provider write should be retried.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Result, hex_digest, write_private_file};
use crate::http::WriteFailure;
use crate::people::fresh_export;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", content = "outcome", rename_all = "snake_case")]
pub(in crate::cli) enum Status {
    Verified,
    AlreadyAtTarget,
    NotSent,
    PatchFailed(WriteFailure),
    DestinationAddFailed(WriteFailure),
    SourceRemovalNotSent,
    SourceRemovalFailed(WriteFailure),
    Unverified,
    Pending,
}

pub(in crate::cli) fn path(snapshot: &Path) -> PathBuf {
    snapshot.with_extension("receipt.jsonl")
}

pub(super) struct Receipt(File);

impl Receipt {
    pub(super) fn begin(
        snapshot: &Path,
        as_of: Date,
        mut data: Value,
        records: &[usize],
    ) -> Result<Self> {
        let created = Timestamp::now();
        if !fresh_export(as_of, TimeZone::UTC.to_datetime(created).date()) {
            return Err("export expired before the snapshot could be saved. Preview again.".into());
        }
        data["version"] = json!(1);
        data["created_at"] = json!(created.to_string());
        data["export_date"] = json!(as_of.to_string());
        let bytes = serde_json::to_vec_pretty(&data)?;
        write_private_file(snapshot, "snapshot", |mut file| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            write_private_file(&path(snapshot), "receipt", |file| {
                let mut receipt = Self(file);
                receipt.write_event(json!({
                    "version": 1, "event": "approved", "provider": data["provider"],
                    "snapshot_sha256": hex_digest(Sha256::digest(&bytes)),
                    "records": records,
                }))?;
                // Persist the new directory entries as well as both files.
                #[cfg(unix)]
                {
                    let parent = snapshot.parent().filter(|p| !p.as_os_str().is_empty());
                    File::open(parent.unwrap_or(Path::new(".")))?.sync_all()?;
                }
                Ok(receipt)
            })
        })
    }

    fn write_event(&mut self, mut event: Value) -> Result<()> {
        event["at"] = json!(Timestamp::now().to_string());
        let mut line = serde_json::to_vec(&event)?;
        line.push(b'\n');
        self.0.write_all(&line)?;
        self.0.sync_all()?;
        Ok(())
    }

    fn append(&mut self, event: Value) -> Result<()> {
        self.write_event(event).map_err(|error| {
            format!("cannot persist receipt: {error}. Stopped; verify against the snapshot before taking further action.").into()
        })
    }

    pub(super) fn start(&mut self, record: usize) -> Result<()> {
        self.append(json!({"event":"started", "record":record}))
    }

    pub(super) fn result(
        &mut self,
        record: usize,
        status: Status,
        not_attempted: Option<&[usize]>,
    ) -> Result<()> {
        let mut event = serde_json::to_value(status)?;
        event["record"] = json!(record);
        if let Some(records) = not_attempted {
            event["event"] = json!("stopped");
            event["not_attempted"] = json!(records);
        } else {
            event["event"] = json!("result");
        }
        self.append(event)
    }

    pub(super) fn complete(&mut self, verified: usize, unchanged: usize) -> Result<()> {
        self.append(json!({
            "event":"completed", "verified":verified, "already_at_target":unchanged,
        }))
    }
}

#[cfg(test)]
pub(in crate::cli) fn take_receipt(snapshot: &Path) -> Vec<Value> {
    use std::fs;
    let mut screen = Vec::new();
    let mut ui = crate::cli::Terminal {
        input: None,
        out: &mut screen,
        color: false,
    };
    crate::cli::history::run(&mut ui, &[], &[snapshot.to_owned()], None, false, false).unwrap();
    let summary = String::from_utf8(screen).unwrap();
    assert!(!summary.contains('@') && !summary.contains("Record "));
    let path = path(snapshot);
    let text = fs::read_to_string(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    fs::remove_file(path).unwrap();
    assert!(text.ends_with('\n') && !text.contains('@') && !text.contains("example"));
    let events: Vec<Value> = text
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(events[0]["event"], "approved");
    assert_eq!(
        events[0]["snapshot_sha256"],
        hex_digest(Sha256::digest(fs::read(snapshot).unwrap()))
    );
    assert!(
        events
            .iter()
            .all(|v| v["at"].as_str().unwrap().parse::<Timestamp>().is_ok())
    );
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interruption_leaves_a_durable_open_attempt_without_inventing_an_outcome() {
        let snapshot =
            std::env::temp_dir().join(format!("seatwise-{}-interrupted.json", std::process::id()));
        let mut receipt = Receipt::begin(
            &snapshot,
            crate::people::today(),
            json!({"provider":"figma_direct", "tenant_id":"123","changes":[
                {"record":2,"user_id":"42","previous_seat":"Dev","target_seat":"View"},
                {"record":4,"user_id":"43","previous_seat":"Full","target_seat":"Dev"}
            ]}),
            &[2, 4],
        )
        .unwrap();
        receipt.start(2).unwrap();
        drop(receipt);
        let mut read_only = Receipt(File::open(path(&snapshot)).unwrap());
        let error = read_only.result(2, Status::Verified, None).unwrap_err();
        assert!(error.to_string().contains("cannot persist receipt"));
        drop(read_only);
        let events = take_receipt(&snapshot);
        std::fs::remove_file(snapshot).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["records"], json!([2, 4]));
        assert_eq!(events[1]["event"], "started");
        assert_eq!(events[1]["record"], 2);
    }
}
