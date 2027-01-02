//! Printable, self-contained HTML and Markdown share the same sections.

use std::borrow::Borrow;
use std::io::{self, Write};

use super::{
    ACTIVITY_WARNING, ASSIGNMENT_NOTE, Export, NO_PRICES, OVERVIEW_HEADERS, PREPAID_NOTE,
    PROJECTION, amounts, decimal, escape, inventory_headers,
};
use crate::report::Impact;

const HEADER: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>Seatwise | Figma seat audit</title>
<style>
* { box-sizing: border-box }
body { margin: 0; background: #f4f7f6; color: #152f34; font: 1rem/1.5 system-ui, sans-serif }
main { width: min(72rem, 100%); margin: auto; padding: clamp(1rem, 4vw, 3rem) }
header { border-top: .28rem solid #007461; padding-top: 1.25rem; margin-bottom: 1.75rem }
header strong { color: #006153; letter-spacing: .08em; text-transform: uppercase; font-size: .85rem }
h1 { font-size: clamp(1.8rem, 4vw, 2.7rem); margin: .25rem 0; letter-spacing: -.035em }
h2 { margin: 2rem 0 .6rem; font-size: 1.2rem; break-after: avoid }
p { margin: .65rem 0; color: #405a60; max-width: 80ch }
.notice { padding: .7rem 1rem; background: #fff4d6; color: #674400; border-left: .23rem solid #bc7800 }
.scroll { overflow-x: auto; border: 1px solid #ccdcd9; border-radius: .55rem; background: white }
table { width: 100%; border-collapse: collapse; font-size: .93rem; font-variant-numeric: tabular-nums }
th, td { padding: .7rem .9rem; text-align: left; vertical-align: top }
th { color: #fff; background: #164b4a; font-size: .86rem; white-space: nowrap }
tr { break-inside: avoid }
td { border-top: 1px solid #dce6e4; overflow-wrap: anywhere }
td:first-child { font-weight: 600 }
tbody tr:nth-child(even) { background: #f5f9f8 }
section:first-of-type td { font-weight: 650; font-size: 1.45rem; color: #006153 }
section:last-of-type td:last-child { min-width: 15rem }
@media print {
  body, th { background: white; color: black }
  main { padding: 0 }
  .scroll { overflow: visible; border: 0 }
  table, th { font-size: 9pt; white-space: normal }
  th, td { padding: .3rem }
}
</style>
</head>
<body><main>
<header><strong>Seatwise / Read-only</strong><h1>Figma seat audit</h1>"#;

pub(super) fn write(out: impl Write, data: &Export<'_>, html: bool) -> io::Result<()> {
    let mut doc = Document { out, html };
    let s = data.summary;
    let meta = format!("{} UTC  |  Product mapping {}", s.as_of, s.mapping_version);
    if html {
        writeln!(doc.out, "{HEADER}\n<p>{meta}</p></header>")?;
    } else {
        writeln!(
            doc.out,
            "# Seatwise: Figma seat audit\n\n{meta}  |  Read-only\n"
        )?;
    }
    if let Some(reason) = &s.limitation {
        doc.notice(reason)?;
    }
    if s.activity_gaps {
        doc.notice(ACTIVITY_WARNING)?;
    }
    doc.table(
        "Audit overview",
        &OVERVIEW_HEADERS,
        [vec![
            s.audited,
            s.changes,
            s.reviews,
            s.keeps,
            s.excluded,
            s.quarantined,
        ]
        .into_iter()
        .map(|n| n.to_string())
        .collect()],
    )?;
    doc.note(PROJECTION)?;
    doc.note(&format!(
        "Proposals without confirmed SCIM provisioning: {}.",
        s.non_scim_changes
    ))?;

    if !s.transitions.is_empty() {
        doc.table(
            "Proposed changes",
            &["Current", "Target", "People"],
            s.transitions
                .iter()
                .map(|t| vec![t.current.into(), t.target.into(), t.count.to_string()]),
        )?;
    }
    let headers = inventory_headers(s.billing.as_ref());
    doc.table(
        "Seat inventory",
        &headers,
        s.seats.iter().map(|r| {
            let mut cells = vec![
                r.seat.to_string(),
                r.assigned.to_string(),
                r.projected.to_string(),
            ];
            if let Some(price) = r.monthly_price_cents {
                cells.push(decimal(price.into()));
            }
            if let Some(c) = &r.capacity {
                cells.extend(
                    [
                        c.purchased,
                        c.unused_now,
                        c.reusable_after,
                        c.additional_needed,
                    ]
                    .map(|n| n.to_string()),
                );
            }
            cells.resize(headers.len(), "-".into());
            cells
        }),
    )?;
    if let Some(b) = &s.billing {
        let (title, note) = match b.impact {
            Impact::Prepaid { .. } => ("Prepaid estimate", PREPAID_NOTE),
            Impact::PerAssignment { .. } => ("Pay-per-assignment estimate", ASSIGNMENT_NOTE),
        };
        doc.table(
            title,
            &["Measure", "Amount"],
            amounts(b)
                .into_iter()
                .map(|(label, value)| vec![label.into(), value]),
        )?;
        doc.note(note)?;
    } else if s.limitation.is_none() {
        doc.note(NO_PRICES)?;
    }
    doc.table(
        "License utilization",
        &super::USAGE_HEADERS,
        super::usage_rows(s).map(|(name, state, counts, active)| {
            let mut cells = vec![name.to_owned(), state.to_owned()];
            cells.extend(counts.map(|n| n.to_string()));
            cells.push(active.map_or_else(|| "-".into(), |n| n.to_string()));
            cells
        }),
    )?;
    doc.note(super::USAGE_NOTE)?;
    if let Some(rows) = &data.recommendations {
        doc.table(
            &format!("{} by CSV record", data.detail_title()),
            &data.recommendation_headers(),
            rows.iter().map(|row| {
                let mut cells = vec![row.record.to_string()];
                cells.extend(row.cells().map(str::to_owned));
                cells
            }),
        )?;
    }
    if html {
        writeln!(doc.out, "</main></body></html>")?;
    }
    Ok(())
}

struct Document<W> {
    out: W,
    html: bool,
}

impl<W: Write> Document<W> {
    fn notice(&mut self, text: &str) -> io::Result<()> {
        if self.html {
            writeln!(self.out, "<p class=\"notice\">{}</p>", escape(text))
        } else {
            writeln!(self.out, "> **Check the export:** {text}\n")
        }
    }

    fn note(&mut self, text: &str) -> io::Result<()> {
        if self.html {
            writeln!(self.out, "<p>{}</p>", escape(text))
        } else {
            writeln!(self.out, "{text}\n")
        }
    }

    fn table(
        &mut self,
        title: &str,
        headers: &[impl Borrow<str>],
        rows: impl IntoIterator<Item = Vec<String>>,
    ) -> io::Result<()> {
        if self.html {
            write!(
                self.out,
                "<section><h2>{title}</h2><div class=\"scroll\" role=\"region\" aria-label=\"{title}\" tabindex=\"0\"><table><thead><tr>"
            )?;
            for heading in headers {
                write!(self.out, "<th scope=\"col\">{}</th>", heading.borrow())?;
            }
            writeln!(self.out, "</tr></thead><tbody>")?;
            for row in rows {
                write!(self.out, "<tr>")?;
                for value in row {
                    write!(self.out, "<td>{}</td>", escape(&value))?;
                }
                writeln!(self.out, "</tr>")?;
            }
            writeln!(self.out, "</tbody></table></div></section>")
        } else {
            writeln!(
                self.out,
                "## {title}\n\n| {} |\n{}|",
                headers.join(" | "),
                "|---".repeat(headers.len())
            )?;
            for row in rows {
                for value in row {
                    let mut cell = String::new();
                    for ch in escape(&value).chars() {
                        if "\\|`*_~[]()!".contains(ch) {
                            cell.push('\\');
                        }
                        cell.push(ch);
                    }
                    write!(self.out, "| {cell} ")?;
                }
                writeln!(self.out, "|")?;
            }
            writeln!(self.out)
        }
    }
}
