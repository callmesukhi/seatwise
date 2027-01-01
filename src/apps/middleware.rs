//! Offline comparison of workflow simulations and independently observed grants.
//! Neither comparison approves or executes a change.

mod observations;
mod route;

pub use observations::GrantSummary;
pub(crate) use route::Route;
pub use route::{SubmissionEvidence, SubmissionInputs};

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::collector::Scope;
use super::evidence::{Action, Finding, Outcome, Owner, Policy};
use super::grants::{Grants, valid_user_id};
use super::portfolio::handoff::instructions;
use super::valid_key;
use super::verification::Status;
use crate::hex_digest;

pub(crate) const REVIEW: &str = "middleware_review_only";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    record: usize,
    user_id: String,
    grant_id: String,
    license: String,
    action: Action,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    target: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Review {
    kind: String,
    version: u8,
    review_id: String,
    profile: String,
    application: String,
    workspace: String,
    account: String,
    as_of: String,
    authority_id: String,
    items: Vec<Item>,
    instructions: String,
}

impl Review {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let review: Self = parse(bytes, "items", "invalid middleware review")?;
        review.validate()?;
        Ok(review)
    }

    fn validate(&self) -> Result<(), &'static str> {
        let scope = Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: Some(&self.account),
        };
        if self.kind != REVIEW
            || self.version != 1
            || scope.validate()?.id == "figma"
            || !valid_key(&self.profile)
            || self.review_id.len() != 64
            || !self.review_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !valid_user_id(&self.authority_id)
            || !(1..=500).contains(&self.items.len())
        {
            return Err("expected a single bound middleware review with opaque authority ID");
        }
        let mut records = BTreeSet::new();
        let mut assignments = BTreeSet::new();
        for item in &self.items {
            if !matches!(
                item.action,
                Action::Downgrade | Action::Unassign | Action::RemoveAddon
            ) || !valid_user_id(&item.user_id)
                || !valid_user_id(&item.grant_id)
                || !valid_key(&item.license)
                || (item.action == Action::Downgrade) != item.target.is_some()
                || item
                    .target
                    .as_ref()
                    .is_some_and(|t| !valid_key(t) || *t == item.license)
                || item.record < 2
                || !records.insert(item.record)
                || !assignments.insert((&item.user_id, &item.license))
            {
                return Err(
                    "expected distinct middleware proposals without access loss and with opaque user and grant IDs",
                );
            }
        }
        Ok(())
    }

    pub(crate) fn selected(
        profile: &str,
        review_id: &str,
        scope: Scope<'_>,
        policy: &Policy,
        grants: Option<&Grants>,
        rows: &[Finding],
    ) -> Result<serde_json::Value, &'static str> {
        let grants = grants.ok_or("middleware review requires bound-flat grants")?;
        if policy.coverage_days.is_none() {
            return Err("confirm activity coverage before preparing a middleware review");
        }
        let account = scope
            .account
            .ok_or("middleware review requires an application account")?;
        if !grants.matches_scope(scope) {
            return Err("middleware grants do not match the subscription");
        }
        let mut authority = None;
        let mut items = Vec::new();
        for row in rows {
            let Outcome::Propose(action) = row.outcome else {
                continue;
            };
            let subject = grants
                .middleware_subject(row)
                .ok_or("select only middleware assignments confirmed by bound-flat grants")?;
            if authority
                .replace(&subject.authority_id)
                .is_some_and(|prior| prior != &subject.authority_id)
            {
                return Err("prepare a separate review for each middleware authority");
            }
            items.push(Item {
                record: row.record,
                user_id: subject.user_id.clone(),
                grant_id: subject.grant_id.clone(),
                license: row.license.clone(),
                action,
                target: row.target.clone(),
            });
        }
        let review = Self {
            kind: REVIEW.into(),
            version: 1,
            review_id: review_id.into(),
            profile: profile.into(),
            application: scope.application.into(),
            workspace: scope.workspace.into(),
            account: account.into(),
            as_of: grants.date.to_string(),
            authority_id: authority.ok_or("no selected middleware proposals")?.clone(),
            items,
            instructions: instructions(Owner::Middleware)?.into(),
        };
        review.validate()?;
        let mut value =
            serde_json::to_value(review).map_err(|_| "cannot encode middleware review")?;
        value.sort_all_objects();
        Ok(value)
    }
}

/// Exact private request and independently reviewed simulation for one authority.
/// The pin is for the simulation bytes, not a comparison receipt or the request.
pub struct Simulation<'a> {
    /// Original `middleware_review_only` v1 JSON.
    pub worklist: &'a [u8],
    /// Complete `middleware_dry_run` v1 JSON for today UTC.
    pub dry_run: &'a [u8],
    /// Independently retained SHA-256 of the exact dry run.
    pub dry_run_sha256: &'a str,
}

