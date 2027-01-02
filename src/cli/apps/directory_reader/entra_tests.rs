use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::cli::apps::reader::tests::reader_workspace;
use crate::figma::mock::{Reply, Requests, agent, response};

const TENANT: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
const RESOURCE: &str = "dddddddd-dddd-dddd-dddd-dddddddddddd";
const PERSON: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
const ROLE: &str = "11111111-1111-1111-1111-111111111111";
const HOST: &str = "graph.microsoft.com";
const MAP: &str = "version=1\napplication='custom'\nworkspace='art'\naccount='art42'\n\
    tenant_id='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'\n\
    service_principal_id='dddddddd-dddd-dddd-dddd-dddddddddddd'\n\
    roles.pro={id='11111111-1111-1111-1111-111111111111',value='Studio.Pro'}\n";

fn profile(map: &str) -> String {
    format!(
        "version=1\napplication='custom'\nworkspace='art'\naccount='art42'\n\
         grants={{assignments='assignments.csv',memberships='members.csv'}}\n\
         [policy]\nowner='entra'\nlicenses.pro.inactive='review'\n\
         [direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='incoming/observed.json'\n",
        crate::hex_digest(Sha256::digest(map))
    )
}

fn org() -> Reply {
    response(
        200,
        json!({"value":[{"id":TENANT, "displayName":"private"}]}),
    )
}

fn resource() -> Value {
    json!({"id":RESOURCE, "accountEnabled":true, "appRoleAssignmentRequired":true,
        "servicePrincipalType":"Application", "appRoles":[{"id":ROLE, "value":"Studio.Pro",
        "isEnabled":true,"allowedMemberTypes":["User"]}]})
}

fn app() -> Reply {
    let mut data = resource();
    data["@odata.context"] = json!("private");
    data["appRoles"][0]["description"] = json!("private");
    response(200, data)
}

fn grant() -> Value {
    json!({"id":"grant-A","principalId":PERSON,"principalType":"User","resourceId":RESOURCE,
        "appRoleId":ROLE,"deletedDateTime":null})
}

fn collection() -> String {
    format!("https://{HOST}/v1.0/servicePrincipals/{RESOURCE}/appRoleAssignedTo?")
}

fn empty_page(next: &str) -> Reply {
    response(200, json!({"value":[], "@odata.nextLink":next}))
}

#[test]
fn first_report_setup_pins_the_map_without_claiming_or_replacing_evidence() {
    reader_workspace("first-direct-report", || {
        fs::create_dir("seatwise.d").unwrap();
        fs::create_dir("incoming").unwrap();
        let path = "seatwise.d/art.toml";
        let original = profile(MAP);
        let original = original.split_once("[direct_check]").unwrap().0;
        fs::write(path, original).unwrap();
        fs::write("map.toml", MAP).unwrap();
        let pin = crate::hex_digest(Sha256::digest(MAP));
        let edit = |answers: &str| -> Result<String> {
            let mut screen = Vec::new();
            let mut input = answers.as_bytes();
            crate::cli::apps::wizard::edit(
                &mut Terminal {
                    input: Some(&mut input),
                    out: &mut screen,
                    color: false,
                },
                "art",
            )?;
            Ok(String::from_utf8(screen)?)
        };
        let setup = format!("18\nmap.toml\n{pin}\n:new\nincoming/first.json\n");
        fs::write("map.toml", format!("{MAP}\n")).unwrap();
        assert!(edit(&format!("{setup}y\n")).is_err());
        fs::write("map.toml", MAP).unwrap();
        fs::write("exists.json", "original").unwrap();
        for target in ["missing/report.json", "incoming/name.csv", "exists.json"] {
            let answers = setup.replace("incoming/first.json", target);
            assert!(edit(&format!("{answers}y\n")).is_err());
        }
        assert!(edit(&format!("19\nmap.toml\n{pin}\n:new\n")).is_err());
        edit(&format!("{setup}\n")).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        assert_eq!(fs::read_dir("seatwise.d").unwrap().count(), 1);
        let screen = edit(&format!("{setup}y\n")).unwrap();
        assert!(screen.contains("block audits") && screen.contains(":entra-read"));
        assert!(!screen.contains("All directory assignments matched"));
        let saved = fs::read_to_string(path).unwrap();
        assert!(edit(&format!("{setup}y\n")).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), saved);
        let reader = Reader::open("art", Provider::Entra).unwrap();
        let check = reader.profile.direct_check.as_ref().unwrap();
        assert_eq!(check.map_sha256, pin);
        let output = check.report.as_deref().unwrap();
        assert_eq!(output, Path::new("incoming/first.json"));
        let mut input = &b"art\n3\n1\n:saved\n\n"[..];
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        guided(
            &mut ui,
            Provider::Entra,
            &crate::cli::apps::profiles().unwrap(),
        )
        .unwrap();
        assert!(!output.exists());
        reader
            .collect_with(
                &mut ui,
                1,
                Destination::saved(&reader.profile).unwrap(),
                || {
                    let replies = [
                        org(),
                        app(),
                        response(200, json!({"value":[grant()]})),
                        app(),
                    ];
                    Ok((
                        agent(HOST, "Bearer sample", replies, &Requests::default()),
                        zeroize::Zeroizing::new("sample".into()),
                    ))
                },
            )
            .unwrap();
        let screen = String::from_utf8(screen).unwrap();
        assert!(screen.contains("incoming/first.json") && screen.contains("Cancelled."));
        assert!(check_output(output).is_err());
        assert_eq!(fs::read_to_string("exists.json").unwrap(), "original");
    });
}

