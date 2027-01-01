//! Collector-side checks without the subscription owner's roster or profile.

use std::collections::BTreeMap;

use csv::StringRecord;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{BOUND_FORMAT, FIELDS, Result, Scope, check_activity, columns, read_activity, signals};
use crate::apps::evidence::{Action, Policy, Rule, SignalKind};
use crate::apps::{ActivityHistory, grants::valid_user_id, valid_key};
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

/// A checked signals-v2 request. Contains private identities, not permissions
/// to collect data. Confirm the scope and the actual source independently.
pub struct Request<'a> {
    scope: Scope<'a>,
    policy: Policy,
    as_of: Date,
    blank: BTreeMap<(String, String), StringRecord>,
    summary: RequestSummary,
}

/// One applicable date to look up in independent evidence. This contains
/// private identifiers and deliberately does not implement Debug or Serialize.
pub struct Field<'a> {
    /// Stable application identity. Check it together with the email.
    pub user_id: &'a str,
    /// Normalized email in the original template.
    pub email: &'a str,
    /// Entitlement held by this user.
    pub license: &'a str,
    /// Activity column to fill.
    pub column: &'a str,
    /// Meaning of this column for this license.
    pub kind: SignalKind,
    /// Effective inactivity threshold, not a reporting retention guarantee.
    pub window_days: u32,
}

/// Applicable fields across all requested assignments, not observed usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RequestSummary {
    kind: &'static str,
    version: u8,
    format: &'static str,
    /// Distinct user ID and license pairs, including protected assignments.
    pub assignments: usize,
    /// General activity fields requested on every assignment.
    pub ordinary_fields: usize,
    /// Premium feature fields on applicable assignments only.
    pub premium_fields: usize,
    /// Bundled service fields on applicable assignments only.
    pub bundled_fields: usize,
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
struct Spec<'a> {
    application: &'a str,
    workspace: &'a str,
    #[serde(borrow)]
    account: Option<&'a str>,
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

const CSV_LIMIT: usize = 64 * 1024 * 1024;
const LIMIT_ERROR: &str = "limit the collector specification to 1 MiB and each CSV to 64 MiB";

impl<'a> Exchange<'a> {
    /// Check both owner exports, the agreed UTC date and period, and every
    /// blank assignment before looking up any activity.
    pub fn request(&self, as_of: Date, period: u32) -> Result<Request<'a>> {
        if self.spec.len() > 1024 * 1024 || self.template.len() > CSV_LIMIT {
            return Err(LIMIT_ERROR);
        }
        if hex_digest(Sha256::digest(self.spec)) != self.spec_sha256
            || hex_digest(Sha256::digest(self.template)) != self.template_sha256
        {
            return Err("confirm the original collector specification and template SHA-256 values");
        }
        let invalid = "expected an original collector_spec v1 export for signals-v2";
        let spec: Spec = serde_json::from_slice(self.spec).map_err(|_| invalid)?;
        let scope = Scope {
            application: spec.application,
            workspace: spec.workspace,
            account: spec.account,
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
        let prefix = scope.prefix(true, &day, &days);
        if fields.iter().chain(prefix).any(formula_like) {
            return Err("expected an editable collector template");
        }
        let pin = Some(self.spec_sha256);
        let blank = read_activity(self.template, &fields, prefix, pin, usize::MAX)?;
        if blank.is_empty() {
            return Err("empty collector template");
        }
        let mut users = BTreeMap::new();
        let mut ids = BTreeMap::new();
        let mut summary = RequestSummary {
            kind: "collector_request",
            version: 1,
            format: BOUND_FORMAT,
            assignments: blank.len(),
            ordinary_fields: blank.len() * policy.signals.len(),
            premium_fields: 0,
            bundled_fields: 0,
        };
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
            if let Some(rule) = policy.licenses.get(license) {
                summary.premium_fields += usize::from(rule.premium_activity.is_some());
                summary.bundled_fields += rule.bundled_activity.len();
            }
        }
        Ok(Request {
            scope,
            policy,
            as_of,
            blank,
            summary,
        })
    }

    /// Validate a returned file against both exports and the agreed UTC date
    /// and period. The host verifies the actual date, coverage and origin.
    /// This cannot check roster-only restrictions, ownership or eligibility.
    /// The owner must still call [`Scope::import_bound`] with the original roster.
    pub fn check(&self, report: &[u8], as_of: Date, period: u32) -> Result<ExchangeSummary> {
        if report.len() > CSV_LIMIT {
            return Err(LIMIT_ERROR);
        }
        let request = self.request(as_of, period)?;
        let scope = request.scope;
        let policy = &request.policy;
        let signals = signals(policy)?;
        let fields = StringRecord::from(columns(&signals, true));
        let day = as_of.to_string();
        let days = period.to_string();
        let prefix = scope.prefix(true, &day, &days);
        let counts = request.summary;
        let mut received = read_activity(
            report,
            &fields,
            prefix,
            Some(self.spec_sha256),
            counts.assignments,
        )?;
        let interval = scope.activity_interval(policy);
        let mut dated_fields = 0;
        for (key, row) in &request.blank {
            let facts = received.remove(key).ok_or("missing collector assignment")?;
            if !UserEmail::parse(&facts[7]).is_ok_and(|e| e.as_str() == &row[7]) {
                return Err("collector principal does not match the template");
            }
            dated_fields += check_activity(&facts, policy, &signals, true, as_of, interval)?;
        }
        Ok(ExchangeSummary {
            kind: "collector_check",
            version: 1,
            format: BOUND_FORMAT,
            assignments: counts.assignments,
            dated_fields,
            unknown_fields: counts.ordinary_fields + counts.premium_fields + counts.bundled_fields
                - dated_fields,
        })
    }
}

