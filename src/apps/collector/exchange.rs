//! Collector-side checks without the subscription owner's roster or profile.

use std::collections::BTreeMap;

use csv::StringRecord;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{BOUND_FORMAT, FIELDS, Result, Scope, check_activity, columns, read_activity, signals};
use crate::apps::evidence::{Action, Policy, Rule};
use crate::apps::{grants::valid_user_id, valid_key};
use crate::{UserEmail, formula_like, hex_digest};

/// The owner's private exports and independently confirmed digests. The blank
/// template contains identities but no protection, grant or assignment details.
pub struct Exchange<'a> {
    /// Exact `collector_spec` v1 JSON from [`Scope::collector_spec`].
    pub spec: &'a [u8],
    /// Lowercase SHA-256 provided separately by the owner.
    pub spec_sha256: &'a str,
    /// Original blank `signals-v2` CSV from [`Scope::bound_template`].
    pub template: &'a [u8],
    /// Lowercase SHA-256 of the original template, not the returned report.
    pub template_sha256: &'a str,
}

/// Aggregate file conformance, not a finding about any person's activity.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ExchangeSummary {
    kind: &'static str,
    version: u8,
    format: &'static str,
    /// Distinct user ID and license pairs in both files.
    pub assignments: usize,
    /// Applicable fields with a date or reporting interval end.
    pub dated_fields: usize,
    /// Applicable fields left blank, excluding other tiers' columns.
    pub unknown_fields: usize,
}

// Only read the inputs needed to reproduce the specification. Comparing the
// entire canonical export below also checks the version, derived fields,
// history, explicit nulls, duplicate keys and absence of unrelated data.
#[derive(Deserialize)]
struct Spec {
    application: String,
    workspace: String,
    account: Option<String>,
    plan: String,
    mapping: Mapping,
    ordinary_activity: Vec<String>,
    licenses: BTreeMap<String, Tier>,
    window_days: BTreeMap<String, u32>,
    coverage_days: Option<u32>,
}

#[derive(Deserialize)]
struct Mapping {
    email: String,
    license: String,
    assigned_on: String,
    protected: String,
}

#[derive(Deserialize)]
struct Tier {
    premium_activity: Option<String>,
    bundled_activity: Vec<String>,
}

impl Exchange<'_> {
    /// Validate a returned file against both exports and the agreed UTC date
    /// and period. The host verifies the actual date, coverage and origin.
    /// This cannot check roster-only restrictions, ownership or eligibility.
    /// The owner must still call [`Scope::import_bound`] with the original roster.
    pub fn check(&self, report: &[u8], as_of: Date, period: u32) -> Result<ExchangeSummary> {
        if self.spec.len() > 1024 * 1024 || self.template.len().max(report.len()) > 64 * 1024 * 1024
        {
            return Err("limit the collector specification to 1 MiB and each CSV to 64 MiB");
        }
        if hex_digest(Sha256::digest(self.spec)) != self.spec_sha256
            || hex_digest(Sha256::digest(self.template)) != self.template_sha256
        {
            return Err("confirm the original collector specification and template SHA-256 values");
        }
        let invalid = "expected an original collector_spec v1 export for signals-v2";
        let spec: Spec = serde_json::from_slice(self.spec).map_err(|_| invalid)?;
        let scope = Scope {
            application: &spec.application,
            workspace: &spec.workspace,
            account: spec.account.as_deref(),
        };
        scope.validate()?;
        // No decisions are exported. Use only the column and window checks,
        // never evaluate this mapping as the owner's actual policy.
        let policy = Policy {
            plan: spec.plan,
            email: spec.mapping.email,
            license: spec.mapping.license,
            assigned: spec.mapping.assigned_on,
            protected: spec.mapping.protected,
            signals: spec.ordinary_activity,
            licenses: spec
                .licenses
                .into_iter()
                .map(|(key, tier)| {
                    let mut rule = Rule::new(Action::Review);
                    rule.premium_activity = tier.premium_activity;
                    rule.bundled_activity = tier.bundled_activity;
                    (key, rule)
                })
                .collect(),
            signal_days: spec.window_days,
            coverage_days: spec.coverage_days,
            ..Policy::default()
        };
        policy.validate()?;
        if scope.application == "figma" || scope.specification(&policy)?.0 != self.spec {
            return Err(invalid);
        }
        if period < policy.required_days() {
            return Err("collector coverage must span the activity policy window");
        }
        let signals = signals(&policy)?;
        let fields = StringRecord::from(columns(&signals, true));
        let day = as_of.to_string();
        let days = period.to_string();
        let prefix = [
            BOUND_FORMAT,
            scope.application,
            scope.workspace,
            scope.account.unwrap_or_default(),
            &day,
            &days,
        ];
        if fields.iter().chain(prefix).any(formula_like) {
            return Err("expected an editable collector template");
        }
        let pin = Some(self.spec_sha256);
        let blank = read_activity(self.template, &fields, prefix, pin, usize::MAX)?;
        if blank.is_empty() {
            return Err("empty collector template");
        }
        let mut received = read_activity(report, &fields, prefix, pin, blank.len())?;
        let mut users = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let interval = scope.activity_interval(&policy);
        let mut dated_fields = 0;
        let mut applicable = 0;
        for (key, row) in &blank {
            let (id, license) = key;
            let email = &row[7];
            if !valid_user_id(id)
                || !valid_key(license)
                || formula_like(id)
                || formula_like(email)
                || email.chars().any(char::is_control)
                || !UserEmail::parse(email).is_ok_and(|e| e.as_str() == email)
                || users.insert(id, email).is_some_and(|prior| prior != email)
                || ids.insert(email, id).is_some_and(|prior| prior != id)
                || row.iter().skip(FIELDS.len() + 1).any(|s| !s.is_empty())
            {
                return Err("expected a blank collector template with unambiguous identities");
            }
            let facts = received.remove(key).ok_or("missing collector assignment")?;
            if !UserEmail::parse(&facts[7]).is_ok_and(|e| e.as_str() == email) {
                return Err("collector principal does not match the template");
            }
            dated_fields += check_activity(&facts, &policy, &signals, true, as_of, interval)?;
            applicable += policy.signals.len()
                + policy
                    .licenses
                    .get(license)
                    .map_or(0, |rule| rule.extra_signals().count());
        }
        Ok(ExchangeSummary {
            kind: "collector_check",
            version: 1,
            format: BOUND_FORMAT,
            assignments: blank.len(),
            dated_fields,
            unknown_fields: applicable - dated_fields,
        })
    }
}
