use std::fs;
use std::path::Path;

use serde_json::json;

use super::*;
use crate::Seat::{Dev, Full, View};
use crate::entra::mock::*;
use crate::figma::mock::Requests;
use crate::http::READ_ATTEMPTS;

fn capture(f: impl FnOnce(&mut Terminal<'_>) -> Result<()>) -> (Result<()>, String) {
    let mut out = Vec::new();
    let result = f(&mut Terminal {
        input: None,
        out: &mut out,
        color: false,
    });
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn credentials_are_separate_for_graph_figma_and_each_connection() {
    let slots = |policy: &str| {
        let config = Config::from_toml_str(policy).unwrap();
        [false, true].map(|figma| {
            let entry = credential(config.entra().unwrap(), figma);
            (entry.service, entry.account)
        })
    };
    let original = slots(POLICY);
    assert_ne!(original[0], original[1]);
    for policy in [
        POLICY.replace(TENANT, &uid(ADA)),
        POLICY.replace(APP, &uid(BEA)),
        POLICY.replace("123", "124"),
    ] {
        let changed = slots(&policy);
        assert_ne!(changed[0], original[0]);
        assert_ne!(changed[1], original[1]);
    }
}

#[test]
fn discovered_toml_is_copyable_but_mapping_drift_is_an_error() {
    let base = POLICY.split("[entra.groups]").next().unwrap();
    for policy in [base.to_owned(), POLICY.replace(group(Full), &uid(ADA))] {
        let config = Config::from_toml_str(&policy).unwrap();
        let settings = config.entra().unwrap();
        let mut graph = Graph::new(settings, "graph-example").unwrap();
        intercept(&mut graph, discovered(), &Requests::default());
        let mut mapping = None;
        let (result, output) = capture(|ui| {
            mapping = Some(show_groups(ui, &graph)?);
            Ok(())
        });
        assert_eq!(result.is_err(), settings.groups().is_some());
        let copied = Config::from_toml_str(&format!("{base}{output}")).unwrap();
        assert_eq!(copied, Config::from_toml_str(POLICY).unwrap());
        if let Some(mapping) = mapping {
            assert_eq!(
                mapping,
                serde_json::to_value(copied.entra().unwrap().groups()).unwrap()
            );
        }
        assert!(!output.contains('@') && !output.contains("graph-example"));
        assert!(output.contains(role(Full)));
    }
}

#[test]
fn preview_keeps_emails_assignments_and_activity_out_of_aggregate_output() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let person = ("42", "casey@example.com");
    for show_changes in [false, true] {
        let (client, requests) = client(&config, inventory(&[person], Full), [scim(person, Full)]);
        let (result, output) = capture(|ui| {
            managed::run(
                ui,
                &config,
                Path::new("examples/people.sample.csv"),
                jiff::civil::date(2026, 12, 20),
                Action::Preview {
                    show_changes,
                    save_plan: None,
                },
                || Ok(client),
            )
        });
        result.unwrap();
        assert!(
            output.contains("3  Proposed changes") && output.contains("1  Pass individual checks")
        );
        for detail in [
            "@",
            "Figma ID 42",
            &uid(person),
            group(Full),
            group(Dev),
            role(Dev),
            "Dev Mode use",
        ] {
            assert_eq!(output.contains(detail), show_changes, "{detail}: {output}");
        }
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
}

#[test]
fn pending_sync_stops_the_batch_and_preserves_only_the_approved_selection_for_rechecking() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let excluded = ("44", "cy@example.com");
    let plan = preview(&config, &[ADA, excluded, BEA], Full);
    let mut graph = after_removal(Full, View);
    for _ in 0..READ_ATTEMPTS {
        graph.extend(state(ADA, &[View], &[View]));
    }
    let (writer, requests) = client(
        &config,
        graph,
        (0..READ_ATTEMPTS + 3).map(|_| scim(ADA, Full)),
    );
    let path = std::env::temp_dir().join(format!(
        "seatwise-{}-entra-pending.json",
        std::process::id()
    ));
    let mut out = Vec::new();
    let mut answers = &b"APPLY 1\nAPPLY 2\r\n"[..];
    let mut ui = Terminal {
        input: Some(&mut answers),
        out: &mut out,
        color: false,
    };
    let limit =
        managed::confirm_and_apply(&mut ui, &writer, &plan, &[0, 1, 2], &path, None).unwrap_err();
    assert!(limit.to_string().contains("max_changes_per_run"));
    managed::confirm_and_apply(&mut ui, &writer, &plan, &[0, 2], &path, None).unwrap();
    assert!(!path.exists() && requests.lock().unwrap().is_empty());
    let error = managed::confirm_and_apply(&mut ui, &writer, &plan, &[0, 2], &path, None)
        .unwrap_err()
        .to_string();
    let saved = fs::read_to_string(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let dry_run = Config::from_toml_str(&POLICY.replace("dry_run = false", "")).unwrap();
    let records = parse_snapshot(
        &managed::read_snapshot(&path).unwrap(),
        Policy::new(&dry_run).unwrap(),
    );
    let events = managed::take_receipt(&path);
    fs::remove_file(path).unwrap();
    assert_eq!(events[0]["provider"], "entra");
    assert_eq!(events[0]["records"], json!([2, 4]));
    assert_eq!(events[2]["status"], "pending");
    assert_eq!(events[2]["not_attempted"], json!([4]));
    let records = records.unwrap();
    let review = String::from_utf8(out).unwrap();
    for item in [
        TENANT,
        APP,
        "Figma tenant 123",
        ADA.1,
        BEA.1,
        &uid(ADA),
        group(View),
        role(View),
        group(Full),
        role(Full),
        "assigned-only",
        "APPLY 2",
    ] {
        assert!(review.contains(item), "{review}");
    }
    assert!(!review.contains(excluded.1));
    assert!(
        error.contains("entra verify")
            && error.contains("0 verified, 0 already at target, 1 not attempted")
    );
    assert!(!error.contains('@'));
    for item in ["@", &uid(excluded), "graph-example", "example-only"] {
        assert!(!saved.contains(item), "{saved}");
    }
    let data: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["changes"].as_array().unwrap().len(), 2);
    assert_eq!(
        data["changes"][0],
        json!({
            "record":2, "figma_user_id":"42", "assignment":{
                "entra_user_id":uid(ADA),
                "source":{"seat":"Full", "group_id":group(Full), "role_id":role(Full)},
                "destination":{"seat":"View", "group_id":group(View), "role_id":role(View)}
            }
        })
    );
    assert_eq!(data["changes"][1]["record"], 4);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.method() != "GET").count(), 2);
    assert!(
        !requests
            .iter()
            .any(|r| r.uri().to_string().contains(&uid(BEA)))
    );

    for (show_records, second) in [(false, Full), (true, Full), (true, View)] {
        let mut graph = discovered();
        graph.extend(state(ADA, &[View], &[View]));
        graph.extend(state(BEA, &[second], &[second]));
        let (verifier, requests) = client(&dry_run, graph, [scim(ADA, View), scim(BEA, second)]);
        let results = verifier.verify(&records).unwrap();
        let (result, output) =
            capture(|ui| managed::show_verification(ui, Some("Entra"), &results, show_records));
        assert_eq!(result.is_ok(), second == View);
        if second == Full {
            assert!(
                output.contains("1  Verified at target") && output.contains("1  Still at source")
            );
        } else {
            assert!(output.contains("2  Verified at target"));
        }
        for item in ["Record 2", "Record 4"] {
            assert_eq!(output.contains(item), show_records);
        }
        for item in ["@", "Record 3", &uid(ADA), &uid(BEA), group(View), APP] {
            assert!(!output.contains(item));
        }
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
}
