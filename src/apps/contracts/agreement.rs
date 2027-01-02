//! Shared invoice scope. A subscription can contribute to at most one agreement.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{Commitment, Contract, Projection, Renewal, RenewalSplit, valid_key};
use crate::apps::{
    Dependent, NativeReport,
    collector::Scope,
    evidence::{self, Policy},
    grants::Grants,
    portfolio::{Mapped, evaluate_mapped},
    reports::{self, microsoft_licenses},
    usage, workspace_sku,
};

/// One complete mapped inventory for a shared forecast. Inputs are borrowed,
/// not paths or previously calculated amounts.
#[derive(Clone, Copy)]
pub struct AgreementMember<'a> {
    /// Exact application, workspace and optional vendor account.
    pub scope: Scope<'a>,
    /// UTC date of this inventory, not the date the forecast is run.
    pub as_of: Date,
    /// Raw or enriched CSV, including retained and protected assignments.
    pub inventory: &'a [u8],
    /// Application rules and plan for the supplied inventory.
    pub policy: &'a Policy,
    /// Independently confirmed component prices, without shared charges.
    pub contract: &'a Contract,
    /// Independent authority and access-impact evidence when applicable.
    pub grants: Option<&'a Grants>,
    /// Declare all dependent add-ons. Each must be another member of this invoice.
    pub required_by: &'a [Dependent],
    /// `None` models all proposals. `Some(&[])` holds this member unchanged.
    /// Otherwise supply distinct proposed CSV record numbers including the header.
    pub selected: Option<&'a [usize]>,
}

// Native SKU imports can distinguish editions, not separate orders for one SKU.
// https://knowledge.workspace.google.com/admin/billing/how-licensing-works
// https://learn.microsoft.com/graph/api/resources/subscribedsku
#[derive(Default)]
struct Editions {
    skus: BTreeSet<&'static str>,
    mapped_only: bool,
    date: Option<Date>,
    ids: BTreeSet<String>,
    emails: BTreeSet<crate::UserEmail>,
}

