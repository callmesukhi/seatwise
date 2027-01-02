use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use jiff::civil::Date;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::managed::read_evidence;
use super::{Cli, Command, Result, Terminal, load_config, parse_date, setup, write_private_file};
use super::{ReportDetails, Show};
use crate::apps::contracts::Agreement;
use crate::apps::evidence::{self, Finding, Outcome, Policy};
use crate::apps::grants::{FlatSource, Source as GrantSource};
use crate::apps::portfolio::{
    Agreements, Bindings, CollectionPlan, ContractRegister, FollowUp, MappedPin, Notices, Pricing,
    Proposal, ROOT, SchedulePins, Summary,
    document::NOTICE_WINDOW,
    figma_tenant,
    handoff::{audit_record, records_report},
};
use crate::apps::{
    self, ActivityHistory, CATALOG, EvidenceDate, NativeReport, Periods, Profile, SourceKind,
};
use crate::people::ScheduledDay;
use portfolio::delivery::Population;

pub(super) mod agreements;
mod calendar;
pub(super) mod capacity;
mod directory_reader;
mod discovery;
mod grants;
pub(super) mod handoff;
pub(super) mod invoices;
pub use invoices::ContractCommand;
pub(super) mod portfolio;
mod reader;
mod suite_reader;
mod wizard;

/// Local application management. No implicit network discovery.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AppMenu {
    #[command(subcommand)]
    command: Option<AppCommand>,
}

/// Application catalog and profile operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
// Building all application arguments eagerly exhausts the Windows debug main stack.
#[command(defer = true)]
pub enum AppCommand {
    /// Reproduce a historical verification receipt offline using the original evidence.
    Replay(Box<handoff::replay::Options>),
    /// Export only the accepted member and group IDs from today's private group snapshot.
    GroupReview(handoff::snapshot::GroupReview),
    /// Recheck all seats and direct IdP grants before sharing one in-place downgrade for review.
    DirectReview(handoff::snapshot::DirectReview),
    /// Check that the destination seat is effective while both directory groups are present.
    CheckGroupOverlap(handoff::snapshot::CheckGroupOverlap),
    /// Preview one middleware submission to a private local outbox. No API calls.
    Submit(handoff::submit::Options),
    /// Check a queued request against the receiver's independent evidence offline.
    CheckSubmission(handoff::submit::Check),
    /// Compare aggregate-only portfolio JSON files by run date.
    History {
        /// Summary files produced by audit --all.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// New private HTML dashboard with one section per run date.
        #[arg(long)]
        dashboard: Option<PathBuf>,
        /// Print aggregate runs and differences without profile or agreement names.
        #[arg(long)]
        json: bool,
        /// Compare application forecasts separately, without local names.
        #[arg(long)]
        by_application: bool,
    },
    /// Browse supported applications, optionally filtering by product name.
    Catalog {
        /// Search text or product key.
        query: Option<String>,
        /// Print the versioned application and collection metadata.
        #[arg(long)]
        json: bool,
        /// Assess vendor prerequisites for a declared edition, e.g. business-plus.
        #[arg(long)]
        plan: Option<String>,
        /// Find plans with all these Seatwise capabilities. Repeat or separate with commas.
        #[arg(
            long = "with",
            value_enum,
            value_delimiter = ',',
            value_name = "FEATURE"
        )]
        features: Vec<apps::PlanFeature>,
    },
    /// Compare editions, evidence sources, provisioning and pricing offline.
    Plans {
        /// Exact application key from `app catalog`.
        application: String,
        /// Inspect one listed edition or meter, or `unknown` for the fallback.
        #[arg(long)]
        plan: Option<String>,
        /// Include the complete catalog assessment and sources for each plan.
        #[arg(long)]
        json: bool,
    },
    /// Compare purchased devices, employees or credits with a complete aggregate statement offline.
    Capacity(capacity::Options),
    /// Measure observed concurrent use in one standalone JetBrains License Vault Cloud CSV.
    JetbrainsUsage {
        /// Active users usage statistics, not the named license inventory or denials report.
        csv: PathBuf,
        /// Exact allocated_license value, not the IDE product name.
        #[arg(long)]
        license: String,
        /// First UTC day of the export.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        from: Date,
        /// Last completed UTC day of the export, inclusive.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        through: Date,
        /// Actual export time with offset, required for any blank used_to.
        #[arg(long, value_name = "TIMESTAMP")]
        exported_at: Option<jiff::Timestamp>,
        /// Print aggregate JSON without names or individual timestamps.
        #[arg(long)]
        json: bool,
    },
    /// Check one profile's settings or rehearse all scheduled audit inputs offline.
    #[command(group(clap::ArgGroup::new("pin").args(["show_mapped_pin", "expect_mapped_pin", "show_ownership_pin", "expect_ownership_pin"]).requires("all").conflicts_with("profile")))]
    Check {
        /// Local profile key. Checks settings without opening inventories.
        #[arg(required_unless_present = "all", conflicts_with_all = ["all", "expect_date", "expect_scope", "expect_counts", "require_ownership"])]
        profile: Option<String>,
        /// Check all saved inventories and dependencies. Exit 3 if blocked. No report written.
        #[arg(long)]
        all: bool,
        /// Require all inventories to match this fresh UTC date, just like audit --scheduled.
        #[arg(long, requires = "all", value_name = "YYYY-MM-DD", value_parser = parse_date)]
        expect_date: Option<Date>,
        /// Compare all application/workspace pairs with a trusted full portfolio summary.
        #[arg(long, requires = "all", value_name = "JSON")]
        expect_scope: Option<PathBuf>,
        /// With --expect-scope, also match audited, excluded and quarantined counts per subscription.
        #[arg(long, requires_all = ["all", "expect_scope"])]
        expect_counts: bool,
        /// Require independent grants for every mapped assignment, including protected users.
        #[arg(long, requires = "all")]
        require_ownership: bool,
        /// Show one profile's private assignment pin only if the entire schedule is ready.
        #[arg(
            long,
            requires = "all",
            conflicts_with = "profile",
            value_name = "PROFILE"
        )]
        show_roster_pin: Option<String>,
        /// Show a private SHA-256 for the complete mapped assignment set. Requires accounts and stable user IDs. Excludes Figma.
        #[arg(long)]
        show_mapped_pin: bool,
        /// Require a match with an independently reviewed mapped assignment set. Excludes Figma.
        #[arg(long, value_name = "SHA256")]
        expect_mapped_pin: Option<String>,
        /// Show a private SHA-256 for mapped assignments, directory or bound-flat grants and required provider bindings. Excludes Figma.
        #[arg(long)]
        show_ownership_pin: bool,
        /// Match reviewed mapped assignments, grants and required provider bindings. Implies --require-ownership.
        #[arg(long, value_name = "SHA256")]
        expect_ownership_pin: Option<String>,
        /// Show a private SHA-256 for all Figma assignments and protections. Requires saved directories.
        #[arg(long, requires = "all", conflicts_with_all = ["profile", "expect_figma_pin"])]
        show_figma_pin: bool,
        /// Match reviewed Figma assignments and protections, independently of any mapped pin.
        #[arg(
            long,
            requires = "all",
            conflicts_with = "profile",
            value_name = "SHA256"
        )]
        expect_figma_pin: Option<String>,
        /// Show a private SHA-256 for all profile settings, Figma policies and shared agreements.
        #[arg(long, requires = "all", conflicts_with_all = ["profile", "expect_settings_pin"])]
        show_settings_pin: bool,
        /// Require reviewed settings without pinning daily evidence or inventory dates.
        #[arg(
            long,
            requires = "all",
            conflicts_with = "profile",
            value_name = "SHA256"
        )]
        expect_settings_pin: Option<String>,
        /// Save a private signals-v2 specification with subscription IDs and tier-specific signals.
        #[arg(long, requires = "profile", conflicts_with_all = ["all", "json"], value_name = "JSON")]
        collector_spec: Option<PathBuf>,
        /// Print source requirements for one profile, or input status by key with --all.
        #[arg(long)]
        json: bool,
    },
    /// Validate a completed inventory offline and copy it into the profile's trusted inbox.
    Deliver(portfolio::delivery::Options),
    /// Inspect external activity CSV formats without opening a workspace.
    CollectorFormats {
        /// Print the versioned layouts and activity field rules as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Inspect the offline assignment connector format or save a blank CSV header.
    GrantFormats {
        /// Show input columns and manual routing rules as JSON.
        #[arg(long, conflicts_with = "template")]
        json: bool,
        /// File to prepare: flat, bound-flat, assignments, memberships, group-links, access-checks or observations.
        #[arg(long, requires = "out")]
        template: Option<String>,
        /// New private .csv file, without any personal data or prefilled answers.
        #[arg(long, requires = "template")]
        out: Option<PathBuf>,
    },
    /// Compare two offline connector outputs from the same snapshot. Exit 3 on drift.
    CompareConnector(Box<CompareConnector>),
    /// Check a signals-v2 request or response without a profile or full roster.
    CheckCollector(Box<CheckCollector>),
    /// Check assignment exports offline without a profile or roster. Exit 3 for blockers or drift.
    CheckGrants(Box<grants::Preflight>),
    /// Compare two saved Entra or Okta assignment reports offline. Exit 3 on drift.
    CompareProvider(Box<grants::CompareProvider>),
    /// Collect direct Okta app users with okta.apps.read. Only --out or --deliver contacts Okta.
    OktaUsers(directory_reader::Options),
    /// Collect direct Entra app roles with Graph read access. Only --out or --deliver contacts Graph.
    EntraRoles(directory_reader::Options),
    /// Collect Microsoft 365 E3/E5 license inventory, not usage. Only --out contacts Graph.
    MicrosoftLicenses(suite_reader::Options),
    /// Compare a mapped inventory with independent grant evidence. Exit 3 for unresolved assignments.
    Ownership {
        /// Local profile key with a configured grant source.
        #[arg(required_unless_present = "all")]
        profile: Option<String>,
        /// Check every mapped profile and flag missing sources. Figma is separate.
        #[arg(long, conflicts_with_all = ["profile", "csv", "as_of"])]
        all: bool,
        /// Override the saved inventory for this comparison only.
        #[arg(long, requires = "as_of")]
        csv: Option<PathBuf>,
        /// UTC date of the override inventory and grant exports.
        #[arg(long, requires = "csv", value_parser = parse_date)]
        as_of: Option<Date>,
        /// Print aggregate route and discrepancy counts without personal identifiers.
        #[arg(long)]
        json: bool,
        /// Include CSV record numbers for unresolved assignments (header is 1). No identities.
        #[arg(long)]
        show_records: bool,
        /// Cross-check reconciled direct user grants against a reviewed role map and saved Graph export.
        #[arg(long, num_args = 2, value_names = ["MAP_TOML", "REPORT_JSON"], action = clap::ArgAction::Set,
            requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        entra_roles: Vec<PathBuf>,
        /// Cross-check static Entra assignment groups, their app roles and all direct members.
        #[arg(long, num_args = 2, value_names = ["MAP_TOML", "REPORT_JSON"], action = clap::ArgAction::Set,
            requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        entra_groups: Vec<PathBuf>,
        /// Cross-check direct Okta users, linked app accounts and one mapped profile attribute.
        #[arg(long, num_args = 2, value_names = ["MAP_TOML", "REPORT_JSON"], action = clap::ArgAction::Set,
            requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        okta_users: Vec<PathBuf>,
        /// Cross-check dedicated Okta assignment groups, members and linked app accounts.
        #[arg(long, num_args = 2, value_names = ["MAP_TOML", "REPORT_JSON"], action = clap::ArgAction::Set,
            requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        okta_groups: Vec<PathBuf>,
        /// Diagnose the pinned map and report configured in this profile's direct_check.
        #[arg(long, requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        saved_direct: bool,
        /// Diagnose the pinned map and Entra or Okta report in this profile's group_check.
        #[arg(long, requires = "profile", group = "comparison", conflicts_with_all = ["all", "show_records"])]
        saved_groups: bool,
    },
    /// Update a saved subscription in a terminal, retaining a private backup.
    Edit {
        /// Local profile key.
        profile: String,
    },
    /// Store a read-only application token using the OS credential manager.
    Login {
        /// Local profile key.
        profile: String,
    },
    /// Forget a local application credential.
    Logout {
        /// Local profile key.
        profile: String,
    },
    /// Write a header-only assignment CSV without reading inventory or credentials.
    Roster {
        /// Local mapped profile key.
        profile: String,
        /// mapped, signals-v1, signals-v2, api or a native report format listed by app check.
        #[arg(long, default_value = "mapped")]
        source: String,
        /// New private .csv file.
        #[arg(long)]
        out: PathBuf,
    },
    /// Create a private, blank collector CSV from a trusted assignment roster.
    Template {
        /// Profile, roster, date and reporting period.
        #[command(flatten)]
        source: ImportSource,
        /// Use signals-v2 to bind the report to the current activity mapping.
        #[arg(long, default_value = "signals-v1", value_parser = collector_format)]
        format: SourceKind,
        /// New private output CSV.
        #[arg(long)]
        out: PathBuf,
    },
    /// Reconcile an offline license or activity report with a trusted inventory.
    #[command(group(clap::ArgGroup::new("destination").args(["out", "check_only", "verify", "audit", "deliver"]).required(true)))]
    Import {
        /// Profile, roster, date and reporting period.
        #[command(flatten)]
        source: ImportSource,
        /// Native license or activity report, or a completed external collector template.
        #[arg(long, value_enum, default_value = "graph")]
        format: ImportFormat,
        /// CSV or JSON report for this roster and date. Each input and the joined CSV must fit within 64 MiB.
        #[arg(long)]
        report: PathBuf,
        /// With microsoft-licenses only, join a same-day Microsoft 365 active user detail CSV.
        #[arg(long, value_name = "CSV")]
        graph_usage: Option<PathBuf>,
        /// Check the join and mapped columns in memory without saving a CSV.
        #[arg(long)]
        check_only: bool,
        /// Rebuild the import offline and require an exact match to a saved CSV. No writes.
        #[arg(long, value_name = "CSV", conflicts_with = "population")]
        verify: Option<PathBuf>,
        /// Audit the joined inventory with this profile's dependencies and pricing. Totals only, no file.
        #[arg(long, conflicts_with = "population")]
        audit: bool,
        /// Validate the joined inventory and publish it directly to this profile's saved inbox.
        #[arg(long, conflicts_with = "show_roster_pin")]
        deliver: bool,
        /// Optional roster checks for --check-only or --deliver.
        #[command(flatten)]
        population: Population,
        /// New private output CSV.
        #[arg(long, conflicts_with = "population")]
        out: Option<PathBuf>,
    },
    /// Read live activity and add a dated signal to a trusted assignment CSV.
    #[command(group(clap::ArgGroup::new("destination").args(["out", "check_only", "audit", "deliver"]).required(true)))]
    #[command(group(clap::ArgGroup::new("report_input").args(["require_report", "google_licenses"])))]
    Fetch {
        /// Local profile key.
        profile: String,
        /// Trusted inventory up to 64 MiB with stable user_id values. Live ClickUp and Zendesk reads send those IDs to the vendor.
        #[arg(long)]
        roster: PathBuf,
        /// UTC inventory date (today, yesterday for Zoom or Slack Enterprise+, a completed day for Claude or Gong, or the Microsoft Copilot refresh date).
        #[arg(long,value_parser=parse_date)]
        as_of: Date,
        /// Require the reader to agree with this original native report. See `app check PROFILE`.
        #[arg(long, value_name = "FILE", requires = "period")]
        require_report: Option<PathBuf>,
        /// Local Workspace Licensing pages only. Live fetch sends each roster ID to Google Directory and produces a native edition CSV.
        #[arg(long, value_name = "FILE", requires = "period")]
        google_licenses: Option<PathBuf>,
        /// Actual coverage days for --require-report or --google-licenses.
        #[arg(long, value_name = "DAYS", requires = "report_input")]
        period: Option<u32>,
        /// Check the roster and any required report offline. No credential access, vendor request or output file.
        #[arg(long)]
        check_only: bool,
        /// Read the vendor API and audit the result in memory. Totals only, no file.
        #[arg(long, conflicts_with = "population")]
        audit: bool,
        /// Read the vendor API and publish the validated inventory to this profile's saved inbox.
        #[arg(long, conflicts_with = "show_roster_pin")]
        deliver: bool,
        /// Optional roster checks for --check-only or --deliver.
        #[command(flatten)]
        population: Population,
        /// New private enriched CSV. Never overwrites input.
        #[arg(long, conflicts_with = "population")]
        out: Option<PathBuf>,
    },
    /// Create a local profile. Use --config to reference an existing Figma policy.
    Add(Box<AddProfile>),
    /// List configured profiles in seatwise.d without opening inventories.
    List {
        /// Show saved sources and eligible collection methods for a combined audit.
        #[arg(long, conflicts_with = "scheduled")]
        setup: bool,
        /// Plan UTC dates and collection methods for today's scheduled audit. Exit 3 on date conflicts.
        #[arg(long)]
        scheduled: bool,
        /// Also require this inventory date across all profiles.
        #[arg(long, requires = "scheduled", conflicts_with = "setup", value_name = "YYYY-MM-DD", value_parser = parse_date)]
        expect_date: Option<Date>,
        /// Print the private plan as JSON. Defaults to --setup.
        #[arg(long)]
        json: bool,
    },
}

/// Input contract for a local vendor or collector report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ImportFormat {
    /// Microsoft 365, Teams or licensed Microsoft 365 Copilot usage detail.
    Graph,
    /// ChatGPT Enterprise or Edu Date Range workspace user report.
    Chatgpt,
    /// Notion Enterprise user activity report for a completed UTC range.
    Notion,
    /// Atlassian Cloud directory export with app access and role.
    Atlassian,
    /// Box User Details report for all managed accounts.
    Box,
    /// GitHub Copilot organization activity report, not usage metrics.
    GithubCopilot,
    /// GitHub.com Enterprise licenses CSV. Activity comes from the roster.
    GithubLicenses,
    /// Apollo Organization users JSON. Paid status and activity come from the roster.
    ApolloUsers,
    /// Greenhouse Recruiting Harvest v3 users JSON. Activity comes from the roster.
    GreenhouseUsers,
    /// Datadog Incident Response Seats v2 JSON. Supply duty and incident dates separately.
    DatadogSeats,
    /// Lever users and successful sign-ins JSON (Audit Events add-on). Supply recruiting work separately.
    LeverActivity,
    /// Lever active users JSON without Audit Events. Supply both activity dates separately.
    LeverUsers,
    /// Marketo Engage users JSON. Roles, allowance and activity come from the roster.
    MarketoUsers,
    /// Lucid Suite subscription, grants and users JSON. Activity comes from the roster.
    LucidLicenses,
    /// Microsoft 365 E3/E5 SKU and user assignment JSON. Optionally add --graph-usage.
    MicrosoftLicenses,
    /// LinkedIn Admin Center Sales Navigator licenses CSV. Activity comes from the roster.
    NavigatorLicenses,
    /// Slack team.billableInfo pages for self-service plans. Activity comes from the roster.
    SlackBilling,
    /// Slack Enterprise+ organization member metadata and activity JSON.
    SlackActivity,
    /// Redacted JetBrains Account v1 named licenses JSON with independent IDE work.
    JetbrainsLicenses,
    /// Intercom v2.19 redacted teammate list and successful login pages.
    Intercom,
    /// Canva Enterprise Admin API List users JSON with activity and login dates.
    Canva,
    /// Docusign eSignature User Activity CSV with Sender User ID.
    Docusign,
    /// Salesforce active User SOQL export for base-license review.
    Salesforce,
    /// Outreach REST v2 unlocked users JSON for seat review.
    Outreach,
    /// ClickUp Enterprise Workspace seats and Get User JSON for member review.
    Clickup,
    /// Redacted Cursor Enterprise daily usage JSON with all users and days.
    Cursor,
    /// Redacted Airtable Enterprise Scale enterprise and users JSON.
    Airtable,
    /// Redacted Asana Audit Log API login pages for eligible organizations.
    Asana,
    /// Postman Enterprise team-scoped Active users Analytics JSON pages.
    Postman,
    /// Minimized Claude Enterprise Analytics JSON for a single-tier organization.
    Claude,
    /// Zendesk Show Many Users JSON for paid agent seat review.
    Zendesk,
    /// Docker Business Desktop Insights CSV for assigned product licenses.
    Docker,
    /// Google Reports API activity JSON for Gemini in Workspace apps.
    Gemini,
    /// Redacted Google Workspace license pages, Directory users and optional service events JSON.
    GoogleWorkspace,
    /// Webex Control Hub user management CSV for one Suite site.
    Webex,
    /// Smartsheet Seat type report for current paid Members.
    Smartsheet,
    /// External activity dates with exact account, user and entitlement matching.
    SignalsV1,
    /// External dates bound to the profile's activity mapping and per-tier requirements.
    SignalsV2,
}

fn collector_format(value: &str) -> std::result::Result<SourceKind, &'static str> {
    match value {
        apps::collector::FORMAT => Ok(SourceKind::Collector),
        apps::collector::BOUND_FORMAT => Ok(SourceKind::BoundCollector),
        _ => Err("use signals-v1 or signals-v2"),
    }
}

impl ImportFormat {
    fn kind(self) -> SourceKind {
        SourceKind::Native(match self {
            Self::SignalsV1 => return SourceKind::Collector,
            Self::SignalsV2 => return SourceKind::BoundCollector,
            Self::Graph => NativeReport::Graph,
            Self::Chatgpt => NativeReport::Chatgpt,
            Self::Notion => NativeReport::Notion,
            Self::Atlassian => NativeReport::Atlassian,
            Self::Box => NativeReport::Box,
            Self::GithubCopilot => NativeReport::GithubCopilot,
            Self::GithubLicenses => NativeReport::GithubLicenses,
            Self::ApolloUsers => NativeReport::ApolloUsers,
            Self::GreenhouseUsers => NativeReport::GreenhouseUsers,
            Self::DatadogSeats => NativeReport::DatadogSeats,
            Self::LeverActivity => NativeReport::LeverActivity,
            Self::LeverUsers => NativeReport::LeverUsers,
            Self::MarketoUsers => NativeReport::MarketoUsers,
            Self::LucidLicenses => NativeReport::LucidLicenses,
            Self::MicrosoftLicenses => NativeReport::MicrosoftLicenses,
            Self::NavigatorLicenses => NativeReport::NavigatorLicenses,
            Self::SlackBilling => NativeReport::SlackBilling,
            Self::SlackActivity => NativeReport::SlackActivity,
            Self::JetbrainsLicenses => NativeReport::JetbrainsLicenses,
            Self::Intercom => NativeReport::Intercom,
            Self::Canva => NativeReport::Canva,
            Self::Docusign => NativeReport::Docusign,
            Self::Salesforce => NativeReport::Salesforce,
            Self::Outreach => NativeReport::Outreach,
            Self::Clickup => NativeReport::Clickup,
            Self::Cursor => NativeReport::Cursor,
            Self::Airtable => NativeReport::Airtable,
            Self::Asana => NativeReport::Asana,
            Self::Postman => NativeReport::Postman,
            Self::Claude => NativeReport::Claude,
            Self::Zendesk => NativeReport::Zendesk,
            Self::Docker => NativeReport::Docker,
            Self::Gemini => NativeReport::Gemini,
            Self::GoogleWorkspace => NativeReport::GoogleWorkspace,
            Self::Webex => NativeReport::Webex,
            Self::Smartsheet => NativeReport::Smartsheet,
        })
    }
}

// Keep help on the variants: import and template share these arguments.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct ImportSource {
    /// Mapped application profile key.
    profile: String,
    /// Trusted roster up to 64 MiB without the activity columns supplied by the report.
    #[arg(long)]
    roster: PathBuf,
    /// UTC roster date matching the export, report refresh date or period end.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Actual activity coverage in days. See `app check PROFILE` for accepted periods.
    #[arg(long)]
    period: u32,
}

