use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::apps::{NativeReport, SourceKind};
use crate::cli::apps::reader::tests::reader_workspace;
use crate::figma::mock::{Reply, Requests, agent, response};

const SETTINGS: &str = "version=1\napplication='microsoft-365'\nworkspace='productivity'\n\
    account='10000000-0000-0000-0000-000000000001'\n\
    [policy]\nplan='spe-e3'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
    signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']";
const ROSTER: &str = include_str!("../../../../examples/microsoft-365.roster.csv");
const REPORT: &str = include_str!("../../../../examples/microsoft-365.licenses.json");
const HOST: &str = "graph.microsoft.com";
const NEXT: &str = "https://graph.microsoft.com/v1.0/users?%24skiptoken=more%2B%3D";
const OTHER: &str = "aa000000-0000-0000-0000-000000000001";

fn replies(report: &Value) -> [Value; 5] {
    let mut product = report["sku"].clone();
    product["id"] = json!("private-subscription-key");
    product["accountName"] = json!("private");
    let mut other = product.clone();
    other["id"] = json!("unrelated-subscription");
    other["skuId"] = json!(OTHER);
    other["skuPartNumber"] = json!("OTHER");
    let skus = json!({"value":[other, product]});
    let mut users = report["users"].as_array().unwrap().clone();
    for user in &mut users {
        user["assignedLicenses"] = json!([
            {"skuId":product["skuId"],"disabledPlans":user["licenseAssignmentStates"][0]["disabledPlans"]},
            {"skuId":OTHER,"disabledPlans":[]}
        ]);
        user["displayName"] = json!("private");
        user["licenseAssignmentStates"][0]["lastUpdatedDateTime"] = json!("private");
        let mut state = user["licenseAssignmentStates"][0].clone();
        state["skuId"] = json!(OTHER);
        user["licenseAssignmentStates"]
            .as_array_mut()
            .unwrap()
            .push(state);
    }
    let unrelated = json!({"id":OTHER, "userPrincipalName":"additional@example.com",
        "accountEnabled":true, "assignedLicenses":[], "licenseAssignmentStates":[]});
    [
        json!({"value":[{"id":report["tenant_id"]}]}),
        skus.clone(),
        json!({"@odata.count":6, "value":[unrelated], "@odata.nextLink":NEXT}),
        json!({"value":users}),
        skus,
    ]
}

fn mock(pages: impl IntoIterator<Item = Reply>, requests: &Requests) -> ureq::Agent {
    agent(HOST, "Bearer synthetic", pages, requests)
}

#[test]
fn suite_reader_saves_only_the_checked_sku_and_rechecks_the_private_inputs() {
    reader_workspace("graph-suite", || {
        fs::create_dir("seatwise.d").unwrap();
        fs::create_dir("incoming").unwrap();
        let path = "seatwise.d/office.toml";
        fs::write(path, SETTINGS).unwrap();
        let profile = load("office").unwrap();
        let reader = Reader::new("office", &profile).unwrap();
        let day = today();
        let roster = ROSTER.replace("2026-12-20", &day.to_string());
        let file = Path::new("users.csv");
        let out = Path::new("incoming/licenses.json");
        fs::write(file, &roster).unwrap();
        let report: Value =
            serde_json::from_str(&REPORT.replace("2026-12-20", &day.to_string())).unwrap();
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: None,
            out: &mut screen,
            color: false,
        };
        let requests = Requests::default();
        let connect = || {
            Ok((
                mock(replies(&report).map(|page| response(200, page)), &requests),
                zeroize::Zeroizing::new("synthetic".into()),
            ))
        };
        reader
            .collect_with(&mut ui, file, None, false, || panic!("offline check"))
            .unwrap();
        reader
            .collect_with(&mut ui, file, Some(out), false, || {
                fs::write(file, roster.replace("2026-09-01", "2026-08-31")).unwrap();
                connect()
            })
            .unwrap_err();
        assert!(!out.exists());
        fs::write(file, &roster).unwrap();
        reader
            .collect_with(&mut ui, file, Some(out), false, || {
                fs::write(path, SETTINGS.replace("180", "120")).unwrap();
                connect()
            })
            .unwrap_err();
        assert!(!out.exists());
        fs::write(path, SETTINGS).unwrap();
        requests.lock().unwrap().clear();
        reader
            .collect_with(&mut ui, file, Some(out), false, connect)
            .unwrap();
        reader
            .collect_with(&mut ui, file, Some(out), false, || panic!("overwrite"))
            .unwrap_err();
        let captured = requests.lock().unwrap();
        assert_eq!(captured.len(), 5);
        assert!(
            captured
                .iter()
                .all(|r| r.method() == "GET" && r.body().is_empty())
        );
        assert_eq!(captured[0].uri().path(), "/v1.0/organization");
        assert_eq!(captured[1].uri(), captured[4].uri());
        assert_eq!(captured[1].uri().path(), "/v1.0/subscribedSkus");
        assert_eq!(
            captured[2].uri().query().unwrap(),
            "$select=id,userPrincipalName,accountEnabled,assignedLicenses,licenseAssignmentStates"
        );
        assert_eq!(captured[3].uri().to_string(), NEXT);
        let saved = fs::read(out).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), report);
        profile
            .import_report(
                SourceKind::Native(NativeReport::MicrosoftLicenses),
                roster.as_bytes(),
                &saved,
                day,
                180,
            )
            .unwrap();
        let text = String::from_utf8(screen).unwrap();
        assert!(
            text.contains("Saved 5") && text.contains(&crate::hex_digest(Sha256::digest(&saved)))
        );
        assert!(!text.contains('@') && !text.contains("10000000-") && !text.contains("synthetic"));
        let mut answers = &b"13\n?365 productivity\n1\n4\n5\n3\nmissing.csv\nusers.csv\n\
            incoming/licenses.json\nabsent/roster.json\nnew.csv\ncancelled.json\n\n\n"[..];
        let mut screen = Vec::new();
        super::super::home(
            &mut Terminal {
                input: Some(&mut answers),
                out: &mut screen,
                color: false,
            },
            Path::new("seatwise.toml"),
        )
        .unwrap();
        let screen = String::from_utf8(screen).unwrap();
        assert!(screen.contains("File not found") && screen.contains("file already exists"));
        assert!(screen.contains("Cancelled. No credential read"));
        assert!(answers.is_empty());
        assert_eq!(fs::read(out).unwrap(), saved);
        assert!(!Path::new("cancelled.json").exists());
    });
}