impl Editions {
    fn format(application: &str) -> Result<NativeReport, &'static str> {
        match application {
            "microsoft-365" => Ok(NativeReport::MicrosoftLicenses),
            "google-workspace" => Ok(NativeReport::GoogleWorkspace),
            _ => Err("unexpected application for edition reconciliation"),
        }
    }

    fn need_imports(application: &str) -> &'static str {
        if application == "microsoft-365" {
            "multiple Microsoft 365 editions require microsoft-licenses imports"
        } else {
            "multiple Workspace editions require native Licensing and Directory imports"
        }
    }

    fn check_inventory(
        &mut self,
        application: &str,
        date: Date,
        inventory: &evidence::Evaluated,
    ) -> Result<(), &'static str> {
        // The CLI can read one inventory before registering the next profile.
        let format = Self::format(application)?;
        if inventory.native != Some(format) {
            if self.skus.len() > 1 {
                return Err(Self::need_imports(application));
            }
            self.mapped_only = true;
            return Ok(());
        };
        if self.date.replace(date).is_some_and(|prior| prior != date) {
            return Err("editions require the same UTC inventory date");
        }
        for row in &inventory.rows {
            let id = row.user_id.as_ref().ok_or("missing directory user ID")?;
            if !self.ids.insert(id.clone()) || !self.emails.insert(row.email.clone()) {
                return Err(if format == NativeReport::MicrosoftLicenses {
                    "overlapping Microsoft 365 editions; review Entra user IDs and principal names separately before consolidating"
                } else {
                    "overlapping Workspace editions; reconcile Directory IDs and primary emails"
                });
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct SubscriptionIndex {
    workspaces: BTreeSet<(String, String)>,
    accounts: BTreeSet<(String, String)>,
    inventories: BTreeSet<(String, [u8; 32])>,
    editions: BTreeMap<(String, String), Editions>,
}

#[cfg(feature = "cli")]
impl Scope<'_> {
    pub(crate) fn is_edition_account(self) -> bool {
        self.account.is_some() && Editions::format(self.application).is_ok()
    }

    pub(crate) fn shares_edition_account(self, other: Scope<'_>) -> bool {
        self.application == other.application
            && self.is_edition_account()
            && self
                .account
                .zip(other.account)
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

impl SubscriptionIndex {
    pub(crate) fn required_import(
        &self,
        scope: Scope<'_>,
    ) -> Result<Option<NativeReport>, &'static str> {
        let Some(account) = scope.account else {
            return Ok(None);
        };
        self.editions
            .get(&(scope.application.to_owned(), account.to_owned()))
            .filter(|editions| editions.skus.len() > 1)
            .map(|_| Editions::format(scope.application))
            .transpose()
    }

    pub(crate) fn include_profile(
        &mut self,
        scope: Scope<'_>,
        policy: Option<&Policy>,
        contract: Option<&Contract>,
    ) -> Result<(), &'static str> {
        let edition = policy.filter(|p| match scope.application {
            "microsoft-365" => {
                contract.is_none()
                    && reports::requirements(scope, p, NativeReport::MicrosoftLicenses).is_ok()
            }
            "google-workspace" => {
                reports::requirements(scope, p, NativeReport::GoogleWorkspace).is_ok()
                    && contract.is_none_or(|c| {
                        c.meters.is_empty()
                            && c.tiers.len() == 1
                            && c.tiers.get(&p.plan).is_some_and(|tier| {
                                !tier.unlimited && !tier.access_loss_releases_license
                            })
                    })
            }
            _ => false,
        });
        self.include(scope, edition.map(|p| p.plan.as_str()))
    }

    // Invoice and renewal scopes can distinguish separately confirmed SKUs
    // without reading people. Audits additionally require disjoint native imports.
    pub(crate) fn include(
        &mut self,
        scope: Scope<'_>,
        plan: Option<&str>,
    ) -> Result<(), &'static str> {
        const DUPLICATE: &str =
            "duplicate subscription or vendor account; check profiles for overlap";
        let key = |value| (scope.application.to_owned(), value);
        if !self.workspaces.insert(key(scope.workspace.to_owned())) {
            return Err(DUPLICATE);
        }
        let Some(account) = scope.account else {
            return Ok(());
        };
        let first = self.accounts.insert(key(account.to_ascii_lowercase()));
        let sku = match scope.application {
            "google-workspace" if usage::google_customer(account) => plan.and_then(workspace_sku),
            "microsoft-365" if crate::user::lowercase_uuid(account) => {
                plan.and_then(microsoft_licenses::sku).map(|(_, id)| id)
            }
            _ => None,
        };
        if let Some(sku) = sku {
            // A case variant is a collision, not proof of the same customer.
            let exact = key(account.to_owned());
            let editions = if first {
                self.editions.entry(exact).or_default()
            } else {
                self.editions.get_mut(&exact).ok_or(DUPLICATE)?
            };
            if editions.mapped_only {
                return Err(Editions::need_imports(scope.application));
            }
            if !editions.skus.insert(sku) {
                return Err(DUPLICATE);
            }
        } else if !first {
            return Err(DUPLICATE);
        }
        Ok(())
    }

    pub(crate) fn evaluate(
        &mut self,
        scope: Scope<'_>,
        inventory: impl std::io::Read,
        policy: &Policy,
        date: Date,
        grants: Option<&Grants>,
    ) -> Result<evidence::Evaluated, &'static str> {
        let evaluated = scope.evaluate_inventory(inventory, policy, date, grants)?;
        self.check_editions(scope, date, &evaluated)?;
        Ok(evaluated)
    }

    pub(in crate::apps) fn check_editions(
        &mut self,
        scope: Scope<'_>,
        date: Date,
        evaluated: &evidence::Evaluated,
    ) -> Result<(), &'static str> {
        if let Some(account) = scope.account {
            let key = (scope.application.to_owned(), account.to_owned());
            if let Some(editions) = self.editions.get_mut(&key) {
                editions.check_inventory(scope.application, date, evaluated)?;
            }
        }
        Ok(())
    }

    pub(crate) fn inventory(
        &mut self,
        application: &str,
        digest: [u8; 32],
    ) -> Result<(), &'static str> {
        if !self.inventories.insert((application.to_owned(), digest)) {
            return Err("duplicate inventory; audit overlapping profiles separately");
        }
        Ok(())
    }
}

