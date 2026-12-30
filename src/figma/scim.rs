//! Figma SCIM has its own host, token and schema, separate from the REST API.
//! <https://developers.figma.com/docs/rest-api/scim-endpoints/>

#[cfg(test)]
pub(crate) mod mock;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer};
use serde_json::json;
use thiserror::Error;
use ureq::http::{HeaderValue, Response};
use ureq::{Agent, Body};

use super::{Block, Candidate, Direct};
use crate::config::valid_figma_id;
use crate::directory::Directory;
use crate::{Seat, UserEmail, http};

const PAGE_SIZE: usize = 500;
const MAX_PAGES: usize = 1_000;
const LIST: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const USER: &str = "urn:ietf:params:scim:schemas:core:2.0:User";

// Neither the raw HTTP error (which can include a filter) nor the response
// body (which can include secrets or personal data) belongs in diagnostics.
#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error("invalid Figma SCIM token")]
    InvalidToken,
    #[error("SCIM transport failed; check connectivity and TLS")]
    Transport,
    #[error("Figma denied access; check the tenant, SCIM token and permissions")]
    Access,
    #[error("Figma rate limit reached (HTTP 429); wait before trying again")]
    Throttled,
    #[error("unexpected SCIM response (HTTP {0})")]
    Status(u16),
    #[error("invalid or unreadable SCIM user list")]
    Invalid,
    #[error("inconsistent or incomplete SCIM pagination; refresh the inventory")]
    Incomplete,
    #[error("duplicate SCIM email or user ID; reconcile identities in Figma")]
    Duplicate,
    #[error("live identity, eligibility or seat no longer matches; preview again")]
    Changed,
}

impl Error {
    pub(super) fn uncertain_write(&self) -> bool {
        matches!(self, Self::Transport | Self::Status(408 | 500..=599))
    }
}

type Result<T> = std::result::Result<T, Error>;
pub(crate) type Inventory = BTreeMap<UserEmail, Account>;

pub(crate) struct Account {
    pub(crate) id: String,
    pub(crate) external_id: Option<String>,
    pub(crate) seat: Option<Seat>,
    blocked: Option<Block>,
}

impl Account {
    pub(crate) fn checked_seat(&self) -> std::result::Result<Seat, Block> {
        if let Some(reason) = self.blocked {
            return Err(reason);
        }
        self.seat.ok_or(Block::UnknownSeat)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    schemas: Vec<String>,
    total_results: usize,
    start_index: Option<usize>,
    items_per_page: Option<usize>,
    #[serde(default, rename = "Resources")]
    resources: Vec<Resource>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    schemas: Vec<String>,
    id: String,
    // Only the provider that owns this external identifier should interpret it.
    #[serde(default)]
    external_id: serde_json::Value,
    user_name: String,
    emails: Option<Emails>,
    roles: Option<Vec<Role>>,
    #[serde(default, deserialize_with = "present_bool")]
    active: Option<bool>,
    #[serde(rename = "urn:ietf:params:scim:schemas:extension:figma:enterprise:2.0:User")]
    figma: Option<Extension>,
}

// Figma can omit these flags. An explicit null or malformed value is not
// the same as an omitted field.
fn present_bool<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct Extension {
    #[serde(rename = "figmaAdmin")]
    admin: Option<bool>,
}

#[derive(Deserialize)]
struct Role {
    #[serde(rename = "type")]
    kind: String,
    value: String,
}

// Figma documents a single object and a string primary flag. SCIM clients
// also encounter an array with boolean flags.
#[derive(Deserialize)]
#[serde(untagged)]
enum Emails {
    One(Email),
    Many(Vec<Email>),
}

#[derive(Deserialize)]
struct Email {
    value: String,
    #[serde(default)]
    primary: serde_json::Value,
    #[serde(default, deserialize_with = "present_bool")]
    verified: Option<bool>,
}

impl Emails {
    fn matches(&self, expected: &UserEmail, id: &str, directory: &Directory) -> bool {
        let addresses = match self {
            Self::One(address) => std::slice::from_ref(address),
            Self::Many(addresses) => addresses.as_slice(),
        };
        let mut primary = addresses
            .iter()
            .filter(|e| e.primary == true || e.primary == "true");
        matches!(primary.next(), Some(e) if directory.confirms(expected, id, e.verified, super::today())
            && UserEmail::parse(&e.value).as_ref() == Ok(expected))
            && primary.next().is_none()
    }
}

impl Resource {
    fn account(self, reader: &Reader) -> Result<(UserEmail, Account)> {
        if !self.schemas.iter().any(|s| s == USER) || !valid_figma_id(&self.id) {
            return Err(Error::Invalid);
        }
        let email = UserEmail::parse(&self.user_name).map_err(|_| Error::Invalid)?;
        let blocked = if !self
            .emails
            .is_some_and(|emails| emails.matches(&email, &self.id, &reader.directory))
        {
            Some(Block::Email)
        } else if self.active == Some(false) {
            Some(Block::Inactive)
        } else if self.figma.and_then(|f| f.admin) != Some(false) {
            Some(Block::Admin)
        } else if reader.direct && !self.external_id.is_null() {
            Some(Block::Assignment(
                "Figma externalId present; confirm upstream ownership instead of using Direct",
            ))
        } else {
            None
        };
        // PATCH replaces the entire roles array. Never discard an additional
        // role or guess which of several roles is authoritative.
        let seat = match self.roles.as_deref() {
            Some([role]) if role.kind == "seatType" => {
                Seat::ALL.into_iter().find(|s| s.as_str() == role.value)
            }
            _ => None,
        };
        Ok((
            email,
            Account {
                id: self.id,
                external_id: self.external_id.as_str().map(str::to_owned),
                seat,
                blocked,
            },
        ))
    }
}

pub(crate) struct Client<'a> {
    pub(crate) direct: Direct<'a>,
    reader: Reader,
}

