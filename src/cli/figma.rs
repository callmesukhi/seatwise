#[cfg(test)]
mod tests;

use std::path::PathBuf;

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::{Value, json};

use super::credential::Credential;
use super::managed::{self, Action, Provider};
use super::{Result, Terminal, parse_date};
use crate::figma::{Candidate, Client, Direct, Inventory, Outcome, Preview, today};
use crate::{Config, People, Seat};

/// Explicit Figma Direct operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum FigmaCommand {
    /// Save or replace this tenant's SCIM token in the OS credential manager.
    Login,
    /// Forget the locally stored token. Does not revoke it at Figma.
    Logout,
    /// Fetch live SCIM seat counts. Figma may bind accounts to its SCIM table.
    Inventory {
        /// Also display Figma IDs, emails and seats.
        #[arg(long)]
        show_users: bool,
    },
    /// Compare a People CSV with live SCIM inventory. Never sends a seat change.
    Preview {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC date the CSV was exported.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// Also display individual changes, emails and reasons.
        #[arg(long)]
        show_changes: bool,
    },
    /// Select, explicitly approve and verify seat changes in a terminal.
    Apply {
        /// Figma People CSV.
        csv: PathBuf,
        /// UTC export date, today or yesterday.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Date,
        /// New private JSON file for the selected users' pre-change seats.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
    },
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &FigmaCommand) -> Result<()> {
    let direct = Direct::new(config)?;
    let credential = Credential {
        service: "seatwise.figma-scim",
        account: direct.settings.tenant_id().to_owned(),
        label: "Figma Direct SCIM",
        login: "figma login",
    };
    let connect = || -> Result<Client<'_>> { Ok(Client::new(direct, &credential.read()?)?) };
    match command {
        FigmaCommand::Login => {
            credential.save(ui, "Run `seatwise figma inventory` to check access.")
        }
        FigmaCommand::Logout => credential.forget(ui),
        FigmaCommand::Inventory { show_users } => {
            inventory(ui, &connect()?.inventory()?, *show_users)
        }
        FigmaCommand::Preview {
            csv,
            as_of,
            show_changes,
        } => managed::run(
            ui,
            csv,
            *as_of,
            Action::Preview {
                show_changes: *show_changes,
            },
            connect,
        ),
        FigmaCommand::Apply {
            csv,
            as_of,
            snapshot,
        } => {
            direct.check_apply(*as_of, today())?;
            managed::run(ui, csv, *as_of, Action::Apply { snapshot }, connect)
        }
    }
}

fn inventory(ui: &mut Terminal<'_>, live: &Inventory, show_users: bool) -> Result<()> {
    writeln!(ui.out, "Figma SCIM inventory  |  {} users", live.len())?;
    for seat in Seat::ALL.into_iter().rev() {
        let count = live.values().filter(|user| user.seat == Some(seat)).count();
        writeln!(ui.out, "  {count:>5}  {seat}")?;
    }
    let unknown = live.values().filter(|user| user.seat.is_none()).count();
    writeln!(ui.out, "  {unknown:>5}  Unknown or ambiguous seat")?;
    if show_users {
        for (email, account) in live {
            writeln!(
                ui.out,
                "  {}  {}  {}",
                account.id,
                email.as_str().escape_debug(),
                account.seat.map_or("Unknown", Seat::as_str)
            )?;
        }
    }
    Ok(())
}

impl Provider for Client<'_> {
    type Assignment = ();
    const NAME: &'static str = "Figma Direct";
    const CONFIRM: &'static str =
        "Confirm the IDs and emails are correct and no IdP manages these seats.";

    fn context(&self) -> String {
        format!("Figma Direct tenant {}", self.direct.settings.tenant_id())
    }

    fn limit(&self) -> usize {
        self.direct.limit()
    }

    fn check_apply(&self, as_of: Date) -> std::result::Result<(), &'static str> {
        self.direct.check_apply(as_of, today())
    }

    fn reconcile(&self, people: &People, as_of: Date) -> Result<(Preview, usize)> {
        let live = self.inventory()?;
        Ok((self.direct.preview(people, as_of, &live), live.len()))
    }

    fn snapshot(&self, batch: &[&Candidate]) -> Value {
        let changes: Vec<_> = batch
            .iter()
            .map(|c| {
                json!({
                    "record": c.record, "user_id": c.user_id(),
                    "previous_seat": c.change.current(), "target_seat": c.change.target(),
                })
            })
            .collect();
        json!({
            "provider": "figma_direct", "tenant_id": self.direct.settings.tenant_id(),
            "changes": changes,
        })
    }

    fn submit(&self, candidate: &Candidate, as_of: Date) -> Result<Outcome> {
        Ok(self.apply_one(candidate, as_of)?)
    }
}