/// One commercial invoice covering distinct, independently inventoried subscriptions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agreement {
    /// Local agreement key used as the workspace in `agreement` invoice rows.
    pub id: String,
    /// Shared three-letter uppercase billing currency.
    pub currency: String,
    /// Distinct `application/workspace` pairs, not local profile names.
    pub members: Vec<String>,
    /// Monthly charge added once after applying the minimum, in hundredths.
    #[serde(default)]
    pub fixed_monthly_cents: u32,
    /// Minimum combined monthly spend before fixed fees, in hundredths.
    #[serde(default)]
    pub minimum_monthly_cents: u32,
    /// One billable quantity across explicitly named tiers of different members.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitment: Option<Commitment>,
    /// A single renewal for all members, when known.
    pub renewal: Option<Renewal>,
}

/// One subscription's inputs to a shared estimate, not a standalone invoice.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contribution {
    /// The same agreement must be declared on every member.
    pub terms: Agreement,
    /// Component costs before the shared fee, minimum and quantity pool.
    pub before_agreement: Option<Projection>,
    /// Minimums for participating tiers, including explicit zero floors.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub minimums: BTreeMap<String, u32>,
}

/// Billable units across the selected tiers, not interchangeable inventory.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolQuantities {
    /// Current invoice, including prepaid stock.
    pub current: i128,
    /// Following month after selection, including any prepaid top-ups.
    pub next: i128,
    /// Renewal with current assignments retained.
    pub retained: i128,
    /// Renewal after the selection.
    pub renewal: i128,
}

pub(crate) enum Forecast {
    Priced(Estimate),
    Incomplete,
    AboveCap,
}

/// Shared forecast in hundredths of the agreement currency. Not a paid invoice.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Estimate {
    /// Recurring expense including the shared minimum and fixed fee.
    pub current_monthly_cents: i128,
    /// Full-month difference after proposals; negative means an increase.
    pub next_month_savings_cents: i128,
    /// Annualized opportunity at renewal, not realized savings.
    pub renewal_annual_savings_cents: i128,
    /// Contributions from existing capacity and proposed changes respectively.
    pub renewal_split: RenewalSplit<i128>,
    /// Quantities used to calculate the shared shortfall and cap, if configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<PoolQuantities>,
}

