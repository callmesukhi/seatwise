//! Reader eligibility and validation of previously enriched inventories.
//! These rules must also run when no live client is linked.

use jiff::{Timestamp, civil::Date, tz::TimeZone};

use super::collector;
use super::evidence::{self, Policy};
use super::reports::{claude, column, salesforce, zendesk};
use crate::config::ObjectId;

#[cfg(feature = "cli")]
mod live;
pub(super) mod zoom;

#[derive(Clone, Copy)]
pub(super) struct ActivityInterval {
    pub signal: &'static str,
    pub interval_days: u32,
    pub period_days: u32,
}

impl ActivityInterval {
    pub(super) fn start(self, end: Date) -> Option<Date> {
        end.checked_sub(jiff::Span::new().days(self.interval_days - 1))
            .ok()
    }

    pub(super) fn accepts_end(self, as_of: Date, day: Date) -> bool {
        crate::audit::recent(day, as_of, self.period_days)
            && (as_of - day).get_days() % self.interval_days as i32 == 0
    }

    pub(super) fn check_dates(
        self,
        as_of: Date,
        assigned: Option<Date>,
        signals: &[evidence::Observation],
    ) -> Result<()> {
        for signal in signals {
            let Some(day) = signal.last else { continue };
            if signal.column == self.signal {
                if !self.accepts_end(as_of, day)
                    || assigned.is_none_or(|start| self.start(day).is_none_or(|d| d < start))
                {
                    return Err("activity requires a complete reporting interval after assignment");
                }
            } else if assigned.is_some_and(|start| day < start) {
                return Err("roster activity predates assignment; leave uncertain dates blank");
            }
        }
        Ok(())
    }
}

impl super::collector::Scope<'_> {
    pub(super) fn activity_interval(&self, policy: &Policy) -> Option<ActivityInterval> {
        (self.application == "zoom" && policy.columns().any(|s| s == zoom::HOSTS.signal))
            .then_some(zoom::HOSTS)
    }
}

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "String")]
pub(crate) struct SalesforceDomain(String);

impl TryFrom<String> for SalesforceDomain {
    type Error = &'static str;

    fn try_from(label: String) -> Result<Self> {
        if !(1..=34).contains(&label.len())
            || label.contains("--")
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(
                "use only the lowercase Salesforce production My Domain label, not a URL, hostname or sandbox",
            );
        }
        Ok(Self(label))
    }
}

#[cfg(feature = "cli")]
impl SalesforceDomain {
    pub(crate) fn host(&self) -> String {
        format!("{}.my.salesforce.com", self.0)
    }
}

// Saved app fetch inventories imply a fixed range, unlike offline imports.
pub(crate) const CLAUDE_DAYS: u32 = 180;
pub(super) const CLAUDE_PAGE_SIZE: usize = 100;

