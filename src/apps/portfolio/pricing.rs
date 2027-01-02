//! Reprice a subscription or shared invoice without changing evidence or membership.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{
    Agreement, Contract, Finding, Mapped, SubscriptionIndex, Summary, Totals,
    collection::{connected, same_day_links},
    figma, report_versions, totals,
    workspace::Bindings,
};
use crate::apps::contracts::{Basis, Commitment, UsageCosts};
use crate::config::Billing;

/// Two forecasts for the same invoice and assignment scenario.
#[derive(Debug, Serialize)]
pub struct ContractComparison {
    kind: &'static str,
    version: u8,
    /// Selected local subscription key.
    pub profile: String,
    /// Which commercial table was replaced: contract, billing or agreement.
    pub table: &'static str,
    /// Local profile keys billed together, excluding evidence-only dependencies.
    pub invoice_profiles: Vec<String>,
    /// UTC inventory date shared by all invoice members.
    pub as_of: String,
    /// Hold every current assignment instead of modeling all proposals.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unchanged: bool,
    /// Whether any member has incomplete activity coverage.
    pub activity_gaps: bool,
    /// True when either set of terms calls for a separate peak settlement.
    pub peak_charges_excluded: bool,
    /// Complete invoice under saved terms.
    pub current: InvoiceForecast,
    /// Complete invoice under the alternative terms.
    pub proposed: InvoiceForecast,
    /// Proposed minus saved cost. Positive means more expensive. Absent if
    /// either price is unavailable or the currencies differ.
    pub difference: Option<InvoiceAmounts>,
}

/// A single standalone or shared invoice. Partial amounts are never substituted.
#[derive(Debug, Serialize)]
pub struct InvoiceForecast {
    /// Counts and financial totals for this invoice only.
    #[serde(flatten)]
    pub totals: Totals,
    /// Full recurring amounts, absent when the invoice cannot be priced.
    pub cost: Option<InvoiceAmounts>,
    /// First reason a complete forecast could not be calculated.
    pub limitation: Option<String>,
    /// Metered charges already included in the recurring bill.
    pub usage: Option<UsageCosts>,
    /// Separate current-cycle cost, not included in the full-month difference.
    pub prorated_top_up_cents: Option<i64>,
}

/// Recurring costs or their signed differences, in currency hundredths.
#[derive(Debug, Serialize)]
pub struct InvoiceAmounts {
    /// Invoice currency, without conversion.
    pub currency: String,
    /// Monthly amount before any assignments change.
    pub monthly_cents: i128,
    /// Next full month's amount for the modeled assignments.
    pub next_month_cents: i128,
    /// Annualized amount at renewal for the modeled assignments.
    pub renewal_annual_cents: i128,
}

impl InvoiceForecast {
    fn new(summaries: &[&Summary]) -> Result<Self, &'static str> {
        let (version, _) = report_versions(summaries.iter().copied());
        let totals = totals(summaries.iter().copied(), version)?;
        if totals.currencies.len() > 1
            || (totals.without_estimate != 0 && !totals.currencies.is_empty())
        {
            return Err("expected one complete invoice");
        }
        let cost = totals
            .currencies
            .first_key_value()
            .map(|(currency, c)| InvoiceAmounts {
                currency: currency.clone(),
                monthly_cents: c.current_monthly_cents,
                next_month_cents: c.current_monthly_cents - c.next_month_savings_cents,
                renewal_annual_cents: c.current_monthly_cents * 12 - c.renewal_annual_savings_cents,
            });
        let limitation = cost.is_none().then(|| {
            if totals.agreements.values().any(|a| a.above_cap) {
                "billable quantities exceed the agreement allocation cap".into()
            } else if let Some(reason) = summaries.iter().find_map(|s| s.limitation.as_ref()) {
                reason.clone()
            } else if totals.agreements.is_empty() {
                "no pricing configured".into()
            } else {
                "incomplete shared invoice".into()
            }
        });
        let standalone = match summaries {
            [s] => s.billing.as_ref(),
            _ => None,
        };
        Ok(Self {
            totals,
            cost,
            limitation,
            usage: standalone.and_then(|b| b.usage.clone()),
            prorated_top_up_cents: standalone.and_then(|b| b.prorated_top_up_cents),
        })
    }
}

enum Terms {
    Mapped(Box<Contract>),
    Figma(Billing),
    Shared(Box<Agreement>),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SharedPrice {
    id: String,
    currency: String,
    minimum_monthly_cents: u32,
    fixed_monthly_cents: u32,
    commitment: Option<Commitment>,
}

impl SharedPrice {
    fn apply(self, saved: &Agreement, settings: &Bindings) -> Result<Agreement, &'static str> {
        if self.id != saved.id || self.currency != saved.currency {
            return Err("use the saved agreement ID and currency");
        }
        let proposed = Agreement {
            fixed_monthly_cents: self.fixed_monthly_cents,
            minimum_monthly_cents: self.minimum_monthly_cents,
            commitment: self.commitment,
            ..saved.clone()
        };
        proposed.validate()?;
        for (member, _) in settings.values() {
            if member.agreement.as_ref() == Some(&saved.id) {
                proposed.check_member(
                    &format!("{}/{}", member.application, member.workspace),
                    member
                        .contract
                        .as_ref()
                        .ok_or("missing component pricing")?,
                )?;
            }
        }
        Ok(proposed)
    }
}

