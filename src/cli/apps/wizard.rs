use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{
    FlatSource, GrantSource, Policy, Profile, Result, Terminal, setup::number, write_private_file,
};
use crate::apps::contracts::{
    Band, Basis, Commitment, Contract, Frequency, Meter, PeakRate, Proration, Renewal, Tier, TrueUp,
};
use crate::apps::evidence::{Action, Owner, Rule};
use crate::apps::grants::DirectoryCheck;
use crate::apps::{Application, Collection, Support, usage::Adapter, valid_key};
use crate::artifact::read_settings;
use crate::config::BillingModel;

pub(super) mod figma;
mod mapping;

pub(super) fn choose_plan(
    ui: &mut Terminal<'_>,
    app: &Application,
    current: &str,
) -> Result<Option<String>> {
    let keys = app.plan_keys();
    let listed = |value: &str| {
        if value == "0" || value == "unknown" {
            return Some("unknown");
        }
        value
            .parse::<usize>()
            .ok()
            .and_then(|n| keys.get(n.checked_sub(1)?))
            .or_else(|| keys.iter().find(|key| **key == value))
            .copied()
    };
    if !keys.is_empty() {
        ui.step(match app.collection {
            Collection::Capacity => "Which unit does your contract count?",
            Collection::People => {
                "Which Figma plan do you have? Only commercial Enterprise supports live setup."
            }
            _ => "Which subscription do you have?",
        })?;
        for (i, key) in keys.iter().enumerate() {
            let c = app.capabilities(key);
            write!(
                ui.out,
                " {:>2}  {key} | {}",
                i + 1,
                super::rule_label(app, &c)
            )?;
            if let Some(meter) = c.capacity {
                write!(ui.out, " | {}", super::capacity::requirements(meter))?;
            } else if app.collection == Collection::People {
                if c.inventory == Support::Supported {
                    write!(ui.out, " | People CSV")?;
                }
                if c.activity_api == Support::Conditional {
                    write!(ui.out, " | optional Activity Logs")?;
                }
            } else {
                if let Some(format) = c.native_format {
                    write!(ui.out, " | import {}", format.key())?;
                } else {
                    write!(ui.out, " | mapped CSV")?;
                }
                if let Some(signal) = c.api_signal {
                    write!(ui.out, " | optional API: {signal}")?;
                }
            }
            writeln!(ui.out)?;
        }
        writeln!(ui.out, "  0  Not sure (unknown)")?;
        writeln!(
            ui.out,
            "? compares all plans. ?NUMBER or ?KEY shows details without selecting. - cancels."
        )?;
    } else {
        writeln!(
            ui.out,
            "No listed editions. Enter ? for details, 0 if unsure or - to cancel."
        )?;
    }
    let plan = loop {
        let label = if keys.is_empty() {
            "Subscription key"
        } else {
            "Number or subscription key"
        };
        let plan = ui
            .prompt(&format!("{label} [{current}]:"))?
            .to_ascii_lowercase();
        if plan == "-" {
            return Ok(None);
        } else if plan == "?" && !keys.is_empty() {
            super::compare_plans(ui, app)?;
        } else if let Some(query) = plan.strip_prefix('?') {
            if let Some(row) = listed(if query.is_empty() { "0" } else { query.trim() })
                .and_then(|key| app.plan(key))
            {
                super::inspect_plan(ui, app, row)?;
            } else {
                writeln!(ui.out, "Inspect a listed number or key, or ?0 for unknown.")?;
            }
        } else if plan.is_empty() {
            break current.to_owned();
        } else if let Some(key) = listed(&plan) {
            break key.to_owned();
        } else if matches!(app.collection, Collection::People | Collection::Capacity) {
            writeln!(ui.out, "Choose a listed number or key, or 0 if unsure.")?;
        } else if valid_key(&plan) {
            break plan;
        } else {
            writeln!(
                ui.out,
                "Choose a listed number or enter a valid subscription key."
            )?;
        }
    };
    if !keys.contains(&plan.as_str()) && app.collection != Collection::Capacity {
        writeln!(
            ui.out,
            "Plan: {plan}. No matching edition; verify plan-specific capabilities independently."
        )?;
    } else {
        writeln!(ui.out, "Plan: {plan}")?;
    }
    if app.collection != Collection::Capacity {
        let provisioning = app.provisioning(&plan);
        writeln!(
            ui.out,
            "Vendor provisioning ({:?}): {}",
            provisioning.status, provisioning.note
        )?;
    }
    super::describe(ui, app, &app.capabilities(&plan))?;
    Ok(Some(plan))
}

pub(super) fn configure(
    ui: &mut Terminal<'_>,
    app: &Application,
    profile: &mut Profile,
) -> Result<bool> {
    ui.step(&format!("{}\n{}\n{}", app.name, app.activity, app.actions))?;
    let Some(plan) = choose_plan(ui, app, "unknown")? else {
        return Ok(false);
    };
    let capabilities = app.capabilities(&plan);
    let recommended = capabilities.preset.is_some()
        && ui.confirm(
            "Use this manual policy with the exact suggested license keys and columns?",
            false,
        )?;
    let zoom = app.collection == crate::apps::Collection::ZoomHosts;
    if crate::apps::zoom_workplace(app.id, &plan) {
        ui.step("Count every paid Workplace user. Confirm Meetings Basic permission, dependent add-ons, future meetings and cloud recordings separately. Unassigned is not Basic.")?;
    }
    let host_periods = zoom
        && recommended
        && capabilities.activity_api == Support::Conditional
        && ui.confirm(
            "Use Zoom host reports (24-day intervals) instead of exact hosting dates? Requires a numeric account number, 30-96 hosting days and at most 120 days of coverage.",
            false,
        )?;
    let mut p = if host_periods {
        app.host_period_policy(&plan)?
    } else if recommended {
        app.recommended_policy_for(&plan)?
    } else {
        Policy {
            plan,
            ..Policy::default()
        }
    };
    p.owner = choose_owner(ui, p.owner)?;
    let mut inventory = None;
    if recommended {
        writeln!(
            ui.out,
            "Required activity dates: {}",
            crate::apps::collector::activity_columns(&p).join(", ")
        )?;
        if zoom {
            writeln!(
                ui.out,
                "Supply last_paid_feature independently for every licensed user."
            )?;
        }
        p.coverage_days = Some(number(
            ui,
            "Verified days covered by all signals",
            None,
            1..=u32::MAX,
        )?);
    } else if let Some(columns) = capabilities.fixed_signals {
        p.signals = columns.iter().map(|s| s.to_string()).collect();
        writeln!(ui.out, "Required activity dates: {}", columns.join(", "))?;
    } else {
        let can_pick = app.id == "custom";
        if can_pick {
            writeln!(
                ui.out,
                "Type :csv to choose columns by number from a complete assignment CSV and preview the audit before saving."
            )?;
        }
        let signals = ui.prompt(&format!(
            "Last-use date columns, comma separated [{}]:",
            app.signals.join(", ")
        ))?;
        if can_pick && signals == ":csv" {
            inventory = mapping::choose(ui, profile, &mut p)?;
            if inventory.is_none() {
                return Ok(false);
            }
        } else if signals.is_empty() {
            p.signals = app.signals.iter().map(|s| s.to_string()).collect();
        } else {
            p.signals = signals.split(',').map(|v| v.trim().to_owned()).collect();
        }
    }
    p.days = number(ui, "Inactivity days", Some(90), 30..=730)?;
    p.grace_days = number(ui, "Assignment grace days", Some(30), 0..=365)?;
    if inventory.is_none()
        && ui.confirm(
            "Map different email, license, protection or assignment headers?",
            false,
        )?
    {
        map_roster(ui, &mut p)?;
    }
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
        let path = ui.prompt(
            "Complete assignment or dependency CSV (:inbox for daily folders, Enter to skip):",
        )?;
        if !path.is_empty() {
            let Some((source, inbox)) = saved_grant_source(ui, path, p.owner, true)? else {
                return Ok(false);
            };
            profile.grants = Some(source);
            profile.grant_inbox = inbox;
        }
        p.max_changes = number(ui, "Maximum records per worklist", Some(25), 1..=500)? as usize;
    }
    if app.id == "gong" && p.plan == "foundation" {
        profile.account = Some(ui.prompt(
            "Verified Gong company label (required; use us-<digits> for optional Stats reads):",
        )?);
    } else if app.id == "slack" && p.plan == "enterprise-plus" {
        profile.account = Some(ui.prompt(
            "Slack Enterprise+ organization ID starting with E (required, not a workspace ID):",
        )?);
    } else if app.collection == crate::apps::Collection::OutreachUsers {
        let account = ui.prompt(
            "Confirmed Outreach account label (required for users JSON or optional reads, Enter to skip):",
        )?;
        profile.account = (!account.is_empty()).then_some(account);
    } else if app.collection != Collection::Mapped
        && capabilities.activity_api == Support::Conditional
        && (!zoom || app.requires_reader(&p))
    {
        let account = ui.prompt(if app.collection == crate::apps::Collection::GongDaily {
            "Gong API company label us-<digits> (Enter for offline only):"
        } else if app.collection == crate::apps::Collection::AccessLogs && capabilities.fixed_signals.is_some() {
            "Slack workspace ID starting with T (required for Fair Billing, even offline):"
        } else if app.collection == crate::apps::Collection::MondayUsers {
            "Numeric monday.com account ID (required even for offline Work Management review):"
        } else if zoom {
            "Numeric Zoom account number for host periods:"
        } else if app.collection == crate::apps::Collection::CopilotSeats {
            "GitHub organization login for the activity CSV or optional API (Enter for mapped CSV only):"
        } else if app.collection == crate::apps::Collection::Directory {
            "Google customer ID beginning with C for Workspace JSON or optional Directory reads (Enter for mapped CSV only):"
        } else {
            "Vendor account ID for optional activity reads (Enter for offline only):"
        })?;
        if zoom && account.is_empty() {
            return Err("host reports require a Zoom account number".into());
        }
        if !account.is_empty() {
            if matches!(
                app.collection,
                crate::apps::Collection::CopilotReport | crate::apps::Collection::GongDaily
            ) && p.signals == app.signals
            {
                writeln!(
                    ui.out,
                    "Live reports also require an independent usage date in last_active."
                )?;
                p.signals.push("last_active".into());
            }
            Adapter::for_policy(app.id, &account, &p)?;
            profile.account = Some(account);
        }
    } else if app.collection == Collection::Mapped || zoom {
        let account = ui.prompt(if app.id == "chatgpt-enterprise" {
            "Workspace account_id (required for native user reports, Enter to skip):"
        } else if app.id == "notion" {
            "Lowercase workspace UUID (required for native user reports, Enter to skip):"
        } else if app.id == "box" {
            "Numeric Box enterprise ID (required for User Details, Enter to skip):"
        } else if app.id == "salesforce" {
            "18-character Salesforce organization ID (required for SOQL imports or reads, Enter to skip):"
        } else if app.id == "github" && capabilities.preset.is_some() {
            "GitHub.com enterprise slug (required, not an organization login):"
        } else if app.id == "microsoft-365" && capabilities.preset.is_some() {
            "Verified lowercase Entra tenant GUID (required, not a subscription ID):"
        } else if app.id == "jetbrains" && capabilities.preset.is_some() {
            "Numeric JetBrains Account customer code (required, not a team or license ID):"
        } else if app.id == "mural" && capabilities.preset.is_some() {
            "Verified Mural company ID (required, not a workspace ID):"
        } else if crate::apps::zoom_workplace(app.id, &p.plan) {
            "Numeric Zoom account number (required even for offline Workplace review):"
        } else if app.id == "intercom" && capabilities.preset.is_some() {
            "Verified Intercom workspace app ID (required, not the contract ID):"
        } else if app.id == "mailchimp" && capabilities.preset.is_some() {
            "Verified Mailchimp Marketing account ID (required, not an audience ID):"
        } else if app.id == "datadog" && capabilities.preset.is_some() {
            "Verified Datadog site and organization label (required, not a team name):"
        } else if app.id == "greenhouse" && capabilities.preset.is_some() {
            "Verified Greenhouse Recruiting organization label (required, not a job ID):"
        } else if app.id == "lever" && capabilities.preset.is_some() {
            "Verified Lever account label (required, not a posting ID):"
        } else if app.id == "lastpass" && capabilities.preset.is_some() {
            "Verified LastPass company label (required, never enter a password or API key):"
        } else if app.id == "marketo" && capabilities.preset.is_some() {
            "Verified Marketo Engage instance label (required, not a workspace or campaign ID):"
        } else if app.id == "semrush" && capabilities.preset.is_some() {
            "Verified Semrush One account label (required, not a project ID):"
        } else if app.id == "adobe-creative-cloud" && capabilities.preset.is_some() {
            "Verified Adobe organization label (required, not a product profile):"
        } else if app.id == "canva" && capabilities.preset.is_some() {
            "Verified Canva organization label (required, not a team ID):"
        } else if app.id == "lucidchart" && capabilities.preset.is_some() {
            "Numeric Lucid account ID and lowercase subscription UUID (required, NUMBER-UUID):"
        } else if app.id == "salesloft" && capabilities.preset.is_some() {
            "Verified Salesloft team ID (required, not a buyer account or CRM ID):"
        } else if app.id == "apollo" && capabilities.preset.is_some() {
            "Verified Apollo team_id (required, 24 lowercase hex digits, not a sales team name):"
        } else if app.id == "servicenow" && capabilities.preset.is_some() {
            "Verified label for one ServiceNow instance and ITSM Fulfiller subscription (required):"
        } else if app.id == "linkedin-recruiter" && capabilities.preset.is_some() {
            "Verified Recruiter contract label (required, not a project or person ID):"
        } else if app.id == "linkedin-sales-navigator" && capabilities.preset.is_some() {
            "Numeric Sales Navigator contract ID (required, not a Seat ID):"
        } else if app.id == "docusign" && capabilities.preset.is_some() {
            "Lowercase Docusign API account GUID (required, not the account number):"
        } else if app.id == "zendesk" && capabilities.native_format.is_some() {
            "Lowercase subdomain before .zendesk.com (required for paid seat review):"
        } else if app.id == "freshdesk" && capabilities.preset.is_some() {
            "Verified Freshdesk helpdesk label (required for full-time agent review):"
        } else if app.id == "linear" && capabilities.preset.is_some() {
            "Verified Linear workspace ID (required, not a team ID):"
        } else if app.id == "asana" && capabilities.preset.is_some() {
            "Verified Asana organization GID (required, not a team or division):"
        } else if app.id == "airtable" && capabilities.preset.is_some() {
            if matches!(p.plan.as_str(), "team" | "business-self-serve") {
                "Airtable workspace ID beginning with wsp (required, not a base ID):"
            } else {
                "Airtable root enterprise account ID beginning with ent (required, not an org unit):"
            }
        } else if app.id == "claude" && capabilities.preset.is_some() {
            "Lowercase Claude organization UUID (required for single-tier Enterprise):"
        } else if app.id == "postman" && capabilities.preset.is_some() {
            "Numeric Postman team ID (required, not an organization or workspace ID):"
        } else if app.id == "cursor" && capabilities.preset.is_some() {
            "Numeric Cursor team ID (required, not the organization ID):"
        } else if app.id == "clickup" && capabilities.preset.is_some() {
            "Numeric ClickUp Workspace ID (team_id, required):"
        } else if app.id == "calendly" && capabilities.preset.is_some() {
            "Verified Calendly organization ID (required, not a team or personal link):"
        } else if app.id == "docker" && capabilities.preset.is_some() {
            "Docker organization label (required for assigned product license review):"
        } else if app.id == "gemini" {
            "Google customer ID beginning with C (required for offline activity JSON, Enter to skip):"
        } else if app.id == "webex" {
            "Site label before .webex.com (required for Suite CSV imports, Enter to skip):"
        } else if app.id == "smartsheet" {
            "Verified Smartsheet plan identifier (required for Seat type CSV, Enter to skip):"
        } else if app.id == "hubspot" {
            "HubSpot account ID (required for View-Only proposals, Enter for review only):"
        } else if app.id == "onepassword" && p.plan == "business" {
            "Verified 1Password account label (required, never enter a Secret Key):"
        } else if matches!(app.id, "jira" | "confluence") {
            "Exact site label from the Cloud app access column (Enter to skip):"
        } else {
            "Bind offline evidence to a vendor account ID (Enter to skip):"
        })?;
        if !account.is_empty() {
            profile.account = Some(account);
            if matches!(app.id, "notion" | "box" | "salesforce" | "gemini")
                && p.signals == app.signals
                && capabilities.native_format.is_some()
                && !profile
                    .scope()
                    .sources(&p)?
                    .iter()
                    .any(|s| matches!(s.kind, crate::apps::SourceKind::Native(_)))
            {
                return Err(if app.id == "box" {
                    "Box reports require a numeric enterprise ID"
                } else if app.id == "salesforce" {
                    "Salesforce reports require an 18-character organization ID"
                } else if app.id == "gemini" {
                    "Gemini reports require a Google customer ID and at most 180 days of Workspace activity"
                } else {
                    "Notion reports require a lowercase workspace UUID and at most 365 days of page activity"
                }.into());
            }
        }
    }
    if profile.grants.as_ref().is_some_and(GrantSource::bound) && profile.account.is_none() {
        profile.account = Some(ui.prompt("Vendor account ID (required for bound-flat grants):")?);
    }
    if let Some(inventory) = &mut inventory {
        inventory.show_tiers(ui, profile, &p)?;
    }
    ui.step("Manual recommendations only. Unmapped licenses require review.")?;
    if !recommended {
        rules(ui, &mut p, app, inventory.as_ref())?;
    }
    if inventory.is_some() {
        let added = p.columns().count() > p.signals.len();
        if (added || p.signals.len() > 1)
            && ui.confirm(
                "Set different inactivity windows by activity column?",
                false,
            )?
        {
            activity_windows(ui, &mut p, added)?;
        } else if added && p.coverage_days.is_some() {
            reconfirm_coverage(ui, &mut p)?;
        }
    }
    if p.licenses.values().any(|rule| rule.inactive.access_risk()) {
        writeln!(
            ui.out,
            "Access loss requires verified activity coverage, grant evidence and same-day impact checks. Otherwise review only."
        )?;
        if profile.grants.is_some() && p.coverage_days.is_some() {
            let path = ui.prompt("Access impact CSV (Enter for review only):")?;
            if !path.is_empty() {
                profile.access_checks = Some(path.into());
            }
        }
    }
    if !p.licenses.is_empty()
        && app.can_price(&p.plan)
        && ui.confirm("Configure contract pricing?", false)?
    {
        let (terms, usage) = contract_terms(ui, app, &p, None, inventory.as_ref())?;
        profile.usage = usage;
        profile.contract = Some(terms);
    }
    renewal(ui, profile)?;
    profile.policy = Some(p);
    if app.id == "salesforce"
        && profile.sources()?.iter().any(|s| {
            s.kind == crate::apps::SourceKind::Native(crate::apps::NativeReport::Salesforce)
        })
    {
        salesforce_domain(ui, profile)?;
    }
    if let Some(inventory) = inventory {
        return inventory.preview(ui, profile);
    }
    source(ui, profile)
}

