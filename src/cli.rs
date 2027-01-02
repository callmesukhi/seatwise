//! Local setup, read-only seat audits and opt-in provider commands.

mod activity;
mod apps;
mod credential;
mod demo;
mod doctor;
mod entra;
mod export;
mod figma;
mod history;
mod install;
mod managed;
mod notify;
mod okta;
mod provider;
mod review;
mod setup;

use std::env;
use std::fs::{self, File};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::builder::styling::{AnsiColor, Style};
use clap::{Parser, Subcommand, ValueEnum};
use jiff::civil::Date;

use crate::config::DEFAULT_FILE_NAME;
use crate::people::{HeaderError, InventoryWindow, parse_export_date as parse_date, today};
use crate::recommendation::gap_text;
use crate::report::Report;
use crate::{Config, ConfigError, ConfigIssue, ImportError, People, read_people};

pub use activity::ActivityCommand;
pub use apps::handoff::{Handoff, Snapshot, Verify};
pub use apps::{AppCommand, AppMenu, ContractCommand};
pub use entra::EntraCommand;
pub use figma::FigmaCommand;
pub use history::batches::{CaptureObservations, CheckReceipt};
pub use managed::monthly::Monthly;
pub use notify::NotifyCommand;
pub use okta::OktaCommand;
pub use provider::ProviderCommand;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Local-first application license auditing and optimization.
#[derive(Debug, Parser)]
#[command(
    name = "seatwise",
    version,
    arg_required_else_help = true,
    long_about = "Audit application licenses locally. Live integrations require explicit commands.\n\
                  Seatwise never deactivates people or removes them from your organization.",
    after_help = "Try `seatwise demo` without setup, `seatwise home` for your home workspace or `seatwise app` for this directory."
)]
pub struct Cli {
    /// Policy file to read, or create with init.
    #[arg(long, global = true, default_value = DEFAULT_FILE_NAME, value_name = "PATH")]
    pub config: PathBuf,
    /// Trusted local directory CSV for protected groups, departments and verified Figma IDs.
    #[arg(long, global = true, value_name = "CSV")]
    pub directory: Option<PathBuf>,
    /// Supplement the People CSV with a local Activity Logs file and dated directory IDs.
    #[arg(long, global = true, value_name = "JSON", requires = "directory")]
    pub activity: Option<PathBuf>,
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// Options for the offline portfolio report.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct PortfolioReport {
    /// Use the configured portfolio, not a standalone People export.
    #[arg(long, required = true)]
    pub all: bool,
    /// Restrict the report to these profile keys.
    #[arg(long, value_delimiter = ',')]
    pub only: Vec<String>,
    /// Group assignments by application, keeping multi-application invoices separate.
    #[arg(long)]
    pub by_application: bool,
    /// Print the application overview as aggregate JSON without local names.
    #[arg(long, requires = "by_application")]
    pub json: bool,
    /// Save a new .html, .csv or .json summary. With --by-application, use .html or .json.
    #[arg(long)]
    pub export: Option<PathBuf>,
}

/// Local history options.
// Keep the argument builder out of the top-level frame on small debug stacks.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct HistoryOptions {
    /// Summary JSON (repeat for each month).
    #[arg(long, value_name = "JSON", required_unless_present = "snapshot")]
    report: Vec<PathBuf>,
    /// Pre-change JSON and its sibling receipt (repeat for each batch).
    #[arg(long, value_name = "JSON", required_unless_present = "report")]
    snapshot: Vec<PathBuf>,
    /// Save an aggregate-only, self-contained HTML dashboard.
    #[arg(long, value_name = "HTML")]
    dashboard: Option<PathBuf>,
    /// Also show individual record numbers and transitions in the terminal only.
    #[arg(long, requires = "snapshot")]
    show_records: bool,
    /// Include monthly contract projections in the terminal and dashboard.
    #[arg(long, requires = "report")]
    financials: bool,
}

