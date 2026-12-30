use std::collections::BTreeMap;

use super::{Policy, Profile, Result, Terminal, setup::number};
use crate::apps::contracts::{Contract, Renewal, Tier};
use crate::apps::evidence::{Action, Rule};
use crate::apps::{Application, Support, usage::Adapter, valid_key};
use crate::config::BillingModel;

pub(super) fn configure(
    ui: &mut Terminal<'_>,
    app: &Application,
    profile: &mut Profile,
) -> Result<()> {
    ui.step(&format!("{}\n{}\n{}", app.name, app.activity, app.actions))?;
    let keys = app.capabilities("unknown").plan_keys;
    if !keys.is_empty() {
        writeln!(ui.out, "Known plan keys: {}", keys.join(", "))?;
    }
    let plan = ui.prompt("Subscription key [unknown]:")?;
    let plan = if plan.is_empty() {
        "unknown".to_owned()
    } else {
        plan
    };
    let provisioning = app.provisioning(&plan);
    writeln!(ui.out, "{:?}: {}", provisioning.status, provisioning.note)?;
    super::describe(ui, app, &plan)?;
    let capabilities = app.capabilities(&plan);
    let recommended = capabilities.preset.is_some()
        && ui.confirm(
            "Use this manual policy with the exact suggested license keys and columns?",
            false,
        )?;
    let mut p = if recommended {
        app.recommended_policy()?
    } else {
        Policy::default()
    };
    p.plan = plan;
    let owner =
        ui.prompt("Owner (direct, okta, entra, pingone, idp, middleware, hybrid) [manual]:")?;
    if !owner.is_empty() {
        p.owner = owner.parse()?;
    }
    if recommended {
        writeln!(ui.out, "Required activity dates: {}", p.signals.join(", "))?;
        p.coverage_days = Some(number(
            ui,
            "Verified days covered by all signals",
            None,
            1..=u32::MAX,
        )?);
    } else {
        let signals = ui.prompt(&format!(
            "Last-use date columns, comma separated [{}]:",
            app.signals.join(", ")
        ))?;
        p.signals = if signals.is_empty() {
            app.signals.iter().map(|s| s.to_string()).collect()
        } else {
            signals.split(',').map(|v| v.trim().to_owned()).collect()
        };
    }
    p.days = number(ui, "Inactivity days", Some(90), 30..=730)?;
    p.grace_days = number(ui, "Assignment grace days", Some(30), 0..=365)?;
    if capabilities.activity_api == Support::Conditional {
        let account =
            ui.prompt("Vendor account ID for optional activity reads (Enter for offline only):")?;
        if !account.is_empty() {
            Adapter::for_policy(app.id, &account, &p)?;
            profile.account = Some(account);
        }
    }
    ui.step("Manual recommendations only. Unmapped licenses require review.")?;
    if !recommended {
        rules(ui, &mut p)?;
    }
    if !p.licenses.is_empty() && ui.confirm("Configure contract pricing?", false)? {
        profile.contract = Some(pricing(ui, &p)?);
    }
    let date = ui.prompt("Renewal date YYYY-MM-DD (Enter to skip):")?;
    if !date.is_empty() {
        profile.renewal = Some(Renewal {
            date,
            notice_days: number(ui, "Notice days", None, 0..=730)? as u16,
        });
    }
    source(ui, profile)?;
    profile.policy = Some(p);
    Ok(())
}

pub(super) fn source(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    let csv = ui.prompt("Default inventory CSV path (Enter to choose at audit time):")?;
    if !csv.is_empty() {
        profile.csv = Some(csv.into());
        profile.as_of = Some(ui.prompt("UTC export date YYYY-MM-DD:")?);
    }
    Ok(())
}

fn rules(ui: &mut Terminal<'_>, p: &mut Policy) -> Result<()> {
    loop {
        let key = ui.prompt("License key to configure (Enter to finish):")?;
        if key.is_empty() {
            break;
        }
        if !valid_key(&key) || p.licenses.contains_key(&key) {
            return Err("use distinct lowercase license keys".into());
        }
        let value = ui.prompt("Inactive proposal (keep, downgrade, unassign, remove_addon, remove_access, suspend, deactivate) [keep]:")?;
        let inactive = if value.is_empty() {
            Action::Keep
        } else {
            serde_json::from_value(serde_json::Value::String(value))
                .map_err(|_| "unknown proposal")?
        };
        let mut rule = Rule {
            inactive,
            target: None,
            premium_activity: None,
        };
        if inactive == Action::Downgrade {
            rule.target = Some(ui.prompt("Destination key (configure it separately with keep):")?);
            let premium = ui.prompt("Last premium use date column (Enter to skip):")?;
            if !premium.is_empty() {
                rule.premium_activity = Some(premium);
            }
        }
        p.licenses.insert(key, rule);
    }
    Ok(())
}

fn pricing(ui: &mut Terminal<'_>, policy: &Policy) -> Result<Contract> {
    let currency = ui
        .prompt("Three-letter currency code:")?
        .to_ascii_uppercase();
    let model = match ui
        .prompt("Billing model (prepaid or per_assignment):")?
        .as_str()
    {
        "prepaid" => BillingModel::Prepaid,
        "per_assignment" => BillingModel::PerAssignment,
        _ => return Err("unknown billing model".into()),
    };
    let discount_bps = number(ui, "Discount in basis points", Some(0), 0..=10000)? as u16;
    let fixed_monthly_cents = number(ui, "Fixed monthly fee in hundredths", Some(0), 0..=u32::MAX)?;
    let mut tiers = BTreeMap::new();
    for key in policy.licenses.keys() {
        ui.step(&format!("Terms / {key}"))?;
        let monthly_cents = number(ui, "Monthly unit price in hundredths", None, 0..=u32::MAX)?;
        let purchased = if model == BillingModel::Prepaid {
            Some(number(ui, "Purchased", None, 0..=u32::MAX)?)
        } else {
            None
        };
        let minimum = number(
            ui,
            "Minimum commitment",
            Some(0),
            0..=purchased.unwrap_or(u32::MAX),
        )?;
        let maximum = if ui.confirm("Is there an allocation cap?", false)? {
            Some(number(
                ui,
                "Maximum seats",
                None,
                purchased.unwrap_or(minimum)..=u32::MAX,
            )?)
        } else {
            None
        };
        tiers.insert(
            key.clone(),
            Tier {
                monthly_cents,
                bands: vec![],
                planned_additions: 0,
                purchased,
                minimum,
                maximum,
                access_loss_releases_license: false,
            },
        );
    }
    Ok(Contract {
        currency,
        model,
        discount_bps,
        fixed_monthly_cents,
        minimum_monthly_cents: 0,
        proration: None,
        tiers,
    })
}
