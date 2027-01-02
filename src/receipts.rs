//! Replay native Figma Direct, Okta and Entra batch evidence offline.
//! A completed receipt records past observations, not current access or
//! permission to retry a write. For mapped worklists use [`crate::apps::verification::Replay`].

mod idp;
mod observations;
mod pilot;
mod policy;
pub use idp::IdpSummary;
pub use observations::{
    CapturedObservations, Continuity, ObservationSummary, Observations, Population,
};
pub use pilot::{PilotCase, PilotReport, PilotSafeguards};
#[cfg(feature = "cli")]
pub(crate) use policy::policy_hash;
pub use policy::{PolicyInputs, PolicySummary};

use std::collections::{BTreeMap, BTreeSet};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::config::{valid_figma_id, valid_okta_domain, valid_okta_id};
use crate::snapshot::{DirectSnapshot, EntraSnapshot, OktaSnapshot, valid_batch, valid_records};
use crate::{Seat, hex_digest, valid_pin};

pub(crate) const PLAN_MIB: u64 = 16;
pub(crate) const INVALID: &str =
    "invalid or mismatched snapshot and receipt; keep both originals and verify the batch";

/// The last recorded state of the original batch, not a live verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Every record has a confirmed target or an idempotent skip and totals agree.
    Completed,
    /// A recorded failure, delay or unconfirmed result ended processing.
    Stopped,
    /// No terminal event. Do not assume an outstanding attempt failed.
    Interrupted,
}

/// Aggregate native execution history. No identifiers, record numbers or activity.
#[derive(Debug, Serialize)]
pub struct ReplaySummary {
    /// UTC day the snapshot was created.
    pub date: String,
    /// One of `figma_direct`, `okta` or `entra`.
    pub provider: String,
    /// Whether the receipt completed, stopped or was interrupted.
    pub state: State,
    /// For a recorded stop only: preflight, patch, destination_add,
    /// source_removal or verification. An interruption cannot establish this.
    pub stopped_step: Option<&'static str>,
    /// Size of the full independently checked preview, before selection.
    /// Absent for v1 approvals, which have no review plan binding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed_proposals: Option<usize>,
    /// Recomputed offline decisions, only for [`ReviewedBatch::replay_policy`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<PolicySummary>,
    /// Number of selected records per recorded outcome, using the history labels.
    pub counts: BTreeMap<&'static str, usize>,
}

/// Check two independently retained SHA-256 digests and replay the ordered v1
/// JSONL events. Supply the current UTC day. No filesystem or provider access.
/// A valid stopped or interrupted batch returns a summary, not an error.
/// A v2 approval requires [`replay_with_plan`] instead.
pub fn replay(
    snapshot: &[u8],
    snapshot_sha256: &str,
    receipt: &[u8],
    receipt_sha256: &str,
    today: Date,
) -> Result<ReplaySummary, &'static str> {
    let batch = pinned_batch(snapshot, snapshot_sha256, receipt, receipt_sha256, today)?;
    if batch.plan_sha256.is_some() {
        return Err("this approval requires the original review plan and its SHA-256");
    }
    Ok(batch.replay_summary(None))
}

/// Check a v2 approval against the full saved provider preview and all three
/// independently retained SHA-256 digests. This checks the selected assignments,
/// not the truth of the original activity, the policy or the current live state.
/// Unbound v1 approvals cannot be linked retroactively.
pub fn replay_with_plan(
    snapshot: &[u8],
    snapshot_sha256: &str,
    receipt: &[u8],
    receipt_sha256: &str,
    plan: &[u8],
    plan_sha256: &str,
    today: Date,
) -> Result<ReplaySummary, &'static str> {
    Ok(ReviewedBatch::parse_pinned(
        snapshot,
        snapshot_sha256,
        receipt,
        receipt_sha256,
        plan,
        plan_sha256,
        today,
    )?
    .summary())
}