impl Simulation<'_> {
    pub(crate) fn check(&self, today: Date) -> Result<String, &'static str> {
        if self.worklist.len() > super::portfolio::decisions::MAX_SIZE
            || self.dry_run.len() > 16 * 1024 * 1024
        {
            return Err("middleware request exceeds 64 MiB or simulation exceeds 16 MiB");
        }
        let digest = hex_digest(Sha256::digest(self.dry_run));
        if !digest.eq_ignore_ascii_case(self.dry_run_sha256) {
            return Err("middleware dry run differs from the expected SHA-256");
        }
        if !compare_dry_run(self.worklist, self.dry_run, today)?.exact_match() {
            return Err("resolve every missing, different or unexpected effect before capture");
        }
        Ok(digest)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DryRun {
    kind: String,
    version: u8,
    worklist_sha256: String,
    application: String,
    workspace: String,
    account: String,
    authority_id: String,
    as_of: String,
    complete: bool,
    effects: Vec<Effect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    user_id: String,
    grant_id: String,
    license: String,
    action: Action,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    target: Option<String>,
    access_active: bool,
    admin: bool,
}

/// Comparison with a complete simulation, not an observation of effective access.
#[derive(Serialize)]
pub struct Comparison {
    /// Outcomes keyed by original inventory record number.
    pub records: BTreeMap<usize, Status>,
    /// One-based positions in the effects array outside the selected assignments.
    pub unexpected: Vec<usize>,
}

impl Comparison {
    /// All selected changes agree and no other changes were reported.
    pub fn exact_match(&self) -> bool {
        self.unexpected.is_empty()
            && !self.records.is_empty()
            && self
                .records
                .values()
                .all(|status| *status == Status::Matches)
    }
}

fn parse<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    entries: &str,
    error: &'static str,
) -> Result<T, &'static str> {
    // Keep the typed pass for duplicate fields. Serde also accepts positional
    // structs and object-valued unit variants, which aren't part of v1.
    let document = serde_json::from_slice(bytes).map_err(|_| error)?;
    let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| error)?;
    if raw[entries].as_array().is_none_or(|items| {
        items.iter().any(|item| {
            !item.is_object() || item.get("action").is_some_and(|action| !action.is_string())
        })
    }) {
        return Err(error);
    }
    Ok(document)
}

/// Compare an independently produced `middleware_dry_run` v1 JSON with the exact
/// bytes of a trusted `middleware_review_only` v1 worklist. The caller must first
/// recheck the selection against fresh inventory, grants and policy and validate
/// the simulation date. A matching digest binds the files, not their provenance.
pub fn compare_dry_run(
    worklist: &[u8],
    simulation: &[u8],
    as_of: Date,
) -> Result<Comparison, &'static str> {
    let review = Review::parse(worklist)?;
    let report: DryRun = parse(simulation, "effects", "invalid middleware dry run")?;
    let date: Date = review
        .as_of
        .parse()
        .map_err(|_| "invalid middleware review date")?;
    if report.kind != "middleware_dry_run"
        || report.version != 1
        || !report.complete
        || review.as_of != date.to_string()
        || report.as_of != as_of.to_string()
        || as_of < date
        || report.worklist_sha256 != hex_digest(Sha256::digest(worklist))
        || report.application != review.application
        || report.workspace != review.workspace
        || report.account != review.account
        || report.authority_id != review.authority_id
    {
        return Err(
            "expected a complete dry run for this worklist, subscription, authority and date",
        );
    }
    let mut selected: BTreeMap<_, _> = review
        .items
        .iter()
        .map(|item| ((&item.user_id, &item.license), item))
        .collect();
    let mut seen = BTreeSet::new();
    let mut records = BTreeMap::new();
    let mut unexpected = Vec::new();
    for (index, effect) in report.effects.iter().enumerate() {
        let key = (&effect.user_id, &effect.license);
        if !valid_user_id(&effect.user_id)
            || !valid_user_id(&effect.grant_id)
            || !valid_key(&effect.license)
            || effect.target.as_deref().is_some_and(|t| !valid_key(t))
            || !seen.insert(key)
        {
            return Err("invalid or duplicate dry-run assignment");
        }
        let Some(item) = selected.remove(&key) else {
            unexpected.push(index + 1);
            continue;
        };
        let matches = effect.grant_id == item.grant_id
            && effect.action == item.action
            && effect.target == item.target
            && effect.access_active
            && !effect.admin;
        records.insert(
            item.record,
            if matches {
                Status::Matches
            } else {
                Status::Differs
            },
        );
    }
    for item in selected.values() {
        records.insert(item.record, Status::Incomplete);
    }
    Ok(Comparison {
        records,
        unexpected,
    })
}
