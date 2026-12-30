use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Config, Result, Seat, Terminal, list, number, required};
use crate::ManagementMode;
use crate::cli::{Owner, ProviderCommand, credential::Credential, entra, figma, okta, provider};
use crate::config::ProviderKind;
use crate::figma::{Direct, Reader};

pub(super) fn configure(ui: &mut Terminal<'_>, policy: &mut Value) -> Result<Vec<Owner>> {
    ui.step("\n[1/5] Organization and seat management")?;
    writeln!(
        ui.out,
        "  1  Audit only (offline)\n  2  Figma Direct\n  3  Identity provider\n  4  Hybrid (one owner per Figma ID)"
    )?;
    let mode = match number(ui, "Management", Some(1), 1..=4)? {
        1 => {
            ui.step("\n[2/5] No seat groups needed for an offline audit")?;
            return Ok(Vec::new());
        }
        2 => ManagementMode::FigmaDirect,
        3 => ManagementMode::IdentityProvider,
        _ => ManagementMode::Hybrid,
    };
    if !ui.confirm(
        "Confirm commercial Figma Enterprise with SCIM seat management?",
        false,
    )? {
        return Err(
            "live setup requires commercial Enterprise; use `init --defaults` for offline audits"
                .into(),
        );
    }
    let tenant = required(ui, "Figma SAML tenant ID:")?;
    policy["mode"] = mode.as_str().into();
    policy["figma_plan"] = "enterprise".into();
    let owners = match mode {
        ManagementMode::FigmaDirect => vec![Owner::Figma],
        _ => select(ui, mode == ManagementMode::Hybrid)?,
    };
    ui.step("\n[2/5] Map existing assignments by immutable ID, not group name")?;
    for &owner in &owners {
        let key = owner.key();
        ui.step(&format!("  {key}"))?;
        match owner {
            Owner::Figma => {
                let ids = list(ui, "Figma user IDs managed only by Direct")?;
                policy[key] = json!({"tenant_id":tenant, "allowed_user_ids":ids});
                continue;
            }
            Owner::Okta => {
                let domain = required(ui, "Okta org hostname:")?;
                let app = required(ui, "Figma application instance ID:")?;
                let auth = if ui.confirm("Use an SSWS API token instead of scoped OAuth?", false)? {
                    "ssws"
                } else {
                    "oauth"
                };
                policy[key] =
                    json!({"domain":domain, "app_id":app, "auth":auth, "figma_tenant_id":tenant});
            }
            Owner::Entra => {
                let directory = required(ui, "Entra directory ID:")?;
                let app = required(ui, "Figma enterprise app object ID (not client ID):")?;
                policy[key] = json!({"tenant_id":directory, "service_principal_id":app, "figma_tenant_id":tenant});
            }
            Owner::Directory(kind) => {
                let label = match kind {
                    ProviderKind::Google => "Google Workspace customer ID:",
                    ProviderKind::OneLogin => "OneLogin subdomain:",
                    ProviderKind::JumpCloud => "JumpCloud organization ID:",
                    ProviderKind::PingOne => "PingOne environment UUID:",
                    ProviderKind::Keycloak => "Keycloak realm:",
                    ProviderKind::Custom => "Private SDK inventory directory ID:",
                };
                let directory = required(ui, label)?;
                let mut settings = json!({"directory_id":directory, "figma_tenant_id":tenant});
                if kind == ProviderKind::Keycloak {
                    settings["host"] = required(ui, "Trusted Keycloak HTTPS hostname:")?.into();
                } else if matches!(kind, ProviderKind::JumpCloud | ProviderKind::PingOne) {
                    let host = ui.prompt("Regional API hostname (Enter for US):")?;
                    if !host.is_empty() {
                        settings["host"] = host.into();
                    }
                }
                settings["groups"] = groups(ui)?;
                policy["providers"][key] = settings;
            }
        }
        if matches!(owner, Owner::Okta | Owner::Entra) {
            if ui.confirm(
                "Enter the four assignment group IDs now? (Otherwise discover in step 5 or later)",
                false,
            )? {
                policy[key]["groups"] = groups(ui)?;
            } else {
                writeln!(
                    ui.out,
                    "  No changes possible until you confirm the group mapping."
                )?;
            }
        }
        if mode == ManagementMode::Hybrid {
            policy["ownership"][key] =
                json!(list(ui, "Figma user IDs owned only by this directory")?);
        }
    }
    Ok(owners)
}

