use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::cli::{history, managed};
use crate::figma::mock::{POLICY, client, inactive, people_csv, response, user, users};

const PEOPLE: [&str; 3] = ["ada@example.com", "bea@example.com", "cy@example.com"];
const PRICING: &str = r#"
    [billing]
    model = "per_assignment"
    currency = "USD"
    monthly_price_cents = { full = 2000, dev = 1000, collab = 500 }
"#;

fn interact<T>(
    input: &str,
    run: impl FnOnce(&mut Terminal<'_>) -> Result<T>,
) -> (Result<T>, String) {
    let mut input = input.as_bytes();
    let mut out = Vec::new();
    let result = run(&mut Terminal {
        input: Some(&mut input),
        out: &mut out,
        color: false,
    });
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn monthly_checks_freshness_and_consent_before_any_connection() {
    let date = today();
    let csv = std::env::temp_dir().join(format!("seatwise-monthly-{}.csv", std::process::id()));
    fs::write(&csv, people_csv(&PEOPLE, "Full", "2000-02-01")).unwrap();
    let directory = format!(
        "as_of,email,figma_user_id,email_verified,department,groups\n{date},ada@example.com,42,true,Engineering,-\n"
    );
    let config = Config::from_toml_str(POLICY)
        .unwrap()
        .with_directory(directory.as_bytes())
        .unwrap();
    let mut options = Monthly {
        csv: Some(csv.clone()),
        as_of: Some(date),
        inbox: None,
        live: None,
        inventory: None,
        snapshot: None,
        plan: None,
    };
    let (result, screen) = interact("a\nq\n", |ui| run(ui, &config, &options));
    result.unwrap();
    for step in 1..=6 {
        assert!(screen.contains(&format!("[{step}/6]")));
    }
    assert!(screen.contains("1 with verified export-day directory IDs, 2 without"));
    assert!(screen.contains("Offline") && screen.contains("No seats changed"));
    assert!(!screen.contains('@') && !screen.contains("Engineering") && !screen.contains("[a]"));

    options.live = Some(Owner::Figma);
    let (result, screen) = interact("\n", |ui| run(ui, &config, &options));
    result.unwrap();
    assert!(screen.contains("No live requests"));
    options.as_of = Some(jiff::civil::date(2000, 1, 1));
    let (result, screen) = interact("", |ui| run(ui, &config, &options));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("today or yesterday")
    );
    assert!(!screen.contains("Read live"));
    options.as_of = Some(date);
    options.snapshot = Some(csv.with_extension("json"));
    let dry = Config::from_toml_str(&POLICY.replace("dry_run = false", "dry_run = true")).unwrap();
    let (result, _) = interact("", |ui| run(ui, &dry, &options));
    assert!(result.unwrap_err().to_string().contains("dry_run"));
    options.live = Some(Owner::Directory(ProviderKind::Google));
    let (result, _) = interact("", |ui| run(ui, &config, &options));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("only figma, okta and entra")
    );
    assert!(!csv.with_extension("json").exists());
    fs::remove_file(csv).unwrap();
}