impl Agreement {
    /// Validate the terms themselves, not the presence of the named subscriptions.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !valid_key(&self.id)
            || self.currency.len() != 3
            || !self.currency.bytes().all(|b| b.is_ascii_uppercase())
            || self.members.len() < 2
            || self.members.iter().collect::<BTreeSet<_>>().len() != self.members.len()
            || self.members.iter().any(|member| {
                !member.split_once('/').is_some_and(|(app, workspace)| {
                    app != "figma" && crate::apps::find(app).is_some() && valid_key(workspace)
                })
            })
        {
            return Err(
                "expected an agreement key, currency and at least two distinct mapped application/workspace members",
            );
        }
        if let Some(pool) = &self.commitment {
            pool.validate_terms()?;
            let mut participating = BTreeSet::new();
            for key in &pool.tiers {
                let (member, tier) = key
                    .rsplit_once('/')
                    .ok_or("use application/workspace/tier for agreement quantities")?;
                if !valid_key(tier) || !self.members.iter().any(|m| m == member) {
                    return Err("agreement quantity tier must refer to an existing member");
                }
                participating.insert(member);
            }
            if participating.len() < 2 {
                return Err("agreement quantities must span at least two subscriptions");
            }
        }
        if let Some(renewal) = &self.renewal {
            renewal.deadline()?;
        }
        Ok(())
    }

    pub(crate) fn participating<'a>(&'a self, member: &'a str) -> impl Iterator<Item = &'a str> {
        self.commitment
            .iter()
            .flat_map(|pool| &pool.tiers)
            .filter_map(move |name| {
                let (scope, tier) = name.rsplit_once('/')?;
                (scope == member).then_some(tier)
            })
    }

    pub(crate) fn check_member(
        &self,
        member: &str,
        contract: &Contract,
    ) -> Result<(), &'static str> {
        let Some(pool) = &self.commitment else {
            return Ok(());
        };
        for key in self.participating(member) {
            let tier = contract
                .tiers
                .get(key)
                .ok_or("unknown agreement quantity tier")?;
            let net = u64::from(tier.lowest_rate()) * u64::from(10_000 - contract.discount_bps);
            if tier.unlimited
                || tier.included.is_some()
                || net == 0
                || contract
                    .commitment
                    .as_ref()
                    .is_some_and(|local| local.tiers.iter().any(|t| t == key))
            {
                return Err(
                    "use paid tiers without included seats or overlapping quantity commitments",
                );
            }
            if u64::from(pool.shortfall_monthly_cents) * 10_000 > net {
                return Err("agreement shortfall exceeds the lowest discounted marginal rate");
            }
        }
        Ok(())
    }

    pub(crate) fn minimums(&self, member: &str, contract: &Contract) -> BTreeMap<String, u32> {
        self.participating(member)
            .filter_map(|key| {
                contract
                    .tiers
                    .get(key)
                    .map(|tier| (key.to_owned(), tier.minimum))
            })
            .collect()
    }

    /// Evaluate and price a complete invoice at one UTC inventory date.
    /// The caller must verify completeness, account bindings, common identity
    /// namespaces for linked assignments and all dependencies. An external
    /// add-on cannot be omitted or represented by a partial inventory.
    /// A selection models costs only; it never exports or authorizes changes.
    pub fn forecast(&self, members: &[AgreementMember<'_>]) -> Result<Estimate, &'static str> {
        self.validate()?;
        if members.len() != self.members.len() {
            return Err("a shared forecast requires every agreement member exactly once");
        }
        let mapped: Vec<_> = members.iter().map(|&m| Mapped::shared(m, self)).collect();
        let components = evaluate_mapped(&mapped, |m, rows| {
            let contract = m.contract.ok_or("missing component pricing")?;
            let scope = format!("{}/{}", m.scope.application, m.scope.workspace);
            Ok((
                m.as_of,
                contract.project(rows)?,
                self.minimums(&scope, contract),
            ))
        })
        .map_err(|e| e.message)?;
        match self.project(
            components
                .iter()
                .map(|(date, bill, minimums)| (*date, Some(bill), minimums)),
        )? {
            Forecast::Priced(estimate) => Ok(estimate),
            Forecast::Incomplete => Err("a shared forecast requires matching UTC inventory dates"),
            Forecast::AboveCap => Err("billable quantities exceed the agreement allocation cap"),
        }
    }

    // Callers validate membership and uniqueness before combining components.
    pub(crate) fn project<'a, D: Copy + PartialEq>(
        &self,
        components: impl Iterator<Item = (D, Option<&'a Projection>, &'a BTreeMap<String, u32>)>,
    ) -> Result<Forecast, &'static str> {
        let mut date = None;
        let mut count = 0;
        let (mut current, mut next, mut retained, mut renewal) = (0, 0, 0, 0);
        let mut quantities = PoolQuantities::default();
        for (as_of, bill, minimums) in components {
            let Some(bill) = bill else {
                return Ok(Forecast::Incomplete);
            };
            if date.replace(as_of).is_some_and(|d| d != as_of) {
                return Ok(Forecast::Incomplete);
            }
            for (key, &minimum) in minimums {
                let stock = bill
                    .inventory
                    .get(key)
                    .ok_or("missing agreement quantity tier")?;
                let floor = stock.purchased.unwrap_or(minimum);
                if minimum > floor {
                    return Err("agreement tier minimum exceeds purchased quantity");
                }
                quantities.current += stock.assigned.max(floor as usize) as i128;
                quantities.next += stock.projected.max(floor as usize) as i128;
                quantities.retained += stock.assigned.max(minimum as usize) as i128;
                quantities.renewal += stock.projected.max(minimum as usize) as i128;
            }
            let split = bill.renewal_split.ok_or("missing renewal scenarios")?;
            let cost = i128::from(bill.current_monthly_cents);
            current += cost;
            next += cost - i128::from(bill.next_month_savings_cents);
            retained += cost - i128::from(split.without_changes_cents) / 12;
            renewal += cost - i128::from(bill.renewal_annual_savings_cents) / 12;
            count += 1;
        }
        if count != self.members.len() {
            return Ok(Forecast::Incomplete);
        }
        if let Some(pool) = &self.commitment {
            for (cost, units) in [
                (&mut current, quantities.current),
                (&mut next, quantities.next),
                (&mut retained, quantities.retained),
                (&mut renewal, quantities.renewal),
            ] {
                let Some(fee) = pool.shortfall(units) else {
                    return Ok(Forecast::AboveCap);
                };
                *cost += fee;
            }
        }
        let charge = |cost: i128| {
            cost.max(i128::from(self.minimum_monthly_cents)) + i128::from(self.fixed_monthly_cents)
        };
        let current = charge(current);
        let retained = charge(retained);
        let renewal = charge(renewal);
        Ok(Forecast::Priced(Estimate {
            current_monthly_cents: current,
            next_month_savings_cents: current - charge(next),
            renewal_annual_savings_cents: (current - renewal) * 12,
            renewal_split: RenewalSplit {
                without_changes_cents: (current - retained) * 12,
                from_changes_cents: (retained - renewal) * 12,
            },
            pool: self.commitment.as_ref().map(|_| quantities),
        }))
    }

    pub(crate) fn check_pricing(contract: &Contract) -> Result<(), &'static str> {
        if contract.fixed_monthly_cents != 0
            || contract.minimum_monthly_cents != 0
            || contract.true_up.is_some()
            || contract.proration.is_some()
            || !contract.meters.is_empty()
            || contract.tiers.values().any(|t| t.planned_additions != 0)
        {
            return Err(
                "put fixed fees and spend floors on the agreement; shared pricing excludes meters, true-ups, proration and planned growth",
            );
        }
        Ok(())
    }
}