/// Offline collector-side preflight, separate from the owner's import.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(
    clap::ArgGroup::new("check_target")
        .args(["request_only", "report"])
        .required(true)
))]
pub struct CheckCollector {
    /// Original collector_spec JSON.
    #[arg(long)]
    spec: PathBuf,
    /// Specification digest confirmed independently with the owner.
    #[arg(long, value_name = "SHA256")]
    spec_sha256: String,
    /// Original blank signals-v2 CSV, not a full roster.
    #[arg(long)]
    template: PathBuf,
    /// Blank template digest confirmed independently with the owner.
    #[arg(long, value_name = "SHA256")]
    template_sha256: String,
    /// Check both original exports before collecting any dates.
    #[arg(long)]
    request_only: bool,
    /// Completed signals-v2 CSV to check against both original exports.
    #[arg(long)]
    report: Option<PathBuf>,
    /// Agreed UTC inventory date.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Agreed days of continuous coverage.
    #[arg(long)]
    period: u32,
    /// Print aggregate assignment and field counts only.
    #[arg(long)]
    json: bool,
}

impl CheckCollector {
    fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        use super::managed::read_artifact;
        if self.as_of > crate::people::today() {
            return Err("use a non-future export date".into());
        }
        let spec = read_artifact(&self.spec, "collector specification", 1)?;
        let template = read_artifact(&self.template, "blank collector template", 64)?;
        let exchange = apps::collector::Exchange {
            spec: &spec,
            spec_sha256: &self.spec_sha256,
            template: &template,
            template_sha256: &self.template_sha256,
        };
        let report = match (self.request_only, &self.report) {
            (true, None) => {
                let counts = exchange.request(self.as_of, self.period)?.summary();
                if self.json {
                    writeln!(ui.out, "{}", serde_json::to_string(&counts)?)?;
                } else {
                    writeln!(
                        ui.out,
                        "signals-v2 request | assignments: {} | ordinary fields: {} | premium fields: {} | bundled fields: {}\nNo dates collected. Confirm the source and permissions independently.",
                        counts.assignments,
                        counts.ordinary_fields,
                        counts.premium_fields,
                        counts.bundled_fields
                    )?;
                }
                return Ok(());
            }
            (false, Some(path)) => path,
            _ => return Err("choose --request-only or --report CSV".into()),
        };
        let result = exchange.check(
            &read_artifact(report, "collector response", 64)?,
            self.as_of,
            self.period,
        )?;
        if self.json {
            writeln!(ui.out, "{}", serde_json::to_string(&result)?)?;
        } else {
            writeln!(
                ui.out,
                "signals-v2 | assignments: {} | dated fields: {} | unknown fields: {}\nFile check only. The owner must still import against the original roster.",
                result.assignments, result.dated_fields, result.unknown_fields
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CompareConnector {
    /// Mapped profile key. Only its settings are read.
    profile: String,
    /// signals-v1, signals-v2, signals-v1-to-v2 (v1 reference, v2 candidate), a native format from app check, api (saved app fetch CSVs), native-to-api (vendor report vs saved app fetch CSV), microsoft-usage, bound-flat or directory.
    #[arg(long)]
    format: String,
    /// Original trusted assignment roster, common to both outputs.
    #[arg(long)]
    roster: PathBuf,
    /// Only for microsoft-usage: shared Microsoft 365 E3/E5 licensing JSON for both Graph CSVs.
    #[arg(
        long,
        value_name = "JSON",
        required_if_eq("format", apps::graph::SUITE_USAGE),
        requires = "period"
    )]
    licenses: Option<PathBuf>,
    /// Independently checked file, or a folder for directory grants.
    #[arg(long)]
    reference: PathBuf,
    /// Candidate file, or a separate folder for directory grants.
    #[arg(long)]
    candidate: PathBuf,
    /// Actual UTC export date for both outputs.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Actual report coverage days, including for native-to-api. Omit for grants and api.
    #[arg(
        long,
        required_if_eq("format", apps::ConnectorComparison::NATIVE_TO_API)
    )]
    period: Option<u32>,
    /// Show a pin for the reviewed reference, roster, policy and shared evidence.
    #[arg(long, conflicts_with_all = ["expect_reference_pin", "show_comparison_pin", "expect_comparison_pin"])]
    show_reference_pin: bool,
    /// Require the original reference pin. Only the candidate may change.
    #[arg(long, value_name = "SHA256")]
    expect_reference_pin: Option<String>,
    /// Freeze both exports and the findings, including any reader coverage.
    #[arg(long, conflicts_with = "expect_comparison_pin")]
    show_comparison_pin: bool,
    /// Require the exact frozen comparison. Reproduced differences still exit 3.
    #[arg(long, value_name = "SHA256")]
    expect_comparison_pin: Option<String>,
    /// Include date coverage and protection differences in JSON for api or native-to-api.
    #[arg(long, requires = "json")]
    reader_coverage: bool,
    /// Print only aggregate comparison JSON.
    #[arg(long)]
    json: bool,
}

impl CompareConnector {
    fn exact(&self) -> bool {
        self.show_comparison_pin || self.expect_comparison_pin.is_some()
    }

    fn read_directory(
        path: &Path,
        inputs: &[apps::grants::schema::Input],
    ) -> Result<BTreeMap<&'static str, Vec<u8>>> {
        let path: PathBuf = path.components().collect();
        if !path.symlink_metadata()?.is_dir() {
            return Err("expected an export directory, not a file or link".into());
        }
        let mut files = BTreeMap::new();
        let mut total = 0;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let input = inputs
                .iter()
                .find(|i| entry.file_name() == format!("{}.csv", i.key).as_str())
                .ok_or("unexpected directory entry; include only configured grant CSVs")?;
            if !entry.file_type()?.is_file() {
                return Err("directory exports must be regular files, not links".into());
            }
            let bytes = super::managed::read_artifact(&entry.path(), "directory export", 64)?;
            total += bytes.len();
            if total > 64 * 1024 * 1024 {
                return Err("each directory export set must fit within 64 MiB".into());
            }
            files.insert(input.key, bytes);
        }
        Ok(files)
    }

    fn run(&self, ui: &mut Terminal<'_>, profile: &Profile) -> Result<ExitCode> {
        use super::managed::read_artifact;
        use apps::{ConnectorExports, grants::schema};

        if self.as_of > crate::people::today() {
            return Err("use a non-future export date".into());
        }
        if self.reader_coverage
            && self.format != SourceKind::Api.key()
            && self.format != apps::ConnectorComparison::NATIVE_TO_API
        {
            return Err("--reader-coverage requires --format api or native-to-api".into());
        }
        if self.licenses.is_some() != (self.format == apps::graph::SUITE_USAGE) {
            return Err("use --licenses only with --format microsoft-usage".into());
        }
        if self.period.is_some() && self.format == schema::DIRECTORY {
            return Err("omit --period for grant comparisons".into());
        }
        if self.reference.canonicalize()? == self.candidate.canonicalize()? {
            return Err("provide separate reference and candidate paths".into());
        }
        let roster = read_artifact(&self.roster, "trusted roster", 64)?;
        let (reference_dir, candidate_dir);
        let (reference, candidate, licenses);
        let exports = if self.format == schema::DIRECTORY {
            let inputs = profile.directory_inputs()?;
            reference_dir = Self::read_directory(&self.reference, &inputs)?;
            candidate_dir = Self::read_directory(&self.candidate, &inputs)?;
            ConnectorExports::Directory {
                reference: &reference_dir,
                candidate: &candidate_dir,
            }
        } else {
            licenses = self
                .licenses
                .as_ref()
                .map(|path| read_artifact(path, "Microsoft 365 license export", 64))
                .transpose()?;
            reference = read_artifact(&self.reference, "reference export", 64)?;
            candidate = read_artifact(&self.candidate, "candidate export", 64)?;
            ConnectorExports::Files {
                format: &self.format,
                period: self.period,
                licenses: licenses.as_deref(),
                reference: &reference,
                candidate: &candidate,
            }
        };
        if self.exact() || self.show_reference_pin || self.expect_reference_pin.is_some() {
            let evidence = exports.evidence(
                profile,
                &roster,
                self.as_of,
                self.expect_reference_pin.as_deref(),
                self.expect_comparison_pin.as_deref(),
            )?;
            self.display(
                ui,
                &evidence.replay.comparison,
                Some(&evidence),
                evidence.reader_coverage,
            )
        } else {
            let (comparison, coverage) = exports.compare(profile, &roster, self.as_of)?;
            self.display(ui, &comparison, None, coverage)
        }
    }

    fn display(
        &self,
        ui: &mut Terminal<'_>,
        result: &apps::ConnectorComparison,
        evidence: Option<&apps::ConnectorEvidence>,
        coverage: Option<apps::ReaderCoverage>,
    ) -> Result<ExitCode> {
        use apps::ConnectorComparison;
        if self.json {
            let mut report = match evidence {
                Some(e) if self.exact() => e.json(),
                Some(e) => e.replay.json(),
                None => result.json(),
            };
            if self.reader_coverage && !self.exact() {
                report["version"] = 3.into();
                report["reader_coverage"] =
                    serde_json::to_value(coverage.ok_or("expected reader coverage")?)?;
            }
            writeln!(ui.out, "{report}")?;
        } else {
            match *result {
                ConnectorComparison::Report {
                    format,
                    assignments,
                    changed_assignments,
                } => {
                    let context = if format == ConnectorComparison::NATIVE_TO_API {
                        "between native report and saved reader output"
                    } else if format == roster_key(SourceKind::Api) {
                        "in saved reader output"
                    } else {
                        "after import"
                    };
                    writeln!(
                        ui.out,
                        "{format} | {assignments} assignments | {changed_assignments} changed {context}"
                    )?;
                }
                ConnectorComparison::BoundFlat {
                    assignments,
                    changed_authorities,
                    candidate_reconciled,
                }
                | ConnectorComparison::Directory {
                    assignments,
                    changed_authorities,
                    candidate_reconciled,
                } => {
                    writeln!(
                        ui.out,
                        "{} | {assignments} assignments | {changed_authorities} changed authorities | candidate reconciled: {candidate_reconciled}",
                        self.format
                    )?;
                }
            }
            if let Some(c) = coverage {
                writeln!(
                    ui.out,
                    "Activity dates: {} same, {} different, {} reference only, {} candidate only, {} unknown on both.\nProtection changes: {} (may overlap date differences).",
                    c.same_date,
                    c.different_dates,
                    c.reference_only,
                    c.candidate_only,
                    c.both_unknown,
                    c.protection_changes
                )?;
                if c.both_unknown > 0 {
                    writeln!(ui.out, "Matching blanks do not establish inactivity.")?;
                }
            }
            if let Some(evidence) = evidence {
                let replay = &evidence.replay;
                let status = if replay.reference_checked {
                    "matched"
                } else if evidence.comparison_checked {
                    "within reproduced comparison"
                } else {
                    "captured, verify separately"
                };
                writeln!(ui.out, "Reference pin ({status}): {}", replay.reference_pin)?;
                writeln!(ui.out, "Candidate SHA-256: {}", replay.candidate_sha256)?;
                if self.exact() {
                    let status = if evidence.comparison_checked {
                        "reproduced"
                    } else {
                        "captured, verify separately"
                    };
                    writeln!(
                        ui.out,
                        "Comparison pin ({status}): {}",
                        evidence.comparison_pin
                    )?;
                }
            }
            if self.exact() {
                writeln!(
                    ui.out,
                    "The comparison pin covers both exports and the findings. No files or licenses changed."
                )?;
            } else {
                writeln!(
                    ui.out,
                    "Compared normalized evidence only. No files or licenses changed."
                )?;
            }
            if self.format == apps::collector::UPGRADE {
                writeln!(
                    ui.out,
                    "Check the meaning of each date separately. The v1 report has no mapping digest."
                )?;
            }
        }
        Ok(if result.matches() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AddProfile {
    /// Application catalog key.
    application: String,
    /// Unique lowercase profile key. Defaults to the application key.
    #[arg(long)]
    name: Option<String>,
    /// Non-secret workspace key. Defaults to the profile key.
    #[arg(long)]
    workspace: Option<String>,
    /// Tenant ID for binding activity files or explicitly requested API reads.
    #[arg(long)]
    account: Option<String>,
    /// Production Salesforce My Domain label only (no suffix or URL). Omit for offline use.
    #[arg(long, requires = "account")]
    salesforce_domain: Option<String>,
    /// Default export. Provide a new file and date together to override it at audit time.
    #[arg(long, requires = "as_of", conflicts_with = "inbox")]
    csv: Option<PathBuf>,
    /// UTC date of the saved export.
    #[arg(long, requires = "csv", value_parser = parse_date)]
    as_of: Option<Date>,
    /// Trusted directory of dated exports.
    #[arg(long)]
    inbox: Option<PathBuf>,
    /// Require today or yesterday (UTC) for scheduled audits. By default either qualifies.
    #[arg(long, value_parser = parse_scheduled_day, value_name = "today|yesterday")]
    scheduled_day: Option<ScheduledDay>,
    /// Require a complete same-day CSV of verified Figma identities for every audit.
    #[arg(long, value_name = "CSV")]
    figma_directory: Option<PathBuf>,
    /// Require a saved Figma Activity Logs extract through the People export day.
    #[arg(long, requires = "figma_directory", value_name = "JSON")]
    figma_activity: Option<PathBuf>,
    /// Subscription key for a mapped application.
    #[arg(long)]
    plan: Option<String>,
    /// Declared administrator or identity route. Never enables writes.
    #[arg(long, long_help = crate::apps::evidence::Owner::CHOICES)]
    owner: Option<String>,
    #[command(flatten)]
    grant_files: grants::GrantFiles,
    /// Read grants and access checks from DIR/YYYY-MM-DD/ using bare key.csv filenames.
    #[arg(long, value_name = "DIR")]
    grant_inbox: Option<PathBuf>,
    /// Dated, per-user impact checks for manual access-loss proposals. Requires grants.
    #[arg(long)]
    access_checks: Option<PathBuf>,
    /// Map the roster email column (default: email).
    #[arg(long)]
    email_column: Option<String>,
    /// Map the roster entitlement key (default: license).
    #[arg(long)]
    license_column: Option<String>,
    /// Map the true/false protection flag (default: protected).
    #[arg(long)]
    protected_column: Option<String>,
    /// Map the assignment date (default: assigned_on).
    #[arg(long)]
    assigned_column: Option<String>,
    /// Last-use date column, repeat for each qualifying signal.
    #[arg(long)]
    signal: Vec<String>,
    /// Default inactivity window in days for a mapped application (default: 90).
    #[arg(long, value_parser = clap::value_parser!(u32).range(30..=730))]
    days: Option<u32>,
    /// Override a configured activity window, e.g. last_hosted=120. Repeat per column.
    #[arg(long, value_name = "COLUMN=DAYS")]
    signal_days: Vec<String>,
    /// Use the catalog's suggested manual rules and exact normalized headers.
    #[arg(long, conflicts_with = "signal", requires = "coverage_days")]
    recommended: bool,
    /// Use Zoom's optional host-report periods instead of exact hosting dates.
    #[arg(long, requires_all = ["recommended", "account"])]
    host_periods: bool,
    /// Shortest verified coverage of all configured activity signals, in days.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    coverage_days: Option<u32>,
}

fn parse_scheduled_day(value: &str) -> std::result::Result<ScheduledDay, &'static str> {
    match value {
        "today" => Ok(ScheduledDay::Today),
        "yesterday" => Ok(ScheduledDay::Yesterday),
        _ => Err("choose today or yesterday (UTC)"),
    }
}

fn path(key: &str) -> Result<PathBuf> {
    if !apps::valid_key(key) {
        return Err(
            "use a lowercase profile key (letters, digits and hyphens, starting with a letter)"
                .into(),
        );
    }
    Ok(Path::new(ROOT).join(format!("{key}.toml")))
}

pub(super) fn load(key: &str) -> Result<Profile> {
    let file = path(key)?;
    let text = crate::artifact::read_settings(&file)
        .map_err(|e| format!("cannot read profile {key}: {e}; see `seatwise app list`"))?;
    parse_profile(key, &text)
}

fn encode_settings(value: &impl Serialize) -> Result<String> {
    let text = toml::to_string_pretty(value)?;
    crate::artifact::check_settings_size(text.as_bytes())?;
    Ok(text)
}

fn parse_profile(key: &str, text: &str) -> Result<Profile> {
    Ok(Profile::parse(key, text)?)
}

fn profile_keys(root: &Path) -> Result<Vec<String>> {
    let mut entries = Vec::new();
    if root.try_exists()? {
        for item in fs::read_dir(root)? {
            let file = item?.path();
            if file.extension().is_some_and(|e| e == "toml") {
                let key = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|key| apps::valid_key(key))
                    .ok_or("invalid profile filename")?;
                entries.push(key.to_owned());
            }
        }
    }
    entries.sort();
    Ok(entries)
}

fn profiles() -> Result<Vec<(String, Profile)>> {
    profile_keys(Path::new(ROOT))?
        .into_iter()
        .map(|key| load(&key).map(|profile| (key, profile)))
        .collect()
}

impl Agreements {
    fn read() -> Result<Self> {
        Self::read_in(Path::new(ROOT))
    }

    fn read_in(root: &Path) -> Result<Self> {
        let mut book = Self::default();
        let dir = root.join("agreements");
        if !dir.try_exists()? {
            return Ok(book);
        }
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            if !path.extension().is_some_and(|e| e == "toml") {
                continue;
            }
            let key = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|k| apps::valid_key(k))
                .ok_or("invalid agreement filename")?;
            let text = crate::artifact::read_settings(&path)
                .map_err(|e| format!("cannot read agreement {key}: {e}"))?;
            book.insert(key, &text)?;
        }
        Ok(book)
    }
}

fn billing_profiles() -> Result<Bindings> {
    Ok(Agreements::read()?.bind(profiles()?.into_iter().collect())?)
}

type Source<'a> = (Option<&'a Path>, Option<Date>, Option<&'a Path>);

pub(super) fn source<'a>(
    profile: Option<&'a Profile>,
    csv: Option<&'a Path>,
    date: Option<Date>,
    inbox: Option<&'a Path>,
) -> Result<Source<'a>> {
    if let Some(p) = profile {
        if csv.is_none() && date.is_none() && inbox.is_none() {
            return Ok((
                p.csv.as_deref(),
                p.as_of.as_deref().map(parse_date).transpose()?,
                p.inbox.as_deref(),
            ));
        }
        if csv.is_some() != date.is_some() {
            return Err("override the profile with both a CSV and --as-of or with --inbox".into());
        }
    }
    Ok((csv, date, inbox))
}

fn figma_config(path: &Path, account: Option<&str>) -> Result<crate::Config> {
    let config = load_config(path)?;
    figma_tenant(&config, account)?;
    Ok(config)
}

pub(super) fn with_figma_evidence(
    profile: &Profile,
    config: crate::Config,
    date: Date,
) -> Result<crate::Config> {
    let Some(path) = &profile.figma_directory else {
        return Ok(config);
    };
    let directory = super::managed::read_artifact(path, "saved Figma directory", 64)?;
    let activity = profile
        .figma_activity
        .as_deref()
        .map(|path| super::managed::read_artifact(path, "saved Figma activity", 16))
        .transpose()?;
    Ok(config.with_profile_evidence(&directory, activity.as_deref(), date)?)
}

fn profile_config(profile: &Profile, path: &Path) -> Result<crate::Config> {
    let config = figma_config(path, profile.account.as_deref())?;
    profile.check_figma_activity(&config)?;
    Ok(config)
}

fn save(
    ui: &mut Terminal<'_>,
    key: &str,
    profile: &Profile,
    required_import: Option<NativeReport>,
) -> Result<()> {
    let app = profile.validate()?;
    let file = path(key)?;
    if let Some(config) = &profile.config {
        profile_config(profile, config)?;
    }
    let needs_inventory = profile.inventory_source().is_none();
    let sources = (needs_inventory && profile.policy.is_some())
        .then(|| profile.sources())
        .transpose()?;
    let text = encode_settings(profile)?;
    fs::create_dir_all(ROOT)?;
    write_private_file(&file, "profile", |mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })?;
    if let Some(format) = required_import {
        writeln!(ui.out, "Added {} as {key}.", app.name)?;
        writeln!(
            ui.out,
            "For combined audits, use native {} imports for every edition, with the same UTC date and distinct users. Choose 13 to prepare evidence or :setup to check all sources.",
            format.key()
        )?;
        return Ok(());
    }
    if profile.inbox.is_some() {
        writeln!(
            ui.out,
            "Added {} as {key}. Use a dedicated private inbox.",
            app.name
        )?;
        writeln!(
            ui.out,
            "If no fresh export has arrived, prepare a complete {} outside the inbox and use `seatwise app deliver {key} --csv inventory.csv --as-of YYYY-MM-DD`.",
            if profile.policy.is_some() {
                "mapped inventory"
            } else {
                "Figma People CSV"
            }
        )?;
        writeln!(
            ui.out,
            "After delivery, check scheduled inputs with `seatwise app check --all`. Run `seatwise audit --app {key}`."
        )?;
        return Ok(());
    }
    if !needs_inventory {
        writeln!(
            ui.out,
            "Added {} as {key}. Run `seatwise audit --app {key}`.",
            app.name
        )?;
        return Ok(());
    }
    writeln!(ui.out, "Added {} as {key}. No inventory saved.", app.name)?;
    if let (Some(sources), Some(policy)) = (sources, &profile.policy) {
        if policy.licenses.is_empty() {
            writeln!(
                ui.out,
                "No license rules. Unmapped assignments need review."
            )?;
        }
        match check_reader(app, profile, policy) {
            Ok(()) => writeln!(
                ui.out,
                "Check the required columns and dates: `seatwise app check {key}`."
            )?,
            Err(reason) => writeln!(
                ui.out,
                "Reader unavailable: {reason}. Use the offline sources below."
            )?,
        }
        if let Some(mapped) = sources.iter().find(|s| s.kind == SourceKind::Mapped) {
            if can_export_roster(mapped) {
                writeln!(
                    ui.out,
                    "Blank mapped CSV: `seatwise app roster {key} --out inventory.csv`. Fill one row per assignment."
                )?;
            } else {
                writeln!(
                    ui.out,
                    "Rename formula-like mapped headers before exporting a roster."
                )?;
            }
        }
        let reports = sources
            .iter()
            .filter(|s| !matches!(s.kind, SourceKind::Mapped | SourceKind::Api))
            .map(|s| roster_key(s.kind))
            .collect::<Vec<_>>();
        if !reports.is_empty() {
            writeln!(
                ui.out,
                "File imports with a trusted roster: {}. Use `seatwise app import --help` for options.",
                reports.join(", ")
            )?;
        }
        if sources.iter().any(|s| s.kind == SourceKind::Api) {
            writeln!(
                ui.out,
                "Optional API reader: check the roster offline with `seatwise app fetch {key} --roster roster.csv --as-of YYYY-MM-DD --check-only`."
            )?;
        }
        if ui.input.is_some() && sources.iter().any(can_export_roster) {
            writeln!(
                ui.out,
                "For a source-specific roster, choose 13, enter {key}, then choose 5."
            )?;
        }
    } else {
        writeln!(
            ui.out,
            "Use the Figma admin People CSV and its UTC export date."
        )?;
    }
    writeln!(
        ui.out,
        "With a complete inventory: `{}`.",
        dated_audit(Some(key))
    )?;
    Ok(())
}

pub(super) fn dated_audit(key: Option<&str>) -> String {
    match key {
        Some(key) => format!("seatwise audit --app {key} inventory.csv --as-of YYYY-MM-DD"),
        None => "seatwise audit <CSV> --as-of YYYY-MM-DD".into(),
    }
}

fn matches_query(app: &apps::Application, q: &str) -> bool {
    app.id.contains(q)
        || app.name.to_ascii_lowercase().contains(q)
        || app.category.to_ascii_lowercase().contains(q)
}