/// Subcommands.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Compare fictional license and billing scenarios offline, without reading your workspace.
    Demo {
        /// Include the sample seat changes and the evidence behind the proposals.
        #[arg(long)]
        show_proposals: bool,
    },
    /// Install or remove the CLI for this user from a verified, extracted release archive.
    Install {
        /// Reuse an identical install, try the demo, or create or open a workspace in a terminal.
        #[arg(long, conflicts_with_all = ["upgrade_from", "rollback_to"])]
        welcome: bool,
        /// Replace only an existing executable with this SHA-256, keeping a rollback copy.
        #[arg(long, value_name = "SHA256")]
        upgrade_from: Option<String>,
        /// Restore this previous executable only if the installed CLI still matches this archive.
        #[arg(long, value_name = "SHA256", conflicts_with = "upgrade_from")]
        rollback_to: Option<String>,
        /// Remove only the installed executable matching this archive and the supplied SHA-256.
        #[arg(long, value_name = "SHA256", conflicts_with_all = ["welcome", "upgrade_from", "rollback_to"])]
        remove: Option<String>,
    },
    /// Create or reopen Seatwise Workspace in your home folder after terminal confirmation.
    Home,
    /// Choose an application, browse capabilities or configure a local workspace.
    App(AppMenu),
    /// Review a profile, preview a selection or export manual instructions. Never applies changes.
    Review(Handoff),
    /// Record pending decisions in a terminal or check a reply offline. No workspace needed.
    Decide {
        /// Decision sheet from review --decision-template or a previous decide session.
        sheet: PathBuf,
        /// Require this independently confirmed SHA-256 for the input sheet.
        #[arg(long, value_name = "SHA256")]
        sheet_sha256: Option<String>,
        /// Compare a reply with the sheet sent, without opening the editor or writing a file.
        #[arg(long, value_name = "ORIGINAL", requires_all = ["original_sha256", "sheet_sha256"])]
        check_against: Option<PathBuf>,
        /// Independently retained SHA-256 of the exact sheet sent.
        #[arg(long, value_name = "SHA256", requires = "check_against")]
        original_sha256: Option<String>,
        /// Print checked reply counts in JSON. No proposals or references.
        #[arg(long, requires = "check_against")]
        json: bool,
    },
    /// Recheck a mapped worklist and save private pre-change assignments for later verification.
    Snapshot(Snapshot),
    /// Prepare blank observations, compare effective access or check a middleware dry run.
    Verify(Verify),
    /// Manage contracts, plan renewals, estimate overages or reconcile invoices.
    Contracts {
        /// Defaults to list.
        #[command(subcommand)]
        command: Option<ContractCommand>,
    },
    /// Show upcoming renewals and notice deadlines.
    Renewals {
        /// Include deadlines within this many days, plus overdue entries.
        #[arg(long)]
        within: Option<u16>,
        /// Write a private .json report or an all-day .ics calendar without reading inventories.
        #[arg(long)]
        export: Option<PathBuf>,
        /// Require JSON and check the next 90 days by default. Exit 3 for a due or missing deadline.
        #[arg(long, requires = "export")]
        scheduled: bool,
        /// Capture all subscriptions, notice terms and the window (default 90 days) for review.
        #[arg(long, conflicts_with_all = ["scheduled", "expect_notice_pin"])]
        show_notice_pin: bool,
        /// Require the previously reviewed notice settings and window (default 90 days).
        #[arg(long, value_name = "SHA256")]
        expect_notice_pin: Option<String>,
    },
    /// Summarize the portfolio offline without saving any personal records.
    Report(PortfolioReport),
    /// Audit a named application, or a standalone Figma People CSV, without changing seats.
    #[command(group(clap::ArgGroup::new("source").args(["csv","inbox","app","all"]).multiple(true)),
              group(clap::ArgGroup::new("dated").args(["as_of","inbox","app","all"]).multiple(true)),
              group(clap::ArgGroup::new("batch").args(["scheduled","expect_date","expect_scope","expect_counts","require_ownership","expect_mapped_pin","expect_ownership_pin","expect_figma_pin","expect_settings_pin"]).multiple(true)
                  .conflicts_with_all(["show","report_details","departments"])))]
    Audit {
        /// Audit saved profiles together, offline. Detailed or scheduled portfolios use JSON.
        #[arg(long, conflicts_with_all=["app","csv","inbox","as_of","departments","directory","activity"])]
        all: bool,
        /// Restrict --all to these profile keys (repeat or comma separate).
        #[arg(long, requires = "all", value_delimiter = ',')]
        only: Vec<String>,
        /// Profile key from `seatwise app list`.
        #[arg(long)]
        app: Option<String>,
        /// Figma People CSV or mapped assignment CSV for --app. Prompted for if not saved.
        csv: Option<PathBuf>,
        /// Pick up the newest fresh people-YYYY-MM-DD.csv in this trusted delivery directory.
        #[arg(long, value_name = "DIR", conflicts_with_all = ["csv", "as_of"])]
        inbox: Option<PathBuf>,
        /// UTC date the CSV was exported. Prompted for in a terminal if omitted.
        #[arg(long, value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Option<Date>,
        /// Skip the menu. Summary, proposals and follow-ups omit emails and individual activity dates.
        #[arg(long, value_enum)]
        show: Option<Show>,
        /// Save a new .json report. Portfolios support .html and .csv summaries; single Figma audits also support .md and .xlsx.
        #[arg(long, value_name = "PATH")]
        export: Option<PathBuf>,
        /// File contents, independent of --show. Defaults to summary (no personal details).
        #[arg(long, value_enum, requires = "export")]
        report_details: Option<ReportDetails>,
        /// Include named department totals from the dated directory in the private report.
        #[arg(long, requires = "export")]
        departments: bool,
        /// Run once offline for a scheduler. Save totals only; use today's or yesterday's UTC export.
        /// Exit 3 for findings or incomplete evidence, 0 for a clear audit.
        #[arg(long, requires_all = ["source", "dated", "export"])]
        scheduled: bool,
        /// Require every selected inventory to match this fresh UTC day. Never overrides its date.
        #[arg(long, requires = "scheduled", value_name = "YYYY-MM-DD", value_parser = parse_date)]
        expect_date: Option<Date>,
        /// Require the same application/workspace pairs as a trusted full portfolio summary.
        // Clap can waive a required --all when a conflicting source was supplied.
        #[arg(long, requires_all = ["scheduled", "all"], value_name = "JSON",
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        expect_scope: Option<PathBuf>,
        /// With --expect-scope, also match audited, excluded and quarantined counts per subscription.
        #[arg(long, requires_all = ["expect_scope", "scheduled", "all"],
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        expect_counts: bool,
        /// Require independent grants for every mapped assignment in a full scheduled audit.
        #[arg(long, requires_all = ["scheduled", "all"],
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        require_ownership: bool,
        /// Match the reviewed mapped assignment set from app check --all --show-mapped-pin. Excludes Figma.
        #[arg(long, requires_all = ["scheduled", "all"], value_name = "SHA256",
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        expect_mapped_pin: Option<String>,
        /// Match assignments, grants and required provider bindings from app check --all --show-ownership-pin. Implies --require-ownership. Excludes Figma.
        #[arg(long, requires_all = ["scheduled", "all"], value_name = "SHA256",
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity", "expect_mapped_pin"])]
        expect_ownership_pin: Option<String>,
        /// Match every Figma assignment and protection against app check --all --show-figma-pin.
        #[arg(long, requires_all = ["scheduled", "all"], value_name = "SHA256",
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        expect_figma_pin: Option<String>,
        /// Match policies, contracts and sources from app check --all --show-settings-pin.
        #[arg(long, requires_all = ["scheduled", "all"], value_name = "SHA256",
            conflicts_with_all = ["only", "app", "csv", "inbox", "as_of", "directory", "activity"])]
        expect_settings_pin: Option<String>,
    },
    /// Review a fresh export in a terminal. Offline unless you specify --live.
    Monthly(Monthly),
    /// Collect supplemental file activity using your Enterprise internal OAuth app.
    #[command(subcommand)]
    Activity(ActivityCommand),
    /// Explicitly notify a private HTTPS webhook with aggregate counts only.
    #[command(subcommand)]
    Notify(NotifyCommand),
    /// Check a pinned Figma Direct, Okta or Entra execution receipt offline. Never retries writes.
    CheckReceipt(CheckReceipt),
    /// Create private observations.json from four trusted Figma CSVs. Exit 3 saves findings needing review.
    CaptureObservations(CaptureObservations),
    /// Compare selected local audit summaries and change receipts. Never connects to providers.
    History(HistoryOptions),
    /// Set up seat owners, policies and optional billing. Never overwrites a file.
    Init {
        /// Write offline, audit-only defaults without prompting.
        #[arg(long)]
        defaults: bool,
    },
    /// Check policy, local prerequisites and optional evidence without reading credentials.
    Doctor {
        /// Figma People CSV to check for import problems.
        csv: Option<PathBuf>,
        /// Also check freshness and directory coverage for the actual UTC export date.
        #[arg(long, requires = "csv", value_name = "YYYY-MM-DD", value_parser = parse_date)]
        as_of: Option<Date>,
    },
    /// Manage a Figma Direct connection, preview, approve or verify changes.
    #[command(subcommand)]
    Figma(FigmaCommand),
    /// Check Okta assignment groups, preview, approve or verify changes.
    #[command(subcommand)]
    Okta(OktaCommand),
    /// Check Microsoft Entra ID groups, preview, approve or verify changes.
    #[command(subcommand)]
    Entra(EntraCommand),
    /// Check additional directory mappings and compare them with Figma. No writes.
    Provider {
        /// Upstream directory or local SDK export.
        #[arg(value_enum)]
        name: crate::config::ProviderKind,
        /// Explicit directory operation.
        #[command(subcommand)]
        command: ProviderCommand,
    },
}

