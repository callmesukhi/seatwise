//! Profile-specific collection guidance. No files, credentials or remote calls.

use jiff::civil::Date;
use serde::Serialize;

use super::{
    NativeReport, Periods,
    collector::{self, Scope},
    evidence::Policy,
    graph, reports,
    usage::Adapter,
};
use super::{Profile, evidence::Owner, grants};

/// Evidence path, independent of how the administrator manages licenses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "format", rename_all = "snake_case")]
pub enum SourceKind {
    /// All evidence is already in the normalized roster.
    Mapped,
    /// External collector template and import.
    #[serde(rename = "signals-v1")]
    Collector,
    /// External collector tied to the subscription's activity specification.
    #[serde(rename = "signals-v2")]
    BoundCollector,
    /// Offline vendor-format import.
    Native(NativeReport),
    /// A compatible CLI reader, not a live client in the offline library.
    Api,
}

impl SourceKind {
    /// Format key used by the CLI for this roster source.
    pub fn key(self) -> &'static str {
        match self {
            Self::Mapped => "mapped",
            Self::Collector => collector::FORMAT,
            Self::BoundCollector => collector::BOUND_FORMAT,
            Self::Native(format) => format.key(),
            Self::Api => "api",
        }
    }
}

/// Which UTC date must match the trusted inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceDate {
    /// Actual inventory or directory export date.
    Export,
    /// Report refresh date, not the download date.
    Refresh,
    /// Last inclusive day in the report.
    PeriodEnd,
    /// A completed UTC day, never today.
    CompletedDay,
    /// The last complete UTC day, immediately before today.
    Yesterday,
    /// Today's UTC inventory only.
    Today,
}

impl EvidenceDate {
    pub(crate) fn allows_collection(self, date: Date, today: Date) -> bool {
        match self {
            Self::Today => date == today,
            Self::Yesterday => today.yesterday().ok() == Some(date),
            Self::CompletedDay => date < today,
            Self::Export | Self::Refresh | Self::PeriodEnd => date <= today,
        }
    }
}

/// How the source supplies dates. This describes the reporting format, not
/// proven coverage, current permissions or the availability of any user's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivityHistory {
    /// The operator must establish the semantics of the mapped dates.
    OperatorDefined,
    /// A latest known date can predate a requested reporting interval.
    LastSeen,
    /// Only an inclusive interval containing activity is known, not the event date.
    PositiveIntervals {
        /// The aggregate signal. Other dates remain independent observations.
        signal: &'static str,
        /// Effective cutoff for this signal.
        window_days: u32,
        /// Number of completed days covered by the reader.
        period_days: u32,
        /// Width of each reporting interval, counting back from the inventory day.
        interval_days: u32,
    },
    /// Only events within an inclusive reporting interval can supply a date.
    BoundedEvents {
        /// Effective inactivity cutoff for the supplied signal, not the independent roster.
        window_days: u32,
        /// Largest accepted interval, if limited. A reader has a fixed interval.
        maximum_days: Option<u32>,
        /// Shortest supported interval that can contain an event outside the cutoff.
        /// `None` means this source can only show recent activity or unknowns.
        first_stale_period: Option<u32>,
    },
}

impl ActivityHistory {
    fn events(window_days: u32, periods: &Periods) -> Self {
        // In N inclusive days the oldest possible event is N - 1 days old.
        let (maximum_days, first_stale_period) = match periods {
            Periods::OneOf(choices) => (
                choices.iter().copied().max(),
                choices
                    .iter()
                    .copied()
                    .filter(|&days| days > window_days)
                    .min(),
            ),
            Periods::Range { minimum, maximum } => {
                let first = (*minimum).max(window_days + 1);
                (*maximum, periods.accepts(first).then_some(first))
            }
        };
        Self::BoundedEvents {
            window_days,
            maximum_days,
            first_stale_period,
        }
    }
}

