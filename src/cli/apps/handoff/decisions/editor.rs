//! Offline reviewer side. Only the operator has the audit and evidence.

use std::io::Write;
use std::path::Path;

use super::{Decision, DecisionSheet, Result, Terminal, digest, read_artifact, read_sheet};
use crate::apps::portfolio::decisions::DecisionCounts;
use crate::cli::write_private_file;

pub(super) fn save_sheet(ui: &mut Terminal<'_>, path: &Path, sheet: &DecisionSheet) -> Result<()> {
    if !path.extension().is_some_and(|e| e == "json") {
        return Err("choose a new .json file for the decision sheet".into());
    }
    let (bytes, pin) = sheet.export()?;
    write_private_file(path, "decision sheet", |mut file| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    })?;
    writeln!(ui.out, "Saved sheet SHA-256: {pin}")?;
    Ok(())
}

pub(super) fn display_counts(ui: &mut Terminal<'_>, counts: &DecisionCounts) -> Result<()> {
    writeln!(
        ui.out,
        "{} pending | {} declined | {} accepted without access loss | {} accepted with access loss",
        counts.pending, counts.declined, counts.accepted, counts.accepted_access_loss
    )?;
    Ok(())
}

pub(in crate::cli) fn check_response(
    ui: &mut Terminal<'_>,
    original: &Path,
    original_pin: &str,
    reply: &Path,
    reply_pin: &str,
    json: bool,
) -> Result<()> {
    let (sent, _) = read_sheet(original, Some(original_pin))?;
    let (returned, _) = read_sheet(reply, Some(reply_pin))?;
    let counts = sent.check_response(&returned)?;
    let newly_recorded = sent.counts().pending - counts.pending;
    if json {
        let result = serde_json::json!({
            "kind": "decision_reply_check", "version": 1,
            "newly_recorded": newly_recorded, "counts": counts,
        });
        writeln!(ui.out, "{result}")?;
    } else {
        display_counts(ui, &counts)?;
        writeln!(
            ui.out,
            "{newly_recorded} newly recorded. Reply matches the original proposals and prior decisions. Audit and approval not verified."
        )?;
    }
    Ok(())
}

pub(in crate::cli) fn guided_editor(ui: &mut Terminal<'_>) -> Result<()> {
    let path =
        ui.prompt("Private decision sheet JSON, :check to compare a reply (Enter to cancel):")?;
    match path.as_str() {
        "" => return Ok(()),
        ":check" => (),
        _ => return edit(ui, Path::new(&path), None),
    }
    let original = ui.prompt("Original sheet sent (Enter to cancel):")?;
    if original.is_empty() {
        return Ok(());
    }
    let original_pin = ui.prompt("Retained original SHA-256 (Enter to cancel):")?;
    if original_pin.is_empty() {
        return Ok(());
    }
    let reply = ui.prompt("Returned decision sheet (Enter to cancel):")?;
    if reply.is_empty() {
        return Ok(());
    }
    let reply_pin = ui.prompt("Independently confirmed reply SHA-256 (Enter to cancel):")?;
    if reply_pin.is_empty() {
        return Ok(());
    }
    check_response(
        ui,
        Path::new(&original),
        &original_pin,
        Path::new(&reply),
        &reply_pin,
        false,
    )
}

pub(in crate::cli) fn edit(
    ui: &mut Terminal<'_>,
    path: &Path,
    expected: Option<&str>,
) -> Result<()> {
    if ui.input.is_none() {
        return Err("decide requires an interactive terminal".into());
    }
    let (mut sheet, original) = read_sheet(path, expected)?;
    writeln!(ui.out, "Input sheet SHA-256: {original}")?;
    let counts = sheet.counts();
    display_counts(ui, &counts)?;
    let pending = counts.pending;
    if pending == 0 {
        writeln!(ui.out, "No pending decisions. Nothing saved.")?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "Compare the sheet digest with the sender through a trusted channel. Completed decisions carry over unchanged.\nMatch each proposal to independent evidence. Recording a decision does not authorize a change."
    )?;
    if !ui.confirm("Does the digest match the expected review sheet?", false)?
        || !review_pending(ui, &mut sheet, pending)?
    {
        writeln!(ui.out, "No decision sheet saved.")?;
        return Ok(());
    }
    let counts = sheet.counts();
    display_counts(ui, &counts)?;
    if counts.pending == pending {
        writeln!(ui.out, "No new decisions. Nothing saved.")?;
        return Ok(());
    }
    let dest = ui.prompt("New private response (.json, Enter to discard edits):")?;
    if dest.is_empty() {
        writeln!(ui.out, "No decision sheet saved.")?;
        return Ok(());
    }
    if digest(&read_artifact(path, "decision sheet", 64)?) != original {
        return Err("decision sheet changed during review; start again".into());
    }
    save_sheet(ui, Path::new(&dest), &sheet)?;
    writeln!(
        ui.out,
        "Return the private copy to the operator for rechecking. No changes authorized or applied."
    )?;
    Ok(())
}