/// A single seat owner to inspect. Directory readers cannot apply changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// Figma Direct.
    Figma,
    /// Okta assignment groups.
    Okta,
    /// Microsoft Entra ID security groups.
    Entra,
    /// A read-only directory comparison.
    Directory(crate::config::ProviderKind),
}

impl std::str::FromStr for Owner {
    type Err = &'static str;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "figma" => Ok(Self::Figma),
            "okta" => Ok(Self::Okta),
            "entra" => Ok(Self::Entra),
            other => crate::config::ProviderKind::from_str(other, false)
                .map(Self::Directory)
                .map_err(|_| "choose figma, okta, entra, google, onelogin, jumpcloud, pingone, keycloak or custom"),
        }
    }
}

impl Owner {
    fn key(self) -> &'static str {
        match self {
            Self::Figma => "figma_direct",
            Self::Okta => "okta",
            Self::Entra => "entra",
            Self::Directory(kind) => kind.as_str(),
        }
    }
}

/// What to display after an audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Show {
    /// Aggregate counts and any configured financial estimates.
    Summary,
    /// Proposed seat changes.
    Changes,
    /// Proposed changes by CSV record, without emails or activity dates.
    Proposals,
    /// Cases that need manual review.
    Reviews,
    /// Manual reviews by CSV record, without emails or activity dates.
    FollowUps,
    /// People keeping their current seats.
    Keeps,
    /// All recommendations in export order.
    All,
}

/// How much personal information to save in a report, independent of `--show`.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, ValueEnum, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ReportDetails {
    /// Aggregate counts and any configured financial estimates.
    #[default]
    Summary,
    /// Summary plus proposals by CSV record, without emails or activity dates.
    Proposals,
    /// Summary plus manual review records and reasons, without emails or activity dates.
    FollowUps,
    /// Also include CSV record numbers, decisions and evidence.
    Records,
    /// Also include normalized email addresses.
    Emails,
}

impl ReportDetails {
    fn selectable(self) -> bool {
        matches!(self, Self::Proposals | Self::Records | Self::Emails)
    }