/// Inputs for a single locally eligible path. This does not establish coverage
/// or vendor permissions. Ownership and impact evidence are checked separately.
#[derive(Debug, Serialize)]
pub struct Source<'a> {
    /// Local command or import format.
    #[serde(flatten)]
    pub kind: SourceKind,
    /// Optional CLI command to collect this native inventory without activity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory_reader: Option<&'static str>,
    /// Assignment fields to include for review, not including activity columns.
    pub roster: Vec<&'a str>,
    /// Independent activity columns on the roster, including tier-specific dates.
    pub roster_activity: Vec<&'a str>,
    /// Activity supplied by the report or reader. Omit these from the input roster.
    pub supplied: Vec<&'a str>,
    /// Exact ordered input header for external collectors, including scope and identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collector_columns: Option<Vec<&'a str>>,
    /// Exact license required for a single-entitlement source, when applicable.
    pub license: Option<&'static str>,
    /// Applicable `--period` choices for file imports only.
    pub periods: Option<Periods>,
    /// Accepted periods for an optional same-day Microsoft 365 activity CSV
    /// accompanying the license import. Empty when unavailable.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub graph_usage_periods: Vec<u32>,
    /// Optional positive-only dates from `service_events`, not assignment roster fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_service_events: Option<&'static [&'static str]>,
    /// Maximum Directory lookups for `app fetch --google-licenses` with local SKU pages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_licenses_limit: Option<usize>,
    /// Date to use for the roster and evidence.
    pub date: EvidenceDate,
    /// Limits on interpreting the dates supplied by this source.
    pub history: ActivityHistory,
}

impl Source<'_> {
    /// Native reference for a saved comparison or guarded fetch, given one profile's
    /// complete sources. Use this source's roster for both collections. Check
    /// the actual coverage with [`Self::check_reader_period`] before comparing.
    pub fn reader_reference(sources: &[Self]) -> Option<&Self> {
        let reader = sources.iter().find(|s| s.kind == SourceKind::Api)?;
        sources.iter().find(|s| {
            let comparable = match s.kind {
                // Standalone Claude imports accept other ranges. A pair must
                // cover exactly the reader's fixed window, even for null dates.
                SourceKind::Native(NativeReport::Claude) => s
                    .periods
                    .as_ref()
                    .is_some_and(|p| p.accepts(super::usage::CLAUDE_DAYS)),
                SourceKind::Native(
                    NativeReport::Outreach
                    | NativeReport::Salesforce
                    | NativeReport::Clickup
                    | NativeReport::Zendesk
                    | NativeReport::SlackActivity
                    | NativeReport::GoogleWorkspace
                    | NativeReport::GithubCopilot,
                ) => s.history == reader.history,
                _ => false,
            };
            comparable
                && s.supplied.len() == 1
                && s.supplied == reader.supplied
                && s.roster_activity == reader.roster_activity
        })
    }

    /// Validate a native reference period, which may be narrower than the
    /// range supported for a standalone file import.
    pub fn check_reader_period(&self, days: u32) -> Result<(), &'static str> {
        if self.kind == SourceKind::Native(NativeReport::Claude)
            && days != super::usage::CLAUDE_DAYS
        {
            return Err("use exactly 180 days for a Claude reader comparison");
        }
        if !self.periods.as_ref().is_some_and(|p| p.accepts(days)) {
            return Err("use a report period matching the source coverage requirements");
        }
        Ok(())
    }
}

impl Adapter<'_> {
    pub(crate) fn evidence_date(&self) -> EvidenceDate {
        match self {
            Self::Claude(_) | Self::Gong(_) => EvidenceDate::CompletedDay,
            Self::Zoom(_) | Self::SlackEnterprise(_) => EvidenceDate::Yesterday,
            Self::MicrosoftCopilot(_) => EvidenceDate::Refresh,
            _ => EvidenceDate::Today,
        }
    }
}

