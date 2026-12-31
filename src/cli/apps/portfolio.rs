//! Consolidate local subscriptions without merging identities or converting currencies.

mod executive;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    Profile, ReportDetails, Result, Show, Summary, Terminal, audit_record, decision_counts,
    evaluate_bytes, export_json, load, load_config, parse_date, profiles, source, summarize,
};
use crate::apps::{
    contracts::agreement::{self, Estimate, Forecast},
    contracts::{Projection, RenewalSplit, Stock},
    evidence::{Action, Finding, Outcome},
    find, valid_key,
};
use crate::cli::{
    export::{Row, decimal},
    export_source, load_audit_people,
    managed::read_artifact,
    review,
};
use crate::people::{fresh_export, today};
use crate::report::{Impact, Report};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    version: u8,
    summary: Summary,
    detail_level: ReportDetails,
    notice_deadline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    records: Option<Vec<Value>>,
}

#[derive(Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Costs {
    subscriptions: usize,
    current_monthly_cents: i128,
    next_month_savings_cents: i128,
    renewal_annual_savings_cents: i128,
    #[serde(skip_serializing_if = "Option::is_none")]
    renewal_split: Option<RenewalSplit<i128>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prepaid: Option<Prepaid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    growth: Option<Growth>,
}

#[derive(Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Growth {
    subscriptions: usize,
    cost_avoidance_monthly_cents: i128,
}

#[derive(Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Prepaid {
    subscriptions: usize,
    purchased: u128,
    unused_now: u128,
    reclaimable: u128,
    spares_used: u128,
    reusable_after: u128,
    additional_needed: u128,
}

impl Prepaid {
    fn include(&mut self, bill: &Projection) {
        let mut prepaid = false;
        for stock in bill.inventory.values() {
            let (Some(n), Some(before), Some(after)) =
                (stock.purchased, stock.unused_now, stock.reusable_after)
            else {
                continue;
            };
            prepaid = true;
            // Count increases and decreases per tier. Spare seats cannot pay
            // for purchases on a different tier or subscription.
            self.purchased += u128::from(n);
            self.unused_now += before as u128;
            self.reclaimable += after.saturating_sub(before) as u128;
            self.spares_used += before.saturating_sub(after) as u128;
            self.reusable_after += after as u128;
            self.additional_needed += stock.additional_needed as u128;
        }
        self.subscriptions += usize::from(prepaid);
    }
}

#[derive(Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Totals {
    audited: usize,
    changes: usize,
    reviews: usize,
    keeps: usize,
    excluded: usize,
    quarantined: usize,
    without_estimate: usize,
    currencies: BTreeMap<String, Costs>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    agreements: BTreeMap<String, Combined>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Combined {
    currency: String,
    subscriptions: usize,
    billing: Option<Estimate>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    above_cap: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portfolio {
    version: u8,
    kind: String,
    run_date: String,
    detail_level: ReportDetails,
    reports: BTreeMap<String, Entry>,
    totals: Totals,
}

const INVALID: &str = "expected consistent aggregate-only portfolio reports";
pub(super) const VERSION: u8 = 5;

// Portfolio and selection preview schemas evolve independently.
fn report_versions<'a>(summaries: impl Iterator<Item = &'a Summary>) -> (u8, u8) {
    let mut versions = (3, 1);
    for share in summaries.filter_map(|s| s.agreement.as_ref()) {
        if share.terms.commitment.is_some() {
            return (5, 3);
        }
        versions = (4, 2);
    }
    versions
}

