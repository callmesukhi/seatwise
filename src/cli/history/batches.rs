//! Replay the receipt state machine without executing or inferring any writes.

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::Result;
use crate::Seat;
use crate::cli::managed::{Status, hex_digest, read_artifact, read_snapshot, receipt};
use crate::http::WriteFailure;
use crate::snapshot::valid_batch;

const INVALID: &str =
    "invalid or mismatched snapshot and receipt; keep both originals and verify the batch";

#[derive(Deserialize)]
struct Snapshot {
    version: u8,
    created_at: String,
    export_date: String,
    provider: String,
    changes: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    record: usize,
    #[serde(alias = "figma_user_id")]
    user_id: String,
    previous_seat: Option<Seat>,
    target_seat: Option<Seat>,
    assignment: Option<Assignment>,
}

#[derive(Deserialize)]
struct Assignment {
    source: Grant,
    destination: Grant,
}

#[derive(Deserialize)]
struct Grant {
    seat: Seat,
}

#[derive(Deserialize)]
struct Line {
    at: String,
    #[serde(flatten)]
    event: Event,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Approved {
        version: u8,
        provider: String,
        snapshot_sha256: String,
        records: Vec<usize>,
    },
    Started {
        record: usize,
    },
    Result {
        record: usize,
        #[serde(flatten)]
        status: Status,
    },
    Stopped {
        record: usize,
        #[serde(flatten)]
        status: Status,
        not_attempted: Vec<usize>,
    },
    Completed {
        verified: usize,
        already_at_target: usize,
    },
}

pub(in crate::cli) struct Batch {
    pub digest: String,
    pub at: Timestamp,
    pub provider: String,
    pub(super) changes: Vec<Change>,
    finished: bool,
}

pub(super) struct Change {
    pub record: usize,
    pub from: Seat,
    pub to: Seat,
    pub status: &'static str,
}

impl Batch {
    fn counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for c in &self.changes {
            *counts.entry(c.status).or_insert(0) += 1;
        }
        counts
    }

    pub(in crate::cli) fn notification(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1, "event": "seatwise.batch",
            "date": jiff::tz::TimeZone::UTC.to_datetime(self.at).date().to_string(),
            "interrupted": !self.finished, "counts": self.counts(),
        })
    }

    pub fn summary(&self) -> String {
        let mut text = self
            .counts()
            .into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(", ");
        if !self.finished {
            text.push_str(" (interrupted; verify)");
        }
        text
    }
}

pub(in crate::cli) fn load(path: &Path) -> Result<Batch> {
    let snapshot = read_snapshot(path)?;
    let receipt = read_artifact(&receipt::path(path), "receipt", 2)?;
    parse(&snapshot, &receipt).ok_or_else(|| INVALID.into())
}

