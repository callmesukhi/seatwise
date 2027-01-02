//! Consolidate local subscriptions without merging identities or converting currencies.

pub(super) mod delivery;
mod executive;
mod grouped;
mod pricing;
mod readiness;

pub(in crate::cli) use pricing::{compare_peak_terms, compare_terms, pricing_template};
pub(super) use pricing::{compare_pricing, guided_offer, price_change, pricing_preview};
pub(super) use readiness::check_all;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jiff::civil::Date;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    ForecastBasis, Profile, ReportDetails, Result, Show, Summary, Terminal, audit_records,
    decision_counts, evaluate_bytes, export_json, figma_tenant, load, parse_date, profiles, source,
    summarize,
};
use crate::apps::{
    contracts::{AllocationLimit, agreement},
    evidence::{Action, Finding, Outcome},
    portfolio::{
        ApplicationHistory, ApplicationOverview, BlockedQuantity, CostChange, Costs, History,
        InputStatus, InvoiceMix, PortfolioOwnership, Prepaid, Proposal, QuantityComparison,
        RenewalOutlook, ScheduleChecks, ScheduleGuard, Totals, Trend,
        document::{Document, SUMMARY_LIMIT_MIB},
        figma, report_versions, totals,
    },
};
use crate::cli::{
    config_text,
    export::{Row, decimal},
    load_audit_people,
    managed::read_artifact,
    parse_config, review,
};
use crate::people::{InventoryWindow, fresh_export, today};
use crate::report::{Report, Transition};

pub(super) use crate::apps::portfolio::document::{VERSION, notice_deadline};
type Entry = crate::apps::portfolio::document::Entry<ReportDetails>;
pub(super) type Portfolio = Document<ReportDetails>;

impl Portfolio {
    pub(super) fn proposals(bytes: &[u8]) -> Result<Self> {
        let saved: Self = serde_json::from_slice(bytes).map_err(|_| "invalid proposal audit")?;
        if saved.kind != "portfolio"
            || saved.detail_level != ReportDetails::Proposals
            || saved.reports.is_empty()
            || saved
                .reports
                .values()
                .any(|e| e.detail_level != saved.detail_level)
        {
            return Err("use audit --all --report-details proposals".into());
        }
        let date = parse_date(&saved.run_date)?;
        if !fresh_export(date, today())
            || saved
                .reports
                .values()
                .any(|e| e.summary.as_of > saved.run_date)
        {
            return Err(
                "use a proposal audit from today or yesterday UTC with no later inventories".into(),
            );
        }
        // The CLI writes this exact format. Reject ambiguous inputs such as
        // duplicate profile keys before binding a new sheet to the file.
        if serde_json::to_vec_pretty(&saved)? != bytes {
            return Err("use the original unedited Seatwise proposal audit".into());
        }
        Ok(saved)
    }

    pub(super) fn check_totals(&self, proposals: usize) -> Result<()> {
        let summaries = self.reports.values().map(|e| &e.summary);
        let (version, _) = report_versions(summaries.clone());
        if self.version != version
            || self.totals.changes != proposals
            || self.totals != totals(summaries, version)?
        {
            return Err("portfolio totals do not match the current proposal audit".into());
        }
        Ok(())
    }
}

fn display<Level>(ui: &mut Terminal<'_>, portfolio: &Document<Level>) -> Result<()> {
    let t = &portfolio.totals;
    writeln!(
        ui.out,
        "{} UTC | subscriptions: {} | audited assignments: {} | {} | {} excluded | {} quarantined",
        portfolio.run_date,
        portfolio.reports.len(),
        t.audited,
        decision_counts(t.changes, t.reviews, t.keeps),
        t.excluded,
        t.quarantined
    )?;
    display_costs(ui, t, ForecastBasis::Proposals)
}

fn preview_basis(decisions: Option<&super::handoff::decisions::Summary>) -> ForecastBasis {
    if decisions.is_some() {
        ForecastBasis::Accepted
    } else {
        ForecastBasis::Proposals
    }
}

#[derive(Serialize)]
struct Movement {
    action: Action,
    target: Option<String>,
    access_loss_review: bool,
    assignments: usize,
}

#[derive(Serialize)]
pub(super) struct Scenario {
    pub(super) summary: Summary,
    #[serde(flatten)]
    movements: Movements,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Movements {
    Mapped {
        by_license: BTreeMap<String, Movement>,
    },
    // The same source seat can have several destinations.
    Figma {
        seat_transitions: Vec<Transition>,
        non_scim_changes: usize,
    },
}

impl Scenario {
    pub(super) fn new(summary: Summary, rows: &[Finding]) -> Self {
        let mut by_license = BTreeMap::new();
        // The profile has exactly one rule per source license.
        for row in rows {
            if let Outcome::Propose(action) = row.outcome {
                let movement = by_license
                    .entry(row.license.clone())
                    .or_insert_with(|| Movement {
                        action,
                        target: row.target.clone(),
                        access_loss_review: action.access_risk(),
                        assignments: 0,
                    });
                movement.assignments += 1;
            }
        }
        Self {
            summary,
            movements: Movements::Mapped { by_license },
        }
    }

    pub(super) fn is_figma(&self) -> bool {
        matches!(self.movements, Movements::Figma { .. })
    }
}

pub(super) fn preview(
    ui: &mut Terminal<'_>,
    scenarios: &BTreeMap<&str, Scenario>,
    view: &super::handoff::PreviewOptions,
    decisions: Option<&super::handoff::decisions::Summary>,
) -> Result<()> {
    let (version, preview_version) = report_versions(scenarios.values().map(|s| &s.summary));
    let totals = totals(scenarios.values().map(|s| &s.summary), version)?;
    if view.by_application {
        return preview_applications(ui, scenarios, &totals, view, decisions);
    }
    if view.json {
        #[derive(Serialize)]
        struct Preview<'a> {
            kind: &'static str,
            version: u8,
            #[serde(skip_serializing_if = "Option::is_none")]
            decisions: Option<&'a super::handoff::decisions::Summary>,
            scenarios: &'a BTreeMap<&'a str, Scenario>,
            totals: Totals,
        }
        let preview = Preview {
            kind: "manual_selection_preview",
            version: match (
                decisions.is_some(),
                scenarios.values().any(Scenario::is_figma),
            ) {
                (true, true) => 6,
                (true, false) => 5,
                (false, true) => 4,
                (false, false) => preview_version,
            },
            decisions,
            scenarios,
            totals,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&preview)?)?;
        return Ok(());
    }
    let unchanged = scenarios
        .values()
        .filter(|s| s.summary.changes == 0)
        .count();
    if let Some(summary) = decisions {
        summary.display(ui)?;
    }
    let changed = scenarios.len() - unchanged;
    writeln!(
        ui.out,
        "{} selected proposal{} across {changed} subscription{}. Unselected assignments stay unchanged.",
        totals.changes,
        if totals.changes == 1 { "" } else { "s" },
        if changed == 1 { "" } else { "s" },
    )?;
    if unchanged > 0 && decisions.is_none() {
        writeln!(
            ui.out,
            "{unchanged} additional subscriptions included unchanged for shared billing only."
        )?;
    }
    let basis = preview_basis(decisions);
    for (key, scenario) in scenarios {
        let s = &scenario.summary;
        writeln!(
            ui.out,
            "{key} / {} | {} UTC | {} selected",
            s.application, s.as_of, s.changes
        )?;
        match &scenario.movements {
            Movements::Mapped { by_license } => {
                for (license, movement) in by_license {
                    write!(
                        ui.out,
                        "  {} {license}: {}",
                        movement.assignments,
                        movement.action.key()
                    )?;
                    if let Some(target) = &movement.target {
                        write!(ui.out, " -> {target}")?;
                    }
                    if movement.access_loss_review {
                        write!(ui.out, " (access loss: separate review required)")?;
                    }
                    writeln!(ui.out)?;
                }
            }
            Movements::Figma {
                seat_transitions,
                non_scim_changes,
            } => {
                for movement in seat_transitions {
                    writeln!(
                        ui.out,
                        "  {} {} -> {}",
                        movement.count, movement.current, movement.target
                    )?;
                }
                if s.changes != 0 {
                    writeln!(
                        ui.out,
                        "  {non_scim_changes} without confirmed SCIM provisioning. Figma requires separate approval and verification."
                    )?;
                }
            }
        }
        super::display_selection_estimate(ui, s, basis)?;
    }
    if decisions.is_some() {
        writeln!(
            ui.out,
            "Totals for every subscription in the reviewed portfolio:"
        )?;
    } else if unchanged == 0 {
        writeln!(ui.out, "Totals for selected subscriptions only:")?;
    } else {
        writeln!(ui.out, "Totals including unchanged agreement members:")?;
    }
    display_costs(ui, &totals, basis)?;
    writeln!(
        ui.out,
        "Preview only. No worklist saved or changes authorized."
    )?;
    Ok(())
}

