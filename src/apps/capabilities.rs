//! Offline support for a declared edition. Never infer a tenant permission from a plan.

use serde::Serialize;

use super::evidence::{Action, Policy, Rule};
use super::{Application, Collection, NativeReport};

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

/// Machine-readable capabilities, scoped to Seatwise rather than vendor promises.
#[derive(Debug, Serialize)]
pub struct Capabilities {
    /// Native roster import or administrator-mapped inventory.
    pub inventory: Support,
    /// Offline import of a separate, vendor-format usage report.
    pub activity_import: Support,
    /// Native usage format accepted by `app import --format` for this edition.
    pub native_format: Option<NativeReport>,
    /// Versioned, operator-supplied evidence format, not a native vendor export.
    pub collector_format: Option<&'static str>,
    /// Optional network activity collection.
    pub activity_api: Support,
    /// Required read permissions, when known.
    pub read_access: Option<&'static str>,
    /// Edition keys relevant to the current assessment, not all vendor plans.
    pub plan_keys: &'static [&'static str],
    /// Local recommendation evaluation.
    pub audit: Support,
    /// Optional rule set in the normalized entitlement vocabulary.
    pub preset: Option<&'static str>,
    /// Assignment modification. Manual means worklist only.
    pub changes: Support,
}

impl Application {
    pub(crate) fn has_reader(&self) -> bool {
        !matches!(
            self.collection,
            Collection::People | Collection::Mapped | Collection::Template
        )
    }

    pub(crate) fn reader_configured(&self, policy: &Policy) -> bool {
        // Earlier Gong profiles could bind a CSV to an account without a reader.
        self.has_reader()
            && !(self.collection == Collection::GongDaily && policy.signals.len() == 1)
    }

    /// Return the local capabilities for a declared plan key.
    pub fn capabilities(&self, plan: &str) -> Capabilities {
        use Support::*;
        let plan_keys: &[&str] = match self.id {
            "figma" => &["professional", "organization", "enterprise"],
            "slack" => &["free", "pro", "business-plus", "enterprise"],
            "github-copilot" => &["business", "enterprise"],
            "gitlab" => &["free", "premium", "ultimate"],
            "chatgpt-enterprise" => &["enterprise", "edu"],
            "notion" => &["free", "plus", "business", "enterprise"],
            "jira" | "confluence" => &["free", "standard", "premium", "enterprise"],
            "claude" => &["team", "enterprise"],
            "zoom" => &["business", "education", "enterprise"],
            "salesforce" => &[
                "professional",
                "enterprise",
                "unlimited",
                "performance",
                "developer",
            ],
            _ => &[],
        };
        let (activity_api, read_access) = match self.collection {
            Collection::People => (
                match plan {
                    "enterprise" => Conditional,
                    "professional" | "organization" => Unsupported,
                    _ => Unknown,
                },
                Some("Enterprise Activity Logs, supplemental only; internal OAuth app"),
            ),
            Collection::Directory => (Conditional, Some("admin.directory.user.readonly")),
            Collection::GongDaily => (
                Conditional,
                Some(
                    "Tech-admin approved OAuth api:stats:user-actions; US company API label us-<digits>, 30-118 day policy",
                ),
            ),
            Collection::AccessLogs => (
                match plan {
                    "pro" | "business-plus" => Conditional,
                    "free" | "enterprise" => Unsupported,
                    _ => Unknown,
                },
                Some("admin user token, individual workspace only"),
            ),
            Collection::CopilotSeats => (
                match plan {
                    "business" | "enterprise" => Conditional,
                    _ => Unknown,
                },
                Some("organization owner, Copilot seat read access"),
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
            Collection::Mapped | Collection::Template => (Unsupported, None),
        };
        let native_format = match self.id {
            "microsoft-365" | "microsoft-teams" | "microsoft-365-copilot" => {
                Some(NativeReport::Graph)
            }
            "chatgpt-enterprise" if matches!(plan, "enterprise" | "edu") => {
                Some(NativeReport::Chatgpt)
            }
            "notion" if plan == "enterprise" => Some(NativeReport::Notion),
            "jira" | "confluence" if plan_keys.contains(&plan) => Some(NativeReport::Atlassian),
            _ => None,
        };
        Capabilities {
            native_format,
            collector_format: (self.collection != Collection::People)
                .then_some(super::collector::FORMAT),
            inventory: if self.collection == Collection::People {
                Supported
            } else {
                Manual
            },
            activity_import: if native_format.is_some() {
                Supported
            } else if matches!(
                self.id,
                "chatgpt-enterprise" | "notion" | "jira" | "confluence"
            ) && plan == "unknown"
            {
                Unknown
            } else {
                Unsupported
            },
            activity_api,
            read_access,
            plan_keys,
            audit: Supported,
            preset: match self.id {
                "github-copilot" | "microsoft-365-copilot" => {
                    Some("copilot: review removal of the add-on only")
                }
                "zoom" => Some(
                    "licensed -> basic: require last_active, last_hosted and last_paid_feature",
                ),
                _ => None,
            },
            changes: if self.collection == Collection::People && plan == "enterprise" {
                Conditional
            } else {
                Manual
            },
        }
    }

    /// Opt into a normalized product policy; never infer a tenant's license keys.
    pub fn recommended_policy(&self) -> Result<Policy, &'static str> {
        let mut policy = Policy {
            signals: self.signals.iter().map(|s| s.to_string()).collect(),
            ..Policy::default()
        };
        match self.id {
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
