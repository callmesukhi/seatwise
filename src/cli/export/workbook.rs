//! A small SpreadsheetML workbook: one projection sheet and optional literal evidence.

use std::io::Write;

use rawzip::ZipArchiveWriter;

use super::{
    ACTIVITY_WARNING, ASSIGNMENT_NOTE, Export, NO_PRICES, OVERVIEW_HEADERS, PREPAID_NOTE,
    PROJECTION, ReportDetails, Result, decimal, escape, inventory_headers,
};
use crate::report::{Estimate, Impact, Summary};

const SHEET: &str =
    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#;
const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const TYPES: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

pub(super) fn write(out: impl Write, data: &Export<'_>) -> Result<()> {
    let mut zip = ZipArchiveWriter::new(out);
    let (mut types, mut sheets, mut links) = (String::new(), String::new(), String::new());
    let mut names = vec!["Overview"];
    if data.recommendations.is_some() {
        names.push(data.detail_title());
    }
    for (i, name) in names.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!(r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="{TYPES}.worksheet+xml"/>"#));
        sheets.push_str(&format!(
            r#"<sheet name="{name}" sheetId="{n}" r:id="sheet{n}"/>"#
        ));
        links.push_str(&format!(r#"<Relationship Id="sheet{n}" Type="{RELATIONS}/worksheet" Target="worksheets/sheet{n}.xml"/>"#));
    }
    let usd = data
        .summary
        .billing
        .as_ref()
        .is_some_and(|b| b.currency == "USD");
    for (name, xml) in [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
            <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
            <Default Extension="xml" ContentType="application/xml"/>
            <Override PartName="/xl/workbook.xml" ContentType="{TYPES}.sheet.main+xml"/>
            <Override PartName="/xl/styles.xml" ContentType="{TYPES}.styles+xml"/>
            {types}</Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PACKAGE}">
            <Relationship Id="book" Type="{RELATIONS}/officeDocument" Target="xl/workbook.xml"/>
            </Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{RELATIONS}">
            <bookViews><workbookView/></bookViews>
            <sheets>{sheets}</sheets><calcPr calcMode="auto" fullCalcOnLoad="1"/></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PACKAGE}">{links}
            <Relationship Id="styles" Type="{RELATIONS}/styles" Target="styles.xml"/>
            </Relationships>"#
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                include_str!("styles.xml"),
                symbol = if usd { "$" } else { "" }
            ),
        ),
    ] {
        part(&mut zip, name, |out| Ok(out.write_all(xml.as_bytes())?))?;
    }
    part(&mut zip, "xl/worksheets/sheet1.xml", |out| {
        overview(out, data.summary)
    })?;
    if let Some(rows) = &data.recommendations {
        if rows.len() > 1_048_575 {
            return Err("too many rows for an Excel worksheet; export CSV or JSON instead".into());
        }
        part(&mut zip, "xl/worksheets/sheet2.xml", |out| {
            let email = data.detail_level == ReportDetails::Emails;
            let (last, width) = if email { ("G", 7) } else { ("F", 6) };
            write!(
                out,
                r#"{SHEET}<sheetViews><sheetView workbookViewId="0">
                <pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/>
                </sheetView></sheetViews><cols>
                <col min="1" max="1" width="12" customWidth="1"/>
                <col min="2" max="2" width="34" customWidth="1"/>
                <col min="3" max="{}" width="17" customWidth="1"/>
                <col min="{width}" max="{width}" width="85" customWidth="1"/>
                </cols><sheetData>"#,
                width - 1
            )?;
            headings(out, 1, &data.recommendation_headers())?;
            for (i, row) in rows.iter().enumerate() {
                let mut cells = vec![Cell::Input(row.record)];
                cells.extend(row.cells().map(Cell::Text));
                let height = (18 * (1 + row.evidence.chars().count().div_ceil(70))).min(400);
                write_row(out, i + 2, height, &cells)?;
            }
            write!(
                out,
                r#"</sheetData><autoFilter ref="A1:{last}{}"/></worksheet>"#,
                rows.len() + 1
            )?;
            Ok(())
        })?;
    }
    zip.finish()?;
    Ok(())
}

fn part(
    zip: &mut ZipArchiveWriter<impl Write>,
    name: &str,
    write_xml: impl FnOnce(&mut dyn Write) -> Result<()>,
) -> Result<()> {
    let (entry, config) = zip.new_file(name).start()?;
    let mut writer = config.wrap(entry);
    write_xml(&mut writer)?;
    let (entry, descriptor) = writer.finish()?;
    entry.finish(descriptor)?;
    Ok(())
}

