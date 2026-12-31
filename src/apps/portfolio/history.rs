//! Read saved aggregate reports without access to profiles or current prices.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use super::{
    Summary, Totals,
    document::{Document, SUMMARY_LIMIT, VERSION},
    totals::{INVALID, totals},
};
use crate::apps::{find, valid_key};
use crate::people::parse_export_date;

// Derived structs also accept positional arrays, and maps keep the last value
// for a repeated key. Check the original JSON before either can hide a record.
struct Layout;

impl<'de> DeserializeSeed<'de> for Layout {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Layout {
    type Value = ();

    fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("named summary fields")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(de::Error::custom("duplicate summary field"));
            }
            map.next_value_seed(Layout)?;
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        // Only agreement members and pooled tier keys are arrays in v1-v5.
        while seq.next_element::<String>()?.is_some() {}
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    // Large integer tokens are decoded as floats by deserialize_any. The
    // typed pass below parses the original bytes directly as i128/u128.
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
}

/// Aggregate audit history for a fixed set of application/workspace pairs.
/// These are private estimates, not evidence of actual payments. Validate
/// provenance independently: reconciled totals cannot authenticate the files.
pub struct History {
    today: Date,
    scope: BTreeSet<(String, String)>,
    pub(crate) series: BTreeMap<Date, Document<String>>,
}

impl History {
    /// Start an empty comparison using the actual UTC day as the latest allowed date.
    pub fn new(today: Date) -> Self {
        Self {
            today,
            scope: BTreeSet::new(),
            series: BTreeMap::new(),
        }
    }

    /// Add one `audit --all` summary (v1-v5, at most 16 MiB), in any order.
    /// Recheck totals and subscription scope. Duplicate run dates, detailed
    /// reports or other invalid inputs leave the existing comparison unchanged.
    pub fn add(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() > SUMMARY_LIMIT {
            return Err("portfolio summary exceeds 16 MiB");
        }
        serde_json::Deserializer::from_slice(bytes)
            .deserialize_map(Layout)
            .map_err(|_| INVALID)?;
        let mut p: Document<String> = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        let date = parse_export_date(&p.run_date)?;
        if !(1..=VERSION).contains(&p.version)
            || p.kind != "portfolio"
            || p.detail_level != "summary"
            || p.reports.is_empty()
            || date > self.today
        {
            return Err(INVALID);
        }
        let computed = totals(p.reports.values().map(|entry| &entry.summary), p.version)?;
        if p.version == 1 {
            // Legacy portfolios kept these scenarios only in each subscription.
            for (code, old) in &mut p.totals.currencies {
                if old.prepaid.is_some() || old.growth.is_some() {
                    return Err(INVALID);
                }
                let current = computed.currencies.get(code).ok_or(INVALID)?;
                old.prepaid = current.prepaid;
                old.growth = current.growth;
            }
        }
        if p.totals != computed {
            return Err(INVALID);
        }
        let mut subscriptions = BTreeSet::new();
        for (key, e) in &p.reports {
            let s = &e.summary;
            if let Some(share) = &s.agreement {
                let deadline = share
                    .terms
                    .renewal
                    .as_ref()
                    .map(|r| r.deadline())
                    .transpose()?;
                if e.notice_deadline != deadline.map(|d| d.to_string()) {
                    return Err(INVALID);
                }
            }
            if !valid_key(key)
                || e.version != 1
                || e.detail_level != "summary"
                || e.records.is_some()
                || e.review_id.is_some()
                || !valid_key(&s.workspace)
                || find(&s.application).is_none()
                || parse_export_date(&s.as_of)? > date
                || e.notice_deadline
                    .as_deref()
                    .is_some_and(|d| parse_export_date(d).is_err())
                || !subscriptions.insert((s.application.clone(), s.workspace.clone()))
            {
                return Err(INVALID);
            }
        }
        if (!self.scope.is_empty() && self.scope != subscriptions)
            || self.series.contains_key(&date)
        {
            return Err("compare the same portfolio with one report per run date");
        }
        self.scope = subscriptions;
        self.series.insert(date, p);
        Ok(())
    }

    /// Reconciled totals in ascending UTC run-date order.
    pub fn runs(&self) -> impl DoubleEndedIterator<Item = (Date, &Totals)> {
        self.series.iter().map(|(&date, p)| (date, &p.totals))
    }

    /// Saved local keys and aggregate estimates for one run, or `None` if absent.
    /// Use application and workspace together across runs: local keys can change.
    pub fn subscriptions(&self, date: Date) -> Option<impl Iterator<Item = (&str, &Summary)>> {
        Some(
            self.series
                .get(&date)?
                .reports
                .iter()
                .map(|(key, e)| (key.as_str(), &e.summary)),
        )
    }
}
