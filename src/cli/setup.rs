//! Build a new dry-run policy. Only the optional connection check uses credentials.

mod connections;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::ops::RangeInclusive;
use std::path::Path;

use serde_json::{Value, json};

use super::{AnsiColor, Result, Terminal, parse_config, write_private_file};
use crate::config::{
    CURRENT_VERSION, DEFAULT_FILE_NAME, DEFAULT_GRACE_DAYS, DEFAULT_INACTIVITY_DAYS,
    DEFAULT_MAX_CHANGES_PER_RUN, GRACE_DAYS_MAX, INACTIVITY_DAYS_MAX, INACTIVITY_DAYS_MIN,
    MAX_CHANGES_PER_RUN_LIMIT,
};
use crate::{Config, FigmaPlan, Product, Seat};

pub(super) enum Start {
    Defaults,
    Guided,
    Subscription(Option<FigmaPlan>),
}

pub(super) fn init(ui: &mut Terminal<'_>, path: &Path, defaults: bool) -> Result<()> {
    let start = if defaults {
        Start::Defaults
    } else {
        Start::Guided
    };
    create(ui, path, start)?;
    Ok(())
}

pub(super) fn create(ui: &mut Terminal<'_>, path: &Path, start: Start) -> Result<bool> {
    let name = path.to_string_lossy().escape_debug().to_string();
    if path.try_exists()? {
        return Err(
            format!("{name} already exists. Edit it or use --config with a new path.").into(),
        );
    }
    let mut policy = defaults_policy();
    if let Start::Subscription(Some(plan)) = start {
        if !plan.has_people_csv_export() {
            writeln!(
                ui.out,
                "Cannot connect without a People export. No files written."
            )?;
            return Ok(false);
        }
        policy["figma_plan"] = plan.as_str().into();
    }
    let defaults = matches!(start, Start::Defaults);
    if !defaults {
        if ui.input.is_none() {
            return Err(
                "run in a terminal for guided setup, or use `seatwise init --defaults`".into(),
            );
        }
        ui.step("Seatwise / First-time setup")?;
        writeln!(
            ui.out,
            "  Press Enter for defaults. Never paste tokens into configuration prompts."
        )?;
        let owners = match start {
            Start::Subscription(plan) if plan != Some(FigmaPlan::Enterprise) => {
                ui.step("\n[1/5] Audit only (offline). Confirm you have the required People CSV.")?;
                ui.step("\n[2/5] No seat groups needed for an offline audit")?;
                Vec::new()
            }
            _ => connections::configure(ui, &mut policy)?,
        };
        rules(ui, &mut policy)?;
        ui.step("\n[4/5] Pricing and capacity")?;
        if let Some(terms) = billing(ui, "no estimates")? {
            policy["billing"] = terms;
        }
        ui.step("\n[5/5] Validate configuration")?;
        let (_, config) = encode(&policy)?;
        writeln!(
            ui.out,
            "  Valid local settings  |  {}  |  dry run, admins protected, both directions off",
            config.mode()
        )?;
        for owner in owners {
            connections::check(ui, owner, &config, &mut policy)?;
        }
    }
    let (text, config) = encode(&policy)?;
    if !defaults && !ui.confirm(&format!("Create {name}?"), true)? {
        writeln!(ui.out, "Cancelled. No file written.")?;
        return Ok(false);
    }
    write_private_file(path, "policy", |mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })?;
    let ok = ui.style(AnsiColor::Green);
    writeln!(
        ui.out,
        "{ok}Created {name}{ok:#}  |  {}  |  dry run, admins protected",
        config.mode()
    )?;
    let flag = if path == Path::new(DEFAULT_FILE_NAME) {
        ""
    } else {
        " --config <PATH>"
    };
    writeln!(
        ui.out,
        "Next: run `seatwise audit{flag}` with your Figma People CSV."
    )?;
    Ok(true)
}

fn defaults_policy() -> Value {
    let mut policy = json!({
        "version": CURRENT_VERSION,
        "mode": "audit_only",
        "safety": {"dry_run": true, "max_changes_per_run": DEFAULT_MAX_CHANGES_PER_RUN},
        "policies": {
            "new_hire_grace_days": DEFAULT_GRACE_DAYS,
            "new_paid_seat_grace_days": DEFAULT_GRACE_DAYS,
            "guest_handling": "report_only",
            "protect_admins": true,
            "protected_users": [],
            "protected_groups": [],
            "minimum_seat_by_department": {},
            "apply_upgrades": false,
            "apply_downgrades": false,
        }
    });
    for product in Product::ALL {
        policy["inactivity_days"][product.config_key()] = DEFAULT_INACTIVITY_DAYS.into();
    }
    policy
}

fn encode(policy: &Value) -> Result<(String, Config)> {
    // Serialize keys as well as values: department names aren't TOML syntax.
    let body = toml::to_string_pretty(policy)?;
    let text = format!("# Seatwise policy. Never store credentials here.\n{body}");
    let config = parse_config(&text, "guided policy")?;
    Ok((text, config))
}

fn required(ui: &mut Terminal<'_>, prompt: &str) -> Result<String> {
    loop {
        let answer = ui.prompt(prompt)?;
        if !answer.is_empty() && !answer.chars().any(char::is_control) {
            return Ok(answer);
        }
        writeln!(
            ui.out,
            "  Enter a nonempty value without control characters."
        )?;
    }
}