fn overview(out: &mut dyn Write, s: &Summary) -> Result<()> {
    use Cell::*;
    write!(
        out,
        r#"{SHEET}<cols>
        <col min="1" max="1" width="39" customWidth="1"/>
        <col min="2" max="8" width="21" customWidth="1"/>
        </cols><sheetData>"#
    )?;
    write_row(
        out,
        1,
        32,
        &[Heading("Seatwise  /  Figma seat audit  /  Read-only")],
    )?;
    write_row(
        out,
        2,
        24,
        &[Text(&format!(
            "Source: Figma People CSV, {} UTC. Product mapping {}.",
            s.as_of, s.mapping_version
        ))],
    )?;
    write_row(out, 3, 24, &[Text(PROJECTION)])?;
    headings(out, 4, &OVERVIEW_HEADERS)?;
    write_row(
        out,
        5,
        25,
        &[
            Count("SUM(B5:D5)".into(), s.audited),
            Count("SUM(B14:E17)".into(), s.changes),
            Input(s.reviews),
            Input(s.keeps),
            Input(s.excluded),
            Input(s.quarantined),
        ],
    )?;
    if s.activity_gaps {
        write_row(out, 6, 24, &[Text(ACTIVITY_WARNING)])?;
    }

    headings(out, 7, &inventory_headers(s.billing.as_ref()))?;
    // Every row of the transition matrix is an origin; every column is a destination.
    for (i, (r, col)) in s.seats.iter().zip('B'..='E').enumerate() {
        let n = i + 8;
        let from = i + 14;
        let mut cells = vec![
            Text(r.seat.as_str()),
            Input(r.assigned),
            Count(
                format!("B{n}-SUM(B{from}:E{from})+SUM({col}14:{col}17)"),
                r.projected,
            ),
        ];
        if let Some(price) = r.monthly_price_cents {
            cells.push(if r.seat.is_paid() {
                Rate(price)
            } else {
                Text("Free")
            });
        }
        if let Some(c) = &r.capacity {
            cells.extend([
                Purchased(c.purchased),
                Count(format!("MAX(E{n}-B{n},0)"), c.unused_now),
                Count(format!("MAX(E{n}-C{n},0)"), c.reusable_after),
                Count(format!("MAX(C{n}-E{n},0)"), c.additional_needed),
            ]);
        }
        write_row(out, n, 22, &cells)?;
    }
    let tiers = s.seats.each_ref().map(|r| r.seat.as_str());
    let mut matrix = vec!["Proposed moves: from / to"];
    matrix.extend(tiers);
    headings(out, 13, &matrix)?;
    for (i, from) in tiers.iter().enumerate() {
        let mut cells = vec![Text(from)];
        for to in tiers {
            let count = s
                .transitions
                .iter()
                .find(|t| t.current == *from && t.target == to)
                .map_or(0, |t| t.count);
            cells.push(Input(count));
        }
        write_row(out, i + 14, 22, &cells)?;
    }
    if let Some(b) = &s.billing {
        financials(out, b)?;
        write_row(
            out,
            27,
            28,
            &[Text(
                "Source: billing in the audit configuration (yellow inputs). Parentheses indicate a cost increase. A dash means zero.",
            )],
        )?;
    } else {
        write_row(
            out,
            19,
            30,
            &[Text(s.limitation.as_deref().unwrap_or(NO_PRICES))],
        )?;
    }
    write_row(
        out,
        29,
        24,
        &[
            Text("Proposals without confirmed SCIM"),
            Input(s.non_scim_changes),
        ],
    )?;
    write_row(out, 30, 36, &[Text(super::USAGE_NOTE)])?;
    headings(out, 31, &super::USAGE_HEADERS)?;
    for (i, (name, state, counts, active)) in super::usage_rows(s).enumerate() {
        if i + 32 > 1_048_576 {
            return Err("too many departments for Excel; export CSV or JSON instead".into());
        }
        let mut cells = vec![Text(name), Text(state)];
        cells.extend(counts.map(Input));
        cells.extend(active.map(Input));
        write_row(out, i + 32, 24, &cells)?;
    }
    write!(out, "</sheetData><mergeCells>")?;
    for n in [1, 2, 3, 6, 19, 26, 27, 30] {
        write!(out, r#"<mergeCell ref="A{n}:H{n}"/>"#)?;
    }
    write!(out, "</mergeCells></worksheet>")?;
    Ok(())
}

fn financials(out: &mut dyn Write, b: &Estimate) -> Result<()> {
    use Cell::*;
    let currency = &b.currency;
    let current = b.current_monthly_cents;
    let projected = Money(
        "ROUND(SUMPRODUCT(C8:C10,D8:D10),2)",
        b.projected_monthly_cents,
    );
    match b.impact {
        Impact::Prepaid {
            immediate_savings_cents,
            additional_monthly_cost_cents,
            unused_annual_cost_cents,
            annual_renewal_savings_cents,
        } => {
            write_row(
                out,
                19,
                26,
                &[Heading(&format!("Prepaid estimates ({currency})"))],
            )?;
            write_row(
                out,
                20,
                22,
                &[
                    Text("Current commitment / month"),
                    Money("ROUND(SUMPRODUCT(E8:E10,D8:D10),2)", current),
                    Text("Months / year"),
                    Input(12),
                ],
            )?;
            write_row(
                out,
                21,
                22,
                &[Text("Projected at renewal / month"), projected],
            )?;
            write_row(
                out,
                22,
                22,
                &[
                    Text("Immediate invoice savings"),
                    Money("0", immediate_savings_cents),
                ],
            )?;
            write_row(
                out,
                23,
                22,
                &[
                    Text("Additional seat cost / month"),
                    Money(
                        "ROUND(SUMPRODUCT(H8:H10,D8:D10),2)",
                        additional_monthly_cost_cents,
                    ),
                ],
            )?;
            write_row(
                out,
                24,
                22,
                &[
                    Text("Unused capacity cost / year"),
                    Money(
                        "ROUND(SUMPRODUCT(F8:F10,D8:D10)*D20,2)",
                        unused_annual_cost_cents,
                    ),
                ],
            )?;
            write_row(
                out,
                25,
                22,
                &[
                    Text("Potential annual savings at renewal"),
                    Money("ROUND((B20-B21)*D20,2)", annual_renewal_savings_cents),
                ],
            )?;
            write_row(out, 26, 28, &[Text(PREPAID_NOTE)])?;
        }
        Impact::PerAssignment {
            next_month_savings_cents,
        } => {
            write_row(
                out,
                19,
                26,
                &[Heading(&format!(
                    "Pay-per-assignment estimates ({currency})"
                ))],
            )?;
            write_row(
                out,
                20,
                22,
                &[
                    Text("Current assignments / month"),
                    Money("ROUND(SUMPRODUCT(B8:B10,D8:D10),2)", current),
                ],
            )?;
            write_row(
                out,
                21,
                22,
                &[Text("Projected next monthly bill"), projected],
            )?;
            write_row(
                out,
                22,
                22,
                &[
                    Text("Estimated next bill savings"),
                    Money("ROUND(B20-B21,2)", next_month_savings_cents),
                ],
            )?;
            write_row(out, 26, 28, &[Text(ASSIGNMENT_NOTE)])?;
        }
    }
    Ok(())
}

enum Cell<'a> {
    Heading(&'a str),
    Text(&'a str),
    Input(usize),
    Purchased(usize),
    Rate(u32),
    Count(String, usize),
    Money(&'static str, i128),
}

fn headings(out: &mut dyn Write, n: usize, labels: &[impl AsRef<str>]) -> Result<()> {
    let cells: Vec<_> = labels.iter().map(|s| Cell::Heading(s.as_ref())).collect();
    write_row(out, n, 26, &cells)
}

fn write_row(out: &mut dyn Write, n: usize, height: usize, cells: &[Cell<'_>]) -> Result<()> {
    write!(out, r#"<row r="{n}" ht="{height}" customHeight="1">"#)?;
    for (col, cell) in ('A'..='Z').zip(cells) {
        write!(out, r#"<c r="{col}{n}" "#)?;
        match cell {
            Cell::Heading(text) | Cell::Text(text) => {
                if text.encode_utf16().count() > 32_767 {
                    return Err(
                        "text exceeds Excel's cell limit; export CSV or JSON instead".into(),
                    );
                }
                let style = u8::from(matches!(cell, Cell::Heading(_)));
                write!(
                    out,
                    r#"s="{style}" t="inlineStr"><is><t>{}</t></is>"#,
                    escape(text)
                )?;
            }
            Cell::Input(value) => write!(out, r#"s="2"><v>{value}</v>"#)?,
            Cell::Purchased(value) => write!(out, r#"s="3"><v>{value}</v>"#)?,
            Cell::Rate(value) => write!(out, r#"s="4"><v>{}</v>"#, decimal((*value).into()))?,
            Cell::Count(formula, value) => write!(out, r#"s="5"><f>{formula}</f><v>{value}</v>"#)?,
            Cell::Money(formula, cents) => {
                if cents.unsigned_abs() > 999_999_999_999_999 {
                    return Err(
                        "amount exceeds Excel's 15-digit precision; export CSV or JSON instead"
                            .into(),
                    );
                }
                write!(out, r#"s="6"><f>{formula}</f><v>{}</v>"#, decimal(*cents))?;
            }
        }
        write!(out, "</c>")?;
    }
    write!(out, "</row>")?;
    Ok(())
}
