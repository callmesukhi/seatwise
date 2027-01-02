//! The portfolio file and evidence bindings shared by the CLI and offline hosts.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Agreement, Summary, Totals};
use crate::apps::{CATALOG_VERSION, Profile};
use crate::people::parse_export_date;

pub(crate) const NOTICE_WINDOW: u16 = 90;
pub(crate) const VERSION: u8 = 5;
pub(crate) const SUMMARY_LIMIT_MIB: u64 = 16;
pub(crate) const SUMMARY_LIMIT: usize = SUMMARY_LIMIT_MIB as usize * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry<Level> {
    pub(crate) version: u8,
    pub(crate) summary: Summary,
    pub(crate) detail_level: Level,
    pub(crate) notice_deadline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) review_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) records: Option<Vec<Value>>,
}

impl<Level> Entry<Level> {
    pub(crate) fn due_notice(&self, date: Date) -> Result<Option<&str>, &'static str> {
        let Some(deadline) = self.notice_deadline.as_deref() else {
            return Ok(None);
        };
        Ok(
            ((parse_export_date(deadline)? - date).get_days() <= i32::from(NOTICE_WINDOW))
                .then_some(deadline),
        )
    }

    pub(crate) fn needs_attention(&self, date: Date) -> Result<bool, &'static str> {
        Ok(self.summary.needs_attention() || self.due_notice(date)?.is_some())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document<Level> {
    pub(crate) version: u8,
    pub(crate) kind: String,
    pub(crate) run_date: String,
    pub(crate) detail_level: Level,
    pub(crate) reports: BTreeMap<String, Entry<Level>>,
    pub(crate) totals: Totals,
}

impl<Level> Document<Level> {
    pub(crate) fn has_figma(&self) -> bool {
        self.reports
            .values()
            .any(|e| e.summary.application == "figma")
    }

    pub(crate) fn check_same_day_handoff(
        &self,
        today: Date,
        hold_figma: bool,
    ) -> Result<(), &'static str> {
        let date = today.to_string();
        if self.has_figma() != hold_figma {
            return Err("use --hold-figma exactly when the proposal audit includes Figma");
        }
        if self.run_date != date || self.reports.values().any(|r| r.summary.as_of != date) {
            return Err("use today's audit and inventories for every reviewed profile");
        }
        Ok(())
    }

    pub(crate) fn needs_attention(&self, date: Date) -> Result<bool, &'static str> {
        for entry in self.reports.values() {
            if entry.needs_attention(date)? {
                return Ok(true);
            }
        }
        Ok(self.totals.agreements.values().any(|a| a.billing.is_none()))
    }
}

pub(crate) fn notice_deadline(
    p: &Profile,
    summary: &Summary,
) -> Result<Option<String>, &'static str> {
    Ok(p.renewal
        .as_ref()
        .or_else(|| summary.agreement.as_ref()?.terms.renewal.as_ref())
        .map(|r| r.deadline())
        .transpose()?
        .map(|d| d.to_string()))
}

// Keep the existing review ID byte order: settings, terms, grants in parser
// order, optional directory map and report, access checks, then each linked
// profile and roster (preceded by its grant inputs if it requires a directory
// check), usage and raw inventory.
pub(crate) struct ReviewId(Sha256);

impl ReviewId {
    pub(crate) fn figma(
        key: &str,
        profile: &Profile,
        date: Date,
        config: &[u8],
        settings: &crate::Config,
        inventory: &[u8],
    ) -> Result<String, &'static str> {
        let mut digest = Sha256::new();
        digest.update(
            serde_json::to_vec(&(
                env!("CARGO_PKG_VERSION"),
                CATALOG_VERSION,
                crate::seat_requirements::MAPPING_VERSION,
                key,
                profile,
                date.to_string(),
            ))
            .map_err(|_| "cannot encode Figma review settings")?,
        );
        digest.update(Sha256::digest(config));
        if let Some(directory) = settings.profile_directory_sha256 {
            digest.update(directory);
            if let Some(activity) = &settings.activity {
                digest.update(activity.digest.as_bytes());
            }
        }
        Ok(Self(digest).finish(None, inventory))
    }

    pub(crate) fn new(
        profile: &Profile,
        date: Date,
        agreement: Option<&Agreement>,
    ) -> Result<Self, &'static str> {
        let mut digest = Sha256::new();
        digest.update(
            serde_json::to_vec(&(
                env!("CARGO_PKG_VERSION"),
                CATALOG_VERSION,
                profile,
                date.to_string(),
            ))
            .map_err(|_| "cannot encode review settings")?,
        );
        if let Some(terms) = agreement {
            digest.update(Sha256::digest(
                serde_json::to_vec(terms).map_err(|_| "cannot encode agreement terms")?,
            ));
        }
        Ok(Self(digest))
    }

    pub(crate) fn dependency(&mut self, hash: [u8; 32]) {
        self.0.update(hash);
    }

    pub(crate) fn linked(&mut self, profile: [u8; 32], inventory: [u8; 32]) {
        self.0.update(profile);
        self.0.update(inventory);
    }

    pub(crate) fn finish(mut self, usage: Option<&[u8]>, inventory: &[u8]) -> String {
        if let Some(input) = usage {
            self.0.update(Sha256::digest(input));
        }
        self.0.update(inventory);
        crate::hex_digest(self.0.finalize())
    }
}