#[test]
fn review_reprices_each_subset_and_never_offers_excluded_or_blocked_changes() {
    let config = Config::from_toml_str(&format!("{POLICY}{PRICING}")).unwrap();
    let people = inactive(&PEOPLE);
    let review = Review {
        people: &people,
        config: &config,
        date: today(),
    };
    let (client, requests) = client(
        &config,
        [
            users(&[user("42", PEOPLE[0], "Full"), user("43", PEOPLE[1], "Full")]),
            users(&[user("43", PEOPLE[1], "Full")]),
            response(204, Value::Null),
            users(&[user("43", PEOPLE[1], "View")]),
        ],
    );
    let mut preview = client.reconcile(&people, review.date).unwrap().0;
    let summary =
        std::env::temp_dir().join(format!("seatwise-filtered-{}.json", std::process::id()));
    let snapshot = summary.with_extension("snapshot.json");
    let input = format!(
        "i\n4\nx\n3,999\nx\n2\nx\n3\na\nu\nx\n2\ne\n{}\n\na\n",
        summary.display()
    );
    let (result, screen) = interact(&input, |ui| narrow(ui, &review, &mut preview, true));
    assert!(result.unwrap());
    assert!(screen.contains("Record 4  cy@example.com") && screen.contains("no matching SCIM"));
    assert!(!screen.contains("ada@example.com") && !screen.contains("bea@example.com"));
    assert!(
        screen.contains("No exclusions added") && screen.contains("Temporary exclusions cleared")
    );
    assert!(
        screen.contains("2  Pass individual checks")
            && screen.contains("0  Pass individual checks")
    );
    let (all, eligible) = screen.split_once("Passing provider checks").unwrap();
    assert!(all.contains("USD 60.00") && all.contains("USD 0.00"));
    assert!(
        eligible
            .split_once("[5/6]")
            .unwrap()
            .0
            .contains("USD 20.00")
    );
    assert!(screen.contains("USD 40.00"));
    let report = fs::read_to_string(&summary).unwrap();
    fs::remove_file(summary).unwrap();
    history::parse(report.as_bytes()).unwrap();
    assert!(!report.contains('@'));
    let data: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(data["audited"], 2);
    assert_eq!(data["excluded"], 1);
    assert_eq!(data["changes"], 2);
    assert_eq!(data["seats"][0]["assigned"], 3);
    assert_eq!(data["seats"][0]["projected"], 1);
    assert_eq!(data["billing"]["projected_monthly_cents"], 2000);
    assert_eq!(preview.eligible.len(), 1);
    assert_eq!(preview.eligible[0].record, 3);
    assert_eq!(requests.lock().unwrap().len(), 1);

    let (result, _) = interact("APPLY 1\n", |ui| {
        managed::confirm_and_apply(ui, &client, &preview, &[0], &snapshot, None)
    });
    result.unwrap();
    let events = managed::take_receipt(&snapshot);
    fs::remove_file(snapshot).unwrap();
    assert_eq!(events[0]["records"], json!([3]));
    assert_eq!(events[2]["status"], "verified");
    assert_eq!(
        requests.lock().unwrap()[2].uri().path(),
        "/scim/v2/123/Users/43"
    );
}

#[test]
fn a_live_monthly_preview_cannot_approve_even_when_writes_are_enabled() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let people = inactive(&PEOPLE);
    let review = Review {
        people: &people,
        config: &config,
        date: today(),
    };
    let (client, requests) = client(&config, [users(&[user("42", PEOPLE[0], "Full")])]);
    let (result, screen) = interact("a\nAPPLY 1\nq\n", |ui| {
        managed(ui, &review, client, None, None)
    });
    result.unwrap();
    assert!(screen.contains("Preview only") && screen.contains("No seats changed"));
    assert!(!screen.contains("[a]") && !screen.contains('@'));
    let log = requests.lock().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].method(), "GET");
}

#[test]
fn the_original_plan_must_match_before_an_operator_can_exclude_a_changed_identity() {
    let config = Config::from_toml_str(POLICY).unwrap();
    let csv =
        std::env::temp_dir().join(format!("seatwise-monthly-plan-{}.csv", std::process::id()));
    let path = csv.with_extension("plan.json");
    let snapshot = csv.with_extension("snapshot.json");
    let date = today();
    fs::write(&csv, people_csv(&PEOPLE, "Full", "2000-02-01")).unwrap();
    let save = Action::Preview {
        show_changes: false,
        save_plan: Some(&path),
    };
    let (people, plan) = plan::prepare(save, &config, &csv, date).unwrap();
    let (original, _) = client(&config, [users(&[user("42", PEOPLE[0], "Full")])]);
    let (preview, _) = original.reconcile(&people, date).unwrap();
    plan.unwrap().check_or_save(&original, &preview).unwrap();

    let apply = Action::Apply {
        snapshot: &snapshot,
        plan: Some(&path),
    };
    let (people, plan) = plan::prepare(apply, &config, &csv, date).unwrap();
    let review = Review {
        people: &people,
        config: &config,
        date,
    };
    let (changed, requests) = client(&config, [users(&[user("43", PEOPLE[0], "Full")])]);
    let (result, screen) = interact("x\n2\nq\n", |ui| {
        managed(ui, &review, changed, plan, Some(&snapshot))
    });
    fs::remove_file(csv).unwrap();
    fs::remove_file(path).unwrap();
    assert!(result.unwrap_err().to_string().contains("live proposals"));
    assert!(!screen.contains("Exclude") && !snapshot.exists());
    assert_eq!(requests.lock().unwrap().len(), 1);
}
