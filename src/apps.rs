//! Application capabilities are distinct from upstream identity providers.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

mod capabilities;
pub use capabilities::{
    Capabilities, ManualOption, ManualPolicy, NativeActivity, PlanAssessment, PlanFeature, Support,
};
pub mod capacity;
pub mod collector;
mod comparison;
pub use comparison::{
    ConnectorComparison, ConnectorEvidence, ConnectorExports, ConnectorInput, ConnectorReplay,
    ReaderCoverage,
};
pub mod contracts;
pub mod evidence;
pub mod grants;
pub(crate) mod graph;
mod hubspot;
pub mod jetbrains;
mod membership;
pub mod middleware;
mod mural;
pub(crate) mod onepassword;
pub mod portfolio;
mod reports;
#[cfg(feature = "cli")]
pub(crate) use reports::microsoft_licenses::live::SuiteReader;
pub use reports::{NativeReport, Periods};
mod sources;
pub use sources::{ActivityHistory, EvidenceDate, Source, SourceKind};
pub(crate) mod usage;
pub mod verification;

pub(crate) use crate::artifact::EVIDENCE_MIB;
const EVIDENCE_LIMIT: usize = EVIDENCE_MIB as usize * 1024 * 1024;

fn check_evidence_size(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() > EVIDENCE_LIMIT {
        return Err("each evidence file must be at most 64 MiB");
    }
    Ok(())
}

// A join can outgrow both inputs. Check during generation and again after
// flushing the CSV writer's last buffer, before returning any bytes.
struct EvidenceCsv(csv::Writer<Vec<u8>>);

impl EvidenceCsv {
    fn new() -> Self {
        Self(csv::Writer::from_writer(Vec::new()))
    }

    fn write_record<I, T>(&mut self, record: I) -> Result<(), &'static str>
    where
        I: IntoIterator<Item = T>,
        T: AsRef<[u8]>,
    {
        self.0
            .write_record(record)
            .map_err(|_| "cannot encode evidence CSV")?;
        Self::check_output(self.0.get_ref())
    }

    fn finish(self) -> Result<Vec<u8>, &'static str> {
        let bytes = self
            .0
            .into_inner()
            .map_err(|_| "cannot encode evidence CSV")?;
        Self::check_output(&bytes)?;
        Ok(bytes)
    }

    fn check_output(bytes: &[u8]) -> Result<(), &'static str> {
        check_evidence_size(bytes).map_err(|_| "generated evidence CSV exceeds 64 MiB")
    }
}

fn parse_named_report<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    lists: &[&str],
    error: &'static str,
) -> Result<T, &'static str> {
    // Keep the typed pass for duplicate fields. Serde also accepts positional
    // structs and object-valued unit variants, which aren't part of v1.
    let document = serde_json::from_slice(bytes).map_err(|_| error)?;
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| error)?;
    for &entries in lists {
        if raw[entries].as_array().is_none_or(|items| {
            items.iter().any(|item| {
                !item.is_object() || item.get("action").is_some_and(|action| !action.is_string())
            })
        }) {
            return Err(error);
        }
    }
    Ok(document)
}

/// Supported application evidence paths, not vendor write permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Collection {
    /// Native Figma CSV parser and optional supplemental activity.
    People,
    /// Operator-normalized data. Check plan capabilities for reports and optional readers.
    Mapped,
    /// Standalone contract quantity reconciliation, never a named assignment.
    Capacity,
    /// Mapped inventory plus optional Google Directory data.
    Directory,
    /// Mapped inventory plus Slack workspace access logs or Enterprise+ member analytics.
    AccessLogs,
    /// Mapped inventory plus optional organization Copilot seat activity.
    CopilotSeats,
    /// Licensed Microsoft 365 Copilot usage, not GitHub Copilot or free Chat.
    CopilotReport,
    /// GitLab.com billable users of one top-level group.
    GitlabMembers,
    /// Company-wide Gong call activity aggregated by day.
    GongDaily,
    /// Outreach unlocked users and current sign-in, not product activity.
    OutreachUsers,
    /// Miro Enterprise active organization membership and last activity.
    MiroMembers,
    /// monday Work Management account activity, not board edits.
    MondayUsers,
    /// Zoom active and inactive host reports for completed date ranges.
    ZoomHosts,
}

/// Increment when the bundled capability assessment changes.
pub const CATALOG_VERSION: u32 = 79;

pub(crate) fn people_plan(key: &str) -> Option<crate::FigmaPlan> {
    use crate::FigmaPlan::{Enterprise, Organization, Professional};
    [Professional, Organization, Enterprise]
        .into_iter()
        .find(|p| p.as_str() == key)
}

pub(crate) fn zoom_workplace(application: &str, plan: &str) -> bool {
    application == "zoom"
        && matches!(
            plan,
            "pro-workplace" | "business-workplace" | "enterprise-workplace"
        )
}

/// Plan-specific provisioning evidence. Never authorization to modify assignments.
#[derive(Debug, Serialize)]
pub struct Provisioning {
    /// Eligibility for the specific capability named in `note`.
    pub status: Availability,
    /// Scope of the assessment and other prerequisites.
    pub note: &'static str,
    /// Official vendor documentation, when available.
    pub source: Option<&'static str>,
}

/// Unknown is deliberately distinct from a documented lack of support.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// Listed edition, still subject to administrator permissions.
    Documented,
    /// Additional requirements or entitlement checks are necessary.
    Conditional,
    /// Excluded by the vendor for this edition.
    Unsupported,
    /// Not established for this product and plan.
    Unknown,
}

/// A catalog entry describes the connector, not the permissions of a tenant.
#[derive(Debug, Serialize)]
pub struct Application {
    /// Stable identifier used in profiles.
    pub id: &'static str,
    /// Product name for display.
    pub name: &'static str,
    /// Catalog category, not a billing or ownership boundary.
    pub category: &'static str,
    /// Collection implemented by this build.
    pub collection: Collection,
    /// Evidence and plan constraints.
    pub activity: &'static str,
    /// What Seatwise can do, not every operation the vendor might offer.
    pub actions: &'static str,
    /// Source for the capability assessment.
    pub source: &'static str,
    /// Suggested normalized headers, not claims about native export formats.
    pub signals: &'static [&'static str],
}

const DESIGN: &str = "Design and collaboration";
const SALES: &str = "Sales and intelligence";
const COMMUNICATION: &str = "Communication";
const PRODUCTIVITY: &str = "Productivity";
const SMARTSHEET_PLANS: &[&str] = &["pro", "business", "enterprise", "advanced-work-management"];
const SMARTSHEET_SIGNALS: &[&str] = &["last_activity", "last_paid_activity"];
const WORKSPACE_SIGNALS: &[&str] = &["last_login", "last_active"];
const WORKSPACE_PLANS: &[&str] = &[
    "business-starter",
    "business-standard",
    "business-plus",
    "enterprise-starter",
    "enterprise-standard",
    "enterprise-plus",
];

// https://developers.google.com/workspace/admin/licensing/v1/how-tos/products
fn workspace_sku(plan: &str) -> Option<&'static str> {
    match plan {
        "business-starter" => Some("1010020027"),
        "business-standard" => Some("1010020028"),
        "business-plus" => Some("1010020025"),
        "enterprise-starter" => Some("1010020029"),
        "enterprise-standard" => Some("1010020026"),
        "enterprise-plus" => Some("1010020020"),
        _ => None,
    }
}

const GEMINI_EXPANDED: &[&str] = &[
    "business-standard",
    "business-plus",
    "enterprise-standard",
    "enterprise-plus",
];
const DROPBOX_TEAMS: &[&str] = &[
    "standard",
    "business",
    "advanced",
    "business-plus",
    "enterprise",
];
const BOX_PLANS: &[&str] = &[
    "business",
    "business-plus",
    "enterprise",
    "enterprise-plus",
    "enterprise-advanced",
];
const ENGINEERING: &str = "Engineering";
const DOCKER_PLANS: &[&str] = &["team", "business"];
const PROJECTS: &str = "Project management";
const SUPPORT: &str = "Customer support";
const FRESHDESK_PLANS: &[&str] = &["growth", "pro", "enterprise"];
const FRESHDESK_FIELDS: &[&str] = &["agent_status", "agent_role", "full_time_used"];
const ZENDESK_PLANS: &[&str] = &["suite", "support"];
const AI: &str = "AI tools";
const HR: &str = "HR and recruiting";
const SECURITY: &str = "Security and IT";
const MARKETING: &str = "Marketing";
const OPERATIONS: &str = "Finance and operations";