fn review_pending(
    ui: &mut Terminal<'_>,
    sheet: &mut DecisionSheet,
    pending: usize,
) -> Result<bool> {
    let mut position = 0;
    for index in 0..sheet.items().len() {
        let item = &sheet.items()[index];
        if item.decision != Decision::Pending {
            continue;
        }
        position += 1;
        let p = &item.proposal;
        ui.step(&format!(
            "\nPending {position} of {pending}: {} record {} (owner: {:?})",
            p.profile, p.record, p.owner
        ))?;
        write!(ui.out, "{}: {}", p.license, p.action.key())?;
        if let Some(target) = &p.target {
            write!(ui.out, " to {target}")?;
        }
        writeln!(ui.out)?;
        let accept = if p.access_loss_review {
            "Type access-loss to accept separately reviewed application access loss"
        } else {
            "[a] Accept"
        };
        let prompt = format!("{accept}  [d] Decline  [Enter] Skip  [f] Finish  [q] Discard:");
        let decision = loop {
            match ui.prompt(&prompt)?.to_ascii_lowercase().as_str() {
                "" => break Decision::Pending,
                "d" => break Decision::Declined,
                "a" if !p.access_loss_review => break Decision::Accepted,
                "access-loss" if p.access_loss_review => break Decision::AcceptedAccessLoss,
                "f" => return Ok(true),
                "q" => return Ok(false),
                _ => writeln!(ui.out, "Use one of the listed choices.")?,
            }
        };
        if decision == Decision::Pending {
            continue;
        }
        let (profile, record) = (p.profile.clone(), p.record);
        loop {
            let reference =
                ui.prompt("Private case key, e.g. review-42 (Enter to leave pending):")?;
            if reference.is_empty() {
                break;
            }
            match sheet.record(&profile, record, decision, Some(&reference)) {
                Ok(()) => break,
                Err(error) => writeln!(ui.out, "{error}")?,
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn review(answers: &str) -> (DecisionSheet, String, bool) {
        let file = json!({
            "kind":"manual_review_decisions", "version":1, "audit_sha256":"ab".repeat(32),
            "items":[
                {"proposal":{"profile":"east","record":2,"license":"pro","target":"basic","action":"downgrade","owner":"manual","access_loss_review":false},"decision":"declined","reference":"private-1"},
                {"proposal":{"profile":"east","record":3,"license":"pro","target":"basic","action":"downgrade","owner":"manual","access_loss_review":false},"decision":"pending","reference":null},
                {"proposal":{"profile":"west","record":2,"license":"paid","target":null,"action":"suspend","owner":"okta","access_loss_review":true},"decision":"pending","reference":null}
            ]
        });
        let mut sheet = DecisionSheet::parse(file.to_string().as_bytes()).unwrap();
        let mut screen = Vec::new();
        let mut input = answers.as_bytes();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        let pending = sheet.counts().pending;
        let save = review_pending(&mut ui, &mut sheet, pending).unwrap();
        (sheet, String::from_utf8(screen).unwrap(), save)
    }

    #[test]
    fn resume_preserves_completed_cases_and_requires_a_distinct_access_loss_choice() {
        let (sheet, log, save) =
            review("access-loss\na\nbad@example.com\nprivate-2\na\naccess-loss\nprivate-3\n");
        assert!(save && log.contains("east record 3") && log.contains("west record 2"));
        assert!(!log.contains("east record 2") && !log.contains("private-") && !log.contains('@'));
        assert_eq!(sheet.items()[0].reference.as_deref(), Some("private-1"));
        assert_eq!(sheet.items()[1].decision, Decision::Accepted);
        assert_eq!(sheet.items()[2].decision, Decision::AcceptedAccessLoss);
        assert_eq!(sheet.items()[2].reference.as_deref(), Some("private-3"));
    }

    #[test]
    fn blank_answers_do_not_accept_and_partial_review_can_be_discarded() {
        let (sheet, _, save) = review("a\n\n\n");
        assert!(
            save && sheet.items()[1..]
                .iter()
                .all(|i| i.decision == Decision::Pending)
        );
        let (sheet, _, save) = review("d\ncase-1\nf\n");
        assert!(save && sheet.items()[1].decision == Decision::Declined);
        assert_eq!(sheet.items()[2].decision, Decision::Pending);
        assert!(!review("a\ncase-1\nq\n").2);
    }
}
