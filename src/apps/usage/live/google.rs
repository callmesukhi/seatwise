//! Directory users.get for one independently established paid edition.
//! <https://developers.google.com/workspace/admin/directory/v1/guides/manage-users>

use serde_json::Value;

use super::{
    Adapter, Agent, INVALID, Result, Roster, TRANSPORT, column, evidence, http, successful,
};
use crate::apps::{NativeReport, Profile, SourceKind, reports::workspace, usage::DirectoryUser};

pub(super) const USERS: &str = "https://admin.googleapis.com/admin/directory/v1/users";
pub(super) const FIELDS: &str =
    "id,customerId,primaryEmail,lastLoginTime,isAdmin,isDelegatedAdmin,suspended,archived";

pub(crate) struct Lookup<'a> {
    roster: &'a Roster<'a>,
    profile: &'a Profile,
    export: Value,
    period: u32,
}

impl Roster<'_> {
    pub(crate) fn google_licenses<'a>(
        &'a self,
        profile: &'a Profile,
        report: &[u8],
        period: u32,
    ) -> Result<Lookup<'a>> {
        let Adapter::Google(customer) = self.adapter else {
            return Err("use --google-licenses only with a Google Workspace edition");
        };
        let policy = profile.policy.as_ref().ok_or("missing Workspace policy")?;
        if profile.account.as_deref() != Some(*customer) || policy.collector_spec_sha256.is_some() {
            return Err("expected a matching Workspace customer and an unpinned policy");
        }
        if self.assignments() > workspace::LOOKUP_LIMIT {
            return Err("over 1,000 Workspace users; import a complete offline snapshot instead");
        }
        workspace::check_fields(&self.headers, policy)?;
        let count = column(&self.headers, "licenses_assigned")?;
        let (export, mut emails) =
            workspace::license_export(report, profile.scope(), policy, self.as_of, period)?;
        if self.assignments() != emails.len() || self.ids.len() != emails.len() {
            return Err("expected one Workspace assignment per licensed Directory ID");
        }
        for row in &self.records {
            workspace::check_count(&row[count], self.assignments())?;
            let id = &row[self.id];
            if !self.ids.get(id).is_some_and(|email| emails.remove(email)) {
                return Err("expected unique Workspace Directory IDs and licensed primary emails");
            }
            if row[self.license] != policy.plan
                || !matches!(&row[self.protected], "true" | "false")
                || evidence::date(&row[self.assigned], self.as_of).is_none()
            {
                return Err(
                    "verify the Workspace edition, protection and assignment date on every row",
                );
            }
        }
        Ok(Lookup {
            roster: self,
            profile,
            export,
            period,
        })
    }
}

