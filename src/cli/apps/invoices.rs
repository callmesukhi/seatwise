//! Compare like-for-like paid invoices, never audit projections.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use serde_json::json;

use super::{Result, Terminal, billing_profiles, export_json, load_config};
use crate::apps::EVIDENCE_MIB;
use crate::apps::contracts::invoices::{self, Snapshot, Subscription};
use crate::artifact::open_artifact;
use crate::cli::export::decimal;
use crate::cli::managed::read_artifact;
use crate::people::today;

const MAX_SCOPE_MIB: u64 = 16;

/// Inputs for comparing prices against independently reviewed decisions.
#[derive(Debug, Default, Clone, PartialEq, Eq, clap::Args)]
pub struct OfferDecisions {
    /// Original, complete audit --all --report-details proposals JSON.
    #[arg(long, requires_all = ["decisions", "sheet_sha256"], conflicts_with = "unchanged")]
    pub(super) from: Option<PathBuf>,
    /// Model accepted changes only, rechecking the full returned sheet.
    #[arg(long, requires_all = ["from", "sheet_sha256"], conflicts_with = "unchanged")]
    pub(super) decisions: Option<PathBuf>,
    /// Independently confirmed SHA-256 of the exact decision sheet.
    #[arg(
        long,
        requires = "decisions",
        conflicts_with = "unchanged",
        value_name = "SHA256"
    )]
    pub(super) sheet_sha256: Option<String>,
    /// Hold Figma unchanged when rechecking a mixed workspace.
    #[arg(long, requires = "decisions", conflicts_with = "unchanged")]
    pub(super) hold_figma: bool,
    /// Model separately accepted application access loss. Never authorizes a change.
    #[arg(long, requires = "decisions", conflicts_with = "unchanged")]
    pub(super) include_access_loss: bool,
}

