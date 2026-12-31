//! The portfolio file and evidence bindings shared by the CLI and offline hosts.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Agreement, Summary, Totals};
use crate::apps::{CATALOG_VERSION, Profile};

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
// order, access checks, linked profiles and rosters, usage, then raw inventory.
pub(crate) struct ReviewId(Sha256);

impl ReviewId {
    pub(crate) fn figma(
        key: &str,
        profile: &Profile,
        date: Date,
        config: &[u8],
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