fn parse(bytes: &[u8], log: &[u8]) -> Option<Batch> {
    let data: Snapshot = serde_json::from_slice(bytes).ok()?;
    let digest = hex_digest(Sha256::digest(bytes));
    if !matches!(data.provider.as_str(), "figma_direct" | "okta" | "entra")
        || !valid_batch(
            data.version,
            &data.created_at,
            &data.export_date,
            data.changes
                .iter()
                .map(|row| (row.record, row.user_id.as_str())),
        )
        || !log.ends_with(b"\n")
    {
        return None;
    }
    let mut changes = Vec::new();
    for row in data.changes {
        let (from, to) = match (
            data.provider.as_str(),
            row.assignment,
            row.previous_seat,
            row.target_seat,
        ) {
            ("entra", Some(a), None, None) => (a.source.seat, a.destination.seat),
            ("figma_direct" | "okta", None, Some(from), Some(to)) => (from, to),
            _ => return None,
        };
        if from == to {
            return None;
        }
        changes.push(Change {
            record: row.record,
            from,
            to,
            status: "not attempted",
        });
    }
    let records: Vec<_> = changes.iter().map(|c| c.record).collect();
    let at: Timestamp = data.created_at.parse().ok()?;
    let mut last = at;
    let (mut verified, mut unchanged) = (0, 0);
    let (mut approved, mut started, mut finished) = (false, false, false);
    for line in std::str::from_utf8(log).ok()?.lines() {
        let line: Line = serde_json::from_str(line).ok()?;
        let time: Timestamp = line.at.parse().ok()?;
        if time < last || time.to_string() != line.at || finished {
            return None;
        }
        last = time;
        let i = verified + unchanged;
        match line.event {
            Event::Approved {
                version: 1,
                provider,
                snapshot_sha256,
                records: ids,
            } if !approved
                && provider == data.provider
                && digest == snapshot_sha256
                && ids == records =>
            {
                approved = true
            }
            Event::Started { record }
                if approved && !started && records.get(i) == Some(&record) =>
            {
                changes[i].status = "unknown";
                started = true;
            }
            Event::Result { record, status } if started && records[i] == record => {
                changes[i].status = match status {
                    Status::Verified => {
                        verified += 1;
                        "verified"
                    }
                    Status::AlreadyAtTarget => {
                        unchanged += 1;
                        "already at target"
                    }
                    _ => return None,
                };
                started = false;
            }
            Event::Stopped {
                record,
                status,
                not_attempted,
            } if started && records[i] == record && records[i + 1..] == not_attempted => {
                changes[i].status = match status {
                    Status::Pending => "pending",
                    Status::NotSent => "not sent",
                    Status::SourceRemovalNotSent if data.provider != "figma_direct" => {
                        "source retained"
                    }
                    Status::Unverified => "unverified",
                    Status::PatchFailed(_) if data.provider != "figma_direct" => return None,
                    Status::DestinationAddFailed(_) | Status::SourceRemovalFailed(_)
                        if data.provider == "figma_direct" =>
                    {
                        return None;
                    }
                    Status::PatchFailed(outcome)
                    | Status::DestinationAddFailed(outcome)
                    | Status::SourceRemovalFailed(outcome) => match outcome {
                        WriteFailure::Rejected => "rejected",
                        WriteFailure::Unknown => "unknown",
                    },
                    _ => return None,
                };
                finished = true;
            }
            Event::Completed {
                verified: v,
                already_at_target: a,
            } if !started && i == records.len() && v == verified && a == unchanged => {
                finished = true
            }
            _ => return None,
        }
    }
    approved.then_some(Batch {
        digest,
        at,
        provider: data.provider,
        changes,
        finished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_requires_a_matching_digest_and_ordered_attempts() {
        let time = "2026-12-20T12:00:00Z";
        let bytes = serde_json::to_vec(
            &json!({"version":1,"provider":"figma_direct","tenant_id":"42",
            "created_at":time,"export_date":"2026-12-20","changes":[
                {"record":3,"user_id":"44","previous_seat":"Full","target_seat":"View"}
            ]}),
        )
        .unwrap();
        let line = |mut value: serde_json::Value| {
            value["at"] = json!(time);
            format!("{value}\n")
        };
        let approved = line(
            json!({"event":"approved","version":1,"provider":"figma_direct","snapshot_sha256":hex_digest(Sha256::digest(&bytes)),"records":[3]}),
        );
        let start = line(json!({"event":"started","record":3}));
        let result = line(json!({"event":"result","record":3,"status":"verified"}));
        let complete = line(json!({"event":"completed","verified":1,"already_at_target":0}));
        let open = format!("{approved}{start}");
        let full = format!("{open}{result}{complete}");
        let stopped =
            line(json!({"event":"stopped","record":3,"status":"pending","not_attempted":[]}));
        assert!(
            parse(&bytes, open.as_bytes())
                .unwrap()
                .summary()
                .contains("unknown")
        );
        assert_eq!(
            parse(&bytes, full.as_bytes()).unwrap().summary(),
            "1 verified"
        );
        assert_eq!(
            parse(&bytes, open.as_bytes()).unwrap().notification(),
            json!({"version":1,"event":"seatwise.batch","date":"2026-12-20",
                   "interrupted":true,"counts":{"unknown":1}})
        );
        assert_eq!(
            parse(&bytes, format!("{open}{stopped}").as_bytes())
                .unwrap()
                .summary(),
            "1 pending"
        );
        for bad in [
            format!("{approved}{result}"),
            format!("{open}{start}"),
            format!("{full}{start}"),
            full.replace("\"verified\":1", "\"verified\":0"),
        ] {
            assert!(parse(&bytes, bad.as_bytes()).is_none());
        }
        assert!(parse(&[&bytes[..], b" "].concat(), full.as_bytes()).is_none());
    }
}
