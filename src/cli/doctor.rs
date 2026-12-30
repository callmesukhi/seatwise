//! Offline checks. A valid discovery policy isn't necessarily ready for a live preview.

use std::path::Path;

use jiff::civil::Date;

use super::{AnsiColor, Result, Terminal, activity, gap_text, load_people, open_csv};
use crate::people::{fresh_export, today};
use crate::{ChangeDirection, Config, FigmaPlan, ManagementMode, People};

pub(super) fn run(
    ui: &mut Terminal<'_>,
    config: &Config,
    csv: Option<&Path>,
    as_of: Option<Date>,
) -> Result<()> {
    let ok = ui.style(AnsiColor::Green);
    writeln!(
        ui.out,
        "{ok}Configuration valid{ok:#}  |  {}  |  read-only",
        config.mode()
    )?;
    readiness(ui, config)?;
    let Some(csv) = csv else {
        writeln!(
            ui.out,
            "To check an export, add its CSV path to this command."
        )?;
        return Ok(());
    };
    let people = load_people(csv, open_csv(csv)?)?;
    writeln!(
        ui.out,
        "People CSV: {} imported, {} quarantined",
        people.rows().len(),
        people.quarantined().len()
    )?;
    if let Some(date) = as_of {
        activity::check_date(config, date)?;
        if fresh_export(date, today()) {
            writeln!(ui.out, "Declared export date {date} UTC is fresh.")?;
        } else {
            writeln!(
                ui.out,
                "Declared export date {date} UTC is outside the window for monthly review, scheduling, plans and approval."
            )?;
        }
        if config.activity.is_some() {
            writeln!(
                ui.out,
                "Activity extract: organization and through date match."
            )?;
        }
        directory_coverage(ui, config, &people, date)?;
    } else if config.directory.len() > 0 {
        writeln!(
            ui.out,
            "Add --as-of YYYY-MM-DD to check export-day directory coverage."
        )?;
    }
    let mut issues = 0;
    for gap in people.header().activity_gaps() {
        writeln!(ui.out, "  Header: {}", gap_text(&gap))?;
        issues += 1;
    }
    for row in people.quarantined() {
        writeln!(ui.out, "  Record {}: {}", row.record, row.reason)?;
        issues += 1;
    }
    for row in people.rows() {
        for gap in &row.gaps {
            writeln!(ui.out, "  Record {}: {}", row.record, gap_text(gap))?;
            issues += 1;
        }
    }
    if issues > 0 {
        return Err(format!("import issues: {issues}. Check the records listed above.").into());
    }
    writeln!(
        ui.out,
        "{ok}No import problems found.{ok:#} Use `audit` to evaluate activity."
    )?;
    Ok(())
}

