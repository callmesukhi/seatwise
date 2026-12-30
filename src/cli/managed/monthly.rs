//! Interactive monthly review. Only a managed client can reach batch approval.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;

use super::{Action, Preview, Provider, Result, Review, Terminal, approve, check_snapshot, plan};
use crate::Config;
use crate::cli::{
    Owner, activity, entra, export_source, figma, okta, parse_date, provider, review::Live,
};
use crate::config::ProviderKind;
use crate::figma::Direct;
use crate::people::{fresh_export, today};

/// Interactive review of one fresh export and, optionally, one seat owner.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Monthly {
    /// Figma People CSV. Prompted for if omitted.
    pub csv: Option<PathBuf>,
    /// UTC export date, today or yesterday. Prompted for if omitted.
    #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
    pub as_of: Option<Date>,
    /// Pick up the newest fresh people-YYYY-MM-DD.csv in a trusted directory instead.
    #[arg(long, value_name = "DIR", conflicts_with_all = ["csv", "as_of"])]
    pub inbox: Option<PathBuf>,
    /// Reconcile one owner. Figma reads may bind SCIM accounts. Choose figma, okta,
    /// entra, or compare only: google, onelogin, jumpcloud, pingone, keycloak, custom.
    #[arg(long, value_name = "OWNER")]
    pub live: Option<Owner>,
    /// Private SDK export. Required only for --live custom.
    #[arg(long, requires = "live", value_name = "JSON")]
    pub inventory: Option<PathBuf>,
    /// Enable interactive selection for figma, okta or entra. Requires a NEW private
    /// JSON snapshot path. No changes without exact confirmation.
    #[arg(long, requires = "live", value_name = "JSON")]
    pub snapshot: Option<PathBuf>,
    /// Require an exact match with a saved provider preview before review.
    #[arg(long, requires = "snapshot", value_name = "JSON")]
    pub plan: Option<PathBuf>,
}

pub(in crate::cli) fn run(ui: &mut Terminal<'_>, config: &Config, options: &Monthly) -> Result<()> {
    if ui.input.is_none() {
        return Err("monthly requires an interactive terminal; use audit for scripts".into());
    }
    if options.inventory.is_some() != (options.live == Some(Owner::Directory(ProviderKind::Custom)))
    {
        return Err(
            "--inventory is required for --live custom and not used for other owners".into(),
        );
    }
    let action = if let Some(snapshot) = &options.snapshot {
        if !matches!(
            options.live,
            Some(Owner::Figma | Owner::Okta | Owner::Entra)
        ) {
            return Err("only figma, okta and entra support approved changes".into());
        }
        check_snapshot(snapshot)?;
        Action::Apply {
            snapshot,
            plan: options.plan.as_deref(),
        }
    } else {
        Action::Preview {
            show_changes: false,
            save_plan: None,
        }
    };

    ui.step("Seatwise / Monthly review\n\n[1/6] Import Figma People and check freshness")?;
    let (path, date) = export_source(
        ui,
        options.csv.as_deref(),
        options.as_of,
        options.inbox.as_deref(),
    )?;
    if !fresh_export(date, today()) {
        return Err("monthly requires an export from today or yesterday (UTC); use audit for historical data".into());
    }
    activity::check_date(config, date)?;
    let (people, plan) = plan::prepare(action, config, &path, date)?;
    let review = Review {
        people: &people,
        config,
        date,
    };
    writeln!(
        ui.out,
        "  {} imported, {} quarantined  |  Declared export date {date} UTC is fresh",
        people.rows().len(),
        people.quarantined().len()
    )?;

    ui.step("\n[2/6] Reconcile identities")?;
    if config.directory.evidence().next().is_some() {
        let bound = people
            .rows()
            .iter()
            .filter(|person| config.directory.verified_id(&person.email, date).is_some())
            .count();
        writeln!(
            ui.out,
            "  {bound} with verified export-day directory IDs, {} without",
            people.rows().len() - bound
        )?;
    }
    let Some(owner) = options.live else {
        writeln!(
            ui.out,
            "  Offline. Live identities and seat ownership not checked."
        )?;
        review.menu(ui, true, None)?;
        return finish(ui);
    };
    if options.snapshot.is_some() {
        crate::figma::check_apply(config, date, today())?;
    }
    if !ui.confirm(
        &format!(
            "Read live {} assignments? Figma GET Users can bind SCIM accounts.",
            owner.key()
        ),
        false,
    )? {
        writeln!(ui.out, "Cancelled. No live requests or seat changes.")?;
        return Ok(());
    }
    let snapshot = options.snapshot.as_deref();
    match owner {
        Owner::Figma => {
            let direct = Direct::new(config)?;
            if snapshot.is_some() {
                direct.check_apply(date, today())?;
            }
            managed(ui, &review, figma::connect(direct)?, plan, snapshot)
        }
        Owner::Okta => {
            let client = okta::connect(crate::okta::Policy::new(config)?)?;
            managed(ui, &review, client, plan, snapshot)
        }
        Owner::Entra => {
            let client = entra::connect(crate::entra::Policy::new(config)?)?;
            managed(ui, &review, client, plan, snapshot)
        }
        Owner::Directory(kind) => {
            let checks =
                provider::reconcile(config, kind, &people, date, options.inventory.as_deref())?;
            let live = checks.review(ui)?;
            review.menu(ui, true, Some(&live))?;
            finish(ui)
        }
    }
}

fn finish(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step("\n[6/6] Apply and verify")?;
    writeln!(ui.out, "  No seats changed.")?;
    Ok(())
}

fn managed<P: Provider>(
    ui: &mut Terminal<'_>,
    review: &Review<'_>,
    client: P,
    plan: Option<plan::Plan<'_>>,
    snapshot: Option<&Path>,
) -> Result<()> {
    let (mut preview, count) = client.reconcile(review.people, review.date)?;
    if let Some(plan) = plan {
        plan.check_or_save(&client, &preview)?;
        writeln!(
            ui.out,
            "  Review plan matches the current inputs and live proposals."
        )?;
    }
    super::roster(ui, P::NAME, review.people, &preview, count)?;
    super::skipped(ui, &preview)?;
    if let Err(reason) = client.check_apply(review.date) {
        if snapshot.is_some() {
            return Err(reason.into());
        }
        writeln!(ui.out, "  Apply disabled: {reason}.")?;
    } else if snapshot.is_none() {
        writeln!(
            ui.out,
            "  Preview only. A new --snapshot path is required to enable selection."
        )?;
    }
    if !narrow(ui, review, &mut preview, snapshot.is_some())? {
        return finish(ui);
    }
    ui.step("\n[6/6] Select, approve and verify")?;
    approve(
        ui,
        review,
        &client,
        &preview,
        snapshot.ok_or("missing snapshot path")?,
    )
}

fn narrow<T>(
    ui: &mut Terminal<'_>,
    review: &Review<'_>,
    preview: &mut Preview<T>,
    approval_enabled: bool,
) -> Result<bool> {
    let live = Live {
        notes: preview
            .unmatched
            .iter()
            .map(|(n, reason)| (*n, reason.to_string()))
            .chain(
                preview
                    .blocked
                    .iter()
                    .map(|(n, _, reason)| (*n, reason.to_string())),
            )
            .collect(),
        eligible: Some(preview.eligible.iter().map(|c| c.record).collect()),
        approval_enabled,
    };
    let Some(records) = review.menu(ui, true, Some(&live))? else {
        return Ok(false);
    };
    // Filter the provider's original, typed candidates. A menu entry can never create one.
    preview.eligible.retain(|c| records.contains(&c.record));
    Ok(true)
}
