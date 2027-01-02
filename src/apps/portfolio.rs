//! Local subscription audits. Results are aggregate-only unless you request
//! private details such as [`Workspace::review`], [`Workspace::follow_ups`]
//! or [`Workspace::records_audit`]. Estimates are never approval or proof of payment.

mod applications;
mod collection;
pub mod decisions;
pub(crate) mod document;
mod follow_ups;
pub(crate) mod handoff;
mod history;
mod notices;
mod ownership;
pub(crate) mod pricing;
mod proposals;
mod quantities;
mod readiness;
mod register;
mod totals;
mod workspace;

#[cfg(feature = "cli")]
pub(crate) use applications::overview;
pub use applications::{ApplicationOverview, ApplicationSummary};
pub use collection::{
    CollectionCalendar, CollectionDay, CollectionPlan, ProfileCalendar, ProfileSources,
};
pub use follow_ups::{FollowUp, FollowUps, UnresolvedActivity};
pub(crate) use history::ScheduleGuard;
pub use history::{
    ApplicationChange, ApplicationHistory, ApplicationTrend, CostChange, History, PrepaidChange,
    ScopeChange, Trend,
};
pub use notices::{DecisionForecast, Notice, NoticeBand, Notices, RenewalOutlook};
pub use ownership::{AssignmentComparison, PortfolioOwnership};
pub use pricing::{
    ContractComparison, InvoiceAmounts, InvoiceForecast, PeakComparison, PricingDecisions,
    PricingReview,
};
pub use proposals::{Proposal, Review};
pub(crate) use quantities::QuantityMember;
pub use quantities::{
    BlockedMix, BlockedQuantity, FeasibleQuantities, InvoiceMix, MixEstimate, QuantityComparison,
    QuantityEstimate, QuantityMix, QuantitySource,
};
use readiness::EvaluationError;
pub(crate) use readiness::ScheduleChecks;
pub use readiness::{CheckBlocker, InputStatus, MappedPin, Schedule, SchedulePins, ScheduledCheck};
pub use register::{ContractRegister, FigmaRate, Pricing, SharedTerms, SubscriptionTerms};
#[cfg(feature = "cli")]
pub(crate) use workspace::{Agreements, Bindings, ROOT, billing_scope};
pub use workspace::{ScheduledAudit, Workspace};

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use super::contracts::agreement::Contribution;
use super::{
    Dependent,
    collector::Scope,
    contracts::{
        Agreement, AgreementMember, Contract, PricingInputs, Projection, RenewalSplit, Stock,
        agreement::SubscriptionIndex,
    },
    evidence::{self, Finding, Outcome, Policy},
    grants::Grants,
    verification::Baseline,
};
use crate::report::{self, Impact, Report};
pub use totals::{Combined, Costs, Growth, Prepaid, Totals};
pub(crate) use totals::{report_versions, totals};

/// Maximum number of explicitly selected records across one portfolio.
pub const PORTFOLIO_LIMIT: usize = 500;

/// One mapped subscription. Supply the complete inventory, even for a selection.
#[derive(Clone, Copy)]
pub struct Mapped<'a> {
    /// Application, local workspace and independent vendor account binding.
    pub scope: Scope<'a>,
    /// UTC date of the inventory.
    pub as_of: Date,
    /// Raw or enriched CSV bytes, not saved decisions.
    pub inventory: &'a [u8],
    /// Activity rules, edition, owner and selection limit.
    pub policy: &'a Policy,
    /// Independent authority and impact evidence when applicable.
    pub grants: Option<&'a Grants>,
    /// Every linked add-on must be included in the same audit.
    pub required_by: &'a [Dependent],
    /// `None` projects every proposal. `Some(&[])` retains all assignments.
    /// Other selections must be distinct proposed record numbers (header = 1).
    pub selected: Option<&'a [usize]>,
    /// Actual commercial terms, if independently known.
    pub contract: Option<&'a Contract>,
    /// Preceding month's usage CSV, required exactly for metered contracts.
    pub usage: Option<&'a [u8]>,
    /// Shared invoice terms. An incomplete agreement is never priced separately.
    pub agreement: Option<&'a Agreement>,
}

impl<'a> Mapped<'a> {
    pub(crate) fn summary(&self, rows: &[Finding]) -> Summary {
        summarize(
            self.scope,
            self.as_of,
            self.policy,
            rows,
            self.contract,
            self.usage,
            self.agreement,
        )
    }

