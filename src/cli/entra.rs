#[cfg(test)]
mod tests;

use std::path::PathBuf;

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::Value;

use super::credential::Credential;
use super::managed::{self, Action, Provider, Status};
use super::{Result, Terminal, parse_date};
use crate::config::Entra;
use crate::entra::{ApplyError, Assignment, Change, Client, Graph, Policy, parse_snapshot};
use crate::figma::{Outcome, Preview};
use crate::{Config, People};

/// Manage an existing Microsoft Entra ID to Figma provisioning integration.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum EntraCommand {
    /// Save an existing short-lived Microsoft Graph access token in the OS credential manager.
    Login {
        /// Instead save the separate Figma SCIM token for seat verification.
        #[arg(long)]
        figma: bool,
    },
    /// Forget the local Graph access token without revoking it.
    Logout {
        /// Instead forget the Figma verification token.
        #[arg(long)]
        figma: bool,
    },
    /// Check provisioning and show the four security group IDs as TOML.
    Groups,
    /// Compare a People CSV with Entra and Figma without changing seats. Figma may bind SCIM accounts.
    Preview {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC date the CSV was exported.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// Also display individual changes, emails, IDs and reasons.
        #[arg(long)]
        show_changes: bool,
        /// Save eligible proposals and evidence to a new private JSON file. Requires
        /// an export from today or yesterday UTC. This is not approval.
        #[arg(long, value_name = "PATH")]
        save_plan: Option<PathBuf>,
    },
    /// Approve Entra membership changes in a terminal and verify the effective Figma seats.
    Apply {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC export date, today or yesterday.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// New private JSON snapshot. A .receipt.jsonl file is saved beside it.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
        /// Require an exact match with this saved preview before interactive selection.
        #[arg(long, value_name = "PATH")]
        plan: Option<PathBuf>,
    },
    /// Recheck a saved selection without resuming a move. GET only; Figma may bind SCIM accounts.
    Verify {
        /// Pre-change JSON snapshot saved by `entra apply`.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
        /// Also show each CSV record number and its current status.
        #[arg(long)]
        show_records: bool,
    },
}

pub(super) fn credential(settings: &Entra, figma: bool) -> Credential {
    let account = format!(
        "directory {} / app {} / Figma tenant {}",
        settings.tenant_id(),
        settings.service_principal_id(),
        settings.figma_tenant_id()
    );
    if figma {
        Credential {
            service: "seatwise.entra-figma-scim",
            account,
            label: "Figma verification SCIM",
            login: "entra login --figma",
        }
    } else {
        Credential {
            service: "seatwise.entra-graph",
            account,
            label: "Microsoft Graph access",
            login: "entra login",
        }
    }
}