pub(crate) enum Adapter<'a> {
    Claude(&'a str),
    Google(&'a str),
    Slack(&'a str),
    SlackEnterprise(&'a str),
    Copilot(&'a str),
    MicrosoftCopilot(&'a str),
    Gitlab(&'a str),
    Gong(&'a str),
    Outreach(&'a str),
    Salesforce(&'a str),
    Clickup(&'a str),
    Zendesk(&'a str),
    Miro(&'a str),
    Monday(&'a str),
    Zoom(&'a str),
}

pub(super) fn utc(t: Timestamp, today: Date) -> Result<Option<Date>> {
    let date = TimeZone::UTC.to_datetime(t).date();
    if date > today {
        return Err("activity occurs after the inventory date");
    }
    Ok((date > jiff::civil::date(1970, 1, 1)).then_some(date))
}

pub(super) fn google_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub(super) fn google_profile_id(id: &str) -> bool {
    // Reports API reserves this placeholder for actors without a Workspace profile.
    id != "105250506097979753968"
        && !id.is_empty()
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn google_customer(id: &str) -> bool {
    id.strip_prefix('C').is_some_and(google_id)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DirectoryUser {
    pub(super) id: String,
    customer_id: String,
    primary_email: String,
    last_login_time: Option<String>,
    is_admin: bool,
    is_delegated_admin: bool,
    suspended: bool,
    archived: bool,
}

impl DirectoryUser {
    pub(super) fn principal(&self, account: &str) -> Result<crate::UserEmail> {
        if self.customer_id != account || !google_id(&self.id) {
            return Err("invalid Directory user ID or mismatched Google customer");
        }
        crate::UserEmail::parse(&self.primary_email).map_err(|_| "invalid Directory primary email")
    }

    pub(super) fn protected(&self) -> bool {
        self.is_admin || self.is_delegated_admin || self.suspended || self.archived
    }

    pub(super) fn login(&self, date: Date) -> Result<Option<Date>> {
        match &self.last_login_time {
            Some(t) => utc(
                t.parse().map_err(|_| "invalid Directory login timestamp")?,
                date,
            ),
            None => Ok(None),
        }
    }
}

pub(super) const COPILOT_RETENTION: u32 = 90;

pub(super) fn github_org(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

pub(super) fn numeric_id(id: &str) -> bool {
    id.parse::<u64>()
        .is_ok_and(|n| n != 0 && n.to_string() == id)
}

const GONG_PERIOD: u32 = 120;
// Allow a stale observation even when the first bucket spans two UTC days.
const GONG_MAX_DAYS: u32 = GONG_PERIOD - 2;

fn gong_account(value: &str) -> bool {
    value
        .strip_prefix("us-")
        .is_some_and(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn gong_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}

fn miro_license(key: &str) -> bool {
    matches!(
        key,
        "advanced"
            | "standard"
            | "basic"
            | "full"
            | "occasional"
            | "free"
            | "free-restricted"
            | "full-trial"
    )
}

impl<'a> Adapter<'a> {
    pub fn for_policy(app: &str, account: &'a str, p: &Policy) -> Result<Self> {
        use super::Collection;
        let application = super::find(app).ok_or("unknown application")?;
        if application.capabilities(&p.plan).activity_api != super::Support::Conditional {
            return Err("no live reader for this application or plan; use a mapped CSV");
        }
        let adapter = match application.collection {
            Collection::Directory if google_customer(account) => Self::Google(account),
            Collection::AccessLogs if p.plan == "enterprise-plus" => {
                if !super::reports::slack_billing::enterprise_id(account)
                    || p.window_for("last_read_or_post") > super::reports::slack_activity::DAYS
                {
                    return Err(
                        "use a Slack organization ID starting with E and at most 90 days for Last active",
                    );
                }
                Self::SlackEnterprise(account)
            }
            Collection::AccessLogs if account.starts_with('T') => Self::Slack(account),
            Collection::GitlabMembers if numeric_id(account) => Self::Gitlab(account),
            Collection::MiroMembers if numeric_id(account) => Self::Miro(account),
            Collection::MondayUsers if numeric_id(account) => Self::Monday(account),
            Collection::Mapped if app == "claude" => {
                if !crate::user::lowercase_uuid(account)
                    || !application
                        .fixed_signals(&p.plan)
                        .is_some_and(|s| p.signals == s)
                    || p.window_for("last_claude_activity") > CLAUDE_DAYS
                {
                    return Err(
                        "use the lowercase Claude organization UUID, both catalog signals and at most 180 days for last_claude_activity",
                    );
                }
                Self::Claude(account)
            }
            Collection::Mapped if app == "clickup" && numeric_id(account) => Self::Clickup(account),
            Collection::Mapped if app == "zendesk" && zendesk::subdomain(account) => {
                if p.signals != application.signals {
                    return Err("use the exact Zendesk access and independent agent work signals");
                }
                Self::Zendesk(account)
            }
            Collection::Mapped if app == "salesforce" => {
                salesforce::requirements(Some(account), p)?;
                super::NativeReport::Salesforce.check_mapping(p)?;
                if p.signals != application.signals {
                    return Err("use the exact Salesforce login and independent activity signals");
                }
                Self::Salesforce(account)
            }
            Collection::OutreachUsers => {
                super::reports::outreach::validate(Some(account), p)?;
                if p.signals != application.signals {
                    return Err("use the exact Outreach sign-in and independent activity signals");
                }
                Self::Outreach(account)
            }
            Collection::ZoomHosts if numeric_id(account) => {
                zoom::validate_policy(p)?;
                Self::Zoom(account)
            }
            Collection::GongDaily => {
                if !gong_account(account) || p.window_for("last_gong_activity") > GONG_MAX_DAYS {
                    return Err(
                        "use the Gong us-<digits> company API label and at most 118 inactivity days, or use mapped CSV",
                    );
                }
                Self::Gong(account)
            }
            Collection::CopilotReport => {
                if ObjectId::try_from(account.to_owned())?.as_str() != account
                    || p.window_for("last_copilot_activity") > 180
                {
                    return Err(
                        "use a lowercase Entra tenant GUID and at most 180 days for Copilot activity",
                    );
                }
                Self::MicrosoftCopilot(account)
            }
            Collection::CopilotSeats => {
                if !github_org(account) || p.window_for("last_copilot_activity") > COPILOT_RETENTION
                {
                    return Err(
                        "use a GitHub organization login and at most 90 days for Copilot activity",
                    );
                }
                Self::Copilot(account)
            }
            _ => {
                return Err(
                    "no live reader for this application, plan or account; use a mapped CSV",
                );
            }
        };
        let signal = adapter.signal();
        if !p.signals.iter().any(|s| s == signal)
            || p.signals.len() < 2
            || p.signals
                .iter()
                .any(|s| matches!(s.as_str(), "user_id" | "account"))
        {
            return Err("configure the API signal and at least one independent activity column");
        }
        Ok(adapter)
    }

    pub(crate) fn signal(&self) -> &'static str {
        match self {
            Self::Claude(_) => "last_claude_activity",
            Self::Google(_) | Self::Salesforce(_) => "last_login",
            Self::Slack(_) => "last_access",
            Self::SlackEnterprise(_) => "last_read_or_post",
            Self::Gitlab(_) => "last_gitlab_activity",
            Self::Gong(_) => "last_gong_activity",
            Self::Outreach(_) => "last_sign_in",
            Self::Clickup(_) => "last_active",
            Self::Zendesk(_) => "last_login_or_api",
            Self::Miro(_) => "last_miro_activity",
            Self::Monday(_) => "last_account_day",
            Self::Zoom(_) => zoom::HOSTS.signal,
            Self::Copilot(_) | Self::MicrosoftCopilot(_) => "last_copilot_activity",
        }
    }

    pub(crate) fn event_period(&self) -> Option<u32> {
        match self {
            Self::Claude(_) => Some(CLAUDE_DAYS),
            Self::Copilot(_) => Some(COPILOT_RETENTION),
            Self::Gong(_) => Some(GONG_PERIOD),
            Self::SlackEnterprise(_) => Some(super::reports::slack_activity::DAYS),
            _ => None,
        }
    }

    pub(super) fn account(&self) -> &'a str {
        match self {
            Self::Claude(a)
            | Self::Google(a)
            | Self::Miro(a)
            | Self::Monday(a)
            | Self::Zoom(a)
            | Self::Gong(a)
            | Self::Outreach(a)
            | Self::Salesforce(a)
            | Self::Clickup(a)
            | Self::Zendesk(a)
            | Self::Slack(a)
            | Self::SlackEnterprise(a)
            | Self::Copilot(a)
            | Self::MicrosoftCopilot(a)
            | Self::Gitlab(a) => a,
        }
    }

    fn application(&self) -> &'static str {
        match self {
            Self::Claude(_) => "claude",
            Self::Google(_) => "google-workspace",
            Self::Slack(_) | Self::SlackEnterprise(_) => "slack",
            Self::Gitlab(_) => "gitlab",
            Self::Gong(_) => "gong",
            Self::Outreach(_) => "outreach",
            Self::Salesforce(_) => "salesforce",
            Self::Clickup(_) => "clickup",
            Self::Zendesk(_) => "zendesk",
            Self::Miro(_) => "miro",
            Self::Monday(_) => "monday",
            Self::Zoom(_) => "zoom",
            Self::Copilot(_) => "github-copilot",
            Self::MicrosoftCopilot(_) => "microsoft-365-copilot",
        }
    }

    pub(super) fn columns(&self) -> [&'static str; 3] {
        ["seatwise_app", "seatwise_as_of", self.signal()]
    }

    pub(super) fn can_protect(&self) -> bool {
        // monday.com admins must already be protected on the input roster.
        matches!(
            self,
            Self::Google(_) | Self::Gitlab(_) | Self::Copilot(_) | Self::Miro(_) | Self::Zoom(_)
        )
    }

    pub(super) fn includes_activity(&self, day: Date, assigned: &str, as_of: Date) -> bool {
        match self {
            Self::Copilot(_)
            | Self::Outreach(_)
            | Self::Salesforce(_)
            | Self::SlackEnterprise(_) => {
                evidence::date(assigned, as_of).is_some_and(|start| start <= day)
            }
            Self::Zoom(_) => evidence::date(assigned, as_of)
                .is_some_and(|start| zoom::HOSTS.start(day).is_some_and(|d| d >= start)),
            _ => true,
        }
    }

    pub(super) fn checked_roster<'r>(
        &self,
        workspace: &str,
        p: &Policy,
        input: &'r [u8],
        as_of: Date,
    ) -> Result<(csv::Reader<&'r [u8]>, Vec<evidence::Finding>)> {
        if matches!(self, Self::Claude(_)) {
            claude::check_period(as_of, CLAUDE_DAYS)?;
        }
        let mut csv = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(input);
        let headers = csv.headers().map_err(|_| "invalid roster")?;
        for name in ["user_id", "account", &p.protected, &p.license, &p.assigned] {
            column(headers, name)?;
        }
        if headers
            .iter()
            .any(|h| h == self.signal() || collector::MARKERS.contains(&h))
            || p.columns()
                .any(|h| h != self.signal() && column(headers, h).is_err())
        {
            return Err("omit the API column and include independent signals in the input roster");
        }
        let scope = collector::Scope {
            application: self.application(),
            workspace,
            account: Some(self.account()),
        };
        let original = scope.evaluate(input, p, as_of, None)?;
        self.check_identities(&original)?;
        if matches!(self, Self::Salesforce(_)) {
            salesforce::bindings(input, &original, p, as_of)?;
        }
        Ok((csv, original))
    }

    fn check_identities(&self, rows: &[evidence::Finding]) -> Result<()> {
        let ids = super::collector::identities(rows)?;
        if matches!(
            self,
            Self::Gitlab(_)
                | Self::Claude(_)
                | Self::MicrosoftCopilot(_)
                | Self::Copilot(_)
                | Self::Miro(_)
                | Self::Monday(_)
                | Self::Outreach(_)
                | Self::Salesforce(_)
                | Self::Clickup(_)
                | Self::Zendesk(_)
                | Self::SlackEnterprise(_)
                | Self::Zoom(_)
        ) && ids.len() != rows.len()
        {
            return Err("expected one billed assignment per user");
        }
        for &id in ids.keys() {
            let valid = match self {
                Self::Claude(_) => super::membership::claude_id(id),
                Self::MicrosoftCopilot(_) => ObjectId::try_from(id.to_owned())?.as_str() == id,
                Self::Gitlab(_)
                | Self::Copilot(_)
                | Self::Miro(_)
                | Self::Monday(_)
                | Self::Zendesk(_)
                | Self::Clickup(_) => numeric_id(id),
                Self::Gong(_) => gong_id(id),
                Self::Outreach(_) => super::grants::valid_user_id(id),
                Self::Salesforce(_) => salesforce::user_id(id),
                Self::Zoom(_) => zoom::valid_id(id),
                Self::Google(_) => google_id(id),
                Self::Slack(_) => id.bytes().all(|b| b.is_ascii_alphanumeric()),
                Self::SlackEnterprise(_) => super::reports::slack_billing::user_id(id),
            };
            if !valid {
                return Err("invalid vendor user ID");
            }
        }
        if matches!(self, Self::Miro(_)) && rows.iter().any(|r| !miro_license(&r.license)) {
            return Err("use exact Miro API license keys with hyphens, or use a mapped CSV");
        }
        if matches!(self, Self::Zoom(_)) && rows.iter().any(|r| r.license != "licensed") {
            return Err("Zoom host reports require one licensed assignment per paid host");
        }
        if matches!(self, Self::Outreach(_)) && rows.iter().any(|r| r.license != "seat") {
            return Err("Outreach requires one seat per unlocked user");
        }
        if matches!(self, Self::Clickup(_)) && rows.len() > 1_000 {
            return Err(
                "ClickUp fetch supports up to 1,000 members; import a complete snapshot instead",
            );
        }
        if matches!(self, Self::Zendesk(_)) && rows.len() > 100 * zendesk::BATCH_SIZE {
            return Err("over 10,000 Zendesk agents; import all saved responses offline instead");
        }
        if matches!(self, Self::Claude(_)) && rows.len() > 100 * CLAUDE_PAGE_SIZE {
            return Err("over 10,000 Claude members; import a complete offline report instead");
        }
        Ok(())
    }

    pub(super) fn check_join(
        &self,
        policy: &Policy,
        as_of: Date,
        headers: &csv::StringRecord,
        rows: &[evidence::Finding],
    ) -> Result<()> {
        let columns = self.columns();
        let offset = headers.len().saturating_sub(columns.len());
        if !headers.iter().skip(offset).eq(columns)
            || policy
                .signals
                .iter()
                .chain([&policy.protected])
                .any(|name| !headers.iter().any(|h| h == name))
        {
            return Err("reader columns do not match the profile; fetch again");
        }
        if self.event_period().is_some_and(|period| {
            rows.iter().any(|row| {
                row.observations.iter().any(|s| {
                    s.column == self.signal()
                        && s.last
                            .is_some_and(|d| !crate::audit::recent(d, as_of, period))
                })
            })
        }) {
            return Err("activity outside the reader's reporting period; fetch again");
        }
        if matches!(self, Self::SlackEnterprise(_)) {
            super::reports::slack_activity::completed(as_of)?;
        }
        if matches!(self, Self::Claude(_)) {
            claude::check_period(as_of, CLAUDE_DAYS)?;
        }
        if matches!(
            self,
            Self::Zoom(_)
                | Self::Claude(_)
                | Self::Outreach(_)
                | Self::Salesforce(_)
                | Self::SlackEnterprise(_)
                | Self::Zendesk(_)
                | Self::Clickup(_)
        ) {
            for name in policy.columns().chain([&policy.assigned]) {
                column(headers, name)?;
            }
        }
        self.check_identities(rows)
    }
}
