//! Additional directories never enter the write-capable approval path.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use clap::Subcommand;
use jiff::civil::Date;

use super::credential::Credential;
use super::{Result, Terminal, activity, load_audit_people, managed, open_csv, parse_date, review};
use crate::config::{Connection, ProviderKind};
use crate::figma::{Block, Inventory, Reader};
use crate::people::Role;
use crate::provider::{Api, Comparison, Local, Mapping, Source};
use crate::report::Report;
use crate::{Config, FigmaPlan, ManagementMode, People};

/// Additional directory operations. These never change group membership.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum ProviderCommand {
    /// Save this directory's read credential in the OS credential manager.
    Login {
        /// Save a separate Figma SCIM credential instead.
        #[arg(long)]
        figma: bool,
    },
    /// Forget the local directory credential.
    Logout {
        /// Forget the Figma SCIM credential instead.
        #[arg(long)]
        figma: bool,
    },
    /// Resolve configured immutable group or role IDs and show their names and controls.
    Groups {
        /// Required only for custom: a private SDK inventory.
        #[arg(long)]
        inventory: Option<PathBuf>,
    },
    /// Compare People, Figma SCIM and this directory. Figma GETs can bind accounts.
    Preview {
        /// Figma People export.
        csv: PathBuf,
        /// UTC export date.
        #[arg(long, value_parser = parse_date, value_name = "YYYY-MM-DD")]
        as_of: Date,
        /// Required only for custom: a private SDK inventory.
        #[arg(long)]
        inventory: Option<PathBuf>,
        /// Also show record numbers, individual proposals and their evidence.
        #[arg(long)]
        show_changes: bool,
    },
}

fn settings(config: &Config, kind: ProviderKind) -> Result<&Connection> {
    if !matches!(
        config.mode(),
        ManagementMode::IdentityProvider | ManagementMode::Hybrid
    ) || config.figma_plan() != Some(FigmaPlan::Enterprise)
    {
        return Err(
            "directory commands require identity_provider or hybrid mode and commercial Enterprise"
                .into(),
        );
    }
    config.providers().get(&kind).ok_or_else(|| {
        format!(
            "configure [providers.{}] with four group or role IDs",
            kind.as_str()
        )
        .into()
    })
}

pub(super) fn credential(
    kind: ProviderKind,
    settings: &Connection,
    figma: bool,
) -> Result<Credential> {
    let scope = settings.endpoint(kind).unwrap_or_else(|| "local".into());
    let account = format!(
        "{} / {} / {} / Figma {}",
        kind.as_str(),
        scope,
        settings.directory_id(),
        settings.figma_tenant_id()
    );
    if figma {
        Ok(Credential {
            service: "seatwise.provider-figma-scim",
            account,
            label: "Figma verification SCIM",
            login: "provider <NAME> login --figma",
        })
    } else if kind == ProviderKind::Custom {
        Err("custom uses a local --inventory; use --figma for the separate SCIM credential".into())
    } else {
        Ok(Credential {
            service: "seatwise.provider",
            account,
            label: if kind == ProviderKind::JumpCloud {
                "JumpCloud API"
            } else {
                "Directory bearer"
            },
            login: "provider <NAME> login",
        })
    }
}

fn source<'a>(
    kind: ProviderKind,
    settings: &'a Connection,
    inventory: Option<&Path>,
    date: Option<Date>,
) -> Result<Box<dyn Source + 'a>> {
    match (kind, inventory) {
        (ProviderKind::Custom, Some(path)) => {
            let data = managed::read_artifact(path, "custom inventory", 16)?;
            Ok(Box::new(Local::parse(&data, settings, date)?))
        }
        (ProviderKind::Custom, None) => {
            Err("custom requires --inventory with a fresh SDK export".into())
        }
        (_, Some(_)) => Err("--inventory is only for the custom provider".into()),
        (_, None) => {
            let token = credential(kind, settings, false)?.read()?;
            Ok(Box::new(Api::new(kind, settings, &token)?))
        }
    }
}

