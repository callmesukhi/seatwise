//! Render only the grouped projections. Subscription and invoice names stay out of the page.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use super::{
    ApplicationHistory, ApplicationOverview, Result, TREND_NOTE, decimal,
    executive::{Dashboard, write_dashboard},
    today,
};
use crate::cli::apps::handoff::decisions::ReviewCounts;

const SHARED: &str = "Cross-application invoices";
const END_TABLE: &str = "</tbody></table></div>";

pub(super) fn current(path: &Path, date: &str, view: &ApplicationOverview<'_>) -> Result<()> {
    write_dashboard(path, Dashboard::Applications, |out| run(out, date, view))
}

pub(super) fn history(path: &Path, history: &ApplicationHistory<'_>) -> Result<()> {
    write_dashboard(path, Dashboard::Applications, |out| {
        for (date, view) in history.runs.iter().rev() {
            run(out, date, view)?;
        }
        if !history.trends.is_empty() {
            differences(out, history)?;
        }
        Ok(())
    })
}

pub(super) fn selection(
    path: &Path,
    view: &ApplicationOverview<'_>,
    decisions: Option<&ReviewCounts>,
    access_loss: &BTreeMap<&str, usize>,
    figma_non_scim: usize,
) -> Result<()> {
    write_dashboard(path, Dashboard::Selection, |out| {
        write!(
            out,
            "<section><h2>Selection preview on {} UTC</h2>",
            today()
        )?;
        if let Some(d) = decisions {
            write!(
                out,
                "<p>All reviewed subscriptions included. Decisions: {} accepted, {} declined, {} pending. Only accepted changes affect the forecast.</p>",
                d.accepted, d.declined, d.pending
            )?;
            if let Some(held) = &d.figma_held {
                write!(
                    out,
                    "<p>Figma held unchanged. Subscriptions: {}. Proposals outside the decision sheet: {}. Separate approval required.</p>",
                    held.subscriptions, held.proposals
                )?;
            }
        } else {
            write!(
                out,
                "<p>Only selected subscriptions and explicitly unchanged agreement members are included.</p>"
            )?;
        }
        write!(
            out,
            "<p>Preview only. No worklist saved or changes authorized.</p>"
        )?;
        for (app, n) in access_loss {
            write!(
                out,
                "<p class=\"warning\">{app}: {n} with potential access loss. Separate review required.</p>"
            )?;
        }
        if view
            .applications
            .get("figma")
            .is_some_and(|a| a.changes > 0)
        {
            write!(
                out,
                "<p class=\"warning\">Figma: {figma_non_scim} without confirmed SCIM provisioning. Separate approval and verification required.</p>"
            )?;
        }
        tables(out, view, true)?;
        write!(out, "</section>")?;
        Ok(())
    })
}

fn start_table(out: &mut impl Write, caption: &str, columns: &[&str]) -> Result<()> {
    write!(
        out,
        "<div class=\"scroll grouped\" role=\"region\" aria-label=\"{caption}\" tabindex=\"0\">\
         <table><caption>{caption}</caption><thead><tr>"
    )?;
    for column in columns {
        write!(out, "<th scope=\"col\">{column}</th>")?;
    }
    write!(out, "</tr></thead><tbody>")?;
    Ok(())
}

fn run(out: &mut impl Write, date: &str, view: &ApplicationOverview<'_>) -> Result<()> {
    write!(out, "<section><h2>Audit on {date} UTC</h2>")?;
    tables(out, view, false)?;
    write!(out, "</section>")?;
    Ok(())
}

