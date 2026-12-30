#[cfg(test)]
mod tests;

use std::path::PathBuf;

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::Value;

use super::credential::Credential;
use super::managed::{self, Action, Provider, Status};
use super::{Result, Terminal, parse_date};
use crate::config::{Okta, OktaAuth};
use crate::figma::{Outcome, Preview};
use crate::okta::{Api, ApplyError, Assignment, Change, Client, Policy, parse_snapshot};
use crate::{Config, People};

/// Manage an existing Okta-to-Figma SCIM integration.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum OktaCommand {
    /// Save this app's Okta token in the OS credential manager.
    Login {
        /// Instead save the separate Figma SCIM token for seat verification.
        #[arg(long)]
        figma: bool,
    },
    /// Forget the local Okta token without revoking it.
    Logout {
        /// Instead forget the Figma verification token.
        #[arg(long)]
        figma: bool,
    },
    /// Check the app's assignment groups and show their IDs as TOML.
    Groups,
    /// Compare a People CSV with Okta and Figma without changing seats. Figma may bind SCIM accounts.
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
    /// Approve Okta membership changes in a terminal and verify the effective Figma seats.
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
        /// Pre-change JSON snapshot saved by `okta apply`.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
        /// Also show each CSV record number and its current status.
        #[arg(long)]
        show_records: bool,
    },
}

pub(super) fn credential(settings: &Okta, figma: bool) -> Credential {
    let app = format!("{} / app {}", settings.domain(), settings.app_id());
    if figma {
        return Credential {
            service: "seatwise.okta-figma-scim",
            account: format!("tenant {} via {app}", settings.figma_tenant_id()),
            label: "Figma verification SCIM",
            login: "okta login --figma",
        };
    }
    let (service, label) = match settings.auth() {
        OktaAuth::OAuth => ("seatwise.okta-oauth", "Okta OAuth access"),
        OktaAuth::Ssws => ("seatwise.okta-ssws", "Okta SSWS API"),
    };
    Credential {
        service,
        account: app,
        label,
        login: "okta login",
    }
}

pub(super) fn connect(policy: Policy<'_>) -> Result<Client<'_>> {
    policy.groups()?;
    let okta = credential(policy.settings, false).read()?;
    let figma = credential(policy.settings, true).read()?;
    Ok(Client::new(policy, &okta, &figma)?)
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &OktaCommand) -> Result<()> {
    let policy = Policy::new(config)?;
    let settings = policy.settings;
    let connect = || connect(policy);
    match command {
        OktaCommand::Login { figma } => {
            let check = if *figma {
                "Use `seatwise okta preview` with a People CSV to check both connections."
            } else {
                "Run `seatwise okta groups` to check the app."
            };
            credential(settings, *figma).save(ui, check)
        }
        OktaCommand::Logout { figma } => credential(settings, *figma).forget(ui),
        OktaCommand::Groups => discover(ui, settings).map(drop),
        OktaCommand::Preview {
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
        OktaCommand::Apply {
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
        OktaCommand::Verify {
            snapshot,
            show_records,
        } => {
            policy.groups()?;
            let records = parse_snapshot(&managed::read_snapshot(snapshot)?, policy)?;
            let results = connect()?.verify(&records)?;
            managed::show_verification(ui, Some("Okta"), &results, *show_records)
        }
    }
}

pub(super) fn discover(ui: &mut Terminal<'_>, settings: &Okta) -> Result<Value> {
    let api = Api::new(settings, &credential(settings, false).read()?)?;
    show_groups(ui, settings, &api)
}

fn show_groups(ui: &mut Terminal<'_>, settings: &Okta, api: &Api<'_>) -> Result<Value> {
    let groups = api.discover()?;
    writeln!(
        ui.out,
        "# Review the dedicated assignment groups for {} / app {}",
        settings.domain(),
        settings.app_id()
    )?;
    writeln!(ui.out, "[okta.groups]")?;
    let mut ids = serde_json::Map::new();
    for group in &groups {
        let seat = group.seat.as_str().to_ascii_lowercase();
        writeln!(
            ui.out,
            "{seat} = \"{}\"  # priority {}",
            group.id, group.priority
        )?;
        ids.insert(seat, Value::from(group.id.as_str()));
    }
    if settings
        .groups()
        .is_some_and(|configured| groups.iter().any(|row| configured.id(row.seat) != row.id))
    {
        return Err(
            "the live mapping differs from [okta.groups]; review it before making changes".into(),
        );
    }
    Ok(Value::Object(ids))
}

impl Provider for Client<'_> {
    type Assignment = Assignment;
    type ApplyError = ApplyError;
    const NAME: &'static str = "Okta";
    const CONFIRM: &'static str = "Confirm the identities and Figma tenant, that Okta alone manages these seats, and that the groups are dedicated to this app and not externally managed.";

    fn context(&self) -> String {
        let settings = self.policy.settings;
        format!(
            "Okta {} / app {}  |  Figma tenant {}",
            settings.domain(),
            settings.app_id(),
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
            "Okta ID {}  |  Add group {}, verify, then remove group {}",
            assignment.user_id, assignment.destination, assignment.source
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