fn catalog(ui: &mut Terminal<'_>, query: &str, plan: &str, json: bool) -> Result<()> {
    let q = query.to_ascii_lowercase();
    let matches: Vec<_> = CATALOG.iter().filter(|a| matches_query(a, &q)).collect();
    if matches.is_empty() {
        return Err("no matching application".into());
    }
    if json {
        let applications: Vec<_> = matches
            .iter()
            .map(|app| {
                let mut data = plan_metadata(app, plan);
                data["provisioning"] = json!(app.provisioning(plan));
                data["capabilities"] = json!(app.capabilities(plan));
                data
            })
            .collect();
        writeln!(
            ui.out,
            "{}",
            json!({"version":apps::CATALOG_VERSION,"plan":plan,"applications":applications})
        )?;
        return Ok(());
    }
    for app in matches {
        writeln!(
            ui.out,
            "{} ({}) / {}\n  {}\n  {}\n  {}",
            app.name,
            app.id,
            app.category,
            app.activity,
            app.actions,
            app.evidence_source(plan)
        )?;
        describe(ui, app, &app.capabilities(plan))?;
        let access = app.provisioning(plan);
        writeln!(ui.out, "  {:?}: {}", access.status, access.note)?;
        if let Some(url) = access
            .source
            .filter(|url| *url != app.evidence_source(plan))
        {
            writeln!(ui.out, "  {url}")?;
        }
        if !app.signals.is_empty() && app.fixed_signals(plan).is_none() {
            writeln!(
                ui.out,
                "  Suggested date columns: {}",
                app.signals.join(", ")
            )?;
        }
    }
    Ok(())
}

fn pricing_label(models: &[crate::config::BillingModel], both: &'static str) -> &'static str {
    use crate::config::BillingModel::{PerAssignment, Prepaid};
    match models {
        [] => "none",
        [Prepaid] => "prepaid",
        [PerAssignment] => "per_assignment",
        _ => both,
    }
}

fn supplied_dates(dates: &apps::NativeActivity) -> String {
    if dates.supplied.is_empty() {
        "no activity dates".to_owned()
    } else {
        dates.supplied.join(", ")
    }
}

fn activity_notes(c: &apps::Capabilities) -> Vec<String> {
    let mut notes = Vec::new();
    if let (Some(format), Some(dates)) = (c.native_format, &c.native_activity) {
        let mut note = format!("{} supplies {}", format.key(), supplied_dates(dates));
        if !dates.roster_activity.is_empty() {
            note.push_str(&format!("; roster: {}", dates.roster_activity.join(", ")));
        }
        notes.push(note);
        if let Some(alternative) = c.inventory_alternative {
            let independent = [dates.supplied, dates.roster_activity].concat();
            notes.push(format!(
                "{} supplies no activity dates; roster: {}",
                alternative.key(),
                independent.join(", ")
            ));
        }
        if !dates.supplemental.is_empty() {
            let source = match format {
                NativeReport::MicrosoftLicenses => "--graph-usage",
                NativeReport::GoogleWorkspace => "service_events (positive evidence only)",
                _ => "supplement",
            };
            notes.push(format!(
                "Optional {source}: {}",
                dates.supplemental.join(", ")
            ));
        }
    }
    if let Some(signal) = c.api_signal {
        notes.push(format!(
            "app fetch supplies {signal} only; include independent activity on the roster"
        ));
    }
    notes
}

fn plan_metadata(app: &apps::Application, plan: &str) -> serde_json::Value {
    let mut data = json!(app);
    data["source"] = json!(app.evidence_source(plan));
    data["signals"] = json!(app.fixed_signals(plan).unwrap_or(app.signals));
    data
}

fn rule_label(app: &apps::Application, c: &apps::Capabilities) -> &'static str {
    match &c.manual_policy {
        None if c.capacity.is_some() => "Quantities",
        None if app.collection == apps::Collection::Capacity => "No meter",
        None if c.audit == apps::Support::Unsupported => "No export",
        None if c.changes == apps::Support::Conditional => "Seat pilot",
        None => "Seat review",
        Some(policy) if policy.operator_defined => "Custom",
        Some(_) if c.changes == apps::Support::Manual => "Manual",
        Some(policy)
            if policy
                .options
                .iter()
                .any(|o| o.action == evidence::Action::Review) =>
        {
            "Review only"
        }
        Some(_) => "Keep only",
    }
}

fn inspect_plan(
    ui: &mut Terminal<'_>,
    app: &apps::Application,
    row: apps::PlanAssessment,
) -> Result<()> {
    let plan = row.plan;
    let c = row.capabilities;
    writeln!(ui.out, "{} / {plan} | {}", app.name, rule_label(app, &c))?;
    if plan == "unknown" {
        writeln!(
            ui.out,
            "No edition declared. Verify coverage and permissions independently."
        )?;
    }
    describe(ui, app, &c)?;
    if c.fixed_signals.is_none() && !app.signals.is_empty() {
        writeln!(
            ui.out,
            "  Suggested date columns: {}",
            app.signals.join(", ")
        )?;
    }
    writeln!(ui.out, "Product notes: {}\n{}", app.activity, app.actions)?;
    let source = app.evidence_source(plan);
    writeln!(ui.out, "  Evidence source: {source}")?;
    if app.collection != apps::Collection::Capacity {
        let vendor = row.provisioning;
        writeln!(
            ui.out,
            "  Vendor provisioning ({:?}): {}",
            vendor.status, vendor.note
        )?;
        if let Some(url) = vendor.source.filter(|url| *url != source) {
            writeln!(ui.out, "  Provisioning source: {url}")?;
        }
        writeln!(
            ui.out,
            "  Confirm the plan and assignment owner separately. No changes authorized."
        )?;
    }
    Ok(())
}

fn browse_plans(ui: &mut Terminal<'_>, app: &apps::Application) -> Result<()> {
    compare_plans(ui, app)?;
    writeln!(ui.out, "Source: {}", app.source)?;
    loop {
        let key = ui
            .prompt("Plan key to inspect, or unknown (Enter to return):")?
            .to_ascii_lowercase();
        if key.is_empty() {
            return Ok(());
        }
        if let Some(row) = app.plan(&key) {
            inspect_plan(ui, app, row)?;
        } else {
            writeln!(ui.out, "Choose a listed key or unknown.")?;
        }
    }
}

fn compare_plans(ui: &mut Terminal<'_>, app: &apps::Application) -> Result<()> {
    writeln!(ui.out, "{} / {}\n{}", app.name, app.id, app.activity)?;
    if app.collection == apps::Collection::Capacity {
        for row in app.plans() {
            if let Some(meter) = row.capabilities.capacity {
                writeln!(ui.out, "  {}: {}", row.plan, capacity::requirements(meter))?;
            }
        }
        writeln!(ui.out, "{}", app.actions)?;
        return capacity::hint(ui, app);
    }
    if app.plan_keys().is_empty() {
        writeln!(
            ui.out,
            "No edition keys listed. Showing the undeclared-plan fallback only."
        )?;
    }
    let width = app
        .plan_keys()
        .iter()
        .map(|key| key.len())
        .max()
        .unwrap_or(0)
        .max("unknown".len());
    let import_width = app
        .plans()
        .filter_map(|row| row.capabilities.native_format)
        .map(|format| format.key().len())
        .max()
        .unwrap_or(0)
        .max(14);
    writeln!(
        ui.out,
        "{:width$}  {:import_width$} {:11} {:11} {:11} Pricing",
        "Plan", "Report", "Live API", "Vendor", "Rules"
    )?;
    let mut notes = BTreeMap::<_, Vec<_>>::new();
    let mut custom = false;
    for row in app.plans() {
        let c = row.capabilities;
        let import = match (app.collection, row.plan, c.native_format) {
            (apps::Collection::People, "organization" | "enterprise", _) => "People CSV".to_owned(),
            (apps::Collection::People, "unknown", _) => "Unknown".to_owned(),
            (_, _, Some(format)) => format.key().to_owned(),
            _ => format!("{:?}", c.activity_import),
        };
        for note in activity_notes(&c) {
            notes.entry(("Dates", note)).or_default().push(row.plan);
        }
        custom |= c.manual_policy.as_ref().is_some_and(|p| p.operator_defined);
        writeln!(
            ui.out,
            "{:width$}  {:import_width$} {:11} {:11} {:11} {}",
            row.plan,
            import,
            format!("{:?}", c.activity_api),
            format!("{:?}", row.provisioning.status),
            rule_label(app, &c),
            pricing_label(c.pricing_models, "both")
        )?;
        notes
            .entry(("Vendor", row.provisioning.note.to_owned()))
            .or_default()
            .push(row.plan);
        if let Some(access) = c.read_access {
            notes
                .entry(("Evidence", access.to_owned()))
                .or_default()
                .push(row.plan);
        }
        if let Some(sku) = c.native_sku {
            notes
                .entry(("SKU", sku.to_owned()))
                .or_default()
                .push(row.plan);
        }
    }
    if app.id == "github" {
        writeln!(
            ui.out,
            "Import checks license inventory only. Supply activity separately, not a dormant flag."
        )?;
    } else if app.id == "microsoft-365" {
        writeln!(
            ui.out,
            "microsoft-licenses checks SKU assignments. Add --graph-usage for four service dates; supply other suite use independently."
        )?;
    } else if app.id == "lucidchart" {
        writeln!(
            ui.out,
            "Import checks inventory only. Supply independent paid work dates for both Lucidchart and Lucidspark."
        )?;
    } else if app.id == "claude" {
        writeln!(
            ui.out,
            "Choose enterprise-usage only for single-tier Enterprise seats. Supply dated use, not spend. Legacy or mixed tiers use mapped evidence."
        )?;
    } else if app.id == "datadog" {
        writeln!(
            ui.out,
            "Seats v2 confirms bundle assignments, not activity. Protect on-call duties even when no pages were received."
        )?;
    } else if app.id == "greenhouse" {
        writeln!(
            ui.out,
            "Harvest checks identities, not activity. Usage counts can omit jobs and are not last-use dates."
        )?;
    } else if app.id == "lever" {
        writeln!(
            ui.out,
            "Without the Audit Events add-on, use lever-users to check active roles only. Verify recruiting work independently."
        )?;
    } else if app.id == "lastpass" {
        writeln!(
            ui.out,
            "Teams covers up to 50 users. Count only staged or invited seats that consume a license. Never supply a vault export."
        )?;
    } else if app.id == "marketo" {
        writeln!(
            ui.out,
            "Import checks user identities and API-only status, not activity. Supply successful human sign-ins and work dates separately."
        )?;
    } else if app.id == "servicenow" {
        writeln!(
            ui.out,
            "itsm-fulfiller identifies a meter, not an edition. Use active subscribed users after the daily refresh, not group totals or the full user table."
        )?;
    } else if app.id == "linkedin-recruiter" {
        writeln!(
            ui.out,
            "Only standard Recruiter without Hiring Assistant, not Lite, Recruiter+ or staffing editions. Verify paid Searcher use, not Active days."
        )?;
    } else if app.id == "linkedin-sales-navigator" {
        writeln!(
            ui.out,
            "Import checks license inventory only. Supply dated Sales Navigator work, not Days Active."
        )?;
    } else if app.id == "slack" {
        writeln!(
            ui.out,
            "slack-billing checks periodic eligibility only. slack-activity checks Enterprise+ message reads or posts, not workspace access logs."
        )?;
    } else if app.id == "intercom" {
        writeln!(
            ui.out,
            "Import checks teammate inventory and successful logins, not Full-seat work."
        )?;
    } else if app.id == "jetbrains" {
        writeln!(
            ui.out,
            "Import checks named license assignments and last contact, not IDE work or pooled usage."
        )?;
    }
    for ((topic, note), plans) in notes {
        if plans.len() == app.plan_keys().len() + 1 {
            writeln!(ui.out, "{topic}: {note}")?;
        } else {
            writeln!(ui.out, "{topic} ({}): {note}", plans.join(", "))?;
        }
    }
    if app.collection != apps::Collection::People {
        writeln!(
            ui.out,
            "Run `app check PROFILE` for eligible mapped CSV and collector sources. No automated changes."
        )?;
    }
    if custom {
        writeln!(
            ui.out,
            "Custom rules are operator-defined, not verified vendor actions."
        )?;
    }
    writeln!(
        ui.out,
        "Pricing lists local models only (both = prepaid or per_assignment)."
    )?;
    writeln!(ui.out, "{}", app.actions)?;
    writeln!(
        ui.out,
        "For prerequisites and rules: seatwise app plans {} --plan PLAN",
        app.id
    )?;
    Ok(())
}

fn describe(ui: &mut Terminal<'_>, app: &apps::Application, c: &apps::Capabilities) -> Result<()> {
    if app.collection == apps::Collection::Capacity {
        writeln!(ui.out, "  Known meters: {}", c.plan_keys.join(", "))?;
        if let Some(meter) = c.capacity {
            writeln!(ui.out, "  {}", capacity::requirements(meter))?;
        } else {
            writeln!(
                ui.out,
                "  Select a listed meter before comparing quantities."
            )?;
        }
        return capacity::hint(ui, app);
    }
    if app.collection == apps::Collection::People {
        if c.audit == apps::Support::Unsupported {
            writeln!(
                ui.out,
                "  This plan lacks the People CSV required for a Figma audit."
            )?;
            return Ok(());
        }
        writeln!(
            ui.out,
            "  Seatwise: People CSV required | supplemental Activity Logs API {:?} | changes {:?}",
            c.activity_api, c.changes
        )?;
    } else {
        writeln!(
            ui.out,
            "  Seatwise: inventory {:?} | activity import {:?} | activity API {:?} | changes {:?}",
            c.inventory, c.activity_import, c.activity_api, c.changes
        )?;
    }
    if !c.plan_keys.is_empty() {
        writeln!(ui.out, "  Known plan keys: {}", c.plan_keys.join(", "))?;
    }
    let pricing = pricing_label(c.pricing_models, "prepaid or per_assignment");
    writeln!(ui.out, "  Local pricing models: {pricing}")?;
    if let Some(columns) = c.fixed_signals {
        writeln!(ui.out, "  Fixed activity columns: {}", columns.join(", "))?;
    }
    if c.collector_format.is_some() {
        writeln!(
            ui.out,
            "  External activity: compare signals-v1 and signals-v2 with `app collector-formats`; check eligibility with `app check PROFILE`"
        )?;
    }
    if let Some(format) = c.native_format {
        let key = format.key();
        writeln!(ui.out, "  Native report: `app import --format {key}`")?;
    }
    if let Some(format) = c.inventory_alternative {
        writeln!(
            ui.out,
            "  Inventory only: `app import --format {}`",
            format.key()
        )?;
    }
    for note in activity_notes(c) {
        writeln!(ui.out, "  Dates: {note}")?;
    }
    if let Some(sku) = c.native_sku {
        writeln!(ui.out, "  Required license SKU: {sku}")?;
    }
    if let Some(access) = c.read_access {
        let label = if c.activity_api == apps::Support::Conditional || c.inventory_reader.is_some()
        {
            "Reader prerequisites"
        } else {
            "Evidence notes (no live reader for this selection)"
        };
        writeln!(ui.out, "  {label}: {access}")?;
    }
    if let Some(preset) = c.preset {
        writeln!(ui.out, "  Optional policy: {preset}")?;
    }
    if let Some(policy) = &c.manual_policy {
        if policy.operator_defined {
            writeln!(
                ui.out,
                "  Manual rules: operator-defined, not verified vendor actions."
            )?;
        } else {
            let choices = policy
                .options
                .iter()
                .map(|option| {
                    let mut text = option.action.key().to_owned();
                    if let Some(license) = option.license {
                        text.push_str(&format!(" {license}"));
                    }
                    if let Some(target) = option.target {
                        text.push_str(&format!(" -> {target}"));
                    }
                    if option.access_loss {
                        text.push_str(" (access loss)");
                    }
                    text
                })
                .collect::<Vec<_>>();
            writeln!(ui.out, "  Manual rules: {}", choices.join(", "))?;
        }
    }
    Ok(())
}

fn native_import(format: NativeReport) -> ImportFormat {
    match format {
        NativeReport::Graph => ImportFormat::Graph,
        NativeReport::Chatgpt => ImportFormat::Chatgpt,
        NativeReport::Notion => ImportFormat::Notion,
        NativeReport::Atlassian => ImportFormat::Atlassian,
        NativeReport::Box => ImportFormat::Box,
        NativeReport::GithubCopilot => ImportFormat::GithubCopilot,
        NativeReport::GithubLicenses => ImportFormat::GithubLicenses,
        NativeReport::ApolloUsers => ImportFormat::ApolloUsers,
        NativeReport::GreenhouseUsers => ImportFormat::GreenhouseUsers,
        NativeReport::DatadogSeats => ImportFormat::DatadogSeats,
        NativeReport::LeverActivity => ImportFormat::LeverActivity,
        NativeReport::LeverUsers => ImportFormat::LeverUsers,
        NativeReport::MarketoUsers => ImportFormat::MarketoUsers,
        NativeReport::LucidLicenses => ImportFormat::LucidLicenses,
        NativeReport::MicrosoftLicenses => ImportFormat::MicrosoftLicenses,
        NativeReport::NavigatorLicenses => ImportFormat::NavigatorLicenses,
        NativeReport::SlackBilling => ImportFormat::SlackBilling,
        NativeReport::SlackActivity => ImportFormat::SlackActivity,
        NativeReport::JetbrainsLicenses => ImportFormat::JetbrainsLicenses,
        NativeReport::Intercom => ImportFormat::Intercom,
        NativeReport::Canva => ImportFormat::Canva,
        NativeReport::Docusign => ImportFormat::Docusign,
        NativeReport::Salesforce => ImportFormat::Salesforce,
        NativeReport::Outreach => ImportFormat::Outreach,
        NativeReport::Clickup => ImportFormat::Clickup,
        NativeReport::Cursor => ImportFormat::Cursor,
        NativeReport::Airtable => ImportFormat::Airtable,
        NativeReport::Asana => ImportFormat::Asana,
        NativeReport::Postman => ImportFormat::Postman,
        NativeReport::Claude => ImportFormat::Claude,
        NativeReport::Zendesk => ImportFormat::Zendesk,
        NativeReport::Docker => ImportFormat::Docker,
        NativeReport::Gemini => ImportFormat::Gemini,
        NativeReport::GoogleWorkspace => ImportFormat::GoogleWorkspace,
        NativeReport::Webex => ImportFormat::Webex,
        NativeReport::Smartsheet => ImportFormat::Smartsheet,
    }
}

fn warn_event_limit(ui: &mut Terminal<'_>, period: u32, window: u32) -> Result<()> {
    if period <= window {
        writeln!(
            ui.out,
            "  A {period}-day report cannot establish inactivity at a {window}-day cutoff. Missing events remain unknown."
        )?;
    }
    Ok(())
}

fn roster_key(kind: SourceKind) -> &'static str {
    kind.key()
}

fn can_export_roster(source: &apps::Source<'_>) -> bool {
    !source
        .roster
        .iter()
        .chain(&source.roster_activity)
        .any(|h| crate::formula_like(h))
}

fn write_roster(ui: &mut Terminal<'_>, source: &apps::Source<'_>, out: &Path) -> Result<()> {
    if !can_export_roster(source) {
        return Err("rename formula-like mapped headers before exporting a roster".into());
    }
    portfolio::delivery::check_export(out)?;
    let headers = source.roster.iter().chain(&source.roster_activity);
    write_csv_header(out, "assignment roster", headers.copied())?;
    writeln!(
        ui.out,
        "Blank {} roster saved. Fill one row per assignment from the complete inventory.",
        roster_key(source.kind)
    )?;
    if !source.roster.contains(&"user_id") {
        writeln!(
            ui.out,
            "Add a stable user_id column for linked add-ons or manual verification."
        )?;
    }
    Ok(())
}

fn write_csv_header<'a>(
    out: &Path,
    kind: &str,
    headers: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    if !out.extension().is_some_and(|e| e == "csv") {
        return Err(format!("use a new .csv path for the {kind}").into());
    }
    write_private_file(out, kind, |file| {
        let mut csv = csv::Writer::from_writer(file);
        csv.write_record(headers)?;
        csv.flush()?;
        csv.get_ref().sync_all()?;
        Ok(())
    })
}

fn source_label(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Mapped => "Mapped CSV",
        SourceKind::Collector => "External collector (--format signals-v1)",
        SourceKind::BoundCollector => {
            "External collector with a checked activity mapping (--format signals-v2)"
        }
        SourceKind::Native(NativeReport::Graph) => "Offline Graph CSV import (--format graph)",
        SourceKind::Native(NativeReport::MicrosoftLicenses) => {
            "Microsoft 365 SKU and assignment JSON (--format microsoft-licenses, not usage)"
        }
        SourceKind::Native(NativeReport::Chatgpt) => "ChatGPT user report (--format chatgpt)",
        SourceKind::Native(NativeReport::Notion) => "Notion member report (--format notion)",
        SourceKind::Native(NativeReport::Atlassian) => "Cloud directory (--format atlassian)",
        SourceKind::Native(NativeReport::Box) => "Box User Details (--format box)",
        SourceKind::Native(NativeReport::Outreach) => {
            "Outreach unlocked users JSON (--format outreach, one seat per user, review only)"
        }
        SourceKind::Native(NativeReport::Asana) => {
            "Redacted Asana login pages (--format asana, independent organization work required)"
        }
        SourceKind::Native(NativeReport::Intercom) => {
            "Redacted Intercom teammates and successful logins (--format intercom, independent Full-seat work required)"
        }
        SourceKind::Native(NativeReport::Canva) => {
            "Canva Enterprise users JSON (--format canva, separate paid roster required)"
        }
        SourceKind::Native(NativeReport::Docusign) => {
            "Docusign User Activity CSV (--format docusign, independent account work required)"
        }
        SourceKind::Native(NativeReport::Postman) => {
            "Postman Enterprise Active users JSON (--format postman, one team, independent work required)"
        }
        SourceKind::Native(NativeReport::Claude) => {
            "Claude Enterprise Analytics JSON (--format claude, per-user range, independent other use)"
        }
        SourceKind::Native(NativeReport::Airtable) => {
            "Airtable Enterprise Scale JSON (--format airtable, redacted non-Hub snapshot and separate paid work)"
        }
        SourceKind::Native(NativeReport::Clickup) => {
            "ClickUp Enterprise Workspace seats and Get User JSON (--format clickup, review only)"
        }
        SourceKind::Native(NativeReport::Cursor) => {
            "Cursor daily usage JSON (--format cursor, all paginated members and independent paid work)"
        }
        SourceKind::Native(NativeReport::Zendesk) => {
            "Zendesk Show Many Users JSON (--format zendesk, paid agent seats, review only)"
        }
        SourceKind::Native(NativeReport::Docker) => {
            "Docker Business Desktop Insights CSV (--format docker, assigned product licenses only)"
        }
        SourceKind::Native(NativeReport::Gemini) => {
            "Gemini Workspace events JSON (--format gemini, AI Expanded Access review only)"
        }
        SourceKind::Native(NativeReport::GoogleWorkspace) => {
            "Workspace SKU and Directory JSON (--format google-workspace, review only)"
        }
        SourceKind::Native(NativeReport::Webex) => {
            "Webex Control Hub CSV (--format webex, site and email match, Suite review only)"
        }
        SourceKind::Native(NativeReport::Smartsheet) => {
            "Smartsheet Seat type report (--format smartsheet, paid Member review only)"
        }
        SourceKind::Native(NativeReport::Salesforce) => {
            "Salesforce active users (--format salesforce, one base license per user, review only)"
        }
        SourceKind::Native(NativeReport::GithubCopilot) => {
            "GitHub Copilot organization activity (--format github-copilot)"
        }
        SourceKind::Native(NativeReport::GithubLicenses) => {
            "GitHub.com Enterprise license inventory (--format github-licenses, independent activity required)"
        }
        SourceKind::Native(NativeReport::ApolloUsers) => {
            "Apollo Organization user identities (--format apollo-users, independent paid roster and activity required)"
        }
        SourceKind::Native(NativeReport::DatadogSeats) => {
            "Datadog Incident Response assignments (--format datadog-seats, independent on-call and incident activity required)"
        }
        SourceKind::Native(NativeReport::GreenhouseUsers) => {
            "Greenhouse Recruiting active users (--format greenhouse-users, independent permissions and work dates required)"
        }
        SourceKind::Native(NativeReport::LeverActivity) => {
            "Lever active users and successful sign-ins (--format lever-activity, Audit Events add-on required)"
        }
        SourceKind::Native(NativeReport::LeverUsers) => {
            "Lever active users and roles only (--format lever-users, no Audit Events needed)"
        }
        SourceKind::Native(NativeReport::MarketoUsers) => {
            "Marketo Engage users and API-only flags (--format marketo-users, independent roster and work dates required)"
        }
        SourceKind::Native(NativeReport::LucidLicenses) => {
            "Lucid Suite license inventory (--format lucid-licenses, independent work dates required)"
        }
        SourceKind::Native(NativeReport::NavigatorLicenses) => {
            "LinkedIn Admin Center license inventory (--format navigator-licenses, independent Sales Navigator work required)"
        }
        SourceKind::Native(NativeReport::SlackBilling) => {
            "Slack Fair Billing eligibility (--format slack-billing, not usage or invoice amounts)"
        }
        SourceKind::Native(NativeReport::SlackActivity) => {
            "Slack Enterprise+ members (--format slack-activity, reads or posts, not billing)"
        }
        SourceKind::Native(NativeReport::JetbrainsLicenses) => {
            "JetBrains Account assigned licenses (--format jetbrains-licenses, independent IDE work required)"
        }
        SourceKind::Api => "Optional reader (app fetch)",
    }
}

