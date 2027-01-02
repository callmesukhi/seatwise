//! Review a new Figma subscription against its own policy and People evidence.

use std::path::{Path, PathBuf};

use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{Application, Profile, Result, Terminal};
use crate::cli::{
    activity::latest_delivery,
    apps::{self, figma_tenant, portfolio::Coverage, setup},
    config_text,
    managed::read_artifact,
    parse_config, review,
};

fn choose_policy(
    ui: &mut Terminal<'_>,
    app: &Application,
    key: &str,
    default: &Path,
) -> Result<Option<PathBuf>> {
    let dedicated = PathBuf::from(format!("seatwise.figma.{key}.toml"));
    let path = loop {
        let exists = default.try_exists()?;
        let action = if exists { "use" } else { "create" };
        writeln!(
            ui.out,
            "Figma policy: Enter to {action} {}, :file for an existing policy or :new to create {}.",
            default.to_string_lossy().escape_debug(),
            dedicated.display()
        )?;
        match ui.prompt("Policy choice (- to cancel):")?.as_str() {
            "-" => return Ok(None),
            ":file" => {
                return apps::prompt_file(ui, "Existing policy path (Enter to cancel):", None);
            }
            "" if exists => return Ok(Some(default.to_owned())),
            "" => break default.to_owned(),
            ":new" if dedicated.try_exists()? => {
                writeln!(
                    ui.out,
                    "That policy already exists. Use :file to review it."
                )?;
            }
            ":new" => break dedicated,
            _ => writeln!(ui.out, "Choose Enter, :file, :new or -.")?,
        }
    };
    let Some(edition) = super::choose_plan(ui, app, "unknown")? else {
        return Ok(None);
    };
    let plan = match edition.as_str() {
        "unknown" => None,
        key => Some(crate::apps::people_plan(key).ok_or("unsupported Figma plan")?),
    };
    Ok(setup::create(ui, &path, setup::Start::Subscription(plan))?.then_some(path))
}

pub(in crate::cli::apps) fn configure(
    ui: &mut Terminal<'_>,
    app: &Application,
    key: &str,
    profile: &mut Profile,
    default: &Path,
) -> Result<bool> {
    let (path, original, config) = loop {
        let Some(path) = choose_policy(ui, app, key, default)? else {
            return Ok(false);
        };
        if !path.is_file() {
            writeln!(ui.out, "Choose a regular policy file.")?;
            continue;
        }
        let original = config_text(&path)?;
        match parse_config(&original, &path.to_string_lossy()) {
            Ok(config) => break (path, original, config),
            Err(error) => writeln!(ui.out, "{error}")?,
        }
    };
    profile.account = figma_tenant(&config, None)?.map(str::to_owned);
    profile.config = Some(path.clone());
    let rules = config.policies();
    writeln!(
        ui.out,
        "Policy: {} | {} | {} | billing: {}",
        path.to_string_lossy().escape_debug(),
        config.figma_plan().map_or("unknown", |plan| plan.as_str()),
        config.mode(),
        config.billing().map_or("not configured", |b| b.currency())
    )?;
    writeln!(
        ui.out,
        "Protected users: {} | protected groups: {} | department minimums: {}",
        rules.protected_users().len(),
        rules.protected_groups().len(),
        rules.minimum_seat_by_department().len()
    )?;
    if !rules.protected_groups().is_empty() || !rules.minimum_seat_by_department().is_empty() {
        writeln!(
            ui.out,
            "Group and department rules need a same-day directory. Missing evidence requires review."
        )?;
    }
    writeln!(
        ui.out,
        "Setup compares local People exports for exact duplicates. It does not copy files or authorize seat changes."
    )?;
    super::source(ui, profile)?;
    super::figma_sources(ui, profile)?;
    profile.validate()?;
    if profile.account.is_some() {
        writeln!(
            ui.out,
            "The profile will require the selected Figma tenant."
        )?;
    } else {
        writeln!(
            ui.out,
            "No tenant ID bound. Confirm this is a separate subscription."
        )?;
    }
    let check = |display: Option<&mut Terminal<'_>>| {
        if config_text(&path)? != original {
            return Err("Figma policy changed during setup; review it again".into());
        }
        check_subscription(display, key, profile, &path)
    };
    let reviewed = check(Some(ui))?;
    if reviewed.is_none() {
        writeln!(
            ui.out,
            "No current People export selected. Evidence has not been verified."
        )?;
    }
    if !ui.confirm(
        &format!("Save Figma profile {key} with this policy?"),
        false,
    )? {
        writeln!(ui.out, "Profile not saved. The policy file stays in place.")?;
        return Ok(false);
    }
    if check(None)? != reviewed {
        return Err("Figma evidence changed during setup; review it again".into());
    }
    Ok(true)
}

