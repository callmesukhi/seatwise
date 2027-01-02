//! Shared Graph v1.0 reads for directory assignments and suite licenses.

use serde::Deserialize;
use ureq::{Agent, http::HeaderValue};

use super::Result;
use crate::apps::{grants::directory_get, parse_named_report};
use crate::{config::ObjectId, http};

pub(in crate::apps) const BASE: &str = "https://graph.microsoft.com/v1.0";
pub(in crate::apps) const RESPONSE: &str = "invalid or incomplete Microsoft Graph response";
pub(in crate::apps) const PAGES: &str = "incomplete or unsafe Graph assignment pagination";
pub(in crate::apps) const MAX_PAGES: usize = 1_000;

#[derive(Deserialize)]
pub(in crate::apps) struct Page<T> {
    pub(in crate::apps) value: Vec<T>,
    #[serde(
        rename = "@odata.nextLink",
        default,
        deserialize_with = "http::present"
    )]
    pub(in crate::apps) next: Option<String>,
    #[serde(rename = "@odata.count", default, deserialize_with = "http::present")]
    pub(in crate::apps) count: Option<usize>,
}

pub(in crate::apps) struct Client<'a> {
    agent: &'a Agent,
    auth: HeaderValue,
}

impl<'a> Client<'a> {
    pub(in crate::apps) fn connect(agent: &'a Agent, token: &str, tenant: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Organization {
            id: ObjectId,
        }
        let client = Self {
            agent,
            auth: http::authorization("Bearer", token).ok_or("invalid Microsoft Graph token")?,
        };
        let orgs: Page<Organization> = parse_named_report(
            &client.get(&format!("{BASE}/organization?$select=id"))?,
            &["value"],
            RESPONSE,
        )?;
        if orgs.next.is_some()
            || orgs.count.is_some_and(|n| n != 1)
            || !matches!(orgs.value.as_slice(), [org] if org.id.as_str() == tenant)
        {
            return Err("expected exactly the reviewed Entra tenant");
        }
        Ok(client)
    }

    pub(in crate::apps) fn get(&self, url: &str) -> Result<Vec<u8>> {
        if !url
            .strip_prefix(BASE)
            .is_some_and(|path| path.starts_with('/'))
        {
            return Err(PAGES);
        }
        let response = directory_get(
            self.agent,
            &self.auth,
            url,
            "Graph denied access; check tenant, read permissions and directory roles",
        )?;
        http::json_bytes(response).map_err(|_| RESPONSE)
    }
}

// Validate the projection without decoding or rebuilding Graph's skip token.
pub(in crate::apps) fn cursor<'a>(
    link: &'a str,
    collection: &str,
    fields: &str,
) -> Result<&'a str> {
    if link.len() > 8192 || link.contains('#') {
        return Err(PAGES);
    }
    let query = link.strip_prefix(collection).ok_or(PAGES)?;
    let mut token = None;
    let mut selected = false;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').ok_or(PAGES)?;
        let key = key
            .strip_prefix('$')
            .or_else(|| key.strip_prefix("%24"))
            .ok_or(PAGES)?;
        if key.eq_ignore_ascii_case("skiptoken") && token.is_none() && !value.is_empty() {
            token = Some(value);
        } else if key == "select"
            && !selected
            && value.replace("%2C", ",").replace("%2c", ",") == fields
        {
            selected = true;
        } else {
            return Err(PAGES);
        }
    }
    token.ok_or(PAGES)
}