pub(super) fn run(
    ui: &mut Terminal<'_>,
    config: &Config,
    kind: ProviderKind,
    command: &ProviderCommand,
) -> Result<()> {
    let settings = settings(config, kind)?;
    match command {
        ProviderCommand::Login { figma } => credential(kind, settings, *figma)?
            .save(ui, "Use the provider preview to compare assignments."),
        ProviderCommand::Logout { figma } => credential(kind, settings, *figma)?.forget(ui),
        ProviderCommand::Groups { inventory } => {
            let source = source(kind, settings, inventory.as_deref(), None)?;
            let mapping = Mapping::inspect(&*source, settings.groups())?;
            writeln!(ui.out, "[providers.{}.groups]", kind.as_str())?;
            for (seat, group) in mapping.groups() {
                writeln!(
                    ui.out,
                    "{} = \"{}\"  # {} ({:?})",
                    seat.as_str().to_ascii_lowercase(),
                    group.id,
                    group.name.escape_debug(),
                    group.control
                )?;
            }
            writeln!(
                ui.out,
                "Names for review only. These IDs do not prove Figma seat control."
            )?;
            Ok(())
        }
        ProviderCommand::Preview {
            csv,
            as_of,
            inventory,
            show_changes,
        } => {
            activity::check_date(config, *as_of)?;
            let people = load_audit_people(csv, open_csv(csv)?)?;
            let report = Report::audit(&people, config, *as_of, false);
            let checks = reconcile(config, kind, &people, *as_of, inventory.as_deref())?;
            checks.show(ui, &report, *show_changes)?;
            review::summary(ui, &report.summary)?;
            Ok(())
        }
    }
}

pub(super) fn reconcile(
    config: &Config,
    kind: ProviderKind,
    people: &People,
    as_of: Date,
    inventory: Option<&Path>,
) -> Result<Checks> {
    let settings = settings(config, kind)?;
    let source = source(kind, settings, inventory, Some(as_of))?;
    let mapping = Mapping::inspect(&*source, settings.groups())?;
    let token = credential(kind, settings, true)?.read()?;
    let live = Reader::new(settings.figma_tenant_id(), &token)?
        .with_directory(&config.directory)
        .inventory()?;
    compare(config, kind, people, &live, &mapping)
}

pub(super) struct Checks(BTreeMap<usize, std::result::Result<Comparison, Block>>);

fn compare<S: Source + ?Sized>(
    config: &Config,
    kind: ProviderKind,
    people: &People,
    live: &Inventory,
    mapping: &Mapping<'_, S>,
) -> Result<Checks> {
    let mut ids = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for account in live.values() {
        if config.routes_to(kind.as_str(), &account.id) {
            if let Some(id) = account.external_id.as_deref() {
                if !ids.insert(id) {
                    duplicates.insert(id);
                }
            }
        }
    }
    let mut results = BTreeMap::new();
    for person in people.rows() {
        let link = || {
            let account = live.get(&person.email).ok_or(Block::NoMatch)?;
            if !config.routes_to(kind.as_str(), &account.id) {
                return Err(Block::Route);
            }
            if person.role != Some(Role::Member) || person.scim_provisioned != Some(true) {
                return Err(Block::Membership);
            }
            if account.checked_seat()? != person.seat {
                return Err(Block::Stale);
            }
            account
                .external_id
                .as_deref()
                .filter(|id| !duplicates.contains(id))
                .ok_or(Block::Assignment("missing or duplicate SCIM externalId"))
        };
        let check = match link() {
            Ok(id) => Ok(mapping.compare(id, &person.email, person.seat)?),
            Err(reason) => Err(reason),
        };
        results.insert(person.record, check);
    }
    Ok(Checks(results))
}

