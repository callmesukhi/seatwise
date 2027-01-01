use std::fs;
use std::path::Path;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::*;
use crate::cli::managed::{confirm_and_apply, show_proposals, summary};
use crate::figma::mock::{POLICY, Reply, client, inactive, response, user, users};

const EMAILS: [&str; 3] = ["ada@example.com", "bea@example.com", "cy@example.com"];

fn snapshot_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("seatwise-{}-{label}.json", std::process::id()))
}

fn inventory_reply() -> Reply {
    users(&[
        user("42", EMAILS[0], "Full"),
        user("43", EMAILS[1], "Full"),
        user("44", EMAILS[2], "Full"),
    ])
}

fn preview(client: &Client<'_>) -> Preview {
    client
        .direct
        .preview(&inactive(&EMAILS), today(), &client.inventory().unwrap())
}

fn review(
    client: &Client<'_>,
    preview: &Preview,
    selected: &[usize],
    input: &str,
    path: &Path,
) -> (Result<()>, String) {
    let mut answers = input.as_bytes();
    let mut out = Vec::new();
    let mut ui = Terminal {
        input: Some(&mut answers),
        out: &mut out,
        color: false,
    };
    let result = confirm_and_apply(&mut ui, client, preview, selected, path, None);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn inventory_and_preview_default_to_counts_not_personal_details() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, _) = client(
        &config,
        [users(&[
            user("42", EMAILS[0], "Full"),
            user("999999", EMAILS[1], "Other"),
        ])],
    );
    let live = client.inventory().unwrap();
    let people = inactive(&EMAILS);
    let preview = client.direct.preview(&people, today(), &live);
    let mut out = Vec::new();
    let mut ui = Terminal {
        input: None,
        out: &mut out,
        color: false,
    };
    inventory(&mut ui, &live, false).unwrap();
    summary(&mut ui, Client::NAME, &people, &preview, live.len()).unwrap();
    let totals = String::from_utf8(out).unwrap();
    assert!(totals.contains("2 users") && totals.contains("1  Unknown"));
    assert!(totals.contains("3  Full -> View") && totals.contains("1  Pass individual checks"));
    assert!(!totals.contains('@') && !totals.contains("999999") && !totals.contains("2000-02-01"));

    let mut out = Vec::new();
    let mut ui = Terminal {
        input: None,
        out: &mut out,
        color: false,
    };
    inventory(&mut ui, &live, true).unwrap();
    show_proposals(&mut ui, &client, &preview).unwrap();
    let details = String::from_utf8(out).unwrap();
    assert!(details.contains("999999  bea@example.com  Unknown"));
    assert!(details.contains("ada@example.com: Full -> View") && details.contains("2000-02-01"));
    assert!(details.contains("cy@example.com: Full -> View  |  Skipped: no matching"));
}

