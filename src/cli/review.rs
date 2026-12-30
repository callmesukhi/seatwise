use std::io;
use std::path::Path;

use super::{AnsiColor, ReportDetails, Result, Show, Terminal, export, gap_text};
use crate::report::{Impact, Report, Summary};
use crate::{Decision, Recommendation};

pub(super) fn display(
    ui: &mut Terminal<'_>,
    report: &Report,
    show: Option<Show>,
    path: Option<&Path>,
    level: ReportDetails,
) -> Result<()> {
    summary(ui, &report.summary)?;
    if let Some(path) = path {
        export::save(path, report, level)?;
        writeln!(ui.out, "Report saved.")?;
    }
    match show {
        Some(Show::Summary) => {}
        Some(group) => details(ui, &report.records, group, false)?,
        None if ui.input.is_some() && path.is_none() => {
            writeln!(
                ui.out,
                "\nIndividual details include email addresses and activity."
            )?;
            loop {
                let answer =
                    ui.prompt("[c] Changes  [r] Reviews  [k] Keeps  [e] Export  [q/Enter] Quit:")?;
                let group = match answer.to_ascii_lowercase().as_str() {
                    "" | "q" => break,
                    "c" => Show::Changes,
                    "r" => Show::Reviews,
                    "k" => Show::Keeps,
                    "e" => {
                        guided_export(ui, report)?;
                        continue;
                    }
                    _ => {
                        writeln!(ui.out, "  Choose c, r, k, e or q.")?;
                        continue;
                    }
                };
                details(ui, &report.records, group, true)?;
            }
        }
        None => {}
    }
    Ok(())
}

pub(super) fn summary(ui: &mut Terminal<'_>, s: &Summary) -> io::Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    let warn = ui.style(AnsiColor::Yellow);
    let ok = ui.style(AnsiColor::Green);
    writeln!(
        ui.out,
        "{accent}Seat audit{accent:#}  |  {} UTC  |  Read-only",
        s.as_of
    )?;
    writeln!(
        ui.out,
        "{} audited, {} excluded, {} quarantined\n",
        s.audited, s.excluded, s.quarantined
    )?;
    writeln!(
        ui.out,
        "{accent}{:>5}{accent:#}  Proposed changes",
        s.changes
    )?;
    for t in &s.transitions {
        writeln!(
            ui.out,
            "       {:>4}  {} -> {}",
            t.count, t.current, t.target
        )?;
    }
    writeln!(ui.out, "{warn}{:>5}{warn:#}  Manual reviews", s.reviews)?;
    writeln!(ui.out, "{ok}{:>5}{ok:#}  Keep current seat", s.keeps)?;
    for group in s.usage.iter().take(2) {
        writeln!(
            ui.out,
            "  {}: {} of {} paid seats with recent activity (including views)",
            group.population,
            group.paid_active,
            group.paid()
        )?;
    }
    if s.changes > 0 {
        writeln!(
            ui.out,
            "  {} proposals without confirmed SCIM provisioning. Projections include all proposals, not just automated changes.",
            s.non_scim_changes
        )?;
    }
    if let Some(reason) = &s.limitation {
        writeln!(ui.out, "\n{warn}{reason}{warn:#}")?;
    }
    if let Some(b) = &s.billing {
        let note = match b.impact {
            Impact::Prepaid { .. } => {
                writeln!(ui.out, "\n{accent}Prepaid estimate{accent:#}")?;
                writeln!(
                    ui.out,
                    "  Seat     Assigned  Projected  Purchased  Unused now  Reusable after  Extra"
                )?;
                for row in &s.seats {
                    if let Some(c) = &row.capacity {
                        writeln!(
                            ui.out,
                            "  {:<6} {:>10} {:>10} {:>10} {:>11} {:>15} {:>6}",
                            row.seat.as_str(),
                            row.assigned,
                            row.projected,
                            c.purchased,
                            c.unused_now,
                            c.reusable_after,
                            c.additional_needed
                        )?;
                    }
                }
                writeln!(ui.out)?;
                export::PREPAID_NOTE
            }
            Impact::PerAssignment { .. } => {
                writeln!(ui.out, "\n{accent}Pay-per-assignment estimate{accent:#}")?;
                export::ASSIGNMENT_NOTE
            }
        };
        for (label, value) in export::amounts(b) {
            writeln!(ui.out, "  {label:<38} {value:>16}")?;
        }
        writeln!(ui.out, "  {note}")?;
    }
    writeln!(ui.out, "\nNo seats changed.")?;
    if s.quarantined > 0 || s.activity_gaps {
        writeln!(
            ui.out,
            "{warn}Check the export:{warn:#} run `seatwise doctor <CSV>` for import issues."
        )?;
    }
    Ok(())
}

