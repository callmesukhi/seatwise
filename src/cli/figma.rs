#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use dialoguer::{MultiSelect, Password, console::Term};
use jiff::{Timestamp, civil::Date};
use keyring::Entry;
use serde_json::json;
use zeroize::Zeroizing;

use super::{AnsiColor, Result, Terminal, load_audit_people, parse_date, write_private_file};
use crate::figma::{Candidate, Client, Direct, Inventory, Outcome, Preview, today, validate_token};
use crate::{Config, People, Seat};

/// Explicit Figma Direct operations. No other command reads SCIM credentials.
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
    match command {
        FigmaCommand::Login => login(ui, direct),
        FigmaCommand::Logout => logout(ui, direct),
        FigmaCommand::Inventory { show_users } => {
            inventory(ui, &connect(direct)?.inventory()?, *show_users)
        }
        FigmaCommand::Preview {
            csv,
            as_of,
            show_changes,
        } => {
            let (_, preview) = compare(ui, direct, csv, *as_of)?;
            if let Err(reason) = direct.check_apply(*as_of, today()) {
                writeln!(ui.out, "Apply disabled: {reason}.")?;
            }
            if *show_changes {
                show_proposals(ui, &preview)?;
            }
            writeln!(ui.out, "Preview only. No seats changed.")?;
            Ok(())
        }
        FigmaCommand::Apply {
            csv,
            as_of,
            snapshot,
        } => {
            direct.check_apply(*as_of, today())?;
            if ui.input.is_none() {
                return Err("applying changes requires an interactive terminal".into());
            }
            if snapshot
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
            {
                return Err("choose a new .json file for --snapshot".into());
            }
            if snapshot.try_exists()? {
                return Err("snapshot already exists. Choose a new snapshot path.".into());
            }
            let (client, preview) = compare(ui, direct, csv, *as_of)?;
            if preview.eligible.is_empty() {
                writeln!(ui.out, "No eligible changes. No seats changed.")?;
                return Ok(());
            }
            let selected = select(&preview.eligible, direct.limit())?;
            confirm_and_apply(ui, &client, &preview, &selected, snapshot)
        }
    }
}

fn compare<'a>(
    ui: &mut Terminal<'_>,
    direct: Direct<'a>,
    csv: &Path,
    as_of: Date,
) -> Result<(Client<'a>, Preview)> {
    let people = load_audit_people(csv)?;
    let client = connect(direct)?;
    ui.step("Figma Direct / Read SCIM inventory and reconcile the People export")?;
    let live = client.inventory()?;
    let preview = direct.preview(&people, as_of, &live);
    summary(ui, &people, &preview, live.len())?;
    Ok((client, preview))
}

fn credential(direct: Direct<'_>) -> Result<Entry> {
    // keyring falls back to a mock store on platforms without a native backend.
    if !cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    )) {
        return Err("no supported native credential manager on this platform".into());
    }
    Entry::new("seatwise.figma-scim", direct.settings.tenant_id())
        .map_err(|_| "cannot access the OS credential manager".into())
}

fn login(ui: &mut Terminal<'_>, direct: Direct<'_>) -> Result<()> {
    if ui.input.is_none() {
        return Err("use a terminal to enter the SCIM token privately".into());
    }
    let token = Zeroizing::new(
        Password::new()
            .with_prompt(format!(
                "SCIM token for tenant {} (hidden, Enter cancels)",
                direct.settings.tenant_id()
            ))
            .allow_empty_password(true)
            .report(false)
            .interact_on(&Term::stdout())
            .map_err(|_| "could not read a hidden token from the terminal")?,
    );
    if token.is_empty() {
        writeln!(ui.out, "Cancelled. No credential saved.")?;
        return Ok(());
    }
    validate_token(&token)?;
    credential(direct)?
        .set_password(&token)
        .map_err(|_| "could not save the SCIM token in the OS credential manager")?;
    writeln!(
        ui.out,
        "Token saved locally. Run `seatwise figma inventory` to check access."
    )?;
    Ok(())
}

