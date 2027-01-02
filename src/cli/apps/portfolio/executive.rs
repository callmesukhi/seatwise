//! Aggregate-only exports. Do not render free text from saved summaries.

use std::io::Write;
use std::path::Path;

use super::{Document, Portfolio, Prepaid, Result, TREND_NOTE, Trend, decimal, trend_lines};
use crate::cli::write_private_file;

fn application_table<Level>(out: &mut impl Write, p: &Document<Level>) -> Result<()> {
    let overview = p.by_application()?;
    if overview.applications.len() == p.reports.len() {
        return Ok(());
    }
    write!(
        out,
        "<div class=\"scroll\" role=\"region\" aria-label=\"Applications\" tabindex=\"0\">\
        <table><caption>Subscriptions grouped by application</caption><thead><tr>"
    )?;
    for label in [
        "Application",
        "Subscriptions",
        "Assigned",
        "Proposals",
        "Reviews",
        "Prepaid reclaimable",
        "Without estimates",
        "Priced across applications",
        "Potential annual renewal savings",
    ] {
        write!(out, "<th scope=\"col\">{label}</th>")?;
    }
    write!(out, "</tr></thead><tbody>")?;
    for (key, a) in overview.applications {
        let stock = a
            .prepaid
            .map_or_else(|| "N/A".into(), |s| s.reclaimable.to_string());
        let costs = a
            .currencies
            .iter()
            .map(|(currency, c)| format!("{currency} {}", decimal(c.renewal_annual_savings_cents)))
            .collect::<Vec<_>>();
        let renewal = if costs.is_empty() {
            "N/A".into()
        } else {
            costs.join("<br>")
        };
        write!(
            out,
            "<tr><th scope=\"row\">{key}</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td>\
            <td>{stock}</td><td>{}</td><td>{}</td><td>{renewal}</td></tr>",
            a.subscriptions,
            a.assigned,
            a.changes,
            a.reviews,
            a.without_estimate,
            a.priced_across_applications
        )?;
    }
    write!(
        out,
        "</tbody></table></div><p>Assigned includes excluded guests. Reclaimable capacity covers priced prepaid stock only. \
        Costs shared across applications appear in portfolio totals, not in the application estimates.</p>"
    )?;
    Ok(())
}

pub(super) enum Dashboard {
    Portfolio,
    Applications,
    Selection,
}

