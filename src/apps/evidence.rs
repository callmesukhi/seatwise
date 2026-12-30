//! Read-only CSV evidence for a single subscription. No provider write handles.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{
    collector::Scope,
    grants::{GrantKind, Grants},
    valid_key,
};
use crate::UserEmail;
use crate::audit::recent;

/// A proposed manual operation. None of these values authorizes execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Explicitly retain a tier, e.g. a free license.
    Keep,
    /// Move to a configured lower tier.
    Downgrade,
    /// Reclaim a license while retaining the account.
    Unassign,
    /// Reclaim an independently assigned add-on.
    RemoveAddon,
    /// Revoke application access, not the organization-wide identity.
    RemoveAccess,
    /// Application suspension for administrator review.
    Suspend,
    /// Application deactivation for administrator review.
    Deactivate,
}

impl Action {
    /// Potential loss of application access requires a separate review.
    pub fn access_risk(self) -> bool {
        matches!(self, Self::RemoveAccess | Self::Suspend | Self::Deactivate)
    }
}

/// A single authority for an assignment. Hybrid is resolved per CSV record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    /// Administrator must first establish the source of truth.
    Manual,
    /// Managed within the application.
    Direct,
    /// Okta app or dedicated group.
    Okta,
    /// Microsoft Entra enterprise application or dedicated group.
    Entra,
    /// PingOne assignment.
    PingOne,
    /// Other identity provider.
    Idp,
    /// Existing script or provisioning workflow.
    Middleware,
    /// Read the authoritative owner of each grant from the roster.
    Hybrid,
}

impl std::str::FromStr for Owner {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(value))
            .map_err(|_| "expected manual, direct, okta, entra, pingone, idp, middleware or hybrid")
    }
}

/// One operator-defined license rule. Rules are scoped to one subscription.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Action proposed when all configured activity is old.
    pub inactive: Action,
    /// Required for downgrade. Must point to a different, retained tier.
    pub target: Option<String>,
    /// If set, recent general use but stale use of this feature can justify downgrade.
    pub premium_activity: Option<String>,
}

/// Header mappings and audit rules. Values are column names, not column positions.
#[derive(Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// Subscription edition; never confers permission to use an API.
    pub plan: String,
    /// Declared management route for manual work.
    pub owner: Owner,
    /// Maximum proposals to include in one manual handoff.
    pub max_changes: usize,
    /// Known continuous coverage through the export day, if bounded by retention.
    pub coverage_days: Option<u32>,
    /// Email column.
    pub email: String,
    /// Entitlement key column.
    pub license: String,
    /// Boolean protection flag including administrators and other exclusions.
    pub protected: String,
    /// License assignment date column.
    pub assigned: String,
    /// UTC last-use columns. Every signal must be known for an inactivity proposal.
    pub signals: Vec<String>,
    /// Number of days to consider recent, including the export day.
    pub days: u32,
    /// Minimum time to hold a new license.
    pub grace_days: u32,
    /// Exact entitlement keys, not a universal ordering of tiers.
    pub licenses: BTreeMap<String, Rule>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            plan: "unknown".into(),
            owner: Owner::Manual,
            max_changes: 25,
            coverage_days: None,
            email: "email".into(),
            license: "license".into(),
            protected: "protected".into(),
            assigned: "assigned_on".into(),
            signals: vec!["last_active".into()],
            days: 90,
            grace_days: 30,
            licenses: BTreeMap::new(),
        }
    }
}