pub(super) fn number(
    ui: &mut Terminal<'_>,
    label: &str,
    default: Option<u32>,
    range: RangeInclusive<u32>,
) -> Result<u32> {
    let suffix = default.map_or(String::new(), |n| format!(" [{n}]"));
    let prompt = format!("{label}{suffix}:");
    loop {
        let answer = ui.prompt(&prompt)?;
        let value = if answer.is_empty() {
            default
        } else {
            answer.parse().ok()
        };
        if let Some(n) = value.filter(|n| range.contains(n)) {
            return Ok(n);
        }
        writeln!(
            ui.out,
            "  Enter a whole number from {} to {}.",
            range.start(),
            range.end()
        )?;
    }
}

fn list(ui: &mut Terminal<'_>, label: &str) -> Result<Vec<String>> {
    let answer = ui.prompt(&format!("{label} (comma-separated, Enter for none):"))?;
    if answer.is_empty() {
        return Ok(Vec::new());
    }
    Ok(answer.split(',').map(|v| v.trim().to_owned()).collect())
}

fn rules(ui: &mut Terminal<'_>, policy: &mut Value) -> Result<()> {
    ui.step("\n[3/5] Audit policies and protections")?;
    let window = number(
        ui,
        "Inactivity in days (30-730)",
        Some(DEFAULT_INACTIVITY_DAYS),
        INACTIVITY_DAYS_MIN..=INACTIVITY_DAYS_MAX,
    )?;
    let customize = ui.confirm("Set different windows by product?", false)?;
    for product in Product::ALL {
        let days = if customize {
            number(
                ui,
                product.name(),
                Some(window),
                INACTIVITY_DAYS_MIN..=INACTIVITY_DAYS_MAX,
            )?
        } else {
            window
        };
        policy["inactivity_days"][product.config_key()] = days.into();
    }
    let hire = number(
        ui,
        "New hire grace days (0 disables)",
        Some(DEFAULT_GRACE_DAYS),
        0..=GRACE_DAYS_MAX,
    )?;
    let paid = number(
        ui,
        "New paid seat grace days (0 disables)",
        Some(DEFAULT_GRACE_DAYS),
        0..=GRACE_DAYS_MAX,
    )?;
    let guests = match number(
        ui,
        "Guests: 1 report only, 2 exclude, 3 evaluate like members",
        Some(1),
        1..=3,
    )? {
        1 => "report_only",
        2 => "exclude",
        _ => "include",
    };
    let limit = number(
        ui,
        "Maximum changes per approved run",
        Some(DEFAULT_MAX_CHANGES_PER_RUN),
        1..=MAX_CHANGES_PER_RUN_LIMIT,
    )?;
    policy["safety"]["max_changes_per_run"] = limit.into();
    let p = &mut policy["policies"];
    p["new_hire_grace_days"] = hire.into();
    p["new_paid_seat_grace_days"] = paid.into();
    p["guest_handling"] = guests.into();
    if ui.confirm("Add protected users, groups or department minimums?", false)? {
        p["protected_users"] = json!(list(ui, "Protected emails")?);
        p["protected_groups"] = json!(list(ui, "Protected directory groups")?);
        loop {
            let department = ui.prompt("Department needing a minimum seat (Enter to finish):")?;
            if department.is_empty() {
                break;
            }
            if !p["minimum_seat_by_department"][&department].is_null() {
                return Err("duplicate department minimum".into());
            }
            let seat = loop {
                if let Ok(seat) = ui
                    .prompt("Minimum seat (Full, Dev, Collab or View):")?
                    .parse::<Seat>()
                {
                    break seat;
                }
                writeln!(ui.out, "  Choose Full, Dev, Collab or View.")?;
            };
            p["minimum_seat_by_department"][department] = json!(seat);
        }
        writeln!(
            ui.out,
            "  Group and department rules need a trusted --directory CSV for the export date."
        )?;
    }
    writeln!(
        ui.out,
        "  Grace: hires {hire}, seats {paid} days  |  Guests: {guests}  |  Limit: {limit}"
    )?;
    Ok(())
}

pub(super) fn billing(ui: &mut Terminal<'_>, skip: &str) -> Result<Option<Value>> {
    let model = match number(
        ui,
        &format!("Billing: 1 {skip}, 2 prepaid, 3 per assignment"),
        Some(1),
        1..=3,
    )? {
        1 => return Ok(None),
        2 => "prepaid",
        _ => "per_assignment",
    };
    let currency = loop {
        let code = required(ui, "Three-letter currency (e.g. USD):")?.to_ascii_uppercase();
        if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
            break code;
        }
        writeln!(ui.out, "  Enter three letters, for example USD.")?;
    };
    let mut billing = json!({"model": model, "currency": currency});
    for (key, label) in [
        (
            "monthly_price_cents",
            "monthly price in hundredths of the currency",
        ),
        ("purchased", "purchased quantity"),
    ] {
        if key == "purchased" && model != "prepaid" {
            break;
        }
        for seat in Seat::ALL.into_iter().rev().filter(|s| s.is_paid()) {
            let value = number(ui, &format!("{seat} {label}"), None, 0..=u32::MAX)?;
            billing[key][seat.as_str().to_ascii_lowercase()] = value.into();
        }
    }
    writeln!(
        ui.out,
        "  {} {model}  |  View is free. Reusable seats are not mid-term refunds.",
        currency.escape_debug()
    )?;
    Ok(Some(billing))
}
