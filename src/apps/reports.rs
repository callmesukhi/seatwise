//! Offline vendor reports joined to an independent assignment roster.

use std::collections::{BTreeMap, BTreeSet};

use csv::StringRecord;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Serialize;

use super::collector::{Scope, identities};
use super::evidence::{self, Finding, Policy};
use super::{find, graph};
use crate::UserEmail;

mod airtable;
mod apollo_users;
mod asana;
mod atlassian;
mod box_users;
mod canva;
mod chatgpt;
mod claude;
pub(super) mod clickup;
mod cursor;
mod datadog_seats;
mod docker;
mod docusign;
mod gemini;
mod github_copilot;
mod github_licenses;
mod greenhouse_users;
mod intercom;
mod jetbrains_licenses;
mod lever_activity;
mod lucid_licenses;
mod marketo_users;
pub(super) mod microsoft_licenses;
mod navigator_licenses;
mod notion;
pub(super) mod outreach;
mod postman;
pub(super) mod salesforce;
pub(super) mod slack_activity;
pub(super) mod slack_billing;
pub(super) mod smartsheet;
mod webex;
pub(super) mod workspace;
pub(super) mod zendesk;

type Result<T> = std::result::Result<T, &'static str>;

const MARKERS: [&str; 4] = [
    "seatwise_app",
    "seatwise_workspace",
    "seatwise_as_of",
    "seatwise_period",
];

// Legacy native joins have no format field. An inventory-only alternative
// must never be inferred from a missing or misplaced activity column.
pub(super) const INVENTORY_FORMAT: &str = "seatwise_inventory_format";

/// Native report formats, distinct from normalized external collector files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeReport {
    /// Microsoft 365, Teams or licensed Microsoft 365 Copilot usage detail.
    Graph,
    /// ChatGPT Enterprise or Edu workspace analytics user report.
    Chatgpt,
    /// Minimized Claude Enterprise Analytics per-user range pages.
    Claude,
    /// Notion Enterprise Admin API user activity CSV.
    Notion,
    /// Atlassian Cloud directory export for a specific Jira or Confluence site.
    Atlassian,
    /// Box managed accounts in an Admin Console User Details report.
    Box,
    /// GitHub Copilot organization activity, not the usage metrics export.
    #[serde(rename = "github-copilot")]
    GithubCopilot,
    /// GitHub Enterprise Cloud license CSV, without activity dates.
    #[serde(rename = "github-licenses")]
    GithubLicenses,
    /// Apollo Organization user identities, not seat or activity evidence.
    #[serde(rename = "apollo-users")]
    ApolloUsers,
    /// Greenhouse Recruiting active users, including services. No activity dates.
    #[serde(rename = "greenhouse-users")]
    GreenhouseUsers,
    /// Datadog Incident Response bundle assignments. No activity dates.
    #[serde(rename = "datadog-seats")]
    DatadogSeats,
    /// Active Lever users and successful sign-ins from the Audit Events add-on.
    #[serde(rename = "lever-activity")]
    LeverActivity,
    /// Active Lever users and roles without the Audit Events add-on.
    #[serde(rename = "lever-users")]
    LeverUsers,
    /// Marketo Engage user identities and API-only flags, never activity.
    #[serde(rename = "marketo-users")]
    MarketoUsers,
    /// Lucid Suite subscription, grants and enabled users, without activity dates.
    #[serde(rename = "lucid-licenses")]
    LucidLicenses,
    /// Microsoft Graph subscribed SKU and assignment states, without activity dates.
    #[serde(rename = "microsoft-licenses")]
    MicrosoftLicenses,
    /// LinkedIn Admin Center Sales Navigator licenses, without activity dates.
    #[serde(rename = "navigator-licenses")]
    NavigatorLicenses,
    /// Slack self-service Fair Billing flags, not an activity report.
    #[serde(rename = "slack-billing")]
    SlackBilling,
    /// Slack Enterprise+ organization member metadata and read/post activity.
    #[serde(rename = "slack-activity")]
    SlackActivity,
    /// Redacted JetBrains Account v1 assigned license pages for a single product.
    #[serde(rename = "jetbrains-licenses")]
    JetbrainsLicenses,
    /// Redacted Intercom teammates and successful sign-ins for one workspace.
    Intercom,
    /// Minimized Canva Enterprise Admin API List users pages.
    Canva,
    /// Active Salesforce base licenses from a User SOQL query.
    Salesforce,
    /// Counted Outreach REST v2 users JSON for unlocked seats.
    Outreach,
    /// ClickUp Enterprise Workspace seats and Get User snapshot.
    Clickup,
    /// Redacted paginated Cursor daily usage for one team.
    Cursor,
    /// Redacted Airtable Enterprise Scale account and user snapshots.
    Airtable,
    /// Redacted Asana organization audit log pages for successful user logins.
    Asana,
    /// Postman Enterprise Active users Analytics pages for one team.
    Postman,
    /// Zendesk Support Show Many Users responses for an independently counted seat roster.
    Zendesk,
    /// Docker Business Desktop Insights CSV for assigned product licenses.
    Docker,
    /// Docusign eSignature User Activity CSV with Sender User ID.
    Docusign,
    /// Google Admin SDK Reports v1 feature events for Gemini in Workspace apps.
    Gemini,
    /// Google Workspace Licensing and Directory v1 with optional Reports v1 service events.
    #[serde(rename = "google-workspace")]
    GoogleWorkspace,
    /// Webex Control Hub user management CSV, one site's Suite assignments.
    Webex,
    /// Smartsheet Seat type report with separate general and paid activity.
    Smartsheet,
}