fn guided_export(ui: &mut Terminal<'_>, report: &Report) -> Result<()> {
    let path = ui.prompt("New report path (.html, .csv, .json, .md, .xlsx) [Enter to cancel]:")?;
    if path.is_empty() {
        writeln!(ui.out, "  Cancelled. No report written.")?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "  Detailed reports include individual decisions and activity evidence."
    )?;
    let level = loop {
        let choice =
            ui.prompt("[s/Enter] Totals only  [r] CSV records  [e] Records with emails:")?;
        match choice.to_ascii_lowercase().as_str() {
            "" | "s" => break ReportDetails::Summary,
            "r" => break ReportDetails::Records,
            "e" => break ReportDetails::Emails,
            _ => writeln!(ui.out, "  Choose s, r or e.")?,
        }
    };
    match export::save(Path::new(&path), report, level) {
        Ok(()) => writeln!(ui.out, "  Report saved.")?,
        Err(error) => writeln!(ui.out, "  Report not saved: {error}")?,
    }
    Ok(())
}

fn details(
    ui: &mut Terminal<'_>,
    records: &[(usize, Recommendation)],
    group: Show,
    browse: bool,
) -> Result<()> {
    let title = match group {
        Show::Changes => "Proposed changes",
        Show::Reviews => "Manual reviews",
        Show::Keeps => "Keep current seat",
        Show::All => "All recommendations",
        Show::Summary => return Ok(()),
    };
    let selected: Vec<_> = records
        .iter()
        .map(|(_, rec)| rec)
        .filter(|rec| match group {
            Show::Changes => rec.proposed_change().is_some(),
            Show::Reviews => rec.needs_human_review(),
            Show::Keeps => matches!(rec.decision(), Decision::Keep { .. }),
            Show::All => true,
            Show::Summary => false,
        })
        .collect();
    if selected.is_empty() {
        writeln!(ui.out, "  No recommendations in this group.")?;
        return Ok(());
    }

    const PAGE: usize = 5;
    let mut start = 0;
    loop {
        let end = if browse {
            (start + PAGE).min(selected.len())
        } else {
            selected.len()
        };
        if browse {
            ui.step(&format!(
                "\n{title}  |  {}-{} of {}",
                start + 1,
                end,
                selected.len()
            ))?;
        }
        for rec in &selected[start..end] {
            explanation(ui, rec)?;
        }
        if !browse || selected.len() <= PAGE {
            break;
        }
        start = loop {
            let answer = ui.prompt("[n] Next  [p] Previous  [Enter] Back to groups:")?;
            match answer.to_ascii_lowercase().as_str() {
                "n" if end < selected.len() => break end,
                "p" if start > 0 => break start - PAGE,
                "" | "b" => return Ok(()),
                "n" | "p" => writeln!(ui.out, "  No more pages in that direction.")?,
                _ => writeln!(ui.out, "  Use n, p or Enter.")?,
            }
        };
    }
    Ok(())
}

fn explanation(ui: &mut Terminal<'_>, rec: &Recommendation) -> io::Result<()> {
    let user = rec.user().as_str().escape_debug();
    let seat = rec.current_seat();
    let accent = ui.style(AnsiColor::Cyan);
    write!(ui.out, "\n  {accent}{user}{accent:#}  |  ")?;
    match rec.decision() {
        Decision::Change { change, confidence } => {
            writeln!(
                ui.out,
                "{seat} -> {}  |  {confidence:?} confidence",
                change.target()
            )?;
        }
        Decision::Keep { confidence } => {
            writeln!(ui.out, "Keep {seat}  |  {confidence:?} confidence")?;
        }
        Decision::NeedsReview { gaps } => {
            writeln!(ui.out, "Review {seat}")?;
            for gap in gaps.as_slice() {
                writeln!(ui.out, "    - {}", gap_text(gap))?;
            }
            return Ok(());
        }
    }
    writeln!(ui.out, "    {}", rec.reason())
}