/// Check both sides of each binding, including any standalone profile that overlaps.
pub(crate) fn groups<'a>(
    subscriptions: impl Iterator<Item = (&'a str, &'a str, Option<&'a Agreement>)>,
) -> Result<BTreeMap<&'a str, &'a Agreement>, &'static str> {
    let mut groups = BTreeMap::new();
    let mut actual = BTreeMap::new();
    for (app, workspace, agreement) in subscriptions {
        let scope = format!("{app}/{workspace}");
        if let Some(terms) = agreement {
            if let Some(other) = groups.insert(terms.id.as_str(), terms) {
                if other != terms {
                    return Err("inconsistent shared agreement terms");
                }
            } else {
                terms.validate()?;
            }
            if !terms.members.contains(&scope) {
                return Err("subscription is not part of the shared agreement");
            }
        }
        if actual
            .insert(scope, agreement.map(|a| a.id.as_str()))
            .is_some()
        {
            return Err("duplicate subscription in billing scope");
        }
    }
    let mut claimed = BTreeSet::new();
    for (&id, terms) in &groups {
        for member in &terms.members {
            if !claimed.insert(member)
                || actual
                    .get(member)
                    .is_some_and(|binding| *binding != Some(id))
            {
                return Err(
                    "conflicting shared agreement member; check every application/workspace binding",
                );
            }
        }
    }
    Ok(groups)
}