impl Application {
    /// Evidence reference for the selected plan, where it differs from the default.
    pub fn evidence_source(&self, plan: &str) -> &'static str {
        match (self.id, plan) {
            ("clickup", "enterprise") => "https://developer.clickup.com/reference/getuser",
            ("claude", "enterprise-usage") => {
                "https://platform.claude.com/docs/en/api/organization/analytics/users/list"
            }
            ("slack", "enterprise-plus") => {
                "https://docs.slack.dev/reference/methods/admin.analytics.members.activity/"
            }
            _ => self.source,
        }
    }

    pub(crate) fn can_price(&self, plan: &str) -> bool {
        !self.pricing_models(plan).is_empty()
    }

    pub(crate) fn pricing_models(&self, plan: &str) -> &'static [crate::config::BillingModel] {
        use crate::config::BillingModel::{PerAssignment, Prepaid};
        match self.id {
            _ if !self.supports_seat_audit(plan) => &[],
            "microsoft-365" if self.plan_keys().contains(&plan) => &[],
            "claude" if plan == "enterprise-usage" => &[],
            "slack" if membership::Membership::for_plan(self.id, plan).is_some() => &[],
            "gong" if plan == "foundation" => &[],
            "zoom" if zoom_workplace(self.id, plan) => &[Prepaid],
            "mural" if plan == mural::TIERED => &[Prepaid],
            "mural" => &[],
            "github" if self.plan_keys().contains(&plan) => &[],
            "docker"
            | "clickup"
            | "monday"
            | "asana"
            | "postman"
            | "airtable"
            | "cursor"
            | "intercom"
            | "mailchimp"
            | "greenhouse"
            | "lever"
            | "lastpass"
            | "datadog"
            | "marketo"
            | "semrush"
            | "docusign"
            | "jetbrains"
            | "adobe-creative-cloud"
            | "canva"
            | "lucidchart"
            | "salesloft"
            | "apollo"
            | "servicenow"
            | "linkedin-recruiter"
            | "linkedin-sales-navigator" => &[],
            "linear" | "calendly" if membership::Membership::for_plan(self.id, plan).is_none() => {
                &[]
            }
            "gemini" | "smartsheet" | "hubspot" | "onepassword" | "freshdesk" | "zendesk"
                if !self.plan_keys().contains(&plan) =>
            {
                &[]
            }
            "onepassword" | "linear" => &[PerAssignment],
            "hubspot" | "freshdesk" | "zendesk" | "calendly" => &[Prepaid],
            _ => &[Prepaid, PerAssignment],
        }
    }

    fn validate_pricing(
        &self,
        plan: &str,
        contract: &contracts::Contract,
    ) -> Result<(), &'static str> {
        contract.validate()?;
        match self.id {
            "claude" if plan == "enterprise-usage" => {
                Err("Claude seat activity does not establish annual commitments or usage charges")
            }
            "microsoft-365" if !self.can_price(plan) => Err(
                "Microsoft 365 enabled units do not establish subscription prices or renewal terms",
            ),
            "slack" if !self.can_price(plan) => Err(
                "Slack activity and Fair Billing eligibility do not establish charges, credits or cash savings",
            ),
            "gong" if plan == "foundation" => Err(
                "reconcile Gong Foundation, application seats and renewal allowances separately",
            ),
            "zoom" if zoom_workplace(self.id, plan) => usage::zoom::validate_pricing(contract),
            "github" if !self.can_price(plan) => {
                Err("a GitHub license snapshot cannot establish full-cycle billable seats")
            }
            "docker" => {
                Err("Docker product assignments cannot establish billed organization seats")
            }
            "jetbrains" => Err("JetBrains assigned licenses do not establish billed subscriptions"),
            "adobe-creative-cloud" => Err(
                "Creative Cloud profile allocations do not establish contract or renewal savings",
            ),
            "canva" => {
                Err("Canva organization activity does not establish billable seats or savings")
            }
            "lucidchart" => Err("Lucid Suite allocations do not establish contract savings"),
            "salesloft" => {
                Err("reconcile Salesloft package commitments and available invitations separately")
            }
            "apollo" => Err("Apollo user status does not establish subscription or credit savings"),
            "servicenow" => {
                Err("ServiceNow Fulfiller allocations do not establish contract or invoice savings")
            }
            "linkedin-recruiter" => {
                Err("Recruiter Searcher assignments do not establish contract or invoice savings")
            }
            "linkedin-sales-navigator" => Err(
                "Sales Navigator license assignments do not establish renewal or reassignment terms",
            ),
            "clickup" => Err(
                "ClickUp guest demand can require open paid seats; reconcile billing separately",
            ),
            "monday" => Err("monday.com seat blocks and guest groups require separate pricing"),
            "asana" => Err("reconcile Asana seat blocks and paused licenses separately"),
            "postman" => Err("reconcile Postman Auto-Flex, add-ons and billed capacity separately"),
            "intercom" => {
                Err("reconcile Intercom commitments, daily proration and usage charges separately")
            }
            "mailchimp" => Err(
                "Mailchimp Marketing seats are included; reconcile plan, contacts and sends separately",
            ),
            "greenhouse" => Err(
                "Greenhouse Recruiting permissions do not establish per-user subscription charges",
            ),
            "lever" => Err("Lever access roles do not establish per-user subscription charges"),
            "lastpass" => Err(
                "LastPass enrolled users and reserved licenses do not establish invoice savings",
            ),
            "datadog" => Err(
                "reconcile Datadog Incident Response commitments and peak concurrent seats separately",
            ),
            "marketo" => Err(
                "reconcile Marketo contacts, included Marketing Users, additional packs and add-ons separately",
            ),
            "semrush" => Err(
                "reconcile the included owner, additional Semrush seats and separately licensed tools with the subscription",
            ),
            "docusign" => Err(
                "reconcile Docusign subscription seats, envelope allowances and overages separately",
            ),
            "cursor" => {
                Err("reconcile Cursor seat tiers, usage charges and commitments separately")
            }
            "airtable" => Err(
                "reconcile Airtable billing cycles, unused seats and negotiated terms separately",
            ),
            "hubspot" => hubspot::validate_pricing(self, plan, contract),
            "mural" => mural::validate_pricing(plan, contract),
            "linear" | "calendly" => membership::validate_pricing(self, plan, contract),
            "onepassword" => onepassword::validate_pricing(self, plan, contract),
            "freshdesk" | "zendesk" => {
                let freshdesk = self.id == "freshdesk";
                let tier = if freshdesk { "full-time" } else { "agent" };
                if !self.pricing_models(plan).contains(&contract.model)
                    || contract.tiers.len() != 1
                    || (freshdesk && !contract.meters.is_empty())
                    || contract
                        .tiers
                        .get(tier)
                        .is_none_or(|tier| tier.unlimited || tier.access_loss_releases_license)
                {
                    return Err(if freshdesk {
                        "price only purchased Freshdesk full-time seats, without day passes or add-ons"
                    } else {
                        "price only purchased Zendesk Suite or Support agent seats"
                    });
                }
                Ok(())
            }
            "gemini"
                if !self.can_price(plan) || contract.tiers.keys().any(|key| key != "expanded") =>
            {
                Err(
                    "price only confirmed AI Expanded Access on an eligible plan; keep Workspace costs separate",
                )
            }
            "smartsheet"
                if !self.can_price(plan) || contract.tiers.keys().any(|key| key != "member") =>
            {
                Err("price only confirmed paid Smartsheet Members on the current seat model")
            }
            _ => Ok(()),
        }
    }

    /// Evaluate the declared edition offline, separately from Seatwise's readers.
    pub fn provisioning(&self, plan: &str) -> Provisioning {
        use Availability::*;
        let (status, note, source) = match self.id {
            "figma" => (
                match plan {
                    "enterprise" => Documented,
                    "organization" | "professional" => Unsupported,
                    _ => Unknown,
                },
                "SCIM seat management, not just user provisioning. Seatwise live commands require commercial Enterprise.",
                "https://developers.figma.com/docs/rest-api/scim-endpoints/",
            ),
            "slack" => (
                match plan {
                    "business-plus" | "business-plus-fair" | "enterprise" | "enterprise-plus" => {
                        Documented
                    }
                    "free" | "pro" | "pro-fair" => Unsupported,
                    _ => Unknown,
                },
                "User and group SCIM requires Business+ or Enterprise, independently of access logs.",
                "https://docs.slack.dev/admins/scim-api/",
            ),
            "zoom" => (
                match plan {
                    "business"
                    | "education"
                    | "enterprise"
                    | "business-workplace"
                    | "enterprise-workplace" => Conditional,
                    _ => Unknown,
                },
                "Okta SCIM plan assignment requires an approved vanity URL and configured licensed app assignments.",
                "https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0058988",
            ),
            "gong" => (
                Documented,
                "Check the provisioning source and highest-priority assignment. SCIM (including Okta and Entra) and Salesforce are separate options. Removing IdP app access deactivates the Gong account.",
                "https://help.gong.io/docs/set-up-team-member-provisioning",
            ),
            "google-workspace" if WORKSPACE_PLANS.contains(&plan) => (
                Conditional,
                "Check automatic licensing and inherited organizational unit settings. Directory access alone does not establish a Workspace assignment.",
                "https://knowledge.workspace.google.com/admin/billing/about-automatic-licensing-for-organizational-units",
            ),
            "microsoft-365" if self.plan_keys().contains(&plan) => (
                Conditional,
                "Entra licenses can be direct, inherited or both. Reconcile every assignment path. Group membership can grant other products.",
                "https://learn.microsoft.com/graph/api/resources/licenseassignmentstate?view=graph-rest-1.0",
            ),
            "mural" if matches!(plan, "enterprise" | mural::TIERED) => (
                Conditional,
                "Enterprise SCIM and reporting are separate from tiered membership. Verify company defaults and who controls the license. Never remove app access to change tiers.",
                "https://developers.mural.co/",
            ),
            "adobe-creative-cloud" if plan == "enterprise-named" => (
                Conditional,
                "Entra ID Sync uses SCIM for users and groups. Verify product profiles separately. Removing sync scope can disable access beyond this product.",
                "https://helpx.adobe.com/business/enterprise/identity-sso/integrate-with-microsoft-entra/add-microsoft-entra-id-sync.html",
            ),
            "miro" => (
                match plan {
                    "enterprise" | "enterprise-flp" => Documented,
                    _ => Unknown,
                },
                "Enterprise SCIM provisions default licenses. Check IdP ownership and shared groups separately from flexible licensing.",
                "https://help.miro.com/hc/en-us/articles/37593868431378-SCIM",
            ),
            "outreach" => (
                Conditional,
                "SCIM licensing and locking documented. Confirm access and CRM ownership; locking prevents sign-in.",
                "https://support.outreach.io/support/solutions/articles/159000426344-outreach-scim-protocol",
            ),
            "canva" if plan == "enterprise" => (
                Conditional,
                "Canva documents SCIM for single-team Enterprise, not multi-team organizations. Verify the actual authority separately from Admin API access.",
                "https://www.canva.dev/docs/scim/",
            ),
            "lucidchart" if plan == "enterprise-suite" => (
                Conditional,
                "Check admin provisioning versus content access, the IdP and group license settings. SCIM active is not a license. Automatic licensing can repurchase seats.",
                "https://developer.lucid.co/reference/overview-scim",
            ),
            "salesloft" if membership::SALESLOFT.contains(&plan) => (
                Conditional,
                "Okta SCIM can deactivate users. Verify entitlement, assignment rules and ownership separately. A username edit can replace the account.",
                "https://help.salesloft.com/s/article/Auto-User-Provisioning-Integration-with-Okta",
            ),
            "apollo" if plan == "organization" => (
                Conditional,
                "Check SAML SSO and provisioning with Okta or Entra. SCIM changes active status, not permission profiles. Apollo does not support SCIM Groups.",
                "https://knowledge.apollo.io/hc/en-us/articles/15570877535757-Configure-SCIM-User-Provisioning-for-SSO",
            ),
            "servicenow" if plan == "itsm-fulfiller" => (
                Unknown,
                "Subscription groups allocate access; measured roles determine rights. Check inherited and direct roles and upstream control separately.",
                "https://www.servicenow.com/docs/r/platform-administration/managing-user-subscriptions-v2.html",
            ),
            "linkedin-recruiter" if plan == "recruiter" => (
                Unknown,
                "Check Admin Center user and license management separately from billing. Verify upstream ownership; Recruiter SCIM control is unverified.",
                "https://www.linkedin.com/help/recruiter/answer/a419308",
            ),
            "linkedin-sales-navigator" if membership::NAVIGATOR.contains(&plan) => (
                Documented,
                "SCIM-managed licenses belong to the tagged IdP, not Admin Center. Check Okta, Entra or OneLogin assignments. Admin permissions remain separate.",
                "https://www.linkedin.com/help/sales-navigator/answer/a1657264",
            ),
            "zoominfo" => (
                Conditional,
                "Confirm whether IdP SCIM, Salesforce subscription sets or an administrator controls product access. SSO alone does not establish ownership.",
                "https://help.zoominfo.com/s/article/How-to-Set-Up-Auto-Provisioning-for-Admins",
            ),
            "webex" if plan == "suite" => (
                Conditional,
                "Okta SCIM is separate from automatic license assignment. Check Directory Connector and group templates. Unassigning the app in Okta can deactivate the account.",
                "https://help.webex.com/en-us/article/nmm9pzdb/Synchronize-Okta-users-into-Control-Hub",
            ),
            "smartsheet" if plan == "enterprise" => (
                Conditional,
                "Check Directory Integration first. Okta or Entra group assignments can override local seats. The most privileged group wins and app unassignment can deactivate the user.",
                "https://help.smartsheet.com/articles/2482731-configure-Okta-SCIM",
            ),
            "hubspot" if matches!(plan, "professional-seats" | "enterprise-seats") => (
                Conditional,
                "Confirm product eligibility, SSO, verified domains and Okta role to permission-set mapping. SCIM may reassign a seat.",
                "https://knowledge.hubspot.com/user-management/provision-hubspot-users-with-scim-through-okta",
            ),
            "onepassword" if plan == "business" => (
                Documented,
                "SCIM provisioning is separate from SSO and can suspend accounts. Check upstream ownership and recovery roles. Never use suspension to infer a seat release.",
                "https://support.1password.com/provisioning/",
            ),
            "lastpass" if matches!(plan, "business" | "business-max") => (
                Conditional,
                "Check Entra SCIM and group ownership separately. Groups can also grant policies and shared folders. Seatwise never changes LastPass access.",
                "https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2FSet_Up_Azure_Active_Directory_Integration.html",
            ),
            "docker" if DOCKER_PLANS.contains(&plan) => (
                Conditional,
                "Verify SSO, SCIM entitlement and group mapping separately. IdP unassignment can deactivate the Docker account, not just reclaim a product license.",
                "https://docs.docker.com/security/provisioning/scim/",
            ),
            "zendesk" if ZENDESK_PLANS.contains(&plan) => (
                Conditional,
                "SCIM is an early access program. Confirm enrollment, SAML, OAuth and product role mappings before assuming IdP control.",
                "https://support.zendesk.com/hc/en-us/articles/11636288096410-Setting-up-and-managing-SCIM-user-provisioning-EAP",
            ),
            "intercom" if membership::INTERCOM.contains(&plan) => (
                Conditional,
                "SCIM requires SAML SSO and a separate IdP app per workspace. Unassignment can permanently delete the teammate. Check role provisioning and exclusions.",
                "https://www.intercom.com/help/en/articles/5798401-system-for-cross-domain-identity-management-scim-provisioning",
            ),
            "mailchimp" if membership::MAILCHIMP.contains(&plan) => (
                Unknown,
                "Owners and admins manage direct users. SCIM not verified. Revoking a user removes their API keys; check integrations and agency access separately.",
                "https://mailchimp.com/help/manage-user-levels-in-your-account/",
            ),
            "datadog" if plan == "incident-response" => (
                Conditional,
                "The Seats API manages product assignments, not organization membership. Verify site, permissions and automatic seat claims. No Seatwise writer or verified SCIM seat route.",
                "https://docs.datadoghq.com/api/latest/seats/",
            ),
            "semrush" if membership::SEMRUSH_ONE.contains(&plan) => (
                Unknown,
                "Check User Management and upstream ownership. SCIM not verified. Freeing a user slot does not cancel the subscription charge.",
                "https://www.semrush.com/kb/1409-user-management",
            ),
            "marketo" if membership::MARKETO.contains(&plan) => (
                Conditional,
                "User Management API, not verified SCIM. Check Adobe IMS ownership: standard users and API-only users can have different administrators. Review all workspaces and integration dependencies.",
                "https://experienceleague.adobe.com/en/docs/marketo-developer/marketo/rest/user-management",
            ),
            "greenhouse" if membership::GREENHOUSE.contains(&plan) => (
                if plan == "core" {
                    Unsupported
                } else {
                    Conditional
                },
                "Entra SCIM requires Plus or Pro and existing Entra SSO. Users only, not groups. Removing app access can deactivate the Recruiting account.",
                "https://support.greenhouse.io/hc/en-us/articles/35654588835867-Configure-SCIM-for-Microsoft-Entra-ID",
            ),
            "lever" if membership::LEVER.contains(&plan) => (
                Conditional,
                "Lever v1 user management requires separate endpoint permissions. Okta SAML sign-in does not provide SCIM group role assignment. Check approval chains before any access change.",
                "https://help.lever.co/s/article/Enabling-a-SAML-integration-with-Okta",
            ),
            "jetbrains" if membership::JETBRAINS.contains(&plan) => (
                Conditional,
                "JetBrains Account API, not SCIM. Organization admins enable the API. Verify team scope and upstream assignment rules. Revocation can remove product access.",
                "https://sales.jetbrains.com/hc/en-gb/articles/4406854152978-JetBrains-Account-API",
            ),
            "docusign" if membership::DOCUSIGN.contains(&plan) => (
                Conditional,
                "Verify organization entitlement and the separate SCIM connector for this account. An eSignature permission profile is not a billing tier.",
                "https://support.docusign.com/s/document-item?language=en_US&bundleId=rrf1583359212854&topicId=xuw1746566890048.html",
            ),
            "confluence" | "jira" => (
                Conditional,
                "Confirm Atlassian Guard user provisioning separately from the product plan. Default groups cannot be managed by SCIM.",
                "https://support.atlassian.com/provisioning-users/docs/understand-user-provisioning/",
            ),
            "salesforce" => (
                match plan {
                    "enterprise" | "unlimited" | "performance" | "developer" => Documented,
                    "professional" => Conditional,
                    _ => Unknown,
                },
                "General API access only, not SCIM. Professional requires a Web Services API add-on.",
                "https://help.salesforce.com/s/articleView?id=000385436&language=en_US&type=1",
            ),
            "github" => (
                Conditional,
                "Check Enterprise Managed Users and provisioning ownership. Removing an IdP assignment may disable access, not just a license.",
                "https://docs.github.com/enterprise-cloud@latest/admin/identity-and-access-management/provisioning-user-accounts-for-enterprise-managed-users/configuring-scim-provisioning-for-enterprise-managed-users",
            ),
            "github-copilot" => (
                match plan {
                    "business" | "enterprise" => Documented,
                    _ => Unknown,
                },
                "Organization Copilot seats API, not SCIM. Requires owner access; do not remove organization membership.",
                "https://docs.github.com/en/rest/copilot/copilot-user-management",
            ),
            "gitlab" => (
                match plan {
                    "premium" | "ultimate" => Conditional,
                    "free" => Unsupported,
                    _ => Unknown,
                },
                "GitLab.com group SCIM requires group SAML SSO. Deprovisioning can remove group access; it is not a seat downgrade.",
                "https://docs.gitlab.com/user/group/saml_sso/scim_setup/",
            ),
            "dropbox" if DROPBOX_TEAMS.contains(&plan) => (
                Conditional,
                "Microsoft Entra SCIM can provision and deprovision team members independently of SSO. Confirm assignment ownership and file transfers.",
                "https://help.dropbox.com/integrations/microsoft-entra-id",
            ),
            "gemini" if GEMINI_EXPANDED.contains(&plan) => (
                Conditional,
                "Confirm regional eligibility, purchase owner and the separate AI Expanded Access assignment. Individual purchases and bundled Workspace features are not organization-paid add-ons.",
                "https://knowledge.workspace.google.com/admin/generative-ai/workspace-with-gemini/ai-expanded-access",
            ),
            "box" if BOX_PLANS.contains(&plan) => (
                Conditional,
                "Confirm SAML just-in-time provisioning and any IdP-specific Box API sync separately. Sign-in can create an account.",
                "https://docs.box.com/en/box-admin-tools/box-security/setting-up-single-sign-on-sso-for-your-organization",
            ),
            "airtable" => (
                match plan {
                    "business-self-serve" | "business-sales-led" | "enterprise-scale" => {
                        Conditional
                    }
                    "free" | "team" => Unsupported,
                    _ => Unknown,
                },
                "Confirm SCIM eligibility and SSO. Business does not support group provisioning. Removing access is not a seat downgrade.",
                "https://support.airtable.com/articles/1437991116-managing-users-via-idp-sync",
            ),
            "cursor" => (
                match plan {
                    "enterprise" => Conditional,
                    "teams-legacy" | "teams-x" => Unsupported,
                    _ => Unknown,
                },
                "Enterprise SCIM requires active SSO and enablement. Unassigning a user removes team access, not just a paid tier.",
                "https://cursor.com/docs/account/teams/scim",
            ),
            "postman" => (
                match plan {
                    "enterprise" => Conditional,
                    "free" | "solo" | "team" => Unsupported,
                    _ => Unknown,
                },
                "Enterprise SCIM requires SSO and an administrator. Include group-assigned roles. Deprovisioning can remove team access.",
                "https://learning.postman.com/docs/administration/scim-provisioning/scim-provisioning-overview/",
            ),
            "asana" => (
                match plan {
                    "enterprise" | "enterprise-compliance" | "enterprise-plus" => Conditional,
                    "starter" | "advanced" | "personal" => Unsupported,
                    _ => Unknown,
                },
                "SCIM requires a service account in an Enterprise domain. Users excludes guests. Deprovisioning is not a license downgrade.",
                "https://developers.asana.com/docs/scim",
            ),
            "monday" => (
                match plan {
                    "enterprise" => Documented,
                    _ if self.plan_keys().contains(&plan) => Unsupported,
                    _ => Unknown,
                },
                "Enterprise SCIM requires both administrators. Deprovisioning deactivates the account, not just a Work Management assignment.",
                "https://support.monday.com/hc/en-us/articles/360021861660-SCIM-Provisioning-Custom-Setup",
            ),
            "clickup" if self.plan_keys().contains(&plan) => (
                Conditional,
                "Verify Okta SSO and SCIM role mapping. Unset ClickUp roles can default to member. Entra provisioning requires a custom application.",
                "https://help.clickup.com/hc/en-us/articles/6305052795287-Okta-SCIM-ClickUp-configuration-guide",
            ),
            "linear" | "calendly" => (
                match plan {
                    "enterprise" => Documented,
                    _ if self.plan_keys().contains(&plan) => Unsupported,
                    _ => Unknown,
                },
                if self.id == "linear" {
                    "Enterprise SCIM can suspend workspace access. Check IdP-managed roles and teams; a guest is not a free seat."
                } else {
                    "Enterprise SCIM requires SSO. The IdP controls removals when enabled; roles are managed in Calendly. Removing a user does not remove a purchased seat."
                },
                if self.id == "linear" {
                    "https://linear.app/docs/scim"
                } else {
                    "https://calendly.com/help/scim-user-provisioning-overview"
                },
            ),
            "notion" => (
                match plan {
                    "enterprise" => Documented,
                    "free" | "plus" | "business" => Unsupported,
                    _ => Unknown,
                },
                "Enterprise SCIM manages members and groups, not guests. Check each member's upstream owner before removing workspace access.",
                "https://www.notion.com/help/provision-users-and-groups-with-scim",
            ),
            "chatgpt-enterprise" => (
                match plan {
                    "enterprise" | "edu" => Documented,
                    "business" => Unsupported,
                    _ => Unknown,
                },
                "Workspace SCIM requires an Enterprise or Edu workspace owner. Tenant-wide mappings can control other products. Losing workspace access is not a downgrade.",
                "https://help.openai.com/en/articles/10011769-scim-provisioning-and-management",
            ),
            "claude" => (
                match plan {
                    "enterprise" | "enterprise-usage" => Documented,
                    "team" => Unsupported,
                    _ => Unknown,
                },
                "Claude organization SCIM requires Enterprise and SSO. Team supports JIT, not SCIM. Role groups control membership separately from seat tiers.",
                "https://support.claude.com/en/articles/13133195-set-up-jit-or-scim-provisioning",
            ),
            _ => {
                return Provisioning {
                    status: Unknown,
                    note: "Plan-specific provisioning not verified. Confirm with the administrator.",
                    source: None,
                };
            }
        };
        Provisioning {
            status,
            note,
            source: Some(source),
        }
    }
}

