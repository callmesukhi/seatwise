//! A direct membership, an effective app role grant, and a SCIM seat are
//! separate observations. Any one of them can lag behind the others.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::{Error, Graph, Result};
use super::mapping::{Grant, Mapping, ROLE_FIELDS, RoleAssignment};
use crate::config::ObjectId;
use crate::figma::{Block, Inventory};
use crate::{Seat, SeatChange, UserEmail};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Assignment {
    #[serde(rename = "entra_user_id")]
    pub(crate) user_id: ObjectId,
    pub(crate) source: Grant,
    pub(crate) destination: Grant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Position {
    Source,
    Both,
    Destination,
}

impl Assignment {
    pub(super) fn matches(&self, mapping: &Mapping) -> bool {
        self.source.seat != self.destination.seat
            && mapping.grant(self.source.seat) == &self.source
            && mapping.grant(self.destination.seat) == &self.destination
    }

    fn position(&self, seats: &[Seat]) -> Option<Position> {
        let source = self.source.seat;
        let destination = self.destination.seat;
        match seats {
            [seat] if *seat == source => Some(Position::Source),
            [seat] if *seat == destination => Some(Position::Destination),
            [_, _] if seats.contains(&source) && seats.contains(&destination) => {
                Some(Position::Both)
            }
            _ => None,
        }
    }
}

const USER_FIELDS: &str =
    "$select=id,mail,userPrincipalName,accountEnabled,userType,externalUserState";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: ObjectId,
    mail: Option<String>,
    user_principal_name: Option<String>,
    account_enabled: Option<bool>,
    user_type: Option<String>,
    external_user_state: Value,
}

impl User {
    fn email(&self) -> Option<UserEmail> {
        let mail = UserEmail::parse(self.mail.as_deref()?).ok()?;
        let upn = UserEmail::parse(self.user_principal_name.as_deref()?).ok()?;
        (self.account_enabled == Some(true)
            && self.user_type.as_deref() == Some("Member")
            && self.external_user_state.is_null()
            && mail == upn)
            .then_some(mail)
    }
}

pub(super) struct Roster {
    by_user: BTreeMap<ObjectId, Vec<(Seat, User)>>,
    by_figma: BTreeMap<String, ObjectId>,
}

impl Roster {
    pub(super) fn owner(
        &self,
        mapping: &Mapping,
        figma_id: &str,
        change: &SeatChange,
        seat: Seat,
    ) -> std::result::Result<Assignment, Block> {
        let link = Block::Assignment("missing or invalid Figma externalId for this Entra member");
        let id = self.by_figma.get(figma_id).ok_or(link)?;
        let membership = Block::Assignment("missing or conflicting Entra seat memberships");
        let Some([(actual, user)]) = self.by_user.get(id).map(Vec::as_slice) else {
            return Err(membership);
        };
        if user.email().as_ref() != Some(change.user()) {
            return Err(Block::Assignment(
                "not an enabled Entra member with matching email and UPN",
            ));
        }
        if *actual != seat {
            return Err(Block::Assignment("Entra group and Figma seat disagree"));
        }
        Ok(Assignment {
            user_id: id.clone(),
            source: mapping.grant(change.current()).clone(),
            destination: mapping.grant(change.target()).clone(),
        })
    }
}

#[derive(Deserialize)]
struct Membership {
    id: ObjectId,
    #[serde(rename = "@odata.type")]
    kind: String,
}

impl Graph<'_> {
    pub(super) fn roster(&self, mapping: &Mapping, live: &Inventory) -> Result<Roster> {
        let mut by_figma = BTreeMap::new();
        let mut links = BTreeSet::new();
        for account in live.values() {
            if let Some(id) = account
                .external_id
                .clone()
                .and_then(|s| ObjectId::try_from(s).ok())
            {
                if !links.insert(id.clone()) {
                    return Err(Error::Duplicate);
                }
                by_figma.insert(account.id.clone(), id);
            }
        }
        let mut by_user = BTreeMap::<_, Vec<_>>::new();
        let mut emails = BTreeMap::new();
        for grant in &mapping.grants {
            let path = format!(
                "groups/{}/members/microsoft.graph.user?{USER_FIELDS}&$count=true",
                grant.group_id
            );
            for user in self.list::<User>(&path)? {
                for address in [&user.mail, &user.user_principal_name]
                    .into_iter()
                    .flatten()
                {
                    if let Ok(email) = UserEmail::parse(address) {
                        if emails
                            .insert(email, user.id.clone())
                            .is_some_and(|id| id != user.id)
                        {
                            return Err(Error::Duplicate);
                        }
                    }
                }
                by_user
                    .entry(user.id.clone())
                    .or_default()
                    .push((grant.seat, user));
            }
        }
        Ok(Roster { by_user, by_figma })
    }

    // This endpoint includes group-derived grants. Never count a direct user
    // assignment (even for the same role) as evidence of a group grant.
    pub(super) fn grants(&self, assignment: &Assignment) -> Result<Position> {
        let app = self.settings.service_principal_id();
        let path = format!(
            "users/{}/appRoleAssignments?$filter=resourceId%20eq%20{app}&{ROLE_FIELDS}&$count=true",
            assignment.user_id
        );
        let mut seats = Vec::new();
        for row in self.list::<RoleAssignment>(&path)? {
            let grant = [&assignment.source, &assignment.destination]
                .into_iter()
                .find(|g| row.matches(app, g))
                .ok_or(Error::Grants)?;
            seats.push(grant.seat);
        }
        assignment.position(&seats).ok_or(Error::Grants)
    }

    pub(super) fn user(&self, id: &ObjectId) -> Result<UserEmail> {
        let user: User = self.get(&format!("users/{id}?{USER_FIELDS}"))?;
        if user.id != *id {
            return Err(Error::Identity);
        }
        user.email().ok_or(Error::Identity)
    }

    // Read direct (not transitive) edges independently of the eventually
    // consistent app role query, including any unexpected third seat group.
    pub(super) fn memberships(
        &self,
        assignment: &Assignment,
        mapping: &Mapping,
    ) -> Result<Position> {
        let id = &assignment.user_id;
        let mut seats = Vec::new();
        for member in self.list::<Membership>(&format!("users/{id}/memberOf?$select=id"))? {
            if let Some(grant) = mapping.grants.iter().find(|g| g.group_id == member.id) {
                if member.kind != "#microsoft.graph.group" {
                    return Err(Error::Membership);
                }
                seats.push(grant.seat);
            }
        }
        assignment.position(&seats).ok_or(Error::Membership)
    }
}
