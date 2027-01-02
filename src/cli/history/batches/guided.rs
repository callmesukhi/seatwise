//! Collect or check private evidence without opening a provider session.

use std::process::ExitCode;

use super::{BatchInputs, CaptureObservations, CheckReceipt, Result, Terminal};
use crate::receipts::PilotCase;

fn ask<const N: usize>(ui: &mut Terminal<'_>, questions: [&str; N]) -> Result<Option<[String; N]>> {
    let mut answers = questions.map(|_| String::new());
    for (question, answer) in questions.into_iter().zip(&mut answers) {
        *answer = ui.prompt(question)?;
        if answer.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(answers))
}

pub(in crate::cli) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step("Figma Direct, Okta or Entra. Offline only. Use independently saved digests. Enter cancels.")?;
    writeln!(
        ui.out,
        "  1  Check a receipt without a saved plan (v1 approval)\n  2  Check a receipt against its plan (v2 approval)\n  3  Save new Figma observations for a plan-backed batch\n  4  Recheck saved observations and both rosters\n  5  Recheck both rosters plus Okta or Entra assignments\n  6  Reproduce the original audit decisions for the full plan\n  7  Check one pilot move against all required evidence"
    )?;
    let choice = ui.prompt("Choose a task:")?;
    let pilot = match choice.as_str() {
        "" => return Ok(()),
        "1" | "2" | "3" | "4" | "5" | "6" => None,
        "7" => loop {
            let case = ui.prompt(
                "Expected provider and seats (figma_direct, okta or entra; e.g. okta:Full:View):",
            )?;
            if case.is_empty() {
                return Ok(());
            }
            match case.parse::<PilotCase>() {
                Ok(case) => break Some(case),
                Err(message) => writeln!(ui.out, "{message}. Try again or press Enter to cancel.")?,
            }
        },
        _ => return Err("choose 1, 2, 3, 4, 5, 6 or 7".into()),
    };
    let Some([snapshot, snapshot_sha256, receipt, receipt_sha256]) = ask(
        ui,
        [
            "Original pre-change snapshot JSON:",
            "Snapshot SHA-256:",
            "Final execution receipt JSONL:",
            "Receipt SHA-256:",
        ],
    )?
    else {
        return Ok(());
    };
    let inputs = BatchInputs {
        snapshot: snapshot.into(),
        snapshot_sha256,
        receipt: receipt.into(),
        receipt_sha256,
    };
    let (plan, plan_sha256) = if choice != "1" {
        let Some([plan, pin]) = ask(ui, ["Original full plan JSON:", "Plan SHA-256:"])? else {
            return Ok(());
        };
        if matches!(choice.as_str(), "3" | "4" | "5" | "7") {
            ui.step("Include before.csv, before-directory.csv, after.csv and after-directory.csv. Use complete exports from one Figma tenant.")?;
            if choice == "3" {
                return capture(ui, inputs, plan, pin);
            }
        }
        (Some(plan.into()), Some(pin))
    } else {
        (None, None)
    };
    let mut check = CheckReceipt {
        inputs,
        plan,
        plan_sha256,
        observed: None,
        observed_sha256: None,
        idp_observed: None,
        idp_sha256: None,
        policy: Default::default(),
        pilot,
        json: false,
    };
    if choice == "6" || pilot.is_some() {
        let Some([policy, people, directory]) = ask(
            ui,
            [
                "Original seatwise.toml:",
                "Original People CSV:",
                "Directory CSV used at preview (- if none):",
            ],
        )?
        else {
            return Ok(());
        };
        check.policy.original_policy = Some(policy.into());
        check.policy.original_people = Some(people.into());
        if directory != "-" {
            check.policy.original_directory = Some(directory.into());
            let Some([activity]) = ask(ui, ["Activity Logs JSON used at preview (- if none):"])?
            else {
                return Ok(());
            };
            if activity != "-" {
                check.policy.original_activity = Some(activity.into());
            }
        }
    }
    if matches!(choice.as_str(), "4" | "5" | "7") {
        let Some([dir, pin]) = ask(
            ui,
            [
                "Private evidence directory:",
                "Retained observations.json SHA-256:",
            ],
        )?
        else {
            return Ok(());
        };
        check.observed = Some(dir.into());
        check.observed_sha256 = Some(pin);
    }
    if choice == "5" || pilot.is_some_and(PilotCase::requires_idp) {
        let Some([path, pin]) = ask(
            ui,
            [
                "Independent IdP observations JSON for all previewed users:",
                "Retained IdP observations SHA-256:",
            ],
        )?
        else {
            return Ok(());
        };
        check.idp_observed = Some(path.into());
        check.idp_sha256 = Some(pin);
    }
    if check.run(ui)? != ExitCode::SUCCESS {
        ui.step("Investigate the unresolved outcomes before any further changes.")?;
    }
    Ok(())
}

fn capture(
    ui: &mut Terminal<'_>,
    inputs: BatchInputs,
    plan: String,
    plan_sha256: String,
) -> Result<()> {
    ui.step("Use trusted original files at collection. Confirm totals in the admin view, not by counting CSV rows.")?;
    let Some([dir, figma_tenant_id, observed_at, before, after]) = ask(
        ui,
        [
            "Private evidence directory:",
            "Figma tenant ID:",
            "Actual post-batch observation time (UTC YYYY-MM-DDTHH:MM:SSZ):",
            "Original population including admins and guests:",
            "Observed population including admins and guests:",
        ],
    )?
    else {
        return Ok(());
    };
    let _ = CaptureObservations {
        inputs,
        plan: plan.into(),
        plan_sha256,
        observed: dir.into(),
        figma_tenant_id,
        observed_at,
        before_count: before.parse()?,
        after_count: after.parse()?,
        json: false,
    }
    .run(ui, true)?;
    Ok(())
}