fn salesforce_domain(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    writeln!(
        ui.out,
        "Optional REST reads only. Verify the production login URL in Salesforce Setup. Enter only the label before .my.salesforce.com."
    )?;
    if let Some(domain) = &profile.salesforce_domain {
        writeln!(
            ui.out,
            "Current host: {}. To forget its credential first, cancel and use app logout. Credentials never transfer to a different host.",
            domain.host()
        )?;
    }
    let label =
        ui.prompt("Production My Domain label (Enter to leave unchanged, - for offline only):")?;
    if !label.is_empty() {
        profile.salesforce_domain = if label == "-" {
            None
        } else {
            Some(label.try_into()?)
        };
    }
    Ok(())
}

fn choose_owner(ui: &mut Terminal<'_>, current: Owner) -> Result<Owner> {
    const OPTIONS: &[(Owner, &str)] = &[
        (Owner::Manual, "Not sure or manual review only"),
        (Owner::Direct, "Application administrator"),
        (Owner::DirectScim, "Independent SCIM client"),
        (Owner::Okta, "Okta"),
        (Owner::Entra, "Microsoft Entra ID"),
        (Owner::PingOne, "PingOne"),
        (Owner::Google, "Google Workspace"),
        (Owner::OneLogin, "OneLogin"),
        (Owner::JumpCloud, "JumpCloud"),
        (Owner::Keycloak, "Keycloak"),
        (Owner::Idp, "Other identity provider"),
        (Owner::Middleware, "Custom script or workflow"),
        (Owner::Hybrid, "Different owners per assignment"),
    ];
    ui.step("Who controls each license? This routes review, not permission to make changes.")?;
    for (i, (owner, description)) in OPTIONS.iter().enumerate() {
        let key = serde_json::to_value(owner)?;
        let key = key.as_str().ok_or("expected an owner key")?;
        writeln!(ui.out, " {:>2}  {key:12} {description}", i + 1)?;
    }
    let current_key = serde_json::to_value(current)?;
    let current_key = current_key.as_str().ok_or("expected an owner key")?;
    loop {
        let owner = ui.prompt(&format!("Number or owner key [{current_key}]:"))?;
        if owner.is_empty() {
            return Ok(current);
        }
        if let Some((owner, _)) = owner
            .parse::<usize>()
            .ok()
            .and_then(|n| OPTIONS.get(n.checked_sub(1)?))
        {
            return Ok(*owner);
        }
        match owner.to_ascii_lowercase().parse() {
            Ok(owner) => return Ok(owner),
            Err(message) => writeln!(ui.out, "{message}")?,
        }
    }
}

fn flat_source(ui: &mut Terminal<'_>, path: String, can_bind: bool) -> Result<FlatSource> {
    if can_bind
        && ui.confirm(
            "Does this use bound-flat with application account and user_id?",
            false,
        )?
    {
        Ok(FlatSource::Bound { bound: path.into() })
    } else {
        writeln!(
            ui.out,
            "Flat grants match by email only. For bound-flat, configure an account and select the bound layout."
        )?;
        Ok(FlatSource::Legacy(path.into()))
    }
}

pub(super) fn grant_source(
    ui: &mut Terminal<'_>,
    grants: String,
    owner: Owner,
    can_bind: bool,
) -> Result<GrantSource> {
    let members = ui.prompt("Membership CSV (Enter for already joined dependencies):")?;
    Ok(if members.is_empty() {
        GrantSource::Flat(flat_source(ui, grants, can_bind)?)
    } else {
        let links =
            ui.prompt("Child-to-parent group links CSV (Enter for no nesting evidence):")?;
        let flat = if owner == Owner::Hybrid {
            let path = ui.prompt("Flat grants CSV from separate authorities (Enter for none):")?;
            (!path.is_empty())
                .then(|| flat_source(ui, path, can_bind))
                .transpose()?
        } else {
            None
        };
        GrantSource::Directory {
            assignments: grants.into(),
            memberships: members.into(),
            group_links: (!links.is_empty()).then(|| links.into()),
            flat,
        }
    })
}

fn saved_grant_source(
    ui: &mut Terminal<'_>,
    mut grants: String,
    owner: Owner,
    can_bind: bool,
) -> Result<Option<(GrantSource, Option<PathBuf>)>> {
    let inbox = if grants == ":inbox" {
        let root =
            ui.prompt("Private grant directory containing YYYY-MM-DD folders (Enter to cancel):")?;
        if root.is_empty() {
            return Ok(None);
        }
        ui.step("Enter distinct lowercase key.csv filenames only. Include impact checks in the same UTC inventory folder.")?;
        grants = ui.prompt("Assignment or dependency filename (Enter to cancel):")?;
        Some(PathBuf::from(root))
    } else {
        None
    };
    if grants.is_empty() {
        return Ok(None);
    }
    Ok(Some((grant_source(ui, grants, owner, can_bind)?, inbox)))
}

fn edit_authority(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    let guarded = profile.requires_directory_check();
    let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
    ui.step("Choose one authority per entitlement. These settings route manual reviews only.")?;
    let owner = choose_owner(ui, p.owner)?;
    if guarded && owner != p.owner {
        return Err(
            "remove the required IdP check in setting 18 or 19 before switching owners".into(),
        );
    }
    let path = ui.prompt("Complete assignment or dependency CSV (:inbox for daily folders, Enter to keep current source):")?;
    let changed = owner != p.owner || !path.is_empty();
    if !path.is_empty() {
        let Some((source, inbox)) = saved_grant_source(ui, path, owner, profile.account.is_some())?
        else {
            return Ok(());
        };
        profile.grants = Some(source);
        profile.grant_inbox = inbox;
    }
    p.owner = owner;
    if changed && profile.access_checks.is_some() {
        profile.access_checks = None;
        writeln!(
            ui.out,
            "Previous impact checks will not carry over to a new authority or export."
        )?;
    }
    if profile.grants.is_none() {
        writeln!(
            ui.out,
            "No independent assignment evidence. Shared grants cannot be checked."
        )?;
    } else if p.licenses.values().any(|r| r.inactive.access_risk()) {
        if profile.grant_inbox.is_some() {
            writeln!(
                ui.out,
                "Use a key.csv filename in the same dated grant folder."
            )?;
        }
        let impact =
            ui.prompt("Same-day access impact CSV (Enter to keep current setting, - to clear):")?;
        match impact.as_str() {
            "" => {}
            "-" => profile.access_checks = None,
            _ => profile.access_checks = Some(impact.into()),
        }
        if p.coverage_days.is_none() || profile.access_checks.is_none() {
            writeln!(
                ui.out,
                "Access loss requires verified coverage and same-day impact checks. Otherwise review only."
            )?;
        }
    }
    Ok(())
}

fn edit_link(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    ui.step("Link a separately billed add-on only when both inventories share an account and stable user IDs.")?;
    for (key, link) in &profile.required_by {
        writeln!(ui.out, "  {key} / {} requires {}", link.license, link.base)?;
    }
    let key = ui.prompt("Add-on profile key to link or unlink (Enter to cancel):")?;
    if key.is_empty() {
        return Ok(());
    }
    if profile.required_by.contains_key(&key) {
        if ui.confirm(
            "Stop protecting the base? Confirm independently that the dependency has ended.",
            false,
        )? {
            profile.required_by.remove(&key);
        }
        return Ok(());
    }
    let addon = super::load(&key)?;
    writeln!(ui.out, "{} / {}", addon.application, addon.workspace)?;
    let link = crate::apps::Dependent {
        application: addon.application.clone(),
        workspace: addon.workspace.clone(),
        license: ui.prompt("Only license key on the add-on roster:")?,
        base: ui.prompt("Required license key on this base roster:")?,
    };
    profile.dependent_policy(&link, &addon)?;
    writeln!(
        ui.out,
        "Every {} assignment will protect its matching {}. Supply both complete inventories for the same UTC date.",
        link.license, link.base
    )?;
    profile.required_by.insert(key, link);
    Ok(())
}

