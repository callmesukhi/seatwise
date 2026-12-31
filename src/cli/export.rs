//! Local report files. Renderers receive only the fields the operator chose to save.

mod document;
mod workbook;

use std::borrow::Cow;
use std::io::{BufWriter, Write};
use std::path::Path;

use serde::Serialize;

use super::{ReportDetails, Result, gap_text, write_private_file};
use crate::report::{Estimate, Impact, Report, Summary};
use crate::{Decision, EvidenceGap, Recommendation, Seat};

const PROJECTION: &str = "Projections include all proposals, not just changes eligible for automation. Reviews and exclusions keep their seats.";
const USAGE_NOTE: &str = "Active paid counts paid assignments with dated activity inside a product window, including views. It does not establish a need for a paid seat.";
const USAGE_HEADERS: [&str; 7] = [
    "Population",
    "Status",
    "Full",
    "Dev",
    "Collab",
    "View",
    "Active paid",
];

fn usage_rows(
    s: &Summary,
) -> impl Iterator<Item = (&str, &'static str, [usize; 4], Option<usize>)> {
    s.usage.iter().flat_map(|group| {
        let tiers = [Seat::Full, Seat::Dev, Seat::Collab, Seat::View].map(Seat::as_str);
        let name = group.population.as_str();
        [
            (
                name,
                "Assigned",
                tiers.map(|seat| group.seats.get(&seat).map_or(0, |c| c.assigned)),
                Some(group.paid_active),
            ),
            (
                name,
                "Projected",
                tiers.map(|seat| group.seats.get(&seat).map_or(0, |c| c.projected)),
                None,
            ),
        ]
    })
}
const ACTIVITY_WARNING: &str =
    "Missing or unknown activity columns. Check the export with seatwise doctor.";
const NO_PRICES: &str =
    "No billing terms configured. Costs and purchased capacity are not estimated.";
pub(super) const PREPAID_NOTE: &str = "No mid-term refunds. Renewal estimates include already unused seats and assume new quantities at unchanged rates.";
pub(super) const ASSIGNMENT_NOTE: &str =
    "Assumes the next full month is billed on actual assignments at unchanged rates.";

const OVERVIEW_HEADERS: [&str; 6] = [
    "Audited",
    "Changes",
    "Reviews",
    "Keeps",
    "Excluded",
    "Quarantined",
];

fn inventory_headers(billing: Option<&Estimate>) -> Vec<String> {
    let mut headers = vec!["Seat".into(), "Assigned".into(), "Projected".into()];
    if let Some(b) = billing {
        headers.push(format!("Rate / month ({})", b.currency));
        if matches!(b.impact, Impact::Prepaid { .. }) {
            headers.extend(
                ["Purchased", "Unused now", "Reusable after", "Extra needed"].map(String::from),
            );
        }
    }
    headers
}

#[derive(Serialize)]
struct Export<'a> {
    #[serde(flatten)]
    summary: &'a Summary,
    detail_level: ReportDetails,
    #[serde(skip_serializing_if = "Option::is_none")]
    recommendations: Option<Vec<Row<'a>>>,
}

#[derive(Serialize)]
pub(super) struct Row<'a> {
    record: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<&'a str>,
    current: Seat,
    target: Option<Seat>,
    decision: &'static str,
    confidence: Option<String>,
    evidence: Cow<'a, str>,
}

impl<'a> Export<'a> {
    fn new(report: &'a Report, detail_level: ReportDetails) -> Self {
        let recommendations = (detail_level != ReportDetails::Summary).then(|| {
            report
                .records
                .iter()
                .filter_map(|(record, rec)| Row::for_report(*record, rec, detail_level))
                .collect()
        });
        Self {
            summary: &report.summary,
            detail_level,
            recommendations,
        }
    }

    fn recommendation_headers(&self) -> Vec<&'static str> {
        let mut headers = vec!["Record"];
        if self.detail_level == ReportDetails::Emails {
            headers.push("Email");
        }
        headers.extend(["Current", "Target", "Decision", "Confidence", "Evidence"]);
        headers
    }

    fn detail_title(&self) -> &'static str {
        match self.detail_level {
            ReportDetails::FollowUps => "Manual follow-ups",
            ReportDetails::Proposals => "Proposals only",
            _ => "Recommendations",
        }
    }
}

