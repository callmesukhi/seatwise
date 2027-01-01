//! Compare the intended batch with separate Figma evidence, not provider replies.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ReviewedBatch, decode, hex_digest};
use crate::people::Role;
use crate::{Config, Seat, UserEmail, read_people};

/// Exact historical files from a trusted collector. The manifest binds the
/// receipt, tenant, capture instant, independent counts and additional CSVs.
pub struct Observations<'a> {
    /// Private `observations.json` v1, not the execution log.
    pub manifest: &'a [u8],
    /// SHA-256 retained independently when the observations were archived.
    pub manifest_sha256: &'a str,
    /// Original People CSV whose digest is in the review plan.
    pub before: &'a [u8],
    /// Complete verified directory for the original export day.
    pub before_directory: &'a [u8],
    /// Complete People CSV collected after the final recorded event.
    pub after: &'a [u8],
    /// Complete verified directory for the observation day.
    pub after_directory: &'a [u8],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    figma_tenant_id: String,
    receipt_sha256: String,
    observed_at: String,
    before_count: usize,
    after_count: usize,
    before_directory_sha256: String,
    after_sha256: String,
    after_directory_sha256: String,
}

/// Outcomes for original Figma identities, independent of recorded write status.
#[derive(Debug, Default, Serialize)]
pub struct Continuity {
    /// Same verified ID, email, join day, role and provisioning status, with the expected seat.
    pub matched: usize,
    /// Same ID, but a conflicting identity, role, provisioning status or seat.
    pub differs: usize,
    /// No observation for the original immutable ID.
    pub missing: usize,
}

/// Whole-roster observations, not evidence of who made a change or of sign-in.
#[derive(Debug, Serialize)]
pub struct ObservationSummary {
    /// UTC day of the independent observation.
    pub observed_date: String,
    /// Original selected users, compared to their approved targets.
    pub selected: Continuity,
    /// Everyone else, including protected people, compared to their original seats.
    pub unselected: Continuity,
    /// Previously unseen immutable IDs, including replacements.
    pub added: usize,
}

impl ObservationSummary {
    /// Any mismatch requires investigation. Always check the receipt state separately.
    pub fn needs_review(&self) -> bool {
        self.added != 0
            || [&self.selected, &self.unselected]
                .iter()
                .any(|group| group.differs != 0 || group.missing != 0)
    }
}

struct Member {
    record: usize,
    email: UserEmail,
    joined: Date,
    role: Role,
    provisioned: bool,
    seat: Seat,
}

fn roster(
    csv: &[u8],
    directory: &[u8],
    date: Date,
    expected: usize,
) -> Result<BTreeMap<String, Member>, &'static str> {
    let people = read_people(csv).map_err(|_| "invalid People evidence")?;
    let directory = Config::default()
        .with_directory(directory)
        .map_err(|_| "invalid directory evidence")?
        .directory;
    if !people.quarantined().is_empty()
        || people.rows().len() != expected
        || directory.len() != expected
    {
        return Err(
            "expected complete People and directory exports matching the independent count",
        );
    }
    let mut roster = BTreeMap::new();
    for row in people.rows() {
        let id = directory
            .verified_id(&row.email, date)
            .ok_or("expected a verified Figma ID on the exact export day for every person")?;
        roster.insert(
            id.to_owned(),
            Member {
                record: row.record,
                email: row.email.clone(),
                joined: row
                    .date_added
                    .filter(|day| *day <= date)
                    .ok_or("missing, invalid or future organization join day in People evidence")?,
                role: row
                    .role
                    .ok_or("unknown organization role in People evidence")?,
                provisioned: row
                    .scim_provisioned
                    .ok_or("unknown provisioning status in People evidence")?,
                seat: row.seat,
            },
        );
    }
    Ok(roster)
}

impl ReviewedBatch {
    /// Compare both entire rosters with a pinned, post-batch observation. Supply
    /// the current instant. Never infer execution from a matching target: even a
    /// stopped or interrupted batch can have matching observations.
    pub fn compare(
        &self,
        files: Observations<'_>,
        now: Timestamp,
    ) -> Result<ObservationSummary, &'static str> {
        if files.manifest.len() > 1024 * 1024
            || !hex_digest(Sha256::digest(files.manifest))
                .eq_ignore_ascii_case(files.manifest_sha256)
        {
            return Err("expected the pinned observation manifest up to 1 MiB");
        }
        let data: Manifest = decode(files.manifest).ok_or("invalid observation manifest")?;
        if data.version != 1
            || data.figma_tenant_id != self.review.tenant
            || data.receipt_sha256 != self.receipt_sha256
        {
            return Err("observations must reference the same Figma tenant and execution receipt");
        }
        let observed: Timestamp = data
            .observed_at
            .parse()
            .map_err(|_| "invalid observation instant")?;
        if observed.to_string() != data.observed_at || observed <= self.batch.last || observed > now
        {
            return Err(
                "expected a canonical UTC observation after the last receipt event and not in the future",
            );
        }
        for (bytes, pin) in [
            (files.before, &self.review.csv_sha256),
            (files.before_directory, &data.before_directory_sha256),
            (files.after, &data.after_sha256),
            (files.after_directory, &data.after_directory_sha256),
        ] {
            if bytes.len() > 64 * 1024 * 1024 || hex_digest(Sha256::digest(bytes)) != *pin {
                return Err(
                    "expected each original People and directory CSV up to 64 MiB with its matching SHA-256",
                );
            }
        }
        let before = roster(
            files.before,
            files.before_directory,
            self.review.export_date,
            data.before_count,
        )?;
        for (id, proposal) in &self.review.proposals {
            if !before.get(id).is_some_and(|person| {
                person.record == proposal.record
                    && person.seat == proposal.from
                    && person.role == Role::Member
                    && person.provisioned
            }) {
                return Err(
                    "original People and directory evidence do not corroborate the full preview",
                );
            }
        }
        let observed_date = TimeZone::UTC.to_datetime(observed).date();
        let mut after = roster(
            files.after,
            files.after_directory,
            observed_date,
            data.after_count,
        )?;
        let targets: BTreeMap<_, _> = self
            .batch
            .changes
            .iter()
            .map(|c| (c.record, c.to))
            .collect();
        let mut selected = Continuity::default();
        let mut unselected = Continuity::default();
        for (id, original) in before {
            // Record numbers locate targets only in the pinned original export.
            // A later People export can be reordered and has no immutable IDs.
            let (group, seat) = match targets.get(&original.record) {
                Some(target) => (&mut selected, *target),
                None => (&mut unselected, original.seat),
            };
            match after.remove(&id) {
                None => group.missing += 1,
                Some(row)
                    if row.email == original.email
                        && row.joined == original.joined
                        && row.role == original.role
                        && row.provisioned == original.provisioned
                        && row.seat == seat =>
                {
                    group.matched += 1
                }
                Some(_) => group.differs += 1,
            }
        }
        Ok(ObservationSummary {
            observed_date: observed_date.to_string(),
            selected,
            unselected,
            added: after.len(),
        })
    }
}
