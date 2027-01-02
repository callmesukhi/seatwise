//! Compare an edited contract with the saved one, keeping assignments fixed.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::{
    Coverage, Inventory, InventoryWindow, Profile, Result, Summary, Terminal, consolidate,
    decision_counts, display_costs, evaluate_bytes, profiles, summarize, today,
};
use crate::cli::apps::{
    Agreement, Agreements, display_selection_estimate, parse_profile, read_usage,
};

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
