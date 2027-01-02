//! Independent, operator-supplied identity and organization evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::Arc;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::config::valid_figma_id;
use crate::people::{fresh_export, parse_export_date};
use crate::{Config, People, UserEmail};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Extract {
    pub(crate) version: u8,
    pub(crate) org_id: String,
    pub(crate) from: String,
    pub(crate) through: String,
    pub(crate) file_activity: Vec<(String, String)>,
}

pub(crate) const INVALID: &str = "invalid or inconsistent activity evidence; collect a new extract";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileActivity {
    pub(crate) latest: BTreeMap<String, Date>,
    pub(crate) digest: String,
    pub(crate) through: Date,
}

impl FileActivity {
    pub(crate) fn parse(
        config: &Config,
        bytes: &[u8],
        latest_day: Date,
    ) -> Result<Self, &'static str> {
        if bytes.len() > 16 * 1024 * 1024
            || bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{')
        {
            return Err(INVALID);
        }
        let data: Extract = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        let from = parse_export_date(&data.from)?;
        let through = parse_export_date(&data.through)?;
        if data.version != 1
            || config.activity_org_id.as_ref() != Some(&data.org_id)
            || from > through
            || through > latest_day
        {
            return Err(INVALID);
        }
        let mut latest = BTreeMap::new();
        for (id, day) in data.file_activity {
            let day = parse_export_date(&day)?;
            if !valid_figma_id(&id)
                || !(from..=through).contains(&day)
                || latest.insert(id, day).is_some()
            {
                return Err(INVALID);
            }
        }
        Ok(Self {
            latest,
            digest: crate::hex_digest(Sha256::digest(bytes)),
            through,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Directory(Arc<Index>);

#[derive(Debug, Default, PartialEq, Eq)]
struct Index {
    entries: BTreeMap<UserEmail, Entry>,
    ids: BTreeMap<String, UserEmail>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) date: Date,
    pub(crate) department: Option<String>,
    pub(crate) groups: Option<BTreeSet<String>>,
    id: Option<String>,
    verified: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    as_of: String,
    email: String,
    figma_user_id: Option<String>,
    email_verified: bool,
    department: Option<String>,
    groups: Option<String>,
}

/// Directory errors never echo an email, group or raw row.
#[derive(Debug, Error)]
pub enum DirectoryError {
    /// Unreadable, empty or incorrectly headed input.
    #[error(
        "expected a nonempty directory CSV with as_of,email,figma_user_id,email_verified,department,groups"
    )]
    Invalid,
    /// Invalid or duplicate evidence cannot be partially trusted.
    #[error("invalid or duplicate identity or organization data in directory record {0}")]
    Record(usize),
}

pub(crate) fn label(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()
        && text != "-"
        && text.len() <= 255
        && !text.contains(';')
        && !text.chars().any(char::is_control))
    .then(|| text.to_lowercase())
}