fn date_label(date: EvidenceDate) -> &'static str {
    match date {
        EvidenceDate::Export => "export date",
        EvidenceDate::Refresh => "report refresh date",
        EvidenceDate::PeriodEnd => "inclusive period end",
        EvidenceDate::CompletedDay => "completed day ending the report",
        EvidenceDate::Yesterday => "yesterday (last completed day)",
        EvidenceDate::Today => "today",
    }
}

fn show_source(ui: &mut Terminal<'_>, source: &apps::Source<'_>) -> Result<()> {
    let date = date_label(source.date);
    writeln!(ui.out, "{} | UTC {date}", source_label(source.kind))?;
    show_source_fields(ui, source)?;
    if let Some(command) = source.inventory_reader {
        writeln!(
            ui.out,
            "  Optional inventory only: app {command} PROFILE --roster CSV --check-only (today UTC). Only --out contacts Graph."
        )?;
    }
    if let Some(limit) = source.google_licenses_limit {
        show_google_licenses(ui, "PROFILE", limit)?;
    }
    if source.google_service_events.is_some() {
        writeln!(
            ui.out,
            "  Optional service_events in the JSON: Gmail first replies, primary Drive edits or creations, and internal Meet participation. Keep last_active independent. Missing events do not prove inactivity."
        )?;
    }
    Ok(())
}

fn show_source_fields(ui: &mut Terminal<'_>, source: &apps::Source<'_>) -> Result<()> {
    writeln!(ui.out, "  Roster: {}", source.roster.join(", "))?;
    if let Some(license) = source.license {
        writeln!(ui.out, "  One {license} assignment per user.")?;
    }
    if !source.roster_activity.is_empty() {
        writeln!(
            ui.out,
            "  Include activity on roster: {}",
            source.roster_activity.join(", ")
        )?;
    }
    if !source.supplied.is_empty() {
        writeln!(
            ui.out,
            "  Omit {} from roster; supplied separately.",
            source.supplied.join(", ")
        )?;
    }
    if let Some(periods) = &source.periods {
        let days = match periods {
            Periods::OneOf(values) => values
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(" or "),
            Periods::Range {
                minimum,
                maximum: Some(max),
            } => format!("{minimum}-{max}"),
            Periods::Range {
                minimum,
                maximum: None,
            } => format!("at least {minimum}"),
        };
        writeln!(ui.out, "  --period: {days} days of actual coverage.")?;
    }
    if !source.graph_usage_periods.is_empty() {
        let choices = source
            .graph_usage_periods
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(" or ");
        writeln!(
            ui.out,
            "  Optional --graph-usage CSV: --period {choices}. Match tenant and refresh date. Leave the four service dates blank or supply matching dates. Include last_other_use separately."
        )?;
        writeln!(
            ui.out,
            "  Compare two Graph CSVs: app compare-connector PROFILE --format microsoft-usage --licenses JSON"
        )?;
    }
    match source.history {
        ActivityHistory::OperatorDefined => {}
        ActivityHistory::LastSeen => writeln!(
            ui.out,
            "  Last-seen dates may predate the report period. Verify actual coverage."
        )?,
        ActivityHistory::PositiveIntervals {
            signal,
            window_days,
            period_days,
            interval_days,
        } => writeln!(
            ui.out,
            "  {signal}: {period_days} days in {interval_days}-day periods. A positive period is not an exact date. Periods crossing the {window_days}-day cutoff require review."
        )?,
        ActivityHistory::BoundedEvents {
            window_days,
            first_stale_period: Some(days),
            ..
        } => writeln!(
            ui.out,
            "  Only events inside the report count. Shortest supported period that can show use outside the {window_days}-day window: {days} days."
        )?,
        ActivityHistory::BoundedEvents {
            window_days,
            first_stale_period: None,
            ..
        } => writeln!(
            ui.out,
            "  This source cannot establish inactivity at a {window_days}-day cutoff. Missing events remain unknown."
        )?,
    }
    Ok(())
}

fn save_collector_spec(ui: &mut Terminal<'_>, profile: &Profile, out: &Path) -> Result<()> {
    if !out.extension().is_some_and(|e| e == "json") {
        return Err("use a new private .json file for the collector specification".into());
    }
    let (bytes, pin) = profile.collector_spec()?;
    write_private_file(out, "collector specification", |mut file| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Private signals-v2 specification saved. SHA-256: {pin}"
    )?;
    Ok(())
}

fn check_reader(
    app: &apps::Application,
    profile: &Profile,
    policy: &Policy,
) -> std::result::Result<(), &'static str> {
    if let Some(account) = profile
        .account
        .as_deref()
        .filter(|_| app.requires_reader(policy))
    {
        apps::usage::Adapter::for_policy(app.id, account, policy)?;
    }
    Ok(())
}

fn check(ui: &mut Terminal<'_>, key: &str, json: bool) -> Result<()> {
    let profile = load(key)?;
    let app = profile.validate()?;
    let shared = Agreements::read()?.resolve(&profile)?;
    for (name, link) in &profile.required_by {
        profile.dependent_policy(link, &load(name)?)?;
    }
    let config = profile
        .config
        .as_deref()
        .map(|path| profile_config(&profile, path))
        .transpose()?;
    let plan = profile
        .policy
        .as_ref()
        .map(|p| p.plan.as_str())
        .or_else(|| config.as_ref()?.figma_plan().map(|p| p.as_str()))
        .unwrap_or("unknown");
    let vendor = app.provisioning(plan);
    if !json {
        writeln!(ui.out, "Catalog capabilities for this plan:")?;
        describe(ui, app, &app.capabilities(plan))?;
        writeln!(
            ui.out,
            "{} | plan {plan} (declared)\n{}\n{:?}: {}\n{}",
            app.name, app.activity, vendor.status, vendor.note, app.actions
        )?;
    }
    let sources = profile
        .policy
        .as_ref()
        .map(|p| {
            check_reader(app, &profile, p)?;
            profile.sources()
        })
        .transpose()?;
    let dated_reports = profile
        .direct_check
        .as_ref()
        .or(profile.group_check.as_ref())
        .is_some_and(|c| c.report_inbox.is_some());
    if json {
        let policy = profile.policy.as_ref();
        let windows = policy.map(Policy::windows);
        let mut report = json!({
            "kind":"application_check", "version":1, "catalog_version":apps::CATALOG_VERSION,
            "inventory":profile.inventory_source(),
            "application":app.id, "collection":app.collection, "declared_plan":plan,
            "capabilities":app.capabilities(plan), "provisioning":vendor,
            "sources":sources, "window_days":windows, "coverage_days":policy.and_then(|p| p.coverage_days),
            "owner":policy.map(|p| p.owner), "rules":policy.map(|p| p.licenses.len()),
            "linked_addons":profile.required_by.len(),
        });
        if policy.is_some() {
            report["grant_inputs"] = grants::inputs(&profile);
        }
        if let Some(source) = sources.as_deref().and_then(apps::Source::reader_reference) {
            report["reader_reference"] = json!(roster_key(source.kind));
        }
        if let Some(day) = profile.scheduled_day {
            report["scheduled_day"] = json!(day);
        }
        if profile.scheduled_roster_sha256.is_some() {
            report["scheduled_roster_pinned"] = json!(true);
        }
        if profile.figma_directory.is_some() {
            report["figma_directory"] = json!(true);
            report["figma_activity"] = json!(profile.figma_activity.is_some());
        }
        if policy.is_some_and(|p| p.collector_spec_sha256.is_some()) {
            report["collector_pinned"] = json!(true);
        }
        if profile.direct_check.is_some() {
            report["direct_check"] = json!(true);
        }
        if profile.group_check.is_some() {
            report["group_check"] = json!(true);
        }
        if dated_reports {
            report["report_inbox"] = json!(true);
        }
        if profile.grant_inbox.is_some() {
            report["grant_inbox"] = json!(true);
        }
        if let Some(terms) = &shared {
            report["agreement_members"] = json!(terms.members.len());
        }
        if let Some(GrantSource::Directory {
            group_links, flat, ..
        }) = &profile.grants
        {
            if group_links.is_some() {
                report["group_links"] = json!(true);
            }
            if flat.is_some() {
                report["mixed_grants"] = json!(true);
            }
        }
        writeln!(ui.out, "{report}")?;
        return Ok(());
    }
    if let Some(day) = profile.scheduled_day {
        writeln!(ui.out, "Scheduled inventory: {day:?} (UTC) only.")?;
    }
    if profile.scheduled_roster_sha256.is_some() {
        writeln!(
            ui.out,
            "Deliveries and scheduled audits require a reviewed roster."
        )?;
    }
    if let (Some(p), Some(sources)) = (&profile.policy, sources) {
        if let Some(terms) = shared {
            writeln!(
                ui.out,
                "Shared agreement {} ({} members). Use `contracts list` to check all bindings.",
                terms.id,
                terms.members.len()
            )?;
        }
        writeln!(
            ui.out,
            "Owner: {:?} | {} rules | {} days | handoff limit {}",
            p.owner,
            p.licenses.len(),
            p.days,
            p.max_changes
        )?;
        for (column, days) in &p.signal_days {
            writeln!(ui.out, "  {column}: {days} days")?;
        }
        let source = match profile.grants {
            Some(GrantSource::Flat(FlatSource::Legacy(_))) => {
                "joined grant export (email matching only)"
            }
            Some(GrantSource::Flat(FlatSource::Bound { .. })) => "joined grant export (bound-flat)",
            Some(GrantSource::Directory {
                group_links: Some(_),
                ..
            }) => "directory assignments, effective memberships and nested group links",
            Some(GrantSource::Directory { .. }) => "directory assignments and memberships",
            None => "declaration only (no independent grant export)",
        };
        writeln!(ui.out, "Ownership evidence: {source}")?;
        if profile.grant_inbox.is_some() {
            writeln!(
                ui.out,
                "  Grant inbox: use the YYYY-MM-DD folder for the UTC inventory date, including any impact checks."
            )?;
        }
        if profile.direct_check.is_some() {
            writeln!(
                ui.out,
                "  Direct assignment check required: reviewed map and same-day {:?} report. Run `app ownership {key} --saved-direct` for counts.",
                p.owner
            )?;
        }
        if profile.group_check.is_some() {
            writeln!(
                ui.out,
                "  {:?} group check required: reviewed map and same-day group report. Run `app ownership {key} --saved-groups` for counts.",
                p.owner
            )?;
        }
        if dated_reports {
            writeln!(
                ui.out,
                "  Report inbox: assignments-YYYY-MM-DD.json for the inventory date (UTC)."
            )?;
        }
        if profile.grants.as_ref().is_some_and(GrantSource::bound) {
            writeln!(
                ui.out,
                "  Bound-flat grants require the exact application account and user_id."
            )?;
        }
        writeln!(
            ui.out,
            "Use `seatwise app grant-formats` for blank assignment exports."
        )?;
        if matches!(
            profile.grants,
            Some(GrantSource::Directory { flat: Some(_), .. })
        ) {
            writeln!(
                ui.out,
                "  Plus flat grants from separate authorities. Leave both directory fields blank for flat assignments."
            )?;
        }
        for (name, link) in &profile.required_by {
            writeln!(
                ui.out,
                "  {} required by {name} / {}. Audit both inventories for the same UTC date with matching user_id and email.",
                link.base, link.license
            )?;
        }
        if p.licenses.values().any(|r| r.inactive.access_risk())
            && (profile.access_checks.is_none() || p.coverage_days.is_none())
        {
            writeln!(
                ui.out,
                "Access loss stays review-only without coverage and dated grant and impact evidence."
            )?;
        }
        if p.coverage_days.is_some_and(|days| days < p.required_days()) {
            writeln!(
                ui.out,
                "Incomplete activity coverage. Affected proposals need review."
            )?;
        }
        if p.licenses.is_empty() {
            writeln!(
                ui.out,
                "No license rules. Unmapped assignments need review."
            )?;
        }
        writeln!(ui.out, "Available with this profile:")?;
        for source in &sources {
            show_source(ui, source)?;
            if !can_export_roster(source) {
                writeln!(
                    ui.out,
                    "  Rename formula-like mapped headers before exporting a roster."
                )?;
                continue;
            }
            writeln!(
                ui.out,
                "  Starter CSV: seatwise app roster {key} --source {} --out roster.csv",
                roster_key(source.kind)
            )?;
        }
        if let Some(source) = apps::Source::reader_reference(&sources) {
            let format = roster_key(source.kind);
            let period = if source.kind == SourceKind::Native(NativeReport::Claude) {
                "180"
            } else {
                "DAYS"
            };
            writeln!(
                ui.out,
                "Compare the {format} report with a saved app fetch CSV offline: seatwise app compare-connector {key} --format native-to-api. Use the {format} starter roster for both and supply --period for the report.\nTo require agreement during app fetch, add --require-report FILE --period {period}. Start with --check-only."
            )?;
        }
        if p.collector_spec_sha256.is_some() {
            writeln!(
                ui.out,
                "Only signals-v2 matching the reviewed tier mapping is accepted."
            )?;
        } else if !sources.iter().any(|s| s.kind == SourceKind::Collector) {
            writeln!(
                ui.out,
                "External collector unavailable: a date column conflicts with a signals-v1 header."
            )?;
        } else if !sources.iter().any(|s| s.kind == SourceKind::BoundCollector) {
            writeln!(
                ui.out,
                "Only signals-v1 is available for external collection. Rename the spec_sha256 activity column to use signals-v2."
            )?;
        }
        if sources.iter().any(|s| s.kind == SourceKind::BoundCollector) {
            writeln!(
                ui.out,
                "  Private tier mapping: seatwise app check {key} --collector-spec spec.json"
            )?;
        }
        if sources.iter().any(|s| s.kind == SourceKind::Api) {
            writeln!(
                ui.out,
                "Optional reader configured. Permissions and upstream ownership not verified."
            )?;
        } else if sources
            .iter()
            .any(|s| s.kind == SourceKind::Native(NativeReport::Claude))
        {
            writeln!(
                ui.out,
                "The Claude reader covers 180 days. Use an offline import for longer activity windows."
            )?;
        } else if profile.salesforce_domain.is_none()
            && sources
                .iter()
                .any(|s| s.kind == SourceKind::Native(NativeReport::Salesforce))
        {
            writeln!(
                ui.out,
                "Offline only. To enable Salesforce reads, verify My Domain and use `seatwise app edit {key}` setting 20."
            )?;
        } else {
            writeln!(ui.out, "No live reader configured.")?;
        }
        if p.collector_spec_sha256.is_none()
            && !sources
                .iter()
                .any(|s| matches!(s.kind, SourceKind::Native(_)))
        {
            let guidance = match app.id {
                "slack" if plan == "enterprise-plus" => {
                    "Slack member analytics requires a last_read_or_post window of at most 90 days. Use mapped evidence for longer windows."
                }
                "smartsheet" => {
                    "Smartsheet import requires an eligible plan, account binding and the Member activity and paid activity signals."
                }
                "webex" => {
                    "Webex import requires the suite plan, site label as account and catalog signals."
                }
                "gemini" => {
                    "Gemini imports require an eligible Workspace plan, a Google customer ID, catalog signals and at most 180 days of Workspace activity."
                }
                "claude" => {
                    "Claude imports require enterprise-usage, an organization UUID and a last_claude_activity window of at most 366 days. Otherwise use mapped evidence."
                }
                "google-workspace" => {
                    "Workspace JSON needs a listed edition, Google customer ID, last_login and last_active, and one keep or review rule named after the edition."
                }
                "outreach" => {
                    "Outreach users JSON and API reads require an account, catalog signals and only keep or review rules for standalone seats."
                }
                "asana" => {
                    "Asana login imports require Enterprise+ or Enterprise with Compliance Management and a login window of at most 90 days."
                }
                "postman" => {
                    "Postman imports require Enterprise with Organizations, one verified team and an activity window of at most 180 days."
                }
                "airtable" => {
                    "Airtable JSON requires Enterprise Scale and a verified non-Hub root account. Use mapped evidence for Business or Team."
                }
                "clickup" => {
                    "ClickUp JSON and API reads require Enterprise, a numeric Workspace ID and standard member roles. Use mapped evidence for Max."
                }
                "cursor" => {
                    "Cursor daily usage JSON requires Enterprise and a numeric team ID. Use mapped dates for teams-legacy or teams-x."
                }
                "zendesk" => {
                    "Zendesk agent imports and API reads require the suite or support plan family and the lowercase account subdomain."
                }
                "docker" => {
                    "Desktop Insights requires Business, the organization account, catalog signals and windows covered by at most three months of data."
                }
                "salesforce" => {
                    "Salesforce imports require a listed edition, 18-character organization ID, catalog signals and only keep or review rules for base licenses."
                }
                "intercom" => {
                    "Intercom imports need one paid workspace, its app ID and at most 365 completed UTC days of logins."
                }
                "canva" => {
                    "Canva imports need Enterprise, a verified organization label and windows of at most 270 days."
                }
                "lucidchart" => {
                    "Lucid imports require enterprise-suite, NUMBER-UUID and independent work dates for both products."
                }
                "docusign" => {
                    "Docusign imports require Standard or Business Pro, the API account GUID and independent last_other_work."
                }
                "github" => {
                    "GitHub license CSV needs cloud-personal or cloud-managed, the enterprise slug and independent last_enterprise_activity."
                }
                "linkedin-sales-navigator" => {
                    "Sales Navigator requires Advanced or Advanced Plus, the numeric contract ID and independent last_navigator_work."
                }
                "jetbrains" => {
                    "Named licenses require idea-ultimate, a numeric customer code and independent last_ide_work. Use app jetbrains-usage for License Vault instead."
                }
                "github-copilot" => {
                    "GitHub Copilot imports require Business or Enterprise, an organization login, catalog signals and at most 90 days of Copilot activity."
                }
                "box" => {
                    "Box User Details requires Business or above, a numeric enterprise ID and catalog signals. Otherwise use mapped CSV."
                }
                "jira" | "confluence" => {
                    "Atlassian import requires a known Cloud edition, site label as account and catalog signals. Otherwise use mapped CSV."
                }
                "notion" => {
                    "Notion import requires Enterprise, a lowercase workspace UUID, catalog signals and at most 365 days of page activity. Otherwise use mapped CSV."
                }
                "chatgpt-enterprise" => {
                    "ChatGPT import requires Enterprise or Edu, an account ID and catalog signals. Otherwise use mapped CSV."
                }
                _ if app.capabilities(plan).native_format == Some(NativeReport::Graph) => {
                    "Graph import requires the catalog signals and a window of at most 180 days. Use mapped CSV."
                }
                _ => "",
            };
            if !guidance.is_empty() {
                writeln!(ui.out, "{guidance}")?;
            }
        }
    } else {
        writeln!(
            ui.out,
            "Use the Figma People CSV workflow, not mapped imports."
        )?;
        if profile.figma_directory.is_some() {
            writeln!(
                ui.out,
                "Required: complete verified Figma directory for the People date."
            )?;
            if profile.figma_activity.is_some() {
                writeln!(
                    ui.out,
                    "Required: Activity Logs extract through the same UTC date."
                )?;
            }
        } else {
            writeln!(
                ui.out,
                "Use `seatwise app edit {key}` setting 3 to save independent Figma evidence."
            )?;
        }
    }
    if profile.inbox.is_some() {
        writeln!(
            ui.out,
            "Saved inbox. Use `seatwise app deliver {key} --csv FILE --as-of YYYY-MM-DD`."
        )?;
    } else if profile.csv.is_none() {
        writeln!(
            ui.out,
            "No saved source. Supply a dated CSV for each audit: `{}`.",
            dated_audit(Some(key))
        )?;
    }
    writeln!(ui.out, "Offline settings check only. No credentials read.")?;
    Ok(())
}

fn saved_policy(path: &Path) -> std::result::Result<crate::Config, &'static str> {
    crate::Config::load(path).map_err(|_| "cannot read or validate a saved Figma policy")
}

fn collection_plan(settings: &Bindings) -> Result<CollectionPlan<'_>> {
    Ok(CollectionPlan::from_profiles(settings, saved_policy)?)
}

fn show_google_licenses(ui: &mut Terminal<'_>, key: &str, limit: usize) -> Result<()> {
    writeln!(
        ui.out,
        "    Native edition: app fetch {key} --roster CSV --as-of YYYY-MM-DD --google-licenses FILE --period DAYS --check-only (today UTC, up to {limit} users). Use local Licensing pages without users or events. Live reads send each ID to Google Directory."
    )?;
    Ok(())
}

fn show_collection_days(
    ui: &mut Terminal<'_>,
    json: bool,
    expected: Option<Date>,
) -> Result<ExitCode> {
    let settings = billing_profiles()?;
    let calendar =
        collection_plan(&settings)?.calendar(&settings, crate::people::today(), expected)?;
    let conflicts = calendar.has_conflicts();
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&calendar)?)?;
    } else if calendar.profiles.is_empty() {
        list(ui, &[])?;
    } else {
        writeln!(
            ui.out,
            "Scheduled collection | {} UTC | Settings only. No evidence checked or collected.",
            calendar.run_date
        )?;
        if let Some(expected) = calendar.expected_date {
            writeln!(ui.out, "Required inventory date: {expected}")?;
        }
        for (key, row) in calendar.profiles {
            let day = match row.scheduled_day {
                Some(ScheduledDay::Today) => "today",
                Some(ScheduledDay::Yesterday) => "yesterday",
                None => "today or yesterday",
            };
            write!(ui.out, "{key} | {} | {day}", row.application)?;
            if let Some(group) = row.same_day_group {
                write!(ui.out, " | same-day group: {group}")?;
            }
            writeln!(ui.out)?;
            if let Some(days) = row.shared_invoice_dates {
                if days.is_empty() {
                    writeln!(
                        ui.out,
                        "  No common date for shared pricing. The invoice estimate will be unavailable."
                    )?;
                } else {
                    writeln!(ui.out, "  Shared invoice dates: {}", days.join(", "))?;
                }
            }
            if let Some(rule) = row.api_date {
                writeln!(ui.out, "  Activity reader requires: {}", date_label(rule))?;
            }
            if let Some(rule) = row.inventory_date {
                writeln!(ui.out, "  Inventory reader requires: {}", date_label(rule))?;
            }
            if row.dates.is_empty() {
                writeln!(
                    ui.out,
                    "  No common date. Check scheduled days (setting 17) and any required inventory date."
                )?;
            }
            for (date, options) in row.dates {
                writeln!(ui.out, "  {date} | files: {}", options.formats.join(", "))?;
                if let Some(reader) = options.inventory_reader {
                    writeln!(ui.out, "    Inventory only: app {reader} {key}")?;
                }
                if let Some(limit) = options.google_licenses_limit {
                    show_google_licenses(ui, key, limit)?;
                }
                if let Some(signal) = options.api_signal {
                    writeln!(ui.out, "    Activity: app fetch {key} supplies {signal}")?;
                }
            }
        }
        writeln!(
            ui.out,
            "Readers shown can target that date now, subject to permissions and report availability. Use `seatwise app check --all` after delivery."
        )?;
    }
    Ok(if conflicts {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    })
}

