//! Compare the selected directory evidence with the other local grant sources,
//! without opening their inventories, impact checks or credentials.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{Profile, ROOT, Result, Terminal, parse_date, path, profile_keys};
use crate::apps::evidence::Owner;
use crate::apps::grants::{
    Authorities, FlatSource, GrantRecord, Grants, OwnershipRecords, Source, schema,
};

impl FlatSource {
    fn key(&self) -> &'static str {
        match self {
            Self::Legacy(_) => schema::FLAT.key,
            Self::Bound { .. } => schema::BOUND_FLAT.key,
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Legacy(path) | Self::Bound { bound: path } => path,
        }
    }
}

pub(super) fn inputs(profile: &Profile) -> serde_json::Value {
    let mut files = Vec::new();
    match &profile.grants {
        None => {}
        Some(Source::Flat(flat)) => files.push(flat.key()),
        Some(Source::Directory {
            group_links, flat, ..
        }) => {
            files.extend([schema::ASSIGNMENTS.key, schema::MEMBERSHIPS.key]);
            if group_links.is_some() {
                files.push(schema::GROUP_LINKS.key);
            }
            if let Some(flat) = flat {
                files.push(flat.key());
            }
        }
    }
    if profile.access_checks.is_some() {
        files.push(schema::ACCESS_CHECKS.key);
    }
    json!({"format":schema::FORMAT, "files":files})
}

pub(super) fn formats(ui: &mut Terminal<'_>, json: bool) -> Result<()> {
    if json {
        let routes: BTreeMap<_, _> = schema::DIRECTORY_OWNERS
            .iter()
            .copied()
            .chain([Owner::Direct, Owner::DirectScim, Owner::Middleware])
            .map(|owner| (owner, schema::flat_routes(owner)))
            .collect();
        let report = json!({
            "kind":"assignment_inputs", "version":1, "format":schema::FORMAT,
            "files":schema::FILES, "directory_owners":schema::DIRECTORY_OWNERS,
            "directory_kinds":schema::DIRECTORY_KINDS,
            "flat_routes":routes, "indirect":schema::INDIRECT,
        });
        writeln!(ui.out, "{report}")?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "{} | Offline assignment evidence, not vendor exports or approvals.",
        schema::FORMAT
    )?;
    for file in schema::FILES {
        writeln!(ui.out, "  {}: {}", file.key, file.columns.join(","))?;
    }
    writeln!(
        ui.out,
        "Use bound-flat with --bound-grants for application account and user ID checks, or flat for email matching.\nPair assignments with memberships. Add group-links for nested groups.\nCombine formats only for separate authorities on the same UTC date.\nKeep all application dependencies. Access checks require independent evidence.\nFor verification, collect observations from the application after manual work.\nExample: seatwise app grant-formats --template bound-flat --out grants.csv"
    )?;
    Ok(())
}

pub(super) fn template(ui: &mut Terminal<'_>, key: &str, out: &Path) -> Result<()> {
    let input = schema::FILES
        .iter()
        .find(|f| f.key == key)
        .ok_or("unknown assignment file; see `seatwise app grant-formats`")?;
    super::write_csv_header(out, "assignment evidence", input.columns.iter().copied())?;
    writeln!(
        ui.out,
        "Blank {key} header saved. Fill from independent evidence."
    )?;
    Ok(())
}

pub(super) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
    formats(ui, false)?;
    let key = ui.prompt("Assignment file key (Enter to cancel):")?;
    if !key.is_empty() {
        let out = ui.prompt("New private .csv path (Enter to cancel):")?;
        if !out.is_empty() {
            template(ui, &key, Path::new(&out))?;
        }
    }
    Ok(())
}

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
            Source::Flat(flat) => flat.path(),
            Source::Directory { assignments, .. } => assignments,
        })?;
        let (app, workspace, date) = match selected {
            Some((p, date)) => (p.application.as_str(), p.workspace.as_str(), date),
            // Empty scope selects no people. Other directories may have different dates.
            None => ("", "", export_date(&assignments)?),
        };
        let assignments = assignments.as_slice();
        Ok(match source {
            Source::Flat(FlatSource::Legacy(_)) => Grants::read(assignments, app, workspace, date)?,
            Source::Flat(FlatSource::Bound { .. }) => {
                Grants::read_bound(assignments, app, workspace, date)?
            }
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
                    Some(FlatSource::Legacy(path)) => {
                        directory.with_flat_grants(dependency(path)?.as_slice())?
                    }
                    Some(FlatSource::Bound { bound }) => {
                        directory.with_bound_flat_grants(dependency(bound)?.as_slice())?
                    }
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
