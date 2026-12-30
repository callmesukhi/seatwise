//! Miro organization members, not individual team memberships or board events.

use super::{
    Agent, BTreeMap, Date, Deserialize, HeaderValue, INVALID, Result, TRANSPORT, Usage, UserEmail,
    Users, numeric_id, pages, read, utc,
};

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "type")]
    kind: Option<String>,
    limit: usize,
    size: usize,
    data: Vec<Member>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: String,
    email: String,
    active: bool,
    license: String,
    role: String,
    admin_roles: Option<Vec<serde::de::IgnoredAny>>,
    last_activity_at: Option<String>,
    license_assigned_at: Option<String>,
}

pub(super) fn valid_license(key: &str) -> bool {
    matches!(
        key,
        "advanced"
            | "standard"
            | "basic"
            | "full"
            | "occasional"
            | "free"
            | "free-restricted"
            | "full-trial"
    )
}

pub(super) fn fetch(
    agent: &Agent,
    auth: &HeaderValue,
    organization: &str,
    today: Date,
    mut roster: BTreeMap<&str, (&str, &str)>,
) -> Result<Users> {
    let url = format!("https://api.miro.com/v2/orgs/{organization}/members");
    let mut users = Users::new();
    pages(|cursor| {
        let mut req = agent
            .get(&url)
            .header("Authorization", auth.clone())
            .query("active", "true")
            .query("limit", "100");
        if let Some(cursor) = cursor {
            req = req.query("cursor", cursor);
        }
        let page: Page = read(req.call().map_err(|_| TRANSPORT)?)?;
        if page.kind.is_some_and(|k| k != "cursor-list")
            || page.limit != 100
            || page.size != page.data.len()
            || page.size > page.limit
        {
            return Err(INVALID);
        }
        let next = page.cursor.filter(|c| !c.is_empty());
        if next
            .as_ref()
            .is_some_and(|c| !numeric_id(c) || page.data.last().is_none_or(|last| &last.id != c))
        {
            return Err(INVALID);
        }
        for member in page.data {
            if member.kind.is_some_and(|k| k != "organization-member") {
                return Err(INVALID);
            }
            let (license, assigned) = roster
                .remove(member.id.as_str())
                .ok_or("unexpected or duplicate active Miro member")?;
            if !member.active || member.license != license.replace('-', "_") {
                return Err("Miro license or active status differs from the roster");
            }
            if let Some(stamp) = member.license_assigned_at {
                let day = utc(stamp.parse().map_err(|_| INVALID)?, today)?.ok_or(INVALID)?;
                if day.to_string() != assigned {
                    return Err("Miro assignment date differs from the roster");
                }
            }
            let last = match member.last_activity_at.as_deref() {
                None | Some("") => None,
                Some(value) if value.ends_with('Z') => {
                    utc(value.parse().map_err(|_| INVALID)?, today)?
                }
                Some(_) => return Err(INVALID),
            };
            let usage = Usage {
                email: Some(UserEmail::parse(&member.email).map_err(|_| INVALID)?),
                last,
                protected: member.role != "organization_internal_user"
                    || member.admin_roles.is_none_or(|roles| !roles.is_empty()),
            };
            users.insert(member.id, usage);
        }
        Ok(next)
    })?;
    if !roster.is_empty() {
        return Err("incomplete Miro member coverage; check the active roster");
    }
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::super::Adapter;
    use crate::apps::{
        collector::Scope,
        evidence::{Action, Outcome},
        find,
    };
    use crate::figma::mock::{Requests, agent, response};
    use serde_json::json;

    #[test]
    fn active_org_members_must_match_the_whole_roster_and_prove_non_admin_status() {
        let date = jiff::civil::date(2026, 12, 1);
        let app = find("miro").unwrap();
        assert!(app.recommended_policy().is_err());
        let policy = app.recommended_policy_for("enterprise-flp").unwrap();
        for invalid in ["0", "0042", "group", "1/2"] {
            assert!(Adapter::for_policy("miro", invalid, &policy).is_err());
        }
        let adapter = Adapter::for_policy("miro", "42", &policy).unwrap();
        let scope = Scope {
            application: "miro",
            workspace: "boards",
            account: Some("42"),
        };
        let mut roster =
            "account,user_id,email,license,protected,assigned_on,last_active\n".to_string();
        let mut members = Vec::new();
        for id in 1..=101 {
            roster.push_str(&format!(
                "42,{id},m{id}@example.com,full,false,2025-01-01,2026-01-01\n"
            ));
            members.push(json!({
                "id":id.to_string(), "email":format!("M{id}@example.com"), "active":true,
                "role":"organization_internal_user", "adminRoles":[], "license":"full",
                "licenseAssignedAt":"2025-01-01T12:00:00Z", "lastActivityAt":"2026-03-01T12:00:00Z"
            }));
        }
        members[0]["adminRoles"] = json!([{"name":"private"}]);
        members[1]["role"] = json!("organization_team_guest_user");
        members[2]["adminRoles"] = json!(null);
        members[3]["lastActivityAt"] = json!("");
        members[4]["lastActivityAt"] = json!("2026-11-30T23:30:00Z");
        members[5]["role"] = json!("organization_internal_admin");
        members[6].as_object_mut().unwrap().remove("adminRoles");
        members[7]["role"] = json!("organization_external_user");
        members[8].as_object_mut().unwrap().remove("lastActivityAt");
        members[9]["license"] = json!("free_restricted");
        roster = roster.replace("m10@example.com,full", "m10@example.com,free-restricted");
        let first = json!({"limit":100,"size":100,"data":&members[..100],"cursor":"100"});
        let last = json!({"limit":100,"size":1,"data":[members[100]],"cursor":""});
        let requests = Requests::default();
        let client = agent(
            "api.miro.com",
            "Bearer sample",
            [response(200, first.clone()), response(200, last.clone())],
            &requests,
        );
        let fetch =
            |input: &str| adapter.enrich(&client, "sample", &policy, input.as_bytes(), date);
        for bad in [
            roster.replace(",full,", ",collaborate,"),
            roster.replace("42,1,", "42,01,"),
            roster.replace("42,1,", "43,1,"),
        ] {
            assert!(fetch(&bad).is_err());
        }
        assert!(requests.lock().unwrap().is_empty());
        let output = String::from_utf8(fetch(&roster).unwrap()).unwrap();
        assert!(!output.contains("private"));
        let rows = scope
            .evaluate(output.as_bytes(), &policy, date, None)
            .unwrap();
        for i in [0, 1, 2, 4, 5, 6, 7, 9] {
            assert_eq!(rows[i].outcome, Outcome::Keep);
        }
        assert_eq!(rows[3].outcome, Outcome::Review);
        assert_eq!(rows[8].outcome, Outcome::Review);
        assert_eq!(rows[100].outcome, Outcome::Propose(Action::Downgrade));
        assert_eq!(rows[100].target.as_deref(), Some("free-restricted"));
        for changed in [
            output.replace(",full,", ",collaborate,"),
            output.replace("42,1,", "42,01,"),
        ] {
            assert!(
                scope
                    .evaluate(changed.as_bytes(), &policy, date, None)
                    .is_err()
            );
        }
        let sent = requests.lock().unwrap();
        assert_eq!(sent.len(), 2);
        for (req, query) in sent
            .iter()
            .zip(["active=true&limit=100", "active=true&limit=100&cursor=100"])
        {
            assert_eq!(req.method(), "GET");
            assert_eq!(req.uri().path(), "/v2/orgs/42/members");
            assert_eq!(req.uri().query(), Some(query));
            assert!(req.body().is_empty());
        }
        drop(sent);
        for status in [302, 403, 429] {
            let client = agent(
                "api.miro.com",
                "Bearer sample",
                [response(status, json!({}))],
                &requests,
            );
            assert!(
                adapter
                    .enrich(&client, "sample", &policy, roster.as_bytes(), date)
                    .is_err()
            );
        }
        for (key, value) in [
            ("id", json!("1")),
            ("type", json!("team-member")),
            ("active", json!(false)),
            ("email", json!("other@example.com")),
            ("license", json!("standard")),
            ("licenseAssignedAt", json!("2026-11-01T10:00:00Z")),
            ("lastActivityAt", json!("2026-12-02T00:00:00Z")),
        ] {
            let mut bad = last.clone();
            bad["data"][0][key] = value;
            let client = agent(
                "api.miro.com",
                "Bearer sample",
                [response(200, first.clone()), response(200, bad)],
                &requests,
            );
            assert!(
                adapter
                    .enrich(&client, "sample", &policy, roster.as_bytes(), date)
                    .is_err(),
                "{key}"
            );
        }
        for (key, value) in [
            ("cursor", json!("")),
            ("cursor", json!("99")),
            ("size", json!(99)),
            ("limit", json!(50)),
            ("type", json!("error")),
        ] {
            let mut bad = first.clone();
            bad[key] = value;
            let client = agent(
                "api.miro.com",
                "Bearer sample",
                [response(200, bad)],
                &requests,
            );
            assert!(
                adapter
                    .enrich(&client, "sample", &policy, roster.as_bytes(), date)
                    .is_err()
            );
        }
    }
}