fn show_setup(ui: &mut Terminal<'_>, json: bool) -> Result<()> {
    let settings = billing_profiles()?;
    let plan = collection_plan(&settings)?;
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&plan)?)?;
        return Ok(());
    }
    if plan.profiles.is_empty() {
        return list(ui, &[]);
    }
    writeln!(
        ui.out,
        "Collection for a combined audit. Settings only; evidence and permissions not checked."
    )?;
    for (key, row) in plan.profiles {
        write!(ui.out, "{key} | {} | {} | ", row.application, row.plan)?;
        if let Some(mode) = row.figma_mode {
            write!(ui.out, "{mode}")?;
        } else if let Some(owner) = row.owner {
            write!(ui.out, "owner: {owner:?}")?;
        }
        writeln!(
            ui.out,
            " | inventory: {}",
            row.inventory.unwrap_or("not set")
        )?;
        if let Some(required) = row.required_import {
            let reason = if required == SourceKind::BoundCollector.key() {
                "pinned collector"
            } else {
                "multiple editions; use the same UTC day and disjoint holders"
            };
            writeln!(ui.out, "  Required import: {required} ({reason})")?;
        } else if row.figma_mode.is_some() {
            writeln!(ui.out, "  Figma People CSV")?;
        } else {
            writeln!(ui.out, "  File options: {}", row.formats.join(", "))?;
        }
        if let Some(reader) = row.inventory_reader {
            writeln!(
                ui.out,
                "  Inventory only: app {reader} {key} (activity required separately)"
            )?;
        }
        if let Some(limit) = row.google_licenses_limit {
            show_google_licenses(ui, key, limit)?;
        }
        if let Some(signal) = row.api_signal {
            writeln!(ui.out, "  Activity: app fetch {key} supplies {signal}")?;
        }
        if !row.grant_inputs.is_empty() {
            writeln!(
                ui.out,
                "  Assignment evidence: {}",
                row.grant_inputs.join(", ")
            )?;
        }
        if !row.supplements.is_empty() {
            writeln!(ui.out, "  Also required: {}", row.supplements.join(", "))?;
        }
        writeln!(
            ui.out,
            "  Pricing: {}{} | renewal: {}",
            pricing_label(row.billing.as_slice(), "both"),
            if row.shared_invoice {
                " (shared invoice)"
            } else {
                ""
            },
            if row.renewal { "configured" } else { "not set" },
        )?;
    }
    writeln!(
        ui.out,
        "Use `seatwise app check PROFILE` for individual requirements and `seatwise app check --all` to check saved inputs."
    )?;
    Ok(())
}

fn list(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<()> {
    if entries.is_empty() {
        writeln!(
            ui.out,
            "No profiles. Run `seatwise app add` with a catalog key."
        )?;
    }
    for (key, profile) in entries {
        if let Some(config) = &profile.config {
            let config = figma_config(config, profile.account.as_deref())?;
            writeln!(
                ui.out,
                "{key} | {} | {} | {} | {}",
                profile.application,
                profile.workspace,
                config.figma_plan().map_or("unknown", |p| p.as_str()),
                config.mode()
            )?;
        } else if let Some(p) = &profile.policy {
            writeln!(
                ui.out,
                "{key} | {} | {} | {} | owner: {:?}",
                profile.application, profile.workspace, p.plan, p.owner
            )?;
        }
    }
    Ok(())
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Path, menu: &AppMenu) -> Result<ExitCode> {
    let reader_profile = |key: &str| {
        load(key).map_err(|_| "cannot load application profile; check `seatwise app list`")
    };
    match &menu.command {
        Some(AppCommand::Replay(options)) => return options.run(ui),
        Some(AppCommand::GroupReview(options)) => options.run(ui),
        Some(AppCommand::DirectReview(options)) => options.run(ui),
        Some(AppCommand::CheckGroupOverlap(options)) => options.run(ui),
        Some(AppCommand::Submit(options)) => options.run(ui),
        Some(AppCommand::CheckSubmission(options)) => return options.run(ui),
        Some(AppCommand::History {
            files,
            dashboard,
            json,
            by_application,
        }) => portfolio::history(ui, files, dashboard.as_deref(), *json, *by_application),
        Some(AppCommand::Capacity(options)) => options.run(ui),
        Some(AppCommand::JetbrainsUsage {
            csv,
            license,
            from,
            through,
            exported_at,
            json,
        }) => jetbrains_usage(ui, csv, license, *from, *through, *exported_at, *json),
        Some(AppCommand::Check {
            profile,
            json,
            expect_date,
            expect_scope,
            expect_counts,
            require_ownership,
            show_roster_pin,
            show_mapped_pin,
            expect_mapped_pin,
            show_ownership_pin,
            expect_ownership_pin,
            show_figma_pin,
            expect_figma_pin,
            show_settings_pin,
            expect_settings_pin,
            collector_spec,
            ..
        }) => match (profile, collector_spec) {
            (Some(key), Some(path)) => save_collector_spec(ui, &load(key)?, path),
            (Some(key), None) => check(ui, key, *json),
            (None, Some(_)) => return Err("choose one profile for --collector-spec".into()),
            (None, None) if config != Path::new(crate::config::DEFAULT_FILE_NAME) => {
                return Err("portfolio checks use each profile's own configuration".into());
            }
            (None, None) => {
                return portfolio::check_all(
                    ui,
                    *json,
                    portfolio::ScheduleFiles {
                        expected_date: *expect_date,
                        reference: expect_scope.as_deref().map(|path| (path, *expect_counts)),
                        require_ownership: *require_ownership,
                        pins: SchedulePins {
                            figma: (*show_figma_pin || expect_figma_pin.is_some())
                                .then_some(expect_figma_pin.as_deref()),
                            settings: (*show_settings_pin || expect_settings_pin.is_some())
                                .then_some(expect_settings_pin.as_deref()),
                            mapped: if *show_mapped_pin || expect_mapped_pin.is_some() {
                                Some(MappedPin::Assignments(expect_mapped_pin.as_deref()))
                            } else if *show_ownership_pin || expect_ownership_pin.is_some() {
                                Some(MappedPin::Ownership(expect_ownership_pin.as_deref()))
                            } else {
                                None
                            },
                        },
                    },
                    show_roster_pin.as_deref(),
                );
            }
        },
        Some(AppCommand::Deliver(options)) => {
            if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                return Err("delivery uses the profile's own configuration".into());
            }
            options.run(ui)
        }
        Some(AppCommand::CollectorFormats { json }) => discovery::collector_formats(ui, *json),
        Some(AppCommand::GrantFormats {
            json,
            template,
            out,
        }) => match (template, out) {
            (Some(key), Some(out)) => grants::template(ui, key, out),
            (None, None) => grants::formats(ui, *json),
            _ => Err("use --template and --out together".into()),
        },
        Some(AppCommand::CompareConnector(args)) => return args.run(ui, &load(&args.profile)?),
        Some(AppCommand::CheckCollector(args)) => args.run(ui),
        Some(AppCommand::CheckGrants(args)) => return args.run(ui),
        Some(AppCommand::CompareProvider(args)) => return args.run(ui),
        Some(AppCommand::OktaUsers(args)) => args.run(ui, directory_reader::Provider::Okta),
        Some(AppCommand::EntraRoles(args)) => args.run(ui, directory_reader::Provider::Entra),
        Some(AppCommand::MicrosoftLicenses(args)) => args.run(ui),
        Some(AppCommand::Ownership {
            profile,
            csv,
            as_of,
            json,
            show_records,
            entra_roles,
            entra_groups,
            okta_users,
            okta_groups,
            saved_direct,
            saved_groups,
            all,
        }) => {
            if let Some(key) = profile {
                let check = match (
                    entra_roles.as_slice(),
                    entra_groups.as_slice(),
                    okta_users.as_slice(),
                    okta_groups.as_slice(),
                    saved_direct,
                    saved_groups,
                ) {
                    ([], [], [], [], true, false) => grants::Check::SavedDirect,
                    ([], [], [], [], false, true) => grants::Check::SavedGroups,
                    ([], [], [], [], false, false) => grants::Check::Owners(*show_records),
                    ([map, report], [], [], [], false, false) => grants::Check::Entra(map, report),
                    ([], [map, report], [], [], false, false) => {
                        grants::Check::EntraGroups(map, report)
                    }
                    ([], [], [map, report], [], false, false) => grants::Check::Okta(map, report),
                    ([], [], [], [map, report], false, false) => {
                        grants::Check::OktaGroups(map, report)
                    }
                    _ => return Err("provide one map and one report for a single directory".into()),
                };
                return ownership(ui, load(key)?, csv.as_deref(), *as_of, *json, check);
            }
            if !all
                || *saved_direct
                || *saved_groups
                || !entra_roles.is_empty()
                || !entra_groups.is_empty()
                || !okta_users.is_empty()
                || !okta_groups.is_empty()
            {
                return Err("choose one profile for directory comparisons".into());
            }
            if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                return Err("portfolio ownership uses each profile's own settings".into());
            }
            return portfolio::ownership_all(ui, *json, *show_records);
        }
        Some(AppCommand::Edit { profile }) => wizard::edit(ui, profile),
        Some(AppCommand::Roster {
            profile,
            source,
            out,
        }) => {
            let p = load(profile)?;
            let sources = p.sources()?;
            let path = sources
                .iter()
                .find(|s| roster_key(s.kind) == source)
                .ok_or("source not available for this profile; see `seatwise app check PROFILE`")?;
            write_roster(ui, path, out)
        }
        Some(AppCommand::Template {
            source,
            format,
            out,
        }) => import(
            ui,
            source,
            *format,
            None,
            None,
            ImportTarget::File(out),
            None,
        ),
        Some(AppCommand::Import {
            source,
            format,
            report,
            graph_usage,
            check_only,
            verify,
            audit,
            deliver,
            population,
            out,
        }) => {
            population.validate(*check_only, *deliver)?;
            let target = match (*check_only, *audit, *deliver, out, verify) {
                (true, false, false, None, None) => ImportTarget::Check(population),
                (false, false, false, None, Some(path)) => ImportTarget::Verify(path),
                (false, true, false, None, None) => {
                    if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                        return Err("an import audit uses the profile's own configuration".into());
                    }
                    ImportTarget::Audit
                }
                (false, false, true, None, None) => {
                    if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                        return Err("delivery uses the profile's own configuration".into());
                    }
                    ImportTarget::Inbox(population)
                }
                (false, false, false, Some(path), None) => ImportTarget::File(path),
                _ => {
                    return Err(
                        "choose one of --out, --check-only, --verify, --audit or --deliver".into(),
                    );
                }
            };
            import(
                ui,
                source,
                format.kind(),
                Some(report),
                graph_usage.as_deref(),
                target,
                None,
            )
        }
        Some(AppCommand::Login { profile }) => {
            reader::Reader::new(profile, &reader_profile(profile)?)?.login(ui)
        }
        Some(AppCommand::Logout { profile }) => {
            reader::Reader::new(profile, &reader_profile(profile)?)?.forget(ui)
        }
        Some(AppCommand::Fetch {
            profile,
            roster,
            as_of,
            require_report,
            google_licenses,
            period,
            check_only,
            audit,
            deliver,
            population,
            out,
        }) => {
            population.validate(*check_only, *deliver)?;
            let reference = match (require_report, google_licenses, period) {
                (Some(path), None, Some(days)) => Some(reader::Report::Require(path, *days)),
                (None, Some(path), Some(days)) => Some(reader::Report::GoogleLicenses {
                    path,
                    period: *days,
                    guided: false,
                }),
                (None, None, None) => None,
                _ => {
                    return Err(
                        "pair --period with either --require-report or --google-licenses".into(),
                    );
                }
            };
            let destination = match (*check_only, *audit, *deliver, out) {
                (true, false, false, None) => reader::Destination::Check(population),
                (false, true, false, None) => {
                    if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                        return Err("a reader audit uses the profile's own configuration".into());
                    }
                    reader::Destination::Audit
                }
                (false, false, true, None) => {
                    if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                        return Err("delivery uses the profile's own configuration".into());
                    }
                    reader::Destination::Inbox(population)
                }
                (false, false, false, Some(path)) => reader::Destination::File(path),
                _ => return Err("choose one of --out, --check-only, --audit or --deliver".into()),
            };
            reader::Reader::new(profile, &reader_profile(profile)?)?.fetch(
                ui,
                roster,
                *as_of,
                destination,
                reference,
            )
        }
        Some(AppCommand::Catalog {
            query,
            json,
            plan,
            features,
        }) => {
            let query = query.as_deref().unwrap_or_default();
            if features.is_empty() {
                catalog(ui, query, plan.as_deref().unwrap_or("unknown"), *json)
            } else {
                discovery::filtered_catalog(ui, query, plan.as_deref(), features, *json)
            }
        }
        Some(AppCommand::Plans {
            application,
            plan,
            json,
        }) => {
            let app = apps::find(application)
                .ok_or("unknown application; use a key from `seatwise app catalog`")?;
            let selected = plan.as_deref().map(|key| app.plan(key)
                .ok_or("unlisted plan; use a key from `seatwise app plans APPLICATION` or `unknown`"))
                .transpose()?;
            if *json {
                let (metadata, plans) = match selected {
                    Some(row) => (plan_metadata(app, row.plan), vec![row]),
                    None => (json!(app), app.plans().collect()),
                };
                let report = json!({"kind":"application_plans", "version":1, "catalog_version":apps::CATALOG_VERSION,
                                    "application":metadata, "plans":plans});
                writeln!(ui.out, "{report}")?;
                Ok(())
            } else if let Some(row) = selected {
                inspect_plan(ui, app, row)
            } else {
                compare_plans(ui, app)
            }
        }
        Some(AppCommand::List {
            setup,
            scheduled,
            expect_date,
            json,
        }) => {
            if *scheduled {
                return show_collection_days(ui, *json, *expect_date);
            }
            if *setup || *json {
                show_setup(ui, *json)
            } else {
                list(ui, &profiles()?)
            }
        }
        Some(AppCommand::Add(options)) => {
            let AddProfile {
                application,
                name,
                workspace,
                account,
                salesforce_domain,
                csv,
                as_of,
                inbox,
                scheduled_day,
                figma_directory,
                figma_activity,
                plan,
                owner,
                grant_files,
                grant_inbox,
                access_checks,
                email_column,
                license_column,
                protected_column,
                assigned_column,
                signal,
                days,
                signal_days,
                recommended,
                host_periods,
                coverage_days,
            } = options.as_ref();
            let key = name.as_deref().unwrap_or(application);
            let figma = application == "figma";
            let grants = grant_files.source()?;
            if figma
                && (plan.is_some()
                    || owner.is_some()
                    || !signal.is_empty()
                    || days.is_some()
                    || !signal_days.is_empty()
                    || email_column.is_some()
                    || license_column.is_some()
                    || protected_column.is_some()
                    || assigned_column.is_some()
                    || grants.is_some()
                    || grant_inbox.is_some()
                    || access_checks.is_some()
                    || *recommended
                    || coverage_days.is_some())
            {
                return Err("configure the Figma policy using `seatwise init`".into());
            }
            if !figma && config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                return Err("--config is only for Figma".into());
            }
            let app = apps::find(application).ok_or("unknown application")?;
            if app.collection == apps::Collection::Capacity {
                return Err(apps::capacity::NO_ASSIGNMENTS.into());
            }
            let mut policy = if *host_periods {
                app.host_period_policy(plan.as_deref().unwrap_or("unknown"))?
            } else if *recommended {
                app.recommended_policy_for(plan.as_deref().unwrap_or("unknown"))?
            } else {
                Policy {
                    signals: app
                        .fixed_signals(plan.as_deref().unwrap_or("unknown"))
                        .unwrap_or(app.signals)
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    ..Policy::default()
                }
            };
            policy.coverage_days = *coverage_days;
            for (name, column) in [
                (email_column, &mut policy.email),
                (license_column, &mut policy.license),
                (protected_column, &mut policy.protected),
                (assigned_column, &mut policy.assigned),
            ] {
                if let Some(name) = name {
                    column.clone_from(name);
                }
            }
            if let Some(days) = days {
                policy.days = *days;
            }
            for pair in signal_days {
                let (column, value) = pair.rsplit_once('=').ok_or("expected COLUMN=DAYS")?;
                let days = value
                    .parse()
                    .map_err(|_| "expected a whole number of days")?;
                if policy.signal_days.insert(column.to_owned(), days).is_some() {
                    return Err("duplicate activity window override".into());
                }
            }
            if let Some(p) = plan {
                policy.plan.clone_from(p);
            }
            if let Some(o) = owner {
                policy.owner = o.parse()?;
            }
            if !signal.is_empty() {
                policy.signals.clone_from(signal);
            }
            if signal.is_empty()
                && account.is_some()
                && policy.signals == app.signals
                && matches!(
                    app.collection,
                    apps::Collection::CopilotReport | apps::Collection::GongDaily
                )
            {
                policy.signals.push("last_active".into());
            }
            save(
                ui,
                key,
                &Profile {
                    version: 1,
                    application: application.clone(),
                    workspace: workspace.clone().unwrap_or_else(|| key.to_owned()),
                    account: account.clone(),
                    salesforce_domain: salesforce_domain
                        .clone()
                        .map(TryInto::try_into)
                        .transpose()?,
                    config: figma.then(|| config.to_owned()),
                    figma_directory: figma_directory.clone(),
                    figma_activity: figma_activity.clone(),
                    policy: (!figma).then_some(policy),
                    renewal: None,
                    contract: None,
                    agreement: None,
                    csv: csv.clone(),
                    as_of: as_of.map(|d| d.to_string()),
                    inbox: inbox.clone(),
                    scheduled_day: *scheduled_day,
                    scheduled_roster_sha256: None,
                    direct_check: None,
                    group_check: None,
                    grants,
                    grant_inbox: grant_inbox.clone(),
                    usage: None,
                    required_by: Default::default(),
                    access_checks: access_checks.clone(),
                },
                None,
            )
        }
        None if ui.input.is_none() => catalog(ui, "", "unknown", false),
        None => home(ui, config),
    }?;
    Ok(ExitCode::SUCCESS)
}

fn jetbrains_usage(
    ui: &mut Terminal<'_>,
    csv: &Path,
    license: &str,
    from: Date,
    through: Date,
    exported_at: Option<jiff::Timestamp>,
    json: bool,
) -> Result<()> {
    let bytes = super::managed::read_artifact(csv, "License Vault usage CSV", 64)?;
    let usage = apps::jetbrains::analyze(
        &bytes,
        license,
        from..=through,
        exported_at,
        jiff::Timestamp::now(),
    )?;
    if json {
        writeln!(
            ui.out,
            "{}",
            json!({
                "kind": "jetbrains_usage", "version": 1,
                "from": from.to_string(), "through": through.to_string(), "usage": usage,
            })
        )?;
    } else {
        writeln!(
            ui.out,
            "JetBrains License Vault | {from} through {through} UTC"
        )?;
        writeln!(
            ui.out,
            "Product sessions: {} ({} open at export) | Distinct allocations: {}",
            usage.sessions, usage.open_sessions, usage.allocations
        )?;
        writeln!(
            ui.out,
            "Peak concurrent allocations in use: {} | {} seconds at peak | {} total allocation-seconds",
            usage.peak_concurrent, usage.peak_seconds, usage.allocation_seconds
        )?;
        writeln!(
            ui.out,
            "Observed use only, not billed seats or savings. Check allocation holds and denials separately."
        )?;
    }
    Ok(())
}

fn guided_jetbrains(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step("JetBrains / Standalone License Vault Cloud")?;
    writeln!(
        ui.out,
        "Use one vault's Active users usage statistics for complete UTC days. This does not create a profile."
    )?;
    let csv = ui.prompt("Usage CSV path (Enter to cancel):")?;
    if csv.is_empty() {
        return Ok(());
    }
    let license = ui.prompt("Exact allocated_license name (Enter to cancel):")?;
    if license.is_empty() {
        return Ok(());
    }
    let from = ui.prompt("First UTC day (YYYY-MM-DD, Enter to cancel):")?;
    if from.is_empty() {
        return Ok(());
    }
    let through = ui.prompt("Last completed UTC day, inclusive (YYYY-MM-DD, Enter to cancel):")?;
    if !through.is_empty() {
        let at =
            ui.prompt("Actual export time with offset (Enter if no open sessions, - to cancel):")?;
        let exported_at = match at.as_str() {
            "-" => return Ok(()),
            "" => None,
            _ => Some(
                at.parse()
                    .map_err(|_| "expected an ISO 8601 export timestamp with a UTC offset")?,
            ),
        };
        jetbrains_usage(
            ui,
            Path::new(&csv),
            &license,
            parse_date(&from)?,
            parse_date(&through)?,
            exported_at,
            false,
        )?;
    }
    Ok(())
}