    fn review_level(entry: &serde_json::Value) -> Option<Self> {
        match entry["detail_level"].as_str()? {
            "proposals" => Some(Self::Proposals),
            "records" => Some(Self::Records),
            "emails" => Some(Self::Emails),
            _ => None,
        }
    }
}

impl Command {
    /// The subcommand as typed on the command line.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Command::Demo { .. } => "demo",
            Command::Install { .. } => "install",
            Command::Home => "home",
            Command::App(_) => "app",
            Command::Review(_) => "review",
            Command::Decide { .. } => "decide",
            Command::Snapshot(_) => "snapshot",
            Command::Verify(_) => "verify",
            Command::Contracts { .. } => "contracts",
            Command::Renewals { .. } => "renewals",
            Command::Report(_) => "report",
            Command::Audit { .. } => "audit",
            Command::Monthly(_) => "monthly",
            Command::Activity(_) => "activity",
            Command::Notify(_) => "notify",
            Command::CheckReceipt(_) => "check-receipt",
            Command::CaptureObservations(_) => "capture-observations",
            Command::History(_) => "history",
            Command::Init { .. } => "init",
            Command::Doctor { .. } => "doctor",
            Command::Figma(_) => "figma",
            Command::Okta(_) => "okta",
            Command::Entra(_) => "entra",
            Command::Provider { .. } => "provider",
        }
    }
}

/// Runs a parsed command line and returns the process exit code.
pub fn run(cli: &Cli) -> ExitCode {
    // Don't hold stdin's lock across the hidden-token or selection prompts.
    let mut input = io::stdin();
    let mut output = io::stdout();
    let interactive = input.is_terminal() && output.is_terminal();
    let mut input = io::BufReader::new(&mut input);
    let color = output.is_terminal()
        && env::var_os("NO_COLOR").is_none()
        && env::var_os("TERM").is_none_or(|term| term != "dumb");
    let mut ui = Terminal {
        input: interactive.then_some(&mut input),
        out: &mut output,
        color,
    };
    match execute(cli, &mut ui).and_then(|code| {
        ui.out.flush()?;
        Ok(code)
    }) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("seatwise {}: {error}", cli.command.name());
            ExitCode::FAILURE
        }
    }
}

struct Terminal<'a> {
    input: Option<&'a mut dyn BufRead>,
    out: &'a mut dyn Write,
    color: bool,
}

impl Terminal<'_> {
    fn style(&self, color: AnsiColor) -> Style {
        if self.color {
            color.on_default().bold()
        } else {
            Style::new()
        }
    }

    fn step(&mut self, label: &str) -> io::Result<()> {
        if self.input.is_some() {
            let accent = self.style(AnsiColor::Cyan);
            writeln!(self.out, "{accent}{label}{accent:#}")?;
            self.out.flush()?;
        }
        Ok(())
    }

    fn prompt(&mut self, label: &str) -> Result<String> {
        Ok(self.read_line(label)?.trim().to_owned())
    }

    fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        let prompt = format!("{label} {}", if default { "[Y/n]" } else { "[y/N]" });
        loop {
            match self.prompt(&prompt)?.to_ascii_lowercase().as_str() {
                "" => return Ok(default),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => writeln!(self.out, "  Enter y or n.")?,
            }
        }
    }

    fn read_line(&mut self, label: &str) -> Result<String> {
        let accent = self.style(AnsiColor::Cyan);
        let input = self.input.as_mut().ok_or("a terminal is required")?;
        write!(self.out, "{accent}  >{accent:#} {label} ")?;
        self.out.flush()?;
        let mut answer = String::new();
        if input.read_line(&mut answer)? == 0 {
            return Err("input ended; cancelled".into());
        }
        Ok(answer)
    }
}

fn check_evidence(cli: &Cli) -> Result<()> {
    if cli.directory.is_none() {
        if cli.activity.is_some() {
            return Err("--activity requires --directory".into());
        }
        return Ok(());
    }
    match &cli.command {
        Command::Audit { .. }
        | Command::Monthly(_)
        | Command::Doctor { as_of: Some(_), .. }
        | Command::Figma(FigmaCommand::Preview { .. } | FigmaCommand::Apply { .. })
        | Command::Okta(OktaCommand::Preview { .. } | OktaCommand::Apply { .. })
        | Command::Entra(EntraCommand::Preview { .. } | EntraCommand::Apply { .. })
        | Command::Provider {
            command: ProviderCommand::Preview { .. },
            ..
        } => Ok(()),
        Command::Doctor { .. } if cli.activity.is_some() => {
            Err("checking --activity requires `doctor <CSV> --as-of YYYY-MM-DD`".into())
        }
        Command::Doctor { .. } => Ok(()),
        Command::Figma(FigmaCommand::Verify { .. })
        | Command::Okta(OktaCommand::Verify { .. })
        | Command::Entra(EntraCommand::Verify { .. }) => {
            if cli.activity.is_some() {
                return Err("verify accepts --directory for identity, not --activity".into());
            }
            Ok(())
        }
        _ => Err("this command does not use --directory or --activity".into()),
    }
}

