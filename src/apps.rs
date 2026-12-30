//! Application capabilities are distinct from upstream identity providers.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub(crate) mod contracts;
pub mod evidence;

/// A catalog entry describes the connector, not the permissions of a tenant.
#[derive(Debug)]
pub struct Application {
    /// Stable identifier used in profiles.
    pub id: &'static str,
    /// Product name for display.
    pub name: &'static str,
    /// Evidence and plan constraints.
    pub activity: &'static str,
    /// What Seatwise can do, not every operation the vendor might offer.
    pub actions: &'static str,
    /// Source for the capability assessment.
    pub source: &'static str,
}

/// Applications available in this build. Discovery never contacts a vendor.
pub const CATALOG: &[Application] = &[
    Application {
        id: "figma",
        name: "Figma",
        activity: "People CSV (Organization/Enterprise); product edits and Dev Mode. Enterprise Activity Logs supplement, never replace, the CSV.",
        actions: "Seat changes only. Commercial Enterprise: experimental Figma Direct, Okta or Entra, with approval. Never deactivate.",
        source: "https://developers.figma.com/docs/rest-api/scim-endpoints/",
    },
    Application {
        id: "custom",
        name: "Custom application",
        activity: "Mapped CSV. Choose one or more activity columns supported by your export.",
        actions: "Manual review only. Configure entitlement rules before proposing changes.",
        source: "docs/applications.md",
    },
];

/// Match only explicit catalog keys; unknown apps must not inherit Figma behavior.
pub fn find(id: &str) -> Option<&'static Application> {
    CATALOG.iter().find(|a| a.id == id)
}

pub(crate) fn valid_key(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(value, "con" | "prn" | "aux" | "nul")
        && !(value.len() == 4
            && (value.starts_with("com") || value.starts_with("lpt"))
            && value.as_bytes()[3].is_ascii_digit())
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub version: u8,
    pub application: String,
    pub workspace: String,
    pub config: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub as_of: Option<String>,
    pub inbox: Option<PathBuf>,
    pub policy: Option<evidence::Policy>,
    pub contract: Option<contracts::Contract>,
    pub renewal: Option<contracts::Renewal>,
}

impl Profile {
    pub fn validate(&self) -> Result<&'static Application, &'static str> {
        let app =
            find(&self.application).ok_or("unknown application; see `seatwise app catalog`")?;
        if self.version != 1 || !valid_key(&self.workspace) {
            return Err("expected profile version 1 and a lowercase workspace key");
        }
        if self.csv.is_some() != self.as_of.is_some()
            || (self.inbox.is_some() && self.csv.is_some())
        {
            return Err("choose a CSV with its UTC export date, or an inbox, not both");
        }
        if self.as_of.as_ref().is_some_and(|date| {
            date.parse::<jiff::civil::Date>()
                .map_or(true, |d| d.to_string() != *date)
        }) {
            return Err("invalid profile export date; use YYYY-MM-DD");
        }
        match (app.id, &self.config, &self.policy) {
            ("figma", Some(_), None) if self.contract.is_none() => {}
            ("figma", _, _) => return Err("a Figma profile requires only a Figma policy file"),
            (_, None, Some(policy)) => {
                policy.validate()?;
                if let Some(contract) = &self.contract {
                    contract.validate()?;
                }
            }
            _ => return Err("mapped applications require [policy], not a Figma config"),
        }
        if let Some(renewal) = &self.renewal {
            renewal.deadline()?;
        }
        Ok(app)
    }
}