    /// Start an unpriced audit without linked subscriptions or grant evidence.
    pub fn new(scope: Scope<'a>, as_of: Date, inventory: &'a [u8], policy: &'a Policy) -> Self {
        Self {
            scope,
            as_of,
            inventory,
            policy,
            grants: None,
            required_by: &[],
            selected: None,
            contract: None,
            usage: None,
            agreement: None,
        }
    }

    /// Include a shared forecast member without treating its component as a standalone bill.
    pub fn shared(member: AgreementMember<'a>, terms: &'a Agreement) -> Self {
        Self {
            scope: member.scope,
            as_of: member.as_of,
            inventory: member.inventory,
            policy: member.policy,
            grants: member.grants,
            required_by: member.required_by,
            selected: member.selected,
            contract: Some(member.contract),
            usage: None,
            agreement: Some(terms),
        }
    }
}

/// A Figma People inventory. The policy supplies the native seat and billing rules.
#[derive(Clone, Copy)]
pub struct Figma<'a> {
    /// Lowercase subscription key.
    pub workspace: &'a str,
    /// Known tenant ID, if not already configured by a provider.
    pub account: Option<&'a str>,
    /// UTC date of the People export.
    pub as_of: Date,
    /// Original People CSV bytes.
    pub inventory: &'a [u8],
    /// Validated Figma settings, optionally with independent directory evidence.
    pub config: &'a crate::Config,
    /// Select proposals by original record number, or `None` for all proposals.
    pub selected: Option<&'a [usize]>,
}

/// Aggregate results without user identities, activity dates or department labels.
#[derive(Debug, Serialize)]
pub struct Portfolio {
    /// Mapped summaries followed by Figma summaries, each in input order.
    pub subscriptions: Vec<Summary>,
    /// Priced subscriptions by currency and explicit unpriced coverage.
    pub totals: Totals,
}

/// Evaluate complete inventories without reading profiles, credentials or live services.
/// Include all known assignment authorities and dependencies before selecting records.
/// The caller must verify completeness, export dates and account identity. No missing
/// subscription or authority can be discovered from data that never mentions it.
/// To include distinct Google Workspace editions or Microsoft 365 E3 and E5
/// under one account, supply separate native imports from the same UTC day
/// with disjoint directory IDs and emails, including protected assignments.
///
/// Explicit selections count toward [`PORTFOLIO_LIMIT`] and each policy's own
/// limit. `None` still models all proposals for that subscription regardless of
/// selections elsewhere. Use `Some(&[])` for each subscription to hold unchanged.
/// Invalid inputs, conflicting scopes and unsafe selections fail the entire audit.
/// Pricing gaps such as insufficient prepaid stock leave decisions intact. Inspect
/// [`Totals::without_estimate`] and [`Summary::limitation`] before using totals.
pub fn audit(mapped: &[Mapped<'_>], people: &[Figma<'_>]) -> Result<Portfolio, &'static str> {
    evaluate(mapped, people, None, None).map_err(|e| e.message)
}

type BySubscription<T> = BTreeMap<(String, String), Vec<T>>;
type Baselines = BTreeMap<(String, String), Baseline>;

