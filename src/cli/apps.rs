use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use jiff::civil::Date;

use super::{Cli, Command, Result, Terminal, load_config, parse_date, setup, write_private_file};
use crate::apps::{self, CATALOG, Profile};

const ROOT: &str = "seatwise.d";

/// Local application management. No implicit network discovery.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AppMenu {
    #[command(subcommand)]
    command: Option<AppCommand>,
}

/// Application catalog and profile operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AppCommand {
    /// Browse supported applications, optionally filtering by product name.
    Catalog {
        /// Search text or product key.
        query: Option<String>,
    },
    /// Create a local profile. Use --config to reference an existing Figma policy.
    Add {
        /// Application catalog key.
        application: String,
        /// Unique lowercase profile key. Defaults to the application key.
        #[arg(long)]
        name: Option<String>,
        /// Non-secret workspace key. Defaults to the profile key.
        #[arg(long)]
        workspace: Option<String>,
        /// Default export. Provide a new file and date together to override it at audit time.
        #[arg(long, requires = "as_of", conflicts_with = "inbox")]
        csv: Option<PathBuf>,
        /// UTC date of the saved export.
        #[arg(long, requires = "csv", value_parser = parse_date)]
        as_of: Option<Date>,
        /// Trusted directory of dated exports.
        #[arg(long)]
        inbox: Option<PathBuf>,
    },
    /// List configured profiles in seatwise.d.
    List,
}

fn path(key: &str) -> Result<PathBuf> {
    if !apps::valid_key(key) {
        return Err(
            "use a lowercase profile key (letters, digits and hyphens, starting with a letter)"
                .into(),
        );
    }
    Ok(Path::new(ROOT).join(format!("{key}.toml")))
}

pub(super) fn load(key: &str) -> Result<Profile> {
    let file = path(key)?;
    let text = fs::read_to_string(file)
        .map_err(|_| format!("cannot read profile {key}; see `seatwise app list`"))?;
    let profile: Profile = toml::from_str(&text)
        .map_err(|_| format!("invalid profile {key}: check TOML, keys and types"))?;
    profile
        .validate()
        .map_err(|error| format!("invalid profile {key}: {error}"))?;
    Ok(profile)
}

fn profiles() -> Result<Vec<(String, Profile)>> {
    let mut entries = Vec::new();
    if Path::new(ROOT).try_exists()? {
        for item in fs::read_dir(ROOT)? {
            let file = item?.path();
            if file.extension().is_some_and(|e| e == "toml") {
                let key = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid profile filename")?;
                entries.push((key.to_owned(), load(key)?));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

type Source<'a> = (Option<&'a Path>, Option<Date>, Option<&'a Path>);

pub(super) fn source<'a>(
    profile: Option<&'a Profile>,
    csv: Option<&'a Path>,
    date: Option<Date>,
    inbox: Option<&'a Path>,
) -> Result<Source<'a>> {
    if let Some(p) = profile {
        if csv.is_none() && date.is_none() && inbox.is_none() {
            return Ok((
                p.csv.as_deref(),
                p.as_of.as_deref().map(parse_date).transpose()?,
                p.inbox.as_deref(),
            ));
        }
        if csv.is_some() != date.is_some() {
            return Err("override the profile with both a CSV and --as-of or with --inbox".into());
        }
    }
    Ok((csv, date, inbox))
}

fn save(ui: &mut Terminal<'_>, key: &str, profile: &Profile) -> Result<()> {
    let app = profile.validate()?;
    let file = path(key)?;
    if let Some(config) = &profile.config {
        load_config(config)?;
    }
    fs::create_dir_all(ROOT)?;
    let text = toml::to_string_pretty(profile)?;
    write_private_file(&file, "profile", |mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Added {} as {key}. Run `seatwise audit --app {key}`.",
        app.name
    )?;
    Ok(())
}

fn catalog(ui: &mut Terminal<'_>, query: &str) -> Result<()> {
    let q = query.to_ascii_lowercase();
    let mut found = false;
    for app in CATALOG
        .iter()
        .filter(|a| a.id.contains(&q) || a.name.to_ascii_lowercase().contains(&q))
    {
        found = true;
        writeln!(
            ui.out,
            "{} ({})\n  {}\n  {}\n  {}",
            app.name, app.id, app.activity, app.actions, app.source
        )?;
    }
    if !found {
        return Err("no matching application".into());
    }
    Ok(())
}

fn list(ui: &mut Terminal<'_>) -> Result<()> {
    let entries = profiles()?;
    if entries.is_empty() {
        writeln!(
            ui.out,
            "No profiles. Run `seatwise app add` with a catalog key."
        )?;
    }
    for (key, profile) in entries {
        if let Some(config) = profile.config {
            let config = load_config(&config)?;
            writeln!(
                ui.out,
                "{key} | {} | {} | {} | {}",
                profile.application,
                profile.workspace,
                config.figma_plan().map_or("unknown", |p| p.as_str()),
                config.mode()
            )?;
        }
    }
    Ok(())
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Path, menu: &AppMenu) -> Result<()> {
    match &menu.command {
        Some(AppCommand::Catalog { query }) => catalog(ui, query.as_deref().unwrap_or_default()),
        Some(AppCommand::List) => list(ui),
        Some(AppCommand::Add {
            application,
            name,
            workspace,
            csv,
            as_of,
            inbox,
        }) => {
            let key = name.as_deref().unwrap_or(application);
            save(
                ui,
                key,
                &Profile {
                    version: 1,
                    application: application.clone(),
                    workspace: workspace.clone().unwrap_or_else(|| key.to_owned()),
                    config: Some(config.to_owned()),
                    csv: csv.clone(),
                    as_of: as_of.map(|d| d.to_string()),
                    inbox: inbox.clone(),
                },
            )
        }
        None if ui.input.is_none() => catalog(ui, ""),
        None => {
            ui.step("Seatwise / Applications")?;
            list(ui)?;
            let choice =
                ui.prompt("Profile key to audit, + to add an application, Enter to quit:")?;
            match choice.as_str() {
                "" => Ok(()),
                "+" => {
                    catalog(ui, "")?;
                    let id = ui.prompt("Application key:")?;
                    apps::find(&id).ok_or("unknown application")?;
                    let key = ui.prompt("Profile key (Enter for application key):")?;
                    let key = if key.is_empty() { &id } else { &key };
                    if path(key)?.try_exists()? {
                        return Err("profile already exists".into());
                    }
                    if !config.try_exists()? {
                        setup::init(ui, config, false)?;
                        if !config.try_exists()? {
                            return Ok(());
                        }
                    }
                    save(
                        ui,
                        key,
                        &Profile {
                            version: 1,
                            application: id.clone(),
                            workspace: key.to_owned(),
                            config: Some(config.to_owned()),
                            csv: None,
                            as_of: None,
                            inbox: None,
                        },
                    )
                }
                _ => {
                    let code = super::execute(
                        &Cli {
                            config: config.to_owned(),
                            directory: None,
                            activity: None,
                            command: Command::Audit {
                                app: Some(choice),
                                csv: None,
                                as_of: None,
                                inbox: None,
                                show: None,
                                export: None,
                                report_details: None,
                                departments: false,
                                scheduled: false,
                            },
                        },
                        ui,
                    )?;
                    if code != ExitCode::SUCCESS {
                        return Err("audit did not complete".into());
                    }
                    Ok(())
                }
            }
        }
    }
}