fn check_inventory(s: &Summary, bill: &Projection) -> Result<()> {
    let mut assigned = 0usize;
    let mut released = 0usize;
    let mut destinations = 0usize;
    for (key, stock) in &bill.inventory {
        if !valid_key(&key.to_ascii_lowercase()) {
            return Err(INVALID.into());
        }
        assigned = assigned.checked_add(stock.assigned).ok_or(INVALID)?;
        released = released
            .checked_add(stock.assigned.saturating_sub(stock.projected))
            .ok_or(INVALID)?;
        destinations = destinations
            .checked_add(stock.projected.saturating_sub(stock.assigned))
            .ok_or(INVALID)?;
        let purchased = stock.purchased.map(|n| n as usize);
        if purchased.is_some_and(|n| n < stock.assigned)
            || stock.unused_now != purchased.map(|n| n - stock.assigned)
            || stock.reusable_after != purchased.map(|n| n.saturating_sub(stock.projected))
            || stock.additional_needed != purchased.map_or(0, |n| stock.projected.saturating_sub(n))
        {
            return Err(INVALID.into());
        }
    }
    if s.audited.checked_add(s.excluded) != Some(assigned)
        || released > s.changes
        || destinations > released
    {
        return Err(INVALID.into());
    }
    if let Some(split) = bill.renewal_split {
        let spare = bill
            .inventory
            .values()
            .any(|s| s.unused_now.is_some_and(|n| n > 0));
        if split.without_changes_cents < 0
            || split.without_changes_cents % 12 != 0
            || split.from_changes_cents % 12 != 0
            || split.without_changes_cents / 12 > bill.current_monthly_cents
            || bill.renewal_annual_savings_cents / 12 > bill.current_monthly_cents
            || split
                .without_changes_cents
                .checked_add(split.from_changes_cents)
                != Some(bill.renewal_annual_savings_cents)
            || (released == 0 && split.from_changes_cents != 0)
            || (!spare && split.without_changes_cents != 0)
        {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

fn totals<'a>(summaries: impl Iterator<Item = &'a Summary>, version: u8) -> Result<Totals> {
    let mut total = Totals::default();
    let summaries: Vec<_> = summaries.collect();
    let groups = agreement::groups(summaries.iter().map(|s| {
        (
            s.application.as_str(),
            s.workspace.as_str(),
            s.agreement.as_ref().map(|a| &a.terms),
        )
    }))?;
    for s in &summaries {
        if s.changes
            .checked_add(s.reviews)
            .and_then(|count| count.checked_add(s.keeps))
            != Some(s.audited)
        {
            return Err(INVALID.into());
        }
        for (dest, value) in [
            (&mut total.audited, s.audited),
            (&mut total.changes, s.changes),
            (&mut total.reviews, s.reviews),
            (&mut total.keeps, s.keeps),
            (&mut total.excluded, s.excluded),
            (&mut total.quarantined, s.quarantined),
        ] {
            *dest = dest.checked_add(value).ok_or(INVALID)?;
        }
        if let Some(share) = &s.agreement {
            let scope = format!("{}/{}", s.application, s.workspace);
            let tiers = share.terms.participating(&scope);
            if version < 4
                || (version < 5 && share.terms.commitment.is_some())
                || tiers.collect::<BTreeSet<_>>()
                    != share.minimums.keys().map(String::as_str).collect()
                || s.billing.is_some()
                || s.quarantined != 0
                || (share.before_agreement.is_none() != s.limitation.is_some())
            {
                return Err(INVALID.into());
            }
            if let Some(b) = &share.before_agreement {
                if b.currency != share.terms.currency
                    || b.current_monthly_cents < 0
                    || b.next_month_savings_cents > b.current_monthly_cents
                    || b.renewal_split.is_none()
                    || b.usage.is_some()
                    || b.cost_avoidance_monthly_cents.is_some()
                    || b.prorated_top_up_cents.is_some()
                {
                    return Err(INVALID.into());
                }
                check_inventory(s, b)?;
            }
        } else if let Some(b) = &s.billing {
            if let Some(u) = &b.usage {
                if u.month != crate::apps::contracts::usage_month(parse_date(&s.as_of)?)?
                    || u.active_user_cents < 0
                    || u.consumption_cents < 0
                    || u.active_user_cents
                        .checked_add(u.consumption_cents)
                        .is_none_or(|n| n > b.current_monthly_cents)
                {
                    return Err(INVALID.into());
                }
            }
            if b.currency.len() != 3
                || !b.currency.bytes().all(|b| b.is_ascii_uppercase())
                || b.current_monthly_cents < 0
                || b.renewal_split.is_some() != (version >= 3)
                || s.quarantined != 0
                || s.limitation.is_some()
            {
                return Err(INVALID.into());
            }
            check_inventory(s, b)?;
            let c = total.currencies.entry(b.currency.clone()).or_default();
            c.subscriptions += 1;
            c.current_monthly_cents += i128::from(b.current_monthly_cents);
            c.next_month_savings_cents += i128::from(b.next_month_savings_cents);
            c.renewal_annual_savings_cents += i128::from(b.renewal_annual_savings_cents);
            if let Some(split) = b.renewal_split {
                let sum = c.renewal_split.get_or_insert_default();
                sum.without_changes_cents += i128::from(split.without_changes_cents);
                sum.from_changes_cents += i128::from(split.from_changes_cents);
            }
            if b.inventory.values().any(|stock| stock.purchased.is_some()) {
                c.prepaid.get_or_insert_default().include(b);
            }
            if let Some(avoidance) = b.cost_avoidance_monthly_cents {
                let growth = c.growth.get_or_insert_default();
                growth.subscriptions += 1;
                growth.cost_avoidance_monthly_cents += i128::from(avoidance);
            }
        } else {
            total.without_estimate += 1;
        }
    }
    for (id, terms) in groups {
        let members: Vec<_> = summaries
            .iter()
            .filter_map(|s| {
                let share = s.agreement.as_ref()?;
                (share.terms.id == id).then_some((
                    s.as_of.as_str(),
                    share.before_agreement.as_ref(),
                    &share.minimums,
                ))
            })
            .collect();
        let (billing, above_cap) = match terms.project(members.iter().copied())? {
            Forecast::Priced(estimate) => (Some(estimate), false),
            Forecast::Incomplete => (None, false),
            Forecast::AboveCap => (None, true),
        };
        if let Some(b) = &billing {
            let c = total.currencies.entry(terms.currency.clone()).or_default();
            c.subscriptions += members.len();
            c.current_monthly_cents += b.current_monthly_cents;
            c.next_month_savings_cents += b.next_month_savings_cents;
            c.renewal_annual_savings_cents += b.renewal_annual_savings_cents;
            let sum = c.renewal_split.get_or_insert_default();
            sum.without_changes_cents += b.renewal_split.without_changes_cents;
            sum.from_changes_cents += b.renewal_split.from_changes_cents;
            for (_, component, _) in &members {
                let bill = component.ok_or(INVALID)?;
                if bill.inventory.values().any(|s| s.purchased.is_some()) {
                    c.prepaid.get_or_insert_default().include(bill);
                }
            }
        } else {
            total.without_estimate += members.len();
        }
        total.agreements.insert(
            id.to_owned(),
            Combined {
                currency: terms.currency.clone(),
                subscriptions: members.len(),
                billing,
                above_cap,
            },
        );
    }
    Ok(total)
}

fn display(ui: &mut Terminal<'_>, portfolio: &Portfolio) -> Result<()> {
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
    display_costs(ui, t)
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
    by_license: BTreeMap<String, Movement>,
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
            by_license,
        }
    }
}