fn tables(out: &mut impl Write, view: &ApplicationOverview<'_>, selection: bool) -> Result<()> {
    let (changes, total, contribution) = if selection {
        ("Selected", "Selection total", "From selection")
    } else {
        ("Proposals", "Portfolio total", "From proposals")
    };
    let apps = &view.applications;
    let assigned = apps
        .values()
        .try_fold(0usize, |n, a| n.checked_add(a.assigned))
        .ok_or("assignment count overflow")?;
    write!(out, "<dl>")?;
    for (label, count) in [
        ("Applications", apps.len()),
        ("Assigned", assigned),
        (changes, apps.values().map(|a| a.changes).sum()),
        ("Manual reviews", apps.values().map(|a| a.reviews).sum()),
    ] {
        write!(out, "<div><dt>{label}</dt><dd>{count}</dd></div>")?;
    }
    write!(
        out,
        "</dl><p>Subscriptions in this report: {}. Subscriptions without estimates: {}. Missing prices are not zero.</p>",
        apps.values().map(|a| a.subscriptions).sum::<usize>(),
        view.without_estimate
    )?;
    if !view.currencies.is_empty() {
        start_table(
            out,
            "Forecast by currency",
            &[
                "Scope",
                "Currency",
                "Priced subscriptions",
                "Monthly spend",
                "Next-month savings",
                "Annual renewal opportunity",
                "Without changes",
                contribution,
            ],
        )?;
        let costs = apps.iter().map(|(&app, a)| (app, &a.currencies));
        for (scope, currencies) in
            costs.chain([(SHARED, &view.cross_application), (total, view.currencies)])
        {
            for (code, c) in currencies {
                write!(
                    out,
                    "<tr><th scope=\"row\">{scope}</th><td>{code}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>",
                    c.subscriptions,
                    decimal(c.current_monthly_cents),
                    decimal(c.next_month_savings_cents),
                    decimal(c.renewal_annual_savings_cents)
                )?;
                if let Some(split) = c.renewal_split {
                    write!(
                        out,
                        "<td>{}</td><td>{}</td>",
                        decimal(split.without_changes_cents),
                        decimal(split.from_changes_cents)
                    )?;
                } else {
                    write!(out, "<td colspan=\"2\">Breakdown unavailable</td>")?;
                }
                write!(out, "</tr>")?;
            }
        }
        write!(
            out,
            "{END_TABLE}<p>The last two columns split the annual renewal opportunity between existing capacity and the changes shown here.</p>"
        )?;
        if !view.cross_application.is_empty() {
            write!(
                out,
                "<p>Cross-application invoices are included once in the totals, not divided between products.</p>"
            )?;
        }
        for (code, c) in view.currencies {
            if let Some(growth) = c.growth {
                write!(
                    out,
                    "<p>Monthly cost avoidance on planned growth: {code} {}. Subscriptions covered: {}. Not an invoice reduction.</p>",
                    decimal(growth.cost_avoidance_monthly_cents),
                    growth.subscriptions
                )?;
            }
        }
    }
    start_table(
        out,
        "Assignments by application",
        &[
            "Application",
            "Inventory (UTC)",
            "Assigned",
            changes,
            "Reviews",
            "Kept",
            "Excluded",
            "Quarantined",
        ],
    )?;
    for (app, a) in apps {
        write!(
            out,
            "<tr><th scope=\"row\">{app}</th><td>{}",
            a.oldest_inventory
        )?;
        if a.newest_inventory != a.oldest_inventory {
            write!(out, " to {}", a.newest_inventory)?;
        }
        write!(
            out,
            "</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            a.assigned, a.changes, a.reviews, a.keeps, a.excluded, a.quarantined
        )?;
    }
    write!(
        out,
        "{END_TABLE}<p>Assigned includes excluded guests, not quarantined rows.</p>"
    )?;
    if selection {
        write!(
            out,
            "<p>Kept includes proposals left unchanged, including any pending, declined or held assignments.</p>"
        )?;
    }
    start_table(
        out,
        "Subscription coverage",
        &[
            "Application",
            "Subscriptions",
            "With activity gaps",
            "Without estimates",
            "Priced across applications",
        ],
    )?;
    for (app, a) in apps {
        write!(
            out,
            "<tr><th scope=\"row\">{app}</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            a.subscriptions, a.activity_gaps, a.without_estimate, a.priced_across_applications
        )?;
    }
    write!(out, "{END_TABLE}")?;
    if apps.values().any(|a| a.prepaid.is_some()) {
        start_table(
            out,
            "Prepaid seats on priced subscriptions",
            &[
                "Application",
                "Subscriptions",
                "Purchased",
                "Unused now",
                "Reclaimable",
                "Spares used",
                "Reusable after",
                "Extra needed",
            ],
        )?;
        for (app, a) in apps {
            if let Some(s) = a.prepaid {
                write!(
                    out,
                    "<tr><th scope=\"row\">{app}</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    s.subscriptions,
                    s.purchased,
                    s.unused_now,
                    s.reclaimable,
                    s.spares_used,
                    s.reusable_after,
                    s.additional_needed
                )?;
            }
        }
        write!(
            out,
            "{END_TABLE}<p>Seats are not interchangeable across tiers or subscriptions. Reclaiming a seat does not confirm savings.</p>"
        )?;
    }
    Ok(())
}

