//! Reconcile independent app group, membership and downstream account observations.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use jiff::civil::Date;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    AppUser, Export, GrantKind, Grants, MAPPING, Mapping, Owner, Policy, Scope, attribute, direct,
    distinct_ids, valid_okta_id,
};

const INVALID: &str = "expected a complete, minimized okta_groups v1 export";
const GROUP: &str = "check dedicated static Okta groups, sole app assignment and active members";
const USERS: &str = "reconcile Okta group members and synchronized app users before comparison";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    kind: String,
    version: u8,
    as_of: String,
    domain: String,
    app_id: String,
    users: Export,
    complete: bool,
    total: usize,
    pages: Vec<direct::Page<Assignment>>,
    groups: Vec<Group>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    id: String,
    priority: u32,
    #[serde(deserialize_with = "attribute")]
    profile: (String, String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    apps: Vec<String>,
    roles: Vec<IgnoredAny>,
    rules: Vec<IgnoredAny>,
    push_mappings: Vec<IgnoredAny>,
    dedicated: bool,
    complete: bool,
    total: usize,
    pages: Vec<direct::Page<Member>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    status: String,
    rules: Vec<IgnoredAny>,
}

/// Disjoint user counts, including protected users, and separate group ID counts.
#[derive(Debug, Default, Serialize)]
pub struct OktaGroupComparison {
    /// Same Okta user, downstream account, group and tier.
    pub matched: usize,
    /// The downstream application account changed, regardless of group or tier.
    pub different_account: usize,
    /// Same linked account but another assignment group, regardless of tier.
    pub different_group: usize,
    /// Same account and group but a different mapped profile value.
    pub different_tier: usize,
    /// Expected users absent from the Okta report.
    pub missing: usize,
    /// Okta users absent from the reconciled inventory.
    pub unexpected: usize,
    /// Expected assignment groups absent from Okta.
    pub missing_groups: usize,
    /// Additional Okta assignment groups, even if empty.
    pub unexpected_groups: usize,
}

impl OktaGroupComparison {
    /// All supplied assignments and links agree. This does not authorize a change.
    pub fn reconciled(&self) -> bool {
        self.matched > 0
            && self.different_account == 0
            && self.different_group == 0
            && self.different_tier == 0
            && self.missing == 0
            && self.unexpected == 0
            && self.missing_groups == 0
            && self.unexpected_groups == 0
    }
}

impl Report {
    fn parse(bytes: &[u8], map: &Mapping, date: Date) -> Result<Self, &'static str> {
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if !Export::named(&raw["users"])
            || !direct::named_pages(&raw)
            || !raw["groups"]
                .as_array()
                .is_some_and(|groups| groups.iter().all(direct::named_pages))
        {
            return Err(INVALID);
        }
        drop(raw);
        let report: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if report.kind != "okta_groups"
            || report.version != 1
            || report.as_of != date.to_string()
            || report.domain != map.domain
            || report.app_id != map.app_id
            || !report.complete
            || report.pages.iter().any(|page| page.value.len() > 200)
        {
            return Err(INVALID);
        }
        Ok(report)
    }
}