enum ImportTarget<'a> {
    File(&'a Path),
    FirstInventory,
    Check(&'a Population),
    Verify(&'a Path),
    Audit,
    Inbox(&'a Population),
}

fn check_collection_profile(original: Option<&Profile>, current: &Profile) -> Result<()> {
    if let Some(original) = original {
        if serde_json::to_vec(original)? != serde_json::to_vec(current)? {
            return Err("profile changed during setup; review the source again".into());
        }
    }
    Ok(())
}

fn import(
    ui: &mut Terminal<'_>,
    source: &ImportSource,
    kind: SourceKind,
    input: Option<&Path>,
    graph_usage: Option<&Path>,
    target: ImportTarget<'_>,
    original: Option<&Profile>,
) -> Result<()> {
    let ImportSource {
        profile,
        roster,
        as_of,
        period,
    } = source;
    if *as_of > crate::people::today() {
        return Err("use a non-future refresh date".into());
    }
    if graph_usage.is_some() && kind != SourceKind::Native(NativeReport::MicrosoftLicenses) {
        return Err("--graph-usage requires --format microsoft-licenses".into());
    }
    if let ImportTarget::File(path) = target {
        if !path.extension().is_some_and(|e| e == "csv") || path.try_exists()? {
            return Err("use a new .csv output".into());
        }
    } else if input.is_none() {
        return Err("choose an output for the collector template".into());
    }
    let mut window = None;
    let mut prepare = |p: &Profile| -> Result<Vec<u8>> {
        check_collection_profile(original, p)?;
        let policy = p
            .policy
            .as_ref()
            .ok_or("use the native Figma People workflow")?;
        let roster = read_evidence(roster, "trusted roster")?;
        if let Some(file) = input {
            let report = read_evidence(file, "input report")?;
            if let Some(path) = graph_usage {
                let usage = read_evidence(path, "Graph usage CSV")?;
                return Ok(p.import_microsoft_suite(&roster, &report, &usage, *as_of, *period)?);
            }
            let csv = p.import_report(kind, &roster, &report, *as_of, *period)?;
            if matches!(kind, SourceKind::Native(format) if format.bounded_events()) {
                window = Some(policy.window_for(&policy.signals[0]));
            }
            Ok(csv)
        } else if kind == SourceKind::BoundCollector {
            Ok(p.scope().bound_template(policy, &roster, *as_of, *period)?)
        } else {
            Ok(p.scope().template(policy, &roster, *as_of, *period)?)
        }
    };
    let message = match target {
        ImportTarget::Inbox(population) => {
            let file = input.ok_or("only completed reports can be delivered")?;
            let mut sources = vec![roster.as_path(), file];
            sources.extend(graph_usage);
            portfolio::delivery::publish(profile, *as_of, &sources, population, |current, _, _| {
                prepare(current)
            })?
        }
        ImportTarget::Audit => {
            let current = load(profile)?;
            let csv = prepare(&current)?;
            audit_joined(ui, &current, &csv, *as_of)?.into()
        }
        ImportTarget::FirstInventory => {
            let current = load(profile)?;
            let csv = prepare(&current)?;
            wizard::first_inventory(ui, profile, &current, &csv, *as_of, || {
                if prepare(&current)? != csv {
                    return Err(
                        "import changed since preview; check the original files again".into(),
                    );
                }
                Ok(())
            })?
        }
        ImportTarget::File(path) => {
            let current = load(profile)?;
            let csv = prepare(&current)?;
            if input.is_some() {
                current.check_import(&csv, *as_of)?;
            }
            portfolio::delivery::check_export(path)?;
            write_private_file(path, "activity CSV", |mut f| {
                f.write_all(&csv)?;
                f.sync_all()?;
                Ok(())
            })?;
            if input.is_none() {
                if kind == SourceKind::BoundCollector {
                    writeln!(
                        ui.out,
                        "Private blank template SHA-256: {}",
                        crate::hex_digest(Sha256::digest(&csv))
                    )?;
                }
                let name = roster_key(kind);
                format!(
                    "Private template saved. Fill only the activity dates, then use `seatwise app import {profile} --format {name}`."
                )
            } else {
                format!(
                    "Private CSV saved. Run `seatwise audit --app {profile} <CSV> --as-of {as_of}`. No licenses changed."
                )
            }
        }
        ImportTarget::Check(population) => {
            let p = load(profile)?;
            let reference = population.preflight_reference(profile, &p)?;
            let csv = prepare(&p)?;
            let rows = p.import_rows(&csv, *as_of)?;
            let pin = population.check_mapped(&p, &rows, reference.as_ref())?;
            population.display(ui, pin.as_deref())?;
            format!(
                "Import checked: {} assignments. No file written. Check ownership and other subscriptions separately.",
                rows.len()
            )
        }
        ImportTarget::Verify(path) => {
            let p = load(profile)?;
            let csv = prepare(&p)?;
            let count = p.check_import(&csv, *as_of)?;
            if csv != read_evidence(path, "saved inventory")? {
                return Err("saved inventory differs from the rebuilt import; check the original inputs and CSV bytes".into());
            }
            format!(
                "Exact CSV match: {count} assignments. No file written. Check ownership and other subscriptions separately.\nSHA-256: {}",
                crate::hex_digest(Sha256::digest(&csv))
            )
        }
    };
    if let Some(window) = window {
        warn_event_limit(ui, *period, window)?;
    }
    writeln!(ui.out, "{message}")?;
    Ok(())
}

fn overview(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<()> {
    let missing = entries
        .iter()
        .filter(|(_, p)| p.inventory_source().is_none());
    let count = missing.clone().count();
    if entries.is_empty() {
        writeln!(
            ui.out,
            "No profiles yet. Use a private working directory for your organization.\nBrowse offline or save a local profile in seatwise.d."
        )?;
    } else if count > 0 {
        let keys = missing
            .take(5)
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>();
        writeln!(
            ui.out,
            "Inventory source not set ({count} of {}): {}{}\nUse :setup for collection options, 2 then :use to copy a first CSV, 10 to set a path or inbox, or 28 to check inputs.",
            entries.len(),
            keys.join(", "),
            if count > keys.len() { ", ..." } else { "" }
        )?;
    } else {
        match portfolio::home_summary(entries) {
            Ok(summary) => ui.out.write_all(&summary)?,
            Err(err) => {
                writeln!(
                    ui.out,
                    "Overview unavailable: {err}\nChoose 28 to check scheduled audit inputs."
                )?;
            }
        }
    }
    Ok(())
}

fn home(ui: &mut Terminal<'_>, config: &Path) -> Result<()> {
    ui.step("Seatwise / Applications")?;
    let mut entries = profiles()
        .map_err(|e| format!("{e}. Run `seatwise app check --all` to diagnose saved inputs."))?;
    overview(ui, &entries)?;
    loop {
        let choice = discovery::home_choice(ui, &entries)?;
        if matches!(choice.as_str(), "3" | "7" | "33") && !portfolio_configured(ui, &entries)? {
            continue;
        }
        match choice.as_str() {
            "" => return Ok(()),
            ":home" => {
                if config != Path::new(crate::config::DEFAULT_FILE_NAME) {
                    writeln!(ui.out, "Run `seatwise home` separately without --config.")?;
                } else if super::install::open_home(ui, true)? {
                    return Ok(());
                }
            }
            ":setup" => show_setup(ui, false)?,
            ":days" => {
                let _ = show_collection_days(ui, false, None)?;
            }
            ":list" | ":refresh" => {
                entries = profiles()?;
                if choice == ":list" {
                    list(ui, &entries)?;
                } else {
                    overview(ui, &entries)?;
                }
            }
            "32" => super::demo::run(ui, false)?,
            "33" => {
                portfolio::applications(ui, &[], None, false)?;
            }
            "+" | "1" => {
                if let Some(app) = discovery::application(ui)? {
                    if connect(ui, config, app)? {
                        entries = profiles()?;
                        list(ui, &entries)?;
                    }
                }
            }
            "0" => {
                if let Some(app) = discovery::application(ui)? {
                    browse_plans(ui, app)?;
                }
            }
            "3" | "7" => {
                let dest = if choice == "7" {
                    let path = ui.prompt(
                        "New report path (.html, .csv or .json), :apps to omit local names (Enter to cancel):",
                    )?;
                    if path == ":apps" {
                        let path = ui.prompt(
                            "New private application report (.html or .json, Enter to cancel):",
                        )?;
                        if !path.is_empty() {
                            portfolio::applications(ui, &[], Some(Path::new(&path)), false)?;
                            writeln!(ui.out, "Private application report saved.")?;
                        }
                        continue;
                    }
                    if path.is_empty() {
                        continue;
                    }
                    Some(PathBuf::from(path))
                } else {
                    None
                };
                let code =
                    portfolio::run(ui, &[], None, None, dest.as_deref(), ReportDetails::Summary)?;
                if code != ExitCode::SUCCESS {
                    return Err("portfolio audit did not complete".into());
                }
                if dest.is_some() {
                    writeln!(ui.out, "Private portfolio report saved.")?;
                }
            }
            "5" => contracts(ui, false, None)?,
            "36" => capacity::guided_overview(ui)?,
            "37" => portfolio::guided_offer(ui, &entries)?,
            "6" => {
                let path = ui.prompt("New private .ics or .json path (Enter for screen only, :pin or :check for renewal settings, :outlook for a saved audit):")?;
                if matches!(path.as_str(), ":pin" | ":check") {
                    let within = portfolio::notice_window(ui, "today")?;
                    let pin = if path == ":check" {
                        let value = ui.prompt("Reviewed notice pin (Enter to cancel):")?;
                        if value.is_empty() {
                            continue;
                        }
                        Some(value)
                    } else {
                        None
                    };
                    let _ = renewals(ui, Some(within), None, false, Some(pin.as_deref()))?;
                    continue;
                }
                if path == ":outlook" {
                    let from = ui.prompt("Portfolio summary JSON path (Enter to cancel):")?;
                    if !from.is_empty() {
                        let within = portfolio::notice_window(ui, "the saved run date")?;
                        portfolio::outlook(ui, Path::new(&from), within, None, false)?;
                    }
                    continue;
                }
                let _ = renewals(
                    ui,
                    None,
                    (!path.is_empty()).then(|| Path::new(&path)),
                    false,
                    None,
                )?;
            }
            "8" => {
                let first = ui.prompt(
                    "Portfolio summary JSON path (:apps to compare by application, :html to save that dashboard):",
                )?;
                let by_application = matches!(first.as_str(), ":apps" | ":html");
                let dashboard = if first == ":html" {
                    let path =
                        ui.prompt("New private application dashboard (.html, Enter to cancel):")?;
                    if path.is_empty() {
                        continue;
                    }
                    Some(PathBuf::from(path))
                } else {
                    None
                };
                let first = if by_application {
                    ui.prompt("First portfolio summary JSON path:")?
                } else {
                    first
                };
                if first.is_empty() {
                    continue;
                }
                let mut files = vec![PathBuf::from(first)];
                loop {
                    let path = ui.prompt("Another summary path (Enter to finish):")?;
                    if path.is_empty() {
                        break;
                    }
                    files.push(path.into());
                }
                portfolio::history(ui, &files, dashboard.as_deref(), false, by_application)?;
                if dashboard.is_some() {
                    writeln!(ui.out, "Private application dashboard saved.")?;
                }
            }
            "9" => {
                if let Some(key) = discovery::profile(ui, &entries, &[])? {
                    check(ui, &key, false)?;
                }
            }
            "28" => {
                let _ = portfolio::check_all(ui, false, portfolio::ScheduleFiles::default(), None)?;
            }
            "29" => {
                if let Some(key) = discovery::eligible_profile(
                    ui,
                    &entries,
                    &[],
                    |p| p.inbox.is_some(),
                    "No inventory inboxes. Choose 10, setting 1 to configure an inbox.",
                )? {
                    portfolio::delivery::guided(ui, &key)?;
                }
            }
            "30" => guided_jetbrains(ui)?,
            "31" => discovery::compare_connector(ui, &entries)?,
            "10" => {
                if let Some(key) = discovery::profile(ui, &entries, &[])? {
                    wizard::edit(ui, &key)?;
                    entries = profiles()?;
                }
            }
            "11" => handoff::guided_verify(ui, handoff::Check::Observed)?,
            "15" => handoff::guided_verify(ui, handoff::Check::Template)?,
            "22" => handoff::guided_verify(ui, handoff::Check::DryRun)?,
            "27" => handoff::guided_verify(ui, handoff::Check::Snapshot)?,
            "34" => super::history::batches::guided(ui)?,
            "35" => handoff::submit::guided(ui)?,
            "13" => {
                if let Some(key) = discovery::eligible_profile(
                    ui,
                    &entries,
                    &[
                        (":formats", "Compare collector CSV formats"),
                        (":collector", "Check a signals-v2 request or response"),
                    ],
                    |p| p.policy.is_some(),
                    "No mapped profiles. Connect one with task 1 or audit a Figma People CSV with task 2.",
                )? {
                    guided_import(ui, key)?;
                    entries = profiles()?;
                }
            }
            "14" => handoff::guided_portfolio(ui)?,
            "24" | "26" => handoff::decisions::guided(ui, choice == "26")?,
            "25" => handoff::decisions::guided_editor(ui)?,
            "17" | "18" => {
                let id = ui.prompt("Shared agreement key (Enter to cancel):")?;
                if !id.is_empty() {
                    agreements::manage(ui, &id, choice == "18")?;
                }
            }
            "16" | "19" => invoices::guided(ui, choice == "19")?,
            "20" => grants::guided_ownership(ui, &entries)?,
            "21" => grants::guided(ui)?,
            "23" => {
                let Some(key) = discovery::profile(ui, &entries, &[("*", "All profiles")])? else {
                    continue;
                };
                if key == "*" && !portfolio_configured(ui, &entries)? {
                    continue;
                }
                let path =
                    ui.prompt("New private follow-up report (.json, Enter for screen only):")?;
                let export = (!path.is_empty()).then(|| PathBuf::from(path));
                if key == "*" {
                    audit_profile(ui, None, export, ReportDetails::FollowUps, None)?;
                } else {
                    guided_audit(ui, key, export, ReportDetails::FollowUps)?;
                    entries = profiles()?;
                }
            }
            "12" => {
                let Some(key) = discovery::eligible_profile(
                    ui,
                    &entries,
                    &[],
                    |p| p.contract.as_ref().is_some_and(|c| c.true_up.is_some()),
                    "No peak true-ups. Configure contract.true_up on a standalone prepaid profile.",
                )?
                else {
                    continue;
                };
                let Some(peaks) = prompt_file(
                    ui,
                    "Peak statement CSV for completed periods (Enter to cancel):",
                    None,
                )?
                else {
                    continue;
                };
                let output = prompt_new_file(
                    ui,
                    "New private estimate JSON path (Enter for screen only):",
                    "json",
                    &[],
                )?;
                invoices::true_up(ui, &key, &peaks, false, output.as_deref().map(Path::new))?;
            }
            _ => {
                let key = if matches!(choice.as_str(), "2" | "4") {
                    let Some(key) = discovery::profile(ui, &entries, &[])? else {
                        continue;
                    };
                    key
                } else {
                    choice.clone()
                };
                let export = if choice == "4" {
                    let path = ui.prompt(
                        "Save private audit records with activity dates but no emails (.json, Enter for screen only):",
                    )?;
                    (!path.is_empty()).then(|| PathBuf::from(path))
                } else {
                    None
                };
                guided_audit(ui, key, export, ReportDetails::Records)?;
                entries = profiles()?;
            }
        }
    }
}

fn portfolio_configured(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<bool> {
    if entries.is_empty() || entries.iter().any(|(_, p)| p.inventory_source().is_none()) {
        writeln!(
            ui.out,
            "Portfolio audit not started. Every profile needs a saved inventory source."
        )?;
        overview(ui, entries)?;
        return Ok(false);
    }
    Ok(true)
}

fn prompt_file(
    ui: &mut Terminal<'_>,
    prompt: &str,
    audit: Option<(&str, &Profile)>,
) -> Result<Option<PathBuf>> {
    loop {
        let path = ui.prompt(prompt)?;
        if path.is_empty() {
            return Ok(None);
        }
        if let Some((key, profile)) = audit {
            if path == ":prepare" && profile.policy.is_some() {
                writeln!(
                    ui.out,
                    "Audit cancelled. Prepare evidence for {key}, then start a new audit."
                )?;
                guided_import(ui, key.to_owned())?;
                return Ok(None);
            }
            if path == ":use" {
                wizard::copy_first_inventory(ui, key, profile)?;
                return Ok(None);
            }
        }
        match fs::metadata(&path) {
            Ok(meta) if meta.is_file() => return Ok(Some(PathBuf::from(path))),
            Ok(_) => writeln!(ui.out, "Choose a file, not a directory or device.")?,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                writeln!(
                    ui.out,
                    "File not found. Check the path or press Enter to cancel."
                )?;
            }
            Err(e) => return Err(format!("cannot inspect input file: {e}").into()),
        }
    }
}

fn guided_audit(
    ui: &mut Terminal<'_>,
    key: String,
    export: Option<PathBuf>,
    level: ReportDetails,
) -> Result<()> {
    let profile = load(&key)?;
    let one_off = if profile.inventory_source().is_none() {
        writeln!(
            ui.out,
            "Type :use instead of a path to preview and save a private copy for future audits. No separate report will be written."
        )?;
        let prompt = if profile.policy.is_some() {
            "One-time inventory CSV path, :prepare for import options (Enter to cancel):"
        } else {
            "One-time Figma People CSV path (Enter to cancel):"
        };
        let Some(path) = prompt_file(ui, prompt, Some((&key, &profile)))? else {
            return Ok(());
        };
        let Some(date) = super::prompt_export_date(ui, true)? else {
            return Ok(());
        };
        Some((path, date))
    } else {
        None
    };
    if let (ReportDetails::Records, Some(file), Some(_)) =
        (level, export.as_deref(), &profile.policy)
    {
        return handoff::guided(ui, &key, &profile, file, one_off);
    }
    audit_profile(ui, Some(key), export, level, one_off)
}

fn prompt_period(
    ui: &mut Terminal<'_>,
    prompt: &str,
    source: &apps::Source<'_>,
    graph_usage: bool,
) -> Result<Option<u32>> {
    let periods = source
        .periods
        .as_ref()
        .ok_or("source has no report periods")?;
    loop {
        let input = ui.prompt(prompt)?;
        if input.is_empty() {
            return Ok(None);
        }
        match input.parse::<u32>() {
            Err(_) => writeln!(ui.out, "Enter a whole number of days.")?,
            Ok(days) if !periods.accepts(days) => {
                writeln!(
                    ui.out,
                    "Choose a period matching the displayed coverage requirements."
                )?;
            }
            Ok(days) if graph_usage && !source.graph_usage_periods.contains(&days) => {
                writeln!(
                    ui.out,
                    "Choose one of the displayed Graph coverage periods."
                )?;
            }
            Ok(days) => return Ok(Some(days)),
        }
    }
}

fn choose_roster<'a>(
    ui: &mut Terminal<'_>,
    sources: &'a [apps::Source<'a>],
) -> Result<Option<&'a apps::Source<'a>>> {
    for (i, source) in sources.iter().enumerate() {
        writeln!(ui.out, "{}  {}", i + 1, source_label(source.kind))?;
    }
    loop {
        let selected = ui.prompt("Roster source number (Enter to cancel):")?;
        if selected.is_empty() {
            return Ok(None);
        }
        if let Some(source) = selected
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| sources.get(i))
        {
            show_source(ui, source)?;
            return Ok(Some(source));
        }
        writeln!(ui.out, "Choose an available roster source.")?;
    }
}

fn prompt_evidence_date(
    ui: &mut Terminal<'_>,
    rule: EvidenceDate,
    label: &str,
) -> Result<Option<Date>> {
    let prompt = format!("{label} (YYYY-MM-DD, Enter to cancel):");
    loop {
        let answer = ui.prompt(&prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
        let today = crate::people::today();
        match parse_date(&answer) {
            Ok(date) if rule.allows_collection(date, today) => return Ok(Some(date)),
            Ok(_) => match rule {
                EvidenceDate::Today => {
                    writeln!(ui.out, "This reader requires today's UTC roster ({today}).")?
                }
                EvidenceDate::Yesterday => writeln!(
                    ui.out,
                    "This reader requires yesterday's UTC roster ({}).",
                    today.yesterday()?
                )?,
                EvidenceDate::CompletedDay => writeln!(
                    ui.out,
                    "Use a completed UTC day before {today}, not a future or incomplete day."
                )?,
                _ => writeln!(
                    ui.out,
                    "The inventory cannot be from the future (today: {today} UTC)."
                )?,
            },
            Err(message) => writeln!(ui.out, "{message}")?,
        }
    }
}

fn prompt_import_window(
    ui: &mut Terminal<'_>,
    source: &apps::Source<'_>,
    graph_usage: bool,
) -> Result<Option<(Date, u32)>> {
    let label = if source.kind == SourceKind::Native(NativeReport::Docker) {
        "Insights Last updated"
    } else if graph_usage || source.date == EvidenceDate::Refresh {
        "Graph refresh date"
    } else {
        date_label(source.date)
    };
    let prompt = format!("UTC {label} matching the roster");
    while let Some(date) = prompt_evidence_date(ui, source.date, &prompt)? {
        let Some(days) = prompt_period(
            ui,
            "Continuous coverage in days (Enter to cancel):",
            source,
            graph_usage,
        )?
        else {
            return Ok(None);
        };
        if let SourceKind::Native(format) = source.kind {
            if let Err(message) = format.check_window(date, days) {
                writeln!(ui.out, "{message}. Check both the date and coverage.")?;
                continue;
            }
        }
        return Ok(Some((date, days)));
    }
    Ok(None)
}

fn prompt_new_file(
    ui: &mut Terminal<'_>,
    prompt: &str,
    extension: &str,
    shortcuts: &[(&str, &str)],
) -> Result<Option<String>> {
    for (key, label) in shortcuts {
        writeln!(ui.out, "  {key}  {label}")?;
    }
    loop {
        let answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(None);
        }
        if shortcuts.iter().any(|(key, _)| *key == answer) {
            return Ok(Some(answer));
        }
        let path = Path::new(&answer);
        if answer.starts_with(':') {
            writeln!(
                ui.out,
                "That option isn't available. Choose a listed option or a new file."
            )?;
        } else if path
            .parent()
            .is_some_and(|p| !p.as_os_str().is_empty() && !p.is_dir())
        {
            writeln!(ui.out, "Choose an existing output directory.")?;
        } else if path.extension().is_none_or(|ext| ext != extension)
            || path.try_exists()?
            || path.is_symlink()
        {
            writeln!(
                ui.out,
                "Choose a new .{extension} file. Existing files won't be replaced."
            )?;
        } else if let Err(reason) = portfolio::delivery::check_export(path) {
            writeln!(ui.out, "{reason}")?;
        } else {
            return Ok(Some(answer));
        }
    }
}

#[derive(Clone, Copy)]
enum EditionConflict {
    Subscription(&'static str),
    Source(&'static str),
}

impl EditionConflict {
    fn reason(self) -> &'static str {
        match self {
            Self::Subscription(reason) | Self::Source(reason) => reason,
        }
    }
}

type EditionRequirement = std::result::Result<Option<NativeReport>, EditionConflict>;

fn edition_requirement(
    key: &str,
    selected: &Profile,
    entries: &[(String, Profile)],
) -> EditionRequirement {
    if !selected.scope().is_edition_account() {
        return Ok(None);
    }
    let group = std::iter::once(selected).chain(entries.iter().filter_map(|(name, p)| {
        (name != key && selected.scope().shares_edition_account(p.scope())).then_some(p)
    }));
    let mut index = apps::contracts::agreement::SubscriptionIndex::default();
    for p in group.clone() {
        index
            .include_profile(p.scope(), p.policy.as_ref(), p.contract.as_ref())
            .map_err(EditionConflict::Subscription)?;
    }
    let required = index
        .required_import(selected.scope())
        .map_err(EditionConflict::Subscription)?;
    if let Some(format) = required {
        for p in group {
            if !p
                .sources()
                .map_err(EditionConflict::Source)?
                .iter()
                .any(|s| s.kind == SourceKind::Native(format))
            {
                return Err(EditionConflict::Source(
                    "all editions need native imports; check collector pins and mappings",
                ));
            }
        }
    }
    Ok(required)
}

fn check_edition_settings(
    key: &str,
    proposed: &Profile,
    existing: Option<EditionConflict>,
) -> Result<Option<NativeReport>> {
    if !proposed.scope().is_edition_account() {
        return Ok(None);
    }
    let entries = profiles()?;
    match edition_requirement(key, proposed, &entries) {
        Ok(required) => Ok(required),
        // Allow multi-step repairs, but never lose working invoice registration
        // just because a collector pin already prevents a combined audit.
        Err(_) if matches!(existing, Some(EditionConflict::Subscription(_))) => Ok(None),
        Err(EditionConflict::Source(_)) if existing.is_some() => Ok(None),
        Err(conflict) => {
            let guidance = if proposed.application == "google-workspace" {
                "Use distinct Google Workspace editions with native import settings. Price only the named tier, without meters, unlimited stock or access-loss terms."
            } else {
                "Use distinct Microsoft 365 suite editions with native import settings and no pricing."
            };
            Err(format!(
                "cannot combine these editions: {}. {guidance}",
                conflict.reason()
            )
            .into())
        }
    }
}

fn prompt_inventory_output(
    ui: &mut Terminal<'_>,
    profile: &Profile,
    as_of: Date,
    file_import: bool,
    kind: SourceKind,
    required: EditionRequirement,
) -> Result<Option<String>> {
    let mut choices = Vec::new();
    if file_import {
        choices.extend([(":check", "validate"), (":verify", "match a saved CSV")]);
    }
    choices.push((":audit", "show totals without saving"));
    match required {
        Err(_) => writeln!(
            ui.out,
            "Resolve the subscription conflict before saving a portfolio inventory."
        )?,
        Ok(Some(format)) if kind != SourceKind::Native(format) => writeln!(
            ui.out,
            "This source is for separate audits only. Portfolio inventories require a native {} import.",
            format.key()
        )?,
        Ok(_) if profile.inventory_source().is_none() => {
            choices.push((":use", "preview and save as this profile's first inventory"));
        }
        Ok(_) if profile.inbox.is_some() => {
            if crate::people::fresh_export(as_of, crate::people::today()) {
                choices.extend([
                    (":deliver", "publish to the saved inbox"),
                    (":counts", "deliver only if trusted portfolio counts match"),
                ]);
                if profile.account.is_some() {
                    choices.extend([
                        (
                            ":roster",
                            "deliver with a reviewed roster pin or preview a pin offline",
                        ),
                        (":both", "check counts and roster before delivery"),
                    ]);
                }
            } else {
                writeln!(
                    ui.out,
                    "Inbox delivery requires an export from today or yesterday UTC."
                )?;
            }
        }
        Ok(_) => {}
    }
    prompt_new_file(
        ui,
        "New private .csv path or option above (Enter to cancel):",
        "csv",
        &choices,
    )
}

fn guided_import(ui: &mut Terminal<'_>, profile: String) -> Result<()> {
    if profile == ":formats" {
        return discovery::collector_formats(ui, false);
    }
    if profile == ":collector" {
        return discovery::check_collector(ui);
    }
    let entries = profiles()?;
    let (_, p) = entries
        .iter()
        .find(|(key, _)| key == &profile)
        .ok_or("unknown profile")?;
    let app = p.validate()?;
    let Some(policy) = p.policy.as_ref() else {
        writeln!(
            ui.out,
            "Use Audit one profile with your Figma People export."
        )?;
        return Ok(());
    };
    let required = edition_requirement(&profile, p, &entries);
    match required {
        Ok(Some(format)) => writeln!(
            ui.out,
            "Multiple editions share this account. For portfolio audits use {} with the same UTC date and distinct users across editions.",
            format.key()
        )?,
        Err(conflict) => writeln!(
            ui.out,
            "Separate audits only: {}. See `seatwise app list --setup`.",
            conflict.reason()
        )?,
        Ok(None) => {}
    }
    let sources = p.sources()?;
    let collector = sources.iter().find(|s| s.kind == SourceKind::Collector);
    if policy.collector_spec_sha256.is_some() {
        writeln!(
            ui.out,
            "Only signals-v2 matching the reviewed tier mapping is accepted."
        )?;
    } else if collector.is_some() {
        writeln!(
            ui.out,
            "1  Create a blank signals-v1 template\n2  Import a completed signals-v1 file"
        )?;
    } else {
        writeln!(
            ui.out,
            "A date column conflicts with a signals-v1 header. Use a mapped CSV or rename the column."
        )?;
    }
    let capabilities = app.capabilities(&policy.plan);
    let report = |format| {
        sources.iter().find_map(|s| match s.kind {
            SourceKind::Native(f) if Some(f) == format => Some((f, s)),
            _ => None,
        })
    };
    let native = report(capabilities.native_format);
    let inventory = report(capabilities.inventory_alternative);
    if let Some((NativeReport::LeverActivity, source)) = native {
        writeln!(ui.out, "3  Import {}", source_label(source.kind))?;
    } else if let Some((format, _)) = native {
        writeln!(
            ui.out,
            "3  Import a native {} {} (--format {})",
            app.name,
            if matches!(
                format,
                NativeReport::Clickup
                    | NativeReport::ApolloUsers
                    | NativeReport::GreenhouseUsers
                    | NativeReport::DatadogSeats
                    | NativeReport::MarketoUsers
                    | NativeReport::LucidLicenses
                    | NativeReport::MicrosoftLicenses
                    | NativeReport::SlackBilling
                    | NativeReport::SlackActivity
                    | NativeReport::Cursor
                    | NativeReport::Airtable
                    | NativeReport::Asana
                    | NativeReport::Intercom
                    | NativeReport::Canva
                    | NativeReport::Claude
                    | NativeReport::Postman
                    | NativeReport::Outreach
                    | NativeReport::Zendesk
                    | NativeReport::GoogleWorkspace
                    | NativeReport::Gemini
            ) {
                "JSON"
            } else {
                "CSV"
            },
            format.key()
        )?;
    }
    let reader = sources.iter().any(|s| s.kind == SourceKind::Api);
    let suite = matches!(native, Some((NativeReport::MicrosoftLicenses, _)));
    if suite {
        writeln!(
            ui.out,
            "4  Review optional Graph license inventory and credential options (not activity)"
        )?;
    } else if reader {
        writeln!(
            ui.out,
            "4  Review optional API reader and local credential options"
        )?;
    }
    writeln!(ui.out, "5  Create a blank assignment roster")?;
    let bound = sources
        .iter()
        .find(|s| s.kind == SourceKind::BoundCollector);
    if bound.is_some() {
        writeln!(
            ui.out,
            "6  Save a private signals-v2 specification with subscription IDs and tier mappings\n7  Create a blank signals-v2 template\n8  Import a completed signals-v2 file"
        )?;
    }
    if let Some((_, source)) = inventory {
        writeln!(ui.out, "9  Import {}", source_label(source.kind))?;
    }
    let (format, source) = loop {
        let choice = ui.prompt("Choose a number (Enter to cancel):")?;
        let selected = if choice == "9" { inventory } else { native };
        break match (choice.as_str(), collector, selected, bound) {
            ("", ..) => return Ok(()),
            ("1", Some(s), ..) => (None, s),
            ("2", Some(s), ..) => (Some(ImportFormat::SignalsV1), s),
            ("3" | "9", _, Some((format, s)), _) => (Some(native_import(format)), s),
            ("4", ..) if suite => return suite_reader::guided(ui, &profile, p),
            ("4", ..) if reader => return reader::Reader::new(&profile, p)?.guided(ui, required),
            ("5", ..) => {
                let Some(source) = choose_roster(ui, &sources)? else {
                    return Ok(());
                };
                let Some(out) = prompt_new_file(
                    ui,
                    "New private roster .csv path (Enter to cancel):",
                    "csv",
                    &[],
                )?
                else {
                    return Ok(());
                };
                return write_roster(ui, source, Path::new(&out));
            }
            ("6", .., Some(_)) => {
                let Some(out) = prompt_new_file(
                    ui,
                    "New private specification .json path (Enter to cancel):",
                    "json",
                    &[],
                )?
                else {
                    return Ok(());
                };
                return save_collector_spec(ui, p, Path::new(&out));
            }
            ("7", .., Some(s)) => (None, s),
            ("8", .., Some(s)) => (Some(ImportFormat::SignalsV2), s),
            _ => {
                writeln!(ui.out, "Choose an available activity source.")?;
                continue;
            }
        };
    };
    show_source(ui, source)?;
    writeln!(
        ui.out,
        "Press Enter at a file, date or coverage prompt to cancel."
    )?;
    let graph_usage = if !source.graph_usage_periods.is_empty()
        && ui.confirm(
            "Include a Graph active user detail CSV from the same tenant and refresh date?",
            false,
        )? {
        let Some(path) = prompt_file(ui, "Active user detail CSV (Enter to cancel):", None)? else {
            return Ok(());
        };
        Some(path)
    } else {
        None
    };
    let roster_prompt = if format == Some(ImportFormat::SlackBilling) {
        "Trusted paid-role roster CSV with billing flags, access dates and independent human activity:"
    } else if format == Some(ImportFormat::Claude) {
        "Trusted Claude Enterprise seat roster with invitation counts and independent last_other_use:"
    } else if format == Some(ImportFormat::SlackActivity) {
        "Trusted full-member roster with Slack organization roles and independent last_other_use:"
    } else if graph_usage.is_some() {
        "Trusted roster CSV with Entra IDs, assignment paths, blank or matching service dates and independent last_other_use:"
    } else if format == Some(ImportFormat::MicrosoftLicenses) {
        "Trusted roster CSV with Entra IDs, assignment paths and all five activity dates:"
    } else if format == Some(ImportFormat::LucidLicenses) {
        "Trusted paid Suite roster CSV with Lucid user IDs, grant dates and independent work in both products:"
    } else if format == Some(ImportFormat::ApolloUsers) {
        "Trusted Apollo paid roster CSV with permission profile IDs and independent access and work dates:"
    } else if format == Some(ImportFormat::DatadogSeats) {
        "Datadog Incident Response roster CSV with protected duties and independent activity:"
    } else if format == Some(ImportFormat::GreenhouseUsers) {
        "Full Greenhouse Site Admin roster CSV with service accounts and independent activity:"
    } else if format == Some(ImportFormat::LeverActivity) {
        "Active Lever users CSV with access roles, approvals and independent last_recruiting_work:"
    } else if format == Some(ImportFormat::LeverUsers) {
        "Active Lever users CSV with roles, approvals, independent last_login and last_recruiting_work:"
    } else if format == Some(ImportFormat::MarketoUsers) {
        "Complete Marketo roster CSV with API-only accounts, pack counts and independent human activity:"
    } else if format == Some(ImportFormat::NavigatorLicenses) {
        "Trusted roster CSV with activated Seat IDs, permissions and independent Sales Navigator work:"
    } else if format == Some(ImportFormat::GithubLicenses) {
        "Trusted roster CSV with verified logins, IDs and independent activity:"
    } else {
        "Trusted roster CSV without the supplied activity columns:"
    };
    let Some(roster) = prompt_file(ui, roster_prompt, None)? else {
        return Ok(());
    };
    let report = if let Some(format) = format {
        let prompt = match format {
            ImportFormat::MicrosoftLicenses => {
                "Minimized Graph subscribed SKU and user assignment states JSON for this tenant:"
            }
            ImportFormat::LucidLicenses => {
                "Minimized Lucid subscription, licenses and assigned users JSON:"
            }
            ImportFormat::ApolloUsers => {
                "Minimized Apollo users JSON with all pages and separately verified Billing and Seat Managers:"
            }
            ImportFormat::DatadogSeats => {
                "Minimized Datadog Seats v2 JSON with all incident_response pages:"
            }
            ImportFormat::GreenhouseUsers => {
                "Minimized Harvest v3 active users JSON from both listings, with and without services:"
            }
            ImportFormat::LeverActivity => {
                "Minimized Lever v1 users and successful Audit Events sign-ins JSON for completed UTC days:"
            }
            ImportFormat::LeverUsers => {
                "Minimized Lever v1 active users JSON without Audit Events:"
            }
            ImportFormat::MarketoUsers => {
                "Minimized Marketo Get Users JSON covering all pages of the instance:"
            }
            ImportFormat::GithubLicenses => {
                "GitHub.com Enterprise license CSV (verify enterprise and date separately):"
            }
            ImportFormat::NavigatorLicenses => {
                "Five-column LinkedIn Admin Center CSV (verify contract and date separately, not Usage Reporting):"
            }
            ImportFormat::SlackBilling => {
                "Redacted Slack team.billableInfo JSON with workspace ID and all pages:"
            }
            ImportFormat::SlackActivity => {
                "Minimized Slack Enterprise+ member metadata and activity pages JSON:"
            }
            ImportFormat::JetbrainsLicenses => {
                "Redacted JetBrains Account assigned license pages JSON (never activation codes or keys):"
            }
            ImportFormat::Outreach => "Counted Outreach users JSON:",
            ImportFormat::Asana => "Redacted Asana login pages JSON (never raw audit logs):",
            ImportFormat::Intercom => {
                "Redacted Intercom teammates and login pages JSON (no IP addresses or metadata):"
            }
            ImportFormat::Canva => {
                "Minimized Canva List users JSON for the entire organization (no names or SAML details):"
            }
            ImportFormat::Docusign => {
                "Six-column User Activity CSV with Sender User ID and User Status (verify account and UTC range):"
            }
            ImportFormat::Postman => {
                "Postman Active users JSON with team query and complete pages:"
            }
            ImportFormat::Claude => {
                "Minimized Claude Enterprise Analytics JSON with unfiltered per-user range pages:"
            }
            ImportFormat::Airtable => {
                "Redacted Airtable enterprise and user batches JSON with as_of:"
            }
            ImportFormat::Clickup => {
                "ClickUp seats and Get User snapshot JSON with team_id and as_of:"
            }
            ImportFormat::Cursor => "Redacted Cursor daily usage JSON with all pages and UTC days:",
            ImportFormat::Zendesk => "Zendesk Show Many Users JSON for all paid seats:",
            ImportFormat::Docker => "Desktop Insights CSV for assigned Docker Business users:",
            ImportFormat::Gemini => "Gemini Reports API activity pages JSON:",
            ImportFormat::GoogleWorkspace => {
                "Redacted Google Workspace license pages and Directory users JSON (optional service_events):"
            }
            ImportFormat::Webex => "Control Hub user management CSV with site license columns:",
            ImportFormat::Smartsheet => "Smartsheet Seat type report CSV for this plan:",
            _ => "Activity report CSV:",
        };
        let Some(path) = prompt_file(ui, prompt, None)? else {
            return Ok(());
        };
        Some(path)
    } else {
        None
    };
    let Some((as_of, period)) = prompt_import_window(ui, source, graph_usage.is_some())? else {
        return Ok(());
    };
    let output = if report.is_some() {
        prompt_inventory_output(ui, p, as_of, true, source.kind, required)?
    } else {
        prompt_new_file(ui, "New private .csv path (Enter to cancel):", "csv", &[])?
    };
    let Some(out) = output else {
        return Ok(());
    };
    let saved;
    let population;
    let target = match out.as_str() {
        ":check" => ImportTarget::Check(&Population::NONE),
        ":verify" => {
            let Some(path) = prompt_file(
                ui,
                "Existing joined CSV to match exactly (Enter to cancel):",
                None,
            )?
            else {
                return Ok(());
            };
            saved = path;
            ImportTarget::Verify(&saved)
        }
        ":audit" => ImportTarget::Audit,
        ":use" => ImportTarget::FirstInventory,
        ":deliver" | ":counts" | ":roster" | ":both" => {
            let Some(checks) = Population::prompt(ui, &out)? else {
                return Ok(());
            };
            population = checks;
            if population.capture_only() {
                ImportTarget::Check(&population)
            } else if ui.confirm(
                "Publish this private inventory for scheduled audits?",
                false,
            )? {
                ImportTarget::Inbox(&population)
            } else {
                return Ok(());
            }
        }
        _ => ImportTarget::File(Path::new(&out)),
    };
    import(
        ui,
        &ImportSource {
            profile,
            roster,
            as_of,
            period,
        },
        source.kind,
        report.as_deref(),
        graph_usage.as_deref(),
        target,
        Some(p),
    )
}

fn connect(ui: &mut Terminal<'_>, config: &Path, app: &apps::Application) -> Result<bool> {
    if app.collection == apps::Collection::Capacity {
        capacity::guided(ui, app)?;
        return Ok(false);
    }
    if app.id == "jetbrains"
        && ui.confirm(
            "Analyze a License Vault Cloud usage CSV instead of mapping named seats?",
            true,
        )?
    {
        guided_jetbrains(ui)?;
        return Ok(false);
    }
    let key = loop {
        let key = ui.prompt(&format!(
            "{} / Profile key [{}] (- to cancel):",
            app.name, app.id
        ))?;
        if key == "-" {
            return Ok(false);
        }
        let key = if key.is_empty() {
            app.id.to_owned()
        } else {
            key
        };
        if !apps::valid_key(&key) {
            writeln!(
                ui.out,
                "Use a lowercase key starting with a letter, then letters, digits or hyphens (up to 64 characters)."
            )?;
        } else if path(&key)?.try_exists()? {
            writeln!(
                ui.out,
                "Profile already exists. Choose a different key for a separate subscription."
            )?;
        } else {
            break key;
        }
    };
    let mut profile = new_profile(app, key.clone());
    let configured = if app.collection == apps::Collection::People {
        wizard::figma::configure(ui, app, &key, &mut profile, config)?
    } else {
        wizard::configure(ui, app, &mut profile)?
    };
    if !configured {
        return Ok(false);
    }
    let required = check_edition_settings(&key, &profile, None)?;
    save(ui, &key, &profile, required)?;
    Ok(true)
}

fn new_profile(app: &apps::Application, workspace: String) -> Profile {
    Profile {
        version: 1,
        application: app.id.to_owned(),
        workspace,
        account: None,
        salesforce_domain: None,
        config: None,
        figma_directory: None,
        figma_activity: None,
        policy: None,
        renewal: None,
        contract: None,
        agreement: None,
        csv: None,
        as_of: None,
        inbox: None,
        scheduled_day: None,
        scheduled_roster_sha256: None,
        grants: None,
        grant_inbox: None,
        direct_check: None,
        group_check: None,
        access_checks: None,
        usage: None,
        required_by: Default::default(),
    }
}

pub(super) fn audit_profile(
    ui: &mut Terminal<'_>,
    key: Option<String>,
    export: Option<PathBuf>,
    level: ReportDetails,
    one_off: Option<(PathBuf, Date)>,
) -> Result<()> {
    let (csv, as_of) = one_off.unzip();
    let code = super::execute(
        &Cli {
            config: crate::config::DEFAULT_FILE_NAME.into(),
            directory: None,
            activity: None,
            command: Command::Audit {
                expect_date: None,
                expect_scope: None,
                expect_counts: false,
                require_ownership: false,
                expect_mapped_pin: None,
                expect_ownership_pin: None,
                expect_figma_pin: None,
                expect_settings_pin: None,
                all: key.is_none(),
                only: vec![],
                app: key,
                csv,
                as_of,
                inbox: None,
                show: (level == ReportDetails::FollowUps).then_some(Show::FollowUps),
                report_details: export.as_ref().map(|_| level),
                export,
                departments: false,
                scheduled: false,
            },
        },
        ui,
    )?;
    if code != ExitCode::SUCCESS {
        return Err("audit did not complete".into());
    }
    Ok(())
}

fn show_renewal(
    ui: &mut Terminal<'_>,
    renewal: Option<&apps::contracts::Renewal>,
    deadline: Option<&str>,
) -> Result<()> {
    if let Some((terms, deadline)) = renewal.zip(deadline) {
        writeln!(
            ui.out,
            "  Renewal {} | {} days' notice | give notice by {deadline}",
            terms.date, terms.notice_days
        )?;
    } else {
        writeln!(ui.out, "  No renewal terms configured")?;
    }
    Ok(())
}

pub(super) fn contracts(ui: &mut Terminal<'_>, json: bool, export: Option<&Path>) -> Result<()> {
    let settings = billing_profiles()?;
    if settings.is_empty() {
        if json || export.is_some() {
            return Err("no application profiles; run `seatwise app` first".into());
        }
        return list(ui, &[]);
    }
    let report = ContractRegister::from_profiles(&settings, saved_policy)?;
    if let Some(path) = export {
        export_json(path, &report)?;
    }
    if json {
        writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "Saved terms | {} subscriptions | {} contracts | {} without pricing | {} with tier gaps | {} without renewal terms",
        report.profiles.len(),
        report.contracts,
        report.without_pricing,
        report.with_tier_gaps,
        report.without_renewal
    )?;
    if export.is_some() {
        writeln!(ui.out, "Private contract register saved.")?;
        return Ok(());
    }
    for shared in report.agreements.values() {
        let terms = shared.terms;
        writeln!(
            ui.out,
            "Agreement {} | {} | {} subscriptions | shared floor {} then fixed {} cents/month",
            terms.id,
            terms.currency,
            terms.members.len(),
            terms.minimum_monthly_cents,
            terms.fixed_monthly_cents
        )?;
        agreements::show_commitment(ui, terms)?;
        show_renewal(
            ui,
            terms.renewal.as_ref(),
            shared.notice_deadline.as_deref(),
        )?;
    }
    for (key, p) in report.profiles {
        writeln!(
            ui.out,
            "{key} | {}/{} | plan {}",
            p.application, p.workspace, p.plan
        )?;
        if let Some(id) = p.agreement {
            writeln!(
                ui.out,
                "{key} contributes to agreement {id} (one combined invoice)"
            )?;
        } else {
            show_renewal(ui, p.renewal, p.notice_deadline.as_deref())?;
        }
        if let Some(Pricing::Mapped(c)) = p.pricing {
            if !p.unpriced_policy_tiers.is_empty() {
                writeln!(
                    ui.out,
                    "  No rate for policy tiers: {}. If covered by your contract, use `seatwise app edit {key}` (setting 5).",
                    p.unpriced_policy_tiers.join(", ")
                )?;
            }
            writeln!(
                ui.out,
                "{key} | {} | {:?} | {} bps discount | fixed {} cents/month",
                c.currency, c.model, c.discount_bps, c.fixed_monthly_cents
            )?;
            for (tier, t) in &c.tiers {
                if t.unlimited {
                    writeln!(ui.out, "  {tier}: free and unlimited | no purchased stock")?;
                    continue;
                }
                if let Some(included) = t.included {
                    writeln!(
                        ui.out,
                        "  {tier}: first {included} included; rates and bands apply to excess assignments only"
                    )?;
                }
                writeln!(
                    ui.out,
                    "  {tier}: {} cents/month | minimum {} | maximum {} | purchased {}",
                    t.monthly_cents,
                    t.minimum,
                    t.maximum.map_or("uncapped".into(), |n| n.to_string()),
                    t.purchased
                        .map_or("per assignment".into(), |n| n.to_string())
                )?;
                for band in &t.bands {
                    writeln!(
                        ui.out,
                        "    After {} units: {} cents/month per additional unit",
                        band.after, band.monthly_cents
                    )?;
                }
                if t.planned_additions > 0 {
                    writeln!(ui.out, "    Planned additions: {}", t.planned_additions)?;
                }
                if t.access_loss_releases_license {
                    writeln!(
                        ui.out,
                        "    Access loss releases a license under the saved terms, not permission to act"
                    )?;
                }
            }
            for (key, meter) in &c.meters {
                writeln!(
                    ui.out,
                    "  {key} ({:?}): {} included, {} cents per started block of {}",
                    meter.basis, meter.included, meter.block_cents, meter.block_size
                )?;
            }
            writeln!(
                ui.out,
                "  Discounted seat spend floor: {} cents/month",
                c.minimum_monthly_cents
            )?;
            if let Some(terms) = &c.commitment {
                writeln!(
                    ui.out,
                    "  Combined billable seats ({}): minimum {} | maximum {} | shortfall {} cents per missing seat/month before discount",
                    terms.tiers.join(", "),
                    terms.minimum,
                    terms.maximum.map_or("uncapped".into(), |n| n.to_string()),
                    terms.shortfall_monthly_cents
                )?;
            }
            if let Some(p) = &c.proration {
                writeln!(
                    ui.out,
                    "  Top-up proration: {} of {} days",
                    p.remaining_days, p.period_days
                )?;
            }
            if let Some(terms) = &c.true_up {
                writeln!(
                    ui.out,
                    "  {:?} peak billing from {}",
                    terms.frequency, terms.start
                )?;
                for (tier, rate) in &terms.tiers {
                    writeln!(
                        ui.out,
                        "    {tier}: {} opening seats | {} net cents/year per extra seat",
                        rate.opening, rate.annual_cents
                    )?;
                }
            }
        } else if let Some(Pricing::Figma {
            currency,
            model,
            tiers,
        }) = p.pricing
        {
            writeln!(ui.out, "{key} | {currency} | {model:?}")?;
            for seat in crate::Seat::ALL {
                let rate = &tiers[seat.as_str()];
                write!(ui.out, "  {seat}: {} cents/month", rate.monthly_cents)?;
                if let Some(stock) = rate.purchased {
                    write!(ui.out, " | purchased {stock}")?;
                }
                writeln!(ui.out)?;
            }
        } else if p.application == "figma" {
            writeln!(ui.out, "{key} | no Figma billing configured")?;
        } else {
            writeln!(ui.out, "{key} | no pricing configured")?;
        }
    }
    Ok(())
}

pub(super) fn renewals(
    ui: &mut Terminal<'_>,
    within: Option<u16>,
    export: Option<&Path>,
    scheduled: bool,
    notice_pin: Option<Option<&str>>,
) -> Result<ExitCode> {
    let subscriptions = billing_profiles()?;
    if subscriptions.is_empty() && export.is_some() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let today = crate::people::today();
    let report = match notice_pin {
        Some(expected) => Notices::with_pin(
            &subscriptions,
            today,
            within.unwrap_or(NOTICE_WINDOW),
            expected,
        )?,
        None => Notices::from_profiles(
            &subscriptions,
            today,
            within.or(scheduled.then_some(NOTICE_WINDOW)),
        )?,
    };
    if let Some(path) = export {
        match path.extension().and_then(|s| s.to_str()) {
            Some("json") => export_json(path, &report)?,
            _ if scheduled => {
                return Err(
                    "scheduled renewal checks require a .json report including missing terms"
                        .into(),
                );
            }
            Some("ics") => calendar::export(path, &report.notices)?,
            _ => return Err("use a new .json or .ics file for renewal notices".into()),
        }
    }
    writeln!(
        ui.out,
        "Notice deadlines (UTC, as of {today}) | {} profiles | {} matching | {} without terms",
        report.profiles,
        report.notices.len(),
        report.missing.len()
    )?;
    if scheduled {
        return Ok(if report.notices.is_empty() && report.missing.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        });
    }
    if let (Some(pin), Some(days)) = (&report.notice_pin, report.within_days) {
        if report.notice_checked == Some(true) {
            writeln!(ui.out, "Notice pin matched for the {days}-day window.")?;
        } else {
            writeln!(
                ui.out,
                "Notice pin (all subscriptions, {days}-day window): {pin}"
            )?;
            writeln!(
                ui.out,
                "Review all renewal terms with `seatwise contracts list` before scheduling."
            )?;
        }
    }
    for notice in report.notices {
        let remaining = match notice.days_remaining {
            n if n < 0 => "deadline passed".to_string(),
            0 => "due today".to_string(),
            1 => "1 day left".to_string(),
            n => format!("{n} days left"),
        };
        writeln!(
            ui.out,
            "{} | renewal {} | give notice by {} | {remaining}",
            notice.profile, notice.renewal, notice.notice_deadline
        )?;
    }
    for key in report.missing {
        writeln!(ui.out, "{key} | no renewal terms configured")?;
    }
    Ok(ExitCode::SUCCESS)
}

struct Evaluation {
    rows: Vec<Finding>,
    claude_enterprise: Option<evidence::ClaudeEnterprise>,
    creative_cloud: Option<evidence::CreativeCloud>,
    incident_response: Option<evidence::IncidentResponse>,
    itsm: Option<evidence::Itsm>,
    lastpass: Option<evidence::LastPass>,
    marketo: Option<evidence::Marketo>,
    microsoft_365: Option<evidence::Microsoft365>,
    grants: Option<apps::grants::Grants>,
    id: String,
    usage: Option<Vec<u8>>,
    agreement: Option<Agreement>,
}

fn summarize(profile: &Profile, date: Date, evaluation: &Evaluation) -> Result<Summary> {
    Ok(apps::portfolio::summarize(
        profile.scope(),
        date,
        profile.policy.as_ref().ok_or("expected a mapped profile")?,
        &evaluation.rows,
        profile.contract.as_ref(),
        evaluation.usage.as_deref(),
        evaluation.agreement.as_ref(),
    ))
}

fn audit_records(rows: &[Finding], level: ReportDetails) -> Option<Vec<serde_json::Value>> {
    match level {
        ReportDetails::Summary => None,
        ReportDetails::Proposals => Some(
            rows.iter()
                .filter_map(Proposal::mapped)
                .map(|p| p.audit_record())
                .collect(),
        ),
        ReportDetails::FollowUps => Some(
            rows.iter()
                .filter_map(FollowUp::mapped)
                .map(|case| case.json())
                .collect(),
        ),
        ReportDetails::Records | ReportDetails::Emails => Some(
            rows.iter()
                .map(|row| audit_record(row, level == ReportDetails::Emails))
                .collect(),
        ),
    }
}

fn mapped_report(
    summary: &Summary,
    review_id: &str,
    rows: &[Finding],
    level: ReportDetails,
) -> serde_json::Value {
    if level == ReportDetails::Records {
        return records_report(
            summary,
            review_id,
            rows.iter().map(|r| audit_record(r, false)).collect(),
        );
    }
    let mut report = json!({"version":1,"summary":summary, "detail_level":level});
    if level.selectable() {
        report["review_id"] = json!(review_id);
    }
    if let Some(records) = audit_records(rows, level) {
        report["records"] = serde_json::Value::Array(records);
    }
    report
}

fn decision_counts(changes: usize, reviews: usize, keeps: usize) -> String {
    ForecastBasis::Proposals.counts(changes, reviews, keeps)
}

#[derive(Clone, Copy)]
enum ForecastBasis {
    Proposals,
    Accepted,
    Unchanged,
}

impl ForecastBasis {
    fn movements(self) -> Option<&'static str> {
        match self {
            Self::Proposals => Some("proposals"),
            Self::Accepted => Some("accepted changes"),
            Self::Unchanged => None,
        }
    }

    fn counts(self, changes: usize, reviews: usize, keeps: usize) -> String {
        let label = self.movements().unwrap_or("modeled changes");
        format!("{label}: {changes} | reviews: {reviews} | keeps: {keeps}")
    }
}

