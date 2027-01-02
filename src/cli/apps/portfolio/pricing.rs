//! Compare an edited contract with the saved one, keeping assignments fixed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{
    Coverage, ForecastBasis, Inventory, InventoryWindow, Profile, Result, Summary, Terminal,
    consolidate, decimal, decision_counts, display_costs, evaluate_bytes, profiles, summarize,
    today,
};
use crate::apps::portfolio::{
    ContractComparison, Mapped, PeakComparison, document::ReviewId, pricing::Offer,
};
use crate::cli::apps::{
    Agreement, Agreements, Bindings, ROOT, billing_profiles, check_collection_profile, discovery,
    display_selection_estimate, display_top_up, display_usage, evaluate_assignments, handoff,
    invoices::OfferDecisions, parse_profile, prompt_file, prompt_new_file, read_usage,
};
use crate::cli::write_private_file;

fn check_template_path(path: &Path) -> Result<()> {
    if !path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| {
            name.strip_suffix(".offer.toml")
                .is_some_and(|stem| !stem.is_empty() && !stem.contains(':'))
        })
    {
        return Err("choose a new file ending in .offer.toml".into());
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let root = Path::new(ROOT);
    for folder in [root.to_owned(), root.join("agreements")] {
        if folder.try_exists()? && dir.starts_with(folder.canonicalize()?) {
            return Err("save offer templates outside seatwise.d".into());
        }
    }
    if path.try_exists()? {
        return Err("file already exists; choose a new offer path".into());
    }
    Ok(())
}

pub(in crate::cli) fn pricing_template(
    ui: &mut Terminal<'_>,
    key: &str,
    agreement: bool,
    path: &Path,
) -> Result<()> {
    save_template(ui, key, agreement, path, None)
}

struct TemplateReview<'a> {
    settings: &'a Bindings,
    members: BTreeSet<String>,
    text: String,
    policy: Option<String>,
}

fn template_policy(path: &Path) -> std::result::Result<(String, crate::Config), &'static str> {
    let text = crate::artifact::read_settings(path).map_err(|_| "cannot read Figma policy")?;
    let policy = crate::Config::from_toml_str(&text).map_err(|_| "invalid Figma policy")?;
    Ok((text, policy))
}

fn save_template(
    ui: &mut Terminal<'_>,
    key: &str,
    agreement: bool,
    path: &Path,
    expected: Option<TemplateReview<'_>>,
) -> Result<()> {
    let settings = billing_profiles()?;
    let (text, members) = Offer::template(&settings, key, agreement, |path| {
        let (source, policy) = template_policy(path)?;
        if expected
            .as_ref()
            .is_some_and(|review| review.policy.as_ref() != Some(&source))
        {
            return Err("Figma policy changed; prepare the offer again");
        }
        Ok(policy)
    })?;
    if let Some(review) = expected {
        // The price-only copy omits sibling rates, membership and renewal terms.
        if text != review.text
            || members != review.members
            || settings[key].1 != review.settings[key].1
        {
            return Err("invoice settings changed; prepare the offer again".into());
        }
        for name in members {
            check_collection_profile(Some(&review.settings[&name].0), &settings[&name].0)?;
        }
    }
    check_template_path(path)?;
    // A missing policy must not silently become a billing-only Figma configuration.
    for policy in settings.values().filter_map(|(p, _)| p.config.as_deref()) {
        if !policy.try_exists()? {
            return Err("resolve missing Figma policy paths before writing a template".into());
        }
    }
    write_private_file(path, "offer template", |mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Private pricing template saved. Edit the copy, then compare it with task 37 or `seatwise contracts compare {key} --terms FILE`."
    )?;
    Ok(())
}

