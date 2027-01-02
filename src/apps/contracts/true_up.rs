//! Estimate already incurred peak-seat charges without projecting usage or altering capacity.

use std::collections::BTreeMap;
use std::io::Read;

use jiff::{Span, civil::Date};
use serde::{Deserialize, Serialize};

use super::{BillingModel, Contract};

/// How overages are priced during one twelve-month contract term.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    /// New high-water seats are charged for quarters remaining after each close.
    Quarterly,
    /// New high-water seats are charged for the full year at term end.
    Annual,
}

/// Net overage terms for a single tier. Independent of subsequent seat purchases.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeakRate {
    /// Seats already paid for at the start of this term.
    pub opening: u32,
    /// Contracted annual price per additional seat, after discounts.
    pub annual_cents: u32,
}

/// Explicit peak-based agreement; never inferred from a vendor name or plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrueUp {
    /// First day of this contract year, YYYY-MM-DD.
    pub start: String,
    /// Settlement schedule.
    pub frequency: Frequency,
    /// Only licenses subject to peak billing.
    pub tiers: BTreeMap<String, PeakRate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Peak {
    application: String,
    workspace: String,
    currency: String,
    start: String,
    end_exclusive: String,
    license: String,
    peak: u32,
}

type Peaks = BTreeMap<(String, String, String), u32>;

/// Estimated charges for a completed period and tier, never an invoice or a saving.
#[derive(Debug, Serialize)]
pub struct Settlement {
    /// First included date.
    pub start: String,
    /// First date after the period.
    pub end_exclusive: String,
    /// Entitlement key.
    pub license: String,
    /// Previously covered high-water count.
    pub covered: u32,
    /// Vendor-reported maximum in this period.
    pub peak: u32,
    /// Units in excess of every previous peak and the opening commitment.
    pub additional: u32,
    /// Priced months, including zero for the final quarterly close.
    pub months: u32,
    /// Incremental estimate in the contract currency.
    pub charge_cents: i64,
}

/// Cumulative overage for all closed periods, before any payments or credits.
#[derive(Debug, Serialize)]
pub struct PeakEstimate {
    /// Opening quantities, calendar and net rates used for this estimate.
    pub terms: TrueUp,
    /// High-water charges in period and tier order.
    pub periods: Vec<Settlement>,
    /// Total in hundredths of the contract currency.
    pub estimated_charge_cents: i64,
}

impl TrueUp {
    fn boundary(&self, months: i64) -> Result<Date, &'static str> {
        let start = self
            .start
            .parse::<Date>()
            .map_err(|_| "invalid true-up start")?;
        if start.to_string() != self.start || start.year() < 1970 {
            return Err("expected a true-up start date YYYY-MM-DD from 1970 onward");
        }
        start
            .checked_add(Span::new().months(months))
            .map_err(|_| "invalid true-up term")
    }

    pub(super) fn validate(&self, contract: &Contract) -> Result<(), &'static str> {
        self.boundary(12)?;
        if contract.model != BillingModel::Prepaid
            || self.tiers.is_empty()
            || self.tiers.iter().any(|(key, rate)| {
                contract
                    .tiers
                    .get(key)
                    .is_none_or(|t| t.unlimited || t.maximum.is_some_and(|max| rate.opening > max))
            })
        {
            return Err(
                "true-ups require prepaid tiers with opening quantities within allocation caps",
            );
        }
        Ok(())
    }

    fn estimate(&self, today: Date, peaks: &Peaks) -> Result<PeakEstimate, &'static str> {
        let periods = self.settle(today, peaks)?;
        let estimated_charge_cents = periods
            .iter()
            .try_fold(0i64, |sum, row| sum.checked_add(row.charge_cents))
            .ok_or("total true-up exceeds supported amount")?;
        Ok(PeakEstimate {
            terms: self.clone(),
            periods,
            estimated_charge_cents,
        })
    }

    fn settle(&self, today: Date, peaks: &Peaks) -> Result<Vec<Settlement>, &'static str> {
        let mut covered: BTreeMap<_, _> =
            self.tiers.iter().map(|(key, t)| (key, t.opening)).collect();
        let mut result = Vec::new();
        let mut start = self.start.clone();
        for quarter in 1..=4 {
            let months = match self.frequency {
                Frequency::Quarterly => 12 - quarter * 3,
                Frequency::Annual if quarter == 4 => 12,
                Frequency::Annual => continue,
            };
            let end = self.boundary(i64::from(quarter * 3))?;
            if end > today {
                break;
            }
            let end = end.to_string();
            for (license, rate) in &self.tiers {
                let &peak = peaks
                    .get(&(start.clone(), end.clone(), license.clone()))
                    .ok_or("expected a peak for every configured license and closed period")?;
                let count = covered.get_mut(license).ok_or("unknown true-up tier")?;
                let additional = peak.saturating_sub(*count);
                let amount =
                    i128::from(additional) * i128::from(rate.annual_cents) * i128::from(months);
                result.push(Settlement {
                    start: start.clone(),
                    end_exclusive: end.clone(),
                    license: license.clone(),
                    covered: *count,
                    peak,
                    additional,
                    months,
                    charge_cents: i64::try_from((amount + 6) / 12)
                        .map_err(|_| "true-up exceeds supported amount")?,
                });
                *count += additional;
            }
            start = end;
        }
        if result.is_empty() || result.len() != peaks.len() {
            return Err("use only closed periods of the configured contract year");
        }
        Ok(result)
    }
}