impl Request<'_> {
    /// Aggregate request counts without identities, column names or scope.
    pub fn summary(&self) -> RequestSummary {
        self.summary
    }

    /// Private subscription identifiers to match against the authorized source.
    pub fn scope(&self) -> Scope<'_> {
        self.scope
    }

    /// Declared edition, not proof of access to vendor data.
    pub fn plan(&self) -> &str {
        &self.policy.plan
    }

    /// Whether a column represents a reporting interval rather than an event.
    pub fn history(&self) -> ActivityHistory {
        self.scope
            .interval_history(&self.policy)
            .unwrap_or(ActivityHistory::OperatorDefined)
    }

    /// Fill a private signals-v2 CSV using only requested fields. Return
    /// `Ok(None)` for unknown evidence, never an invented inactivity date.
    /// Abort with `Err` on an identity mismatch or collection failure. No
    /// partial CSV is returned. The owner must still check the complete roster.
    pub fn respond(
        &self,
        mut lookup: impl FnMut(Field<'_>) -> Result<Option<Date>>,
    ) -> Result<Vec<u8>> {
        let policy = &self.policy;
        let signals = signals(policy)?;
        let interval = self.scope.activity_interval(policy);
        let mut output = csv::Writer::from_writer(Vec::new());
        let failed = "cannot write collector response";
        output
            .write_record(columns(&signals, true))
            .map_err(|_| failed)?;
        for ((user_id, license), row) in &self.blank {
            let mut response = StringRecord::from_iter(row.iter().take(FIELDS.len() + 1));
            let rule = policy.licenses.get(license);
            for (index, &column) in signals.iter().enumerate() {
                let kind = if index < policy.signals.len() {
                    SignalKind::Ordinary
                } else if let Some(kind) = rule.and_then(|r| r.extra_kind(column)) {
                    kind
                } else {
                    response.push_field("");
                    continue;
                };
                let date = lookup(Field {
                    user_id,
                    email: &row[7],
                    license,
                    column,
                    kind,
                    window_days: policy.window_for(column),
                })?;
                match date {
                    Some(day) => response.push_field(&day.to_string()),
                    None => response.push_field(""),
                }
            }
            check_activity(&response, policy, &signals, true, self.as_of, interval)?;
            output.write_record(&response).map_err(|_| failed)?;
            if output.get_ref().len() > CSV_LIMIT {
                return Err(LIMIT_ERROR);
            }
        }
        let bytes = output.into_inner().map_err(|_| failed)?;
        if bytes.len() > CSV_LIMIT {
            return Err(LIMIT_ERROR);
        }
        Ok(bytes)
    }
}
