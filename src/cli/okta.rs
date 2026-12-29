#[cfg(test)]
mod tests;

use std::path::PathBuf;

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::{Value, json};

use super::credential::Credential;
use super::managed::{self, Action, Provider};
use super::{Result, Terminal, parse_date};
use crate::config::{Okta, OktaAuth};
use crate::figma::{Outcome, Preview};
use crate::okta::{Api, Assignment, Change, Client, Policy};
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
    },
    /// Approve Okta membership changes in a terminal and verify the effective Figma seats.
    Apply {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC export date, today or yesterday.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// New private JSON file for the selected users' pre-change seats and groups.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
    },
}

fn credential(settings: &Okta, figma: bool) -> Credential {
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

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &OktaCommand) -> Result<()> {
    let policy = Policy::new(config)?;
    let settings = policy.settings;
    let connect = || -> Result<Client<'_>> {
        let okta = credential(settings, false).read()?;
        let figma = credential(settings, true).read()?;
        Ok(Client::new(policy, &okta, &figma)?)
    };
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
        OktaCommand::Groups => {
            let api = Api::new(settings, &credential(settings, false).read()?)?;
            show_groups(ui, settings, &api)
        }
        OktaCommand::Preview {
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
        OktaCommand::Apply {
            csv,
            as_of,
            snapshot,
        } => {
            policy.check_apply(*as_of)?;
            managed::run(ui, csv, *as_of, Action::Apply { snapshot }, connect)
        }
    }
}

fn show_groups(ui: &mut Terminal<'_>, settings: &Okta, api: &Api<'_>) -> Result<()> {
    let groups = api.discover()?;
    writeln!(
        ui.out,
        "# Review the dedicated assignment groups for {} / app {}",
        settings.domain(),
        settings.app_id()
    )?;
    writeln!(ui.out, "[okta.groups]")?;
    for group in &groups {
        writeln!(
            ui.out,
            "{} = \"{}\"  # priority {}",
            group.seat.as_str().to_ascii_lowercase(),
            group.id,
            group.priority
        )?;
    }
    if settings
        .groups()
        .is_some_and(|configured| groups.iter().any(|row| configured.id(row.seat) != row.id))
    {
        return Err(
            "the live mapping differs from [okta.groups]; review it before making changes".into(),
        );
    }
    Ok(())
}

impl Provider for Client<'_> {
    type Assignment = Assignment;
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
        let settings = self.policy.settings;
        let changes: Vec<_> = batch.iter().map(|c| {
            json!({
                "record": c.record, "figma_user_id": c.user_id(), "okta_user_id": c.assignment.user_id,
                "previous_seat": c.change.current(), "target_seat": c.change.target(),
                "previous_group_id": c.assignment.source, "target_group_id": c.assignment.destination,
            })
        }).collect();
        json!({
            "provider": "okta", "domain": settings.domain(), "app_id": settings.app_id(),
            "figma_tenant_id": settings.figma_tenant_id(), "changes": changes,
        })
    }

    fn submit(&self, candidate: &Change, as_of: Date) -> Result<Outcome> {
        Ok(self.apply_one(candidate, as_of)?)
    }
}