impl Lookup<'_> {
    pub(crate) fn fetch(mut self, agent: &Agent, token: &str) -> Result<Vec<u8>> {
        let auth = http::authorization("Bearer", token).ok_or("invalid application credential")?;
        let roster = self.roster;
        let mut users = Vec::with_capacity(roster.assignments());
        for row in &roster.records {
            let id = &row[roster.id];
            let response = agent
                .get(format!("{USERS}/{id}"))
                .header("Authorization", auth.clone())
                .header("Cache-Control", "no-cache")
                .query("fields", FIELDS)
                .call()
                .map_err(|_| TRANSPORT)?;
            let bytes = successful(response)?
                .body_mut()
                .with_config()
                .limit(16 * 1024)
                .read_to_vec()
                .map_err(|_| INVALID)?;
            // Require named fields and reject duplicates before adding this response to the report.
            let raw: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
            let user: DirectoryUser = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
            if !raw.is_object()
                || user.id != id
                || roster.ids.get(id) != Some(&user.principal(roster.adapter.account())?)
            {
                return Err(
                    "Workspace Directory user does not match the requested licensed identity",
                );
            }
            workspace::check_protection(&user, &row[roster.protected])?;
            user.login(roster.as_of)?;
            users.push(raw);
        }
        self.export["users"] = Value::Array(users);
        let report = serde_json::to_vec(&self.export).map_err(|_| INVALID)?;
        let joined = self.profile.import_report(
            SourceKind::Native(NativeReport::GoogleWorkspace),
            roster.input,
            &report,
            roster.as_of,
            self.period,
        )?;
        self.profile.check_import(&joined, roster.as_of)?;
        Ok(joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figma::mock::{Requests, agent, response};
    use jiff::civil::date;
    use serde_json::json;

    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,licenses_assigned,last_active\n\
        C123,42,lee@example.com,business-standard,false,2025-01-01,2,2026-02-10\n\
        C123,71,jo@example.com,business-standard,true,2025-01-01,2,\n";

    fn profile() -> Profile {
        Profile::parse(
            "office",
            "version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
             [policy]\nplan='business-standard'\ncoverage_days=120\nsignals=['last_login','last_active']\n\
             licenses.business-standard.inactive='review'",
        )
        .unwrap()
    }

    fn licenses() -> Value {
        json!({"customer_id":"C123","as_of":"2026-12-20","pages":[
            {"items":[{"productId":"Google-Apps","skuId":"1010020028","userId":"JO@example.com"}],"nextPageToken":"next"},
            {"pageToken":"next","items":[{"productId":"Google-Apps","skuId":"1010020028","userId":"lee@example.com"}]}
        ]})
    }

    fn user(id: &str, name: &str) -> Value {
        json!({"id":id,"primaryEmail":format!("{name}@example.com"),"customerId":"C123",
            "isAdmin":false,"isDelegatedAdmin":id=="71","suspended":false,"archived":false})
    }

    #[test]
    fn individual_reads_produce_the_same_edition_inventory_as_a_native_import() {
        let profile = profile();
        let day = date(2026, 12, 20);
        let policy = profile.policy.as_ref().unwrap();
        let adapter = Adapter::Google("C123");
        let roster = adapter
            .prepare("office", policy, ROSTER.as_bytes(), day)
            .unwrap();
        let mut lee = user("42", "LEE");
        let jo = user("71", "jo");
        for (login, expected) in [
            (Some("2026-10-03T01:02:03+02:00"), "2026-10-02"),
            (Some("1970-01-01T00:00:00Z"), ""),
            (None, ""),
        ] {
            lee["lastLoginTime"] = json!(login);
            let mut report = licenses();
            let prepared = roster
                .google_licenses(&profile, report.to_string().as_bytes(), 120)
                .unwrap();
            let requests = Requests::default();
            let transport = agent(
                "admin.googleapis.com",
                "Bearer sample",
                [response(200, lee.clone()), response(200, jo.clone())],
                &requests,
            );
            let csv = prepared.fetch(&transport, "sample").unwrap();
            report["users"] = json!([jo, lee]);
            let offline = profile
                .import_report(
                    SourceKind::Native(NativeReport::GoogleWorkspace),
                    ROSTER.as_bytes(),
                    report.to_string().as_bytes(),
                    day,
                    120,
                )
                .unwrap();
            assert_eq!(csv, offline);
            let csv = String::from_utf8(csv).unwrap();
            assert!(csv.lines().nth(1).unwrap().ends_with(&format!(
                ",google-workspace,office,2026-12-20,120,{expected}"
            )));
            assert!(csv.lines().nth(2).unwrap().ends_with(",120,"));
            let requests = requests.lock().unwrap();
            assert_eq!(requests.len(), 2);
            for (request, id) in requests.iter().zip(["42", "71"]) {
                assert_eq!(request.method(), "GET");
                assert_eq!(
                    request.uri().path(),
                    format!("/admin/directory/v1/users/{id}")
                );
                let query = request
                    .uri()
                    .query()
                    .unwrap()
                    .replace("%2C", ",")
                    .replace("%2c", ",");
                assert_eq!(
                    query,
                    "fields=id,customerId,primaryEmail,lastLoginTime,isAdmin,isDelegatedAdmin,suspended,archived"
                );
                assert!(request.body().is_empty());
            }
        }
    }

    #[test]
    fn preflight_requires_only_complete_licensed_holders_before_any_lookup() {
        let profile = profile();
        let policy = profile.policy.as_ref().unwrap();
        let adapter = Adapter::Google("C123");
        let check = |input: &str, report: &str, period| {
            adapter
                .prepare("office", policy, input.as_bytes(), date(2026, 12, 20))?
                .google_licenses(&profile, report.as_bytes(), period)
                .map(|_| ())
        };
        let good = licenses().to_string();
        assert!(check(ROSTER, &good, 10).is_err());
        for roster in [
            ROSTER.replace("42,", "42 ,"),
            ROSTER.replace("42,", "71,"),
            ROSTER.replace("42,", "42/extra,"),
            ROSTER.replace("lee@", "alias@"),
            ROSTER.replace(",2,", ",3,"),
            ROSTER.replace(",true,", ",,"),
            ROSTER.replace("2025-01-01", ""),
            ROSTER.replace("business-standard", "enterprise-plus"),
            ROSTER.replace("last_active", "unmapped"),
        ] {
            assert!(check(&roster, &good, 120).is_err(), "{roster}");
        }
        for (path, value) in [
            ("/customer_id", json!("C456")),
            ("/as_of", json!("2026-12-19")),
            ("/pages/0/nextPageToken", Value::Null),
            ("/pages/1/pageToken", json!("wrong")),
            ("/pages/0/items/0/userId", json!("lee@example.com")),
            ("/pages/0/items/0/skuId", json!("1010020020")),
            (
                "/pages/1/items/0",
                json!(["Google-Apps", "1010020028", "lee@example.com"]),
            ),
        ] {
            let mut report = licenses();
            *report.pointer_mut(path).unwrap() = value;
            assert!(check(ROSTER, &report.to_string(), 120).is_err(), "{path}");
        }
        for extra in ["users", "service_events"] {
            let mut report = licenses();
            report[extra] = json!([]);
            assert!(check(ROSTER, &report.to_string(), 120).is_err());
        }
        let duplicate = good.replace("\"skuId\":", "\"skuId\":\"other\",\"skuId\":");
        assert!(check(ROSTER, &duplicate, 120).is_err());
        let mut large = format!("{}\n", ROSTER.lines().next().unwrap());
        let mut items = Vec::new();
        for id in 1..=1001 {
            large.push_str(&format!(
                "C123,{id},u{id}@example.com,business-standard,false,2025-01-01,1000,\n"
            ));
            items.push(json!({"productId":"Google-Apps","skuId":"1010020028","userId":format!("u{id}@example.com")}));
            if id == 1000 {
                let report =
                    json!({"customer_id":"C123","as_of":"2026-12-20","pages":[{"items":items}]});
                check(&large, &report.to_string(), 120).unwrap();
            }
        }
        assert!(
            check(&large, &good, 120)
                .unwrap_err()
                .contains("over 1,000")
        );
    }

    #[test]
    fn stop_before_the_next_user_on_mismatched_or_incomplete_directory_evidence() {
        let profile = profile();
        let policy = profile.policy.as_ref().unwrap();
        let adapter = Adapter::Google("C123");
        let roster = adapter
            .prepare("office", policy, ROSTER.as_bytes(), date(2026, 12, 20))
            .unwrap();
        let mut incomplete = user("42", "lee");
        incomplete.as_object_mut().unwrap().remove("archived");
        let mut replies = vec![
            response(200, incomplete),
            response(200, user("71", "jo")),
            response(200, user("42", "alias")),
            response(
                200,
                json!([
                    "42",
                    "C123",
                    "lee@example.com",
                    null,
                    false,
                    false,
                    false,
                    false
                ]),
            ),
            response(403, json!({"details":"private"})),
            response(429, json!({"details":"private"})),
        ];
        for (field, value) in [
            ("customerId", json!("C321")),
            ("isAdmin", json!(true)),
            ("isDelegatedAdmin", json!(true)),
            ("suspended", json!(true)),
            ("archived", json!(true)),
            ("lastLoginTime", json!("2026-12-21T00:00:00Z")),
            ("lastLoginTime", json!("invalid")),
        ] {
            let mut record = user("42", "lee");
            record[field] = value;
            replies.push(response(200, record));
        }
        for reply in replies {
            let requests = Requests::default();
            let transport = agent("admin.googleapis.com", "Bearer sample", [reply], &requests);
            let error = roster
                .google_licenses(&profile, licenses().to_string().as_bytes(), 120)
                .unwrap()
                .fetch(&transport, "sample")
                .unwrap_err();
            assert!(!error.contains('@') && !error.contains("private"));
            assert_eq!(requests.lock().unwrap().len(), 1);
        }
    }
}