pub(super) struct Usage {
    pub id: Option<String>,
    pub dates: Vec<Option<Date>>,
}

pub(super) fn column(headers: &StringRecord, key: &str) -> Result<usize> {
    headers
        .iter()
        .position(|h| h == key)
        .ok_or("missing required report or roster column")
}

pub(super) fn report_headers<'a>(csv: &'a mut csv::Reader<&[u8]>) -> Result<&'a StringRecord> {
    let headers = csv.headers().map_err(|_| "cannot read user report")?;
    if headers.iter().any(|h| h.is_empty() || h.trim() != h)
        || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
    {
        return Err("invalid or duplicate user report headers");
    }
    Ok(headers)
}

fn utc_activity(value: &str, date: Date) -> Option<Date> {
    if let Some(day) = evidence::date(value, date) {
        return Some(day);
    }
    if !value.ends_with('Z') && !value.ends_with("+00:00") {
        return None;
    }
    let day = TimeZone::UTC
        .to_datetime(value.parse::<Timestamp>().ok()?)
        .date();
    (day > jiff::civil::date(1970, 1, 1) && day <= date).then_some(day)
}

fn exact_utc(value: &str) -> Option<Timestamp> {
    // Jiff also accepts partial times and normalizes :60 to :59. Neither
    // establishes an exact instant for an assignment or activity boundary.
    let body = value.strip_suffix('Z')?;
    let seconds = match body.split_once('.') {
        Some((seconds, digits))
            if (1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            seconds
        }
        Some(_) => return None,
        None => body,
    };
    let bytes = seconds.as_bytes();
    if bytes.len() != 19
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[17] > b'5'
    {
        return None;
    }
    value.parse().ok()
}

fn user_dates(
    mut csv: csv::Reader<&[u8]>,
    id: usize,
    email: usize,
    mut activity: impl FnMut(&StringRecord) -> Result<Option<Date>>,
) -> Result<BTreeMap<UserEmail, Usage>> {
    let mut users = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in csv.records() {
        let row = row.map_err(|_| "malformed user report")?;
        let principal = UserEmail::parse(&row[email]).map_err(|_| "invalid report email")?;
        if !super::grants::valid_user_id(&row[id])
            || !ids.insert(row[id].to_owned())
            || users.contains_key(&principal)
        {
            return Err("missing or ambiguous report identity");
        }
        users.insert(
            principal,
            Usage {
                id: Some(row[id].to_owned()),
                dates: vec![activity(&row)?],
            },
        );
    }
    Ok(users)
}

/// Acceptable continuous coverage for one report, in inclusive days.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Periods {
    /// Only these vendor reporting periods cover the configured windows.
    OneOf(Vec<u32>),
    /// Any period within the limits, subject to actual evidence coverage.
    Range {
        /// Longest applicable signal window.
        minimum: u32,
        /// Importer limit, if any. Not a vendor retention guarantee.
        maximum: Option<u32>,
    },
}

impl Periods {
    /// Whether a declared report period is usable for this source.
    pub fn accepts(&self, days: u32) -> bool {
        match self {
            Self::OneOf(choices) => choices.contains(&days),
            Self::Range { minimum, maximum } => {
                days >= *minimum && maximum.is_none_or(|m| days <= m)
            }
        }
    }
}

