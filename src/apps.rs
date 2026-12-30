//! Application capabilities are distinct from upstream identity providers.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub(crate) mod contracts;
pub mod evidence;
pub(crate) mod usage;

/// Supported application evidence paths, not vendor write permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Collection {
    /// Native Figma CSV parser and optional supplemental activity.
    People,
    /// Operator-normalized data only.
    Mapped,
    /// Mapped inventory plus optional Google Directory data.
    Directory,
    /// Mapped inventory plus optional Slack access logs.
    AccessLogs,
    /// Mapped inventory plus optional organization Copilot seat activity.
    CopilotSeats,
}

/// Increment when the bundled capability assessment changes.
pub const CATALOG_VERSION: u32 = 1;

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

impl Application {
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
                self.source,
            ),
            "slack" => (
                match plan {
                    "business-plus" | "enterprise" => Documented,
                    "free" | "pro" => Unsupported,
                    _ => Unknown,
                },
                "User and group SCIM requires Business+ or Enterprise, independently of access logs.",
                "https://docs.slack.dev/admins/scim-api/",
            ),
            "zoom" => (
                match plan {
                    "business" | "education" | "enterprise" => Conditional,
                    _ => Unknown,
                },
                "Okta SCIM plan assignment requires an approved vanity URL and configured licensed app assignments.",
                "https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0058988",
            ),
            "gong" => (
                Conditional,
                "Okta SCIM documented; confirm tenant entitlement and seat assignment rules.",
                "https://help.gong.io/docs/okta-provisioning-setup",
            ),
            "outreach" => (
                Conditional,
                "SCIM licensing and locking documented. Confirm access and CRM ownership; locking prevents sign-in.",
                "https://support.outreach.io/support/solutions/articles/159000426344-outreach-scim-protocol",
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
                self.source,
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
        name: "Figma",
        collection: Collection::People,
        activity: "People CSV (Organization/Enterprise); product edits and Dev Mode. Enterprise Activity Logs supplement, never replace, the CSV.",
        actions: "Seat changes only. Commercial Enterprise: experimental Figma Direct, Okta or Entra, with approval. Never deactivate.",
        source: "https://developers.figma.com/docs/rest-api/scim-endpoints/",
        signals: &[],
    },
    Application {
        id: "gong",
        name: "Gong",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Insights export or Stats API (api:stats:user-actions). Derive last use from dated actions, not period totals.",
        actions: "Manual only. Check the report validity date and recording ownership.",
        source: "https://help.gong.io/apidocs/stats",
        signals: &["last_gong_activity"],
    },
    Application {
        id: "outreach",
        name: "Outreach",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Admin user export and activity view. A 30-day email count alone cannot establish 90 days of inactivity.",
        actions: "Manual only. Review sequences and mailbox ownership before locking a seat.",
        source: "https://support.outreach.io/support/solutions/articles/159000425762-user-details-activities",
        signals: &["last_outreach_activity"],
    },
    Application {
        id: "zoominfo",
        name: "ZoomInfo",
        collection: Collection::Mapped,
        activity: "Mapped CSV only. Native activity, credit semantics and plan access unverified. Confirm coverage with your administrator.",
        actions: "Manual only. No assumption that unused credits release a seat.",
        source: "docs/applications.md",
        signals: &["last_active"],
    },
    Application {
        id: "slack",
        name: "Slack",
        collection: Collection::AccessLogs,
        activity: "Mapped CSV or opt-in access logs (pro or business-plus, admin user token). Includes API traffic; corroborate with independent usage.",
        actions: "Manual only. Check billing rules and shared workspace access.",
        source: "https://docs.slack.dev/reference/methods/team.accessLogs/",
        signals: &["last_access", "last_active"],
    },
    Application {
        id: "zoom",
        name: "Zoom",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Combine Active Host reports (Usage reports permission; one month per report) with a complete license inventory.",
        actions: "Manual only. Check paid features, recordings and scheduled meetings before a Basic downgrade.",
        source: "https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0059073",
        signals: &["last_hosted"],
    },
    Application {
        id: "google-workspace",
        name: "Google Workspace",
        collection: Collection::Directory,
        activity: "Mapped CSV or opt-in Directory API last login (admin.directory.user.readonly). Login is not app-specific use.",
        actions: "Manual only. Check automatic license assignment and data retention.",
        source: "https://developers.google.com/workspace/admin/directory/reference/rest/v1/users",
        signals: &["last_login", "last_active"],
    },
    Application {
        id: "microsoft-365",
        name: "Microsoft 365",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Graph active user detail (Reports.Read.All): use last activity for each licensed service. Check refresh date and anonymization.",
        actions: "Manual only. Review bundled services, group licensing and retention before unassigning.",
        source: "https://learn.microsoft.com/graph/api/reportroot-getoffice365activeuserdetail?view=graph-rest-1.0",
        signals: &[
            "last_exchange",
            "last_teams",
            "last_sharepoint",
            "last_onedrive",
        ],
    },
    Application {
        id: "microsoft-365-copilot",
        name: "Microsoft 365 Copilot",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Copilot usage user detail: check report period, refresh and add-on coverage. Not GitHub Copilot.",
        actions: "Manual only. Review the add-on, not the underlying suite license.",
        source: "https://learn.microsoft.com/microsoft-365/copilot/extensibility/api/admin-settings/reports/copilotreportroot-getmicrosoft365copilotusageuserdetail",
        signals: &["last_copilot_activity"],
    },
    Application {
        id: "salesforce",
        name: "Salesforce",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Login History includes API logins and failed attempts. Normalize successful logins and corroborate with actual use.",
        actions: "Manual only. Freezing does not free a license. Review record ownership, integrations and reassignment before deactivation.",
        source: "https://help.salesforce.com/s/articleView?id=sf.users_login_history.htm&language=en_US&type=5",
        signals: &["last_login", "last_active"],
    },
    Application {
        id: "github",
        name: "GitHub Enterprise Cloud",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Use dated enterprise activity; a dormant flag alone cannot establish a longer window.",
        actions: "Manual only. Check outside collaborators, automation, repository ownership and managed accounts.",
        source: "https://docs.github.com/admin/managing-accounts-and-repositories/managing-users-in-your-enterprise/managing-dormant-users",
        signals: &["last_enterprise_activity"],
    },
    Application {
        id: "github-copilot",
        name: "GitHub Copilot",
        collection: Collection::CopilotSeats,
        activity: "Mapped CSV or opt-in organization seats API (business or enterprise, owner). IDE telemetry gaps require independent evidence.",
        actions: "Manual only. Review the add-on and assignment source, never remove organization membership.",
        source: "https://docs.github.com/en/rest/copilot/copilot-user-management",
        signals: &["last_copilot_activity", "last_active"],
    },
    Application {
        id: "jira",
        name: "Atlassian Jira",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Cloud administration export: last active in Jira, not the organization rollup.",
        actions: "Manual only. Check project ownership and other products assigned through shared groups.",
        source: "https://support.atlassian.com/user-management/docs/what-is-the-last-seen-timestamp-in-atlassian-administration/",
        signals: &["last_jira"],
    },
    Application {
        id: "confluence",
        name: "Atlassian Confluence",
        collection: Collection::Mapped,
        activity: "Mapped CSV. Cloud administration export: last active in Confluence, not Jira activity.",
        actions: "Manual only. Check space ownership, guest access and shared groups.",
        source: "https://support.atlassian.com/user-management/docs/what-is-the-last-seen-timestamp-in-atlassian-administration/",
        signals: &["last_confluence"],
    },
    Application {
        id: "custom",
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

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub version: u8,
    pub application: String,
    pub workspace: String,
    pub account: Option<String>,
    pub config: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub as_of: Option<String>,
    pub inbox: Option<PathBuf>,
    pub policy: Option<evidence::Policy>,
    pub contract: Option<contracts::Contract>,
    pub renewal: Option<contracts::Renewal>,
}

impl Profile {
    pub fn validate(&self) -> Result<&'static Application, &'static str> {
        let app =
            find(&self.application).ok_or("unknown application; see `seatwise app catalog`")?;
        if self.version != 1 || !valid_key(&self.workspace) {
            return Err("expected profile version 1 and a lowercase workspace key");
        }
        if self.account.as_ref().is_some_and(|id| {
            id.is_empty()
                || id.len() > 100
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return Err("invalid vendor account identifier");
        }
        if self.csv.is_some() != self.as_of.is_some()
            || (self.inbox.is_some() && self.csv.is_some())
        {
            return Err("choose a CSV with its UTC export date, or an inbox, not both");
        }
        if self.as_of.as_ref().is_some_and(|date| {
            date.parse::<jiff::civil::Date>()
                .map_or(true, |d| d.to_string() != *date)
        }) {
            return Err("invalid profile export date; use YYYY-MM-DD");
        }
        match (app.id, &self.config, &self.policy) {
            ("figma", Some(_), None) if self.contract.is_none() => {}
            ("figma", _, _) => return Err("a Figma profile requires only a Figma policy file"),
            (_, None, Some(policy)) => {
                policy.validate()?;
                if let Some(contract) = &self.contract {
                    contract.validate()?;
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