pub(super) fn preview(
    ui: &mut Terminal<'_>,
    scenarios: &BTreeMap<&str, Scenario>,
    json: bool,
) -> Result<()> {
    let (version, preview_version) = report_versions(scenarios.values().map(|s| &s.summary));
    let totals = totals(scenarios.values().map(|s| &s.summary), version)?;
    if json {
        #[derive(Serialize)]
        struct Preview<'a> {
            kind: &'static str,
            version: u8,
            scenarios: &'a BTreeMap<&'a str, Scenario>,
            totals: Totals,
        }
        let preview = Preview {
            kind: "manual_selection_preview",
            version: preview_version,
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
    writeln!(
        ui.out,
        "{} selected proposals across {} subscriptions. Unselected assignments stay unchanged.",
        totals.changes,
        scenarios.len() - unchanged
    )?;
    if unchanged > 0 {
        writeln!(
            ui.out,
            "{unchanged} additional subscriptions included unchanged for shared billing only."
        )?;
    }
    for (key, scenario) in scenarios {
        let s = &scenario.summary;
        writeln!(
            ui.out,
            "{key} / {} | {} UTC | {} selected",
            s.application, s.as_of, s.changes
        )?;
        for (license, movement) in &scenario.by_license {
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
        super::display_estimate(ui, s)?;
    }
    if unchanged == 0 {
        writeln!(ui.out, "Totals for selected subscriptions only:")?;
    } else {
        writeln!(ui.out, "Totals including unchanged agreement members:")?;
    }
    display_costs(ui, &totals)?;
    writeln!(
        ui.out,
        "Preview only. No worklist saved or changes authorized."
    )?;
    Ok(())
}

fn display_costs(ui: &mut Terminal<'_>, t: &Totals) -> Result<()> {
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
                writeln!(
                    ui.out,
                    "  Pooled billable seats: {} now | {} next month | {} at renewal unchanged | {} at renewal after proposals",
                    pool.current, pool.next, pool.retained, pool.renewal
                )?;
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
    for (currency, c) in &t.currencies {
        writeln!(
            ui.out,
            "{currency} ({} priced) | monthly {} | estimated next-month savings {} | potential annual renewal savings {}",
            c.subscriptions,
            decimal(c.current_monthly_cents),
            decimal(c.next_month_savings_cents),
            decimal(c.renewal_annual_savings_cents)
        )?;
        if let Some(split) = c.renewal_split {
            super::display_renewal_split(ui, currency, split)?;
        }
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
    if t.without_estimate > 0 {
        writeln!(
            ui.out,
            "{} subscriptions excluded from financial totals.",
            t.without_estimate
        )?;
    }
    Ok(())
}

fn figma(p: &Profile, report: &Report) -> Result<Summary> {
    let s = &report.summary;
    let billing = if let Some(b) = &s.billing {
        let (next, renewal, unused) = match b.impact {
            Impact::Prepaid {
                additional_monthly_cost_cents,
                annual_renewal_savings_cents,
                unused_annual_cost_cents,
                ..
            } => (
                -additional_monthly_cost_cents,
                annual_renewal_savings_cents,
                unused_annual_cost_cents,
            ),
            Impact::PerAssignment {
                next_month_savings_cents,
            } => (next_month_savings_cents, next_month_savings_cents * 12, 0),
        };
        let mut inventory = BTreeMap::new();
        for tier in &s.seats {
            let c = tier.capacity.as_ref();
            inventory.insert(
                tier.seat.as_str().to_string(),
                Stock {
                    assigned: tier.assigned,
                    projected: tier.projected,
                    purchased: c.map(|c| u32::try_from(c.purchased)).transpose()?,
                    unused_now: c.map(|c| c.unused_now),
                    reusable_after: c.map(|c| c.reusable_after),
                    additional_needed: c.map_or(0, |c| c.additional_needed),
                },
            );
        }
        Some(Projection {
            currency: b.currency.clone(),
            current_monthly_cents: b.current_monthly_cents.try_into()?,
            usage: None,
            next_month_savings_cents: next.try_into()?,
            renewal_annual_savings_cents: renewal.try_into()?,
            renewal_split: Some(RenewalSplit {
                without_changes_cents: unused.try_into()?,
                from_changes_cents: (renewal - unused).try_into()?,
            }),
            cost_avoidance_monthly_cents: None,
            prorated_top_up_cents: None,
            inventory,
        })
    } else {
        None
    };
    Ok(Summary {
        application: p.application.clone(),
        workspace: p.workspace.clone(),
        as_of: s.as_of.clone(),
        audited: s.audited,
        changes: s.changes,
        reviews: s.reviews,
        keeps: s.keeps,
        excluded: s.excluded,
        quarantined: s.quarantined,
        activity_gaps: s.activity_gaps,
        billing,
        agreement: None,
        limitation: s.limitation.clone(),
        opportunities: None,
    })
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
    pub(super) grants: super::grants::Exports,
    subscriptions: agreement::SubscriptionIndex,
    snapshots: BTreeMap<String, Snapshot>,
    pub(super) originals: BTreeMap<String, PathBuf>,
}

impl Coverage {
    pub(super) fn agreement(&mut self, p: &Profile) -> Result<Option<agreement::Agreement>> {
        let book = match &self.agreements {
            Some(book) => book,
            None => self.agreements.insert(super::Agreements::read()?),
        };
        book.resolve(p)
    }

    pub(super) fn check_subscription(&mut self, p: &Profile, account: Option<&str>) -> Result<()> {
        let mut scope = p.scope();
        scope.account = account;
        self.subscriptions.include(scope)?;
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

pub(super) fn figma_tenant(config: &crate::Config) -> Option<&str> {
    config
        .figma_direct()
        .map(|f| f.tenant_id())
        .or_else(|| config.okta().map(|o| o.figma_tenant_id()))
        .or_else(|| config.entra().map(|e| e.figma_tenant_id()))
        .or_else(|| {
            config
                .providers()
                .values()
                .next()
                .map(|v| v.figma_tenant_id())
        })
}

fn collect(
    ui: &mut Terminal<'_>,
    (key, p): (&str, &Profile),
    coverage: &mut Coverage,
    date: Date,
    scheduled: bool,
    show: Show,
    level: ReportDetails,
) -> Result<Entry> {
    let (csv, as_of, inbox) = source(Some(p), None, None, None)?;
    if csv.is_none() && inbox.is_none() {
        return Err("save a dated inventory or inbox first".into());
    }
    let (path, as_of) = export_source(ui, csv, as_of, inbox)?;
    if as_of > date || (scheduled && !fresh_export(as_of, date)) {
        return Err("future export or stale scheduled input; check the UTC export date".into());
    }
    let bytes = fs::read(&path).map_err(|_| "cannot read saved inventory")?;
    let detailed = level != ReportDetails::Summary;
    let emails = level == ReportDetails::Emails;
    let (summary, review_id, records) = if let Some(file) = &p.config {
        let config = load_config(file)?;
        coverage.check(
            key,
            p,
            figma_tenant(&config).or(p.account.as_deref()),
            as_of,
            &bytes,
        )?;
        let people = load_audit_people(&path, bytes.as_slice())?;
        let report = Report::audit(&people, &config, as_of, false);
        review::details(ui, &report.records, show, false, None)?;
        let records = if detailed {
            Some(
                report
                    .records
                    .iter()
                    .map(|(n, r)| serde_json::to_value(Row::new(*n, r, emails)))
                    .collect::<std::result::Result<_, _>>()?,
            )
        } else {
            None
        };
        (figma(p, &report)?, None, records)
    } else {
        coverage.check(key, p, p.account.as_deref(), as_of, &bytes)?;
        let evaluation = evaluate_bytes(p, &bytes, as_of, coverage)?;
        super::display_rows(ui, &evaluation.rows, show)?;
        (
            summarize(p, as_of, &evaluation),
            detailed.then_some(evaluation.id),
            detailed.then(|| {
                evaluation
                    .rows
                    .iter()
                    .map(|r| audit_record(r, emails))
                    .collect()
            }),
        )
    };
    let notice_deadline = p
        .renewal
        .as_ref()
        .or_else(|| summary.agreement.as_ref()?.terms.renewal.as_ref())
        .map(|r| r.deadline())
        .transpose()?
        .map(|d| d.to_string());
    Ok(Entry {
        version: 1,
        summary,
        detail_level: level,
        notice_deadline,
        review_id,
        records,
    })
}

pub(in crate::cli) fn run(
    ui: &mut Terminal<'_>,
    only: &[String],
    scheduled: bool,
    show: Option<Show>,
    export: Option<&Path>,
    level: ReportDetails,
) -> Result<ExitCode> {
    let date = today();
    let entries = if only.is_empty() {
        profiles()?
    } else {
        let selection: BTreeSet<_> = only.iter().collect();
        if selection.len() != only.len() {
            return Err("duplicate profile selection".into());
        }
        selection
            .into_iter()
            .map(|key| Ok((key.clone(), load(key)?)))
            .collect::<Result<Vec<_>>>()?
    };
    if entries.is_empty() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let mut coverage = Coverage::default();
    let mut reports = BTreeMap::new();
    let mut output = Vec::new();
    let mut screen = Terminal {
        out: &mut output,
        input: None,
        color: ui.color,
    };
    let mut attention = false;
    for (key, p) in entries {
        writeln!(screen.out, "\n{key} / {}", p.application)?;
        let entry = collect(
            &mut screen,
            (&key, &p),
            &mut coverage,
            date,
            scheduled,
            show.unwrap_or(Show::Summary),
            level,
        )
        .map_err(|e| format!("profile {key}: {e}"))?;
        let s = &entry.summary;
        writeln!(
            screen.out,
            "{} | {} audited | {}",
            s.as_of,
            s.audited,
            decision_counts(s.changes, s.reviews, s.keeps)
        )?;
        super::display_estimate(&mut screen, s)?;
        if s.activity_gaps {
            writeln!(screen.out, "Incomplete activity coverage.")?;
        }
        attention |=
            s.activity_gaps || s.limitation.is_some() || s.changes + s.reviews + s.quarantined > 0;
        if let Some(deadline) = &entry.notice_deadline {
            if (parse_date(deadline)? - date).get_days() <= i32::from(super::NOTICE_WINDOW) {
                writeln!(screen.out, "Renewal notice due by {deadline}.")?;
                attention = true;
            }
        }
        reports.insert(key, entry);
    }
    let (version, _) = report_versions(reports.values().map(|entry| &entry.summary));
    let totals = totals(reports.values().map(|entry| &entry.summary), version)?;
    attention |= totals.agreements.values().any(|a| a.billing.is_none());
    let portfolio = Portfolio {
        version,
        kind: "portfolio".into(),
        run_date: date.to_string(),
        detail_level: level,
        totals,
        reports,
    };
    if let Some(path) = export {
        if level == ReportDetails::Summary && !scheduled {
            match path.extension().and_then(|s| s.to_str()) {
                Some("html") => executive::dashboard(path, [&portfolio])?,
                Some("csv") => executive::table(path, &portfolio)?,
                Some("json") => export_json(path, &portfolio)?,
                _ => return Err("use .json, .html or .csv for aggregate portfolio reports".into()),
            }
        } else {
            export_json(path, &portfolio)?;
        }
    }
    display(ui, &portfolio)?;
    ui.out.write_all(&output)?;
    writeln!(ui.out, "No licenses changed.")?;
    Ok(if scheduled && attention {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}

pub(super) fn history(
    ui: &mut Terminal<'_>,
    files: &[PathBuf],
    dashboard: Option<&Path>,
) -> Result<()> {
    let mut series = BTreeMap::new();
    let mut scope = None;
    for path in files {
        let mut p: Portfolio =
            serde_json::from_slice(&read_artifact(path, "portfolio summary", 16)?)
                .map_err(|_| INVALID)?;
        let date = parse_date(&p.run_date)?;
        if !(1..=VERSION).contains(&p.version)
            || p.kind != "portfolio"
            || p.detail_level != ReportDetails::Summary
            || p.reports.is_empty()
            || date > today()
        {
            return Err(INVALID.into());
        }
        let computed = totals(p.reports.values().map(|entry| &entry.summary), p.version)?;
        if p.version == 1 {
            // Legacy portfolios kept these scenarios only in each subscription.
            for (code, old) in &mut p.totals.currencies {
                if old.prepaid.is_some() || old.growth.is_some() {
                    return Err(INVALID.into());
                }
                let current = computed.currencies.get(code).ok_or(INVALID)?;
                old.prepaid = current.prepaid;
                old.growth = current.growth;
            }
        }
        if p.totals != computed {
            return Err(INVALID.into());
        }
        let mut subscriptions = BTreeSet::new();
        for (key, e) in &p.reports {
            let s = &e.summary;
            if let Some(share) = &s.agreement {
                let deadline = share
                    .terms
                    .renewal
                    .as_ref()
                    .map(|r| r.deadline())
                    .transpose()?;
                if e.notice_deadline != deadline.map(|d| d.to_string()) {
                    return Err(INVALID.into());
                }
            }
            if !valid_key(key)
                || e.version != 1
                || e.detail_level != ReportDetails::Summary
                || e.records.is_some()
                || e.review_id.is_some()
                || !valid_key(&s.workspace)
                || find(&s.application).is_none()
                || parse_date(&s.as_of)? > date
                || e.notice_deadline
                    .as_deref()
                    .is_some_and(|d| parse_date(d).is_err())
                || !subscriptions.insert((s.application.clone(), s.workspace.clone()))
            {
                return Err(INVALID.into());
            }
        }
        if scope
            .replace(subscriptions.clone())
            .is_some_and(|previous| previous != subscriptions)
            || series.insert(date, p).is_some()
        {
            return Err("compare the same portfolio with one report per run date".into());
        }
    }
    if let Some(path) = dashboard {
        executive::dashboard(path, series.values().rev())?;
    }
    for p in series.values() {
        display(ui, p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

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
