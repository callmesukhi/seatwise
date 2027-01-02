//! Rehearse scheduled inputs without writing a report or exposing raw diagnostics.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use super::{
    Coverage, Inventory, ReportDetails, Result, ScheduleFiles, Terminal, collect, consolidate, load,
};
use crate::apps::portfolio::{CheckBlocker, InputStatus as Status, ROOT, ScheduledCheck};
use crate::cli::apps::profile_keys;
use crate::people::today;

impl Status {
    fn message(&self, key: &str) -> String {
        match self {
            Self::Checked => "Inputs checked.",
            Self::Attention => "Inputs checked. Review findings or a renewal notice.",
            Self::InputOnly => "Fresh file found. Fix the blockers before checking its contents.",
            Self::InvalidProfile => return format!("Check the profile TOML with `seatwise app check {key}`."),
            Self::MissingSource => return format!("Save a dated CSV or inbox with `seatwise app edit {key}`."),
            Self::InboxUnavailable => return format!(
                "Check inbox access and filenames. Deliver a fresh export with `seatwise app deliver {key} --csv FILE --as-of YYYY-MM-DD`."
            ),
            Self::InvalidDate => {
                "Check the profile's scheduled day and any required date. Use today or yesterday UTC."
            }
            Self::Unreadable => "Check the saved inventory file and read permissions.",
            Self::InvalidEvidence => {
                "Check the inventory, policy, dependencies and overlapping subscriptions with `seatwise audit --all`."
            }
            Self::CountMismatch => "Inventory counts changed. Verify the complete roster against the trusted summary.",
            Self::UnresolvedOwnership => "Check independent grants with `seatwise app ownership --all`.",
            Self::UnidentifiedAssignments => "Bind the vendor account and verify stable user_id values for all assignments.",
            Self::UnboundGrant => "Use directory or bound-flat evidence for every assignment, not email-only grants.",
            Self::IncompleteFigma => "Bind a numeric tenant, save a verified directory and check membership, paid assignment dates and protections.",
            Self::RosterMismatch => "Saved roster pin mismatch. Verify this subscription's complete assignments independently.",
        }
        .to_owned()
    }
}

