//! Validate a single completed export before exposing it to scheduled readers.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use jiff::civil::Date;

use super::{Coverage, Inventory, Profile, ReportDetails, Result, Terminal, collect, profiles};
use crate::cli::{
    activity::{latest_delivery, trusted_inbox},
    write_private_file_as,
};
use crate::people::{delivery_date, fresh_export, today};

const STAGE: &str = ".seatwise-delivery.tmp";

// Pickup treats even a malformed people-*.csv name as a delivery error.
pub(in crate::cli::apps) fn check_export(path: &Path) -> Result<()> {
    if !path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.starts_with("people-") && name.ends_with(".csv"))
    {
        return Ok(());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    for (_, p) in profiles()? {
        if let Some(dir) = p.inbox {
            if dir.try_exists()? && dir.canonicalize()? == parent {
                return Err("people-*.csv is reserved for inbox delivery. Export outside the inbox or explicitly deliver a completed inventory.".into());
            }
        }
    }
    Ok(())
}

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>, key: &str) -> Result<()> {
    let csv = loop {
        let Some(csv) = super::super::prompt_file(
            ui,
            "Completed inventory CSV outside the inbox (Enter to cancel):",
            None,
        )?
        else {
            return Ok(());
        };
        if csv.extension().is_some_and(|ext| ext == "csv") {
            break csv;
        }
        writeln!(ui.out, "Supply a completed .csv inventory.")?;
    };
    let date = loop {
        let Some(date) = crate::cli::prompt_export_date(ui, true)? else {
            return Ok(());
        };
        if fresh_export(date, today()) {
            break date;
        }
        writeln!(
            ui.out,
            "Deliver only an actual export from today or yesterday UTC."
        )?;
    };
    if ui.confirm(
        "Validate and copy the full private inventory for scheduled audits?",
        false,
    )? {
        deliver(ui, key, &csv, date)?;
    }
    Ok(())
}

pub(in crate::cli::apps) fn deliver(
    ui: &mut Terminal<'_>,
    key: &str,
    csv: &Path,
    as_of: Date,
) -> Result<()> {
    if !csv.extension().is_some_and(|ext| ext == "csv") {
        return Err("supply a completed .csv inventory".into());
    }
    let message = publish(key, as_of, &[csv], |_, _| {
        Ok(fs::read(csv).map_err(|_| "cannot read completed inventory")?)
    })?;
    writeln!(ui.out, "{message}")?;
    Ok(())
}

