use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{Cli, Command, Result, Terminal, load_config, parse_date, setup, write_private_file};
use super::{ReportDetails, Show};
use crate::apps::contracts::agreement::{Agreement, Contribution};
use crate::apps::evidence::{self, Finding, Outcome, Policy};
use crate::apps::grants::{FlatSource, Source as GrantSource};
use crate::apps::{
    self, ActivityHistory, CATALOG, EvidenceDate, NativeReport, Periods, Profile, SourceKind,
};

pub(super) mod agreements;
mod calendar;
mod grants;
pub(super) mod handoff;
pub(super) mod invoices;
pub use invoices::ContractCommand;
pub(super) mod portfolio;
mod reader;
mod wizard;

const ROOT: &str = "seatwise.d";

/// Local application management. No implicit network discovery.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AppMenu {
    #[command(subcommand)]
    command: Option<AppCommand>,
}

/// Application catalog and profile operations.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AppCommand {
    /// Compare aggregate-only portfolio JSON files by run date.
    History {
        /// Summary files produced by audit --all.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// New private HTML dashboard with one section per run date.
        #[arg(long)]
        dashboard: Option<PathBuf>,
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
    },
    /// Compare editions, evidence sources, provisioning and pricing offline.
    Plans {
        /// Exact application key from `app catalog`.
        application: String,
        /// Include the complete catalog assessment and sources for each plan.
        #[arg(long)]
        json: bool,
    },
    /// Check profile settings, plan prerequisites and reader eligibility offline.
    Check {
        /// Local profile key.
        profile: String,
        /// Print local collection paths, roster fields and supported report periods.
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
    /// Compare a mapped inventory with independent grant evidence. Exit 3 for unresolved assignments.
    Ownership {
        /// Local profile key with a configured grant source.
        profile: String,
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
        /// mapped, signals-v1, api or a native report format listed by app check.
        #[arg(long, default_value = "mapped")]
        source: String,
        /// New private .csv file.
        #[arg(long)]
        out: PathBuf,
    },
    /// Create a private, blank signals-v1 CSV from a trusted assignment roster.
    Template(ImportSource),
    /// Join offline activity to a trusted assignment inventory.
    Import {
        /// Profile, roster, date, reporting period and destination.
        #[command(flatten)]
        source: ImportSource,
        /// Native usage report or a completed external collector template.
        #[arg(long, value_enum, default_value = "graph")]
        format: ImportFormat,
        /// Activity report for this roster and date (Airtable, Asana, ClickUp, Cursor, Outreach, Postman, Zendesk and Gemini: JSON, otherwise CSV).
        #[arg(long)]
        report: PathBuf,
    },
    /// Read live activity and add a dated signal to a trusted assignment CSV.
    Fetch {
        /// Local profile key.
        profile: String,
        /// Trusted inventory including stable user_id values.
        #[arg(long)]
        roster: PathBuf,
        /// UTC inventory date (today, yesterday for Zoom, a completed day for Gong, or the Microsoft Copilot refresh date).
        #[arg(long,value_parser=parse_date)]
        as_of: Date,
        /// Check the roster offline. No credential access, vendor request or output file.
        #[arg(long, conflicts_with = "out")]
        check_only: bool,
        /// New private enriched CSV. Never overwrites input.
        #[arg(long, required_unless_present = "check_only")]
        out: Option<PathBuf>,
    },
    /// Create a local profile. Use --config to reference an existing Figma policy.
    Add(Box<AddProfile>),
    /// List configured profiles in seatwise.d.
    List,
}

/// Input contract for a local activity report.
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
    /// Zendesk Show Many Users JSON for paid agent seat review.
    Zendesk,
    /// Docker Business Desktop Insights CSV for assigned product licenses.
    Docker,
    /// Google Reports API activity JSON for Gemini in Workspace apps.
    Gemini,
    /// Webex Control Hub user management CSV for one Suite site.
    Webex,
    /// Smartsheet Seat type report for current paid Members.
    Smartsheet,
    /// External activity dates with exact account, user and entitlement matching.
    SignalsV1,
}

impl ImportFormat {
    fn native(self) -> Option<NativeReport> {
        match self {
            Self::Graph => Some(NativeReport::Graph),
            Self::Chatgpt => Some(NativeReport::Chatgpt),
            Self::Notion => Some(NativeReport::Notion),
            Self::Atlassian => Some(NativeReport::Atlassian),
            Self::Box => Some(NativeReport::Box),
            Self::GithubCopilot => Some(NativeReport::GithubCopilot),
            Self::Salesforce => Some(NativeReport::Salesforce),
            Self::Outreach => Some(NativeReport::Outreach),
            Self::Clickup => Some(NativeReport::Clickup),
            Self::Cursor => Some(NativeReport::Cursor),
            Self::Airtable => Some(NativeReport::Airtable),
            Self::Asana => Some(NativeReport::Asana),
            Self::Postman => Some(NativeReport::Postman),
            Self::Zendesk => Some(NativeReport::Zendesk),
            Self::Docker => Some(NativeReport::Docker),
            Self::Gemini => Some(NativeReport::Gemini),
            Self::Webex => Some(NativeReport::Webex),
            Self::Smartsheet => Some(NativeReport::Smartsheet),
            Self::SignalsV1 => None,
        }
    }
}

/// Source and period shared by offline collectors and their templates.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct ImportSource {
    /// Mapped application profile key.
    profile: String,
    /// Trusted roster without the activity columns supplied by the report.
    #[arg(long)]
    roster: PathBuf,
    /// UTC roster date matching the report refresh date or period end.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Actual coverage in days (Graph: 30, 90 or 180; Copilot: 90 or 180).
    #[arg(long)]
    period: u32,
    /// New private output CSV.
    #[arg(long)]
    out: PathBuf,
}

/// Inputs for a new local subscription.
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
    /// Default export. Provide a new file and date together to override it at audit time.
    #[arg(long, requires = "as_of", conflicts_with = "inbox")]
    csv: Option<PathBuf>,
    /// UTC date of the saved export.
    #[arg(long, requires = "csv", value_parser = parse_date)]
    as_of: Option<Date>,
    /// Trusted directory of dated exports.
    #[arg(long)]
    inbox: Option<PathBuf>,
    /// Subscription key for a mapped application.
    #[arg(long)]
    plan: Option<String>,
    /// Declared administrator or identity route. Never enables writes.
    #[arg(long, long_help = crate::apps::evidence::Owner::CHOICES)]
    owner: Option<String>,
    /// Complete flat grant CSV. With --assignments, include only separate authorities.
    #[arg(long)]
    grants: Option<PathBuf>,
    /// Flat grants with application account and user_id bindings, instead of --grants.
    #[arg(long, requires = "account", conflicts_with = "grants")]
    bound_grants: Option<PathBuf>,
    /// Complete directory grant-to-application mappings, paired with --memberships.
    #[arg(long, requires = "memberships")]
    assignments: Option<PathBuf>,
    /// Complete effective directory memberships, paired with --assignments.
    #[arg(long, requires = "assignments")]
    memberships: Option<PathBuf>,
    /// Direct child-to-parent group links for the same directory exports.
    #[arg(long, requires_all = ["assignments", "memberships"])]
    group_links: Option<PathBuf>,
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
    let text = fs::read_to_string(file)
        .map_err(|_| format!("cannot read profile {key}; see `seatwise app list`"))?;
    parse_profile(key, &text)
}