/// Applications available in this build. Discovery never contacts a vendor.
pub const CATALOG: &[Application] = &[
    Application {
        id: "figma",
        category: DESIGN,
        name: "Figma",
        collection: Collection::People,
        activity: "People CSV (Organization/Enterprise); product edits and Dev Mode. Enterprise Activity Logs supplement, never replace, the CSV.",
        actions: "Seat changes only. Commercial Enterprise: experimental Figma Direct, Okta or Entra, with approval. Never deactivate.",
        source: "https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests",
        signals: &[],
    },
    Application {
        id: "gong",
        category: SALES,
        name: "Gong",
        collection: Collection::GongDaily,
        activity: "Map call and non-call work separately. Optional daily Stats requires a completed UTC day and a company day ending at or after UTC midnight.",
        actions: "Foundation: review only. Collaborators have no seat and limited free access. Check application seats, recording and coaching before changing access. Legacy plans use custom rules.",
        source: "https://help.gong.io/docs/plans-and-seats",
        signals: &["last_gong_activity"],
    },
    Application {
        id: "outreach",
        category: SALES,
        name: "Outreach",
        collection: Collection::OutreachUsers,
        activity: "Unlocked users JSON or optional REST v2 read: currentSignInAt is the latest sign-in, not lastSignInAt. Corroborate with dated work, not a 30-day count.",
        actions: "Users import and reader are review only. Check mailbox, prospect and sequence ownership before considering a seat lock.",
        source: "https://developers.outreach.io/api/reference/user/paths/~1users/get",
        signals: &["last_sign_in", "last_outreach_activity"],
    },
    Application {
        id: "zoominfo",
        category: SALES,
        name: "ZoomInfo",
        collection: Collection::Mapped,
        activity: "Map Usage Insights per-user last login and last activity. Check package, provisioning dates and coverage; zero credits do not mean no use.",
        actions: "Review only. Deactivation removes access. Confirm all affected subscriptions, saved work and reassignment terms before acting.",
        source: "https://help.zoominfo.com/s/article/Overview-of-the-Usage-Insights-Dashboard",
        signals: &["last_login", "last_active"],
    },
    Application {
        id: "slack",
        category: COMMUNICATION,
        name: "Slack",
        collection: Collection::AccessLogs,
        activity: "Enterprise+: check organization-wide message reads or posts and independent other use. Pro and Business+: access logs include API traffic. Choose a -fair key only for confirmed self-service Fair Billing.",
        actions: "Enterprise+ and Fair Billing: review only. Automatic Fair Billing credits after over 28 days of inactivity are not cash savings. Other plans use custom rules.",
        source: "https://slack.com/help/articles/218915077-Slacks-Fair-Billing-Policy",
        signals: &["last_access", "last_active"],
    },
    Application {
        id: "zoom",
        category: COMMUNICATION,
        name: "Zoom",
        collection: Collection::ZoomHosts,
        activity: "Mapped hosting dates or optional Zoom v2 host reports. The last positive 24-day period end is an upper bound, not a meeting date. Confirm paid features separately.",
        actions: "Manual only. Use the -workplace policies to check paid counts, Meetings Basic permission, the 40-minute limit, add-ons, recordings and scheduled meetings. Unassigned is not Basic.",
        source: "https://developers.zoom.us/docs/api/meetings/#tag/reports/GET/report/users",
        signals: &["last_hosted"],
    },
    Application {
        id: "google-workspace",
        category: PRODUCTIVITY,
        name: "Google Workspace",
        collection: Collection::Directory,
        activity: "Mapped CSV or Google-Apps SKU and Directory JSON with optional Gmail replies, Drive work and Meet participation. Bulk Directory logins can be inaccurate. For paid editions, app fetch --google-licenses can look up each ID instead. Neither login nor absent events establish service use or inactivity.",
        actions: "Native import is review only. For multiple editions under one customer, import each SKU separately on the same UTC day with disjoint users. Check automatic licensing, add-ons, retention and ownership. A Directory user is not proof of a paid seat.",
        source: "https://developers.google.com/workspace/admin/directory/v1/guides/manage-users",
        signals: WORKSPACE_SIGNALS,
    },
    Application {
        id: "microsoft-365",
        category: PRODUCTIVITY,
        name: "Microsoft 365",
        collection: Collection::Mapped,
        activity: "Graph active user detail CSV (Reports.Read.All) is not a license roster. For SPE_E3 or SPE_E5, reconcile offline JSON or read assignments with app microsoft-licenses. Optionally join four service dates with --graph-usage and supply other suite activity independently.",
        actions: "SPE_E3 and SPE_E5: review only. Check group licensing, add-ons, device and security needs, mailbox retention and ownership. Other plans use custom rules.",
        source: "https://learn.microsoft.com/graph/api/reportroot-getoffice365activeuserdetail?view=graph-rest-1.0",
        signals: &graph::SUITE_SIGNALS,
    },
    Application {
        id: "microsoft-teams",
        category: COMMUNICATION,
        name: "Microsoft Teams",
        collection: Collection::Mapped,
        activity: "Graph Teams user activity detail CSV (Reports.Read.All). Check report period, refresh date and user IDs.",
        actions: "Manual only. Check whether Teams is bundled before pricing or removing a license.",
        source: "https://learn.microsoft.com/graph/api/reportroot-getteamsuseractivityuserdetail?view=graph-rest-1.0",
        signals: &["last_teams"],
    },
    Application {
        id: "microsoft-365-copilot",
        category: AI,
        name: "Microsoft 365 Copilot",
        collection: Collection::CopilotReport,
        activity: "Graph v1.0 licensed Copilot usage detail CSV or opt-in commercial Graph read. Excludes unlicensed Copilot Chat. Check refresh date and unobscured principals.",
        actions: "Manual only. Review the add-on, not the underlying suite license.",
        source: "https://learn.microsoft.com/microsoft-365/copilot/extensibility/api/admin-settings/reports/copilotreportroot-getmicrosoft365copilotusageuserdetail",
        signals: &["last_copilot_activity"],
    },
    Application {
        id: "salesforce",
        category: SALES,
        name: "Salesforce",
        collection: Collection::Mapped,
        activity: "Active User SOQL CSV, optional REST query or mapped evidence. LastLoginDate is a successful login, not proof of product use. Corroborate with independent activity.",
        actions: "SOQL imports and REST reads are review only. Freezing does not free a license. Check record ownership, integrations and reassignment separately.",
        source: "https://developer.salesforce.com/docs/platform/object-reference/references/standard-objects/object-user.html",
        signals: &["last_login", "last_active"],
    },
    Application {
        id: "github",
        category: ENGINEERING,
        name: "GitHub Enterprise Cloud",
        collection: Collection::Mapped,
        activity: "Cloud license CSV checks inventory only. Supply independent dated enterprise work. The 30-day dormant flag misses private Git operations, SSH, token and app access.",
        actions: "Cloud presets are review only. Protect owners and automation. Check collaborators and provisioning separately from Copilot.",
        source: "https://docs.github.com/en/enterprise-cloud@latest/billing/reference/license-reports",
        signals: &["last_enterprise_activity"],
    },
    Application {
        id: "github-copilot",
        category: AI,
        name: "GitHub Copilot",
        collection: Collection::CopilotSeats,
        activity: "Organization activity CSV or opt-in seats API. Last interaction, not authentication. Rolling 90 days; allow 24 hours for updates and corroborate IDE use independently. Blank dates need review.",
        actions: "Manual only. Review the add-on and assignment source, never remove organization membership.",
        source: "https://docs.github.com/en/copilot/reference/metrics-data#copilot-activity-report",
        signals: &["last_copilot_activity", "last_active"],
    },
    Application {
        id: "jira",
        category: PROJECTS,
        name: "Atlassian Jira",
        collection: Collection::Mapped,
        activity: "Cloud directory CSV: Last seen in Jira for one site, plus independent use. Shared Jira navigation can count; API and email use can be missed.",
        actions: "Manual only. Check project ownership and all groups granting Jira. Never suspend the Atlassian account.",
        source: "https://support.atlassian.com/security-and-access-policies/docs/export-users-from-a-site/",
        signals: &["last_jira", "last_active"],
    },
    Application {
        id: "confluence",
        category: PROJECTS,
        name: "Atlassian Confluence",
        collection: Collection::Mapped,
        activity: "Cloud directory CSV: Last seen in Confluence for one site, plus independent use. Guest views can count; API and email use can be missed.",
        actions: "Manual only. Check space ownership, guest access and all groups granting Confluence. Never suspend the Atlassian account.",
        source: "https://support.atlassian.com/security-and-access-policies/docs/export-users-from-a-site/",
        signals: &["last_confluence", "last_active"],
    },
    Application {
        id: "miro",
        category: DESIGN,
        name: "Miro",
        collection: Collection::MiroMembers,
        activity: "Enterprise: mapped CSV or optional organization member activity. Corroborate with independent use. Opening a board is not proof of editing.",
        actions: "Manual only. Declare enterprise-flp only for confirmed Flexible Licensing. Review board ownership and editing needs before moving Collaborate or legacy Full to Free Restricted, never Free.",
        source: "https://developers.miro.com/reference/enterprise-get-organization-members",
        signals: &["last_miro_activity", "last_active"],
    },
    Application {
        id: "mural",
        category: DESIGN,
        name: "Mural",
        collection: Collection::Mapped,
        activity: "Enterprise tiered: map company Members across all workspaces. Reports can lag 24-48 hours. Verify coverage and Full-only work separately.",
        actions: "Only confirmed enterprise-tiered: manually review Full to Limited, never Guest. Check ownership, facilitation and permissions. Limited is covered by the platform fee.",
        source: "https://support.mural.co/s/article/Upgrade-or-downgrade-Limited-Members-and-Full-Members",
        signals: &["last_activity", "last_full_work"],
    },
    Application {
        id: "canva",
        category: DESIGN,
        name: "Canva",
        collection: Collection::Mapped,
        activity: "Enterprise: check both last activity and last login. Sign-in is not design activity. Login history expires after 270 days; missing dates are unknown.",
        actions: "Review only. Verify paid assignments across teams, shared designs, brand assets and upstream provisioning. Organization roles do not prove billing.",
        source: "https://www.canva.dev/docs/admin/api-reference/users/list-users/",
        signals: &["last_active", "last_login"],
    },
    Application {
        id: "lucidchart",
        category: DESIGN,
        name: "Lucidchart",
        collection: Collection::Mapped,
        activity: "Enterprise Lucid Suite: verify paid work in both Lucidchart and Lucidspark. Login, viewing and limited-access board edits do not prove a paid license is needed.",
        actions: "Review only. Delicensing can require transfer of documents and shape libraries. Check automatic grants and upstream provisioning. Never deactivate.",
        source: "https://help.lucid.co/hc/en-us/articles/360049832931-Lucid-admin-panel-User-management",
        signals: &["last_chart_work", "last_spark_work"],
    },
    Application {
        id: "adobe-creative-cloud",
        category: DESIGN,
        name: "Adobe Creative Cloud",
        collection: Collection::Mapped,
        activity: "Map work across the licensed desktop apps and cloud services. Activation, sign-in and assignment reports do not establish use. Content Logs miss offline work.",
        actions: "Review only. Reconcile one named-user bundle. Check overlapping profile entitlements, integration dependencies, storage and asset ownership before any manual change.",
        source: "https://helpx.adobe.com/business/enterprise/licensing/licensing-overview/product-profiles-and-license-assignment.html",
        signals: &["last_desktop_work", "last_cloud_work"],
    },
    Application {
        id: "salesloft",
        category: SALES,
        name: "Salesloft",
        collection: Collection::Mapped,
        activity: "Map active paid assignments for one package. Last Login can reflect session start. Verify dated human work separately; exclude automated cadence sends.",
        actions: "Review only. Deactivation removes access. Check cadence, mailbox, integration and contact ownership. Available invitations are not assigned licenses.",
        source: "https://help.salesloft.com/s/article/Manage-Users",
        signals: &["last_login", "last_salesloft_work"],
    },
    Application {
        id: "apollo",
        category: SALES,
        name: "Apollo",
        collection: Collection::Mapped,
        activity: "Compare successful access with dated human work in Apollo. Automated sends, credit totals and user creation do not establish use.",
        actions: "Review only. Billing and Seat Manager grants privileges, not a safe free tier. Check deal and sequence ownership, mailboxes and scheduled messages. Deactivation does not resize the contract.",
        source: "https://knowledge.apollo.io/hc/en-us/articles/4409130537101-Add-Manage-and-Deactivate-Users",
        signals: &["last_access", "last_apollo_work"],
    },
    Application {
        id: "linkedin-sales-navigator",
        category: SALES,
        name: "LinkedIn Sales Navigator",
        collection: Collection::Mapped,
        activity: "Use dated Sales Navigator work on the current contract. Days Active includes LinkedIn.com, and former license holders can still appear in usage reports.",
        actions: "Review only. No License preserves the user but ends Sales Navigator access. Check monthly assignment limits, saved leads and CRM sync.",
        source: "https://www.linkedin.com/help/sales-navigator/answer/a103027",
        signals: &["last_navigator_work"],
    },
    Application {
        id: "webex",
        category: COMMUNICATION,
        name: "Webex",
        collection: Collection::Mapped,
        activity: "Control Hub user management CSV for one Webex Suite site. Last Service Accessed Time includes background token refreshes, not just sign-ins. Check paid feature use independently.",
        actions: "Review only. Reconcile Suite assignments by site and email. Check calling, meetings, messaging, recordings and overlapping automatic assignments before counting licenses.",
        source: "https://help.webex.com/en-us/article/afv3q8/Control-Hub-user-management-CSV-file-reference",
        signals: &["last_service_access", "last_paid_feature"],
    },
    Application {
        id: "notion",
        category: PRODUCTIVITY,
        name: "Notion",
        collection: Collection::Mapped,
        activity: "Enterprise Admin API user activity CSV (beta). Use a completed UTC range and corroborate page views or edits with independent usage.",
        actions: "Manual only. Review private pages and workspace membership. Guests are not equivalent to members; a free seat is not a mid-cycle refund.",
        source: "https://developers.notion.com/reference/admin/create-user-activity-analytics-report",
        signals: &["last_page_activity", "last_active"],
    },
    Application {
        id: "dropbox",
        category: PRODUCTIVITY,
        name: "Dropbox",
        collection: Collection::Mapped,
        activity: "Mapped team activity plus independent usage. Logs can lag 24 hours and miss co-authoring. Neither storage nor join dates prove use.",
        actions: "Review only. Include pending invitations and suspended members in licenses_used. Suspension blocks access without releasing a license. Check storage before reducing capacity.",
        source: "https://help.dropbox.com/plans/add-licenses-or-space",
        signals: &["last_team_activity", "last_active"],
    },
    Application {
        id: "box",
        category: PRODUCTIVITY,
        name: "Box",
        collection: Collection::Mapped,
        activity: "Managed User Details CSV: Last Activity includes views, downloads, uploads and edits, not just logins. Check all pages and corroborate usage independently.",
        actions: "Review only. Inactive managed users still consume paid seats. Check content ownership, collaborators, workflows and retention.",
        source: "https://docs.box.com/en/box-admin-tools/reporting-and-insights/user-details-report",
        signals: &["last_box_activity", "last_active"],
    },
    Application {
        id: "gitlab",
        category: ENGINEERING,
        name: "GitLab",
        collection: Collection::GitlabMembers,
        activity: "GitLab.com: reconcile billable members of a top-level group. Corroborate account activity with independent use in this namespace.",
        actions: "Manual only. Check project, subgroup and invited access. Guest is billable on Premium; check all roles on Ultimate. Never disable a GitLab.com account.",
        source: "https://docs.gitlab.com/api/group_members/#list-all-billable-group-members",
        signals: &["last_gitlab_activity", "last_active"],
    },
    Application {
        id: "jetbrains",
        category: ENGINEERING,
        name: "JetBrains",
        collection: Collection::Mapped,
        activity: "Named IntelliJ IDEA Ultimate subscriptions: corroborate license last seen with independent IDE work. For standalone License Vault Cloud concurrency use `app jetbrains-usage` separately.",
        actions: "Review only. Verify offline activation, assignment history and renewal terms. Neither named assignments nor Vault sessions establish savings.",
        source: "https://account.jetbrains.com/api-doc",
        signals: &["last_license_seen", "last_ide_work"],
    },
    Application {
        category: ENGINEERING,
        id: "docker",
        name: "Docker",
        collection: Collection::Mapped,
        activity: "Business Desktop Insights distinguishes Desktop use from browser login. Verify sign-in, analytics coverage, refresh lag and independent use outside Desktop.",
        actions: "Review assigned Team or Business product licenses only. Check team, direct and automatic assignments. Organization seats and pending invitations are separate; no billing or access changes.",
        source: "https://docs.docker.com/accounts/organization/insights/",
        signals: &["last_desktop", "last_browser_login", "last_other_use"],
    },
    Application {
        category: ENGINEERING,
        id: "postman",
        name: "Postman",
        collection: Collection::Mapped,
        activity: "Compare workspace activity with independently confirmed team work. Last active on in the Team members report is a sign-in, not a workspace action.",
        actions: "Review only. Reconcile paid Developer and Super Admin seats separately from support accounts. Check group roles, monitors, integrations, collection owners and Auto-Flex. No pricing or changes.",
        source: "https://learning.postman.com/docs/administration/managing-your-team/team-members/manage-roles/",
        signals: &["last_workspace_activity", "last_team_work"],
    },
    Application {
        category: ENGINEERING,
        id: "datadog",
        name: "Datadog",
        collection: Collection::Mapped,
        activity: "Incident Response bundle: verify on-call duties and qualifying incident actions separately. Assignment dates, logins, views and synced chat are not evidence of paid use.",
        actions: "Review only. Protect schedules, escalation policies, paging preferences and response owners. Check peak concurrent seats, commitments and automatic claims. Never disable the account.",
        source: "https://docs.datadoghq.com/account_management/billing/incident_response/",
        signals: &["last_on_call_duty", "last_incident_action"],
    },
    Application {
        category: PROJECTS,
        id: "asana",
        name: "Asana",
        collection: Collection::Mapped,
        activity: "Compare successful Asana logins with independently dated organization work. An invitation, task assignment or membership creation is not work.",
        actions: "Review only. Confirm one whole organization, accepted paid seats and zero pending invites. Protect administrators and the billing owner. Check paused licenses, project owners and recurring tasks separately.",
        source: "https://asana.com/features/admin-security/admin-console",
        signals: &["last_login", "last_org_work"],
    },
    Application {
        category: PROJECTS,
        id: "monday",
        name: "monday.com Work Management",
        collection: Collection::MondayUsers,
        activity: "Compare account activity with independently dated board work. The optional users query does not establish product membership or editing activity.",
        actions: "Review only. Confirm a single paid Work Management product, standard roles and no pending invites. Protect admins. Check board owners, automations, guest groups and seat blocks separately.",
        source: "https://developer.monday.com/api-reference/reference/users",
        signals: &["last_account_day", "last_board_work"],
    },
    Application {
        category: PROJECTS,
        id: "linear",
        name: "Linear",
        collection: Collection::Mapped,
        activity: "Map verified authored work and independent workspace use. Issue assignment, an issue update or absence of a login is not evidence of individual inactivity.",
        actions: "Review only. Count unsuspended paid users including guests. Protect admins, workspace and team owners. Suspension cuts access; annual credits are not refunds.",
        source: "https://linear.app/docs/billing-and-plans",
        signals: &["last_contribution", "last_workspace_use"],
    },
    Application {
        category: PROJECTS,
        id: "clickup",
        name: "ClickUp",
        collection: Collection::Mapped,
        activity: "Map Last Active and independently dated work in this Workspace. Enterprise can import saved v2 responses or read Workspace seats and Get User directly. Last Active alone does not establish paid feature use.",
        actions: "Review only. Count joined owners, admins and standard members. Exclude mixed or pending populations. Permission controlled guests can require open member seats; no automatic pricing.",
        source: "https://help.clickup.com/hc/en-us/articles/6303244318999-Pricing-per-user-role-and-plan",
        signals: &["last_active", "last_workspace_work"],
    },
    Application {
        id: "zendesk",
        category: SUPPORT,
        name: "Zendesk",
        collection: Collection::Mapped,
        activity: "Import saved Support Users v2 JSON or look up paid agents by ID. Last login includes API token traffic. Supply independent dated agent work and the Admin Center used seat count.",
        actions: "Review only. Suspended agents still consume seats. Check ticket routing, ownership, integrations and roles across all products.",
        source: "https://developer.zendesk.com/api-reference/ticketing/users/users/#show-many-users",
        signals: &["last_login_or_api", "last_agent_work"],
    },
    Application {
        id: "intercom",
        category: SUPPORT,
        name: "Intercom",
        collection: Collection::Mapped,
        activity: "Check successful teammate logins and independent Full-seat work. Last Active in the Teammates CSV can mean just having a browser open.",
        actions: "Review only. Changing Full to Lite permanently deletes personal macros. SCIM deprovisioning can delete the teammate. Verify permissions, conversations and routing separately.",
        source: "https://www.intercom.com/help/en/articles/8205716-seats",
        signals: &["last_login", "last_full_work"],
    },
    Application {
        id: "freshdesk",
        category: SUPPORT,
        name: "Freshdesk",
        collection: Collection::Mapped,
        activity: "Map active full-time support agents, dated replies or notes they authored and independent other work. Ticket assignment is not activity.",
        actions: "Review only. Occasional agents can consume day passes. Deactivation can unassign tickets and delete schedules without reducing purchased seats. Protect admins and integrations.",
        source: "https://support.freshdesk.com/support/solutions/articles/37602-understand-full-time-vs-occasional-agents",
        signals: &["last_reply_or_note", "last_other_work"],
    },
    Application {
        category: SUPPORT,
        id: "servicenow",
        name: "ServiceNow",
        collection: Collection::Mapped,
        activity: "Reconcile active ITSM Fulfiller User allocations after the daily refresh. Separate instance sign-ins from verified human fulfillment work.",
        actions: "Review only. Protect admins, integration owners and service duties. Do not change groups or roles, disable users or infer savings from allocation counts.",
        source: "https://www.servicenow.com/docs/r/australia/platform-administration/subscription-details-v2.html",
        signals: &["last_login", "last_fulfiller_work"],
    },
    Application {
        category: AI,
        id: "chatgpt-enterprise",
        name: "ChatGPT Enterprise and Edu",
        collection: Collection::Mapped,
        activity: "Enterprise or Edu: import a Date Range workspace user CSV with --format chatgpt. Corroborate message dates independently, including non-chat use. Check report lag.",
        actions: "Keep or review workspace access loss only. Check retention and project ownership. Codex-only is not a free ChatGPT seat.",
        source: "https://help.openai.com/en/articles/10875114-workspace-analytics-for-chatgpt-enterprise-and-edu",
        signals: &["last_message", "last_active"],
    },
    Application {
        category: AI,
        id: "claude",
        name: "Claude",
        collection: Collection::Mapped,
        activity: "Map dated use across Claude products. For single-tier Enterprise, compare per-user Analytics dates with independently verified use. Spend or weekly totals are not last-use dates.",
        actions: "Check the agreement. On Team, confirm spare Standard capacity before reviewing a Premium downgrade. Current single-tier Enterprise seats have no such downgrade.",
        source: "https://support.claude.com/en/articles/12883420-view-usage-analytics-for-team-and-enterprise-plans",
        signals: &["last_active"],
    },
    Application {
        category: AI,
        id: "gemini",
        name: "Gemini in Google Workspace",
        collection: Collection::Mapped,
        activity: "Import Google Reports API Workspace feature events offline with --format gemini. Check other Gemini use separately. The 28-day adoption summary and legacy Directory column are not last-use evidence.",
        actions: "Review paid AI Expanded Access assignments only. Usage does not prove a higher limit was needed. Never remove the base Workspace license or count included features as savings.",
        source: "https://developers.google.com/workspace/admin/reports/v1/appendix/activity/gemini-in-workspace-apps",
        signals: &["last_gemini_activity", "last_other_ai_use"],
    },
    Application {
        category: AI,
        id: "cursor",
        name: "Cursor",
        collection: Collection::Mapped,
        activity: "Map daily activity or import redacted, paginated Enterprise Admin API data for one team. Verify paid team use independently. Spend, code volume and sign-in are not usage dates.",
        actions: "Review only. Separate paid tiers from free members and unpaid admins. Check pending changes, usage pools and billing dates before considering any downgrade.",
        source: "https://cursor.com/docs/account/teams/admin-api#get-daily-usage-data",
        signals: &["last_daily_activity", "last_paid_work"],
    },
    Application {
        category: HR,
        id: "workday",
        name: "Workday",
        collection: Collection::Capacity,
        activity: "Check a simple employee-count agreement or annual Flex Credits consumed since term start. Verify the order's metric, not administrator logins.",
        actions: "Compare quantities only. Keep employee records and access out of the report. No weighted headcounts, rates or savings.",
        source: "https://blog.workday.com/en-us/usage-based-ai-pricing.html",
        signals: &[],
    },
    Application {
        id: "greenhouse",
        category: HR,
        name: "Greenhouse Recruiting",
        collection: Collection::Mapped,
        activity: "Check all jobs and the full date range. Map successful logins and dated human recruiting work separately. Usage counts and calendar ownership are not last-use dates.",
        actions: "Review only. Protect hiring responsibilities, admins, agencies, service accounts and integration owners. Deactivation blocks access, not necessarily spend.",
        source: "https://support.greenhouse.io/hc/en-us/articles/204635815-Greenhouse-usage-report",
        signals: &["last_login", "last_recruiting_work"],
    },
    Application {
        id: "lever",
        category: HR,
        name: "Lever",
        collection: Collection::Mapped,
        activity: "Separate successful sign-ins from human recruiting work. Audit Events is an add-on. A scheduled interview or panel completion time is not individual feedback.",
        actions: "Review only. Protect administrators, custom roles, integrations, approval chains and hiring responsibilities. Deactivation blocks login but does not prove savings.",
        source: "https://hire.lever.co/developer/documentation#audit-events",
        signals: &["last_login", "last_recruiting_work"],
    },
    Application {
        id: "linkedin-recruiter",
        category: HR,
        name: "LinkedIn Recruiter",
        collection: Collection::Mapped,
        activity: "Separate visits from verified human use of Recruiter Searcher. Usage counts are not last-use dates. Reports can lag by 48 hours and include parked users.",
        actions: "Review only. Parking interrupts access. Reassignment transfers permissions, projects and conversations and cannot be undone.",
        source: "https://www.linkedin.com/help/recruiter/answer/a416468",
        signals: &["last_recruiter_visit", "last_searcher_work"],
    },
    Application {
        id: "onepassword",
        category: SECURITY,
        name: "1Password",
        collection: Collection::Mapped,
        activity: "Business: Adoption Report Last login means sign-in or use by an active team member. Check offline use separately. Never supply vault or item data.",
        actions: "Review members only. Retain guests and protect recovery and emergency access. Do not suspend or remove users. Verify billing populations separately.",
        source: "https://support.1password.com/reports/#create-an-account-adoption-report",
        signals: &["last_sign_in_or_use"],
    },
    Application {
        id: "lastpass",
        category: SECURITY,
        name: "LastPass",
        collection: Collection::Mapped,
        activity: "Map enrolled users, successful LastPass sign-ins and independently verified human use. The 30-day adoption rate is not a last-use date. Never supply vault contents or raw logs.",
        actions: "Review only. Separate consumed invitations and staged users from available capacity. Disabling an account blocks vault access, not just billing.",
        source: "https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2Fuac_dashboard_rate_charts.html",
        signals: &["last_login", "last_vault_use"],
    },
    Application {
        category: SECURITY,
        id: "crowdstrike",
        name: "CrowdStrike",
        collection: Collection::Capacity,
        activity: "Compare the complete device count for one per-device Falcon bundle to purchases, not console logins. Falcon Go purchases are limited to 100 devices.",
        actions: "Compare quantities only. Do not remove protection, infer endpoint health or estimate savings.",
        source: "https://www.crowdstrike.com/en-us/pricing/falcon-go/",
        signals: &[],
    },
    Application {
        category: SECURITY,
        id: "jamf",
        name: "Jamf",
        collection: Collection::Capacity,
        activity: "Check annual Jamf for Mac and Jamf for Mobile business purchases separately. Count devices per platform bundle, not administrator accounts.",
        actions: "Compare quantities only. Never unenroll a device or treat a missing check-in as savings.",
        source: "https://www.jamf.com/pricing/",
        signals: &[],
    },
    Application {
        id: "hubspot",
        category: MARKETING,
        name: "HubSpot",
        collection: Collection::Mapped,
        activity: "Confirm seats-based pricing, not legacy. Map Last active from Users & Teams / Seats and independently verify the last use of features unavailable on View-Only, including email logging.",
        actions: "Manual View-Only review for active non-Super Admins only. Check permissions, email logging, editing, record ownership, automation and upstream assignments. Do not unassign the app. Purchased seats remain billed until renewal.",
        source: "https://knowledge.hubspot.com/account-management/manage-seats",
        signals: &["last_active", "last_paid_feature"],
    },
    Application {
        id: "marketo",
        category: MARKETING,
        name: "Adobe Marketo Engage",
        collection: Collection::Mapped,
        activity: "Map successful sign-ins and verified human work across the instance. Audit Trail omits some products and includes failed logins. Exclude automatic campaigns and API traffic.",
        actions: "Review only. Count API-only users against capacity but protect them. Check live campaigns, scheduled programs, integrations and separate add-ons. User capacity is not contact-based spend.",
        source: "https://helpx.adobe.com/legal/product-descriptions/adobe-marketo-engage---product-description.html",
        signals: &["last_login", "last_marketo_work"],
    },
    Application {
        id: "mailchimp",
        category: MARKETING,
        name: "Mailchimp",
        collection: Collection::Mapped,
        activity: "Marketing: map direct account users and independent work, including report views. The API root last_login is account-wide, not a per-user activity report.",
        actions: "Review only. Free: Owner only. Essentials: 3 seats, Owner and Admin. Standard: 5, adds Author and Viewer. Premium: unlimited, adds Manager. Exclude connected agencies. Removing access does not establish savings.",
        source: "https://mailchimp.com/help/about-mailchimp-pricing-plans/",
        signals: &["last_account_work"],
    },
    Application {
        id: "semrush",
        category: MARKETING,
        name: "Semrush",
        collection: Collection::Mapped,
        activity: "Semrush One: compare Activity Log sign-ins with verified human queries, exports and project work. Exclude API calls, automated reports and changes to usage limits.",
        actions: "Review only. The owner is included. Count additional user slots separately from toolkit access. Check project ownership, sharing and scheduled reports. No pricing or changes.",
        source: "https://www.semrush.com/knowledge-base/en/articles/18183624-how-to-secure-transparency-in-a-team-account",
        signals: &["last_login", "last_semrush_work"],
    },
    Application {
        id: "docusign",
        category: OPERATIONS,
        name: "Docusign eSignature",
        collection: Collection::Mapped,
        activity: "Compare Last Envelope Sent from the User Activity Report with independent account work. Verify account, sender IDs, all senders and UTC range. Completion by a recipient is not sender activity.",
        actions: "Review only. DS Viewer still uses a seat. Closing access does not reduce billed seats. Check pending envelopes, templates, scheduled reports, integrations and envelope allowances before renewal.",
        source: "https://support.docusign.com/s/articles/FAQ-Seats-and-Users-eSignature?language=en_US",
        signals: &["last_envelope_sent", "last_other_work"],
    },
    Application {
        id: "smartsheet",
        category: OPERATIONS,
        name: "Smartsheet",
        collection: Collection::Mapped,
        activity: "Current seat model only. The Seat type report separates general activity (including views) from paid activity. It can lag by a day and omit people who never signed in.",
        actions: "Review paid Members only. Supply the current assigned_members total, excluding Provisional Members. Check asset ownership, automation and directory groups.",
        source: "https://help.smartsheet.com/articles/2483201/User-type-report",
        signals: SMARTSHEET_SIGNALS,
    },
    Application {
        category: OPERATIONS,
        id: "airtable",
        name: "Airtable",
        collection: Collection::Mapped,
        activity: "Compare scoped content activity with independent paid work. Opening a base or interface can count as activity; sign-in alone does not.",
        actions: "Review only. Check all workspace, base, interface and group permissions, automations and ownership. Separate Portal Editors. No pricing or changes.",
        source: "https://support.airtable.com/articles/1636857517-how-airtable-collaborators-impact-billing",
        signals: &["last_content_activity", "last_paid_work"],
    },
    Application {
        category: OPERATIONS,
        id: "calendly",
        name: "Calendly",
        collection: Collection::Mapped,
        activity: "Map the last invitee booking and independent scheduling work. A booking is not attendance. The 30-day event total includes cancellations.",
        actions: "Review active paid seats only. Count owners and admins. Check pending invitations, shared event types and routing. Removing a user does not cancel a seat.",
        source: "https://calendly.com/help/user-management",
        signals: &["last_invitee_booking", "last_scheduling_work"],
    },
    Application {
        id: "custom",
        category: "Custom",
        name: "Custom application",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Choose one or more activity columns supported by your export.",
        actions: "Manual review only. Configure entitlement rules before proposing changes.",
        source: "docs/applications.md",
        signals: &["last_active"],
    },
];