fn logout(ui: &mut Terminal<'_>, direct: Direct<'_>) -> Result<()> {
    let prompt = format!(
        "Forget the local SCIM token for tenant {}? [y/N]",
        direct.settings.tenant_id()
    );
    if !ui.prompt(&prompt)?.eq_ignore_ascii_case("y") {
        writeln!(ui.out, "Cancelled. No credential removed.")?;
        return Ok(());
    }
    credential(direct)?
        .delete_credential()
        .map_err(|_| "could not remove the SCIM token from the OS credential manager")?;
    writeln!(
        ui.out,
        "Local token removed. This does not revoke the token at Figma."
    )?;
    Ok(())
}

fn connect(direct: Direct<'_>) -> Result<Client<'_>> {
    let token = Zeroizing::new(credential(direct)?.get_password().map_err(
        |error| match error {
            keyring::Error::NoEntry => "no token for this tenant; run `seatwise figma login`",
            _ => "could not read the SCIM token from the OS credential manager",
        },
    )?);
    Ok(Client::new(direct, &token)?)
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

fn summary(ui: &mut Terminal<'_>, people: &People, plan: &Preview, live: usize) -> Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    let audited = plan.kept + plan.reviews + plan.eligible.len() + plan.blocked.len();
    writeln!(
        ui.out,
        "{accent}Figma Direct{accent:#}  |  {} UTC  |  {live} SCIM users",
        plan.as_of
    )?;
    writeln!(
        ui.out,
        "{audited} audited, {} excluded, {} quarantined, {} manual reviews, {} keeps",
        people.rows().len() - audited,
        people.quarantined().len(),
        plan.reviews,
        plan.kept
    )?;
    writeln!(
        ui.out,
        "\n{:>5}  Proposed changes",
        plan.eligible.len() + plan.blocked.len()
    )?;
    let mut moves = BTreeMap::new();
    let eligible = plan.eligible.iter().map(|c| &c.change);
    for change in eligible.chain(plan.blocked.iter().map(|(_, change, _)| change)) {
        *moves
            .entry((change.current().as_str(), change.target().as_str()))
            .or_insert(0) += 1;
    }
    for ((from, to), count) in moves {
        writeln!(ui.out, "       {count:>5}  {from} -> {to}")?;
    }
    writeln!(ui.out, "{:>5}  Pass individual checks", plan.eligible.len())?;
    writeln!(ui.out, "{:>5}  Skipped proposals", plan.blocked.len())?;
    let mut blocked = BTreeMap::new();
    for (_, _, reason) in &plan.blocked {
        *blocked.entry(reason).or_insert(0) += 1;
    }
    for (reason, count) in blocked {
        writeln!(ui.out, "       {count:>5}  {reason}")?;
    }
    Ok(())
}

fn show_proposals(ui: &mut Terminal<'_>, preview: &Preview) -> Result<()> {
    for candidate in &preview.eligible {
        explain(ui, candidate)?;
    }
    for (record, change, reason) in &preview.blocked {
        writeln!(
            ui.out,
            "  Record {record}  {}  |  Skipped: {reason}",
            change.to_string().escape_debug()
        )?;
    }
    Ok(())
}

fn select(eligible: &[Candidate], limit: usize) -> Result<Vec<usize>> {
    let selected = MultiSelect::new()
        .with_prompt(format!(
            "Select up to {limit}: arrows move, Space toggles, Enter reviews, q cancels"
        ))
        .items(
            eligible
                .iter()
                .map(|c| format!("#{}  {}", c.record, c.change.to_string().escape_debug())),
        )
        .max_length(10)
        .report(false)
        .interact_on_opt(&Term::stdout())?;
    Ok(selected.unwrap_or_default())
}

fn explain(ui: &mut Terminal<'_>, candidate: &Candidate) -> Result<()> {
    writeln!(
        ui.out,
        "  Record {}  {}  |  Figma ID {}",
        candidate.record,
        candidate.change.to_string().escape_debug(),
        candidate.user_id()
    )?;
    writeln!(
        ui.out,
        "    {:?} confidence: {}",
        candidate.confidence, candidate.reason
    )?;
    Ok(())
}

fn confirm_and_apply(
    ui: &mut Terminal<'_>,
    client: &Client<'_>,
    preview: &Preview,
    selected: &[usize],
    snapshot: &Path,
) -> Result<()> {
    let count = selected.len();
    if count == 0 {
        writeln!(ui.out, "Cancelled. No seats changed.")?;
        return Ok(());
    }
    if count > client.direct.limit() {
        return Err(format!(
            "{count} selected exceeds max_changes_per_run ({}). No seats changed.",
            client.direct.limit()
        )
        .into());
    }
    let tenant = client.direct.settings.tenant_id();
    let as_of = preview.as_of;
    ui.step(&format!(
        "\nReview {count} changes  |  tenant {tenant}  |  export {as_of} UTC"
    ))?;
    let batch: Vec<_> = selected
        .iter()
        .map(|&index| &preview.eligible[index])
        .collect();
    for candidate in &batch {
        explain(ui, candidate)?;
    }
    writeln!(
        ui.out,
        "Snapshot: {}",
        snapshot.to_string_lossy().escape_debug()
    )?;
    writeln!(
        ui.out,
        "Confirm the IDs and emails are correct and no IdP manages these seats."
    )?;
    let confirmation = format!("APPLY {count}");
    let answer = ui.read_line(&format!(
        "Type {confirmation} to approve or press Enter to cancel:"
    ))?;
    if answer
        .strip_suffix("\r\n")
        .or_else(|| answer.strip_suffix('\n'))
        != Some(&confirmation)
    {
        writeln!(ui.out, "Cancelled. No seats changed.")?;
        return Ok(());
    }
    client.direct.check_apply(as_of, today())?;
    save_snapshot(snapshot, tenant, as_of, &batch)?;
    writeln!(
        ui.out,
        "Snapshot saved. Rechecking each seat before applying."
    )?;
    let mut verified = 0;
    let mut unchanged = 0;
    for (index, candidate) in batch.iter().enumerate() {
        let record = candidate.record;
        match client.apply_one(candidate, as_of) {
            Ok(Outcome::AlreadyAtTarget) => {
                unchanged += 1;
                writeln!(ui.out, "  Record {record}: already at target, skipped.")?;
            }
            Ok(Outcome::Verified) => {
                verified += 1;
                writeln!(ui.out, "  Record {record}: verified {}.", candidate.change.target())?;
            }
            Err(error) => return Err(format!(
                "record {record}: {error}. Stopped: {verified} verified, {unchanged} already at target, {} not attempted.",
                count - index - 1
            ).into()),
        }
    }
    writeln!(
        ui.out,
        "{verified} verified, {unchanged} already at target."
    )?;
    Ok(())
}

fn save_snapshot(path: &Path, tenant: &str, as_of: Date, batch: &[&Candidate]) -> Result<()> {
    let changes: Vec<_> = batch
        .iter()
        .map(|c| {
            json!({
                "record": c.record, "user_id": c.user_id(),
                "previous_seat": c.change.current(), "target_seat": c.change.target(),
            })
        })
        .collect();
    let data = json!({
        "version": 1, "provider": "figma_direct", "tenant_id": tenant,
        "created_at": Timestamp::now().to_string(), "export_date": as_of.to_string(),
        "changes": changes,
    });
    write_private_file(path, "snapshot", |mut file| {
        file.write_all(&serde_json::to_vec_pretty(&data)?)?;
        file.sync_all()?;
        Ok(())
    })
}
