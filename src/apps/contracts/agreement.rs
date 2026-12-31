//! Shared invoice scope. A subscription can contribute to at most one agreement.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Contract, Projection, Renewal, RenewalSplit, valid_key};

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

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Estimate {
    pub current_monthly_cents: i128,
    pub next_month_savings_cents: i128,
    pub renewal_annual_savings_cents: i128,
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

    // Membership and uniqueness are checked by groups before combining components.
    pub(crate) fn project<'a>(
        &self,
        components: impl Iterator<Item = (&'a str, Option<&'a Projection>)>,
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