/// Match only explicit catalog keys; unknown apps must not inherit Figma behavior.
pub fn find(id: &str) -> Option<&'static Application> {
    CATALOG.iter().find(|a| a.id == id)
}

fn relative(path: &Path) -> &Path {
    path.strip_prefix(".").unwrap_or(path)
}

pub(crate) fn valid_key(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(value, "con" | "prn" | "aux" | "nul")
        && !(value.len() == 4
            && (value.starts_with("com") || value.starts_with("lpt"))
            && value.as_bytes()[3].is_ascii_digit())
}

/// A separately inventoried add-on that requires a base entitlement in this subscription.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dependent {
    /// Catalog key of the add-on application.
    pub application: String,
    /// Workspace containing the add-on assignments.
    pub workspace: String,
    /// Only entitlement permitted in the linked inventory.
    pub license: String,
    /// Entitlement to protect while the add-on is assigned.
    pub base: String,
}

impl Dependent {
    fn validate_base(
        &self,
        scope: collector::Scope<'_>,
        policy: &evidence::Policy,
    ) -> Result<(), &'static str> {
        if scope.account.is_none()
            || !valid_key(&self.workspace)
            || !valid_key(&self.license)
            || self.application == scope.application
            || self.application == "figma"
            || find(&self.application).is_none()
            || !policy.licenses.get(&self.base).is_some_and(|r| {
                r.requires.is_none() && r.inactive != evidence::Action::RemoveAddon
            })
        {
            return Err(
                "required_by needs a bound account, distinct mapped application, profile, workspace, add-on and independent base rule",
            );
        }
        Ok(())
    }

    fn validate_addon(
        &self,
        base: collector::Scope<'_>,
        addon: collector::Scope<'_>,
        policy: &evidence::Policy,
        chained: bool,
    ) -> Result<(), &'static str> {
        if addon.application != self.application
            || addon.workspace != self.workspace
            || base.account.is_none()
            || base.account != addon.account
            || chained
        {
            return Err(
                "expected the linked add-on workspace, same account, saved inventory and no chained links",
            );
        }
        if !policy.licenses.get(&self.license).is_some_and(|r| {
            r.requires.is_none()
                && matches!(
                    r.inactive,
                    evidence::Action::Keep
                        | evidence::Action::Review
                        | evidence::Action::RemoveAddon
                )
        }) {
            return Err("linked add-on needs a keep, review or remove_addon rule without requires");
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub version: u8,
    pub application: String,
    pub workspace: String,
    pub account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salesforce_domain: Option<usage::SalesforceDomain>,
    pub config: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figma_directory: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figma_activity: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub as_of: Option<String>,
    pub inbox: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_day: Option<crate::people::ScheduledDay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_roster_sha256: Option<String>,
    pub grants: Option<grants::Source>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grant_inbox: Option<PathBuf>,
    #[serde(
        default,
        deserialize_with = "grants::DirectoryCheck::from_table",
        skip_serializing_if = "Option::is_none"
    )]
    pub direct_check: Option<grants::DirectoryCheck>,
    #[serde(
        default,
        deserialize_with = "grants::DirectoryCheck::from_table",
        skip_serializing_if = "Option::is_none"
    )]
    pub group_check: Option<grants::DirectoryCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_checks: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub required_by: BTreeMap<String, Dependent>,
    pub policy: Option<evidence::Policy>,
    pub contract: Option<contracts::Contract>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreement: Option<String>,
    pub renewal: Option<contracts::Renewal>,
}