impl Profile {
    pub(crate) fn collector_spec(&self) -> Result<(Vec<u8>, String), &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("use the Figma People workflow")?;
        self.scope().collector_spec(policy)
    }

    pub(crate) fn import_microsoft_suite(
        &self,
        roster: &[u8],
        licenses: &[u8],
        usage: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let (policy, inventory) = self.microsoft_inventory(roster, licenses, date, period)?;
        let joined = graph::supplement_suite(&inventory, policy, usage, date, period)?;
        self.check_import(&joined, date)?;
        Ok(joined)
    }

    pub(super) fn microsoft_inventory(
        &self,
        roster: &[u8],
        licenses: &[u8],
        date: Date,
        period: u32,
    ) -> Result<(&Policy, Vec<u8>), &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("expected a Microsoft 365 suite profile")?;
        let source = SourceKind::Native(NativeReport::MicrosoftLicenses);
        if !self
            .sources()?
            .iter()
            .any(|s| s.kind == source && s.graph_usage_periods.contains(&period))
        {
            return Err(
                "use a Microsoft 365 suite profile and a supported Graph period; see `seatwise app check PROFILE`",
            );
        }
        let inventory = self.import_report(source, roster, licenses, date, period)?;
        Ok((policy, inventory))
    }

    pub(crate) fn import_report(
        &self,
        kind: SourceKind,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>, &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("use the native Figma People workflow")?;
        let scope = self.scope();
        if policy.collector_spec_sha256.is_some() && kind != SourceKind::BoundCollector {
            return Err(collector::PIN_REQUIRED);
        }
        match kind {
            SourceKind::Native(format) => {
                format.import(scope, policy, roster, report, date, period)
            }
            SourceKind::Collector => scope.import(policy, roster, report, date, period),
            SourceKind::BoundCollector => scope.import_bound(policy, roster, report, date, period),
            SourceKind::Mapped | SourceKind::Api => {
                Err("choose a file report or external collector")
            }
        }
    }

    pub(crate) fn check_mapped_headers(&self, inventory: &[u8]) -> Result<(), &'static str> {
        let mapped = self
            .sources()?
            .into_iter()
            .find(|s| matches!(s.kind, SourceKind::Mapped | SourceKind::BoundCollector))
            .ok_or("expected a mapped inventory")?;
        let mut reader = csv::ReaderBuilder::new()
            .trim(csv::Trim::Headers)
            .from_reader(inventory);
        let headers = reader
            .headers()
            .map_err(|_| "cannot read inventory headers")?;
        if mapped
            .roster
            .iter()
            .chain(&mapped.roster_activity)
            .chain(&mapped.supplied)
            .any(|column| !headers.iter().any(|h| h == *column))
        {
            return Err(
                "include every mapped roster and activity column; leave unknown dates blank",
            );
        }
        Ok(())
    }

    pub(crate) fn check_import(&self, inventory: &[u8], date: Date) -> Result<usize, &'static str> {
        Ok(self.import_rows(inventory, date)?.len())
    }

    pub(crate) fn import_rows(
        &self,
        inventory: &[u8],
        date: Date,
    ) -> Result<Vec<super::evidence::Finding>, &'static str> {
        self.check_mapped_headers(inventory)?;
        let policy = self
            .policy
            .as_ref()
            .ok_or("use the native Figma People workflow")?;
        self.scope().evaluate(inventory, policy, date, None)
    }

    pub(crate) fn ownership_columns(&self) -> &'static [&'static str] {
        match self.grants {
            Some(grants::Source::Directory { .. }) => &["authority_id", "directory_user_id"],
            None if self
                .policy
                .as_ref()
                .is_some_and(|p| p.owner == Owner::Hybrid) =>
            {
                &["owner"]
            }
            _ => &[],
        }
    }

    pub(crate) fn sources(&self) -> Result<Vec<Source<'_>>, &'static str> {
        let mut sources = self.comparison_sources()?;
        if self.application == "salesforce" && self.salesforce_domain.is_none() {
            sources.retain(|source| source.kind != SourceKind::Api);
        }
        Ok(sources)
    }

    // Saved evidence can be compared offline after a live endpoint is removed.
    pub(crate) fn comparison_sources(&self) -> Result<Vec<Source<'_>>, &'static str> {
        let policy = self
            .policy
            .as_ref()
            .ok_or("use the Figma People workflow")?;
        let mut sources = self.scope().sources(policy)?;
        for source in &mut sources {
            if (self.requires_directory_check()
                || !self.required_by.is_empty()
                || self.grants.as_ref().is_some_and(grants::Source::bound))
                && !source.roster.contains(&"user_id")
            {
                source.roster.push("user_id");
            }
            source.roster.extend(self.ownership_columns());
        }
        Ok(sources)
    }
}