pub(in crate::cli::apps) fn check_all(
    ui: &mut Terminal<'_>,
    json: bool,
    schedule: ScheduleFiles<'_>,
    roster_key: Option<&str>,
) -> Result<ExitCode> {
    let ScheduleFiles {
        expected_date: expected,
        reference,
        require_ownership,
        pins,
    } = schedule;
    let date = today();
    let keys = profile_keys(Path::new(ROOT))?;
    if keys.is_empty() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let mut coverage = Coverage {
        checks: super::ScheduleChecks::new(require_ownership, pins)?,
        ..Coverage::default()
    };
    let mut checks = BTreeMap::new();
    let mut profiles = Vec::new();
    for key in keys {
        match load(&key) {
            Ok(profile) => profiles.push((key, profile)),
            Err(_) => {
                checks.insert(key, Status::InvalidProfile);
            }
        }
    }
    let roster = if let Some(key) = roster_key {
        let (_, profile) = profiles
            .iter()
            .find(|(k, _)| k == key)
            .ok_or("unknown or invalid roster profile; check `seatwise app list`")?;
        Some((key, profile))
    } else {
        None
    };
    let guard = reference
        .filter(|_| checks.is_empty())
        .map(|r| super::schedule_guard(r, date, &profiles))
        .transpose()?;
    let changed = guard.as_ref().is_some_and(|g| !g.scope.matches());
    // Ownership checks read all configured grant sources. Never evaluate
    // against a partial set of profile declarations or a failed join's indexes.
    let mut can_evaluate = checks.is_empty() && !changed;
    let mut summaries = Vec::new();
    for (key, profile) in &profiles {
        let inventory = match Inventory::read(profile, date, profile.scheduled_window(expected)) {
            Ok(input) => input,
            Err((status, _)) => {
                checks.insert(key.clone(), status);
                continue;
            }
        };
        if !can_evaluate {
            checks.insert(key.clone(), Status::InputOnly);
            continue;
        }
        // Every linked profile is checked in its own right here. Attribute
        // roster drift to the add-on, not to the first base that uses it.
        coverage
            .checks
            .track_roster(profile, roster_key == Some(key.as_str()));
        let Ok((entry, _)) = collect(
            (key, profile),
            &mut coverage,
            &inventory,
            None,
            ReportDetails::Summary,
        ) else {
            can_evaluate = false;
            checks.insert(key.clone(), Status::InvalidEvidence);
            continue;
        };
        let status = ScheduledCheck::status(&entry, date, guard.as_ref(), &coverage.checks)?;
        checks.insert(key.clone(), status);
        summaries.push(entry.summary);
    }

    let scheduled_attention = if changed {
        Err(CheckBlocker::Scope)
    } else if summaries.len() != checks.len() {
        Err(CheckBlocker::Inputs)
    } else {
        consolidate(summaries.iter())
            .map_err(|_| CheckBlocker::Totals)
            .and_then(|(_, total)| ScheduledCheck::attention(&checks, &total, &coverage.checks))
    };
    let report = ScheduledCheck::new(
        date,
        checks,
        guard,
        reference.map(|(_, counts)| counts),
        &coverage.checks,
        scheduled_attention,
        roster,
    )?;
    if json {
        writeln!(ui.out, "{}", report.json())?;
    } else {
        writeln!(ui.out, "Scheduled audit inputs | {date} UTC")?;
        if let Some(scope) = &report.scope {
            writeln!(
                ui.out,
                "Subscriptions: {} missing, {} unexpected.",
                scope.missing, scope.unexpected
            )?;
        }
        for (key, status) in &report.profiles {
            writeln!(ui.out, "{key} | {}", status.message(key))?;
        }
        if let Some(pin) = &report.mapped_pin {
            writeln!(
                ui.out,
                "Private mapped assignment SHA-256 (excludes Figma): {pin}"
            )?;
        }
        if let Some(pin) = &report.ownership_pin {
            writeln!(
                ui.out,
                "Private mapped assignment and grant SHA-256 (excludes Figma): {pin}"
            )?;
        }
        if let Some(pin) = &report.figma_pin {
            writeln!(
                ui.out,
                "Private Figma assignment and protection SHA-256: {pin}"
            )?;
        }
        if let Some(pin) = &report.settings_pin {
            writeln!(ui.out, "Private portfolio settings SHA-256: {pin}")?;
        }
        if let (Some(key), Some(pin)) = (&report.roster_profile, &report.roster_pin) {
            writeln!(
                ui.out,
                "Private roster for {key}. Verify the full assignments independently before saving with `seatwise app edit {key}` (setting 21).\nRoster pin: {pin}"
            )?;
        }
        let outcome = match scheduled_attention {
            Ok(true) => "Ready to audit. Expect findings, a due notice or withheld pricing.",
            Ok(false) => "Ready to audit.",
            Err(CheckBlocker::Scope) => {
                "Blocked. Compare configured applications and workspaces with the trusted summary."
            }
            Err(CheckBlocker::Counts) => {
                "Blocked. Check for incomplete exports or changes in assigned licenses."
            }
            Err(CheckBlocker::Ownership) => {
                "Blocked. Require at least one mapped profile and reconcile all mapped grants. Check Figma separately."
            }
            Err(CheckBlocker::Assignments) => {
                "Blocked. Verify the mapped accounts, user IDs and licenses before accepting a new pin. Figma is separate."
            }
            Err(CheckBlocker::GrantContinuity) => {
                "Blocked. Verify mapped assignments, authorities, subjects, grant IDs and required provider bindings against the reviewed sources. Compare later grant CSVs with `app check-grants --reference-as-of` or Entra/Okta reports with `app compare-provider --candidate-as-of`."
            }
            Err(CheckBlocker::FigmaContinuity) => {
                "Blocked. Verify every Figma tenant, People export, saved directory and protection policy against the reviewed sources."
            }
            Err(CheckBlocker::Settings) => {
                "Blocked. Review profile settings, Figma policies, shared agreements and version changes before replacing the settings pin."
            }
            Err(CheckBlocker::Totals) => "Blocked. Check combined totals and shared agreements.",
            Err(CheckBlocker::Inputs) => {
                "Blocked. Correct the inputs and check all profiles again."
            }
        };
        writeln!(ui.out, "{outcome} No report written or access changed.")?;
    }
    Ok(if report.ready() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}