fn preview_applications(
    ui: &mut Terminal<'_>,
    scenarios: &BTreeMap<&str, Scenario>,
    totals: &Totals,
    view: &super::handoff::PreviewOptions,
    decisions: Option<&super::handoff::decisions::Summary>,
) -> Result<()> {
    #[derive(Serialize)]
    struct Preview<'a> {
        kind: &'static str,
        version: u8,
        scope: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        decisions: Option<&'a super::handoff::decisions::Summary>,
        access_loss: BTreeMap<&'a str, usize>,
        figma_non_scim_changes: usize,
        #[serde(flatten)]
        overview: ApplicationOverview<'a>,
    }
    let overview =
        crate::apps::portfolio::overview(scenarios.values().map(|s| &s.summary), totals)?;
    let mut access_loss = BTreeMap::new();
    let mut figma_non_scim_changes = 0;
    for scenario in scenarios.values() {
        match &scenario.movements {
            Movements::Mapped { by_license } => {
                for m in by_license.values().filter(|m| m.access_loss_review) {
                    *access_loss
                        .entry(scenario.summary.application.as_str())
                        .or_default() += m.assignments;
                }
            }
            Movements::Figma {
                non_scim_changes, ..
            } => figma_non_scim_changes += non_scim_changes,
        }
    }
    if let Some(path) = &view.dashboard {
        grouped::selection(
            path,
            &overview,
            decisions.map(|summary| &summary.counts),
            &access_loss,
            figma_non_scim_changes,
        )?;
    }
    if view.json {
        let report = Preview {
            kind: "application_selection_preview",
            version: 1,
            scope: if decisions.is_some() {
                "reviewed_portfolio"
            } else {
                "selected_subscriptions"
            },
            decisions,
            access_loss,
            figma_non_scim_changes,
            overview,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    if let Some(summary) = decisions {
        summary.display(ui)?;
        writeln!(
            ui.out,
            "Accepted changes only. All reviewed subscriptions included."
        )?;
    } else {
        writeln!(
            ui.out,
            "Selected subscriptions and explicitly unchanged agreement members only."
        )?;
    }
    for (app, n) in access_loss {
        writeln!(
            ui.out,
            "{app}: {n} with potential access loss. Separate review required."
        )?;
    }
    if overview
        .applications
        .get("figma")
        .is_some_and(|a| a.changes > 0)
    {
        writeln!(
            ui.out,
            "Figma: {figma_non_scim_changes} without confirmed SCIM provisioning. Separate approval and verification required."
        )?;
    }
    writeln!(
        ui.out,
        "Preview only. No worklist saved or changes authorized."
    )?;
    if view.dashboard.is_some() {
        writeln!(ui.out, "Private selection forecast saved.")?;
    }
    display_application_totals(ui, totals, &overview, preview_basis(decisions))
}

fn display_costs(ui: &mut Terminal<'_>, t: &Totals, basis: ForecastBasis) -> Result<()> {
    for (id, group) in &t.agreements {
        write!(
            ui.out,
            "Agreement {id} ({} subscriptions in scope) | ",
            group.subscriptions
        )?;
        if let Some(b) = &group.billing {
            writeln!(
                ui.out,
                "{} monthly {} | next-month savings {} | potential annual renewal savings {} (included in totals)",
                group.currency,
                decimal(b.current_monthly_cents),
                decimal(b.next_month_savings_cents),
                decimal(b.renewal_annual_savings_cents)
            )?;
            if let Some(pool) = &b.pool {
                write!(
                    ui.out,
                    "  Pooled billable seats: {} now | {} next month | {} at renewal unchanged",
                    pool.current, pool.next, pool.retained
                )?;
                if let Some(label) = basis.movements() {
                    write!(ui.out, " | {} at renewal after {label}", pool.renewal)?;
                }
                writeln!(ui.out)?;
            }
        } else if group.above_cap {
            writeln!(
                ui.out,
                "No combined estimate: billable quantities exceed the agreement allocation cap."
            )?;
        } else {
            writeln!(
                ui.out,
                "No combined estimate: include all members with valid prices and the same UTC inventory date."
            )?;
        }
    }
    display_currencies(ui, &t.currencies, basis)?;
    if t.without_estimate > 0 {
        writeln!(
            ui.out,
            "{} subscriptions excluded from financial totals.",
            t.without_estimate
        )?;
    }
    Ok(())
}

fn display_forecast(
    ui: &mut Terminal<'_>,
    currency: &str,
    c: &Costs,
    basis: ForecastBasis,
) -> Result<()> {
    writeln!(
        ui.out,
        "{currency} ({} priced) | monthly {} | estimated next-month savings {} | potential annual renewal savings {}",
        c.subscriptions,
        decimal(c.current_monthly_cents),
        decimal(c.next_month_savings_cents),
        decimal(c.renewal_annual_savings_cents)
    )?;
    if let Some(split) = c.renewal_split {
        super::display_renewal_split(ui, currency, split, basis)?;
    }
    Ok(())
}

fn display_currencies(
    ui: &mut Terminal<'_>,
    currencies: &BTreeMap<String, Costs>,
    basis: ForecastBasis,
) -> Result<()> {
    for (currency, c) in currencies {
        display_forecast(ui, currency, c, basis)?;
        if let Some(p) = &c.prepaid {
            writeln!(
                ui.out,
                "  Prepaid ({} subscriptions) | {} purchased | {} unused now | {} reclaimable | {} spares used | {} reusable after | {} extra needed",
                p.subscriptions,
                p.purchased,
                p.unused_now,
                p.reclaimable,
                p.spares_used,
                p.reusable_after,
                p.additional_needed
            )?;
        }
        if let Some(g) = &c.growth {
            writeln!(
                ui.out,
                "  Planned growth ({} subscriptions) | monthly cost avoidance {currency} {} (not invoice savings)",
                g.subscriptions,
                decimal(g.cost_avoidance_monthly_cents)
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Snapshot {
    date: Date,
    pub(super) profile: [u8; 32],
    pub(super) inventory: [u8; 32],
}

#[derive(Default)]
pub(super) struct Coverage {
    agreements: Option<super::Agreements>,
    pub(super) checks: ScheduleChecks,
    pub(super) check_dependencies: bool,
    pub(super) grants: super::grants::Exports,
    pub(super) subscriptions: agreement::SubscriptionIndex,
    snapshots: BTreeMap<String, Snapshot>,
    pub(super) originals: BTreeMap<String, PathBuf>,
}

impl Coverage {
    pub(super) fn check_saved_roster(&self, p: &Profile, rows: &[Finding]) -> Result<()> {
        if self.check_dependencies && p.scheduled_roster_sha256.is_some() {
            delivery::Population::NONE.check_mapped(p, rows, None)?;
        }
        Ok(())
    }

    pub(super) fn agreement(&mut self, p: &Profile) -> Result<Option<agreement::Agreement>> {
        let book = match &self.agreements {
            Some(book) => book,
            None => self.agreements.insert(super::Agreements::read()?),
        };
        Ok(book.resolve(p)?)
    }

    pub(super) fn check_subscription(&mut self, p: &Profile, account: Option<&str>) -> Result<()> {
        let mut scope = p.scope();
        scope.account = account;
        self.subscriptions
            .include_profile(scope, p.policy.as_ref(), p.contract.as_ref())?;
        Ok(())
    }

    // Inboxes roll over independently. Compare identities only when a sibling
    // already has a snapshot for the proposed day, never against yesterday's users.
    pub(super) fn check_sibling_edition(&mut self, other: &Profile, day: Date) -> Result<()> {
        self.check_subscription(other, other.account.as_deref())?;
        let path = match source(Some(other), None, None, None)? {
            (Some(path), Some(date), None) if date == day => path.to_owned(),
            (None, None, Some(dir)) => match crate::cli::activity::latest_delivery(dir, today())? {
                Some((path, date)) if date == day => path,
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        let policy = other.policy.as_ref().ok_or("missing edition policy")?;
        let file = crate::cli::managed::open_artifact(
            &path,
            "same-day edition inventory",
            crate::apps::EVIDENCE_MIB,
        )?;
        let evaluated = self
            .subscriptions
            .evaluate(other.scope(), file, policy, day, None)
            .map_err(|_| "check the other edition's same-day inventory before saving")?;
        self.check_saved_roster(other, &evaluated.rows)?;
        Ok(())
    }

    // A linked add-on can be read several times, but is only counted as a
    // subscription when selected in its own right.
    pub(super) fn snapshot(
        &mut self,
        key: &str,
        p: &Profile,
        date: Date,
        bytes: &[u8],
    ) -> Result<Snapshot> {
        let current = Snapshot {
            date,
            profile: Sha256::digest(serde_json::to_vec(p)?).into(),
            inventory: Sha256::digest(bytes).into(),
        };
        if *self.snapshots.entry(key.to_owned()).or_insert(current) != current {
            return Err(format!(
                "inconsistent snapshot for {key}; check linked profiles, inventory dates and CSVs"
            )
            .into());
        }
        Ok(current)
    }

    pub(super) fn check(
        &mut self,
        key: &str,
        p: &Profile,
        account: Option<&str>,
        date: Date,
        bytes: &[u8],
    ) -> Result<()> {
        self.check_subscription(p, account)?;
        let snapshot = self.snapshot(key, p, date, bytes)?;
        self.subscriptions
            .inventory(&p.application, snapshot.inventory)?;
        Ok(())
    }
}

pub(super) struct FigmaAudit {
    config: crate::Config,
    people: crate::People,
    date: Date,
    pub(super) report: Report,
    pub(super) review_id: String,
}

impl FigmaAudit {
    pub(super) fn load(
        key: &str,
        profile: &Profile,
        path: &Path,
        date: Date,
        bytes: &[u8],
        coverage: &mut Coverage,
    ) -> Result<Self> {
        let file = profile
            .config
            .as_deref()
            .ok_or("expected a Figma profile")?;
        let text = config_text(file)?;
        let config = parse_config(&text, &file.to_string_lossy())?;
        let config = super::with_figma_evidence(profile, config, date)?;
        let account = figma_tenant(&config, profile.account.as_deref())?;
        coverage.check(key, profile, account, date, bytes)?;
        let people = load_audit_people(path, bytes)?;
        config.check_profile_directory(&people, date)?;
        coverage
            .checks
            .observe_settings(key, profile, None, Some(text.as_bytes()))?;
        coverage
            .checks
            .observe_figma(&profile.workspace, account, date, &config, &people);
        let report = Report::audit(&people, &config, date, false);
        let review_id = crate::apps::portfolio::document::ReviewId::figma(
            key,
            profile,
            date,
            text.as_bytes(),
            &config,
            bytes,
        )?;
        Ok(Self {
            config,
            people,
            date,
            report,
            review_id,
        })
    }

    fn entry(&self, profile: &Profile, level: ReportDetails) -> Result<Entry> {
        let records = if level == ReportDetails::Summary {
            None
        } else if level == ReportDetails::Proposals {
            Some(
                self.report
                    .records
                    .iter()
                    .filter_map(|(n, r)| Proposal::figma(*n, r))
                    .map(|p| p.audit_record())
                    .collect(),
            )
        } else if level == ReportDetails::FollowUps {
            Some(
                self.report
                    .records
                    .iter()
                    .filter_map(|(n, r)| super::FollowUp::figma(*n, r))
                    .map(|case| case.json())
                    .collect(),
            )
        } else {
            Some(
                self.report
                    .records
                    .iter()
                    .filter_map(|(n, r)| Row::for_report(*n, r, level))
                    .map(serde_json::to_value)
                    .collect::<std::result::Result<_, _>>()?,
            )
        };
        Ok(Entry {
            version: 1,
            summary: figma(&profile.workspace, &self.report.summary)?,
            detail_level: level,
            notice_deadline: profile
                .renewal
                .as_ref()
                .map(|r| r.deadline())
                .transpose()?
                .map(|d| d.to_string()),
            review_id: level.selectable().then(|| self.review_id.clone()),
            records,
        })
    }

    pub(super) fn check_review(&self, profile: &Profile, previous: &Value) -> Result<()> {
        let level = ReportDetails::review_level(previous)
            .ok_or("Figma preview requires a detailed portfolio with --report-details records, proposals or emails")?;
        if previous != &serde_json::to_value(self.entry(profile, level)?)? {
            return Err("Figma review mismatch; audit the current portfolio again with --report-details records or proposals".into());
        }
        Ok(())
    }

    pub(super) fn limit(&self) -> usize {
        self.config.safety().max_changes_per_run() as usize
    }

    pub(super) fn scenario(
        &self,
        workspace: &str,
        records: &[usize],
        offer: Option<&mut crate::apps::portfolio::pricing::Offer>,
    ) -> Result<Scenario> {
        let mut summary =
            crate::report::Summary::for_selection(&self.people, &self.config, self.date, records)?;
        let scenario = Scenario {
            summary: figma(workspace, &summary)?,
            movements: Movements::Figma {
                seat_transitions: std::mem::take(&mut summary.transitions),
                non_scim_changes: summary.non_scim_changes,
            },
        };
        if let Some(offer) = offer {
            offer.people(workspace, summary)?;
        }
        Ok(scenario)
    }
}

struct Inventory {
    path: PathBuf,
    as_of: Date,
    bytes: Vec<u8>,
}

impl Inventory {
    fn read(
        p: &Profile,
        date: Date,
        window: InventoryWindow,
    ) -> std::result::Result<Self, (InputStatus, Box<dyn std::error::Error>)> {
        use InputStatus as Status;
        let (path, as_of) =
            match source(Some(p), None, None, None).map_err(|e| (Status::InvalidProfile, e))? {
                (Some(path), Some(day), None) => (path.to_owned(), day),
                (None, None, Some(dir)) => crate::cli::activity::pickup(dir, date)
                    .map_err(|e| (Status::InboxUnavailable, e))?,
                _ => {
                    return Err((
                        Status::MissingSource,
                        "save a dated inventory or inbox first".into(),
                    ));
                }
            };
        window
            .check(as_of, date)
            .map_err(|e| (Status::InvalidDate, e.into()))?;
        let bytes =
            super::read_evidence(&path, "saved inventory").map_err(|e| (Status::Unreadable, e))?;
        Ok(Self { path, as_of, bytes })
    }
}

pub(super) fn check_directory(profile: &Profile) -> Result<()> {
    let input = Inventory::read(profile, today(), InventoryWindow::Historical)
        .map_err(|(_, error)| error)?;
    let mut exports = super::grants::Exports::default();
    let grants = exports
        .read(profile, input.as_of, None)?
        .ok_or("missing grant evidence")?;
    exports.require_directory(profile, &grants, &input.bytes)
}

pub(super) fn ownership_all(
    ui: &mut Terminal<'_>,
    json: bool,
    show_records: bool,
) -> Result<ExitCode> {
    let entries = profiles()?;
    let day = today();
    let mut exports = super::grants::Exports::default();
    let report = PortfolioOwnership::compare(
        entries.iter().map(|(key, p)| (key.as_str(), p)),
        |p| {
            Inventory::read(p, day, InventoryWindow::Historical)
                .map(|input| (input.as_of, input.bytes))
                .map_err(|_| "check the saved dated inventory or fresh inbox delivery")
        },
        |path, kind| exports.dependency(path, kind, None),
    )?;
    let matched = report.mapped_reconciled();
    if json {
        writeln!(ui.out, "{}", report.json(show_records))?;
    } else {
        for (key, check) in &report.checked {
            super::grants::show_comparison(
                ui,
                key,
                check.as_of,
                &check.counts,
                show_records.then_some(&check.records),
            )?;
        }
        for key in &report.unconfigured {
            writeln!(
                ui.out,
                "{key} | No independent grant source. Use `seatwise app edit {key}` (setting 11)."
            )?;
        }
        for key in &report.figma {
            writeln!(
                ui.out,
                "{key} | Check Figma separately with its provider workflow."
            )?;
        }
        let status = if matched {
            "All mapped assignments matched."
        } else {
            "Mapped ownership needs review."
        };
        writeln!(ui.out, "{status} No changes or approvals.")?;
    }
    Ok(if matched {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}

fn collect(
    (key, p): (&str, &Profile),
    coverage: &mut Coverage,
    inventory: &Inventory,
    display: Option<(&mut Terminal<'_>, Show)>,
    level: ReportDetails,
) -> Result<(Entry, String)> {
    let as_of = inventory.as_of;
    let bytes = inventory.bytes.as_slice();
    if p.config.is_some() {
        let audit = FigmaAudit::load(key, p, &inventory.path, as_of, bytes, coverage)?;
        if let Some((ui, show)) = display {
            review::details(ui, &audit.report.records, show, false, None)?;
        }
        return Ok((audit.entry(p, level)?, audit.review_id));
    }
    coverage.check(key, p, p.account.as_deref(), as_of, bytes)?;
    let evaluation = evaluate_bytes(p, bytes, as_of, coverage)?;
    let policy = p.policy.as_ref().ok_or("expected a mapped policy")?;
    coverage
        .checks
        .observe_settings(key, p, evaluation.agreement.as_ref(), None)?;
    coverage.checks.observe(
        p.scope(),
        &policy.plan,
        &evaluation.rows,
        evaluation.grants.as_ref(),
    );
    if let Some((ui, show)) = display {
        super::display_rows(ui, &evaluation.rows, show)?;
    }
    let summary = summarize(p, as_of, &evaluation)?;
    let entry = Entry {
        version: 1,
        notice_deadline: notice_deadline(p, &summary)?,
        summary,
        detail_level: level,
        review_id: level.selectable().then(|| evaluation.id.clone()),
        records: audit_records(&evaluation.rows, level),
    };
    Ok((entry, evaluation.id))
}

fn consolidate<'a>(summaries: impl Iterator<Item = &'a Summary> + Clone) -> Result<(u8, Totals)> {
    let (version, _) = report_versions(summaries.clone());
    Ok((version, totals(summaries, version)?))
}

#[derive(Default)]
pub(in crate::cli) struct ScheduleFiles<'a> {
    pub expected_date: Option<Date>,
    pub reference: Option<(&'a Path, bool)>,
    pub require_ownership: bool,
    pub pins: crate::apps::portfolio::SchedulePins<Option<&'a str>>,
}

fn schedule_guard(
    (path, counts): (&Path, bool),
    date: Date,
    profiles: &[(String, Profile)],
) -> Result<ScheduleGuard> {
    let bytes = read_artifact(path, "expected portfolio summary", SUMMARY_LIMIT_MIB)?;
    summary_guard(&bytes, counts, date, profiles)
}

fn summary_guard(
    bytes: &[u8],
    counts: bool,
    date: Date,
    profiles: &[(String, Profile)],
) -> Result<ScheduleGuard> {
    let mut history = History::new(date);
    history.add(bytes)?;
    Ok(history.guard(date, profiles.iter().map(|(_, p)| p.scope()), counts)?)
}

fn selected_profiles(only: &[String]) -> Result<Vec<(String, Profile)>> {
    if only.is_empty() {
        return profiles();
    }
    let selection: BTreeSet<_> = only.iter().collect();
    if selection.len() != only.len() {
        return Err("duplicate profile selection".into());
    }
    selection
        .into_iter()
        .map(|key| Ok((key.clone(), load(key)?)))
        .collect()
}

fn collect_portfolio(
    entries: &[(String, Profile)],
    schedule: Option<ScheduleFiles<'_>>,
    date: Date,
    level: ReportDetails,
    mut display: Option<(&mut Terminal<'_>, Option<Show>)>,
) -> Result<Portfolio> {
    if entries.is_empty() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let guard = schedule
        .as_ref()
        .and_then(|s| s.reference)
        .map(|r| schedule_guard(r, date, entries))
        .transpose()?;
    if let Some(change) = guard.as_ref().map(|g| &g.scope).filter(|s| !s.matches()) {
        return Err(format!(
            "portfolio scope changed: {} missing, {} unexpected subscriptions; check profiles before scheduling",
            change.missing, change.unexpected
        ).into());
    }
    let mut coverage = Coverage {
        check_dependencies: schedule.is_some(),
        checks: ScheduleChecks::new(
            schedule.as_ref().is_some_and(|s| s.require_ownership),
            schedule.as_ref().map(|s| s.pins).unwrap_or_default(),
        )?,
        ..Coverage::default()
    };
    let mut reports = BTreeMap::new();
    for (key, p) in entries {
        if let Some((screen, _)) = &mut display {
            writeln!(screen.out, "\n{key} / {}", p.application)?;
        }
        let window = schedule.as_ref().map_or(InventoryWindow::Historical, |s| {
            p.scheduled_window(s.expected_date)
        });
        let inventory =
            Inventory::read(p, date, window).map_err(|(_, e)| format!("profile {key}: {e}"))?;
        if schedule.is_some() {
            coverage.checks.track_roster(p, false);
        }
        let (entry, _) = collect(
            (key, p),
            &mut coverage,
            &inventory,
            display
                .as_mut()
                .and_then(|(screen, show)| show.map(|group| (&mut **screen, group))),
            level,
        )
        .map_err(|e| format!("profile {key}: {e}"))?;
        let s = &entry.summary;
        if guard.as_ref().is_some_and(|g| g.count_mismatch(s)) {
            return Err(format!("profile {key}: inventory counts changed; verify the complete roster before scheduling").into());
        }
        if let Some((screen, _)) = &mut display {
            writeln!(
                screen.out,
                "{} | {} audited | {}",
                s.as_of,
                s.audited,
                decision_counts(s.changes, s.reviews, s.keeps)
            )?;
            super::display_estimate(screen, s, ForecastBasis::Proposals)?;
            if s.activity_gaps {
                writeln!(screen.out, "Incomplete activity coverage.")?;
            }
            if let Some(deadline) = entry.due_notice(date)? {
                writeln!(screen.out, "Renewal notice due by {deadline}.")?;
            }
        }
        reports.insert(key.clone(), entry);
    }
    coverage.checks.validate().map_err(|(_, message)| message)?;
    let (version, totals) = consolidate(reports.values().map(|entry| &entry.summary))?;
    Ok(Portfolio {
        version,
        kind: "portfolio".into(),
        run_date: date.to_string(),
        detail_level: level,
        totals,
        reports,
    })
}

pub(super) fn home_summary(entries: &[(String, Profile)]) -> Result<Vec<u8>> {
    let date = today();
    let p = collect_portfolio(entries, None, date, ReportDetails::Summary, None)?;
    render_home(&p, date)
}

fn bill_change(savings: i128) -> String {
    match savings.cmp(&0) {
        std::cmp::Ordering::Less => format!("{} more", decimal(-savings)),
        std::cmp::Ordering::Greater => format!("{} less", decimal(savings)),
        std::cmp::Ordering::Equal => "no change".into(),
    }
}

fn render_home<Level>(p: &Document<Level>, date: Date) -> Result<Vec<u8>> {
    use std::cmp::Reverse;
    use std::io::Write;

    let overview = p.by_application()?;
    let mut rows: Vec<_> = overview.applications.into_iter().collect();
    rows.sort_by_key(|(_, a)| Reverse((a.reviews, a.changes)));
    let mut out = Vec::new();
    let t = &p.totals;
    let assigned = t
        .audited
        .checked_add(t.excluded)
        .ok_or("assignment count overflow")?;
    writeln!(
        out,
        "Apps: {} | subscriptions: {} | assigned: {assigned} | proposals: {} | reviews: {}",
        rows.len(),
        p.reports.len(),
        t.changes,
        t.reviews
    )?;
    let mut oldest = p.run_date.as_str();
    let mut newest = "";
    let mut due = None;
    let mut gaps = 0;
    for entry in p.reports.values() {
        let inventory = entry.summary.as_of.as_str();
        oldest = oldest.min(inventory);
        newest = newest.max(inventory);
        gaps += usize::from(entry.summary.activity_gaps);
        if let Some(deadline) = entry.due_notice(date)? {
            due = Some(due.map_or(deadline, |d: &str| d.min(deadline)));
        }
    }
    write!(out, "Inventory: {oldest}")?;
    if newest != oldest {
        write!(out, " to {newest}")?;
    }
    write!(out, " UTC")?;
    if !fresh_export(parse_date(oldest)?, date) {
        write!(
            out,
            " | historical data; collect fresh evidence before review"
        )?;
    }
    writeln!(out)?;
    if t.excluded > 0 || t.quarantined > 0 || gaps > 0 {
        writeln!(
            out,
            "Excluded: {} | quarantined: {} | subscriptions with activity gaps: {gaps}",
            t.excluded, t.quarantined
        )?;
    }
    if let Some(deadline) = due {
        writeln!(
            out,
            "Earliest renewal notice deadline: {deadline} UTC (6 for all deadlines)"
        )?;
    }
    const LIMIT: usize = 5;
    writeln!(
        out,
        "{:<24} {:>9} {:>9} {:>8} {:>12}",
        "Application", "Assigned", "Proposals", "Reviews", "Reclaimable"
    )?;
    for (key, a) in rows.iter().take(LIMIT) {
        let reclaimable = a
            .prepaid
            .map_or_else(|| "-".to_owned(), |s| s.reclaimable.to_string());
        writeln!(
            out,
            "{key:<24} {:>9} {:>9} {:>8} {reclaimable:>12}",
            a.assigned, a.changes, a.reviews
        )?;
    }
    if rows.len() > LIMIT {
        writeln!(
            out,
            "Showing {LIMIT} by reviews, then proposals. Choose 33 for all {}.",
            rows.len()
        )?;
    }
    if overview.without_estimate > 0 {
        writeln!(
            out,
            "Subscriptions without estimates: {} of {}. Choose 3 for details.",
            overview.without_estimate,
            p.reports.len()
        )?;
    }
    for (currency, c) in overview.currencies {
        writeln!(
            out,
            "{currency} {}/mo | next month: {} | annual renewal: {}",
            decimal(c.current_monthly_cents),
            bill_change(c.next_month_savings_cents),
            bill_change(c.renewal_annual_savings_cents)
        )?;
        if let Some(stock) = c.prepaid {
            writeln!(
                out,
                "  Prepaid: {} unused | {} reclaimable | {} extra needed",
                stock.unused_now, stock.reclaimable, stock.additional_needed
            )?;
        }
    }
    writeln!(
        out,
        "Reclaimable: priced prepaid seats only. Forecasts, not realized savings."
    )?;
    Ok(out)
}

pub(super) fn notice_window(ui: &mut Terminal<'_>, anchor: &str) -> Result<u16> {
    let days = ui.prompt(&format!(
        "Days after {anchor} (Enter for {}):",
        super::NOTICE_WINDOW
    ))?;
    if days.is_empty() {
        return Ok(super::NOTICE_WINDOW);
    }
    Ok(days
        .parse()
        .map_err(|_| "enter a whole number of days from 0 to 65535")?)
}

const ALLOCATION_LIMITS: [(AllocationLimit, &str); 3] = [
    (AllocationLimit::Tier, "tier"),
    (AllocationLimit::Subscription, "subscription"),
    (AllocationLimit::Agreement, "agreement"),
];

pub(super) fn display_quantity_mix(
    ui: &mut Terminal<'_>,
    decisions: &super::handoff::decisions::Summary,
    invoice: &InvoiceMix,
    json: bool,
) -> Result<()> {
    let report = &invoice.comparison;
    let multiple = invoice.source_members.last().is_some_and(|&n| n > 1);
    if json {
        #[derive(Serialize)]
        struct Preview<'a, T> {
            kind: &'static str,
            version: u8,
            decisions: &'a super::handoff::decisions::Summary,
            comparison: &'a T,
        }
        let kind = "decision_quantity_mix";
        let preview = if multiple {
            serde_json::to_string(&Preview {
                kind,
                version: 2,
                decisions,
                comparison: invoice,
            })?
        } else {
            serde_json::to_string(&Preview {
                kind,
                version: 1,
                decisions,
                comparison: report,
            })?
        };
        writeln!(ui.out, "{preview}")?;
        return Ok(());
    }
    decisions.display(ui)?;
    writeln!(
        ui.out,
        "{} | {} UTC | subscriptions on invoice: {} | current monthly cost: {} {}",
        report.application,
        report.as_of,
        report.subscriptions,
        report.currency,
        decimal(report.current_monthly_cents)
    )?;
    writeln!(
        ui.out,
        "Counts in this order (other accepted changes stay fixed):"
    )?;
    for (source, member) in report.sources.iter().zip(&invoice.source_members) {
        let label = if multiple {
            format!("Subscription {member}: ")
        } else {
            String::new()
        };
        writeln!(
            ui.out,
            "  {label}{} {}{} | {} accepted",
            source.action.key(),
            source.license,
            source
                .target
                .as_ref()
                .map_or_else(String::new, |t| format!(" -> {t}")),
            source.accepted
        )?;
    }
    writeln!(
        ui.out,
        "{} combinations priced, {} above allocation caps. Estimated reductions in {} (negative means a cost).",
        report.estimates.len(),
        report.above_cap.len(),
        report.currency
    )?;
    let counts = |q: &[usize]| q.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
    for (limit, label) in ALLOCATION_LIMITS {
        let blocked = report.above_cap.iter().filter(|b| b.limit == limit).count();
        if blocked != 0 {
            writeln!(
                ui.out,
                "Combinations above {label} cap (not priced): {blocked}"
            )?;
        }
    }
    for row in &report.estimates {
        if report.estimates.len() <= 10
            || row.total.quantity == 0
            || row.quantities == report.best_renewal_quantities
            || Some(&row.quantities) == report.best_without_increase.as_ref()
            || row
                .quantities
                .iter()
                .zip(&report.sources)
                .all(|(q, s)| *q == s.accepted)
        {
            writeln!(
                ui.out,
                "{} | next month: {} | annual renewal: {} | added vs zero: {} | prepaid top-ups: {}",
                counts(&row.quantities),
                decimal(row.total.next_month_savings_cents),
                decimal(row.total.renewal_annual_savings_cents),
                decimal(row.total.incremental_annual_savings_cents),
                row.total.destination_purchases
            )?;
        }
    }
    if report.estimates.len() > 10 || !report.above_cap.is_empty() {
        writeln!(
            ui.out,
            "Use --json for every combination and its estimate or allocation limit."
        )?;
    }
    writeln!(
        ui.out,
        "Best renewal mix: {} | without increasing next month's bill: {}",
        counts(&report.best_renewal_quantities),
        report
            .best_without_increase
            .as_deref()
            .map_or_else(|| "none".to_owned(), counts)
    )?;
    writeln!(
        ui.out,
        "Preview only. No people selected or decisions changed."
    )?;
    Ok(())
}

pub(super) fn display_quantities(
    ui: &mut Terminal<'_>,
    decisions: &super::handoff::decisions::Summary,
    report: &QuantityComparison,
    above_cap: Option<&[BlockedQuantity]>,
    json: bool,
) -> Result<()> {
    if json {
        #[derive(Serialize)]
        struct Preview<'a> {
            kind: &'static str,
            version: u8,
            decisions: &'a super::handoff::decisions::Summary,
            comparison: &'a QuantityComparison,
            #[serde(skip_serializing_if = "Option::is_none")]
            above_cap: Option<&'a [BlockedQuantity]>,
        }
        let preview = Preview {
            kind: "decision_quantity_preview",
            version: if above_cap.is_some() { 2 } else { 1 },
            decisions,
            comparison: report,
            above_cap,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&preview)?)?;
        return Ok(());
    }
    decisions.display(ui)?;
    writeln!(
        ui.out,
        "{} | {} {}{} | {} UTC | subscriptions on invoice: {}\nCurrent monthly cost: {} {}. Other accepted changes stay fixed.",
        report.application,
        report.action.key(),
        report.license,
        report
            .target
            .as_ref()
            .map_or_else(String::new, |t| format!(" -> {t}")),
        report.as_of,
        report.subscriptions,
        report.currency,
        decimal(report.current_monthly_cents)
    )?;
    if let Some(blocked) = above_cap {
        writeln!(
            ui.out,
            "Accepted on this tier: {}. Ranking only quantities within allocation caps.",
            report.estimates.len() + blocked.len() - 1
        )?;
        for (limit, label) in ALLOCATION_LIMITS {
            let counts: Vec<_> = blocked
                .iter()
                .filter(|b| b.limit == limit)
                .map(|b| b.quantity.to_string())
                .collect();
            if !counts.is_empty() {
                writeln!(
                    ui.out,
                    "Above {label} cap (not priced): {}",
                    counts.join(", ")
                )?;
            }
        }
    }
    writeln!(
        ui.out,
        "Estimated reductions ({}), negative amounts are costs:\nChanges   Next month   Annual renewal   Added vs zero   Prepaid top-ups",
        report.currency
    )?;
    for option in &report.estimates {
        if option.quantity == 0
            || report
                .estimates
                .last()
                .is_some_and(|last| last.quantity == option.quantity)
            || option.quantity == report.best_renewal_quantity
            || Some(option.quantity) == report.best_without_increase
        {
            writeln!(
                ui.out,
                "{:>7}   {:>10}   {:>14}   {:>13}   {:>14}",
                option.quantity,
                decimal(option.next_month_savings_cents),
                decimal(option.renewal_annual_savings_cents),
                decimal(option.incremental_annual_savings_cents),
                option.destination_purchases
            )?;
        }
    }
    writeln!(
        ui.out,
        "Best renewal quantity: {} | without increasing next month's bill: {}",
        report.best_renewal_quantity,
        report
            .best_without_increase
            .map_or_else(|| "none".to_owned(), |n| n.to_string())
    )?;
    writeln!(
        ui.out,
        "Preview only. No people selected or decisions changed."
    )?;
    Ok(())
}

pub(super) fn decision_outlook(
    ui: &mut Terminal<'_>,
    (audit, review_day): (&Portfolio, Date),
    scenarios: &BTreeMap<&str, Scenario>,
    decisions: &super::handoff::decisions::Summary,
    access_loss: usize,
    within: u16,
    json: bool,
) -> Result<()> {
    #[derive(Serialize)]
    struct Preview<'a> {
        kind: &'static str,
        version: u8,
        audit_date: &'a str,
        decisions: &'a super::handoff::decisions::Summary,
        access_loss: usize,
        outlook: RenewalOutlook<'a>,
    }
    if !scenarios
        .keys()
        .copied()
        .eq(audit.reports.keys().map(String::as_str))
    {
        return Err("expected every reviewed subscription in the renewal forecast".into());
    }
    let date = review_day.to_string();
    let report = RenewalOutlook::accepted(
        &date,
        within,
        scenarios
            .values()
            .zip(audit.reports.values())
            .map(|(scenario, entry)| (&scenario.summary, entry.notice_deadline.as_deref())),
    )?;
    if json {
        let preview = Preview {
            kind: "decision_renewal_preview",
            version: 1,
            audit_date: &audit.run_date,
            decisions,
            access_loss,
            outlook: report,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&preview)?)?;
        return Ok(());
    }
    decisions.display(ui)?;
    if access_loss > 0 {
        writeln!(
            ui.out,
            "{access_loss} with potential access loss. Separate review required."
        )?;
    }
    writeln!(
        ui.out,
        "Accepted changes only. All subscriptions from the {} UTC audit included.",
        audit.run_date
    )?;
    writeln!(
        ui.out,
        "Rechecked: {date} UTC | notice window: 0 to {within} days from recheck"
    )?;
    display_bands(ui, report, "Overdue at recheck", ForecastBasis::Accepted)?;
    writeln!(
        ui.out,
        "Preview only, not realized savings. No worklist saved or changes authorized."
    )?;
    Ok(())
}

pub(in crate::cli) fn outlook(
    ui: &mut Terminal<'_>,
    from: &Path,
    within: u16,
    export: Option<&Path>,
    json: bool,
) -> Result<()> {
    let mut history = History::new(today());
    history.add(&read_artifact(
        from,
        "portfolio summary",
        SUMMARY_LIMIT_MIB,
    )?)?;
    let (date, _) = history.runs().next().ok_or("missing portfolio summary")?;
    let report = history.renewal_outlook(date, within)?;
    if let Some(path) = export {
        super::write_json(path, &report, Some(SUMMARY_LIMIT_MIB))?;
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "Saved audit: {date} UTC | notice window: 0 to {within} days from audit"
    )?;
    display_bands(ui, report, "Overdue at audit", ForecastBasis::Proposals)?;
    writeln!(
        ui.out,
        "Historical estimates, not realized savings. Check current terms before giving notice."
    )?;
    Ok(())
}

fn display_bands(
    ui: &mut Terminal<'_>,
    report: RenewalOutlook<'_>,
    overdue: &str,
    basis: ForecastBasis,
) -> Result<()> {
    for (label, band) in [
        ("In window", report.in_window),
        (overdue, report.overdue),
        ("Later", report.later),
        ("No deadline", report.undated),
    ] {
        writeln!(
            ui.out,
            "\n{label} | contracts: {} | subscriptions: {} | without estimates: {}",
            band.contracts, band.subscriptions, band.without_estimate
        )?;
        if let Some(oldest) = band.oldest_inventory {
            let apps = band.applications.into_iter().collect::<Vec<_>>().join(", ");
            write!(ui.out, "  {apps} | oldest inventory: {oldest}")?;
            if let Some(first) = band.first_deadline {
                write!(ui.out, " | first notice deadline: {first}")?;
            }
            writeln!(ui.out)?;
            display_currencies(ui, &band.currencies, basis)?;
        }
    }
    Ok(())
}

pub(in crate::cli) fn applications(
    ui: &mut Terminal<'_>,
    only: &[String],
    export: Option<&Path>,
    json: bool,
) -> Result<()> {
    #[derive(Serialize)]
    struct Report<'a> {
        kind: &'static str,
        version: u8,
        run_date: &'a str,
        #[serde(flatten)]
        overview: ApplicationOverview<'a>,
    }
    let p = collect_portfolio(
        &selected_profiles(only)?,
        None,
        today(),
        ReportDetails::Summary,
        None,
    )?;
    let report = Report {
        kind: "application_overview",
        version: 1,
        run_date: &p.run_date,
        overview: p.by_application()?,
    };
    if let Some(path) = export {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("html") => grouped::current(path, report.run_date, &report.overview)?,
            Some("json") => super::write_json(path, &report, Some(SUMMARY_LIMIT_MIB))?,
            _ => return Err("use .html or .json for a report grouped by application".into()),
        }
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    display_applications(ui, &p, &report.overview)
}

fn display_applications<Level>(
    ui: &mut Terminal<'_>,
    p: &Document<Level>,
    overview: &ApplicationOverview<'_>,
) -> Result<()> {
    writeln!(
        ui.out,
        "{} UTC | applications: {} | subscriptions: {} | without estimates: {}",
        p.run_date,
        overview.applications.len(),
        p.reports.len(),
        overview.without_estimate
    )?;
    display_application_totals(ui, &p.totals, overview, ForecastBasis::Proposals)
}

fn display_application_totals(
    ui: &mut Terminal<'_>,
    totals: &Totals,
    overview: &ApplicationOverview<'_>,
    basis: ForecastBasis,
) -> Result<()> {
    writeln!(
        ui.out,
        "Portfolio: {} audited | {} | {} excluded | {} quarantined",
        totals.audited,
        basis.counts(totals.changes, totals.reviews, totals.keeps),
        totals.excluded,
        totals.quarantined
    )?;
    display_currencies(ui, overview.currencies, basis)?;
    for (key, a) in &overview.applications {
        write!(
            ui.out,
            "\n{key} | subscriptions: {} | inventory {}",
            a.subscriptions, a.oldest_inventory
        )?;
        if a.oldest_inventory != a.newest_inventory {
            write!(ui.out, " to {}", a.newest_inventory)?;
        }
        writeln!(
            ui.out,
            "\n  {} assigned | {} audited | {} | {} excluded | {} quarantined",
            a.assigned,
            a.audited,
            basis.counts(a.changes, a.reviews, a.keeps),
            a.excluded,
            a.quarantined
        )?;
        if a.activity_gaps > 0 || a.without_estimate > 0 || a.priced_across_applications > 0 {
            writeln!(
                ui.out,
                "  Subscriptions: {} with activity gaps | {} without estimates | {} priced across applications",
                a.activity_gaps, a.without_estimate, a.priced_across_applications
            )?;
        }
        if let Some(stock) = a.prepaid {
            writeln!(
                ui.out,
                "  Prepaid: {} unused now | {} reclaimable | {} spares used | {} extra needed",
                stock.unused_now, stock.reclaimable, stock.spares_used, stock.additional_needed
            )?;
        }
        for (code, c) in &a.currencies {
            write!(ui.out, "  ")?;
            display_forecast(ui, code, c, basis)?;
        }
    }
    if !overview.cross_application.is_empty() {
        writeln!(
            ui.out,
            "\nCross-application invoices (already in portfolio totals):"
        )?;
        display_currencies(ui, &overview.cross_application, basis)?;
    }
    writeln!(
        ui.out,
        "Assignments are not unique people. Estimates are not realized savings. No licenses changed."
    )?;
    Ok(())
}

pub(in crate::cli) fn run(
    ui: &mut Terminal<'_>,
    only: &[String],
    schedule: Option<ScheduleFiles<'_>>,
    show: Option<Show>,
    export: Option<&Path>,
    level: ReportDetails,
) -> Result<ExitCode> {
    let scheduled = schedule.is_some();
    let mut output = Vec::new();
    let mut screen = Terminal {
        out: &mut output,
        input: None,
        color: ui.color,
    };
    let date = today();
    let portfolio = collect_portfolio(
        &selected_profiles(only)?,
        schedule,
        date,
        level,
        Some((&mut screen, show)),
    )?;
    let attention = scheduled && portfolio.needs_attention(date)?;
    if let Some(path) = export {
        if level == ReportDetails::Summary && !scheduled {
            match path.extension().and_then(|s| s.to_str()) {
                Some("html") => executive::dashboard(path, [&portfolio], &[])?,
                Some("csv") => executive::table(path, &portfolio)?,
                Some("json") => super::write_json(path, &portfolio, Some(SUMMARY_LIMIT_MIB))?,
                _ => return Err("use .json, .html or .csv for aggregate portfolio reports".into()),
            }
        } else if scheduled {
            super::write_json(path, &portfolio, Some(SUMMARY_LIMIT_MIB))?;
        } else {
            export_json(path, &portfolio)?;
        }
    }
    display(ui, &portfolio)?;
    ui.out.write_all(&output)?;
    writeln!(ui.out, "No licenses changed.")?;
    Ok(if attention {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}

#[derive(Serialize)]
struct HistoryRun<'a> {
    run_date: String,
    subscriptions: usize,
    audited: usize,
    proposals: usize,
    reviews: usize,
    keeps: usize,
    excluded: usize,
    quarantined: usize,
    without_estimate: usize,
    currencies: &'a BTreeMap<String, Costs>,
}

#[derive(Serialize)]
struct HistoryReport<'a> {
    kind: &'static str,
    version: u8,
    runs: Vec<HistoryRun<'a>>,
    trends: &'a [Trend],
}

fn trend_lines(trend: &Trend) -> Vec<String> {
    let mut lines = vec![format!(
        "{} to {} UTC | audited {:+} | proposals {:+} | reviews {:+}",
        trend.from, trend.to, trend.audited_delta, trend.proposals_delta, trend.reviews_delta
    )];
    lines.extend(change_lines(
        trend.unchanged_dates,
        trend.older_dates,
        &trend.currencies,
    ));
    lines
}

fn change_lines(
    unchanged: usize,
    older: usize,
    currencies: &BTreeMap<String, Option<CostChange>>,
) -> Vec<String> {
    let mut lines = Vec::new();
    if unchanged != 0 || older != 0 {
        lines.push(format!(
            "Inventory dates: {unchanged} unchanged, {older} moved backwards."
        ));
    }
    for (code, change) in currencies {
        lines.push(match change {
            None => format!("{code}: not comparable; priced subscriptions changed."),
            Some(c) => format!(
                "{code} ({} priced) | monthly cost change {} | change in next-month savings estimate {} | change in annual renewal opportunity {}",
                c.subscriptions, decimal(c.current_monthly_cents), decimal(c.next_month_savings_cents),
                decimal(c.renewal_annual_savings_cents)
            ),
        });
    }
    lines
}

const TREND_NOTE: &str =
    "Differences between runs (later minus earlier). Estimates, not realized savings.";

fn application_history(
    ui: &mut Terminal<'_>,
    history: &History,
    dashboard: Option<&Path>,
    json: bool,
) -> Result<()> {
    #[derive(Serialize)]
    struct Report<'a> {
        kind: &'static str,
        version: u8,
        #[serde(flatten)]
        history: ApplicationHistory<'a>,
    }
    let grouped = history.application_history()?;
    if let Some(path) = dashboard {
        grouped::history(path, &grouped)?;
    }
    if json {
        let report = Report {
            kind: "application_history",
            version: 2,
            history: grouped,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    for p in history.series.values() {
        display_applications(ui, p, &grouped.runs[p.run_date.as_str()])?;
    }
    if !grouped.trends.is_empty() {
        writeln!(ui.out, "{TREND_NOTE}")?;
    }
    for interval in grouped.trends {
        writeln!(ui.out, "{} to {} UTC", interval.from, interval.to)?;
        for (app, change) in interval.applications {
            writeln!(
                ui.out,
                "{app} | assigned {:+} | proposals {:+} | reviews {:+}",
                change.assigned_delta, change.proposals_delta, change.reviews_delta
            )?;
            if let Some(stock) = change.prepaid {
                writeln!(
                    ui.out,
                    "  Prepaid | subscriptions: {} | purchased {:+} | unused now {:+} | reclaimable {:+} | spares used {:+} | reusable after {:+} | extra needed {:+}",
                    stock.subscriptions,
                    stock.purchased,
                    stock.unused_now,
                    stock.reclaimable,
                    stock.spares_used,
                    stock.reusable_after,
                    stock.additional_needed
                )?;
            } else if [interval.from, interval.to]
                .iter()
                .any(|date| grouped.runs[date].applications[app].prepaid.is_some())
            {
                writeln!(
                    ui.out,
                    "  Prepaid: not comparable; subscriptions or tiers changed."
                )?;
            }
            for line in change_lines(
                change.unchanged_dates,
                change.older_dates,
                &change.currencies,
            ) {
                writeln!(ui.out, "  {line}")?;
            }
        }
        if !interval.cross_application.is_empty() {
            writeln!(ui.out, "Cross-application invoices:")?;
            for line in change_lines(0, 0, &interval.cross_application) {
                writeln!(ui.out, "  {line}")?;
            }
        }
    }
    Ok(())
}

pub(super) fn history(
    ui: &mut Terminal<'_>,
    files: &[PathBuf],
    dashboard: Option<&Path>,
    json: bool,
    by_application: bool,
) -> Result<()> {
    let mut history = History::new(today());
    for path in files {
        history.add(&read_artifact(
            path,
            "portfolio summary",
            SUMMARY_LIMIT_MIB,
        )?)?;
    }
    if by_application {
        return application_history(ui, &history, dashboard, json);
    }
    let trends: Vec<_> = history.trends().collect();
    if let Some(path) = dashboard {
        executive::dashboard(path, history.series.values().rev(), &trends)?;
    }
    if json {
        let runs = history
            .series
            .values()
            .map(|p| {
                let t = &p.totals;
                HistoryRun {
                    run_date: p.run_date.clone(),
                    subscriptions: p.reports.len(),
                    audited: t.audited,
                    proposals: t.changes,
                    reviews: t.reviews,
                    keeps: t.keeps,
                    excluded: t.excluded,
                    quarantined: t.quarantined,
                    without_estimate: t.without_estimate,
                    currencies: &t.currencies,
                }
            })
            .collect();
        let report = HistoryReport {
            kind: "portfolio_history",
            version: 1,
            runs,
            trends: &trends,
        };
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    for p in history.series.values() {
        display(ui, p)?;
    }
    if !trends.is_empty() {
        writeln!(ui.out, "{TREND_NOTE}")?;
        for line in trends.iter().flat_map(trend_lines) {
            writeln!(ui.out, "{line}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn home_groups_workspaces_and_distinguishes_a_top_up_from_the_renewal_forecast() {
        use crate::apps::portfolio::Workspace;

        let profile =
            include_str!("../../../examples/custom.toml").replace("2028-01-01", "2027-03-01");
        let second = profile
            .replace("\"sample\"", "\"other\"")
            .replace("examples/licenses.sample.csv", "other.csv")
            .replace("2026-12-20", "2026-12-19")
            .replace("USD", "CAD");
        let inventory = include_str!("../../../examples/licenses.sample.csv");
        let other = inventory.replace("@example.com", "2@example.com");
        let day = date(2026, 12, 20);
        let workspace = Workspace::from_files([
            ("seatwise.d/private.toml", profile.as_bytes()),
            ("seatwise.d/second.toml", second.as_bytes()),
            ("examples/licenses.sample.csv", inventory.as_bytes()),
            ("other.csv", other.as_bytes()),
        ])
        .unwrap();
        let saved = workspace.scheduled(day).unwrap();
        let p: Document<String> = serde_json::from_slice(&saved.summary_json).unwrap();
        let screen = String::from_utf8(render_home(&p, day).unwrap()).unwrap();
        assert!(
            screen
                .contains("Apps: 1 | subscriptions: 2 | assigned: 10 | proposals: 4 | reviews: 2")
        );
        assert!(screen.contains("2026-12-19 to 2026-12-20 UTC"));
        assert!(screen.contains("Earliest renewal notice deadline: 2026-12-31 UTC"));
        assert_eq!(
            screen.lines().filter(|s| s.starts_with("custom ")).count(),
            1
        );
        for currency in ["CAD", "USD"] {
            assert!(screen.contains(&format!(
                "{currency} 109.00/mo | next month: 4.50 more | annual renewal: 378.00 less"
            )));
        }
        assert!(
            !screen.contains("historical data")
                && !screen.contains("private")
                && !screen.contains('@')
        );
        let later = String::from_utf8(render_home(&p, day.tomorrow().unwrap()).unwrap()).unwrap();
        assert!(later.contains("historical data"));
    }

    #[test]
    fn home_limits_the_table_but_not_totals_or_incomplete_coverage_warnings() {
        use crate::apps::portfolio::Workspace;

        let day = date(2026, 12, 20);
        let mut files = Vec::new();
        for app in [
            "custom",
            "apollo",
            "linkedin-recruiter",
            "servicenow",
            "lastpass",
            "datadog",
        ] {
            let action = if app == "custom" { "unassign" } else { "keep" };
            files.push((format!("seatwise.d/{app}.toml"), format!(
                "version=1\napplication='{app}'\nworkspace='private'\ncsv='{app}.csv'\nas_of='{day}'\n\
                 policy.licenses.pro.inactive='{action}'\npolicy.coverage_days=120"
            )));
            let activity = if app == "custom" { "" } else { "2026-12-11" };
            files.push((format!("{app}.csv"), format!(
                "email,license,protected,assigned_on,last_active\n{app}@example.com,pro,false,2025-01-01,{activity}\n"
            )));
        }
        let workspace = Workspace::from_files(
            files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_bytes())),
        )
        .unwrap();
        let saved = workspace.scheduled(day).unwrap();
        let p: Document<String> = serde_json::from_slice(&saved.summary_json).unwrap();
        let screen = String::from_utf8(render_home(&p, day).unwrap()).unwrap();
        assert!(screen.contains("assigned: 6 | proposals: 0 | reviews: 1"));
        assert!(screen.contains("Subscriptions without estimates: 6 of 6"));
        assert!(screen.contains("33 for all 6"));
        assert!(screen.find("custom").unwrap() < screen.find("apollo").unwrap());
        assert!(!screen.contains("servicenow") && !screen.contains("/mo"));
    }

    #[test]
    fn linked_reads_and_counted_profiles_must_share_one_snapshot_in_either_order() {
        let mut profile: Profile =
            toml::from_str(include_str!("../../../examples/custom.toml")).unwrap();
        let day = date(2026, 12, 20);
        let mut coverage = Coverage::default();
        coverage.snapshot("extra", &profile, day, b"first").unwrap();
        coverage
            .check("extra", &profile, None, day, b"first")
            .unwrap();
        assert!(
            coverage
                .snapshot("extra", &profile, day, b"second")
                .is_err()
        );
        assert!(
            coverage
                .snapshot("extra", &profile, date(2026, 12, 19), b"first")
                .is_err()
        );
        profile.policy.as_mut().unwrap().days = 60;
        assert!(coverage.snapshot("extra", &profile, day, b"first").is_err());

        let mut coverage = Coverage::default();
        coverage
            .check("extra", &profile, None, day, b"second")
            .unwrap();
        assert!(coverage.snapshot("extra", &profile, day, b"first").is_err());
    }
}
