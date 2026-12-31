//! Compare like-for-like paid invoices, never audit projections.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;

use super::portfolio::figma_tenant;
use super::{Result, Terminal, billing_profiles, export_json, load_config};
use crate::apps::contracts::invoices::{self, Subscription};
use crate::cli::export::decimal;
use crate::people::today;

/// Local contract operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum ContractCommand {
    /// Show the terms saved in each profile.
    List,
    /// Create or edit a shared invoice in an interactive terminal.
    Agreement {
        /// Shared agreement key, not a profile name.
        id: String,
        /// Change the subscriptions on an existing invoice or split it into individual invoices.
        #[arg(long)]
        members: bool,
    },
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
        /// One full billing month per standalone subscription or shared agreement.
        #[arg(long)]
        invoices: PathBuf,
        /// First completed UTC month to include, even if no invoices were submitted.
        #[arg(long, requires = "through_month", value_name = "YYYY-MM")]
        from_month: Option<String>,
        /// Last completed UTC month to include. Invoices outside the range are rejected.
        #[arg(long, requires = "from_month", value_name = "YYYY-MM")]
        through_month: Option<String>,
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
    if super::Agreements::read()?.resolve(&profile)?.is_some() {
        return Err("peak true-ups are not supported for shared agreements".into());
    }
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
    months: Option<RangeInclusive<&str>>,
    export: Option<&Path>,
) -> Result<()> {
    let mut subscriptions = Vec::new();
    for (_, profile, agreement) in billing_profiles()? {
        let (account, currency) = if let Some(config) = &profile.config {
            let config = load_config(config)?;
            (
                figma_tenant(&config).map(str::to_owned).or(profile.account),
                config.billing().map(|b| b.currency().to_owned()),
            )
        } else {
            (profile.account, profile.contract.map(|c| c.currency))
        };
        subscriptions.push(Subscription {
            application: profile.application,
            workspace: profile.workspace,
            account,
            plan: profile.policy.map_or_else(|| "unknown".into(), |p| p.plan),
            currency,
            agreement,
        });
    }
    let input = std::fs::File::open(invoices).map_err(|_| "cannot open invoice CSV")?;
    let report = invoices::reconcile(&subscriptions, input, today(), months)?;
    if let Some(path) = export {
        export_json(path, &report)?;
    }
    writeln!(
        ui.out,
        "Confirmed invoices only, by {} month. Current profiles without pricing: {}.",
        if report.period.is_some() {
            "requested"
        } else {
            "submitted"
        },
        report.unpriced
    )?;
    if let Some(count) = report.shared_subscriptions {
        writeln!(
            ui.out,
            "Coverage counts invoices, not applications. {count} subscriptions share {} agreement invoices per month.",
            report.agreements
        )?;
    }
    for (month, currencies) in report.months {
        show_coverage(ui, &month, currencies)?;
    }
    if let Some(period) = report.period {
        let label = format!("Total {} through {}", period.from, period.through);
        show_coverage(ui, &label, period.currencies)?;
    }
    Ok(())
}

fn show_coverage(
    ui: &mut Terminal<'_>,
    label: &str,
    currencies: impl IntoIterator<Item = (String, invoices::Coverage)>,
) -> Result<()> {
    for (currency, group) in currencies {
        write!(
            ui.out,
            "{label} | {currency} | {}/{} confirmed | {} pending | {} missing",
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
    Ok(())
}