impl Grants {
    /// Compare dedicated Okta groups, member IDs and synchronized app users with
    /// the full directory and application inventory. Independently verify the
    /// profile mapping, source, dependency coverage and date. No live checks.
    pub fn compare_okta_groups(
        &self,
        scope: Scope<'_>,
        inventory: impl Read,
        policy: &Policy,
        date: Date,
        mapping_toml: &[u8],
        report_json: &[u8],
    ) -> Result<OktaGroupComparison, &'static str> {
        if mapping_toml.len() > 1024 * 1024 || report_json.len() > 16 * 1024 * 1024 {
            return Err("maximum Okta profile map 1 MiB and report 16 MiB");
        }
        let map = Mapping::parse(mapping_toml, scope, Some(policy))?;
        let rows = self.directory_users(
            scope,
            inventory,
            policy,
            date,
            (Owner::Okta, GrantKind::Group),
            &map.domain,
        )?;
        let mut tiers = BTreeMap::new();
        for (row, subject) in &rows {
            if !valid_okta_id(&subject.user_id, "00u")
                || !valid_okta_id(&subject.grant_id, "00g")
                || !map.tiers.contains_key(&row.license)
                || tiers
                    .insert(&row.license, &subject.grant_id)
                    .is_some_and(|prior| prior != &subject.grant_id)
            {
                return Err("expected Okta user IDs and one Okta group ID per directory tier");
            }
        }
        if !distinct_ids(tiers.values()) {
            return Err(GROUP);
        }
        let expected: BTreeSet<_> = tiers.into_values().collect();
        let Observed {
            assignments,
            mut users,
            members,
        } = Observed::read(report_json, &map, date)?;
        let observed: BTreeSet<_> = assignments.keys().collect();
        let mut result = OktaGroupComparison {
            missing_groups: expected.difference(&observed).count(),
            unexpected_groups: observed.difference(&expected).count(),
            ..OktaGroupComparison::default()
        };
        for (row, subject) in rows {
            match users.remove(&subject.user_id) {
                None => result.missing += 1,
                Some(u) if Some(&u.external_id) != row.user_id.as_ref() => {
                    result.different_account += 1
                }
                Some(_) if members[&subject.user_id] != subject.grant_id => {
                    result.different_group += 1
                }
                Some(u) if u.profile.1 != map.tiers[&row.license] => result.different_tier += 1,
                Some(_) => result.matched += 1,
            }
        }
        result.unexpected = users.len();
        Ok(result)
    }
}

pub(super) struct Observed {
    pub assignments: BTreeMap<String, (String, u32)>,
    pub users: BTreeMap<String, AppUser>,
    pub members: BTreeMap<String, String>,
}

impl Observed {
    pub(super) fn read(bytes: &[u8], map: &Mapping, date: Date) -> Result<Self, &'static str> {
        let report = Report::parse(bytes, map, date)?;
        let users = report.users.users(map, date, "GROUP")?;
        let mut assignments = BTreeMap::new();
        let mut priorities = BTreeSet::new();
        let values: BTreeSet<_> = map.tiers.values().collect();
        for assignment in direct::records(report.pages, report.total).ok_or(INVALID)? {
            let (attribute, value) = assignment.profile;
            if attribute != map.attribute || !values.contains(&value) {
                return Err(MAPPING);
            }
            if !valid_okta_id(&assignment.id, "00g")
                || !priorities.insert(assignment.priority)
                || assignments
                    .insert(assignment.id, (value, assignment.priority))
                    .is_some()
            {
                return Err(INVALID);
            }
        }
        if !distinct_ids(assignments.keys()) {
            return Err(INVALID);
        }
        // Overlap would make the effective profile priority-dependent. Require
        // one unambiguous group and one independently linked app user instead.
        let mut members = BTreeMap::new();
        let mut checked = BTreeSet::new();
        for group in report.groups {
            let (tier, _) = assignments.get(&group.id).ok_or(INVALID)?;
            if !checked.insert(group.id.clone())
                || !group.complete
                || !group.dedicated
                || group.kind != "OKTA_GROUP"
                || !matches!(group.apps.as_slice(), [only] if only == &map.app_id)
                || !group.roles.is_empty()
                || !group.rules.is_empty()
                || !group.push_mappings.is_empty()
                || group.pages.iter().any(|page| page.value.len() > 200)
            {
                return Err(GROUP);
            }
            for member in direct::records(group.pages, group.total).ok_or(INVALID)? {
                let user = users.get(&member.id).ok_or(USERS)?;
                if member.status != "ACTIVE"
                    || !member.rules.is_empty()
                    || user.profile.1 != *tier
                    || members.insert(member.id, group.id.clone()).is_some()
                {
                    return Err(USERS);
                }
            }
        }
        if checked.len() != assignments.len() || members.len() != users.len() {
            return Err(USERS);
        }
        Ok(Self {
            assignments,
            users,
            members,
        })
    }
}