fn parse_profile(key: &str, text: &str) -> Result<Profile> {
    let profile: Profile = toml::from_str(text)
        .map_err(|_| format!("invalid profile {key}: check TOML, keys and types"))?;
    profile
        .validate()
        .map_err(|error| format!("invalid profile {key}: {error}"))?;
    Ok(profile)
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

// Read one snapshot per operation. Looking up both directions prevents a missing
// profile binding from silently turning a filtered audit into a standalone bill.
#[derive(Default)]
struct Agreements {
    terms: BTreeMap<String, Agreement>,
    members: BTreeMap<String, String>,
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
            let text =
                fs::read_to_string(&path).map_err(|_| format!("cannot read agreement {key}"))?;
            let terms: Agreement = toml::from_str(&text)
                .map_err(|_| format!("invalid agreement {key}: check TOML and keys"))?;
            terms.validate()?;
            if terms.id != key {
                return Err(format!("agreement ID must match filename {key}.toml").into());
            }
            for member in &terms.members {
                if book
                    .members
                    .insert(member.clone(), key.to_owned())
                    .is_some()
                {
                    return Err("a subscription cannot belong to two agreements".into());
                }
            }
            book.terms.insert(key.to_owned(), terms);
        }
        Ok(book)
    }

    fn resolve(&self, profile: &Profile) -> Result<Option<Agreement>> {
        let scope = format!("{}/{}", profile.application, profile.workspace);
        let id = self.members.get(&scope);
        if id != profile.agreement.as_ref() {
            return Err(format!("check shared agreement and profile binding for {scope}").into());
        }
        let Some(id) = id else {
            return Ok(None);
        };
        let terms = &self.terms[id];
        let contract = profile
            .contract
            .as_ref()
            .filter(|c| c.currency == terms.currency)
            .ok_or("agreement currency does not match the profile")?;
        terms.check_member(&scope, contract)?;
        Ok(Some(terms.clone()))
    }
}

fn billing_profiles() -> Result<Vec<(String, Profile, Option<Agreement>)>> {
    let book = Agreements::read()?;
    let mut coverage = portfolio::Coverage::default();
    let mut entries = Vec::new();
    let mut members = 0;
    for (key, p) in profiles()? {
        coverage.check_subscription(&p, p.account.as_deref())?;
        let terms = book.resolve(&p)?;
        members += usize::from(terms.is_some());
        entries.push((key, p, terms));
    }
    if members != book.members.len() {
        return Err(
            "missing shared agreement member; check every application/workspace binding".into(),
        );
    }
    Ok(entries)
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

fn save(ui: &mut Terminal<'_>, key: &str, profile: &Profile) -> Result<()> {
    let app = profile.validate()?;
    let file = path(key)?;
    if let Some(config) = &profile.config {
        load_config(config)?;
    }
    fs::create_dir_all(ROOT)?;
    let text = toml::to_string_pretty(profile)?;
    write_private_file(&file, "profile", |mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })?;
    writeln!(
        ui.out,
        "Added {} as {key}. Run `seatwise audit --app {key}`.",
        app.name
    )?;
    Ok(())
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
                let mut data = json!(app);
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
            app.name, app.id, app.category, app.activity, app.actions, app.source
        )?;
        describe(ui, app, plan)?;
        let access = app.provisioning(plan);
        writeln!(ui.out, "  {:?}: {}", access.status, access.note)?;
        if let Some(url) = access.source.filter(|url| *url != app.source) {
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

fn compare_plans(ui: &mut Terminal<'_>, app: &apps::Application, json: bool) -> Result<()> {
    if json {
        let plans = app.plans().collect::<Vec<_>>();
        writeln!(
            ui.out,
            "{}",
            json!({"kind":"application_plans", "version":1, "catalog_version":apps::CATALOG_VERSION,
                   "application":app, "plans":plans})
        )?;
        return Ok(());
    }
    writeln!(ui.out, "{} / {}\n{}", app.name, app.id, app.activity)?;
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
    writeln!(
        ui.out,
        "{:width$}  {:14} {:11} {:11} {:11} Pricing",
        "Plan", "Import", "API", "Vendor", "Rules"
    )?;
    let mut notes = BTreeMap::<_, Vec<_>>::new();
    let mut custom = false;
    for row in app.plans() {
        let c = row.capabilities;
        let import = c.native_format.map_or_else(
            || format!("{:?}", c.activity_import),
            |f| f.key().to_owned(),
        );
        let rules = match c.manual_policy {
            None if c.changes == apps::Support::Conditional => "Seat pilot",
            None => "Seat review",
            Some(policy) if policy.operator_defined => {
                custom = true;
                "Custom"
            }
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
        };
        writeln!(
            ui.out,
            "{:width$}  {:14} {:11} {:11} {:11} {}",
            row.plan,
            import,
            format!("{:?}", c.activity_api),
            format!("{:?}", row.provisioning.status),
            rules,
            pricing_label(c.pricing_models, "both")
        )?;
        notes
            .entry(("Vendor", row.provisioning.note))
            .or_default()
            .push(row.plan);
        if let Some(access) = c.read_access {
            notes
                .entry(("Evidence", access))
                .or_default()
                .push(row.plan);
        }
    }
    writeln!(
        ui.out,
        "Import and API refer to native activity sources, not the inventory."
    )?;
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
            "Mapped CSV and signals-v1 are available. No automated changes."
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
        "For prerequisites and rules: seatwise app catalog {} --plan PLAN",
        app.id
    )?;
    Ok(())
}

