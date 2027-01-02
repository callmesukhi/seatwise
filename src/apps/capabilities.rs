//! Offline support for a declared edition. Never infer a tenant permission from a plan.

use serde::Serialize;

use super::evidence::{Action, Policy, Rule};
use super::membership::Membership;
use super::{Application, Collection, NativeReport, Provisioning};
use crate::config::BillingModel;

/// What this build can do, independently of the vendor's provisioning offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// Implemented local operation.
    Supported,
    /// Experimental or requires permissions, configuration or confirmation.
    Conditional,
    /// Administrator-operated workflow only.
    Manual,
    /// This build does not offer this operation for the edition.
    Unsupported,
    /// Not enough information to determine eligibility.
    Unknown,
}

/// A choice in the mapped policy editor, never a vendor permission.
#[derive(Debug, Serialize)]
pub struct ManualOption {
    /// Value of the rule's `inactive` field.
    pub action: Action,
    /// Exact normalized source key, or any operator-defined key if absent.
    pub license: Option<&'static str>,
    /// Required destination, if fixed. Every downgrade still needs a keep rule.
    pub target: Option<&'static str>,
    /// Whether the action requires evidence and acknowledgement of access loss.
    pub access_loss: bool,
}

impl ManualOption {
    const fn new(action: Action) -> Self {
        Self {
            action,
            license: None,
            target: None,
            access_loss: action.access_risk(),
        }
    }
}

/// Local rule vocabulary for one plan, before evidence and ownership checks.
#[derive(Debug, Serialize)]
pub struct ManualPolicy {
    /// True for the generic vocabulary without product-specific constraints.
    pub operator_defined: bool,
    /// Choices accepted by the policy parser, subject to source and target keys.
    pub options: &'static [ManualOption],
}

impl ManualPolicy {
    /// Filter by the normalized entitlement key, not the vendor's display label.
    pub fn for_license(&self, key: &str) -> impl Iterator<Item = &'static ManualOption> {
        self.options
            .iter()
            .filter(move |o| o.license.is_none_or(|s| s == key))
    }

    /// Product-specific downgrade routes with both entitlement keys fixed.
    pub fn named_downgrades(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.options
            .iter()
            .filter(|o| !self.operator_defined && o.action == Action::Downgrade)
            .filter_map(|o| o.license.zip(o.target))
    }
}

/// Normalized dates for a native import, before account and policy checks.
/// Use [`super::collector::Scope::sources`] for the full configured roster.
#[derive(Debug, Serialize)]
pub struct NativeActivity {
    /// Columns filled by the base report. Empty for inventory or eligibility checks.
    pub supplied: &'static [&'static str],
    /// Independent dates for the base import, excluding custom tier-specific rules.
    pub roster_activity: &'static [&'static str],
    /// Optional additional evidence, not supplied by the base report.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub supplemental: &'static [&'static str],
}

/// Machine-readable capabilities, scoped to Seatwise rather than vendor promises.
#[derive(Debug, Serialize)]
pub struct Capabilities {
    /// Native roster import or administrator-mapped inventory.
    pub inventory: Support,
    /// Optional inventory-only reader command, independent of activity collection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory_reader: Option<&'static str>,
    /// Offline import of a separate, vendor-format usage report.
    pub activity_import: Support,
    /// Native report format accepted by `app import --format`. Inventory-only
    /// reports do not supply activity dates.
    pub native_format: Option<NativeReport>,
    /// Date coverage when a native report format is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_activity: Option<NativeActivity>,
    /// Alternate native inventory check without the activity add-on. All dates
    /// come from the independent roster, including the primary report's dates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory_alternative: Option<NativeReport>,
    /// Standalone `app` subcommand for pooled usage, not named assignments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_report: Option<&'static str>,
    /// Standalone `app capacity` requirements, only for recognized non-seat meters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<super::capacity::Meter>,
    /// Vendor SKU required on every assignment in the native import, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_sku: Option<&'static str>,
    /// Legacy template default, not a list of eligible sources. See
    /// [`super::collector::formats`] and [`super::collector::Scope::sources`].
    pub collector_format: Option<&'static str>,
    /// Optional network activity collection.
    pub activity_api: Support,
    /// The single date supplied by a conditional `app fetch` reader.
    /// Figma supplemental logs use the separate People workflow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_signal: Option<&'static str>,
    /// Required read permissions, when known.
    pub read_access: Option<&'static str>,
    /// Edition keys relevant to the current assessment, not all vendor plans.
    pub plan_keys: &'static [&'static str],
    /// Supported local contract calculations, not a vendor's price list.
    /// Empty if pricing is disabled for the declared plan.
    pub pricing_models: &'static [BillingModel],
    /// Exact required activity headers when the plan forbids other signals.
    /// Absence does not waive source-specific evidence requirements.
    pub fixed_signals: Option<&'static [&'static str]>,
    /// Local recommendation evaluation.
    pub audit: Support,
    /// Optional rule set in the normalized entitlement vocabulary.
    pub preset: Option<&'static str>,
    /// Plan-specific mapped rules. Absent for Figma and aggregate-only meters.
    pub manual_policy: Option<ManualPolicy>,
    /// Assignment modification. Manual means worklist only.
    pub changes: Support,
}

/// One offline comparison row. Vendor provisioning is not a Seatwise permission.
#[derive(Debug, Serialize)]
pub struct PlanAssessment {
    /// A known plan key or `unknown` for an undeclared edition.
    pub plan: &'static str,
    /// Operations and inputs offered by this build.
    pub capabilities: Capabilities,
    /// Vendor guidance scoped to the operation described in the note.
    pub provisioning: Provisioning,
}

/// Discover implemented paths before configuring a subscription. None of these
/// checks establish tenant permissions or authorize a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "cli", derive(clap::ValueEnum))]
#[serde(rename_all = "kebab-case")]
pub enum PlanFeature {
    /// Optional activity reader via app fetch, not supplemental logs.
    Reader,
    /// Separate license inventory reader, not activity.
    InventoryReader,
    /// Native report or Figma People CSV, including inventory-only imports.
    Report,
    /// A base report that supplies activity dates without a supplement.
    ActivityReport,
    /// Named downgrade destination or Figma seat review, not custom rules.
    Downgrade,
    /// Aggregate contract quantities instead of named assignments.
    Capacity,
}