pub(super) fn connect(policy: Policy<'_>) -> Result<Client<'_>> {
    policy.groups()?;
    let graph = credential(policy.settings, false).read()?;
    let figma = credential(policy.settings, true).read()?;
    Ok(Client::new(policy, &graph, &figma)?)
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &EntraCommand) -> Result<()> {
    let policy = Policy::new(config)?;
    let settings = policy.settings;
    let connect = || connect(policy);
    match command {
        EntraCommand::Login { figma } => {
            let check = if *figma {
                "Run `seatwise entra preview` with a People CSV to check both connections."
            } else {
                "Run `seatwise entra groups` to check the app. Seatwise won't refresh this token."
            };
            credential(settings, *figma).save(ui, check)
        }
        EntraCommand::Logout { figma } => credential(settings, *figma).forget(ui),
        EntraCommand::Groups => discover(ui, settings).map(drop),
        EntraCommand::Preview {
            csv,
            as_of,
            show_changes,
            save_plan,
        } => {
            policy.groups()?;
            managed::run(
                ui,
                config,
                csv,
                *as_of,
                Action::Preview {
                    show_changes: *show_changes,
                    save_plan: save_plan.as_deref(),
                },
                connect,
            )
        }
        EntraCommand::Apply {
            csv,
            as_of,
            snapshot,
            plan,
        } => {
            policy.check_apply(*as_of)?;
            managed::run(
                ui,
                config,
                csv,
                *as_of,
                Action::Apply {
                    snapshot,
                    plan: plan.as_deref(),
                },
                connect,
            )
        }
        EntraCommand::Verify {
            snapshot,
            show_records,
        } => {
            policy.groups()?;
            let records = parse_snapshot(&managed::read_snapshot(snapshot)?, policy)?;
            let results = connect()?.verify(&records)?;
            managed::show_verification(ui, Some("Entra"), &results, *show_records)
        }
    }
}

pub(super) fn discover(ui: &mut Terminal<'_>, settings: &Entra) -> Result<Value> {
    let graph = Graph::new(settings, &credential(settings, false).read()?)?;
    show_groups(ui, &graph)
}

fn show_groups(ui: &mut Terminal<'_>, graph: &Graph<'_>) -> Result<Value> {
    let mapping = graph.discover()?;
    let settings = graph.settings;
    writeln!(
        ui.out,
        "# Review the Entra groups for directory {} / app {}",
        settings.tenant_id(),
        settings.service_principal_id()
    )?;
    writeln!(ui.out, "[entra.groups]")?;
    let mut ids = serde_json::Map::new();
    for grant in &mapping.grants {
        let seat = grant.seat.as_str().to_ascii_lowercase();
        writeln!(
            ui.out,
            "{seat} = \"{}\"  # app role {}",
            grant.group_id, grant.role_id
        )?;
        ids.insert(seat, Value::from(grant.group_id.as_str()));
    }
    if settings
        .groups()
        .is_some_and(|groups| !mapping.matches(groups))
    {
        return Err(
            "the live mapping differs from [entra.groups]; review it before making changes".into(),
        );
    }
    Ok(Value::Object(ids))
}

impl Provider for Client<'_> {
    type Assignment = Assignment;
    type ApplyError = ApplyError;
    const NAME: &'static str = "Microsoft Entra ID";
    const CONFIRM: &'static str = "Confirm these identities and the app's Figma tenant, assigned-only provisioning, and that Entra alone controls these seats. The four groups must be dedicated to this app with no external management or other access effects.";

    fn context(&self) -> String {
        let settings = self.policy.settings;
        format!(
            "Entra directory {} / app {}  |  Figma tenant {}",
            settings.tenant_id(),
            settings.service_principal_id(),
            settings.figma_tenant_id()
        )
    }

    fn limit(&self) -> usize {
        self.policy.limit()
    }

    fn check_apply(&self, as_of: Date) -> std::result::Result<(), &'static str> {
        self.policy.check_apply(as_of)
    }

    fn reconcile(&self, people: &People, as_of: Date) -> Result<(Preview<Assignment>, usize)> {
        Ok(self.preview(people, as_of)?)
    }

    fn describe(&self, assignment: &Assignment) -> Option<String> {
        Some(format!(
            "Entra ID {}  |  Add group {} (role {}), verify, then remove group {} (role {})",
            assignment.user_id,
            assignment.destination.group_id,
            assignment.destination.role_id,
            assignment.source.group_id,
            assignment.source.role_id
        ))
    }

    fn snapshot(&self, batch: &[&Change]) -> Value {
        self.snapshot_data(batch)
    }

    fn submit(&self, candidate: &Change, as_of: Date) -> std::result::Result<Outcome, ApplyError> {
        self.apply_one(candidate, as_of)
    }

    fn failure(error: &ApplyError) -> Status {
        match error {
            ApplyError::Preflight(_) => Status::NotSent,
            ApplyError::Add { outcome, .. } => Status::DestinationAddFailed(*outcome),
            ApplyError::Retained(_) => Status::SourceRemovalNotSent,
            ApplyError::Remove { outcome, .. } => Status::SourceRemovalFailed(*outcome),
            ApplyError::Unverified(_) => Status::Unverified,
            ApplyError::Pending => Status::Pending,
        }
    }
}
