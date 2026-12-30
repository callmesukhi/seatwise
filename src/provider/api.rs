//! Bounded, GET-only directory readers. Only validated IDs enter paths;
//! never follow a link, including pagination links, from an API response.

use std::collections::BTreeSet;

use serde::{Deserialize, de::DeserializeOwned};
use ureq::{Agent, http::HeaderValue};

use super::{Control, Error, Group, Membership, Origin, SeatGroups, Source, User};
use crate::config::{Connection, ProviderKind};
use crate::{UserEmail, http};

pub(crate) struct Api<'a> {
    kind: ProviderKind,
    settings: &'a Connection,
    base: String,
    auth: HeaderValue,
    pub(super) agent: Agent,
}

impl<'a> Api<'a> {
    pub(crate) fn new(
        kind: ProviderKind,
        settings: &'a Connection,
        token: &str,
    ) -> Result<Self, Error> {
        let base = settings.endpoint(kind).ok_or(Error::Invalid)?;
        let auth = if kind == ProviderKind::JumpCloud {
            if !http::valid_token(token) {
                return Err(Error::Token);
            }
            let mut value = HeaderValue::from_str(token).map_err(|_| Error::Token)?;
            value.set_sensitive(true);
            value
        } else {
            http::authorization("Bearer", token).ok_or(Error::Token)?
        };
        Ok(Self {
            kind,
            settings,
            base,
            auth,
            agent: http::agent(),
        })
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let request = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache, no-store");
        let request = if self.kind == ProviderKind::JumpCloud {
            request
                .header("x-api-key", self.auth.clone())
                .header("x-org-id", self.settings.directory_id())
        } else {
            request.header("Authorization", self.auth.clone())
        };
        let response = request.call().map_err(|_| Error::Transport)?;
        if response.status() != 200 {
            return Err(Error::Status(response.status().as_u16()));
        }
        http::read_json(response).map_err(|_| Error::Invalid)
    }

    fn membership<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        // A missing membership page is not evidence that the account was missing.
        self.get(path).map_err(|e| match e {
            Error::Status(404) => Error::Invalid,
            e => e,
        })
    }
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

impl Source for Api<'_> {
    fn group(&self, id: &str) -> Result<Group, Error> {
        if !self.kind.valid_object(id) {
            return Err(Error::Invalid);
        }
        match self.kind {
            ProviderKind::OneLogin => {
                #[derive(Deserialize)]
                struct Role {
                    id: u64,
                    name: String,
                }
                let role: Role = self.get(&format!("/roles/{id}"))?;
                Ok(Group {
                    id: role.id.to_string(),
                    name: role.name,
                    control: Control::Unknown,
                })
            }
            ProviderKind::JumpCloud => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct UserGroup {
                    id: String,
                    name: String,
                    organization_object_id: String,
                    r#type: String,
                    membership_method: Option<String>,
                }
                let g: UserGroup = self.get(&format!("/v2/usergroups/{id}"))?;
                if g.organization_object_id != self.settings.directory_id()
                    || g.r#type != "user_group"
                {
                    return Err(Error::Invalid);
                }
                let control = match g.membership_method.as_deref() {
                    Some("STATIC") => Control::Static,
                    Some("DYNAMIC_AUTOMATED" | "DYNAMIC_REVIEW_REQUIRED") => Control::Dynamic,
                    _ => Control::Unknown,
                };
                Ok(Group {
                    id: g.id,
                    name: g.name,
                    control,
                })
            }
            ProviderKind::PingOne => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct PingGroup {
                    id: String,
                    name: String,
                    environment: Id,
                    user_filter: Option<String>,
                    source_type: Option<String>,
                    source_id: Option<String>,
                    external_id: Option<String>,
                    is_admin: Option<bool>,
                }
                let g: PingGroup = self.get(&format!("/groups/{id}"))?;
                if g.environment.id != self.settings.directory_id() || g.is_admin == Some(true) {
                    return Err(Error::Invalid);
                }
                let control = if g.source_type.is_some()
                    || g.source_id.is_some()
                    || g.external_id.is_some()
                {
                    Control::External
                } else if g.user_filter.is_some() {
                    Control::Dynamic
                } else if g.is_admin == Some(false) {
                    Control::Static
                } else {
                    Control::Unknown
                };
                Ok(Group {
                    id: g.id,
                    name: g.name,
                    control,
                })
            }
            ProviderKind::Google | ProviderKind::Keycloak => {
                #[derive(Deserialize)]
                struct DirectoryGroup {
                    id: String,
                    name: String,
                }
                let g: DirectoryGroup = self.get(&format!("/groups/{id}"))?;
                Ok(Group {
                    id: g.id,
                    name: g.name,
                    control: Control::Unknown,
                })
            }
            ProviderKind::Custom => Err(Error::Invalid),
        }
    }

    fn user(&self, id: &str, groups: &SeatGroups) -> Result<Option<User>, Error> {
        if !self.kind.valid_object(id) {
            return Ok(None);
        }
        let result = match self.kind {
            ProviderKind::Google => self.google(id, groups),
            ProviderKind::OneLogin => self.onelogin(id),
            ProviderKind::JumpCloud => self.jumpcloud(id),
            ProviderKind::PingOne => self.pingone(id, groups),
            ProviderKind::Keycloak => self.keycloak(id),
            ProviderKind::Custom => return Err(Error::Invalid),
        };
        match result {
            Err(Error::Status(404)) => Ok(None),
            other => other.map(Some),
        }
    }
}