pub(super) fn export_json(path: &Path, report: &impl Serialize) -> Result<()> {
    write_json(path, report, None)
}

fn write_json(path: &Path, report: &impl Serialize, max_mib: Option<u64>) -> Result<()> {
    if !path.extension().is_some_and(|e| e == "json") {
        return Err("use a new .json file for application reports".into());
    }
    write_private_file(path, "report", |mut file| {
        serde_json::to_writer_pretty(&mut file, report)?;
        if let Some(limit) = max_mib {
            if file.metadata()?.len() > limit * 1024 * 1024 {
                return Err(format!("report exceeds {limit} MiB").into());
            }
        }
        file.sync_all()?;
        Ok(())
    })
}

fn ownership(
    ui: &mut Terminal<'_>,
    profile: Profile,
    csv: Option<&Path>,
    date: Option<Date>,
    json: bool,
    check: grants::Check<'_>,
) -> Result<ExitCode> {
    let policy = profile
        .policy
        .as_ref()
        .ok_or("use the Figma People workflow")?;
    if profile.grants.is_none() {
        return Err("configure independent grant evidence with `app edit` option 11 first".into());
    }
    let (csv, date, inbox) = source(Some(&profile), csv, date, None)?;
    if json && csv.is_none() && inbox.is_none() {
        return Err("save a dated inventory or inbox, or supply --csv and --as-of".into());
    }
    let (path, date) = super::export_source(ui, csv, date, inbox)?;
    if date > crate::people::today() {
        return Err("future inventory date; check the UTC export date".into());
    }
    let mut exports = grants::Exports::default();
    let grants = exports
        .read(&profile, date, None)?
        .ok_or("missing grant evidence")?;
    let bytes = read_evidence(&path, "assignment CSV")?;
    let inventory = bytes.as_slice();
    let show_records = match check {
        grants::Check::SavedDirect => {
            let counts = profile.compare_saved_direct(&grants, inventory, |path, kind| {
                exports.dependency(path, Some(kind), None)
            })?;
            return grants::Comparison::from(counts).show(ui, &profile, date, json);
        }
        grants::Check::SavedGroups => {
            let counts = profile.compare_saved_groups(&grants, inventory, |path, kind| {
                exports.dependency(path, Some(kind), None)
            })?;
            return grants::Comparison::from(counts).show(ui, &profile, date, json);
        }
        grants::Check::OktaGroups(mapping, report) => {
            let mapping = super::managed::read_artifact(mapping, "Okta profile map", 1)?;
            profile.check_group_map(&mapping)?;
            let counts = grants.compare_okta_groups(
                profile.scope(),
                inventory,
                policy,
                date,
                &mapping,
                &super::managed::read_artifact(report, "Okta groups", 16)?,
            )?;
            return grants::Comparison::OktaGroups(counts).show(ui, &profile, date, json);
        }
        grants::Check::EntraGroups(mapping, report) => {
            let mapping = super::managed::read_artifact(mapping, "Entra role map", 1)?;
            profile.check_group_map(&mapping)?;
            let counts = grants.compare_entra_groups(
                profile.scope(),
                inventory,
                policy,
                date,
                &mapping,
                &super::managed::read_artifact(report, "Entra groups", 16)?,
            )?;
            return grants::Comparison::EntraGroups(counts).show(ui, &profile, date, json);
        }
        grants::Check::Entra(mapping, report) => {
            let mapping = super::managed::read_artifact(mapping, "Entra role map", 1)?;
            profile.check_direct_map(&mapping)?;
            let counts = grants.compare_entra_roles(
                profile.scope(),
                inventory,
                policy,
                date,
                &mapping,
                &super::managed::read_artifact(report, "Entra app roles", 16)?,
            )?;
            return grants::Comparison::Entra(counts).show(ui, &profile, date, json);
        }
        grants::Check::Okta(mapping, report) => {
            let mapping = super::managed::read_artifact(mapping, "Okta profile map", 1)?;
            profile.check_direct_map(&mapping)?;
            let counts = grants.compare_okta_users(
                profile.scope(),
                inventory,
                policy,
                date,
                &mapping,
                &super::managed::read_artifact(report, "Okta app users", 16)?,
            )?;
            return grants::Comparison::Okta(counts).show(ui, &profile, date, json);
        }
        grants::Check::Owners(show_records) => show_records,
    };
    if profile.requires_directory_check() {
        exports.require_directory(&profile, &grants, inventory)?;
    }
    let (counts, records) = grants.compare_records(profile.scope(), inventory, policy, date)?;
    let matched = counts.reconciled();
    if json {
        let mut report = json!({
            "kind":"assignment_ownership", "version":if show_records { 2 } else { 1 }, "application":profile.application,
            "workspace":profile.workspace, "as_of":date.to_string(),
            "reconciled":matched, "counts":counts,
        });
        if show_records {
            report["records"] = serde_json::to_value(records)?;
        }
        writeln!(ui.out, "{report}")?;
    } else {
        grants::show_comparison(
            ui,
            &format!("{} / {}", profile.application, profile.workspace),
            date,
            &counts,
            show_records.then_some(&records),
        )?;
        writeln!(
            ui.out,
            "{} No changes or approvals.",
            if matched {
                "All assignments matched."
            } else {
                "Ownership needs review."
            }
        )?;
    }
    Ok(if matched {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}

fn evaluate_bytes(
    profile: &Profile,
    bytes: &[u8],
    date: Date,
    coverage: &mut portfolio::Coverage,
) -> Result<Evaluation> {
    let agreement = coverage.agreement(profile)?;
    let mut digest = apps::portfolio::document::ReviewId::new(profile, date, agreement.as_ref())?;
    let (evaluated, grants) = evaluate_assignments(profile, bytes, date, coverage, &mut digest)?;
    let evidence::Evaluated {
        rows,
        claude_enterprise,
        creative_cloud,
        incident_response,
        itsm,
        lastpass,
        marketo,
        microsoft_365,
        ..
    } = evaluated;
    let usage = read_usage(profile)?;
    Ok(Evaluation {
        rows,
        claude_enterprise,
        creative_cloud,
        incident_response,
        itsm,
        lastpass,
        marketo,
        microsoft_365,
        grants,
        id: digest.finish(usage.as_deref(), bytes),
        usage,
        agreement,
    })
}

fn evaluate_assignments(
    profile: &Profile,
    bytes: &[u8],
    date: Date,
    coverage: &mut portfolio::Coverage,
    digest: &mut apps::portfolio::document::ReviewId,
) -> Result<(evidence::Evaluated, Option<apps::grants::Grants>)> {
    let policy = profile
        .policy
        .as_ref()
        .ok_or("use the Figma review workflow for People exports")?;
    let grants = coverage
        .grants
        .audit(profile, date, bytes, digest, Some(&mut coverage.checks))?;
    let mut evaluated =
        coverage
            .subscriptions
            .evaluate(profile.scope(), bytes, policy, date, grants.as_ref())?;
    for (key, link) in &profile.required_by {
        let addon = load(key)?;
        let policy = profile.dependent_policy(link, &addon)?;
        let (csv, stamp, inbox) = source(Some(&addon), None, None, None)?;
        let (path, stamp) = match (coverage.originals.get(key), csv, stamp, inbox) {
            (Some(original), _, _, _) => (original.clone(), stamp.unwrap_or(date)),
            (None, Some(path), Some(day), None) => (path.to_owned(), day),
            (None, None, None, Some(dir)) => super::activity::pickup(dir, crate::people::today())?,
            _ => return Err("save a dated add-on inventory or inbox first".into()),
        };
        if stamp != date {
            return Err(
                format!("linked profile {key} requires the same UTC inventory date").into(),
            );
        }
        let input = read_evidence(&path, "linked add-on inventory")?;
        let snapshot = coverage.snapshot(key, &addon, stamp, &input)?;
        if addon.requires_directory_check() {
            coverage
                .grants
                .audit(&addon, stamp, &input, digest, None)
                .map_err(|error| format!("linked profile {key}: {error}"))?;
        }
        let assignments = addon
            .scope()
            .evaluate(input.as_slice(), policy, date, None)?;
        coverage.check_saved_roster(&addon, &assignments)?;
        evidence::protect_base(&mut evaluated.rows, link, &assignments)?;
        digest.linked(snapshot.profile, snapshot.inventory);
    }
    Ok((evaluated, grants))
}

fn read_usage(profile: &Profile) -> Result<Option<Vec<u8>>> {
    profile
        .usage
        .as_deref()
        .map(|path| super::managed::read_artifact(path, "metered usage statement", 64))
        .transpose()
}

fn audit_joined(
    ui: &mut Terminal<'_>,
    profile: &Profile,
    bytes: &[u8],
    date: Date,
) -> Result<&'static str> {
    profile.check_mapped_headers(bytes)?;
    audit_summary(
        ui,
        profile,
        bytes,
        date,
        &mut portfolio::Coverage::default(),
    )?;
    Ok("No file written. No licenses changed.")
}

fn audit_summary(
    ui: &mut Terminal<'_>,
    profile: &Profile,
    bytes: &[u8],
    date: Date,
    coverage: &mut portfolio::Coverage,
) -> Result<(Summary, Evaluation)> {
    let evaluation = evaluate_bytes(profile, bytes, date, coverage)?;
    coverage.check_saved_roster(profile, &evaluation.rows)?;
    let summary = summarize(profile, date, &evaluation)?;
    display_mapped_summary(ui, &summary, &evaluation)?;
    Ok((summary, evaluation))
}

pub(super) fn audit(
    ui: &mut Terminal<'_>,
    profile: &Profile,
    (path, date): (&Path, Date),
    scheduled: bool,
    show: Option<Show>,
    export: Option<&Path>,
    level: ReportDetails,
) -> Result<Summary> {
    let bytes = read_evidence(path, "assignment CSV")?;
    let mut coverage = portfolio::Coverage::default();
    coverage.check_dependencies = scheduled;
    let (summary, evaluation) = audit_summary(ui, profile, &bytes, date, &mut coverage)?;
    if let Some(file) = export {
        export_json(
            file,
            &mapped_report(&summary, &evaluation.id, &evaluation.rows, level),
        )?;
    }
    let group = if ui.input.is_some()
        && show.is_none()
        && export.is_none()
        && ui.confirm("Show individual emails and activity?", false)?
    {
        Show::All
    } else {
        show.unwrap_or(Show::Summary)
    };
    display_rows(ui, &evaluation.rows, group)?;
    writeln!(ui.out, "No licenses changed.")?;
    Ok(summary)
}

fn display_mapped_summary(
    ui: &mut Terminal<'_>,
    summary: &Summary,
    evaluation: &Evaluation,
) -> Result<()> {
    let Evaluation {
        rows,
        claude_enterprise,
        creative_cloud,
        incident_response,
        itsm,
        lastpass,
        marketo,
        microsoft_365,
        ..
    } = evaluation;
    writeln!(
        ui.out,
        "{} / {} | {} UTC | manual only\nassignments: {} | {}",
        summary.application,
        summary.workspace,
        summary.as_of,
        summary.audited,
        decision_counts(summary.changes, summary.reviews, summary.keeps)
    )?;
    if let Some(counts) = claude_enterprise {
        writeln!(
            ui.out,
            "Claude Enterprise: {} assigned | {} pending invitations | {} purchased | {} available | not invoice savings",
            counts.assigned, counts.pending_invites, counts.purchased, counts.available
        )?;
    }
    if let Some(counts) = creative_cloud {
        writeln!(
            ui.out,
            "Creative Cloud: {} named users | allocations: {} user + {} API = {} used of {} purchased",
            rows.len(),
            counts.named_allocations,
            counts.api_allocations,
            counts.used_licenses,
            counts.purchased_seats,
        )?;
    }
    if let Some(counts) = incident_response {
        writeln!(
            ui.out,
            "Datadog Incident Response: {} assigned | {} committed | {} above commitment now | billing peak unknown",
            counts.assigned, counts.committed, counts.above_commitment
        )?;
    }
    if let Some(counts) = itsm {
        writeln!(
            ui.out,
            "ITSM Fulfiller Users: {} allocated | {} purchased | {} over-allocated | not an invoice estimate",
            counts.allocated, counts.purchased, counts.over_allocated
        )?;
    }
    if let Some(counts) = lastpass {
        writeln!(
            ui.out,
            "LastPass: {} enrolled + {} reserved = {} consumed of {} purchased | {} available | not invoice savings",
            counts.enrolled, counts.reserved, counts.consumed, counts.purchased, counts.available
        )?;
    }
    if let Some(counts) = marketo {
        writeln!(
            ui.out,
            "Marketo: {} of {} users including {} API-only | {} of {} additional packs unused | not invoice savings",
            rows.len(),
            counts.total_seats,
            counts.api_only_users,
            counts.unused_packs,
            counts.additional_packs
        )?;
    }
    if let Some(counts) = microsoft_365 {
        writeln!(
            ui.out,
            "Microsoft 365: {} assigned of {} enabled units | direct only: {} | one group only: {} | multiple paths: {}",
            rows.len(),
            counts.enabled_units,
            counts.direct_only,
            counts.group_only,
            counts.multiple_paths,
        )?;
    }
    if rows.first().is_some_and(|r| r.billing_eligible.is_some()) {
        let eligible = rows
            .iter()
            .filter(|r| r.billing_eligible == Some(true))
            .count();
        writeln!(
            ui.out,
            "Slack Fair Billing: {eligible} of {} paid roles last reported eligible | not an invoice",
            rows.len()
        )?;
    }
    if summary.activity_gaps {
        writeln!(ui.out, "Incomplete activity coverage.")?;
    }
    if let Some(o) = &summary.opportunities {
        writeln!(
            ui.out,
            "Inactive: {} | underutilized: {} | cheaper tier identified: {} (overlapping)",
            o.inactive,
            o.underutilized,
            o.overlicensed.map_or("unpriced".into(), |n| n.to_string())
        )?;
    }
    display_estimate(ui, summary, ForecastBasis::Proposals)
}

fn display_renewal_split(
    ui: &mut Terminal<'_>,
    currency: &str,
    split: crate::apps::contracts::RenewalSplit<impl Into<i128>>,
    basis: ForecastBasis,
) -> Result<()> {
    write!(
        ui.out,
        "  Annual renewal breakdown | without assignment changes {currency} {}",
        super::export::decimal(split.without_changes_cents.into()),
    )?;
    if let Some(label) = basis.movements() {
        write!(
            ui.out,
            " | from {label} {currency} {}",
            super::export::decimal(split.from_changes_cents.into())
        )?;
    }
    writeln!(ui.out)?;
    Ok(())
}

fn display_stock(
    ui: &mut Terminal<'_>,
    stock: &apps::contracts::Stock,
    basis: ForecastBasis,
) -> Result<()> {
    write!(ui.out, "    {} assigned", stock.projected)?;
    if let Some(label) = basis.movements() {
        write!(ui.out, " after {label}")?;
    }
    if let (Some(unused), Some(reusable)) = (stock.unused_now, stock.reusable_after) {
        write!(
            ui.out,
            " | {unused} unused now | {reusable} reusable after | {} extra needed",
            stock.additional_needed
        )?;
    }
    writeln!(ui.out)?;
    Ok(())
}

fn display_selection_estimate(
    ui: &mut Terminal<'_>,
    summary: &Summary,
    basis: ForecastBasis,
) -> Result<()> {
    display_estimate(ui, summary, basis)?;
    let bill = summary
        .billing
        .as_ref()
        .or_else(|| summary.agreement.as_ref()?.before_agreement.as_ref());
    if let Some(bill) = bill {
        for (tier, stock) in &bill.inventory {
            if stock.purchased.is_some() && stock.assigned != stock.projected {
                writeln!(ui.out, "  {tier}: {} assigned now", stock.assigned)?;
                display_stock(ui, stock, basis)?;
            }
        }
    }
    Ok(())
}

fn display_estimate(ui: &mut Terminal<'_>, summary: &Summary, basis: ForecastBasis) -> Result<()> {
    if let Some(share) = &summary.agreement {
        writeln!(
            ui.out,
            "Part of agreement {}. No standalone estimate; price all {} subscriptions together.",
            share.terms.id,
            share.terms.members.len()
        )?;
    }
    if let Some(b) = &summary.billing {
        writeln!(
            ui.out,
            "{} | current monthly {} | estimated next-month savings {} | potential annual renewal savings {}",
            b.currency,
            super::export::decimal(b.current_monthly_cents.into()),
            super::export::decimal(b.next_month_savings_cents.into()),
            super::export::decimal(b.renewal_annual_savings_cents.into())
        )?;
        if let Some(split) = b.renewal_split {
            display_renewal_split(ui, &b.currency, split, basis)?;
        }
        display_usage(ui, &b.currency, b.usage.as_ref())?;
        if let Some(cents) = b.cost_avoidance_monthly_cents {
            writeln!(
                ui.out,
                "Estimated monthly cost avoidance on planned additions: {} {}",
                b.currency,
                super::export::decimal(cents.into())
            )?;
        }
        display_top_up(ui, &b.currency, b.prorated_top_up_cents)?;
    }
    if let Some(reason) = &summary.limitation {
        writeln!(ui.out, "No cost estimate: {reason}.")?;
    }
    Ok(())
}

fn display_usage(
    ui: &mut Terminal<'_>,
    currency: &str,
    usage: Option<&apps::contracts::UsageCosts>,
) -> Result<()> {
    if let Some(u) = usage {
        writeln!(
            ui.out,
            "Includes {} metered charges held constant: {currency} {} active users, {currency} {} consumption.",
            u.month,
            super::export::decimal(u.active_user_cents.into()),
            super::export::decimal(u.consumption_cents.into())
        )?;
    }
    Ok(())
}

fn display_top_up(ui: &mut Terminal<'_>, currency: &str, cents: Option<i64>) -> Result<()> {
    if let Some(cents) = cents {
        writeln!(
            ui.out,
            "Current-cycle prorated top-up cost: {currency} {}",
            super::export::decimal(cents.into())
        )?;
    }
    Ok(())
}

fn display_rows(ui: &mut Terminal<'_>, rows: &[Finding], group: Show) -> Result<()> {
    if group == Show::Proposals {
        for proposal in rows.iter().filter_map(Proposal::mapped) {
            super::review::show_proposal(ui, &proposal)?;
        }
        return Ok(());
    }
    for row in rows.iter().filter(|r| match group {
        Show::Summary | Show::Proposals => false,
        Show::Changes => matches!(r.outcome, Outcome::Propose(_)),
        Show::Reviews | Show::FollowUps => r.outcome == Outcome::Review,
        Show::Keeps => r.outcome == Outcome::Keep,
        Show::All => true,
    }) {
        if group == Show::FollowUps {
            writeln!(
                ui.out,
                "  Record {}: {} | {}",
                row.record, row.license, row.reason
            )?;
            for signal in row.unresolved_activity() {
                let kind = match signal.kind {
                    evidence::SignalKind::Ordinary => "general",
                    evidence::SignalKind::Premium => "premium",
                    evidence::SignalKind::Bundled => "bundled",
                };
                match signal.csv_column {
                    Some(n) => writeln!(ui.out, "    Check {kind} activity in CSV column {n}.")?,
                    None => writeln!(
                        ui.out,
                        "    Missing {kind} activity column. Check the profile mapping."
                    )?,
                }
            }
            continue;
        }
        write!(
            ui.out,
            "\n  Record {}  {}  |  {}",
            row.record,
            row.email.as_str().escape_debug(),
            row.license
        )?;
        match row.outcome {
            Outcome::Keep => write!(ui.out, "  |  Keep")?,
            Outcome::Review => write!(ui.out, "  |  Manual review")?,
            Outcome::Propose(action) => {
                if let Some(target) = &row.target {
                    write!(ui.out, " -> {target}")?;
                }
                write!(ui.out, "  |  Proposed: {action:?}")?;
            }
        }
        if let Some(owner) = row.owner {
            write!(ui.out, "  |  Owner: {owner:?}")?;
        }
        writeln!(ui.out, "\n    {}", row.reason)?;
        for signal in &row.observations {
            let state = if let Some(day) = signal.last {
                let period = signal
                    .period_start
                    .map_or_else(|| day.to_string(), |start| format!("{start} to {day}"));
                match signal.recent {
                    Some(true) => format!("{period}, recent"),
                    Some(false) => format!("{period}, outside window"),
                    None if signal.period_start.is_some() => format!("{period}, crosses cutoff"),
                    None => format!("{period}, before assignment"),
                }
            } else {
                "unknown".to_owned()
            };
            writeln!(
                ui.out,
                "    {:?} {}: {state} ({} days)",
                signal.kind, signal.column, signal.window_days
            )?;
        }
    }
    Ok(())
}