fn edit_plan(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    let app = profile.validate()?;
    let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
    let Some(plan) = choose_plan(ui, app, &p.plan)? else {
        return Ok(());
    };
    if plan == p.plan {
        return Ok(());
    }
    p.plan = plan;
    if let Some(account) = profile
        .account
        .as_deref()
        .filter(|_| app.requires_reader(p))
    {
        Adapter::for_policy(app.id, account, p)
            .map_err(|e| format!("{e}; use setting 13 to replace the account binding"))?;
    }
    profile.validate()?;
    let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
    if p.coverage_days.is_some() {
        p.coverage_days = Some(number(
            ui,
            "Verified coverage in days under the new plan",
            None,
            1..=u32::MAX,
        )?);
    }
    profile.csv = None;
    profile.as_of = None;
    profile.inbox = None;
    profile.access_checks = None;
    if (profile.contract.is_some() || profile.renewal.is_some())
        && !ui.confirm(
            "Still using the same pricing, usage source and renewal terms?",
            false,
        )?
    {
        if profile.agreement.is_some() {
            return Err("update the shared agreement and pricing before switching plans".into());
        }
        profile.contract = None;
        profile.usage = None;
        profile.renewal = None;
        writeln!(
            ui.out,
            "Pricing, metering and renewal settings will be cleared."
        )?;
    }
    writeln!(
        ui.out,
        "Same workspace and account. Keep rules, ownership and grant settings. Detach inventory and impact checks; supply fresh evidence before review."
    )?;
    Ok(())
}

