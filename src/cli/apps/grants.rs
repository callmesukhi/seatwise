//! Compare the selected directory evidence with the other local grant sources,
//! without opening their inventories, impact checks or credentials.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Profile, ROOT, Result, Terminal, parse_date, path, profile_keys};
use crate::apps::grants::{Authorities, GrantRecord, Grants, OwnershipRecords, Source};

pub(super) fn show_records(ui: &mut Terminal<'_>, records: &OwnershipRecords) -> Result<()> {
    let location = |source: GrantRecord| match source {
        GrantRecord::Flat { grant } => format!("grant {grant}"),
        GrantRecord::Directory {
            assignment,
            membership,
        } => {
            format!("assignment {assignment}, membership {membership}")
        }
    };
    writeln!(
        ui.out,
        "CSV records (header = 1). First matching source only; check all related rows."
    )?;
    for row in &records.blocked {
        let source = row
            .source
            .map(location)
            .unwrap_or_else(|| "no grant".to_owned());
        writeln!(
            ui.out,
            "  Inventory {} | {source} | {}",
            row.inventory,
            row.reason.reason()
        )?;
    }
    for &source in &records.grant_only {
        writeln!(ui.out, "  Absent from inventory | {}", location(source))?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Exports {
    authorities: Option<Authorities>,
    files: BTreeMap<PathBuf, [u8; 32]>,
}

impl Exports {
    pub(super) fn read(
        &mut self,
        profile: &Profile,
        date: Date,
        digest: Option<&mut Sha256>,
    ) -> Result<Option<Grants>> {
        let Some(source) = &profile.grants else {
            return Ok(None);
        };
        let grants = self.parse(source, Some((profile, date)), digest)?;
        let index = match &mut self.authorities {
            Some(index) => index,
            None => {
                let mut index = Authorities::default();
                for other in other_sources(source)? {
                    index.record(&self.parse(&other, None, None)?);
                }
                self.authorities.insert(index)
            }
        };
        index.check(&grants)?;
        index.record(&grants);
        Ok(Some(grants))
    }

    fn parse(
        &mut self,
        source: &Source,
        selected: Option<(&Profile, Date)>,
        mut digest: Option<&mut Sha256>,
    ) -> Result<Grants> {
        let mut dependency = |path: &Path| {
            let input = fs::read(path).map_err(|_| "cannot read assignment dependency export")?;
            let hash: [u8; 32] = Sha256::digest(&input).into();
            if *self.files.entry(path.to_owned()).or_insert(hash) != hash {
                return Err("assignment dependency export changed during the operation");
            }
            if let Some(digest) = digest.as_mut() {
                digest.update(hash);
            }
            Ok(input)
        };
        let assignments = dependency(match source {
            Source::Flat(path) => path,
            Source::Directory { assignments, .. } => assignments,
        })?;
        let (app, workspace, date) = match selected {
            Some((p, date)) => (p.application.as_str(), p.workspace.as_str(), date),
            // Empty scope selects no people. Other directories may have different dates.
            None => ("", "", export_date(&assignments)?),
        };
        let assignments = assignments.as_slice();
        Ok(match source {
            Source::Flat(_) => Grants::read(assignments, app, workspace, date)?,
            Source::Directory {
                memberships,
                group_links,
                ..
            } => {
                let members = dependency(memberships)?;
                match group_links {
                    None => Grants::from_directory(
                        assignments,
                        members.as_slice(),
                        app,
                        workspace,
                        date,
                    )?,
                    Some(path) => Grants::from_directory_with_links(
                        assignments,
                        members.as_slice(),
                        dependency(path)?.as_slice(),
                        app,
                        workspace,
                        date,
                    )?,
                }
            }
        })
    }
}

fn other_sources(selected: &Source) -> Result<BTreeSet<Source>> {
    #[derive(Deserialize)]
    struct Binding {
        grants: Option<Source>,
    }
    let mut sources = BTreeSet::new();
    for key in profile_keys(Path::new(ROOT))? {
        let text = fs::read_to_string(path(&key)?)
            .map_err(|_| format!("cannot read grant settings for profile {key}"))?;
        let binding: Binding = toml::from_str(&text)
            .map_err(|_| format!("invalid grant settings for profile {key}"))?;
        if let Some(source) = binding.grants.filter(|s| s != selected) {
            sources.insert(source);
        }
    }
    Ok(sources)
}

// The full parser checks every row against this stamp.
fn export_date(input: &[u8]) -> Result<Date> {
    #[derive(Deserialize)]
    struct Stamp {
        as_of: String,
    }
    let first = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input)
        .deserialize::<Stamp>()
        .next()
        .ok_or("empty assignment dependency export")?
        .map_err(|_| "cannot read assignment dependency date")?;
    Ok(parse_date(&first.as_of)?)
}
