//! Organization rosters with independent counts, not activity-report populations.

use std::collections::BTreeMap;

use jiff::civil::Date;

use super::{
    Application,
    contracts::Contract,
    evidence::{
        ClaudeEnterprise, CreativeCloud, IncidentResponse, Itsm, LastPass, Marketo, Microsoft365,
        Observation,
    },
    reports::microsoft_licenses,
};
use crate::audit::recent;

pub(super) const ADOBE: &[&str] = &["teams-pro", "enterprise-named"];
pub(super) const LINEAR: &[&str] = &["free", "basic", "business", "enterprise"];
pub(super) const CLICKUP: &[&str] = &["enterprise", "max"];
pub(super) const CURSOR: &[&str] = &["teams-legacy", "teams-x", "enterprise"];
pub(super) const GITHUB: &[&str] = &["cloud-personal", "cloud-managed"];
pub(super) const GREENHOUSE: &[&str] = &["core", "plus", "pro"];
pub(super) const LEVER: &[&str] = &["basic", "levertrm", "levertrm-enterprise"];
pub(super) const LASTPASS: &[&str] = &["teams", "business", "business-max"];
pub(super) const DATADOG_SKU: &str = "incident_response";
pub(super) const INTERCOM: &[&str] = &["essential", "advanced", "expert"];
pub(super) const JETBRAINS: &[&str] = &["idea-ultimate"];
pub(super) const IDEA_PRODUCT: &str = "II";
pub(super) const MAILCHIMP: &[&str] = &["free", "essentials", "standard", "premium"];
pub(super) const MARKETO: &[&str] = &["select", "prime", "ultimate"];
pub(super) const SALESLOFT: &[&str] = &["advanced", "premier"];
pub(super) const SEMRUSH_ONE: &[&str] = &["one-starter", "one-pro-plus", "one-advanced"];
pub(super) const SLACK_FAIR: &[&str] = &["pro-fair", "business-plus-fair"];
pub(super) const NAVIGATOR: &[&str] = &["advanced", "advanced-plus"];
pub(super) const DOCUSIGN: &[&str] = &["standard", "business-pro"];
pub(super) const ASANA: &[&str] = &[
    "personal",
    "starter",
    "advanced",
    "enterprise",
    "enterprise-compliance",
    "enterprise-plus",
];
pub(super) const MONDAY: &[&str] = &["free", "basic", "standard", "pro", "enterprise"];
pub(super) const CALENDLY: &[&str] = &[
    "free",
    "professional",
    "standard",
    "standard-plus",
    "teams",
    "teams-plus",
    "enterprise",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Membership {
    Adobe,
    Apollo,
    AirtableWorkspace,
    AirtableOrganization,
    Linear,
    Calendly,
    Canva,
    Claude,
    Clickup,
    Cursor,
    Datadog,
    Docusign,
    Github,
    Gong,
    Greenhouse,
    Intercom,
    Itsm,
    Jetbrains,
    LastPass,
    Lever,
    Lucid,
    Mailchimp,
    Marketo,
    Microsoft365,
    Recruiter,
    Salesloft,
    Semrush,
    Slack,
    SlackEnterprise,
    Navigator,
    Monday,
    Asana,
    Postman,
}

// The monday.com calendar day has no offset. Its earliest and latest possible
// UTC dates must give the same answer, including at assignment boundaries.
pub(super) fn unambiguous_day(day: Date, assigned: Option<Date>, as_of: Date, window: u32) -> bool {
    let (Ok(first), Ok(last)) = (day.yesterday(), day.tomorrow()) else {
        return false;
    };
    assigned.is_none_or(|start| first >= start)
        && recent(first, as_of, window) == recent(last.min(as_of), as_of, window)
}

impl Membership {
    pub(super) fn airtable_prefix(self) -> Option<&'static str> {
        match self {
            Self::AirtableWorkspace => Some("wsp"),
            Self::AirtableOrganization => Some("ent"),
            _ => None,
        }
    }

    pub(super) fn for_plan(application: &str, plan: &str) -> Option<Self> {
        match (application, plan) {
            ("microsoft-365", _) if microsoft_licenses::sku(plan).is_some() => {
                Some(Self::Microsoft365)
            }
            ("adobe-creative-cloud", _) if ADOBE.contains(&plan) => Some(Self::Adobe),
            ("apollo", "organization") => Some(Self::Apollo),
            ("canva", "enterprise") => Some(Self::Canva),
            ("claude", "enterprise-usage") => Some(Self::Claude),
            ("lucidchart", "enterprise-suite") => Some(Self::Lucid),
            ("slack", _) if SLACK_FAIR.contains(&plan) => Some(Self::Slack),
            ("slack", "enterprise-plus") => Some(Self::SlackEnterprise),
            ("gong", "foundation") => Some(Self::Gong),
            ("greenhouse", _) if GREENHOUSE.contains(&plan) => Some(Self::Greenhouse),
            ("lever", _) if LEVER.contains(&plan) => Some(Self::Lever),
            ("lastpass", _) if LASTPASS.contains(&plan) => Some(Self::LastPass),
            ("datadog", "incident-response") => Some(Self::Datadog),
            ("mailchimp", _) if MAILCHIMP.contains(&plan) => Some(Self::Mailchimp),
            ("marketo", _) if MARKETO.contains(&plan) => Some(Self::Marketo),
            ("salesloft", _) if SALESLOFT.contains(&plan) => Some(Self::Salesloft),
            ("semrush", _) if SEMRUSH_ONE.contains(&plan) => Some(Self::Semrush),
            ("servicenow", "itsm-fulfiller") => Some(Self::Itsm),
            ("linkedin-recruiter", "recruiter") => Some(Self::Recruiter),
            ("linkedin-sales-navigator", _) if NAVIGATOR.contains(&plan) => Some(Self::Navigator),
            (_, "free") => None,
            ("airtable", "team" | "business-self-serve") => Some(Self::AirtableWorkspace),
            ("airtable", "business-sales-led" | "enterprise-scale") => {
                Some(Self::AirtableOrganization)
            }
            ("asana", "personal") => None,
            ("asana", _) if ASANA.contains(&plan) => Some(Self::Asana),
            ("postman", "team" | "enterprise") => Some(Self::Postman),
            ("linear", _) if LINEAR.contains(&plan) => Some(Self::Linear),
            ("calendly", _) if CALENDLY.contains(&plan) => Some(Self::Calendly),
            ("clickup", _) if CLICKUP.contains(&plan) => Some(Self::Clickup),
            ("cursor", _) if CURSOR.contains(&plan) => Some(Self::Cursor),
            ("docusign", _) if DOCUSIGN.contains(&plan) => Some(Self::Docusign),
            ("github", _) if GITHUB.contains(&plan) => Some(Self::Github),
            ("intercom", _) if INTERCOM.contains(&plan) => Some(Self::Intercom),
            ("jetbrains", _) if JETBRAINS.contains(&plan) => Some(Self::Jetbrains),
            ("monday", _) if MONDAY.contains(&plan) => Some(Self::Monday),
            _ => None,
        }
    }

    pub(super) fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Microsoft365 => &[
                "snapshot_date",
                "sku_part_number",
                "sku_id",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "enabled_units",
                "account_enabled",
                "assignment_paths",
                "services_disabled",
                "activity_through",
            ],
            Self::Adobe => &[
                "snapshot_date",
                "product_scope",
                "product_key",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "product_profiles",
                "api_allocations",
                "used_licenses",
                "purchased_seats",
                "activity_through",
            ],
            Self::Claude => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "pending_invites",
                "purchased_seats",
                "activity_through",
            ],
            Self::SlackEnterprise => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "activity_through",
            ],
            Self::Slack => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "billing_active",
                "billable_members",
                "activity_through",
            ],
            Self::Gong => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "application_seat",
                "active_seats",
                "purchased_seats",
                "collaborators",
                "team_members",
                "activity_through",
            ],
            Self::Itsm => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "allocation",
                "allocation_current",
                "has_user_id",
                "web_service_only",
                "measured_roles_checked",
                "integration_owner",
                "active_responsibilities",
                "active_seats",
                "purchased_seats",
                "activity_through",
            ],
            Self::Recruiter => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "search_permission",
                "hiring_assistant",
                "billing_owner",
                "integration_owner",
                "active_responsibilities",
                "active_seats",
                "searcher_limit",
                "report_lag_checked",
                "activity_through",
            ],
            Self::Navigator => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "billing_owner",
                "integration_owner",
                "active_seats",
                "purchased_seats",
                "pending_invites",
                "onboarded",
                "activity_through",
            ],
            Self::Lucid => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "service_account",
                "integration_owner",
                "trial",
                "active_seats",
                "license_total",
                "pending_invites",
                "activity_through",
            ],
            Self::Canva => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "team_privileged",
                "service_account",
                "integration_owner",
                "paid",
                "active_seats",
                "org_users",
                "pending_invites",
                "activity_through",
            ],
            Self::Apollo => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "permission_set_id",
                "integration_owner",
                "paid",
                "active_seats",
                "billing_managers",
                "active_users",
                "pending_invites",
                "call_assistants",
            ],
            Self::Salesloft => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "paid",
                "registered",
                "active_seats",
                "pending_invites",
            ],
            Self::Jetbrains => &[
                "member_status",
                "member_role",
                "active_seats",
                "product_scope",
                "offline_code",
            ],
            Self::Docusign => &[
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "purchased_seats",
                "pending_invites",
                "product_scope",
            ],
            Self::Greenhouse => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "site_admin_export",
                "integration_owner",
                "agency_user",
                "service_account",
                "active_seats",
                "service_accounts",
                "active_responsibilities",
                "all_jobs_checked",
                "activity_through",
            ],
            Self::LastPass => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "recovery_access",
                "shared_access_owner",
                "active_seats",
                "reserved_seats",
                "consumed_seats",
                "available_seats",
                "purchased_seats",
                "other_use_checked",
                "activity_through",
            ],
            Self::Lever => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "service_account",
                "active_seats",
                "super_admins",
                "approval_chain",
                "active_responsibilities",
                "other_work_checked",
                "activity_through",
            ],
            Self::Datadog => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "committed_seats",
                "on_call_schedule",
                "escalation_policy",
                "paging_preferences",
                "response_owner",
                "other_channels_checked",
                "activity_through",
            ],
            Self::Marketo => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "active_seats",
                "api_only_users",
                "additional_packs",
                "total_seats",
                "pending_invites",
                "other_use_checked",
                "activity_through",
            ],
            Self::Semrush => &[
                "snapshot_date",
                "product_scope",
                "member_status",
                "member_role",
                "integration_owner",
                "trial",
                "active_seats",
                "total_seats",
                "additional_seats",
                "pending_invites",
                "separate_access",
                "activity_through",
            ],
            Self::Mailchimp => &[
                "member_status",
                "member_role",
                "access_type",
                "integration_owner",
                "active_seats",
                "pending_invites",
                "product_scope",
            ],
            Self::Intercom => &[
                "member_status",
                "member_role",
                "seat_type",
                "active_seats",
                "lite_seats",
                "lite_limit",
                "team_members",
                "product_scope",
            ],
            Self::Github => &[
                "member_status",
                "member_role",
                "active_seats",
                "collaborator_seats",
                "pending_invites",
                "product_scope",
            ],
            Self::AirtableWorkspace => &[
                "member_status",
                "workspace_permission",
                "base_permission",
                "interface_permission",
                "admin",
                "active_seats",
                "pending_invites",
                "product_scope",
            ],
            Self::AirtableOrganization => &[
                "member_status",
                "member_role",
                "seat_type",
                "active_seats",
                "active_viewers",
                "portal_editors",
                "active_users",
                "pending_invites",
                "product_scope",
            ],
            Self::Cursor => &[
                "member_status",
                "member_role",
                "seat_type",
                "active_seats",
                "nonpaid_members",
                "nonpaid_admins",
                "team_members",
                "pending_invites",
                "product_scope",
            ],
            Self::Postman => &[
                "member_status",
                "member_role",
                "active_seats",
                "support_users",
                "team_members",
                "pending_invites",
                "product_scope",
            ],
            Self::Asana => &[
                "member_status",
                "member_role",
                "billing_owner",
                "active_seats",
                "active_guests",
                "active_viewers",
                "paused_seats",
                "joined_users",
                "pending_invites",
                "product_scope",
            ],
            Self::Monday => &[
                "member_status",
                "member_role",
                "active_seats",
                "active_guests",
                "active_viewers",
                "seats_used",
                "pending_invites",
                "product_scope",
            ],
            Self::Linear | Self::Clickup => &[
                "member_status",
                "member_role",
                "active_seats",
                "guest_seats",
            ],
            Self::Calendly => &[
                "member_status",
                "member_role",
                "active_seats",
                "pending_invites",
            ],
        }
    }

    /// Check dated evidence against the original roster, not just the report.
    pub(super) fn check_human_activity(
        self,
        role: &str,
        service_account: &str,
    ) -> Result<(), &'static str> {
        match self {
            Self::Datadog if role == "service" => {
                Err("do not attribute human activity to Datadog services")
            }
            Self::Greenhouse if service_account == "true" => {
                Err("do not attribute human activity to Greenhouse services")
            }
            Self::Lever if service_account == "true" => {
                Err("do not attribute human activity to Lever services")
            }
            Self::LastPass if role == "service" => {
                Err("do not attribute human activity to LastPass services")
            }
            Self::Marketo if role == "api-only" => {
                Err("do not attribute human activity to Marketo API-only users")
            }
            _ => Ok(()),
        }
    }

    /// A recent secondary signal alone need not justify the license.
    pub(super) fn work_review(self, signals: &[Observation]) -> Option<&'static str> {
        let (work, reason) = match self {
            Self::Slack => (
                "last_active",
                "Slack access may be API traffic; verify human use separately",
            ),
            Self::Canva => (
                "last_active",
                "recent Canva login alone does not establish product activity",
            ),
            Self::Salesloft => (
                "last_salesloft_work",
                "recent Salesloft login alone does not establish human work",
            ),
            Self::Semrush => (
                "last_semrush_work",
                "recent Semrush login alone does not establish human work",
            ),
            Self::Greenhouse => (
                "last_recruiting_work",
                "recent Greenhouse login alone does not establish recruiting work",
            ),
            Self::Lever => (
                "last_recruiting_work",
                "recent Lever login alone does not establish recruiting work",
            ),
            Self::Itsm => (
                "last_fulfiller_work",
                "recent instance login alone does not establish ITSM fulfillment work",
            ),
            Self::Recruiter => (
                "last_searcher_work",
                "recent Recruiter visits alone do not establish a need for Recruiter Searcher",
            ),
            Self::LastPass => (
                "last_vault_use",
                "recent LastPass login alone does not establish company vault use",
            ),
            Self::Marketo => (
                "last_marketo_work",
                "recent Marketo login alone does not establish human work",
            ),
            Self::Apollo => (
                "last_apollo_work",
                "recent Apollo access alone does not establish human work",
            ),
            Self::Jetbrains => (
                "last_ide_work",
                "recent JetBrains license contact alone does not establish paid IDE use",
            ),
            Self::Docusign => (
                "last_envelope_sent",
                "recent Docusign account work alone does not establish a need to send envelopes",
            ),
            Self::Intercom => (
                "last_full_work",
                "recent Intercom login alone does not establish Full-seat work",
            ),
            Self::AirtableWorkspace | Self::AirtableOrganization => (
                "last_paid_work",
                "recent Airtable content activity alone does not establish paid work",
            ),
            Self::Cursor => (
                "last_paid_work",
                "recent Cursor activity alone does not establish paid team use",
            ),
            Self::Postman => (
                "last_team_work",
                "recent Postman activity alone does not confirm team work",
            ),
            Self::Asana => (
                "last_org_work",
                "recent Asana login alone does not confirm work in this organization",
            ),
            Self::Monday => (
                "last_board_work",
                "recent monday.com account activity alone does not confirm board work",
            ),
            Self::Clickup => (
                "last_workspace_work",
                "recent ClickUp activity alone does not confirm work in this Workspace",
            ),
            Self::Calendly => (
                "last_scheduling_work",
                "a recent invitee booking alone does not confirm host activity",
            ),
            Self::Adobe
            | Self::Claude
            | Self::Datadog
            | Self::Lucid
            | Self::Linear
            | Self::Github
            | Self::Gong
            | Self::Mailchimp
            | Self::Microsoft365
            | Self::SlackEnterprise
            | Self::Navigator => {
                return None;
            }
        };
        signals
            .iter()
            .any(|s| s.column == work && s.recent == Some(false))
            .then_some(reason)
    }
}

