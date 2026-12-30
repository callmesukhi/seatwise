//! Figma's assignment-group contract, not Okta Group Push.
//! <https://help.figma.com/hc/en-us/articles/22773906477591>

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use super::api::{Api, Error, Result};
use super::{Assignment, Change};
use crate::config::{OktaGroups, valid_okta_id};
use crate::figma::Block;
use crate::{Seat, SeatChange, UserEmail};

pub(crate) struct Mapping {
    pub(crate) seat: Seat,
    pub(crate) id: String,
    pub(crate) priority: u32,
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Application {
    id: String,
    status: String,
    sign_on_mode: String,
    #[serde(default)]
    features: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Group {
    id: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct AppGroup {
    id: String,
    priority: u32,
    profile: BTreeMap<String, Value>,
    #[serde(rename = "_embedded")]
    embedded: EmbeddedGroup,
}

#[derive(Deserialize)]
struct EmbeddedGroup {
    group: Group,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushMapping {
    source_group_id: String,
}

// Conditions can use a seat group to grant access elsewhere. Check both
// group lists and quoted ID literals in Okta expressions, without evaluating them.
fn references_group(condition: &Value, ids: &BTreeSet<String>) -> bool {
    match condition {
        Value::String(text) => text.split(['"', '\'']).any(|part| ids.contains(part)),
        Value::Array(items) => items.iter().any(|item| references_group(item, ids)),
        Value::Object(fields) => fields.values().any(|value| references_group(value, ids)),
        _ => false,
    }
}

impl Api<'_> {
    pub(crate) fn discover(&self) -> Result<Vec<Mapping>> {
        let app = self.settings.app_id();
        // Use the instance's enabled features. The separate Application
        // Features endpoint supports only a subset of apps, not Figma.
        let instance: Application = self.get(&format!("apps/{app}"))?;
        if instance.id != app
            || instance.status != "ACTIVE"
            || instance.sign_on_mode != "SAML_2_0"
            || !instance.features.contains("PUSH_NEW_USERS")
            || !instance.features.contains("PUSH_PROFILE_UPDATES")
        {
            return Err(Error::Provisioning);
        }
        let mut assignments: Vec<AppGroup> =
            self.list(&format!("apps/{app}/groups?expand=group&limit=200"))?;
        assignments.sort_by_key(|a| a.priority);
        if assignments.len() != Seat::ALL.len()
            || assignments
                .windows(2)
                .any(|w| w[0].priority == w[1].priority)
        {
            return Err(Error::Assignments);
        }
        let mut ids = BTreeSet::new();
        let mut mapping = Vec::new();
        for (assignment, seat) in assignments.into_iter().zip(Seat::ALL.into_iter().rev()) {
            let group = assignment.embedded.group;
            // Additional group-profile attributes could change access beyond a seat.
            if group.kind != "OKTA_GROUP"
                || !valid_okta_id(&group.id, "00g")
                || assignment.id != group.id
                || !ids.insert(group.id.clone())
                || assignment.profile.len() != 1
                || assignment.profile.get("seatType").and_then(Value::as_str) != Some(seat.as_str())
            {
                return Err(Error::Assignments);
            }
            mapping.push(Mapping {
                seat,
                id: group.id,
                priority: assignment.priority,
            });
        }
        self.check_ownership(&ids)?;
        Ok(mapping)
    }

    fn check_ownership(&self, ids: &BTreeSet<String>) -> Result<()> {
        let app = self.settings.app_id();
        // OKTA_GROUP alone does not mean static. Even inactive rules can
        // leave inherited memberships or be enabled again.
        for rule in self.list::<Value>("groups/rules?limit=200")? {
            let conditions = &rule["conditions"];
            if !conditions.is_object() {
                return Err(Error::Invalid);
            }
            if references_group(conditions, ids) {
                return Err(Error::Ownership);
            }
            let targets = rule["actions"]["assignUserToGroups"]["groupIds"]
                .as_array()
                .ok_or(Error::Invalid)?;
            for id in targets {
                if ids.contains(id.as_str().ok_or(Error::Invalid)?) {
                    return Err(Error::Ownership);
                }
            }
        }
        // Group Push can separately grant workspace or billing group access.
        let path = format!("apps/{app}/group-push/mappings?limit=200");
        for push in self.list::<PushMapping>(&path)? {
            if ids.contains(&push.source_group_id) {
                return Err(Error::Ownership);
            }
        }
        for id in ids {
            let apps: Vec<Id> = self.list(&format!("groups/{id}/apps?limit=200"))?;
            if !matches!(apps.as_slice(), [only] if only.id == app)
                || !self
                    .list::<serde::de::IgnoredAny>(&format!("groups/{id}/roles"))?
                    .is_empty()
            {
                return Err(Error::Ownership);
            }
        }
        Ok(())
    }

    pub(super) fn check_mapping(&self, groups: &OktaGroups) -> Result<()> {
        if self
            .discover()?
            .iter()
            .any(|row| groups.id(row.seat) != row.id)
        {
            return Err(Error::Mapping);
        }
        Ok(())
    }

    // Check how this specific edge is managed, not just the rules visible
    // in the org inventory. A rule-controlled membership isn't ours to move.
    pub(super) fn check_membership(&self, group: &str, user: &str) -> Result<()> {
        let path = format!("groups/{group}/users/{user}/group-rules");
        if !self.list::<serde::de::IgnoredAny>(&path)?.is_empty() {
            return Err(Error::Ownership);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppUser {
    id: String,
    external_id: Option<String>,
    scope: Option<String>,
    status: Option<String>,
    sync_state: Option<String>,
    credentials: Option<Credentials>,
    profile: Option<AppProfile>,
    #[serde(rename = "_embedded")]
    embedded: Option<EmbeddedUser>,
}

#[derive(Deserialize)]
struct Credentials {
    #[serde(rename = "userName")]
    username: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppProfile {
    seat_type: Option<String>,
    figma_admin: Option<bool>,
    email: Option<String>,
}

#[derive(Deserialize)]
struct EmbeddedUser {
    user: User,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    status: String,
    transitioning_to_status: Option<String>,
    profile: Profile,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    email: Option<String>,
    email_verified: Option<bool>,
}

struct Effective {
    seat: Seat,
    synced: bool,
}

impl AppUser {
    fn username(&self) -> Option<UserEmail> {
        UserEmail::parse(self.credentials.as_ref()?.username.as_deref()?).ok()
    }

    fn checked(&self, id: &str, email: &UserEmail) -> std::result::Result<Effective, Block> {
        let identity = Block::Assignment("unconfirmed Okta identity or Figma link");
        let user = &self.embedded.as_ref().ok_or(identity)?.user;
        let profile = self.profile.as_ref().ok_or(identity)?;
        if self.external_id.as_deref() != Some(id)
            || self.id != user.id
            || self.username().as_ref() != Some(email)
            || user.profile.email_verified == Some(false)
            || UserEmail::parse(user.profile.email.as_deref().ok_or(identity)?).as_ref()
                != Ok(email)
            || profile
                .email
                .as_deref()
                .is_some_and(|s| UserEmail::parse(s).as_ref() != Ok(email))
        {
            return Err(identity);
        }
        if user.status != "ACTIVE"
            || user.transitioning_to_status.is_some()
            || !matches!(self.status.as_deref(), Some("ACTIVE" | "PROVISIONED"))
            || self.scope.as_deref() != Some("GROUP")
            || profile.figma_admin == Some(true)
        {
            return Err(Block::Assignment(
                "not an active, group-assigned Okta app user",
            ));
        }
        let synced = match self.sync_state.as_deref() {
            Some("SYNCHRONIZED") => true,
            Some("SYNCING" | "OUT_OF_SYNC") => false,
            _ => {
                return Err(Block::Assignment(
                    "Okta provisioning disabled, failed or unknown",
                ));
            }
        };
        let seat = Seat::ALL
            .into_iter()
            .find(|s| Some(s.as_str()) == profile.seat_type.as_deref())
            .ok_or(Block::Assignment("unknown Okta app seat"))?;
        Ok(Effective { seat, synced })
    }
}

pub(super) struct Inventory {
    by_figma_id: BTreeMap<String, AppUser>,
    memberships: BTreeMap<String, Vec<Seat>>,
}

impl Inventory {
    pub(super) fn owner(
        &self,
        groups: &OktaGroups,
        id: &str,
        change: &SeatChange,
        seat: Seat,
    ) -> std::result::Result<Assignment, Block> {
        let user = self.by_figma_id.get(id).ok_or(Block::Assignment(
            "no Okta app user linked to this Figma ID",
        ))?;
        let effective = user.checked(id, change.user())?;
        if !effective.synced || effective.seat != seat {
            return Err(Block::Assignment(
                "Okta and Figma seats are not synchronized",
            ));
        }
        if self.memberships.get(&user.id).map(Vec::as_slice) != Some(&[seat][..]) {
            return Err(Block::Assignment(
                "missing or conflicting Okta seat memberships",
            ));
        }
        Ok(Assignment {
            user_id: user.id.clone(),
            source: groups.id(change.current()).to_owned(),
            destination: groups.id(change.target()).to_owned(),
        })
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum Membership {
    Source,
    Both,
    Destination,
}

pub(super) struct State {
    pub(super) email: UserEmail,
    pub(super) membership: Membership,
    pub(super) seat: Seat,
    pub(super) synced: bool,
}

impl Api<'_> {
    pub(super) fn inventory(&self, groups: &OktaGroups) -> Result<Inventory> {
        self.check_mapping(groups)?;
        let mut by_figma_id = BTreeMap::new();
        let mut ids = BTreeSet::new();
        let mut emails = BTreeMap::new();
        let path = format!(
            "apps/{}/users?expand=user&limit=200",
            self.settings.app_id()
        );
        for user in self.list::<AppUser>(&path)? {
            if !valid_okta_id(&user.id, "00u") {
                return Err(Error::Invalid);
            }
            if !ids.insert(user.id.clone()) {
                return Err(Error::Duplicate);
            }
            let primary = user
                .embedded
                .as_ref()
                .and_then(|e| e.user.profile.email.as_deref())
                .and_then(|s| UserEmail::parse(s).ok());
            let app_email = user
                .profile
                .as_ref()
                .and_then(|p| p.email.as_deref())
                .and_then(|s| UserEmail::parse(s).ok());
            for email in [user.username(), primary, app_email].into_iter().flatten() {
                if emails
                    .insert(email, user.id.clone())
                    .is_some_and(|id| id != user.id)
                {
                    return Err(Error::Duplicate);
                }
            }
            if let Some(id) = user.external_id.as_ref().filter(|id| !id.is_empty()) {
                if by_figma_id.insert(id.clone(), user).is_some() {
                    return Err(Error::Duplicate);
                }
            }
        }
        let mut memberships = BTreeMap::<String, Vec<Seat>>::new();
        for seat in Seat::ALL {
            let path = format!("groups/{}/users?limit=200", groups.id(seat));
            for user in self.list::<Id>(&path)? {
                if !valid_okta_id(&user.id, "00u") {
                    return Err(Error::Invalid);
                }
                memberships.entry(user.id).or_default().push(seat);
            }
        }
        Ok(Inventory {
            by_figma_id,
            memberships,
        })
    }

    // Inventory pages can be stale. Read the individual assignment and the
    // user's actual groups again at each stage of a transition.
    pub(super) fn current(&self, groups: &OktaGroups, candidate: &Change) -> Result<State> {
        self.observe(
            groups,
            &candidate.assignment,
            candidate.user_id(),
            Some(candidate.change.user()),
        )
    }

    pub(super) fn observe(
        &self,
        groups: &OktaGroups,
        assignment: &Assignment,
        figma_id: &str,
        expected_email: Option<&UserEmail>,
    ) -> Result<State> {
        let id = &assignment.user_id;
        let user: AppUser = self.get(&format!(
            "apps/{}/users/{id}?expand=user",
            self.settings.app_id()
        ))?;
        let email = user.username().ok_or(Error::Changed)?;
        if user.id != *id || expected_email.is_some_and(|expected| expected != &email) {
            return Err(Error::Changed);
        }
        let effective = user.checked(figma_id, &email).map_err(|_| Error::Changed)?;
        let mut assigned = BTreeSet::new();
        for group in self.list::<Group>(&format!("users/{id}/groups?limit=200"))? {
            if Seat::ALL.iter().any(|seat| groups.id(*seat) == group.id)
                && (group.kind != "OKTA_GROUP" || !assigned.insert(group.id))
            {
                return Err(Error::Changed);
            }
        }
        let source = assigned.contains(&assignment.source);
        let destination = assigned.contains(&assignment.destination);
        let membership = match (source, destination, assigned.len()) {
            (true, false, 1) => Membership::Source,
            (true, true, 2) => Membership::Both,
            (false, true, 1) => Membership::Destination,
            _ => return Err(Error::Changed),
        };
        Ok(State {
            email,
            membership,
            seat: effective.seat,
            synced: effective.synced,
        })
    }
}