pub(in crate::cli::apps) fn destination(
    key: &str,
    as_of: Date,
    sources: &[&Path],
) -> Result<(Profile, PathBuf, Coverage)> {
    let date = today();
    if !fresh_export(as_of, date) {
        return Err("deliver only an actual export from today or yesterday UTC".into());
    }
    let mut entries = profiles()?;
    let index = entries
        .iter()
        .position(|(k, _)| k == key)
        .ok_or("unknown profile")?;
    let (_, profile) = entries.swap_remove(index);
    let inbox = profile
        .inbox
        .as_deref()
        .ok_or("configure a dedicated inbox first with `seatwise app edit PROFILE` (setting 1)")?;
    let inbox = trusted_inbox(inbox)?.canonicalize()?;
    if profile
        .grant_inbox
        .iter()
        .chain(entries.iter().filter_map(|(_, p)| p.grant_inbox.as_ref()))
        .any(|root| root.canonicalize().is_ok_and(|path| path == inbox))
    {
        return Err("use separate grant and inventory inboxes".into());
    }
    for source in sources {
        let name = source
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("invalid delivery input filename")?;
        if delivery_date(name)?.is_some_and(|stamp| stamp != as_of) {
            return Err("the delivery filename must match the UTC export date".into());
        }
        if !source.symlink_metadata()?.is_file() {
            return Err("use regular input files, not links".into());
        }
        if source.canonicalize()?.starts_with(&inbox) {
            return Err("prepare all inputs outside the delivery directory".into());
        }
    }
    let filename = format!("people-{as_of}.csv");
    let mut coverage = Coverage {
        grants: super::super::grants::Exports::for_delivery(),
        ..Coverage::default()
    };
    for (_, p) in &entries {
        if let Some(dir) = &p.inbox {
            if dir.canonicalize()? == inbox {
                return Err("each subscription needs a separate inbox".into());
            }
        }
        if reserves_csv(p, &inbox, &filename)? {
            return Err("delivery would supply another profile's saved CSV".into());
        }
        if profile.scope().shares_edition_account(p.scope()) {
            coverage.check_sibling_edition(p, as_of)?;
        }
    }
    match inbox.join(STAGE).symlink_metadata() {
        Ok(_) => {
            return Err(
                "delivery staging file already exists; check for an interrupted delivery".into(),
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    check_latest(&inbox, as_of, date)?;
    Ok((profile, inbox, coverage))
}

pub(in crate::cli::apps) fn reserves_csv(
    p: &Profile,
    directory: &Path,
    name: &str,
) -> Result<bool> {
    let Some(path) = p.csv.as_ref().filter(|path| {
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    }) else {
        return Ok(false);
    };
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent.canonicalize()? == directory)
}

fn check_latest(inbox: &Path, as_of: Date, now: Date) -> Result<()> {
    if latest_delivery(inbox, now)?.is_some_and(|(_, d)| d >= as_of) {
        return Err("a delivery for the same day or a newer day already exists".into());
    }
    Ok(())
}

pub(in crate::cli::apps) fn publish(
    key: &str,
    as_of: Date,
    sources: &[&Path],
    prepare: impl FnOnce(&Profile, &Path) -> Result<Vec<u8>>,
) -> Result<String> {
    let (profile, inbox, mut coverage) = destination(key, as_of, sources)?;
    let filename = format!("people-{as_of}.csv");
    let inventory = Inventory {
        path: inbox.join(&filename),
        as_of,
        bytes: prepare(&profile, &inbox)?,
    };
    if profile.policy.is_some() {
        profile.check_mapped_headers(&inventory.bytes)?;
    }
    let entry = collect(
        (key, &profile),
        &mut coverage,
        &inventory,
        None,
        ReportDetails::Summary,
    )
    .map_err(|_| {
        if profile.direct_check.is_some() {
            "inventory check failed; check the completed CSV with `seatwise app ownership PROFILE --saved-direct --csv INVENTORY --as-of YYYY-MM-DD` and audit it privately"
        } else if profile.group_check.is_some() {
            "inventory check failed; check the completed CSV with `seatwise app ownership PROFILE --saved-groups --csv INVENTORY --as-of YYYY-MM-DD` and audit it privately"
        } else if matches!(coverage.subscriptions.required_import(profile.scope()), Ok(Some(_))) {
            "inventory check failed; check the required native format with `seatwise app list --setup` and reconcile same-day users across editions"
        } else {
            "inventory check failed; audit the CSV privately with this profile and date"
        }
    })?;
    if entry.summary.quarantined != 0 {
        return Err("resolve quarantined People records before delivery".into());
    }

    // Reserve one writer per inbox. Pickup ignores the staging name, and the
    // hard link publishes exactly the checked bytes without replacing a file.
    let stage = inbox.join(STAGE);
    write_private_file_as(&stage, "delivery staging", STAGE, |mut file| {
        file.write_all(&inventory.bytes)?;
        file.sync_all()?;
        drop(file);
        let now = today();
        if !fresh_export(as_of, now) {
            return Err("export expired during delivery".into());
        }
        check_latest(&inbox, as_of, now)?;
        fs::hard_link(&stage, inbox.join(&filename))
            .map_err(|e| format!("cannot publish delivery without overwriting: {e}"))?;
        Ok(())
    })?;
    fs::remove_file(stage)
        .map_err(|e| format!("delivered, but cannot remove staging file: {e}"))?;
    Ok(format!(
        "Delivered {filename} for {key}: {} audited, {} excluded. Run `seatwise app check --all` before scheduling. No licenses changed.",
        entry.summary.audited, entry.summary.excluded
    ))
}
