use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use jiff::civil::Date;

use super::{AnsiColor, ReportDetails, Result, Show, Terminal, export, gap_text};
use crate::apps::portfolio::Proposal;
use crate::report::{Impact, Report, Summary};
use crate::{Config, Decision, People, Recommendation};

pub(super) struct Review<'a> {
    pub people: &'a People,
    pub config: &'a Config,
    pub date: Date,
}

// Keep provider IDs, tokens and actionable candidates outside the review UI.
pub(super) struct Live {
    pub notes: BTreeMap<usize, String>,
    // Comparison-only directories cannot determine eligibility, even for a direct match.
    pub eligible: Option<BTreeSet<usize>>,
    pub approval_enabled: bool,
}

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
    if let Some(group) = show {
        details(ui, &report.records, group, false, None)?;
    }
    Ok(())
}

impl Review<'_> {
    pub(super) fn scenario(
        &self,
        ui: &mut Terminal<'_>,
        label: &str,
        records: &BTreeSet<usize>,
    ) -> Result<()> {
        if self.config.billing().is_none() {
            return Ok(());
        }
        let report = Report::for_records(self.people, self.config, self.date, false, |n| {
            records.contains(&n)
        });
        writeln!(ui.out, "\n{label}: {}", report.summary.changes)?;
        financials(ui, &report.summary)?;
        Ok(())
    }

    // Returning record numbers only narrows the next selection. It is not approval.
    pub(super) fn menu(
        &self,
        ui: &mut Terminal<'_>,
        monthly: bool,
        live: Option<&Live>,
    ) -> Result<Option<BTreeSet<usize>>> {
        let mut excluded = BTreeSet::new();
        let mut first = true;
        loop {
            let report = Report::for_records(self.people, self.config, self.date, false, |n| {
                !excluded.contains(&n)
            });
            let eligible = live
                .and_then(|checks| checks.eligible.as_ref())
                .map(|records| {
                    records
                        .difference(&excluded)
                        .copied()
                        .collect::<BTreeSet<_>>()
                });
            let can_select = live.is_some_and(|l| l.approval_enabled)
                && eligible.as_ref().is_some_and(|set| !set.is_empty());
            if monthly {
                if first {
                    ui.step("\n[3/6] Evaluate seat usage")?;
                }
                decisions(ui, &report.summary, can_select)?;
                if let Some(records) = &eligible {
                    writeln!(
                        ui.out,
                        "{:>5}  Pass individual checks for this owner",
                        records.len()
                    )?;
                }
                if first {
                    ui.step("\n[4/6] Financial impact")?;
                }
                if report.summary.billing.is_some() {
                    writeln!(ui.out, "All remaining proposals (including manual changes)")?;
                } else if report.summary.limitation.is_none() {
                    writeln!(ui.out, "  No billing terms configured. No estimates.")?;
                }
                financials(ui, &report.summary)?;
                if let Some(records) = &eligible {
                    self.scenario(
                        ui,
                        "Passing provider checks, before the batch limit",
                        records,
                    )?;
                }
                if first {
                    ui.step("\n[5/6] Review recommendations")?;
                }
            } else {
                summary(ui, &report.summary)?;
            }
            if first {
                writeln!(
                    ui.out,
                    "\nProposals and follow-ups omit emails and activity dates. Other individual views include them."
                )?;
                first = false;
            }
            let select = if can_select {
                "  [a] Select for approval"
            } else {
                ""
            };
            loop {
                let answer = ui.prompt(&format!(
                    "[p] Proposals without emails  [f] Follow-ups without emails\n    [c] Changes  [r] Reviews  [k] Keeps  [i] Explain one\n    [x] Exclude  [u] Undo exclusions  [e] Export{select}  [q/Enter] Quit:"
                ))?;
                let group = match answer.to_ascii_lowercase().as_str() {
                    "" | "q" => return Ok(None),
                    "c" => Show::Changes,
                    "p" => Show::Proposals,
                    "r" => Show::Reviews,
                    "f" => Show::FollowUps,
                    "k" => Show::Keeps,
                    "i" => {
                        if let Some(indices) = record_indices(ui, &report, false)? {
                            let (n, rec) = &report.records[indices[0]];
                            explanation(ui, *n, rec, live)?;
                        }
                        continue;
                    }
                    "x" => {
                        let Some(indices) = record_indices(ui, &report, true)? else {
                            continue;
                        };
                        excluded.extend(indices.into_iter().map(|index| report.records[index].0));
                        writeln!(
                            ui.out,
                            "  {} temporarily excluded. Their seats still count in inventory.",
                            excluded.len()
                        )?;
                        break;
                    }
                    "u" => {
                        excluded.clear();
                        writeln!(
                            ui.out,
                            "  Temporary exclusions cleared. Policy exclusions still apply."
                        )?;
                        break;
                    }
                    "e" => {
                        guided_export(ui, &report)?;
                        continue;
                    }
                    "a" if can_select => return Ok(eligible),
                    _ => {
                        writeln!(ui.out, "  Choose one of the displayed options.")?;
                        continue;
                    }
                };
                details(ui, &report.records, group, true, live)?;
            }
        }
    }
}

