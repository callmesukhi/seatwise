use std::fs;
use std::path::Path;

use serde_json::json;

use crate::Seat::{Full, View};
use crate::figma::mock::{Requests, agent};
use crate::okta::mock::*;

use super::*;

#[test]
fn credential_slots_never_cross_apps_auth_schemes_or_verification_tenants() {
    let slot = |policy: &str, figma| {
        let config = Config::from_toml_str(policy).unwrap();
        let entry = credential(config.okta().unwrap(), figma);
        (entry.service, entry.account)
    };
    let oauth = slot(POLICY, false);
    let scim = slot(POLICY, true);
    let ssws = slot(&POLICY.replace("[okta]", "[okta]\nauth='ssws'"), false);
    assert_ne!(oauth, ssws);
    assert_ne!(oauth, scim);
    assert_ne!(ssws, scim);
    assert_ne!(scim.0, "seatwise.figma-scim");
    assert_ne!(slot(&POLICY.replace("123", "124"), true), scim);
    for changed in [
        POLICY.replace("seatwise-example", "other"),
        POLICY.replace("0oaExample", "0oaOther"),
    ] {
        assert_ne!(slot(&changed, false), oauth);
        assert_ne!(slot(&changed, true), scim);
    }
}

#[test]
fn group_discovery_is_copyable_toml_but_does_not_accept_a_changed_mapping() {
    let base = POLICY.split("[okta.groups]").next().unwrap();
    for policy in [base.to_owned(), POLICY.replace("00gFull", "00gOther")] {
        let config = Config::from_toml_str(&policy).unwrap();
        let settings = config.okta().unwrap();
        let mut api = Api::new(settings, "okta-example").unwrap();
        api.intercept(agent(
            settings.domain(),
            "Bearer okta-example",
            discovery().into_iter().map(ok),
            &Requests::default(),
        ));
        let mut out = Vec::new();
        let mut ui = Terminal {
            input: None,
            out: &mut out,
            color: false,
        };
        let result = show_groups(&mut ui, settings, &api);
        assert_eq!(result.is_err(), settings.groups().is_some());
        let output = String::from_utf8(out).unwrap();
        assert!(!output.contains('@') && !output.contains("okta-example"));
        let copied = Config::from_toml_str(&format!("{base}{output}")).unwrap();
        assert_eq!(copied, Config::from_toml_str(POLICY).unwrap());
        if let Ok(mapping) = result {
            assert_eq!(
                mapping,
                serde_json::to_value(copied.okta().unwrap().groups()).unwrap()
            );
        }
    }
}

#[test]
fn previews_omit_individuals_and_group_ids_unless_requested() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let casey = ("42", "casey@example.com");
    for show_changes in [false, true] {
        let (client, requests) = client(
            &config,
            inventory(&[app_user(casey, Full)], &[Full]),
            [scim(casey, Full)],
        );
        let mut out = Vec::new();
        let mut ui = Terminal {
            input: None,
            out: &mut out,
            color: false,
        };
        managed::run(
            &mut ui,
            &config,
            Path::new("examples/people.sample.csv"),
            jiff::civil::date(2026, 12, 20),
            Action::Preview {
                show_changes,
                save_plan: None,
            },
            || Ok(client),
        )
        .unwrap();
        let output = String::from_utf8(out).unwrap();
        assert!(
            output.contains("3  Proposed changes") && output.contains("1  Pass individual checks")
        );
        for detail in [
            "@",
            "casey@example.com",
            "Okta ID 00u42",
            "00gDev",
            "00gFull",
            "Dev Mode use",
        ] {
            assert_eq!(output.contains(detail), show_changes, "{detail}: {output}");
        }
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
}

#[test]
fn receipts_distinguish_a_rejected_add_from_an_uncertain_source_removal() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA], Full);
    for (mut replies, code, stage, outcome) in [
        (
            before_add(ADA, Full),
            403,
            "destination_add_failed",
            "rejected",
        ),
        (
            before_removal(ADA, Full, View, Full),
            503,
            "source_removal_failed",
            "unknown",
        ),
    ] {
        replies.push(crate::figma::mock::response(code, json!(ADA.1)));
        let (writer, _) = client(&config, replies, (0..3).map(|_| scim(ADA, Full)));
        let path =
            std::env::temp_dir().join(format!("seatwise-{}-okta-{stage}.json", std::process::id()));
        let mut answers = &b"APPLY 1\n"[..];
        let mut ui = Terminal {
            input: Some(&mut answers),
            out: &mut Vec::new(),
            color: false,
        };
        assert!(managed::confirm_and_apply(&mut ui, &writer, &plan, &[0], &path, None).is_err());
        let events = managed::take_receipt(&path);
        fs::remove_file(path).unwrap();
        assert_eq!(events[2]["event"], "stopped");
        assert_eq!(events[2]["status"], stage);
        assert_eq!(events[2]["outcome"], outcome);
    }
}

#[test]
fn pending_sync_preserves_the_selected_snapshot_and_stops_before_the_next_person() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let plan = preview(&config, &[ADA, BEA, ("44", "cy@example.com")], Full);
    let mut replies = before_removal(ADA, Full, View, Full);
    replies.push(accepted());
    for _ in 0..4 {
        replies.extend(state(ADA, View, &[View]));
    }
    let (client, requests) = client(&config, replies, (0..7).map(|_| scim(ADA, Full)));
    let path =
        std::env::temp_dir().join(format!("seatwise-{}-okta-pending.json", std::process::id()));
    let mut out = Vec::new();
    let mut input = &b"APPLY 2\n"[..];
    let mut ui = Terminal {
        input: Some(&mut input),
        out: &mut out,
        color: false,
    };
    let error = managed::confirm_and_apply(&mut ui, &client, &plan, &[0, 1], &path, None)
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
    let events = managed::take_receipt(&path);
    fs::remove_file(path).unwrap();
    assert_eq!(events[0]["provider"], "okta");
    assert_eq!(events[2]["status"], "pending");
    assert_eq!(events[2]["not_attempted"], json!([3]));
    let review = String::from_utf8(out).unwrap();
    for field in [
        "0oaExample",
        "Figma tenant 123",
        "Figma ID 42",
        "Okta ID 00u42",
        "ada@example.com",
        "Add group 00gView, verify, then remove group 00gFull",
        "Medium confidence",
        "APPLY 2",
    ] {
        assert!(review.contains(field), "{review}");
    }
    assert!(!review.contains("cy@example.com"));
    assert!(
        error.contains("seat sync pending")
            && error.contains("0 verified, 0 already at target, 1 not attempted"),
        "{error}"
    );
    assert!(!error.contains('@'));
    assert!(
        !saved.contains('@') && !saved.contains("okta-example") && !saved.contains("example-only")
    );
    let data: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["provider"], "okta");
    assert_eq!(data["domain"], "seatwise-example.okta.com");
    assert_eq!(data["app_id"], "0oaExample");
    assert_eq!(data["figma_tenant_id"], "123");
    assert_eq!(data["changes"].as_array().unwrap().len(), 2);
    assert_eq!(
        data["changes"][0],
        json!({
            "record":2, "figma_user_id":"42", "okta_user_id":"00u42",
            "previous_seat":"Full", "target_seat":"View",
            "previous_group_id":"00gFull", "target_group_id":"00gView",
        })
    );
    assert_eq!(data["changes"][1]["okta_user_id"], "00u43");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.method() != "GET").count(), 2);
    assert!(!requests.iter().any(|r| r.uri().path().contains("00u43")));
}