fn rebind(
    ui: &mut Terminal<'_>,
    key: &str,
    profile: &mut Profile,
    existing: &[(String, Profile)],
) -> Result<()> {
    let app = profile.validate()?;
    ui.step("Set up a replacement subscription from scratch. No evidence, policies or commercial terms will transfer.")?;
    if profile.scheduled_roster_sha256.is_some()
        && !ui.confirm(
            "The new workspace will not require the old roster. Continue?",
            false,
        )?
    {
        return Ok(());
    }
    if profile.requires_directory_check()
        && !ui.confirm(
            "The replacement will not require the current IdP check. Continue?",
            false,
        )?
    {
        return Ok(());
    }
    if app.has_reader() && profile.account.is_some() {
        writeln!(
            ui.out,
            "Credentials will not be moved or removed. To forget the old token first, cancel and run `seatwise app logout {key}`."
        )?;
    }
    let workspace =
        ui.prompt("New, unused workspace key for separate history (Enter to cancel):")?;
    if workspace.is_empty() {
        return Ok(());
    }
    if !valid_key(&workspace) || workspace == profile.workspace {
        return Err("choose a new lowercase workspace key, distinct from the original".into());
    }
    let mut replacement = super::new_profile(app, workspace);
    if !configure(ui, app, &mut replacement)? {
        return Ok(());
    }
    replacement.validate()?;
    let same_account = |p: &Profile| {
        p.account
            .as_deref()
            .zip(replacement.account.as_deref())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    if same_account(profile)
        || existing.iter().any(|(_, p)| {
            p.application == replacement.application
                && (p.workspace == replacement.workspace || same_account(p))
        })
    {
        return Err("workspace or vendor account already in use for this application".into());
    }
    writeln!(
        ui.out,
        "Replace {key} with workspace {} / account {}. Previous files remain on disk.",
        replacement.workspace,
        replacement.account.as_deref().unwrap_or("unbound")
    )?;
    *profile = replacement;
    Ok(())
}

fn map_roster(ui: &mut Terminal<'_>, policy: &mut Policy) -> Result<()> {
    ui.step("Enter CSV header names, not personal data. Enter keeps the current header.")?;
    for (label, column) in [
        ("Email", &mut policy.email),
        ("License key", &mut policy.license),
        ("Protection flag (true/false)", &mut policy.protected),
        ("Assignment date (YYYY-MM-DD)", &mut policy.assigned),
    ] {
        let name = ui.prompt(&format!("{label} column [{column}]:"))?;
        if !name.is_empty() {
            *column = name;
        }
    }
    Ok(())
}

fn reconfirm_coverage(ui: &mut Terminal<'_>, policy: &mut Policy) -> Result<()> {
    policy.coverage_days = Some(number(
        ui,
        "Reconfirm verified coverage in days for all signals including new columns",
        None,
        1..=u32::MAX,
    )?);
    Ok(())
}

fn activity_windows(ui: &mut Terminal<'_>, p: &mut Policy, added: bool) -> Result<()> {
    for column in p.columns().cloned().collect::<BTreeSet<_>>() {
        let prompt = format!(
            "{} inactivity days (30-730, - to use default {}) [{}]:",
            column.escape_debug(),
            p.days,
            p.window_for(&column)
        );
        loop {
            match ui.prompt(&prompt)?.as_str() {
                "" => break,
                "-" => {
                    p.signal_days.remove(&column);
                    break;
                }
                value => {
                    if let Ok(days @ 30..=730) = value.parse::<u32>() {
                        p.signal_days.insert(column, days);
                        break;
                    }
                    writeln!(ui.out, "Enter 30 to 730 whole days, - or Enter.")?;
                }
            }
        }
    }
    if added && p.coverage_days.is_some() {
        return reconfirm_coverage(ui, p);
    }
    let coverage = ui.prompt(&format!(
        "Shortest verified coverage in days across all columns (- for unknown) [{}]:",
        p.coverage_days.map_or("unknown".into(), |n| n.to_string())
    ))?;
    match coverage.as_str() {
        "" => {}
        "-" => p.coverage_days = None,
        _ => {
            p.coverage_days = Some(
                coverage
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("expected positive coverage or -")?,
            )
        }
    }
    Ok(())
}

fn contract_terms(
    ui: &mut Terminal<'_>,
    app: &Application,
    policy: &Policy,
    shared_currency: Option<&str>,
    inventory: Option<&mapping::Inventory>,
) -> Result<(Contract, Option<PathBuf>)> {
    let mut contract = pricing(ui, app, policy, shared_currency, inventory)?;
    let usage = if shared_currency.is_none()
        && !matches!(app.id, "freshdesk" | "linear" | "calendly" | "mural")
        && !crate::apps::zoom_workplace(app.id, &policy.plan)
        && ui.confirm("Include monthly active-user or consumption charges?", false)?
    {
        let path = ui.prompt("Usage CSV for the month before the inventory:")?;
        if path.is_empty() {
            return Err("a usage CSV is required for metered charges".into());
        }
        meters(ui, &mut contract)?;
        Some(path.into())
    } else {
        None
    };
    Ok((contract, usage))
}

fn renewal(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    let date = ui.prompt("Renewal date YYYY-MM-DD (Enter to skip):")?;
    if !date.is_empty() {
        profile.renewal = Some(Renewal {
            date,
            notice_days: number(ui, "Notice days", None, 0..=730)? as u16,
        });
    }
    Ok(())
}

pub(super) fn edit(ui: &mut Terminal<'_>, key: &str) -> Result<()> {
    if ui.input.is_none() {
        return Err("editing a subscription requires an interactive terminal".into());
    }
    edit_file(ui, key, &super::path(key)?)
}

fn edit_file(ui: &mut Terminal<'_>, key: &str, path: &Path) -> Result<()> {
    if !path.symlink_metadata()?.is_file() {
        return Err("edit only a regular profile file".into());
    }
    let original = read_settings(path)?;
    let mut profile = super::parse_profile(key, &original)?;
    let app = profile.validate()?;
    let existing_conflict = if profile.scope().is_edition_account() {
        super::edition_requirement(key, &profile, &super::profiles()?).err()
    } else {
        None
    };
    let can_set_peak = profile.agreement.is_none()
        && app.id != "calendly"
        && profile
            .contract
            .as_ref()
            .is_some_and(|c| c.model == BillingModel::Prepaid);
    let before = toml::to_string_pretty(&profile)?;
    let original_signals: BTreeSet<_> = profile
        .policy
        .iter()
        .flat_map(Policy::columns)
        .cloned()
        .collect();
    ui.step(&format!(
        "{key} / {} / {}",
        profile.application, profile.workspace
    ))?;
    writeln!(ui.out, "  1  Change inventory CSV and date or use an inbox")?;
    if let Some(id) = &profile.agreement {
        writeln!(
            ui.out,
            "  2  Edit shared billing and renewal for agreement {id}"
        )?;
    } else {
        writeln!(ui.out, "  2  Change renewal terms")?;
    }
    if let Some(policy) = &profile.policy {
        writeln!(
            ui.out,
            "  Current plan: {} | vendor account: {}",
            policy.plan,
            profile.account.as_deref().unwrap_or("unbound")
        )?;
        writeln!(ui.out, "  3  Update activity and review limits")?;
        if app.can_price(&policy.plan) {
            writeln!(ui.out, "  4  Set up or replace pricing")?;
        }
        if profile.contract.is_some() {
            let gaps = profile.unpriced_policy_tiers();
            if gaps.is_empty() {
                writeln!(ui.out, "  5  Update an existing tier")?;
            } else {
                writeln!(
                    ui.out,
                    "  5  Update a tier or add a missing rate for: {}",
                    gaps.join(", ")
                )?;
            }
        }
        if can_set_peak {
            writeln!(ui.out, "  6  Set or replace peak-seat true-up terms")?;
        }
        if !policy.licenses.is_empty() && app.fixed_signals(&policy.plan).is_none() {
            writeln!(
                ui.out,
                "  7  Configure bundled services or add-on requirements"
            )?;
        }
        writeln!(
            ui.out,
            "  8  Adjust individual activity windows and coverage\n  9  Map roster and activity columns\n 10  Add or revise license rules\n 11  Update ownership, grant exports and impact checks\n 12  Change plan for this subscription"
        )?;
        if profile.agreement.is_none() {
            writeln!(
                ui.out,
                " 13  Replace vendor account and start a new workspace"
            )?;
        }
        if profile.contract.as_ref().is_some_and(can_share_commitment) {
            writeln!(ui.out, " 14  Set or clear a shared seat commitment")?;
        }
        if profile.account.is_some() && !policy.licenses.is_empty() {
            writeln!(
                ui.out,
                " 15  Protect a base license required by another profile"
            )?;
        }
        if policy.collector_spec_sha256.is_some() {
            writeln!(
                ui.out,
                " 16  Stop requiring the reviewed signals-v2 mapping"
            )?;
        } else if profile.collector_spec().is_ok() {
            writeln!(
                ui.out,
                " 16  Require a reviewed signals-v2 mapping for all audits"
            )?;
        }
    } else {
        writeln!(
            ui.out,
            "Figma pricing and policies stay in the separate Figma configuration."
        )?;
        writeln!(
            ui.out,
            "  3  Configure verified directory and optional Activity Logs evidence\n  4  Set up or replace pricing in an unshared local Figma policy"
        )?;
    }
    writeln!(
        ui.out,
        " 17  Set the required UTC inventory day for scheduled audits"
    )?;
    let eligible = DirectoryCheck::eligible(&profile);
    let direct_eligible = eligible && profile.group_check.is_none();
    let group_eligible = eligible && profile.direct_check.is_none();
    if direct_eligible {
        if profile.direct_check.is_some() {
            writeln!(
                ui.out,
                " 18  Replace or remove the required direct IdP check"
            )?;
        } else {
            writeln!(ui.out, " 18  Require direct IdP evidence for every audit")?;
        }
    }
    if group_eligible {
        if profile.group_check.is_some() {
            writeln!(
                ui.out,
                " 19  Replace or remove the required IdP group check"
            )?;
        } else {
            writeln!(ui.out, " 19  Require IdP group evidence for every audit")?;
        }
    }
    let salesforce = app.id == "salesforce" && profile.account.is_some();
    if salesforce {
        writeln!(
            ui.out,
            " 20  Set or clear the production Salesforce My Domain label for optional reads"
        )?;
    }
    let can_pin = if profile.config.is_some() {
        profile.figma_directory.is_some()
    } else {
        profile.account.is_some()
    };
    if can_pin {
        let action = if profile.scheduled_roster_sha256.is_some() {
            "Replace or remove the required"
        } else {
            "Require a reviewed"
        };
        writeln!(
            ui.out,
            " 21  {action} roster for deliveries and scheduled audits"
        )?;
    }
    let setting = ui.prompt("Choose a setting (Enter to cancel):")?;
    let mut first_report = false;
    match setting.as_str() {
        "" => return Ok(()),
        "1" => {
            if !source(ui, &mut profile)? {
                return Ok(());
            }
        }
        "20" if salesforce => salesforce_domain(ui, &mut profile)?,
        "21" if can_pin => {
            writeln!(ui.out, "Use this subscription's roster pin, not a delivery or portfolio pin. Verify the full roster independently before saving. Ordinary audits remain available for investigation.")?;
            writeln!(ui.out, "Type :show to check all saved inventories and show this roster pin without changing settings.")?;
            let saved = profile.scheduled_roster_sha256.is_some();
            let pin = ui.prompt(if saved {
                "Replacement roster SHA-256 (Enter to cancel, - to remove the requirement):"
            } else {
                "Reviewed roster SHA-256 (Enter to cancel):"
            })?;
            match pin.as_str() {
                "" => return Ok(()),
                ":show" => {
                    let _ = super::portfolio::check_all(ui, false, super::portfolio::ScheduleFiles::default(), Some(key))?;
                    return Ok(());
                }
                "-" if saved => {
                    if !ui.confirm("Allow deliveries and scheduled audits without the saved roster check?", false)? {
                        return Ok(());
                    }
                    profile.scheduled_roster_sha256 = None;
                }
                _ => profile.scheduled_roster_sha256 = Some(pin),
            }
        }
        "2" => {
            if let Some(id) = &profile.agreement {
                super::Agreements::read()?.resolve(&profile)?;
                return super::agreements::manage(ui, id, false);
            }
            renewal(ui, &mut profile)?;
        }
        "3" if profile.config.is_some() => figma_sources(ui, &mut profile)?,
        "3" if profile.policy.is_some() => {
            let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
            p.days = number(ui, "Inactivity days", Some(p.days), 30..=730)?;
            p.grace_days = number(ui, "Grace days", Some(p.grace_days), 0..=365)?;
            p.max_changes = number(
                ui,
                "Maximum handoff size",
                Some(p.max_changes as u32),
                1..=500,
            )? as usize;
        }
        "4" if profile.config.is_some() => {
            return figma::edit_pricing(ui, key, &profile, path, &original);
        }
        "4" if profile
            .policy
            .as_ref()
            .is_some_and(|p| app.can_price(&p.plan)) =>
        {
            let policy = profile.policy.as_ref().ok_or("missing mapped policy")?;
            if policy.licenses.is_empty() {
                return Err("configure license rules before setting prices".into());
            }
            if profile.contract.is_some() && !ui.confirm(
                "Replace all pricing, commitments, meters, true-ups and release assumptions using the policy's license keys?", false,
            )? {
                return Ok(());
            }
            let shared = super::Agreements::read()?.resolve(&profile)?;
            let (terms, usage) = contract_terms(ui, app, policy, shared.as_ref().map(|a| a.currency.as_str()), None)?;
            profile.contract = Some(terms);
            profile.usage = usage;
        }
        "5" if profile.contract.is_some() => {
            let contract = profile.contract.as_mut().ok_or("missing pricing")?;
            let tier = ui.prompt("Tier key (Enter to cancel):")?;
            if tier.is_empty() {
                return Ok(());
            }
            if let Some(t) = contract.tiers.get_mut(&tier) {
                if t.unlimited {
                    return Err("replace pricing to change an unlimited free tier".into());
                }
                t.monthly_cents = number(
                    ui,
                    "Monthly rate in hundredths",
                    Some(t.monthly_cents),
                    0..=u32::MAX,
                )?;
                if let Some(count) = t.purchased {
                    t.purchased = Some(number(
                        ui,
                        "Purchased",
                        Some(count),
                        t.minimum..=t.maximum.unwrap_or(u32::MAX),
                    )?);
                }
                if profile.agreement.is_none() {
                    t.planned_additions = number(
                        ui,
                        "Planned additions",
                        Some(t.planned_additions),
                        0..=u32::MAX,
                    )?;
                }
            } else {
                let policy = profile.policy.as_ref().ok_or("missing mapped policy")?;
                if !policy.licenses.contains_key(&tier) {
                    return Err("unknown pricing tier".into());
                }
                writeln!(
                    ui.out,
                    "New rate in {} ({:?}). Existing discounts apply. This tier won't be added to volume bands, growth forecasts, pooled commitments or peak billing. Access loss won't count as a license release.",
                    contract.currency, contract.model
                )?;
                if !ui.confirm(&format!("Add pricing for {tier} on these terms?"), false)? {
                    return Ok(());
                }
                let Some(rate) = tier_terms(ui, app, policy, &tier, contract.model)? else {
                    return Ok(());
                };
                contract.tiers.insert(tier, rate);
            }
        }
        "6" if can_set_peak => {
            let contract = profile.contract.as_mut().ok_or("missing pricing")?;
            let start = ui.prompt("First day of contract year YYYY-MM-DD (Enter to cancel):")?;
            if start.is_empty() {
                return Ok(());
            }
            let frequency = match ui
                .prompt("Peak billing (quarterly for remaining quarters, annual for full year):")?
                .as_str()
            {
                "quarterly" => Frequency::Quarterly,
                "annual" => Frequency::Annual,
                _ => return Err("expected quarterly or annual".into()),
            };
            let mut tiers = BTreeMap::new();
            for (name, tier) in &contract.tiers {
                if !tier.unlimited
                    && ui.confirm(&format!("Include {name} in peak billing?"), false)?
                {
                    tiers.insert(
                        name.clone(),
                        PeakRate {
                            opening: number(
                                ui,
                                "Seats covered at term start",
                                None,
                                0..=tier.maximum.unwrap_or(u32::MAX),
                            )?,
                            annual_cents: number(
                                ui,
                                "Net annual overage price per seat in hundredths",
                                None,
                                0..=u32::MAX,
                            )?,
                        },
                    );
                }
            }
            contract.true_up = Some(TrueUp {
                start,
                frequency,
                tiers,
            });
        }
        "8" if profile.policy.is_some() => {
            let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
            activity_windows(ui, p, false)?;
        }
        "7" if profile.policy.as_ref().is_some_and(|p| app.fixed_signals(&p.plan).is_none()) => {
            let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
            let key = ui.prompt("License key (Enter to cancel):")?;
            if key.is_empty() {
                return Ok(());
            }
            let rule = p.licenses.get_mut(&key).ok_or("unknown license key")?;
            let columns = ui.prompt(&format!(
                "Last-use columns for services lost with this tier, comma separated (none to clear) [{}]:",
                rule.bundled_activity.join(", ")
            ))?;
            match columns.as_str() {
                "" => {}
                "none" => rule.bundled_activity.clear(),
                _ => {
                    rule.bundled_activity =
                        columns.split(',').map(|s| s.trim().to_owned()).collect()
                }
            }
            if matches!(
                rule.inactive,
                Action::Keep | Action::Review | Action::RemoveAddon
            ) {
                let base = ui.prompt(&format!(
                    "Required base license for this add-on (- to clear) [{}]:",
                    rule.requires.as_deref().unwrap_or("")
                ))?;
                match base.as_str() {
                    "" => {}
                    "-" => rule.requires = None,
                    _ => rule.requires = Some(base),
                }
            }
        }
        "9" if profile.policy.is_some() => {
            let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
            map_roster(ui, p)?;
            if let Some(columns) = app.fixed_signals(&p.plan) {
                writeln!(ui.out, "Required activity dates: {}", columns.join(", "))?;
            } else {
                let names = ui.prompt(&format!(
                    "Ordinary activity columns, comma separated [{}]:",
                    p.signals.join(", ")
                ))?;
                if !names.is_empty() {
                    p.signals = names.split(',').map(|s| s.trim().to_owned()).collect();
                    writeln!(
                        ui.out,
                        "Recreate enriched files. Native reports require the original catalog signals."
                    )?;
                }
            }
        }
        "10" if profile.policy.is_some() => {
            let p = profile.policy.as_mut().ok_or("missing mapped policy")?;
            rules(ui, p, app, None)?;
            if p.licenses.values().any(|rule| rule.inactive.access_risk()) {
                writeln!(
                    ui.out,
                    "Access loss requires verified coverage, grants and same-day impact checks. No changes authorized."
                )?;
            }
            let gaps = profile.unpriced_policy_tiers();
            if !gaps.is_empty() {
                writeln!(
                    ui.out,
                    "No rate for policy tiers: {}. Check the contract and use setting 5 to add a rate.",
                    gaps.join(", ")
                )?;
            }
        }
        "11" if profile.policy.is_some() => edit_authority(ui, &mut profile)?,
        "12" if profile.policy.is_some() => edit_plan(ui, &mut profile)?,
        "13" if profile.agreement.is_some() => return Err("update the shared agreement and detach this subscription before replacing its workspace".into()),
        "13" if profile.policy.is_some() => rebind(ui, key, &mut profile, &super::profiles()?)?,
        "14" if profile.contract.as_ref().is_some_and(can_share_commitment) => {
            commitment(ui, profile.contract.as_mut().ok_or("missing pricing")?)?;
        }
        "15" if profile.account.is_some() && profile.policy.is_some() => {
            edit_link(ui, &mut profile)?
        }
        "16" if profile.policy.is_some() => {
            let policy = profile.policy.as_mut().ok_or("missing mapped policy")?;
            if policy.collector_spec_sha256.is_some() {
                if !ui.confirm("Allow unbound inventories again, including for scheduled audits?", false)? {
                    return Ok(());
                }
                policy.collector_spec_sha256 = None;
            } else {
                writeln!(ui.out, "Export and review the private specification first: seatwise app check {key} --collector-spec spec.json")?;
                writeln!(ui.out, "Only matching signals-v2 joins will be accepted. Existing mapped CSVs, native imports and live readers won't qualify.")?;
                let pin = ui.prompt("Reviewed specification SHA-256 (Enter to cancel):")?;
                if pin.is_empty() {
                    return Ok(());
                }
                policy.collector_spec_sha256 = Some(pin);
            }
        }
        "17" => {
            let current = match profile.scheduled_day {
                Some(super::ScheduledDay::Today) => "today",
                Some(super::ScheduledDay::Yesterday) => "yesterday",
                None => "either",
            };
            writeln!(ui.out, "Scheduled audits currently accept: {current} (UTC). The newest delivery must match. This does not change ordinary audits or collect data.")?;
            let answer = ui.prompt("Required UTC day: today, yesterday or either (Enter to cancel):")?;
            profile.scheduled_day = match answer.as_str() {
                "" => return Ok(()),
                "either" => None,
                day => Some(super::parse_scheduled_day(day)?),
            };
        }
        "18" | "19" if (setting == "18" && direct_eligible) || (setting == "19" && group_eligible) => {
            let owner = profile.policy.as_ref().ok_or("missing mapped policy")?.owner;
            let check = if setting == "19" {
                if owner == Owner::Okta {
                    writeln!(ui.out, "Check each dedicated Okta group's profile, members and linked accounts, including protected people. Verify rules, roles and Group Push separately. Keep the reviewed map separate from deliveries.")?;
                } else {
                    writeln!(ui.out, "Check each dedicated Entra group's role and direct members, including protected people. Verify service principal coverage separately. Keep the reviewed map separate from deliveries.")?;
                }
                &mut profile.group_check
            } else {
                writeln!(ui.out, "Check every direct {owner:?} assignment, including protected people, against the saved inventory. Keep the reviewed map separate from deliveries.")?;
                &mut profile.direct_check
            };
            let clear = check.is_some();
            let map = ui.prompt(if clear {
                "Reviewed map TOML (Enter to cancel, - to remove the requirement):"
            } else {
                "Reviewed map TOML (Enter to cancel):"
            })?;
            if map.is_empty() {
                return Ok(());
            }
            if clear && map == "-" {
                if !ui.confirm("Allow audits without this IdP report, including scheduled audits?", false)? {
                    return Ok(());
                }
                *check = None;
            } else {
                let map_sha256 = ui.prompt("Independently reviewed map SHA-256 (Enter to cancel):")?;
                if map_sha256.is_empty() {
                    return Ok(());
                }
                let can_collect = !clear && setting == "18";
                let mut report = ui.prompt(if can_collect {
                    "Same-day IdP report JSON, :inbox for dated reports or :new to collect later (Enter to cancel):"
                } else {
                    "Same-day IdP report JSON or :inbox for dated reports (Enter to cancel):"
                })?;
                if report == ":new" {
                    if !can_collect {
                        return Err("supply a complete report for a replacement or group check".into());
                    }
                    first_report = true;
                    report = ui.prompt("New private .json path or :inbox for dated reports (Enter to cancel):")?;
                }
                let dated = report == ":inbox";
                if dated {
                    report = ui.prompt("Private directory for assignments-YYYY-MM-DD.json, one per UTC inventory date (Enter to cancel):")?;
                }
                if report.is_empty() {
                    return Ok(());
                }
                *check = Some(DirectoryCheck {
                    map: map.into(),
                    map_sha256,
                    report: (!dated).then(|| PathBuf::from(&report)),
                    report_inbox: dated.then(|| PathBuf::from(report)),
                });
                profile.validate()?;
                if first_report {
                    super::directory_reader::check_first_report(&profile)?;
                    writeln!(ui.out, "Map checked locally. No assignments verified. Saving will block audits, including scheduled audits, until the report matches the inventory and grants.")?;
                } else {
                    super::portfolio::check_directory(&profile)?;
                    writeln!(ui.out, "All directory assignments matched. No changes authorized.")?;
                }
            }
        }
        _ => return Err("choose an available subscription setting".into()),
    }
    let app = profile.validate()?;
    super::Agreements::read()?.resolve(&profile)?;
    if let Some(p) = &mut profile.policy {
        if setting != "13"
            && p.coverage_days.is_some()
            && p.columns().any(|name| !original_signals.contains(name))
        {
            reconfirm_coverage(ui, p)?;
        }
    }
    if let (Some(p), Some(account)) = (&profile.policy, profile.account.as_deref()) {
        if matches!(setting.as_str(), "3" | "8" | "9") && app.requires_reader(p) {
            Adapter::for_policy(app.id, account, p)?;
        }
    }
    let updated = super::encode_settings(&profile)?;
    if updated == before {
        writeln!(ui.out, "No settings changed.")?;
        return Ok(());
    }
    let existing_conflict = existing_conflict.filter(|_| setting != "13");
    if let Some(conflict) = existing_conflict {
        writeln!(
            ui.out,
            "Existing editions cannot be combined: {}. Recheck `seatwise app list --setup` after editing.",
            conflict.reason()
        )?;
    }
    let required = super::check_edition_settings(key, &profile, existing_conflict)?;
    let reviewed = if matches!(setting.as_str(), "4" | "5" | "14")
        && profile.inventory_source().is_some()
        && ui.confirm(
            if profile.agreement.is_some() {
                "Preview costs using saved evidence for every subscription on this invoice?"
            } else {
                "Preview costs using the saved inventory and evidence?"
            },
            false,
        )? {
        Some(super::portfolio::pricing_preview(
            Some(ui),
            key,
            &original,
            &profile,
        )?)
    } else {
        None
    };
    writeln!(
        ui.out,
        "Re-audit before review. Original formatting and comments will remain only in the backup."
    )?;
    if ui.confirm("Back up and replace this profile?", false)? {
        if let Some(inputs) = reviewed {
            if !path.symlink_metadata()?.is_file()
                || read_settings(path)? != original
                || super::portfolio::pricing_preview(None, key, &original, &profile)? != inputs
            {
                return Err("invoice settings or evidence changed; preview pricing again".into());
            }
        }
        if matches!(setting.as_str(), "18" | "19")
            && !first_report
            && profile.requires_directory_check()
        {
            super::portfolio::check_directory(&profile)?;
        }
        let reader = first_report
            .then(|| super::directory_reader::check_first_report(&profile))
            .transpose()?;
        if super::check_edition_settings(key, &profile, existing_conflict)? != required {
            return Err("edition requirements changed; review subscription settings again".into());
        }
        let backup = backup_and_save(path, &original, Some(&updated))?;
        writeln!(ui.out, "Saved. Original profile: {}", backup.display())?;
        if let Some(command) = reader {
            writeln!(
                ui.out,
                "Collect the first report with task 20, {command}, profile {key}. Choose :saved for the output path. Then run `seatwise app ownership {key} --saved-direct`."
            )?;
        }
    }
    Ok(())
}

pub(super) fn copy_first_inventory(
    ui: &mut Terminal<'_>,
    key: &str,
    profile: &Profile,
) -> Result<()> {
    writeln!(
        ui.out,
        "The copy will include every column, even those not used in the audit. Use a trusted CSV without secrets."
    )?;
    let prompt = if profile.config.is_some() {
        "Original Figma People CSV to copy (Enter to cancel):"
    } else {
        "Complete mapped inventory CSV to copy (Enter to cancel):"
    };
    let Some(path) = super::prompt_file(ui, prompt, None)? else {
        return Ok(());
    };
    let Some(date) = crate::cli::prompt_export_date(ui, true)? else {
        return Ok(());
    };
    let read = || crate::cli::managed::read_artifact(&path, "inventory CSV", 64);
    let bytes = read()?;
    let message = first_inventory(ui, key, profile, &bytes, date, || {
        if read()? != bytes {
            return Err("inventory changed since preview; check the original CSV again".into());
        }
        Ok(())
    })?;
    writeln!(ui.out, "{message}")?;
    Ok(())
}

pub(super) fn first_inventory_target(
    key: &str,
    profile: &Profile,
    date: jiff::civil::Date,
) -> Result<(PathBuf, super::portfolio::Coverage)> {
    if profile.inventory_source().is_some() {
        return Err("the profile must have no saved inventory or inbox".into());
    }
    let settings = super::path(key)?;
    let root = Path::new(super::ROOT);
    if !root.symlink_metadata()?.is_dir() || !settings.symlink_metadata()?.is_file() {
        return Err("use a regular profile in a private seatwise.d directory, not links".into());
    }
    let name = format!("inventory.{key}.{date}.csv");
    let path = root.join(&name);
    if path.try_exists()? || path.is_symlink() {
        return Err(
            "first inventory file already exists; verify it or choose another output".into(),
        );
    }
    let directory = root.canonicalize()?;
    let mut coverage = super::portfolio::Coverage::default();
    // FigmaAudit registers its effective tenant when it reads the policy.
    if profile.policy.is_some() {
        coverage.check_subscription(profile, profile.account.as_deref())?;
    }
    for (other_key, other) in super::profiles()? {
        if other_key == key {
            super::check_collection_profile(Some(profile), &other)?;
            continue;
        }
        if super::portfolio::delivery::reserves_csv(&other, &directory, &name)? {
            return Err("first inventory path is already configured on another profile".into());
        }
        if profile.scope().shares_edition_account(other.scope()) {
            coverage.check_sibling_edition(&other, date)?;
        } else if other.application == profile.application {
            if other.config.is_some() {
                figma::include_other(&mut coverage, &other, true)?;
            } else {
                coverage.check_subscription(&other, other.account.as_deref())?;
            }
        }
    }
    Ok((path, coverage))
}

pub(super) fn first_inventory(
    ui: &mut Terminal<'_>,
    key: &str,
    selected: &Profile,
    bytes: &[u8],
    date: jiff::civil::Date,
    recheck: impl FnOnce() -> Result<()>,
) -> Result<String> {
    let (csv, mut coverage) = first_inventory_target(key, selected, date)?;
    let settings = super::path(key)?;
    let original = read_settings(&settings)?;
    let mut profile = super::parse_profile(key, &original)?;
    super::check_collection_profile(Some(selected), &profile)?;
    profile.csv = Some(csv.clone());
    profile.as_of = Some(date.to_string());
    profile.validate()?;
    let updated = super::encode_settings(&profile)?;
    let evaluate = |coverage: &mut super::portfolio::Coverage,
                    display: Option<&mut Terminal<'_>>|
     -> Result<String> {
        if profile.config.is_some() {
            figma::preview(display, key, &profile, &csv, date, bytes, coverage)
        } else if let Some(ui) = display {
            profile.check_mapped_headers(bytes)?;
            let (_, evaluation) = super::audit_summary(ui, &profile, bytes, date, coverage)?;
            Ok(evaluation.id)
        } else {
            Ok(super::evaluate_bytes(&profile, bytes, date, coverage)?.id)
        }
    };
    let preview = evaluate(&mut coverage, Some(ui))?;
    writeln!(
        ui.out,
        "Save the complete private inventory to {} for {key} ({date} UTC). This is a fixed CSV, not a daily inbox. Original formatting and comments stay in the backup.",
        csv.display()
    )?;
    if !ui.confirm(
        "Create the CSV, back up the profile and use this inventory for audits?",
        false,
    )? {
        return Ok("Cancelled. No files or settings changed.".into());
    }
    recheck()?;
    let (_, mut current) = first_inventory_target(key, selected, date)?;
    if read_settings(&settings)? != original {
        return Err("settings changed since preview; review the source again".into());
    }
    if preview != evaluate(&mut current, None)? {
        return Err("audit evidence changed since preview; review the source again".into());
    }
    // Leave no new inventory behind if the guarded profile update fails.
    let backup = write_private_file(&csv, "first inventory", |mut file| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        backup_and_save(&settings, &original, Some(&updated))
    })?;
    Ok(format!(
        "Saved first inventory for {key}. Original profile: {}. Use 3 for a portfolio audit. Recheck settings and freshness before scheduling. No licenses changed.",
        backup.display()
    ))
}

