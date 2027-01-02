//! Compare an edited contract with the saved one, keeping assignments fixed.

use std::collections::BTreeMap;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{
    Coverage, Inventory, InventoryWindow, Profile, Result, Summary, Terminal, consolidate, decimal,
    decision_counts, display_costs, evaluate_bytes, profiles, summarize, today,
};
use crate::apps::portfolio::{Mapped, document::ReviewId, pricing::Offer};
use crate::cli::apps::{
    Agreement, Agreements, display_selection_estimate, display_top_up, display_usage,
    evaluate_assignments, parse_profile, read_usage,
};

pub(in crate::cli) fn compare_terms(
    ui: &mut Terminal<'_>,
    key: &str,
    path: &Path,
    json: bool,
    export: Option<&Path>,
) -> Result<()> {
    let bytes = super::read_artifact(path, "proposed terms", 1)?;
    let terms = std::str::from_utf8(&bytes).map_err(|_| "expected UTF-8 pricing TOML")?;
    let settings = crate::cli::apps::billing_profiles()?;
    let mut offer = Offer::parse(&settings, key, terms)?;
    let mut coverage = Coverage {
        check_dependencies: true,
        ..Coverage::default()
    };
    let mut members = Vec::new();
    let day = today();
    for (name, (profile, agreement)) in &settings {
        if !offer.includes(name) {
            continue;
        }
        coverage.checks.track_roster(profile, false);
        let inventory = Inventory::read(profile, day, InventoryWindow::Historical)
            .map_err(|(_, error)| format!("profile {name}: {error}"))?;
        let date = inventory.as_of;
        let bytes = inventory.bytes.as_slice();
        if let Some(policy) = &profile.policy {
            coverage.check(name, profile, profile.account.as_deref(), date, bytes)?;
            let mut digest = ReviewId::new(profile, date, agreement.as_ref())?;
            let (evaluated, grants) =
                evaluate_assignments(profile, bytes, date, &mut coverage, &mut digest)?;
            coverage.checks.observe(
                profile.scope(),
                &policy.plan,
                &evaluated.rows,
                grants.as_ref(),
            );
            if offer.bills(name) {
                let usage = read_usage(profile)?;
                let member = Mapped {
                    contract: profile.contract.as_ref(),
                    usage: usage.as_deref(),
                    agreement: agreement.as_ref(),
                    ..Mapped::new(profile.scope(), date, bytes, policy)
                };
                members.push(member.summary(&evaluated.rows));
                offer.mapped(&member, &evaluated.rows);
            }
        } else {
            let audit = super::FigmaAudit::load(
                name,
                profile,
                &inventory.path,
                date,
                bytes,
                &mut coverage,
            )?;
            members.push(super::figma(&profile.workspace, &audit.report.summary)?);
            offer.people(&profile.workspace, audit.report.summary)?;
        }
    }
    coverage.checks.validate().map_err(|(_, message)| message)?;
    let report = offer.finish(&members)?;
    if let Some(path) = export {
        super::export_json(path, &report)?;
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    let counts = &report.current.totals;
    writeln!(
        ui.out,
        "{key} [{}] | {} UTC | invoice profiles: {} | {} audited | {} | {} excluded | {} quarantined",
        report.table,
        report.as_of,
        report.invoice_profiles.join(", "),
        counts.audited,
        decision_counts(counts.changes, counts.reviews, counts.keeps),
        counts.excluded,
        counts.quarantined
    )?;
    if report.activity_gaps {
        writeln!(ui.out, "Incomplete activity coverage.")?;
    }
    if report.peak_charges_excluded {
        writeln!(
            ui.out,
            "Peak charges excluded. `seatwise contracts true-up` uses saved terms only."
        )?;
    }
    writeln!(
        ui.out,
        "All proposals, not approved changes. Savings are relative to each scenario's own bill."
    )?;
    for (label, forecast) in [("Current", &report.current), ("Proposed", &report.proposed)] {
        writeln!(ui.out, "{label} pricing:")?;
        if let Some(reason) = &forecast.limitation {
            writeln!(ui.out, "No invoice estimate: {reason}")?;
        } else if let Some(cost) = &forecast.cost {
            writeln!(
                ui.out,
                "  After proposals: {} {} next month | {} {} per year at renewal",
                cost.currency,
                decimal(cost.next_month_cents),
                cost.currency,
                decimal(cost.renewal_annual_cents)
            )?;
            display_costs(ui, &forecast.totals)?;
            display_usage(ui, &cost.currency, forecast.usage.as_ref())?;
            display_top_up(ui, &cost.currency, forecast.prorated_top_up_cents)?;
        }
    }
    if let Some(diff) = report.difference {
        writeln!(
            ui.out,
            "Proposed terms ({}): {} per month before seat changes | {} next month and {} per year at renewal after proposals.",
            diff.currency,
            super::bill_change(-diff.monthly_cents),
            super::bill_change(-diff.next_month_cents),
            super::bill_change(-diff.renewal_annual_cents)
        )?;
    } else if report.current.limitation.is_none() && report.proposed.limitation.is_none() {
        writeln!(
            ui.out,
            "Different currencies. No conversion or cost difference calculated."
        )?;
    }
    writeln!(ui.out, "No terms saved or licenses changed.")?;
    Ok(())
}

#[derive(Default, PartialEq)]
pub(in crate::cli::apps) struct PricingInputs {
    reviews: BTreeMap<String, String>,
    replacement_usage: BTreeMap<String, [u8; 32]>,
}

pub(in crate::cli::apps) fn pricing_preview(
    ui: Option<&mut Terminal<'_>>,
    key: &str,
    original: &str,
    proposed: &Profile,
) -> Result<PricingInputs> {
    let book = Agreements::read()?;
    let agreement = book.resolve(proposed)?;
    let mut members = vec![(key.to_owned(), parse_profile(key, original)?)];
    if let Some(terms) = &agreement {
        for (other_key, other) in profiles()? {
            if other_key == key
                || (other.agreement.as_ref() != Some(&terms.id)
                    && !terms
                        .members
                        .contains(&format!("{}/{}", other.application, other.workspace)))
            {
                continue;
            }
            book.resolve(&other)?;
            members.push((other_key, other));
        }
        if members.len() != terms.members.len() {
            return Err("restore all shared invoice members before previewing pricing".into());
        }
    }
    compare_pricing(
        ui,
        book,
        members.iter().map(|(name, current)| {
            (
                name.as_str(),
                current,
                if name == key { proposed } else { current },
            )
        }),
        agreement.as_ref(),
    )
}

// Only commercial settings change. Evaluate each inventory once, retaining
// aggregate summaries rather than all the individual assignments on an invoice.
pub(in crate::cli::apps) fn compare_pricing<'a>(
    ui: Option<&mut Terminal<'_>>,
    book: Agreements,
    members: impl Iterator<Item = (&'a str, &'a Profile, &'a Profile)>,
    proposed_terms: Option<&Agreement>,
) -> Result<PricingInputs> {
    let mut coverage = Coverage {
        agreements: Some(book),
        check_dependencies: true,
        ..Coverage::default()
    };
    let mut inputs = PricingInputs::default();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut peaks = false;
    let day = today();
    for (key, current, proposed) in members {
        let inventory = Inventory::read(current, day, InventoryWindow::Historical)
            .map_err(|(_, error)| format!("profile {key}: {error}"))?;
        let date = inventory.as_of;
        coverage.check(
            key,
            current,
            current.account.as_deref(),
            date,
            &inventory.bytes,
        )?;
        let mut evidence = evaluate_bytes(current, &inventory.bytes, date, &mut coverage)?;
        coverage.check_saved_roster(current, &evidence.rows)?;
        before.push(summarize(current, date, &evidence)?);
        if current.usage != proposed.usage {
            evidence.usage = read_usage(proposed)?;
            if let Some(bytes) = &evidence.usage {
                inputs
                    .replacement_usage
                    .insert(key.to_owned(), Sha256::digest(bytes).into());
            }
        }
        evidence.agreement = match &proposed.agreement {
            Some(id) => Some(
                proposed_terms
                    .filter(|terms| &terms.id == id)
                    .ok_or("missing proposed shared terms")?
                    .clone(),
            ),
            None => None,
        };
        after.push(summarize(proposed, date, &evidence)?);
        inputs.reviews.insert(key.to_owned(), evidence.id);
        peaks |= [current, proposed]
            .iter()
            .any(|p| p.contract.as_ref().is_some_and(|c| c.true_up.is_some()));
    }
    coverage.checks.validate().map_err(|(_, message)| message)?;
    if let Some(ui) = ui {
        writeln!(
            ui.out,
            "All proposals, not approved changes. Savings are relative to each scenario's own bill."
        )?;
        if peaks {
            writeln!(
                ui.out,
                "Peak charges are not included. Check them separately with `seatwise contracts true-up`."
            )?;
        }
        for s in &before {
            writeln!(
                ui.out,
                "{} / {} | {} UTC | {} assignments | {}",
                s.application,
                s.workspace,
                s.as_of,
                s.audited,
                decision_counts(s.changes, s.reviews, s.keeps)
            )?;
            if s.activity_gaps {
                writeln!(ui.out, "Incomplete activity coverage.")?;
            }
        }
        let old = show(ui, "Current", &before)?;
        let new = show(ui, "Proposed", &after)?;
        price_change(ui, old, new)?;
        writeln!(ui.out, "No licenses changed.")?;
    }
    Ok(inputs)
}

fn show(ui: &mut Terminal<'_>, label: &str, members: &[Summary]) -> Result<Option<(String, i128)>> {
    writeln!(ui.out, "{label} pricing:")?;
    if let [single] = members {
        if single.billing.is_none() && single.limitation.is_none() {
            writeln!(ui.out, "No pricing configured.")?;
        } else {
            display_selection_estimate(ui, single)?;
        }
        return Ok(single
            .billing
            .as_ref()
            .map(|b| (b.currency.clone(), b.current_monthly_cents.into())));
    }
    for s in members {
        if let Some(reason) = &s.limitation {
            writeln!(ui.out, "  {} / {}: {reason}", s.application, s.workspace)?;
        }
    }
    if members
        .windows(2)
        .any(|pair| pair[0].as_of != pair[1].as_of)
    {
        writeln!(
            ui.out,
            "No combined estimate: use the same UTC inventory date for all affected subscriptions."
        )?;
        return Ok(None);
    }
    let (_, totals) = consolidate(members.iter())?;
    if totals.without_estimate != 0 {
        if totals.agreements.values().any(|group| group.above_cap) {
            writeln!(
                ui.out,
                "No combined estimate: billable quantities exceed the agreement allocation cap."
            )?;
        } else {
            writeln!(
                ui.out,
                "No combined estimate: not all affected subscriptions could be priced."
            )?;
        }
        return Ok(None);
    }
    display_costs(ui, &totals)?;
    if totals.currencies.len() != 1 {
        return Ok(None);
    }
    Ok(totals
        .currencies
        .into_iter()
        .next()
        .map(|(currency, costs)| (currency, costs.current_monthly_cents)))
}

pub(in crate::cli::apps) fn price_change(
    ui: &mut Terminal<'_>,
    current: Option<(String, i128)>,
    proposed: Option<(String, i128)>,
) -> Result<()> {
    if let (Some((currency, old)), Some((unit, new))) = (current, proposed) {
        if currency != unit {
            writeln!(
                ui.out,
                "Different currencies. No conversion or cost difference calculated."
            )?;
        } else if old == new {
            writeln!(ui.out, "Monthly cost before seat changes: unchanged.")?;
        } else {
            writeln!(
                ui.out,
                "Monthly cost before seat changes: {currency} {} under proposed terms.",
                super::bill_change(old - new)
            )?;
        }
    }
    Ok(())
}