pub(super) fn claude_id(id: &str) -> bool {
    id.strip_prefix("user_")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(super) fn apollo_id(id: &str) -> bool {
    nonzero_hex_id(id, 24)
}

fn nonzero_hex_id(id: &str, length: usize) -> bool {
    id.len() == length
        && id.bytes().any(|b| b != b'0')
        && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn airtable_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn airtable_permissions<'a>(plan: &str, get: impl Fn(&str) -> &'a str) -> Result<(), &'static str> {
    let mut paid = false;
    for field in [
        "workspace_permission",
        "base_permission",
        "interface_permission",
    ] {
        paid |= match get(field) {
            "owner" if field == "workspace_permission" => true,
            "creator" if field != "interface_permission" => true,
            "editor" => true,
            "commenter" => plan == "team",
            "read-only" | "none" => false,
            _ => return Err("check Airtable permission levels on every surface"),
        };
    }
    if !paid {
        return Err("include only billable Airtable collaborators for this workspace plan");
    }
    Ok(())
}

fn postman_privileged(roles: &str, plan: &str) -> Result<bool, &'static str> {
    let mut seen = std::collections::BTreeSet::new();
    let mut paid = false;
    for role in roles.split('+') {
        if !seen.insert(role) {
            return Err("list each effective Postman team role once");
        }
        match role {
            "developer" => paid = true,
            "super-admin" if plan == "enterprise" => paid = true,
            "admin" | "billing" | "security-manager" => (),
            "community-manager" | "partner-manager" if plan == "enterprise" => (),
            _ => return Err("unsupported Postman team role for this plan"),
        }
    }
    if !paid {
        return Err("include only Postman Developers and Super Admins in the paid roster");
    }
    Ok(roles != "developer")
}

