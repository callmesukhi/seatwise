//! Compare an edited contract with the saved one, keeping assignments fixed.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::{
    Coverage, Inventory, InventoryWindow, Profile, ReportDetails, Result, Summary, Terminal,
    collect, consolidate, decision_counts, display_costs, evaluate_bytes, profiles, summarize,
    today,
};
use crate::cli::apps::{display_selection_estimate, parse_profile, read_usage};

#[derive(Default, PartialEq)]
pub(in crate::cli::apps) struct PricingInputs {
    reviews: BTreeMap<String, String>,
    replacement_usage: Option<[u8; 32]>,
}

pub(in crate::cli::apps) fn pricing_preview(
    ui: Option<&mut Terminal<'_>>,
    key: &str,
    original: &str,
    proposed: &Profile,
) -> Result<PricingInputs> {
    let current = parse_profile(key, original)?;
    let mut coverage = Coverage {
        check_dependencies: true,
        ..Coverage::default()
    };
    let mut inputs = PricingInputs::default();
    let agreement = coverage.agreement(proposed)?;
    let day = today();
    let inventory =
        Inventory::read(&current, day, InventoryWindow::Historical).map_err(|(_, error)| error)?;
    let date = inventory.as_of;
    coverage.check(
        key,
        &current,
        current.account.as_deref(),
        date,
        &inventory.bytes,
    )?;
    let mut evidence = evaluate_bytes(&current, &inventory.bytes, date, &mut coverage)?;
    coverage.check_saved_roster(&current, &evidence.rows)?;
    let before = summarize(&current, date, &evidence)?;
    // The original review already binds the saved usage statement. A full
    // contract replacement can select a different one or drop meters entirely.
    if current.usage != proposed.usage {
        evidence.usage = read_usage(proposed)?;
        inputs.replacement_usage = evidence.usage.as_ref().map(|b| Sha256::digest(b).into());
    }
    let after = summarize(proposed, date, &evidence)?;
    inputs.reviews.insert(key.to_owned(), evidence.id);

    let mut others = Vec::new();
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
            coverage.agreement(&other)?;
            let inventory = Inventory::read(&other, day, InventoryWindow::Historical)
                .map_err(|(_, error)| format!("profile {other_key}: {error}"))?;
            coverage.checks.track_roster(&other, false);
            let (entry, id) = collect(
                (&other_key, &other),
                &mut coverage,
                &inventory,
                None,
                ReportDetails::Summary,
            )?;
            inputs.reviews.insert(other_key, id);
            others.push(entry.summary);
        }
        if inputs.reviews.len() != terms.members.len() {
            return Err("restore all shared invoice members before previewing pricing".into());
        }
    }
    coverage.checks.validate().map_err(|(_, message)| message)?;
    if let Some(ui) = ui {
        writeln!(
            ui.out,
            "All proposals, not approved changes. Savings are relative to each scenario's own bill."
        )?;
        if [&current, proposed]
            .iter()
            .any(|p| p.contract.as_ref().is_some_and(|c| c.true_up.is_some()))
        {
            writeln!(
                ui.out,
                "Peak charges are not included. Check them separately with `seatwise contracts true-up`."
            )?;
        }
        for s in std::iter::once(&before).chain(&others) {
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
        let old = show(ui, "Current", &before, &others)?;
        let new = show(ui, "Proposed", &after, &others)?;
        price_change(ui, old, new)?;
        writeln!(ui.out, "No licenses changed.")?;
    }
    Ok(inputs)
}

fn show(
    ui: &mut Terminal<'_>,
    label: &str,
    edited: &Summary,
    others: &[Summary],
) -> Result<Option<(String, i128)>> {
    writeln!(ui.out, "{label} pricing:")?;
    if edited.agreement.is_some() {
        let members = std::iter::once(edited).chain(others);
        let (_, totals) = consolidate(members.clone())?;
        for s in members {
            if let Some(reason) = &s.limitation {
                writeln!(ui.out, "  {} / {}: {reason}", s.application, s.workspace)?;
            }
        }
        display_costs(ui, &totals)?;
        return Ok(totals
            .agreements
            .into_values()
            .next()
            .and_then(|group| Some((group.currency, group.billing?.current_monthly_cents))));
    }
    if edited.billing.is_none() && edited.limitation.is_none() {
        writeln!(ui.out, "No pricing configured.")?;
    } else {
        display_selection_estimate(ui, edited)?;
    }
    Ok(edited
        .billing
        .as_ref()
        .map(|b| (b.currency.clone(), b.current_monthly_cents.into())))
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