fn readiness(ui: &mut Terminal<'_>, config: &Config) -> Result<()> {
    let policies = config.policies();
    if config.directory.len() > 0 {
        writeln!(ui.out, "Directory CSV: {} records", config.directory.len())?;
    } else if !policies.protected_groups().is_empty()
        || !policies.minimum_seat_by_department().is_empty()
    {
        writeln!(
            ui.out,
            "Organization rules need --directory. Missing evidence requires review."
        )?;
    }
    let mode = config.mode();
    if mode == ManagementMode::AuditOnly {
        return Ok(());
    }
    writeln!(
        ui.out,
        "Offline only: credentials, live access and seat ownership not verified."
    )?;
    if config.figma_plan() != Some(FigmaPlan::Enterprise) {
        writeln!(
            ui.out,
            "Live integrations require commercial Figma Enterprise. Use offline audits."
        )?;
        return Ok(());
    }
    if config.directory.len() == 0 {
        writeln!(
            ui.out,
            "If SCIM omits email verification, supply an independent verified ID with --directory."
        )?;
    }
    if matches!(mode, ManagementMode::FigmaDirect | ManagementMode::Hybrid) {
        match config.figma_direct() {
            Some(direct) if direct.allowed_user_ids().is_empty() => {
                writeln!(
                    ui.out,
                    "Figma Direct: empty allowed_user_ids; no changes authorized."
                )?;
            }
            Some(direct) => writeln!(
                ui.out,
                "Figma Direct: IDs on the allowlist: {}.",
                direct.allowed_user_ids().len()
            )?,
            None if mode == ManagementMode::FigmaDirect => {
                writeln!(
                    ui.out,
                    "Figma Direct: configure [figma_direct] with a tenant_id."
                )?;
            }
            None => {}
        }
    }
    if matches!(
        mode,
        ManagementMode::IdentityProvider | ManagementMode::Hybrid
    ) {
        if mode == ManagementMode::IdentityProvider
            && config.okta().is_none()
            && config.entra().is_none()
            && config.providers().is_empty()
        {
            writeln!(
                ui.out,
                "Configure [okta], [entra] or a comparison-only [providers.NAME]."
            )?;
        }
        let managed = [
            config.okta().map(|v| ("okta", Some(v.groups().is_some()))),
            config
                .entra()
                .map(|v| ("entra", Some(v.groups().is_some()))),
        ];
        let readers = config.providers().keys().map(|kind| (kind.as_str(), None));
        for (name, mapped) in managed.into_iter().flatten().chain(readers) {
            match mapped {
                Some(true) => writeln!(ui.out, "{name}: four group IDs configured.")?,
                Some(false) => writeln!(
                    ui.out,
                    "{name}: review `seatwise {name} groups` and set [{name}.groups] before preview."
                )?,
                None => writeln!(ui.out, "{name}: comparison only. No group or seat changes.")?,
            }
            if mode == ManagementMode::Hybrid {
                let count = config.ownership.values().filter(|v| *v == name).count();
                writeln!(ui.out, "Hybrid: {count} Figma IDs routed to {name}.")?;
            }
        }
    }
    if mode == ManagementMode::Hybrid {
        writeln!(
            ui.out,
            "Unassigned IDs are report-only. Check one owner per batch."
        )?;
    }
    if config.figma_direct().is_some() || config.okta().is_some() || config.entra().is_some() {
        writeln!(
            ui.out,
            "Approval policy: dry_run = {}, apply_upgrades = {}, apply_downgrades = {}, limit {}.",
            config.safety().dry_run(),
            policies.may_apply(ChangeDirection::Upgrade),
            policies.may_apply(ChangeDirection::Downgrade),
            config.safety().max_changes_per_run()
        )?;
        if !config.safety().dry_run() {
            writeln!(
                ui.out,
                "Dry run is OFF. Restore it outside an approved change window."
            )?;
        }
    }
    Ok(())
}

pub(super) fn directory_coverage(
    ui: &mut Terminal<'_>,
    config: &Config,
    people: &People,
    date: Date,
) -> Result<()> {
    if config.directory.len() == 0 {
        return Ok(());
    }
    let mut bound = 0;
    let mut unassigned = 0;
    let mut groups = 0;
    let mut departments = 0;
    for person in people.rows() {
        if let Some(id) = config.directory.verified_id(&person.email, date) {
            bound += 1;
            if config.mode() == ManagementMode::Hybrid && config.owner_for(id).is_none() {
                unassigned += 1;
            }
        }
        let record = config.directory.entry(&person.email, date);
        groups += usize::from(record.is_none_or(|e| e.groups.is_none()));
        departments += usize::from(record.is_none_or(|e| e.department.is_none()));
    }
    writeln!(
        ui.out,
        "  {bound} with verified export-day directory IDs, {} without",
        people.rows().len() - bound
    )?;
    if unassigned > 0 {
        writeln!(
            ui.out,
            "  Verified IDs without a hybrid owner (report-only): {unassigned}"
        )?;
    }
    if !config.policies().protected_groups().is_empty() && groups > 0 {
        writeln!(ui.out, "  Missing export-day group evidence: {groups}")?;
    }
    if !config.policies().minimum_seat_by_department().is_empty() && departments > 0 {
        writeln!(
            ui.out,
            "  Missing export-day department evidence: {departments}"
        )?;
    }
    Ok(())
}