fn select(ui: &mut Terminal<'_>, hybrid: bool) -> Result<Vec<Owner>> {
    writeln!(
        ui.out,
        "  Managed: okta (Okta), entra (Microsoft Entra ID)\n  Compare only: google (Workspace), onelogin, jumpcloud, pingone, keycloak, custom"
    )?;
    loop {
        let prompt = if hybrid {
            "Two or more owners, comma-separated (include figma for Direct):"
        } else {
            "Identity provider:"
        };
        let answer = ui.prompt(prompt)?.to_ascii_lowercase();
        let owners = answer
            .split(',')
            .map(|v| v.trim().parse::<Owner>())
            .collect::<std::result::Result<Vec<_>, _>>();
        if let Ok(values) = owners {
            if (hybrid
                && values.len() >= 2
                && values.iter().collect::<BTreeSet<_>>().len() == values.len())
                || (!hybrid && values.len() == 1 && values[0] != Owner::Figma)
            {
                return Ok(values);
            }
        }
        writeln!(ui.out, "  Use distinct provider keys from the list.")?;
    }
}

fn groups(ui: &mut Terminal<'_>) -> Result<Value> {
    let mut ids = json!({});
    for seat in Seat::ALL.into_iter().rev() {
        let id = required(ui, &format!("{seat} group or role ID:"))?;
        ids[seat.as_str().to_ascii_lowercase()] = id.into();
    }
    Ok(ids)
}

fn access(ui: &mut Terminal<'_>, slot: &Credential, save: bool) -> Result<()> {
    if save && !slot.prompt_save(ui)? {
        return Err("connection setup cancelled; no policy written".into());
    }
    Ok(())
}

pub(super) fn check(
    ui: &mut Terminal<'_>,
    owner: Owner,
    config: &Config,
    policy: &mut Value,
) -> Result<()> {
    let key = owner.key();
    writeln!(
        ui.out,
        "  Optional {key} live reads. Figma GET Users may bind accounts to SCIM.\n  Saved credentials remain in the OS store even if you cancel setup."
    )?;
    let save = match number(
        ui,
        "1 stay offline, 2 check saved tokens, 3 save/replace tokens and check",
        Some(1),
        1..=3,
    )? {
        1 => return Ok(()),
        2 => false,
        _ => true,
    };
    let (tenant, figma, discovered) = match owner {
        Owner::Figma => {
            let direct = Direct::new(config)?;
            (direct.settings.tenant_id(), figma::credential(direct), None)
        }
        Owner::Okta => {
            let settings = crate::okta::Policy::new(config)?.settings;
            access(ui, &okta::credential(settings, false), save)?;
            let groups = okta::discover(ui, settings)?;
            (
                settings.figma_tenant_id(),
                okta::credential(settings, true),
                Some(groups),
            )
        }
        Owner::Entra => {
            let settings = crate::entra::Policy::new(config)?.settings;
            access(ui, &entra::credential(settings, false), save)?;
            let groups = entra::discover(ui, settings)?;
            (
                settings.figma_tenant_id(),
                entra::credential(settings, true),
                Some(groups),
            )
        }
        Owner::Directory(kind) => {
            let settings = config
                .providers()
                .get(&kind)
                .ok_or("missing directory settings")?;
            let inventory = if kind == ProviderKind::Custom {
                Some(PathBuf::from(required(ui, "Private SDK inventory path:")?))
            } else {
                access(ui, &provider::credential(kind, settings, false)?, save)?;
                None
            };
            provider::run(ui, config, kind, &ProviderCommand::Groups { inventory })?;
            (
                settings.figma_tenant_id(),
                provider::credential(kind, settings, true)?,
                None,
            )
        }
    };
    if let Some(ids) = discovered {
        if policy[key].get("groups").is_none()
            && ui.confirm("Store these four reviewed group IDs in the policy?", false)?
        {
            policy[key]["groups"] = ids;
        }
    }
    access(ui, &figma, save)?;
    let inventory = Reader::new(tenant, &figma.read()?)?.inventory()?;
    writeln!(
        ui.out,
        "  {key} read access confirmed. {} Figma SCIM accounts read. No seats changed.",
        inventory.len()
    )?;
    Ok(())
}