impl Checks {
    fn labels(&self) -> impl Iterator<Item = (usize, String)> + '_ {
        self.0.iter().map(|(&record, outcome)| {
            let label = match outcome {
                Ok(status) => status.to_string(),
                Err(reason) => reason.to_string(),
            };
            (record, label)
        })
    }

    pub(super) fn review(&self, ui: &mut Terminal<'_>) -> Result<review::Live> {
        self.summary(ui)?;
        Ok(review::Live {
            notes: self.labels().collect(),
            eligible: None,
            approval_enabled: false,
        })
    }

    fn summary(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let mut totals = BTreeMap::new();
        for (_, label) in self.labels() {
            *totals.entry(label).or_insert(0) += 1;
        }
        writeln!(
            ui.out,
            "Directory and Figma comparison  |  {} imported",
            self.0.len()
        )?;
        for (label, n) in totals {
            writeln!(ui.out, "{n:>5}  {label}")?;
        }
        writeln!(
            ui.out,
            "Manual only: seat ownership, priority and continued app access cannot be proven. No automatic changes."
        )?;
        Ok(())
    }

    fn show(&self, ui: &mut Terminal<'_>, report: &Report, details: bool) -> Result<()> {
        self.summary(ui)?;
        if details {
            for (record, rec) in &report.records {
                if let Some(change) = rec.proposed_change() {
                    let status = match self.0[record] {
                        Ok(check) => check.to_string(),
                        Err(block) => block.to_string(),
                    };
                    writeln!(
                        ui.out,
                        "  Record {record}  {}  |  {status}\n    {}",
                        change.to_string().escape_debug(),
                        rec.reason()
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figma::mock::{inactive, reader, user, users};
    use crate::people::today;
    use serde_json::json;

    #[test]
    fn compare_only_unique_verified_owned_ids_and_default_to_aggregate_output() {
        let config = Config::from_toml_str(
            r#"
                        mode = "hybrid"
                        figma_plan = "enterprise"
                        [ownership]
                        custom = ["42", "43", "44", "45"]
                        [providers.custom]
                        directory_id = "example"
                        figma_tenant_id = "123"
                        groups = { full = "g1", dev = "g2", collab = "g3", view = "g4" }
                    "#,
        )
        .unwrap();
        let kind = ProviderKind::Custom;
        let settings = settings(&config, kind).unwrap();
        let groups: Vec<_> = settings
            .groups()
            .iter()
            .map(|(_, id)| {
                json!({
                    "id": id, "name": "Designers", "control": "static"
                })
            })
            .collect();
        let emails = [
            "a@example.com",
            "b@example.com",
            "c@example.com",
            "d@example.com",
            "e@example.com",
        ];
        let people = inactive(&emails);
        let mut accounts: Vec<_> = emails
            .iter()
            .enumerate()
            .map(|(i, email)| {
                let mut record = user(&(42 + i).to_string(), email, "Full");
                record["externalId"] = json!(if i == 0 { "u1" } else { "u2" });
                record
            })
            .collect();
        accounts[3]["emails"]["verified"] = json!(false);
        let (reader, _) = reader("123", [users(&accounts)]);
        let data = json!({
            "version":1, "directory_id":"example", "figma_tenant_id":"123",
            "as_of":today().to_string(), "groups":groups, "users":[
                {"id":"u1","email":emails[0],"email_verified":true,"active":true,
                 "memberships":[{"group_id":"g1","origin":"direct"}]}
            ]
        });
        let source = Local::parse(data.to_string().as_bytes(), settings, Some(today())).unwrap();
        let mapping = Mapping::inspect(&source, settings.groups()).unwrap();
        let checks = compare(
            &config,
            kind,
            &people,
            &reader.inventory().unwrap(),
            &mapping,
        )
        .unwrap();
        assert_eq!(checks.0[&2], Ok(Comparison::Direct));
        assert!(matches!(checks.0[&3], Err(Block::Assignment(_))));
        assert_eq!(checks.0[&5], Err(Block::Email));
        assert_eq!(checks.0[&6], Err(Block::Route));
        let report = Report::audit(&people, &config, today(), false);
        let mut output = Vec::new();
        checks
            .show(
                &mut Terminal {
                    input: None,
                    out: &mut output,
                    color: false,
                },
                &report,
                false,
            )
            .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Manual only") && !text.contains('@') && !text.contains("Record"));
    }
}
