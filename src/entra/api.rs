//! Microsoft Graph v1.0, commercial cloud only.

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::json;
use thiserror::Error;
use ureq::http::{HeaderValue, Method, Request, Response};
use ureq::{Agent, Body};

use super::Change;
use crate::config::Entra;
use crate::http;

const BASE: &str = "https://graph.microsoft.com/v1.0";
const MAX_PAGES: usize = 1_000;

#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error("invalid Microsoft Graph access token; use `seatwise entra login`")]
    InvalidToken,
    #[error("Microsoft Graph transport failed; check connectivity and TLS")]
    Transport,
    #[error("Microsoft Graph denied access; check token expiry, permissions and directory roles")]
    Access,
    #[error("Microsoft Graph rate limit reached (HTTP 429); wait before trying again")]
    Throttled,
    #[error("unexpected Microsoft Graph response (HTTP {0})")]
    Status(u16),
    #[error("invalid or incomplete Microsoft Graph response")]
    Invalid,
    #[error("unsafe or incomplete Microsoft Graph pagination")]
    Pagination,
    #[error("Microsoft Graph directory does not match entra.tenant_id")]
    Tenant,
    #[error("expected the enabled Figma SAML enterprise app with assignment required")]
    Application,
    #[error(
        "expected one active, assigned-only Entra provisioning job with a successful last cycle"
    )]
    Job,
    #[error(
        "check Entra SCIM user scope, roles and externalId mappings; group provisioning is not supported"
    )]
    Schema,
    #[error(
        "expected exactly one dedicated Entra security group per Full, Dev, Collab and View app role"
    )]
    Assignments,
    #[error("a seat group is dynamic, restricted, externally managed, nested, licensed or shared")]
    Ownership,
    #[error("Entra group or role mappings changed; review `seatwise entra groups`")]
    Mapping,
    #[error("duplicate Entra email or Figma externalId; reconcile identities first")]
    Duplicate,
    #[error("unconfirmed Entra member identity or email")]
    Identity,
    #[error("missing, inherited or conflicting Entra seat memberships")]
    Membership,
    #[error("missing or conflicting Entra app role grants")]
    Grants,
}

impl Error {
    pub(super) fn write_outcome(&self) -> http::WriteFailure {
        match self {
            Self::Transport | Self::Status(200..=299 | 408 | 500..=599) => {
                http::WriteFailure::Unknown
            }
            _ => http::WriteFailure::Rejected,
        }
    }
}

pub(super) type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize)]
struct Page<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink", default, deserialize_with = "present")]
    next: Option<String>,
    #[serde(rename = "@odata.count", default, deserialize_with = "present")]
    count: Option<usize>,
}

// Missing is valid on a terminal page; an explicit null is not a link or count.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

pub(crate) struct Graph<'a> {
    pub(crate) settings: &'a Entra,
    agent: Agent,
    authorization: HeaderValue,
}

impl<'a> Graph<'a> {
    pub(crate) fn new(settings: &'a Entra, token: &str) -> Result<Self> {
        Ok(Self {
            settings,
            agent: http::agent(),
            authorization: http::authorization("Bearer", token).ok_or(Error::InvalidToken)?,
        })
    }

    #[cfg(test)]
    pub(crate) fn intercept(&mut self, agent: Agent) {
        assert!(self.agent.config().https_only());
        assert_eq!(self.agent.config().max_redirects(), 0);
        self.agent = agent;
    }

    fn request(
        &self,
        method: Method,
        url: &str,
        counted: bool,
        body: Option<String>,
    ) -> Result<Response<Body>> {
        let expected = if method == Method::GET { 200 } else { 204 };
        let mut builder = Request::builder()
            .method(method)
            .uri(url)
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache, no-store")
            .header(
                "User-Agent",
                concat!("Seatwise/", env!("CARGO_PKG_VERSION")),
            )
            .header("Authorization", self.authorization.clone());
        if counted {
            builder = builder.header("ConsistencyLevel", "eventual");
        }
        let response = match body {
            Some(data) => self.agent.run(
                builder
                    .header("Content-Type", "application/json")
                    .body(data)
                    .map_err(|_| Error::Invalid)?,
            ),
            None => self
                .agent
                .run(builder.body(()).map_err(|_| Error::Invalid)?),
        }
        .map_err(|_| Error::Transport)?;
        match response.status().as_u16() {
            n if n == expected => Ok(response),
            401 | 403 => Err(Error::Access),
            429 => Err(Error::Throttled),
            n => Err(Error::Status(n)),
        }
    }

    pub(super) fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let response = self.request(Method::GET, &format!("{BASE}/{path}"), false, None)?;
        http::read_json(response).map_err(|_| Error::Invalid)
    }

    // Graph can return empty intermediate pages. Preserve the opaque query and
    // consistency header, but never forward the token to a different collection.
    pub(super) fn list<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>> {
        let counted = path.contains("$count=true");
        let collection = format!("{BASE}/{}?", path.split('?').next().unwrap_or(path));
        let mut url = format!("{BASE}/{path}");
        let mut seen = BTreeSet::new();
        let mut total = None;
        let mut values = Vec::new();
        for index in 0..MAX_PAGES {
            if !seen.insert(url.clone()) {
                return Err(Error::Pagination);
            }
            let response = self.request(Method::GET, &url, counted, None)?;
            let page: Page<T> = http::read_json(response).map_err(|_| Error::Invalid)?;
            if index == 0 {
                total = page.count;
                if counted && total.is_none() {
                    return Err(Error::Pagination);
                }
            } else if page.count.is_some() && page.count != total {
                return Err(Error::Pagination);
            }
            values.extend(page.value);
            match page.next {
                Some(next)
                    if next.starts_with(&collection)
                        && next.len() > collection.len()
                        && !next.contains('#') =>
                {
                    url = next
                }
                None if total.is_none_or(|n| n == values.len()) => return Ok(values),
                _ => return Err(Error::Pagination),
            }
        }
        Err(Error::Pagination)
    }

    pub(super) fn add_destination(&self, change: &Change) -> Result<()> {
        let assignment = &change.assignment;
        let url = format!(
            "{BASE}/groups/{}/members/$ref",
            assignment.destination.group_id
        );
        let body = json!({
            "@odata.id": format!("{BASE}/directoryObjects/{}", assignment.user_id)
        });
        self.request(Method::POST, &url, false, Some(body.to_string()))?;
        Ok(())
    }

    pub(super) fn remove_source(&self, change: &Change) -> Result<()> {
        // Never omit /$ref: deleting the object instead of its membership can
        // delete the user. https://learn.microsoft.com/graph/api/group-delete-members
        let assignment = &change.assignment;
        let url = format!(
            "{BASE}/groups/{}/members/{}/$ref",
            assignment.source.group_id, assignment.user_id
        );
        self.request(Method::DELETE, &url, false, None)?;
        Ok(())
    }
}