pub(super) fn requirements(
    scope: Scope<'_>,
    policy: &Policy,
    format: NativeReport,
) -> Result<Periods> {
    let app = find(scope.application).ok_or("unknown application")?;
    let capabilities = app.capabilities(&policy.plan);
    if capabilities.native_format != Some(format)
        && capabilities.inventory_alternative != Some(format)
    {
        return Err("report format does not match the application and plan");
    }
    if format == NativeReport::Smartsheet {
        if scope.account.is_none() || !smartsheet::report_policy(policy) {
            return Err(
                "use the Smartsheet plan account and Member activity and paid activity columns",
            );
        }
    } else if policy.signals != app.fixed_signals(&policy.plan).unwrap_or(app.signals) {
        return Err("use the exact catalog signals for native imports");
    }
    format.check_mapping(policy)?;
    let minimum = if matches!(
        format,
        NativeReport::GithubLicenses
            | NativeReport::ApolloUsers
            | NativeReport::GreenhouseUsers
            | NativeReport::LeverUsers
            | NativeReport::DatadogSeats
            | NativeReport::MarketoUsers
            | NativeReport::LucidLicenses
            | NativeReport::MicrosoftLicenses
            | NativeReport::NavigatorLicenses
            | NativeReport::SlackBilling
            | NativeReport::JetbrainsLicenses
    ) {
        policy.required_days()
    } else {
        format
            .activity(policy)
            .iter()
            .map(|s| policy.window_for(s))
            .max()
            .ok_or("missing report signals")?
    };
    let periods = match format {
        NativeReport::Claude => {
            if minimum > claude::MAX_DAYS {
                return Err("use mapped dates for Claude activity windows over 366 days");
            }
            Periods::Range {
                minimum,
                maximum: Some(claude::MAX_DAYS),
            }
        }
        NativeReport::SlackActivity => {
            if minimum > slack_activity::DAYS {
                return Err("Slack Last active covers at most 90 days; use mapped evidence");
            }
            Periods::OneOf(vec![slack_activity::DAYS])
        }
        NativeReport::Graph => {
            let choices = graph::periods(app.id, minimum);
            if choices.is_empty() {
                return Err("Graph imports cover at most 180 days");
            }
            Periods::OneOf(choices)
        }
        NativeReport::GithubCopilot => {
            if !scope.account.is_some_and(super::usage::github_org)
                || minimum > super::usage::COPILOT_RETENTION
            {
                return Err(
                    "use a GitHub organization login and at most 90 days for Copilot activity",
                );
            }
            Periods::OneOf(vec![super::usage::COPILOT_RETENTION])
        }
        NativeReport::Docker => {
            if minimum > 92 {
                return Err(
                    "Docker Insights covers at most three months; use shorter windows or mapped evidence",
                );
            }
            Periods::Range {
                minimum,
                maximum: Some(92),
            }
        }
        NativeReport::Asana => {
            if minimum > asana::MAX_DAYS {
                return Err(
                    "Asana audit logs cover at most 90 days; use mapped evidence for longer windows",
                );
            }
            Periods::Range {
                minimum,
                maximum: Some(asana::MAX_DAYS),
            }
        }
        NativeReport::Canva => {
            if minimum > canva::LOGIN_DAYS {
                return Err("use independent mapped dates for Canva windows over 270 days");
            }
            Periods::Range {
                minimum,
                maximum: Some(canva::LOGIN_DAYS),
            }
        }
        NativeReport::Intercom => {
            if minimum > intercom::MAX_DAYS {
                return Err("use mapped evidence for Intercom login windows over 365 days");
            }
            Periods::Range {
                minimum,
                maximum: Some(intercom::MAX_DAYS),
            }
        }
        NativeReport::Postman => {
            let choices: Vec<_> = [30, 180].into_iter().filter(|d| *d >= minimum).collect();
            if choices.is_empty() {
                return Err("use mapped dates for Postman activity windows over 180 days");
            }
            Periods::OneOf(choices)
        }
        NativeReport::Gemini => {
            if !scope.account.is_some_and(super::usage::google_customer)
                || minimum > gemini::MAX_DAYS
            {
                return Err("use a Google customer ID and at most 180 days of Gemini activity");
            }
            Periods::Range {
                minimum,
                maximum: Some(gemini::MAX_DAYS),
            }
        }
        NativeReport::GoogleWorkspace => {
            workspace::requirements(scope, policy)?;
            Periods::Range {
                minimum: policy.required_days(),
                maximum: None,
            }
        }
        NativeReport::Notion => {
            if !scope.account.is_some_and(crate::user::lowercase_uuid) || minimum > 365 {
                return Err(
                    "Notion requires a lowercase workspace UUID and at most 365 completed UTC days",
                );
            }
            Periods::Range {
                minimum,
                maximum: Some(365),
            }
        }
        NativeReport::Chatgpt if scope.account.is_none() => {
            return Err("configure the ChatGPT workspace account ID before import");
        }
        NativeReport::Atlassian if scope.account.is_none() => {
            return Err("configure the exact Atlassian site label as the account before import");
        }
        NativeReport::Box => {
            if !scope.account.is_some_and(super::usage::numeric_id) {
                return Err("configure the numeric Box enterprise ID before import");
            }
            Periods::Range {
                minimum,
                maximum: Some(7 * 365),
            }
        }
        NativeReport::Salesforce => {
            salesforce::requirements(scope.account, policy)?;
            Periods::Range {
                minimum,
                maximum: None,
            }
        }
        NativeReport::Outreach => {
            outreach::validate(scope.account, policy)?;
            Periods::Range {
                minimum,
                maximum: None,
            }
        }
        NativeReport::Webex if scope.account.is_none() => {
            return Err("configure the Webex site label as the account before import");
        }
        NativeReport::Chatgpt
        | NativeReport::Docusign
        | NativeReport::LeverActivity
        | NativeReport::LeverUsers
        | NativeReport::GithubLicenses
        | NativeReport::ApolloUsers
        | NativeReport::GreenhouseUsers
        | NativeReport::DatadogSeats
        | NativeReport::MarketoUsers
        | NativeReport::LucidLicenses
        | NativeReport::MicrosoftLicenses
        | NativeReport::NavigatorLicenses
        | NativeReport::SlackBilling
        | NativeReport::JetbrainsLicenses
        | NativeReport::Airtable
        | NativeReport::Clickup
        | NativeReport::Cursor
        | NativeReport::Zendesk
        | NativeReport::Atlassian
        | NativeReport::Webex
        | NativeReport::Smartsheet => Periods::Range {
            minimum,
            maximum: None,
        },
    };
    Ok(periods)
}