impl Application {
    pub(crate) fn manual_policy(&self, plan: &str) -> Option<ManualPolicy> {
        const KEEP: ManualOption = ManualOption::new(Action::Keep);
        const REVIEW: ManualOption = ManualOption::new(Action::Review);
        const DOWNGRADE: ManualOption = ManualOption::new(Action::Downgrade);
        const CORE_TO_VIEW: ManualOption = ManualOption {
            license: Some("core"),
            target: Some("view-only"),
            ..DOWNGRADE
        };
        const UNASSIGN: ManualOption = ManualOption::new(Action::Unassign);
        const ADDON: ManualOption = ManualOption::new(Action::RemoveAddon);
        const ACCESS: ManualOption = ManualOption::new(Action::RemoveAccess);
        const GENERIC: &[ManualOption] = &[
            KEEP,
            REVIEW,
            DOWNGRADE,
            UNASSIGN,
            ADDON,
            ACCESS,
            ManualOption::new(Action::Suspend),
            ManualOption::new(Action::Deactivate),
        ];
        let options: &[ManualOption] = match (self.id, plan) {
            _ if self.collection == Collection::Capacity => return None,
            ("figma", _) => return None,
            _ if Membership::for_plan(self.id, plan).is_some() => &[
                ManualOption {
                    license: Some("seat"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("seat"),
                    ..REVIEW
                },
            ],
            (
                "linear"
                | "calendly"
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
                | "linkedin-sales-navigator",
                _,
            ) => &[KEEP],
            ("dropbox", plan) if super::DROPBOX_TEAMS.contains(&plan) => &[
                ManualOption {
                    license: Some("team"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("team"),
                    ..REVIEW
                },
            ],
            ("dropbox", _) => &[KEEP],
            ("gemini", plan) if super::GEMINI_EXPANDED.contains(&plan) => &[
                ManualOption {
                    license: Some("expanded"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("expanded"),
                    ..REVIEW
                },
            ],
            ("gemini", _) => &[KEEP],
            ("webex", "suite") => &[
                KEEP,
                ManualOption {
                    license: Some("suite"),
                    ..REVIEW
                },
            ],
            ("webex", _) => &[KEEP],
            ("smartsheet", plan) if super::SMARTSHEET_PLANS.contains(&plan) => &[
                ManualOption {
                    license: Some("member"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("member"),
                    ..REVIEW
                },
            ],
            ("smartsheet", _) => &[KEEP],
            ("onepassword", "business") => &[
                ManualOption {
                    license: Some("member"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("guest"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("member"),
                    ..REVIEW
                },
            ],
            ("onepassword", _) => &[KEEP],
            ("docker", plan) if super::DOCKER_PLANS.contains(&plan) => &[
                ManualOption {
                    license: Some("desktop"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("desktop"),
                    ..REVIEW
                },
            ],
            ("docker", _) => &[KEEP],
            ("freshdesk", plan) if super::FRESHDESK_PLANS.contains(&plan) => &[
                ManualOption {
                    license: Some("full-time"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("full-time"),
                    ..REVIEW
                },
            ],
            ("freshdesk", _) => &[KEEP],
            ("zendesk", plan) if super::ZENDESK_PLANS.contains(&plan) => &[
                ManualOption {
                    license: Some("agent"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("agent"),
                    ..REVIEW
                },
            ],
            ("zendesk", _) => &[KEEP],
            ("hubspot", "starter-seats") => &[KEEP, CORE_TO_VIEW],
            ("hubspot", "professional-seats" | "enterprise-seats") => &[
                KEEP,
                CORE_TO_VIEW,
                ManualOption {
                    license: Some("sales"),
                    ..CORE_TO_VIEW
                },
                ManualOption {
                    license: Some("service"),
                    ..CORE_TO_VIEW
                },
                ManualOption {
                    license: Some("revenue"),
                    ..CORE_TO_VIEW
                },
            ],
            ("hubspot", _) => &[KEEP],
            ("mural", super::mural::TIERED) => &[
                ManualOption {
                    license: Some("limited"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("full"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("full"),
                    target: Some("limited"),
                    ..DOWNGRADE
                },
            ],
            ("mural", _) => &[KEEP],
            ("zoom", plan) if super::zoom_workplace(self.id, plan) => &[
                ManualOption {
                    license: Some("basic"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("licensed"),
                    ..KEEP
                },
                ManualOption {
                    license: Some("licensed"),
                    target: Some("basic"),
                    ..DOWNGRADE
                },
            ],
            ("zoominfo", _) => &[KEEP, REVIEW],
            ("box", _) => &[
                KEEP,
                ManualOption {
                    license: Some("managed"),
                    ..REVIEW
                },
            ],
            ("github-copilot" | "microsoft-365-copilot", _) => &[KEEP, ADDON],
            ("gitlab", _) => &[KEEP, DOWNGRADE, UNASSIGN, ADDON, ACCESS],
            ("miro", "enterprise-flp") => &[
                KEEP,
                ManualOption {
                    license: Some("full"),
                    target: Some("free-restricted"),
                    ..DOWNGRADE
                },
                ManualOption {
                    license: Some("collaborate"),
                    target: Some("free-restricted"),
                    ..DOWNGRADE
                },
            ],
            ("miro", _) => &[KEEP],
            ("jira" | "confluence", "standard" | "premium" | "enterprise") => &[
                KEEP,
                ManualOption {
                    license: Some("user"),
                    ..ACCESS
                },
            ],
            ("notion", "plus" | "business" | "enterprise") => &[
                KEEP,
                ManualOption {
                    license: Some("member"),
                    ..ACCESS
                },
            ],
            ("chatgpt-enterprise", "enterprise" | "edu") => &[
                KEEP,
                ManualOption {
                    license: Some("chatgpt"),
                    ..ACCESS
                },
            ],
            ("claude", "team") => &[
                KEEP,
                ManualOption {
                    license: Some("premium"),
                    target: Some("standard"),
                    ..DOWNGRADE
                },
                ACCESS,
            ],
            ("claude", "enterprise") => &[KEEP, ACCESS],
            ("jira" | "confluence" | "notion" | "chatgpt-enterprise" | "claude", _) => &[KEEP],
            _ => {
                return Some(ManualPolicy {
                    operator_defined: true,
                    options: GENERIC,
                });
            }
        };
        Some(ManualPolicy {
            operator_defined: false,
            options,
        })
    }

    #[cfg(feature = "cli")]
    pub(crate) fn has_reader(&self) -> bool {
        self.plans().any(|p| p.capabilities.api_signal.is_some())
    }

    #[cfg(feature = "cli")]
    pub(crate) fn requires_reader(&self, policy: &Policy) -> bool {
        // Earlier mapped profiles could bind a CSV to an account without a reader.
        match self.collection {
            // Foundation always binds the company and both dates, even for offline audits.
            Collection::GongDaily => policy.plan != "foundation" && policy.signals.len() > 1,
            Collection::AccessLogs if policy.plan == "enterprise-plus" => false,
            Collection::OutreachUsers | Collection::Mapped => false,
            Collection::MiroMembers => policy.signals.iter().any(|s| s == "last_miro_activity"),
            Collection::ZoomHosts => policy
                .signals
                .iter()
                .any(|s| s == super::usage::zoom::HOSTS.signal),
            _ => self.has_reader(),
        }
    }

    /// Zoom's host-report preset uses positive intervals instead of dated meetings.
    /// Set verified coverage and use [`super::collector::Scope::evaluate`] with a numeric
    /// account number. The generic unscoped evaluator is for exact dates only.
    pub fn host_period_policy(&self, plan: &str) -> Result<Policy, &'static str> {
        if self.collection != Collection::ZoomHosts
            || self.capabilities(plan).activity_api != Support::Conditional
        {
            return Err("host periods require a Zoom Pro, Business or Enterprise profile");
        }
        let mut p = self.recommended_policy_for(plan)?;
        p.signals = vec![
            "last_active".into(),
            super::usage::zoom::HOSTS.signal.into(),
        ];
        Ok(p)
    }

    /// Compare every listed edition, followed by the no-plan fallback. Products
    /// without researched edition keys expose only the fallback.
    pub fn plans(&self) -> impl Iterator<Item = PlanAssessment> {
        self.plan_keys()
            .iter()
            .copied()
            .chain(["unknown"])
            .map(|plan| self.assess(plan))
    }

    /// Listed editions satisfying every requirement on the same plan. Include
    /// the `unknown` fallback only for products with no listed editions.
    pub fn matching_plans(&self, features: &[PlanFeature]) -> impl Iterator<Item = PlanAssessment> {
        self.plans().filter(move |row| {
            let c = &row.capabilities;
            if row.plan == "unknown" && !c.plan_keys.is_empty() {
                return false;
            }
            let people = self.collection == Collection::People && c.inventory == Support::Supported;
            features.iter().all(|feature| match feature {
                PlanFeature::Reader => c.api_signal.is_some(),
                PlanFeature::InventoryReader => c.inventory_reader.is_some(),
                PlanFeature::Report => people || c.native_format.is_some(),
                PlanFeature::ActivityReport => {
                    people
                        || c.native_activity
                            .as_ref()
                            .is_some_and(|a| !a.supplied.is_empty())
                }
                PlanFeature::Downgrade => {
                    people
                        || c.manual_policy
                            .as_ref()
                            .is_some_and(|policy| policy.named_downgrades().next().is_some())
                }
                PlanFeature::Capacity => c.capacity.is_some(),
            })
        })
    }

    /// Inspect one exact listed edition or the explicit `unknown` fallback.
    /// Unlike [`Self::capabilities`], this rejects unlisted keys.
    pub fn plan(&self, key: &str) -> Option<PlanAssessment> {
        let plan = if key == "unknown" {
            "unknown"
        } else {
            *self.plan_keys().iter().find(|&&plan| plan == key)?
        };
        Some(self.assess(plan))
    }

    fn assess(&self, plan: &'static str) -> PlanAssessment {
        PlanAssessment {
            plan,
            capabilities: self.capabilities(plan),
            provisioning: self.provisioning(plan),
        }
    }

    pub(crate) fn plan_keys(&self) -> &'static [&'static str] {
        match self.id {
            "figma" => &["professional", "organization", "enterprise"],
            "workday" => &["employee-count", "flex-credits"],
            "crowdstrike" => &["falcon-go", "falcon-pro", "falcon-enterprise"],
            "jamf" => &["jamf-for-mac", "jamf-for-mobile"],
            "gong" => &["foundation"],
            "slack" => &[
                "free",
                "pro",
                "business-plus",
                "enterprise",
                "enterprise-plus",
                "pro-fair",
                "business-plus-fair",
            ],
            "github" => super::membership::GITHUB,
            "intercom" => super::membership::INTERCOM,
            "jetbrains" => super::membership::JETBRAINS,
            "adobe-creative-cloud" => super::membership::ADOBE,
            "canva" => &["enterprise"],
            "lucidchart" => &["enterprise-suite"],
            "mailchimp" => super::membership::MAILCHIMP,
            "greenhouse" => super::membership::GREENHOUSE,
            "lever" => super::membership::LEVER,
            "lastpass" => super::membership::LASTPASS,
            "datadog" => &["incident-response"],
            "marketo" => super::membership::MARKETO,
            "semrush" => super::membership::SEMRUSH_ONE,
            "salesloft" => super::membership::SALESLOFT,
            "apollo" => &["organization"],
            "servicenow" => &["itsm-fulfiller"],
            "linkedin-recruiter" => &["recruiter"],
            "linkedin-sales-navigator" => super::membership::NAVIGATOR,
            "docusign" => super::membership::DOCUSIGN,
            "github-copilot" => &["business", "enterprise"],
            "gitlab" => &["free", "premium", "ultimate"],
            "mural" => &[
                "free",
                "team-plus",
                "business",
                "enterprise",
                super::mural::TIERED,
            ],
            "miro" => &[
                "free",
                "starter",
                "business",
                "enterprise",
                "enterprise-flp",
            ],
            "chatgpt-enterprise" => &["business", "enterprise", "edu"],
            "notion" => &["free", "plus", "business", "enterprise"],
            "box" => super::BOX_PLANS,
            "dropbox" => super::DROPBOX_TEAMS,
            "google-workspace" => super::WORKSPACE_PLANS,
            "microsoft-365" => &["spe-e3", "spe-e5"],
            "gemini" => super::GEMINI_EXPANDED,
            "webex" => &["suite"],
            "smartsheet" => super::SMARTSHEET_PLANS,
            "hubspot" => super::hubspot::PLANS,
            "onepassword" => &["business"],
            "freshdesk" => super::FRESHDESK_PLANS,
            "linear" => super::membership::LINEAR,
            "asana" => super::membership::ASANA,
            "postman" => &["free", "solo", "team", "enterprise"],
            "airtable" => &[
                "free",
                "team",
                "business-self-serve",
                "business-sales-led",
                "enterprise-scale",
            ],
            "clickup" => super::membership::CLICKUP,
            "cursor" => super::membership::CURSOR,
            "monday" => super::membership::MONDAY,
            "calendly" => super::membership::CALENDLY,
            "zendesk" => super::ZENDESK_PLANS,
            "docker" => super::DOCKER_PLANS,
            "jira" | "confluence" => &["free", "standard", "premium", "enterprise"],
            "claude" => &["team", "enterprise", "enterprise-usage"],
            "zoom" => &[
                "basic",
                "pro",
                "business",
                "education",
                "enterprise",
                "pro-workplace",
                "business-workplace",
                "enterprise-workplace",
            ],
            "salesforce" => &[
                "professional",
                "enterprise",
                "unlimited",
                "performance",
                "developer",
            ],
            _ => &[],
        }
    }

    pub(crate) fn fixed_signals(&self, plan: &str) -> Option<&'static [&'static str]> {
        if self.id == "claude" && plan == "enterprise-usage" {
            return Some(&["last_claude_activity", "last_other_use"]);
        }
        if self.id == "slack" && plan == "enterprise-plus" {
            return Some(&["last_read_or_post", "last_other_use"]);
        }
        if self.id == "gong" && plan == "foundation" {
            return Some(&["last_gong_activity", "last_active"]);
        }
        if self.id == "microsoft-365" && self.plan_keys().contains(&plan) {
            return Some(&[
                "last_exchange",
                "last_teams",
                "last_sharepoint",
                "last_onedrive",
                "last_other_use",
            ]);
        }
        (Membership::for_plan(self.id, plan).is_some()
            || (matches!(self.id, "freshdesk" | "zendesk" | "docker" | "onepassword")
                && self.plan_keys().contains(&plan)))
        .then_some(self.signals)
    }

    /// Return the local capabilities for a declared plan key.
    pub fn capabilities(&self, plan: &str) -> Capabilities {
        use Support::*;
        let plan_keys = self.plan_keys();
        let membership = Membership::for_plan(self.id, plan);
        let asana_logs =
            self.id == "asana" && matches!(plan, "enterprise-compliance" | "enterprise-plus");
        let (activity_api, read_access) = match self.collection {
            Collection::People => (
                match plan {
                    "enterprise" => Conditional,
                    "professional" | "organization" => Unsupported,
                    _ => Unknown,
                },
                Some("Enterprise Activity Logs, supplemental only; internal OAuth app"),
            ),
            Collection::Directory => (
                Conditional,
                Some(if plan_keys.contains(&plan) {
                    "Directory: admin.directory.user.readonly. Offline license export: apps.licensing is not read-only; never supply that credential to Seatwise."
                } else {
                    "admin.directory.user.readonly"
                }),
            ),
            Collection::ZoomHosts => (
                match plan {
                    _ if super::zoom_workplace(self.id, plan) => Conditional,
                    "pro" | "business" | "enterprise" => Conditional,
                    "basic" => Unsupported,
                    _ => Unknown,
                },
                Some(
                    "Zoom account-level OAuth admin in UTC: user:read:user:admin and report:read:list_users:admin; numeric account number, licensed roster, 120 completed days",
                ),
            ),
            Collection::MondayUsers => (
                match plan {
                    "free" => Unsupported,
                    _ if membership.is_some() => Conditional,
                    _ => Unknown,
                },
                Some(
                    "monday.com GraphQL 2026-10: OAuth 2.1 users:read with full account visibility; numeric account ID, paid Work Management only",
                ),
            ),
            Collection::MiroMembers => (
                match plan {
                    "enterprise" | "enterprise-flp" => Conditional,
                    "free" | "starter" | "business" => Unsupported,
                    _ => Unknown,
                },
                Some(
                    "Miro REST v2: Enterprise Company Admin with organizations:read; numeric organization ID",
                ),
            ),
            Collection::GongDaily => (
                Conditional,
                Some(
                    "Tech-admin approved OAuth api:stats:user-actions; US company API label us-<digits>, 30-118 day policy",
                ),
            ),
            Collection::AccessLogs if plan == "enterprise-plus" => (
                Conditional,
                Some(
                    "Enterprise+ org user token with admin.analytics:read; member metadata and activity for the last completed UTC day. Last active is limited to 90 days; verify other use separately.",
                ),
            ),
            Collection::AccessLogs
                if matches!(plan, "pro" | "business-plus")
                    || membership == Some(Membership::Slack) =>
            {
                (
                    Conditional,
                    Some(
                        "admin user token, individual workspace only; app fetch reads access logs, not billing status",
                    ),
                )
            }
            Collection::AccessLogs if matches!(plan, "free" | "enterprise") => (Unsupported, None),
            Collection::AccessLogs => (Unknown, None),
            Collection::CopilotSeats => (
                match plan {
                    "business" | "enterprise" => Conditional,
                    _ => Unknown,
                },
                Some(
                    "organization activity report or organization owner with Copilot seat read access; 90-day retention",
                ),
            ),
            Collection::CopilotReport => (
                Conditional,
                Some(
                    "Global Graph v1.0: Reports.Read.All plus tenant and user reads; see the application guide for permissions",
                ),
            ),
            Collection::GitlabMembers => (
                match plan {
                    "premium" | "ultimate" => Conditional,
                    "free" => Unsupported,
                    _ => Unknown,
                },
                Some("GitLab.com REST v4: top-level group Owner with read_api access"),
            ),
            Collection::Mapped if self.id == "chatgpt-enterprise" => (
                Unsupported,
                Some(
                    "Workspace analytics CSV: analytics viewer, admin or owner on Enterprise or Edu",
                ),
            ),
            Collection::Mapped if self.id == "dropbox" && plan_keys.contains(&plan) => (
                Unsupported,
                Some(
                    if matches!(plan, "advanced" | "business-plus" | "enterprise") {
                        "Map admin activity including file operations; confirm missing event types separately"
                    } else {
                        "Map admin activity; file operations are not included on this team plan"
                    },
                ),
            ),
            Collection::Mapped if self.id == "box" => (
                Unsupported,
                Some(
                    "Business or above: admin or authorized co-admin, unfiltered managed User Details export with group admin permissions",
                ),
            ),
            Collection::Mapped if self.id == "microsoft-365" && membership.is_some() => (
                Unsupported,
                Some(
                    "Optional inventory only: app microsoft-licenses, global Graph v1.0, Organization.Read.All and User.Read.All with full license visibility. No activity API.",
                ),
            ),
            Collection::Mapped if self.id == "salesforce" && plan_keys.contains(&plan) => (
                Conditional,
                Some(
                    "SOQL CSV or REST v63.0: API Enabled and full User, Profile and UserLicense visibility. Professional requires the API add-on. Reads require a verified production My Domain, Organization access, View Setup and Configuration and OAuth api scope.",
                ),
            ),
            Collection::Mapped if self.id == "salesforce" => (Unknown, None),
            Collection::OutreachUsers => (
                Conditional,
                Some(
                    "Outreach REST v2: OAuth users.read and visibility of every unlocked user. Verify the token's organization independently; the API returns global user GUIDs, not the account label. Confirm API entitlement separately.",
                ),
            ),
            Collection::Mapped if self.id == "docker" && plan == "business" => (
                Unsupported,
                Some(
                    "Offline Desktop Insights CSV: Business with Insights enabled, company or organization owner, enforced sign-in and usage statistics. Check Last updated (24-48 hour lag) and count assigned product licenses separately.",
                ),
            ),
            Collection::Mapped if self.id == "docker" && plan == "team" => (
                Unsupported,
                Some(
                    "Use the Licenses page and independent dated activity. No Team Insights importer.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Microsoft365) => (
                Unsupported,
                Some(
                    "Offline Graph v1.0: subscribedSkus (LicenseAssignment.Read.All) and complete user licenseAssignmentStates. Optional --graph-usage: active user detail CSV (Reports.Read.All) from the same tenant and date. Verify directory read access and other workloads separately.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Jetbrains) => (
                Unsupported,
                Some(
                    "JetBrains Account API v1: organization-wide Viewer, API enabled. Offline redacted customer license pages only. Verify individual work independently.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Docusign) => (
                Unsupported,
                Some(
                    "Verify administrator access to all users and the User Activity Report, including Sender User ID and User Status. Offline CSV only. Map both dates if the report cannot cover the roster.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Mailchimp) => (
                Unsupported,
                Some(
                    "Owner or Admin: map Account & billing > Settings > Users. Verify direct user work separately. No contact lists, agency connections or API keys.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Greenhouse) => (
                Unsupported,
                Some(
                    "Site Admin: export all Recruiting users and permissions. Optional offline Harvest v3 harvest:users:list with and without service accounts. Verify activity across all jobs separately.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Lever) => (
                Unsupported,
                Some(
                    "Offline Lever v1 users:read:admin for active roles. Only lever-activity also needs the Audit Events add-on and audit_events:read:admin for successful logins.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Itsm) => (
                Unsupported,
                Some(
                    "Subscription Management: verify the Fulfiller User meter, subscribed users, measured roles and purchased count. Supply human dates separately, never ticket contents.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Recruiter) => (
                Unsupported,
                Some(
                    "Reconcile Admin Center with contract-wide Usage Details. Map verified UTC dates only, not XLS totals or candidate data.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::LastPass) => (
                Unsupported,
                Some(
                    "Admin Console: verify enrollment and license counts, then map dates from General reports for current users only. No credentials, vault exports or raw events.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Datadog) => (
                Unsupported,
                Some(
                    "Seat Management plus optional offline Seats v2: user_access_read and one of billing_read, incident_read or on_call_read. Verify both activity dates independently.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Marketo) => (
                Unsupported,
                Some(
                    "Offline User Management v1 Get Users: Access Users and Access User Management Api. Verify the instance and all pages. Map successful logins and human work separately; Audit Trail alone is incomplete.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Semrush) => (
                Unsupported,
                Some(
                    "Map all seats from User Management. Check Activity Log and Query Log with the account owner. Supply dates only, not queries, projects or API keys.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Adobe) => (
                Unsupported,
                Some(if plan == "teams-pro" {
                    "Admin Console: verify the Creative Cloud Pro for teams product and all assigned users. Map dated desktop and cloud work separately. No live reader."
                } else {
                    "Admin Console: verify one named-user bundle across all product profiles, including API credential allocations. Map independent work, not peak assignment reports. No live reader."
                }),
            ),
            Collection::Mapped if membership == Some(Membership::Canva) => (
                Unsupported,
                Some(
                    "Offline Admin API 2026-08-18 List users JSON: admin:user:read, all pages. Confirm organization and paid seats separately. Activity can lag. No live reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Lucid) => (
                Unsupported,
                Some(
                    "Offline Lucid REST v1: licenses:admin.readonly and account.user:readonly (account) or account.users:admin.readonly (admin user). Verify Suite coverage independently. No live reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Salesloft) => (
                Unsupported,
                Some(
                    "Team admin: map User Management by license, check Pending separately and confirm registration. Team Analytics needs full scope and export permission. No raw export or API reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Apollo) => (
                Unsupported,
                Some(
                    "Admin: verify Users and permission profiles. Optional offline v1 users/search pages (endpoint-specific key or users_list OAuth) corroborate identities only. Verify Analytics access separately. No live reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Navigator) => (
                Unsupported,
                Some(
                    "Full admin: verify active licenses with a minimized Admin Center CSV. Map work separately; Usage Reporting totals are not dates. Analytics API integrations require approved SNAP partners. No live reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Intercom) => (
                Unsupported,
                Some(
                    "Map accepted Full seats or import redacted v2.19 admins and successful login pages offline (read_admins). Supply independent Full-seat work. No live reader.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Github) => (
                Unsupported,
                Some(
                    "Enterprise Billing & licensing: download the full GitHub.com license usage CSV. Verify the enterprise, date, stable IDs and work separately. No server, Visual Studio or pending seats.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::AirtableWorkspace) => (
                Unsupported,
                Some(if plan == "team" {
                    "Map one self-serve workspace, including base and interface access. Commenters are billable on Team."
                } else {
                    "Map one self-serve workspace, including base and interface access. Commenter-only access is not billable on self-serve Business."
                }),
            ),
            Collection::Mapped if membership == Some(Membership::AirtableOrganization) => (
                Unsupported,
                Some(if plan == "enterprise-scale" {
                    "Map organization-wide Editor seats or import redacted non-Hub enterprise and users JSON. Enterprise admin exports require enterprise.account:read and enterprise.user:read."
                } else {
                    "Map organization-wide Editor seats and Last activity from the Users admin panel. No native API import for Business."
                }),
            ),
            Collection::Mapped if membership == Some(Membership::Cursor) => (
                Unsupported,
                Some(match plan {
                    "teams-legacy" => {
                        "Map confirmed Standard and Premium seats with dated team activity. Count Unpaid Admins separately."
                    }
                    "teams-x" => {
                        "Map confirmed Premium, Super and Ultra seats with dated team activity. Exclude Free seats from paid counts."
                    }
                    _ => {
                        "Import redacted Enterprise Admin API daily usage offline. Verify team usage permissions, both pagination parameters, every member and completed UTC days. No key needed by Seatwise."
                    }
                }),
            ),
            Collection::Mapped if membership == Some(Membership::Claude) => (
                Conditional,
                Some(
                    "Enterprise Analytics: last_activity_date enabled and a dedicated claude.ai key with only read:analytics, not a Console key. The optional reader requires 180 completed UTC days, the organization ID on every page and an exact roster match. Verify delayed or excluded use independently.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Postman) => (
                Unsupported,
                Some(if plan == "enterprise" {
                    "Offline Active users Analytics JSON requires Organizations, a single verified teamId and complete daily coverage. Check permissions, BYOK gaps and actual UTC refresh dates. No API key needed by Seatwise."
                } else {
                    "Map confirmed workspace activity and separate team work. Enterprise Analytics import is not available for Team."
                }),
            ),
            Collection::Mapped if membership == Some(Membership::Asana) => (
                Unsupported,
                Some(if asana_logs {
                    "Map paid organization members. Offline redacted Audit Log API login pages require a service account and Enterprise+ or Enterprise with Compliance Management. At most 90 completed UTC days."
                } else {
                    "Map Admin Console members and independent UTC login and work dates. Enterprise without Compliance Management does not qualify for the audit log import."
                }),
            ),
            Collection::Mapped if self.id == "clickup" && plan == "enterprise" => (
                Conditional,
                Some(
                    "ClickUp v2: OAuth access token authorized for this Workspace with visibility of seats and every member. Up to 1,000 filled member seats per fetch. Alternatively import saved responses offline.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Clickup) => (
                Unsupported,
                Some(
                    "Owner or admin: map the People export and independent Workspace work. Confirm member and guest counts separately. No Max API importer.",
                ),
            ),
            Collection::Mapped if membership == Some(Membership::Linear) => (
                Unsupported,
                Some(if plan == "enterprise" {
                    "Workspace owner: map Members CSV and independent activity. The 90-day audit log does not cover all work."
                } else {
                    "Workspace admin: map Members CSV, including any paid guests. Obtain individual activity separately."
                }),
            ),
            Collection::Mapped if membership == Some(Membership::Calendly) => (
                Unsupported,
                Some(
                    "Owner or admin: map People > Active users, reconcile Pending users separately and verify scheduling work independently.",
                ),
            ),
            Collection::Mapped if self.id == "freshdesk" && plan_keys.contains(&plan) => (
                Unsupported,
                Some(if plan == "growth" {
                    "Admin > Agents: map active full-time agents. Growth needs independent dated work evidence; do not assume the Agent Performance report is available."
                } else {
                    "Admin > Agents: map active full-time agents. Check Agent Performance and independently verify actual UTC work dates, not period totals."
                }),
            ),
            Collection::Mapped if self.id == "zendesk" && plan_keys.contains(&plan) => (
                Conditional,
                Some(
                    "Show Many Users v2: authorized agent with users:read OAuth access. Verify API entitlement and paid seats in Admin Center. Fetch sends up to 10,000 agent IDs in batches of 100 to your Zendesk subdomain. Offline import also available.",
                ),
            ),
            Collection::Mapped if self.id == "gemini" && plan_keys.contains(&plan) => (
                Unsupported,
                Some(
                    "Offline Google Admin SDK Reports v1 JSON: Reports privilege, admin.reports.audit.readonly, actual customer ID and up to 180 completed UTC days",
                ),
            ),
            Collection::Mapped if self.id == "zoominfo" => (
                Unsupported,
                Some(
                    "Admin: map the Usage Data CSV from Usage Insights; verify access for your subscription",
                ),
            ),
            Collection::Mapped if self.id == "webex" && plan == "suite" => (
                Unsupported,
                Some(
                    "Control Hub administrator: full user management CSV with the exact site's WebEx Suite column; verify the roster email bindings separately",
                ),
            ),
            Collection::Mapped if self.id == "smartsheet" && plan_keys.contains(&plan) => (
                Unsupported,
                Some(
                    "System Admin: current Seat type report CSV and independently verified paid Member roster for the same plan",
                ),
            ),
            Collection::Mapped if self.id == "mural" && plan == super::mural::TIERED => (
                Unsupported,
                Some(
                    "Company admin: map active Full and Limited Members from the company dashboard, reconcile counts and supplement the Members report through the inventory date",
                ),
            ),
            Collection::Mapped if self.id == "hubspot" && plan_keys.contains(&plan) => (
                Unsupported,
                Some(
                    "Map a complete roster from Users & Teams / Seats with independent feature and permission evidence; no native import",
                ),
            ),
            Collection::Mapped if self.id == "onepassword" && plan == "business" => (
                Unsupported,
                Some(
                    "Owner, administrator or View Administrative Sidebar: map Team and Adoption Reports; reconcile separate member and guest counts with the Overview Report",
                ),
            ),
            Collection::Mapped if self.id == "notion" => (
                Unsupported,
                Some(
                    "Offline Enterprise report: organization owner, user-analytics:read, analytics beta enabled, non-HIPAA workspace",
                ),
            ),
            Collection::Mapped if matches!(self.id, "jira" | "confluence") => (
                Unsupported,
                Some(
                    "Cloud directory export: organization, unit, site or user access admin; include app access and role, no group pivot",
                ),
            ),
            Collection::Mapped | Collection::Capacity => (Unsupported, None),
        };
        // Mapped exports have their own read requirements, even without an API.
        let read_access = match self.collection {
            Collection::Mapped | Collection::CopilotSeats => read_access,
            _ if activity_api == Conditional => read_access,
            _ => None,
        };
        let native_format = match self.id {
            "slack" if plan == "enterprise-plus" => Some(NativeReport::SlackActivity),
            "slack" if membership.is_some() => Some(NativeReport::SlackBilling),
            "microsoft-365" if membership.is_some() => Some(NativeReport::MicrosoftLicenses),
            "microsoft-365" | "microsoft-teams" | "microsoft-365-copilot" => {
                Some(NativeReport::Graph)
            }
            "chatgpt-enterprise" if matches!(plan, "enterprise" | "edu") => {
                Some(NativeReport::Chatgpt)
            }
            "notion" if plan == "enterprise" => Some(NativeReport::Notion),
            "box" if plan_keys.contains(&plan) => Some(NativeReport::Box),
            "salesforce" if plan_keys.contains(&plan) => Some(NativeReport::Salesforce),
            "outreach" => Some(NativeReport::Outreach),
            "asana" if asana_logs => Some(NativeReport::Asana),
            "claude" if membership.is_some() => Some(NativeReport::Claude),
            "postman" if plan == "enterprise" => Some(NativeReport::Postman),
            "cursor" if plan == "enterprise" => Some(NativeReport::Cursor),
            "airtable" if plan == "enterprise-scale" => Some(NativeReport::Airtable),
            "clickup" if plan == "enterprise" => Some(NativeReport::Clickup),
            "zendesk" if plan_keys.contains(&plan) => Some(NativeReport::Zendesk),
            "docker" if plan == "business" => Some(NativeReport::Docker),
            "webex" if plan == "suite" => Some(NativeReport::Webex),
            "smartsheet" if plan_keys.contains(&plan) => Some(NativeReport::Smartsheet),
            "google-workspace" if plan_keys.contains(&plan) => Some(NativeReport::GoogleWorkspace),
            "gemini" if plan_keys.contains(&plan) => Some(NativeReport::Gemini),
            "github" if membership.is_some() => Some(NativeReport::GithubLicenses),
            "linkedin-sales-navigator" if membership.is_some() => {
                Some(NativeReport::NavigatorLicenses)
            }
            "jetbrains" if membership.is_some() => Some(NativeReport::JetbrainsLicenses),
            "intercom" if membership.is_some() => Some(NativeReport::Intercom),
            "canva" if membership.is_some() => Some(NativeReport::Canva),
            "lucidchart" if membership.is_some() => Some(NativeReport::LucidLicenses),
            "apollo" if membership.is_some() => Some(NativeReport::ApolloUsers),
            "greenhouse" if membership.is_some() => Some(NativeReport::GreenhouseUsers),
            "lever" if membership.is_some() => Some(NativeReport::LeverActivity),
            "datadog" if membership.is_some() => Some(NativeReport::DatadogSeats),
            "marketo" if membership.is_some() => Some(NativeReport::MarketoUsers),
            "docusign" if membership.is_some() => Some(NativeReport::Docusign),
            "github-copilot" if plan_keys.contains(&plan) => Some(NativeReport::GithubCopilot),
            "jira" | "confluence" if plan_keys.contains(&plan) => Some(NativeReport::Atlassian),
            _ => None,
        };
        let fixed_signals = self.fixed_signals(plan);
        let signals = fixed_signals.unwrap_or(self.signals);
        let native_activity = native_format.and_then(|format| {
            let (supplied, roster_activity) =
                signals.split_at_checked(format.activity_count(signals.len()))?;
            Some(NativeActivity {
                supplied,
                roster_activity,
                supplemental: match format {
                    NativeReport::MicrosoftLicenses => &super::graph::SUITE_SIGNALS,
                    NativeReport::GoogleWorkspace => &super::reports::workspace::SERVICES,
                    _ => &[],
                },
            })
        });
        let seat_audit = self.supports_seat_audit(plan);
        let manual_policy = self.manual_policy(plan);
        let changes = match &manual_policy {
            None if !seat_audit => Unsupported,
            None if plan == "enterprise" => Conditional,
            Some(policy)
                if policy
                    .options
                    .iter()
                    .all(|o| matches!(o.action, Action::Keep | Action::Review)) =>
            {
                Unsupported
            }
            _ => Manual,
        };
        Capabilities {
            native_format,
            inventory_reader: native_format.and_then(NativeReport::inventory_reader),
            inventory_alternative: (native_format == Some(NativeReport::LeverActivity))
                .then_some(NativeReport::LeverUsers),
            pool_report: (self.id == "jetbrains").then_some("jetbrains-usage"),
            capacity: super::capacity::meter(self.id, plan),
            native_sku: match native_format {
                Some(NativeReport::MicrosoftLicenses) => {
                    super::reports::microsoft_licenses::sku(plan).map(|(_, id)| id)
                }
                Some(NativeReport::JetbrainsLicenses) => Some(super::membership::IDEA_PRODUCT),
                Some(NativeReport::DatadogSeats) => Some(super::membership::DATADOG_SKU),
                Some(NativeReport::GoogleWorkspace) => super::workspace_sku(plan),
                _ => None,
            },
            manual_policy,
            collector_format: (!matches!(
                self.collection,
                Collection::People | Collection::Capacity
            ))
            .then_some(super::collector::FORMAT),
            inventory: if !seat_audit {
                Unsupported
            } else if self.collection == Collection::People
                || matches!(
                    native_format,
                    Some(
                        NativeReport::GithubLicenses
                            | NativeReport::ApolloUsers
                            | NativeReport::GreenhouseUsers
                            | NativeReport::DatadogSeats
                            | NativeReport::LeverActivity
                            | NativeReport::MarketoUsers
                            | NativeReport::LucidLicenses
                            | NativeReport::MicrosoftLicenses
                            | NativeReport::NavigatorLicenses
                            | NativeReport::SlackBilling
                            | NativeReport::Intercom
                            | NativeReport::JetbrainsLicenses
                    )
                )
            {
                Supported
            } else {
                Manual
            },
            activity_import: if matches!(
                native_format,
                Some(
                    NativeReport::MicrosoftLicenses
                        | NativeReport::LeverActivity
                        | NativeReport::Claude
                )
            ) {
                Conditional
            } else if let Some(dates) = &native_activity {
                if dates.supplied.is_empty() {
                    Unsupported
                } else {
                    Supported
                }
            } else if matches!(
                self.id,
                "chatgpt-enterprise"
                    | "claude"
                    | "notion"
                    | "jira"
                    | "confluence"
                    | "box"
                    | "github-copilot"
                    | "google-workspace"
                    | "gemini"
                    | "webex"
                    | "smartsheet"
                    | "zendesk"
                    | "clickup"
                    | "asana"
                    | "postman"
                    | "cursor"
                    | "intercom"
                    | "canva"
                    | "lucidchart"
                    | "docusign"
                    | "jetbrains"
                    | "airtable"
                    | "docker"
                    | "salesforce"
            ) && plan == "unknown"
            {
                Unknown
            } else {
                Unsupported
            },
            native_activity,
            activity_api,
            api_signal: match (activity_api, self.collection) {
                (Conditional, Collection::People) => None,
                (Conditional, Collection::ZoomHosts) => Some(super::usage::zoom::HOSTS.signal),
                (Conditional, _) => signals.first().copied(),
                _ => None,
            },
            read_access,
            plan_keys,
            pricing_models: self.pricing_models(plan),
            fixed_signals,
            audit: if seat_audit { Supported } else { Unsupported },
            preset: match self.id {
                "claude" if membership.is_some() => Some(
                    "seat: review only. Confirm single-tier usage-based Enterprise, all assigned members, pending invitations and purchased seats. Verify other use independently. No pricing or changes.",
                ),
                "microsoft-365" if membership.is_some() => Some(
                    "seat: one assigned member per SKU, including disabled accounts. Protect admins, services and integration owners. Review only; no pricing or changes.",
                ),
                "slack" if plan == "enterprise-plus" => Some(
                    "seat: count regular organization members including protected owners and admins, not guests or Frontline members. Check reads or posts and other use, not access logs. No pricing or changes.",
                ),
                "slack" if membership.is_some() => Some(
                    "seat: review enabled paid roles, including multi-channel guests. Check billing_active separately from work. Protect owners, admins and integrations. No pricing or changes.",
                ),
                "gong" if membership.is_some() => Some(
                    "seat: review assigned Foundation seats only. Count free Collaborators separately. Check application seats and protect administrators, services and integration owners. No pricing or changes.",
                ),
                "linkedin-sales-navigator" if membership.is_some() => Some(
                    "seat: activated Sales Navigator licenses on one contract. Exclude TeamLink and unlicensed admins. Protect licensed full and sub admins. No pricing or changes.",
                ),
                "adobe-creative-cloud" if membership.is_some() => Some(
                    "seat: one row per active named user. Protect admins, services and integration owners. Reconcile Used licenses independently of users. No pricing or changes.",
                ),
                "canva" if membership.is_some() => Some(
                    "seat: count paid organization users once across teams. Protect privileged accounts and integration owners. Check both activity and login. No pricing or changes.",
                ),
                "lucidchart" if membership.is_some() => Some(
                    "seat: count all assigned users of one finite, paid Lucid Suite subscription. Protect admins, services and integration owners. No pricing or changes.",
                ),
                "salesloft" if membership.is_some() => Some(
                    "seat: count active paid users of one package, including unregistered users. Protect Admin, custom roles, services and integration owners. No pricing or changes.",
                ),
                "apollo" if membership.is_some() => Some(
                    "seat: reconcile full paid users separately from free Billing and Seat Managers. Protect admins, custom profiles, services and integration owners. No pricing or changes.",
                ),
                "jetbrains" if membership.is_some() => Some(
                    "seat: review assigned commercial IntelliJ IDEA Ultimate licenses (II) only. Protect administrators and services. Verify offline code use separately. No pricing or changes.",
                ),
                "docusign" if membership.is_some() => Some(
                    "seat: review DS Senders only. Reconcile active users against purchased seats on one eSignature account. Protect DS Admins, DS Viewers and integration owners. No pricing or access changes.",
                ),
                "semrush" if membership.is_some() => Some(
                    "seat: include one protected owner and all assigned additional users. Protect admins and integration owners. Check separately licensed access. No pricing or changes.",
                ),
                "greenhouse" if membership.is_some() => Some(
                    "seat: review Basic users only. Reconcile the full organization including service accounts. Protect Site and Job Admins, agencies, integration owners and active responsibilities. No pricing or changes.",
                ),
                "lever" if membership.is_some() => Some(
                    "seat: active users, not priced units. Protect Super Admins, Admins, custom roles, services, integration owners, approvers and active hiring responsibilities. No pricing or changes.",
                ),
                "servicenow" if membership.is_some() => Some(
                    "seat: one group-allocated ITSM Fulfiller User subscription. Protect administrators, integration owners and ongoing service responsibilities. No pricing or changes.",
                ),
                "linkedin-recruiter" if membership.is_some() => Some(
                    "seat: activated Hiring Project Creators with Recruiter Searcher on one standard contract without Hiring Assistant. Protect admins, billing and integration owners and active hiring responsibilities. No pricing or changes.",
                ),
                "lastpass" if membership.is_some() => Some(
                    "seat: all enabled, enrolled company users. Protect administrators, services, recovery, integration and shared access owners. No pricing or changes.",
                ),
                "datadog" if membership.is_some() => Some(
                    "seat: one commercial Incident Response bundle only. Protect admins, services, integration owners, on-call and incident duties. No standalone products, pricing or changes.",
                ),
                "marketo" if membership.is_some() => Some(
                    "seat: 25 included Marketing Users plus packs of five. Reconcile all users, including API-only users. Protect admins, services and integration owners. No pricing or changes.",
                ),
                "mailchimp" if membership.is_some() => Some(match plan {
                    "free" => "seat: one protected Owner. No additional direct users.",
                    "essentials" => {
                        "seat: up to three direct users. Protect the Owner and all Admins."
                    }
                    "standard" => {
                        "seat: up to five direct users. Review Authors and Viewers only. Protect the Owner, Admins and integration owners."
                    }
                    _ => {
                        "seat: unlimited direct users. Review Authors and Viewers only. Protect the Owner, Admins, Managers and integration owners."
                    }
                }),
                "intercom" if membership.is_some() => Some(
                    "seat: review accepted Full seats only. Protect owners, admins and services. Check accepted Lite seats against the workspace allocation (Essential 0; standard Advanced 20, Expert 50).",
                ),
                "github" if membership.is_some() => Some(
                    "seat: review only. Use cloud-personal for personal accounts or cloud-managed for managed users. Count paid collaborators within active_seats, protect owners and supply last_enterprise_activity independently.",
                ),
                "airtable" if membership == Some(Membership::AirtableWorkspace) => Some(
                    "seat: review only. Bind a single workspace without Portals. Check each user's highest permissions on all three surfaces and protect owners and admins.",
                ),
                "airtable" if membership == Some(Membership::AirtableOrganization) => Some(
                    "seat: review only. Bind the root organization, count active Editors once and reconcile Viewers and Portal Editors separately. Protect owners and admins.",
                ),
                "cursor" if membership.is_some() => Some(
                    "seat: review only. Confirm Teams billing generation (teams-legacy or teams-x) or Enterprise contract. Count paid seats separately from all nonpaid members and protect admins.",
                ),
                "postman" if membership.is_some() => Some(
                    "seat: review only. One row per active paid member, including protected privileged roles. Confirm support users separately and zero pending invites.",
                ),
                "asana" if membership.is_some() => Some(
                    "seat: review only. Count active paid members, guests, View only and paused users separately. Confirm accepted membership independently of is_active.",
                ),
                "monday" if membership.is_some() => Some(
                    "seat: review only. Count paid members and protected admins in active_seats. Reconcile viewers, guests and seats_used independently. Standard counts each full group of four guests as one seat.",
                ),
                "clickup" if membership.is_some() => Some(
                    "seat: review only. Include the protected owner and admins and all standard members in active_seats. Count filled guest seats separately. No limited members or pending invites.",
                ),
                "linear" if membership.is_some() => Some(
                    "seat: review only. Bind one workspace, include guests in active_seats and reconcile guest_seats separately.",
                ),
                "calendly" if membership.is_some() => Some(
                    "seat: review only. Bind one organization, include the protected owner in active_seats and report pending_invites separately.",
                ),
                "docker" if plan_keys.contains(&plan) => Some(
                    "desktop: review only. Count assigned product licenses, not seats or invitations. Confirm Desktop coverage and other activity independently.",
                ),
                "dropbox" if plan_keys.contains(&plan) => Some(
                    "team: review only; supply team_status (active, invited or suspended) and the dashboard licenses_used count on each row",
                ),
                "box" if native_format.is_some() => Some(
                    "managed: review inactivity only; deactivation does not release a paid seat",
                ),
                "salesforce" if native_format.is_some() => Some(
                    "salesforce: review inactivity only, using successful login and independent activity",
                ),
                "outreach" => Some(
                    "seat: review inactivity only, using last_sign_in and independent last_outreach_activity",
                ),
                "zoominfo" => Some(
                    "seat: review only, using last_login and last_active for one confirmed package",
                ),
                "freshdesk" if plan_keys.contains(&plan) => Some(
                    "full-time: review only. Bind the helpdesk, reconcile full_time_used and protect privileged or integration roles. Exclude occasional agents and service accounts.",
                ),
                "zendesk" if native_format.is_some() => Some(
                    "agent: review only. Bind the subdomain, count suspended agents and separate last_login_or_api from last_agent_work",
                ),
                "google-workspace" if native_format.is_some() => Some(
                    "Use the plan key as the license. Review only: match one Google-Apps SKU to Directory users and independent last_active service dates. With --google-licenses, Seatwise sends each licensed ID to users.get. Optional offline service_events can confirm recent work, not inactivity.",
                ),
                "gemini" if native_format.is_some() => Some(
                    "expanded: review only, using last_gemini_activity and independent last_other_ai_use",
                ),
                "webex" if native_format.is_some() => Some(
                    "suite: review only, using last_service_access and independent last_paid_feature",
                ),
                "smartsheet" if native_format.is_some() => Some(
                    "member: review only; include assigned_members from Admin Center and compare last_activity with last_paid_activity",
                ),
                "onepassword" if plan == "business" => Some(
                    "member: review only; guest: keep. Bind the account and include team_status, member_count and guest_count on every row",
                ),
                "hubspot" if plan == "starter-seats" => Some(
                    "core -> view-only: confirm account, coverage, active status, non-admin and view_only_ready",
                ),
                "hubspot" if plan_keys.contains(&plan) => Some(
                    "core, sales, service or revenue -> view-only: verify the purchased Hub, account, coverage, active status, non-admin and view_only_ready",
                ),
                "mural" if plan == super::mural::TIERED => Some(
                    "full -> limited: require last_activity, independent last_full_work, complete activity_through and confirmed limited_ready",
                ),
                "miro" if plan == "enterprise-flp" => Some(
                    "full or collaborate -> free-restricted: require last_miro_activity and last_active",
                ),
                "github-copilot" | "microsoft-365-copilot" => {
                    Some("copilot: review removal of the add-on only")
                }
                "zoom" if super::zoom_workplace(self.id, plan) => Some(
                    "licensed -> basic: reconcile all paid Workplace users and Basic eligibility. Supply last_active, last_paid_feature and last_hosted (or --host-periods).",
                ),
                "zoom" if activity_api == Conditional => Some(
                    "licensed -> basic: last_active, last_paid_feature and last_hosted (use --host-periods for last_host_period_end instead)",
                ),
                "zoom" => Some(
                    "licensed -> basic: require last_active, last_hosted and last_paid_feature",
                ),
                _ => None,
            },
            changes,
        }
    }

    pub(super) fn supports_seat_audit(&self, plan: &str) -> bool {
        match self.collection {
            Collection::Capacity => false,
            Collection::People => {
                super::people_plan(plan).is_none_or(crate::FigmaPlan::has_people_csv_export)
            }
            _ => true,
        }
    }

    /// Opt into a policy that doesn't require a specific edition.
    pub fn recommended_policy(&self) -> Result<Policy, &'static str> {
        self.recommended_policy_for("unknown")
    }

    /// Construct the advertised preset for a declared plan. Confirm the normalized
    /// license keys and set verified coverage before using it with a real roster.
    pub fn recommended_policy_for(&self, plan: &str) -> Result<Policy, &'static str> {
        let capabilities = self.capabilities(plan);
        if capabilities.preset.is_none() {
            return Err("no recommended policy for this application and plan");
        }
        let mut policy = Policy {
            plan: plan.into(),
            signals: capabilities
                .fixed_signals
                .unwrap_or(self.signals)
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ..Policy::default()
        };
        match self.id {
            "freshdesk" => {
                policy
                    .licenses
                    .insert("full-time".into(), Rule::new(Action::Review));
            }
            "docker" => {
                policy
                    .licenses
                    .insert("desktop".into(), Rule::new(Action::Review));
            }
            "zendesk" => {
                policy
                    .licenses
                    .insert("agent".into(), Rule::new(Action::Review));
            }
            "onepassword" => {
                policy
                    .licenses
                    .insert("member".into(), Rule::new(Action::Review));
                policy
                    .licenses
                    .insert("guest".into(), Rule::new(Action::Keep));
            }
            "smartsheet" => {
                policy.signals = vec!["last_activity".into()];
                policy.licenses.insert(
                    "member".into(),
                    Rule {
                        premium_activity: Some("last_paid_activity".into()),
                        ..Rule::new(Action::Review)
                    },
                );
            }
            "webex" => {
                policy
                    .licenses
                    .insert("suite".into(), Rule::new(Action::Review));
            }
            "google-workspace" => {
                policy
                    .licenses
                    .insert(plan.into(), Rule::new(Action::Review));
            }
            "gemini" => {
                policy
                    .licenses
                    .insert("expanded".into(), Rule::new(Action::Review));
            }
            "dropbox" => {
                policy
                    .licenses
                    .insert("team".into(), Rule::new(Action::Review));
            }
            "box" => {
                policy
                    .licenses
                    .insert("managed".into(), Rule::new(Action::Review));
            }
            "salesforce" => {
                policy
                    .licenses
                    .insert("salesforce".into(), Rule::new(Action::Review));
            }
            id if matches!(id, "outreach" | "zoominfo")
                || Membership::for_plan(id, plan).is_some() =>
            {
                policy
                    .licenses
                    .insert("seat".into(), Rule::new(Action::Review));
            }
            "miro" | "hubspot" | "mural" => {
                let manual = capabilities
                    .manual_policy
                    .ok_or("missing downgrade policy")?;
                let premium = if matches!(self.id, "hubspot" | "mural") {
                    policy.signals.pop()
                } else {
                    None
                };
                for option in manual.options {
                    let (Some(license), Some(target)) = (option.license, option.target) else {
                        continue;
                    };
                    policy
                        .licenses
                        .insert(target.into(), Rule::new(Action::Keep));
                    policy.licenses.insert(
                        license.into(),
                        Rule {
                            target: Some(target.into()),
                            premium_activity: premium.clone(),
                            ..Rule::new(Action::Downgrade)
                        },
                    );
                }
            }
            "github-copilot" | "microsoft-365-copilot" => {
                policy
                    .licenses
                    .insert("copilot".into(), Rule::new(Action::RemoveAddon));
            }
            "zoom" => {
                policy.signals = vec!["last_active".into()];
                policy
                    .licenses
                    .insert("basic".into(), Rule::new(Action::Keep));
                policy.licenses.insert(
                    "licensed".into(),
                    Rule {
                        target: Some("basic".into()),
                        premium_activity: Some("last_paid_feature".into()),
                        ..Rule::new(Action::Downgrade)
                    },
                );
                policy.signals.push("last_hosted".into());
            }
            _ => return Err("no recommended policy for this application; map your own evidence"),
        }
        Ok(policy)
    }
}