pub(crate) struct Offer {
    pub(crate) unchanged: bool,
    key: String,
    application: String,
    workspace: String,
    agreement: Option<String>,
    invoice: BTreeSet<String>,
    inputs: BTreeSet<String>,
    terms: Terms,
    peaks: bool,
    replacements: Vec<Summary>,
}

impl Offer {
    pub(crate) fn template(
        settings: &Bindings,
        key: &str,
        agreement: bool,
        config: impl FnOnce(&std::path::Path) -> Result<crate::Config, &'static str>,
    ) -> Result<String, &'static str> {
        #[derive(Serialize)]
        #[serde(rename_all = "snake_case")]
        enum Template<'a> {
            Agreement(SharedPrice),
            Contract(&'a Contract),
            Billing(&'a Billing),
        }

        let (profile, shared) = settings.get(key).ok_or("unknown pricing profile")?;
        let policy;
        let table = if agreement {
            let terms = shared
                .as_ref()
                .ok_or("this profile has no shared agreement")?;
            Template::Agreement(SharedPrice {
                id: terms.id.clone(),
                currency: terms.currency.clone(),
                minimum_monthly_cents: terms.minimum_monthly_cents,
                fixed_monthly_cents: terms.fixed_monthly_cents,
                commitment: terms.commitment.clone(),
            })
        } else if let Some(path) = &profile.config {
            policy = config(path)?;
            super::figma_tenant(&policy, profile.account.as_deref())?;
            profile.check_figma_activity(&policy)?;
            Template::Billing(policy.billing().ok_or("no saved Figma billing to copy")?)
        } else {
            Template::Contract(
                profile
                    .contract
                    .as_ref()
                    .ok_or("no saved contract to copy")?,
            )
        };
        let text = toml::to_string_pretty(&table).map_err(|_| "cannot encode saved pricing")?;
        Self::parse(settings, key, &text, false)?;
        Ok(text)
    }