// Identity providers can read and verify Figma seats, but the PATCH operation
// belongs exclusively to Client, which requires a validated Direct policy.
pub(crate) struct Reader {
    agent: Agent,
    users: String,
    authorization: HeaderValue,
    directory: Directory,
    direct: bool,
}

impl Reader {
    pub(crate) fn new(tenant: &str, token: &str) -> Result<Self> {
        if !valid_figma_id(tenant) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            agent: http::agent(),
            users: format!("https://www.figma.com/scim/v2/{tenant}/Users"),
            authorization: http::authorization("Bearer", token).ok_or(Error::InvalidToken)?,
            directory: Directory::default(),
            direct: false,
        })
    }

    pub(crate) fn with_directory(mut self, directory: &Directory) -> Self {
        self.directory = directory.clone();
        self
    }

    fn for_direct(mut self, direct: Direct<'_>) -> Self {
        self.direct = true;
        self.with_directory(&direct.config.directory)
    }

    pub(crate) fn inventory(&self) -> Result<Inventory> {
        let mut accounts = Inventory::new();
        let mut ids = BTreeSet::new();
        let mut total = None;
        for _ in 0..MAX_PAGES {
            let page = self.page(accounts.len() + 1, None)?;
            if total.is_some_and(|n| n != page.total_results)
                || page.total_results > PAGE_SIZE * MAX_PAGES
            {
                return Err(Error::Incomplete);
            }
            total = Some(page.total_results);
            for resource in page.resources {
                let (email, account) = resource.account(self)?;
                if !ids.insert(account.id.clone()) || accounts.insert(email, account).is_some() {
                    return Err(Error::Duplicate);
                }
            }
            if accounts.len() == page.total_results {
                return Ok(accounts);
            }
        }
        Err(Error::Incomplete)
    }

    fn page(&self, start: usize, filter: Option<(&str, &str)>) -> Result<Page> {
        let count = if filter.is_some() { 2 } else { PAGE_SIZE };
        let mut request = self
            .agent
            .get(&self.users)
            .header("Authorization", self.authorization.clone())
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache, no-store")
            .query("count", count.to_string())
            .query("startIndex", start.to_string());
        if let Some((attribute, value)) = filter {
            // A SCIM comparison value is a JSON string; encode it before
            // letting the HTTP client encode the query parameter.
            request = request.query("filter", format!("{attribute} eq {}", json!(value)));
        }
        let response = checked(request.call())?;
        if response.status() != 200 {
            return Err(Error::Status(response.status().as_u16()));
        }
        let page: Page = http::read_json(response).map_err(|_| Error::Invalid)?;
        let len = page.resources.len();
        if !page.schemas.iter().any(|s| s == LIST)
            || page.start_index.is_some_and(|index| index != start)
            || page.items_per_page.is_some_and(|n| n != len)
            || len > count
            || start - 1 + len > page.total_results
            || (len == 0 && page.total_results != 0)
        {
            return Err(Error::Incomplete);
        }
        Ok(page)
    }

    pub(crate) fn current_seat(
        &self,
        expected: &UserEmail,
        id: &str,
        external_id: Option<&str>,
    ) -> Result<Seat> {
        let filter = match external_id {
            Some(link) => ("externalId", link),
            None => ("userName", expected.as_str()),
        };
        let page = self.page(1, Some(filter))?;
        if page.total_results != 1 || page.resources.len() != 1 {
            return Err(Error::Changed);
        }
        let (email, account) = page
            .resources
            .into_iter()
            .next()
            .ok_or(Error::Changed)?
            .account(self)?;
        if &email != expected || account.id != id {
            return Err(Error::Changed);
        }
        if let Some(link) = external_id {
            let actual = account.external_id.as_deref().ok_or(Error::Changed)?;
            if !actual.eq_ignore_ascii_case(link) {
                return Err(Error::Changed);
            }
        }
        account.checked_seat().map_err(|_| Error::Changed)
    }
}

impl<'a> Client<'a> {
    pub(crate) fn new(direct: Direct<'a>, token: &str) -> Result<Self> {
        Ok(Self {
            direct,
            reader: Reader::new(direct.settings.tenant_id(), token)?.for_direct(direct),
        })
    }

    pub(crate) fn inventory(&self) -> Result<Inventory> {
        self.reader.inventory()
    }

    pub(super) fn current_seat(&self, candidate: &Candidate) -> Result<Seat> {
        self.reader
            .current_seat(candidate.change.user(), candidate.user_id(), None)
    }

    pub(super) fn replace_seat(&self, candidate: &Candidate) -> Result<()> {
        let body = json!({
            "schemas": ["urn:ietf:params:scim:api:messages:2.0:PatchOp"],
            "Operations": [{
                "op": "replace", "path": "roles",
                "value": [{"type": "seatType", "value": candidate.change.target()}]
            }]
        });
        let response = self
            .reader
            .agent
            .patch(format!("{}/{}", self.reader.users, candidate.user_id))
            .header("Authorization", self.reader.authorization.clone())
            .header("Content-Type", "application/json")
            .send(body.to_string());
        checked(response)?;
        Ok(())
    }
}

fn checked(response: std::result::Result<Response<Body>, ureq::Error>) -> Result<Response<Body>> {
    let response = response.map_err(|_| Error::Transport)?;
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 | 403 => Err(Error::Access),
        429 => Err(Error::Throttled),
        code => Err(Error::Status(code)),
    }
}