impl Policy {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if !valid_key(&self.plan) || !(1..=500).contains(&self.max_changes) {
            return Err("use a lowercase plan key and a handoff limit of 1-500");
        }
        if !(30..=730).contains(&self.days) || self.grace_days > 365 || self.signals.is_empty() {
            return Err("expected activity signals, 30-730 inactivity days and 0-365 grace days");
        }
        let mut headers = BTreeSet::from([
            "owner",
            "user_id",
            "account",
            "directory_user_id",
            "authority_id",
            "seatwise_app",
            "seatwise_as_of",
            "seatwise_workspace",
            "seatwise_period",
            "seatwise_collector",
        ]);
        for h in [&self.email, &self.license, &self.protected, &self.assigned]
            .into_iter()
            .chain(&self.signals)
        {
            if h.trim().is_empty() || h.chars().any(char::is_control) || !headers.insert(h.as_str())
            {
                return Err("mapped column names must be distinct and nonempty");
            }
        }
        for (name, rule) in &self.licenses {
            if !valid_key(name) {
                return Err("use lowercase license keys");
            }
            if rule.inactive == Action::Downgrade {
                if !rule
                    .target
                    .as_ref()
                    .and_then(|t| self.licenses.get(t))
                    .is_some_and(|r| r.inactive == Action::Keep)
                {
                    return Err("downgrade requires a target with a keep rule");
                }
            } else if rule.target.is_some() || rule.premium_activity.is_some() {
                return Err("target and premium_activity require a downgrade rule");
            }
            if rule.premium_activity.as_ref().is_some_and(|h| {
                h.trim().is_empty()
                    || h.chars().any(char::is_control)
                    || headers.contains(h.as_str())
            }) {
                return Err("premium activity requires a separate column");
            }
        }
        Ok(())
    }
}

/// Per-entitlement outcome, never an execution command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No license change.
    Keep,
    /// Evidence is insufficient.
    Review,
    /// An administrator must review the action and its effects.
    Propose(Action),
}

/// Private record, not part of aggregate serialization.
pub struct Finding {
    /// CSV record number including the header.
    pub record: usize,
    /// Normalized identity, not sufficient for live operations.
    pub email: UserEmail,
    /// Optional stable application identifier. Never included in audit reports.
    pub user_id: Option<String>,
    /// Source entitlement.
    pub license: String,
    /// Resolved authority, absent for missing or inconsistent ownership.
    pub owner: Option<Owner>,
    /// Optional corroborated assignment path; never a write handle.
    pub grant: Option<GrantKind>,
    /// Policy interpretation, independent of the proposed operation.
    pub classification: Classification,
    /// Destination for an explicit downgrade.
    pub target: Option<String>,
    /// Most recent qualifying activity.
    pub last_active: Option<Date>,
    /// Most recent premium activity if requested.
    pub premium: Option<Date>,
    /// Evidence-based result.
    pub outcome: Outcome,
    /// Explanation without personal information.
    pub reason: &'static str,
}

/// Why a particular entitlement is retained, flagged or proposed for review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    /// Kept by policy, grace, protection or recent activity.
    Retained,
    /// All required signals were outside their window.
    Inactive,
    /// Recent ordinary use without recent premium use.
    Underutilized,
    /// Evidence, coverage, ownership or the proposed transition needs review.
    InsufficientEvidence,
}

pub(super) fn date(value: &str, as_of: Date) -> Option<Date> {
    value
        .parse::<Date>()
        .ok()
        .filter(|d| *d > jiff::civil::date(1970, 1, 1) && *d <= as_of && d.to_string() == value)
}

/// Evaluate a complete assignment inventory. Reject malformed or ambiguous identities
/// rather than projecting savings from a partially imported file.
///
/// # Errors
/// Returns a non-personal diagnostic for invalid policy, headers, identities or duplicate grants.
pub fn evaluate(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
) -> Result<Vec<Finding>, &'static str> {
    evaluate_for(reader, policy, as_of, None, None)
}

/// Audit a normalized roster with independent, organization-wide grant evidence.
pub fn evaluate_with_grants(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    grants: &Grants,
) -> Result<Vec<Finding>, &'static str> {
    grants.scope().evaluate(reader, policy, as_of, Some(grants))
}