fn execute(cli: &Cli, ui: &mut Terminal<'_>) -> Result<ExitCode> {
    check_evidence(cli)?;
    let config_at = |path: &Path| -> Result<Config> {
        let mut policy = load_config(path)?;
        if let Some(path) = &cli.directory {
            policy = policy.with_directory(managed::open_artifact(
                path,
                "trusted directory CSV",
                crate::apps::EVIDENCE_MIB,
            )?)?;
        }
        if let Some(path) = &cli.activity {
            policy.activity = Some(activity::load(&policy, path)?);
        }
        Ok(policy)
    };
    let config = || config_at(&cli.config);
    match &cli.command {
        Command::Demo { show_proposals } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("demo uses only built-in examples, not --config".into());
            }
            demo::run(ui, *show_proposals)
        }
        Command::Install {
            welcome,
            upgrade_from,
            rollback_to,
            remove,
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("install does not use --config".into());
            }
            install::run(
                ui,
                *welcome,
                upgrade_from.as_deref(),
                rollback_to.as_deref(),
                remove.as_deref(),
            )
        }
        Command::Home => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("home uses the workspace's own settings, not --config".into());
            }
            install::open_home(ui, false)?;
            Ok(())
        }
        Command::App(menu) => return apps::run(ui, &cli.config, menu),
        Command::Report(PortfolioReport {
            all,
            only,
            by_application,
            json,
            export,
        }) => {
            if !all || cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("report --all uses each profile's own configuration".into());
            }
            if *by_application {
                apps::portfolio::applications(ui, only, export.as_deref(), *json)?;
                return Ok(ExitCode::SUCCESS);
            }
            return apps::portfolio::run(
                ui,
                only,
                None,
                None,
                export.as_deref(),
                ReportDetails::Summary,
            );
        }
        Command::Review(options) => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("review uses the named profile, not --config".into());
            }
            apps::handoff::run(ui, options)
        }
        Command::Decide {
            sheet,
            sheet_sha256,
            check_against,
            original_sha256,
            json,
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("decide does not use --config".into());
            }
            match (check_against, original_sha256, sheet_sha256.as_deref()) {
                (Some(original), Some(pin), Some(reply_pin)) => {
                    apps::handoff::decisions::check_response(
                        ui, original, pin, sheet, reply_pin, *json,
                    )
                }
                (None, None, pin) if !json => apps::handoff::decisions::edit(ui, sheet, pin),
                _ => Err(
                    "checking a reply requires the original sheet and both SHA-256 values".into(),
                ),
            }
        }
        Command::Snapshot(options) => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("snapshot uses saved mapped profiles, not --config".into());
            }
            apps::handoff::snapshot::capture(ui, options)
        }
        Command::Verify(options) => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("verify does not use --config".into());
            }
            return apps::handoff::verify(ui, options);
        }
        Command::Contracts {
            command: Some(ContractCommand::Capacity(options)),
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("contracts capacity uses only the supplied pairs, not --config".into());
            }
            options.run(ui)
        }
        Command::Contracts {
            command:
                Some(ContractCommand::Outlook {
                    from,
                    within,
                    json,
                    export,
                }),
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("contracts outlook uses only the saved summary, not --config".into());
            }
            apps::portfolio::outlook(ui, from, *within, export.as_deref(), *json)
        }
        Command::Contracts {
            command:
                Some(ContractCommand::Snapshot {
                    from_month,
                    through_month,
                    export,
                }),
        } => apps::invoices::snapshot(ui, from_month.as_str()..=through_month.as_str(), export),
        Command::Contracts {
            command:
                Some(ContractCommand::Reconcile {
                    invoices,
                    from_month,
                    through_month,
                    scope,
                    export,
                }),
        } => apps::invoices::reconcile(
            ui,
            invoices,
            from_month
                .as_deref()
                .zip(through_month.as_deref())
                .map(|(first, last)| first..=last),
            scope,
            export.as_deref(),
        ),
        Command::Contracts {
            command: Some(ContractCommand::Agreement { id, members }),
        } => apps::agreements::manage(ui, id, *members),
        Command::Contracts {
            command:
                Some(ContractCommand::TrueUp {
                    app,
                    peaks,
                    terms,
                    json,
                    export,
                }),
        } => {
            if let Some(terms) = terms {
                if cli.config != Path::new(DEFAULT_FILE_NAME) {
                    return Err(
                        "contracts true-up --terms uses the saved profile, not --config".into(),
                    );
                }
                apps::portfolio::compare_peak_terms(ui, app, peaks, terms, *json, export.as_deref())
            } else {
                apps::invoices::true_up(ui, app, peaks, *json, export.as_deref())
            }
        }
        Command::Contracts {
            command:
                Some(ContractCommand::Template {
                    profile,
                    agreement,
                    out,
                }),
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("contracts template uses the saved profile, not --config".into());
            }
            apps::portfolio::pricing_template(ui, profile, *agreement, out)
        }
        Command::Contracts {
            command:
                Some(ContractCommand::Compare {
                    profile,
                    terms,
                    unchanged,
                    review,
                    json,
                    export,
                }),
        } => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("contracts compare uses the saved profile, not --config".into());
            }
            apps::portfolio::compare_terms(
                ui,
                profile,
                terms,
                *unchanged,
                review,
                *json,
                export.as_deref(),
            )
        }
        Command::Contracts {
            command: Some(ContractCommand::List { json, export }),
        } => apps::contracts(ui, *json, export.as_deref()),
        Command::Contracts { command: None } => apps::contracts(ui, false, None),
        Command::Renewals {
            within,
            export,
            scheduled,
            show_notice_pin,
            expect_notice_pin,
        } => {
            return apps::renewals(
                ui,
                *within,
                export.as_deref(),
                *scheduled,
                (*show_notice_pin || expect_notice_pin.is_some())
                    .then_some(expect_notice_pin.as_deref()),
            );
        }
        Command::Init { defaults } => setup::init(ui, &cli.config, *defaults),
        Command::Doctor { csv, as_of } => doctor::run(ui, &config()?, csv.as_deref(), *as_of),
        Command::Monthly(options) => managed::monthly::run(ui, &config()?, options),
        Command::Activity(command) => activity::run(ui, &config()?, command),
        Command::Notify(command) => notify::run(ui, &config()?, command),
        Command::CheckReceipt(options) => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("check-receipt does not use --config".into());
            }
            return options.run(ui);
        }
        Command::CaptureObservations(options) => {
            if cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("capture-observations does not use --config".into());
            }
            return options.run(ui, false);
        }
        Command::History(HistoryOptions {
            report,
            snapshot,
            dashboard,
            show_records,
            financials,
        }) => history::run(
            ui,
            report,
            snapshot,
            dashboard.as_deref(),
            *show_records,
            *financials,
        ),
        Command::Figma(command) => figma::run(ui, &config()?, command),
        Command::Okta(command) => okta::run(ui, &config()?, command),
        Command::Entra(command) => entra::run(ui, &config()?, command),
        Command::Provider { name, command } => provider::run(ui, &config()?, *name, command),
        Command::Audit {
            all,
            only,
            app,
            csv,
            inbox,
            as_of,
            show,
            export,
            report_details,
            departments,
            scheduled,
            expect_date,
            expect_scope,
            expect_counts,
            require_ownership,
            expect_mapped_pin,
            expect_ownership_pin,
            expect_figma_pin,
            expect_settings_pin,
        } => {
            use crate::apps::portfolio::{MappedPin, SchedulePins};
            if *scheduled {
                ui.input = None;
                ui.color = false;
                if export.is_none() || show.is_some() || report_details.is_some() || *departments {
                    return Err("--scheduled requires --export and only supports totals".into());
                }
            }
            if *all {
                if cli.directory.is_some() || cli.activity.is_some() {
                    return Err("use a single Figma audit with --directory or --activity".into());
                }
                if cli.config != Path::new(DEFAULT_FILE_NAME) {
                    return Err("portfolio audits use each profile's own configuration".into());
                }
                return apps::portfolio::run(
                    ui,
                    only,
                    scheduled.then_some(apps::portfolio::ScheduleFiles {
                        expected_date: *expect_date,
                        reference: expect_scope.as_deref().map(|path| (path, *expect_counts)),
                        require_ownership: *require_ownership,
                        pins: SchedulePins {
                            settings: expect_settings_pin.as_deref(),
                            figma: expect_figma_pin.as_deref(),
                            mapped: expect_mapped_pin
                                .as_deref()
                                .map(MappedPin::Assignments)
                                .or_else(|| {
                                    expect_ownership_pin.as_deref().map(MappedPin::Ownership)
                                }),
                        }
                        .expectations(),
                    }),
                    *show,
                    export.as_deref(),
                    report_details.unwrap_or_default(),
                );
            }
            let profile = app.as_deref().map(apps::load).transpose()?;
            let window = if *scheduled {
                InventoryWindow::Fresh {
                    expected: *expect_date,
                    day: profile.as_ref().and_then(|p| p.scheduled_day),
                }
            } else {
                InventoryWindow::Historical
            };
            let saved_directory = profile
                .as_ref()
                .is_some_and(|p| p.figma_directory.is_some());
            if saved_directory && cli.directory.is_some() {
                return Err(
                    "use the profile's saved Figma evidence instead of --directory or --activity"
                        .into(),
                );
            }
            if *departments && !saved_directory && cli.directory.is_none() {
                return Err("--departments requires --directory or a saved Figma directory".into());
            }
            if profile.is_some() && cli.config != Path::new(DEFAULT_FILE_NAME) {
                return Err("use the profile's policy instead of --config with --app".into());
            }
            let (csv, as_of, inbox) =
                apps::source(profile.as_ref(), csv.as_deref(), *as_of, inbox.as_deref())?;
            let policy = profile
                .as_ref()
                .and_then(|p| p.config.as_deref())
                .unwrap_or(&cli.config);
            if ui.input.is_none() && inbox.is_none() && (csv.is_none() || as_of.is_none()) {
                return Err(format!(
                    "without a terminal, use `{}`",
                    apps::dated_audit(app.as_deref())
                )
                .into());
            }
            if let Some(profile) = profile.as_ref().filter(|p| p.policy.is_some()) {
                if cli.directory.is_some() || cli.activity.is_some() || *departments {
                    return Err("Figma evidence flags cannot be used with mapped exports".into());
                }
                let (path, date) = export_source(ui, csv, as_of, inbox)?;
                window.check(date, today())?;
                let summary = apps::audit(
                    ui,
                    profile,
                    (&path, date),
                    *scheduled,
                    *show,
                    export.as_deref(),
                    report_details.unwrap_or_default(),
                )?;
                return Ok(
                    if *scheduled && (summary.needs_attention() || summary.agreement.is_some()) {
                        ExitCode::from(3)
                    } else {
                        ExitCode::SUCCESS
                    },
                );
            }
            ui.step(&format!(
                "Seatwise / Read-only audit\n\n[1/3] Load policies from {}",
                policy.to_string_lossy().escape_debug()
            ))?;
            let config = config_at(policy)?;
            if let Some(p) = &profile {
                crate::apps::portfolio::figma_tenant(&config, p.account.as_deref())?;
            }
            ui.step("[2/3] Import Figma People")?;
            let (path, date) = export_source(ui, csv, as_of, inbox)?;
            if *scheduled || saved_directory {
                window.check(date, today())?;
            }
            let config = match &profile {
                Some(p) => apps::with_figma_evidence(p, config, date)?,
                None => config,
            };
            activity::check_date(&config, date)?;
            let people = load_audit_people(&path, open_csv(&path)?)?;
            config.check_profile_directory(&people, date)?;
            if let Some(p) = profile
                .as_ref()
                .filter(|p| *scheduled && p.scheduled_roster_sha256.is_some())
            {
                let tenant = crate::apps::portfolio::figma_tenant(&config, p.account.as_deref())?;
                let mut checks = crate::apps::portfolio::ScheduleChecks::default();
                checks.track_roster(p, false);
                checks.observe_figma(&p.workspace, tenant, date, &config, &people);
                checks.validate().map_err(|(_, message)| message)?;
            }
            ui.step("[3/3] Evaluate seat usage\n")?;
            if ui.input.is_some() && show.is_none() && export.is_none() {
                let review = review::Review {
                    people: &people,
                    config: &config,
                    date,
                };
                review.menu(ui, false, None)?;
                return Ok(ExitCode::SUCCESS);
            }
            let report = Report::audit(&people, &config, date, *departments);
            review::display(
                ui,
                &report,
                *show,
                export.as_deref(),
                report_details.unwrap_or_default(),
            )?;
            let summary = &report.summary;
            if *scheduled
                && (summary.changes > 0
                    || summary.reviews > 0
                    || summary.quarantined > 0
                    || summary.activity_gaps
                    || summary.limitation.is_some())
            {
                return Ok(ExitCode::from(3));
            }
            Ok(())
        }
    }?;
    Ok(ExitCode::SUCCESS)
}

