//! Shared invoice scope. A subscription can contribute to at most one agreement.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Contract, Projection, Renewal, RenewalSplit, valid_key};
use crate::apps::{
    Dependent,
    collector::Scope,
    evidence::{self, Policy},
    grants::Grants,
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

#[derive(Default)]
pub(crate) struct SubscriptionIndex {
    workspaces: BTreeSet<(String, String)>,
    accounts: BTreeSet<(String, String)>,
    inventories: BTreeSet<(String, [u8; 32])>,
}

impl SubscriptionIndex {
    pub(crate) fn include(&mut self, scope: Scope<'_>) -> Result<(), &'static str> {
        let key = |value| (scope.application.to_owned(), value);
        if !self.workspaces.insert(key(scope.workspace.to_owned()))
            || scope
                .account
                .is_some_and(|a| !self.accounts.insert(key(a.to_ascii_lowercase())))
        {
            return Err("duplicate subscription or vendor account; check profiles for overlap");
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
    /// A single renewal for all members, when known.
    pub renewal: Option<Renewal>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contribution {
    pub terms: Agreement,
    pub before_agreement: Option<Projection>,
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
        if let Some(renewal) = &self.renewal {
            renewal.deadline()?;
        }
        Ok(())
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
        let mut index = SubscriptionIndex::default();
        let mut inputs = BTreeMap::new();
        for m in members {
            let app = m.scope.validate()?;
            index.include(m.scope)?;
            index.inventory(app.id, Sha256::digest(m.inventory).into())?;
            if !self
                .members
                .contains(&format!("{}/{}", app.id, m.scope.workspace))
            {
                return Err("subscription is not part of the shared agreement");
            }
            if m.contract.currency != self.currency {
                return Err("agreement currency does not match the subscription");
            }
            app.validate_pricing(&m.policy.plan, m.contract)?;
            Self::check_pricing(m.contract)?;
            inputs.insert((app.id, m.scope.workspace), m);
        }
        let mut components = Vec::with_capacity(members.len());
        for m in members {
            let mut rows = m.scope.evaluate(m.inventory, m.policy, m.as_of, m.grants)?;
            for link in m.required_by {
                link.validate_base(m.scope, m.policy)?;
                let addon = inputs
                    .get(&(link.application.as_str(), link.workspace.as_str()))
                    .ok_or("linked add-on is missing from the shared forecast")?;
                link.validate_addon(
                    m.scope,
                    addon.scope,
                    addon.policy,
                    !addon.required_by.is_empty(),
                )?;
                let assignments =
                    addon
                        .scope
                        .evaluate(addon.inventory, addon.policy, addon.as_of, None)?;
                evidence::protect_base(&mut rows, link, &assignments)?;
            }
            if let Some(records) = m.selected {
                evidence::retain_proposals(&mut rows, records, m.policy.max_changes)?;
            }
            components.push((m.as_of, m.contract.project(&rows)?));
        }
        self.project(components.iter().map(|(date, bill)| (*date, Some(bill))))?
            .ok_or("a shared forecast requires matching UTC inventory dates")
    }

    // Callers validate membership and uniqueness before combining components.
    pub(crate) fn project<'a, D: Copy + PartialEq>(
        &self,
        components: impl Iterator<Item = (D, Option<&'a Projection>)>,
    ) -> Result<Option<Estimate>, &'static str> {
        let mut date = None;
        let mut count = 0;
        let (mut current, mut next, mut retained, mut renewal) = (0, 0, 0, 0);
        for (as_of, bill) in components {
            let Some(bill) = bill else {
                return Ok(None);
            };
            if date.replace(as_of).is_some_and(|d| d != as_of) {
                return Ok(None);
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
            return Ok(None);
        }
        let charge = |cost: i128| {
            cost.max(i128::from(self.minimum_monthly_cents)) + i128::from(self.fixed_monthly_cents)
        };
        let current = charge(current);
        let retained = charge(retained);
        let renewal = charge(renewal);
        Ok(Some(Estimate {
            current_monthly_cents: current,
            next_month_savings_cents: current - charge(next),
            renewal_annual_savings_cents: (current - renewal) * 12,
            renewal_split: RenewalSplit {
                without_changes_cents: (current - retained) * 12,
                from_changes_cents: (retained - renewal) * 12,
            },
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
