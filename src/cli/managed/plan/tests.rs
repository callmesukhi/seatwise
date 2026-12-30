use std::fs;
use std::path::PathBuf;

use super::*;
use crate::Seat::Full;
use crate::cli::{Terminal, managed};
use crate::entra::mock as entra;
use crate::figma::mock::{self, people_csv, user, users};
use crate::okta::mock as okta;

struct Files {
    csv: PathBuf,
    plan: PathBuf,
    snapshot: PathBuf,
}

impl Files {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir().join(format!("seatwise-{}-{label}", std::process::id()));
        let csv = base.with_extension("csv");
        fs::write(&csv, people_csv(&[okta::ADA.1], "Full", "2000-02-01")).unwrap();
        Self {
            csv,
            plan: base.with_extension("plan.json"),
            snapshot: base.with_extension("json"),
        }
    }

    fn save(&self) -> Action<'_> {
        Action::Preview {
            show_changes: false,
            save_plan: Some(&self.plan),
        }
    }

    fn compare(&self) -> Action<'_> {
        Action::Apply {
            snapshot: &self.snapshot,
            plan: Some(&self.plan),
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        fs::remove_file(&self.csv).unwrap();
        if self.plan.exists() {
            fs::remove_file(&self.plan).unwrap();
        }
        assert!(!self.snapshot.exists());
    }
}

fn save_direct(files: &Files) -> Vec<u8> {
    let dry = Config::from_toml_str(&mock::POLICY.replace("dry_run = false", "")).unwrap();
    let (reader, requests) = mock::client(&dry, [users(&[user("42", okta::ADA.1, "Full")])]);
    let mut out = Vec::new();
    let mut ui = Terminal {
        input: None,
        out: &mut out,
        color: false,
    };
    managed::run(&mut ui, &dry, &files.csv, today(), files.save(), || {
        Ok(reader)
    })
    .unwrap();
    let screen = String::from_utf8(out).unwrap();
    assert!(screen.contains("Apply disabled") && screen.contains("not approval"));
    assert!(!screen.contains('@') && !screen.contains("2000-02-01"));
    assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    fs::read(&files.plan).unwrap()
}

#[test]
fn dry_run_plan_binds_the_original_bytes_and_policy_but_does_not_authorize() {
    let files = Files::new("inputs");
    let saved = save_direct(&files);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&files.plan).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let data: Value = serde_json::from_slice(&saved).unwrap();
    let row = &data["preview"]["changes"][0];
    assert_eq!(row["record"], 2);
    assert_eq!(row["user_id"], "42");
    assert_eq!(row["confidence"], "Medium");
    assert!(row["reason"].as_str().unwrap().contains("2000-02-01"));
    assert!(!data.to_string().contains('@') && !data.to_string().contains("example-only"));
    let config = Config::from_toml_str(&format!(
        "{}\n[billing]\nmodel='per_assignment'\ncurrency='USD'\nmonthly_price_cents={{full=10,dev=5,collab=1}}",
        mock::POLICY
    )).unwrap();
    let date = today();
    let (people, plan) = prepare(files.compare(), &config, &files.csv, date).unwrap();
    let (client, requests) = mock::client(&config, [users(&[user("42", okta::ADA.1, "Full")])]);
    let preview = client.reconcile(&people, date).unwrap().0;
    plan.unwrap().check_or_save(&client, &preview).unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(prepare(files.save(), &config, &files.csv, date).is_err());
    assert!(
        prepare(
            files.compare(),
            &config,
            &files.csv,
            date.yesterday().unwrap()
        )
        .is_err()
    );
    for change in [
        mock::POLICY.replace("123", "999"),
        mock::POLICY.replace("44", "45"),
        mock::POLICY.replace("max_changes_per_run = 2", "max_changes_per_run = 1"),
        format!("{}\nprotected_users=['other@example.com']", mock::POLICY),
        format!("{}\nprotected_groups=['Operations']", mock::POLICY),
        format!(
            "{}\nminimum_seat_by_department={{Design='Full'}}",
            mock::POLICY
        ),
        format!("{}\n[inactivity_days]\ndev_mode=45", mock::POLICY),
        okta::POLICY.to_owned(),
    ] {
        let changed = Config::from_toml_str(&change).unwrap();
        assert!(prepare(files.compare(), &changed, &files.csv, date).is_err());
    }
    let directory = format!(
        "as_of,email,figma_user_id,email_verified,department,groups\n{date},ada@example.com,42,true,Design,-\n"
    );
    let changed = config.clone().with_directory(directory.as_bytes()).unwrap();
    assert!(prepare(files.compare(), &changed, &files.csv, date).is_err());
    // A change that doesn't affect the parsed records must still invalidate review.
    fs::OpenOptions::new()
        .append(true)
        .open(&files.csv)
        .unwrap()
        .write_all(b"\n")
        .unwrap();
    assert!(prepare(files.compare(), &config, &files.csv, date).is_err());
    assert_eq!(fs::read(&files.plan).unwrap(), saved);
}