fn export_source(
    ui: &mut Terminal<'_>,
    csv: Option<&Path>,
    as_of: Option<Date>,
    inbox: Option<&Path>,
) -> Result<(PathBuf, Date)> {
    if let Some(dir) = inbox {
        return activity::pickup(dir, today());
    }
    let path = match csv {
        Some(path) => path.to_owned(),
        None => {
            let answer = ui.prompt("CSV path:")?;
            if answer.is_empty() {
                return Err("a CSV path is required".into());
            }
            PathBuf::from(answer)
        }
    };
    let date = match as_of {
        Some(date) => date,
        None => prompt_export_date(ui, false)?.ok_or("an export date is required")?,
    };
    Ok((path, date))
}

fn prompt_export_date(ui: &mut Terminal<'_>, cancellable: bool) -> Result<Option<Date>> {
    let prompt = if cancellable {
        "UTC export date (YYYY-MM-DD, Enter to cancel):"
    } else {
        "UTC export date (YYYY-MM-DD):"
    };
    loop {
        let answer = ui.prompt(prompt)?;
        if cancellable && answer.is_empty() {
            return Ok(None);
        }
        match parse_date(&answer) {
            Ok(date) if cancellable && date > today() => {
                writeln!(
                    ui.out,
                    "  Inventory cannot be from the future. Check the UTC date."
                )?;
            }
            Ok(date) => return Ok(Some(date)),
            Err(message) => writeln!(ui.out, "  {message}")?,
        }
    }
}

