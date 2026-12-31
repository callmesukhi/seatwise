//! Validate a single completed export before exposing it to scheduled readers.

use std::fs;
use std::io::Write;
use std::path::Path;

use jiff::civil::Date;

use super::{
    Coverage, Inventory, Profile, ReportDetails, Result, Terminal, collect, parse_date, profiles,
};
use crate::cli::{
    activity::{latest_delivery, trusted_inbox},
    write_private_file_as,
};
use crate::people::{delivery_date, fresh_export, today};

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
    let key = ui.prompt("Profile with a saved inbox (Enter to cancel):")?;
    if key.is_empty() {
        return Ok(());
    }
    let csv = ui.prompt("Completed inventory CSV outside the inbox (Enter to cancel):")?;
    if csv.is_empty() {
        return Ok(());
    }
    let date = parse_date(&ui.prompt("Actual UTC export date YYYY-MM-DD:")?)?;
    if ui.confirm(
        "Validate and copy the full private inventory for scheduled audits?",
        false,
    )? {
        deliver(ui, &key, Path::new(&csv), date)?;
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
    let message = publish(key, as_of, &[csv], |_| {
        Ok(fs::read(csv).map_err(|_| "cannot read completed inventory")?)
    })?;
    writeln!(ui.out, "{message}")?;
    Ok(())
}

pub(in crate::cli::apps) fn publish(
    key: &str,
    as_of: Date,
    sources: &[&Path],
    prepare: impl FnOnce(&Profile) -> Result<Vec<u8>>,
) -> Result<String> {
    let date = today();
    if !fresh_export(as_of, date) {
        return Err("deliver only an actual export from today or yesterday UTC".into());
    }
    let entries = profiles()?;
    let (_, profile) = entries
        .iter()
        .find(|(k, _)| k == key)
        .ok_or("unknown profile")?;
    let inbox = profile
        .inbox
        .as_deref()
        .ok_or("configure a dedicated inbox first with `seatwise app edit PROFILE` (setting 1)")?;
    let inbox = trusted_inbox(inbox)?.canonicalize()?;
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
        if source.canonicalize()?.parent() == Some(&inbox) {
            return Err("prepare all inputs outside the delivery directory".into());
        }
    }
    let filename = format!("people-{as_of}.csv");
    for (other, p) in &entries {
        if other == key {
            continue;
        }
        if let Some(dir) = &p.inbox {
            if dir.canonicalize()? == inbox {
                return Err("each subscription needs a separate inbox".into());
            }
        }
        if let Some(path) = p.csv.as_ref().filter(|path| {
            path.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(&filename))
        }) {
            let parent = path
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            if parent.canonicalize()? == inbox {
                return Err("delivery would supply another profile's saved CSV".into());
            }
        }
    }
    let inventory = Inventory {
        path: inbox.join(&filename),
        as_of,
        bytes: prepare(profile)?,
    };
    if profile.policy.is_some() {
        profile.check_mapped_headers(&inventory.bytes)?;
    }
    let entry = collect(
        (key, profile),
        &mut Coverage::default(),
        &inventory,
        None,
        ReportDetails::Summary,
    )
    .map_err(|_| "inventory check failed; audit the CSV privately with this profile and date")?;
    if entry.summary.quarantined != 0 {
        return Err("resolve quarantined People records before delivery".into());
    }

    // Reserve one writer per inbox. Pickup ignores the staging name, and the
    // hard link publishes exactly the checked bytes without replacing a file.
    const STAGE: &str = ".seatwise-delivery.tmp";
    let stage = inbox.join(STAGE);
    write_private_file_as(&stage, "delivery staging", STAGE, |mut file| {
        file.write_all(&inventory.bytes)?;
        file.sync_all()?;
        drop(file);
        let now = today();
        if !fresh_export(as_of, now) {
            return Err("export expired during delivery".into());
        }
        if latest_delivery(&inbox, now)?.is_some_and(|(_, d)| d >= as_of) {
            return Err("a delivery for the same day or a newer day already exists".into());
        }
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