#[test]
fn dated_provider_delivery_rechecks_the_destination_and_retains_earlier_files() {
    reader_workspace("entra-daily", || {
        fs::create_dir("seatwise.d").unwrap();
        fs::create_dir("incoming").unwrap();
        fs::write("map.toml", MAP).unwrap();
        let settings = "seatwise.d/art.toml";
        let original = profile(MAP);
        fs::write(settings, original.split_once("[direct_check]").unwrap().0).unwrap();
        let pin = crate::hex_digest(Sha256::digest(MAP));
        let answers =
            format!("18\nmap.toml\n{pin}\n:new\n:inbox\nincoming\ny\nart\n3\n1\n:saved\n\n");
        let mut input = answers.as_bytes();
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        crate::cli::apps::wizard::edit(&mut ui, "art").unwrap();
        guided(
            &mut ui,
            Provider::Entra,
            &crate::cli::apps::profiles().unwrap(),
        )
        .unwrap();
        assert_eq!(fs::read_dir("incoming").unwrap().count(), 0);
        let reader = Reader::open("art", Provider::Entra).unwrap();
        let saved = || Destination::saved(&reader.profile).unwrap();
        let day = today();
        let path = PathBuf::from(format!("incoming/assignments-{day}.json"));
        let stage = path.with_extension("tmp");
        let older = inbox_path(&reader.profile, day.yesterday().unwrap()).unwrap();
        fs::write(&older, "earlier").unwrap();
        let blocked = || panic!("unexpected credential read");
        let wrong_day =
            Destination::Inbox(inbox_path(&reader.profile, day.tomorrow().unwrap()).unwrap());
        assert!(reader.collect_with(&mut ui, 1, wrong_day, blocked).is_err());
        fs::write(&stage, "busy").unwrap();
        assert!(reader.collect_with(&mut ui, 1, saved(), blocked).is_err());
        assert_eq!(fs::read_to_string(&stage).unwrap(), "busy");
        fs::remove_file(&stage).unwrap();
        let connect = || {
            let replies = [
                org(),
                app(),
                response(200, json!({"value":[grant()]})),
                app(),
            ];
            Ok((
                agent(HOST, "Bearer sample", replies, &Requests::default()),
                zeroize::Zeroizing::new("sample".into()),
            ))
        };
        assert!(
            reader
                .collect_with(&mut ui, 1, saved(), || {
                    fs::write(&path, "late").unwrap();
                    connect()
                })
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "late");
        fs::remove_file(&path).unwrap();
        reader.collect_with(&mut ui, 1, saved(), connect).unwrap();
        assert!(reader.collect_with(&mut ui, 1, saved(), blocked).is_err());
        let report = fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&report).unwrap()["as_of"],
            day.to_string()
        );
        let output = String::from_utf8(screen).unwrap();
        assert!(
            output.contains("Cancelled.") && output.contains(&format!("assignments-{day}.json"))
        );
        assert!(output.contains(&crate::hex_digest(Sha256::digest(&report))));
        assert_eq!(fs::read_to_string(older).unwrap(), "earlier");
        assert!(!stage.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    });
}

