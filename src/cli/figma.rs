#[cfg(test)]
mod tests;

use std::path::PathBuf;

use clap::Subcommand;
use jiff::civil::Date;
use serde_json::Value;

use super::credential::Credential;
use super::managed::{self, Action, Provider, Status};
use super::{Result, Terminal, parse_date};
use crate::figma::{
    ApplyError, Candidate, Client, Direct, Inventory, Outcome, Preview, parse_snapshot, today,
};
use crate::http::WriteFailure;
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
        /// Save eligible proposals and evidence to a new private JSON file. Requires
        /// an export from today or yesterday UTC. This is not approval.
        #[arg(long, value_name = "PATH")]
        save_plan: Option<PathBuf>,
    },
    /// Select, explicitly approve and verify seat changes in a terminal.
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
        /// Pre-change JSON snapshot saved by `figma apply`.
        #[arg(long, value_name = "PATH")]
        snapshot: PathBuf,
        /// Also show each CSV record number and its current status.
        #[arg(long)]
        show_records: bool,
    },
}

pub(super) fn credential(direct: Direct<'_>) -> Credential {
    Credential {
        service: "seatwise.figma-scim",
        account: direct.settings.tenant_id().to_owned(),
        label: "Figma Direct SCIM",
        login: "figma login",
    }
}

pub(super) fn connect(direct: Direct<'_>) -> Result<Client<'_>> {
    Ok(Client::new(direct, &credential(direct).read()?)?)
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &FigmaCommand) -> Result<()> {
    let direct = Direct::new(config)?;
    let credential = credential(direct);
    let connect = || connect(direct);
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
            save_plan,
        } => managed::run(
            ui,
            config,
            csv,
            *as_of,
            Action::Preview {
                show_changes: *show_changes,
                save_plan: save_plan.as_deref(),
            },
            connect,
        ),
        FigmaCommand::Apply {
            csv,
            as_of,
            snapshot,
            plan,
        } => {
            direct.check_apply(*as_of, today())?;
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
        FigmaCommand::Verify {
            snapshot,
            show_records,
        } => {
            let records = parse_snapshot(&managed::read_snapshot(snapshot)?, direct)?;
            let results = connect()?.verify(&records)?;
            managed::show_verification(ui, None, &results, *show_records)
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
    type ApplyError = ApplyError;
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
        self.snapshot_data(batch)
    }

    fn submit(
        &self,
        candidate: &Candidate,
        as_of: Date,
    ) -> std::result::Result<Outcome, ApplyError> {
        self.apply_one(candidate, as_of)
    }

    fn failure(error: &ApplyError) -> Status {
        match error {
            ApplyError::Preflight(_) | ApplyError::Policy(_) => Status::NotSent,
            ApplyError::Rejected(_) => Status::PatchFailed(WriteFailure::Rejected),
            ApplyError::Unknown(_) => Status::PatchFailed(WriteFailure::Unknown),
            ApplyError::Unverified(_) => Status::Unverified,
            ApplyError::Pending => Status::Pending,
        }
    }
}
