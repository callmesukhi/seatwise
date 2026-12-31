//! An installed executable can run this entire example without its source tree.

use super::{Result, Terminal, export::decimal, review::show_proposal};
use crate::apps::{
    evidence::Classification,
    portfolio::{Proposal, Workspace},
};

pub(super) fn run(ui: &mut Terminal<'_>, show_proposals: bool) -> Result<()> {
    let day = "2026-12-20".parse()?;
    let files: [(&str, &[u8]); 5] = [
        (
            "seatwise.d/design.toml",
            b"version=1\napplication='figma'\nworkspace='design'\n\
              config='seatwise.toml'\ninbox='exports'\n",
        ),
        (
            "seatwise.toml",
            include_bytes!("../../examples/seatwise.toml"),
        ),
        (
            "exports/people-2026-12-20.csv",
            include_bytes!("../../examples/people.sample.csv"),
        ),
        (
            "seatwise.d/sample.toml",
            include_bytes!("../../examples/custom.toml"),
        ),
        (
            "examples/licenses.sample.csv",
            include_bytes!("../../examples/licenses.sample.csv"),
        ),
    ];
    let workspace = Workspace::from_files(files)?;
    let review = workspace.review(day)?;
    let totals = &review.portfolio.totals;
    writeln!(
        ui.out,
        "Seatwise demo | Fictional data as of {day} UTC\n\
         {} assignments | {} proposals | {} need review | {} kept",
        totals.audited, totals.changes, totals.reviews, totals.keeps
    )?;
    for sub in &review.portfolio.subscriptions {
        writeln!(
            ui.out,
            "  {} ({}) | {} assignments | {} proposals | {} for review",
            sub.workspace, sub.application, sub.audited, sub.changes, sub.reviews
        )?;
    }
    writeln!(
        ui.out,
        "Missing activity is a reason to investigate, not proof of inactivity."
    )?;

    let inactive: Vec<_> = review.proposals["sample"]
        .iter()
        .filter_map(|p| match p {
            Proposal::Mapped {
                record,
                classification: Classification::Inactive,
                ..
            } => Some(*record),
            _ => None,
        })
        .collect();
    let inactive_only = workspace.preview(day, &[("sample", &inactive)])?;
    let costs = totals
        .currencies
        .get("USD")
        .ok_or("missing sample pricing")?;
    let baseline = costs
        .renewal_split
        .ok_or("missing sample renewal breakdown")?;
    let selected = inactive_only
        .totals
        .currencies
        .get("USD")
        .ok_or("missing sample forecast")?;
    writeln!(
        ui.out,
        "\nCustom app only | USD {} per month | Figma is unpriced\n\
         Potential annual reduction at renewal (USD)\n  \
         Resize unused capacity only      {:>8}\n  \
         Add the inactive user's downgrade{:>8}\n  \
         Include both proposed downgrades {:>8}",
        decimal(costs.current_monthly_cents),
        decimal(baseline.without_changes_cents),
        decimal(selected.renewal_annual_savings_cents),
        decimal(costs.renewal_annual_savings_cents)
    )?;
    writeln!(
        ui.out,
        "Why less for two? The first downgrade uses a spare Basic license.\n\
         The second needs another Basic license, but the Pro minimum still applies.\n\
         That would raise next month's bill by USD {}. No savings are confirmed.",
        decimal(-costs.next_month_savings_cents)
    )?;
    if show_proposals
        || (ui.input.is_some() && ui.confirm("Show the fictional proposals?", false)?)
    {
        for (key, proposals) in &review.proposals {
            writeln!(ui.out, "\n{key}")?;
            for proposal in proposals {
                show_proposal(ui, proposal)?;
            }
        }
    }
    writeln!(ui.out, "\nDemo only. No files written or licenses changed.")?;
    Ok(())
}