fn inventory(profile: &Profile) -> Result<Option<(PathBuf, Date)>> {
    match apps::source(Some(profile), None, None, None)? {
        (Some(file), Some(day), None) => Ok(Some((file.to_owned(), day))),
        (None, None, Some(dir)) => latest_delivery(dir, crate::people::today()),
        _ => Ok(None),
    }
}

pub(super) fn include_other(
    coverage: &mut Coverage,
    other: &Profile,
    compare_inventory: bool,
) -> Result<()> {
    let file = other.config.as_deref().ok_or("expected a Figma profile")?;
    let settings = apps::profile_config(other, file)?;
    coverage.check_subscription(other, figma_tenant(&settings, other.account.as_deref())?)?;
    if compare_inventory {
        if let Some((file, _)) = inventory(other)? {
            let bytes = read_artifact(&file, "other Figma inventory", 64)?;
            coverage
                .subscriptions
                .inventory("figma", Sha256::digest(bytes).into())?;
        }
    }
    Ok(())
}

fn check_subscription(
    mut display: Option<&mut Terminal<'_>>,
    key: &str,
    profile: &Profile,
    policy: &Path,
) -> Result<Option<String>> {
    let mut coverage = Coverage::default();
    let policy = policy.canonicalize()?;
    let selected = inventory(profile)?;
    let inbox = profile
        .inbox
        .as_ref()
        .map(|p| p.canonicalize())
        .transpose()?;
    for (other_key, other) in apps::profiles()? {
        if let Some(dir) = &inbox {
            for saved in other.inbox.iter().chain(&other.grant_inbox) {
                if saved.canonicalize()? == *dir {
                    return Err("each subscription needs a separate inbox".into());
                }
            }
        }
        let Some(file) = &other.config else {
            continue;
        };
        include_other(&mut coverage, &other, selected.is_some())?;
        if file.canonicalize()? == policy {
            if let Some(ui) = &mut display {
                writeln!(
                    ui.out,
                    "Profile {other_key} uses the same policy. Edits affect both profiles. Billing applies separately to each."
                )?;
            }
        }
    }
    // FigmaAudit registers the new subscription itself when evidence is available.
    let Some((file, day)) = selected else {
        coverage.check_subscription(profile, profile.account.as_deref())?;
        return Ok(None);
    };
    let bytes = read_artifact(&file, "Figma People CSV", 64)?;
    preview(display, key, profile, &file, day, &bytes, &mut coverage).map(Some)
}

pub(super) fn preview(
    display: Option<&mut Terminal<'_>>,
    key: &str,
    profile: &Profile,
    file: &Path,
    day: Date,
    bytes: &[u8],
    coverage: &mut Coverage,
) -> Result<String> {
    let audit = apps::portfolio::FigmaAudit::load(key, profile, file, day, bytes, coverage)?;
    if audit.report.summary.quarantined != 0 {
        return Err("resolve quarantined People records before saving the inventory".into());
    }
    if let Some(ui) = display {
        review::summary(ui, &audit.report.summary)?;
    }
    Ok(audit.review_id)
}