fn differences(out: &mut impl Write, history: &ApplicationHistory<'_>) -> Result<()> {
    write!(
        out,
        "<section><h2>Changes by application</h2><p>{TREND_NOTE}</p>"
    )?;
    for interval in history.trends.iter().rev() {
        write!(out, "<h3>{} to {} UTC</h3>", interval.from, interval.to)?;
        start_table(
            out,
            "Assignment changes and inventory dates",
            &[
                "Application",
                "Assigned",
                "Proposals",
                "Reviews",
                "Unchanged dates",
                "Older dates",
            ],
        )?;
        for (app, change) in &interval.applications {
            write!(
                out,
                "<tr><th scope=\"row\">{app}</th><td>{:+}</td><td>{:+}</td><td>{:+}</td><td>{}</td><td>{}</td></tr>",
                change.assigned_delta,
                change.proposals_delta,
                change.reviews_delta,
                change.unchanged_dates,
                change.older_dates
            )?;
        }
        write!(out, "{END_TABLE}")?;
        let costs = interval
            .applications
            .iter()
            .map(|(&app, a)| (app, &a.currencies))
            .chain([(SHARED, &interval.cross_application)]);
        if costs.clone().any(|(_, c)| !c.is_empty()) {
            start_table(
                out,
                "Change in forecast by currency",
                &[
                    "Scope",
                    "Currency",
                    "Priced subscriptions",
                    "Monthly spend",
                    "Next-month savings",
                    "Annual renewal opportunity",
                ],
            )?;
            for (scope, currencies) in costs {
                for (code, delta) in currencies {
                    write!(out, "<tr><th scope=\"row\">{scope}</th><td>{code}</td>")?;
                    if let Some(c) = delta {
                        write!(
                            out,
                            "<td>{}</td><td>{}</td><td>{}</td><td>{}</td>",
                            c.subscriptions,
                            decimal(c.current_monthly_cents),
                            decimal(c.next_month_savings_cents),
                            decimal(c.renewal_annual_savings_cents)
                        )?;
                    } else {
                        write!(
                            out,
                            "<td colspan=\"4\">Not comparable: priced subscriptions changed</td>"
                        )?;
                    }
                    write!(out, "</tr>")?;
                }
            }
            write!(out, "{END_TABLE}")?;
        }
        for (app, change) in &interval.applications {
            if let Some(s) = &change.prepaid {
                write!(
                    out,
                    "<p>{app} prepaid changes (subscriptions compared: {}): purchased {:+}, unused now {:+}, reclaimable {:+}, spares used {:+}, reusable after {:+}, extra needed {:+}.</p>",
                    s.subscriptions,
                    s.purchased,
                    s.unused_now,
                    s.reclaimable,
                    s.spares_used,
                    s.reusable_after,
                    s.additional_needed
                )?;
            } else if [interval.from, interval.to]
                .iter()
                .any(|date| history.runs[date].applications[app].prepaid.is_some())
            {
                write!(
                    out,
                    "<p>{app} prepaid seats are not comparable: subscriptions or tiers changed.</p>"
                )?;
            }
        }
    }
    write!(out, "</section>")?;
    Ok(())
}
