use std::collections::BTreeMap;
use std::io;

use super::{AnsiColor, Date, Result, Show, Terminal, gap_text};
use crate::{Decision, People, Recommendation};

pub(super) fn display(
    ui: &mut Terminal<'_>,
    people: &People,
    recommendations: &[Recommendation],
    date: Date,
    show: Option<Show>,
) -> Result<()> {
    let mut moves = BTreeMap::new();
    let mut changes = 0_usize;
    let mut reviews = 0_usize;
    let mut keeps = 0_usize;
    for rec in recommendations {
        match rec.decision() {
            Decision::Change { change, .. } => {
                changes += 1;
                let pair = (change.current().as_str(), change.target().as_str());
                *moves.entry(pair).or_insert(0_usize) += 1;
            }
            Decision::NeedsReview { .. } => reviews += 1,
            Decision::Keep { .. } => keeps += 1,
        }
    }

    let accent = ui.style(AnsiColor::Cyan);
    let warn = ui.style(AnsiColor::Yellow);
    let ok = ui.style(AnsiColor::Green);
    let excluded = people.rows().len() - recommendations.len();
    let quarantined = people.quarantined().len();
    writeln!(
        ui.out,
        "{accent}Seat audit{accent:#}  |  {date} UTC  |  Read-only"
    )?;
    writeln!(
        ui.out,
        "{} audited, {excluded} excluded, {quarantined} quarantined\n",
        recommendations.len()
    )?;
    writeln!(ui.out, "{accent}{changes:>5}{accent:#}  Proposed changes")?;
    for ((current, target), count) in moves {
        writeln!(ui.out, "       {count:>4}  {current} -> {target}")?;
    }
    writeln!(ui.out, "{warn}{reviews:>5}{warn:#}  Manual reviews")?;
    writeln!(ui.out, "{ok}{keeps:>5}{ok:#}  Keep current seat")?;
    writeln!(ui.out, "\nNo seats changed.")?;
    if quarantined > 0 || people.header().activity_gaps().next().is_some() {
        writeln!(
            ui.out,
            "{warn}Check the export:{warn:#} run `seatwise doctor <CSV>` for import issues."
        )?;
    }

    match show {
        Some(Show::Summary) => {}
        Some(group) => details(ui, recommendations, group, false)?,
        None if ui.input.is_some() && !recommendations.is_empty() => {
            writeln!(
                ui.out,
                "\nIndividual details include email addresses and activity."
            )?;
            loop {
                let answer = ui.prompt("[c] Changes  [r] Reviews  [k] Keeps  [q/Enter] Quit:")?;
                let group = match answer.to_ascii_lowercase().as_str() {
                    "" | "q" => break,
                    "c" => Show::Changes,
                    "r" => Show::Reviews,
                    "k" => Show::Keeps,
                    _ => {
                        writeln!(ui.out, "  Choose c, r, k or q.")?;
                        continue;
                    }
                };
                details(ui, recommendations, group, true)?;
            }
        }
        None => {}
    }
    Ok(())
}

fn details(
    ui: &mut Terminal<'_>,
    recommendations: &[Recommendation],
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
    let selected: Vec<_> = recommendations
        .iter()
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