#[test]
fn verifies_tenant_then_saves_only_complete_incoming_grants() {
    reader_workspace("entra-roles", || {
        fs::create_dir("seatwise.d").unwrap();
        fs::create_dir("incoming").unwrap();
        fs::write("seatwise.d/art.toml", profile(MAP)).unwrap();
        fs::write("map.toml", MAP).unwrap();
        assert!(Reader::open("art", Provider::Okta).is_err());
        let reader = Reader::open("art", Provider::Entra).unwrap();
        assert_eq!(
            reader.credential.account,
            format!("{TENANT} / app {RESOURCE}")
        );
        let path = Path::new("incoming/observed.json");
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: None,
            out: &mut screen,
            color: false,
        };
        let requests = Requests::default();
        let select = "id,principalId,principalType,resourceId,appRoleId,deletedDateTime";
        let next = format!(
            "{}%24select={}&$skiptoken=example%2B%2F%3D",
            collection(),
            select.replace(',', "%2C")
        );
        let connect = || {
            let mut row = grant();
            row["principalDisplayName"] = json!("kai@example.com");
            let replies = [
                org(),
                app(),
                empty_page(&next),
                response(200, json!({"@odata.count":1,"value":[row]})),
                app(),
            ];
            Ok((
                agent(HOST, "Bearer sample", replies, &requests),
                zeroize::Zeroizing::new("sample".into()),
            ))
        };
        reader
            .collect_with(&mut ui, 1, Destination::File(path), || {
                fs::write("map.toml", format!("{MAP}\n")).unwrap();
                connect()
            })
            .unwrap_err();
        assert!(!path.exists());
        fs::write("map.toml", MAP).unwrap();
        requests.lock().unwrap().clear();
        reader
            .collect_with(&mut ui, 1, Destination::File(path), connect)
            .unwrap();
        let log = requests.lock().unwrap();
        assert_eq!(log.len(), 5);
        assert!(
            log.iter()
                .all(|request| request.method() == "GET" && request.body().is_empty())
        );
        assert_eq!(
            log[0].uri().path_and_query().unwrap().as_str(),
            "/v1.0/organization?$select=id"
        );
        assert_eq!(
            log[1].uri().path(),
            format!("/v1.0/servicePrincipals/{RESOURCE}")
        );
        assert_eq!(log[1].uri(), log[4].uri());
        assert_eq!(
            log[2].uri().to_string(),
            format!("{}$select={select}", collection())
        );
        assert_eq!(log[3].uri().to_string(), next);
        let bytes = fs::read(path).unwrap();
        let saved: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            saved,
            json!({
                "kind":"entra_app_roles","version":1,"as_of":today().to_string(),"tenant_id":TENANT,
                "complete":true,"total":1,"service_principal":resource(),
                "pages":[{"has_more":true,"value":[]},{"has_more":false,"value":[grant()]}],
            })
        );
        let output = String::from_utf8(screen).unwrap();
        assert!(output.contains(&crate::hex_digest(Sha256::digest(&bytes))));
        for hidden in [
            TENANT,
            RESOURCE,
            PERSON,
            ROLE,
            "grant-A",
            "private",
            "@",
            "skiptoken",
            "sample",
        ] {
            assert!(!output.contains(hidden));
        }
    });
}

