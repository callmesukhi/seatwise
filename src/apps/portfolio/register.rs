//! Saved commercial terms, independent of inventory, forecasts and paid invoices.

use std::{collections::BTreeMap, path::Path};

use serde::Serialize;

use super::{Agreement, Contract, SubscriptionIndex, workspace::Bindings};
use crate::apps::contracts::Renewal;
use crate::{Config, Seat, config::BillingModel};

/// Private contract register. Shared fees and renewal terms appear only on the agreement.
#[derive(Debug, Serialize)]
pub struct ContractRegister<'a> {
    kind: &'static str,
    version: u8,
    /// Standalone subscriptions and distinct shared agreements, including unpriced ones.
    pub contracts: usize,
    /// Contracts with no recorded pricing. Zero rates are still pricing.
    pub without_pricing: usize,
    /// Contracts without a recorded renewal date and notice period.
    pub without_renewal: usize,
    /// Subscription terms by local profile key.
    pub profiles: BTreeMap<&'a str, SubscriptionTerms<'a>>,
    /// Shared invoice terms by agreement ID.
    pub agreements: BTreeMap<&'a str, SharedTerms<'a>>,
}

/// One subscription, which may contribute to a larger invoice.
#[derive(Debug, Serialize)]
pub struct SubscriptionTerms<'a> {
    /// Application catalog key.
    pub application: &'a str,
    /// Local workspace, not the vendor account identifier.
    pub workspace: &'a str,
    /// Declared plan or `unknown`.
    pub plan: &'a str,
    /// Shared invoice ID, absent for standalone subscriptions.
    pub agreement: Option<&'a str>,
    /// Recorded rates and quantities, not actual spend.
    pub pricing: Option<Pricing<'a>>,
    /// Standalone renewal terms only.
    pub renewal: Option<&'a Renewal>,
    /// Last day to give notice on the standalone contract.
    pub notice_deadline: Option<String>,
}

/// A shared invoice counted once regardless of membership.
#[derive(Debug, Serialize)]
pub struct SharedTerms<'a> {
    /// Members, commercial terms and any shared renewal date.
    #[serde(flatten)]
    pub terms: &'a Agreement,
    /// Last day to give notice for the entire agreement.
    pub notice_deadline: Option<String>,
}

/// Only billing fields are projected from the native policy.
#[derive(Debug, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Pricing<'a> {
    /// Negotiated terms for a mapped subscription.
    Mapped(&'a Contract),
    /// Rates for the four native Figma seats, including free View.
    Figma {
        /// Three-letter currency code.
        currency: String,
        /// Whether quantities are prepaid or billed per assignment.
        model: BillingModel,
        /// Rates by exact Figma seat name.
        tiers: BTreeMap<&'static str, FigmaRate>,
    },
}

/// Native seat rate and any prepaid stock. Not an assignment count.
#[derive(Debug, Serialize)]
pub struct FigmaRate {
    /// Monthly equivalent in hundredths of the contract currency.
    pub monthly_cents: u32,
    /// Absent for View and for per-assignment billing.
    pub purchased: Option<u32>,
}

fn deadline(renewal: Option<&Renewal>) -> Result<Option<String>, &'static str> {
    renewal
        .map(|r| r.deadline().map(|d| d.to_string()))
        .transpose()
}

impl<'a> ContractRegister<'a> {
    pub(crate) fn from_profiles(
        settings: &'a Bindings,
        config: impl Fn(&Path) -> Result<Config, &'static str>,
    ) -> Result<Self, &'static str> {
        let mut profiles = BTreeMap::new();
        let mut agreements = BTreeMap::new();
        let mut index = SubscriptionIndex::default();
        let mut contracts = 0;
        let mut without_renewal = 0;
        let mut without_pricing = 0;
        for (key, (p, shared)) in settings {
            let native = p.config.as_deref().map(&config).transpose()?;
            index.include_settings(p, native.as_ref())?;
            p.check_saved_links(settings, native.as_ref())?;
            let pricing = if let Some(cfg) = &native {
                cfg.billing().map(|b| Pricing::Figma {
                    currency: b.currency().to_owned(),
                    model: b.model(),
                    tiers: Seat::ALL
                        .into_iter()
                        .map(|seat| {
                            (
                                seat.as_str(),
                                FigmaRate {
                                    monthly_cents: b.monthly_price_cents(seat),
                                    purchased: b.purchased(seat),
                                },
                            )
                        })
                        .collect(),
                })
            } else {
                p.contract.as_ref().map(Pricing::Mapped)
            };
            if let Some(terms) = shared {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    agreements.entry(terms.id.as_str())
                {
                    entry.insert(SharedTerms {
                        terms,
                        notice_deadline: deadline(terms.renewal.as_ref())?,
                    });
                    without_renewal += usize::from(terms.renewal.is_none());
                }
            } else {
                contracts += 1;
                without_renewal += usize::from(p.renewal.is_none());
                without_pricing += usize::from(pricing.is_none());
            }
            profiles.insert(
                key.as_str(),
                SubscriptionTerms {
                    application: &p.application,
                    workspace: &p.workspace,
                    plan: p.declared_plan(native.as_ref()),
                    agreement: p.agreement.as_deref(),
                    pricing,
                    renewal: p.renewal.as_ref(),
                    notice_deadline: deadline(p.renewal.as_ref())?,
                },
            );
        }
        Ok(Self {
            kind: "contract_register",
            version: 1,
            contracts: contracts + agreements.len(),
            without_pricing,
            without_renewal,
            profiles,
            agreements,
        })
    }
}
