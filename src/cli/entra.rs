#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::Value;

use super::credential::Credential;
use super::managed::{self, Action, Provider};
use super::{Result, Terminal, parse_date};
use crate::config::Entra;
use crate::entra::{
    Assignment, Change, Client, Graph, Policy, Record, Verification, parse_snapshot,
};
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
    },
    /// Approve Entra membership changes in a terminal and verify the effective Figma seats.
    Apply {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC export date, today or yesterday.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// New private JSON file for the selected users' seats, groups and roles.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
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

fn credential(settings: &Entra, figma: bool) -> Credential {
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

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &EntraCommand) -> Result<()> {
    let policy = Policy::new(config)?;
    let settings = policy.settings;
    let connect = || -> Result<Client<'_>> {
        let graph = credential(settings, false).read()?;
        let figma = credential(settings, true).read()?;
        Ok(Client::new(policy, &graph, &figma)?)
    };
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
        EntraCommand::Groups => {
            let graph = Graph::new(settings, &credential(settings, false).read()?)?;
            show_groups(ui, &graph)
        }
        EntraCommand::Preview {
            csv,
            as_of,
            show_changes,
        } => {
            policy.groups()?;
            managed::run(
                ui,
                csv,
                *as_of,
                Action::Preview {
                    show_changes: *show_changes,
                },
                connect,
            )
        }
        EntraCommand::Apply {
            csv,
            as_of,
            snapshot,
        } => {
            policy.check_apply(*as_of)?;
            managed::run(ui, csv, *as_of, Action::Apply { snapshot }, connect)
        }
        EntraCommand::Verify {
            snapshot,
            show_records,
        } => {
            policy.groups()?;
            let records = read_snapshot(snapshot, policy)?;
            show_verification(ui, &connect()?, &records, *show_records)
        }
    }
}

fn show_groups(ui: &mut Terminal<'_>, graph: &Graph<'_>) -> Result<()> {
    let mapping = graph.discover()?;
    let settings = graph.settings;
    writeln!(
        ui.out,
        "# Review the Entra groups for directory {} / app {}",
        settings.tenant_id(),
        settings.service_principal_id()
    )?;
    writeln!(ui.out, "[entra.groups]")?;
    for grant in &mapping.grants {
        writeln!(
            ui.out,
            "{} = \"{}\"  # app role {}",
            grant.seat.as_str().to_ascii_lowercase(),
            grant.group_id,
            grant.role_id
        )?;
    }
    if settings
        .groups()
        .is_some_and(|groups| !mapping.matches(groups))
    {
        return Err(
            "the live mapping differs from [entra.groups]; review it before making changes".into(),
        );
    }
    Ok(())
}

fn read_snapshot(path: &Path, policy: Policy<'_>) -> Result<Vec<Record>> {
    const MAX_BYTES: u64 = 1024 * 1024;
    let info = fs::metadata(path).map_err(|_| "cannot open Entra snapshot")?;
    if !info.is_file() || info.len() > MAX_BYTES {
        return Err("expected an Entra snapshot file of at most 1 MiB".into());
    }
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_BYTES as usize {
        return Err("Entra snapshot exceeds 1 MiB".into());
    }
    Ok(parse_snapshot(&data, policy)?)
}

fn show_verification(
    ui: &mut Terminal<'_>,
    client: &Client<'_>,
    records: &[Record],
    show_records: bool,
) -> Result<()> {
    let results = client.verify(records)?;
    writeln!(ui.out, "Entra and Figma  |  Current status, read-only")?;
    for (status, label) in [
        (Verification::Verified, "Verified at target"),
        (Verification::Pending, "Synchronization pending"),
        (
            Verification::AtSource,
            "Still at source (possibly not attempted)",
        ),
        (
            Verification::Overlap,
            "Both memberships present; check both groups",
        ),
        (Verification::Review, "Needs manual review"),
    ] {
        let count = results.iter().filter(|&&v| v == status).count();
        writeln!(ui.out, "{count:>5}  {label}")?;
        if show_records {
            for (row, &outcome) in records.iter().zip(&results) {
                if outcome == status {
                    writeln!(ui.out, "         Record {}", row.record)?;
                }
            }
        }
    }
    if results
        .iter()
        .any(|&outcome| outcome != Verification::Verified)
    {
        return Err(
            "not all targets verified. Review current assignments; no changes sent.".into(),
        );
    }
    Ok(())
}

impl Provider for Client<'_> {
    type Assignment = Assignment;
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

    fn submit(&self, candidate: &Change, as_of: Date) -> Result<Outcome> {
        Ok(self.apply_one(candidate, as_of)?)
    }
}
