//! Offline interchange for external activity collectors. No plugin code or credentials
//! are loaded. Callers establish source trust and supply the actual UTC evidence date.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use csv::StringRecord;
use jiff::civil::Date;

use super::evidence::{self, Action, Finding, Policy};
use super::grants::{Grants, valid_user_id};
use super::{find, valid_key};
use crate::UserEmail;

/// Version of the offline collector CSV, independent of the application catalog.
pub const FORMAT: &str = "signals-v1";

const FIELDS: [&str; 9] = [
    "format",
    "application",
    "workspace",
    "account",
    "as_of",
    "period",
    "user_id",
    "email",
    "license",
];
const MARKERS: [&str; 5] = [
    "seatwise_collector",
    "seatwise_app",
    "seatwise_workspace",
    "seatwise_as_of",
    "seatwise_period",
];

type Result<T> = std::result::Result<T, &'static str>;

fn signals(policy: &Policy) -> Result<Vec<&str>> {
    let mut names: Vec<_> = policy.signals.iter().map(String::as_str).collect();
    let extra: BTreeSet<_> = policy
        .licenses
        .values()
        .flat_map(|rule| rule.extra_signals().map(String::as_str))
        .collect();
    names.extend(extra);
    if names.iter().any(|s| FIELDS.contains(s) || s.trim() != *s) {
        return Err(
            "collector signal names must be trimmed and distinct from identity and scope columns",
        );
    }
    Ok(names)
}

pub(super) fn check_columns(headers: &StringRecord, policy: &Policy) -> Result<()> {
    let columns = signals(policy)?;
    let offset = headers.len().saturating_sub(MARKERS.len() + columns.len());
    if !headers
        .iter()
        .skip(offset)
        .eq(MARKERS.into_iter().chain(columns))
    {
        return Err("collector columns do not match the current policy; import again");
    }
    Ok(())
}

/// Scope of a mapped subscription. No file paths, live clients or terminal state.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    /// Catalog key, including `custom`. Figma uses its native People workflow.
    pub application: &'a str,
    /// Local subscription key.
    pub workspace: &'a str,
    /// Exact account identifier, if configured.
    pub account: Option<&'a str>,
}

