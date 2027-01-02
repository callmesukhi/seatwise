//! Shared checks for independent, paged exports of directory assignments.

use std::io::Read;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use super::{
    EntraGroupComparison, EntraRoles, Finding, GrantKind, Grants, OktaGroupComparison, OktaUsers,
    Owner, Policy, Scope, Source, Subject, distinct_ids, valid_user_id,
};
use crate::apps::{Profile, collector::identities};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectoryCheck {
    pub map: PathBuf,
    pub map_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_inbox: Option<PathBuf>,
}

#[derive(Clone, Copy)]
pub(crate) enum DirectoryFile {
    Map,
    Report,
    DatedReport,
    DatedGrant,
}

/// Aggregate results for a profile's required direct assignment evidence.
/// A match does not prove effective access or authorize a change.
#[derive(Debug, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum DirectComparison {
    /// Microsoft Entra assignment IDs and roles.
    Entra(EntraRoles),
    /// Okta linked accounts and mapped tiers.
    Okta(OktaUsers),
}

impl DirectComparison {
    /// Every expected user matched and no extra user was reported.
    pub fn reconciled(&self) -> bool {
        match self {
            Self::Entra(c) => c.reconciled(),
            Self::Okta(c) => c.reconciled(),
        }
    }
}

/// Aggregate results for the configured provider's dedicated assignment groups.
#[derive(Debug, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum GroupComparison {
    /// Microsoft Entra app roles and direct members.
    Entra(EntraGroupComparison),
    /// Okta group profiles, members and downstream account links.
    Okta(OktaGroupComparison),
}

impl GroupComparison {
    /// All supplied users and groups agree. This does not authorize a change.
    pub fn reconciled(&self) -> bool {
        match self {
            Self::Entra(c) => c.reconciled(),
            Self::Okta(c) => c.reconciled(),
        }
    }
}

pub(super) fn supports(application: &str) -> bool {
    !matches!(
        application,
        "microsoft-365" | "microsoft-365-copilot" | "microsoft-teams"
    )
}

#[cfg(feature = "cli")]
pub(in crate::apps) fn get(
    agent: &ureq::Agent,
    auth: &ureq::http::HeaderValue,
    url: &str,
    denied: &'static str,
) -> Result<ureq::http::Response<ureq::Body>, &'static str> {
    let response = agent
        .get(url)
        .header("Authorization", auth.clone())
        .header("Accept", "application/json")
        .header(
            "User-Agent",
            concat!("Seatwise/", env!("CARGO_PKG_VERSION")),
        )
        .header("Cache-Control", "no-cache, no-store")
        .call()
        .map_err(|_| "directory request failed; check connectivity and TLS")?;
    match response.status().as_u16() {
        200 => Ok(response),
        401 | 403 => Err(denied),
        429 => Err("directory rate limit reached; try later"),
        _ => Err("unexpected directory response"),
    }
}

#[cfg(feature = "cli")]
pub(crate) fn check_reader_count(count: usize) -> Result<(), &'static str> {
    if !(1..=50_000).contains(&count) {
        return Err("provide an independent total of 1 to 50000 direct app users");
    }
    Ok(())
}

#[cfg(feature = "cli")]
pub(super) fn reader_policy<'a>(
    profile: &'a Profile,
    owner: Owner,
    map: &[u8],
) -> Result<&'a Policy, &'static str> {
    let policy = profile
        .policy
        .as_ref()
        .filter(|p| p.owner == owner)
        .ok_or("the selected reader must match the profile's directory owner")?;
    profile
        .direct_check
        .as_ref()
        .ok_or("configure a pinned direct_check first")?
        .check_map(map)?;
    Ok(policy)
}

impl DirectoryCheck {
    // Require named settings, not a positional list of paths and a digest.
    pub(crate) fn from_table<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Self>, D::Error> {
        toml::Table::deserialize(d)?
            .try_into()
            .map(Some)
            .map_err(serde::de::Error::custom)
    }

    pub(crate) fn eligible(profile: &Profile) -> bool {
        Self::comparable(profile)
            && profile
                .policy
                .as_ref()
                .is_some_and(|p| matches!(p.owner, Owner::Okta | Owner::Entra))
    }