pub(in crate::cli::apps) fn guided_offer(
    ui: &mut Terminal<'_>,
    entries: &[(String, Profile)],
) -> Result<()> {
    let Some(key) = discovery::eligible_profile(
        ui,
        entries,
        &[],
        |p| {
            p.policy.as_ref().is_none_or(|policy| {
                crate::apps::find(&p.application).is_some_and(|app| app.can_price(&policy.plan))
            })
        },
        "No saved profiles with supported seat pricing. Choose 1 to connect an application.",
    )?
    else {
        return Ok(());
    };
    let profile = &entries
        .iter()
        .find(|(k, _)| *k == key)
        .ok_or("unknown pricing profile")?
        .1;
    let native = profile.config.as_deref().map(template_policy).transpose()?;
    let (table, priced) = if let Some((_, config)) = &native {
        ("billing", config.billing().is_some())
    } else {
        ("contract", profile.contract.is_some())
    };
    writeln!(
        ui.out,
        "Compare a [{table}] offer for {key} without changing saved terms or access."
    )?;
    if let Some(id) = &profile.agreement {
        writeln!(
            ui.out,
            "Both forecasts include the entire {id} invoice. Use [agreement] to compare shared terms instead."
        )?;
    }
    let sourced = profile.inventory_source().is_some();
    if sourced {
        writeln!(
            ui.out,
            "  1  Compare with current assignments\n  2  Compare with all proposed changes"
        )?;
    } else {
        writeln!(
            ui.out,
            "Save a dated inventory or inbox before comparing recurring costs."
        )?;
    }
    if priced {
        writeln!(
            ui.out,
            "  3  Copy saved [{table}] pricing to a private template"
        )?;
    } else {
        writeln!(
            ui.out,
            "No saved prices to copy. Use task 10, setting 4 to add prices."
        )?;
        if !sourced {
            return Ok(());
        }
    }
    if profile.agreement.is_some() {
        writeln!(
            ui.out,
            "  4  Copy shared [agreement] pricing to a private template"
        )?;
    }
    let reviewable = entries.iter().any(|(_, p)| p.policy.is_some())
        && entries.iter().all(|(_, p)| p.inventory_source().is_some());
    if reviewable {
        writeln!(
            ui.out,
            "  5  Compare with accepted decisions from a full workspace review"
        )?;
    }
    let has_peaks = profile
        .contract
        .as_ref()
        .is_some_and(|c| c.true_up.is_some());
    if has_peaks {
        writeln!(
            ui.out,
            "  6  Compare peak-seat overages on one vendor statement"
        )?;
    }
    let choice = loop {
        let answer = ui.prompt("Choose a listed option (Enter to cancel):")?;
        match answer.as_str() {
            "" => return Ok(()),
            "1" | "2" if sourced => break answer,
            "5" if reviewable => break answer,
            "6" if has_peaks => break answer,
            "3" if priced => break answer,
            "4" if profile.agreement.is_some() => break answer,
            _ => writeln!(ui.out, "Choose a displayed number.")?,
        }
    };
    if choice == "6" {
        let Some(peaks) = prompt_file(
            ui,
            "Peak statement CSV for completed periods (Enter to cancel):",
            None,
        )?
        else {
            return Ok(());
        };
        let report = loop {
            let Some(path) = prompt_file(ui, "Proposed pricing TOML (Enter to cancel):", None)?
            else {
                return Ok(());
            };
            let settings = billing_profiles()?;
            let (current, _) = settings.get(&key).ok_or("missing pricing profile")?;
            check_collection_profile(Some(profile), current)?;
            match peak_offer(&settings, &key, &path, &peaks) {
                Ok(report) => break report,
                Err(error) => writeln!(
                    ui.out,
                    "{error}. Check the offer or cancel to choose another statement."
                )?,
            }
        };
        display_peaks(ui, &report)?;
        return guided_export(ui, &report);
    }
    if matches!(choice.as_str(), "3" | "4") {
        let agreement = choice == "4";
        let settings = billing_profiles()?;
        let (selected, _) = settings.get(&key).ok_or("missing pricing profile")?;
        check_collection_profile(Some(profile), selected)?;
        let (policy, config) = native.unzip();
        let (text, members) = Offer::template(&settings, &key, agreement, |_| {
            config.ok_or("missing Figma policy")
        })?;
        if let Some(id) = &profile.agreement {
            let names = members.iter().map(String::as_str).collect::<Vec<_>>();
            writeln!(ui.out, "Invoice {id} includes: {}.", names.join(", "))?;
        }
        if !agreement {
            let gaps = profile.unpriced_policy_tiers();
            if !gaps.is_empty() {
                writeln!(ui.out, "Missing rates not filled in: {}.", gaps.join(", "))?;
            }
        }
        let path = loop {
            let name =
                ui.prompt("New private .offer.toml path outside seatwise.d (Enter to cancel):")?;
            if name.is_empty() {
                return Ok(());
            }
            match check_template_path(Path::new(&name)) {
                Ok(()) => break name,
                Err(error) => writeln!(ui.out, "{error}")?,
            }
        };
        if ui.confirm("Save a private copy of the negotiated terms?", false)? {
            save_template(
                ui,
                &key,
                agreement,
                Path::new(&path),
                Some(TemplateReview {
                    settings: &settings,
                    members,
                    text,
                    policy,
                }),
            )?;
        }
        return Ok(());
    }
    let review = if choice == "5" {
        let Some(from) = prompt_file(ui, "Full proposal audit JSON (Enter to cancel):", None)?
        else {
            return Ok(());
        };
        let Some(decisions) =
            prompt_file(ui, "Complete decision sheet JSON (Enter to cancel):", None)?
        else {
            return Ok(());
        };
        let pin = ui.prompt("Independently confirmed response SHA-256 (Enter to cancel):")?;
        if pin.is_empty() {
            return Ok(());
        }
        let hold_figma = entries.iter().any(|(_, p)| p.config.is_some());
        if hold_figma
            && !ui.confirm(
                "Recheck Figma but hold all Figma assignments unchanged?",
                false,
            )?
        {
            return Ok(());
        }
        Some(OfferDecisions {
            from: Some(from),
            decisions: Some(decisions),
            sheet_sha256: Some(pin),
            hold_figma,
            include_access_loss: false,
        })
    } else {
        None
    };
    let report = loop {
        let Some(path) = prompt_file(ui, "Proposed pricing TOML (Enter to cancel):", None)? else {
            return Ok(());
        };
        let settings = billing_profiles()?;
        let (current, _) = settings.get(&key).ok_or("missing pricing profile")?;
        check_collection_profile(Some(profile), current)?;
        match read_offer(&settings, &key, &path, choice == "1") {
            Ok(offer) => {
                if let Some(review) = &review {
                    let Some(report) =
                        handoff::decisions::compare_offer(ui, &settings, offer, review, true)?
                    else {
                        return Ok(());
                    };
                    break report;
                }
                break forecast(&settings, offer)?;
            }
            Err(error) => writeln!(ui.out, "{error}. Check the offer and try again.")?,
        }
    };
    display_comparison(ui, &report)?;
    guided_export(ui, &report)
}

