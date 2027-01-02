//! Explicit GET-only collection of direct assignments, independent of the roster.
//! <https://developer.okta.com/docs/api/openapi/okta-management/management/tags/applicationusers/other/listapplicationusers>

use serde_json::{Value, json};
use ureq::Agent;

use super::{BTreeSet, Date, Deserialize, Export, MapAccess, Mapping, Owner, Visitor, de};
use crate::{apps::Profile, http};

const RESPONSE: &str = "invalid or incomplete Okta application response";
const PAGES: &str = "incomplete or unsafe Okta app user pagination";
const COUNT: &str = "Okta app user count differs from the independent total";
const MAX_PAGES: usize = 100;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Application {
    id: String,
    status: String,
    last_updated: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    external_id: String,
    scope: String,
    status: String,
    sync_state: String,
    #[serde(deserialize_with = "attributes")]
    profile: Vec<(String, Value)>,
}

// Preserve duplicate keys until we can check the configured attribute.
fn attributes<'de, D: de::Deserializer<'de>>(d: D) -> Result<Vec<(String, Value)>, D::Error> {
    struct Attributes;
    impl<'de> Visitor<'de> for Attributes {
        type Value = Vec<(String, Value)>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Okta app profile")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = map.next_entry()? {
                entries.push(entry);
            }
            Ok(entries)
        }
    }
    d.deserialize_map(Attributes)
}

impl User {
    fn minimize(self, attribute: &str) -> Result<Value, &'static str> {
        let mut fields = self.profile.into_iter().filter(|(key, _)| key == attribute);
        let Some((_, Value::String(tier))) = fields.next() else {
            return Err(RESPONSE);
        };
        if fields.next().is_some() {
            return Err(RESPONSE);
        }
        Ok(json!({
            "id":self.id, "externalId":self.external_id, "scope":self.scope,
            "status":self.status, "syncState":self.sync_state, "profile":{(attribute):tier}
        }))
    }
}

pub(crate) struct OktaReader(Mapping);

// Keep the opaque cursor byte-for-byte. A filter or expansion changes what is read.
fn cursor(url: &str) -> Result<&str, &'static str> {
    let (_, query) = url.split_once('?').ok_or(PAGES)?;
    let mut after = None;
    let mut limit = false;
    for field in query.split('&') {
        match field.split_once('=') {
            Some(("after", value)) if !value.is_empty() && after.is_none() => after = Some(value),
            Some(("limit", "500")) if !limit => limit = true,
            _ => return Err(PAGES),
        }
    }
    after.ok_or(PAGES)
}

impl OktaReader {
    pub(crate) fn new(profile: &Profile, bytes: &[u8]) -> Result<Self, &'static str> {
        let policy = profile
            .policy
            .as_ref()
            .filter(|p| p.owner == Owner::Okta)
            .ok_or("expected a mapped profile with an Okta owner")?;
        profile
            .direct_check
            .as_ref()
            .ok_or("configure a pinned direct_check for Okta first")?
            .check_map(bytes)?;
        Ok(Self(Mapping::parse(bytes, profile.scope(), Some(policy))?))
    }

    pub(crate) fn account(&self) -> String {
        format!("{} / app {}", self.0.domain, self.0.app_id)
    }

    pub(crate) fn check_count(count: usize) -> Result<(), &'static str> {
        if !(1..=MAX_PAGES * 500).contains(&count) {
            return Err("provide an independent total of 1 to 50000 direct Okta app users");
        }
        Ok(())
    }

    pub(crate) fn fetch(
        &self,
        agent: &Agent,
        token: &str,
        day: Date,
        expected: usize,
    ) -> Result<Vec<u8>, &'static str> {
        Self::check_count(expected)?;
        let auth = http::authorization("Bearer", token).ok_or("invalid Okta OAuth token")?;
        let get = |url: &str| {
            let response = agent
                .get(url)
                .header("Authorization", auth.clone())
                .header("Accept", "application/json")
                .header(
                    "User-Agent",
                    concat!("Seatwise/", env!("CARGO_PKG_VERSION")),
                )
                .header("Cache-Control", "no-cache, no-store")
                .call()
                .map_err(|_| "Okta request failed; check connectivity and TLS")?;
            match response.status().as_u16() {
                200 => Ok(response),
                401 | 403 => Err("Okta denied access; check org, app and okta.apps.read"),
                429 => Err("Okta rate limit reached; try later"),
                _ => Err("unexpected Okta response"),
            }
        };
        let map = &self.0;
        let app = format!("https://{}/api/v1/apps/{}", map.domain, map.app_id);
        let check_app = || {
            let bytes = http::json_bytes(get(&app)?).map_err(|_| RESPONSE)?;
            if !bytes.trim_ascii_start().starts_with(b"{") {
                return Err(RESPONSE);
            }
            let current: Application = serde_json::from_slice(&bytes).map_err(|_| RESPONSE)?;
            if current.id != map.app_id
                || current.status != "ACTIVE"
                || current.last_updated.parse::<jiff::Timestamp>().is_err()
            {
                return Err("expected the reviewed active Okta app");
            }
            Ok(current)
        };
        let current = check_app()?;
        let collection = format!("{app}/users");
        let mut url = format!("{collection}?limit=500");
        let mut seen = BTreeSet::new();
        let mut total = 0;
        let mut pages = Vec::new();
        let mut size = 0;
        loop {
            let response = get(&url)?;
            let next =
                crate::okta::next_page(response.headers(), &collection).map_err(|_| PAGES)?;
            if let Some(link) = &next {
                if pages.len() + 1 >= MAX_PAGES
                    || link.len() > 8192
                    || !seen.insert(cursor(link)?.to_owned())
                {
                    return Err(PAGES);
                }
            }
            let bytes = http::json_bytes(response).map_err(|_| RESPONSE)?;
            // Reject positional arrays, then decode original bytes to catch duplicate fields.
            let rows: Vec<Value> = serde_json::from_slice(&bytes).map_err(|_| RESPONSE)?;
            if rows.is_empty() || rows.len() > 500 || !rows.iter().all(Value::is_object) {
                return Err(RESPONSE);
            }
            total += rows.len();
            if total > expected || next.is_some() != (total < expected) {
                return Err(COUNT);
            }
            drop(rows);
            let users: Vec<User> = serde_json::from_slice(&bytes).map_err(|_| RESPONSE)?;
            let users = users
                .into_iter()
                .map(|user| user.minimize(&map.attribute))
                .collect::<Result<Vec<_>, _>>()?;
            let page = json!({"has_more":next.is_some(),"value":users});
            size += serde_json::to_vec(&page).map_err(|_| RESPONSE)?.len();
            if size > MAX_BYTES {
                return Err("Okta app user report exceeds 16 MiB");
            }
            pages.push(page);
            let Some(next) = next else { break };
            url = next;
        }
        let report = serde_json::to_vec(&json!({
            "kind":"okta_app_users","version":1,"as_of":day.to_string(),
            "domain":map.domain,"app":{"id":current.id,"status":current.status},
            "complete":true,"total":total,"pages":pages,
        }))
        .map_err(|_| RESPONSE)?;
        if report.len() > MAX_BYTES {
            return Err("Okta app user report exceeds 16 MiB");
        }
        Export::parse(&report)?.users(map, day, "USER")?;
        if check_app()? != current {
            return Err("Okta application changed during collection; collect again");
        }
        Ok(report)
    }
}
