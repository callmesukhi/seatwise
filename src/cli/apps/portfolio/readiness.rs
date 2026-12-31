//! Rehearse scheduled inputs without writing a report or exposing raw diagnostics.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use jiff::civil::Date;
use serde::Serialize;
use serde_json::json;

use super::{Coverage, Inventory, ReportDetails, Result, Terminal, collect, consolidate, load};
use crate::apps::portfolio::ROOT;
use crate::cli::apps::profile_keys;
use crate::people::{InventoryWindow, today};

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    Checked,
    Attention,
    InputOnly,
    InvalidProfile,
    MissingSource,
    InboxUnavailable,
    InvalidDate,
    Unreadable,
    InvalidEvidence,
}

impl Status {
    fn message(&self, key: &str) -> String {
        match self {
            Self::Checked => "Inputs checked.",
            Self::Attention => "Inputs checked. Review findings or a renewal notice.",
            Self::InputOnly => "Fresh file found. Fix the blockers before checking its contents.",
            Self::InvalidProfile => return format!("Check the profile TOML with `seatwise app check {key}`."),
            Self::MissingSource => return format!("Save a dated CSV or inbox with `seatwise app edit {key}`."),
            Self::InboxUnavailable => return format!(
                "Check inbox access and filenames. Deliver a fresh export with `seatwise app deliver {key} --csv FILE --as-of YYYY-MM-DD`."
            ),
            Self::InvalidDate => {
                "Supply an export from today or yesterday UTC that matches any required date."
            }
            Self::Unreadable => "Check the saved inventory file and read permissions.",
            Self::InvalidEvidence => {
                "Check the inventory, policy, dependencies and overlapping subscriptions with `seatwise audit --all`."
            }
        }
        .to_owned()
    }
}

pub(in crate::cli::apps) fn check_all(
    ui: &mut Terminal<'_>,
    json: bool,
    expected: Option<Date>,
    expect_scope: Option<&Path>,
) -> Result<ExitCode> {
    let date = today();
    let keys = profile_keys(Path::new(ROOT))?;
    if keys.is_empty() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let mut coverage = Coverage::default();
    let mut checks = BTreeMap::new();
    let mut profiles = Vec::new();
    for key in keys {
        match load(&key) {
            Ok(profile) => profiles.push((key, profile)),
            Err(_) => {
                checks.insert(key, Status::InvalidProfile);
            }
        }
    }
    let scope = expect_scope
        .filter(|_| checks.is_empty())
        .map(|path| super::compare_scope(path, date, &profiles))
        .transpose()?;
    let changed = scope.as_ref().is_some_and(|s| !s.matches());
    // Ownership checks read all configured grant sources. Never evaluate
    // against a partial set of profile declarations or a failed join's indexes.
    let mut can_evaluate = checks.is_empty() && !changed;
    let mut summaries = Vec::new();
    for (key, profile) in profiles {
        let inventory = match Inventory::read(&profile, date, InventoryWindow::Fresh { expected }) {
            Ok(input) => input,
            Err((status, _)) => {
                checks.insert(key, status);
                continue;
            }
        };
        if !can_evaluate {
            checks.insert(key, Status::InputOnly);
            continue;
        }
        let Ok(entry) = collect(
            (&key, &profile),
            &mut coverage,
            &inventory,
            None,
            ReportDetails::Summary,
        ) else {
            can_evaluate = false;
            checks.insert(key, Status::InvalidEvidence);
            continue;
        };
        let status = if entry.needs_attention(date)? {
            Status::Attention
        } else {
            Status::Checked
        };
        checks.insert(key, status);
        summaries.push(entry.summary);
    }

    let (blocked_at, scheduled_attention) = if changed {
        (Some("scope"), None)
    } else if summaries.len() != checks.len() {
        (Some("inputs"), None)
    } else {
        match consolidate(summaries.iter()) {
            Ok((_, total)) => {
                let attention = checks.values().any(|s| matches!(s, Status::Attention))
                    || total.agreements.values().any(|a| a.billing.is_none());
                (None, Some(attention))
            }
            Err(_) => (Some("totals"), None),
        }
    };
    let ready = blocked_at.is_none();
    if json {
        let mut report = json!({
            "kind":"portfolio_check", "version":1, "run_date":date.to_string(),
            "ready":ready, "blocked_at":blocked_at, "scheduled_attention":scheduled_attention,
            "profiles":checks,
        });
        if expect_scope.is_some() {
            report["version"] = json!(2);
            report["scope"] = json!(scope);
        }
        writeln!(ui.out, "{report}")?;
    } else {
        writeln!(ui.out, "Scheduled audit inputs | {date} UTC")?;
        if let Some(scope) = scope {
            writeln!(
                ui.out,
                "Subscriptions: {} missing, {} unexpected.",
                scope.missing, scope.unexpected
            )?;
        }
        for (key, status) in checks {
            writeln!(ui.out, "{key} | {}", status.message(&key))?;
        }
        let outcome = match scheduled_attention {
            Some(true) => "Ready to audit. Expect findings, a due notice or withheld pricing.",
            Some(false) => "Ready to audit.",
            None if changed => {
                "Blocked. Compare configured applications and workspaces with the trusted summary."
            }
            None if blocked_at == Some("totals") => {
                "Blocked. Check combined totals and shared agreements."
            }
            None => "Blocked. Correct the inputs and check all profiles again.",
        };
        writeln!(ui.out, "{outcome} No report written or access changed.")?;
    }
    Ok(if ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}
