//! Connect Figma subscriptions and manage their local policies.

use std::path::{Path, PathBuf};

use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{Application, Profile, Result, Terminal};
use crate::Seat;
use crate::cli::{
    activity::latest_delivery,
    apps::{self, figma_tenant, portfolio::Coverage, setup},
    config_text,
    managed::read_artifact,
    parse_config, review,
};
use crate::config::Billing;

fn choose_policy(
    ui: &mut Terminal<'_>,
    app: &Application,
    key: &str,
    default: &Path,
) -> Result<Option<PathBuf>> {
    let dedicated = PathBuf::from(format!("seatwise.figma.{key}.toml"));
    let path = loop {
        let exists = default.try_exists();
        match &exists {
            Ok(found) => write!(
                ui.out,
                "Figma policy: Enter to {} {}, ",
                if *found { "use" } else { "create" },
                default.to_string_lossy().escape_debug(),
            )?,
            Err(error) => write!(
                ui.out,
                "Cannot inspect the default policy ({error}). Choose "
            )?,
        }
        writeln!(
            ui.out,
            ":file for an existing policy or :new to create {}.",
            dedicated.display()
        )?;
        match ui.prompt("Policy choice (- to cancel):")?.as_str() {
            "-" => return Ok(None),
            ":file" => {
                return apps::prompt_file(ui, "Existing policy path (Enter to cancel):", None);
            }
            "" => match exists {
                Ok(true) => return Ok(Some(default.to_owned())),
                Ok(false) => break default.to_owned(),
                Err(_) => continue,
            },
            ":new" => match dedicated.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break dedicated,
                Ok(info) if info.is_file() => writeln!(
                    ui.out,
                    "That policy already exists. Use :file to review it."
                )?,
                Ok(_) => writeln!(
                    ui.out,
                    "The new policy path is occupied. Choose another policy."
                )?,
                Err(error) => writeln!(
                    ui.out,
                    "Cannot inspect the new policy path ({error}). Choose another policy."
                )?,
            },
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
        let original = match config_text(&path) {
            Ok(text) => text,
            Err(error) => {
                writeln!(ui.out, "{error}")?;
                continue;
            }
        };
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
    if config.billing().is_none() {
        writeln!(
            ui.out,
            "For a separate local policy, add pricing later with `seatwise app edit {key}`, setting 4."
        )?;
    }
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
    if !super::source(ui, profile)? {
        return Ok(false);
    }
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

fn editable_policy(key: &str, path: &Path) -> Result<PathBuf> {
    let policy = path.canonicalize()?;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file()
        || policy.extension().is_none_or(|ext| ext != "toml")
        || policy.parent() != Some(Path::new(".").canonicalize()?.as_path())
    {
        return Err("edit pricing only in a regular .toml policy in the working directory".into());
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
        return Err("use a dedicated Figma policy without hard links".into());
    }
    for (other_key, other) in apps::profiles()? {
        let Some(other_path) = other.config else {
            continue;
        };
        if other_key != key
            && other_path.canonicalize().map_err(|_| {
                format!(
                    "cannot check the Figma policy for {other_key}; verify its path before editing"
                )
            })? == policy
        {
            return Err(format!(
                "profile {other_key} uses the same Figma policy; separate the policies before changing pricing"
            )
            .into());
        }
    }
    Ok(policy)
}

fn show_pricing(ui: &mut Terminal<'_>, label: &str, terms: &Billing) -> Result<()> {
    writeln!(
        ui.out,
        "{label}: {} | {:?} | monthly rates in hundredths",
        terms.currency(),
        terms.model()
    )?;
    for seat in Seat::ALL.into_iter().rev().filter(|s| s.is_paid()) {
        write!(ui.out, "  {seat}: {}", terms.monthly_price_cents(seat))?;
        if let Some(count) = terms.purchased(seat) {
            write!(ui.out, " | purchased {count}")?;
        }
        writeln!(ui.out)?;
    }
    Ok(())
}

fn pricing_audit(key: &str, profile: &Profile) -> Result<apps::portfolio::FigmaAudit> {
    let (file, day) =
        inventory(profile)?.ok_or("no current People export for the pricing preview")?;
    let bytes = read_artifact(&file, "Figma People CSV", 64)?;
    let mut coverage = Coverage::default();
    coverage.checks.track_roster(profile, false);
    let audit = apps::portfolio::FigmaAudit::load(key, profile, &file, day, &bytes, &mut coverage)?;
    coverage.checks.validate().map_err(|(_, message)| message)?;
    Ok(audit)
}

pub(super) fn edit_pricing(
    ui: &mut Terminal<'_>,
    key: &str,
    profile: &Profile,
    settings: &Path,
    original: &str,
) -> Result<()> {
    let file = profile.config.as_deref().ok_or("missing Figma policy")?;
    let policy = editable_policy(key, file)?;
    let text = config_text(&policy)?;
    let config = parse_config(&text, &file.to_string_lossy())?;
    figma_tenant(&config, profile.account.as_deref())?;
    profile.check_figma_activity(&config)?;
    writeln!(
        ui.out,
        "Policy: {}. Pricing also applies to standalone audits using this file.",
        file.to_string_lossy().escape_debug()
    )?;
    if let Some(terms) = config.billing() {
        show_pricing(ui, "Current", terms)?;
    } else {
        writeln!(ui.out, "Current: no billing configured.")?;
    }
    let Some(terms) = setup::billing(ui, "cancel without changes")? else {
        return Ok(());
    };
    let mut document: toml::Table =
        toml::from_str(&text).map_err(|_| "cannot read the Figma policy for editing")?;
    document.insert("billing".into(), toml::Value::try_from(&terms)?);
    let updated = if config.billing().is_none() {
        let section = toml::to_string_pretty(&serde_json::json!({"billing": terms}))?;
        format!("{text}\n{section}")
    } else {
        toml::to_string_pretty(&document)?
    };
    let proposed = parse_config(&updated, "proposed Figma policy")?;
    if toml::from_str::<toml::Table>(&updated).as_ref() != Ok(&document) {
        return Err("cannot preserve the other Figma policy settings".into());
    }
    if proposed.billing() == config.billing() {
        writeln!(ui.out, "No pricing changes.")?;
        return Ok(());
    }
    let new_terms = proposed.billing().ok_or("missing proposed pricing")?;
    show_pricing(ui, "Proposed", new_terms)?;
    let reviewed = if profile.inventory_source().is_some()
        && ui.confirm(
            "Preview costs using the saved People export and evidence?",
            false,
        )? {
        let audit = pricing_audit(key, profile)?;
        if config_text(&policy)? != text {
            return Err("settings changed during editing; reload before retrying".into());
        }
        let summary = audit.report.summary;
        writeln!(
            ui.out,
            "All proposals for {key} on {} UTC, not approved changes.",
            summary.as_of
        )?;
        if config.billing().is_some() {
            writeln!(ui.out, "Current pricing:")?;
            review::financials(ui, &summary)?;
        }
        let monthly = |b: &crate::report::Estimate| (b.currency.clone(), b.current_monthly_cents);
        let current = summary.billing.as_ref().map(monthly);
        let repriced = summary.with_billing(Some(new_terms));
        writeln!(ui.out, "Proposed pricing:")?;
        review::summary(ui, &repriced)?;
        apps::portfolio::price_change(ui, current, repriced.billing.as_ref().map(monthly))?;
        Some(audit.review_id)
    } else {
        None
    };
    if config.billing().is_some() {
        writeln!(
            ui.out,
            "All billing terms will be replaced. Only the backup retains comments and formatting."
        )?;
    }
    writeln!(ui.out, "No licenses will change.")?;
    if !ui.confirm("Back up and replace this Figma policy?", false)? {
        return Ok(());
    }
    if !settings.symlink_metadata()?.is_file()
        || crate::artifact::read_settings(settings)? != original
        || editable_policy(key, file)? != policy
        || config_text(&policy)? != text
    {
        return Err("settings changed during editing; reload before retrying".into());
    }
    if let Some(id) = reviewed {
        if pricing_audit(key, profile)?.review_id != id {
            return Err("Figma evidence or policy changed; preview pricing again".into());
        }
    }
    let backup = super::backup_and_save(&policy, &text, Some(&updated))?;
    writeln!(
        ui.out,
        "Saved pricing. Original policy: {}. Recheck scheduled settings and re-audit before review.",
        backup.to_string_lossy().escape_debug()
    )?;
    Ok(())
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