enum Details<'a> {
    Pricing(&'a mut pricing::Offer),
    Proposals(&'a mut BySubscription<Proposal>),
    FollowUps(&'a mut BySubscription<FollowUp>),
    Records(Scope<'a>, &'a mut Vec<serde_json::Value>),
    Quantities(&'a mut BTreeMap<(String, String), Option<PricingInputs>>),
    Baselines(&'a mut Baselines),
    Archive(&'a mut decisions::ArchiveBuilder),
}

fn evaluate(
    mapped: &[Mapped<'_>],
    people: &[Figma<'_>],
    mut details: Option<Details<'_>>,
    mut checks: Option<&mut ScheduleChecks>,
) -> Result<Portfolio, EvaluationError> {
    if mapped.is_empty() && people.is_empty() {
        return Err("expected at least one subscription".into());
    }
    let mut remaining = PORTFOLIO_LIMIT;
    for records in mapped
        .iter()
        .filter_map(|m| m.selected)
        .chain(people.iter().filter_map(|f| f.selected))
    {
        remaining = remaining
            .checked_sub(records.len())
            .ok_or("selection exceeds the portfolio limit")?;
    }
    let mut subscriptions = evaluate_mapped(mapped, |m, rows| {
        if let Some(check) = &mut checks {
            check.observe(m.scope, &m.policy.plan, rows, m.grants);
        }
        let summary = m.summary(rows);
        if let Some(details) = &mut details {
            let scope = (m.scope.application.to_owned(), m.scope.workspace.to_owned());
            match details {
                Details::Pricing(offer) => offer.mapped(m, rows),
                Details::Proposals(book) => {
                    book.insert(scope, rows.iter().filter_map(Proposal::mapped).collect());
                }
                Details::FollowUps(book) => {
                    book.insert(scope, rows.iter().filter_map(FollowUp::mapped).collect());
                }
                Details::Records(target, records) => {
                    if target.application == m.scope.application
                        && target.workspace == m.scope.workspace
                    {
                        records.extend(rows.iter().map(|row| handoff::audit_record(row, false)));
                    }
                }
                Details::Quantities(targets) => {
                    if let Some(inputs) = targets.get_mut(&scope) {
                        *inputs = Some(
                            summary.quantity_inputs(
                                m.contract
                                    .ok_or("expected a mapped profile with a contract")?,
                                rows,
                                m.as_of,
                                m.usage,
                            )?,
                        );
                    }
                }
                Details::Baselines(book) => {
                    if m.selected.is_some_and(|records| !records.is_empty()) {
                        book.insert(scope, Baseline::capture(rows, m.scope)?);
                    }
                }
                Details::Archive(archive) => {
                    if m.selected.is_some_and(|records| !records.is_empty()) {
                        archive.capture(scope, m, rows, &summary)?;
                    }
                }
            }
        }
        Ok(summary)
    })?;
    let mut index = SubscriptionIndex::default();
    for f in people {
        let mut scope = Scope {
            application: "figma",
            workspace: f.workspace,
            account: f.account,
        };
        let at = move |message| EvaluationError::at(scope, message);
        scope.account = figma_tenant(f.config, f.account).map_err(at)?;
        scope.validate()?;
        index.include(scope, None).map_err(at)?;
        index
            .inventory(scope.application, Sha256::digest(f.inventory).into())
            .map_err(at)?;
        let roster =
            crate::read_people(f.inventory).map_err(|_| at("invalid Figma People export"))?;
        if roster.rows().is_empty() {
            return Err(at("no accepted Figma People records"));
        }
        f.config
            .check_profile_directory(&roster, f.as_of)
            .map_err(at)?;
        if let Some(check) = &mut checks {
            check.observe_figma(f.workspace, scope.account, f.as_of, f.config, &roster);
        }
        let summary = match f.selected {
            Some(records) => report::Summary::for_selection(&roster, f.config, f.as_of, records)?,
            None => {
                let report = Report::audit(&roster, f.config, f.as_of, false);
                if let Some(details) = &mut details {
                    let scope = ("figma".to_owned(), f.workspace.to_owned());
                    let rows = report.records.iter();
                    match details {
                        Details::Proposals(book) => {
                            book.insert(
                                scope,
                                rows.filter_map(|(n, r)| Proposal::figma(*n, r)).collect(),
                            );
                        }
                        Details::FollowUps(book) => {
                            book.insert(
                                scope,
                                rows.filter_map(|(n, r)| FollowUp::figma(*n, r)).collect(),
                            );
                        }
                        Details::Records(..) | Details::Quantities(..) | Details::Pricing(_) => {}
                        Details::Baselines(_) | Details::Archive(_) => {
                            return Err(at("Figma requires separate approvals"));
                        }
                    }
                }
                report.summary
            }
        };
        subscriptions
            .push(figma(f.workspace, &summary).map_err(|_| "Figma costs exceed supported amount")?);
        if let Some(Details::Pricing(offer)) = &mut details {
            offer.people(f.workspace, summary)?;
        }
    }
    let (version, _) = report_versions(subscriptions.iter());
    let totals = totals(subscriptions.iter(), version).map_err(EvaluationError::totals)?;
    Ok(Portfolio {
        subscriptions,
        totals,
    })
}

// Retain one inventory's private findings at a time. Strict shared forecasts
// return pricing errors; an audit keeps the decisions and reports the limitation.
pub(super) fn evaluate_mapped<T>(
    mapped: &[Mapped<'_>],
    mut aggregate: impl FnMut(&Mapped<'_>, &[Finding]) -> Result<T, &'static str>,
) -> Result<Vec<T>, EvaluationError> {
    Grants::check_coverage(mapped.iter().map(|m| (m.scope, m.grants)))?;
    let mut index = SubscriptionIndex::default();
    let mut inputs = BTreeMap::new();
    for m in mapped {
        let app = m.scope.validate()?;
        index.include_profile(m.scope, Some(m.policy), m.contract)?;
        index
            .inventory(app.id, Sha256::digest(m.inventory).into())
            .map_err(|e| EvaluationError::at(m.scope, e))?;
        if let Some(contract) = m.contract {
            app.validate_pricing(&m.policy.plan, contract)?;
        }
        if m.usage.is_some() != m.contract.is_some_and(|c| !c.meters.is_empty()) {
            return Err("configure both a usage CSV and contract meters, or neither".into());
        }
        if let Some(terms) = m.agreement {
            let member = format!("{}/{}", app.id, m.scope.workspace);
            if !terms.members.contains(&member) {
                return Err("subscription is not part of the shared agreement".into());
            }
            let contract = m
                .contract
                .ok_or("a shared agreement requires component pricing")?;
            if contract.currency != terms.currency {
                return Err("agreement currency does not match the subscription".into());
            }
            Agreement::check_pricing(contract)?;
            terms.check_member(&member, contract)?;
        }
        inputs.insert((app.id, m.scope.workspace), m);
    }
    let mut subscriptions = Vec::with_capacity(mapped.len());
    for m in mapped {
        let mut rows = index
            .evaluate(m.scope, m.inventory, m.policy, m.as_of, m.grants)
            .map_err(|e| EvaluationError::at(m.scope, e))?
            .rows;
        for link in m.required_by {
            link.validate_base(m.scope, m.policy)?;
            let addon = inputs
                .get(&(link.application.as_str(), link.workspace.as_str()))
                .ok_or("linked add-on is missing from the portfolio")?;
            link.validate_addon(
                m.scope,
                addon.scope,
                addon.policy,
                !addon.required_by.is_empty(),
            )?;
            if m.as_of != addon.as_of {
                return Err("linked subscriptions require matching UTC inventory dates".into());
            }
            let assignments =
                addon
                    .scope
                    .evaluate(addon.inventory, addon.policy, addon.as_of, None)?;
            evidence::protect_base(&mut rows, link, &assignments)?;
        }
        if let Some(records) = m.selected {
            evidence::retain_proposals(&mut rows, records, m.policy.max_changes)?;
        }
        subscriptions.push(aggregate(m, &rows)?);
    }
    Ok(subscriptions)
}

/// One subscription in an aggregate audit or selected scenario.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    /// Catalog key.
    pub application: String,
    /// Local subscription key.
    pub workspace: String,
    /// UTC inventory date.
    pub as_of: String,
    /// Assignment decisions, not distinct individuals.
    pub audited: usize,
    /// Proposed movements included in this scenario.
    pub changes: usize,
    /// Assignments needing human review.
    pub reviews: usize,
    /// Retained assignments, including unselected proposals.
    pub keeps: usize,
    /// Accepted Figma rows excluded from decisions but still using seats.
    pub excluded: usize,
    /// Rejected Figma rows, which prevent pricing.
    pub quarantined: usize,
    /// Declared coverage is too short or Figma activity headers are incomplete.
    pub activity_gaps: bool,
    /// Standalone estimate, never a component of a shared invoice.
    pub billing: Option<Projection>,
    /// Inputs to the combined estimate in [`Totals::agreements`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreement: Option<Contribution>,
    /// Reason pricing was withheld, if applicable.
    pub limitation: Option<String>,
    /// Overlapping usage classifications for mapped applications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opportunities: Option<Opportunities>,
}

impl Summary {
    /// Whether this audit needs review, independent of renewal or agreement checks.
    pub fn needs_attention(&self) -> bool {
        self.changes != 0
            || self.reviews != 0
            || self.quarantined != 0
            || self.limitation.is_some()
            || self.activity_gaps
    }
}

/// Usage and pricing indicators. Do not add these counts together.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opportunities {
    /// Non-retained assignments without recent qualifying activity.
    pub inactive: usize,
    /// Non-retained assignments with recent general use but stale premium use.
    pub underutilized: usize,
    /// Proposed downgrades with a priced cheaper destination, when known.
    pub overlicensed: Option<usize>,
}

pub(crate) fn summarize(
    scope: Scope<'_>,
    date: Date,
    policy: &Policy,
    rows: &[Finding],
    contract: Option<&Contract>,
    usage: Option<&[u8]>,
    agreement: Option<&Agreement>,
) -> Summary {
    let changes = rows
        .iter()
        .filter(|r| matches!(r.outcome, Outcome::Propose(_)))
        .count();
    let reviews = rows.iter().filter(|r| r.outcome == Outcome::Review).count();
    let (mut billing, limitation) = match contract
        .map(|c| match usage {
            Some(input) => {
                c.project_with_usage(rows, scope.application, scope.workspace, date, input)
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
    let agreement = agreement.map(|terms| {
        let scope = format!("{}/{}", scope.application, scope.workspace);
        Contribution {
            terms: terms.clone(),
            before_agreement: billing.take(),
            minimums: contract.map_or_else(BTreeMap::new, |c| terms.minimums(&scope, c)),
        }
    });
    Summary {
        application: scope.application.into(),
        workspace: scope.workspace.into(),
        as_of: date.to_string(),
        audited: rows.len(),
        changes,
        reviews,
        keeps: rows.len() - changes - reviews,
        excluded: 0,
        quarantined: 0,
        activity_gaps: policy
            .coverage_days
            .is_some_and(|n| n < policy.required_days()),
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

pub(crate) fn figma(
    workspace: &str,
    s: &report::Summary,
) -> Result<Summary, std::num::TryFromIntError> {
    let billing = if let Some(b) = &s.billing {
        let (next, renewal, unused) = match b.impact {
            Impact::Prepaid {
                additional_monthly_cost_cents,
                annual_renewal_savings_cents,
                unused_annual_cost_cents,
                ..
            } => (
                -additional_monthly_cost_cents,
                annual_renewal_savings_cents,
                unused_annual_cost_cents,
            ),
            Impact::PerAssignment {
                next_month_savings_cents,
            } => (next_month_savings_cents, next_month_savings_cents * 12, 0),
        };
        let mut inventory = BTreeMap::new();
        for tier in &s.seats {
            let c = tier.capacity.as_ref();
            inventory.insert(
                tier.seat.as_str().to_string(),
                Stock {
                    assigned: tier.assigned,
                    projected: tier.projected,
                    purchased: c.map(|c| u32::try_from(c.purchased)).transpose()?,
                    unused_now: c.map(|c| c.unused_now),
                    reusable_after: c.map(|c| c.reusable_after),
                    additional_needed: c.map_or(0, |c| c.additional_needed),
                },
            );
        }
        Some(Projection {
            currency: b.currency.clone(),
            current_monthly_cents: b.current_monthly_cents.try_into()?,
            usage: None,
            next_month_savings_cents: next.try_into()?,
            renewal_annual_savings_cents: renewal.try_into()?,
            renewal_split: Some(RenewalSplit {
                without_changes_cents: unused.try_into()?,
                from_changes_cents: (renewal - unused).try_into()?,
            }),
            cost_avoidance_monthly_cents: None,
            prorated_top_up_cents: None,
            inventory,
        })
    } else {
        None
    };
    Ok(Summary {
        application: "figma".into(),
        workspace: workspace.into(),
        as_of: s.as_of.clone(),
        audited: s.audited,
        changes: s.changes,
        reviews: s.reviews,
        keeps: s.keeps,
        excluded: s.excluded,
        quarantined: s.quarantined,
        activity_gaps: s.activity_gaps,
        billing,
        agreement: None,
        limitation: s.limitation.clone(),
        opportunities: None,
    })
}

pub(crate) fn figma_tenant<'a>(
    config: &'a crate::Config,
    account: Option<&'a str>,
) -> Result<Option<&'a str>, &'static str> {
    let tenant = config
        .figma_direct()
        .map(|f| f.tenant_id())
        .or_else(|| config.okta().map(|o| o.figma_tenant_id()))
        .or_else(|| config.entra().map(|e| e.figma_tenant_id()))
        .or_else(|| {
            config
                .providers()
                .values()
                .next()
                .map(|v| v.figma_tenant_id())
        });
    if tenant.zip(account).is_some_and(|(a, b)| a != b) {
        return Err("Figma tenant does not match the configured provider");
    }
    Ok(tenant.or(account))
}
