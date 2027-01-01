//! Shared checks for independent, paged exports of personal app assignments.

use std::io::Read;

use jiff::civil::Date;
use serde::Deserialize;

use super::{
    Finding, GrantKind, Grants, Owner, Policy, Scope, Subject, distinct_ids, valid_user_id,
};
use crate::apps::collector::identities;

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
    pub(super) fn direct_users(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        owner: Owner,
        authority: &str,
    ) -> Result<Vec<(Finding, &Subject)>, &'static str> {
        let invalid = match owner {
            Owner::Entra => {
                "reconcile one direct Entra directory assignment per person, including protected users"
            }
            Owner::Okta => {
                "reconcile one direct Okta directory assignment per person, including protected users"
            }
            _ => return Err("unsupported direct assignment comparison"),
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
            if row.corroborated_route() != Some((owner, GrantKind::Direct))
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