fn guided_export(ui: &mut Terminal<'_>, report: &impl serde::Serialize) -> Result<()> {
    if let Some(path) = prompt_new_file(
        ui,
        "New private comparison .json file (Enter for screen only):",
        "json",
        &[],
    )? {
        super::export_json(Path::new(&path), report)?;
        writeln!(ui.out, "Private cost comparison saved.")?;
    }
    Ok(())
}

fn peak_offer(settings: &Bindings, key: &str, path: &Path, peaks: &Path) -> Result<PeakComparison> {
    let offer = read_offer(settings, key, path, true)?;
    let statement =
        crate::artifact::open_artifact(peaks, "peak statement CSV", crate::apps::EVIDENCE_MIB)?;
    Ok(offer.compare_peaks(settings, today(), statement)?)
}

pub(in crate::cli) fn compare_peak_terms(
    ui: &mut Terminal<'_>,
    key: &str,
    peaks: &Path,
    terms: &Path,
    json: bool,
    export: Option<&Path>,
) -> Result<()> {
    let settings = billing_profiles()?;
    let report = peak_offer(&settings, key, terms, peaks)?;
    if let Some(path) = export {
        super::export_json(path, &report)?;
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    display_peaks(ui, &report)
}

fn display_peaks(ui: &mut Terminal<'_>, report: &PeakComparison) -> Result<()> {
    writeln!(
        ui.out,
        "{} | Peak-seat overages in {} | periods closed by {} UTC",
        report.profile, report.currency, report.run_date
    )?;
    for (tier, rate) in &report.current.terms.tiers {
        let offer = &report.proposed.terms.tiers[tier];
        writeln!(
            ui.out,
            "{tier} | opening seats: {} vs {} | annual rate per extra seat: {} vs {} (current vs offer)",
            rate.opening,
            offer.opening,
            decimal(rate.annual_cents.into()),
            decimal(offer.annual_cents.into())
        )?;
    }
    for (current, proposed) in report.current.periods.iter().zip(&report.proposed.periods) {
        writeln!(
            ui.out,
            "{} to {} (exclusive) | {} | peak {} | current {} | offer {}",
            current.start,
            current.end_exclusive,
            current.license,
            current.peak,
            decimal(current.charge_cents.into()),
            decimal(proposed.charge_cents.into())
        )?;
    }
    writeln!(
        ui.out,
        "Estimated overage in {} | current {} | offer {} | {}",
        report.currency,
        decimal(report.current.estimated_charge_cents.into()),
        decimal(report.proposed.estimated_charge_cents.into()),
        super::bill_change(-i128::from(report.difference_cents))
    )?;
    writeln!(
        ui.out,
        "Peak charges only. Not a recurring cost, invoice or realized savings."
    )?;
    Ok(())
}

pub(in crate::cli) fn compare_terms(
    ui: &mut Terminal<'_>,
    key: &str,
    path: &Path,
    unchanged: bool,
    review: &OfferDecisions,
    json: bool,
    export: Option<&Path>,
) -> Result<()> {
    let settings = billing_profiles()?;
    let offer = read_offer(&settings, key, path, unchanged)?;
    let report = if review == &OfferDecisions::default() {
        forecast(&settings, offer)?
    } else {
        if unchanged {
            return Err("choose either --unchanged or reviewed decisions".into());
        }
        handoff::decisions::compare_offer(ui, &settings, offer, review, false)?
            .ok_or("decision comparison cancelled")?
    };
    if let Some(path) = export {
        super::export_json(path, &report)?;
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    display_comparison(ui, &report)
}

fn read_offer(settings: &Bindings, key: &str, path: &Path, unchanged: bool) -> Result<Offer> {
    let bytes = super::read_artifact(path, "proposed terms", 1)?;
    let terms = std::str::from_utf8(&bytes).map_err(|_| "expected UTF-8 pricing TOML")?;
    Ok(Offer::parse(settings, key, terms, unchanged)?)
}

fn forecast(settings: &Bindings, mut offer: Offer) -> Result<ContractComparison> {
    let mut coverage = Coverage {
        check_dependencies: true,
        ..Coverage::default()
    };
    let mut members = Vec::new();
    let day = today();
    for (name, (profile, agreement)) in settings {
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
            let (mut evaluated, grants) =
                evaluate_assignments(profile, bytes, date, &mut coverage, &mut digest)?;
            coverage.checks.observe(
                profile.scope(),
                &policy.plan,
                &evaluated.rows,
                grants.as_ref(),
            );
            if offer.bills(name) {
                if offer.unchanged {
                    crate::apps::evidence::retain_proposals(
                        &mut evaluated.rows,
                        &[],
                        policy.max_changes,
                    )?;
                }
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
            let summary = if offer.unchanged {
                crate::report::Summary::for_selection(&audit.people, &audit.config, date, &[])?
            } else {
                audit.report.summary
            };
            members.push(super::figma(&profile.workspace, &summary)?);
            offer.people(&profile.workspace, summary)?;
        }
    }
    coverage.checks.validate().map_err(|(_, message)| message)?;
    Ok(offer.finish(&members)?)
}

fn display_comparison(ui: &mut Terminal<'_>, report: &ContractComparison) -> Result<()> {
    let key = &report.profile;
    let counts = &report.current.totals;
    let (basis, scenario) = if report.decisions.is_some() {
        (ForecastBasis::Accepted, "After accepted decisions only")
    } else if report.unchanged {
        (ForecastBasis::Unchanged, "With current assignments")
    } else {
        (ForecastBasis::Proposals, "After proposals")
    };
    writeln!(
        ui.out,
        "{key} [{}] | {} UTC | invoice profiles: {} | {} audited | {} | {} excluded | {} quarantined",
        report.table,
        report.as_of,
        report.invoice_profiles.join(", "),
        counts.audited,
        basis.counts(counts.changes, counts.reviews, counts.keeps),
        counts.excluded,
        counts.quarantined
    )?;
    if report.activity_gaps {
        writeln!(ui.out, "Incomplete activity coverage.")?;
    }
    if report.peak_charges_excluded {
        writeln!(
            ui.out,
            "Peak charges excluded. Compare matching true-up terms separately with `seatwise contracts true-up --terms FILE`."
        )?;
    }
    if let Some(review) = &report.decisions {
        let c = &review.counts;
        writeln!(
            ui.out,
            "Workspace decisions: {} accepted | {} accepted with access loss | {} declined | {} pending. Not proof of approval.",
            c.accepted, c.accepted_access_loss, c.declined, c.pending
        )?;
        if review.figma_held {
            writeln!(ui.out, "Figma assignments held unchanged.")?;
        }
        writeln!(ui.out, "Decision sheet SHA-256: {}", review.sheet_sha256)?;
    } else if report.unchanged {
        writeln!(
            ui.out,
            "All assignments retained. Unused capacity may still be resized at renewal."
        )?;
    } else {
        writeln!(ui.out, "All proposals, not approved changes.")?;
    }
    writeln!(ui.out, "Savings are relative to each scenario's own bill.")?;
    for (label, forecast) in [("Current", &report.current), ("Proposed", &report.proposed)] {
        writeln!(ui.out, "{label} pricing:")?;
        if let Some(reason) = &forecast.limitation {
            writeln!(ui.out, "No invoice estimate: {reason}")?;
        } else if let Some(cost) = &forecast.cost {
            writeln!(
                ui.out,
                "  {scenario}: {} {} next month | {} {} per year at renewal",
                cost.currency,
                decimal(cost.next_month_cents),
                cost.currency,
                decimal(cost.renewal_annual_cents)
            )?;
            display_costs(ui, &forecast.totals, basis)?;
            display_usage(ui, &cost.currency, forecast.usage.as_ref())?;
            display_top_up(ui, &cost.currency, forecast.prorated_top_up_cents)?;
        }
    }
    if let Some(diff) = &report.difference {
        writeln!(
            ui.out,
            "Proposed terms ({}): {} per month before seat changes | {scenario}: {} next month and {} per year at renewal.",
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
            display_selection_estimate(ui, single, ForecastBasis::Proposals)?;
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
    display_costs(ui, &totals, ForecastBasis::Proposals)?;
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