impl<'a> Row<'a> {
    pub(super) fn for_report(
        record: usize,
        rec: &'a Recommendation,
        level: ReportDetails,
    ) -> Option<Self> {
        let follow_up = level == ReportDetails::FollowUps;
        if level == ReportDetails::Summary
            || (follow_up && !rec.needs_human_review())
            || (level == ReportDetails::Proposals && rec.proposed_change().is_none())
        {
            return None;
        }
        let (decision, confidence, evidence) = match rec.decision() {
            Decision::Change { confidence, .. } => (
                "Change",
                Some(confidence),
                Cow::Borrowed(if level == ReportDetails::Proposals {
                    "Activity details omitted. Check evidence before approving."
                } else {
                    rec.reason().as_str()
                }),
            ),
            Decision::Keep { confidence } => (
                "Keep",
                Some(confidence),
                Cow::Borrowed(rec.reason().as_str()),
            ),
            Decision::NeedsReview { gaps } => {
                // The original reason can include a malformed cell or an arbitrary header.
                let evidence = gaps
                    .as_slice()
                    .iter()
                    .map(|gap| match gap {
                        EvidenceGap::UnknownActivityColumn { .. } => {
                            "unrecognized activity column".to_owned()
                        }
                        EvidenceGap::FutureDate { column, .. } if follow_up => {
                            format!("verify future date in `{column}`")
                        }
                        EvidenceGap::FileActivity { .. } if follow_up => {
                            "file created or duplicated; verify the product and required seat"
                                .to_owned()
                        }
                        EvidenceGap::Directory
                        | EvidenceGap::ActivityIdentity
                        | EvidenceGap::NoActivity
                        | EvidenceGap::FutureDate { .. }
                        | EvidenceGap::FileActivity { .. }
                        | EvidenceGap::ColumnMissing { .. }
                        | EvidenceGap::ValueMissing { .. }
                        | EvidenceGap::ValueInvalid { .. }
                        | EvidenceGap::UnknownSeatRequirement { .. }
                        | EvidenceGap::ConflictingRequirements => gap_text(gap),
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                ("Review", None, Cow::Owned(evidence))
            }
        };
        Some(Self {
            record,
            email: (level == ReportDetails::Emails).then(|| rec.user().as_str()),
            current: rec.current_seat(),
            target: rec.proposed_change().map(|change| change.target()),
            decision,
            confidence: confidence.map(|c| format!("{c:?}")),
            evidence,
        })
    }

    pub(super) fn follow_up(&self) -> String {
        format!(
            "Record {}: {} | {}",
            self.record, self.current, self.evidence
        )
    }

    fn cells(&self) -> impl Iterator<Item = &str> {
        self.email.into_iter().chain([
            self.current.as_str(),
            self.target.map_or("", Seat::as_str),
            self.decision,
            self.confidence.as_deref().unwrap_or(""),
            &self.evidence,
        ])
    }
}

pub(super) fn save(path: &Path, report: &Report, details: ReportDetails) -> Result<()> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "json" | "csv" | "html" | "md" | "xlsx") {
        return Err("choose a report path ending in .html, .csv, .json, .md or .xlsx".into());
    }
    write_private_file(path, "report", |file| {
        render(
            &Export::new(report, details),
            &extension,
            BufWriter::new(file),
        )
    })
}

fn render(data: &Export<'_>, extension: &str, mut out: impl Write) -> Result<()> {
    match extension {
        "json" => serde_json::to_writer_pretty(&mut out, data)?,
        "csv" => csv_report(&mut out, data)?,
        "html" | "md" => document::write(&mut out, data, extension == "html")?,
        "xlsx" => workbook::write(&mut out, data)?,
        _ => unreachable!("extension checked before creating the file"),
    }
    out.flush()?;
    Ok(())
}

