//! Compare like-for-like paid invoices, never audit projections.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::portfolio::{Coverage, figma_tenant};
use super::{Result, Terminal, export_json, load_config, parse_date, profiles};
use crate::cli::export::decimal;
use crate::people::today;

/// Local contract operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum ContractCommand {
    /// Show the terms saved in each profile.
    List,
    /// Estimate peak-seat charges for completed periods of a prepaid subscription.
    TrueUp {
        /// Mapped profile with explicit true-up terms.
        #[arg(long)]
        app: String,
        /// Vendor-reported billing peaks for all closed periods of the configured term.
        #[arg(long)]
        peaks: PathBuf,
        /// Optional new private JSON file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Summarize confirmed reductions from a trusted, like-for-like monthly invoice CSV.
    Reconcile {
        /// One full billing month per application and workspace.
        #[arg(long)]
        invoices: PathBuf,
        /// Optional new aggregate JSON file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
}

pub(in crate::cli) fn true_up(
    ui: &mut Terminal<'_>,
    key: &str,
    peaks: &Path,
    export: Option<&Path>,
) -> Result<()> {
    let profile = super::load(key)?;
    let contract = profile
        .contract
        .ok_or("true-up requires a mapped prepaid contract")?;
    let input = std::fs::File::open(peaks).map_err(|_| "cannot open peak statement CSV")?;
    let rows = contract.settle_peaks(&profile.application, &profile.workspace, today(), input)?;
    let total = rows
        .iter()
        .try_fold(0i64, |sum, row| sum.checked_add(row.charge_cents))
        .ok_or("total true-up exceeds supported amount")?;
    if let Some(path) = export {
        export_json(
            path,
            &json!({
                "kind":"peak_charge_estimate","version":1,"profile":key,
                "application":profile.application,"workspace":profile.workspace,
                "currency":contract.currency,"terms":contract.true_up,"periods":rows,
                "estimated_charge_cents":total
            }),
        )?;
    }
    for row in rows {
        writeln!(
            ui.out,
            "{} to {} (exclusive) | {} | covered {} | peak {} | additional {} | {} months | {} {}",
            row.start,
            row.end_exclusive,
            row.license,
            row.covered,
            row.peak,
            row.additional,
            row.months,
            contract.currency,
            decimal(row.charge_cents.into())
        )?;
    }
    writeln!(
        ui.out,
        "{key} | estimated term-to-date overage {} {}. Not an invoice or savings.",
        contract.currency,
        decimal(total.into())
    )?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invoice {
    application: String,
    workspace: String,
    month: String,
    currency: String,
    baseline_cents: u64,
    paid_cents: u64,
    confirmed: bool,
}

#[derive(Default, Serialize)]
struct Amounts {
    confirmed: usize,
    pending: usize,
    baseline_cents: i128,
    paid_cents: i128,
    realized_savings_cents: i128,
}

pub(in crate::cli) fn reconcile(
    ui: &mut Terminal<'_>,
    invoices: &Path,
    export: Option<&Path>,
) -> Result<()> {
    let mut subscriptions = BTreeMap::new();
    let mut coverage = Coverage::default();
    for (_, profile) in profiles()? {
        let account = profile.account.as_deref();
        let currency = if let Some(config) = &profile.config {
            let config = load_config(config)?;
            coverage.check_subscription(&profile, figma_tenant(&config).or(account))?;
            config.billing().map(|b| b.currency().to_owned())
        } else {
            coverage.check_subscription(&profile, account)?;
            profile.contract.map(|c| c.currency)
        };
        subscriptions.insert((profile.application, profile.workspace), currency);
    }
    let mut input = csv::Reader::from_path(invoices).map_err(|_| "cannot open invoice CSV")?;
    let mut seen = BTreeSet::new();
    let mut totals: BTreeMap<String, BTreeMap<String, Amounts>> = BTreeMap::new();
    let now = today();
    for row in input.deserialize::<Invoice>() {
        let row = row.map_err(|_| "invalid invoice CSV; check columns and amounts")?;
        let start = parse_date(&format!("{}-01", row.month))?;
        if (start.year(), start.month()) >= (now.year(), now.month()) {
            return Err("invoices must cover completed UTC calendar months".into());
        }
        let scope = (row.application, row.workspace);
        if subscriptions.get(&scope).and_then(Option::as_ref) != Some(&row.currency) {
            return Err(
                "invoice subscription or currency does not match configured pricing".into(),
            );
        }
        if !seen.insert((scope, start)) {
            return Err("use one complete invoice per subscription and month".into());
        }
        let amounts = totals
            .entry(row.month)
            .or_default()
            .entry(row.currency)
            .or_default();
        if row.confirmed {
            amounts.confirmed += 1;
            amounts.baseline_cents += i128::from(row.baseline_cents);
            amounts.paid_cents += i128::from(row.paid_cents);
            amounts.realized_savings_cents = amounts.baseline_cents - amounts.paid_cents;
        } else {
            amounts.pending += 1;
        }
    }
    if totals.is_empty() {
        return Err("invoice CSV contains no entries".into());
    }
    if let Some(path) = export {
        export_json(
            path,
            &json!({"kind":"invoice_reconciliation","version":1,"months":totals}),
        )?;
    }
    writeln!(
        ui.out,
        "Administrator-confirmed invoices only. Pending invoices are excluded."
    )?;
    for (month, currencies) in totals {
        for (currency, amounts) in currencies {
            writeln!(
                ui.out,
                "{month} | {currency} | {} confirmed | {} pending | baseline {} | paid {} | realized savings {}",
                amounts.confirmed,
                amounts.pending,
                decimal(amounts.baseline_cents),
                decimal(amounts.paid_cents),
                decimal(amounts.realized_savings_cents)
            )?;
        }
    }
    Ok(())
}
