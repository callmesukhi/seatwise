//! Read incoming enterprise app assignments, not the app's outgoing permissions.
//! <https://learn.microsoft.com/graph/api/serviceprincipal-list-approleassignedto?view=graph-rest-1.0>

use serde_json::json;
use ureq::Agent;

use super::{
    BTreeSet, Date, Deserialize, Export, Mapping, ObjectId, Owner, Resource, Serialize, direct,
};
use crate::apps::{Profile, parse_named_report};
use crate::http;

const BASE: &str = "https://graph.microsoft.com/v1.0";
const FIELDS: &str = "id,principalId,principalType,resourceId,appRoleId,deletedDateTime";
const RESPONSE: &str = "invalid or incomplete Microsoft Graph response";
const PAGES: &str = "incomplete or unsafe Graph assignment pagination";
const COUNT: &str = "Graph assignment count differs from the independent total";
const SIZE: &str = "Entra app role report exceeds 16 MiB";
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_PAGES: usize = 1_000;

#[derive(Deserialize)]
struct Page<T> {
    value: Vec<T>,
    #[serde(
        rename = "@odata.nextLink",
        default,
        deserialize_with = "http::present"
    )]
    next: Option<String>,
    #[serde(rename = "@odata.count", default, deserialize_with = "http::present")]
    count: Option<usize>,
}

#[derive(Deserialize)]
struct Organization {
    id: ObjectId,
}

// Graph includes annotations and extra role properties even with $select.
// Project only v1 fields without loosening the offline format.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct App {
    id: ObjectId,
    service_principal_type: String,
    account_enabled: bool,
    app_role_assignment_required: bool,
    app_roles: Vec<Role>,
    #[serde(
        rename = "appRoles@odata.nextLink",
        alias = "@odata.nextLink",
        default,
        deserialize_with = "http::present",
        skip_serializing
    )]
    next: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Role {
    id: ObjectId,
    value: String,
    is_enabled: bool,
    allowed_member_types: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Grant {
    id: String,
    principal_id: ObjectId,
    principal_type: String,
    resource_id: ObjectId,
    app_role_id: ObjectId,
    deleted_date_time: (),
}

// Validate the projection without decoding or rebuilding Graph's skip token.
fn cursor<'a>(link: &'a str, collection: &str) -> Result<&'a str, &'static str> {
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
            && value.replace("%2C", ",").replace("%2c", ",") == FIELDS
        {
            selected = true;
        } else {
            return Err(PAGES);
        }
    }
    token.ok_or(PAGES)
}

pub(crate) struct EntraReader(Mapping);

impl EntraReader {
    pub(crate) fn new(profile: &Profile, bytes: &[u8]) -> Result<Self, &'static str> {
        let policy = direct::reader_policy(profile, Owner::Entra, bytes)?;
        Ok(Self(Mapping::parse(bytes, profile.scope(), Some(policy))?))
    }

    pub(crate) fn account(&self) -> String {
        format!("{} / app {}", self.0.tenant_id, self.0.service_principal_id)
    }

    pub(crate) fn fetch(
        &self,
        agent: &Agent,
        token: &str,
        day: Date,
        expected: usize,
    ) -> Result<Vec<u8>, &'static str> {
        direct::check_reader_count(expected)?;
        let map = &self.0;
        let auth = http::authorization("Bearer", token).ok_or("invalid Microsoft Graph token")?;
        let get = |url: &str| {
            let response = direct::get(
                agent,
                &auth,
                url,
                "Graph denied access; check tenant, read permissions and directory roles",
            )?;
            http::json_bytes(response).map_err(|_| RESPONSE)
        };
        let orgs: Page<Organization> = parse_named_report(
            &get(&format!("{BASE}/organization?$select=id"))?,
            &["value"],
            RESPONSE,
        )?;
        if orgs.next.is_some()
            || orgs.count.is_some_and(|n| n != 1)
            || !matches!(orgs.value.as_slice(), [org] if org.id == map.tenant_id)
        {
            return Err("expected exactly the reviewed Entra tenant");
        }

        let app = format!("{BASE}/servicePrincipals/{}", map.service_principal_id);
        let check_app = || {
            let bytes = get(&format!(
                "{app}?$select=id,servicePrincipalType,accountEnabled,appRoleAssignmentRequired,appRoles"
            ))?;
            let observed: App = parse_named_report(&bytes, &["appRoles"], RESPONSE)?;
            if observed.next.is_some() {
                return Err("expected all Entra app role definitions in one response");
            }
            let value = serde_json::to_value(observed).map_err(|_| RESPONSE)?;
            let resource: Resource = serde_json::from_value(value.clone()).map_err(|_| RESPONSE)?;
            resource.validate(map)?;
            Ok::<_, &'static str>(value)
        };
        let resource = check_app()?;
        let collection = format!("{app}/appRoleAssignedTo?");
        let mut url = format!("{collection}$select={FIELDS}");
        let mut seen = BTreeSet::new();
        let mut pages = Vec::new();
        let mut total = 0;
        let mut size = 0;
        loop {
            let page: Page<Grant> = parse_named_report(&get(&url)?, &["value"], RESPONSE)?;
            total += page.value.len();
            if total > expected || page.count.is_some_and(|n| n != expected) {
                return Err(COUNT);
            }
            let rows = json!({"has_more":page.next.is_some(), "value":page.value});
            size += serde_json::to_vec(&rows).map_err(|_| RESPONSE)?.len();
            if size > MAX_BYTES {
                return Err(SIZE);
            }
            pages.push(rows);
            // Empty pages do not terminate a Graph listing.
            let Some(next) = page.next else { break };
            if pages.len() >= MAX_PAGES || !seen.insert(cursor(&next, &collection)?.to_owned()) {
                return Err(PAGES);
            }
            url = next;
        }
        if total != expected {
            return Err(COUNT);
        }
        let report = serde_json::to_vec(&json!({
            "kind":"entra_app_roles", "version":1, "as_of":day.to_string(),
            "tenant_id":map.tenant_id, "service_principal":resource,
            "complete":true, "total":total, "pages":pages,
        }))
        .map_err(|_| RESPONSE)?;
        if report.len() > MAX_BYTES {
            return Err(SIZE);
        }
        Export::parse(&report)?.assignments(map, day, "User")?;
        // Both reads must match the entire reviewed role set, regardless of order.
        check_app()?;
        Ok(report)
    }
}