#[test]
fn suite_reader_follows_empty_pages_and_keeps_e5_separate() {
    let edition = |s: &str| {
        s.replace("SPE_E3", "SPE_E5").replace(
            "05e9a617-0261-4cee-bb44-138d3ef5d965",
            "06ebc4ee-1bb5-47dd-8120-11324bc54e06",
        )
    };
    let profile = Profile::parse("office", &SETTINGS.replace("spe-e3", "spe-e5")).unwrap();
    let source = SuiteReader::new(&profile).unwrap();
    let roster = edition(ROSTER);
    let day = jiff::civil::date(2026, 12, 20);
    assert!(source.prepare(ROSTER.as_bytes(), day).is_err());
    let prepared = source.prepare(roster.as_bytes(), day).unwrap();
    let report: Value = serde_json::from_str(&edition(REPORT)).unwrap();
    let mut pages = replies(&report).to_vec();
    pages.insert(3, json!({"value":[], "@odata.nextLink":"https://graph.microsoft.com/v1.0/users?$skiptoken=final"}));
    let agent = mock(
        pages.into_iter().map(|p| response(200, p)),
        &Requests::default(),
    );
    let saved = prepared.fetch(&agent, "synthetic").unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), report);
}

#[test]
fn suite_reader_rejects_scope_drift_incomplete_pages_and_unproven_grants() {
    let day = jiff::civil::date(2026, 12, 20);
    let profile = Profile::parse("office", SETTINGS).unwrap();
    let source = SuiteReader::new(&profile).unwrap();
    let prepared = source.prepare(ROSTER.as_bytes(), day).unwrap();
    let report = serde_json::from_str(REPORT).unwrap();
    let edits: &[fn(&mut [Value; 5])] = &[
        |p: &mut [Value; 5]| p[0]["value"][0]["id"] = json!(OTHER),
        |p| p[1]["value"][1]["consumedUnits"] = json!(4),
        |p| p[1]["value"][1]["prepaidUnits"]["warning"] = json!(1),
        |p| p[1]["value"][1]["skuPartNumber"] = json!("OFFICE365"),
        |p| p[1]["value"][0]["skuPartNumber"] = json!("SPE_E3"),
        |p| p[1]["@odata.nextLink"] = json!(NEXT),
        |p| p[2]["@odata.nextLink"] = json!("https://example.com/v1.0/users?$skiptoken=t"),
        |p| p[2]["@odata.nextLink"] = json!(format!("{NEXT}&$filter=changed")),
        |p| p[2]["@odata.count"] = json!(5),
        |p| p[3]["@odata.nextLink"] = json!(NEXT),
        |p| p[3]["value"][0]["id"] = json!(OTHER),
        |p| p[3]["value"][0]["assignedLicenses"] = json!([]),
        |p| {
            p[3]["value"][0]["assignedLicenses"][1] =
                p[3]["value"][0]["assignedLicenses"][0].clone()
        },
        |p| p[3]["value"][0]["assignedLicenses"][0]["disabledPlans"] = json!([OTHER]),
        |p| p[3]["value"][4]["assignedLicenses"][0]["disabledPlans"] = json!([]),
        |p| p[3]["value"][4]["licenseAssignmentStates"][0]["disabledPlans@odata.count"] = json!(2),
        |p| p[3]["value"][0]["licenseAssignmentStates@odata.count"] = json!(4),
        |p| p[3]["value"][0]["licenseAssignmentStates"] = json!([]),
        |p| p[3]["value"][0]["licenseAssignmentStates@odata.nextLink"] = json!(NEXT),
        |p| {
            p[3]["value"][0]["licenseAssignmentStates"]
                .as_array_mut()
                .unwrap()
                .remove(1);
        },
        |p| {
            p[3]["value"][1]["licenseAssignmentStates"][0]
                .as_object_mut()
                .unwrap()
                .remove("assignedByGroup");
        },
        |p| {
            p[3]["value"][1]["licenseAssignmentStates"][0]
                .as_object_mut()
                .unwrap()
                .remove("error");
        },
        |p| p[3]["value"][1]["licenseAssignmentStates"][0]["error"] = json!("Other"),
        |p| p[3]["value"][4]["userPrincipalName"] = json!("changed@example.com"),
        |p| p[3]["value"][3]["accountEnabled"] = json!(true),
        |p| p[4]["value"][1]["id"] = json!("different-subscription"),
    ];
    for (index, edit) in edits.iter().enumerate() {
        let mut pages = replies(&report);
        edit(&mut pages);
        let agent = mock(pages.map(|page| response(200, page)), &Requests::default());
        assert!(
            prepared.fetch(&agent, "synthetic").is_err(),
            "accepted change {index}"
        );
    }
    for status in [302, 401, 403, 429, 500] {
        let agent = mock([response(status, json!("private"))], &Requests::default());
        assert!(
            !prepared
                .fetch(&agent, "synthetic")
                .unwrap_err()
                .contains("private")
        );
    }
}