impl Scope<'_> {
    pub(super) fn interval_history(&self, policy: &Policy) -> Option<ActivityHistory> {
        self.activity_interval(policy)
            .map(|i| ActivityHistory::PositiveIntervals {
                signal: i.signal,
                window_days: policy.window_for(i.signal),
                period_days: i.period_days,
                interval_days: i.interval_days,
            })
    }

    /// Describe the paths usable with this mapping, plan and account binding.
    /// A pinned policy offers only [`SourceKind::BoundCollector`]. A reader
    /// that fails local prerequisites is not offered. No account value is returned.
    pub fn sources<'p>(&self, policy: &'p Policy) -> Result<Vec<Source<'p>>, &'static str> {
        self.validate_policy(policy)?;
        let columns = collector::activity_columns(policy);
        let mut sources = Vec::new();
        let interval = self.interval_history(policy);
        let members = self.smartsheet_members(policy);
        let hubspot = self.hubspot_seats(policy);
        let mural = self.mural_tiered(policy);
        let workplace = super::zoom_workplace(self.application, &policy.plan);
        let onepassword = self.onepassword_business(policy);
        let agents = self.zendesk_agents(policy);
        let freshdesk = self.freshdesk_agents(policy);
        let membership = super::membership::Membership::for_plan(self.application, &policy.plan);
        let docker = self.docker_licenses(policy);
        let needs_id = onepassword
            || membership.is_some()
            || docker
            || agents
            || freshdesk
            || members
            || hubspot
            || mural
            || workplace
            || policy
                .licenses
                .values()
                .any(|rule| rule.requires.is_some() || rule.inactive.access_risk());
        let team = self.dropbox_team(policy);
        let mut add = |kind, supplied: Vec<&'p str>, id, license, periods, date, history| {
            let mut roster = vec![
                policy.email.as_str(),
                &policy.license,
                &policy.assigned,
                &policy.protected,
            ];
            if self.account.is_some() {
                roster.push("account");
            }
            if needs_id || id {
                roster.push("user_id");
            }
            if let Some(product) = membership {
                roster.extend(product.fields());
            } else if team {
                roster.extend(["team_status", "licenses_used"]);
            } else if docker {
                roster.extend(["licenses_assigned", "desktop_coverage"]);
            } else if agents {
                roster.extend(["suspended", "seats_used"]);
            } else if freshdesk {
                roster.extend(super::FRESHDESK_FIELDS);
            } else if members {
                roster.push("assigned_members");
            } else if hubspot {
                roster.extend(super::hubspot::FIELDS);
            } else if mural {
                roster.extend(super::mural::FIELDS);
            } else if workplace {
                roster.extend(super::usage::zoom::FIELDS);
            } else if onepassword {
                roster.extend(super::onepassword::FIELDS);
            }
            if let SourceKind::Native(format) = kind {
                roster.extend(format.input_only());
                if format == NativeReport::GoogleWorkspace {
                    roster.push("licenses_assigned");
                }
            } else if kind == SourceKind::Api && self.application == "salesforce" {
                roster.extend(NativeReport::Salesforce.input_only());
            }
            let roster_activity = columns
                .iter()
                .copied()
                .filter(|s| !supplied.contains(s))
                .collect();
            sources.push(Source {
                kind,
                inventory_reader: match kind {
                    SourceKind::Native(format) => format.inventory_reader(),
                    _ => None,
                },
                google_service_events: if kind == SourceKind::Native(NativeReport::GoogleWorkspace)
                {
                    reports::workspace::service_columns(policy)
                } else {
                    None
                },
                google_licenses_limit: (kind == SourceKind::Native(NativeReport::GoogleWorkspace))
                    .then_some(reports::workspace::LOOKUP_LIMIT),
                graph_usage_periods: if kind == SourceKind::Native(NativeReport::MicrosoftLicenses)
                {
                    graph::periods(self.application, policy.required_days())
                } else {
                    Vec::new()
                },
                roster,
                roster_activity,
                collector_columns: match kind {
                    SourceKind::Collector => Some(collector::columns(&supplied, false)),
                    SourceKind::BoundCollector => Some(collector::columns(&supplied, true)),
                    _ => None,
                },
                supplied,
                license: if membership.is_some() {
                    Some("seat")
                } else if workplace {
                    Some("licensed")
                } else if team {
                    Some("team")
                } else if docker {
                    Some("desktop")
                } else if agents {
                    Some("agent")
                } else if freshdesk {
                    Some("full-time")
                } else if members {
                    Some("member")
                } else {
                    license
                },
                periods,
                date,
                history,
            });
        };
        add(
            SourceKind::Mapped,
            vec![],
            false,
            None,
            None,
            EvidenceDate::Export,
            interval.unwrap_or(ActivityHistory::OperatorDefined),
        );
        let collector_period = || {
            Some(Periods::Range {
                minimum: policy.required_days(),
                maximum: None,
            })
        };
        let signals = collector::signals(policy).ok();
        if let Some(columns) = &signals {
            add(
                SourceKind::Collector,
                columns.clone(),
                true,
                None,
                collector_period(),
                EvidenceDate::Export,
                interval.unwrap_or(ActivityHistory::OperatorDefined),
            );
        }
        let capabilities = self.validate()?.capabilities(&policy.plan);
        for format in capabilities
            .native_format
            .into_iter()
            .chain(capabilities.inventory_alternative)
        {
            let Ok(periods) = reports::requirements(*self, policy, format) else {
                continue;
            };
            let date = match format {
                NativeReport::Graph | NativeReport::Docker => EvidenceDate::Refresh,
                NativeReport::Notion
                | NativeReport::Claude
                | NativeReport::SlackActivity
                | NativeReport::Docusign
                | NativeReport::LeverActivity
                | NativeReport::Cursor
                | NativeReport::Gemini
                | NativeReport::Asana
                | NativeReport::Intercom
                | NativeReport::Postman => EvidenceDate::CompletedDay,
                NativeReport::Chatgpt => EvidenceDate::PeriodEnd,
                NativeReport::Atlassian
                | NativeReport::Airtable
                | NativeReport::Canva
                | NativeReport::Box
                | NativeReport::GithubCopilot
                | NativeReport::GithubLicenses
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
                | NativeReport::GoogleWorkspace
                | NativeReport::Outreach
                | NativeReport::Clickup
                | NativeReport::Zendesk
                | NativeReport::Webex
                | NativeReport::Smartsheet
                | NativeReport::Salesforce => EvidenceDate::Export,
            };
            let activity = format.activity(policy);
            let history = if activity.is_empty() {
                ActivityHistory::OperatorDefined
            } else if format.bounded_events() {
                ActivityHistory::events(policy.window_for(activity[0]), &periods)
            } else {
                ActivityHistory::LastSeen
            };
            add(
                SourceKind::Native(format),
                activity,
                format.needs_id(*self),
                format.license(&policy.plan),
                Some(periods),
                date,
                history,
            );
        }
        if let Some(reader) = self
            .account
            .and_then(|id| Adapter::for_policy(self.application, id, policy).ok())
        {
            add(
                SourceKind::Api,
                vec![reader.signal()],
                true,
                match reader {
                    Adapter::Zoom(_) => Some("licensed"),
                    Adapter::Claude(_) | Adapter::Outreach(_) => Some("seat"),
                    Adapter::Zendesk(_) => Some("agent"),
                    _ => None,
                },
                None,
                reader.evidence_date(),
                match (interval, reader.event_period()) {
                    (Some(history), _) => history,
                    (_, Some(days)) => ActivityHistory::events(
                        policy.window_for(reader.signal()),
                        &Periods::OneOf(vec![days]),
                    ),
                    (_, None) => ActivityHistory::LastSeen,
                },
            );
        }
        if let Some(columns) = signals.filter(|c| !c.contains(&collector::SPEC_COLUMN)) {
            add(
                SourceKind::BoundCollector,
                columns,
                true,
                None,
                collector_period(),
                EvidenceDate::Export,
                interval.unwrap_or(ActivityHistory::OperatorDefined),
            );
        }
        if policy.collector_spec_sha256.is_some() {
            sources.retain(|s| s.kind == SourceKind::BoundCollector);
        }
        Ok(sources)
    }
}