impl Config {
    pub(crate) fn with_profile_evidence(
        mut self,
        directory: &[u8],
        activity: Option<&[u8]>,
        date: Date,
    ) -> Result<Self, &'static str> {
        if directory.len() > 64 * 1024 * 1024 {
            return Err("Figma directory exceeds 64 MiB");
        }
        self = self
            .with_directory(directory)
            .map_err(|_| "invalid saved Figma directory")?;
        self.profile_directory_sha256 = Some(Sha256::digest(directory).into());
        if let Some(bytes) = activity {
            let events = FileActivity::parse(&self, bytes, date)?;
            if events.through != date {
                return Err("activity through date must match the People export date");
            }
            if events
                .latest
                .keys()
                .any(|id| !self.directory.0.ids.contains_key(id))
            {
                return Err(
                    "unmatched Figma activity actor; reconcile the extract with the current directory",
                );
            }
            self.activity = Some(events);
        }
        Ok(self)
    }

    // Only opted-in profile sources require complete coverage. Standalone
    // directory evidence can still be partial and yield individual reviews.
    pub(crate) fn check_profile_directory(
        &self,
        people: &People,
        date: Date,
    ) -> Result<(), &'static str> {
        if self.profile_directory_sha256.is_some()
            && (!people.quarantined().is_empty()
                || people.rows().len() != self.directory.len()
                || people
                    .rows()
                    .iter()
                    .any(|row| self.directory.verified_id(&row.email, date).is_none()))
        {
            return Err(
                "match the complete People export with verified Figma IDs on the same UTC date",
            );
        }
        Ok(())
    }

    /// Attach a trusted directory CSV up to 64 MiB to this policy. No other input is read.
    ///
    /// # Errors
    ///
    /// Rejects invalid rows, duplicate normalized emails or repeated Figma IDs.
    pub fn with_directory(mut self, reader: impl Read) -> Result<Self, DirectoryError> {
        let mut csv = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(crate::artifact::evidence_reader(reader));
        let header = csv.headers().map_err(|_| DirectoryError::Invalid)?;
        let fields = [
            "as_of",
            "email",
            "figma_user_id",
            "email_verified",
            "department",
            "groups",
        ];
        if header.len() != fields.len() || !fields.iter().all(|&k| header.iter().any(|s| s == k)) {
            return Err(DirectoryError::Invalid);
        }
        let mut index = Index::default();
        for (n, row) in csv.deserialize::<Row>().enumerate() {
            let invalid = || DirectoryError::Record(n + 2);
            let row = row.map_err(|_| invalid())?;
            let email = UserEmail::parse(&row.email).map_err(|_| invalid())?;
            let date = row.as_of.parse::<Date>().map_err(|_| invalid())?;
            if date.to_string() != row.as_of || index.entries.contains_key(&email) {
                return Err(invalid());
            }
            if let Some(id) = &row.figma_user_id {
                if !valid_figma_id(id) || index.ids.insert(id.clone(), email.clone()).is_some() {
                    return Err(invalid());
                }
            }
            let groups = match row.groups.as_deref() {
                None => None,
                Some("-") => Some(BTreeSet::new()),
                Some(names) => Some(
                    names
                        .split(';')
                        .map(label)
                        .collect::<Option<_>>()
                        .ok_or_else(invalid)?,
                ),
            };
            let department = row
                .department
                .as_deref()
                .map(|v| label(v).ok_or_else(invalid))
                .transpose()?;
            index.entries.insert(
                email,
                Entry {
                    date,
                    department,
                    groups,
                    id: row.figma_user_id,
                    verified: row.email_verified,
                },
            );
        }
        if index.entries.is_empty() {
            return Err(DirectoryError::Invalid);
        }
        self.directory = Directory(Arc::new(index));
        Ok(self)
    }
}

impl Directory {
    pub(crate) fn len(&self) -> usize {
        self.0.entries.len()
    }

    pub(crate) fn verified_id(&self, email: &UserEmail, date: Date) -> Option<&str> {
        self.entry(email, date)
            .filter(|e| e.verified)?
            .id
            .as_deref()
    }

    pub(crate) fn entry(&self, email: &UserEmail, date: Date) -> Option<&Entry> {
        self.0.entries.get(email).filter(|e| e.date == date)
    }

    #[cfg(feature = "cli")]
    pub(crate) fn confirms(
        &self,
        email: &UserEmail,
        id: &str,
        scim: Option<bool>,
        today: Date,
    ) -> bool {
        scim != Some(false)
            && (scim == Some(true) || self.0.entries.contains_key(email))
            && self.consistent_with(email, id, today)
    }

    // Absence is not corroboration. Only enforce the bindings present in this export.
    pub(crate) fn consistent_with(&self, email: &UserEmail, id: &str, today: Date) -> bool {
        if self.0.ids.get(id).is_some_and(|bound| bound != email) {
            return false;
        }
        match self.0.entries.get(email) {
            None => true,
            Some(entry) => {
                entry.verified && fresh_export(entry.date, today) && entry.id.as_deref() == Some(id)
            }
        }
    }

    pub(crate) fn evidence(&self) -> impl Iterator<Item = impl serde::Serialize + '_> {
        self.0.entries.iter().map(|(email, entry)| {
            (
                email.as_str(),
                entry.date.to_string(),
                &entry.id,
                entry.verified,
                &entry.department,
                &entry.groups,
            )
        })
    }
}