impl Profile {
    pub(crate) fn inventory_source(&self) -> Option<&'static str> {
        self.inbox
            .as_ref()
            .map(|_| "inbox")
            .or(self.csv.as_ref().map(|_| "csv"))
    }

    pub(crate) fn check_figma_activity(&self, config: &crate::Config) -> Result<(), &'static str> {
        if self.figma_activity.is_some() && config.activity_org_id.is_none() {
            return Err(
                "saved Figma activity requires activity_org_id and figma_plan = \"enterprise\"",
            );
        }
        Ok(())
    }

    pub(crate) fn scheduled_window(
        &self,
        expected: Option<jiff::civil::Date>,
    ) -> crate::people::InventoryWindow {
        crate::people::InventoryWindow::Fresh {
            expected,
            day: self.scheduled_day,
        }
    }

    pub(crate) fn parse(key: &str, text: &str) -> Result<Self, String> {
        let profile: Self = toml::from_str(text)
            .map_err(|_| format!("invalid profile {key}: check TOML, keys and types"))?;
        profile
            .validate()
            .map_err(|error| format!("invalid profile {key}: {error}"))?;
        Ok(profile)
    }

    pub(crate) fn dependent_policy<'a>(
        &self,
        link: &Dependent,
        addon: &'a Profile,
    ) -> Result<&'a evidence::Policy, &'static str> {
        if addon.inventory_source().is_none() {
            return Err("expected a saved add-on inventory");
        }
        self.dependent_settings(link, addon)
    }

    fn dependent_settings<'a>(
        &self,
        link: &Dependent,
        addon: &'a Profile,
    ) -> Result<&'a evidence::Policy, &'static str> {
        let policy = addon.policy.as_ref().ok_or("expected a mapped add-on")?;
        link.validate_addon(
            self.scope(),
            addon.scope(),
            policy,
            !addon.required_by.is_empty(),
        )?;
        Ok(policy)
    }

    pub(crate) fn scope(&self) -> collector::Scope<'_> {
        collector::Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: self.account.as_deref(),
        }
    }

    pub fn validate(&self) -> Result<&'static Application, &'static str> {
        let app =
            find(&self.application).ok_or("unknown application; see `seatwise app catalog`")?;
        if self.version != 1 || !valid_key(&self.workspace) {
            return Err("expected profile version 1 and a lowercase workspace key");
        }
        self.scope().validate()?;
        if self.salesforce_domain.is_some()
            && (app.id != "salesforce"
                || !self
                    .account
                    .as_deref()
                    .is_some_and(reports::salesforce::organization_id))
        {
            return Err(
                "salesforce_domain requires a Salesforce profile with an 18-character organization ID",
            );
        }
        if self.figma_activity.is_some() && self.figma_directory.is_none() {
            return Err("figma_activity requires a saved figma_directory");
        }
        if let Some(pin) = &self.scheduled_roster_sha256 {
            if !crate::valid_pin(pin) {
                return Err("scheduled_roster_sha256 requires a lowercase SHA-256 roster pin");
            }
            if app.id == "figma" {
                if self.figma_directory.is_none() {
                    return Err("scheduled_roster_sha256 requires a saved Figma directory");
                }
            } else if self.account.is_none() {
                return Err("scheduled_roster_sha256 requires a bound vendor account");
            }
        }
        if let Some(directory) = &self.figma_directory {
            if app.id != "figma" || directory.as_os_str().is_empty() {
                return Err("figma_directory requires a directory CSV path on a Figma profile");
            }
            if self
                .figma_activity
                .as_ref()
                .is_some_and(|path| path.as_os_str().is_empty() || path == directory)
            {
                return Err("use a separate file for figma_activity");
            }
        }
        if self.csv.is_some() != self.as_of.is_some()
            || (self.inbox.is_some() && self.csv.is_some())
        {
            return Err("choose a CSV with its UTC export date, or an inbox, not both");
        }
        if self
            .as_of
            .as_ref()
            .is_some_and(|date| crate::people::parse_export_date(date).is_err())
        {
            return Err("invalid profile export date; use YYYY-MM-DD");
        }
        if self.usage.is_some() != self.contract.as_ref().is_some_and(|c| !c.meters.is_empty()) {
            return Err("configure both a usage CSV and contract meters, or neither");
        }
        if self.access_checks.is_some() && self.grants.is_none() {
            return Err("access checks require independent assignment evidence");
        }
        if let Some(dir) = &self.grant_inbox {
            if dir.file_name().is_none()
                || dir
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
                || self.inbox.as_deref().map(relative) == Some(relative(dir))
            {
                return Err("use a dedicated grant_inbox separate from the inventory inbox");
            }
            self.grants
                .as_ref()
                .ok_or("grant_inbox requires assignment evidence")?
                .check_names(self.access_checks.as_deref())?;
        }
        match (&self.direct_check, &self.group_check) {
            (Some(_), Some(_)) => {
                return Err("choose either direct_check or group_check, not both");
            }
            (Some(_), None) | (None, Some(_)) if !grants::DirectoryCheck::eligible(self) => {
                return Err(
                    "direct_check or group_check requires an eligible account, license rules, directory exports and an Okta or Entra owner",
                );
            }
            (Some(check), None) | (None, Some(check)) => {
                check.validate()?;
                if check.report_inbox.is_some() && check.report_inbox == self.inbox {
                    return Err("use separate inboxes for inventory and provider reports");
                }
                if self.grant_inbox.as_ref().is_some_and(|dir| {
                    let root = relative(dir);
                    check.report_inbox.as_deref().map(relative) == Some(root)
                        || check
                            .report
                            .iter()
                            .chain([&check.map])
                            .any(|path| relative(path).starts_with(root))
                }) {
                    return Err(
                        "keep the reviewed map and provider reports separate from grant_inbox",
                    );
                }
            }
            (None, None) => {}
        }
        if self.account.is_none() && self.grants.as_ref().is_some_and(grants::Source::bound) {
            return Err("bound-flat grants require a vendor account ID on the profile");
        }
        if self
            .agreement
            .as_ref()
            .is_some_and(|id| !valid_key(id) || self.contract.is_none() || self.renewal.is_some())
        {
            return Err(
                "a shared agreement needs a lowercase key, mapped pricing and renewal terms only on the agreement",
            );
        }
        match (app.id, &self.config, &self.policy) {
            ("figma", Some(_), None)
                if self.contract.is_none()
                    && self.grants.is_none()
                    && self.required_by.is_empty() => {}
            ("figma", _, _) => return Err("a Figma profile requires only a Figma policy file"),
            (_, None, Some(policy)) => {
                self.scope().validate_policy(policy)?;
                for (key, link) in &self.required_by {
                    if !valid_key(key) {
                        return Err("required_by needs a valid profile key");
                    }
                    link.validate_base(self.scope(), policy)?;
                }
                if let Some(contract) = &self.contract {
                    app.validate_pricing(&policy.plan, contract)?;
                    if self.agreement.is_some() {
                        contracts::agreement::Agreement::check_pricing(contract)?;
                    }
                }
            }
            _ => return Err("mapped applications require [policy], not a Figma config"),
        }
        if let Some(renewal) = &self.renewal {
            renewal.deadline()?;
        }
        Ok(app)
    }
}