    pub(crate) fn comparable(profile: &Profile) -> bool {
        profile.account.is_some()
            && supports(&profile.application)
            && matches!(profile.grants, Some(Source::Directory { .. }))
            && profile
                .policy
                .as_ref()
                .is_some_and(|p| !p.licenses.is_empty())
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let path = match (&self.report, &self.report_inbox) {
            (Some(file), None) => file,
            (None, Some(dir)) => {
                if dir.file_name().is_none() || self.map.starts_with(dir) {
                    return Err("use a dedicated report_inbox separate from the reviewed map");
                }
                dir
            }
            _ => return Err("choose exactly one of report or report_inbox"),
        };
        if !crate::valid_pin(&self.map_sha256)
            || self.map.as_os_str().is_empty()
            || path.as_os_str().is_empty()
            || self.map == *path
        {
            return Err("use separate directory map and report paths and a lowercase map_sha256");
        }
        Ok(())
    }

    // The application inventory selects the day, never the latest provider file.
    pub(crate) fn report_path(&self, day: Date) -> Result<PathBuf, &'static str> {
        match (&self.report, &self.report_inbox) {
            (Some(file), None) => Ok(file.clone()),
            (None, Some(dir)) => Ok(dir.join(format!("assignments-{day}.json"))),
            _ => Err("choose exactly one of report or report_inbox"),
        }
    }

    pub(crate) fn check_map(&self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() > 1024 * 1024 {
            return Err("directory map exceeds 1 MiB");
        }
        if crate::hex_digest(Sha256::digest(bytes)) != self.map_sha256 {
            return Err("directory map differs from the reviewed SHA-256");
        }
        Ok(())
    }

    pub(in crate::apps) fn inputs<B: AsRef<[u8]>>(
        &self,
        day: Date,
        mut read: impl FnMut(&Path, DirectoryFile) -> Result<B, &'static str>,
    ) -> Result<(B, B), &'static str> {
        let map = read(&self.map, DirectoryFile::Map)?;
        self.check_map(map.as_ref())?;
        let kind = if self.report_inbox.is_some() {
            DirectoryFile::DatedReport
        } else {
            DirectoryFile::Report
        };
        Ok((map, read(&self.report_path(day)?, kind)?))
    }
}

impl Profile {
    pub(crate) fn requires_directory_check(&self) -> bool {
        self.direct_check.is_some() || self.group_check.is_some()
    }