fn csv_report(out: impl Write, data: &Export<'_>) -> Result<()> {
    let mut csv = csv::Writer::from_writer(out);
    let mut headers = vec!["section", "metric", "value", "current", "target"];
    if data.recommendations.is_some() {
        headers.push("record");
        if data.detail_level == ReportDetails::Emails {
            headers.push("email");
        }
        headers.extend(["decision", "confidence", "evidence"]);
    }
    csv.write_record(&headers)?;
    let mut metric = |section: &str, key: &str, value: &str, current: &str, target: &str| {
        let mut row = vec![section, key, value, current, target];
        row.resize(headers.len(), "");
        csv.write_record(row)
    };
    let s = data.summary;
    metric("audit", "as_of", &s.as_of, "", "")?;
    if data.detail_level == ReportDetails::FollowUps {
        metric("audit", "detail_level", "follow_ups", "", "")?;
    } else if data.detail_level == ReportDetails::Proposals {
        metric("audit", "detail_level", "proposals", "", "")?;
    }
    metric("audit", "mapping_version", s.mapping_version, "", "")?;
    metric(
        "audit",
        "activity_gaps",
        &s.activity_gaps.to_string(),
        "",
        "",
    )?;
    for (key, value) in [
        ("audited", s.audited),
        ("excluded", s.excluded),
        ("quarantined", s.quarantined),
        ("changes", s.changes),
        ("non_scim_changes", s.non_scim_changes),
        ("reviews", s.reviews),
        ("keeps", s.keeps),
    ] {
        metric("audit", key, &value.to_string(), "", "")?;
    }
    if let Some(reason) = &s.limitation {
        metric("audit", "limitation", reason, "", "")?;
    }
    for (population, state, counts, active) in usage_rows(s) {
        for (seat, count) in USAGE_HEADERS[2..6].iter().zip(counts) {
            metric("usage", state, &count.to_string(), seat, population)?;
        }
        if let Some(n) = active {
            metric("usage", "paid_active", &n.to_string(), "", population)?;
        }
    }
    for t in &s.transitions {
        metric(
            "transition",
            "count",
            &t.count.to_string(),
            t.current,
            t.target,
        )?;
    }
    for row in &s.seats {
        let seat = row.seat.as_str();
        metric("seat", "assigned", &row.assigned.to_string(), seat, "")?;
        metric("seat", "projected", &row.projected.to_string(), seat, "")?;
        if let Some(price) = row.monthly_price_cents {
            metric("seat", "monthly_price_cents", &price.to_string(), seat, "")?;
        }
        if let Some(c) = &row.capacity {
            for (key, value) in [
                ("purchased", c.purchased),
                ("unused_now", c.unused_now),
                ("reusable_after", c.reusable_after),
                ("additional_needed", c.additional_needed),
            ] {
                metric("seat", key, &value.to_string(), seat, "")?;
            }
        }
    }
    if let Some(b) = &s.billing {
        metric("billing", "currency", &b.currency, "", "")?;
        metric(
            "billing",
            "current_monthly_cents",
            &b.current_monthly_cents.to_string(),
            "",
            "",
        )?;
        metric(
            "billing",
            "projected_monthly_cents",
            &b.projected_monthly_cents.to_string(),
            "",
            "",
        )?;
        match b.impact {
            Impact::Prepaid {
                immediate_savings_cents,
                additional_monthly_cost_cents,
                unused_annual_cost_cents,
                annual_renewal_savings_cents,
            } => {
                metric("billing", "model", "prepaid", "", "")?;
                for (key, value) in [
                    ("immediate_savings_cents", immediate_savings_cents),
                    (
                        "additional_monthly_cost_cents",
                        additional_monthly_cost_cents,
                    ),
                    ("unused_annual_cost_cents", unused_annual_cost_cents),
                    ("annual_renewal_savings_cents", annual_renewal_savings_cents),
                ] {
                    metric("billing", key, &value.to_string(), "", "")?;
                }
            }
            Impact::PerAssignment {
                next_month_savings_cents,
            } => {
                metric("billing", "model", "per_assignment", "", "")?;
                metric(
                    "billing",
                    "next_month_savings_cents",
                    &next_month_savings_cents.to_string(),
                    "",
                    "",
                )?;
            }
        }
    }
    if let Some(rows) = &data.recommendations {
        for row in rows {
            let record = row.record.to_string();
            let mut fields = vec![
                "recommendation",
                "",
                "",
                row.current.as_str(),
                row.target.map_or("", Seat::as_str),
                &record,
            ];
            let email = row.email.map(csv_email);
            fields.extend(email.as_deref());
            fields.extend([
                row.decision,
                row.confidence.as_deref().unwrap_or(""),
                &row.evidence,
            ]);
            csv.write_record(fields)?;
        }
    }
    csv.flush()?;
    Ok(())
}

fn csv_email(email: &str) -> Cow<'_, str> {
    if crate::formula_like(email) {
        Cow::Owned(format!("'{email}"))
    } else {
        Cow::Borrowed(email)
    }
}

fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            '\u{fffe}' | '\u{ffff}' => output.extend(ch.escape_unicode()),
            c if c.is_control() => output.extend(c.escape_default()),
            c => output.push(c),
        }
    }
    output
}

pub(super) fn decimal(cents: i128) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let amount = cents.unsigned_abs();
    format!("{sign}{}.{:02}", amount / 100, amount % 100)
}

pub(super) fn amounts(estimate: &Estimate) -> Vec<(&'static str, String)> {
    let money = |value| format!("{} {}", estimate.currency, decimal(value));
    let current = money(estimate.current_monthly_cents);
    let projected = money(estimate.projected_monthly_cents);
    match estimate.impact {
        Impact::Prepaid {
            immediate_savings_cents,
            additional_monthly_cost_cents,
            unused_annual_cost_cents,
            annual_renewal_savings_cents,
        } => vec![
            ("Current commitment / month", current),
            ("Projected at renewal / month", projected),
            ("Immediate invoice savings", money(immediate_savings_cents)),
            (
                "Additional seat cost / month",
                money(additional_monthly_cost_cents),
            ),
            (
                "Unused capacity cost / year",
                money(unused_annual_cost_cents),
            ),
            (
                if annual_renewal_savings_cents < 0 {
                    "Potential annual increase at renewal"
                } else {
                    "Potential annual savings at renewal"
                },
                money(annual_renewal_savings_cents.abs()),
            ),
        ],
        Impact::PerAssignment {
            next_month_savings_cents,
        } => vec![
            ("Current assignments / month", current),
            ("Projected next monthly bill", projected),
            (
                if next_month_savings_cents < 0 {
                    "Estimated next bill increase"
                } else {
                    "Estimated next bill savings"
                },
                money(next_month_savings_cents.abs()),
            ),
        ],
    }
}
