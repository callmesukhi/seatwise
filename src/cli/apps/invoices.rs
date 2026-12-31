//! Compare like-for-like paid invoices, never audit projections.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;

use super::portfolio::{Coverage, figma_tenant};
use super::{Result, Terminal, export_json, load_config, profiles};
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
    /// Compare confirmed invoices and show pending or missing coverage by month and currency.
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
    let input = std::fs::File::open(invoices).map_err(|_| "cannot open invoice CSV")?;
    let report = crate::apps::contracts::invoices::reconcile(&subscriptions, input, today())?;
    if let Some(path) = export {
        export_json(path, &report)?;
    }
    writeln!(
        ui.out,
        "Confirmed invoices only, by submitted month. Current profiles without pricing: {}.",
        report.unpriced
    )?;
    for (month, currencies) in report.months {
        for (currency, group) in currencies {
            write!(
                ui.out,
                "{month} | {currency} | {}/{} confirmed | {} pending | {} missing",
                group.confirmed, group.configured, group.pending, group.missing
            )?;
            if let Some(sums) = group.amounts {
                writeln!(
                    ui.out,
                    " | {}baseline {} | paid {} | realized savings {}",
                    if group.confirmed < group.configured {
                        "partial: "
                    } else {
                        ""
                    },
                    decimal(sums.baseline_cents),
                    decimal(sums.paid_cents),
                    decimal(sums.realized_savings_cents)
                )?;
            } else {
                writeln!(ui.out, " | no confirmed amounts")?;
            }
        }
    }
    Ok(())
}