fn load_config(path: &Path) -> Result<Config> {
    let text = config_text(path)?;
    parse_config(&text, &path.to_string_lossy())
}

fn config_text(path: &Path) -> Result<String> {
    let file = path.to_string_lossy();
    crate::artifact::read_settings(path).map_err(|error| {
        format!(
            "cannot read {}: {error}. Check --config or run `seatwise init`.",
            file.escape_debug()
        )
        .into()
    })
}

fn parse_config(text: &str, file: &str) -> Result<Config> {
    crate::artifact::check_settings_size(text.as_bytes())?;
    // TOML's default diagnostic can echo an entire line, including a pasted secret.
    Config::from_toml_str(text).map_err(|error| {
        let detail = match error {
            ConfigError::Parse(error) => {
                let offset = error.span().map_or(0, |span| span.start);
                let line = text.bytes().take(offset).filter(|&b| b == b'\n').count() + 1;
                format!("check TOML syntax, keys and value types near line {line}")
            }
            ConfigError::Invalid(issues) => issues
                .iter()
                .map(|issue| match issue {
                    ConfigIssue::InvalidProtectedUser(_) => {
                        "policies.protected_users contains an invalid email".into()
                    }
                    ConfigIssue::DuplicateProtectedUser(_) => {
                        "policies.protected_users contains a duplicate email".into()
                    }
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join("; "),
            ConfigError::Read { source, .. } => source.to_string(),
        };
        format!("invalid configuration in {}: {detail}", file.escape_debug()).into()
    })
}

fn open_csv(path: &Path) -> Result<impl Read> {
    Ok(managed::open_artifact(
        path,
        "People CSV",
        crate::apps::EVIDENCE_MIB,
    )?)
}

fn load_people(path: &Path, reader: impl Read) -> Result<People> {
    let file = path.to_string_lossy();
    read_people(reader).map_err(|error| {
        let detail = match error {
            ImportError::Header(HeaderError::Duplicate(_)) => "duplicate column name".into(),
            other => other.to_string(),
        };
        format!(
            "{}: {detail}. Check the original Figma People export.",
            file.escape_debug()
        )
        .into()
    })
}

fn load_audit_people(path: &Path, reader: impl Read) -> Result<People> {
    let people = load_people(path, reader)?;
    if people.rows().is_empty() {
        return Err("all records were quarantined; run `seatwise doctor <CSV>` for details".into());
    }
    Ok(people)
}

fn write_private_file<T>(
    path: &Path,
    kind: &str,
    write: impl FnOnce(File) -> Result<T>,
) -> Result<T> {
    let name = path.to_string_lossy().escape_debug().to_string();
    write_private_file_as(path, kind, &name, write)
}

fn write_private_file_as<T>(
    path: &Path,
    kind: &str,
    name: &str,
    write: impl FnOnce(File) -> Result<T>,
) -> Result<T> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => format!("{name} already exists. Choose a new {kind} path."),
        _ => format!("cannot create {name}: {error}"),
    })?;
    write(file).map_err(|error| {
        if let Err(cleanup) = fs::remove_file(path) {
            return format!("cannot write {name}: {error}; cannot remove partial file: {cleanup}")
                .into();
        }
        format!("cannot write {name}: {error}").into()
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn command_definition_is_valid() {
        let mut command = Cli::command();
        command.build();
        command.debug_assert();
    }

    #[test]
    fn guided_audit_retries_the_date_then_shows_only_the_chosen_group() {
        let cli = Cli::try_parse_from(["seatwise", "--config", "examples/seatwise.toml", "audit"])
            .unwrap();
        let mut input = &b"examples/people.sample.csv\nbad date\n2026-12-20\np\nr\nq\n"[..];
        let mut out = Vec::new();
        let code = execute(
            &cli,
            &mut Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: true,
            },
        )
        .unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let screen = String::from_utf8(out).unwrap();
        let (summary, rest) = screen.split_once("[p] Proposals").unwrap();
        assert!(summary.contains("enter the UTC export date"));
        assert!(summary.contains("[3/3]") && summary.contains('\x1b'));
        assert!(!summary.contains('@'));
        let (proposals, details) = rest.split_once("[p] Proposals").unwrap();
        assert!(proposals.contains("Record 4: Full -> Dev"));
        assert!(!proposals.contains('@') && !proposals.contains("2026-12-16"));
        assert_eq!(details.matches('@').count(), 4);
        assert!(details.contains("jules@example.com"));
        assert!(details.contains("no dated product activity"));
    }

    #[test]
    fn guided_export_defaults_to_totals_even_after_browsing_people() {
        let cli = Cli::try_parse_from([
            "seatwise",
            "--config",
            "examples/seatwise.toml",
            "audit",
            "examples/people.sample.csv",
            "--as-of",
            "2026-12-20",
        ])
        .unwrap();
        let path = env::temp_dir().join(format!("seatwise-{}-guided.json", std::process::id()));
        let answers = format!("c\ne\n\ne\n{}\ninvalid\n\nq\n", path.display());
        let mut input = answers.as_bytes();
        let mut out = Vec::new();
        let code = execute(
            &cli,
            &mut Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            },
        )
        .unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let screen = String::from_utf8(out).unwrap();
        assert!(screen.contains("Report saved."), "{screen}");
        let saved = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(screen.contains("casey@example.com"));
        assert!(screen.contains("No report written") && screen.contains("Choose s, p, f, r or e"));
        assert!(!saved.contains('@') && !saved.contains("recommendations"));
    }

    #[test]
    fn a_temporary_exclusion_omits_the_decision_but_keeps_the_paid_seat_in_a_detailed_export() {
        let cli = Cli::try_parse_from([
            "seatwise",
            "--config",
            "examples/seatwise.toml",
            "audit",
            "examples/people.sample.csv",
            "--as-of",
            "2026-12-20",
        ])
        .unwrap();
        let path = env::temp_dir().join(format!("seatwise-{}-exclude.json", std::process::id()));
        let answers = format!("x\n4\ni\n4\ne\n{}\ne\nq\n", path.display());
        let mut out = Vec::new();
        let code = execute(
            &cli,
            &mut Terminal {
                input: Some(&mut answers.as_bytes()),
                out: &mut out,
                color: false,
            },
        )
        .unwrap();
        assert_eq!(code, ExitCode::SUCCESS);
        let saved = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(!String::from_utf8(out).unwrap().contains('@'));
        assert!(!saved.contains("casey@example.com") && saved.contains("emery@example.com"));
        let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(report["seats"][0]["assigned"], 7);
        assert_eq!(report["seats"][0]["projected"], 6);
        assert_eq!(report["seats"][1]["projected"], 2);
        assert_eq!(report["recommendations"][2]["record"], 5);
    }
}