fn validate(scope: Scope<'_>, policy: &Policy, format: NativeReport, period: u32) -> Result<()> {
    if !requirements(scope, policy, format)?.accepts(period) {
        return Err("report period is unsupported or too short; see `seatwise app check PROFILE`");
    }
    Ok(())
}

pub(super) fn check_join(
    scope: Scope<'_>,
    policy: &Policy,
    date: Date,
    period: u32,
    fields: &StringRecord,
    people: &[Finding],
) -> Result<NativeReport> {
    let capabilities = scope.validate()?.capabilities(&policy.plan);
    let format = if capabilities.inventory_alternative.is_some()
        && fields.iter().any(|h| h == INVENTORY_FORMAT)
    {
        capabilities.inventory_alternative
    } else {
        capabilities.native_format
    }
    .ok_or("no native report import for this application and plan")?;
    validate(scope, policy, format, period)?;
    let supplied = format.supplied(scope, policy, fields, people)?;
    let alternative = format.inventory_marker();
    let offset = fields
        .len()
        .saturating_sub(MARKERS.len() + alternative.iter().len() + supplied.len());
    if !fields
        .iter()
        .skip(offset)
        .eq(MARKERS.into_iter().chain(alternative).chain(supplied))
    {
        return Err("native report columns do not match the current profile; import again");
    }
    if format == NativeReport::Notion {
        notion::check_end(date)?;
    }
    if matches!(format, NativeReport::Docusign | NativeReport::LeverActivity) {
        check_completed_period(date, period)?;
    }
    if format == NativeReport::Gemini {
        gemini::check_period(date, period)?;
    }
    if format == NativeReport::Claude {
        claude::check_period(date, period)?;
    }
    if format == NativeReport::Asana {
        asana::check_period(date, period)?;
    }
    if format == NativeReport::Intercom {
        intercom::check_period(date, period)?;
    }
    if format == NativeReport::Canva {
        for person in people {
            let login = person
                .observations
                .iter()
                .find(|s| s.column == "last_login")
                .ok_or("missing Canva login observation")?;
            canva::check_login(login.last, date)?;
        }
    }
    if format == NativeReport::Postman {
        postman::check_end(date)?;
    }
    if format == NativeReport::Cursor {
        cursor::check_period(date, period)?;
    }
    if format == NativeReport::SlackActivity {
        slack_activity::completed(date)?;
    }
    // A range export cannot report an event before the range. Last-seen
    // snapshots, in contrast, may legitimately predate the requested coverage.
    if format.bounded_events()
        && people.iter().any(|person| {
            person.observations[0]
                .last
                .is_some_and(|day| !crate::audit::recent(day, date, period))
        })
    {
        return Err("native activity date precedes the report period; import again");
    }
    Ok(format)
}

fn check_completed_period(end: Date, days: u32) -> Result<()> {
    let available = (end - jiff::civil::date(1970, 1, 1)).get_days();
    if end >= crate::people::today() || i64::from(available) < i64::from(days) {
        return Err("use completed UTC days for the activity report");
    }
    Ok(())
}