#[test]
fn no_snapshot_or_writes_for_cancel_eof_wrong_count_over_limit_or_expired_approval() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, requests) = client(&config, [inventory_reply()]);
    let mut plan = preview(&client);
    let path = snapshot_path("cancelled");
    for (selected, answer) in [
        (&[][..], "APPLY 0\n"),
        (&[1], "\n"),
        (&[1], "APPLY 1"),
        (&[1], " APPLY 1\n"),
        (&[0, 1], "APPLY 1\n"),
    ] {
        let (result, output) = review(&client, &plan, selected, answer, &path);
        result.unwrap();
        assert!(output.contains("Cancelled"));
    }
    for (selected, answer, message) in [
        (&[0][..], "", "input ended"),
        (&[0, 1, 2], "APPLY 3\n", "max_changes_per_run"),
    ] {
        let (result, _) = review(&client, &plan, selected, answer, &path);
        assert!(result.unwrap_err().to_string().contains(message));
    }
    plan.as_of = jiff::civil::date(2001, 1, 1);
    let (result, _) = review(&client, &plan, &[0], "APPLY 1\n", &path);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("today or yesterday")
    );
    assert!(!path.exists());
    assert!(!path.with_extension("receipt.jsonl").exists());
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn a_snapshot_collision_after_selection_prevents_every_patch() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, requests) = client(&config, [inventory_reply()]);
    let path = snapshot_path("collision");
    fs::File::create_new(&path).unwrap();
    let (result, _) = review(&client, &preview(&client), &[1], "APPLY 1\n", &path);
    assert!(result.unwrap_err().to_string().contains("already exists"));
    assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    fs::remove_file(&path).unwrap();
    assert!(!path.with_extension("receipt.jsonl").exists());
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn a_receipt_collision_after_selection_preserves_the_old_file_and_prevents_submission() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, requests) = client(&config, [inventory_reply()]);
    let path = snapshot_path("receipt-collision");
    let receipt = path.with_extension("receipt.jsonl");
    fs::File::create_new(&receipt).unwrap();
    let (result, _) = review(&client, &preview(&client), &[1], "APPLY 1\n", &path);
    assert!(result.unwrap_err().to_string().contains("already exists"));
    assert_eq!(fs::metadata(&receipt).unwrap().len(), 0);
    fs::remove_file(receipt).unwrap();
    assert!(!path.exists());
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn only_the_selected_identity_is_reviewed_snapshotted_and_changed() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, requests) = client(
        &config,
        [
            inventory_reply(),
            users(&[user("43", EMAILS[1], "Full")]),
            response(204, Value::Null),
            users(&[user("43", EMAILS[1], "View")]),
        ],
    );
    let path = snapshot_path("selected");
    let plan = preview(&client);
    let (result, output) = review(&client, &plan, &[1], "APPLY 1\r\n", &path);
    result.unwrap();
    let events = managed::take_receipt(&path);
    assert_eq!(events[0]["records"], json!([3]));
    assert_eq!(events[1]["event"], "started");
    assert_eq!(events[1]["record"], 3);
    assert_eq!(events[2]["status"], "verified");
    assert_eq!(events[3]["event"], "completed");
    assert_eq!(events[3]["verified"], 1);
    let data = fs::read_to_string(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    fs::remove_file(path).unwrap();
    assert!(!data.contains('@') && !data.contains("example-only"));
    let snapshot: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(snapshot["tenant_id"], "123");
    assert_eq!(snapshot["export_date"], plan.as_of.to_string());
    assert!(
        snapshot["created_at"]
            .as_str()
            .unwrap()
            .parse::<Timestamp>()
            .is_ok()
    );
    assert_eq!(
        snapshot["changes"],
        json!([{
            "record": 3, "user_id": "43", "previous_seat": "Full", "target_seat": "View"
        }])
    );
    assert_eq!(output.matches('@').count(), 1);
    assert!(output.contains("bea@example.com: Full -> View  |  Figma ID 43"));
    assert!(output.contains("Medium confidence") && output.contains("1 verified"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[2].uri().path(), "/scim/v2/123/Users/43");
}

#[test]
fn an_uncertain_second_write_stops_the_remaining_batch_and_preserves_the_snapshot() {
    let config = Config::from_toml_str(
        &POLICY.replace("max_changes_per_run = 2", "max_changes_per_run = 3"),
    )
    .unwrap();
    let (client, requests) = client(
        &config,
        [
            inventory_reply(),
            users(&[user("42", EMAILS[0], "Full")]),
            response(204, Value::Null),
            users(&[user("42", EMAILS[0], "View")]),
            users(&[user("43", EMAILS[1], "Full")]),
            response(503, json!({"private": "example-only"})),
        ],
    );
    let path = snapshot_path("partial");
    let (result, _) = review(&client, &preview(&client), &[0, 1, 2], "APPLY 3\n", &path);
    let error = result.unwrap_err().to_string();
    assert!(error.contains("record 3: PATCH outcome unknown"));
    assert!(error.contains("1 verified, 0 already at target, 1 not attempted"));
    assert!(!error.contains("example-only"));
    let events = managed::take_receipt(&path);
    assert_eq!(events[0]["records"], json!([2, 3, 4]));
    assert_eq!(events[2]["status"], "verified");
    assert_eq!(events[4]["event"], "stopped");
    assert_eq!(events[4]["record"], 3);
    assert_eq!(events[4]["status"], "patch_failed");
    assert_eq!(events[4]["outcome"], "unknown");
    assert_eq!(events[4]["not_attempted"], json!([4]));
    assert_eq!(events.len(), 5);
    let snapshot: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(snapshot["changes"].as_array().unwrap().len(), 3);
    assert_eq!(requests.lock().unwrap().len(), 6);
}

#[test]
fn receipt_separates_an_idempotent_skip_from_a_failed_preflight() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let (client, requests) = client(
        &config,
        [
            inventory_reply(),
            users(&[user("42", EMAILS[0], "View")]),
            users(&[user("43", EMAILS[1], "Dev")]),
        ],
    );
    let path = snapshot_path("preflight");
    assert!(
        review(&client, &preview(&client), &[0, 1], "APPLY 2\n", &path)
            .0
            .is_err()
    );
    let events = managed::take_receipt(&path);
    fs::remove_file(path).unwrap();
    assert_eq!(events[2]["status"], "already_at_target");
    assert_eq!(events[4]["status"], "not_sent");
    assert_eq!(events[4]["not_attempted"], json!([]));
    assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
}