pub(super) fn evaluate_for(
    reader: impl Read,
    policy: &Policy,
    as_of: Date,
    profile: Option<Scope<'_>>,
    dependencies: Option<&Grants>,
) -> Result<Vec<Finding>, &'static str> {
    if let Some(scope) = profile {
        scope.validate_policy(policy)?;
        if dependencies.is_some_and(|g| {
            let other = g.scope();
            other.application != scope.application || other.workspace != scope.workspace
        }) {
            return Err("grant evidence belongs to a different subscription");
        }
    } else {
        policy.validate()?;
    }
    if dependencies.is_some_and(|map| map.date != as_of) {
        return Err("assignment authority export date does not match inventory");
    }
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(reader);
    let mut headers = BTreeMap::new();
    for (i, h) in csv
        .headers()
        .map_err(|_| "cannot read CSV headers")?
        .iter()
        .enumerate()
    {
        if h.is_empty() || headers.insert(h.to_owned(), i).is_some() {
            return Err("empty or duplicate CSV header");
        }
    }
    if !headers.contains_key(&policy.email) || !headers.contains_key(&policy.license) {
        return Err("missing mapped identity or license column");
    }
    let collector = headers.contains_key("seatwise_collector");
    if collector {
        super::collector::check_columns(csv.headers().map_err(|_| "invalid inventory")?, policy)?;
    }
    let imported = collector
        || headers.contains_key("seatwise_period")
        || headers.contains_key("seatwise_workspace");
    let enriched =
        imported || headers.contains_key("seatwise_app") || headers.contains_key("seatwise_as_of");
    let binding = if enriched {
        let profile = profile.ok_or("use a matching application profile for enriched data")?;
        if !imported {
            let account = profile
                .account
                .ok_or("enriched data requires a vendor account")?;
            super::usage::Adapter::for_policy(profile.application, account, policy)?;
        }
        Some((profile, as_of.to_string()))
    } else {
        None
    };
    let mut grants = BTreeSet::new();
    let mut grant_counts = BTreeMap::new();
    let mut id_counts = BTreeMap::new();
    let mut destinations = BTreeMap::new();
    let mut result = Vec::new();
    let mut report_period = None;
    let account = profile.and_then(|p| p.account);
    for (i, row) in csv.records().enumerate() {
        let row = row.map_err(|_| "malformed application CSV record")?;
        let get = |h: &str| headers.get(h).and_then(|idx| row.get(*idx)).unwrap_or("");
        if account.is_some_and(|account| get("account") != account) {
            return Err("inventory account does not match the configured account");
        }
        if let Some((profile, stamp)) = &binding {
            if get("seatwise_app") != profile.application
                || get("seatwise_as_of") != stamp
                || (!imported && Some(get("account")) != profile.account)
            {
                return Err(
                    "enriched inventory does not match application, account or export date",
                );
            }
            if imported {
                let period = get("seatwise_period")
                    .parse()
                    .map_err(|_| "missing report period")?;
                if report_period
                    .replace(period)
                    .is_some_and(|previous| previous != period)
                {
                    return Err("inconsistent activity report periods");
                }
                if collector {
                    if get("seatwise_collector") != super::collector::FORMAT
                        || period < policy.days
                        || get("account") != profile.account.unwrap_or_default()
                    {
                        return Err("invalid collector format, identity, account or coverage");
                    }
                } else if i == 0 {
                    super::reports::validate(*profile, policy, period)?;
                }
                if get("seatwise_workspace") != profile.workspace {
                    return Err("activity report belongs to another workspace");
                }
            }
        }
        let email = UserEmail::parse(get(&policy.email)).map_err(|_| "invalid assignment email")?;
        let license = get(&policy.license);
        if email.as_str().chars().any(char::is_control) || !valid_key(license) {
            return Err("expected an email and a normalized license key on every record");
        }
        if !grants.insert((email.clone(), license.to_owned())) {
            return Err("duplicate email and license assignment");
        }
        *grant_counts.entry(email.clone()).or_insert(0usize) += 1;
        if headers.contains_key("user_id") {
            *id_counts.entry(get("user_id").to_owned()).or_insert(0usize) += 1;
        }
        let route = dependencies
            .filter(|map| {
                map.matches_identity(
                    &email,
                    license,
                    get("authority_id"),
                    get("directory_user_id"),
                )
            })
            .and_then(|map| map.resolve(&email, license));
        let declared = match policy.owner {
            Owner::Hybrid if !headers.contains_key("owner") => route.map(|(owner, _)| owner),
            Owner::Hybrid => get("owner")
                .parse()
                .ok()
                .filter(|o| !matches!(o, Owner::Hybrid | Owner::Manual)),
            fixed if headers.contains_key("owner") && get("owner").parse().ok() != Some(fixed) => {
                None
            }
            fixed => Some(fixed),
        };
        let owner = declared.filter(|owner| {
            dependencies.is_none() || route.is_some_and(|(actual, _)| actual == *owner)
        });
        let assigned = date(get(&policy.assigned), as_of);
        let rule = policy.licenses.get(license);
        let premium_column = rule.and_then(|r| r.premium_activity.as_deref());
        let premium = premium_column.and_then(|c| date(get(c), as_of));
        let last_active = policy
            .signals
            .iter()
            .map(|s| date(get(s), as_of))
            .collect::<Option<Vec<_>>>()
            .and_then(|days| days.into_iter().max());
        let (outcome, reason) = match (get(&policy.protected), assigned, rule, last_active) {
            ("true", ..) => (Outcome::Keep, "protected assignment"),
            ("false", Some(day), _, _) if recent(day, as_of, policy.grace_days) => {
                (Outcome::Keep, "assignment in grace period")
            }
            ("false", Some(_), Some(r), _) if r.inactive == Action::Keep => {
                (Outcome::Keep, "retained tier")
            }
            ("false", Some(_), Some(r), Some(last)) => {
                if premium_column.is_some() && premium.is_none() {
                    (Outcome::Review, "missing or invalid premium evidence")
                } else if premium.is_some_and(|d| recent(d, as_of, policy.days)) {
                    (Outcome::Keep, "recent premium activity")
                } else if !recent(last, as_of, policy.days) {
                    (
                        Outcome::Propose(r.inactive),
                        "all configured activity outside window",
                    )
                } else if premium_column.is_some() {
                    (
                        Outcome::Propose(Action::Downgrade),
                        "active without recent premium activity",
                    )
                } else {
                    (Outcome::Keep, "recent activity")
                }
            }
            ("false", Some(_), None, _) => (Outcome::Review, "no rule for this license"),
            ("false", Some(_), _, None) => (Outcome::Review, "missing, invalid or future activity"),
            ("false", None, ..) => (
                Outcome::Review,
                "missing, invalid or future assignment date",
            ),
            _ => (Outcome::Review, "missing or invalid protection evidence"),
        };
        if outcome == Outcome::Propose(Action::Downgrade) {
            let target = rule
                .and_then(|r| r.target.clone())
                .ok_or("missing destination")?;
            *destinations
                .entry((email.clone(), target))
                .or_insert(0usize) += 1;
        }
        result.push(Finding {
            record: i + 2,
            email,
            user_id: headers.get("user_id").map(|&idx| row[idx].to_owned()),
            license: license.to_owned(),
            owner,
            grant: route.filter(|_| owner.is_some()).map(|(_, kind)| kind),
            classification: match outcome {
                Outcome::Keep => Classification::Retained,
                Outcome::Review => Classification::InsufficientEvidence,
                Outcome::Propose(_)
                    if last_active.is_some_and(|day| recent(day, as_of, policy.days)) =>
                {
                    Classification::Underutilized
                }
                Outcome::Propose(_) => Classification::Inactive,
            },
            target: rule.and_then(|r| r.target.clone()),
            last_active,
            premium,
            outcome,
            reason,
        });
    }
    if result.is_empty() {
        return Err("empty assignment inventory");
    }
    if collector || (imported && profile.is_some_and(|p| p.application == "chatgpt-enterprise")) {
        super::collector::identities(&result)?;
    }
    for item in &mut result {
        if let Outcome::Propose(action) = item.outcome {
            let conflict = if item.owner.is_none() && dependencies.is_some() {
                Some("missing, conflicting, shared or indirect assignment authority")
            } else if item.owner.is_none() {
                Some("missing or ambiguous assignment owner")
            } else if policy.coverage_days.is_some_and(|days| days < policy.days) {
                Some("activity coverage shorter than policy window")
            } else if action.access_risk() && grant_counts[&item.email] > 1 {
                Some("other assignments may depend on application access")
            } else if action.access_risk()
                && (policy.coverage_days.is_none()
                    || item.user_id.as_ref().and_then(|id| id_counts.get(id)) != Some(&1)
                    || !dependencies.is_some_and(|map| map.permits_review(item, action, account)))
            {
                Some(
                    "access loss requires verified coverage, unique identity, grant and impact checks",
                )
            } else if item.target.as_ref().is_some_and(|t| {
                let key = (item.email.clone(), t.clone());
                grants.contains(&key) || destinations.get(&key).is_some_and(|n| *n > 1)
            }) {
                Some("destination already assigned or proposed more than once")
            } else {
                None
            };
            if let Some(reason) = conflict {
                item.outcome = Outcome::Review;
                item.classification = Classification::InsufficientEvidence;
                item.reason = reason;
            }
        }
        if item.outcome != Outcome::Propose(Action::Downgrade) {
            item.target = None;
        }
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) fn access_review_fixture() -> Vec<Finding> {
    let date = jiff::civil::date(2026, 1, 1);
    let policy: Policy =
        toml::from_str("owner='direct'\ncoverage_days=90\nlicenses.pro.inactive='deactivate'")
            .unwrap();
    let grants = b"as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-01,custom,west,lee@example.com,pro,direct,direct,west,member1\n";
    let checks = b"as_of,application,workspace,account,user_id,email,license,owner,action,releases_license,data_preserved,ownership_resolved,restorable,reactivation_prevented,isolated\n\
        2026-01-01,custom,west,,u1,lee@example.com,pro,direct,deactivate,true,true,true,true,true,true\n";
    let input = b"user_id,email,license,protected,assigned_on,last_active\n\
        u1,lee@example.com,pro,false,2024-01-01,2024-02-01\n\
        u2,protected@example.com,pro,true,2024-01-01,2024-02-01\n";
    let map = Grants::read(&grants[..], "custom", "west", date)
        .unwrap()
        .with_access_checks(&checks[..])
        .unwrap();
    evaluate_with_grants(&input[..], &policy, date, &map).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_grants_and_short_retention_cannot_create_savings() {
        let mut policy: Policy = toml::from_str(
            r#"
            licenses.pro = { inactive = "downgrade", target = "basic" }
            licenses.team = { inactive = "downgrade", target = "basic" }
            licenses.basic = { inactive = "keep" }
            licenses.admin = { inactive = "remove_access" }
        "#,
        )
        .unwrap();
        let input = "email,license,protected,assigned_on,last_active\n\
            jo@example.com,pro,false,2024-01-01,2025-01-02\n\
            jo@example.com,team,false,2024-01-01,2025-01-02\n\
            jo@example.com,admin,false,2024-01-01,2025-01-02\n\
            lee@example.com,team,false,2024-01-01,1970-01-01\n\
            sam@example.com,team,false,2024-01-01,2025-01-02";
        let run =
            |p: &Policy| evaluate(input.as_bytes(), p, jiff::civil::date(2026, 1, 1)).unwrap();
        let rows = run(&policy);
        assert!(
            rows[..4]
                .iter()
                .all(|r| r.outcome == Outcome::Review && r.target.is_none())
        );
        assert_eq!(rows[4].outcome, Outcome::Propose(Action::Downgrade));
        policy.coverage_days = Some(30);
        assert!(run(&policy).iter().all(|r| r.outcome == Outcome::Review));
    }
}