impl Contract {
    fn read_peaks(
        &self,
        application: &str,
        workspace: &str,
        readings: impl Read,
    ) -> Result<(&TrueUp, Peaks), &'static str> {
        self.validate()?;
        let terms = self
            .true_up
            .as_ref()
            .ok_or("configure contract.true_up first")?;
        let mut peaks = BTreeMap::new();
        for row in super::statement_csv(readings).deserialize::<Peak>() {
            let row = row.map_err(|_| "invalid peak statement CSV")?;
            if row.application != application
                || row.workspace != workspace
                || row.currency != self.currency
                || !terms.tiers.contains_key(&row.license)
                || peaks
                    .insert((row.start, row.end_exclusive, row.license), row.peak)
                    .is_some()
            {
                return Err("duplicate peak or mismatched subscription, currency or license");
            }
            if peaks.len() > terms.tiers.len() * 4 {
                return Err("too many peaks for one contract year");
            }
        }
        Ok((terms, peaks))
    }

    /// Reconcile all closed periods of the configured term from a complete vendor peak CSV up to 64 MiB.
    /// `today` is the UTC run date, not a roster date. Coverage never falls after a lower peak.
    pub fn settle_peaks(
        &self,
        application: &str,
        workspace: &str,
        today: Date,
        readings: impl Read,
    ) -> Result<Vec<Settlement>, &'static str> {
        let (terms, peaks) = self.read_peaks(application, workspace, readings)?;
        terms.settle(today, &peaks)
    }

    /// Estimate the cumulative charge for the same complete statement as [`Self::settle_peaks`].
    pub fn peak_estimate(
        &self,
        application: &str,
        workspace: &str,
        today: Date,
        readings: impl Read,
    ) -> Result<PeakEstimate, &'static str> {
        let (terms, peaks) = self.read_peaks(application, workspace, readings)?;
        terms.estimate(today, &peaks)
    }

    pub(crate) fn compare_peaks(
        &self,
        proposed: &Contract,
        application: &str,
        workspace: &str,
        today: Date,
        readings: impl Read,
    ) -> Result<(PeakEstimate, PeakEstimate), &'static str> {
        proposed.validate()?;
        let (Some(before), Some(after)) = (&self.true_up, &proposed.true_up) else {
            return Err("both contracts must specify peak true-up terms");
        };
        if self.currency != proposed.currency
            || before.start != after.start
            || before.frequency != after.frequency
            || before.tiers.keys().ne(after.tiers.keys())
        {
            return Err("keep the saved true-up currency, start, frequency and tier names");
        }
        let (_, peaks) = self.read_peaks(application, workspace, readings)?;
        if peaks.iter().any(|((_, _, tier), &peak)| {
            [self, proposed]
                .iter()
                .any(|c| c.tiers[tier].maximum.is_some_and(|max| peak > max))
        }) {
            return Err("a reported peak exceeds a current or proposed tier allocation cap");
        }
        Ok((
            before.estimate(today, &peaks)?,
            after.estimate(today, &peaks)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn only_closed_quarters_count_and_boundaries_use_the_original_anniversary() {
        let contract: Contract = toml::from_str(
            r#"
            currency = "USD"
            model = "prepaid"
            tiers.pro = { monthly_cents = 100, purchased = 3 }
            [true_up]
            start = "2023-11-30"
            frequency = "quarterly"
            tiers.pro = { opening = 3, annual_cents = 1202 }
        "#,
        )
        .unwrap();
        let input = "application,workspace,currency,start,end_exclusive,license,peak\n\
            custom,sample,USD,2023-11-30,2024-02-29,pro,4\n";
        let settle =
            |date, data: &str| contract.settle_peaks("custom", "sample", date, data.as_bytes());
        assert!(settle(date(2024, 2, 28), input).is_err());
        assert_eq!(
            settle(date(2024, 2, 29), input).unwrap()[0].charge_cents,
            902
        );
        // A complete, valid prefix must not hide excess bytes in a streamed statement.
        let oversized = input
            .as_bytes()
            .chain(std::io::repeat(b'\n').take(64 * 1024 * 1024));
        assert!(
            contract
                .settle_peaks("custom", "sample", date(2024, 2, 29), oversized)
                .is_err()
        );
        let two = format!("{input}custom,sample,USD,2024-02-29,2024-05-30,pro,5\n");
        assert!(settle(date(2024, 5, 29), &two).is_err());
        assert!(settle(date(2024, 5, 30), input).is_err());
        assert_eq!(
            settle(date(2024, 5, 30), &two).unwrap()[1].charge_cents,
            601
        );
    }
}