/// A v2 receipt linked to its original full preview. Keep private: the
/// retained assignments include native identities even though reports do not.
pub struct ReviewedBatch {
    batch: Batch,
    review: Review,
    receipt_sha256: String,
}

struct Review {
    tenant: String,
    export_date: Date,
    csv_sha256: String,
    mapping_version: String,
    policy_sha256: String,
    proposals: Vec<Proposal>,
    idp: Option<IdpPlan>,
}

struct Proposal {
    id: String,
    change: Change,
    reason: String,
    confidence: String,
}

impl ReviewedBatch {
    /// As for [`replay_with_plan`], check all three pins and the complete
    /// selection. Retain the original evidence for [`Self::compare`].
    pub fn parse_pinned(
        snapshot: &[u8],
        snapshot_sha256: &str,
        receipt: &[u8],
        receipt_sha256: &str,
        plan: &[u8],
        plan_sha256: &str,
        today: Date,
    ) -> Result<Self, &'static str> {
        let batch = pinned_batch(snapshot, snapshot_sha256, receipt, receipt_sha256, today)?;
        let bound = batch
            .plan_sha256
            .as_deref()
            .ok_or("this approval has no saved plan binding")?;
        if plan.len() as u64 > PLAN_MIB * 1024 * 1024
            || !bound.eq_ignore_ascii_case(plan_sha256)
            || hex_digest(Sha256::digest(plan)) != bound
        {
            return Err("expected the original review plan and matching SHA-256");
        }
        let review = match_plan(plan, snapshot, &batch)
            .ok_or("review plan does not match the selected assignments")?;
        Ok(Self {
            batch,
            review,
            receipt_sha256: receipt_sha256.to_ascii_lowercase(),
        })
    }

    /// Minimized historical outcomes, without independent observation results.
    pub fn summary(&self) -> ReplaySummary {
        self.batch.replay_summary(Some(self.review.proposals.len()))
    }
}

