use std::fs::File;
use std::io::Write;
use std::ops::RangeInclusive;
use std::path::Path;

use super::{AnsiColor, Result, Terminal};
use crate::config::{
    CURRENT_VERSION, DEFAULT_FILE_NAME, DEFAULT_GRACE_DAYS, DEFAULT_INACTIVITY_DAYS,
    DEFAULT_MAX_CHANGES_PER_RUN, GRACE_DAYS_MAX, INACTIVITY_DAYS_MAX, INACTIVITY_DAYS_MIN,
};
use crate::{Config, Product};

pub(super) fn init(ui: &mut Terminal<'_>, path: &Path, defaults: bool) -> Result<()> {
    let name = path.to_string_lossy().escape_debug().to_string();
    if path.try_exists()? {
        return Err(
            format!("{name} already exists. Edit it or use --config with a new path.").into(),
        );
    }
    let text = if defaults {
        policy(
            DEFAULT_INACTIVITY_DAYS,
            DEFAULT_GRACE_DAYS,
            DEFAULT_GRACE_DAYS,
            "report_only",
        )
    } else {
        if ui.input.is_none() {
            return Err(
                "run in a terminal for guided setup, or use `seatwise init --defaults`".into(),
            );
        }
        guided_policy(ui)?
    };
    Config::from_toml_str(&text)?;
    if !defaults {
        loop {
            let answer = ui.prompt(&format!("Create {name}? [Y/n]"))?;
            match answer.to_ascii_lowercase().as_str() {
                "" | "y" | "yes" => break,
                "n" | "no" => {
                    writeln!(ui.out, "Cancelled. No file written.")?;
                    return Ok(());
                }
                _ => writeln!(ui.out, "  Enter y or n.")?,
            }
        }
    }

    // The preflight check saves a round of prompts; create_new enforces no overwrite.
    File::create_new(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| format!("cannot write {name}: {error}"))?;
    let ok = ui.style(AnsiColor::Green);
    writeln!(
        ui.out,
        "{ok}Created {name}{ok:#}  |  audit only, dry run, admins protected"
    )?;
    if path == Path::new(DEFAULT_FILE_NAME) {
        writeln!(
            ui.out,
            "Next: run `seatwise audit` with your Figma People CSV."
        )?;
    } else {
        writeln!(
            ui.out,
            "Next: run `seatwise audit --config <PATH>` with this policy file."
        )?;
    }
    Ok(())
}

fn guided_policy(ui: &mut Terminal<'_>) -> Result<String> {
    ui.step("Seatwise / First-time setup")?;
    writeln!(
        ui.out,
        "  Local audits only. Press Enter to accept a default."
    )?;
    ui.step("\n[1/3] Activity window")?;
    writeln!(
        ui.out,
        "  Start with one window for all products. You can edit each later."
    )?;
    let window = days(
        ui,
        "Inactivity",
        DEFAULT_INACTIVITY_DAYS,
        INACTIVITY_DAYS_MIN..=INACTIVITY_DAYS_MAX,
    )?;

    ui.step("\n[2/3] Grace periods")?;
    writeln!(
        ui.out,
        "  Keep seats during each grace period. Set 0 to disable it."
    )?;
    let hire = days(ui, "New hires", DEFAULT_GRACE_DAYS, 0..=GRACE_DAYS_MAX)?;
    let paid = days(ui, "New paid seats", DEFAULT_GRACE_DAYS, 0..=GRACE_DAYS_MAX)?;

    ui.step("\n[3/3] Guests")?;
    writeln!(
        ui.out,
        "  1  Report only (keep their seats)\n  2  Exclude from audits\n  3  Evaluate like members"
    )?;
    let guests = loop {
        match ui.prompt("Guest policy [1]:")?.as_str() {
            "" | "1" => break "report_only",
            "2" => break "exclude",
            "3" => break "include",
            _ => writeln!(ui.out, "  Choose 1, 2 or 3.")?,
        }
    };
    writeln!(
        ui.out,
        "\n  Inactivity: {window} days  |  Grace: hires {hire}, seats {paid} days  |  Guests: {guests}"
    )?;
    Ok(policy(window, hire, paid, guests))
}

fn days(
    ui: &mut Terminal<'_>,
    label: &str,
    default: u32,
    range: RangeInclusive<u32>,
) -> Result<u32> {
    let prompt = format!(
        "{label} in days ({}-{}) [{default}]:",
        range.start(),
        range.end()
    );
    loop {
        let answer = ui.prompt(&prompt)?;
        if answer.is_empty() {
            return Ok(default);
        }
        if let Some(value) = answer.parse().ok().filter(|value| range.contains(value)) {
            return Ok(value);
        }
        writeln!(
            ui.out,
            "  Enter a whole number from {} to {}.",
            range.start(),
            range.end()
        )?;
    }
}

fn policy(window: u32, hire: u32, paid: u32, guests: &str) -> String {
    let windows = Product::ALL.map(|product| format!("{} = {window}", product.config_key()));
    format!(
        r#"# Seatwise local audit policy. Never store credentials here.
version = {CURRENT_VERSION}
mode = "audit_only"
# For optional live management, see [figma_direct] or [okta] in examples/seatwise.toml.

[safety]
dry_run = true
max_changes_per_run = {DEFAULT_MAX_CHANGES_PER_RUN}

# Adjust each product independently ({INACTIVITY_DAYS_MIN}-{INACTIVITY_DAYS_MAX} days).
[inactivity_days]
{}

[policies]
new_hire_grace_days = {hire}
new_paid_seat_grace_days = {paid}
guest_handling = "{guests}"
protect_admins = true
protected_users = []
apply_upgrades = false
apply_downgrades = false

# For optional billing estimates, see [billing] in examples/seatwise.toml.
"#,
        windows.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuestHandling;

    #[test]
    fn guided_setup_reprompts_out_of_range_values_and_keeps_safety_defaults() {
        let mut answers = &b"1\n120\n\n366\n0\n9\n2\n"[..];
        let mut ui = Terminal {
            input: Some(&mut answers),
            out: &mut Vec::new(),
            color: false,
        };
        let config = Config::from_toml_str(&guided_policy(&mut ui).unwrap()).unwrap();
        assert_eq!(config.mode(), crate::ManagementMode::AuditOnly);
        assert!(config.safety().dry_run());
        for product in Product::ALL {
            assert_eq!(config.inactivity_days().for_product(product), 120);
        }
        assert_eq!(config.policies().new_hire_grace_days(), 30);
        assert_eq!(config.policies().new_paid_seat_grace_days(), 0);
        assert_eq!(config.policies().guest_handling(), GuestHandling::Exclude);
        assert!(config.policies().protect_admins());
    }
}
