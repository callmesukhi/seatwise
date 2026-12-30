//! Read the existing provisioning job. Never start it, edit the schema or
//! trigger an on-demand provision.
//! <https://help.figma.com/hc/en-us/articles/22766770509591>

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use super::api::{Error, Graph, Result};

impl Graph<'_> {
    pub(super) fn check_provisioning(&self) -> Result<()> {
        let app = self.settings.service_principal_id();
        let path = format!("servicePrincipals/{app}/synchronization/jobs");
        let jobs = self.list::<Value>(&path)?;
        let [job] = jobs.as_slice() else {
            return Err(Error::Job);
        };
        let id = job["id"].as_str().ok_or(Error::Job)?;
        let status = &job["status"];
        if id.is_empty()
            || id.starts_with('.')
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || job["schedule"]["state"] != "Active"
            || status["code"] != "Active"
            || status["countSuccessiveCompleteFailures"] != 0
            || status["lastExecution"]["state"] != "Succeeded"
        {
            return Err(Error::Job);
        }
        if let Some(settings) = job.get("synchronizationJobSettings") {
            for item in settings.as_array().ok_or(Error::Job)? {
                if item["name"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("SyncAll"))
                    && !item["value"]
                        .as_str()
                        .is_some_and(|v| v.eq_ignore_ascii_case("false"))
                {
                    return Err(Error::Job);
                }
            }
        }
        let schema: Schema = self.get(&format!("{path}/{id}/schema"))?;
        schema.check()
    }
}

#[derive(Deserialize)]
struct Schema {
    directories: Vec<Value>,
    #[serde(rename = "synchronizationRules")]
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    source_directory_name: String,
    target_directory_name: String,
    group_filter: Option<IgnoredAny>,
    container_filter: Option<IgnoredAny>,
    object_mappings: Vec<ObjectMapping>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObjectMapping {
    enabled: bool,
    source_object_name: String,
    target_object_name: String,
    flow_types: String,
    scope: Value,
    attribute_mappings: Vec<Attribute>,
}

impl ObjectMapping {
    fn unfiltered(&self) -> bool {
        self.scope.is_null()
            || ["groups", "categoryFilterGroups", "inputFilterGroups"]
                .iter()
                .all(|key| self.scope[*key].as_array().is_some_and(Vec::is_empty))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attribute {
    target_attribute_name: String,
    default_value: Option<String>,
    flow_type: String,
    source: Source,
}

#[derive(Deserialize)]
struct Source {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    expression: Option<String>,
}

fn named<'a>(items: &'a [Value], name: &str) -> Result<&'a Value> {
    let mut matches = items.iter().filter(|item| item["name"] == name);
    match (matches.next(), matches.next()) {
        (Some(item), None) => Ok(item),
        _ => Err(Error::Schema),
    }
}

impl Schema {
    fn check(&self) -> Result<()> {
        let mut users = None;
        for rule in &self.rules {
            for mapping in rule.object_mappings.iter().filter(|m| m.enabled) {
                // A second enabled mapping can also sync group membership to
                // Figma. A scoping filter can deprovision someone on a move.
                if users.is_some()
                    || rule.group_filter.is_some()
                    || rule.container_filter.is_some()
                    || !matches!(
                        rule.source_directory_name.as_str(),
                        "Azure Active Directory" | "Microsoft Entra ID"
                    )
                    || mapping.source_object_name != "User"
                    || mapping.target_object_name != "User"
                    || !mapping.flow_types.split(',').any(|f| f.trim() == "Update")
                    || !mapping.unfiltered()
                {
                    return Err(Error::Schema);
                }
                let directory = named(&self.directories, &rule.target_directory_name)?;
                let user = named(
                    directory["objects"].as_array().ok_or(Error::Schema)?,
                    "User",
                )?;
                let roles = named(user["attributes"].as_array().ok_or(Error::Schema)?, "roles")?;
                if roles["type"] != "String" || roles["multivalued"] != true {
                    return Err(Error::Schema);
                }
                users = Some(mapping);
            }
        }
        let mut roles = false;
        let mut external_id = false;
        let mut active = false;
        for attribute in &users.ok_or(Error::Schema)?.attribute_mappings {
            let source = &attribute.source;
            let expression = source.expression.as_deref().unwrap_or_default();
            let target = attribute.target_attribute_name.to_ascii_lowercase();
            // Never substitute a role, identity or active flag when the source is missing.
            if matches!(target.as_str(), "roles" | "externalid" | "active")
                && attribute
                    .default_value
                    .as_ref()
                    .is_some_and(|v| !v.is_empty())
            {
                return Err(Error::Schema);
            }
            match target.as_str() {
                "roles" if !roles && attribute.target_attribute_name == "roles" => {
                    if attribute.flow_type != "Always"
                        || source.kind != "Function"
                        || source.name != "AppRoleAssignmentsComplex"
                        || expression != "AppRoleAssignmentsComplex([appRoleAssignments])"
                    {
                        return Err(Error::Schema);
                    }
                    roles = true;
                }
                "externalid" if !external_id => {
                    if source.kind != "Attribute"
                        || source.name != "objectId"
                        || (!expression.is_empty() && expression != "[objectId]")
                    {
                        return Err(Error::Schema);
                    }
                    external_id = true;
                }
                "active"
                    if !active
                        && source.kind == "Function"
                        && source.name.eq_ignore_ascii_case("Not")
                        && expression.eq_ignore_ascii_case("Not([IsSoftDeleted])") =>
                {
                    active = true;
                }
                _ if matches!(
                    target.rsplit(':').next(),
                    Some("roles" | "externalid" | "active")
                ) || target.contains("figmaadmin")
                    || expression
                        .to_ascii_lowercase()
                        .contains("approleassignment")
                    || source
                        .name
                        .to_ascii_lowercase()
                        .contains("approleassignment")
                    || target.contains("roles[")
                    || target.contains("roles.") =>
                {
                    return Err(Error::Schema);
                }
                _ => {}
            }
        }
        if !roles || !external_id {
            return Err(Error::Schema);
        }
        Ok(())
    }
}
