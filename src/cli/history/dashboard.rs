//! Only render numbers, canonical dates, fixed labels and allowlisted codes.

use std::io::{self, Write};

use super::Month;
use crate::receipts::Batch;

pub(super) fn render(out: &mut impl Write, months: &[Month], batches: &[Batch]) -> io::Result<()> {
    write!(out, "{}", include_str!("dashboard.html"))?;
    write!(
        out,
        "<div class=\"identity\"><b>Seatwise</b><span>Figma license history</span></div>"
    )?;
    if let Some(latest) = months.last() {
        let t = &latest.totals;
        write!(
            out,
            "<header><p>Latest export: {} UTC</p><h1>Seat usage</h1><dl>",
            latest.date
        )?;
        for (label, number) in [
            ("Paid seats", latest.paid),
            ("Proposed changes", t.changes),
            ("Manual reviews", t.reviews),
            ("Quarantined", t.quarantined),
        ] {
            write!(out, "<div><dt>{label}</dt><dd>{number}</dd></div>")?;
        }
        write!(
            out,
            "</dl></header><section><h2>Monthly activity</h2><p>Recent activity includes views and doesn't prove a paid seat is needed. Expand an export to compare assignments and proposals.</p>"
        )?;
        for m in months.iter().rev() {
            let t = &m.totals;
            write!(out, "<details><summary><time>{}</time>", m.date)?;
            match m.active {
                Some(active) if m.paid > 0 => {
                    let pct = 100 * active as u128 / m.paid as u128;
                    write!(
                        out,
                        "<span class=\"bar\" aria-hidden=\"true\"><span style=\"width:{pct}%\"></span></span><strong>{active} of {} active ({pct}%)</strong>",
                        m.paid
                    )?;
                }
                Some(_) => write!(out, "<span>No paid assignments</span>")?,
                None => write!(out, "<span>Activity count unavailable</span>")?,
            }
            if m.attention() {
                write!(
                    out,
                    "<span class=\"warning\">Check evidence or capacity</span>"
                )?;
            }
            write!(
                out,
                "</summary><div class=\"panel\"><p>{} audited, {} excluded, {} quarantined. {} proposed changes, {} manual reviews, {} keeps.</p>",
                t.audited, t.excluded, t.quarantined, t.changes, t.reviews, t.keeps
            )?;
            if let Some(n) = m.guest_paid {
                write!(out, "<p>Guests occupy {n} of {} paid seats.</p>", m.paid)?;
            }
            write!(
                out,
                "<table><caption>All proposals, including manual changes</caption><thead><tr><th scope=\"col\">Seat</th><th scope=\"col\">Assigned</th><th scope=\"col\">Projected</th></tr></thead><tbody>"
            )?;
            for row in &m.seats {
                write!(
                    out,
                    "<tr><th scope=\"row\">{}</th><td>{}</td><td>{}</td></tr>",
                    row.seat, row.assigned, row.projected
                )?;
            }
            write!(out, "</tbody></table></div></details>")?;
        }
        write!(out, "</section>")?;
        if months.iter().any(|m| m.costs.is_some()) {
            write!(
                out,
                "<section><h2>Contract projections</h2><p>All proposals at each month's rates. Negative savings are increases. Renewal savings include previously unused capacity.</p><ol>"
            )?;
            for m in months.iter().rev() {
                write!(
                    out,
                    "<li><time>{}</time><span>{}</span></li>",
                    m.date,
                    m.costs
                        .as_ref()
                        .map_or_else(|| "No estimate available.".to_owned(), |c| c.projection())
                )?;
            }
            write!(out, "</ol></section>")?;
        }
    } else {
        write!(
            out,
            "<h1>Change history</h1><p>Add an audit summary with --report to compare monthly usage.</p>"
        )?;
    }
    write!(out, "<section><h2>Change receipts</h2>")?;
    if batches.is_empty() {
        write!(
            out,
            "<p>No batches selected. Include a pre-change file with --snapshot to show its recorded outcomes.</p>"
        )?;
    } else {
        write!(
            out,
            "<p>These are recorded outcomes, not live checks. Verify unresolved changes against the original snapshot.</p><ol>"
        )?;
        for batch in batches.iter().rev() {
            write!(
                out,
                "<li><time>{}</time> <b>{}</b><span>{}</span></li>",
                batch.at,
                batch.provider,
                batch.summary()
            )?;
        }
        write!(out, "</ol>")?;
    }
    write!(
        out,
        "</section><footer>Read-only report from selected local files. Keep this page private.</footer></main></body></html>"
    )
}