#[derive(Default)]
pub(super) struct Population {
    expected: Option<(usize, usize)>,
    apollo_profiles: BTreeMap<String, String>,
    pub(super) claude_enterprise: Option<ClaudeEnterprise>,
    pub(super) creative_cloud: Option<CreativeCloud>,
    pub(super) incident_response: Option<IncidentResponse>,
    pub(super) itsm: Option<Itsm>,
    pub(super) lastpass: Option<LastPass>,
    pub(super) marketo: Option<Marketo>,
    pub(super) microsoft_365: Option<Microsoft365>,
    owners: usize,
    admins: usize,
    services: usize,
    guests: usize,
    viewers: Option<usize>,
    paused: Option<usize>,
    nonpaid_admins: Option<usize>,
    lite_limit: Option<usize>,
    collaborators: Option<usize>,
    billable: usize,
}

impl Population {
    fn adobe<'a>(
        &mut self,
        plan: &str,
        as_of: Date,
        get: impl Fn(&str) -> &'a str,
    ) -> Result<(usize, Option<&'static str>), &'static str> {
        if get("product_scope") != plan
            || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
        {
            return Err("confirm one Creative Cloud bundle and the UTC snapshot date");
        }
        let api_allocations = get("api_allocations")
            .parse()
            .map_err(|_| "count Adobe API allocations separately from named users")?;
        let used_licenses = get("used_licenses")
            .parse()
            .map_err(|_| "confirm Used licenses for this Creative Cloud product")?;
        let purchased_seats = get("purchased_seats")
            .parse()
            .map_err(|_| "confirm purchased Creative Cloud licenses for this product")?;
        let counts = self.creative_cloud.get_or_insert(CreativeCloud {
            named_allocations: 0,
            api_allocations,
            used_licenses,
            purchased_seats,
        });
        if counts.api_allocations != api_allocations
            || counts.purchased_seats != purchased_seats
            || used_licenses > purchased_seats
        {
            return Err("reconcile Creative Cloud API allocations and purchased capacity");
        }
        // Several paths into one profile consume one license, but two distinct
        // profiles granting the same product can consume two for one person.
        let allocations = if plan == "teams-pro" {
            if get("product_profiles") != "teams" || api_allocations != 0 {
                return Err("use teams and zero API allocations for Creative Cloud Pro for teams");
            }
            1
        } else {
            let mut profiles = std::collections::BTreeSet::new();
            for key in get("product_profiles").split('+') {
                if key == "teams" || !super::valid_key(key) || !profiles.insert(key) {
                    return Err(
                        "list distinct Creative Cloud product profile keys once, joined by +",
                    );
                }
            }
            profiles.len()
        };
        counts.named_allocations = counts
            .named_allocations
            .checked_add(allocations)
            .ok_or("too many Creative Cloud profile allocations")?;
        let review = if allocations > 1 {
            Some("check overlapping Creative Cloud product profiles and their enabled services")
        } else if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
            Some("verify Creative Cloud desktop and cloud coverage through the inventory date")
        } else {
            None
        };
        Ok((used_licenses, review))
    }

    fn marketo<'a>(
        &mut self,
        plan: &str,
        total: usize,
        as_of: Date,
        get: impl Fn(&str) -> &'a str,
    ) -> Result<(usize, Option<&'static str>), &'static str> {
        if get("product_scope") != plan
            || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
            || !super::usage::numeric_id(get("user_id"))
            || get("pending_invites") != "0"
        {
            return Err(
                "confirm Marketo plan, UTC snapshot, numeric user IDs and no pending invitations",
            );
        }
        let api_only = get("api_only_users")
            .parse()
            .map_err(|_| "confirm the Marketo API-only user count")?;
        let packs: usize = get("additional_packs")
            .parse()
            .map_err(|_| "confirm purchased Marketo user packs")?;
        let capacity: usize = get("total_seats")
            .parse()
            .map_err(|_| "confirm the total Marketo user allowance")?;
        if packs.checked_mul(5).and_then(|n| n.checked_add(25)) != Some(capacity)
            || total > capacity
        {
            return Err("reconcile 25 included Marketo users plus additional packs of five");
        }
        let counts = self.marketo.get_or_insert(Marketo {
            api_only_users: 0,
            additional_packs: packs,
            total_seats: capacity,
            unused_packs: packs.min((capacity - total) / 5),
        });
        if counts.total_seats != capacity {
            return Err("inconsistent Marketo user allowances");
        }
        if get("member_role") == "api-only" {
            counts.api_only_users += 1;
        }
        let review = match get("other_use_checked") {
            "false" => Some("check Marketo use outside Audit Trail before assessing inactivity"),
            "true" if super::evidence::date(get("activity_through"), as_of) != Some(as_of) => {
                Some("verify Marketo activity coverage through the inventory date")
            }
            "true" => None,
            _ => return Err("confirm whether Marketo activity outside Audit Trail was checked"),
        };
        Ok((api_only, review))
    }

    pub(super) fn record<'a>(
        &mut self,
        product: Membership,
        plan: &str,
        license: &str,
        protected: &str,
        as_of: Date,
        get: impl Fn(&str) -> &'a str,
    ) -> Result<Option<&'static str>, &'static str> {
        if license != "seat" || get("member_status") != "active" {
            return Err("include only active workspace seat holders with license seat");
        }
        let total: usize = get("active_seats")
            .parse()
            .map_err(|_| "include the independently confirmed active_seats on each row")?;
        if product.airtable_prefix().is_some()
            && (!airtable_id(get("user_id"), "usr") || get("pending_invites") != "0")
        {
            return Err(
                "use Airtable user IDs beginning with usr and confirm no pending invitations",
            );
        }
        if matches!(
            product,
            Membership::Adobe
                | Membership::Apollo
                | Membership::Claude
                | Membership::Microsoft365
                | Membership::Mailchimp
                | Membership::Greenhouse
                | Membership::Lever
                | Membership::Itsm
                | Membership::Recruiter
                | Membership::LastPass
                | Membership::Datadog
                | Membership::Marketo
                | Membership::Semrush
                | Membership::Docusign
                | Membership::Gong
                | Membership::Slack
                | Membership::SlackEnterprise
                | Membership::Canva
                | Membership::Lucid
                | Membership::Salesloft
                | Membership::Navigator
        ) && !matches!(
            (get("integration_owner"), protected),
            ("false", _) | ("true", "true")
        ) {
            return Err("confirm integration_owner and protect all integration owners");
        }
        let mut review = None;
        let other = match product {
            Membership::Microsoft365 => {
                let counts = self.microsoft_365.get_or_insert_default();
                review = counts.record(plan, total, as_of, &get)?;
                counts.enabled_units
            }
            Membership::Adobe => {
                let (used, reason) = self.adobe(plan, as_of, &get)?;
                review = reason;
                used
            }
            Membership::Greenhouse => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !super::usage::numeric_id(get("user_id"))
                    || get("site_admin_export") != "true"
                {
                    return Err(
                        "confirm the Greenhouse plan, snapshot date, numeric IDs and full Site Admin export",
                    );
                }
                for field in ["agency_user", "service_account", "active_responsibilities"] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect Greenhouse agency users, services and active hiring responsibilities",
                        );
                    }
                }
                if get("service_account") == "true" {
                    self.services += 1;
                }
                review = match get("all_jobs_checked") {
                    "false" => Some(
                        "verify Greenhouse activity across all jobs, including confidential jobs",
                    ),
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Greenhouse activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm whether all Greenhouse jobs were checked"),
                };
                get("service_accounts")
                    .parse()
                    .map_err(|_| "confirm the number of active Greenhouse service accounts")?
            }
            Membership::LastPass => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                {
                    return Err("confirm one LastPass company plan and the UTC snapshot date");
                }
                for field in ["recovery_access", "shared_access_owner"] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect LastPass recovery and shared access owners",
                        );
                    }
                }
                let count = |key| {
                    get(key)
                        .parse::<usize>()
                        .map_err(|_| "include all LastPass license counts on every row")
                };
                let counts = LastPass {
                    enrolled: total,
                    reserved: count("reserved_seats")?,
                    consumed: count("consumed_seats")?,
                    available: count("available_seats")?,
                    purchased: count("purchased_seats")?,
                };
                if total.checked_add(counts.reserved) != Some(counts.consumed)
                    || counts.consumed.checked_add(counts.available) != Some(counts.purchased)
                    || (plan == "teams" && counts.purchased > 50)
                    || self
                        .lastpass
                        .replace(counts)
                        .is_some_and(|old| old != counts)
                {
                    return Err(
                        "reconcile LastPass enrolled, reserved, consumed, available and purchased licenses (Teams: up to 50)",
                    );
                }
                review = match get("other_use_checked") {
                    "false" => Some("check LastPass offline use and other sign-in dependencies"),
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify LastPass activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm whether other LastPass use was checked"),
                };
                counts.consumed
            }
            Membership::Lever => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !crate::user::lowercase_uuid(get("user_id"))
                {
                    return Err(
                        "confirm the Lever package, snapshot date and lowercase user UUIDs",
                    );
                }
                for field in [
                    "service_account",
                    "approval_chain",
                    "active_responsibilities",
                ] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect Lever services, approvers and hiring responsibilities",
                        );
                    }
                }
                review = match get("other_work_checked") {
                    "false" => {
                        Some("check Lever work beyond scheduled interviews and panel feedback")
                    }
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Lever activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm whether all Lever recruiting work was checked"),
                };
                get("super_admins")
                    .parse()
                    .map_err(|_| "confirm the active Lever Super Admin count")?
            }
            Membership::Datadog => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !crate::user::lowercase_uuid(get("user_id"))
                {
                    return Err(
                        "confirm the Datadog Incident Response bundle, date and seat user UUIDs",
                    );
                }
                for field in [
                    "on_call_schedule",
                    "escalation_policy",
                    "paging_preferences",
                    "response_owner",
                ] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect all Datadog on-call and incident responsibilities",
                        );
                    }
                }
                review = match get("other_channels_checked") {
                    "false" => {
                        Some("check qualifying Datadog actions through integrations and chat apps")
                    }
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Datadog activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm whether Datadog activity outside the UI was checked"),
                };
                let committed = get("committed_seats")
                    .parse::<std::num::NonZeroUsize>()
                    .map_err(|_| "confirm the committed Datadog Incident Response seat count")?
                    .get();
                self.incident_response = Some(IncidentResponse {
                    assigned: total,
                    committed,
                    above_commitment: total.saturating_sub(committed),
                });
                committed
            }
            Membership::Marketo => {
                let (api_only, reason) = self.marketo(plan, total, as_of, &get)?;
                review = reason;
                api_only
            }
            Membership::Claude => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !claude_id(get("user_id"))
                {
                    return Err(
                        "confirm single-tier Claude Enterprise, snapshot date and tagged user IDs",
                    );
                }
                let pending: usize = get("pending_invites")
                    .parse()
                    .map_err(|_| "confirm pending Claude invitations separately")?;
                let purchased: usize = get("purchased_seats")
                    .parse()
                    .map_err(|_| "confirm purchased Claude Enterprise seats")?;
                let available = purchased
                    .checked_sub(total)
                    .and_then(|n| n.checked_sub(pending))
                    .ok_or("Claude assignments and pending invitations exceed purchased seats")?;
                if purchased < 20
                    || self
                        .claude_enterprise
                        .is_some_and(|c| c.purchased != purchased)
                {
                    return Err("confirm one Claude Enterprise allocation of at least 20 seats");
                }
                self.claude_enterprise = Some(ClaudeEnterprise {
                    assigned: total,
                    pending_invites: pending,
                    purchased,
                    available,
                });
                if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
                    review = Some("verify Claude activity coverage through the inventory date");
                }
                pending
            }
            Membership::Slack | Membership::SlackEnterprise => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !super::reports::slack_billing::user_id(get("user_id"))
                {
                    return Err("confirm the Slack plan, snapshot date and member IDs");
                }
                if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
                    review = Some("verify Slack activity coverage through the inventory date");
                }
                if product == Membership::SlackEnterprise {
                    0
                } else {
                    match get("billing_active") {
                        "true" => self.billable += 1,
                        "false" => (),
                        _ => {
                            return Err("verify Slack billing_active independently of access logs");
                        }
                    }
                    get("billable_members")
                        .parse()
                        .map_err(|_| "confirm the separate Slack billable member count")?
                }
            }
            Membership::Gong => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !super::usage::gong_id(get("user_id"))
                {
                    return Err("confirm Gong Foundation, snapshot date and numeric Gong user IDs");
                }
                let purchased = get("purchased_seats")
                    .parse()
                    .map_err(|_| "confirm contracted Gong Foundation seats")?;
                let collaborators = get("collaborators")
                    .parse()
                    .map_err(|_| "include the separate count of unseated Gong Collaborators")?;
                let members = get("team_members")
                    .parse()
                    .map_err(|_| "include the company-wide active Gong team member count")?;
                if total > purchased
                    || total.checked_add(collaborators) != Some(members)
                    || self
                        .collaborators
                        .replace(collaborators)
                        .is_some_and(|n| n != collaborators)
                {
                    return Err(
                        "reconcile Gong Foundation seats and free Collaborators against active team members",
                    );
                }
                review = match get("application_seat") {
                    "true" => {
                        Some("check separate Gong application seats before reviewing Foundation")
                    }
                    "false"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Gong activity coverage through the inventory date")
                    }
                    "false" => None,
                    _ => return Err("confirm whether each Gong user holds any application seat"),
                };
                purchased
            }
            Membership::Itsm => {
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || get("allocation") != "group"
                    || get("allocation_current") != "true"
                    || get("measured_roles_checked") != "true"
                {
                    return Err(
                        "verify current ITSM Fulfiller group allocations and measured roles after the daily refresh",
                    );
                }
                if !nonzero_hex_id(get("user_id"), 32)
                    || get("has_user_id") != "true"
                    || get("web_service_only") != "false"
                {
                    return Err(
                        "use the lowercase ServiceNow sys_id for each named subscribed user; exclude web-service-only users",
                    );
                }
                if !matches!(
                    (get("active_responsibilities"), protected),
                    ("false", _) | ("true", "true")
                ) {
                    return Err("confirm and protect all ongoing ITSM service responsibilities");
                }
                if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
                    review = Some("verify ITSM activity coverage through the inventory date");
                } else if super::evidence::date(get("last_login"), as_of)
                    .is_some_and(|day| !recent(day, as_of, 365))
                {
                    review =
                        Some("recheck the ITSM active subscriber list and 365-day login window");
                }
                let purchased = get("purchased_seats")
                    .parse::<std::num::NonZeroUsize>()
                    .map_err(|_| "confirm the purchased ITSM Fulfiller User count")?
                    .get();
                self.itsm = Some(Itsm {
                    allocated: total,
                    purchased,
                    over_allocated: total.saturating_sub(purchased),
                });
                purchased
            }
            Membership::Recruiter => {
                let limit = get("searcher_limit")
                    .parse()
                    .map_err(|_| "confirm the contract's Recruiter Searcher permission limit")?;
                if total > limit
                    || get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || get("search_permission") != "recruiter-searcher"
                    || get("hiring_assistant") != "false"
                {
                    return Err(
                        "verify the Recruiter contract, snapshot and activated Recruiter Searchers within the limit; exclude contracts with Hiring Assistant",
                    );
                }
                for field in ["billing_owner", "active_responsibilities"] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect Recruiter billing owners and active hiring responsibilities",
                        );
                    }
                }
                review = match get("report_lag_checked") {
                    "false" => Some("check the Recruiter Usage Report's 48-hour reporting lag"),
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Recruiter activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm whether the Recruiter reporting lag was checked"),
                };
                limit
            }
            Membership::Navigator => {
                if !matches!(
                    (get("billing_owner"), protected),
                    ("false", _) | ("true", "true")
                ) {
                    return Err("confirm billing_owner and protect Sales Navigator billing owners");
                }
                let purchased = get("purchased_seats")
                    .parse()
                    .map_err(|_| "confirm purchased Sales Navigator seats for this contract")?;
                if total > purchased
                    || get("product_scope") != plan
                    || get("pending_invites") != "0"
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !get("user_id").bytes().all(|b| b.is_ascii_alphanumeric())
                {
                    return Err(
                        "verify Sales Navigator edition, snapshot, activated Seat IDs, purchased capacity and zero pending invitations",
                    );
                }
                review = match get("onboarded") {
                    "false" => Some("verify Sales Navigator onboarding before assessing use"),
                    "true"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Sales Navigator activity coverage through the inventory date")
                    }
                    "true" => None,
                    _ => return Err("confirm Sales Navigator onboarding independently"),
                };
                purchased
            }
            Membership::Lucid => {
                let capacity = get("license_total")
                    .parse()
                    .map_err(|_| "confirm a finite Lucid Suite license total")?;
                if total > capacity
                    || get("product_scope") != plan
                    || get("trial") != "false"
                    || get("pending_invites") != "0"
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !super::usage::numeric_id(get("user_id"))
                {
                    return Err(
                        "verify Lucid Suite scope, counts, date, numeric user IDs, no trials or pending invitations",
                    );
                }
                if !matches!(
                    (get("service_account"), protected),
                    ("false", _) | ("true", "true")
                ) {
                    return Err("confirm and protect Lucid service accounts");
                }
                if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
                    review = Some("verify both Lucid products through the inventory date");
                }
                capacity
            }
            Membership::Canva => {
                let users = get("org_users")
                    .parse::<usize>()
                    .map_err(|_| "confirm the Canva organization user count across all teams")?;
                if users < total
                    || get("product_scope") != plan
                    || get("paid") != "true"
                    || get("pending_invites") != "0"
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                {
                    return Err(
                        "confirm paid Canva Enterprise users, organization count, snapshot date and no pending invitations",
                    );
                }
                for field in ["team_privileged", "service_account"] {
                    if !matches!((get(field), protected), ("false", _) | ("true", "true")) {
                        return Err(
                            "confirm and protect Canva team privileges and service accounts",
                        );
                    }
                }
                if super::evidence::date(get("activity_through"), as_of) != Some(as_of) {
                    review = Some("confirm Canva activity coverage through the inventory date");
                }
                users
            }
            Membership::Apollo => {
                let managers: usize = get("billing_managers")
                    .parse()
                    .map_err(|_| "count Apollo Billing and Seat Managers separately")?;
                let users = get("active_users")
                    .parse()
                    .map_err(|_| "include the total active Apollo user count")?;
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !apollo_id(get("user_id"))
                    || !apollo_id(get("permission_set_id"))
                    || get("paid") != "true"
                    || get("pending_invites") != "0"
                    || get("call_assistants") != "0"
                    || managers > 5
                    || total.checked_add(managers) != Some(users)
                {
                    return Err(
                        "verify Apollo Organization IDs, date, paid seats and up to five billing managers; resolve invitations and Call Assistant seats separately",
                    );
                }
                let role = get("member_role");
                // Service is an account protection, not a permission profile.
                if role != "service"
                    && self
                        .apollo_profiles
                        .entry(get("permission_set_id").to_owned())
                        .or_insert_with(|| role.to_owned())
                        != role
                {
                    return Err("one Apollo permission profile cannot map to different roles");
                }
                managers
            }
            Membership::Salesloft => {
                if get("product_scope") != plan
                    || get("paid") != "true"
                    || get("pending_invites") != "0"
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || !super::usage::numeric_id(get("user_id"))
                {
                    return Err(
                        "confirm one paid Salesloft package, matching snapshot date, numeric User IDs and no pending invitations",
                    );
                }
                match get("registered") {
                    "true" => (),
                    "false" => review = Some("unregistered Salesloft user; verify onboarding"),
                    _ => {
                        return Err("confirm Salesloft registration separately from active status");
                    }
                }
                0
            }
            Membership::Jetbrains => {
                if get("product_scope") != IDEA_PRODUCT
                    || !matches!(get("offline_code"), "true" | "false")
                {
                    return Err(
                        "confirm JetBrains product II and offline_code for every named assignment",
                    );
                }
                if get("offline_code") == "true" {
                    review = Some(
                        "JetBrains offline activation code generated; verify use independently",
                    );
                }
                0
            }
            Membership::Docusign => {
                if get("product_scope") != plan
                    || get("pending_invites") != "0"
                    || !crate::user::lowercase_uuid(get("user_id"))
                {
                    return Err(
                        "confirm one eSignature plan, lowercase user GUIDs and no pending invitations",
                    );
                }
                let purchased = get("purchased_seats")
                    .parse()
                    .map_err(|_| "confirm purchased_seats from Docusign Plan and Billing")?;
                if total > purchased || purchased > 50 {
                    return Err(
                        "use a Standard or Business Pro account with enough seats and at most 50",
                    );
                }
                purchased
            }
            Membership::Semrush => {
                let capacity = get("total_seats")
                    .parse()
                    .map_err(|_| "confirm total Semrush seats in User Management")?;
                let additional: usize = get("additional_seats")
                    .parse()
                    .map_err(|_| "confirm purchased additional Semrush seats")?;
                if get("product_scope") != plan
                    || super::evidence::date(get("snapshot_date"), as_of) != Some(as_of)
                    || get("trial") != "false"
                    || get("pending_invites") != "0"
                    || total > capacity
                    || additional.checked_add(1) != Some(capacity)
                {
                    return Err(
                        "verify Semrush One plan, date, included owner plus additional seats, no trials or pending invitations",
                    );
                }
                review = match get("separate_access") {
                    "true" => Some("check separately licensed Semrush tools before assessing use"),
                    "false"
                        if super::evidence::date(get("activity_through"), as_of) != Some(as_of) =>
                    {
                        Some("verify Semrush activity coverage through the inventory date")
                    }
                    "false" => None,
                    _ => return Err("confirm separate Semrush tool access for every user"),
                };
                capacity
            }
            Membership::Mailchimp => {
                if get("product_scope") != plan
                    || get("access_type") != "direct"
                    || get("pending_invites") != "0"
                {
                    return Err(
                        "confirm direct Mailchimp users on one Marketing plan with no pending invitations",
                    );
                }
                let limit = match plan {
                    "free" => 1,
                    "essentials" => 3,
                    "standard" => 5,
                    "premium" => usize::MAX,
                    _ => return Err("unknown Mailchimp Marketing plan"),
                };
                if total > limit {
                    return Err("direct users exceed the Mailchimp Marketing plan's seat limit");
                }
                0
            }
            Membership::Intercom => {
                if !super::usage::numeric_id(get("user_id"))
                    || get("seat_type") != "full"
                    || get("product_scope") != plan
                {
                    return Err(
                        "confirm numeric Intercom teammate IDs and Full seats on one core plan",
                    );
                }
                let limit = get("lite_limit").parse().map_err(
                    |_| "confirm the Intercom Lite allocation from the workspace or order form",
                )?;
                let lite = get("lite_seats")
                    .parse()
                    .map_err(|_| "include the accepted Intercom Lite seat count")?;
                let members = get("team_members")
                    .parse()
                    .map_err(|_| "include all accepted Intercom teammates")?;
                if (plan == "essential" && limit != 0)
                    || self.lite_limit.replace(limit).is_some_and(|n| n != limit)
                    || lite > limit
                    || total.checked_add(lite) != Some(members)
                {
                    return Err(
                        "reconcile accepted Full and Lite seats against the plan and team_members",
                    );
                }
                lite
            }
            Membership::Github => {
                if !super::usage::numeric_id(get("user_id"))
                    || get("product_scope") != plan
                    || get("pending_invites") != "0"
                {
                    return Err(
                        "confirm numeric GitHub IDs, the configured Cloud account model and no pending invitations",
                    );
                }
                get("collaborator_seats")
                    .parse()
                    .map_err(|_| "count paid GitHub collaborators separately")?
            }
            Membership::AirtableWorkspace => {
                if get("product_scope") != "workspace-no-portals" {
                    return Err("confirm one self-serve Airtable workspace without Portals");
                }
                airtable_permissions(plan, &get)?;
                0
            }
            Membership::AirtableOrganization => {
                if get("product_scope") != "organization" || get("seat_type") != "editor" {
                    return Err("include only Airtable Editors at the top organization level");
                }
                let viewers = get("active_viewers")
                    .parse()
                    .map_err(|_| "count both Airtable Viewer types")?;
                let portals = get("portal_editors")
                    .parse()
                    .map_err(|_| "count Airtable Portal Editors separately")?;
                let users = get("active_users")
                    .parse()
                    .map_err(|_| "include all active Airtable users")?;
                if self.viewers.replace(viewers).is_some_and(|n| n != viewers)
                    || total
                        .checked_add(viewers)
                        .and_then(|n| n.checked_add(portals))
                        != Some(users)
                {
                    return Err(
                        "reconcile Airtable Editors, Viewers and Portal Editors against active_users",
                    );
                }
                portals
            }
            Membership::Cursor => {
                if !super::usage::numeric_id(get("user_id"))
                    || get("pending_invites") != "0"
                    || get("product_scope") != "single-human-team"
                {
                    return Err(
                        "confirm one Cursor team of people with numeric IDs and no pending invitations",
                    );
                }
                if !matches!(
                    (plan, get("seat_type")),
                    ("teams-legacy", "standard" | "premium")
                        | ("teams-x", "premium" | "super" | "ultra")
                        | ("enterprise", "contract-paid")
                ) {
                    return Err("expected a confirmed paid Cursor seat for this plan");
                }
                let nonpaid = get("nonpaid_members")
                    .parse()
                    .map_err(|_| "include the separate Cursor nonpaid_members count")?;
                let admins = get("nonpaid_admins")
                    .parse()
                    .map_err(|_| "include nonpaid_admins within nonpaid_members")?;
                let members = get("team_members")
                    .parse()
                    .map_err(|_| "include the full Cursor team_members count")?;
                if self
                    .nonpaid_admins
                    .replace(admins)
                    .is_some_and(|n| n != admins)
                    || admins > nonpaid
                    || (plan == "teams-legacy" && admins != nonpaid)
                    || total.checked_add(nonpaid) != Some(members)
                {
                    return Err(
                        "reconcile Cursor paid seats, nonpaid members and administrators against team membership",
                    );
                }
                nonpaid
            }
            Membership::Postman => {
                if !super::usage::numeric_id(get("user_id")) {
                    return Err("expected a numeric Postman user ID");
                }
                if get("pending_invites") != "0" || get("product_scope") != "team-members-only" {
                    return Err(
                        "confirm one Postman member roster without guests, partners or pending invites",
                    );
                }
                let support = get("support_users")
                    .parse()
                    .map_err(|_| "include the separate Postman support_users count")?;
                let members = get("team_members")
                    .parse()
                    .map_err(|_| "include the total confirmed Postman team_members")?;
                if support > 2 || total.checked_add(support) != Some(members) {
                    return Err(
                        "reconcile Postman active_seats and up to two support users against team_members",
                    );
                }
                support
            }
            Membership::Monday | Membership::Asana => {
                if get("pending_invites") != "0" {
                    return Err("confirm zero pending invitations before reviewing paid seats");
                }
                let guests: usize = get("active_guests")
                    .parse()
                    .map_err(|_| "include active_guests, not guest billing units")?;
                let viewers = get("active_viewers")
                    .parse()
                    .map_err(|_| "include the active_viewers count")?;
                if self.viewers.replace(viewers).is_some_and(|n| n != viewers) {
                    return Err("inconsistent viewer counts");
                }
                if product == Membership::Asana {
                    if get("product_scope") != "organization" {
                        return Err("confirm one organization-wide Asana subscription");
                    }
                    if viewers != 0 && matches!(plan, "starter" | "advanced") {
                        return Err("check Asana View only eligibility on this plan");
                    }
                    let paused = get("paused_seats")
                        .parse()
                        .map_err(|_| "include the separate paused_seats count")?;
                    let joined = get("joined_users")
                        .parse()
                        .map_err(|_| "include all accepted Asana users in joined_users")?;
                    if self.paused.replace(paused).is_some_and(|n| n != paused)
                        || total
                            .checked_add(guests)
                            .and_then(|n| n.checked_add(viewers))
                            .and_then(|n| n.checked_add(paused))
                            != Some(joined)
                    {
                        return Err(
                            "reconcile paid, guest, View only and paused users against joined_users",
                        );
                    }
                    match get("billing_owner") {
                        "true" if protected == "true" => self.owners += 1,
                        "false" => (),
                        _ => {
                            return Err(
                                "confirm billing_owner on each row and protect the billing owner",
                            );
                        }
                    }
                } else {
                    if get("product_scope") != "work-management-only" {
                        return Err("confirm Work Management only");
                    }
                    let guest_units = match plan {
                        "basic" if guests > 0 => return Err("Basic does not support guests"),
                        "standard" => guests / 4,
                        _ => 0,
                    };
                    let used = get("seats_used")
                        .parse()
                        .map_err(|_| "include seats_used, not the purchased seat block")?;
                    if total.checked_add(guest_units) != Some(used) {
                        return Err("reconcile seats_used against active members and guest groups");
                    }
                }
                guests
            }
            Membership::Linear | Membership::Clickup => get("guest_seats")
                .parse()
                .map_err(|_| "include the separate guest_seats count")?,
            Membership::Calendly => get("pending_invites")
                .parse()
                .map_err(|_| "include the separate Calendly pending_invites count")?,
        };
        if self
            .expected
            .replace((total, other))
            .is_some_and(|n| n != (total, other))
        {
            return Err("inconsistent workspace population counts");
        }
        let privileged = match (product, get("member_role")) {
            (Membership::Claude, "user") => false,
            (Membership::Claude, "admin" | "owner" | "primary-owner" | "custom") => true,
            (Membership::Claude, _) => return Err("confirm the Claude organization role"),
            (Membership::Slack | Membership::SlackEnterprise, "primary-owner") => {
                self.owners += 1;
                true
            }
            (Membership::Slack | Membership::SlackEnterprise, "owner" | "admin") => true,
            (Membership::SlackEnterprise, "member") => false,
            (Membership::SlackEnterprise, _) => {
                return Err("include only Slack full members and their organization roles");
            }
            (Membership::Slack, "member" | "multi-channel-guest") => false,
            (Membership::Slack, _) => {
                return Err(
                    "include only joined Slack paid roles, not bots, invitations or single-channel guests",
                );
            }
            (
                Membership::Adobe
                | Membership::Apollo
                | Membership::Datadog
                | Membership::LastPass
                | Membership::Microsoft365
                | Membership::Salesloft
                | Membership::Marketo
                | Membership::Semrush
                | Membership::Jetbrains
                | Membership::Navigator
                | Membership::Gong,
                "user",
            ) => false,
            (
                Membership::Adobe
                | Membership::Datadog
                | Membership::Gong
                | Membership::Microsoft365,
                "admin" | "service",
            ) => true,
            (Membership::Datadog, _) => return Err("map Datadog roles to user, admin or service"),
            (Membership::LastPass, "admin") => {
                self.admins += 1;
                true
            }
            (Membership::LastPass, "service") => true,
            (Membership::LastPass, _) => {
                return Err("map LastPass roles to user, admin or service");
            }
            (Membership::Microsoft365, _) => {
                return Err("map Microsoft 365 roles to user, admin or service");
            }
            (Membership::Adobe, _) => {
                return Err("map Creative Cloud roles to user, admin or service");
            }
            (Membership::Gong, _) => return Err("map Gong roles to user, admin or service"),
            (Membership::Greenhouse, "site-admin") => {
                self.admins += 1;
                true
            }
            (Membership::Greenhouse, "job-admin") => true,
            (Membership::Greenhouse, "basic") => false,
            (Membership::Greenhouse, _) => {
                return Err("map Greenhouse permissions to basic, job-admin or site-admin");
            }
            (Membership::Lever, "super admin") => {
                self.admins += 1;
                true
            }
            (Membership::Lever, "admin") => true,
            (Membership::Lever, "team member" | "limited team member" | "interviewer") => false,
            (Membership::Lever, id) if crate::user::lowercase_uuid(id) => true,
            (Membership::Lever, _) => {
                return Err("use a Lever accessRole or a protected custom role UUID");
            }
            (Membership::Marketo, "admin") => {
                self.admins += 1;
                true
            }
            (Membership::Marketo, "service" | "api-only") => true,
            (Membership::Marketo, _) => {
                return Err("map Marketo roles to user, admin, service or api-only");
            }
            (Membership::Itsm, "fulfiller") => false,
            (Membership::Itsm, "fulfiller-admin") => true,
            (Membership::Itsm, _) => {
                return Err("include only ITSM Fulfillers; map admins to fulfiller-admin");
            }
            (Membership::Recruiter, "creator") => false,
            (Membership::Recruiter, "creator-admin") => true,
            (Membership::Recruiter, _) => {
                return Err("include only Hiring Project Creators; map admins to creator-admin");
            }
            (Membership::Navigator, "admin" | "reporting") => true,
            (Membership::Navigator, _) => {
                return Err("map Sales Navigator permissions to user, admin or reporting");
            }
            (Membership::Lucid, "user") => false,
            (Membership::Lucid, "admin") => true,
            (Membership::Lucid, _) => {
                return Err("map any Lucid administrative role to admin, otherwise user");
            }
            (Membership::Canva, "admin" | "brand_designer") => true,
            (Membership::Canva, "member") => false,
            (Membership::Canva, _) => {
                return Err("use the Canva organization role: admin, brand_designer or member");
            }
            (Membership::Apollo | Membership::Salesloft, "admin" | "custom" | "service") => true,
            (Membership::Apollo, _) => {
                return Err("map paid Apollo profiles only to user, admin, custom or service");
            }
            (Membership::Salesloft, _) => {
                return Err("map Salesloft roles to user, admin, custom or service");
            }
            (Membership::Jetbrains, "admin" | "service") => true,
            (Membership::Jetbrains, _) => return Err("expected JetBrains user, admin or service"),
            (Membership::Docusign, "sender") => false,
            (Membership::Docusign, "viewer") => true,
            (Membership::Docusign, "admin") => {
                self.admins += 1;
                true
            }
            (Membership::Docusign, _) => {
                return Err("use only standard Docusign permission profiles");
            }
            (Membership::Mailchimp, "author" | "viewer")
                if matches!(plan, "standard" | "premium") =>
            {
                false
            }
            (Membership::Mailchimp, "manager") if plan == "premium" => true,
            (Membership::Github, "member") => false,
            (Membership::Github, "owner") => true,
            (Membership::Github, "collaborator") => {
                self.guests += 1;
                false
            }
            (Membership::Github, _) => {
                return Err("expected GitHub member, owner or paid collaborator");
            }
            (Membership::AirtableWorkspace, _) => {
                let owner = get("workspace_permission") == "owner";
                self.owners += usize::from(owner);
                match get("admin") {
                    "true" => true,
                    "false" => owner,
                    _ => return Err("confirm Airtable admin status on every workspace row"),
                }
            }
            (Membership::AirtableOrganization, "member") => false,
            (Membership::Intercom, "service") => true,
            (Membership::Postman, roles) => postman_privileged(roles, plan)?,
            (
                Membership::Linear
                | Membership::Clickup
                | Membership::Monday
                | Membership::Intercom
                | Membership::Asana
                | Membership::Cursor,
                "member",
            )
            | (Membership::Calendly, "user") => false,
            (Membership::Linear, "guest") if plan != "basic" => {
                self.guests += 1;
                false
            }
            (Membership::Linear, "team-owner") if plan != "basic" => true,
            (Membership::Calendly, "manager") => true,
            (Membership::Monday, "owner") => return Err("use only monday.com admins and members"),
            (Membership::Asana, "owner") => return Err("record Asana billing_owner separately"),
            (Membership::Cursor, "owner") => {
                return Err("confirm Cursor team admin status separately from the API role");
            }
            (_, "owner") if product != Membership::Linear || plan == "enterprise" => {
                self.owners += 1;
                true
            }
            (_, "admin") | (Membership::Asana, "super-admin") => {
                self.admins += 1;
                true
            }
            _ => return Err("invalid member_role for this workspace and plan"),
        };
        if product == Membership::Clickup && !super::usage::numeric_id(get("user_id")) {
            return Err("expected a numeric ClickUp user ID");
        }
        if product == Membership::Monday && !super::usage::numeric_id(get("user_id")) {
            return Err("expected a numeric monday.com user ID");
        }
        if privileged && protected != "true" {
            if product == Membership::Docusign {
                return Err("protect DS Admins and DS Viewers; only DS Senders can be reviewed");
            }
            return Err(
                "protect workspace owners, administrators, service accounts and team or group managers",
            );
        }
        Ok(review)
    }

    pub(super) fn reconcile(
        &self,
        product: Membership,
        plan: &str,
        users: usize,
    ) -> Result<Option<&'static str>, &'static str> {
        let (total, other) = self.expected.ok_or("missing workspace population")?;
        if total != users {
            return Err(
                "reconcile every active seat holder, including protected roles, against active_seats",
            );
        }
        match product {
            Membership::Adobe => {
                let counts = self.creative_cloud.ok_or("missing Creative Cloud totals")?;
                if counts.named_allocations.checked_add(counts.api_allocations) != Some(other) {
                    return Err(
                        "Creative Cloud user allocations plus API allocations must match Used licenses",
                    );
                }
                Ok(None)
            }
            Membership::SlackEnterprise => {
                if self.owners != 1 {
                    return Err("include exactly one protected Slack organization Primary Owner");
                }
                Ok(None)
            }
            Membership::Slack => {
                if self.owners != 1 || self.billable != other {
                    return Err(
                        "reconcile Slack billing_active flags, billable_members and exactly one protected Primary Owner",
                    );
                }
                Ok(None)
            }
            Membership::Docusign => {
                if self.admins == 0 {
                    return Err("include the protected Docusign account administrators");
                }
                Ok(None)
            }
            Membership::LastPass => {
                if self.admins == 0 {
                    return Err("include the protected LastPass company administrators");
                }
                Ok(None)
            }
            Membership::Greenhouse => {
                if self.admins == 0 || self.services != other {
                    return Err(
                        "include protected Greenhouse Site Admins and reconcile every service account",
                    );
                }
                Ok(None)
            }
            Membership::Lever => {
                if self.admins == 0 || self.admins != other {
                    return Err("reconcile every protected Lever Super Admin against super_admins");
                }
                Ok(None)
            }
            Membership::Marketo => {
                if self.admins == 0 || self.marketo.is_none_or(|c| c.api_only_users != other) {
                    return Err(
                        "include protected Marketo administrators and reconcile all API-only users",
                    );
                }
                Ok(None)
            }
            Membership::Semrush => {
                if self.owners != 1 {
                    return Err("include exactly one protected Semrush account owner");
                }
                Ok(None)
            }
            Membership::Mailchimp => {
                if self.owners != 1 {
                    return Err("include exactly one protected Mailchimp account owner");
                }
                Ok(None)
            }
            Membership::Github => {
                if self.guests != other {
                    return Err("reconcile all GitHub collaborators against collaborator_seats");
                }
                Ok(None)
            }
            Membership::AirtableWorkspace if self.owners == 0 => {
                Err("include the protected Airtable workspace owners")
            }
            Membership::AirtableWorkspace
            | Membership::AirtableOrganization
            | Membership::Apollo
            | Membership::Claude
            | Membership::Datadog
            | Membership::Gong
            | Membership::Microsoft365
            | Membership::Intercom
            | Membership::Itsm
            | Membership::Navigator
            | Membership::Recruiter
            | Membership::Canva
            | Membership::Lucid
            | Membership::Salesloft
            | Membership::Jetbrains
            | Membership::Postman => Ok(None),
            Membership::Asana => {
                if self.owners != 1 || self.admins == 0 {
                    return Err("include the protected Asana administrators and one billing owner");
                }
                Ok(None)
            }
            Membership::Cursor => {
                if self.admins == 0 && self.nonpaid_admins == Some(0) {
                    return Err("account for the Cursor team administrators, paid or unpaid");
                }
                Ok(None)
            }
            Membership::Monday => {
                if self.admins == 0 {
                    return Err("include the protected monday.com account administrators");
                }
                Ok(None)
            }
            Membership::Linear => {
                if other != self.guests {
                    return Err("Linear guest_seats must match all paid guests in the roster");
                }
                let administrators = if plan == "enterprise" {
                    self.owners
                } else {
                    self.admins
                };
                if administrators == 0 {
                    return Err("include the Linear workspace administrators or Enterprise owners");
                }
                Ok(None)
            }
            Membership::Clickup => {
                if self.owners != 1 {
                    return Err("include exactly one ClickUp Workspace owner");
                }
                Ok(None)
            }
            Membership::Calendly => {
                if self.owners != 1 {
                    return Err("include exactly one Calendly organization owner");
                }
                Ok((other != 0).then_some(
                    "reconcile pending Calendly invitations before estimating unused seats",
                ))
            }
        }
    }
}

pub(super) fn validate_pricing(
    app: &Application,
    plan: &str,
    contract: &Contract,
) -> Result<(), &'static str> {
    if !app.pricing_models(plan).contains(&contract.model)
        || contract.tiers.len() != 1
        || !contract.meters.is_empty()
        || contract.true_up.is_some()
        || !contract.tiers.get("seat").is_some_and(|t| {
            t.monthly_cents > 0
                && t.included.is_none()
                && !t.unlimited
                && !t.access_loss_releases_license
        })
    {
        return Err(
            "price only the paid seat tier: per_assignment for Linear or prepaid for Calendly, without meters or peak charges",
        );
    }
    Ok(())
}