#[test]
fn refuses_incomplete_or_ambiguous_graph_evidence() {
    let new = |map: &str| {
        EntraReader::new(
            &Profile::parse("art", &profile(map)).unwrap(),
            map.as_bytes(),
        )
    };
    assert!(new(&MAP.replace("Studio.Pro", ".invalid")).is_err());
    let reader = new(MAP).unwrap();
    let refuse = |replies: Vec<Reply>, count| {
        let agent = agent(HOST, "Bearer sample", replies, &Requests::default());
        let message = reader.fetch(&agent, "sample", today(), count).unwrap_err();
        for hidden in [TENANT, RESOURCE, PERSON, "private", "skiptoken", "sample"] {
            assert!(!message.contains(hidden));
        }
    };
    for data in [
        json!({"value":[{"id":RESOURCE}]}),
        json!({"value":[{"id":TENANT}],"@odata.nextLink":null}),
        json!({"value":[{"id":TENANT},{"id":TENANT}]}),
    ] {
        refuse(vec![response(200, data)], 1);
    }
    for status in [302, 401, 403, 429, 500] {
        refuse(vec![response(status, json!({"error":"private"}))], 1);
    }
    let valid = || response(200, json!({"value":[grant()]}));
    let mut partial = resource();
    partial["appRoles@odata.nextLink"] = json!("private");
    refuse(vec![org(), response(200, partial)], 1);
    for (pointer, value) in [
        ("/id", json!(TENANT)),
        ("/accountEnabled", json!(false)),
        ("/appRoleAssignmentRequired", json!(false)),
        ("/appRoles/0/value", json!("Other")),
        (
            "/appRoles/0/allowedMemberTypes",
            json!(["User", "Application"]),
        ),
        ("/appRoles/0/isEnabled", json!(false)),
    ] {
        let mut changed = resource();
        *changed.pointer_mut(pointer).unwrap() = value;
        refuse(vec![org(), response(200, changed.clone())], 1);
        refuse(vec![org(), app(), valid(), response(200, changed)], 1);
    }
    let url = format!("{}$skiptoken=example", collection());
    for bad in [
        url.replace(HOST, "other.example.com"),
        url.replace(RESOURCE, PERSON),
        url.replace("appRoleAssignedTo", "appRoleAssignments"),
        format!("{url}&$filter=private"),
        format!("{url}&$select=id"),
        format!("{url}&%24skiptoken=other"),
        format!("{url}#fragment"),
    ] {
        refuse(vec![org(), app(), empty_page(&bad)], 1);
    }
    refuse(vec![org(), app(), empty_page(&url), empty_page(&url)], 1);
    refuse(vec![org(), app(), valid()], 2);
    refuse(
        vec![
            org(),
            app(),
            response(200, json!({"@odata.count":2,"value":[grant()]})),
        ],
        1,
    );
    refuse(
        vec![
            org(),
            app(),
            response(200, json!({"value":[grant(),grant()]})),
        ],
        2,
    );
    for (key, bad) in [
        ("principalType", json!("Group")),
        ("principalType", json!("ServicePrincipal")),
        ("resourceId", json!(PERSON)),
        ("appRoleId", json!(PERSON)),
        ("deletedDateTime", json!("2025-01-02T00:00:00Z")),
    ] {
        let mut row = grant();
        row[key] = bad;
        refuse(vec![org(), app(), response(200, json!({"value":[row]}))], 1);
    }
    let mut row = grant();
    row.as_object_mut().unwrap().remove("deletedDateTime");
    refuse(vec![org(), app(), response(200, json!({"value":[row]}))], 1);
    let duplicate = json!({"value":[grant()]})
        .to_string()
        .replace("\"id\":", "\"id\":\"private\",\"id\":");
    let raw = ureq::http::Response::builder()
        .status(200)
        .body(ureq::Body::builder().data(duplicate))
        .unwrap();
    refuse(vec![org(), app(), Ok(raw)], 1);
}
