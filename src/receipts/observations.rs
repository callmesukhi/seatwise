//! Compare the intended batch with separate Figma evidence, not provider replies.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{IdpSummary, ReviewedBatch, decode, hex_digest};
use crate::people::Role;
use crate::{Config, Seat, UserEmail, read_people};

/// Exact historical files from a trusted collector. The manifest binds the
/// receipt, tenant, capture instant, independent counts and additional CSVs.
#[derive(Clone, Copy)]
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

/// One complete independent Figma export and its corroborating directory.
#[derive(Clone, Copy)]
pub struct Population<'a> {
    /// People CSV, unchanged from collection.
    pub people: &'a [u8],
    /// Verified directory CSV dated on the same UTC day.
    pub directory: &'a [u8],
    /// Population confirmed separately in the admin view, not inferred from the CSV.
    pub count: usize,
}

/// Private evidence to archive alongside the original CSVs. A valid archive
/// can still contain unexpected changes. Check the comparison and batch state.
pub struct CapturedObservations {
    /// Exact bytes for `observations.json`. Contains tenant and file digests.
    pub manifest: Vec<u8>,
    /// Retain this digest separately for a future [`ReviewedBatch::compare`].
    pub manifest_sha256: String,
    /// Minimized results from the same files that were hashed.
    pub summary: ObservationSummary,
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
    /// Expected membership, assignment or policy decision was corroborated.
    pub matched: usize,
    /// Conflicting identity, status, assignment, seat or recommendation.
    pub differs: usize,
    /// No observation or audit result for the original record.
    pub missing: usize,
}

impl Continuity {
    pub(super) fn needs_review(&self) -> bool {
        self.differs != 0 || self.missing != 0
    }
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
    /// Separately pinned upstream evidence for the preview, only when requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idp: Option<IdpSummary>,
}

impl ObservationSummary {
    /// Any mismatch requires investigation. Always check the receipt state separately.
    pub fn needs_review(&self) -> bool {
        self.added != 0
            || self.selected.needs_review()
            || self.unselected.needs_review()
            || self.idp.as_ref().is_some_and(IdpSummary::needs_review)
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

fn roster(input: Population<'_>, date: Date) -> Result<BTreeMap<String, Member>, &'static str> {
    let people = read_people(input.people).map_err(|_| "invalid People evidence")?;
    let directory = Config::default()
        .with_directory(input.directory)
        .map_err(|_| "invalid directory evidence")?
        .directory;
    if !people.quarantined().is_empty()
        || people.rows().len() != input.count
        || directory.len() != input.count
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
        let (joined, role, provisioned) = row.membership(date)?;
        roster.insert(
            id.to_owned(),
            Member {
                record: row.record,
                email: row.email.clone(),
                joined,
                role,
                provisioned,
                seat: row.seat,
            },
        );
    }
    Ok(roster)
}

pub(super) fn csv_pin(bytes: &[u8]) -> Result<String, &'static str> {
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("expected each People and directory CSV to be at most 64 MiB");
    }
    Ok(hex_digest(Sha256::digest(bytes)))
}

impl ReviewedBatch {
    pub(crate) fn compare_observations(
        &self,
        files: Observations<'_>,
        idp: Option<(&[u8], &str)>,
        now: Timestamp,
    ) -> Result<ObservationSummary, &'static str> {
        match idp {
            Some((bytes, pin)) => self.compare_with_idp(files, bytes, pin, now),
            None => self.compare(files, now),
        }
    }

    pub(super) fn observation_time(
        &self,
        observed_at: &str,
        now: Timestamp,
    ) -> Result<Timestamp, &'static str> {
        let observed: Timestamp = observed_at
            .parse()
            .map_err(|_| "invalid observation instant")?;
        if observed.to_string() != observed_at || observed <= self.batch.last || observed > now {
            return Err(
                "expected a canonical UTC observation after the last receipt event and not in the future",
            );
        }
        Ok(observed)
    }

    /// At collection, bind trusted exports to this receipt. Supply the separately
    /// confirmed Figma tenant, actual canonical UTC capture time and current
    /// instant. This records an attestation; it cannot authenticate old files.
    pub fn capture_observations(
        &self,
        before: Population<'_>,
        after: Population<'_>,
        figma_tenant_id: &str,
        observed_at: &str,
        now: Timestamp,
    ) -> Result<CapturedObservations, &'static str> {
        if figma_tenant_id != self.review.tenant {
            return Err("observations must reference the same Figma tenant");
        }
        let data = Manifest {
            version: 1,
            figma_tenant_id: figma_tenant_id.to_owned(),
            receipt_sha256: self.receipt_sha256.clone(),
            observed_at: observed_at.to_owned(),
            before_count: before.count,
            after_count: after.count,
            before_directory_sha256: csv_pin(before.directory)?,
            after_sha256: csv_pin(after.people)?,
            after_directory_sha256: csv_pin(after.directory)?,
        };
        let summary = self.assess(before, after, observed_at, now)?;
        let manifest =
            serde_json::to_vec_pretty(&data).map_err(|_| "cannot encode observations")?;
        Ok(CapturedObservations {
            manifest_sha256: hex_digest(Sha256::digest(&manifest)),
            manifest,
            summary,
        })
    }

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
        for (bytes, pin) in [
            (files.before_directory, &data.before_directory_sha256),
            (files.after, &data.after_sha256),
            (files.after_directory, &data.after_directory_sha256),
        ] {
            if csv_pin(bytes)? != *pin {
                return Err("People or directory CSV differs from the observation manifest");
            }
        }
        self.assess(
            Population {
                people: files.before,
                directory: files.before_directory,
                count: data.before_count,
            },
            Population {
                people: files.after,
                directory: files.after_directory,
                count: data.after_count,
            },
            &data.observed_at,
            now,
        )
    }

    fn assess(
        &self,
        before: Population<'_>,
        after: Population<'_>,
        observed_at: &str,
        now: Timestamp,
    ) -> Result<ObservationSummary, &'static str> {
        let observed = self.observation_time(observed_at, now)?;
        if csv_pin(before.people)? != self.review.csv_sha256 {
            return Err("original People CSV differs from the reviewed plan");
        }
        let before = roster(before, self.review.export_date)?;
        for proposal in &self.review.proposals {
            if !before.get(&proposal.id).is_some_and(|person| {
                person.record == proposal.change.record
                    && person.seat == proposal.change.from
                    && person.role == Role::Member
                    && person.provisioned
            }) {
                return Err(
                    "original People and directory evidence do not corroborate the full preview",
                );
            }
        }
        let observed_date = TimeZone::UTC.to_datetime(observed).date();
        let mut after = roster(after, observed_date)?;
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
            idp: None,
        })
    }
}