impl Api<'_> {
    fn google(&self, id: &str, groups: &SeatGroups) -> Result<User, Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Account {
            id: String,
            customer_id: String,
            primary_email: String,
            suspended: bool,
            archived: bool,
        }
        #[derive(Deserialize)]
        struct Check {
            #[serde(rename = "isMember")]
            member: bool,
        }
        #[derive(Deserialize)]
        struct Member {
            id: String,
            email: String,
            role: String,
            r#type: String,
            status: String,
        }
        let u: Account = self.get(&format!(
            "/users/{id}?fields=id,customerId,primaryEmail,suspended,archived"
        ))?;
        if u.customer_id != self.settings.directory_id() || u.id != id {
            return Err(Error::Invalid);
        }
        let mut memberships = Vec::new();
        for (_, group) in groups.iter() {
            // hasMember includes nested membership. A missing direct member
            // after a positive result must not be treated as no assignment.
            let check: Check = self.membership(&format!("/groups/{group}/hasMember/{id}"))?;
            if !check.member {
                continue;
            }
            let origin = match self.get::<Member>(&format!("/groups/{group}/members/{id}")) {
                Err(Error::Status(404)) => Origin::Indirect,
                Err(e) => return Err(e),
                Ok(m) => {
                    if m.id != id
                        || m.r#type != "USER"
                        || m.status != "ACTIVE"
                        || UserEmail::parse(&m.email).map_err(|_| Error::Invalid)?
                            != UserEmail::parse(&u.primary_email).map_err(|_| Error::Invalid)?
                    {
                        return Err(Error::Invalid);
                    }
                    match m.role.as_str() {
                        "MEMBER" => Origin::Direct,
                        "OWNER" | "MANAGER" => Origin::Privileged,
                        _ => return Err(Error::Invalid),
                    }
                }
            };
            memberships.push(Membership {
                group_id: group.into(),
                origin,
            });
        }
        Ok(User {
            id: u.id,
            email: u.primary_email,
            email_verified: None,
            active: !u.suspended && !u.archived,
            memberships,
        })
    }

    fn onelogin(&self, id: &str) -> Result<User, Error> {
        #[derive(Deserialize)]
        struct Account {
            id: u64,
            email: String,
            status: u32,
            state: u32,
            role_ids: Vec<u64>,
        }
        let u: Account = self.get(&format!("/users/{id}"))?;
        // OneLogin's group_id is not an application assignment role.
        let memberships = u
            .role_ids
            .into_iter()
            .map(|role| Membership {
                group_id: role.to_string(),
                origin: Origin::Unknown,
            })
            .collect();
        Ok(User {
            id: u.id.to_string(),
            email: u.email,
            email_verified: None,
            active: u.status == 1 && u.state == 1,
            memberships,
        })
    }

    fn pingone(&self, id: &str, groups: &SeatGroups) -> Result<User, Error> {
        #[derive(Deserialize)]
        struct Status {
            status: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Account {
            id: String,
            environment: Id,
            email: String,
            email_verified: bool,
            enabled: bool,
            account: Status,
            lifecycle: Option<Status>,
            #[serde(rename = "memberOfGroupIDs")]
            groups: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Member {
            id: String,
            environment: Id,
            r#type: String,
        }
        let u: Account = self.get(&format!("/users/{id}?include=memberOfGroupIDs"))?;
        if u.environment.id != self.settings.directory_id() || u.id != id {
            return Err(Error::Invalid);
        }
        let mut memberships = Vec::new();
        for group in u.groups {
            if !groups.iter().any(|(_, gid)| gid == group) {
                continue;
            }
            let m: Member = self.membership(&format!("/users/{id}/memberOfGroups/{group}"))?;
            if m.id != group || m.environment.id != u.environment.id {
                return Err(Error::Invalid);
            }
            memberships.push(Membership {
                group_id: group,
                origin: if m.r#type == "DIRECT" {
                    Origin::Direct
                } else {
                    Origin::Indirect
                },
            });
        }
        Ok(User {
            id: u.id,
            email: u.email,
            email_verified: Some(u.email_verified),
            active: u.enabled
                && u.account.status == "OK"
                && u.lifecycle.is_none_or(|l| l.status == "ACCOUNT_OK"),
            memberships,
        })
    }

    fn jumpcloud(&self, id: &str) -> Result<User, Error> {
        #[derive(Deserialize)]
        struct Account {
            _id: String,
            organization: String,
            email: String,
            activated: bool,
            suspended: bool,
            account_locked: bool,
            state: String,
        }
        #[derive(Deserialize)]
        struct Node {
            id: String,
            r#type: String,
        }
        #[derive(Deserialize)]
        struct Edge {
            from: Option<Node>,
            to: Node,
        }
        #[derive(Deserialize)]
        struct Parent {
            id: String,
            r#type: String,
            paths: Vec<Vec<Edge>>,
        }
        let u: Account = self.get(&format!("/systemusers/{id}"))?;
        if u.organization != self.settings.directory_id() || u._id != id {
            return Err(Error::Invalid);
        }
        let memberships = self.pages(
            |skip| format!("/v2/users/{id}/memberof?limit=100&skip={skip}"),
            |parent: Parent| {
                if parent.r#type != "user_group"
                    || parent.paths.is_empty()
                    || parent.paths.iter().any(Vec::is_empty)
                {
                    return Err(Error::Invalid);
                }
                let origin = if parent.paths.len() == 1 && parent.paths[0].len() == 1 {
                    let edge = &parent.paths[0][0];
                    if edge.to.id != parent.id
                        || edge.to.r#type != "user_group"
                        || edge
                            .from
                            .as_ref()
                            .is_some_and(|from| from.id != id || from.r#type != "user")
                    {
                        return Err(Error::Invalid);
                    }
                    Origin::Direct
                } else {
                    Origin::Indirect
                };
                Ok(Membership {
                    group_id: parent.id,
                    origin,
                })
            },
        )?;
        Ok(User {
            id: u._id,
            email: u.email,
            email_verified: None,
            active: u.state == "ACTIVATED" && u.activated && !u.suspended && !u.account_locked,
            memberships,
        })
    }

    fn keycloak(&self, id: &str) -> Result<User, Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Account {
            id: String,
            email: String,
            email_verified: bool,
            enabled: bool,
            federation_link: Option<String>,
        }
        #[derive(Deserialize)]
        struct Member {
            id: String,
            path: String,
        }
        let u: Account = self.get(&format!("/users/{id}"))?;
        if u.id != id {
            return Err(Error::Invalid);
        }
        let memberships = self.pages(
            |first| format!("/users/{id}/groups?first={first}&max=100"),
            |m: Member| {
                let origin = if u.federation_link.is_some() || m.path.matches('/').count() > 1 {
                    Origin::Indirect
                } else {
                    Origin::Unknown
                };
                Ok(Membership {
                    group_id: m.id,
                    origin,
                })
            },
        )?;
        Ok(User {
            id: u.id,
            email: u.email,
            email_verified: Some(u.email_verified),
            active: u.enabled,
            memberships,
        })
    }

    // Offset APIs can impose a smaller page size than requested. Continue
    // until an empty page; repeated IDs indicate a stale or ignored offset.
    fn pages<T: DeserializeOwned>(
        &self,
        path: impl Fn(usize) -> String,
        parse: impl Fn(T) -> Result<Membership, Error>,
    ) -> Result<Vec<Membership>, Error> {
        let mut rows = Vec::new();
        let mut seen = BTreeSet::new();
        for _ in 0..1000 {
            let page: Vec<T> = self.membership(&path(rows.len()))?;
            if page.is_empty() {
                return Ok(rows);
            }
            if page.len() > 100 {
                return Err(Error::Invalid);
            }
            for row in page {
                let entry = parse(row)?;
                if !self.kind.valid_object(&entry.group_id) || !seen.insert(entry.group_id.clone())
                {
                    return Err(Error::Invalid);
                }
                rows.push(entry);
            }
        }
        Err(Error::Invalid)
    }
}
