use std::collections::BTreeMap;

use super::{Policy, Profile, Result, Terminal, setup::number};
use crate::apps::contracts::{Band, Basis, Contract, Meter, Proration, Renewal, Tier};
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
    if ui.confirm(
        "Configure evidence coverage, grant checks or a handoff limit?",
        false,
    )? {
        if !recommended && ui.confirm("Is the continuous evidence window known?", false)? {
            p.coverage_days = Some(number(
                ui,
                "Verified days covered by all signals",
                None,
                1..=u32::MAX,
            )?);
        }
        let grants = ui.prompt("Complete assignment or dependency CSV (Enter to skip):")?;
        if !grants.is_empty() {
            let members = ui.prompt("Membership CSV (Enter for already joined dependencies):")?;
            profile.grants = Some(if members.is_empty() {
                super::GrantSource::Flat(grants.into())
            } else {
                super::GrantSource::Directory {
                    assignments: grants.into(),
                    memberships: members.into(),
                }
            });
        }
        p.max_changes = number(ui, "Maximum records per worklist", Some(25), 1..=500)? as usize;
    }
    if capabilities.activity_api == Support::Conditional {
        let account =
            ui.prompt("Vendor account ID for optional activity reads (Enter for offline only):")?;
        if !account.is_empty() {
            if app.collection == crate::apps::Collection::CopilotReport && p.signals == app.signals
            {
                writeln!(
                    ui.out,
                    "Live reports also require an independent Copilot usage date in last_active."
                )?;
                p.signals.push("last_active".into());
            }
            Adapter::for_policy(app.id, &account, &p)?;
            profile.account = Some(account);
        }
    }
    ui.step("Manual recommendations only. Unmapped licenses require review.")?;
    if !recommended {
        rules(
            ui,
            &mut p,
            matches!(app.id, "github-copilot" | "microsoft-365-copilot"),
        )?;
    }
    if !p.licenses.is_empty() && ui.confirm("Configure contract pricing?", false)? {
        let mut contract = pricing(ui, &p)?;
        if ui.confirm("Include monthly active-user or consumption charges?", false)? {
            let path = ui.prompt("Usage CSV for the month before the inventory:")?;
            if path.is_empty() {
                return Err("a usage CSV is required for metered charges".into());
            }
            profile.usage = Some(path.into());
            meters(ui, &mut contract)?;
        }
        profile.contract = Some(contract);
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

fn rules(ui: &mut Terminal<'_>, p: &mut Policy, addon_only: bool) -> Result<()> {
    loop {
        let key = ui.prompt("License key to configure (Enter to finish):")?;
        if key.is_empty() {
            break;
        }
        if !valid_key(&key) || p.licenses.contains_key(&key) {
            return Err("use distinct lowercase license keys".into());
        }
        let value = if addon_only {
            ui.prompt("Inactive add-on proposal (keep or remove_addon) [keep]:")?
        } else {
            ui.prompt("Inactive proposal (keep, downgrade, unassign, remove_addon, remove_access, suspend, deactivate) [keep]:")?
        };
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
    let mut contract = Contract {
        currency,
        model,
        discount_bps,
        fixed_monthly_cents,
        minimum_monthly_cents: 0,
        proration: None,
        tiers,
        meters: BTreeMap::new(),
    };
    if ui.confirm(
        "Configure spend floor, proration, volume bands or forecast growth?",
        false,
    )? {
        advanced(ui, &mut contract)?;
    }
    contract.validate()?;
    Ok(contract)
}

fn meters(ui: &mut Terminal<'_>, contract: &mut Contract) -> Result<()> {
    loop {
        let key = ui.prompt("Meter key (e.g. credits):")?;
        if !valid_key(&key) || contract.meters.contains_key(&key) {
            return Err("use distinct lowercase meter keys".into());
        }
        let basis = match ui.prompt("Unit (active_users or consumption):")?.as_str() {
            "active_users" => Basis::ActiveUsers,
            "consumption" => Basis::Consumption,
            _ => return Err("unknown meter basis".into()),
        };
        let meter = Meter {
            basis,
            included: number(ui, "Included monthly units", Some(0), 0..=u32::MAX)?.into(),
            block_size: number(ui, "Units per started block", Some(1), 1..=u32::MAX)?,
            block_cents: number(ui, "Net price per block in hundredths", None, 0..=u32::MAX)?,
        };
        contract.meters.insert(key, meter);
        if !ui.confirm("Configure another meter?", false)? {
            return Ok(());
        }
    }
}

fn advanced(ui: &mut Terminal<'_>, contract: &mut Contract) -> Result<()> {
    contract.minimum_monthly_cents = number(
        ui,
        "Minimum monthly seat charge after discount in hundredths",
        Some(0),
        0..=u32::MAX,
    )?;
    if contract.model == BillingModel::Prepaid
        && ui.confirm("Prorate this cycle's top-ups?", false)?
    {
        let period_days = number(ui, "Days in the billing cycle", None, 1..=31)?;
        contract.proration = Some(Proration {
            period_days,
            remaining_days: number(ui, "Billable days remaining", None, 0..=period_days)?,
        });
    }
    for (key, tier) in &mut contract.tiers {
        ui.step(&format!("Forecast and marginal rates / {key}"))?;
        tier.planned_additions = number(
            ui,
            "Planned additional seats",
            Some(0),
            0..=tier.maximum.unwrap_or(u32::MAX),
        )?;
        let mut start = 0;
        let mut price = tier.monthly_cents;
        while price > 0
            && start < u32::MAX
            && ui.confirm("Add a lower rate for additional units?", false)?
        {
            start = number(
                ui,
                "Apply after this many units",
                None,
                start + 1..=u32::MAX,
            )?;
            price = number(
                ui,
                "New rate in hundredths per additional unit",
                None,
                0..=price - 1,
            )?;
            tier.bands.push(Band {
                after: start,
                monthly_cents: price,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_pricing_saves_marginal_bands_and_checks_cycle_bounds() {
        let p: Policy = toml::from_str("licenses.pro.inactive = 'unassign'").unwrap();
        let mut answers = &b"usd\nprepaid\n500\n200\n900\n15\n5\ny\n20\ny\n3000\ny\n30\n31\n10\n2\ny\n10\n800\ny\n20\n700\nn\n"[..];
        let mut screen = Vec::new();
        let contract = pricing(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut screen,
                color: false,
            },
            &p,
        )
        .unwrap();
        let restored: Contract = toml::from_str(&toml::to_string(&contract).unwrap()).unwrap();
        restored.validate().unwrap();
        let tier = &restored.tiers["pro"];
        assert_eq!(tier.planned_additions, 2);
        assert_eq!(tier.bands[1].monthly_cents, 700);
        assert_eq!(restored.minimum_monthly_cents, 3000);
        assert_eq!(restored.proration.unwrap().remaining_days, 10);
    }
}