#[test]
fn live_identity_or_seat_drift_and_edited_files_stop_before_selection() {
    let files = Files::new("drift");
    let saved = save_direct(&files);
    let config = Config::from_toml_str(mock::POLICY).unwrap();
    let mut edited: Value = serde_json::from_slice(&saved).unwrap();
    let reformatted = serde_json::to_vec(&edited).unwrap();
    edited["preview"]["changes"][0]["target_seat"] = json!("Dev");
    for (id, seat, bytes) in [
        ("43", "Full", saved.clone()),
        ("42", "Full", reformatted),
        ("42", "View", saved),
        ("42", "Full", serde_json::to_vec_pretty(&edited).unwrap()),
    ] {
        fs::write(&files.plan, bytes).unwrap();
        let (reader, requests) = mock::client(&config, [users(&[user(id, okta::ADA.1, seat)])]);
        let mut input = &b"APPLY 1\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut Vec::new(),
            color: false,
        };
        let error = managed::run(
            &mut ui,
            &config,
            &files.csv,
            today(),
            files.compare(),
            || Ok(reader),
        )
        .unwrap_err();
        assert!(error.to_string().contains("live proposals"));
        assert_eq!(input, b"APPLY 1\n");
        assert!(requests.lock().unwrap().iter().all(|r| r.method() == "GET"));
    }
    fs::write(&files.plan, b"not a plan").unwrap();
    assert!(prepare(files.compare(), &config, &files.csv, today()).is_err());
    fs::File::create(&files.plan)
        .unwrap()
        .set_len(MAX_MIB * 1024 * 1024 + 1)
        .unwrap();
    assert!(prepare(files.compare(), &config, &files.csv, today()).is_err());
}

#[test]
fn plans_bind_identity_provider_groups_and_app_roles() {
    fn check<P: Provider>(label: &str, config: &Config, client: P, evidence: &str) {
        let files = Files::new(label);
        let (people, plan) = prepare(files.save(), config, &files.csv, today()).unwrap();
        let preview = client.reconcile(&people, today()).unwrap().0;
        plan.unwrap().check_or_save(&client, &preview).unwrap();
        let saved = fs::read_to_string(&files.plan).unwrap();
        assert!(saved.contains(evidence) && !saved.contains('@'));
        fs::write(&files.plan, saved.replace(evidence, "other")).unwrap();
        let (_, plan) = prepare(files.compare(), config, &files.csv, today()).unwrap();
        assert!(plan.unwrap().check_or_save(&client, &preview).is_err());
    }
    let config = Config::from_toml_str(okta::POLICY).unwrap();
    let (client, _) = okta::client(
        &config,
        okta::inventory(&[okta::app_user(okta::ADA, Full)], &[Full]),
        [okta::scim(okta::ADA, Full)],
    );
    check("okta-plan", &config, client, "00gView");
    let config = Config::from_toml_str(entra::POLICY).unwrap();
    let (client, _) = entra::client(
        &config,
        entra::inventory(&[entra::ADA], Full),
        [entra::scim(entra::ADA, Full)],
    );
    check("entra-plan", &config, client, entra::role(Full));
}