impl Scope<'_> {
    pub(super) fn validate(&self) -> Result<()> {
        if find(self.application).is_none() || !valid_key(self.workspace) {
            return Err("expected a catalog application and a lowercase workspace key");
        }
        if self.account.is_some_and(|id| {
            id.is_empty()
                || id.len() > 100
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return Err("invalid vendor account identifier");
        }
        Ok(())
    }

    /// Check application restrictions, column mappings and policy consistency
    /// before reading a roster. This does not verify vendor permissions or coverage.
    ///
    /// ```
    /// use seatwise::apps::{collector::Scope, evidence::{Action, Policy, Rule}};
    ///
    /// let scope = Scope { application: "custom", workspace: "training", account: None };
    /// let mut policy = Policy::default();
    /// let mut downgrade = Rule::new(Action::Downgrade);
    /// downgrade.target = Some("basic".into());
    /// policy.licenses.insert("pro".into(), downgrade);
    /// assert!(scope.validate_policy(&policy).is_err()); // Missing destination rule
    /// policy.licenses.insert("basic".into(), Rule::new(Action::Keep));
    /// scope.validate_policy(&policy)?;
    /// # Ok::<(), &'static str>(())
    /// ```
    pub fn validate_policy(&self, policy: &Policy) -> Result<()> {
        self.validate()?;
        policy.validate()?;
        if self.application == "figma" {
            return Err("use the Figma People workflow instead");
        }
        for (license, rule) in &policy.licenses {
            match self.application {
                "github-copilot" | "microsoft-365-copilot"
                    if !matches!(rule.inactive, Action::Keep | Action::RemoveAddon) =>
                {
                    return Err("Copilot profiles can only keep or propose removing the add-on");
                }
                "gitlab" if matches!(rule.inactive, Action::Deactivate | Action::Suspend) => {
                    return Err("GitLab group reviews must not suspend or deactivate an account");
                }
                "jira" | "confluence"
                    if rule.inactive != Action::Keep
                        && !(rule.inactive == Action::RemoveAccess
                            && license == "user"
                            && matches!(
                                policy.plan.as_str(),
                                "standard" | "premium" | "enterprise"
                            )) =>
                {
                    return Err(
                        "Jira and Confluence only support keep or guarded app access review for paid users",
                    );
                }
                "notion"
                    if rule.inactive != Action::Keep
                        && !(rule.inactive == Action::RemoveAccess
                            && license == "member"
                            && matches!(
                                policy.plan.as_str(),
                                "plus" | "business" | "enterprise"
                            )) =>
                {
                    return Err(
                        "Notion only supports keep or guarded workspace access review for paid members",
                    );
                }
                "chatgpt-enterprise"
                    if rule.inactive != Action::Keep
                        && !(rule.inactive == Action::RemoveAccess
                            && license == "chatgpt"
                            && matches!(policy.plan.as_str(), "enterprise" | "edu")) =>
                {
                    return Err(
                        "ChatGPT seats only support keep or explicit workspace access-loss review on Enterprise or Edu",
                    );
                }
                "claude"
                    if !matches!(rule.inactive, Action::Keep | Action::RemoveAccess)
                        && !(policy.plan == "team"
                            && rule.inactive == Action::Downgrade
                            && license == "premium"
                            && rule.target.as_deref() == Some("standard")) =>
                {
                    return Err(
                        "Claude supports keep, access-loss review or Team premium to standard downgrade",
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Evaluate a raw or enriched inventory with application rules and optional scoped grants.
    pub fn evaluate(
        &self,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        grants: Option<&Grants>,
    ) -> Result<Vec<Finding>> {
        evidence::evaluate_for(inventory, policy, date, Some(*self), grants)
    }

    /// Produce a private collector CSV with blank dates and one row per trusted assignment.
    pub fn template(
        &self,
        policy: &Policy,
        roster: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, None, date, period)
    }

    /// Join a complete, versioned activity file to the original roster. A blank date
    /// means unknown; a missing assignment rejects the entire join.
    pub fn import(
        &self,
        policy: &Policy,
        roster: &[u8],
        report: &[u8],
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.combine(policy, roster, Some(report), date, period)
    }

    fn combine(
        &self,
        policy: &Policy,
        roster: &[u8],
        report: Option<&[u8]>,
        date: Date,
        period: u32,
    ) -> Result<Vec<u8>> {
        self.validate_policy(policy)?;
        if period < policy.required_days() {
            return Err("collector coverage must span the activity policy window");
        }
        let rows = evidence::evaluate(roster, policy, date)?;
        let mut input = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(roster);
        let headers = input.headers().map_err(|_| "invalid roster")?.clone();
        let account = headers.iter().position(|h| h == "account");
        let signals = signals(policy)?;
        if signals.iter().any(|s| headers.iter().any(|h| h == *s)) {
            return Err("use distinct collector signal names and omit them from the roster");
        }
        let date_text = date.to_string();
        let days = period.to_string();
        let scope = [
            FORMAT,
            self.application,
            self.workspace,
            self.account.unwrap_or_default(),
            &date_text,
            &days,
        ];
        let fields = StringRecord::from_iter(FIELDS.into_iter().chain(signals.iter().copied()));
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot write collector CSV";
        let mut activity = BTreeMap::new();
        if let Some(report) = report {
            let mut file = csv::Reader::from_reader(report);
            if file.headers().map_err(|_| "invalid collector file")? != &fields {
                return Err("expected the exact signals-v1 template headers");
            }
            for record in file.records() {
                let record = record.map_err(|_| "malformed collector row")?;
                if !record.iter().take(scope.len()).eq(scope) || activity.len() >= rows.len() {
                    return Err("collector scope, date, coverage or assignment count mismatch");
                }
                let key = (record[6].to_owned(), record[8].to_owned());
                if activity.insert(key, record).is_some() {
                    return Err("duplicate collector assignment");
                }
            }
            output
                .write_record(headers.iter().chain(MARKERS).chain(signals.iter().copied()))
                .map_err(|_| failed)?;
        } else {
            output.write_record(&fields).map_err(|_| failed)?;
        }
        identities(&rows)?;
        for (record, row) in input.records().zip(&rows) {
            let record = record.map_err(|_| "invalid roster")?;
            if account.and_then(|i| record.get(i)).unwrap_or_default()
                != self.account.unwrap_or_default()
            {
                return Err("inventory account does not match the collector scope");
            }
            let id = row.user_id.as_deref().ok_or("missing user_id")?;
            if report.is_some() {
                let facts = activity
                    .remove(&(id.to_owned(), row.license.clone()))
                    .ok_or("missing collector assignment")?;
                if UserEmail::parse(&facts[7]).as_ref().ok() != Some(&row.email) {
                    return Err("collector principal does not match the roster");
                }
                let dates = facts.iter().skip(FIELDS.len());
                if dates
                    .clone()
                    .any(|v| !v.is_empty() && evidence::date(v, date).is_none())
                {
                    return Err("use a valid nonfuture activity date or leave it blank for review");
                }
                output
                    .write_record(
                        record
                            .iter()
                            .chain([FORMAT, self.application, self.workspace, &date_text, &days])
                            .chain(dates),
                    )
                    .map_err(|_| failed)?;
            } else {
                output
                    .write_record(
                        scope
                            .into_iter()
                            .chain([id, row.email.as_str(), &row.license])
                            .chain(std::iter::repeat_n("", signals.len())),
                    )
                    .map_err(|_| failed)?;
            }
        }
        output.into_inner().map_err(|_| failed)
    }
}

pub(super) fn identities(rows: &[Finding]) -> Result<BTreeMap<&str, &UserEmail>> {
    let mut identities = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for row in rows {
        let id = row
            .user_id
            .as_deref()
            .ok_or("original inventory needs stable user_id values")?;
        if !valid_user_id(id)
            || identities
                .insert(id, &row.email)
                .is_some_and(|e| e != &row.email)
            || ids
                .insert(&row.email, id)
                .is_some_and(|previous| previous != id)
        {
            return Err("missing or ambiguous original user_id");
        }
    }
    Ok(identities)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn collector_preserves_bundled_dates_and_separate_add_on_decisions() {
        let scope = Scope {
            application: "custom",
            workspace: "training",
            account: None,
        };
        let policy: Policy = toml::from_str(
            "licenses.pro = { inactive='downgrade', target='basic', premium_activity='editor', bundled_activity=['mail','drive'] }\n\
             licenses.basic.inactive='keep'\n\
             licenses.extra = { inactive='remove_addon', requires='pro', bundled_activity=['mail'] }",
        ).unwrap();
        let day = date(2026, 12, 20);
        let roster = b"user_id,email,license,assigned_on,protected\n\
            u1,lee@example.com,extra,2025-01-01,false\n\
            u1,lee@example.com,pro,2025-01-01,false\n\
            u2,jo@example.com,pro,2025-01-01,false\n";
        let blank = String::from_utf8(scope.template(&policy, roster, day, 120).unwrap()).unwrap();
        let header = blank.lines().next().unwrap();
        assert!(header.ends_with("last_active,drive,editor,mail"));
        let report = format!(
            "{header}\n\
            signals-v1,custom,training,,2026-12-20,120,u2,jo@example.com,pro,2026-09-10,2026-12-19,2026-09-07,2026-09-01\n\
            signals-v1,custom,training,,2026-12-20,120,u1,lee@example.com,pro,2026-09-10,2026-09-01,2026-09-07,2026-09-01\n\
            signals-v1,custom,training,,2026-12-20,120,u1,lee@example.com,extra,2026-09-10,,,2026-09-01\n"
        );
        let joined = scope
            .import(&policy, roster, report.as_bytes(), day, 120)
            .unwrap();
        let rows = scope.evaluate(&joined[..], &policy, day, None).unwrap();
        assert_eq!(
            rows[0].outcome,
            evidence::Outcome::Propose(Action::RemoveAddon)
        );
        assert_eq!(rows[1].outcome, evidence::Outcome::Review);
        assert_eq!(rows[2].outcome, evidence::Outcome::Keep);
        assert_eq!(rows[2].last_active, Some(date(2026, 12, 19)));
    }

    #[test]
    fn collector_rechecks_policy_period_and_grant_scope_on_audit() {
        let scope = Scope {
            application: "custom",
            workspace: "west",
            account: Some("T1"),
        };
        let mut policy: Policy = toml::from_str("licenses.pro.inactive='unassign'").unwrap();
        let day = date(2026, 1, 1);
        let roster = b"account,user_id,email,license,assigned_on,protected,other_date\n\
            T1,u1,lee@example.com,pro,2025-01-01,false,2025-01-01\n\
            T1,u1,lee@example.com,extra,2025-01-01,false,2025-01-01\n";
        let file = scope.template(&policy, roster, day, 120).unwrap();
        let joined = scope.import(&policy, roster, &file, day, 120).unwrap();
        assert_eq!(
            scope
                .evaluate(&joined[..], &policy, day, None)
                .unwrap()
                .len(),
            2
        );
        let other = Scope {
            workspace: "east",
            ..scope
        };
        assert!(other.evaluate(&joined[..], &policy, day, None).is_err());
        let grants = Grants::read(
            &b"as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
            2026-01-01,custom,east,lee@example.com,pro,okta,group,dir,g1\n"[..],
            "custom",
            "east",
            day,
        )
        .unwrap();
        assert!(
            scope
                .evaluate(&joined[..], &policy, day, Some(&grants))
                .is_err()
        );
        let mixed = String::from_utf8(joined.clone())
            .unwrap()
            .replacen(",120,", ",110,", 1);
        assert!(
            scope
                .evaluate(mixed.as_bytes(), &policy, day, None)
                .is_err()
        );
        policy.days = 121;
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
        policy.days = 90;
        policy.signal_days.insert("last_active".into(), 121);
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
        assert!(scope.template(&policy, roster, day, 120).is_err());
        policy.signal_days.clear();
        policy.signals = vec!["other_date".into()];
        assert!(scope.evaluate(&joined[..], &policy, day, None).is_err());
    }

    #[test]
    fn collector_rejects_conflicting_ids_and_never_bypasses_product_action_limits() {
        let scope = Scope {
            application: "custom",
            workspace: "test",
            account: None,
        };
        let policy: Policy = toml::from_str("licenses.pro.inactive='deactivate'").unwrap();
        let day = date(2026, 1, 1);
        let roster = "user_id,email,license\nu1,lee@example.com,pro\n";
        for application in ["figma", "gitlab", "microsoft-365-copilot", "github-copilot"] {
            let restricted = Scope {
                application,
                ..scope
            };
            assert!(
                restricted
                    .template(&policy, roster.as_bytes(), day, 90)
                    .is_err()
            );
            assert!(
                restricted
                    .evaluate(roster.as_bytes(), &policy, day, None)
                    .is_err()
            );
        }
        for extra in [
            "u1,jo@example.com,pro",
            "u2,lee@example.com,extra",
            ",jo@example.com,pro",
        ] {
            assert!(
                scope
                    .template(&policy, format!("{roster}{extra}").as_bytes(), day, 90)
                    .is_err()
            );
        }
    }
}
