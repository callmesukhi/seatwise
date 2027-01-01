//! A plan is a comparison against a new live preview, never a source of changes.

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use jiff::civil::Date;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Action, Preview, Provider, Result, check_new_json, hex_digest, read_artifact,
    write_private_file,
};
use crate::cli::{load_audit_people, open_csv};
use crate::people::{fresh_export, today};
use crate::receipts::{PLAN_MIB as MAX_MIB, policy_hash};
use crate::seat_requirements::MAPPING_VERSION;
use crate::{Config, People};

// Hash exactly the bytes consumed by the importer, including quarantined rows.
struct Csv {
    file: File,
    digest: Sha256,
}

impl Read for Csv {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.digest.update(&buf[..n]);
        Ok(n)
    }
}

enum Mode<'a> {
    Save(&'a Path),
    Compare(Vec<u8>),
}

pub(super) struct Plan<'a> {
    inputs: Value,
    mode: Mode<'a>,
}

// Only a byte-for-byte comparison with the full live preview creates this
// binding. Never reopen the path after the operator has narrowed the selection.
pub(in crate::cli) struct Matched(String);

impl Matched {
    pub(super) fn sha256(&self) -> &str {
        &self.0
    }
}

pub(super) fn prepare<'a>(
    action: Action<'a>,
    config: &Config,
    csv: &Path,
    as_of: Date,
) -> Result<(People, Option<Plan<'a>>)> {
    let mode = match action {
        Action::Preview {
            save_plan: Some(path),
            ..
        } => {
            check_new_json(path, "save-plan")?;
            Mode::Save(path)
        }
        Action::Apply {
            plan: Some(path), ..
        } => Mode::Compare(read_artifact(path, "review plan", MAX_MIB)?),
        _ => return Ok((load_audit_people(csv, open_csv(csv)?)?, None)),
    };
    if !fresh_export(as_of, today()) {
        return Err("review plans require an export from today or yesterday (UTC)".into());
    }
    let mut reader = Csv {
        file: open_csv(csv)?,
        digest: Sha256::new(),
    };
    let people = load_audit_people(csv, &mut reader)?;
    let inputs = json!({
        "export_date": as_of.to_string(),
        "mapping_version": MAPPING_VERSION,
        "csv_sha256": hex_digest(reader.digest.finalize()),
        "policy_sha256": policy_hash(config)?,
    });
    if let Mode::Compare(bytes) = &mode {
        let saved: Value = serde_json::from_slice(bytes).map_err(|_| "invalid review plan")?;
        if saved["version"] != 1 || !saved["preview"]["changes"].is_array() {
            return Err("invalid review plan; use the original JSON from preview".into());
        }
        if saved["inputs"] != inputs {
            return Err("review plan does not match the CSV, export date, mapping or policy. Preview again.".into());
        }
    }
    Ok((people, Some(Plan { inputs, mode })))
}

impl Plan<'_> {
    pub(super) fn check_or_save<P: Provider>(
        self,
        client: &P,
        preview: &Preview<P::Assignment>,
    ) -> Result<Option<Matched>> {
        let eligible: Vec<_> = preview.eligible.iter().collect();
        let mut data = client.snapshot(&eligible);
        for (index, candidate) in eligible.iter().enumerate() {
            let row = &mut data["changes"][index];
            row["reason"] = json!(candidate.reason.as_str());
            row["confidence"] = json!(format!("{:?}", candidate.confidence));
        }
        let mut document = json!({
            "version": 1, "inputs": self.inputs, "preview": data,
        });
        document.sort_all_objects();
        let expected = serde_json::to_vec_pretty(&document)?;
        if expected.len() as u64 > MAX_MIB * 1024 * 1024 {
            return Err(format!("review plan exceeds {MAX_MIB} MiB").into());
        }
        match self.mode {
            Mode::Save(path) => write_private_file(path, "review plan", |mut file| {
                file.write_all(&expected)?;
                file.sync_all()?;
                Ok(None)
            }),
            // Compare original bytes too: parsing JSON can hide duplicate keys.
            Mode::Compare(saved) if saved == expected => {
                Ok(Some(Matched(hex_digest(Sha256::digest(saved)))))
            }
            Mode::Compare(_) => Err(
                "review plan changed or no longer matches live proposals. Preview again.".into(),
            ),
        }
    }
}