fn describe(ui: &mut Terminal<'_>, app: &apps::Application, plan: &str) -> Result<()> {
    let c = app.capabilities(plan);
    writeln!(
        ui.out,
        "  Seatwise: inventory {:?} | activity import {:?} | activity API {:?} | changes {:?}",
        c.inventory, c.activity_import, c.activity_api, c.changes
    )?;
    if !c.plan_keys.is_empty() {
        writeln!(ui.out, "  Known plan keys: {}", c.plan_keys.join(", "))?;
    }
    let pricing = pricing_label(c.pricing_models, "prepaid or per_assignment");
    writeln!(ui.out, "  Local pricing models: {pricing}")?;
    if let Some(columns) = c.fixed_signals {
        writeln!(ui.out, "  Fixed activity columns: {}", columns.join(", "))?;
    }
    if let Some(format) = c.collector_format {
        writeln!(
            ui.out,
            "  External activity: {format} via `app template` and `app import`"
        )?;
    }
    if let Some(format) = c.native_format {
        let key = format.key();
        writeln!(ui.out, "  Native report: `app import --format {key}`")?;
    }
    if let Some(access) = c.read_access {
        writeln!(ui.out, "  Reader prerequisites: {access}")?;
    }
    if let Some(preset) = c.preset {
        writeln!(ui.out, "  Optional policy: {preset}")?;
    }
    if let Some(policy) = c.manual_policy {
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
        NativeReport::Salesforce => ImportFormat::Salesforce,
        NativeReport::Outreach => ImportFormat::Outreach,
        NativeReport::Clickup => ImportFormat::Clickup,
        NativeReport::Cursor => ImportFormat::Cursor,
        NativeReport::Airtable => ImportFormat::Airtable,
        NativeReport::Asana => ImportFormat::Asana,
        NativeReport::Postman => ImportFormat::Postman,
        NativeReport::Zendesk => ImportFormat::Zendesk,
        NativeReport::Docker => ImportFormat::Docker,
        NativeReport::Gemini => ImportFormat::Gemini,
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
    match kind {
        SourceKind::Mapped => "mapped",
        SourceKind::Collector => "signals-v1",
        SourceKind::Native(format) => format.key(),
        SourceKind::Api => "api",
    }
}

fn write_roster(ui: &mut Terminal<'_>, source: &apps::Source<'_>, out: &Path) -> Result<()> {
    let headers = source.roster.iter().chain(&source.roster_activity);
    if headers.clone().any(|h| crate::formula_like(h)) {
        return Err("rename formula-like mapped headers before exporting a roster".into());
    }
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
        SourceKind::Native(NativeReport::Graph) => "Offline Graph CSV import (--format graph)",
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
        SourceKind::Native(NativeReport::Postman) => {
            "Postman Enterprise Active users JSON (--format postman, one team, independent work required)"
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
        SourceKind::Api => "Optional reader (app fetch)",
    }
}

fn show_source(ui: &mut Terminal<'_>, source: &apps::Source<'_>) -> Result<()> {
    let date = match source.date {
        EvidenceDate::Export => "export date",
        EvidenceDate::Refresh => "report refresh date",
        EvidenceDate::PeriodEnd => "inclusive period end",
        EvidenceDate::CompletedDay => "completed day ending the report",
        EvidenceDate::Yesterday => "yesterday (last completed day)",
        EvidenceDate::Today => "today",
    };
    writeln!(ui.out, "{} | UTC {date}", source_label(source.kind))?;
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

fn check(ui: &mut Terminal<'_>, key: &str, json: bool) -> Result<()> {
    let profile = load(key)?;
    let app = profile.validate()?;
    let shared = Agreements::read()?.resolve(&profile)?;
    for (name, link) in &profile.required_by {
        profile.dependent_policy(link, &load(name)?)?;
    }
    let config = profile.config.as_deref().map(load_config).transpose()?;
    let plan = profile
        .policy
        .as_ref()
        .map(|p| p.plan.as_str())
        .or_else(|| config.as_ref()?.figma_plan().map(|p| p.as_str()))
        .unwrap_or("unknown");
    let vendor = app.provisioning(plan);
    if !json {
        writeln!(ui.out, "Catalog capabilities for this plan:")?;
        describe(ui, app, plan)?;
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
            if let Some(account) = profile
                .account
                .as_deref()
                .filter(|_| app.reader_configured(p))
            {
                apps::usage::Adapter::for_policy(app.id, account, p)?;
            }
            profile.sources()
        })
        .transpose()?;
    if json {
        let policy = profile.policy.as_ref();
        let windows = policy.map(|p| {
            p.columns()
                .map(|s| (s, p.window_for(s)))
                .collect::<std::collections::BTreeMap<_, _>>()
        });
        let mut report = json!({
            "kind":"application_check", "version":1, "catalog_version":apps::CATALOG_VERSION,
            "application":app.id, "collection":app.collection, "declared_plan":plan,
            "capabilities":app.capabilities(plan), "provisioning":vendor,
            "sources":sources, "window_days":windows, "coverage_days":policy.and_then(|p| p.coverage_days),
            "owner":policy.map(|p| p.owner), "rules":policy.map(|p| p.licenses.len()),
            "linked_addons":profile.required_by.len(),
        });
        if policy.is_some() {
            report["grant_inputs"] = grants::inputs(&profile);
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
            writeln!(
                ui.out,
                "  Starter CSV: seatwise app roster {key} --source {} --out roster.csv",
                roster_key(source.kind)
            )?;
        }
        if !sources.iter().any(|s| s.kind == SourceKind::Collector) {
            writeln!(
                ui.out,
                "External collector unavailable: a date column conflicts with a signals-v1 header."
            )?;
        }
        if sources.iter().any(|s| s.kind == SourceKind::Api) {
            writeln!(
                ui.out,
                "Optional reader configured. Permissions and upstream ownership not verified."
            )?;
        } else {
            writeln!(ui.out, "No live reader configured.")?;
        }
        if !sources
            .iter()
            .any(|s| matches!(s.kind, SourceKind::Native(_)))
        {
            let guidance = match app.id {
                "smartsheet" => {
                    "Smartsheet import requires an eligible plan, account binding and the Member activity and paid activity signals."
                }
                "webex" => {
                    "Webex import requires the suite plan, site label as account and catalog signals."
                }
                "gemini" => {
                    "Gemini imports require an eligible Workspace plan, a Google customer ID, catalog signals and at most 180 days of Workspace activity."
                }
                "outreach" => {
                    "Outreach users JSON requires an account, catalog signals and only keep or review rules for standalone seats."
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
                    "ClickUp JSON requires Enterprise, a numeric Workspace ID and standard member roles. Use mapped evidence for Max."
                }
                "cursor" => {
                    "Cursor daily usage JSON requires Enterprise and a numeric team ID. Use mapped dates for teams-legacy or teams-x."
                }
                "zendesk" => {
                    "Zendesk agent imports require the suite or support plan family and the lowercase account subdomain."
                }
                "docker" => {
                    "Desktop Insights requires Business, the organization account, catalog signals and windows covered by at most three months of data."
                }
                "salesforce" => {
                    "Salesforce imports require a listed edition, 18-character organization ID, catalog signals and only keep or review rules for base licenses."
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
    }
    if profile.csv.is_none() && profile.inbox.is_none() {
        writeln!(
            ui.out,
            "No saved source. Supply a dated CSV for each audit."
        )?;
    }
    writeln!(ui.out, "Offline settings check only. No credentials read.")?;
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
            let config = load_config(config)?;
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
        Some(AppCommand::History { files, dashboard }) => {
            portfolio::history(ui, files, dashboard.as_deref())
        }
        Some(AppCommand::Check { profile, json }) => check(ui, profile, *json),
        Some(AppCommand::GrantFormats {
            json,
            template,
            out,
        }) => match (template, out) {
            (Some(key), Some(out)) => grants::template(ui, key, out),
            (None, None) => grants::formats(ui, *json),
            _ => Err("use --template and --out together".into()),
        },
        Some(AppCommand::Ownership {
            profile,
            csv,
            as_of,
            json,
            show_records,
        }) => {
            return ownership(ui, profile, csv.as_deref(), *as_of, *json, *show_records);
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
        Some(AppCommand::Template(source)) => import(ui, source, None),
        Some(AppCommand::Import {
            source,
            format,
            report,
        }) => import(ui, source, Some((*format, report))),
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
            check_only,
            out,
        }) => {
            let destination = if *check_only {
                None
            } else {
                Some(out.as_deref().ok_or("choose --out or --check-only")?)
            };
            reader::Reader::new(profile, &reader_profile(profile)?)?.fetch(
                ui,
                roster,
                *as_of,
                destination,
            )
        }
        Some(AppCommand::Catalog { query, json, plan }) => catalog(
            ui,
            query.as_deref().unwrap_or_default(),
            plan.as_deref().unwrap_or("unknown"),
            *json,
        ),
        Some(AppCommand::Plans { application, json }) => {
            let app = apps::find(application)
                .ok_or("unknown application; use a key from `seatwise app catalog`")?;
            compare_plans(ui, app, *json)
        }
        Some(AppCommand::List) => list(ui, &profiles()?),
        Some(AppCommand::Add(options)) => {
            let AddProfile {
                application,
                name,
                workspace,
                account,
                csv,
                as_of,
                inbox,
                plan,
                owner,
                grants,
                bound_grants,
                assignments,
                memberships,
                group_links,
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
                    || bound_grants.is_some()
                    || assignments.is_some()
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
            let mut policy = if *host_periods {
                app.host_period_policy(plan.as_deref().unwrap_or("unknown"))?
            } else if *recommended {
                app.recommended_policy_for(plan.as_deref().unwrap_or("unknown"))?
            } else {
                Policy {
                    signals: app.signals.iter().map(|s| s.to_string()).collect(),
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
                && matches!(
                    app.collection,
                    apps::Collection::CopilotReport | apps::Collection::GongDaily
                )
            {
                policy.signals.push("last_active".into());
            }
            let flat = bound_grants
                .clone()
                .map(|bound| FlatSource::Bound { bound })
                .or_else(|| grants.clone().map(FlatSource::Legacy));
            save(
                ui,
                key,
                &Profile {
                    version: 1,
                    application: application.clone(),
                    workspace: workspace.clone().unwrap_or_else(|| key.to_owned()),
                    account: account.clone(),
                    config: figma.then(|| config.to_owned()),
                    policy: (!figma).then_some(policy),
                    renewal: None,
                    contract: None,
                    agreement: None,
                    csv: csv.clone(),
                    as_of: as_of.map(|d| d.to_string()),
                    inbox: inbox.clone(),
                    grants: match (assignments, memberships) {
                        (Some(assignments), Some(memberships)) => Some(GrantSource::Directory {
                            assignments: assignments.clone(),
                            memberships: memberships.clone(),
                            group_links: group_links.clone(),
                            flat,
                        }),
                        _ => flat.map(GrantSource::Flat),
                    },
                    usage: None,
                    required_by: Default::default(),
                    access_checks: access_checks.clone(),
                },
            )
        }
        None if ui.input.is_none() => catalog(ui, "", "unknown", false),
        None => home(ui, config),
    }?;
    Ok(ExitCode::SUCCESS)
}

fn import(
    ui: &mut Terminal<'_>,
    source: &ImportSource,
    input: Option<(ImportFormat, &Path)>,
) -> Result<()> {
    let ImportSource {
        profile,
        roster,
        as_of,
        period,
        out,
    } = source;
    if *as_of > crate::people::today()
        || !out.extension().is_some_and(|e| e == "csv")
        || out.try_exists()?
    {
        return Err("use a non-future refresh date and a new .csv output".into());
    }
    let p = load(profile)?;
    let policy = p
        .policy
        .as_ref()
        .ok_or("use the native Figma People workflow")?;
    let roster = fs::read(roster).map_err(|_| "cannot read trusted roster")?;
    let csv = match input {
        None => p.scope().template(policy, &roster, *as_of, *period)?,
        Some((format, file)) => {
            let report = fs::read(file).map_err(|_| "cannot read activity report")?;
            if let Some(native) = format.native() {
                let csv = native.import(p.scope(), policy, &roster, &report, *as_of, *period)?;
                if native.bounded_events() {
                    warn_event_limit(ui, *period, policy.window_for(&policy.signals[0]))?;
                }
                csv
            } else {
                p.scope()
                    .import(policy, &roster, &report, *as_of, *period)?
            }
        }
    };
    write_private_file(out, "activity CSV", |mut f| {
        f.write_all(&csv)?;
        f.sync_all()?;
        Ok(())
    })?;
    if input.is_none() {
        writeln!(
            ui.out,
            "Private template saved. Fill only the activity dates, then use `seatwise app import {profile} --format signals-v1`."
        )?;
    } else {
        writeln!(
            ui.out,
            "Private CSV saved. Run `seatwise audit --app {profile} <CSV> --as-of {as_of}`. No licenses changed."
        )?;
    }
    Ok(())
}

fn home(ui: &mut Terminal<'_>, config: &Path) -> Result<()> {
    ui.step("Seatwise / Applications")?;
    let entries = profiles()?;
    if entries.is_empty() {
        writeln!(
            ui.out,
            "No profiles yet. Choose 1 to connect an application."
        )?;
    } else {
        list(ui, &entries)?;
        if entries
            .iter()
            .all(|(_, p)| p.csv.is_some() || p.inbox.is_some())
        {
            ui.step("\nLicense and financial overview")?;
            if let Err(err) = portfolio::run(ui, &[], false, None, None, ReportDetails::Summary) {
                writeln!(ui.out, "Overview unavailable: {err}")?;
            }
        } else {
            writeln!(
                ui.out,
                "Save a dated source for each profile to unlock the overview."
            )?;
        }
    }
    loop {
        ui.step("\nWhat would you like to do?")?;
        writeln!(
            ui.out,
            "  1  Connect an application\n  2  Audit one profile\n  3  Audit all applications\n  4  Review recommendations\n  5  View contract terms\n  6  Review renewal deadlines\n  7  Export executive report\n  8  Compare audit history\n  9  Check profile settings\n 10  Edit subscription settings\n 11  Verify a manual worklist\n 12  Estimate peak-seat overages\n 13  Prepare, import or fetch activity evidence\n 14  Review proposals across profiles\n 15  Prepare blank verification templates\n 16  Reconcile paid invoices\n 17  Create or edit a shared agreement\n 18  Change agreement members or split an invoice\n 19  Save a billing scope for past invoices\n 20  Compare inventory and assignment owners\n 21  Prepare assignment evidence templates\n 22  Compare a middleware dry run\n 23  Investigate manual reviews without emails\n  0  Browse the catalog"
        )?;
        let choice = ui.prompt("Choose a number or profile key, + to add, Enter to quit:")?;
        match choice.as_str() {
            "" => return Ok(()),
            "+" | "1" => {
                connect(ui, config)?;
                list(ui, &profiles()?)?;
            }
            "0" => {
                let query = ui.prompt("Search by name or category (Enter for all):")?;
                catalog(ui, &query, "unknown", false)?;
            }
            "3" | "7" => {
                let dest = if choice == "7" {
                    Some(PathBuf::from(
                        ui.prompt("New report path (.html, .csv or .json):")?,
                    ))
                } else {
                    None
                };
                let code = portfolio::run(
                    ui,
                    &[],
                    false,
                    None,
                    dest.as_deref(),
                    ReportDetails::Summary,
                )?;
                if code != ExitCode::SUCCESS {
                    return Err("portfolio audit did not complete".into());
                }
                if dest.is_some() {
                    writeln!(ui.out, "Private portfolio report saved.")?;
                }
            }
            "5" => contracts(ui)?,
            "6" => {
                let path = ui.prompt("New private .ics or .json path (Enter for screen only):")?;
                let _ = renewals(
                    ui,
                    None,
                    (!path.is_empty()).then(|| Path::new(&path)),
                    false,
                )?;
            }
            "8" => {
                let mut files = vec![PathBuf::from(ui.prompt("Portfolio summary JSON path:")?)];
                loop {
                    let path = ui.prompt("Another summary path (Enter to finish):")?;
                    if path.is_empty() {
                        break;
                    }
                    files.push(path.into());
                }
                portfolio::history(ui, &files, None)?;
            }
            "9" => {
                let key = ui.prompt("Profile key:")?;
                check(ui, &key, false)?;
            }
            "10" => {
                let key = ui.prompt("Profile key (Enter to cancel):")?;
                if !key.is_empty() {
                    wizard::edit(ui, &key)?;
                }
            }
            "11" => handoff::guided_verify(ui, handoff::Check::Observed)?,
            "15" => handoff::guided_verify(ui, handoff::Check::Template)?,
            "22" => handoff::guided_verify(ui, handoff::Check::DryRun)?,
            "13" => guided_import(ui)?,
            "14" => handoff::guided_portfolio(ui)?,
            "17" | "18" => {
                let id = ui.prompt("Shared agreement key (Enter to cancel):")?;
                if !id.is_empty() {
                    agreements::manage(ui, &id, choice == "18")?;
                }
            }
            "16" | "19" => invoices::guided(ui, choice == "19")?,
            "20" => {
                let key = ui.prompt("Profile with independent grants (Enter to cancel):")?;
                if !key.is_empty() {
                    let show_records =
                        ui.confirm("Show CSV record numbers for unresolved assignments?", false)?;
                    let _ = ownership(ui, &key, None, None, false, show_records)?;
                }
            }
            "21" => grants::guided(ui)?,
            "23" => {
                let key = ui.prompt("Profile key or * for all profiles (Enter to cancel):")?;
                if !key.is_empty() {
                    let path =
                        ui.prompt("New private follow-up report (.json, Enter for screen only):")?;
                    let export = (!path.is_empty()).then(|| PathBuf::from(path));
                    audit_profile(
                        ui,
                        (key != "*").then_some(key),
                        export,
                        ReportDetails::FollowUps,
                    )?;
                }
            }
            "12" => {
                let key = ui.prompt("Prepaid profile key (Enter to cancel):")?;
                if !key.is_empty() {
                    let peaks = ui.prompt("Peak statement CSV for completed periods:")?;
                    let output =
                        ui.prompt("New private estimate JSON path (Enter for screen only):")?;
                    invoices::true_up(
                        ui,
                        &key,
                        Path::new(&peaks),
                        (!output.is_empty()).then(|| Path::new(&output)),
                    )?;
                }
            }
            _ => {
                let key = if matches!(choice.as_str(), "2" | "4") {
                    ui.prompt("Profile key:")?
                } else {
                    choice.clone()
                };
                let export = if choice == "4" {
                    let path = ui.prompt(
                        "Save private audit records without emails (.json, Enter for screen only):",
                    )?;
                    (!path.is_empty()).then(|| PathBuf::from(path))
                } else {
                    None
                };
                if let Some(file) = export.as_deref() {
                    let profile = load(&key)?;
                    if profile.policy.is_some() {
                        handoff::guided(ui, &key, &profile, file)?;
                        continue;
                    }
                }
                audit_profile(ui, Some(key), export, ReportDetails::Records)?;
            }
        }
    }
}

fn guided_import(ui: &mut Terminal<'_>) -> Result<()> {
    let profile = ui.prompt("Profile key (Enter to cancel):")?;
    if profile.is_empty() {
        return Ok(());
    }
    let p = load(&profile)?;
    let app = p.validate()?;
    if p.policy.is_none() {
        writeln!(
            ui.out,
            "Use Audit one profile with your Figma People export."
        )?;
        return Ok(());
    }
    let sources = p.sources()?;
    let collector = sources.iter().find(|s| s.kind == SourceKind::Collector);
    if collector.is_some() {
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
    let native = sources.iter().find_map(|s| match s.kind {
        SourceKind::Native(format) => Some((format, s)),
        _ => None,
    });
    if let Some((format, _)) = native {
        writeln!(
            ui.out,
            "3  Import a native {} {} (--format {})",
            app.name,
            if matches!(
                format,
                NativeReport::Clickup
                    | NativeReport::Cursor
                    | NativeReport::Airtable
                    | NativeReport::Asana
                    | NativeReport::Postman
                    | NativeReport::Outreach
                    | NativeReport::Zendesk
                    | NativeReport::Gemini
            ) {
                "JSON"
            } else {
                "CSV"
            },
            format.key()
        )?;
    }
    let reader = p.account.is_some() && app.has_reader();
    if reader {
        writeln!(
            ui.out,
            "4  Review optional API reader and local credential options"
        )?;
    }
    writeln!(ui.out, "5  Create a blank assignment roster")?;
    let choice = ui.prompt("Choose a number (Enter to cancel):")?;
    let (format, source) = match (choice.as_str(), collector, native) {
        ("", ..) => return Ok(()),
        ("1", Some(s), _) => (None, s),
        ("2", Some(s), _) => (Some(ImportFormat::SignalsV1), s),
        ("3", _, Some((format, s))) => (Some(native_import(format)), s),
        ("4", ..) if reader => return reader::Reader::new(&profile, &p)?.guided(ui),
        ("5", ..) => {
            for (i, source) in sources.iter().enumerate() {
                writeln!(ui.out, "{}  {}", i + 1, source_label(source.kind))?;
            }
            let selected = ui.prompt("Roster source number (Enter to cancel):")?;
            if selected.is_empty() {
                return Ok(());
            }
            let source = selected
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| sources.get(i))
                .ok_or("choose an available roster source")?;
            show_source(ui, source)?;
            let out = ui.prompt("New private roster .csv path (Enter to cancel):")?;
            if out.is_empty() {
                return Ok(());
            }
            return write_roster(ui, source, Path::new(&out));
        }
        _ => return Err("choose an available activity source".into()),
    };
    show_source(ui, source)?;
    let roster = ui
        .prompt("Trusted roster CSV without the supplied activity columns:")?
        .into();
    let report = if let Some(format) = format {
        let prompt = match format {
            ImportFormat::Outreach => "Counted Outreach users JSON:",
            ImportFormat::Asana => "Redacted Asana login pages JSON (never raw audit logs):",
            ImportFormat::Postman => {
                "Postman Active users JSON with team query and complete pages:"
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
            ImportFormat::Webex => "Control Hub user management CSV with site license columns:",
            ImportFormat::Smartsheet => "Smartsheet Seat type report CSV for this plan:",
            _ => "Activity report CSV:",
        };
        Some((format, PathBuf::from(ui.prompt(prompt)?)))
    } else {
        None
    };
    let as_of = parse_date(&ui.prompt(
        if matches!(
            source.date,
            EvidenceDate::PeriodEnd | EvidenceDate::CompletedDay
        ) {
            "UTC period end and roster date (YYYY-MM-DD):"
        } else if format == Some(ImportFormat::Docker) {
            "UTC Insights Last updated and inventory date (YYYY-MM-DD):"
        } else if source.date == EvidenceDate::Refresh {
            "UTC Graph refresh and inventory date (YYYY-MM-DD):"
        } else {
            "UTC export date (YYYY-MM-DD):"
        },
    )?)?;
    let period = ui
        .prompt("Continuous coverage in days:")?
        .parse::<u32>()
        .map_err(|_| "expected a whole number of days")?;
    if !source.periods.as_ref().is_some_and(|p| p.accepts(period)) {
        return Err("choose a report period matching the displayed coverage requirements".into());
    }
    let out = ui.prompt("New private CSV path:")?.into();
    import(
        ui,
        &ImportSource {
            profile,
            roster,
            as_of,
            period,
            out,
        },
        report
            .as_ref()
            .map(|(format, path)| (*format, path.as_path())),
    )
}

fn connect(ui: &mut Terminal<'_>, config: &Path) -> Result<()> {
    let query = ui
        .prompt("Search applications (Enter for all):")?
        .to_ascii_lowercase();
    let mut found = false;
    for app in CATALOG.iter().filter(|app| matches_query(app, &query)) {
        writeln!(
            ui.out,
            "  {:25} {} / {:?}",
            app.id, app.name, app.collection
        )?;
        found = true;
    }
    if !found {
        writeln!(
            ui.out,
            "No matches. Choose custom to map your own inventory."
        )?;
    }
    let id = ui.prompt("Application key:")?;
    let app = apps::find(&id).ok_or("unknown application")?;
    let key = ui.prompt("Profile key (Enter for application key):")?;
    let key = if key.is_empty() { &id } else { &key };
    if path(key)?.try_exists()? {
        return Err("profile already exists".into());
    }
    let figma = id == "figma";
    if figma && !config.try_exists()? {
        compare_plans(ui, app, false)?;
        setup::init(ui, config, false)?;
        if !config.try_exists()? {
            return Ok(());
        }
    }
    let mut profile = new_profile(app, key.to_owned(), figma.then(|| config.to_owned()));
    if !figma {
        wizard::configure(ui, app, &mut profile)?;
    } else {
        wizard::source(ui, &mut profile)?;
    }
    save(ui, key, &profile)
}

fn new_profile(app: &apps::Application, workspace: String, config: Option<PathBuf>) -> Profile {
    Profile {
        version: 1,
        application: app.id.to_owned(),
        workspace,
        account: None,
        config,
        policy: None,
        renewal: None,
        contract: None,
        agreement: None,
        csv: None,
        as_of: None,
        inbox: None,
        grants: None,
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
) -> Result<()> {
    let code = super::execute(
        &Cli {
            config: crate::config::DEFAULT_FILE_NAME.into(),
            directory: None,
            activity: None,
            command: Command::Audit {
                all: key.is_none(),
                only: vec![],
                app: key,
                csv: None,
                as_of: None,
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

pub(super) fn contracts(ui: &mut Terminal<'_>) -> Result<()> {
    let mut listed = BTreeSet::new();
    for (key, p, shared) in billing_profiles()? {
        if let Some(terms) = shared {
            if listed.insert(terms.id.clone()) {
                writeln!(
                    ui.out,
                    "Agreement {} | {} | {} subscriptions | shared floor {} then fixed {} cents/month",
                    terms.id,
                    terms.currency,
                    terms.members.len(),
                    terms.minimum_monthly_cents,
                    terms.fixed_monthly_cents
                )?;
                agreements::show_commitment(ui, &terms)?;
            }
            writeln!(
                ui.out,
                "{key} contributes to agreement {} (one combined invoice)",
                terms.id
            )?;
        }
        if let Some(c) = p.contract {
            writeln!(
                ui.out,
                "{key} | {} | {:?} | {} bps discount | fixed {} cents/month",
                c.currency, c.model, c.discount_bps, c.fixed_monthly_cents
            )?;
            for (tier, t) in c.tiers {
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
                for band in t.bands {
                    writeln!(
                        ui.out,
                        "    After {} units: {} cents/month per additional unit",
                        band.after, band.monthly_cents
                    )?;
                }
                if t.planned_additions > 0 {
                    writeln!(ui.out, "    Planned additions: {}", t.planned_additions)?;
                }
            }
            for (key, meter) in c.meters {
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
            if let Some(terms) = c.commitment {
                writeln!(
                    ui.out,
                    "  Combined billable seats ({}): minimum {} | maximum {} | shortfall {} cents per missing seat/month before discount",
                    terms.tiers.join(", "),
                    terms.minimum,
                    terms.maximum.map_or("uncapped".into(), |n| n.to_string()),
                    terms.shortfall_monthly_cents
                )?;
            }
            if let Some(p) = c.proration {
                writeln!(
                    ui.out,
                    "  Top-up proration: {} of {} days",
                    p.remaining_days, p.period_days
                )?;
            }
            if let Some(terms) = c.true_up {
                writeln!(
                    ui.out,
                    "  {:?} peak billing from {}",
                    terms.frequency, terms.start
                )?;
                for (tier, rate) in terms.tiers {
                    writeln!(
                        ui.out,
                        "    {tier}: {} opening seats | {} net cents/year per extra seat",
                        rate.opening, rate.annual_cents
                    )?;
                }
            }
        } else if let Some(path) = p.config {
            let config = load_config(&path)?;
            if let Some(billing) = config.billing() {
                writeln!(
                    ui.out,
                    "{key} | {} | {:?}",
                    billing.currency(),
                    billing.model()
                )?;
                for seat in crate::Seat::ALL {
                    writeln!(
                        ui.out,
                        "  {seat}: {} cents/month",
                        billing.monthly_price_cents(seat)
                    )?;
                }
            } else {
                writeln!(ui.out, "{key} | no Figma billing configured")?;
            }
        } else {
            writeln!(ui.out, "{key} | no pricing configured")?;
        }
    }
    Ok(())
}

const NOTICE_WINDOW: u16 = 90;

#[derive(Serialize)]
struct Notice {
    profile: String,
    application: String,
    workspace: String,
    renewal: String,
    notice_deadline: String,
    days_remaining: i32,
}

pub(super) fn renewals(
    ui: &mut Terminal<'_>,
    within: Option<u16>,
    export: Option<&Path>,
    scheduled: bool,
) -> Result<ExitCode> {
    let subscriptions = billing_profiles()?;
    if subscriptions.is_empty() && export.is_some() {
        return Err("no application profiles; run `seatwise app` first".into());
    }
    let today = crate::people::today();
    let within = within.or(scheduled.then_some(NOTICE_WINDOW));
    let count = subscriptions.len();
    let mut entries = Vec::new();
    let mut missing = Vec::new();
    let mut agreements = BTreeSet::new();
    for (key, p, shared) in subscriptions {
        let (key, application, workspace, renewal) = if let Some(terms) = shared {
            if !agreements.insert(terms.id.clone()) {
                continue;
            }
            (
                format!("agreement/{}", terms.id),
                "agreement".to_owned(),
                terms.id,
                terms.renewal,
            )
        } else {
            (key, p.application, p.workspace, p.renewal)
        };
        let Some(r) = renewal else {
            missing.push(key);
            continue;
        };
        let deadline = r.deadline()?;
        let days = (deadline - today).get_days();
        if within.is_some_and(|n| days > i32::from(n)) {
            continue;
        }
        entries.push(Notice {
            profile: key,
            application,
            workspace,
            renewal: r.date,
            notice_deadline: deadline.to_string(),
            days_remaining: days,
        });
    }
    entries.sort_by_key(|n| n.days_remaining);
    if let Some(path) = export {
        match path.extension().and_then(|s| s.to_str()) {
            Some("json") => export_json(
                path,
                &json!({
                    "kind": "renewal_notices", "version": if agreements.is_empty() { 1 } else { 2 }, "as_of": today.to_string(),
                    "within_days": within, "profiles": count, "notices": entries, "missing": missing
                }),
            )?,
            _ if scheduled => {
                return Err(
                    "scheduled renewal checks require a .json report including missing terms"
                        .into(),
                );
            }
            Some("ics") => calendar::export(path, &entries)?,
            _ => return Err("use a new .json or .ics file for renewal notices".into()),
        }
    }
    writeln!(
        ui.out,
        "Notice deadlines (UTC, as of {today}) | {count} profiles | {} matching | {} without terms",
        entries.len(),
        missing.len()
    )?;
    if scheduled {
        return Ok(if entries.is_empty() && missing.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        });
    }
    for notice in entries {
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
    for key in missing {
        writeln!(ui.out, "{key} | no renewal terms configured")?;
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Summary {
    pub application: String,
    pub workspace: String,
    pub as_of: String,
    pub audited: usize,
    pub changes: usize,
    pub reviews: usize,
    pub keeps: usize,
    pub excluded: usize,
    pub quarantined: usize,
    pub activity_gaps: bool,
    pub billing: Option<crate::apps::contracts::Projection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreement: Option<Contribution>,
    pub limitation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opportunities: Option<Opportunities>,
}

impl Summary {
    pub(super) fn needs_attention(&self) -> bool {
        self.changes + self.reviews + self.quarantined > 0
            || self.limitation.is_some()
            || self.activity_gaps
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Opportunities {
    pub inactive: usize,
    pub underutilized: usize,
    pub overlicensed: Option<usize>,
}

struct Evaluation {
    rows: Vec<Finding>,
    grants: Option<apps::grants::Grants>,
    id: String,
    usage: Option<Vec<u8>>,
    agreement: Option<Agreement>,
}

fn summarize(profile: &Profile, date: Date, evaluation: &Evaluation) -> Summary {
    let rows = &evaluation.rows;
    let changes = rows
        .iter()
        .filter(|r| matches!(r.outcome, Outcome::Propose(_)))
        .count();
    let reviews = rows.iter().filter(|r| r.outcome == Outcome::Review).count();
    let (mut billing, limitation) = match profile
        .contract
        .as_ref()
        .map(|c| match evaluation.usage.as_deref() {
            Some(input) => {
                c.project_with_usage(rows, &profile.application, &profile.workspace, date, input)
            }
            None => c.project(rows),
        })
        .transpose()
    {
        Ok(billing) => (billing, None),
        Err(message) => (None, Some(message.to_string())),
    };
    let overlicensed = billing.as_ref().map(|_| {
        rows.iter()
            .filter(|r| r.outcome == Outcome::Propose(evidence::Action::Downgrade))
            .count()
    });
    let agreement = evaluation.agreement.as_ref().map(|terms| {
        let scope = format!("{}/{}", profile.application, profile.workspace);
        Contribution {
            terms: terms.clone(),
            before_agreement: billing.take(),
            minimums: profile
                .contract
                .as_ref()
                .map_or_else(BTreeMap::new, |c| terms.minimums(&scope, c)),
        }
    });
    Summary {
        application: profile.application.clone(),
        workspace: profile.workspace.clone(),
        as_of: date.to_string(),
        audited: rows.len(),
        changes,
        reviews,
        keeps: rows.len() - changes - reviews,
        excluded: 0,
        quarantined: 0,
        activity_gaps: profile
            .policy
            .as_ref()
            .is_some_and(|p| p.coverage_days.is_some_and(|n| n < p.required_days())),
        billing,
        agreement,
        limitation,
        opportunities: Some(Opportunities {
            inactive: rows
                .iter()
                .filter(|r| {
                    r.outcome != Outcome::Keep
                        && r.classification == evidence::Classification::Inactive
                })
                .count(),
            underutilized: rows
                .iter()
                .filter(|r| {
                    r.outcome != Outcome::Keep
                        && r.classification == evidence::Classification::Underutilized
                })
                .count(),
            overlicensed,
        }),
    }
}

fn detail(r: &Finding, email: bool) -> serde_json::Value {
    let mut result = json!({"record":r.record,"owner":r.owner,"grant":r.grant,"classification":r.classification,"license":r.license,"target":r.target,"outcome":r.outcome,
                        "reason":r.reason,"last_active":r.last_active.map(|v|v.to_string()),"premium":r.premium.map(|v|v.to_string())});
    if email {
        result["email"] = json!(r.email.as_str());
    }
    result
}

fn audit_record(row: &Finding, emails: bool) -> serde_json::Value {
    let mut record = detail(row, emails);
    record["activity"] = row
        .observations
        .iter()
        .map(|s| {
            let mut observation = json!({
                "column": s.column, "kind": s.kind, "window_days": s.window_days,
                "last": s.last.map(|day| day.to_string()), "recent": s.recent
            });
            if let Some(start) = s.period_start {
                observation["period_start"] = json!(start.to_string());
                observation["period_end"] = observation["last"].take();
            }
            observation
        })
        .collect();
    record
}

fn unresolved_activity(row: &Finding) -> impl Iterator<Item = &evidence::Observation> {
    row.observations.iter().filter(|s| s.recent.is_none())
}

fn follow_up_record(row: &Finding) -> serde_json::Value {
    let unresolved: Vec<_> = unresolved_activity(row)
        .map(|s| json!({"kind":s.kind, "csv_column":s.csv_column}))
        .collect();
    json!({
        "record": row.record, "license": row.license, "classification": row.classification,
        "reason": row.reason, "unresolved_activity": unresolved,
    })
}

fn audit_records(rows: &[Finding], level: ReportDetails) -> Option<Vec<serde_json::Value>> {
    match level {
        ReportDetails::Summary => None,
        ReportDetails::FollowUps => Some(
            rows.iter()
                .filter(|row| row.outcome == Outcome::Review)
                .map(follow_up_record)
                .collect(),
        ),
        ReportDetails::Records | ReportDetails::Emails => Some(
            rows.iter()
                .map(|row| audit_record(row, level == ReportDetails::Emails))
                .collect(),
        ),
    }
}

fn decision_counts(changes: usize, reviews: usize, keeps: usize) -> String {
    format!("proposals: {changes} | reviews: {reviews} | keeps: {keeps}")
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
    key: &str,
    csv: Option<&Path>,
    date: Option<Date>,
    json: bool,
    show_records: bool,
) -> Result<ExitCode> {
    let profile = load(key)?;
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
    let grants = grants::Exports::default()
        .read(&profile, date, None)?
        .ok_or("missing grant evidence")?;
    let inventory = fs::File::open(path).map_err(|_| "cannot open assignment CSV")?;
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
        writeln!(
            ui.out,
            "{} / {} | {date} UTC | {} inventory assignments",
            profile.application, profile.workspace, counts.inventory
        )?;
        for (owner, routes) in &counts.matched {
            for (kind, count) in routes {
                writeln!(ui.out, "  {count}  {owner:?} / {kind:?}")?;
            }
        }
        for (issue, count) in &counts.blocked {
            writeln!(ui.out, "  {count}  Review: {}", issue.reason())?;
        }
        if counts.grant_only > 0 {
            writeln!(
                ui.out,
                "  {}  Grant-only assignments. Reconcile the inventory before auditing.",
                counts.grant_only
            )?;
        }
        if show_records && !matched {
            grants::show_records(ui, &records)?;
        }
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
    let policy = profile
        .policy
        .as_ref()
        .ok_or("use the Figma review workflow for People exports")?;
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(
        env!("CARGO_PKG_VERSION"),
        apps::CATALOG_VERSION,
        profile,
        date.to_string(),
    ))?);
    let agreement = coverage.agreement(profile)?;
    if let Some(terms) = &agreement {
        digest.update(Sha256::digest(serde_json::to_vec(terms)?));
    }
    let grants = coverage.grants.read(profile, date, Some(&mut digest))?;
    let grants = if let Some(path) = &profile.access_checks {
        let checks = fs::read(path).map_err(|_| "cannot read access impact evidence")?;
        digest.update(Sha256::digest(&checks));
        Some(
            grants
                .ok_or("missing grant evidence")?
                .with_access_checks(checks.as_slice())?,
        )
    } else {
        grants
    };
    let mut rows = profile
        .scope()
        .evaluate(bytes, policy, date, grants.as_ref())?;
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
        let input = fs::read(path).map_err(|_| "cannot read linked add-on inventory")?;
        let snapshot = coverage.snapshot(key, &addon, stamp, &input)?;
        let assignments = addon
            .scope()
            .evaluate(input.as_slice(), policy, date, None)?;
        evidence::protect_base(&mut rows, link, &assignments)?;
        digest.update(snapshot.profile);
        digest.update(snapshot.inventory);
    }
    let usage = profile
        .usage
        .as_deref()
        .map(fs::read)
        .transpose()
        .map_err(|_| "cannot read metered usage statement")?;
    if let Some(input) = &usage {
        digest.update(Sha256::digest(input));
    }
    digest.update(bytes);
    Ok(Evaluation {
        rows,
        grants,
        id: super::managed::hex_digest(digest.finalize()),
        usage,
        agreement,
    })
}

pub(super) fn audit(
    ui: &mut Terminal<'_>,
    profile: &Profile,
    path: &Path,
    date: Date,
    show: Option<Show>,
    export: Option<&Path>,
    level: ReportDetails,
) -> Result<Summary> {
    let bytes = fs::read(path).map_err(|_| "cannot open assignment CSV")?;
    let evaluation = evaluate_bytes(profile, &bytes, date, &mut portfolio::Coverage::default())?;
    let summary = summarize(profile, date, &evaluation);
    let Evaluation {
        rows,
        id: review_id,
        ..
    } = evaluation;
    writeln!(
        ui.out,
        "{} / {} | {date} UTC | manual only\nassignments: {} | {}",
        summary.application,
        summary.workspace,
        summary.audited,
        decision_counts(summary.changes, summary.reviews, summary.keeps)
    )?;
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
    display_estimate(ui, &summary)?;
    if let Some(file) = export {
        let mut report = json!({"version":1,"summary":summary, "detail_level":level});
        if matches!(level, ReportDetails::Records | ReportDetails::Emails) {
            report["review_id"] = json!(review_id);
        }
        if let Some(records) = audit_records(&rows, level) {
            report["records"] = serde_json::Value::Array(records);
        }
        export_json(file, &report)?;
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
    display_rows(ui, &rows, group)?;
    writeln!(ui.out, "No licenses changed.")?;
    Ok(summary)
}

fn display_renewal_split(
    ui: &mut Terminal<'_>,
    currency: &str,
    split: crate::apps::contracts::RenewalSplit<impl Into<i128>>,
) -> Result<()> {
    writeln!(
        ui.out,
        "  Annual renewal breakdown | without assignment changes {currency} {} | from proposals {currency} {}",
        super::export::decimal(split.without_changes_cents.into()),
        super::export::decimal(split.from_changes_cents.into())
    )?;
    Ok(())
}

fn display_estimate(ui: &mut Terminal<'_>, summary: &Summary) -> Result<()> {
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
            display_renewal_split(ui, &b.currency, split)?;
        }
        if let Some(u) = &b.usage {
            writeln!(
                ui.out,
                "Includes {} metered charges held constant: {} {} active users, {} {} consumption.",
                u.month,
                b.currency,
                super::export::decimal(u.active_user_cents.into()),
                b.currency,
                super::export::decimal(u.consumption_cents.into())
            )?;
        }
        if let Some(cents) = b.cost_avoidance_monthly_cents {
            writeln!(
                ui.out,
                "Estimated monthly cost avoidance on planned additions: {} {}",
                b.currency,
                super::export::decimal(cents.into())
            )?;
        }
        if let Some(cents) = b.prorated_top_up_cents {
            writeln!(
                ui.out,
                "Current-cycle prorated top-up cost: {} {}",
                b.currency,
                super::export::decimal(cents.into())
            )?;
        }
    }
    if let Some(reason) = &summary.limitation {
        writeln!(ui.out, "No cost estimate: {reason}.")?;
    }
    Ok(())
}

fn display_rows(ui: &mut Terminal<'_>, rows: &[Finding], group: Show) -> Result<()> {
    for row in rows.iter().filter(|r| match group {
        Show::Summary => false,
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
            for signal in unresolved_activity(row) {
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