fn pinned_batch(
    snapshot: &[u8],
    snapshot_sha256: &str,
    receipt: &[u8],
    receipt_sha256: &str,
    today: Date,
) -> Result<Batch, &'static str> {
    if snapshot.len() > 1024 * 1024 || receipt.len() > 2 * 1024 * 1024 {
        return Err("expected a snapshot up to 1 MiB and receipt up to 2 MiB");
    }
    if !snapshot_sha256.eq_ignore_ascii_case(&hex_digest(Sha256::digest(snapshot))) {
        return Err("snapshot differs from the expected SHA-256");
    }
    if !receipt_sha256.eq_ignore_ascii_case(&hex_digest(Sha256::digest(receipt))) {
        return Err("receipt differs from the expected SHA-256");
    }
    let batch = parse(snapshot, receipt).ok_or(INVALID)?;
    if TimeZone::UTC.to_datetime(batch.last).date() > today {
        return Err("future receipt event; check the UTC date");
    }
    Ok(batch)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WriteFailure {
    #[error("outcome unknown")]
    Unknown,
    #[error("rejected")]
    Rejected,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", content = "outcome", rename_all = "snake_case")]
pub(crate) enum Status {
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

#[derive(Deserialize, Serialize)]
struct Line {
    at: String,
    #[serde(flatten)]
    event: Event,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Approved {
        version: u8,
        provider: String,
        snapshot_sha256: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        plan_sha256: Option<String>,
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

pub(crate) struct Batch {
    #[cfg(feature = "cli")]
    pub digest: String,
    pub at: Timestamp,
    pub provider: String,
    pub changes: Vec<Change>,
    state: State,
    stopped_step: Option<&'static str>,
    plan_sha256: Option<String>,
    last: Timestamp,
}

pub(crate) struct Change {
    pub record: usize,
    pub from: Seat,
    pub to: Seat,
    pub status: &'static str,
}

impl Batch {
    fn replay_summary(&self, reviewed_proposals: Option<usize>) -> ReplaySummary {
        ReplaySummary {
            date: TimeZone::UTC.to_datetime(self.at).date().to_string(),
            counts: self.counts(),
            state: self.state,
            stopped_step: self.stopped_step,
            reviewed_proposals,
            policy: None,
            provider: self.provider.clone(),
        }
    }

    fn counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for c in &self.changes {
            *counts.entry(c.status).or_insert(0) += 1;
        }
        counts
    }

    #[cfg(any(feature = "cli", test))]
    pub(crate) fn notification(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1, "event": "seatwise.batch",
            "date": jiff::tz::TimeZone::UTC.to_datetime(self.at).date().to_string(),
            "interrupted": self.state == State::Interrupted, "counts": self.counts(),
        })
    }

    #[cfg(any(feature = "cli", test))]
    pub(crate) fn summary(&self) -> String {
        let mut text = self
            .counts()
            .into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(", ");
        if self.state == State::Interrupted {
            text.push_str(" (interrupted; verify)");
        }
        if self.plan_sha256.is_some() {
            text.push_str(" (plan linked; not checked)");
        }
        text
    }
}

// Decode from the original bytes to reject duplicate fields. Comparing the
// typed layout also rejects positional structs and extra flattened event fields.
fn decode<T: DeserializeOwned + Serialize>(bytes: &[u8]) -> Option<T> {
    let value: T = serde_json::from_slice(bytes).ok()?;
    (serde_json::to_value(&value).ok()?
        == serde_json::from_slice::<serde_json::Value>(bytes).ok()?)
    .then_some(value)
}

impl Change {
    fn new(record: usize, from: Seat, to: Seat) -> Self {
        Self {
            record,
            from,
            to,
            status: "not attempted",
        }
    }
}

fn bind(ids: &mut BTreeMap<&'static str, String>, seat: Seat, id: &str) -> Option<()> {
    let key = seat.as_str();
    if let Some(previous) = ids.get(key) {
        return (previous == id).then_some(());
    }
    if ids.values().any(|previous| previous == id) {
        return None;
    }
    ids.insert(key, id.to_owned());
    Some(())
}

struct IdpPlan {
    directory: String,
    application_id: String,
    people: BTreeMap<usize, String>,
    groups: BTreeMap<&'static str, String>,
    roles: BTreeMap<&'static str, String>,
}

struct Selection {
    rows: Vec<(String, Change)>,
    idp: Option<IdpPlan>,
}

fn selection(bytes: &[u8], provider: &str) -> Option<Selection> {
    let mut people = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let mut roles = BTreeMap::new();
    let mut changes = Vec::new();
    let scope = match provider {
        "figma_direct" => {
            let data: DirectSnapshot = decode(bytes)?;
            if !valid_figma_id(&data.tenant_id) {
                return None;
            }
            for row in data.changes {
                changes.push((
                    row.user_id,
                    Change::new(row.record, row.previous_seat, row.target_seat),
                ));
            }
            None
        }
        "okta" => {
            let data: OktaSnapshot = decode(bytes)?;
            if !valid_figma_id(&data.figma_tenant_id)
                || !valid_okta_domain(&data.domain)
                || !valid_okta_id(&data.app_id, "0oa")
            {
                return None;
            }
            for row in data.changes {
                if !valid_okta_id(&row.okta_user_id, "00u")
                    || people.insert(row.record, row.okta_user_id).is_some()
                {
                    return None;
                }
                for (seat, id) in [
                    (row.previous_seat, row.previous_group_id),
                    (row.target_seat, row.target_group_id),
                ] {
                    if !valid_okta_id(&id, "00g") {
                        return None;
                    }
                    bind(&mut groups, seat, &id)?;
                }
                changes.push((
                    row.figma_user_id,
                    Change::new(row.record, row.previous_seat, row.target_seat),
                ));
            }
            Some((data.domain, data.app_id))
        }
        "entra" => {
            let data: EntraSnapshot = decode(bytes)?;
            if !valid_figma_id(&data.figma_tenant_id) || data.tenant_id == data.service_principal_id
            {
                return None;
            }
            for row in data.changes {
                let a = row.assignment;
                if people.insert(row.record, a.user_id.to_string()).is_some() {
                    return None;
                }
                for grant in [&a.source, &a.destination] {
                    if grant.group_id == data.tenant_id
                        || grant.group_id == data.service_principal_id
                    {
                        return None;
                    }
                    bind(&mut groups, grant.seat, grant.group_id.as_str())?;
                    bind(&mut roles, grant.seat, grant.role_id.as_str())?;
                }
                changes.push((
                    row.figma_user_id,
                    Change::new(row.record, a.source.seat, a.destination.seat),
                ));
            }
            Some((
                data.tenant_id.to_string(),
                data.service_principal_id.to_string(),
            ))
        }
        _ => return None,
    };
    if people.values().collect::<BTreeSet<_>>().len() != people.len() {
        return None;
    }
    Some(Selection {
        rows: changes,
        idp: scope.map(|(directory, application_id)| IdpPlan {
            directory,
            application_id,
            people,
            groups,
            roles,
        }),
    })
}

fn match_plan(bytes: &[u8], snapshot: &[u8], batch: &Batch) -> Option<Review> {
    // The live writer compares canonical pretty JSON byte-for-byte, including
    // the proposals later excluded by the operator. Reject duplicate keys too.
    let mut plan: Value = serde_json::from_slice(bytes).ok()?;
    plan.sort_all_objects();
    let saved: Value = serde_json::from_slice(snapshot).ok()?;
    let inputs = plan.get("inputs")?.as_object()?;
    if plan.as_object()?.len() != 3
        || plan.get("version")? != 1
        || inputs.len() != 4
        || inputs.get("export_date")? != &saved["export_date"]
        || inputs.get("mapping_version")?.as_str()?.trim().is_empty()
        || !valid_pin(inputs.get("csv_sha256")?.as_str()?)
        || !valid_pin(inputs.get("policy_sha256")?.as_str()?)
        || serde_json::to_vec_pretty(&plan).ok()? != bytes
    {
        return None;
    }
    let csv_sha256 = inputs.get("csv_sha256")?.as_str()?.to_owned();
    let mapping_version = inputs.get("mapping_version")?.as_str()?.to_owned();
    let policy_sha256 = inputs.get("policy_sha256")?.as_str()?.to_owned();
    let preview = plan.get_mut("preview")?;
    let fields = preview.as_object_mut()?;
    for key in ["version", "created_at", "export_date"] {
        if fields.insert(key.into(), saved[key].clone()).is_some() {
            return None;
        }
    }
    let mut explanations = Vec::new();
    for row in preview.get_mut("changes")?.as_array_mut()? {
        let fields = row.as_object_mut()?;
        let (Value::String(reason), Value::String(confidence)) =
            (fields.remove("reason")?, fields.remove("confidence")?)
        else {
            return None;
        };
        if reason.trim().is_empty() || !matches!(confidence.as_str(), "High" | "Medium" | "Low") {
            return None;
        }
        explanations.push((reason, confidence));
    }
    // Validate *all* identities and mappings together, even if the snapshot
    // contains only one row. No batch cap applies to a full preview.
    let Selection { rows, idp } = selection(&serde_json::to_vec(preview).ok()?, &batch.provider)?;
    if !valid_records(rows.iter().map(|(id, c)| (c.record, id.as_str())))
        || rows.iter().any(|(_, c)| c.from == c.to)
    {
        return None;
    }
    let selected: BTreeSet<_> = batch.changes.iter().map(|c| c.record as u64).collect();
    preview.get_mut("changes")?.as_array_mut()?.retain(|row| {
        row["record"]
            .as_u64()
            .is_some_and(|n| selected.contains(&n))
    });
    if *preview != saved {
        return None;
    }
    let tenant_field = if batch.provider == "figma_direct" {
        "tenant_id"
    } else {
        "figma_tenant_id"
    };
    Some(Review {
        tenant: saved[tenant_field].as_str()?.to_owned(),
        export_date: saved["export_date"].as_str()?.parse().ok()?,
        csv_sha256,
        mapping_version,
        policy_sha256,
        proposals: rows
            .into_iter()
            .zip(explanations)
            .map(|((id, change), (reason, confidence))| Proposal {
                id,
                change,
                reason,
                confidence,
            })
            .collect(),
        idp,
    })
}

pub(crate) fn parse(bytes: &[u8], log: &[u8]) -> Option<Batch> {
    #[derive(Deserialize)]
    struct Header {
        version: u8,
        provider: String,
        created_at: String,
        export_date: String,
    }
    let data: Header = serde_json::from_slice(bytes).ok()?;
    let digest = hex_digest(Sha256::digest(bytes));
    let selected = selection(bytes, &data.provider)?.rows;
    if !valid_batch(
        data.version,
        &data.created_at,
        &data.export_date,
        selected.iter().map(|(id, c)| (c.record, id.as_str())),
    ) || selected.iter().any(|(_, c)| c.from == c.to)
        || !log.ends_with(b"\n")
    {
        return None;
    }
    let mut changes: Vec<_> = selected.into_iter().map(|(_, c)| c).collect();
    let records: Vec<_> = changes.iter().map(|c| c.record).collect();
    let at: Timestamp = data.created_at.parse().ok()?;
    let mut last = at;
    let (mut verified, mut unchanged) = (0, 0);
    let (mut approved, mut started) = (false, false);
    let mut state = State::Interrupted;
    let mut stopped_step = None;
    let mut plan_sha256 = None;
    for line in std::str::from_utf8(log).ok()?.lines() {
        let line: Line = decode(line.as_bytes())?;
        let time: Timestamp = line.at.parse().ok()?;
        if time < last || time.to_string() != line.at || state != State::Interrupted {
            return None;
        }
        last = time;
        let i = verified + unchanged;
        match line.event {
            Event::Approved {
                version,
                provider,
                snapshot_sha256,
                plan_sha256: binding,
                records: ids,
            } if !approved
                && provider == data.provider
                && digest == snapshot_sha256
                && ids == records =>
            {
                match (version, binding) {
                    (1, None) => {}
                    (2, Some(pin)) if valid_pin(&pin) => plan_sha256 = Some(pin),
                    _ => return None,
                }
                approved = true;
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
                let failure = |outcome| match outcome {
                    WriteFailure::Rejected => "rejected",
                    WriteFailure::Unknown => "unknown",
                };
                let (step, outcome) = match status {
                    Status::Pending => ("verification", "pending"),
                    Status::NotSent => ("preflight", "not sent"),
                    Status::SourceRemovalNotSent if data.provider != "figma_direct" => {
                        ("source_removal", "source retained")
                    }
                    Status::Unverified => ("verification", "unverified"),
                    Status::PatchFailed(outcome) if data.provider == "figma_direct" => {
                        ("patch", failure(outcome))
                    }
                    Status::DestinationAddFailed(outcome) if data.provider != "figma_direct" => {
                        ("destination_add", failure(outcome))
                    }
                    Status::SourceRemovalFailed(outcome) if data.provider != "figma_direct" => {
                        ("source_removal", failure(outcome))
                    }
                    _ => return None,
                };
                changes[i].status = outcome;
                stopped_step = Some(step);
                state = State::Stopped;
            }
            Event::Completed {
                verified: v,
                already_at_target: a,
            } if !started && i == records.len() && v == verified && a == unchanged => {
                state = State::Completed
            }
            _ => return None,
        }
    }
    approved.then_some(Batch {
        #[cfg(feature = "cli")]
        digest,
        at,
        provider: data.provider,
        changes,
        state,
        stopped_step,
        plan_sha256,
        last,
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