/// Keep a private copy of the exact original, including when retiring an agreement.
pub(super) fn backup_and_save(
    path: &Path,
    original: &str,
    updated: Option<&str>,
) -> Result<PathBuf> {
    let staging = path.with_extension("toml.tmp");
    let backup = path.with_extension(format!("{}.bak", jiff::Timestamp::now().as_nanosecond()));
    write_private_file(&staging, "staged settings", |mut file| {
        if let Some(text) = updated {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        drop(file);
        write_private_file(&backup, "settings backup", |mut file| {
            file.write_all(original.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })?;
        if !path.symlink_metadata()?.is_file() || read_settings(path)? != original {
            return Err("settings changed during editing; reload before retrying".into());
        }
        if updated.is_some() {
            fs::rename(&staging, path)?;
        } else {
            fs::remove_file(path)?;
            fs::remove_file(&staging)?;
        }
        Ok(backup)
    })
}

fn figma_sources(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<()> {
    writeln!(
        ui.out,
        "A saved directory requires a verified Figma ID for every person on the People export date."
    )?;
    let directory = ui.prompt(if profile.figma_directory.is_some() {
        "Directory CSV path (Enter to keep settings, - to remove both requirements):"
    } else {
        "Independent directory CSV path (Enter to skip):"
    })?;
    if directory.is_empty() {
        return Ok(());
    }
    if directory == "-" {
        if profile.figma_directory.is_some()
            && ui.confirm(
                "Stop requiring saved Figma evidence, including for scheduled audits?",
                false,
            )?
        {
            profile.figma_directory = None;
            profile.figma_activity = None;
        }
        return Ok(());
    }
    let path = profile.config.as_deref().ok_or("missing Figma policy")?;
    let config = super::figma_config(path, profile.account.as_deref())?;
    if config.activity_org_id.is_some() || profile.figma_activity.is_some() {
        let activity = ui.prompt(if profile.figma_activity.is_some() {
            "Activity Logs JSON path (Enter to keep current setting, - for directory only):"
        } else {
            "Activity Logs JSON path (Enter for directory only):"
        })?;
        match activity.as_str() {
            "" => {}
            "-" => {
                if profile.figma_activity.is_some()
                    && !ui.confirm("Stop requiring file activity evidence?", false)?
                {
                    return Ok(());
                }
                profile.figma_activity = None;
            }
            _ => profile.figma_activity = Some(activity.into()),
        }
        if profile.figma_activity.is_some() && config.activity_org_id.is_none() {
            return Err("restore the Enterprise activity_org_id or explicitly remove the saved extract requirement".into());
        }
    }
    if super::figma_tenant(&config, profile.account.as_deref())?.is_none() {
        let tenant = ui.prompt("Figma tenant ID for scheduled identity checks, not the Activity Logs org ID (Enter to skip):")?;
        if !tenant.is_empty() {
            if !crate::config::valid_figma_id(&tenant) {
                return Err("use the numeric Figma tenant ID without leading zeros".into());
            }
            profile.account = Some(tenant);
        }
    }
    profile.figma_directory = Some(directory.into());
    Ok(())
}

fn source(ui: &mut Terminal<'_>, profile: &mut Profile) -> Result<bool> {
    let csv = if profile.policy.is_some() {
        loop {
            let path = ui.prompt("Complete inventory CSV path, :inbox for daily deliveries or ? for source requirements (Enter to skip):")?;
            if path != "?" {
                break path;
            }
            if let Some(source) = super::choose_roster(ui, &profile.sources()?)? {
                if source.kind != crate::apps::SourceKind::Mapped {
                    writeln!(
                        ui.out,
                        "Use task 13 to combine this roster with activity or license evidence. Only enter the completed CSV here."
                    )?;
                }
            }
        }
    } else {
        ui.prompt("Inventory CSV path or :inbox for daily deliveries (Enter to skip):")?
    };
    if csv == ":inbox" {
        writeln!(
            ui.out,
            "Use a separate private directory for this subscription. Audits pick the newest people-YYYY-MM-DD.csv from today or yesterday UTC."
        )?;
        let dir = loop {
            let dir = ui.prompt("Existing trusted inbox directory (Enter to cancel):")?;
            if dir.is_empty() {
                return Ok(false);
            }
            let dir = PathBuf::from(dir);
            match crate::cli::activity::latest_delivery(&dir, crate::people::today()) {
                Ok(_) => break dir,
                Err(error) => writeln!(ui.out, "Cannot use this inbox: {error}")?,
            }
        };
        profile.inbox = Some(dir);
        profile.csv = None;
        profile.as_of = None;
    } else if !csv.is_empty() {
        let path = if profile.config.is_some() && !Path::new(&csv).is_file() {
            let Some(file) = super::prompt_file(
                ui,
                "File unavailable. Choose an existing People CSV (Enter to cancel):",
                None,
            )?
            else {
                return Ok(false);
            };
            file
        } else {
            PathBuf::from(csv)
        };
        let Some(date) = crate::cli::prompt_export_date(ui, true)? else {
            return Ok(false);
        };
        profile.csv = Some(path);
        profile.as_of = Some(date.to_string());
        profile.inbox = None;
    }
    Ok(true)
}

fn rules(
    ui: &mut Terminal<'_>,
    p: &mut Policy,
    app: &Application,
    inventory: Option<&mapping::Inventory>,
) -> Result<()> {
    let manual = app
        .manual_policy(&p.plan)
        .ok_or("use the Figma People workflow instead")?;
    let mut changed = BTreeSet::new();
    for (name, rule) in &p.licenses {
        writeln!(
            ui.out,
            "  {name}: {:?} | target: {} | premium: {}",
            rule.inactive,
            rule.target.as_deref().unwrap_or("-"),
            rule.premium_activity.as_deref().unwrap_or("-")
        )?;
    }
    loop {
        let key = ui.prompt("License key to configure (Enter to finish):")?;
        if key.is_empty() {
            break;
        }
        if !valid_key(&key) || changed.contains(&key) {
            return Err("use distinct lowercase license keys".into());
        }
        if p.licenses.contains_key(&key)
            && !ui.confirm("Replace the proposal, destination and premium column? Keep bundle and base requirements.", false)?
        {
            continue;
        }
        let choices = manual
            .for_license(&key)
            .map(|o| o.action.key())
            .collect::<Vec<_>>();
        let value = ui.prompt(&format!(
            "Inactive proposal ({}) [keep]:",
            choices.join(", ")
        ))?;
        let value = if value.is_empty() { "keep" } else { &value };
        let option = manual
            .for_license(&key)
            .find(|o| o.action.key() == value)
            .ok_or("choose an available proposal for this plan and license")?;
        let inactive = option.action;
        let mut rule = Rule::new(inactive);
        if inactive == Action::Downgrade {
            let target = if let Some(required) = option.target {
                let selected = ui.prompt(&format!("Destination must be {required} (configure it separately with keep) [{required}]:"))?;
                if !selected.is_empty() && selected != required {
                    return Err("destination not allowed for this plan and license".into());
                }
                required.to_owned()
            } else {
                ui.prompt("Destination key (configure it separately with keep):")?
            };
            rule.target = Some(target);
        }
        if let Some(inventory) = inventory {
            inventory.tier_activity(ui, &key, &mut rule)?;
        } else if matches!(inactive, Action::Downgrade | Action::Review)
            && app.fixed_signals(&p.plan).is_none()
        {
            let premium = ui.prompt("Last premium use date column (Enter to skip):")?;
            if !premium.is_empty() {
                rule.premium_activity = Some(premium);
            }
        }
        if let Some(original) = p.licenses.remove(&key) {
            rule.bundled_activity = original.bundled_activity;
            rule.requires = original.requires;
        }
        changed.insert(key.clone());
        p.licenses.insert(key, rule);
    }
    Ok(())
}

fn pricing(
    ui: &mut Terminal<'_>,
    app: &Application,
    policy: &Policy,
    shared_currency: Option<&str>,
    inventory: Option<&mapping::Inventory>,
) -> Result<Contract> {
    let currency = if let Some(code) = shared_currency {
        ui.step(&format!(
            "Prices in {code}. The agreement sets the spending floor and fixed fee."
        ))?;
        code.to_owned()
    } else {
        ui.prompt("Three-letter currency code:")?
            .to_ascii_uppercase()
    };
    let hubspot = app.id == "hubspot";
    let mural = app.id == "mural";
    let workplace = crate::apps::zoom_workplace(app.id, &policy.plan);
    let business = app.id == "onepassword";
    let zendesk = app.id == "zendesk";
    let freshdesk = app.id == "freshdesk";
    let membership = matches!(app.id, "linear" | "calendly");
    if app.id == "linear" {
        ui.step("Price each unsuspended user, including guests. Use a monthly equivalent, not prorated credits.")?;
    } else if app.id == "calendly" {
        ui.step("Enter purchased seats, including owners and admins. Pending invitations block estimates.")?;
    } else if freshdesk {
        ui.step("Enter purchased full-time agent seats only. Exclude occasional day passes, service accounts and add-ons.")?;
    } else if zendesk {
        ui.step("Enter purchased agent seats, not just seats used. Suspended agents still occupy seats.")?;
    } else if workplace {
        if !policy.licenses.contains_key("licensed") || !policy.licenses.contains_key("basic") {
            return Err(
                "configure both licensed and basic rules before pricing Zoom Workplace".into(),
            );
        }
        if !ui.confirm(
            "Does this prepaid contract allow uncapped Meetings Basic permissions at no extra cost?",
            false,
        )? {
            return Err("leave Zoom Workplace unpriced until Basic terms are confirmed".into());
        }
        ui.step("Enter prepaid Workplace stock and the actual minimum at renewal.")?;
    } else if mural {
        if shared_currency.is_some()
            || !policy.licenses.contains_key("full")
            || !policy.licenses.contains_key("limited")
        {
            return Err("price Mural separately with both full and limited rules".into());
        }
        ui.step("Use only confirmed prepaid Full licenses with Limited Members covered without a cap. Enter the platform fee separately.")?;
    } else if hubspot {
        ui.step("HubSpot uses prepaid stock. Include contracted minimums. Releasing a seat does not lower the current bill.")?;
    } else if business {
        if !policy.licenses.contains_key("guest") || !policy.licenses.contains_key("member") {
            return Err("configure both 1Password member and guest rules before pricing".into());
        }
        ui.step("Standard 1Password Business: each member is charged. Enter the guest rate for guests beyond the 20 included. Use monthly equivalents, not prorated amounts.")?;
    }
    let model = match app.pricing_models(&policy.plan) {
        [] => return Err("no pricing for this application and plan".into()),
        [model] => *model,
        _ => match ui
            .prompt("Billing model (prepaid or per_assignment):")?
            .as_str()
        {
            "prepaid" => BillingModel::Prepaid,
            "per_assignment" => BillingModel::PerAssignment,
            _ => return Err("unknown billing model".into()),
        },
    };
    let discount_bps = number(ui, "Discount in basis points", Some(0), 0..=10000)? as u16;
    let fixed_monthly_cents = if shared_currency.is_some() {
        0
    } else if mural {
        number(ui, "Monthly platform fee in hundredths", None, 1..=u32::MAX)?
    } else {
        number(ui, "Fixed monthly fee in hundredths", Some(0), 0..=u32::MAX)?
    };
    let mut tiers = BTreeMap::new();
    for key in policy.licenses.keys() {
        ui.step(&format!("Terms / {key}"))?;
        if let Some(count) = inventory.and_then(|source| source.assigned(key)) {
            writeln!(
                ui.out,
                "  {count} assigned in the CSV. Use the contract for purchased quantities and limits."
            )?;
        }
        if let Some(tier) = tier_terms(ui, app, policy, key, model)? {
            tiers.insert(key.clone(), tier);
        }
    }
    let mut contract = Contract {
        currency,
        model,
        discount_bps,
        fixed_monthly_cents,
        minimum_monthly_cents: 0,
        commitment: None,
        proration: None,
        true_up: None,
        tiers,
        meters: BTreeMap::new(),
    };
    let options = if membership && shared_currency.is_some() {
        "Configure volume bands?"
    } else if membership {
        "Configure spend floor, volume bands or forecast growth?"
    } else if shared_currency.is_some() {
        "Configure tier commitments, included seats or volume bands?"
    } else {
        "Configure spend floor, shared commitments, included seats, proration, volume bands or forecast growth?"
    };
    if ui.confirm(options, false)? {
        advanced(
            ui,
            &mut contract,
            business || membership,
            shared_currency.is_some(),
        )?;
    }
    contract.validate()?;
    Ok(contract)
}

fn tier_terms(
    ui: &mut Terminal<'_>,
    app: &Application,
    policy: &Policy,
    key: &str,
    model: BillingModel,
) -> Result<Option<Tier>> {
    let hubspot = app.id == "hubspot";
    let mural = app.id == "mural";
    let workplace = crate::apps::zoom_workplace(app.id, &policy.plan);
    let business = app.id == "onepassword";
    let membership = matches!(app.id, "linear" | "calendly");
    let view_only = hubspot && key == "view-only";
    let limited = mural && key == "limited";
    let basic = workplace && key == "basic";
    if hubspot
        && !view_only
        && !ui.confirm(
            &format!("Does this subscription include {key} seats?"),
            false,
        )?
    {
        return Ok(None);
    }
    let monthly_cents = if basic {
        ui.step("Meetings Basic has no additional charge or purchased stock.")?;
        0
    } else if limited {
        ui.step("Limited Members are covered by the platform fee.")?;
        0
    } else if view_only {
        ui.step("View-Only is free and unlimited.")?;
        0
    } else {
        number(
            ui,
            "Monthly unit price in hundredths",
            None,
            u32::from(business || membership || mural || workplace)..=u32::MAX,
        )?
    };
    let unlimited = view_only
        || limited
        || basic
        || (!matches!(app.id, "hubspot" | "zendesk" | "freshdesk")
            && model == BillingModel::Prepaid
            && monthly_cents == 0
            && ui.confirm(
                "Is this a free unlimited tier with no purchased stock?",
                false,
            )?);
    let purchased = if model == BillingModel::Prepaid && !unlimited {
        Some(number(
            ui,
            "Purchased",
            None,
            u32::from(workplace)..=u32::MAX,
        )?)
    } else {
        None
    };
    let included =
        (business && key == "guest").then_some(crate::apps::onepassword::INCLUDED_GUESTS);
    let minimum = if unlimited || business {
        0
    } else {
        number(
            ui,
            "Minimum commitment",
            (!workplace).then_some(0),
            u32::from(workplace)..=purchased.unwrap_or(u32::MAX),
        )?
    };
    let maximum = if !unlimited && ui.confirm("Is there an allocation cap?", false)? {
        Some(number(
            ui,
            "Maximum seats",
            None,
            purchased.or(included).unwrap_or(minimum)..=u32::MAX,
        )?)
    } else {
        None
    };
    Ok(Some(Tier {
        monthly_cents,
        included,
        unlimited,
        bands: vec![],
        planned_additions: 0,
        purchased,
        minimum,
        maximum,
        access_loss_releases_license: false,
    }))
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

fn advanced(
    ui: &mut Terminal<'_>,
    contract: &mut Contract,
    fixed_allowances: bool,
    shared: bool,
) -> Result<()> {
    if !shared {
        contract.minimum_monthly_cents = number(
            ui,
            "Minimum monthly seat charge after discount in hundredths",
            Some(0),
            0..=u32::MAX,
        )?;
    }
    if !shared
        && contract.model == BillingModel::Prepaid
        && ui.confirm("Prorate this cycle's top-ups?", false)?
    {
        let period_days = number(ui, "Days in the billing cycle", None, 1..=31)?;
        contract.proration = Some(Proration {
            period_days,
            remaining_days: number(ui, "Billable days remaining", None, 0..=period_days)?,
        });
    }
    for (key, tier) in &mut contract.tiers {
        if tier.unlimited {
            continue;
        }
        ui.step(&format!("Forecast and marginal rates / {key}"))?;
        if !fixed_allowances
            && contract.model == BillingModel::PerAssignment
            && tier.minimum == 0
            && tier.monthly_cents > 0
            && tier.included.is_none()
        {
            let count = number(
                ui,
                "Assignments included before charges start",
                Some(0),
                0..=tier.maximum.unwrap_or(u32::MAX),
            )?;
            tier.included = (count > 0).then_some(count);
        }
        if !shared {
            tier.planned_additions = number(
                ui,
                "Planned additional seats",
                Some(0),
                0..=tier.maximum.unwrap_or(u32::MAX),
            )?;
        }
        let mut start = 0;
        let mut price = tier.monthly_cents;
        while price > 0
            && start < u32::MAX
            && ui.confirm("Add a lower rate for additional units?", false)?
        {
            start = number(
                ui,
                "Apply after this many chargeable units",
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
    if can_share_commitment(contract)
        && ui.confirm("Set a combined seat minimum or cap across tiers?", false)?
    {
        commitment(ui, contract)?;
    }
    Ok(())
}

fn can_share_commitment(contract: &Contract) -> bool {
    contract
        .tiers
        .values()
        .filter(|t| !t.unlimited && t.included.is_none())
        .nth(1)
        .is_some()
}

fn commitment(ui: &mut Terminal<'_>, contract: &mut Contract) -> Result<()> {
    writeln!(
        ui.out,
        "Pricing tiers: {}",
        contract
            .tiers
            .iter()
            .filter(|(_, t)| !t.unlimited && t.included.is_none())
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )?;
    prompt_commitment(ui, &mut contract.commitment, "before discount")
}

pub(super) fn prompt_commitment(
    ui: &mut Terminal<'_>,
    terms: &mut Option<Commitment>,
    rate_basis: &str,
) -> Result<()> {
    ui.step("Count billable seats including prepaid stock and top-ups. A shortfall fee adds no inventory.")?;
    let keys =
        ui.prompt("Participating tier keys, comma separated (Enter to cancel, - to clear):")?;
    match keys.as_str() {
        "" => return Ok(()),
        "-" => {
            *terms = None;
            return Ok(());
        }
        _ => {}
    }
    let minimum = number(ui, "Minimum combined quantity", Some(0), 0..=u32::MAX)?;
    let shortfall_monthly_cents = if minimum > 0 {
        number(
            ui,
            &format!("Monthly fee per missing seat in hundredths, {rate_basis}"),
            None,
            1..=u32::MAX,
        )?
    } else {
        0
    };
    let maximum = if minimum == 0 || ui.confirm("Is there a combined cap?", false)? {
        Some(number(
            ui,
            "Maximum combined quantity",
            None,
            minimum..=u32::MAX,
        )?)
    } else {
        None
    };
    *terms = Some(Commitment {
        tiers: keys.split(',').map(|key| key.trim().to_owned()).collect(),
        minimum,
        shortfall_monthly_cents,
        maximum,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_inventory_requirements_leave_the_saved_source_unchanged() {
        let mut profile =
            Profile::parse("training", include_str!("../../../examples/custom.toml")).unwrap();
        let original = toml::to_string(&profile).unwrap();
        let mut screen = Vec::new();
        source(
            &mut Terminal {
                input: Some(&mut &b"?\n0\n2\n?\n\n\n"[..]),
                out: &mut screen,
                color: false,
            },
            &mut profile,
        )
        .unwrap();
        let text = String::from_utf8(screen).unwrap();
        assert!(text.contains("Choose an available roster source."));
        assert!(text.contains("Omit last_login, last_use, last_premium from roster"));
        assert!(text.contains("Use task 13") && !text.contains("app fetch"));
        assert_eq!(toml::to_string(&profile).unwrap(), original);
    }

    #[test]
    fn guided_plan_comparison_does_not_overwrite_the_selection_or_guess_an_owner() {
        let mut screen = Vec::new();
        let mut input = &b"?\n?3\n?999\n\n999\n3\n0\ninvalid\n\nEntra\n0\n5\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        let app = crate::apps::find("cursor").unwrap();
        assert_eq!(
            choose_plan(&mut ui, app, "teams-x").unwrap().as_deref(),
            Some("teams-x")
        );
        assert_eq!(
            choose_plan(&mut ui, app, "unknown").unwrap().as_deref(),
            Some("enterprise")
        );
        assert_eq!(
            choose_plan(&mut ui, app, "enterprise").unwrap().as_deref(),
            Some("unknown")
        );
        assert_eq!(
            choose_owner(&mut ui, Owner::DirectScim).unwrap(),
            Owner::DirectScim
        );
        assert_eq!(choose_owner(&mut ui, Owner::Manual).unwrap(), Owner::Entra);
        assert_eq!(choose_owner(&mut ui, Owner::Manual).unwrap(), Owner::Entra);
        let text = String::from_utf8(screen).unwrap();
        assert!(
            text.contains("Choose a listed number") && text.contains("owner key [direct_scim]")
        );
        assert!(text.contains("Inspect a listed number") && text.contains("Cursor / enterprise"));
        assert!(text.contains("Native report: `app import --format cursor`"));
        assert!(
            text.contains("Dates: cursor supplies last_daily_activity; roster: last_paid_work")
        );
    }

    #[test]
    fn unlisted_editions_can_inspect_the_fallback_without_selecting_it() {
        let app = crate::apps::find("zoominfo").unwrap();
        let mut screen = Vec::new();
        let mut input = &b"?\n?0\n\n0\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        assert_eq!(
            choose_plan(&mut ui, app, "team").unwrap().as_deref(),
            Some("team")
        );
        assert_eq!(
            choose_plan(&mut ui, app, "team").unwrap().as_deref(),
            Some("unknown")
        );
        let text = String::from_utf8(screen).unwrap();
        assert_eq!(text.matches("ZoomInfo / unknown").count(), 2);
        assert!(text.contains("Usage Data CSV") && !text.contains("Reader prerequisites"));
    }

    #[test]
    fn subscription_previews_leave_no_policy_and_distinguish_reader_from_proposals() {
        let app = crate::apps::find("miro").unwrap();
        let mut profile = super::super::new_profile(app, "boards".into());
        let mut screen = Vec::new();
        let mut input = &b"?enterprise\n?Enterprise-FLP\n-\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        assert!(!configure(&mut ui, app, &mut profile).unwrap());
        assert!(profile.policy.is_none() && profile.account.is_none());
        let text = String::from_utf8(screen).unwrap();
        let (regular, flexible) = text.split_once("Miro / enterprise-flp | Manual").unwrap();
        assert!(regular.contains("Miro / enterprise | Keep only"));
        assert!(regular.contains("app fetch supplies last_miro_activity"));
        assert!(!regular.contains("downgrade full -> free-restricted"));
        assert!(flexible.contains("downgrade full -> free-restricted"));
        assert!(!text.contains("Who controls each license?"));
    }

    #[test]
    fn subscription_edits_require_confirmation_and_preserve_the_previous_file() {
        let directory = std::env::temp_dir().join(format!("seatwise-edit-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("training.toml");
        let original = include_str!("../../../examples/custom.toml");
        fs::write(&path, original).unwrap();
        let edit = |answers: &str| {
            edit_file(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                "training",
                &path,
            )
        };
        edit("5\npro\n2500\n\n\ny\n\n").unwrap();
        edit("12\nenterprise\n\n\n").unwrap();
        assert!(edit("12\nnot a plan\n").is_err());
        assert!(edit("14\npro, basic\n7\n501\nn\ny\n").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        edit("5\npro\n2500\n6\n1\ny\ny\n").unwrap();
        let updated = fs::read_to_string(&path).unwrap();
        let profile: Profile = toml::from_str(&updated).unwrap();
        profile.validate().unwrap();
        let terms = profile.contract.unwrap();
        assert_eq!(terms.tiers["pro"].purchased, Some(6));
        assert_eq!(terms.tiers["pro"].monthly_cents, 2500);
        assert_eq!(terms.tiers["basic"].monthly_cents, 500);
        let files = || {
            fs::read_dir(&directory)
                .unwrap()
                .map(|entry| entry.unwrap().path())
        };
        let backup = files().find(|p| p.extension().unwrap() == "bak").unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        let (_, pin) = super::super::parse_profile("training", original)
            .unwrap()
            .collector_spec()
            .unwrap();
        assert!(edit("16\nunreviewed\ny\n").is_err());
        edit(&format!("16\n{pin}\nn\n")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), updated);
        edit(&format!("16\n{pin}\ny\n")).unwrap();
        let pinned = fs::read_to_string(&path).unwrap();
        assert!(pinned.contains(&pin));
        assert!(edit("3\n120\n\n\ny\n").is_err());
        edit("16\n\n").unwrap();
        edit("16\ny\nn\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), pinned);
        edit("16\ny\ny\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), updated);
        assert!(backup_and_save(&path, original, Some("stale")).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), updated);
        assert!(!path.with_extension("toml.tmp").exists());
        assert!(edit("7\nbasic\n\npro\ny\n").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), updated);
        edit("7\npro\nmail, drive\ny\n").unwrap();
        let profile: Profile = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            profile.policy.unwrap().licenses["pro"].bundled_activity,
            ["mail", "drive"]
        );
        edit("8\n120\n\n180\n\n\n180\ny\n").unwrap();
        let profile: Profile = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let p = profile.policy.unwrap();
        assert_eq!(p.window_for("drive"), 120);
        assert_eq!(p.window_for("last_premium"), 180);
        assert_eq!(p.coverage_days, Some(180));
        edit("8\n-\n\n-\n\n\n-\ny\n").unwrap();
        let profile: Profile = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let p = profile.policy.unwrap();
        assert_eq!(p.required_days(), 90);
        assert_eq!(p.coverage_days, None);
        let before = fs::read_to_string(&path).unwrap();
        assert!(edit("9\nuser_id\n\n\n\n\n").is_err());
        assert!(edit("10\npro\ny\ndowngrade\nmissing\n\n\n").is_err());
        edit("10\npro\nn\n\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        edit("9\nPrincipal\nTier\nExempt\nStart\nUsed, Signed in\ny\n").unwrap();
        edit("10\npro\ny\nunassign\nextra\nremove_addon\n\ny\n").unwrap();
        let profile =
            super::super::parse_profile("training", &fs::read_to_string(&path).unwrap()).unwrap();
        let policy = profile.policy.as_ref().unwrap();
        assert_eq!(policy.licenses["pro"].bundled_activity, ["mail", "drive"]);
        let data = b"Principal,Tier,Exempt,Start,Used,Signed in,mail,drive\n\
            lee@example.com,pro,false,2024-01-01,2024-02-01,2024-02-01,2024-02-01,2024-02-01\n\
            jo@example.com,extra,true,2024-01-01,2024-02-01,2024-02-01,,\n";
        let findings = profile
            .scope()
            .evaluate(&data[..], policy, jiff::civil::date(2026, 1, 1), None)
            .unwrap();
        use crate::apps::evidence::Outcome;
        assert_eq!(findings[0].outcome, Outcome::Propose(Action::Unassign));
        assert_eq!(findings[1].outcome, Outcome::Keep);
        edit("14\npro, basic\n7\n500\ny\n8\n\ny\n").unwrap();
        let read_terms = || {
            super::super::parse_profile("training", &fs::read_to_string(&path).unwrap())
                .unwrap()
                .contract
                .unwrap()
                .commitment
        };
        assert_eq!(read_terms().unwrap().maximum, Some(8));
        edit("14\n-\n\ny\n").unwrap();
        assert!(read_terms().is_none());
        let before = fs::read_to_string(&path).unwrap();
        let expected = Profile::parse("training", &before).unwrap();
        assert_eq!(expected.unpriced_policy_tiers(), ["extra"]);
        assert!(edit("5\nunrelated\ny\n").is_err());
        edit("5\nextra\n\n").unwrap();
        edit("5\nextra\ny\n700\n2\n1\ny\n5\n\nn\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        edit("5\nextra\ny\n700\n2\n1\ny\n5\n\ny\n").unwrap();
        let mut repaired = Profile::parse("training", &fs::read_to_string(&path).unwrap()).unwrap();
        assert!(repaired.unpriced_policy_tiers().is_empty());
        let added = repaired
            .contract
            .as_mut()
            .unwrap()
            .tiers
            .remove("extra")
            .unwrap();
        assert_eq!((added.monthly_cents, added.purchased), (700, Some(2)));
        assert_eq!((added.minimum, added.maximum), (1, Some(5)));
        assert!(!added.access_loss_releases_license);
        assert_eq!(
            toml::to_string(&repaired).unwrap(),
            toml::to_string(&expected).unwrap()
        );
        for file in files() {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn saved_roster_edits_require_confirmation_and_preserve_the_backup() {
        let dir = std::env::temp_dir().join(format!("seatwise-roster-edit-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("training.toml");
        let original = format!(
            "account='test'\n{}",
            include_str!("../../../examples/custom.toml")
        );
        fs::write(&path, &original).unwrap();
        let edit = |answers: &str| {
            edit_file(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                "training",
                &path,
            )
        };
        let pin = "ab".repeat(32);
        edit("21\n\n").unwrap();
        assert!(edit("21\ninvalid\ny\n").is_err());
        edit(&format!("21\n{pin}\n\n")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        edit(&format!("21\n{pin}\ny\n")).unwrap();
        let pinned = fs::read_to_string(&path).unwrap();
        assert!(pinned.contains(&pin));
        let files = || {
            fs::read_dir(&dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
        };
        assert!(files().any(|p| fs::read_to_string(p).unwrap() == original));
        edit("21\n-\n\n").unwrap();
        edit("21\n-\ny\n\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), pinned);
        edit("21\n-\ny\ny\n").unwrap();
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("scheduled_roster_sha256")
        );
        assert!(files().any(|p| fs::read_to_string(p).unwrap() == pinned));
        for file in files() {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn switching_to_an_inbox_replaces_both_csv_settings_only_after_confirmation() {
        let dir = std::env::temp_dir().join(format!("seatwise-inbox-edit-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("training.toml");
        let original = include_str!("../../../examples/custom.toml");
        fs::write(&path, original).unwrap();
        let edit = |answers: &str| {
            edit_file(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                "training",
                &path,
            )
        };
        let inbox = format!("1\n:inbox\n{}\n", dir.display());
        edit("1\n:inbox\nmissing-directory\n\n").unwrap();
        edit("1\nnew.csv\nnot-a-date\n9999-01-01\n\n").unwrap();
        edit(&format!("{inbox}\n")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        edit(&format!("{inbox}y\n")).unwrap();
        let read = || {
            super::super::parse_profile("training", &fs::read_to_string(&path).unwrap()).unwrap()
        };
        let saved = read();
        assert_eq!(saved.inbox.as_deref(), Some(dir.as_path()));
        assert!(saved.csv.is_none() && saved.as_of.is_none());
        let backup = fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().path())
            .find(|p| p.extension().is_some_and(|ext| ext == "bak"))
            .unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), original);
        edit("17\nyesterday\n\n").unwrap();
        assert!(read().scheduled_day.is_none());
        edit("17\nyesterday\ny\n").unwrap();
        edit("1\nnew.csv\n2020-02-31\n9999-01-01\n2020-01-01\ny\n").unwrap();
        let updated = read();
        assert_eq!(updated.csv.as_deref(), Some(Path::new("new.csv")));
        assert_eq!(updated.as_of.as_deref(), Some("2020-01-01"));
        assert!(updated.inbox.is_none());
        assert_eq!(
            updated.scheduled_day,
            Some(crate::people::ScheduledDay::Yesterday)
        );
        edit("17\neither\ny\n").unwrap();
        assert!(read().scheduled_day.is_none());
        for file in fs::read_dir(&dir).unwrap() {
            fs::remove_file(file.unwrap().path()).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn wizard_offers_only_the_manual_choices_for_the_current_entitlement() {
        let configure = |application: &str, plan: &str, answers: &str| {
            let app = crate::apps::find(application).unwrap();
            let mut p = Policy {
                plan: plan.into(),
                ..Policy::default()
            };
            let mut out = Vec::new();
            let result = rules(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut out,
                    color: false,
                },
                &mut p,
                app,
                None,
            );
            (result, p, String::from_utf8(out).unwrap())
        };
        let (status, _, prompt) = configure("notion", "enterprise", "guest\nremove_access\n\n");
        assert!(status.is_err() && prompt.contains("proposal (keep)"));
        let (status, p, prompt) = configure("notion", "enterprise", "member\nremove_access\n\n");
        assert!(status.is_ok() && prompt.contains("proposal (keep, remove_access)"));
        assert_eq!(p.licenses["member"].inactive, Action::RemoveAccess);
        let (status, p, _) = configure("claude", "team", "premium\ndowngrade\n\n\nstandard\n\n\n");
        status.unwrap();
        assert_eq!(p.licenses["premium"].target.as_deref(), Some("standard"));
        assert!(
            configure("claude", "team", "premium\ndowngrade\nfree\n\n\n")
                .0
                .is_err()
        );
        assert!(
            configure("claude", "unknown", "premium\nremove_access\n\n")
                .0
                .is_err()
        );
        let (status, p, _) = configure(
            "miro",
            "enterprise-flp",
            "full\ndowngrade\n\n\nfree-restricted\n\n\n",
        );
        status.unwrap();
        assert_eq!(
            p.licenses["full"].target.as_deref(),
            Some("free-restricted")
        );
        assert!(
            configure("miro", "enterprise", "full\ndowngrade\n\n")
                .0
                .is_err()
        );
    }

    #[test]
    fn plan_edits_recheck_rules_and_reader_eligibility_and_detach_old_evidence() {
        let edit = |text: &str, answers: &str| -> Result<Profile> {
            let mut profile = super::super::parse_profile("west", text)?;
            edit_plan(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                &mut profile,
            )?;
            profile.validate()?;
            Ok(profile)
        };
        let original = "version=1\napplication='jira'\nworkspace='west'\naccount='site'\n\
            inbox='old'\ngrants='grants.csv'\naccess_checks='checks.csv'\n\
            [policy]\nplan='standard'\ncoverage_days=120\nlicenses.user.inactive='remove_access'";
        assert!(edit(original, "free\n").is_err());
        assert!(edit(original, "unknown\n").is_err());
        let updated = edit(original, "premium\n180\n").unwrap();
        assert!(updated.inbox.is_none() && updated.access_checks.is_none());
        assert!(updated.grants.is_some());
        assert_eq!(updated.account.as_deref(), Some("site"));
        let p = updated.policy.unwrap();
        assert_eq!(p.coverage_days, Some(180));
        assert_eq!(p.licenses["user"].inactive, Action::RemoveAccess);
        let slack = "version=1\napplication='slack'\nworkspace='west'\naccount='T1'\n\
            [policy]\nplan='pro'\nsignals=['last_access','last_active']";
        assert!(edit(slack, "free\n").is_err());
        assert!(edit(slack, "?\nbusiness-plus\n").is_ok());
        assert_eq!(edit(slack, "?\n\n").unwrap().policy.unwrap().plan, "pro");
        assert_eq!(
            edit(slack, "?enterprise-plus\n-\n")
                .unwrap()
                .policy
                .unwrap()
                .plan,
            "pro"
        );
        let priced = include_str!("../../../examples/custom.toml");
        let updated = edit(priced, "enterprise\n\n").unwrap();
        assert!(updated.contract.is_none() && updated.renewal.is_none());
        assert!(updated.as_of.is_none() && updated.csv.is_none());
        assert!(edit(priced, "enterprise\ny\n").unwrap().contract.is_some());
        assert!(edit(priced, "\n").unwrap().csv.is_some());
    }

    #[test]
    fn replacement_uses_a_fresh_workspace_and_no_previous_assignments_or_rules() {
        let original = format!(
            "account='old'\ngrants='grants.csv'\naccess_checks='checks.csv'\n{}",
            include_str!("../../../examples/custom.toml")
        );
        let mut profile = super::super::parse_profile("training", &original).unwrap();
        let edit = |p: &mut Profile, answers: &str| {
            rebind(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                "training",
                p,
                &[],
            )
        };
        edit(&mut profile, "\n").unwrap();
        assert!(edit(&mut profile, "sample\n").is_err());
        let setup = "fresh\nteam\n\n\n\n\n\n\nOLD\n\n\n\n";
        assert!(edit(&mut profile, setup).is_err());
        assert!(edit(&mut profile, &setup.replace("OLD", "bad/account")).is_err());
        assert!(profile.csv.is_some() && profile.contract.is_some());
        edit(&mut profile, &setup.replace("OLD", "new")).unwrap();
        assert_eq!(profile.workspace, "fresh");
        assert_eq!(profile.account.as_deref(), Some("new"));
        assert!(profile.csv.is_none() && profile.as_of.is_none() && profile.inbox.is_none());
        assert!(profile.contract.is_none() && profile.usage.is_none() && profile.renewal.is_none());
        assert!(profile.grants.is_none() && profile.access_checks.is_none());
        let policy = profile.policy.as_ref().unwrap();
        assert!(policy.licenses.is_empty() && policy.coverage_days.is_none());
        assert_eq!(policy.signals, ["last_active"]);
        let stale = b"account,email,license,protected,assigned_on,last_active\nold,lee@example.com,pro,false,2025-01-01,2026-07-01\n";
        assert!(
            profile
                .scope()
                .evaluate(&stale[..], policy, jiff::civil::date(2026, 12, 20), None)
                .is_err()
        );
    }

    #[test]
    fn changing_authority_requires_fresh_impact_evidence() {
        let mut profile = super::super::parse_profile(
            "west",
            "version=1\napplication='custom'\nworkspace='west'\n\
             grants='old.csv'\naccess_checks='old-impact.csv'\n\
             [policy]\nowner='okta'\ncoverage_days=90\nlicenses.pro.inactive='remove_access'",
        )
        .unwrap();
        let edit = |profile: &mut Profile, answers: &str| {
            edit_authority(
                &mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut Vec::new(),
                    color: false,
                },
                profile,
            )
            .unwrap();
            profile.validate().unwrap();
        };
        edit(&mut profile, "\n\n\n");
        assert_eq!(
            profile.access_checks.as_deref(),
            Some(Path::new("old-impact.csv"))
        );
        edit(&mut profile, "jumpcloud\n\n\n");
        assert!(profile.access_checks.is_none());
        assert!(matches!(profile.grants, Some(GrantSource::Flat(_))));
        edit(
            &mut profile,
            "\nassignments.csv\nmembers.csv\nlinks.csv\nnew-impact.csv\n",
        );
        assert_eq!(
            profile.access_checks.as_deref(),
            Some(Path::new("new-impact.csv"))
        );
        assert!(matches!(
            profile.grants,
            Some(GrantSource::Directory { group_links: Some(ref path), .. }) if path == Path::new("links.csv")
        ));
        edit(&mut profile, "\nroles.csv\nmembers.csv\n\n\n");
        assert!(matches!(
            profile.grants,
            Some(GrantSource::Directory {
                group_links: None,
                ..
            })
        ));
        assert!(profile.access_checks.is_none());
        edit(&mut profile, "\njoined.csv\n\n\n");
        assert!(profile.access_checks.is_none());
        edit(
            &mut profile,
            "hybrid\nroles.csv\nmembers.csv\n\nother.csv\n\n",
        );
        assert!(matches!(
            profile.grants,
            Some(GrantSource::Directory { flat: Some(FlatSource::Legacy(ref path)), .. }) if path == Path::new("other.csv")
        ));
        profile.account = Some("sample".into());
        edit(&mut profile, "\nroles.csv\nmembers.csv\n\nbound.csv\ny\n\n");
        assert!(profile.grants.as_ref().unwrap().bound());
        edit(
            &mut profile,
            "\n:inbox\ndaily\nroles.csv\nmembers.csv\nlinks.csv\nbound.csv\ny\nimpact.csv\n",
        );
        assert_eq!(profile.grant_inbox.as_deref(), Some(Path::new("daily")));
        assert!(profile.grants.as_ref().unwrap().bound());
        let saved = toml::to_string(&profile).unwrap();
        for answers in ["okta\n:inbox\n\n", "okta\n:inbox\nnew\n\n", "\n\n\n"] {
            edit(&mut profile, answers);
            assert_eq!(toml::to_string(&profile).unwrap(), saved);
        }
        edit(&mut profile, "\nfixed.csv\n\ny\n\n");
        assert!(profile.grant_inbox.is_none() && profile.access_checks.is_none());
    }

    #[test]
    fn freshdesk_pricing_asks_for_purchased_agent_seats_without_day_pass_charges() {
        let app = crate::apps::find("freshdesk").unwrap();
        let policy = app.recommended_policy_for("growth").unwrap();
        let mut answers = &b"USD\n0\n0\n2300\n6\n3\nn\nn\n"[..];
        let (terms, usage) = contract_terms(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut Vec::new(),
                color: false,
            },
            app,
            &policy,
            None,
            None,
        )
        .unwrap();
        assert_eq!(terms.model, BillingModel::Prepaid);
        assert_eq!(terms.tiers["full-time"].purchased, Some(6));
        assert_eq!(terms.tiers["full-time"].minimum, 3);
        assert!(terms.meters.is_empty() && usage.is_none());
    }

    #[test]
    fn onepassword_pricing_separates_member_charges_and_guest_overages() {
        let app = crate::apps::find("onepassword").unwrap();
        let policy = app.recommended_policy_for("business").unwrap();
        let mut answers = &b"USD\n0\n0\n300\nn\n800\nn\nn\n"[..];
        let mut out = Vec::new();
        let contract = pricing(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut out,
                color: false,
            },
            app,
            &policy,
            None,
            None,
        )
        .unwrap();
        assert_eq!(contract.model, BillingModel::PerAssignment);
        assert_eq!(contract.tiers["guest"].included, Some(20));
        assert_eq!(contract.tiers["guest"].monthly_cents, 300);
        assert_eq!(contract.tiers["member"].included, None);
        assert_eq!(contract.tiers["member"].monthly_cents, 800);
    }

    #[test]
    fn zoom_pricing_requires_confirmed_basic_terms_and_an_explicit_paid_minimum() {
        let app = crate::apps::find("zoom").unwrap();
        let policy = app.recommended_policy_for("pro-workplace").unwrap();
        let terms = |mut answers: &[u8]| {
            contract_terms(
                &mut Terminal {
                    input: Some(&mut answers),
                    out: &mut Vec::new(),
                    color: false,
                },
                app,
                &policy,
                None,
                None,
            )
        };
        assert!(
            terms(b"USD\nn\n")
                .unwrap_err()
                .to_string()
                .contains("unpriced")
        );
        let (contract, usage) = terms(b"USD\ny\n0\n0\n1600\n6\n3\nn\nn\n").unwrap();
        assert!(usage.is_none());
        assert!(contract.tiers["basic"].unlimited);
        assert_eq!(contract.tiers["licensed"].minimum, 3);
        assert_eq!(contract.tiers["licensed"].purchased, Some(6));
    }

    #[test]
    fn mural_prices_prepaid_full_licenses_without_charging_limited_members_again() {
        let app = crate::apps::find("mural").unwrap();
        let policy = app.recommended_policy_for("enterprise-tiered").unwrap();
        let mut answers = &b"USD\n0\n5000\n2000\n5\n3\nn\nn\n"[..];
        let mut out = Vec::new();
        let (contract, usage) = contract_terms(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut out,
                color: false,
            },
            app,
            &policy,
            None,
            None,
        )
        .unwrap();
        assert!(usage.is_none());
        assert_eq!(contract.fixed_monthly_cents, 5000);
        assert_eq!(contract.tiers["full"].purchased, Some(5));
        assert!(contract.tiers["limited"].unlimited);
    }

    #[test]
    fn hubspot_prices_only_confirmed_products_and_keeps_view_only_out_of_prepaid_stock() {
        let app = crate::apps::find("hubspot").unwrap();
        let policy = app.recommended_policy_for("professional-seats").unwrap();
        let mut answers = &b"USD\n0\n0\ny\n2500\n6\n2\nn\nn\ny\n4000\n3\n1\nn\nn\nn\n"[..];
        let mut out = Vec::new();
        let contract = pricing(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut out,
                color: false,
            },
            app,
            &policy,
            None,
            None,
        )
        .unwrap();
        assert_eq!(contract.model, BillingModel::Prepaid);
        assert_eq!(contract.tiers.len(), 3);
        assert_eq!(contract.tiers["core"].purchased, Some(6));
        assert_eq!(contract.tiers["sales"].purchased, Some(3));
        assert!(contract.tiers["view-only"].unlimited);
        assert_eq!(contract.tiers["view-only"].purchased, None);
        let mut profile = super::super::new_profile(app, "sales".into());
        profile.policy = Some(policy);
        profile.contract = Some(contract);
        profile.validate().unwrap();
        assert_eq!(profile.unpriced_policy_tiers(), ["revenue", "service"]);
    }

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
            crate::apps::find("custom").unwrap(),
            &p,
            None,
            None,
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
