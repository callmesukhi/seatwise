//! Okta Management API. Writes are limited to the two membership edges of an
//! approved seat transition. <https://developer.okta.com/docs/reference/core-okta-api/>

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use thiserror::Error;
use ureq::http::{HeaderMap, HeaderValue, Method, Request, Response};
use ureq::{Agent, Body};

use crate::config::{Okta, OktaAuth};
use crate::http;

use super::{Change, Transition};

const MAX_PAGES: usize = 1_000;

#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error("invalid Okta token; use `seatwise okta login`")]
    InvalidToken,
    #[error("Okta transport failed; check connectivity and TLS")]
    Transport,
    #[error("Okta denied access; check the token, authentication scheme and permissions")]
    Access,
    #[error("Okta rate limit reached (HTTP 429); wait before trying again")]
    Throttled,
    #[error("unexpected Okta response (HTTP {0})")]
    Status(u16),
    #[error("invalid or incomplete Okta response")]
    Invalid,
    #[error("unsafe or incomplete Okta pagination")]
    Pagination,
    #[error("use an active SAML app with Create Users and Update User Attributes enabled")]
    Provisioning,
    #[error(
        "expected exactly four distinct Okta-managed assignment groups with only seatType, in Full, Dev, Collab, View priority order"
    )]
    Assignments,
    #[error("live Okta group IDs or seats differ from [okta.groups]; check `seatwise okta groups`")]
    Mapping,
    #[error(
        "a seat group is used by a rule or Group Push, grants admin roles or is not dedicated to this app"
    )]
    Ownership,
    #[error("duplicate Okta user, Figma ID or email; reconcile identities first")]
    Duplicate,
    #[error(
        "Okta identity, app assignment, provisioning or memberships changed; reconcile before retrying"
    )]
    Changed,
}

impl Error {
    pub(super) fn uncertain_write(&self) -> bool {
        matches!(self, Self::Transport | Self::Status(200..=299 | 408 | 500..=599))
    }
}

pub(super) type Result<T> = std::result::Result<T, Error>;

pub(crate) struct Api<'a> {
    pub(super) settings: &'a Okta,
    agent: Agent,
    authorization: HeaderValue,
}

impl<'a> Api<'a> {
    pub(crate) fn new(settings: &'a Okta, token: &str) -> Result<Self> {
        let scheme = match settings.auth() {
            OktaAuth::OAuth => "Bearer",
            OktaAuth::Ssws => "SSWS",
        };
        Ok(Self {
            settings,
            agent: http::agent(),
            authorization: http::authorization(scheme, token).ok_or(Error::InvalidToken)?,
        })
    }

    #[cfg(test)]
    pub(crate) fn intercept(&mut self, agent: Agent) {
        assert!(self.agent.config().https_only());
        assert_eq!(self.agent.config().max_redirects(), 0);
        self.agent = agent;
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}/api/v1/{path}", self.settings.domain())
    }

    fn request(&self, method: Method, url: &str) -> Result<Response<Body>> {
        let expected = if method == Method::GET { 200 } else { 204 };
        let mut request = Request::builder()
            .uri(url)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .header("Cache-Control", "no-cache, no-store")
            .header(
                "User-Agent",
                concat!("Seatwise/", env!("CARGO_PKG_VERSION")),
            )
            .header("Authorization", self.authorization.clone());
        if method == Method::PUT {
            request = request.header("Content-Length", 0);
        }
        let request = request
            .method(method)
            .body(())
            .map_err(|_| Error::Invalid)?;
        // Raw HTTP errors, bodies and pagination URLs can contain personal data.
        let response = self.agent.run(request).map_err(|_| Error::Transport)?;
        match response.status().as_u16() {
            n if n == expected => Ok(response),
            401 | 403 => Err(Error::Access),
            429 => Err(Error::Throttled),
            n => Err(Error::Status(n)),
        }
    }

    pub(super) fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        decode(self.request(Method::GET, &self.url(path))?)
    }

    pub(super) fn list<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>> {
        let mut url = self.url(path);
        let collection = self.url(path.split('?').next().unwrap_or(path));
        let mut seen = BTreeSet::new();
        let mut values = Vec::new();
        for _ in 0..MAX_PAGES {
            if !seen.insert(url.clone()) {
                return Err(Error::Pagination);
            }
            let response = self.request(Method::GET, &url)?;
            let next = next_page(response.headers(), &collection)?;
            let page: Vec<T> = decode(response)?;
            if page.is_empty() && next.is_some() {
                return Err(Error::Pagination);
            }
            values.extend(page);
            match next {
                None => return Ok(values),
                Some(next) => url = next,
            }
        }
        Err(Error::Pagination)
    }

    pub(super) fn membership(&self, change: &Change, step: Transition) -> Result<()> {
        let (method, group) = match step {
            Transition::AddDestination => (Method::PUT, &change.assignment.destination),
            Transition::RemoveSource => (Method::DELETE, &change.assignment.source),
        };
        let path = format!("groups/{group}/users/{}", change.assignment.user_id);
        self.request(method, &self.url(&path))?;
        Ok(())
    }
}

fn decode<T: DeserializeOwned>(mut response: Response<Body>) -> Result<T> {
    let data = response
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| Error::Invalid)?;
    serde_json::from_slice(&data).map_err(|_| Error::Invalid)
}

// Okta supplies opaque absolute URLs in separate or combined Link headers.
// Never forward credentials to a different origin or even another collection.
fn next_page(headers: &HeaderMap, collection: &str) -> Result<Option<String>> {
    let mut next = None;
    for header in headers.get_all("link") {
        let mut rest = header.to_str().map_err(|_| Error::Pagination)?;
        loop {
            let (target, params) = rest
                .trim()
                .strip_prefix('<')
                .and_then(|link| link.split_once('>'))
                .ok_or(Error::Pagination)?;
            let (relation, remaining) = match params.split_once(',') {
                Some((_, "")) => return Err(Error::Pagination),
                Some(pair) => pair,
                None => (params, ""),
            };
            match relation.trim().strip_prefix(';').map(str::trim) {
                Some("rel=\"self\"") => {}
                Some("rel=\"next\"") if next.is_none() => {
                    let query = target
                        .strip_prefix(collection)
                        .and_then(|s| s.strip_prefix('?'));
                    if query.is_none_or(str::is_empty) || target.contains('#') {
                        return Err(Error::Pagination);
                    }
                    next = Some(target.to_owned());
                }
                _ => return Err(Error::Pagination),
            }
            if remaining.is_empty() {
                break;
            }
            rest = remaining;
        }
    }
    Ok(next)
}