pub(super) fn write_dashboard(
    path: &Path,
    kind: Dashboard,
    render: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<()> {
    if !path.extension().is_some_and(|s| s == "html") {
        return Err("choose a new .html dashboard path".into());
    }
    let (label, assumption) = match kind {
        Dashboard::Portfolio => ("Private portfolio report", "all proposed changes"),
        Dashboard::Applications => ("Private report by application", "all proposed changes"),
        Dashboard::Selection => ("Private selection preview", "only the selected changes"),
    };
    write_private_file(path, "dashboard", |mut out| {
        write!(out, "{}", include_str!("../../history/dashboard.html"))?;
        write!(
            out,
            "<div class=\"identity\"><b>Seatwise</b><span>{label}</span></div>\
            <h1>License overview</h1><p>Estimates assume {assumption}. Negative savings are cost increases. \
            Renewal opportunities include existing unused capacity. Do not add these estimates or treat them as realized savings.</p>"
        )?;
        render(&mut out)?;
        write!(
            out,
            "<footer>Local summary only. Counts are assignments, not unique people. No licenses changed.</footer></main></body></html>"
        )?;
        out.sync_all()?;
        Ok(())
    })
}

pub(super) fn dashboard<'a, Level: 'a>(
    path: &Path,
    series: impl IntoIterator<Item = &'a Document<Level>>,
    trends: &[Trend],
) -> Result<()> {
    write_dashboard(path, Dashboard::Portfolio, |out| {
        if !trends.is_empty() {
            write!(
                out,
                "<section><h2>Changes since prior runs</h2><p>{TREND_NOTE}</p>"
            )?;
            for trend in trends.iter().rev() {
                for (i, line) in trend_lines(trend).iter().enumerate() {
                    if i == 0 {
                        write!(out, "<h3>{line}</h3>")?;
                    } else {
                        write!(out, "<p>{line}</p>")?;
                    }
                }
            }
            write!(out, "</section>")?;
        }
        for p in series {
            let t = &p.totals;
            write!(out, "<section><h2>Audit on {} UTC</h2><dl>", p.run_date)?;
            for (label, n) in [
                ("Subscriptions", p.reports.len()),
                ("Assignments audited", t.audited),
                ("Proposed changes", t.changes),
                ("Manual reviews", t.reviews),
            ] {
                write!(out, "<div><dt>{label}</dt><dd>{n}</dd></div>")?;
            }
            write!(
                out,
                "</dl><p>{} excluded from audit, {} quarantined. Subscriptions without estimates: {}.</p>",
                t.excluded, t.quarantined, t.without_estimate
            )?;
            for (code, c) in &t.currencies {
                write!(out, "<h3>{code} / {} priced</h3><dl>", c.subscriptions)?;
                for (label, value) in [
                    ("Monthly spend", c.current_monthly_cents),
                    ("Next-month savings", c.next_month_savings_cents),
                    ("Annual renewal opportunity", c.renewal_annual_savings_cents),
                ] {
                    write!(
                        out,
                        "<div><dt>{label}</dt><dd>{}</dd></div>",
                        decimal(value)
                    )?;
                }
                write!(out, "</dl>")?;
                if let Some(split) = c.renewal_split {
                    write!(
                        out,
                        "<p>Of the annual renewal opportunity, {code} {} is available without assignment changes. Proposals contribute {code} {}.</p>",
                        decimal(split.without_changes_cents),
                        decimal(split.from_changes_cents)
                    )?;
                }
                if let Some(g) = &c.growth {
                    write!(
                        out,
                        "<p>Monthly cost avoidance on planned growth ({} subscriptions): {code} {}. Not an invoice reduction.</p>",
                        g.subscriptions,
                        decimal(g.cost_avoidance_monthly_cents)
                    )?;
                }
                if let Some(p) = &c.prepaid {
                    write!(
                        out,
                        "<p>Prepaid capacity ({} subscriptions). Seats are not interchangeable across tiers or subscriptions.</p><dl>",
                        p.subscriptions
                    )?;
                    for (label, value) in [
                        ("Purchased", p.purchased),
                        ("Unused now", p.unused_now),
                        ("Reclaimable", p.reclaimable),
                        ("Spares used", p.spares_used),
                        ("Reusable after", p.reusable_after),
                        ("Extra needed", p.additional_needed),
                    ] {
                        write!(out, "<div><dt>{label}</dt><dd>{value}</dd></div>")?;
                    }
                    write!(out, "</dl>")?;
                }
            }
            for (id, group) in &t.agreements {
                write!(out, "<h3>Agreement {id}</h3>")?;
                if let Some(b) = &group.billing {
                    write!(
                        out,
                        "<p>Included once in {} totals: {} monthly, {} next-month savings, {} potential annual renewal savings across {} subscriptions.</p>",
                        group.currency,
                        decimal(b.current_monthly_cents),
                        decimal(b.next_month_savings_cents),
                        decimal(b.renewal_annual_savings_cents),
                        group.subscriptions
                    )?;
                    if let Some(pool) = &b.pool {
                        write!(
                            out,
                            "<p>Pooled billable seats: {} now, {} next month, {} at renewal unchanged and {} at renewal after proposals.</p>",
                            pool.current, pool.next, pool.retained, pool.renewal
                        )?;
                    }
                } else if group.above_cap {
                    write!(
                        out,
                        "<p>No combined estimate. Billable quantities exceed the agreement allocation cap.</p>"
                    )?;
                } else {
                    write!(
                        out,
                        "<p>No combined estimate. Include all members with valid prices and the same UTC inventory date.</p>"
                    )?;
                }
            }
            application_table(out, p)?;
            write!(
                out,
                "<div class=\"scroll\" role=\"region\" aria-label=\"Subscriptions\" tabindex=\"0\">\
                <table><caption>Subscription estimates by inventory date</caption><thead><tr>"
            )?;
            for label in [
                "Profile / product",
                "Inventory",
                "Audited",
                "Proposals",
                "Review",
                "Monthly cost",
                "Next-month savings",
                "Annual renewal savings",
                "Notice due",
            ] {
                write!(out, "<th scope=\"col\">{label}</th>")?;
            }
            write!(out, "</tr></thead><tbody>")?;
            for (key, e) in &p.reports {
                let s = &e.summary;
                write!(out, "<tr><th scope=\"row\">{key} / {}", s.application)?;
                if s.activity_gaps || s.quarantined > 0 || s.limitation.is_some() {
                    write!(
                        out,
                        "<div class=\"warning\">Check evidence or capacity</div>"
                    )?;
                }
                write!(
                    out,
                    "</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td>",
                    s.as_of, s.audited, s.changes, s.reviews
                )?;
                if let Some(b) = &s.billing {
                    for amount in [
                        b.current_monthly_cents,
                        b.next_month_savings_cents,
                        b.renewal_annual_savings_cents,
                    ] {
                        write!(out, "<td>{} {}</td>", b.currency, decimal(amount.into()))?;
                    }
                } else if let Some(share) = &s.agreement {
                    write!(
                        out,
                        "<td colspan=\"3\">See agreement {}</td>",
                        share.terms.id
                    )?;
                } else {
                    write!(out, "<td colspan=\"3\">No estimate</td>")?;
                }
                write!(
                    out,
                    "<td>{}</td></tr>",
                    e.notice_deadline.as_deref().unwrap_or("Not set")
                )?;
            }
            write!(out, "</tbody></table></div>")?;
            for (key, e) in &p.reports {
                let s = &e.summary;
                let Some(b) = s
                    .billing
                    .as_ref()
                    .or_else(|| s.agreement.as_ref()?.before_agreement.as_ref())
                else {
                    continue;
                };
                write!(
                    out,
                    "<details><summary>Capacity / {key}</summary><div class=\"panel scroll\">\
                    <table><caption>Seats before and after proposals</caption><thead><tr>"
                )?;
                for label in [
                    "Tier",
                    "Assigned",
                    "Projected",
                    "Unused now",
                    "Reusable after",
                    "Extra needed",
                ] {
                    write!(out, "<th scope=\"col\">{label}</th>")?;
                }
                write!(out, "</tr></thead><tbody>")?;
                for (name, stock) in &b.inventory {
                    let count =
                        |n: Option<usize>| n.map_or_else(|| "N/A".into(), |n| n.to_string());
                    write!(
                        out,
                        "<tr><th scope=\"row\">{name}</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        stock.assigned,
                        stock.projected,
                        count(stock.unused_now),
                        count(stock.reusable_after),
                        count(stock.purchased.map(|_| stock.additional_needed))
                    )?;
                }
                write!(out, "</tbody></table>")?;
                if let Some(split) = b.renewal_split.filter(|_| s.agreement.is_none()) {
                    write!(
                        out,
                        "<p>Annual renewal breakdown: {} {} without assignment changes, {} {} from proposals.</p>",
                        b.currency,
                        decimal(split.without_changes_cents.into()),
                        b.currency,
                        decimal(split.from_changes_cents.into())
                    )?;
                }
                if let Some(u) = &b.usage {
                    write!(
                        out,
                        "<p>Monthly cost includes {} charges held constant: {} {} for active users, {} {} for consumption.</p>",
                        u.month,
                        b.currency,
                        decimal(u.active_user_cents.into()),
                        b.currency,
                        decimal(u.consumption_cents.into())
                    )?;
                }
                for (label, value) in [
                    (
                        "Monthly cost avoidance on planned additions",
                        b.cost_avoidance_monthly_cents,
                    ),
                    ("Current-cycle top-up cost", b.prorated_top_up_cents),
                ] {
                    if let Some(value) = value {
                        write!(
                            out,
                            "<p>{label}: {} {}</p>",
                            b.currency,
                            decimal(value.into())
                        )?;
                    }
                }
                write!(out, "</div></details>")?;
            }
            write!(out, "</section>")?;
        }
        Ok(())
    })
}

pub(super) fn table(path: &Path, p: &Portfolio) -> Result<()> {
    write_private_file(path, "portfolio CSV", |file| {
        let mut out = csv::Writer::from_writer(file);
        let mut headers = vec![
            "profile",
            "application",
            "workspace",
            "as_of",
            "audited",
            "proposals",
            "reviews",
            "keeps",
            "excluded",
            "quarantined",
            "activity_gaps",
            "notice_deadline",
            "currency",
            "current_monthly",
            "next_month_savings",
            "potential_annual_renewal_savings",
            "monthly_cost_avoidance",
            "prorated_top_up",
            "usage_month",
            "included_active_user_charge",
            "included_consumption_charge",
            "prepaid_purchased",
            "prepaid_unused_now",
            "prepaid_reclaimable",
            "prepaid_spares_used",
            "prepaid_reusable_after",
            "prepaid_extra_needed",
            "annual_renewal_without_changes",
            "annual_renewal_from_proposals",
        ];
        let shared = !p.totals.agreements.is_empty();
        if shared {
            headers.push("agreement");
        }
        let pooled = p.version >= 5;
        if pooled {
            headers.extend([
                "pool_current",
                "pool_next",
                "pool_retained",
                "pool_renewal",
                "pool_above_cap",
            ]);
        }
        out.write_record(&headers)?;
        for (key, e) in &p.reports {
            let s = &e.summary;
            let b = s.billing.as_ref();
            let usage = b.and_then(|b| b.usage.as_ref());
            let split = b.and_then(|b| b.renewal_split);
            let mut capacity = Prepaid::default();
            if let Some(b) = b.or_else(|| s.agreement.as_ref()?.before_agreement.as_ref()) {
                capacity.include(b);
            }
            let count = |n: u128| {
                if capacity.subscriptions == 0 {
                    String::new()
                } else {
                    n.to_string()
                }
            };
            let amount = |v: Option<i64>| v.map(|n| decimal(n.into())).unwrap_or_default();
            let mut row = csv::StringRecord::from(vec![
                key.as_str(),
                &s.application,
                &s.workspace,
                &s.as_of,
                &s.audited.to_string(),
                &s.changes.to_string(),
                &s.reviews.to_string(),
                &s.keeps.to_string(),
                &s.excluded.to_string(),
                &s.quarantined.to_string(),
                &s.activity_gaps.to_string(),
                e.notice_deadline.as_deref().unwrap_or(""),
                b.map_or("", |b| b.currency.as_str()),
                &amount(b.map(|b| b.current_monthly_cents)),
                &amount(b.map(|b| b.next_month_savings_cents)),
                &amount(b.map(|b| b.renewal_annual_savings_cents)),
                &amount(b.and_then(|b| b.cost_avoidance_monthly_cents)),
                &amount(b.and_then(|b| b.prorated_top_up_cents)),
                usage.map_or("", |u| u.month.as_str()),
                &amount(usage.map(|u| u.active_user_cents)),
                &amount(usage.map(|u| u.consumption_cents)),
                &count(capacity.purchased),
                &count(capacity.unused_now),
                &count(capacity.reclaimable),
                &count(capacity.spares_used),
                &count(capacity.reusable_after),
                &count(capacity.additional_needed),
                &amount(split.map(|s| s.without_changes_cents)),
                &amount(split.map(|s| s.from_changes_cents)),
            ]);
            if shared {
                row.push_field(s.agreement.as_ref().map_or("", |a| a.terms.id.as_str()));
            }
            while row.len() < headers.len() {
                row.push_field("");
            }
            out.write_record(&row)?;
        }
        for (id, group) in &p.totals.agreements {
            let b = group.billing.as_ref();
            let pool = b.and_then(|b| b.pool.as_ref());
            out.write_record(headers.iter().map(|&name| {
                match name {
                    "application" => "agreement".to_owned(),
                    "workspace" | "agreement" => id.clone(),
                    "currency" => group.currency.clone(),
                    "pool_current" => pool.map(|p| p.current.to_string()).unwrap_or_default(),
                    "pool_next" => pool.map(|p| p.next.to_string()).unwrap_or_default(),
                    "pool_retained" => pool.map(|p| p.retained.to_string()).unwrap_or_default(),
                    "pool_renewal" => pool.map(|p| p.renewal.to_string()).unwrap_or_default(),
                    "pool_above_cap" if group.above_cap => "true".into(),
                    "pool_above_cap" if pool.is_some() => "false".into(),
                    "current_monthly" => b
                        .map(|b| decimal(b.current_monthly_cents))
                        .unwrap_or_default(),
                    "next_month_savings" => b
                        .map(|b| decimal(b.next_month_savings_cents))
                        .unwrap_or_default(),
                    "potential_annual_renewal_savings" => b
                        .map(|b| decimal(b.renewal_annual_savings_cents))
                        .unwrap_or_default(),
                    "annual_renewal_without_changes" => b
                        .map(|b| decimal(b.renewal_split.without_changes_cents))
                        .unwrap_or_default(),
                    "annual_renewal_from_proposals" => b
                        .map(|b| decimal(b.renewal_split.from_changes_cents))
                        .unwrap_or_default(),
                    _ => String::new(),
                }
            }))?;
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        Ok(())
    })
}