    pub(crate) fn parse(
        settings: &Bindings,
        key: &str,
        text: &str,
        unchanged: bool,
    ) -> Result<Self, &'static str> {
        let (p, shared) = settings.get(key).ok_or("unknown pricing profile")?;
        if text.len() > 1024 * 1024 {
            return Err("proposed terms exceed 1 MiB");
        }
        let mut table: toml::Table = toml::from_str(text).map_err(|_| "invalid pricing TOML")?;
        if table.len() != 1 {
            return Err(
                "supply only [contract], [agreement] or Figma [billing], not a profile or policy",
            );
        }
        let mut peaks = p.contract.as_ref().is_some_and(|c| c.true_up.is_some());
        let terms = if let Some(value) = table.remove("agreement") {
            let saved = shared
                .as_ref()
                .ok_or("this profile has no shared agreement")?;
            if !value.is_table() {
                return Err("supply an [agreement] table");
            }
            let price: SharedPrice = value.try_into().map_err(
                |_| "supply agreement ID, currency, minimum, fee and optional commitment only",
            )?;
            Terms::Shared(Box::new(price.apply(saved, settings)?))
        } else if let Some(policy) = &p.policy {
            let contract: Contract = table
                .remove("contract")
                .filter(toml::Value::is_table)
                .ok_or("supply [contract] for a mapped subscription")?
                .try_into()
                .map_err(|_| "invalid proposed contract: check keys and types")?;
            p.scope()
                .validate()?
                .validate_pricing(&policy.plan, &contract)?;
            fn meters(c: &Contract) -> impl Iterator<Item = (&String, Basis)> {
                c.meters.iter().map(|(k, v)| (k, v.basis))
            }
            if !p.contract.iter().flat_map(meters).eq(meters(&contract)) {
                return Err("keep the saved meter names and measurement bases for comparison");
            }
            if let Some(terms) = shared {
                if terms.currency != contract.currency {
                    return Err("agreement currency does not match the proposed contract");
                }
                Agreement::check_pricing(&contract)?;
                terms.check_member(&format!("{}/{}", p.application, p.workspace), &contract)?;
            }
            let mut index = SubscriptionIndex::default();
            for (name, (member, _)) in settings {
                let rates = if name == key {
                    Some(&contract)
                } else {
                    member.contract.as_ref()
                };
                index.include_profile(member.scope(), member.policy.as_ref(), rates)?;
            }
            peaks |= contract.true_up.is_some();
            Terms::Mapped(Box::new(contract))
        } else {
            if !table.get("billing").is_some_and(toml::Value::is_table) {
                return Err("supply [billing] for a Figma subscription");
            }
            let config =
                crate::Config::from_toml_str(text).map_err(|_| "invalid proposed Figma billing")?;
            Terms::Figma(
                config
                    .billing()
                    .ok_or("missing proposed Figma billing")?
                    .clone(),
            )
        };
        let invoice: Vec<_> = settings
            .iter()
            .filter(|(name, (member, _))| {
                *name == key || (shared.is_some() && p.agreement == member.agreement)
            })
            .map(|(name, _)| name.as_str())
            .collect();
        let inputs = connected(&mut same_day_links(settings, false), invoice.clone());
        if inputs.iter().any(|&k| !settings.contains_key(k)) {
            return Err("missing linked add-on profile");
        }
        Ok(Self {
            unchanged,
            key: key.into(),
            application: p.application.clone(),
            workspace: p.workspace.clone(),
            agreement: p.agreement.clone(),
            invoice: invoice.into_iter().map(str::to_owned).collect(),
            inputs: inputs.into_iter().map(str::to_owned).collect(),
            terms,
            peaks,
            replacements: Vec::new(),
        })
    }

    fn target(&self, application: &str, workspace: &str) -> bool {
        self.application == application && self.workspace == workspace
    }

    pub(crate) fn includes(&self, key: &str) -> bool {
        self.inputs.contains(key)
    }

    pub(crate) fn bills(&self, key: &str) -> bool {
        self.invoice.contains(key)
    }

    pub(crate) fn mapped(&mut self, m: &Mapped<'_>, rows: &[Finding]) {
        let (contract, agreement) = match &self.terms {
            Terms::Mapped(c) if self.target(m.scope.application, m.scope.workspace) => {
                (Some(c.as_ref()), m.agreement)
            }
            Terms::Shared(a) if m.agreement.is_some_and(|saved| saved.id == a.id) => {
                (m.contract, Some(a.as_ref()))
            }
            _ => return,
        };
        let proposed = Mapped {
            contract,
            agreement,
            ..*m
        };
        self.replacements.push(proposed.summary(rows));
    }

    pub(crate) fn people(
        &mut self,
        workspace: &str,
        summary: crate::report::Summary,
    ) -> Result<(), &'static str> {
        if let Terms::Figma(terms) = &self.terms {
            if self.target("figma", workspace) {
                self.replacements.push(
                    figma(workspace, &summary.with_billing(Some(terms)))
                        .map_err(|_| "Figma costs exceed supported amount")?,
                );
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self, summaries: &[Summary]) -> Result<ContractComparison, &'static str> {
        let replacement = self
            .replacements
            .first()
            .ok_or("missing repriced subscription")?;
        let mut members: Vec<_> = summaries
            .iter()
            .filter(|s| {
                self.target(&s.application, &s.workspace)
                    || s.agreement
                        .as_ref()
                        .is_some_and(|a| Some(&a.terms.id) == self.agreement.as_ref())
            })
            .collect();
        if members.len() != self.invoice.len() {
            return Err("missing invoice member");
        }
        if members.iter().any(|s| s.as_of != replacement.as_of) {
            return Err("use the same UTC inventory date for every invoice member");
        }
        let current = InvoiceForecast::new(&members)?;
        let activity_gaps = members.iter().any(|s| s.activity_gaps);
        let table = if matches!(self.terms, Terms::Shared(_)) {
            if self.replacements.len() != members.len() {
                return Err("missing repriced agreement member");
            }
            members = self.replacements.iter().collect();
            "agreement"
        } else {
            let target = members
                .iter_mut()
                .find(|s| self.target(&s.application, &s.workspace))
                .ok_or("missing original subscription")?;
            *target = replacement;
            if matches!(self.terms, Terms::Figma(_)) {
                "billing"
            } else {
                "contract"
            }
        };
        let proposed = InvoiceForecast::new(&members)?;
        let difference = match (&current.cost, &proposed.cost) {
            (Some(old), Some(new)) if old.currency == new.currency => Some(InvoiceAmounts {
                currency: old.currency.clone(),
                monthly_cents: new.monthly_cents - old.monthly_cents,
                next_month_cents: new.next_month_cents - old.next_month_cents,
                renewal_annual_cents: new.renewal_annual_cents - old.renewal_annual_cents,
            }),
            _ => None,
        };
        Ok(ContractComparison {
            kind: "contract_comparison",
            version: if self.unchanged { 2 } else { 1 },
            unchanged: self.unchanged,
            profile: self.key,
            table,
            invoice_profiles: self.invoice.into_iter().collect(),
            as_of: replacement.as_of.clone(),
            activity_gaps,
            peak_charges_excluded: self.peaks,
            current,
            proposed,
            difference,
        })
    }
}