fn record_indices(
    ui: &mut Terminal<'_>,
    report: &Report,
    multiple: bool,
) -> Result<Option<Vec<usize>>> {
    let prompt = if multiple {
        "CSV record numbers to exclude this run (comma-separated, Enter to cancel):"
    } else {
        "CSV record number to explain (Enter to cancel):"
    };
    let input = ui.prompt(prompt)?;
    if input.is_empty() {
        return Ok(None);
    }
    let indices = input
        .split(',')
        .map(|item| {
            let n = item.trim().parse::<usize>().ok()?;
            report.records.binary_search_by_key(&n, |r| r.0).ok()
        })
        .collect::<Option<Vec<_>>>();
    if let Some(ids) = indices.filter(|v| multiple || v.len() == 1) {
        return Ok(Some(ids));
    }
    if multiple {
        writeln!(
            ui.out,
            "  Use only record numbers in this review. No exclusions added."
        )?;
    } else {
        writeln!(ui.out, "  Enter one record number from this review.")?;
    }
    Ok(None)
}

pub(super) fn summary(ui: &mut Terminal<'_>, s: &Summary) -> io::Result<()> {
    decisions(ui, s, false)?;
    financials(ui, s)?;
    writeln!(ui.out, "\nNo seats changed.")
}

fn decisions(ui: &mut Terminal<'_>, s: &Summary, can_select: bool) -> io::Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    let warn = ui.style(AnsiColor::Yellow);
    let ok = ui.style(AnsiColor::Green);
    let mode = if can_select {
        "Not yet approved"
    } else {
        "Read-only"
    };
    writeln!(
        ui.out,
        "{accent}Seat audit{accent:#}  |  {} UTC  |  {mode}",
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
    if s.quarantined > 0 || s.activity_gaps {
        writeln!(
            ui.out,
            "{warn}Check the export:{warn:#} run `seatwise doctor <CSV>` for import issues."
        )?;
    }
    Ok(())
}

pub(super) fn financials(ui: &mut Terminal<'_>, s: &Summary) -> io::Result<()> {
    let accent = ui.style(AnsiColor::Cyan);
    let warn = ui.style(AnsiColor::Yellow);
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
        "  Proposals and follow-ups omit emails and activity dates. Full records include activity evidence."
    )?;
    let level = loop {
        let choice = ui.prompt(
            "[s/Enter] Totals only  [p] Proposals only  [f] Follow-ups only  [r] CSV records  [e] Records with emails:",
        )?;
        match choice.to_ascii_lowercase().as_str() {
            "" | "s" => break ReportDetails::Summary,
            "p" => break ReportDetails::Proposals,
            "f" => break ReportDetails::FollowUps,
            "r" => break ReportDetails::Records,
            "e" => break ReportDetails::Emails,
            _ => writeln!(ui.out, "  Choose s, p, f, r or e.")?,
        }
    };
    match export::save(Path::new(&path), report, level) {
        Ok(()) => writeln!(ui.out, "  Report saved.")?,
        Err(error) => writeln!(ui.out, "  Report not saved: {error}")?,
    }
    Ok(())
}

pub(super) fn show_proposal(ui: &mut Terminal<'_>, proposal: &Proposal) -> io::Result<()> {
    match proposal {
        Proposal::Figma {
            record,
            current,
            target,
            confidence,
        } => writeln!(
            ui.out,
            "  Record {record}: {current} -> {target} (preview only) | {confidence:?} confidence"
        ),
        Proposal::Mapped {
            record,
            license,
            target,
            action,
            access_loss_review,
            owner,
            reason,
            ..
        } => {
            write!(ui.out, "  Record {record}: {license} | {action:?}")?;
            if let Some(target) = target {
                write!(ui.out, " -> {target}")?;
            }
            if *access_loss_review {
                write!(ui.out, " (access loss: separate review required)")?;
            }
            writeln!(ui.out, " | {owner:?} | {reason}")
        }
    }
}

pub(super) fn details(
    ui: &mut Terminal<'_>,
    records: &[(usize, Recommendation)],
    group: Show,
    browse: bool,
    live: Option<&Live>,
) -> Result<()> {
    let title = match group {
        Show::Changes => "Proposed changes",
        Show::Proposals => "Proposals without emails",
        Show::Reviews => "Manual reviews",
        Show::FollowUps => "Manual follow-ups",
        Show::Keeps => "Keep current seat",
        Show::All => "All recommendations",
        Show::Summary => return Ok(()),
    };
    let selected: Vec<_> = records
        .iter()
        .filter(|(_, rec)| match group {
            Show::Changes | Show::Proposals => rec.proposed_change().is_some(),
            Show::Reviews | Show::FollowUps => rec.needs_human_review(),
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
        for (n, rec) in &selected[start..end] {
            if group == Show::Proposals {
                if let Some(proposal) = Proposal::figma(*n, rec) {
                    show_proposal(ui, &proposal)?;
                }
            } else if group == Show::FollowUps {
                if let Some(row) = export::Row::for_report(*n, rec, ReportDetails::FollowUps) {
                    writeln!(ui.out, "  {}", row.follow_up())?;
                }
            } else {
                explanation(ui, *n, rec, live)?;
            }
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

fn explanation(
    ui: &mut Terminal<'_>,
    number: usize,
    rec: &Recommendation,
    live: Option<&Live>,
) -> io::Result<()> {
    let user = rec.user().as_str().escape_debug();
    let seat = rec.current_seat();
    let accent = ui.style(AnsiColor::Cyan);
    write!(ui.out, "\n  Record {number}  {accent}{user}{accent:#}  |  ")?;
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
        }
    }
    if !rec.needs_human_review() {
        writeln!(ui.out, "    {}", rec.reason())?;
    }
    if let Some(checks) = live {
        if checks
            .eligible
            .as_ref()
            .is_some_and(|set| set.contains(&number))
        {
            writeln!(
                ui.out,
                "    Passes individual provider checks. Not approved."
            )?;
        } else if let Some(note) = checks.notes.get(&number) {
            writeln!(ui.out, "    Live check: {note}")?;
        }
    }
    Ok(())
}
