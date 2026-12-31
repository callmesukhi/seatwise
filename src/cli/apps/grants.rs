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
        let source = profile.grants.as_ref();
        let grants = source
            .map(|s| self.parse(s, Some((profile, date)), digest))
            .transpose()?;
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
        index.check(profile.scope(), grants.as_ref())?;
        if let Some(g) = &grants {
            index.record(g);
        }
        Ok(grants)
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
                flat,
                ..
            } => {
                let members = dependency(memberships)?;
                let directory = match group_links {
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
                };
                match flat {
                    Some(path) => directory.with_flat_grants(dependency(path)?.as_slice())?,
                    None => directory,
                }
            }
        })
    }
}

fn other_sources(selected: Option<&Source>) -> Result<BTreeSet<Source>> {
    #[derive(Deserialize)]
    struct Binding {
        grants: Option<Source>,
    }
    let mut sources = BTreeSet::new();
    let mut malformed = false;
    for key in profile_keys(Path::new(ROOT))? {
        let text = fs::read_to_string(path(&key)?)
            .map_err(|_| format!("cannot read grant settings for profile {key}"))?;
        let binding = match toml::from_str::<Binding>(&text) {
            Ok(binding) => binding,
            // A filtered, declaration-only audit does not require unrelated
            // profiles to load. A malformed grant in valid TOML is still fatal.
            Err(_) if selected.is_none() && toml::from_str::<toml::Table>(&text).is_err() => {
                malformed = true;
                continue;
            }
            Err(_) => return Err(format!("invalid grant settings for profile {key}").into()),
        };
        if let Some(source) = binding.grants.filter(|s| Some(s) != selected) {
            sources.insert(source);
        }
    }
    if malformed {
        if !sources.is_empty() {
            return Err("invalid profile TOML; cannot establish grant coverage".into());
        }
        eprintln!("seatwise: invalid unselected profile TOML; ownership is declaration-only");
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