    pub(crate) fn check_direct_map(&self, bytes: &[u8]) -> Result<(), &'static str> {
        if self.group_check.is_some() {
            return Err("a direct comparison cannot replace group_check");
        }
        self.direct_check
            .as_ref()
            .map_or(Ok(()), |c| c.check_map(bytes))
    }

    pub(crate) fn check_group_map(&self, bytes: &[u8]) -> Result<(), &'static str> {
        if self.direct_check.is_some() {
            return Err("a group comparison cannot replace direct_check");
        }
        self.group_check
            .as_ref()
            .map_or(Ok(()), |c| c.check_map(bytes))
    }

    // Return the exact reconciled map and report for optional ownership pinning.
    pub(crate) fn require_directory<B: AsRef<[u8]>>(
        &self,
        grants: &Grants,
        inventory: &[u8],
        read: impl FnMut(&Path, DirectoryFile) -> Result<B, &'static str>,
    ) -> Result<Option<(B, B)>, &'static str> {
        let Some(check) = self.direct_check.as_ref().or(self.group_check.as_ref()) else {
            return Ok(None);
        };
        let (map, report) = check.inputs(grants.date, read)?;
        if self.direct_check.is_some() {
            if !self
                .compare_direct_report(grants, inventory, map.as_ref(), report.as_ref())?
                .reconciled()
            {
                return Err(
                    "direct assignments disagree; run `seatwise app ownership PROFILE --saved-direct` to compare the saved evidence",
                );
            }
        } else if !self
            .compare_group_report(grants, inventory, map.as_ref(), report.as_ref())?
            .reconciled()
        {
            return Err(
                "assignment groups disagree; run `seatwise app ownership PROFILE --saved-groups` to compare the saved evidence",
            );
        }
        Ok(Some((map, report)))
    }

    pub(crate) fn compare_saved_direct<B: AsRef<[u8]>>(
        &self,
        grants: &Grants,
        inventory: impl Read,
        read: impl FnMut(&Path, DirectoryFile) -> Result<B, &'static str>,
    ) -> Result<DirectComparison, &'static str> {
        let check = self.direct_check.as_ref().ok_or(
            "no saved direct IdP check; configure it with `seatwise app edit PROFILE` setting 18",
        )?;
        let (map, report) = check.inputs(grants.date, read)?;
        self.compare_direct_report(grants, inventory, map.as_ref(), report.as_ref())
    }

    pub(crate) fn compare_direct_report(
        &self,
        grants: &Grants,
        inventory: impl Read,
        map: &[u8],
        report: &[u8],
    ) -> Result<DirectComparison, &'static str> {
        let policy = self.policy.as_ref().ok_or("expected a mapped policy")?;
        match policy.owner {
            Owner::Entra => grants
                .compare_entra_roles(self.scope(), inventory, policy, grants.date, map, report)
                .map(DirectComparison::Entra),
            Owner::Okta => grants
                .compare_okta_users(self.scope(), inventory, policy, grants.date, map, report)
                .map(DirectComparison::Okta),
            _ => Err("unsupported direct assignment owner"),
        }
    }

    pub(crate) fn compare_saved_groups<B: AsRef<[u8]>>(
        &self,
        grants: &Grants,
        inventory: impl Read,
        read: impl FnMut(&Path, DirectoryFile) -> Result<B, &'static str>,
    ) -> Result<GroupComparison, &'static str> {
        let check = self.group_check.as_ref().ok_or(
            "no saved group check; configure it with `seatwise app edit PROFILE` setting 19",
        )?;
        let (map, report) = check.inputs(grants.date, read)?;
        self.compare_group_report(grants, inventory, map.as_ref(), report.as_ref())
    }

    pub(crate) fn compare_group_report(
        &self,
        grants: &Grants,
        inventory: impl Read,
        map: &[u8],
        report: &[u8],
    ) -> Result<GroupComparison, &'static str> {
        let policy = self.policy.as_ref().ok_or("expected a mapped policy")?;
        match policy.owner {
            Owner::Entra => grants
                .compare_entra_groups(self.scope(), inventory, policy, grants.date, map, report)
                .map(GroupComparison::Entra),
            Owner::Okta => grants
                .compare_okta_groups(self.scope(), inventory, policy, grants.date, map, report)
                .map(GroupComparison::Okta),
            _ => Err("unsupported group assignment owner"),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Page<T> {
    has_more: bool,
    pub(super) value: Vec<T>,
}

// Serde also allows positional arrays for structs. Check the layout separately
// and deserialize the original bytes so repeated field names are still rejected.
pub(super) fn named_pages(raw: &serde_json::Value) -> bool {
    raw["pages"].as_array().is_some_and(|pages| {
        pages.iter().all(|page| {
            page["value"]
                .as_array()
                .is_some_and(|rows| rows.iter().all(|row| row.is_object()))
        })
    })
}

pub(super) fn records<T>(pages: Vec<Page<T>>, total: usize) -> Option<impl Iterator<Item = T>> {
    if pages.is_empty()
        || pages
            .iter()
            .enumerate()
            .any(|(i, p)| p.has_more != (i + 1 < pages.len()))
        || pages.iter().map(|p| p.value.len()).sum::<usize>() != total
    {
        return None;
    }
    Some(pages.into_iter().flat_map(|page| page.value))
}

impl Grants {
    pub(super) fn directory_users(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        route: (Owner, GrantKind),
        authority: &str,
    ) -> Result<Vec<(Finding, &Subject)>, &'static str> {
        let invalid = match route {
            (Owner::Entra, GrantKind::Group) => {
                "reconcile one dedicated Entra group per person, including protected users"
            }
            (Owner::Entra, GrantKind::Direct) => {
                "reconcile one direct Entra directory assignment per person, including protected users"
            }
            (Owner::Okta, GrantKind::Direct) => {
                "reconcile one direct Okta directory assignment per person, including protected users"
            }
            (Owner::Okta, GrantKind::Group) => {
                "reconcile one dedicated Okta group per person, including protected users"
            }
            _ => return Err("unsupported directory assignment comparison"),
        };
        let rows = scope.evaluate(inventory, policy, date, Some(self))?;
        let users = identities(&rows)?;
        if rows.is_empty() || users.len() != rows.len() || !distinct_ids(users.keys()) {
            return Err(invalid);
        }
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(("directory", subject)) = self.bound_grant(&row) else {
                return Err(invalid);
            };
            if row.corroborated_route() != Some(route)
                || subject.authority_id != authority
                || !valid_user_id(&subject.grant_id)
            {
                return Err(invalid);
            }
            result.push((row, subject));
        }
        if !distinct_ids(result.iter().map(|(_, subject)| &subject.user_id)) {
            return Err(invalid);
        }
        Ok(result)
    }
}