impl NativeReport {
    pub(super) fn inventory_reader(self) -> Option<&'static str> {
        (self == Self::MicrosoftLicenses).then(|| self.key())
    }

    fn inventory_marker(self) -> Option<&'static str> {
        (self == Self::LeverUsers).then_some(INVENTORY_FORMAT)
    }

    pub(crate) fn bounded_events(self) -> bool {
        matches!(
            self,
            Self::Notion
                | Self::SlackActivity
                | Self::Chatgpt
                | Self::Claude
                | Self::Docusign
                | Self::LeverActivity
                | Self::GithubCopilot
                | Self::Gemini
                | Self::Asana
                | Self::Intercom
                | Self::Postman
                | Self::Cursor
        )
    }

    /// Format name accepted by `seatwise app import --format`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Chatgpt => "chatgpt",
            Self::Claude => "claude",
            Self::Notion => "notion",
            Self::Atlassian => "atlassian",
            Self::Box => "box",
            Self::GithubCopilot => "github-copilot",
            Self::GithubLicenses => "github-licenses",
            Self::ApolloUsers => "apollo-users",
            Self::GreenhouseUsers => "greenhouse-users",
            Self::DatadogSeats => "datadog-seats",
            Self::LeverActivity => "lever-activity",
            Self::LeverUsers => "lever-users",
            Self::MarketoUsers => "marketo-users",
            Self::LucidLicenses => "lucid-licenses",
            Self::MicrosoftLicenses => "microsoft-licenses",
            Self::NavigatorLicenses => "navigator-licenses",
            Self::SlackBilling => "slack-billing",
            Self::SlackActivity => "slack-activity",
            Self::JetbrainsLicenses => "jetbrains-licenses",
            Self::Intercom => "intercom",
            Self::Canva => "canva",
            Self::Salesforce => "salesforce",
            Self::Outreach => "outreach",
            Self::Clickup => "clickup",
            Self::Cursor => "cursor",
            Self::Airtable => "airtable",
            Self::Asana => "asana",
            Self::Postman => "postman",
            Self::Zendesk => "zendesk",
            Self::Docker => "docker",
            Self::Docusign => "docusign",
            Self::Gemini => "gemini",
            Self::GoogleWorkspace => "google-workspace",
            Self::Webex => "webex",
            Self::Smartsheet => "smartsheet",
        }
    }

    pub(super) fn check_mapping(self, policy: &Policy) -> Result<()> {
        if policy
            .columns()
            .map(String::as_str)
            .chain([
                policy.email.as_str(),
                &policy.protected,
                &policy.assigned,
                &policy.license,
            ])
            .any(|h| self.input_only().contains(&h))
        {
            return Err("mapped column conflicts with a native roster field");
        }
        Ok(())
    }

    pub(super) fn input_only(self) -> &'static [&'static str] {
        match self {
            Self::GithubCopilot => &["github_login", "pending_cancellation"],
            Self::GithubLicenses => &["github_login"],
            Self::JetbrainsLicenses => &["jetbrains_license_id"],
            Self::Docker => &["docker_id"],
            Self::Salesforce => &["salesforce_license_id"],
            _ => &[],
        }
    }

    // Native imports require catalog signals in order. The report fills a
    // prefix; the roster must provide the remaining dates independently.
    pub(super) fn activity_count(self, count: usize) -> usize {
        match self {
            Self::GithubLicenses
            | Self::ApolloUsers
            | Self::GreenhouseUsers
            | Self::LeverUsers
            | Self::DatadogSeats
            | Self::MarketoUsers
            | Self::LucidLicenses
            | Self::MicrosoftLicenses
            | Self::NavigatorLicenses
            | Self::SlackBilling => 0,
            Self::Docker => 2,
            Self::Graph | Self::Canva | Self::Smartsheet => count,
            Self::Chatgpt
            | Self::Claude
            | Self::SlackActivity
            | Self::Docusign
            | Self::LeverActivity
            | Self::JetbrainsLicenses
            | Self::Notion
            | Self::Atlassian
            | Self::Box
            | Self::GithubCopilot
            | Self::Outreach
            | Self::Intercom
            | Self::Clickup
            | Self::Cursor
            | Self::Airtable
            | Self::Asana
            | Self::Postman
            | Self::Zendesk
            | Self::Gemini
            | Self::GoogleWorkspace
            | Self::Webex
            | Self::Salesforce => 1,
        }
    }

    pub(super) fn activity(self, policy: &Policy) -> Vec<&str> {
        if self == Self::Smartsheet {
            // Paid activity can be a tier-specific signal rather than a general one.
            return super::SMARTSHEET_SIGNALS.to_vec();
        }
        policy
            .signals
            .iter()
            .take(self.activity_count(policy.signals.len()))
            .map(String::as_str)
            .collect()
    }

    pub(super) fn license(self, plan: &str) -> Option<&'static str> {
        match self {
            Self::Graph | Self::Salesforce => None,
            Self::GoogleWorkspace => super::WORKSPACE_PLANS.iter().copied().find(|p| *p == plan),
            Self::Chatgpt => Some("chatgpt"),
            Self::Notion | Self::Smartsheet => Some("member"),
            Self::Atlassian => Some("user"),
            Self::Box => Some("managed"),
            Self::GithubCopilot => Some("copilot"),
            Self::Outreach
            | Self::Claude
            | Self::Docusign
            | Self::LeverActivity
            | Self::LeverUsers
            | Self::GithubLicenses
            | Self::ApolloUsers
            | Self::GreenhouseUsers
            | Self::DatadogSeats
            | Self::MarketoUsers
            | Self::LucidLicenses
            | Self::MicrosoftLicenses
            | Self::NavigatorLicenses
            | Self::SlackBilling
            | Self::SlackActivity
            | Self::JetbrainsLicenses
            | Self::Intercom
            | Self::Canva
            | Self::Clickup
            | Self::Cursor
            | Self::Airtable
            | Self::Asana
            | Self::Postman => Some("seat"),
            Self::Zendesk => Some("agent"),
            Self::Docker => Some("desktop"),
            Self::Gemini => Some("expanded"),
            Self::Webex => Some("suite"),
        }
    }

    pub(super) fn needs_id(self, scope: Scope<'_>) -> bool {
        self != Self::Graph || scope.application == "microsoft-teams"
    }

    fn supplied<'a>(
        self,
        scope: Scope<'_>,
        policy: &'a Policy,
        fields: &StringRecord,
        people: &[Finding],
    ) -> Result<Vec<&'a str>> {
        let mut supplied = self.activity(policy);
        if self.needs_id(scope) {
            let ids = identities(people)?;
            if self == Self::Salesforce {
                column(fields, "last_active")?;
                if ids.len() != people.len() || !ids.keys().all(|id| salesforce::user_id(id)) {
                    return Err("expected one base license per 18-character Salesforce user ID");
                }
            }
            if let Some(license) = self.license(&policy.plan) {
                for independent in policy
                    .signals
                    .iter()
                    .filter(|s| !supplied.contains(&s.as_str()))
                {
                    column(fields, independent)?;
                }
                if matches!(
                    self,
                    Self::Outreach
                        | Self::Claude
                        | Self::Docusign
                        | Self::LeverActivity
                        | Self::LeverUsers
                        | Self::GithubLicenses
                        | Self::ApolloUsers
                        | Self::GreenhouseUsers
                        | Self::DatadogSeats
                        | Self::MarketoUsers
                        | Self::LucidLicenses
                        | Self::MicrosoftLicenses
                        | Self::NavigatorLicenses
                        | Self::SlackBilling
                        | Self::SlackActivity
                        | Self::JetbrainsLicenses
                        | Self::Intercom
                        | Self::Canva
                        | Self::Clickup
                        | Self::Cursor
                        | Self::Airtable
                        | Self::Asana
                        | Self::Postman
                        | Self::Zendesk
                        | Self::Docker
                        | Self::Gemini
                        | Self::GoogleWorkspace
                        | Self::Webex
                        | Self::Smartsheet
                ) {
                    column(fields, &policy.assigned)?;
                    column(fields, &policy.protected)?;
                }
                if self == Self::Gemini && !ids.keys().all(|id| super::usage::google_profile_id(id))
                {
                    return Err("expected individual Google profile IDs for AI Expanded Access");
                }
                if self == Self::GoogleWorkspace {
                    if workspace::check_fields(fields, policy)? {
                        supplied.extend(workspace::SERVICES);
                    }
                    if !ids.keys().all(|id| super::usage::google_id(id)) {
                        return Err("expected alphanumeric Google Directory user IDs");
                    }
                }
                if self == Self::Notion && !ids.keys().all(|id| crate::user::lowercase_uuid(id)) {
                    return Err("expected lowercase Notion user UUIDs");
                }
                if matches!(self, Self::Box | Self::GithubCopilot)
                    && !ids.keys().all(|id| super::usage::numeric_id(id))
                {
                    return Err("expected numeric user IDs");
                }
                if ids.len() != people.len() || people.iter().any(|p| p.license != license) {
                    return Err("expected one standard workspace assignment per user");
                }
            }
        }
        Ok(supplied)
    }

    fn check_original(self, fields: &StringRecord) -> Result<()> {
        if fields.iter().any(|h| {
            MARKERS.contains(&h) || h == "seatwise_collector" || self.inventory_marker() == Some(h)
        }) {
            return Err("use the original roster without previously imported evidence");
        }
        Ok(())
    }

    /// Import a vendor report using the roster's actual UTC evidence date. This
    /// checks identity and scope, but callers must establish trust in both inputs.
    pub fn import(
        self,
        scope: Scope<'_>,
        policy: &Policy,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        scope.validate_policy(policy)?;
        validate(scope, policy, self, period)?;
        let mut input = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(roster);
        let fields = input.headers().map_err(|_| "invalid roster")?;
        self.check_original(fields)?;
        let people = scope.evaluate(roster, policy, date, None)?;
        let mut supplied = self.supplied(scope, policy, fields, &people)?;
        let retained: Vec<_> = fields
            .iter()
            .enumerate()
            .filter_map(|(i, name)| (!self.input_only().contains(&name)).then_some(i))
            .collect();
        let users = match self {
            Self::Graph => graph::parse(scope.application, report, date, period)?,
            Self::Claude => claude::parse(
                report,
                scope.account.ok_or("missing Claude organization UUID")?,
                date,
                period,
            )?,
            Self::Box => box_users::parse(report, date)?,
            Self::GithubCopilot => github_copilot::parse(report, roster, &people, policy, date)?,
            Self::GithubLicenses => github_licenses::parse(report, roster, &people, &policy.plan)?,
            Self::ApolloUsers => apollo_users::parse(
                report,
                roster,
                &people,
                scope.account.ok_or("missing Apollo team ID")?,
                date,
            )?,
            Self::DatadogSeats => datadog_seats::parse(
                report,
                roster,
                policy,
                scope.account.ok_or("missing Datadog organization")?,
                date,
            )?,
            Self::GreenhouseUsers => greenhouse_users::parse(
                report,
                roster,
                &people,
                scope.account.ok_or("missing Greenhouse organization")?,
                date,
            )?,
            Self::LeverActivity | Self::LeverUsers => lever_activity::parse(
                report,
                roster,
                &people,
                scope.account.ok_or("missing Lever account")?,
                date,
                (self == Self::LeverActivity).then_some(period),
            )?,
            Self::MarketoUsers => marketo_users::parse(
                report,
                roster,
                &people,
                scope.account.ok_or("missing Marketo instance")?,
                date,
            )?,
            Self::LucidLicenses => lucid_licenses::parse(
                report,
                roster,
                policy,
                scope.account.ok_or("missing Lucid subscription binding")?,
                date,
            )?,
            Self::MicrosoftLicenses => microsoft_licenses::parse(
                report,
                roster,
                &people,
                &policy.plan,
                scope.account.ok_or("missing Microsoft 365 tenant ID")?,
                date,
            )?,
            Self::NavigatorLicenses => navigator_licenses::parse(report, roster)?,
            Self::SlackBilling => slack_billing::parse(
                report,
                &people,
                scope.account.ok_or("missing Slack workspace ID")?,
                date,
            )?,
            Self::SlackActivity => slack_activity::parse(
                report,
                roster,
                policy,
                scope.account.ok_or("missing Slack organization ID")?,
                date,
            )?,
            Self::JetbrainsLicenses => jetbrains_licenses::parse(
                report,
                roster,
                &people,
                policy,
                scope.account.ok_or("missing JetBrains customer code")?,
                date,
            )?,
            Self::Canva => canva::parse(
                report,
                roster,
                scope.account.ok_or("missing Canva organization label")?,
                date,
            )?,
            Self::Intercom => intercom::parse(
                report,
                roster,
                scope.account.ok_or("missing Intercom workspace app ID")?,
                date,
                period,
            )?,
            Self::Salesforce => salesforce::parse(report, roster, &people, policy, date)?,
            Self::Outreach => outreach::parse(report, roster, policy, date)?,
            Self::Cursor => cursor::parse(
                report,
                roster,
                policy,
                scope.account.ok_or("missing Cursor team ID")?,
                date,
                period,
            )?,
            Self::Airtable => airtable::parse(
                report,
                roster,
                scope.account.ok_or("missing Airtable enterprise ID")?,
                date,
            )?,
            Self::Asana => asana::parse(
                report,
                scope.account.ok_or("missing Asana organization GID")?,
                &people,
                date,
                period,
            )?,
            Self::Postman => postman::parse(
                report,
                scope.account.ok_or("missing Postman team ID")?,
                &people,
                date,
                period,
            )?,
            Self::Clickup => clickup::parse(
                report,
                roster,
                scope.account.ok_or("missing ClickUp Workspace ID")?,
                date,
            )?,
            Self::Docker => docker::parse(report, roster, policy, date)?,
            Self::Docusign => docusign::parse(report, &people, date, period)?,
            Self::Zendesk => zendesk::parse(
                report,
                roster,
                policy,
                scope.account.ok_or("missing Zendesk subdomain")?,
                date,
            )?,
            Self::Smartsheet => smartsheet::parse(report, date)?,
            Self::Webex => webex::parse(
                report,
                scope.account.ok_or("missing Webex site label")?,
                date,
            )?,
            Self::Gemini => gemini::parse(
                report,
                scope.account.ok_or("missing Google customer ID")?,
                &people,
                date,
                period,
            )?,
            Self::GoogleWorkspace => {
                let (users, with_events) = workspace::parse(
                    report,
                    roster,
                    policy,
                    scope.account.ok_or("missing Google customer ID")?,
                    date,
                    period,
                )?;
                if with_events {
                    supplied.extend(workspace::SERVICES);
                }
                users
            }
            Self::Chatgpt => chatgpt::parse(
                report,
                scope.account.ok_or("missing workspace account")?,
                date,
                period,
            )?,
            Self::Notion => notion::parse(
                report,
                scope.account.ok_or("missing workspace UUID")?,
                date,
                period,
            )?,
            Self::Atlassian => atlassian::parse(
                report,
                scope.application,
                scope.account.ok_or("missing Atlassian site label")?,
                date,
            )?,
        };
        if matches!(
            self,
            Self::Chatgpt
                | Self::Claude
                | Self::Notion
                | Self::Box
                | Self::GithubCopilot
                | Self::GithubLicenses
                | Self::ApolloUsers
                | Self::GreenhouseUsers
                | Self::DatadogSeats
                | Self::MarketoUsers
                | Self::LucidLicenses
                | Self::MicrosoftLicenses
                | Self::NavigatorLicenses
                | Self::SlackBilling
                | Self::SlackActivity
                | Self::JetbrainsLicenses
                | Self::Intercom
                | Self::Canva
                | Self::Salesforce
                | Self::Outreach
                | Self::Clickup
                | Self::Cursor
                | Self::Airtable
                | Self::Asana
                | Self::Postman
                | Self::Zendesk
                | Self::Docker
                | Self::Docusign
                | Self::LeverActivity
                | Self::LeverUsers
                | Self::GoogleWorkspace
                | Self::Webex
                | Self::Smartsheet
        ) && users.len() != people.len()
        {
            return Err("roster must match all workspace members in the report");
        }
        if fields.iter().any(|h| supplied.contains(&h)) {
            return Err("omit the activity columns supplied by the report from the roster");
        }
        let stamp = date.to_string();
        let days = period.to_string();
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot encode imported roster";
        output
            .write_record(
                retained
                    .iter()
                    .map(|&i| &fields[i])
                    .chain(MARKERS)
                    .chain(self.inventory_marker())
                    .chain(supplied),
            )
            .map_err(|_| failed)?;
        for (row, person) in input.records().zip(people) {
            let row = row.map_err(|_| "invalid inventory")?;
            let usage = users
                .get(&person.email)
                .ok_or("roster principal missing from usage report")?;
            if let Some(id) = &usage.id {
                let matches = person.user_id.as_ref().is_some_and(|stable| match self {
                    Self::Graph => id.eq_ignore_ascii_case(stable),
                    Self::Chatgpt
                    | Self::Claude
                    | Self::Notion
                    | Self::Atlassian
                    | Self::Box
                    | Self::Salesforce
                    | Self::Outreach
                    | Self::Clickup
                    | Self::Cursor
                    | Self::Airtable
                    | Self::Asana
                    | Self::Postman
                    | Self::Zendesk
                    | Self::Docker
                    | Self::Docusign
                    | Self::LeverActivity
                    | Self::LeverUsers
                    | Self::Gemini
                    | Self::GoogleWorkspace
                    | Self::Webex
                    | Self::Smartsheet
                    | Self::GithubLicenses
                    | Self::ApolloUsers
                    | Self::GreenhouseUsers
                    | Self::DatadogSeats
                    | Self::MarketoUsers
                    | Self::LucidLicenses
                    | Self::MicrosoftLicenses
                    | Self::NavigatorLicenses
                    | Self::SlackBilling
                    | Self::SlackActivity
                    | Self::JetbrainsLicenses
                    | Self::Intercom
                    | Self::Canva
                    | Self::GithubCopilot => stable == id,
                });
                if !matches {
                    return Err("report user ID and roster principal do not match");
                }
            }
            let values = usage
                .dates
                .iter()
                .map(|d| d.map(|v| v.to_string()).unwrap_or_default());
            output
                .write_record(
                    retained
                        .iter()
                        .map(|&i| &row[i])
                        .chain([scope.application, scope.workspace, &stamp, &days])
                        .chain(self.inventory_marker().map(|_| self.key()))
                        .map(str::to_owned)
                        .chain(values),
                )
                .map_err(|_| failed)?;
        }
        output.into_inner().map_err(|_| failed)
    }
}