/// Local contract operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum ContractCommand {
    /// List saved prices, commitments and deadlines without reading inventories.
    List {
        /// Print the private contract register as JSON.
        #[arg(long)]
        json: bool,
        /// Save the register to a new private .json file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Copy saved pricing only to a new private offer file, without reading inventories.
    Template {
        /// Saved subscription key.
        profile: String,
        /// Copy shared invoice charges and any quantity pool, not component rates.
        #[arg(long)]
        agreement: bool,
        /// New .offer.toml file outside seatwise.d.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
    },
    /// Compare proposed pricing on the same assignments and full invoice without saving terms.
    Compare {
        /// Saved subscription key.
        profile: String,
        /// Replacement pricing only: `[contract]`, shared `[agreement]` or Figma `[billing]`.
        #[arg(long, value_name = "TOML")]
        terms: PathBuf,
        /// Retain every assignment instead of modeling all proposals.
        #[arg(long)]
        unchanged: bool,
        /// Recheck a complete response instead of projecting all proposals.
        #[command(flatten)]
        review: OfferDecisions,
        /// Print the aggregate cost comparison as JSON.
        #[arg(long)]
        json: bool,
        /// Save the comparison to a new private .json file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Compare selected device, workforce and credit contracts without combining units.
    Capacity(super::capacity::Overview),
    /// Group a saved portfolio's forecasts by notice deadline, without opening current profiles.
    Outlook {
        /// Aggregate JSON from audit --all or report --all, not a detailed audit.
        #[arg(long, value_name = "SUMMARY")]
        from: PathBuf,
        /// Days after the saved run date, inclusive. Overdue and undated contracts stay separate.
        #[arg(long, default_value_t = crate::apps::portfolio::document::NOTICE_WINDOW)]
        within: u16,
        /// Print aggregate JSON without local identifiers.
        #[arg(long)]
        json: bool,
        /// New private .json file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
    /// Create or edit a shared invoice in an interactive terminal.
    Agreement {
        /// Shared agreement key, not a profile name.
        id: String,
        /// Change the subscriptions on an existing invoice or split it into individual invoices.
        #[arg(long)]
        members: bool,
    },
    /// Save the current invoice bindings for an independently verified billing period.
    Snapshot {
        /// First completed UTC month with these bindings.
        #[arg(long, value_name = "YYYY-MM")]
        from_month: String,
        /// Last completed UTC month with these bindings, inclusive.
        #[arg(long, value_name = "YYYY-MM")]
        through_month: String,
        /// New private billing scope JSON file.
        #[arg(long)]
        export: PathBuf,
    },
    /// Estimate peak-seat charges for completed periods of a prepaid subscription.
    TrueUp {
        /// Mapped profile with explicit true-up terms.
        #[arg(long)]
        app: String,
        /// Vendor-reported billing peaks for all closed periods of the configured term.
        #[arg(long)]
        peaks: PathBuf,
        /// Compare an offered `[contract]` on the same statement instead of estimating saved terms alone.
        #[arg(long, value_name = "TOML")]
        terms: Option<PathBuf>,
        /// Print the private estimate or comparison as JSON.
        #[arg(long)]
        json: bool,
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
        /// Use saved billing scopes instead of current profiles. Repeat to cover the exact period.
        #[arg(long, requires = "from_month", value_name = "JSON")]
        scope: Vec<PathBuf>,
        /// Optional new aggregate JSON file.
        #[arg(long)]
        export: Option<PathBuf>,
    },
}

pub(in crate::cli) fn true_up(
    ui: &mut Terminal<'_>,
    key: &str,
    peaks: &Path,
    json: bool,
    export: Option<&Path>,
) -> Result<()> {
    let profile = super::load(key)?;
    if super::Agreements::read()?.resolve(&profile)?.is_some() {
        return Err("peak true-ups are not supported for shared agreements".into());
    }
    let contract = profile
        .contract
        .ok_or("true-up requires a mapped prepaid contract")?;
    let input = open_artifact(peaks, "peak statement CSV", EVIDENCE_MIB)?;
    let estimate =
        contract.peak_estimate(&profile.application, &profile.workspace, today(), input)?;
    let total = estimate.estimated_charge_cents;
    if json || export.is_some() {
        let report = json!({
            "kind":"peak_charge_estimate","version":1,"profile":key,
            "application":profile.application,"workspace":profile.workspace,
            "currency":contract.currency,"terms":estimate.terms,"periods":estimate.periods,
            "estimated_charge_cents":total
        });
        if let Some(path) = export {
            export_json(path, &report)?;
        }
        if json {
            writeln!(ui.out, "{report}")?;
            return Ok(());
        }
    }
    for row in estimate.periods {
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

fn subscriptions() -> Result<Vec<Subscription>> {
    crate::apps::portfolio::billing_scope(&billing_profiles()?, load_config)
}

pub(in crate::cli) fn snapshot(
    ui: &mut Terminal<'_>,
    months: RangeInclusive<&str>,
    export: &Path,
) -> Result<()> {
    let subscriptions = subscriptions()?;
    let snapshot = Snapshot::capture(&subscriptions, today(), months.clone())?;
    super::write_json(export, &snapshot, Some(MAX_SCOPE_MIB))?;
    writeln!(
        ui.out,
        "Private billing scope saved for {} through {} ({} subscriptions). Verify these dates against your billing records.",
        months.start(),
        months.end(),
        subscriptions.len()
    )?;
    Ok(())
}

pub(in crate::cli) fn reconcile(
    ui: &mut Terminal<'_>,
    invoices: &Path,
    months: Option<RangeInclusive<&str>>,
    scopes: &[PathBuf],
    export: Option<&Path>,
) -> Result<()> {
    let input = open_artifact(invoices, "invoice CSV", EVIDENCE_MIB)?;
    let (coverage, period) = if scopes.is_empty() {
        let report = invoices::reconcile(&subscriptions()?, input, today(), months)?;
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
        (report.months, report.period)
    } else {
        let months = months.ok_or("saved scopes require the first and last month")?;
        let mut snapshots = Vec::new();
        for path in scopes {
            let data = read_artifact(path, "billing scope", MAX_SCOPE_MIB)?;
            snapshots
                .push(serde_json::from_slice(&data).map_err(|_| "invalid billing scope JSON")?);
        }
        let report = invoices::reconcile_history(&snapshots, input, today(), months)?;
        if let Some(path) = export {
            export_json(path, &report)?;
        }
        writeln!(
            ui.out,
            "Confirmed invoices only, using saved billing scopes instead of current profiles."
        )?;
        for interval in report.scopes {
            writeln!(
                ui.out,
                "{} through {} | {} unpriced | {} subscriptions on {} shared invoices per month",
                interval.from,
                interval.through,
                interval.unpriced,
                interval.shared_subscriptions,
                interval.agreements
            )?;
        }
        (report.months, Some(report.period))
    };
    for (month, currencies) in coverage {
        show_coverage(ui, &month, currencies)?;
    }
    if let Some(period) = period {
        let label = format!("Total {} through {}", period.from, period.through);
        show_coverage(ui, &label, period.currencies)?;
    }
    Ok(())
}

pub(super) fn guided(ui: &mut Terminal<'_>, save: bool) -> Result<()> {
    if save {
        writeln!(
            ui.out,
            "Use only completed months with the same subscriptions, currencies and agreements as today."
        )?;
        let first = ui.prompt("First UTC month (YYYY-MM, Enter to cancel):")?;
        if first.is_empty() {
            return Ok(());
        }
        let last = ui.prompt("Last UTC month, inclusive (YYYY-MM):")?;
        let output = ui.prompt("New private billing scope JSON path (Enter to cancel):")?;
        if !output.is_empty() {
            snapshot(ui, first.as_str()..=last.as_str(), Path::new(&output))?;
        }
        return Ok(());
    }
    let input = ui.prompt("Monthly invoice CSV (Enter to cancel):")?;
    if input.is_empty() {
        return Ok(());
    }
    let mut first = ui.prompt(
        "First UTC month (YYYY-MM, * for saved billing scopes, Enter for submitted months only):",
    )?;
    let mut scopes = Vec::new();
    if first == "*" {
        loop {
            let path =
                ui.prompt("Billing scope JSON path (Enter to finish, or cancel if none):")?;
            if path.is_empty() {
                if scopes.is_empty() {
                    return Ok(());
                }
                break;
            }
            scopes.push(PathBuf::from(path));
        }
        first = ui.prompt("First UTC month (YYYY-MM, Enter to cancel):")?;
        if first.is_empty() {
            return Ok(());
        }
    }
    let last;
    let months = if first.is_empty() {
        None
    } else {
        last = ui.prompt("Last UTC month, inclusive (YYYY-MM):")?;
        Some(first.as_str()..=last.as_str())
    };
    let output = ui.prompt("New private JSON path (Enter for screen only):")?;
    reconcile(
        ui,
        Path::new(&input),
        months,
        &scopes,
        (!output.is_empty()).then(|| Path::new(&output)),
    )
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
