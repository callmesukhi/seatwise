//! End-to-end tests for the `seatwise` binary.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

use seatwise::Config;

const SAMPLE: &str = "examples/people.sample.csv";
const POLICY: &str = "examples/seatwise.toml";

fn seatwise(args: &[&str]) -> Output {
    run_in(Path::new(env!("CARGO_MANIFEST_DIR")), args)
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seatwise"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("failed to run seatwise")
}

struct Workspace(PathBuf);

impl Workspace {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("seatwise-{}-{label}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // Windows can briefly retain a handle on a just-exited test executable.
        #[cfg(windows)]
        for delay in [20, 50, 100, 250, 500] {
            match fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(err) if err.raw_os_error() == Some(32) => {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                Err(err) => panic!("cannot remove {}: {err}", self.0.display()),
            }
        }
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("output is UTF-8")
}

#[test]
fn help_lists_every_subcommand() {
    let output = seatwise(&["--help"]);
    assert!(output.status.success());
    let stdout = text(&output.stdout);
    for subcommand in [
        "demo",
        "install",
        "home",
        "audit",
        "init",
        "doctor",
        "figma",
        "okta",
        "entra",
        "activity",
        "notify",
        "check-receipt",
        "capture-observations",
        "history",
        "provider",
        "monthly",
        "app",
        "review",
        "decide",
        "snapshot",
        "verify",
        "contracts",
        "report",
        "renewals",
    ] {
        assert!(
            stdout.contains(subcommand),
            "help is missing {subcommand}:\n{stdout}"
        );
    }
    assert!(stdout.contains("never deactivates"), "{stdout}");
    for (provider, discover) in [
        ("figma", "inventory"),
        ("okta", "groups"),
        ("entra", "groups"),
    ] {
        let help = seatwise(&[provider, "--help"]);
        assert!(help.status.success());
        for command in ["login", "logout", discover, "preview", "apply", "verify"] {
            assert!(text(&help.stdout).contains(command));
        }
        let verify = seatwise(&[provider, "verify", "--help"]);
        let help = text(&verify.stdout);
        assert!(
            verify.status.success()
                && help.contains("--snapshot")
                && help.contains("--show-records")
        );
        assert!(help.contains("GET only") && help.contains("bind SCIM accounts"));
    }
}

#[test]
fn demo_reprices_sample_choices_without_opening_or_changing_the_workspace() {
    let dir = Workspace::new("demo-isolation");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let output = run(&["demo"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    let summary = text(&output.stdout);
    assert!(summary.contains("17 assignments | 5 proposals | 5 need review | 7 kept"));
    assert!(summary.contains("USD 109.00 per month | Figma is unpriced"));
    let renewal: Vec<_> = summary
        .lines()
        .skip_while(|s| !s.starts_with("Potential annual"))
        .skip(1)
        .take(3)
        .map(|s| s.split_whitespace().last().unwrap())
        .collect();
    assert_eq!(renewal, ["270.00", "432.00", "378.00"]);
    assert!(summary.contains("raise next month's bill by USD 4.50"));
    assert!(!summary.contains("Record ") && !summary.contains('@'));

    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let profile = dir.0.join("seatwise.d/sample.toml");
    fs::write(&profile, "not a valid profile").unwrap();
    fs::write(dir.0.join("seatwise.toml"), "not a valid policy").unwrap();
    assert_eq!(run(&["demo"]).stdout, output.stdout);
    let detailed = run(&["demo", "--show-proposals"]);
    assert!(detailed.status.success());
    let cases = text(&detailed.stdout);
    assert_eq!(cases.matches("Record ").count(), 5);
    assert!(cases.contains("Full -> View") && cases.contains("active without recent premium"));
    assert!(!cases.contains('@'));
    for flag in ["--config", "--directory", "--export"] {
        assert!(!run(&["demo", flag, "private.csv"]).status.success());
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    assert_eq!(fs::read_to_string(profile).unwrap(), "not a valid profile");
}

#[test]
fn monthly_requires_a_terminal_one_source_and_an_explicit_owner_for_approval() {
    for args in [
        vec!["monthly", SAMPLE, "--inbox", "."],
        vec!["monthly", "--as-of", "2026-12-20", "--inbox", "."],
        vec!["monthly", "--snapshot", "batch.json"],
        vec!["monthly", "--live", "figma", "--plan", "review.json"],
        vec!["monthly", "--live", "okta", "--live", "entra"],
        vec!["monthly", "--live", "google", "--yes"],
    ] {
        assert_eq!(seatwise(&args).status.code(), Some(2), "{args:?}");
    }
    let result = seatwise(&["--config", POLICY, "monthly", "--live", "figma"]);
    assert!(!result.status.success() && text(&result.stderr).contains("interactive terminal"));
}

#[test]
fn directory_cli_resolves_local_ids_but_never_offers_membership_writes() {
    let dir = Workspace::new("provider");
    fs::write(
        dir.0.join("seatwise.toml"),
        r#"
        mode = "identity_provider"
        figma_plan = "enterprise"
        [providers.custom]
        directory_id = "example"
        figma_tenant_id = "123"
        groups = { full = "g1", dev = "g2", collab = "g3", view = "g4" }
    "#,
    )
    .unwrap();
    let groups: Vec<_> = (1..=4)
        .map(|i| {
            serde_json::json!({
                "id":format!("g{i}"),"name":format!("Example {i}"),"control":"unknown"
            })
        })
        .collect();
    let inventory = serde_json::json!({
        "version":1,"directory_id":"example","figma_tenant_id":"123",
        "as_of":jiff::tz::TimeZone::UTC.to_datetime(jiff::Timestamp::now()).date().to_string(),
        "groups":groups, "users":[]
    });
    fs::write(dir.0.join("example.inventory.json"), inventory.to_string()).unwrap();
    let output = run_in(
        &dir.0,
        &[
            "provider",
            "custom",
            "groups",
            "--inventory",
            "example.inventory.json",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("dev = \"g2\"  # Example 2 (Unknown)"));
    let missing = run_in(&dir.0, &["provider", "custom", "groups"]);
    assert!(!missing.status.success() && text(&missing.stderr).contains("--inventory"));
    for kind in [
        "google",
        "onelogin",
        "jumpcloud",
        "pingone",
        "keycloak",
        "custom",
    ] {
        let output = run_in(&dir.0, &["provider", kind, "apply"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(text(&output.stderr).contains("'apply'"));
    }
}

const ENTRA: &str = r#"
    mode = "identity_provider"
    figma_plan = "enterprise"
    [safety]
    dry_run = false
    [policies]
    apply_downgrades = true
    [entra]
    tenant_id = "11111111-1111-1111-1111-111111111111"
    service_principal_id = "22222222-2222-2222-2222-222222222222"
    figma_tenant_id = "123"
    [entra.groups]
    full = "33333333-3333-3333-3333-333333333333"
    dev = "44444444-4444-4444-4444-444444444444"
    collab = "55555555-5555-5555-5555-555555555555"
    view = "66666666-6666-6666-6666-666666666666"
"#;

const OKTA: &str = r#"
    mode = "identity_provider"
    figma_plan = "enterprise"
    [safety]
    dry_run = false
    [policies]
    apply_downgrades = true
    [okta]
    domain = "seatwise-example.okta.com"
    app_id = "0oaExample"
    figma_tenant_id = "123"
    [okta.groups]
    full = "00gFull"
    dev = "00gDev"
    collab = "00gCollab"
    view = "00gView"
"#;

const DIRECT: &str = r#"
    mode = "figma_direct"
    figma_plan = "enterprise"
    [figma_direct]
    tenant_id = "123"
    allowed_user_ids = ["42"]
    [safety]
    dry_run = false
    [policies]
    apply_downgrades = true
"#;

#[test]
fn figma_checks_mode_plan_and_tenant_before_access_and_leaves_audits_offline() {
    let dir = Workspace::new("direct");
    let path = dir.0.join("seatwise.toml");
    for (policy, hint) in [
        (String::new(), "mode"),
        (
            DIRECT.replacen("figma_direct", "identity_provider", 1),
            "mode",
        ),
        (
            DIRECT.replace("enterprise", "government"),
            "commercial Enterprise",
        ),
        (
            DIRECT.replace("enterprise", "education_k12"),
            "commercial Enterprise",
        ),
        (
            "mode = 'figma_direct'\nfigma_plan = 'enterprise'".into(),
            "tenant_id",
        ),
        (
            format!("{DIRECT}\n[figma_direct.credentials]\ntoken = 'do-not-print'"),
            "line",
        ),
    ] {
        fs::write(&path, policy).unwrap();
        let output = run_in(&dir.0, &["figma", "inventory"]);
        let error = text(&output.stderr);
        assert!(!output.status.success() && error.contains(hint), "{error}");
        assert!(!error.contains("do-not-print"));
    }
    fs::write(&path, DIRECT).unwrap();
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    assert!(run_in(&dir.0, &["doctor", "people.csv"]).status.success());
    let audit = run_in(&dir.0, &["audit", "people.csv", "--as-of", "2026-12-20"]);
    assert!(audit.status.success());
    assert!(text(&audit.stdout).contains("3  Proposed changes"));
    assert!(!text(&audit.stdout).contains('@'));
    let preview = run_in(
        &dir.0,
        &["figma", "preview", "missing.csv", "--as-of", "2026-12-20"],
    );
    assert!(!preview.status.success() && text(&preview.stderr).contains("cannot open People CSV"));
}

#[test]
fn okta_rejects_incomplete_or_wrong_provider_policies_locally_and_keeps_audits_offline() {
    let dir = Workspace::new("okta");
    let path = dir.0.join("seatwise.toml");
    for (policy, message) in [
        (DIRECT.to_owned(), "identity_provider"),
        (
            OKTA.split("[okta]").next().unwrap().to_owned(),
            "configure [okta]",
        ),
        (
            OKTA.replace("enterprise", "government"),
            "commercial Figma Enterprise",
        ),
        (
            OKTA.replace("[okta]", "[okta]\ntoken = 'do-not-print'"),
            "line",
        ),
        (
            OKTA.replace("seatwise-example.okta.com", "example.com"),
            "domain",
        ),
    ] {
        fs::write(&path, policy).unwrap();
        let result = run_in(&dir.0, &["okta", "groups"]);
        let error = text(&result.stderr);
        assert!(
            !result.status.success() && error.contains(message),
            "{error}"
        );
        assert!(!error.contains("do-not-print"));
    }
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    fs::write(&path, OKTA.split("[okta.groups]").next().unwrap()).unwrap();
    let preview = run_in(
        &dir.0,
        &["okta", "preview", "people.csv", "--as-of", "2026-12-20"],
    );
    assert!(!preview.status.success() && text(&preview.stderr).contains("configure [okta.groups]"));
    fs::write(&path, OKTA).unwrap();
    let direct = run_in(&dir.0, &["figma", "inventory"]);
    assert!(!direct.status.success() && text(&direct.stderr).contains("figma_direct"));
    assert!(run_in(&dir.0, &["doctor", "people.csv"]).status.success());
    let audit = run_in(&dir.0, &["audit", "people.csv", "--as-of", "2026-12-20"]);
    assert!(audit.status.success() && text(&audit.stdout).contains("3  Proposed changes"));
    assert!(!text(&audit.stdout).contains('@'));
    let preview = run_in(
        &dir.0,
        &["okta", "preview", "missing.csv", "--as-of", "2026-12-20"],
    );
    assert!(!preview.status.success() && text(&preview.stderr).contains("cannot open People CSV"));
}

#[test]
fn entra_checks_configuration_before_credential_access_and_keeps_audits_offline() {
    let dir = Workspace::new("entra");
    let path = dir.0.join("seatwise.toml");
    for (config, hint) in [
        (DIRECT.to_owned(), "identity_provider"),
        (OKTA.to_owned(), "configure [entra]"),
        (
            ENTRA.replace("enterprise", "education_k12"),
            "commercial Figma Enterprise",
        ),
        (
            ENTRA.replace("[entra]", "[entra]\ntoken = 'do-not-print'"),
            "line",
        ),
        (
            ENTRA.split("[entra.groups]").next().unwrap().to_owned(),
            "configure [entra.groups]",
        ),
    ] {
        fs::write(&path, config).unwrap();
        let output = run_in(
            &dir.0,
            &["entra", "preview", "people.csv", "--as-of", "2026-12-20"],
        );
        let error = text(&output.stderr);
        assert!(!output.status.success() && error.contains(hint), "{error}");
        assert!(!error.contains("do-not-print"));
    }
    fs::write(&path, ENTRA).unwrap();
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    assert!(run_in(&dir.0, &["doctor", "people.csv"]).status.success());
    let audit = run_in(&dir.0, &["audit", "people.csv", "--as-of", "2026-12-20"]);
    assert!(audit.status.success() && text(&audit.stdout).contains("3  Proposed changes"));
    assert!(!text(&audit.stdout).contains('@'));
    assert!(text(&run_in(&dir.0, &["okta", "groups"]).stderr).contains("configure [okta]"));
}

#[test]
fn verification_rejects_bad_files_and_write_options_before_credential_access() {
    let dir = Workspace::new("verification");
    let snapshot = dir.0.join("before.json");
    let data = r#"{"provider":"okta","changes":["do-not-print"]}"#;
    for (provider, policy, name) in [
        ("figma", DIRECT, "Figma Direct"),
        ("okta", OKTA, "Okta"),
        ("entra", ENTRA, "Entra"),
    ] {
        fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
        let args = [provider, "verify", "--snapshot", "before.json"];
        fs::write(&snapshot, data).unwrap();
        let output = run_in(&dir.0, &args);
        assert!(
            !output.status.success()
                && text(&output.stderr).contains(&format!("invalid {name} snapshot"))
        );
        assert!(!text(&output.stderr).contains("do-not-print"));
        assert_eq!(fs::read_to_string(&snapshot).unwrap(), data);
        fs::write(&snapshot, vec![b' '; 1024 * 1024 + 1]).unwrap();
        let output = run_in(&dir.0, &args);
        assert!(!output.status.success() && text(&output.stderr).contains("1 MiB"));
        for flag in ["--apply", "--resume", "--rollback", "--yes"] {
            let mut invalid = args.to_vec();
            invalid.push(flag);
            assert_eq!(run_in(&dir.0, &invalid).status.code(), Some(2));
        }
        assert!(!dir.0.join("before.receipt.jsonl").exists());
    }
}

#[test]
fn credentials_and_approval_cannot_be_supplied_on_the_command_line_or_piped() {
    let dir = Workspace::new("interactive");
    let path = dir.0.join("seatwise.toml");
    for args in [
        vec!["figma", "login", "do-not-print"],
        vec!["figma", "login", "--token", "do-not-print"],
        vec!["okta", "login", "do-not-print"],
        vec!["okta", "login", "--figma", "do-not-print"],
        vec!["entra", "login", "--token=do-not-print"],
        vec!["provider", "google", "login", "do-not-print"],
        vec![
            "provider",
            "custom",
            "login",
            "--figma",
            "--token=do-not-print",
        ],
        vec!["activity", "login", "--token=do-not-print"],
        vec![
            "notify",
            "--config",
            "seatwise.toml",
            "login",
            "do-not-print",
        ],
        vec![
            "entra",
            "--config",
            "seatwise.toml",
            "login",
            "--figma",
            "do-not-print",
        ],
        vec![
            "okta",
            "--config",
            "seatwise.toml",
            "login",
            "--token=do-not-print",
        ],
        vec![
            "figma",
            "--config",
            "seatwise.toml",
            "login",
            "--token=do-not-print",
        ],
    ] {
        let output = run_in(&dir.0, &args);
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(text(&output.stderr).contains("hidden prompt"));
        assert!(!text(&output.stderr).contains("do-not-print"));
    }
    let now = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    for (provider, policy) in [("figma", DIRECT), ("okta", OKTA), ("entra", ENTRA)] {
        fs::write(&path, policy).unwrap();
        for command in ["login", "logout"] {
            let output = run_in(&dir.0, &[provider, command]);
            assert!(!output.status.success() && text(&output.stderr).contains("terminal"));
            if provider != "figma" {
                let output = run_in(&dir.0, &[provider, command, "--figma"]);
                assert!(!output.status.success() && text(&output.stderr).contains("terminal"));
            }
        }
        let args = [
            provider,
            "apply",
            "people.csv",
            "--as-of",
            &now,
            "--snapshot",
            "before.json",
        ];
        let output = run_in(&dir.0, &args);
        assert!(!output.status.success() && text(&output.stderr).contains("interactive terminal"));
        let mut planned = args.to_vec();
        planned.extend(["--plan", "review.json"]);
        let output = run_in(&dir.0, &planned);
        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains("interactive terminal"));
        let save = run_in(
            &dir.0,
            &[
                provider,
                "preview",
                "people.csv",
                "--as-of",
                "2000-01-01",
                "--save-plan",
                "review.json",
            ],
        );
        assert_eq!(save.status.code(), Some(1));
        assert!(text(&save.stderr).contains("today or yesterday"));
        assert!(!dir.0.join("review.json").exists());
        let mut bypass = args.to_vec();
        bypass.push("--yes");
        assert!(!run_in(&dir.0, &bypass).status.success());
        let mut stale = args;
        stale[4] = "2000-01-01";
        let output = run_in(&dir.0, &stale);
        assert!(!output.status.success() && text(&output.stderr).contains("today or yesterday"));
        let output = run_in(
            &dir.0,
            &[provider, "preview", "people.csv", "--as-of", "invalid"],
        );
        assert!(!output.status.success() && text(&output.stderr).contains("YYYY-MM-DD"));
        fs::write(&path, policy.replace("dry_run = false", "")).unwrap();
        let output = run_in(&dir.0, &args);
        assert!(!output.status.success() && text(&output.stderr).contains("dry_run"));
        assert!(!dir.0.join("before.json").exists());
    }
}

#[test]
fn version_prints_the_package_version() {
    let output = seatwise(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        text(&output.stdout).trim(),
        format!("seatwise {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn setup_requires_consent_and_never_overwrites_a_policy() {
    let dir = Workspace::new("init");
    let path = dir.0.join("seatwise.toml");
    let output = run_in(&dir.0, &["init"]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("--defaults"));
    assert!(!path.exists());
    assert!(!run_in(&dir.0, &["doctor"]).status.success());

    assert!(run_in(&dir.0, &["init", "--defaults"]).status.success());
    assert_eq!(Config::load(&path).unwrap(), Config::default());
    assert!(run_in(&dir.0, &["doctor"]).status.success());
    let custom = "[policies]\nguest_handling = 'exclude'\n";
    fs::write(&path, custom).unwrap();
    let output = run_in(&dir.0, &["init", "--defaults"]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("already exists"));
    assert_eq!(fs::read_to_string(&path).unwrap(), custom);
}

#[test]
fn audit_requires_the_export_and_a_strict_utc_date_without_a_terminal() {
    for args in [
        vec!["audit", SAMPLE],
        vec!["audit", "--as-of", "2026-12-20"],
        vec!["audit", SAMPLE, "--as-of", "2026-02-29"],
        vec!["audit", SAMPLE, "--as-of", "2026-12-20T12:00Z"],
    ] {
        let output = seatwise(&args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(text(&output.stderr).contains("YYYY-MM-DD"));
    }
}

#[test]
fn redirected_audits_show_totals_and_only_explicitly_requested_people() {
    let args = ["--config", POLICY, "audit", SAMPLE, "--as-of", "2026-12-20"];
    let output = seatwise(&args);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let summary = text(&output.stdout);
    for expected in [
        "12 audited, 0 excluded, 0 quarantined",
        "3  Proposed changes",
        "1  Full -> Dev",
        "4  Manual reviews",
        "5  Keep current seat",
        "No seats changed",
    ] {
        assert!(summary.contains(expected), "{summary}");
    }
    assert!(!summary.contains(['@', '\x1b']));
    assert!(output.stderr.is_empty());

    for (group, count, evidence) in [
        ("changes", 3, "Dev Mode use on 2026-12-16"),
        ("proposals", 0, "Record 4: Full -> Dev (preview only)"),
        ("reviews", 4, "no dated product activity"),
        ("keeps", 5, "Organization administrators are protected"),
        ("all", 12, "casey@example.com"),
        ("summary", 0, "No seats changed"),
    ] {
        let mut request = args.to_vec();
        request.extend(["--show", group]);
        let output = seatwise(&request);
        assert!(output.status.success());
        let detail = text(&output.stdout);
        assert!(detail.starts_with(&summary));
        assert_eq!(detail.matches('@').count(), count, "{group}");
        assert!(detail.contains(evidence), "{detail}");
    }
}

#[test]
fn doctor_identifies_bad_records_while_audit_preserves_usable_people_and_policy() {
    let dir = Workspace::new("import");
    let policy = "[policies]\nguest_handling = 'exclude'\nprotected_users = ['casey@example.com']";
    fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
    let sample = include_str!("../examples/people.sample.csv");
    let csv = dir.0.join("people.csv");
    fs::write(&csv, sample).unwrap();
    assert!(run_in(&dir.0, &["doctor", "people.csv"]).status.success());

    let malformed = sample.replace("2026-12-16T08:31:00Z", "private-value");
    fs::write(&csv, format!("{}\nshort,row\n", malformed.trim_end())).unwrap();
    let output = run_in(&dir.0, &["doctor", "people.csv"]);
    assert!(!output.status.success());
    let diagnostics = text(&output.stdout);
    assert!(diagnostics.contains("Record 4: invalid value in `last_seen_dev_mode`"));
    assert!(diagnostics.contains("Record 14: expected"));
    assert!(!diagnostics.contains('@') && !diagnostics.contains("private-value"));
    let args = ["audit", "people.csv", "--as-of", "2026-12-20"];
    let output = run_in(&dir.0, &args);
    assert!(output.status.success());
    let summary = text(&output.stdout);
    assert!(summary.contains("11 audited, 1 excluded, 1 quarantined"));
    assert!(summary.contains("2  Proposed changes"));
    assert!(summary.contains("5  Keep current seat"));
    assert!(summary.contains("doctor"));

    fs::write(
        &csv,
        format!("{}\nshort,row\n", sample.lines().next().unwrap()),
    )
    .unwrap();
    let output = run_in(&dir.0, &args);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("all records were quarantined"));
}

#[test]
fn doctor_distinguishes_valid_discovery_settings_from_live_prerequisites() {
    let dir = Workspace::new("readiness");
    for (policy, expected) in [
        (
            "mode='figma_direct'\nfigma_plan='enterprise'".into(),
            "tenant_id",
        ),
        (DIRECT.replace("\"42\"", ""), "empty allowed_user_ids"),
        (
            DIRECT.replace("enterprise", "government"),
            "commercial Figma Enterprise",
        ),
        (
            "mode='identity_provider'\nfigma_plan='enterprise'".into(),
            "Configure [okta]",
        ),
        (
            OKTA.split("[okta.groups]").next().unwrap().into(),
            "[okta.groups]",
        ),
        (
            ENTRA.split("[entra.groups]").next().unwrap().into(),
            "[entra.groups]",
        ),
        (ENTRA.to_owned(), "Dry run is OFF"),
    ] {
        fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
        let output = run_in(&dir.0, &["doctor"]);
        let screen = text(&output.stdout);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(
            screen.contains(expected) && screen.contains("not verified"),
            "{screen}"
        );
        assert!(!screen.contains("11111111") && !screen.contains("0oaExample"));
    }
}

#[test]
fn doctor_matches_dated_evidence_and_only_reports_aggregate_coverage() {
    let dir = report_workspace("coverage");
    fs::write(
        dir.0.join("seatwise.toml"),
        r#"
        mode = "hybrid"
        figma_plan = "enterprise"
        activity_org_id = "12"
        [policies]
        protected_groups = ["Private"]
        minimum_seat_by_department = { Research = "Full" }
        [figma_direct]
        tenant_id = "123"
        allowed_user_ids = ["42"]
        [providers.google]
        directory_id = "C123"
        figma_tenant_id = "123"
        groups = { full = "g1", dev = "g2", collab = "g3", view = "g4" }
        [ownership]
        google = []
    "#,
    )
    .unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    fs::write(
        dir.0.join("directory.csv"),
        format!(
            "as_of,email,figma_user_id,email_verified,department,groups\n\
            {day},casey@example.com,42,true,Research,Private\n\
            {day},emery@example.com,59876,true,,-\n\
            2000-01-01,blake@example.com,44,true,Research,-\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("activity.json"),
        serde_json::json!({
            "version":1, "org_id":"12", "from":day, "through":day, "file_activity":[]
        })
        .to_string(),
    )
    .unwrap();
    let mut args = vec![
        "doctor",
        "people.csv",
        "--as-of",
        "2000-01-01",
        "--directory",
        "directory.csv",
    ];
    let historical = run_in(&dir.0, &args);
    assert!(historical.status.success());
    assert!(text(&historical.stdout).contains("outside the window"));
    args.extend(["--activity", "activity.json"]);
    let mismatch = run_in(&dir.0, &args);
    assert!(!mismatch.status.success() && text(&mismatch.stderr).contains("through date"));
    args[3] = &day;
    let now = run_in(&dir.0, &args);
    let screen = text(&now.stdout);
    assert!(now.status.success(), "{}", text(&now.stderr));
    for expected in [
        "is fresh",
        "organization and through date match",
        "2 with verified export-day directory IDs, 10 without",
        "0 Figma IDs routed to google",
        "google: comparison only",
        "Verified IDs without a hybrid owner (report-only): 1",
        "Missing export-day department evidence: 11",
        "Missing export-day group evidence: 10",
        "dry_run = true, apply_upgrades = false, apply_downgrades = false",
    ] {
        assert!(screen.contains(expected), "{screen}");
    }
    for personal in ["@", "private", "research", "59876", "casey", "c123"] {
        assert!(!screen.to_ascii_lowercase().contains(personal), "{screen}");
    }
}

#[test]
fn unsupported_evidence_is_rejected_before_opening_files_or_reading_credentials() {
    let dir = Workspace::new("evidence-args");
    for cmd in [
        vec!["init", "--defaults"],
        vec!["activity", "login"],
        vec!["figma", "inventory"],
        vec!["okta", "groups"],
        vec!["provider", "google", "groups"],
        vec!["notify", "send", "--report", "report.json", "--preview"],
        vec!["history", "--report", "report.json"],
    ] {
        let mut args = vec!["--directory", "missing.csv"];
        args.extend(cmd);
        let output = run_in(&dir.0, &args);
        assert!(
            !output.status.success() && text(&output.stderr).contains("does not use --directory"),
            "{args:?}"
        );
    }
    assert!(!dir.0.join("seatwise.toml").exists());
    let invalid = run_in(&dir.0, &["doctor", "--as-of", "2000-01-01"]);
    assert_eq!(invalid.status.code(), Some(2));
    for command in [
        vec!["doctor", "people.csv"],
        vec!["entra", "verify", "--snapshot", "before.json"],
    ] {
        let mut args = vec!["--directory", "missing.csv", "--activity", "missing.json"];
        args.extend(command);
        let output = run_in(&dir.0, &args);
        assert!(!output.status.success() && text(&output.stderr).contains("--activity"));
    }
}

#[test]
fn saved_settings_must_fit_the_replay_limit_without_exposing_the_contents() {
    let dir = shared_agreement("settings-limit");
    fs::write(dir.0.join("seatwise.toml"), "mode='audit_only'").unwrap();
    fs::write(
        dir.0.join("people.csv"),
        include_bytes!("../examples/people.sample.csv"),
    )
    .unwrap();
    for (file, args) in [
        ("seatwise.toml", &["doctor", "people.csv"][..]),
        ("seatwise.d/east.toml", &["app", "check", "east"]),
        (
            "seatwise.d/agreements/suite.toml",
            &["contracts", "list", "--json"],
        ),
    ] {
        let path = dir.0.join(file);
        let original = fs::read_to_string(&path).unwrap();
        let mut text = format!("{original}\n# private-value ");
        text.push_str(&"x".repeat(1024 * 1024 - text.len()));
        fs::write(&path, &text).unwrap();
        let accepted = run_in(&dir.0, args);
        assert!(
            accepted.status.success(),
            "{}",
            String::from_utf8_lossy(&accepted.stderr)
        );
        text.push('x');
        fs::write(&path, &text).unwrap();
        let refused = run_in(&dir.0, args);
        assert_eq!(refused.status.code(), Some(1));
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(
            error.contains("1 MiB") && !error.contains("private-value"),
            "{error}"
        );
        assert!(refused.stdout.is_empty());
        fs::write(path, original).unwrap();
    }
}

#[test]
fn invalid_config_is_not_ignored_or_echoed() {
    let dir = Workspace::new("config");
    let path = dir.0.join("other.toml");
    for (policy, hint) in [
        ("[safety]\nmax_changes_per_run = 0", "max_changes_per_run"),
        ("[safety]\ntoken = 'do-not-print'", "line 2"),
        (
            "[policies]\nprotected_users = ['do-not-print']",
            "protected_users",
        ),
    ] {
        fs::write(&path, policy).unwrap();
        let output = run_in(&dir.0, &["doctor", "--config", "other.toml"]);
        assert!(!output.status.success());
        let error = text(&output.stderr);
        assert!(
            error.contains("other.toml") && error.contains(hint),
            "{error}"
        );
        assert!(!error.contains("do-not-print"));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn no_arguments_shows_help_and_fails() {
    let output = seatwise(&[]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("Usage"));
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let mut hex = String::new();
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

#[test]
fn check_receipt_distinguishes_interruption_from_stops_and_rejects_inconsistent_pinned_evidence() {
    use serde_json::{Value, json};

    let dir = Workspace::new("check-receipt");
    fs::write(dir.0.join("seatwise.toml"), "invalid").unwrap();
    let instant = "2026-01-31T12:00:00Z";
    let snapshot = json!({
        "version":1, "provider":"okta", "created_at": instant, "export_date":"2026-01-30",
        "domain":"sample.okta.com", "app_id":"0oaPrivate", "figma_tenant_id":"1234",
        "changes":[
            {"record":3,"figma_user_id":"633","okta_user_id":"00uFirst",
             "previous_seat":"Full","target_seat":"View",
             "previous_group_id":"00gFull","target_group_id":"00gView"},
            {"record":8,"figma_user_id":"634","okta_user_id":"00uNext",
             "previous_seat":"Full","target_seat":"Dev",
             "previous_group_id":"00gFull","target_group_id":"00gDev"}
        ]
    });
    let start = |snapshot: &Value| {
        let approved = json!({"event":"approved","version":1,"provider":"okta","at":instant,
            "snapshot_sha256":sha256(snapshot.to_string().as_bytes()),"records":[3,8]});
        let first = json!({"event":"started","record":3,"at":instant});
        format!("{approved}\n{first}\n")
    };
    let run = |snapshot: &Value, log: &str, flags: &[&str]| {
        let bytes = snapshot.to_string();
        fs::write(dir.0.join("before.json"), &bytes).unwrap();
        fs::write(dir.0.join("original.jsonl"), log).unwrap();
        let mut args = vec![
            "check-receipt",
            "--snapshot",
            "before.json",
            "--receipt",
            "original.jsonl",
        ];
        let snapshot_pin = sha256(bytes.as_bytes());
        let receipt_pin = sha256(log.as_bytes());
        args.extend([
            "--snapshot-sha256",
            &snapshot_pin,
            "--receipt-sha256",
            &receipt_pin,
        ]);
        args.extend_from_slice(flags);
        run_in(&dir.0, &args)
    };
    let open = start(&snapshot);
    let stop = json!({"event":"stopped","record":3,"status":"source_removal_failed",
        "outcome":"unknown","not_attempted":[8],"at":instant});
    let stopped = format!("{open}{stop}\n");
    for (log, state, step) in [
        (&open, "interrupted", None),
        (&stopped, "stopped", Some("source_removal")),
        (
            &stopped.replace("source_removal", "destination_add"),
            "stopped",
            Some("destination_add"),
        ),
    ] {
        let result = run(&snapshot, log, &["--json"]);
        assert_eq!(result.status.code(), Some(3), "{}", text(&result.stderr));
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap(),
            json!({"version":1, "kind":"native_receipt_replay", "date":"2026-01-31",
                "provider":"okta","state":state,"stopped_step":step,
                "counts":{"unknown":1,"not attempted":1}})
        );
    }
    let human = run(&snapshot, &stopped, &[]);
    let output = text(&human.stdout);
    assert!(output.contains("Stopped at: source removal") && output.contains("do not retry"));
    assert!(!output.contains("Record") && !output.contains("00u") && !output.contains("00g"));
    let invalid = |snapshot: &Value, log: &str| {
        let result = run(snapshot, log, &["--json"]);
        assert_eq!(result.status.code(), Some(1), "{log}");
        assert!(result.stdout.is_empty() && !text(&result.stderr).contains("Private"));
    };
    for bad in [
        stopped.replace("\"version\":1", "\"version\":2"),
        stopped.replace(
            "\"version\":1",
            &format!("\"version\":1,\"plan_sha256\":\"{}\"", "a".repeat(64)),
        ),
        stopped.replace("\"version\":1", "\"version\":2,\"plan_sha256\":null"),
        stopped.replace("\"version\":1", "\"version\":2,\"plan_sha256\":\"bad\""),
        stopped.replace("source_removal_failed", "patch_failed"),
        stopped.replace("[8]", "[]"),
        stopped.replace("\"unknown\"", "\"unknown\",\"outcome\":\"rejected\""),
        stopped.replace("\"unknown\"", "\"unknown\",\"extra\":true"),
        stopped.replace("\"record\":3", "\"record\":8"),
        stopped.trim_end().to_owned(),
        format!("{open}{}\n", stop.to_string().replace("2026-", "9998-")),
    ] {
        invalid(&snapshot, &bad);
    }
    for (pointer, value) in [
        ("/changes/1/previous_group_id", json!("00gDrift")),
        ("/changes/1/target_group_id", json!("00gView")),
        ("/changes/1/okta_user_id", json!("00uFirst")),
        ("/changes/1/target_seat", json!({"Dev":null})),
        ("/domain", json!("private.example.com")),
    ] {
        let mut edited = snapshot.clone();
        *edited.pointer_mut(pointer).unwrap() = value;
        invalid(&edited, &start(&edited));
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
}

#[test]
fn check_receipt_requires_the_whole_pinned_plan_and_an_exact_ordered_subset() {
    use serde_json::{Value, json};

    let dir = Workspace::new("check-plan");
    let instant = "2026-01-31T12:00:00Z";
    let row = |id: usize| {
        json!({
            "record":id, "user_id":(1000+id).to_string(), "previous_seat":"Full", "target_seat":"Dev",
        })
    };
    let snapshot = json!({"version":1, "provider":"figma_direct", "tenant_id":"912",
        "created_at":instant, "export_date":"2026-01-30", "changes":[row(2),row(4)]});
    let snapshot_pin = sha256(snapshot.to_string().as_bytes());
    fs::write(dir.0.join("before.json"), snapshot.to_string()).unwrap();
    let mut preview = json!({"version":1, "inputs":{"csv_sha256":"a".repeat(64),
        "policy_sha256":"b".repeat(64),"export_date":"2026-01-30","mapping_version":"2026-01-30.1"},
        "preview":{"provider":"figma_direct","tenant_id":"912","changes":[row(2),row(3),row(4)]}});
    for candidate in preview["preview"]["changes"].as_array_mut().unwrap() {
        candidate["reason"] = json!("Private activity");
        candidate["confidence"] = json!("Medium");
    }
    let run = |version: u8, plan: &Value, extra: &[&str]| {
        let bytes = serde_json::to_vec_pretty(plan).unwrap();
        let pin = sha256(&bytes);
        fs::write(dir.0.join("full.json"), &bytes).unwrap();
        let mut approval = json!({"event":"approved","version":version,"provider":"figma_direct",
            "at":instant, "records":[2,4], "snapshot_sha256":snapshot_pin});
        if version == 2 {
            approval["plan_sha256"] = json!(pin);
        }
        let log = format!("{approval}\n");
        fs::write(dir.0.join("run.jsonl"), &log).unwrap();
        let log_pin = sha256(log.as_bytes());
        let mut args = vec![
            "check-receipt",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            &snapshot_pin,
            "--receipt",
            "run.jsonl",
            "--receipt-sha256",
            &log_pin,
            "--json",
        ];
        let upper = pin.to_uppercase();
        if extra.is_empty() {
            args.extend(["--plan", "full.json", "--plan-sha256", &upper]);
        } else {
            args.extend_from_slice(extra);
        }
        let result = run_in(&dir.0, &args);
        assert!(!text(&result.stderr).contains("Private"));
        if result.status.code() != Some(3) {
            assert!(result.stdout.is_empty());
        }
        result
    };
    let result = run(2, &preview, &[]);
    assert_eq!(result.status.code(), Some(3), "{}", text(&result.stderr));
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap(),
        json!({"kind":"native_receipt_replay","version":2,"date":"2026-01-31",
        "provider":"figma_direct","state":"interrupted","stopped_step":null,
        "reviewed_proposals":3,"counts":{"not attempted":2}})
    );
    assert_eq!(run(1, &preview, &[]).status.code(), Some(1));
    assert_eq!(
        run(2, &preview, &["--plan", "full.json"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(
            2,
            &preview,
            &["--plan", "full.json", "--plan-sha256", &"0".repeat(64)]
        )
        .status
        .code(),
        Some(1)
    );
    for (path, value) in [
        ("/preview/tenant_id", json!("913")),
        ("/preview/changes/0/target_seat", json!("View")),
        ("/preview/changes/1/user_id", json!("1002")),
        ("/preview/changes/1/confidence", json!(null)),
        ("/preview/changes/2/user_id", json!("1009")),
        ("/inputs/export_date", json!("2026-01-31")),
        ("/inputs/policy_sha256", json!("invalid")),
    ] {
        let mut changed = preview.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert_eq!(run(2, &changed, &[]).status.code(), Some(1), "{path}");
    }
    preview["preview"]["changes"]
        .as_array_mut()
        .unwrap()
        .swap(0, 2);
    assert_eq!(run(2, &preview, &[]).status.code(), Some(1));
}

fn direct_policy_preview(dir: &Workspace) -> serde_json::Value {
    use seatwise::people::{REQUIRED_COLUMNS, activity_columns};
    use serde_json::json;

    let save = |name: &str, bytes: &[u8]| {
        fs::write(dir.0.join(name), bytes).unwrap();
        sha256(bytes)
    };
    let config = "mode='figma_direct'\nfigma_plan='enterprise'\nactivity_org_id='55'\n\
        [figma_direct]\ntenant_id='912'\nallowed_user_ids=['1002','1003','1004']\n\
        [safety]\nmax_changes_per_run=2\n[policies]\napply_downgrades=true";
    save("policy.toml", config.as_bytes());
    save("seatwise.toml", b"never read current policy");
    let mut people = REQUIRED_COLUMNS
        .into_iter()
        .chain(activity_columns())
        .collect::<Vec<_>>()
        .join(",");
    let mut directory = "as_of,email,figma_user_id,email_verified,department,groups\n".to_owned();
    for (name, id) in [("a", "1002"), ("b", "1003"), ("c", "1004")] {
        people.push_str(&format!(
            "\nExample,{name}@example.com,member,2024-01-01,Full,2024-01-01,true"
        ));
        for column in activity_columns() {
            people.push(',');
            if column == "last_seen_dev_mode" {
                people.push_str("2026-01-20");
            }
        }
        directory.push_str(&format!("2026-01-30,{name}@example.com,{id},true,,-\n"));
    }
    let csv_pin = save("people.csv", people.as_bytes());
    save("directory.csv", directory.as_bytes());
    let activity = br#"{"version":1,"org_id":"55","from":"2026-01-01","through":"2026-01-30","file_activity":[["1003","2026-01-29"]]}"#;
    save("activity.json", activity);
    let at = "2026-01-31T12:00:00Z";
    let movement = json!({"record":2,"user_id":"1002","previous_seat":"Full","target_seat":"Dev"});
    let snapshot = json!({"version":1,"provider":"figma_direct","tenant_id":"912",
        "created_at":at,"export_date":"2026-01-30","changes":[movement]});
    save("batch.json", snapshot.to_string().as_bytes());
    let mut chosen = movement;
    chosen["reason"] = json!("Recent activity: Dev Mode use on 2026-01-20 (90-day window)");
    chosen["confidence"] = json!("High");
    let mut excluded = chosen.clone();
    excluded["record"] = json!(3);
    excluded["user_id"] = json!("1003");
    // Independent compact, recursively key-sorted policy fingerprints.
    json!({"version":1,"inputs":{"export_date":"2026-01-30",
        "mapping_version":seatwise::seat_requirements::MAPPING_VERSION, "csv_sha256":csv_pin,
        "policy_sha256":"cf7e36155d0dea812c594de39c0fec74a5878b90b11306f3f100450f205b8665"},
        "preview":{"provider":"figma_direct","tenant_id":"912","changes":[chosen,excluded]}})
}

#[test]
fn check_receipt_reproduces_decisions_before_exclusions_and_checks_original_evidence() {
    use serde_json::{Value, json};

    let dir = Workspace::new("policy-replay");
    let mut plan = direct_policy_preview(&dir);
    let save = |name: &str, bytes: &[u8]| {
        fs::write(dir.0.join(name), bytes).unwrap();
        sha256(bytes)
    };
    let people = fs::read_to_string(dir.0.join("people.csv")).unwrap();
    let csv_pin = sha256(people.as_bytes());
    let activity = fs::read(dir.0.join("activity.json")).unwrap();
    let at = "2026-01-31T12:00:00Z";
    let snapshot_pin = sha256(&fs::read(dir.0.join("batch.json")).unwrap());
    let run = |plan: &Value, extra: &[&str], code| {
        let plan_pin = save("plan.json", &serde_json::to_vec_pretty(plan).unwrap());
        let approval = json!({"event":"approved","at":at,"version":2,"provider":"figma_direct",
            "snapshot_sha256":snapshot_pin,"records":[2],"plan_sha256":plan_pin});
        let log = format!(
            "{approval}\n\
            {{\"event\":\"started\",\"record\":2,\"at\":\"{at}\"}}\n\
            {{\"event\":\"result\",\"record\":2,\"status\":\"verified\",\"at\":\"{at}\"}}\n\
            {{\"event\":\"completed\",\"verified\":1,\"already_at_target\":0,\"at\":\"{at}\"}}\n"
        );
        let log_pin = save("run.jsonl", log.as_bytes());
        let mut args = vec![
            "check-receipt",
            "--json",
            "--snapshot",
            "batch.json",
            "--snapshot-sha256",
            &snapshot_pin,
            "--plan",
            "plan.json",
            "--plan-sha256",
            &plan_pin,
            "--receipt",
            "run.jsonl",
            "--receipt-sha256",
            &log_pin,
            "--original-policy",
            "policy.toml",
        ];
        args.extend_from_slice(extra);
        let output = run_in(&dir.0, &args);
        assert_eq!(output.status.code(), Some(code), "{}", text(&output.stderr));
        for value in [
            "@",
            "1002",
            "1003",
            "2026-01-20",
            "Dev Mode",
            &csv_pin,
            &plan_pin,
        ] {
            assert!(!text(&output.stdout).contains(value) && !text(&output.stderr).contains(value));
        }
        if code == 1 || code == 2 {
            assert!(output.stdout.is_empty());
            return Value::Null;
        }
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["version"], 5);
        assert_eq!(report["state"], "completed");
        report["policy"].clone()
    };
    let args = ["--original-people", "people.csv"];
    run(&plan, &[], 2);
    let result = run(&plan, &args, 0);
    assert_eq!(
        result,
        json!({"selected":{"matched":1,"differs":0,"missing":0},
        "excluded":{"matched":1,"differs":0,"missing":0},"other_proposals":1})
    );
    for (path, replacement) in [
        ("/preview/changes/1/reason", "edited"),
        ("/preview/changes/1/confidence", "Medium"),
        ("/preview/changes/1/target_seat", "View"),
    ] {
        let mut other = plan.clone();
        *other.pointer_mut(path).unwrap() = json!(replacement);
        assert_eq!(run(&other, &args, 3)["excluded"]["differs"], 1);
    }
    let mut old = plan.clone();
    old["inputs"]["mapping_version"] = json!("previous");
    run(&old, &args, 1);
    plan["inputs"]["policy_sha256"] =
        json!("0b0255b8529764a381d42d07dc8c71c330dc9c78d1d5d99933b7cfb608ea6d76");
    run(&plan, &args, 1);
    let with_activity = [
        "--original-people",
        "people.csv",
        "--original-directory",
        "directory.csv",
        "--original-activity",
        "activity.json",
    ];
    // The excluded member now needs review, even though the seat move succeeded.
    let result = run(&plan, &with_activity, 3);
    assert_eq!(result["selected"]["matched"], 1);
    assert_eq!(result["excluded"]["differs"], 1);
    save("activity.json", &[activity.as_slice(), b"\n"].concat());
    run(&plan, &with_activity, 1);
    save("activity.json", &activity);
    save(
        "people.csv",
        people.replace("Example", "Changed").as_bytes(),
    );
    run(&plan, &with_activity, 1);
}

#[test]
fn check_receipt_pilot_requires_one_verified_move_even_if_observed_seats_match() {
    use serde_json::{Value, json};

    let dir = Workspace::new("direct-pilot");
    let mut plan = direct_policy_preview(&dir);
    let read = |name: &str| fs::read_to_string(dir.0.join(name)).unwrap();
    let write = |name: &str, text: &str| {
        fs::write(dir.0.join(name), text).unwrap();
        sha256(text.as_bytes())
    };
    let people = read("people.csv");
    let directory = read("directory.csv");
    let after = people.replacen(",Full,", ",Dev,", 1);
    fs::create_dir(dir.0.join("evidence")).unwrap();
    write("evidence/before.csv", &people);
    let mut manifest = json!({
        "version":1, "figma_tenant_id":"912", "observed_at":"2026-01-31T12:01:00Z",
        "before_count":3, "after_count":3,
        "before_directory_sha256":write("evidence/before-directory.csv", &directory),
        "after_directory_sha256":write("evidence/after-directory.csv", &directory.replace("01-30","01-31")),
        "after_sha256":write("evidence/after.csv", &after),
    });
    let snapshot = read("batch.json");
    let pilot = |plan: &Value, manifest: &mut Value, case: &str, events: &str, code| {
        let bytes = read("batch.json");
        let batch: Value = serde_json::from_str(&bytes).unwrap();
        let records: Vec<_> = batch["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["record"])
            .collect();
        let snapshot_pin = sha256(bytes.as_bytes());
        let plan_pin = write("plan.json", &serde_json::to_string_pretty(plan).unwrap());
        let approval = json!({"event":"approved","at":"2026-01-31T12:00:00Z",
            "version":2,"provider":"figma_direct","snapshot_sha256":snapshot_pin,
            "records":records,"plan_sha256":plan_pin});
        let log_pin = write("run.jsonl", &format!("{approval}\n{events}"));
        manifest["receipt_sha256"] = json!(log_pin);
        let observed_pin = write("evidence/observations.json", &manifest.to_string());
        let output = run_in(
            &dir.0,
            &[
                "check-receipt",
                "--pilot",
                case,
                "--json",
                "--snapshot",
                "batch.json",
                "--snapshot-sha256",
                &snapshot_pin,
                "--receipt",
                "run.jsonl",
                "--receipt-sha256",
                &log_pin,
                "--plan",
                "plan.json",
                "--plan-sha256",
                &plan_pin,
                "--original-policy",
                "policy.toml",
                "--original-people",
                "people.csv",
                "--observed",
                "evidence",
                "--observed-sha256",
                &observed_pin,
            ],
        );
        assert_eq!(output.status.code(), Some(code), "{}", text(&output.stderr));
        if records.len() > 1 {
            assert!(text(&output.stderr).contains("exactly one selected move"));
        }
        if matches!(code, 1 | 2) {
            assert!(output.stdout.is_empty());
            return Value::Null;
        }
        for private in [
            "@",
            "1002",
            "1003",
            "Dev Mode",
            "record",
            &plan_pin,
            &log_pin,
            &observed_pin,
        ] {
            assert!(!text(&output.stdout).contains(private));
        }
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["needs_review"], code == 3);
        assert_eq!(report["observations"]["selected"]["matched"], 1);
        report
    };
    let case = "figma_direct:Full:Dev";
    let started = "{\"event\":\"started\",\"record\":2,\"at\":\"2026-01-31T12:00:00Z\"}\n";
    let result = format!(
        "{started}{{\"event\":\"result\",\"record\":2,\"status\":\"verified\",\"at\":\"2026-01-31T12:00:01Z\"}}\n"
    );
    let complete = format!(
        "{result}{{\"event\":\"completed\",\"verified\":1,\"already_at_target\":0,\"at\":\"2026-01-31T12:00:02Z\"}}\n"
    );
    let mut multiple: Value = serde_json::from_str(&snapshot).unwrap();
    multiple["changes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"record":3,"user_id":"1003","previous_seat":"Full","target_seat":"Dev"}));
    write("batch.json", &multiple.to_string());
    pilot(&plan, &mut manifest, case, "", 1);
    write("batch.json", &snapshot);
    let wider = pilot(&plan, &mut manifest, case, &complete, 3);
    assert_eq!(wider["safeguards"]["limit_is_one"], false);
    let config = read("policy.toml").replace("max_changes_per_run=2", "max_changes_per_run=1");
    write(
        "policy.toml",
        &format!("{config}\napply_upgrades=true\nprotect_admins=false"),
    );
    plan["inputs"]["policy_sha256"] =
        json!("3870550af2e7ccc607861e205362649fb6728f9817a6e1d7ff9f613a1b51f68e");
    let unprotected = pilot(&plan, &mut manifest, case, &complete, 3);
    assert_eq!(unprotected["safeguards"]["expected_direction_only"], false);
    assert_eq!(unprotected["safeguards"]["admins_protected"], false);
    write("policy.toml", &config);
    plan["inputs"]["policy_sha256"] =
        json!("4970c5edd954494c45849dbc34c8fd40d55e6c57c10a45be2d5efcc23ee5fdc1");
    let exact = pilot(&plan, &mut manifest, case, &complete, 0);
    assert_eq!(exact["kind"], "native_pilot_check");
    assert_eq!(exact["version"], 1);
    assert_eq!(
        exact["expected"],
        json!({"provider":"figma_direct","from":"Full","to":"Dev"})
    );
    assert_eq!(exact["execution"]["policy"]["excluded"]["matched"], 1);
    assert_eq!(exact["observations"]["unselected"]["matched"], 2);
    assert!(exact["observations"].get("idp").is_none());
    pilot(&plan, &mut manifest, "figma_direct:Full:View", &complete, 1);
    pilot(&plan, &mut manifest, "okta:Full:Dev", &complete, 1);
    pilot(&plan, &mut manifest, "figma_direct:Full:Full", &complete, 2);
    pilot(&plan, &mut manifest, case, &result, 3);
    let stopped = format!(
        "{started}{{\"event\":\"stopped\",\"record\":2,\"status\":\"pending\",\"not_attempted\":[],\"at\":\"2026-01-31T12:00:01Z\"}}\n"
    );
    let pending = pilot(&plan, &mut manifest, case, &stopped, 3);
    assert_eq!(pending["execution"]["stopped_step"], "verification");
    let skipped = complete
        .replace(
            "\"status\":\"verified\"",
            "\"status\":\"already_at_target\"",
        )
        .replace(
            "\"verified\":1,\"already_at_target\":0",
            "\"verified\":0,\"already_at_target\":1",
        );
    pilot(&plan, &mut manifest, case, &skipped, 3);
    let mut conflict = plan.clone();
    conflict["preview"]["changes"][1]["reason"] = json!("Different reason");
    let report = pilot(&conflict, &mut manifest, case, &complete, 3);
    assert_eq!(report["execution"]["policy"]["excluded"]["differs"], 1);
    manifest["after_sha256"] = json!(write(
        "evidence/after.csv",
        &after.replacen(",Full,", ",View,", 1)
    ));
    let report = pilot(&plan, &mut manifest, case, &complete, 3);
    assert_eq!(report["observations"]["unselected"]["differs"], 1);
}

#[test]
fn check_receipt_compares_all_figma_members_independently_of_okta_outcomes() {
    use serde_json::{Value, json};

    let dir = Workspace::new("native-observations");
    let files = dir.0.join("evidence");
    fs::create_dir(&files).unwrap();
    let save = |name: &str, data: &str| {
        fs::write(dir.0.join(name), data).unwrap();
        sha256(data.as_bytes())
    };
    let before = "name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned\n\
        A,a@example.com,member,2024-02-01,Full,2024-02-01,true\n\
        B,b@example.com,member,2024-02-02,Full,2024-02-02,true\n";
    let directory = "as_of,email,figma_user_id,email_verified,department,groups\n\
        2026-01-30,a@example.com,611,true,,-\n2026-01-30,b@example.com,612,true,,-\n";
    let after = before.replacen("Full", "View", 1);
    let observed = directory.replace("01-30", "01-31");
    let at = "2026-01-31T11:00:00Z";
    let mut preview = json!({"provider":"okta", "figma_tenant_id":"9812",
    "domain":"sample.okta.com", "app_id":"0oaPrivate", "changes":[{
        "record":2,"figma_user_id":"611","okta_user_id":"00uOne","previous_seat":"Full",
        "target_seat":"View","previous_group_id":"00gFull","target_group_id":"00gView"
    }]});
    let mut snapshot = preview.clone();
    snapshot["version"] = json!(1);
    snapshot["created_at"] = json!(at);
    snapshot["export_date"] = json!("2026-01-30");
    let pin = save("batch.json", &snapshot.to_string());
    preview["changes"][0]["reason"] = json!("Private");
    preview["changes"][0]["confidence"] = json!("High");
    let mut other = preview["changes"][0].clone();
    other["record"] = json!(3);
    other["figma_user_id"] = json!("612");
    other["okta_user_id"] = json!("00uTwo");
    preview["changes"].as_array_mut().unwrap().push(other);
    let plan = json!({"preview":preview, "version":1, "inputs":{
        "export_date":"2026-01-30", "mapping_version":"2026-01-30.1",
        "csv_sha256":save("evidence/before.csv",before), "policy_sha256":"b".repeat(64)}});
    let plan_pin = save("plan.json", &serde_json::to_string_pretty(&plan).unwrap());
    let approval = json!({"event":"approved","version":2,"provider":"okta","at":at,"records":[2],
        "snapshot_sha256":pin,"plan_sha256":plan_pin});
    let log = format!(
        "{approval}\n\
        {{\"event\":\"started\",\"record\":2,\"at\":\"{at}\"}}\n\
        {{\"event\":\"result\",\"record\":2,\"status\":\"already_at_target\",\"at\":\"{at}\"}}\n"
    );
    let completed = format!(
        "{log}{{\"event\":\"completed\",\"verified\":0,\"already_at_target\":1,\"at\":\"2026-01-31T12:00:00Z\"}}\n"
    );
    let log_pin = save("run.jsonl", &completed);
    let manifest = json!({"version":1,"figma_tenant_id":"9812","receipt_sha256":log_pin,
        "observed_at":"2026-01-31T12:00:01Z","before_count":2,"after_count":2,
        "before_directory_sha256":save("evidence/before-directory.csv",directory),
        "after_sha256":save("evidence/after.csv",&after),
        "after_directory_sha256":save("evidence/after-directory.csv",&observed)});
    let path = files.join("observations.json");
    let capture = |tenant: &str, count: &str, instant: &str, plan_digest: &str, folder: &str| {
        run_in(
            &dir.0,
            &[
                "capture-observations",
                "--json",
                "--snapshot",
                "batch.json",
                "--snapshot-sha256",
                &pin,
                "--receipt",
                "run.jsonl",
                "--receipt-sha256",
                &log_pin,
                "--plan",
                "plan.json",
                "--plan-sha256",
                plan_digest,
                "--observed",
                folder,
                "--figma-tenant-id",
                tenant,
                "--observed-at",
                instant,
                "--before-count",
                count,
                "--after-count",
                "2",
            ],
        )
    };
    let instant = "2026-01-31T12:00:01Z";
    for bad in [
        capture("9813", "2", instant, &plan_pin, "evidence"),
        capture("9812", "1", instant, &plan_pin, "evidence"),
        capture("9812", "2", "2026-01-31T12:00:00Z", &plan_pin, "evidence"),
        capture("9812", "2", "2099-01-31T12:00:01Z", &plan_pin, "evidence"),
        capture("9812", "2", instant, &pin, "evidence"),
    ] {
        assert_eq!(bad.status.code(), Some(1));
        assert!(bad.stdout.is_empty() && !path.exists());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&files, dir.0.join("alias")).unwrap();
        for alias in ["alias", "alias/", "alias/."] {
            let refused = capture("9812", "2", instant, &plan_pin, alias);
            assert_eq!(refused.status.code(), Some(1));
            assert!(!path.exists());
        }
    }
    let created = capture("9812", "2", instant, &plan_pin, "evidence");
    assert!(created.status.success(), "{}", text(&created.stderr));
    let report: Value = serde_json::from_slice(&created.stdout).unwrap();
    let saved = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), manifest);
    assert_eq!(report["manifest_sha256"], sha256(&saved));
    assert_eq!(report["execution"]["state"], "completed");
    assert!(!text(&created.stdout).contains('@'));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let duplicate = capture("9812", "2", "2026-01-31T12:00:02Z", &plan_pin, "evidence");
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(duplicate.stdout.is_empty());
    assert_eq!(fs::read(&path).unwrap(), saved);
    let replay = |data: &Value, status: i32, extra: &[&str]| {
        let manifest_pin = save("evidence/observations.json", &data.to_string());
        let receipt_pin = sha256(&fs::read(dir.0.join("run.jsonl")).unwrap());
        let mut args = vec![
            "check-receipt",
            "--json",
            "--snapshot",
            "batch.json",
            "--snapshot-sha256",
            &pin,
            "--plan",
            "plan.json",
            "--plan-sha256",
            &plan_pin,
            "--receipt",
            "run.jsonl",
            "--receipt-sha256",
            &receipt_pin,
            "--observed",
            "evidence",
            "--observed-sha256",
            &manifest_pin,
        ];
        args.extend_from_slice(extra);
        let output = run_in(&dir.0, &args);
        assert_eq!(
            output.status.code(),
            Some(status),
            "{}",
            text(&output.stderr)
        );
        for field in ["@", "Private", "00g", "00u", "9812", "611", &manifest_pin] {
            assert!(!text(&output.stderr).contains(field) && !text(&output.stdout).contains(field));
        }
        if matches!(status, 1 | 2) {
            assert!(output.stdout.is_empty());
            Value::Null
        } else {
            serde_json::from_slice(&output.stdout).unwrap()
        }
    };
    let run = |data: &Value, status: i32| replay(data, status, &[]);
    let clean = run(&manifest, 0);
    assert_eq!(report["observations"], clean["observations"]);
    assert_eq!(
        clean,
        json!({"version":3,"kind":"native_receipt_replay","provider":"okta",
        "date":"2026-01-31","state":"completed","stopped_step":null,"reviewed_proposals":2,
        "counts":{"already at target":1},"observations":{"observed_date":"2026-01-31","added":0,
            "selected":{"matched":1,"differs":0,"missing":0},
            "unselected":{"matched":1,"differs":0,"missing":0}}})
    );
    let idp = json!({
        "version":1,"provider":"okta","directory":"sample.okta.com","application_id":"0oaPrivate",
        "figma_tenant_id":"9812","receipt_sha256":log_pin,
        "observations_sha256":sha256(manifest.to_string().as_bytes()),"observed_at":"2026-01-31T12:00:02Z",
        "subjects":[
            {"figma_user_id":"612","directory_user_id":"00uTwo","account_active":true,
             "app_active":true,"dedicated":true,"group_ids":["00gFull"],
             "grants":[{"seat":"Full","group_id":"00gFull","role_id":null}]},
            {"figma_user_id":"611","directory_user_id":"00uOne","account_active":true,
             "app_active":true,"dedicated":true,"group_ids":["00gView"],
             "grants":[{"seat":"View","group_id":"00gView","role_id":null}]}
        ]
    });
    let with_idp = |data: &Value, upstream: &Value, status| {
        let digest = save("upstream.json", &upstream.to_string());
        replay(
            data,
            status,
            &["--idp-observed", "upstream.json", "--idp-sha256", &digest],
        )
    };
    let verified = with_idp(&manifest, &idp, 0);
    assert_eq!(verified["version"], 4);
    assert_eq!(
        verified["observations"]["idp"],
        json!({
            "selected":{"matched":1,"differs":0,"missing":0},
            "excluded":{"matched":1,"differs":0,"missing":0}
        })
    );
    replay(&manifest, 2, &["--idp-observed", "upstream.json"]);
    replay(
        &manifest,
        1,
        &["--idp-observed", "upstream.json", "--idp-sha256", &pin],
    );
    for (path, value, expected) in [
        (
            "/subjects/1/group_ids",
            json!(["00gView", "00gFull"]),
            "selected",
        ),
        ("/subjects/1/grants/0/seat", json!("Full"), "selected"),
        (
            "/subjects/1/directory_user_id",
            json!("00uOther"),
            "selected",
        ),
        ("/subjects/1/account_active", json!(false), "selected"),
        ("/subjects/0/grants", json!([]), "excluded"),
        ("/subjects/0/dedicated", json!(false), "excluded"),
        ("/subjects/0/app_active", json!(false), "excluded"),
    ] {
        let mut drift = idp.clone();
        *drift.pointer_mut(path).unwrap() = value;
        let result = with_idp(&manifest, &drift, 3);
        assert_eq!(result["observations"]["idp"][expected]["differs"], 1);
        assert_eq!(result["observations"]["selected"]["matched"], 1);
    }
    let mut partial_idp = idp.clone();
    partial_idp["subjects"].as_array_mut().unwrap().remove(0);
    assert_eq!(
        with_idp(&manifest, &partial_idp, 3)["observations"]["idp"]["excluded"]["missing"],
        1
    );
    for (path, value) in [
        ("/observations_sha256", json!(pin)),
        ("/receipt_sha256", json!(plan_pin)),
        ("/directory", json!("other.okta.com")),
        ("/application_id", json!("0oaDifferent")),
        ("/observed_at", json!("2026-01-31T12:00:00Z")),
        ("/observed_at", json!("2026-02-01T12:00:00Z")),
        ("/subjects/1/figma_user_id", json!("612")),
        ("/subjects/1/figma_user_id", json!("619")),
        ("/subjects/1/directory_user_id", json!("00uTwo")),
        ("/subjects/0/grants/0/role_id", json!("admin")),
    ] {
        let mut invalid = idp.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        with_idp(&manifest, &invalid, 1);
    }
    for (key, value) in [
        ("figma_tenant_id", json!("9813")),
        ("receipt_sha256", json!(pin)),
        ("observed_at", json!("2026-01-31T12:00:00Z")),
        ("observed_at", json!("2026-01-31T13Z")),
        ("after_count", json!(1)),
        ("before_count", json!(3)),
        ("unknown", Value::Null),
    ] {
        let mut edited = manifest.clone();
        edited[key] = value;
        run(&edited, 1);
    }
    save("evidence/before.csv", &before.replace("A,", "X,"));
    run(&manifest, 1);
    save("evidence/before.csv", before);
    let mut changed = manifest.clone();
    changed["before_directory_sha256"] = json!(save(
        "evidence/before-directory.csv",
        &directory.replace("612", "613")
    ));
    run(&changed, 1); // The excluded proposal must also reconcile.
    save("evidence/before-directory.csv", directory);
    for (csv, group) in [
        (after.replace("View", "Dev"), "selected"),
        (after.replace("Full", "View"), "unselected"),
        (after.replacen("member", "admin", 1), "selected"),
        (after.replace("2024-02-02", "2025-02-02"), "unselected"),
        (after.replacen("true", "false", 1), "selected"),
    ] {
        let mut changed = manifest.clone();
        changed["after_sha256"] = json!(save("evidence/after.csv", &csv));
        assert_eq!(run(&changed, 3)["observations"][group]["differs"], 1);
    }
    run(&manifest, 1);
    save("evidence/after.csv", &after);
    for csv in [
        directory.to_owned(),
        observed.replace("true", "false"),
        observed.replace("612", "611"),
    ] {
        let mut bad = manifest.clone();
        bad["after_directory_sha256"] = json!(save("evidence/after-directory.csv", &csv));
        run(&bad, 1);
    }
    let mut replaced = manifest.clone();
    replaced["after_directory_sha256"] = json!(save(
        "evidence/after-directory.csv",
        &observed.replace("611", "613")
    ));
    let differences = &run(&replaced, 3)["observations"];
    assert_eq!(differences["selected"]["missing"], 1);
    assert_eq!(differences["added"], 1);
    save("evidence/after-directory.csv", &observed);
    let mut interrupted = manifest.clone();
    interrupted["receipt_sha256"] = json!(save("run.jsonl", &log));
    let partial = run(&interrupted, 3);
    assert_eq!(partial["state"], "interrupted");
    assert_eq!(partial["observations"], clean["observations"]);
    let mut retained = idp;
    retained["receipt_sha256"] = interrupted["receipt_sha256"].clone();
    retained["observations_sha256"] = json!(sha256(interrupted.to_string().as_bytes()));
    assert_eq!(with_idp(&interrupted, &retained, 3)["state"], "interrupted");
    save("evidence/extra.csv", before);
    run(&interrupted, 1);
}

#[test]
fn home_refuses_redirected_use_and_foreign_settings_without_opening_a_workspace() {
    let dir = Workspace::new("home directory");
    for (args, expected) in [
        (&["home"][..], "a terminal is required"),
        (&["home", "--config", "private.toml"], "not --config"),
        (
            &["home", "--directory", "private.csv"],
            "does not use --directory",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_seatwise"))
            .current_dir(&dir.0)
            .env("HOME", &dir.0)
            .env("USERPROFILE", &dir.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = text(&output.stderr);
        assert!(
            error.contains(expected) && !error.contains("home directory"),
            "{error}"
        );
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }
}

#[test]
fn bundled_installer_uses_only_the_current_user_and_refuses_overwrite() {
    let dir = Workspace::new("installer with spaces");
    let (script, binary, bin) = if cfg!(windows) {
        ("install.cmd", "seatwise.exe", "Seatwise/bin")
    } else {
        ("install.command", "seatwise", ".local/bin")
    };
    fs::copy(script, dir.0.join(script)).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_seatwise"), dir.0.join(binary)).unwrap();
    let dest = dir.0.join(bin).join(binary);
    let install = || {
        let mut cmd = if cfg!(windows) {
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/d", "/c", script]);
            cmd
        } else {
            Command::new(dir.0.join(script))
        };
        cmd.env("HOME", &dir.0)
            .env("USERPROFILE", &dir.0)
            .env("LOCALAPPDATA", &dir.0)
            .current_dir(&dir.0)
            .output()
            .unwrap()
    };
    assert!(!install().status.success() && !dest.exists());
    let revision = dir.0.join("REVISION");
    let checksum = dir.0.join("BINARY.sha256");
    let hash = sha256(&fs::read(dir.0.join(binary)).unwrap());
    fs::write(&revision, "example").unwrap();
    fs::write(&checksum, format!("{hash}  {binary}\n")).unwrap();
    assert!(!install().status.success() && !dest.exists());
    fs::write(&revision, format!("{}\r\n", "ab".repeat(20))).unwrap();
    fs::write(&checksum, format!("{hash}  unrelated\n")).unwrap();
    assert!(!install().status.success() && !dest.exists());
    fs::write(&checksum, format!("{hash}  {binary}\n")).unwrap();
    let result = install();
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains(&hash));
    let modified = dest.metadata().unwrap().modified().unwrap();
    let repeated = install();
    assert!(repeated.status.success(), "{}", text(&repeated.stderr));
    assert!(text(&repeated.stdout).contains("Already installed"));
    assert!(!text(&repeated.stdout).contains("Try the offline demo"));
    assert!(!dir.0.join("Seatwise Workspace").exists());
    assert_eq!(dest.metadata().unwrap().modified().unwrap(), modified);
    let plain = |args: &[&str]| {
        Command::new(dir.0.join(binary))
            .arg("install")
            .args(args)
            .env("HOME", &dir.0)
            .env("LOCALAPPDATA", &dir.0)
            .current_dir(&dir.0)
            .output()
            .unwrap()
    };
    assert!(text(&plain(&[]).stderr).contains("without overwriting"));
    for operation in ["--upgrade-from", "--rollback-to"] {
        assert_eq!(
            plain(&["--welcome", operation, &hash]).status.code(),
            Some(2)
        );
        assert_eq!(
            plain(&["--remove", &hash, operation, &hash]).status.code(),
            Some(2)
        );
    }
    assert_eq!(
        plain(&["--remove", &hash, "--welcome"]).status.code(),
        Some(2)
    );
    let remove = |expected: &str| plain(&["--remove", expected]);
    assert!(!remove(&hash[..12]).status.success());
    assert!(!remove(&"0".repeat(64)).status.success());
    fs::write(&checksum, format!("{}  {binary}\n", "0".repeat(64))).unwrap();
    assert!(!install().status.success());
    assert!(!remove(&hash).status.success());
    fs::write(&checksum, format!("{hash}  {binary}\n")).unwrap();
    let output = Command::new(&dest).arg("--version").output().unwrap();
    assert_eq!(
        text(&output.stdout).trim(),
        format!("seatwise {}", env!("CARGO_PKG_VERSION"))
    );
    fs::write(&dest, "existing").unwrap();
    let different = install();
    assert!(!different.status.success());
    assert!(text(&different.stderr).contains("different Seatwise executable"));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "existing");
    let previous = sha256(b"existing");
    let backup = dest.with_file_name(format!("seatwise.previous{}", std::env::consts::EXE_SUFFIX));
    let upgrade = |expected: &str| plain(&["--upgrade-from", expected]);
    let rollback = |expected: &str| plain(&["--rollback-to", expected]);
    assert!(!upgrade(&"0".repeat(64)).status.success());
    assert!(!backup.exists());
    fs::write(&backup, "older").unwrap();
    assert!(!upgrade(&previous).status.success());
    assert_eq!(fs::read_to_string(&dest).unwrap(), "existing");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "older");
    fs::remove_file(&backup).unwrap();
    let result = upgrade(&previous.to_ascii_uppercase());
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(fs::read_to_string(&backup).unwrap(), "existing");
    assert_eq!(sha256(&fs::read(&dest).unwrap()), hash);
    assert!(!dest.with_file_name(".seatwise-install.tmp").exists());
    let reservation = dest.with_file_name(".seatwise-remove");
    fs::create_dir(&reservation).unwrap();
    fs::write(reservation.join("installed"), "retain").unwrap();
    assert!(!remove(&hash).status.success());
    assert_eq!(
        fs::read_to_string(reservation.join("installed")).unwrap(),
        "retain"
    );
    fs::remove_file(reservation.join("installed")).unwrap();
    fs::remove_dir(&reservation).unwrap();
    let result = remove(&hash.to_ascii_uppercase());
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(!dest.exists() && !reservation.exists());
    assert_eq!(fs::read_to_string(&backup).unwrap(), "existing");
    assert!(text(&remove(&hash).stderr).contains("no installed executable"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.0.join(binary), &dest).unwrap();
        assert!(!remove(&hash).status.success() && dest.is_symlink());
        fs::remove_file(&dest).unwrap();
    }
    assert!(plain(&[]).status.success());
    let bin = dest.parent().unwrap();
    fs::copy(&revision, bin.join("REVISION")).unwrap();
    fs::copy(&checksum, bin.join("BINARY.sha256")).unwrap();
    let self_removal = Command::new(&dest)
        .args(["install", "--remove", &hash])
        .env("HOME", &dir.0)
        .env("LOCALAPPDATA", &dir.0)
        .current_dir(&dir.0)
        .output()
        .unwrap();
    assert!(text(&self_removal.stderr).contains("separate verified archive"));
    assert!(!rollback(&"0".repeat(64)).status.success());
    fs::write(&dest, "changed").unwrap();
    assert!(!remove(&hash).status.success());
    assert!(!rollback(&previous).status.success());
    assert_eq!(fs::read_to_string(&dest).unwrap(), "changed");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "existing");
    fs::copy(dir.0.join(binary), &dest).unwrap();
    let result = rollback(&previous);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "existing");
    assert!(!backup.exists());
}

#[test]
fn offline_check_distinguishes_vendor_provisioning_from_read_eligibility() {
    let dir = Workspace::new("eligibility");
    for (plan, scope, allowed) in [
        ("free", "Unsupported", false),
        ("pro", "Unsupported", true),
        ("pro-fair", "Unsupported", true),
        ("business-plus", "Documented", true),
        ("business-plus-fair", "Documented", true),
        ("enterprise", "Documented", false),
        ("trial", "Unknown", false),
    ] {
        let add = run_in(
            &dir.0,
            &[
                "app",
                "add",
                "slack",
                "--name",
                plan,
                "--account",
                "T123",
                "--plan",
                plan,
            ],
        );
        assert!(add.status.success(), "{}", text(&add.stderr));
        let hint = text(&add.stdout);
        assert_eq!(hint.contains("app fetch"), allowed);
        assert_eq!(hint.contains("Reader unavailable:"), !allowed);
        assert!(!hint.contains("T123"));
        let check = run_in(&dir.0, &["app", "check", plan]);
        assert_eq!(check.status.success(), allowed);
        assert!(text(&check.stdout).contains(scope));
        if plan.ends_with("-fair") {
            assert!(text(&check.stdout).contains("app import --format slack-billing"));
            assert!(text(&check.stdout).contains("Local pricing models: none"));
        }
    }
    let result = run_in(&dir.0, &["app", "login", "examplesecret"]);
    assert!(!result.status.success() && !text(&result.stderr).contains("examplesecret"));
}

#[test]
fn slack_enterprise_preflight_binds_yesterdays_organization_without_a_token() {
    let dir = Workspace::new("slack-enterprise");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |id: &str| {
        run(&[
            "app",
            "add",
            "slack",
            "--account",
            id,
            "--plan",
            "enterprise-plus",
            "--recommended",
            "--coverage-days",
            "90",
        ])
    };
    assert!(!add("T77").status.success());
    assert!(add("E77").status.success());
    let check = run(&["app", "check", "slack", "--json"]);
    assert!(check.status.success());
    let json: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let sources = json["sources"].as_array().unwrap();
    let native = sources
        .iter()
        .find(|s| s["format"] == "slack-activity")
        .unwrap();
    let api = sources.iter().find(|s| s["kind"] == "api").unwrap();
    assert_eq!(api["date"], "yesterday");
    assert_eq!(api["roster"], native["roster"]);
    assert_eq!(api["supplied"], serde_json::json!(["last_read_or_post"]));
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_other_use"])
    );
    assert!(!text(&check.stdout).contains("E77"));
    let now = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let yesterday = now.yesterday().unwrap().to_string();
    let fetch = |day: &str| {
        run(&[
            "app",
            "fetch",
            "slack",
            "--roster",
            "members.csv",
            "--as-of",
            day,
            "--check-only",
        ])
    };
    let csv = format!(
        "account,user_id,email,license,protected,assigned_on,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,activity_through,last_other_use\n\
        E77,U72,lee@example.com,seat,true,2025-01-01,{yesterday},enterprise-plus,active,primary-owner,true,1,{yesterday},\n"
    );
    fs::write(dir.0.join("members.csv"), csv).unwrap();
    assert!(!fetch(&now.to_string()).status.success());
    let out = fetch(&yesterday);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let summary = text(&out.stdout);
    assert!(summary.contains("No credential read or vendor contacted"));
    assert!(!summary.contains('@') && !summary.contains("U72"));
}

#[test]
fn assignment_templates_are_private_and_do_not_require_a_working_profile() {
    let dir = Workspace::new("grant-templates");
    let run = |args: &[&str]| run_in(&dir.0, args);
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(dir.0.join("seatwise.d/unfinished.toml"), "invalid").unwrap();
    let schema = run(&["app", "grant-formats", "--json"]);
    assert!(schema.status.success(), "{}", text(&schema.stderr));
    let report: serde_json::Value = serde_json::from_slice(&schema.stdout).unwrap();
    assert_eq!(report, seatwise::apps::grants::schema::formats_json());
    let files = report["files"].as_array().unwrap();
    let write =
        |key: &str, file: &str| run(&["app", "grant-formats", "--template", key, "--out", file]);
    for file in files {
        let key = file["key"].as_str().unwrap();
        let name = format!("{key}.csv");
        let result = write(key, &name);
        assert!(result.status.success(), "{}", text(&result.stderr));
        let path = dir.0.join(&name);
        let mut csv = csv::Reader::from_path(&path).unwrap();
        let headers: Vec<_> = csv.headers().unwrap().iter().collect();
        assert_eq!(file["columns"], serde_json::json!(headers));
        assert!(csv.records().next().is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    let existing = dir.0.join("flat.csv");
    fs::write(&existing, b"keep").unwrap();
    assert!(!write("flat", "flat.csv").status.success());
    assert_eq!(fs::read(existing).unwrap(), b"keep");
    assert!(!write("unknown", "bad.csv").status.success());
    assert!(!write("assignments", "bad.json").status.success());
    assert!(!dir.0.join("bad.csv").exists() && !dir.0.join("bad.json").exists());
}

#[test]
fn grant_preflight_checks_independent_counts_and_all_authorities_without_a_roster() {
    let dir = Workspace::new("grant-preflight");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(dir.0.join("seatwise.d/workshop.toml"), "invalid").unwrap();
    let file = dir.0.join("export.csv");
    let original = include_str!("../examples/connector.grants.csv");
    fs::write(&file, original).unwrap();
    let run = |count: &str, args: &[&str]| {
        let mut cmd = vec![
            "app",
            "check-grants",
            "custom",
            "--workspace",
            "workshop",
            "--as-of",
            "2026-01-31",
            "--expect-count",
            count,
            "--json",
        ];
        cmd.extend(args);
        run_in(&dir.0, &cmd)
    };
    let flags = ["--bound-grants", "export.csv", "--account", "demo-team"];
    let summary = |code| {
        let result = run("4", &flags);
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let mut expected = serde_json::json!({
        "kind":"grant_export_check", "version":1, "format":"grants-v1",
        "assignments":4, "subscriptions":1, "authorities":2, "blocked":{}
    });
    assert_eq!(summary(0), expected);
    for result in [
        run("3", &flags),
        run("0", &flags),
        run("4", &["--bound-grants", "export.csv", "--account", "wrong"]),
        run("4", &["--grants", "export.csv"]),
    ] {
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty() && !text(&result.stderr).contains("demo-team"));
    }
    for args in [
        &[][..],
        &flags[..2],
        &["--grants", "export.csv", "--account", "demo-team"],
        &["--assignments", "export.csv"],
        &["--memberships", "members.csv"],
        &["--grants", "export.csv", "--group-links", "links.csv"],
    ] {
        assert_eq!(run("4", args).status.code(), Some(2), "{args:?}");
    }
    fs::write(&file, original.replace("app-9", "app-7")).unwrap();
    expected["blocked"] = serde_json::json!({"mismatch":2});
    assert_eq!(summary(3), expected);
    let extra = format!(
        "{}\n2026-01-31,custom,archive,demo-archive,x-7,kit@example.com,plus,okta,group,demo-idp,group-pro\n",
        original.trim_end()
    );
    fs::write(&file, &extra).unwrap();
    expected["subscriptions"] = 2.into();
    expected["blocked"] = serde_json::json!({"shared":1});
    assert_eq!(summary(3), expected);
    fs::write(
        &file,
        extra.replace("2026-01-31,custom,archive", "2026-01-30,custom,archive"),
    )
    .unwrap();
    let stale = run("4", &flags);
    assert_eq!(stale.status.code(), Some(1));
    assert!(stale.stdout.is_empty());
}

#[test]
fn grant_preflight_compares_complete_exports_even_when_counts_and_routes_agree() {
    let dir = Workspace::new("grant-preflight-compare");
    let original = include_str!("../examples/connector.grants.csv");
    let reference = dir.0.join("trusted.csv");
    let candidate = dir.0.join("new.csv");
    fs::write(&reference, original).unwrap();
    let run = |path| {
        run_in(
            &dir.0,
            &[
                "app",
                "check-grants",
                "custom",
                "--workspace",
                "workshop",
                "--account",
                "demo-team",
                "--bound-grants",
                "new.csv",
                "--as-of",
                "2026-01-31",
                "--expect-count",
                "4",
                "--reference",
                path,
                "--json",
            ],
        )
    };
    let compare = |code| {
        let result = run("trusted.csv");
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let mut rows = original.lines();
    let header = rows.next().unwrap();
    let reversed = rows.rev().collect::<Vec<_>>().join("\n");
    fs::write(&candidate, format!("{header}\n{reversed}\n")).unwrap();
    let mut expected = serde_json::json!({
        "kind":"grant_export_comparison", "version":1, "format":"grants-v1",
        "assignments":4, "changed_authorities":0, "reference_blocked":{},
        "candidate_blocked":{}, "passed":true
    });
    assert_eq!(compare(0), expected);
    assert_eq!(run("./new.csv").status.code(), Some(1));
    fs::write(&candidate, original.replace("assignment-2", "replacement")).unwrap();
    expected["changed_authorities"] = 1.into();
    expected["passed"] = false.into();
    assert_eq!(compare(3), expected);

    let extra = format!(
        "{}\n2026-01-31,custom,archive,demo-archive,x-7,kit@example.com,plus,okta,group,demo-idp,group-pro\n",
        original.trim_end()
    );
    fs::write(&candidate, &extra).unwrap();
    expected["candidate_blocked"] = serde_json::json!({"shared":1});
    assert_eq!(compare(3), expected);
    fs::write(&reference, &extra).unwrap();
    expected["reference_blocked"] = serde_json::json!({"shared":1});
    expected["changed_authorities"] = 0.into();
    assert_eq!(compare(3), expected);
    for invalid in [
        original.replace("2026-01-31", "2026-01-30"),
        original.replace("demo-team", "wrong"),
        original.lines().take(4).collect::<Vec<_>>().join("\n"),
    ] {
        fs::write(&reference, invalid).unwrap();
        let result = run("trusted.csv");
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn grant_history_requires_two_dated_counts_and_reports_only_aggregate_changes() {
    let dir = Workspace::new("grant-history");
    let original = include_str!("../examples/connector.grants.csv");
    fs::write(dir.0.join("trusted.csv"), original).unwrap();
    let file = dir.0.join("new.csv");
    let later = original.replace("2026-01-31", "2026-02-01");
    fs::write(&file, &later).unwrap();
    let run = |count: &str, flags: &[&str]| {
        let mut args = vec![
            "app",
            "check-grants",
            "custom",
            "--workspace",
            "workshop",
            "--account",
            "demo-team",
            "--bound-grants",
            "new.csv",
            "--as-of",
            "2026-02-01",
            "--expect-count",
            count,
            "--json",
        ];
        args.extend(flags);
        run_in(&dir.0, &args)
    };
    let flags = [
        "--reference",
        "trusted.csv",
        "--reference-as-of",
        "2026-01-31",
        "--reference-count",
        "4",
    ];
    for (args, code) in [
        (&flags[..2], 1),
        (&flags[..4], 2),
        (&flags[2..], 2),
        (&flags[4..], 2),
    ] {
        let result = run("4", args);
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        assert!(result.stdout.is_empty());
    }
    for (index, value) in [(3, "2026-02-01"), (3, "2026-01-30"), (5, "0"), (5, "3")] {
        let mut invalid = flags;
        invalid[index] = value;
        let result = run("4", &invalid);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
    }
    let compare = |count, code| {
        let result = run(count, &flags);
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    assert_eq!(compare("4", 0)["passed"], true);
    let changed = later
        .lines()
        .take(4)
        .collect::<Vec<_>>()
        .join("\n")
        .replace("group-pro", "replacement-group")
        .replace("app-7", "new-id")
        .replace("sol@example.com,pro", "sol@example.com,basic");
    fs::write(&file, &changed).unwrap();
    assert_eq!(run("4", &flags).status.code(), Some(1));
    assert_eq!(
        compare("3", 3),
        serde_json::json!({
            "kind":"grant_export_history", "version":1, "format":"grants-v1",
            "reference_as_of":"2026-01-31", "candidate_as_of":"2026-02-01",
            "reference_assignments":4, "candidate_assignments":3, "changed_authorities":2,
            "reference_blocked":{}, "candidate_blocked":{}, "passed":false,
            "changes":{"added":1,"removed":2,"routes":0,"sources":0,"ids_compared":2,
                       "authority_ids":0,"grant_ids":1,"user_ids":1}
        })
    );
    fs::write(&file, later.replace("app-9", "app-7")).unwrap();
    let ambiguous = compare("4", 3);
    assert_eq!(
        ambiguous["candidate_blocked"],
        serde_json::json!({"mismatch":2})
    );
    assert_eq!(ambiguous["changes"]["routes"], 2);
    assert_eq!(ambiguous["changes"]["ids_compared"], 2);
    assert_eq!(ambiguous["changes"]["user_ids"], 0);
}

#[test]
fn grant_preflight_keeps_directory_and_flat_dependencies_in_the_same_check() {
    let dir = Workspace::new("mixed-grant-preflight");
    let write = |name: &str, csv: &str| fs::write(dir.0.join(name), csv).unwrap();
    write(
        "roles.csv",
        "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-01-31,west,design,pingone,group,custom,studio,pro\n",
    );
    write(
        "members.csv",
        "as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-01-31,west,design,subject-1,lea@example.com,false\n",
    );
    let flat = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-31,custom,studio,ira@example.com,pro,direct,direct,vendor,grant-2\n";
    write("flat.csv", flat);
    let run = |count: &str| {
        run_in(
            &dir.0,
            &[
                "app",
                "check-grants",
                "custom",
                "--workspace",
                "studio",
                "--as-of",
                "2026-01-31",
                "--expect-count",
                count,
                "--grants",
                "flat.csv",
                "--assignments",
                "roles.csv",
                "--memberships",
                "members.csv",
            ],
        )
    };
    let result = run("2");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("subscription assignments: 2"));
    let trusted = dir.0.join("trusted");
    fs::create_dir(&trusted).unwrap();
    for (name, layout) in [
        ("roles.csv", "assignments.csv"),
        ("members.csv", "memberships.csv"),
        ("flat.csv", "flat.csv"),
    ] {
        fs::copy(dir.0.join(name), trusted.join(layout)).unwrap();
    }
    let compare = |members| {
        run_in(
            &dir.0,
            &[
                "app",
                "check-grants",
                "custom",
                "--workspace",
                "studio",
                "--as-of",
                "2026-01-31",
                "--expect-count",
                "2",
                "--grants",
                "flat.csv",
                "--assignments",
                "roles.csv",
                "--memberships",
                members,
                "--reference",
                "trusted",
            ],
        )
    };
    let result = compare("members.csv");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("Changed authorities across all subscriptions: 0"));
    assert_eq!(compare("trusted/memberships.csv").status.code(), Some(1));
    write("flat.csv", &flat.replace("grant-2", "grant-3"));
    let drift = compare("members.csv");
    assert_eq!(drift.status.code(), Some(3));
    assert!(!text(&drift.stdout).contains('@'));
    write("trusted/extra.csv", flat);
    assert_eq!(compare("members.csv").status.code(), Some(1));
    fs::remove_file(trusted.join("extra.csv")).unwrap();
    fs::remove_file(trusted.join("flat.csv")).unwrap();
    assert_eq!(compare("members.csv").status.code(), Some(1));
    write("flat.csv", &flat.replace("ira@", "lea@"));
    let conflict = run("1");
    assert_eq!(conflict.status.code(), Some(3));
    assert!(text(&conflict.stdout).contains("conflicting or duplicate grants"));
    assert!(!text(&conflict.stdout).contains('@'));
    write("flat.csv", &flat.replace("vendor", "west"));
    assert_eq!(run("2").status.code(), Some(1));
}

#[test]
fn collection_plan_distinguishes_eligible_readers_from_catalog_and_saved_sources() {
    let dir = Workspace::new("collection-plan");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let setup = || {
        let result = run(&["app", "list", "--json"]);
        assert!(result.status.success(), "{}", text(&result.stderr));
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    assert_eq!(setup()["profiles"], serde_json::json!({}));
    assert!(!dir.0.join("seatwise.d").exists());
    let tenant = "10000000-0000-0000-0000-000000000001";
    for (app, key, options) in [
        ("outreach", "sales", &[][..]),
        (
            "outreach",
            "east",
            &["--account", "team-1", "--inbox", "private-inbox"],
        ),
        (
            "microsoft-365",
            "office",
            &["--account", tenant, "--plan", "spe-e3"],
        ),
    ] {
        let mut args = vec![
            "app",
            "add",
            app,
            "--name",
            key,
            "--recommended",
            "--coverage-days",
            "120",
        ];
        args.extend_from_slice(options);
        let added = run(&args);
        assert!(added.status.success(), "{}", text(&added.stderr));
    }
    assert!(
        text(&run(&["app", "list"]).stdout)
            .contains("sales | outreach | sales | unknown | owner: Manual")
    );
    fs::write(
        dir.0.join("seatwise.d/training.toml"),
        include_str!("../examples/custom.toml"),
    )
    .unwrap();
    let plan = setup();
    assert_eq!(plan["kind"], "collection_plan");
    assert_eq!(plan["version"], 1);
    let rows = &plan["profiles"];
    assert_eq!(rows["sales"]["inventory"], serde_json::Value::Null);
    assert!(rows["sales"]["api_signal"].is_null());
    assert!(
        !rows["sales"]["formats"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("outreach"))
    );
    assert_eq!(rows["east"]["api_signal"], "last_sign_in");
    assert_eq!(rows["east"]["inventory"], "inbox");
    assert_eq!(rows["office"]["inventory_reader"], "microsoft-licenses");
    assert!(rows["office"]["api_signal"].is_null());
    assert_eq!(rows["training"]["inventory"], "csv");
    assert_eq!(rows["training"]["billing"], "prepaid");
    assert_eq!(rows["training"]["renewal"], true);
    let screen = text(&run(&["app", "list", "--setup"]).stdout);
    assert!(screen.contains("app fetch east") && !screen.contains("app fetch sales"));
    assert!(screen.contains("Inventory only: app microsoft-licenses office"));
    for private in [
        tenant,
        "team-1",
        "private-inbox",
        "licenses.sample.csv",
        "2000",
        "USD",
        "@",
    ] {
        assert!(!screen.contains(private) && !plan.to_string().contains(private));
    }
    assert_eq!(
        run(&["app", "check", "--all", "--json"]).status.code(),
        Some(3)
    );
}

#[test]
fn collection_calendar_filters_readers_without_requiring_deliveries() {
    use serde_json::{Value, json};

    let dir = Workspace::new("collection-days");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let calendar = ["app", "list", "--scheduled", "--json"];
    let empty = run(&calendar);
    assert!(empty.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&empty.stdout).unwrap()["profiles"],
        json!({})
    );
    assert!(!dir.0.join("seatwise.d").exists());
    for (app, key, args) in [
        (
            "outreach",
            "sales",
            &["--account", "team-1", "--scheduled-day", "yesterday"][..],
        ),
        (
            "slack",
            "chat",
            &["--account", "E123", "--plan", "enterprise-plus"],
        ),
    ] {
        let mut options = vec![
            "app",
            "add",
            app,
            "--name",
            key,
            "--recommended",
            "--coverage-days",
            "90",
        ];
        options.extend_from_slice(args);
        let result = run(&options);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let result = run(&calendar);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["kind"], "collection_calendar");
    assert_eq!(report["version"], 1);
    let today = report["run_date"].as_str().unwrap();
    let yesterday = today
        .parse::<jiff::civil::Date>()
        .unwrap()
        .yesterday()
        .unwrap()
        .to_string();
    let rows = &report["profiles"];
    let sales = &rows["sales"]["dates"];
    assert_eq!(sales.as_object().unwrap().len(), 1);
    assert_eq!(rows["sales"]["api_date"], "today");
    assert!(sales[&yesterday]["api_signal"].is_null());
    assert!(
        sales[&yesterday]["formats"]
            .as_array()
            .unwrap()
            .contains(&json!("outreach"))
    );
    let chat = &rows["chat"]["dates"];
    assert_eq!(rows["chat"]["api_date"], "yesterday");
    assert_eq!(chat[&yesterday]["api_signal"], "last_read_or_post");
    assert!(
        chat[&yesterday]["formats"]
            .as_array()
            .unwrap()
            .contains(&json!("slack-activity"))
    );
    assert!(chat[today]["api_signal"].is_null());
    assert!(
        !chat[today]["formats"]
            .as_array()
            .unwrap()
            .contains(&json!("slack-activity"))
    );
    let screen = text(&run(&["app", "list", "--scheduled"]).stdout);
    assert!(screen.contains("app fetch chat") && !screen.contains("app fetch sales"));
    for private in ["team-1", "E123", "@"] {
        assert!(!screen.contains(private) && !report.to_string().contains(private));
    }
    let blocked = run(&[
        "app",
        "list",
        "--scheduled",
        "--expect-date",
        "2000-01-01",
        "--json",
    ]);
    assert_eq!(blocked.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(report["profiles"]["sales"]["dates"], json!({}));
    assert_eq!(report["profiles"]["chat"]["dates"], json!({}));
    for args in [
        &["app", "list", "--setup", "--scheduled"][..],
        &["app", "list", "--setup", "--expect-date", today],
        &["app", "list", "--expect-date", today],
    ] {
        assert_eq!(run(args).status.code(), Some(2), "{args:?}");
    }
    assert!(text(&run(&["app", "list", "--setup"]).stdout).contains("app fetch sales"));
    assert_eq!(
        run(&["app", "check", "--all", "--json"]).status.code(),
        Some(3)
    );
}

#[test]
fn collection_plan_requires_the_figma_policy_but_not_the_saved_evidence() {
    let dir = Workspace::new("setup-figma");
    let settings = dir.0.join("seatwise.d");
    fs::create_dir(&settings).unwrap();
    fs::write(
        settings.join("design.toml"),
        "version=1\napplication='figma'\nworkspace='studio'\nconfig='private.toml'\n\
        figma_directory='private.csv'\nfigma_activity='private.json'",
    )
    .unwrap();
    let policy = dir.0.join("private.toml");
    let setup = || run_in(&dir.0, &["app", "list", "--json"]);
    for invalid in [
        None,
        Some("unknown='private@example.com'"),
        Some("figma_plan='organization'"),
    ] {
        if let Some(content) = invalid {
            fs::write(&policy, content).unwrap();
        }
        let result = setup();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty() && !text(&result.stderr).contains("private"));
    }
    fs::write(
        &policy,
        format!("figma_plan='enterprise'\nactivity_org_id='4321'\n{PREPAID}"),
    )
    .unwrap();
    let result = setup();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let plan: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let row = &plan["profiles"]["design"];
    assert_eq!(row["figma_mode"], "audit_only");
    assert_eq!(row["plan"], "enterprise");
    assert_eq!(row["billing"], "prepaid");
    assert_eq!(row["formats"], serde_json::json!(["people"]));
    assert_eq!(
        row["supplements"],
        serde_json::json!(["figma_directory", "figma_activity"])
    );
    for private in ["private", "4321", "2450", "studio"] {
        assert!(!text(&result.stdout).contains(private));
    }
}

#[test]
fn first_inventory_guidance_keeps_the_selected_subscription_and_only_eligible_sources() {
    let dir = report_workspace("first-inventory");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let added = run(&[
        "app",
        "add",
        "lever",
        "--name",
        "hiring",
        "--workspace",
        "west",
        "--plan",
        "levertrm",
        "--account",
        "talent42",
        "--recommended",
        "--coverage-days",
        "120",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let hint = text(&added.stdout);
    assert!(hint.contains("No inventory saved") && hint.contains("seatwise app check hiring"));
    assert!(hint.contains("lever-activity") && hint.contains("lever-users"));
    assert!(!hint.contains("talent42") && !hint.contains("app fetch"));
    assert!(!dir.0.join("inventory.csv").exists());
    let figma = run(&["app", "add", "figma", "--name", "design"]);
    let people = text(&figma.stdout);
    assert!(people.contains("Figma admin People CSV") && !people.contains("roster"));
    for (key, added) in [("design", people), ("hiring", hint)] {
        let command = format!("seatwise audit --app {key} inventory.csv --as-of YYYY-MM-DD");
        let missing = run(&["audit", "--app", key]);
        assert_eq!(missing.status.code(), Some(1));
        assert!(added.contains(&command) && text(&missing.stderr).contains(&command));
        assert!(missing.stdout.is_empty() && !text(&missing.stderr).contains("talent42"));
    }
    let mapped = run(&[
        "app", "add", "custom", "--name", "ops", "--signal", "format",
    ]);
    let hint = text(&mapped.stdout);
    assert!(hint.contains("No license rules") && !hint.contains("app import"));
    assert!(hint.contains("seatwise app roster ops --out inventory.csv"));
    assert!(
        run(&["app", "roster", "ops", "--out", "inventory.csv"])
            .status
            .success()
    );
    let file = dir.0.join("inventory.csv");
    let header = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        format!("{header}kit@example.com,paid,2025-01-01,false,2026-12-01\n"),
    )
    .unwrap();
    let result = run(&[
        "audit",
        "--app",
        "ops",
        "inventory.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("custom / ops") && !text(&result.stdout).contains('@'));
    let inbox = run(&[
        "app",
        "add",
        "custom",
        "--name",
        "daily",
        "--inbox",
        "private-inbox",
    ]);
    assert!(text(&inbox.stdout).contains("Run `seatwise audit --app daily`."));
    assert!(
        text(&inbox.stdout)
            .contains("seatwise app deliver daily --csv inventory.csv --as-of YYYY-MM-DD")
    );
    assert!(text(&inbox.stdout).contains("seatwise app check --all"));
    assert!(!text(&inbox.stdout).contains("private-inbox"));
}

#[test]
fn starter_rosters_match_the_selected_source_and_never_copy_account_data() {
    let dir = Workspace::new("rosters");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = run(&[
        "app",
        "add",
        "github-copilot",
        "--plan",
        "business",
        "--account",
        "sample-org",
        "--recommended",
        "--days",
        "60",
        "--coverage-days",
        "90",
        "--email-column",
        "User, email",
        "--assignments",
        "missing.csv",
        "--memberships",
        "missing-members.csv",
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    assert!(text(&add.stdout).contains(
        "seatwise app fetch github-copilot --roster roster.csv --as-of YYYY-MM-DD --check-only"
    ));
    assert!(!text(&add.stdout).contains("sample-org"));
    let roster = |source: &str, path: &str| {
        run(&[
            "app",
            "roster",
            "github-copilot",
            "--source",
            source,
            "--out",
            path,
        ])
    };
    for (source, expected) in [
        (
            "github-copilot",
            "account,user_id,github_login,pending_cancellation,authority_id,directory_user_id,last_active",
        ),
        (
            "api",
            "account,user_id,authority_id,directory_user_id,last_active",
        ),
        (
            "mapped",
            "account,authority_id,directory_user_id,last_copilot_activity,last_active",
        ),
        (
            "signals-v1",
            "account,user_id,authority_id,directory_user_id",
        ),
    ] {
        let file = format!("{source}.csv");
        let result = roster(source, &file);
        assert!(
            result.status.success() && !text(&result.stdout).contains("sample-org"),
            "{}",
            text(&result.stderr)
        );
        let path = dir.0.join(&file);
        let contents = fs::read_to_string(&path).unwrap();
        assert_eq!(
            contents,
            format!("\"User, email\",license,assigned_on,protected,{expected}\n")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    assert!(!roster("graph", "wrong.csv").status.success());
    assert!(!dir.0.join("wrong.csv").exists());
    assert!(!roster("mapped", "wrong.txt").status.success());
    assert!(!dir.0.join("wrong.txt").exists());
    assert!(!roster("api", "mapped.csv").status.success());
    assert!(
        fs::read_to_string(dir.0.join("mapped.csv"))
            .unwrap()
            .contains("last_copilot_activity")
    );

    let unsafe_header = run(&["app", "add", "custom", "--signal", "=formula"]);
    assert!(unsafe_header.status.success());
    assert!(text(&unsafe_header.stdout).contains("Rename formula-like mapped headers"));
    assert!(!text(&unsafe_header.stdout).contains("app roster custom --out"));
    assert!(
        !run(&["app", "roster", "custom", "--out", "unsafe.csv"])
            .status
            .success()
    );
    assert!(!dir.0.join("unsafe.csv").exists());
}

#[test]
fn profile_sources_match_the_configured_reader_without_opening_the_roster_or_printing_account_ids()
{
    let dir = Workspace::new("profile-sources");
    let run = |args: &[&str]| run_in(&dir.0, args);
    for (plan, allowed) in [("enterprise", true), ("business", false)] {
        assert!(
            run(&[
                "app",
                "add",
                "miro",
                "--name",
                plan,
                "--plan",
                plan,
                "--account",
                "987654321",
                "--email-column",
                "principal",
                "--assignments",
                "missing-grants.csv",
                "--memberships",
                "missing-memberships.csv",
                "--signal-days",
                "last_active=150",
                "--inbox",
                "missing-inbox",
            ])
            .status
            .success()
        );
        let result = run(&["app", "check", plan, "--json"]);
        assert_eq!(result.status.success(), allowed, "{}", text(&result.stderr));
        if !allowed {
            assert!(result.stdout.is_empty());
            continue;
        }
        let raw = text(&result.stdout);
        assert!(!raw.contains("987654321") && !raw.contains("missing-"));
        let report: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(report["window_days"]["last_active"], 150);
        assert_eq!(report["window_days"]["last_miro_activity"], 90);
        let paths = report["sources"].as_array().unwrap();
        let source = |kind: &str| paths.iter().find(|p| p["kind"] == kind).unwrap();
        assert_eq!(source("api")["date"], "today");
        assert_eq!(
            source("api")["roster"],
            serde_json::json!([
                "principal",
                "license",
                "assigned_on",
                "protected",
                "account",
                "user_id",
                "authority_id",
                "directory_user_id"
            ])
        );
        assert_eq!(
            source("api")["supplied"],
            serde_json::json!(["last_miro_activity"])
        );
        assert_eq!(
            source("api")["roster_activity"],
            serde_json::json!(["last_active"])
        );
        assert_eq!(source("signals-v1")["periods"]["range"]["minimum"], 150);
        assert_eq!(
            source("signals-v1")["supplied"],
            source("mapped")["roster_activity"]
        );
    }
}

#[test]
fn profile_sources_separate_native_report_windows_from_independent_and_collector_dates() {
    let dir = Workspace::new("native-sources");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = |key: &str| {
        let out = run(&["app", "check", key, "--json"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        report["sources"].as_array().unwrap().clone()
    };
    assert!(
        run(&[
            "app",
            "add",
            "notion",
            "--plan",
            "enterprise",
            "--account",
            "aaaaaaaa-1111-4111-8111-000000000001",
            "--days",
            "400",
            "--signal-days",
            "last_page_activity=60"
        ])
        .status
        .success()
    );
    let paths = check("notion");
    let native = paths.iter().find(|s| s["kind"] == "native").unwrap();
    assert_eq!(native["format"], "notion");
    assert_eq!(native["license"], "member");
    assert_eq!(native["date"], "completed_day");
    assert_eq!(
        native["history"],
        serde_json::json!({
            "kind": "bounded_events", "window_days": 60, "maximum_days": 365,
            "first_stale_period": 61
        })
    );
    assert_eq!(
        native["periods"]["range"],
        serde_json::json!({"minimum":60,"maximum":365})
    );
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_active"])
    );
    assert_eq!(
        native["supplied"],
        serde_json::json!(["last_page_activity"])
    );
    assert_eq!(
        paths.iter().find(|s| s["kind"] == "signals-v1").unwrap()["periods"]["range"]["minimum"],
        400
    );
    assert!(
        run(&[
            "app",
            "add",
            "microsoft-365",
            "--signal-days",
            "last_exchange=120"
        ])
        .status
        .success()
    );
    let paths = check("microsoft-365");
    let graph = paths.iter().find(|s| s["format"] == "graph").unwrap();
    assert_eq!(graph["periods"]["one_of"], serde_json::json!([180]));
    assert_eq!(graph["date"], "refresh");
    assert_eq!(graph["history"]["kind"], "last_seen");
    assert!(
        run(&["app", "add", "microsoft-teams", "--days", "181"])
            .status
            .success()
    );
    assert!(
        check("microsoft-teams")
            .iter()
            .all(|s| s["kind"] != "native")
    );
    assert!(
        run(&["app", "add", "custom", "--signal", "period"])
            .status
            .success()
    );
    let paths = check("custom");
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0]["kind"], "mapped");
    assert_eq!(paths[0]["history"]["kind"], "operator_defined");
}

#[test]
fn catalog_filters_return_the_exact_plan_context_without_a_workspace() {
    let dir = Workspace::new("plan-finder");
    let search = |args: &[&str]| run_in(&dir.0, &[&["app", "catalog"][..], args].concat());
    let output = search(&[
        "COMMUNICATION",
        "--with",
        "reader",
        "--with",
        "activity-report",
        "--json",
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["kind"], "catalog_matches");
    assert_eq!(
        result["with"],
        serde_json::json!(["reader", "activity-report"])
    );
    let slack = result["matches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["application"]["id"] == "slack")
        .collect::<Vec<_>>();
    assert_eq!(slack.len(), 1);
    let exact = run_in(
        &dir.0,
        &[
            "app",
            "plans",
            "slack",
            "--plan",
            "enterprise-plus",
            "--json",
        ],
    );
    let plan: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
    assert_eq!(slack[0]["application"], plan["application"]);
    for field in ["plan", "capabilities", "provisioning"] {
        assert_eq!(slack[0][field], plan["plans"][0][field]);
    }
    let zoom = search(&[
        "zoom",
        "--with",
        "reader,downgrade",
        "--plan",
        "pro-workplace",
    ]);
    let screen = text(&zoom.stdout);
    assert!(screen.contains("zoom / pro-workplace") && screen.contains("licensed -> basic"));
    assert!(!screen.contains("business-workplace") && !screen.contains("zoominfo"));
    for plan in ["pro", "unknown", "typo"] {
        let blocked = search(&[
            "zoom",
            "--with",
            "reader,downgrade",
            "--plan",
            plan,
            "--json",
        ]);
        assert!(!blocked.status.success() && blocked.stdout.is_empty());
        assert!(text(&blocked.stderr).contains("no matching application plan"));
    }
    assert_eq!(search(&["--with", "reader,bogus"]).status.code(), Some(2));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn catalog_distinguishes_manual_from_live_and_suggests_product_signals() {
    let dir = Workspace::new("products");
    let result = run_in(&dir.0, &["app", "catalog", "copilot", "--json"]);
    let catalog: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let products = catalog["applications"].as_array().unwrap();
    assert_eq!(products.len(), 2);
    for product in products {
        let key = product["id"].as_str().unwrap();
        assert_eq!(
            product["collection"],
            if key == "github-copilot" {
                "copilot_seats"
            } else {
                "copilot_report"
            }
        );
        assert!(run_in(&dir.0, &["app", "add", key]).status.success());
        let profile = fs::read_to_string(dir.0.join(format!("seatwise.d/{key}.toml"))).unwrap();
        assert!(profile.contains("last_copilot_activity"));
        assert_eq!(profile.contains("last_active"), key == "github-copilot");
        let options = product["capabilities"]["manual_policy"]["options"]
            .as_array()
            .unwrap();
        assert_eq!(
            options
                .iter()
                .map(|o| o["action"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["keep", "remove_addon"]
        );
    }
    let error = run_in(
        &dir.0,
        &["app", "login", "github-copilot", "example-secret"],
    );
    assert!(!error.status.success() && !text(&error.stderr).contains("example-secret"));
}

#[test]
fn reader_preflight_checks_the_same_roster_before_credentials_and_only_prints_counts() {
    let dir = Workspace::new("reader-preflight");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "app",
            "add",
            "miro",
            "--plan",
            "enterprise-flp",
            "--account",
            "987654321",
            "--recommended",
            "--coverage-days",
            "90",
            "--owner",
            "hybrid",
        ])
        .status
        .success()
    );
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let roster = "account,user_id,email,license,protected,assigned_on,last_active,owner\n\
        987654321,111,lee@example.com,full,false,2025-01-01,2025-02-01,okta\n\
        987654321,222,jo@example.com,full,false,2025-01-01,,direct\n";
    let path = dir.0.join("roster.csv");
    fs::write(&path, roster).unwrap();
    let fetch = |extra: &[&str]| {
        let mut args = vec![
            "app",
            "fetch",
            "miro",
            "--as-of",
            &today,
            "--roster",
            "roster.csv",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let valid = fetch(&["--check-only"]);
    assert!(valid.status.success(), "{}", text(&valid.stderr));
    let summary = text(&valid.stdout);
    assert!(
        summary.contains("2 assignments checked locally") && summary.contains("activity on 1.")
    );
    assert!(!summary.contains('@') && !summary.contains("987654321") && !summary.contains("2025"));
    assert!(valid.stderr.is_empty());
    let captured = fetch(&["--check-only", "--show-roster-pin"]);
    let output = text(&captured.stdout);
    let pin = output
        .lines()
        .find_map(|s| s.strip_prefix("Roster pin: "))
        .unwrap();
    assert_eq!(pin.len(), 64);
    assert!(output.contains("No credential read") && !output.contains('@'));
    let matches = fetch(&["--check-only", "--expect-roster-pin", pin]);
    assert!(matches.status.success() && !text(&matches.stdout).contains(pin));
    fs::write(&path, roster.replace("222,", "333,")).unwrap();
    let mismatch = fetch(&["--check-only", "--expect-roster-pin", pin]);
    assert!(mismatch.stdout.is_empty() && text(&mismatch.stderr).contains("roster pin mismatch"));
    fs::write(&path, roster).unwrap();
    for unpaired in [&["--period", "90"], &["--require-report", "roster.csv"]] {
        assert_eq!(
            fetch(&["--check-only", unpaired[0], unpaired[1]])
                .status
                .code(),
            Some(2)
        );
    }
    let unsupported = fetch(&[
        "--check-only",
        "--require-report",
        "roster.csv",
        "--period",
        "90",
    ]);
    assert!(text(&unsupported.stderr).contains("no comparable native report"));
    fs::write(&path, roster.replace("2025-02-01", "2024-12-31")).unwrap();
    let earlier = fetch(&["--check-only"]);
    assert!(earlier.status.success() && text(&earlier.stdout).contains("activity on 2."));
    assert_eq!(fetch(&[]).status.code(), Some(2));
    for conflict in [
        &["--audit", "--out", "joined.csv"][..],
        &["--audit", "--check-only"],
        &["--deliver", "--check-only"],
        &["--deliver", "--out", "joined.csv"],
        &["--deliver", "--audit"],
        &["--deliver", "--show-roster-pin"],
        &["--audit", "--expect-roster-pin", pin],
        &[
            "--out",
            "joined.csv",
            "--expect-counts-from",
            "summary.json",
        ],
    ] {
        assert_eq!(fetch(conflict).status.code(), Some(2));
    }
    let override_config = fetch(&["--deliver", "--config", "other.toml"]);
    assert_eq!(override_config.status.code(), Some(1));
    assert!(text(&override_config.stderr).contains("profile's own configuration"));
    fs::write(&path, "invalid roster").unwrap();
    let missing = fetch(&["--deliver"]);
    assert!(text(&missing.stderr).contains("configure a dedicated inbox"));
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let profile = dir.0.join("seatwise.d/miro.toml");
    let settings = fs::read_to_string(&profile).unwrap();
    fs::write(&profile, format!("inbox='incoming'\n{settings}")).unwrap();
    let stage = inbox.join(".seatwise-delivery.tmp");
    fs::write(&stage, "another writer").unwrap();
    let busy = fetch(&["--deliver"]);
    assert!(text(&busy.stderr).contains("staging file already exists"));
    assert_eq!(fs::read_to_string(&stage).unwrap(), "another writer");
    fs::remove_file(stage).unwrap();
    fs::create_dir(inbox.join("partial")).unwrap();
    let nested = "incoming/partial/roster.csv";
    fs::write(dir.0.join(nested), "invalid roster").unwrap();
    let rejected = run(&[
        "app",
        "fetch",
        "miro",
        "--roster",
        nested,
        "--as-of",
        &today,
        "--deliver",
    ]);
    assert!(text(&rejected.stderr).contains("outside the delivery directory"));
    fs::remove_file(dir.0.join(nested)).unwrap();
    fs::remove_dir(inbox.join("partial")).unwrap();
    assert_eq!(
        fetch(&["--audit", "--config", "other.toml"]).status.code(),
        Some(1)
    );
    assert_eq!(
        fetch(&["--check-only", "--out", "joined.csv"])
            .status
            .code(),
        Some(2)
    );
    for (invalid, expected) in [
        (
            roster.replace("987654321,222", "123,222"),
            "account does not match",
        ),
        (
            roster.replace(",222,", ",111,"),
            "ambiguous original user_id",
        ),
        (
            roster.replace("last_active", "last_miro_activity"),
            "omit the API column",
        ),
        (
            roster.replace(",owner", ",unrelated"),
            "missing ownership columns",
        ),
        (
            roster.replace(",full,", ",collaborate,"),
            "exact Miro API license",
        ),
    ] {
        fs::write(&path, invalid).unwrap();
        let failed = fetch(&["--check-only"]);
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty());
        assert!(
            text(&failed.stderr).contains(expected),
            "{}",
            text(&failed.stderr)
        );
        let blocked = fetch(&["--audit"]);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(blocked.stdout.is_empty() && text(&blocked.stderr).contains(expected));
        let refused = fetch(&["--deliver"]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty() && text(&refused.stderr).contains(expected));
    }
    assert!(fs::read_dir(inbox).unwrap().next().is_none());
    assert!(!dir.0.join("joined.csv").exists());
}

#[test]
fn zoom_host_periods_are_explicit_account_bound_and_checked_before_credential_access() {
    let dir = Workspace::new("zoom-hosts");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan, account, days| {
        run(&[
            "app",
            "add",
            "zoom",
            "--plan",
            plan,
            "--account",
            account,
            "--recommended",
            "--host-periods",
            "--days",
            days,
            "--coverage-days",
            "120",
        ])
    };
    for (plan, account, days) in [
        ("basic", "12345", "90"),
        ("unknown", "12345", "90"),
        ("pro", "012345", "90"),
        ("business", "12345", "97"),
    ] {
        assert!(!add(plan, account, days).status.success());
    }
    assert!(add("business", "12345", "90").status.success());
    let check = run(&["app", "check", "zoom", "--json"]);
    assert!(check.status.success() && !text(&check.stdout).contains("12345"));
    let report: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let reader = report["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "api")
        .unwrap();
    assert_eq!(reader["date"], "yesterday");
    assert_eq!(reader["license"], "licensed");
    assert_eq!(
        reader["supplied"],
        serde_json::json!(["last_host_period_end"])
    );
    assert_eq!(
        reader["roster_activity"],
        serde_json::json!(["last_active", "last_paid_feature"])
    );
    assert_eq!(
        reader["history"],
        serde_json::json!({
            "kind":"positive_intervals","signal":"last_host_period_end","window_days":90,"period_days":120,"interval_days":24
        })
    );
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let yesterday = today.yesterday().unwrap();
    let fetch = |date: jiff::civil::Date| {
        run(&[
            "app",
            "fetch",
            "zoom",
            "--roster",
            "hosts.csv",
            "--as-of",
            &date.to_string(),
            "--check-only",
        ])
    };
    assert!(text(&fetch(today).stderr).contains("yesterday"));
    assert!(text(&fetch(yesterday.yesterday().unwrap()).stderr).contains("yesterday"));
    let roster = "account,user_id,email,license,protected,assigned_on,last_active,last_paid_feature\n\
        12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2022-01-01,2023-01-01,\n";
    let path = dir.0.join("hosts.csv");
    for bad in [
        roster.replace("12345", "12346"),
        roster.replace("aaaaaaaaaaaaaaaaaaaaa1", "short"),
        roster.replace(",licensed,", ",basic,"),
        roster.replace("2023-01-01", "2021-12-31"),
        roster.replace("last_paid_feature", "last_hosted"),
    ] {
        fs::write(&path, bad).unwrap();
        let result = fetch(yesterday);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty() && !text(&result.stderr).contains('@'));
    }
    fs::write(path, roster).unwrap();
    let result = fetch(yesterday);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let screen = text(&result.stdout);
    assert!(screen.contains("activity on 1.") && screen.contains("No credential read"));
    assert!(!screen.contains('@') && !screen.contains("12345"));
    assert!(
        run(&[
            "app",
            "add",
            "zoom",
            "--plan",
            "business",
            "--name",
            "offline",
            "--account",
            "local",
            "--recommended",
            "--coverage-days",
            "180",
            "--signal-days",
            "last_hosted=150",
        ])
        .status
        .success()
    );
    let offline = run(&["app", "check", "offline"]);
    assert!(
        offline.status.success() && text(&offline.stdout).contains("No live reader configured")
    );
}

#[test]
fn zoom_keeps_interval_bounds_out_of_exact_dates_and_reviews_uncertain_recency() {
    let dir = Workspace::new("zoom-recency");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "app",
            "add",
            "zoom",
            "--plan",
            "pro",
            "--account",
            "12345",
            "--recommended",
            "--host-periods",
            "--coverage-days",
            "120",
        ])
        .status
        .success()
    );
    let csv = "account,user_id,email,license,protected,assigned_on,last_active,last_paid_feature,seatwise_app,seatwise_as_of,last_host_period_end\n\
        12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2025-01-01,2026-04-10,2025-12-01,zoom,2026-04-30,2026-02-17\n\
        12345,aaaaaaaaaaaaaaaaaaaaa2,cal@example.com,licensed,false,2025-01-01,2025-12-01,2025-12-01,zoom,2026-04-30,2026-01-24\n\
        12345,aaaaaaaaaaaaaaaaaaaaa3,jo@example.com,licensed,false,2025-01-01,2025-12-01,,zoom,2026-04-30,2026-04-30\n";
    fs::write(dir.0.join("enriched.csv"), csv).unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "zoom",
        "enriched.csv",
        "--as-of",
        "2026-04-30",
        "--export",
        "audit.json",
        "--report-details",
        "records",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(text(&audit.stdout).contains("proposals: 1 | reviews: 2 | keeps: 0"));
    assert!(!text(&audit.stdout).contains("2026-02-17"));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("audit.json")).unwrap()).unwrap();
    let records = &saved["records"];
    let uncertain = &records[0]["activity"][1];
    assert_eq!(uncertain["period_start"], "2026-01-25");
    assert_eq!(uncertain["period_end"], "2026-02-17");
    assert!(uncertain["last"].is_null() && uncertain["recent"].is_null());
    assert_eq!(records[0]["classification"], "insufficient_evidence");
    assert_eq!(records[1]["classification"], "inactive");
    assert!(records[1]["last_active"].is_null());
    assert_eq!(records[1]["activity"][1]["recent"], false);
    assert_eq!(records[2]["reason"], "missing or invalid premium evidence");
}

#[test]
fn gong_reader_needs_corroboration_and_a_completed_day_before_reading_credentials() {
    let dir = Workspace::new("gong");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&["app", "add", "gong", "--account", "us-12345"])
            .status
            .success()
    );
    let check = run(&["app", "check", "gong"]);
    assert!(check.status.success() && text(&check.stdout).contains("api:stats:user-actions"));
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let result = run(&[
        "app",
        "fetch",
        "gong",
        "--roster",
        "absent.csv",
        "--as-of",
        &today,
        "--out",
        "enriched.csv",
    ]);
    assert!(!result.status.success() && text(&result.stderr).contains("completed UTC"));
    assert!(!dir.0.join("enriched.csv").exists());
    assert!(
        run(&["app", "add", "gong", "--name", "mapped"])
            .status
            .success()
    );
    let read =
        |name: &str| fs::read_to_string(dir.0.join(format!("seatwise.d/{name}.toml"))).unwrap();
    assert!(read("gong").contains("last_active"));
    assert!(!read("mapped").contains("last_active"));
    assert!(run(&["app", "check", "mapped"]).status.success());
    assert!(
        run(&[
            "app",
            "add",
            "gong",
            "--name",
            "offline",
            "--account",
            "sales",
            "--signal",
            "last_gong_activity"
        ])
        .status
        .success()
    );
    let offline = run(&["app", "check", "offline"]);
    assert!(
        offline.status.success() && text(&offline.stdout).contains("No live reader configured")
    );
    let bad = run(&[
        "app",
        "fetch",
        "offline",
        "--roster",
        "absent.csv",
        "--as-of",
        "2026-01-01",
        "--out",
        "enriched.csv",
    ]);
    assert!(!bad.status.success() && text(&bad.stderr).contains("company API label"));
}

#[test]
fn miro_only_offers_restricted_downgrades_with_confirmed_flexible_licensing() {
    let dir = Workspace::new("miro");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan| {
        run(&[
            "app",
            "add",
            "miro",
            "--plan",
            plan,
            "--recommended",
            "--coverage-days",
            "90",
        ])
    };
    for plan in ["enterprise", "unknown", "business"] {
        assert!(!add(plan).status.success());
    }
    assert!(add("enterprise-flp").status.success());
    fs::write(
        dir.0.join("boards.csv"),
        "email,license,protected,assigned_on,last_miro_activity,last_active\n\
         lee@example.com,collaborate,false,2025-01-01,2026-01-01,2026-03-01\n\
         ada@example.com,full,false,2025-01-01,,2026-01-01\n\
         kim@example.com,full,false,2025-01-01,2026-03-01,2026-12-19\n\
         sam@example.com,free-restricted,false,2025-01-01,,\n",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "miro",
        "boards.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "result.json",
        "--report-details",
        "records",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(text(&audit.stdout).contains("proposals: 1 | reviews: 1 | keeps: 2"));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("result.json")).unwrap()).unwrap();
    assert_eq!(saved["records"][0]["target"], "free-restricted");
    assert!(
        run(&[
            "app",
            "add",
            "miro",
            "--name",
            "existing",
            "--account",
            "example",
            "--signal",
            "last_active"
        ])
        .status
        .success()
    );
    let old = run(&["app", "check", "existing"]);
    assert!(old.status.success() && text(&old.stdout).contains("No live reader configured"));
}

#[test]
fn inspect_one_plan_uses_exact_keys_and_plan_specific_sources_before_setup() {
    let dir = Workspace::new("inspect-plan");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let zoom = run(&["app", "plans", "zoom", "--plan", "pro-workplace"]);
    assert!(zoom.status.success(), "{}", text(&zoom.stderr));
    let details = text(&zoom.stdout);
    assert!(details.contains("downgrade licensed -> basic") && !details.contains("ZoomInfo"));
    let pro = run(&["app", "plans", "figma", "--plan", "professional"]);
    let details = text(&pro.stdout);
    assert!(pro.status.success() && details.contains("lacks the People CSV"));
    assert!(!details.contains("Reader prerequisites") && !details.contains("Seat review"));
    let credits = run(&["app", "plans", "workday", "--plan", "flex-credits"]);
    let details = text(&credits.stdout);
    assert!(
        credits.status.success() && details.contains("flex_credit (term to date, annual term)")
    );
    assert!(!details.contains("Manual rules") && !details.contains("Vendor provisioning"));
    let inspect = |args: &[&str]| -> serde_json::Value {
        let output = run(args);
        assert!(output.status.success(), "{}", text(&output.stderr));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let selected = inspect(&[
        "app",
        "plans",
        "slack",
        "--plan",
        "enterprise-plus",
        "--json",
    ]);
    let all = inspect(&["app", "plans", "slack", "--json"]);
    let catalog = inspect(&[
        "app",
        "catalog",
        "slack",
        "--plan",
        "enterprise-plus",
        "--json",
    ]);
    let row = all["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["plan"] == "enterprise-plus")
        .unwrap();
    assert_eq!(selected["plans"], serde_json::json!([row]));
    assert_eq!(
        selected["application"]["source"],
        catalog["applications"][0]["source"]
    );
    assert!(
        selected["application"]["source"]
            .as_str()
            .unwrap()
            .contains("admin.analytics.members.activity")
    );
    assert_eq!(
        selected["application"]["signals"],
        row["capabilities"]["fixed_signals"]
    );
    let fallback = inspect(&["app", "plans", "custom", "--plan", "unknown", "--json"]);
    assert_eq!(fallback["plans"][0]["plan"], "unknown");
    for (app, plan) in [("zoom", "pro-workplac"), ("zoo", "pro"), ("custom", "team")] {
        let refused = run(&["app", "plans", app, "--plan", plan, "--json"]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn compare_editions_offline_without_profiles_or_implied_vendor_support() {
    let dir = Workspace::new("plan-comparison");
    let plans = |key: &str| -> serde_json::Value {
        let output = run_in(&dir.0, &["app", "plans", key, "--json"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        let comparison: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(comparison["kind"], "application_plans");
        assert_eq!(comparison["version"], 1);
        assert_eq!(comparison["application"]["id"], key);
        comparison["plans"].clone()
    };
    let miro = plans("miro");
    for plan in ["enterprise", "enterprise-flp", "business", "unknown"] {
        let row = miro
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["plan"] == plan)
            .unwrap();
        let catalog = run_in(
            &dir.0,
            &["app", "catalog", "miro", "--plan", plan, "--json"],
        );
        let catalog: serde_json::Value = serde_json::from_slice(&catalog.stdout).unwrap();
        let single = &catalog["applications"][0];
        assert_eq!(row["capabilities"], single["capabilities"]);
        assert_eq!(row["provisioning"], single["provisioning"]);
        assert_eq!(
            row["capabilities"]["changes"],
            if plan == "enterprise-flp" {
                "manual"
            } else {
                "unsupported"
            }
        );
    }
    let freshdesk = plans("freshdesk");
    assert_eq!(
        freshdesk[0]["capabilities"]["pricing_models"],
        serde_json::json!(["prepaid"])
    );
    assert_eq!(
        freshdesk[0]["capabilities"]["fixed_signals"],
        serde_json::json!(["last_reply_or_note", "last_other_work"])
    );
    assert_eq!(
        freshdesk[3]["capabilities"]["pricing_models"],
        serde_json::json!([])
    );
    let custom = plans("custom");
    assert_eq!(custom.as_array().unwrap().len(), 1);
    assert_eq!(custom[0]["plan"], "unknown");
    assert_eq!(custom[0]["provisioning"]["status"], "unknown");
    let apollo = plans("apollo");
    let dates = &apollo[0]["capabilities"]["native_activity"];
    assert_eq!(dates["supplied"], serde_json::json!([]));
    assert_eq!(
        dates["roster_activity"],
        serde_json::json!(["last_access", "last_apollo_work"])
    );
    assert!(apollo[1]["capabilities"].get("native_activity").is_none());
    let output = run_in(&dir.0, &["app", "plans", "apollo"]);
    let body = text(&output.stdout);
    assert!(body.contains(
        "apollo-users supplies no activity dates; roster: last_access, last_apollo_work"
    ));
    assert!(!body.contains("Import and API refer to native activity sources"));
    let lever = plans("lever");
    assert_eq!(lever[0]["capabilities"]["native_format"], "lever-activity");
    assert_eq!(
        lever[0]["capabilities"]["inventory_alternative"],
        "lever-users"
    );
    assert!(
        lever[3]["capabilities"]
            .get("inventory_alternative")
            .is_none()
    );
    let output = run_in(&dir.0, &["app", "plans", "lever"]);
    assert!(text(&output.stdout).contains(
        "lever-users supplies no activity dates; roster: last_login, last_recruiting_work"
    ));
    let suite = plans("microsoft-365");
    let dates = &suite[0]["capabilities"]["native_activity"];
    assert_eq!(dates["supplied"], serde_json::json!([]));
    assert_eq!(
        dates["supplemental"],
        serde_json::json!([
            "last_exchange",
            "last_teams",
            "last_sharepoint",
            "last_onedrive"
        ])
    );
    assert_eq!(dates["roster_activity"][4], "last_other_use");
    let figma = run_in(&dir.0, &["app", "plans", "figma"]);
    let body = text(&figma.stdout);
    assert!(
        body.lines()
            .any(|s| s.starts_with("organization ") && s.contains("People CSV"))
    );
    assert!(!body.contains("app fetch"));
    let help = run_in(&dir.0, &["app", "plans", "docker"]);
    let body = text(&help.stdout);
    assert!(body.lines().any(|line| line.starts_with("business ")
        && line.contains("docker")
        && line.ends_with("Review only none")));
    assert!(
        !run_in(&dir.0, &["app", "plans", "Communication"])
            .status
            .success()
    );
    assert!(!dir.0.join("seatwise.d").exists());
}

#[test]
fn jetbrains_usage_separates_pool_statistics_from_named_seat_management() {
    use serde_json::{Value, json};
    let dir = Workspace::new("vault-usage");
    let catalog = run_in(&dir.0, &["app", "catalog", "jetbrains", "--json"]);
    let data: Value = serde_json::from_slice(&catalog.stdout).unwrap();
    let c = &data["applications"][0]["capabilities"];
    assert_eq!(c["pool_report"], "jetbrains-usage");
    assert!(c["native_format"].is_null());
    let file = dir.0.join("vault.csv");
    let csv = "allocation_id,allocated_license,user_product,username,user_email,user_ip,user_hostname,external_id,machine_id,user_product_host,used_from,used_to\n\
               private-id,Pack,IDE,Example,private@example.com,192.0.2.1,private-host,private-user,private-machine,Local,2026-01-10T08:00:00Z,2026-01-10T09:00:00Z\n";
    fs::write(&file, csv).unwrap();
    let run = |args: &[&str]| {
        run_in(
            &dir.0,
            &[
                &[
                    "app",
                    "jetbrains-usage",
                    "vault.csv",
                    "--from",
                    "2026-01-10",
                    "--through",
                    "2026-01-10",
                    "--license",
                    "Pack",
                ][..],
                args,
            ]
            .concat(),
        )
    };
    let output = run(&["--json"]);
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "kind":"jetbrains_usage","version":1,"from":"2026-01-10","through":"2026-01-10",
            "usage":{"sessions":1,"open_sessions":0,"allocations":1,"peak_concurrent":1,"peak_seconds":3600,"allocation_seconds":3600}
        })
    );
    let human = text(&run(&[]).stdout);
    assert!(human.contains("not billed seats") && !human.contains("private"));
    fs::write(&file, csv.replace("2026-01-10T09:00:00Z", "")).unwrap();
    let missing = run(&["--json"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty() && text(&missing.stderr).contains("--exported-at"));
    let open = run(&["--json", "--exported-at", "2026-01-11T00:00:00Z"]);
    let result: Value = serde_json::from_slice(&open.stdout).unwrap();
    assert_eq!(result["usage"]["open_sessions"], 1);
    assert_eq!(result["usage"]["allocation_seconds"], 16 * 3600);
    fs::write(&file, csv.replace("08:00:00Z", "private-value")).unwrap();
    let refused = run(&["--json"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty() && !text(&refused.stderr).contains("private"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn capacity_applications_are_searchable_but_never_offer_named_assignments() {
    let dir = Workspace::new("capacity-catalog");
    let result = run_in(
        &dir.0,
        &["app", "catalog", "--plan", "enterprise", "--json"],
    );
    let catalog: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let mut keys = std::collections::BTreeSet::new();
    for app in catalog["applications"].as_array().unwrap() {
        let id = app["id"].as_str().unwrap();
        assert!(keys.insert(id));
        let policy = &app["capabilities"]["manual_policy"];
        let aggregate = matches!(id, "crowdstrike" | "jamf" | "workday");
        assert_eq!(policy.is_null(), id == "figma" || aggregate);
        if id == "notion" {
            let access = &policy["options"][1];
            assert_eq!(access["action"], "remove_access");
            assert_eq!(access["license"], "member");
            assert_eq!(access["access_loss"], true);
        }
        assert_eq!(
            app["capabilities"]["collector_format"].as_str(),
            (id != "figma" && !aggregate).then_some("signals-v1")
        );
        if aggregate {
            assert_eq!(app["collection"], "capacity");
            assert_eq!(app["provisioning"]["status"], "unknown");
            assert_eq!(app["capabilities"]["activity_api"], "unsupported");
            assert_eq!(app["capabilities"]["changes"], "unsupported");
            assert!(app["capabilities"]["capacity"].is_null());
            let result = run_in(&dir.0, &["app", "add", id]);
            assert_eq!(result.status.code(), Some(1));
            assert!(text(&result.stderr).contains("app capacity"));
            assert!(!dir.0.join("seatwise.d").exists());
        }
    }
    assert!(keys.remove("custom") && keys.len() == 60);
    let help = run_in(&dir.0, &["app", "catalog", "security and IT"]);
    assert!(text(&help.stdout).contains("1Password (onepassword)"));
    assert!(
        !run_in(
            &dir.0,
            &[
                "app",
                "add",
                "gitlab",
                "--recommended",
                "--coverage-days",
                "90"
            ]
        )
        .status
        .success()
    );
}

#[test]
fn capacity_template_is_private_and_needs_independent_measurement() {
    use jiff::civil::date;
    use seatwise::apps::capacity;
    let dir = Workspace::new("capacity-template");
    let contract = capacity::contract(
        "workday",
        "flex-credits",
        "pool42",
        date(2023, 3, 1),
        date(2024, 3, 1),
        950,
    )
    .unwrap();
    fs::write(dir.0.join("credits.toml"), contract).unwrap();
    let file = dir.0.join("credits.json");
    let run = |extra: &[&str]| {
        let mut args = vec![
            "app",
            "capacity",
            "workday",
            "--contract",
            "credits.toml",
            "--as-of",
            "2024-02-29",
        ];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    let create = ["--template", "credits.json"];
    let check = ["--statement", "credits.json", "--json"];
    for extra in [
        &[][..],
        &["--json"],
        &["--template", "credits.json", "--json"],
        &["--template", "credits.json", "--statement", "source.json"],
    ] {
        assert!(!run(extra).status.success() && !file.exists());
    }
    let output = run(&create);
    assert!(output.status.success() && !text(&output.stdout).contains("pool42"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    let mut statement: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(statement["account"], "pool42");
    assert_eq!(statement["cumulative"], true);
    assert!(statement.get("purchased").is_none() && statement["observed"].is_null());
    assert_eq!(statement["complete"], false);
    assert!(!run(&check).status.success());
    statement["complete"] = true.into();
    fs::write(&file, statement.to_string()).unwrap();
    assert!(!run(&check).status.success());
    statement["observed"] = 0.into();
    fs::write(&file, statement.to_string()).unwrap();
    assert!(!run(&create).status.success());
    let output = run(&check);
    assert!(output.status.success() && !text(&output.stdout).contains("pool42"));
    let summary: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(summary["comparison"]["below_purchase"], 950);
    assert_eq!(summary["comparison"]["observed"], 0);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

fn capacity_statement(dir: &Workspace, app: &str, day: &str, observed: u32, file: &str) {
    use jiff::civil::date;
    use seatwise::apps::capacity;

    let (plan, purchased) = match app {
        "jamf" => ("jamf-for-mac", 40),
        "workday" => ("flex-credits", 1000),
        _ => panic!("unexpected capacity fixture"),
    };
    let terms = capacity::contract(
        app,
        plan,
        "private42",
        date(2026, 1, 1),
        date(2027, 1, 1),
        purchased,
    )
    .unwrap();
    let blank = capacity::template(
        app,
        terms.as_bytes(),
        day.parse().unwrap(),
        date(2026, 12, 20),
    )
    .unwrap();
    let mut usage: serde_json::Value = serde_json::from_slice(&blank).unwrap();
    usage["complete"] = true.into();
    usage["observed"] = observed.into();
    fs::write(dir.0.join(format!("{app}.toml")), terms).unwrap();
    fs::write(dir.0.join(file), usage.to_string()).unwrap();
}

#[test]
fn capacity_overview_requires_every_pair_before_display_or_export() {
    let dir = Workspace::new("capacity-overview");
    capacity_statement(&dir, "jamf", "2026-12-20", 43, "jamf.json");
    let out = dir.0.join("overview.json");
    let run = |extra: &[&str]| {
        let mut args = vec![
            "contracts",
            "capacity",
            "--as-of",
            "2026-12-20",
            "--json",
            "--export",
            "overview.json",
            "--pair",
            "jamf",
            "jamf.toml",
            "jamf.json",
            "--pair",
        ];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    let pool = ["workday", "workday.toml", "workday.json"];
    let reject = |pair: &[&str]| {
        let output = run(pair);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty() && !out.exists());
        assert!(
            text(&output.stderr).contains("pair 2") && !text(&output.stderr).contains("private42")
        );
    };
    reject(&pool);
    reject(&["jamf", "jamf.toml", "jamf.json"]);
    capacity_statement(&dir, "workday", "2026-12-19", 810, "workday.json");
    reject(&pool);
    capacity_statement(&dir, "workday", "2026-12-20", 810, "workday.json");
    let output = run(&pool);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let saved = fs::read(&out).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        report,
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    );
    for private in ["private42", ".toml", ".json"] {
        assert!(!text(&saved).contains(private));
    }
    assert_eq!(report["kind"], "capacity_overview");
    assert_eq!(report["version"], 1);
    assert!(report.get("since").is_none());
    assert!(report["contracts"][0].get("movement").is_none());
    assert_eq!(report["contracts_above_purchase"], 1);
    assert_eq!(report["contracts_below_purchase"], 1);
    let rows = report["contracts"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["comparison"]["unit"], "macos_device");
    assert_eq!(rows[1]["comparison"]["unit"], "flex_credit");
    assert_eq!(rows[1]["comparison"]["cumulative"], true);
    assert_eq!(rows[1]["covered_days_left"], 12);
    assert!(!run(&pool).status.success());
    assert_eq!(fs::read(&out).unwrap(), saved);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(out.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(!dir.0.join("seatwise.d").exists());
}

#[test]
fn capacity_history_blocks_partial_output_on_a_decreasing_counter() {
    let dir = Workspace::new("capacity-history");
    capacity_statement(&dir, "jamf", "2026-12-20", 43, "jamf.json");
    capacity_statement(&dir, "workday", "2026-12-20", 810, "workday.json");
    capacity_statement(&dir, "jamf", "2026-11-30", 46, "old-jamf.json");
    capacity_statement(&dir, "workday", "2026-11-30", 811, "old-workday.json");
    let history = |extra: &[&str]| {
        let mut args = vec![
            "contracts",
            "capacity",
            "--as-of",
            "2026-12-20",
            "--json",
            "--export",
            "history.json",
            "--history",
            "jamf",
            "jamf.toml",
            "old-jamf.json",
            "jamf.json",
            "--history",
            "workday",
            "workday.toml",
            "old-workday.json",
            "workday.json",
        ];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    let since = ["--since", "2026-11-30"];
    let destination = dir.0.join("history.json");
    let failed = history(&since);
    assert!(!failed.status.success() && text(&failed.stderr).contains("pair 2"));
    assert!(failed.stdout.is_empty() && !destination.exists());
    capacity_statement(&dir, "workday", "2026-11-30", 700, "old-workday.json");
    for args in [
        &[][..],
        &[
            "--since",
            "2026-11-30",
            "--pair",
            "jamf",
            "jamf.toml",
            "jamf.json",
        ],
    ] {
        let bad = history(args);
        assert!(!bad.status.success() && bad.stdout.is_empty() && !destination.exists());
    }
    let result = history(&since);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let summary: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        summary,
        serde_json::from_slice::<serde_json::Value>(&fs::read(destination).unwrap()).unwrap()
    );
    assert_eq!(summary["version"], 2);
    assert_eq!(summary["since"], "2026-11-30");
    assert_eq!(summary["contracts"][0]["movement"]["net_change"], -3);
    assert_eq!(
        summary["contracts"][1]["movement"]["additional_consumed"],
        110
    );
    assert!(!text(&result.stdout).contains("private42"));
    assert!(!dir.0.join("seatwise.d").exists());
}

#[test]
fn old_operator_logins_cannot_generate_device_or_workforce_savings() {
    let dir = Workspace::new("capacity-legacy");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(dir.0.join("operators.csv"),
        "email,license,assigned_on,protected,last_active\noperator@example.com,seat,2025-01-01,false,2026-01-01\n").unwrap();
    for app in ["crowdstrike", "jamf", "workday"] {
        fs::write(
            dir.0.join("seatwise.d/ops.toml"),
            format!(
                "version=1\napplication='{app}'\nworkspace='ops'\npolicy.coverage_days=120\n\
             policy.licenses.seat.inactive='unassign'\n[contract]\ncurrency='USD'\n\
             model='per_assignment'\ntiers.seat.monthly_cents=1000\n"
            ),
        )
        .unwrap();
        let output = run_in(
            &dir.0,
            &[
                "audit",
                "--app",
                "ops",
                "operators.csv",
                "--as-of",
                "2026-12-20",
                "--export",
                "result.json",
            ],
        );
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty() && !dir.0.join("result.json").exists());
        assert!(
            text(&output.stderr).contains("app capacity"),
            "{}",
            text(&output.stderr)
        );
    }
}

#[test]
fn recommended_policy_requires_corroboration_and_exact_license_keys() {
    let dir = Workspace::new("presets");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        !run(&["app", "add", "zoom", "--recommended"])
            .status
            .success()
    );
    assert!(
        run(&[
            "app",
            "add",
            "zoom",
            "--recommended",
            "--coverage-days",
            "100"
        ])
        .status
        .success()
    );
    fs::write(
        dir.0.join("host.csv"),
        "email,license,protected,assigned_on,last_hosted,last_active,last_paid_feature\n\
        jo@example.com,licensed,false,2022-01-01,2026-12-10,2026-12-12,2026-01-01\n\
        lee@example.com,licensed,false,2022-01-01,2026-01-01,2026-02-01,\n\
        rae@example.com,premium,false,2022-01-01,2026-01-01,2026-01-01,2026-01-01\n\
        bo@example.com,licensed,false,2022-01-01,2026-01-01,2026-01-01,2026-12-10\n",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "zoom",
        "host.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(
        text(&audit.stdout).contains("proposals: 1 | reviews: 2 | keeps: 1"),
        "{}",
        text(&audit.stderr)
    );
}

#[test]
fn mapped_profile_flags_bind_roster_columns_and_preserve_protections() {
    let dir = Workspace::new("headers");
    let run = |args: &[&str]| run_in(&dir.0, args);
    for args in [
        ["figma", "--email-column", "Email"],
        ["zoom", "--email-column", "user_id"],
        ["zoom", "--assigned-column", "protected"],
        ["zoom", "--license-column", "last_hosted"],
        ["zoom", "--protected-column", " Exempt "],
    ] {
        assert!(
            !run(&["app", "add", args[0], args[1], args[2]])
                .status
                .success()
        );
    }
    let added = run(&[
        "app",
        "add",
        "zoom",
        "--recommended",
        "--coverage-days",
        "120",
        "--email-column",
        "Principal",
        "--license-column",
        "Plan",
        "--assigned-column",
        "Licensed Since",
        "--protected-column",
        "Excluded",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    fs::write(
        dir.0.join("meetings.csv"),
        "Principal,Plan,Excluded,Licensed Since,last_active,last_hosted,last_paid_feature\n\
        lee@example.com,licensed,false,2025-01-01,2026-12-01,2026-08-01,2026-08-01\n\
        jo@example.com,licensed,true,2025-01-01,2026-12-01,2026-08-01,2026-08-01\n",
    )
    .unwrap();
    let output = run(&[
        "audit",
        "--app",
        "zoom",
        "meetings.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("proposals: 1 | reviews: 0 | keeps: 1"));
    assert!(!text(&output.stdout).contains('@'));
}

#[test]
fn custom_signal_windows_affect_proposals_without_breaking_reader_limits() {
    let dir = Workspace::new("windows");
    let run = |args: &[&str]| run_in(&dir.0, args);
    for invalid in [
        "other=100",
        "last_hosted=0",
        "last_hosted=731",
        "last_hosted",
    ] {
        assert!(
            !run(&["app", "add", "zoom", "--signal-days", invalid])
                .status
                .success()
        );
    }
    assert!(
        !run(&[
            "app",
            "add",
            "zoom",
            "--signal-days",
            "last_hosted=60",
            "--signal-days",
            "last_hosted=100"
        ])
        .status
        .success()
    );
    let added = run(&[
        "app",
        "add",
        "zoom",
        "--recommended",
        "--coverage-days",
        "180",
        "--days",
        "60",
        "--signal-days",
        "last_paid_feature=180",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    fs::write(
        dir.0.join("meetings.csv"),
        "email,license,protected,assigned_on,last_active,last_hosted,last_paid_feature\n\
        lee@example.com,licensed,false,2025-01-01,2026-12-01,2026-08-01,2026-08-01\n",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "zoom",
        "meetings.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "observations.json",
        "--report-details",
        "records",
    ]);
    assert!(text(&audit.stdout).contains("proposals: 0 | reviews: 0 | keeps: 1"));
    assert!(!text(&audit.stdout).contains("last_hosted"));
    let saved = fs::read_to_string(dir.0.join("observations.json")).unwrap();
    assert!(!saved.contains('@'));
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let activity = &report["records"][0]["activity"];
    assert_eq!(
        activity[1],
        serde_json::json!({
            "column":"last_hosted", "kind":"ordinary", "window_days":60,
            "last":"2026-08-01", "recent":false
        })
    );
    assert_eq!(
        activity[2],
        serde_json::json!({
            "column":"last_paid_feature", "kind":"premium", "window_days":180,
            "last":"2026-08-01", "recent":true
        })
    );
    let shown = run(&[
        "audit",
        "--app",
        "zoom",
        "meetings.csv",
        "--as-of",
        "2026-12-20",
        "--show",
        "keeps",
    ]);
    let screen = text(&shown.stdout);
    assert!(screen.contains("last_hosted: 2026-08-01, outside window (60 days)"));
    assert!(screen.contains("last_paid_feature: 2026-08-01, recent (180 days)"));
    let gong = |name: &str, column: &str| {
        assert!(
            run(&[
                "app",
                "add",
                "gong",
                "--account",
                "us-12345",
                "--name",
                name,
                "--days",
                "180",
                "--signal-days",
                column
            ])
            .status
            .success()
        );
        run(&["app", "check", name])
    };
    assert!(gong("sales", "last_gong_activity=118").status.success());
    assert!(!gong("calls", "last_active=118").status.success());
}

#[test]
fn licensed_copilot_report_is_not_suite_evidence_and_conflicts_go_to_review() {
    let dir = Workspace::new("licensed-copilot");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let key = "microsoft-365-copilot";
    assert!(
        run(&["app", "add", key, "--recommended", "--coverage-days", "180"])
            .status
            .success()
    );
    assert!(text(&run(&["app", "check", key]).stdout).contains("Offline Graph CSV import"));
    let roster = "email,license,protected,assigned_on\n\
                  jo@example.com,copilot,false,2025-01-01\n\
                  lee@example.com,copilot,false,2025-01-01\n\
                  ren@example.com,copilot,false,2025-01-01\n\
                  pat@example.com,copilot,false,2025-01-01\n\
                  obi@example.com,copilot,false,2025-01-01\n";
    let report = "Report Refresh Date,User Principal Name,Report Period,Last Activity Date,Word Copilot Last Activity Date,Microsoft Teams Copilot Last Activity Date,Active Usage Days for all apps\n\
                  2026-12-20,LEE@example.com,180,2026-12-16,,2026-12-16,1\n\
                  2026-12-20,jo@example.com,180,2026-08-01,2026-07-01,,3\n\
                  2026-12-20,ren@example.com,180,,,,0\n\
                  2026-12-20,pat@example.com,180,2026-07-14,2026-12-15,,2\n\
                  2026-12-20,obi@example.com,180,2025-07-01,,,1\n";
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    let import = |data: &str, days: &str| {
        fs::write(dir.0.join("graph.csv"), data).unwrap();
        run(&[
            "app",
            "import",
            key,
            "--roster",
            "roster.csv",
            "--report",
            "graph.csv",
            "--period",
            days,
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    for bad in [
        report.replace("jo@example.com", "concealed"),
        report.replace("jo@", "ren@"),
        report.replace("jo@", "other@"),
        report.replace("Word Copilot Last Activity Date", "Last Activity Date"),
        report.replace("Microsoft Teams Copilot", "Other"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace(",180,", ",90,"),
    ] {
        assert!(!import(&bad, "180").status.success());
    }
    assert!(
        !import(&report.replace(",180,", ",30,"), "30")
            .status
            .success()
    );
    let result = import(report, "180");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let audit = run(&[
        "audit",
        "--app",
        key,
        "joined.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "review.json",
        "--report-details",
        "records",
    ]);
    assert!(
        text(&audit.stdout).contains("proposals: 1 | reviews: 3 | keeps: 1"),
        "{}",
        text(&audit.stderr)
    );
    let review = fs::read_to_string(dir.0.join("review.json")).unwrap();
    assert!(review.contains("remove_addon") && !review.contains('@'));
    assert!(run(&["app", "add", "microsoft-365"]).status.success());
    assert!(
        !run(&[
            "audit",
            "--app",
            "microsoft-365",
            "joined.csv",
            "--as-of",
            "2026-12-20"
        ])
        .status
        .success()
    );
    let profile = dir.0.join(format!("seatwise.d/{key}.toml"));
    let invalid = fs::read_to_string(&profile)
        .unwrap()
        .replace("remove_addon", "deactivate");
    fs::write(profile, invalid).unwrap();
    assert!(!run(&["app", "check", key]).status.success());
}

#[test]
fn connector_comparison_is_private_and_distinguishes_drift_from_invalid_inputs() {
    let dir = Workspace::new("compare-connector");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(
        dir.0.join("seatwise.d/workshop.toml"),
        include_str!("../examples/connector.toml"),
    )
    .unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        include_str!("../examples/connector.roster.csv"),
    )
    .unwrap();
    let compare = |format, candidate, options: &[&str]| {
        let mut args = vec![
            "app",
            "compare-connector",
            "workshop",
            "--format",
            format,
            "--as-of",
            "2026-01-31",
            "--roster",
            "roster.csv",
            "--reference",
            "approved.csv",
            "--candidate",
            candidate,
            "--json",
        ];
        args.extend_from_slice(options);
        run_in(&dir.0, &args)
    };
    let period = ["--period", "120"];
    for (format, original, changed, options, field) in [
        (
            "signals-v1",
            include_str!("../examples/connector.signals.csv"),
            ("2025-10-09", "2025-10-08"),
            period.as_slice(),
            "changed_assignments",
        ),
        (
            "bound-flat",
            include_str!("../examples/connector.grants.csv"),
            ("assignment-3", "other"),
            &[][..],
            "changed_authorities",
        ),
    ] {
        fs::write(dir.0.join("approved.csv"), original).unwrap();
        fs::write(dir.0.join("candidate.csv"), original).unwrap();
        let same = compare(format, "candidate.csv", options);
        assert!(same.status.success(), "{}", text(&same.stderr));
        let ok: serde_json::Value = serde_json::from_slice(&same.stdout).unwrap();
        assert_eq!(ok["matches"], true);
        assert_eq!(ok[field], 0);
        let pinned = |extra: &[&str]| compare(format, "candidate.csv", &[options, extra].concat());
        let capture = pinned(&["--show-reference-pin"]);
        assert!(capture.status.success(), "{}", text(&capture.stderr));
        let captured: serde_json::Value = serde_json::from_slice(&capture.stdout).unwrap();
        let pin = captured["reference_pin"].as_str().unwrap();
        let mut expected = ok.clone();
        expected["version"] = 2.into();
        expected["reference_checked"] = false.into();
        expected["reference_pin"] = pin.into();
        expected["seatwise_version"] = env!("CARGO_PKG_VERSION").into();
        expected["as_of"] = "2026-01-31".into();
        expected["period"] = serde_json::json!((!options.is_empty()).then_some(120));
        expected["candidate_sha256"] = sha256(original.as_bytes()).into();
        assert_eq!(captured, expected);
        let frozen = pinned(&["--expect-reference-pin", pin, "--show-comparison-pin"]);
        assert!(frozen.status.success(), "{}", text(&frozen.stderr));
        let mut exact: serde_json::Value = serde_json::from_slice(&frozen.stdout).unwrap();
        let comparison_pin = exact["comparison_pin"].as_str().unwrap().to_owned();
        assert_eq!(exact["version"], 4);
        assert_eq!(exact["comparison_checked"], false);
        assert_eq!(exact["reference_checked"], true);
        assert!(exact.get("reader_coverage").is_none());
        let guard = ["--expect-comparison-pin", comparison_pin.as_str()];
        let repeated = pinned(&guard);
        assert!(repeated.status.success(), "{}", text(&repeated.stderr));
        exact["comparison_checked"] = true.into();
        exact["reference_checked"] = false.into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&repeated.stdout).unwrap(),
            exact
        );
        for flag in ["--show-comparison-pin", "--show-reference-pin"] {
            assert_eq!(pinned(&[flag, guard[0], guard[1]]).status.code(), Some(2));
        }
        for wrong in [
            pin,
            "incomplete",
            captured["candidate_sha256"].as_str().unwrap(),
        ] {
            let refused = pinned(&[guard[0], wrong]);
            assert_eq!(refused.status.code(), Some(1));
            assert!(refused.stdout.is_empty() && !text(&refused.stderr).contains(wrong));
        }
        // A change in row order is fine for upgrades but not for exact reproduction.
        let mut lines = original.lines();
        let reordered = format!(
            "{}\n{}\n",
            lines.next().unwrap(),
            lines.rev().collect::<Vec<_>>().join("\n")
        );
        fs::write(dir.0.join("candidate.csv"), reordered).unwrap();
        assert!(pinned(&["--expect-reference-pin", pin]).status.success());
        let refused = pinned(&guard);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty() && !text(&refused.stderr).contains(&comparison_pin));
        assert_eq!(
            pinned(&["--show-reference-pin", "--expect-reference-pin", pin])
                .status
                .code(),
            Some(2)
        );
        let invalid = pinned(&["--expect-reference-pin", "invalid"]);
        assert_eq!(invalid.status.code(), Some(1));
        assert!(invalid.stdout.is_empty());
        let wrong_period = if options.is_empty() { &period[..] } else { &[] };
        let rejected = compare(format, "candidate.csv", wrong_period);
        assert_eq!(rejected.status.code(), Some(1));
        assert!(text(&rejected.stderr).contains("--period"));
        fs::write(
            dir.0.join("candidate.csv"),
            original.replace(changed.0, changed.1),
        )
        .unwrap();
        let drift = compare(format, "candidate.csv", options);
        assert_eq!(drift.status.code(), Some(3), "{}", text(&drift.stderr));
        let result: serde_json::Value = serde_json::from_slice(&drift.stdout).unwrap();
        assert_eq!(result["matches"], false);
        assert_eq!(result[field], 1);
        assert_eq!(result["assignments"], 4);
        let checked = pinned(&["--expect-reference-pin", &pin.to_uppercase()]);
        assert_eq!(checked.status.code(), Some(3), "{}", text(&checked.stderr));
        assert_eq!(pinned(&guard).status.code(), Some(1));
        let different = pinned(&["--show-comparison-pin"]);
        assert_eq!(different.status.code(), Some(3));
        let report: serde_json::Value = serde_json::from_slice(&different.stdout).unwrap();
        let repeated = pinned(&[
            guard[0],
            &report["comparison_pin"].as_str().unwrap().to_uppercase(),
        ]);
        assert_eq!(repeated.status.code(), Some(3));
        let reproduced: serde_json::Value = serde_json::from_slice(&repeated.stdout).unwrap();
        assert_eq!(reproduced["comparison_checked"], true);
        assert_eq!(reproduced["matches"], false);
        expected["reference_checked"] = true.into();
        expected["matches"] = false.into();
        expected[field] = 1.into();
        expected["candidate_sha256"] =
            sha256(original.replace(changed.0, changed.1).as_bytes()).into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&checked.stdout).unwrap(),
            expected
        );
        fs::copy(dir.0.join("candidate.csv"), dir.0.join("approved.csv")).unwrap();
        assert!(pinned(&[]).status.success());
        let blocked = pinned(&["--expect-reference-pin", pin]);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(blocked.stdout.is_empty() && text(&blocked.stderr).contains("reference changed"));
        fs::write(dir.0.join("approved.csv"), original).unwrap();
        for private in [
            "@",
            "app-9",
            "2025-",
            "assignment-3",
            "workshop",
            "demo-",
            ".csv",
        ] {
            assert!(!text(&drift.stdout).contains(private));
        }
        fs::write(
            dir.0.join("candidate.csv"),
            original.replace("demo-team", "other"),
        )
        .unwrap();
        for bad in [
            compare(format, "candidate.csv", options),
            compare(format, "./approved.csv", options),
        ] {
            assert_eq!(bad.status.code(), Some(1));
            assert!(bad.stdout.is_empty() && !text(&bad.stderr).contains('@'));
        }
    }
    let v1 = include_str!("../examples/connector.signals.csv");
    let v2 = include_str!("../examples/connector.signals-v2.csv");
    fs::write(dir.0.join("approved.csv"), v1).unwrap();
    fs::write(dir.0.join("candidate.csv"), v2).unwrap();
    let upgrade = |options: &[&str]| compare("signals-v1-to-v2", "candidate.csv", options);
    let same = upgrade(&period);
    assert!(same.status.success(), "{}", text(&same.stderr));
    let invalid = upgrade(&["--period", "120", "--reader-coverage"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        invalid.stdout.is_empty()
            && text(&invalid.stderr).contains("--format api or native-to-api")
    );
    let summary: serde_json::Value = serde_json::from_slice(&same.stdout).unwrap();
    assert_eq!(
        summary,
        serde_json::json!({
            "kind":"connector_comparison", "version":1, "catalog_version":seatwise::apps::CATALOG_VERSION,
            "format":"signals-v1-to-v2", "assignments":4, "changed_assignments":0, "matches":true
        })
    );
    for rejected in [
        upgrade(&[]),
        compare("signals-v1", "candidate.csv", &period),
        compare("signals-v2", "candidate.csv", &period),
    ] {
        assert_eq!(rejected.status.code(), Some(1));
        assert!(rejected.stdout.is_empty());
    }
    fs::write(dir.0.join("candidate.csv"), v2.replace("2025-10-09", "")).unwrap();
    let drift = upgrade(&period);
    assert_eq!(drift.status.code(), Some(3));
    let mut expected = summary;
    expected["matches"] = false.into();
    expected["changed_assignments"] = 1.into();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&drift.stdout).unwrap(),
        expected
    );
    assert!(!dir.0.join("joined.csv").exists());
}

#[test]
fn saved_reader_comparison_finds_evidence_drift_hidden_by_equal_audit_totals() {
    let dir = Workspace::new("saved-reader");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "app",
            "add",
            "github-copilot",
            "--plan",
            "business",
            "--account",
            "example",
            "--recommended",
            "--coverage-days",
            "90",
        ])
        .status
        .success()
    );
    let fields = "account,user_id,email,license,assigned_on,protected,last_active";
    let row = "example,12345,jo@example.com,copilot,2026-01-04,true,";
    fs::write(dir.0.join("roster.csv"), format!("{fields}\n{row}\n")).unwrap();
    let saved = format!(
        "{fields},seatwise_app,seatwise_as_of,last_copilot_activity\n\
                         {row},github-copilot,2026-01-31,2026-01-30\n"
    );
    fs::write(dir.0.join("reference.csv"), &saved).unwrap();
    let candidate = dir.0.join("candidate.csv");
    let compare = |file, options: &[&str]| {
        let mut args = vec![
            "app",
            "compare-connector",
            "github-copilot",
            "--format",
            "api",
            "--as-of",
            "2026-01-31",
            "--roster",
            "roster.csv",
            "--reference",
            "reference.csv",
            "--candidate",
            file,
        ];
        args.extend_from_slice(options);
        run(&args)
    };
    fs::write(&candidate, &saved).unwrap();
    let same = compare("candidate.csv", &["--json"]);
    assert!(same.status.success(), "{}", text(&same.stderr));
    fs::write(&candidate, saved.replace("2026-01-30", "2026-01-28")).unwrap();
    let audit = |file| {
        let result = run(&[
            "audit",
            "--app",
            "github-copilot",
            file,
            "--as-of",
            "2026-01-31",
        ]);
        assert!(result.status.success(), "{}", text(&result.stderr));
        result.stdout
    };
    assert_eq!(audit("reference.csv"), audit("candidate.csv"));
    let changed = compare("candidate.csv", &["--json"]);
    assert_eq!(changed.status.code(), Some(3));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&changed.stdout).unwrap(),
        serde_json::json!({
            "kind":"connector_comparison","version":1,"catalog_version":seatwise::apps::CATALOG_VERSION,
            "format":"api","assignments":1,"changed_assignments":1,"matches":false
        })
    );
    let human = compare("candidate.csv", &[]);
    assert_eq!(human.status.code(), Some(3));
    assert!(text(&human.stdout).contains("1 changed in saved reader output"));
    assert!(!text(&human.stdout).contains('@'));
    for private in ["example", "12345", "2026-", ".csv"] {
        assert!(!text(&human.stdout).contains(private));
    }
    for rejected in [
        compare("./reference.csv", &[]),
        compare("candidate.csv", &["--period", "90"]),
        compare(
            "candidate.csv",
            &["--licenses", "unused.json", "--period", "90"],
        ),
    ] {
        assert_eq!(rejected.status.code(), Some(1));
        assert!(rejected.stdout.is_empty() && !text(&rejected.stderr).contains('@'));
    }
    fs::write(&candidate, saved.replace("2026-01-30", "2026-01-03")).unwrap();
    let invalid = compare("candidate.csv", &["--json"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty() && !text(&invalid.stderr).contains('@'));
    let unknown = saved.replace("2026-01-30", "");
    fs::write(&candidate, &unknown).unwrap();
    fs::write(dir.0.join("reference.csv"), &unknown).unwrap();
    let blank = compare("candidate.csv", &[]);
    assert!(blank.status.success());
    let message = text(&blank.stdout);
    assert!(
        message.contains("1 unknown on both") && message.contains("do not establish inactivity")
    );
    let covered = compare("candidate.csv", &["--json", "--reader-coverage"]);
    assert!(covered.status.success());
    let frozen = compare("candidate.csv", &["--json", "--show-comparison-pin"]);
    let evidence: serde_json::Value = serde_json::from_slice(&frozen.stdout).unwrap();
    assert_eq!(evidence["reader_coverage"]["both_unknown"], 1);
    let pin = evidence["comparison_pin"].as_str().unwrap();
    let repeated = compare("candidate.csv", &["--expect-comparison-pin", pin]);
    assert!(repeated.status.success());
    let output = text(&repeated.stdout);
    assert!(output.contains("Comparison pin (reproduced)") && output.contains("1 unknown on both"));
    assert!(!output.contains("jo@example.com"));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&covered.stdout).unwrap(),
        serde_json::json!({
            "kind":"connector_comparison","version":3,"catalog_version":seatwise::apps::CATALOG_VERSION,
            "format":"api","assignments":1,"changed_assignments":0,"matches":true,
            "reader_coverage":{"same_date":0,"different_dates":0,"reference_only":0,
                "candidate_only":0,"both_unknown":1,"protection_changes":0}
        })
    );
    assert_eq!(
        compare("candidate.csv", &["--reader-coverage"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
}

#[test]
fn native_to_api_checks_outreach_pages_and_prints_only_aggregate_differences() {
    let dir = Workspace::new("native-reader");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "app",
            "add",
            "outreach",
            "--account",
            "team-1",
            "--recommended",
            "--coverage-days",
            "120"
        ])
        .status
        .success()
    );
    let check = run(&["app", "check", "outreach", "--json"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&check.stdout).unwrap()["reader_reference"],
        "outreach"
    );
    let fields = "account,user_id,email,license,protected,assigned_on,last_outreach_activity";
    let row = "team-1,user-a,lee@example.com,seat,true,2025-01-01,2026-02-10";
    let report = r#"{"meta":{"count":1,"count_truncated":false},"data":[{"type":"user","id":1,
        "attributes":{"userGuid":"user-a","email":"lee@example.com","locked":false,
        "currentSignInAt":"2026-03-01T01:00:00Z","lastSignInAt":"2026-01-02T00:00:00Z"}}]}"#;
    let saved = format!(
        "{fields},seatwise_app,seatwise_as_of,last_sign_in\n{row},outreach,2026-12-20,2026-03-01\n"
    );
    fs::write(dir.0.join("seats.csv"), format!("{fields}\n{row}\n")).unwrap();
    fs::write(dir.0.join("users.json"), report).unwrap();
    fs::write(dir.0.join("reader.csv"), &saved).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let preflight = |period: &str| {
        run(&[
            "app",
            "fetch",
            "outreach",
            "--roster",
            "seats.csv",
            "--as-of",
            &today,
            "--require-report",
            "users.json",
            "--period",
            period,
            "--check-only",
        ])
    };
    let checked = preflight("120");
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    let output = text(&checked.stdout);
    assert!(output.contains("Native report checked") && output.contains("No credential read"));
    assert!(!output.contains('@') && !output.contains("team-1"));
    assert_eq!(preflight("89").status.code(), Some(1));
    let compare = |extra: &[&str]| {
        let mut args = vec![
            "app",
            "compare-connector",
            "outreach",
            "--format",
            "native-to-api",
            "--as-of",
            "2026-12-20",
            "--roster",
            "seats.csv",
            "--reference",
            "users.json",
            "--candidate",
            "reader.csv",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let options = ["--period", "120", "--json"];
    let same = compare(&options);
    assert!(same.status.success(), "{}", text(&same.stderr));
    let captured = compare(&["--period", "120", "--json", "--show-reference-pin"]);
    let replay: serde_json::Value = serde_json::from_slice(&captured.stdout).unwrap();
    assert_eq!(replay["version"], 2);
    assert!(replay.get("reader_coverage").is_none());
    let pin = replay["reference_pin"].as_str().unwrap();
    let with_coverage = || {
        compare(&[
            "--period",
            "120",
            "--json",
            "--reader-coverage",
            "--expect-reference-pin",
            pin,
        ])
    };
    assert_eq!(compare(&[]).status.code(), Some(2));
    assert_eq!(
        compare(&["--period", "120", "--licenses", "users.json"])
            .status
            .code(),
        Some(1)
    );
    fs::write(
        dir.0.join("reader.csv"),
        saved.replace("2026-03-01", "2026-01-02"),
    )
    .unwrap();
    let changed = compare(&options);
    assert_eq!(changed.status.code(), Some(3));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&changed.stdout).unwrap(),
        serde_json::json!({"kind":"connector_comparison","version":1,"catalog_version":seatwise::apps::CATALOG_VERSION,
            "format":"native-to-api","assignments":1,"changed_assignments":1,"matches":false})
    );
    let human = compare(&["--period", "120"]);
    assert!(
        text(&human.stdout).contains("1 changed between native report and saved reader output")
    );
    let coverage = with_coverage();
    assert_eq!(coverage.status.code(), Some(3));
    let result: serde_json::Value = serde_json::from_slice(&coverage.stdout).unwrap();
    assert_eq!(result["version"], 3);
    assert_eq!(result["reader_coverage"]["different_dates"], 1);
    assert_eq!(result["reference_pin"], pin);
    assert_eq!(result["reference_checked"], true);
    assert_ne!(result["candidate_sha256"], replay["candidate_sha256"]);
    fs::write(dir.0.join("users.json"), format!("{report}\n")).unwrap();
    let drift = with_coverage();
    assert_eq!(drift.status.code(), Some(1));
    assert!(drift.stdout.is_empty() && !text(&drift.stderr).contains(pin));
    fs::write(dir.0.join("users.json"), report.replace("user-a", "user-b")).unwrap();
    let invalid = compare(&options);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    for private in ["@", "team-1", "user-a", "user-b", ".csv", ".json", "2026-"] {
        assert!(!text(&invalid.stderr).contains(private) && !text(&human.stdout).contains(private));
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
}

#[test]
fn directory_connector_uses_only_explicit_complete_export_folders() {
    let dir = Workspace::new("directory-replay");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(
        dir.0.join("seatwise.d/ops.toml"),
        "version=1\napplication='custom'\nworkspace='ops'\n\
        grants={assignments='not-here.csv',memberships='also-missing.csv'}\n\
        [policy]\nowner='hybrid'\nlicenses.pro.inactive='keep'",
    )
    .unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        lee@example.com,pro,2025-01-01,true,idp,d1,2025-03-01\n",
    )
    .unwrap();
    let with_options = |candidate, options: &[&str]| {
        let mut args = vec![
            "app",
            "compare-connector",
            "ops",
            "--format",
            "directory",
            "--as-of",
            "2026-01-31",
            "--roster",
            "roster.csv",
            "--reference",
            "reference",
            "--candidate",
            candidate,
            "--json",
        ];
        args.extend_from_slice(options);
        run_in(&dir.0, &args)
    };
    let compare = |candidate| with_options(candidate, &[]);
    let assignments = "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-01-31,idp,engineering,okta,group,custom,ops,pro\n";
    for folder in ["reference", "candidate"] {
        let path = dir.0.join(folder);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("assignments.csv"), assignments).unwrap();
        fs::write(
            path.join("memberships.csv"),
            "as_of,authority_id,grant_id,user_id,email,inherited\n\
            2026-01-31,idp,engineering,d1,lee@example.com,false\n",
        )
        .unwrap();
    }
    let result = compare("candidate");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(compare("./reference").status.code(), Some(1));
    let candidate = dir.0.join("candidate");
    let capture = with_options("candidate", &["--show-comparison-pin"]);
    let frozen: serde_json::Value = serde_json::from_slice(&capture.stdout).unwrap();
    let guard = [
        "--expect-comparison-pin",
        frozen["comparison_pin"].as_str().unwrap(),
    ];
    assert!(with_options("candidate", &guard).status.success());
    fs::write(
        candidate.join("assignments.csv"),
        assignments.replace('\n', "\r\n"),
    )
    .unwrap();
    assert!(compare("candidate").status.success());
    let blocked = with_options("candidate", &guard);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty());
    fs::write(
        candidate.join("assignments.csv"),
        format!("{assignments}2026-01-31,idp,engineering,okta,group,gong,sales,paid\n"),
    )
    .unwrap();
    let output = compare("candidate");
    assert_eq!(output.status.code(), Some(3));
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["changed_authorities"], 1);
    assert_eq!(data["candidate_reconciled"], false);
    assert_eq!(data["matches"], false);
    for value in ["@", "engineering", "sales", "idp", "d1", "ops"] {
        assert!(!text(&output.stdout).contains(value));
    }
    fs::write(candidate.join("other.csv"), "unconfigured").unwrap();
    assert_eq!(compare("candidate").status.code(), Some(1));
    fs::remove_file(candidate.join("other.csv")).unwrap();
    fs::remove_file(candidate.join("memberships.csv")).unwrap();
    assert_eq!(compare("candidate").status.code(), Some(1));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            "../reference/memberships.csv",
            candidate.join("memberships.csv"),
        )
        .unwrap();
        assert_eq!(compare("candidate").status.code(), Some(1));
    }
}

#[test]
fn microsoft_license_reader_checks_dated_independent_evidence_without_login() {
    let dir = &Workspace::new("suite-reader").0;
    let run = |args: &[&str]| run_in(dir, args);
    let tenant = "10000000-0000-0000-0000-000000000001";
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let roster = include_str!("../examples/microsoft-365.roster.csv")
        .replace("2026-12-20", &day.to_string())
        .replace("SPE_E3", "SPE_E5")
        .replace(
            "05e9a617-0261-4cee-bb44-138d3ef5d965",
            "06ebc4ee-1bb5-47dd-8120-11324bc54e06",
        );
    assert!(
        run(&[
            "app",
            "add",
            "microsoft-365",
            "--name",
            "office",
            "--plan",
            "spe-e5",
            "--account",
            tenant,
            "--recommended",
            "--coverage-days",
            "180"
        ])
        .status
        .success()
    );
    let check = run(&["app", "check", "office", "--json"]);
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(
        info["capabilities"]["inventory_reader"],
        "microsoft-licenses"
    );
    assert_eq!(info["capabilities"]["activity_api"], "unsupported");
    assert!(
        info["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["kind"] != "api")
    );
    let read = |args: &[&str]| {
        let mut cmd = vec!["app", "microsoft-licenses", "office"];
        cmd.extend_from_slice(args);
        run(&cmd)
    };
    let local = ["--check-only", "--roster", "users.csv"];
    fs::write(dir.join("users.csv"), &roster).unwrap();
    let checked = read(&local);
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    let stdout = text(&checked.stdout);
    assert!(stdout.contains("5 assignments") && stdout.contains("No credential read"));
    assert!(!stdout.contains('@') && !stdout.contains(tenant));
    for invalid in [
        roster.replace("SPE_E5", "SPE_E3"),
        roster.replace(&day.to_string(), &day.yesterday().unwrap().to_string()),
        roster.replace(",5,8,", ",4,8,"),
        roster.replace("last_other_use", "missing"),
    ] {
        fs::write(dir.join("users.csv"), invalid).unwrap();
        assert_eq!(read(&local).status.code(), Some(1));
    }
    for invalid in [
        &["--check-only"][..],
        &["--out", "report.json"],
        &["--login", "--roster", "users.csv"],
        &[
            "--check-only",
            "--roster",
            "users.csv",
            "--out",
            "report.json",
        ],
    ] {
        assert_eq!(read(invalid).status.code(), Some(2));
    }
    assert!(!dir.join("report.json").exists());
}

#[test]
fn microsoft_edition_inboxes_compare_today_without_blocking_rollover() {
    let dir = &Workspace::new("suite-inboxes").0;
    let run = |args: &[&str]| run_in(dir, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let tenant = "10000000-0000-0000-0000-000000000001";
    for plan in ["spe-e3", "spe-e5"] {
        fs::create_dir(dir.join(plan)).unwrap();
        let added = run(&[
            "app",
            "add",
            "microsoft-365",
            "--name",
            plan,
            "--plan",
            plan,
            "--account",
            tenant,
            "--recommended",
            "--coverage-days",
            "120",
            "--inbox",
            plan,
        ]);
        assert!(added.status.success(), "{}", text(&added.stderr));
    }
    let deliver = |plan: &str, day: jiff::civil::Date, transfer: bool| {
        let day = day.to_string();
        let dated = |input: &str| {
            let mut data = input.replace("2026-12-20", &day);
            if plan == "spe-e5" {
                data = data.replace("SPE_E3", "SPE_E5").replace(
                    "05e9a617-0261-4cee-bb44-138d3ef5d965",
                    "06ebc4ee-1bb5-47dd-8120-11324bc54e06",
                );
            }
            if transfer {
                data = data
                    .replace("20000000-", "21000000-")
                    .replace("@example.com", "@example.org");
            }
            data
        };
        fs::write(
            dir.join("paid.csv"),
            dated(include_str!("../examples/microsoft-365.roster.csv")),
        )
        .unwrap();
        fs::write(
            dir.join("sku.json"),
            dated(include_str!("../examples/microsoft-365.licenses.json")),
        )
        .unwrap();
        run(&[
            "app",
            "import",
            plan,
            "--format",
            "microsoft-licenses",
            "--roster",
            "paid.csv",
            "--report",
            "sku.json",
            "--as-of",
            &day,
            "--period",
            "120",
            "--deliver",
        ])
    };
    let yesterday = today.yesterday().unwrap();
    assert!(deliver("spe-e5", yesterday, false).status.success());
    assert!(deliver("spe-e3", today, false).status.success());
    let blocked = deliver("spe-e5", today, false);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && !text(&blocked.stderr).contains(tenant));
    assert_eq!(fs::read_dir(dir.join("spe-e5")).unwrap().count(), 1);
    let e3 = dir.join("seatwise.d/spe-e3.toml");
    let settings = fs::read_to_string(&e3).unwrap();
    fs::write(
        &e3,
        format!("scheduled_roster_sha256='{}'\n{settings}", "0".repeat(64)),
    )
    .unwrap();
    let sibling = deliver("spe-e5", today, true);
    assert_eq!(sibling.status.code(), Some(1));
    assert!(text(&sibling.stderr).contains("saved roster pin mismatch"));
    assert_eq!(fs::read_dir(dir.join("spe-e5")).unwrap().count(), 1);
    fs::write(&e3, settings).unwrap();
    assert!(deliver("spe-e5", today, true).status.success());
    assert!(dir.join(format!("spe-e5/people-{yesterday}.csv")).is_file());
    let all = run(&["audit", "--all"]);
    assert!(all.status.success(), "{}", text(&all.stderr));
    assert!(text(&all.stdout).contains("audited assignments: 10"));
}

#[test]
fn microsoft_suite_import_validates_every_assignment_before_writing() {
    let dir = &Workspace::new("microsoft-suite").0;
    let run = |args: &[&str]| run_in(dir, args);
    let tenant = "10000000-0000-0000-0000-000000000001";
    let mut setup = vec![
        "app",
        "add",
        "microsoft-365",
        "--plan",
        "spe-e3",
        "--account",
        tenant,
        "--coverage-days",
        "120",
    ];
    assert!(run(&setup).status.success());
    let header = run(&[
        "app",
        "roster",
        "microsoft-365",
        "--source",
        "microsoft-licenses",
        "--out",
        "blank.csv",
    ]);
    assert!(header.status.success(), "{}", text(&header.stderr));
    let roster = include_str!("../examples/microsoft-365.roster.csv");
    assert_eq!(
        fs::read_to_string(dir.join("blank.csv")).unwrap().trim(),
        roster.lines().next().unwrap()
    );
    setup.extend(["--name", "productivity", "--recommended"]);
    assert!(run(&setup).status.success());
    fs::write(dir.join("roster.csv"), roster).unwrap();
    let report = include_str!("../examples/microsoft-365.licenses.json");
    fs::write(dir.join("reference.json"), report).unwrap();
    let source = [
        "productivity",
        "--format",
        "microsoft-licenses",
        "--roster",
        "roster.csv",
        "--as-of",
        "2026-12-20",
        "--period",
        "120",
    ];
    let import = [
        &["app", "import"][..],
        &source,
        &["--report", "candidate.json", "--out", "joined.csv"],
    ]
    .concat();
    let compare = [
        &["app", "compare-connector"][..],
        &source,
        &[
            "--reference",
            "reference.json",
            "--candidate",
            "candidate.json",
            "--json",
        ],
    ]
    .concat();
    fs::write(
        dir.join("candidate.json"),
        report.replace("30000000-", "30000001-"),
    )
    .unwrap();
    for args in [&compare, &import] {
        let failed = run(args);
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty() && !text(&failed.stderr).contains('@'));
    }
    assert!(!dir.join("joined.csv").exists());
    fs::write(dir.join("candidate.json"), report).unwrap();
    let checked = run(&compare);
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&checked.stdout).unwrap()["matches"],
        true
    );
    let capture = run(&[compare.as_slice(), &["--show-reference-pin"]].concat());
    let saved: serde_json::Value = serde_json::from_slice(&capture.stdout).unwrap();
    let pin = saved["reference_pin"].as_str().unwrap();
    let changed = report.replace("40000000-", "40000001-");
    fs::write(dir.join("candidate.json"), &changed).unwrap();
    let replay = [compare.as_slice(), &["--expect-reference-pin", pin]].concat();
    let drift = run(&replay);
    assert_eq!(drift.status.code(), Some(3));
    assert!(drift.stderr.is_empty());
    let data: serde_json::Value = serde_json::from_slice(&drift.stdout).unwrap();
    assert_eq!(data["reference_checked"], true);
    assert_eq!(data["matches"], false);
    assert_eq!(data["assignments"], 5);
    assert_eq!(data["changed_assignments"], 1);
    for private in [
        tenant,
        "20000000-",
        "30000000-",
        "40000000-",
        "40000001-",
        "@",
    ] {
        assert!(!text(&drift.stdout).contains(private));
    }
    fs::write(dir.join("reference.json"), changed).unwrap();
    let blocked = run(&replay);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && text(&blocked.stderr).contains("reference changed"));
    fs::write(dir.join("reference.json"), report).unwrap();
    fs::write(dir.join("candidate.json"), report).unwrap();
    assert!(run(&import).status.success());
    let audit = run(&[
        "audit",
        "--app",
        "productivity",
        "joined.csv",
        "--as-of",
        "2026-12-20",
    ]);
    let totals = text(&audit.stdout);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(
        totals.contains("5 assigned of 8 enabled units")
            && totals.contains("proposals: 0 | reviews: 3 | keeps: 2")
    );
    for private in [tenant, "20000000-", "30000000-", "@", "2026-09-01"] {
        assert!(!totals.contains(private));
    }
    let usage = include_str!("../examples/microsoft-365.usage.csv");
    fs::write(dir.join("usage.csv"), usage).unwrap();
    let combined = |format, dest: &[&str]| {
        run(&[
            &[
                "app",
                "import",
                "productivity",
                "--format",
                format,
                "--roster",
                "roster.csv",
                "--as-of",
                "2026-12-20",
                "--period",
                "180",
                "--report",
                "reference.json",
                "--graph-usage",
                "usage.csv",
            ][..],
            dest,
        ]
        .concat())
    };
    let save = ["--out", "service-dates.csv"];
    assert_eq!(combined("graph", &save).status.code(), Some(1));
    let checked = combined("microsoft-licenses", &["--check-only"]);
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    assert!(!text(&checked.stdout).contains('@'));
    let verify = || combined("microsoft-licenses", &["--verify", "combined.csv"]);
    assert!(
        combined("microsoft-licenses", &["--out", "combined.csv"])
            .status
            .success()
    );
    assert!(verify().status.success());
    fs::write(
        dir.join("usage.csv"),
        usage.replace("2026-09-01", "2026-12-18"),
    )
    .unwrap();
    let blocked = combined("microsoft-licenses", &save);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && !text(&blocked.stderr).contains('@'));
    let invalid = verify();
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty() && !text(&invalid.stderr).contains('@'));
    assert!(!dir.join("service-dates.csv").exists());
}

#[test]
fn microsoft_usage_comparison_requires_shared_licenses_and_returns_only_counts() {
    let dir = &Workspace::new("microsoft-usage").0;
    let run = |args: &[&str]| run_in(dir, args);
    assert!(
        run(&[
            "app",
            "add",
            "microsoft-365",
            "--plan",
            "spe-e3",
            "--recommended",
            "--account",
            "10000000-0000-0000-0000-000000000001",
            "--coverage-days",
            "180",
        ])
        .status
        .success()
    );
    let roster = include_str!("../examples/microsoft-365.roster.csv");
    let usage = include_str!("../examples/microsoft-365.usage.csv");
    fs::write(
        dir.join("roster.csv"),
        roster.replace("2026-09-01,2026-09-02,2026-09-03,2026-09-04,", ",,,,"),
    )
    .unwrap();
    fs::write(
        dir.join("licenses.json"),
        include_bytes!("../examples/microsoft-365.licenses.json"),
    )
    .unwrap();
    fs::write(dir.join("ref.csv"), usage).unwrap();
    fs::write(dir.join("new.csv"), usage).unwrap();
    let compare = |format, extra: &[&str]| {
        run(&[
            &[
                "app",
                "compare-connector",
                "microsoft-365",
                "--format",
                format,
                "--roster",
                "roster.csv",
                "--as-of",
                "2026-12-20",
                "--reference",
                "ref.csv",
                "--candidate",
                "new.csv",
                "--json",
            ][..],
            extra,
        ]
        .concat())
    };
    let full = ["--period", "180", "--licenses", "licenses.json"];
    let result = compare("microsoft-usage", &full);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let replay = |args: &[&str]| compare("microsoft-usage", &[&full[..], args].concat());
    let capture = replay(&["--show-reference-pin"]);
    let data: serde_json::Value = serde_json::from_slice(&capture.stdout).unwrap();
    let pin = data["reference_pin"].as_str().unwrap();
    let licenses = dir.join("licenses.json");
    let original = fs::read(&licenses).unwrap();
    fs::write(&licenses, [&original[..], b"\n"].concat()).unwrap();
    assert!(replay(&[]).status.success());
    let blocked = replay(&["--expect-reference-pin", pin]);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && text(&blocked.stderr).contains("reference changed"));
    fs::write(&licenses, original).unwrap();
    fs::write(dir.join("new.csv"), usage.replacen("2026-09-01", "", 1)).unwrap();
    let result = compare("microsoft-usage", &full);
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap(),
        serde_json::json!({
            "format":"microsoft-usage", "assignments":5, "changed_assignments":1,
            "matches":false, "version":1, "kind":"connector_comparison",
            "catalog_version":seatwise::apps::CATALOG_VERSION,
        })
    );
    assert_eq!(
        compare("microsoft-usage", &full[..2]).status.code(),
        Some(2)
    );
    assert_eq!(
        compare("microsoft-usage", &full[2..]).status.code(),
        Some(2)
    );
    assert_eq!(compare("signals-v1", &full).status.code(), Some(1));
    fs::write(dir.join("roster.csv"), roster).unwrap();
    let conflict = compare("microsoft-usage", &full);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(conflict.stdout.is_empty() && !text(&conflict.stderr).contains('@'));
}

#[test]
fn graph_import_binds_dates_period_and_identity_and_never_guesses_missing_use() {
    let dir = Workspace::new("graph");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let roster = "email,license,assigned_on,protected,user_id\njo@example.com,pro,2023-01-01,false,12\nlee@example.com,pro,2023-01-01,false,34\n";
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    for (key, headers, jo, lee) in [
        (
            "microsoft-teams",
            "User Id,Report Period,Last Activity Date,Is Licensed",
            "12,180,2026-08-01,True",
            "34,180,,True",
        ),
        (
            "microsoft-365",
            "Has Exchange License,Has Teams License,Has SharePoint License,Has OneDrive License,Exchange Last Activity Date,Teams Last Activity Date,SharePoint Last Activity Date,OneDrive Last Activity Date",
            "True,True,True,True,2026-08-01,2026-08-02,2026-08-03,2026-08-04",
            "True,True,True,False,2026-08-01,2026-08-02,2026-08-03,2026-08-04",
        ),
    ] {
        assert!(run(&["app", "add", key]).status.success());
        let path = dir.0.join(format!("seatwise.d/{key}.toml"));
        let policy = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            format!("{policy}\n[policy.licenses.pro]\ninactive = \"unassign\"\n"),
        )
        .unwrap();
        let report = format!(
            "Report Refresh Date,User Principal Name,Is Deleted,Deleted Date,{headers}\n2026-12-20,lee@example.com,False,,{lee}\n2026-12-20,JO@example.com,False,,{jo}\n"
        );
        let dest = format!("{key}.csv");
        let import = |data: &str, days: &str| {
            fs::write(dir.0.join("usage.csv"), data).unwrap();
            run(&[
                "app",
                "import",
                key,
                "--roster",
                "roster.csv",
                "--report",
                "usage.csv",
                "--period",
                days,
                "--as-of",
                "2026-12-20",
                "--out",
                &dest,
            ])
        };
        for bad in [
            report.replace("2026-12-20", "2026-12-19"),
            report.replace("JO@", "lee@"),
            report.replace("JO@example.com", "concealed"),
            report
                .replace("12,180", "55,180")
                .replace("Exchange Last", "Unknown Last"),
        ] {
            assert!(!import(&bad, "180").status.success());
        }
        assert!(!import(&report, "30").status.success());
        let checked = run(&[
            "app",
            "import",
            key,
            "--roster",
            "roster.csv",
            "--report",
            "usage.csv",
            "--period",
            "180",
            "--as-of",
            "2026-12-20",
            "--check-only",
        ]);
        assert!(checked.status.success(), "{}", text(&checked.stderr));
        assert!(text(&checked.stdout).contains("Import checked: 2 assignments"));
        assert!(!text(&checked.stdout).contains('@') && !dir.0.join(&dest).exists());
        fs::write(
            dir.0.join("old.csv"),
            report.replace("2026-08-01", "2026-07-31"),
        )
        .unwrap();
        let drift = run(&[
            "app",
            "compare-connector",
            key,
            "--roster",
            "roster.csv",
            "--reference",
            "old.csv",
            "--candidate",
            "usage.csv",
            "--format",
            "graph",
            "--period",
            "180",
            "--as-of",
            "2026-12-20",
        ]);
        assert_eq!(drift.status.code(), Some(3), "{}", text(&drift.stderr));
        let expected = if key == "microsoft-teams" { 1 } else { 2 };
        assert!(text(&drift.stdout).contains(&format!("{expected} changed after import")));
        let result = import(&report, "180");
        assert!(result.status.success(), "{}", text(&result.stderr));
        let settings = fs::read(&path).unwrap();
        let name = format!("seatwise.d/{key}.toml");
        let saved = seatwise::apps::portfolio::Workspace::from_files([(
            name.as_str(),
            settings.as_slice(),
        )])
        .unwrap();
        let joined = saved
            .import_report(
                key,
                seatwise::apps::SourceKind::Native(seatwise::apps::NativeReport::Graph),
                roster.as_bytes(),
                report.as_bytes(),
                jiff::civil::date(2026, 12, 20),
                180,
            )
            .unwrap();
        assert_eq!(fs::read(dir.0.join(&dest)).unwrap(), joined);
        assert!(!import(&report, "180").status.success());
        let audit = |date| run(&["audit", "--app", key, &dest, "--as-of", date]);
        assert!(!audit("2026-12-21").status.success());
        let result = audit("2026-12-20");
        assert!(
            text(&result.stdout).contains("proposals: 1 | reviews: 1"),
            "{}",
            text(&result.stderr)
        );
        assert!(!text(&result.stdout).contains('@'));
        let contents = fs::read_to_string(dir.0.join(&dest)).unwrap();
        let edited = if key == "microsoft-365" {
            contents.replace("last_exchange,last_teams", "last_teams,last_exchange")
        } else {
            contents.replace("user_id", "other_id")
        };
        fs::write(dir.0.join(&dest), edited).unwrap();
        assert!(!audit("2026-12-20").status.success());
    }
}

#[test]
fn github_copilot_report_matches_current_logins_and_never_infers_expired_activity() {
    let dir = Workspace::new("copilot-activity");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = run(&[
        "app",
        "add",
        "github-copilot",
        "--plan",
        "business",
        "--account",
        "sample-org",
        "--recommended",
        "--days",
        "60",
        "--coverage-days",
        "90",
        "--csv",
        "joined.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    let guide = run(&["app", "check", "github-copilot", "--json"]);
    assert!(!text(&guide.stdout).contains("sample-org"));
    let data: serde_json::Value = serde_json::from_slice(&guide.stdout).unwrap();
    let sources = data["sources"].as_array().unwrap();
    let native = sources.iter().find(|s| s["kind"] == "native").unwrap();
    assert_eq!(native["format"], "github-copilot");
    assert_eq!(native["periods"]["one_of"], serde_json::json!([90]));
    let api = sources.iter().find(|s| s["kind"] == "api").unwrap();
    assert_eq!(api["history"], native["history"]);
    assert_eq!(native["history"]["first_stale_period"], 90);
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_active"])
    );
    assert!(native["roster"].as_array().unwrap().ends_with(&[
        serde_json::json!("github_login"),
        serde_json::json!("pending_cancellation")
    ]));
    assert!(
        sources
            .iter()
            .any(|s| s["kind"] == "api" && !s["roster"].to_string().contains("github_login"))
    );
    let roster = "account,user_id,github_login,pending_cancellation,email,license,protected,assigned_on,last_active\n\
        sample-org,101,sample-lee,false,lee@example.com,copilot,false,2025-01-01,2026-10-11\n\
        sample-org,102,sample-jo,false,jo@example.com,copilot,false,2025-01-01,2026-10-11\n\
        sample-org,103,sample-sam,false,sam@example.com,copilot,false,2025-01-01,2026-10-11\n";
    let report = "report_time,login,last_authenticated_at,last_activity_at,last_surface_used\n\
        2026-12-20T10:00:00Z,sample-sam,2026-09-22T00:00:00Z,,private\n\
        2026-12-20T10:00:00Z,sample-jo,,2026-12-18T00:00:00Z,private\n\
        2026-12-20T10:00:00Z,SAMPLE-LEE,2026-12-19T00:00:00Z,2026-10-10T01:00:00Z,private\n";
    let joined = dir.0.join("joined.csv");
    let import = |assignments: &str, activity: &str, days: &str| {
        fs::write(dir.0.join("roster.csv"), assignments).unwrap();
        fs::write(dir.0.join("report.csv"), activity).unwrap();
        run(&[
            "app",
            "import",
            "github-copilot",
            "--format",
            "github-copilot",
            "--roster",
            "roster.csv",
            "--report",
            "report.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            days,
            "--out",
            "joined.csv",
        ])
    };
    let profile = dir.0.join("seatwise.d/github-copilot.toml");
    let original = fs::read_to_string(&profile).unwrap();
    for bad in [
        original.replace("business", "free"),
        original.replace("sample-org", "bad--org"),
        original.replace("days = 60", "days = 91"),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!import(roster, report, "90").status.success() && !joined.exists());
    }
    fs::write(&profile, original.replace("days = 60", "days = 90")).unwrap();
    let guide = run(&["app", "check", "github-copilot", "--json"]);
    let data: serde_json::Value = serde_json::from_slice(&guide.stdout).unwrap();
    for kind in ["native", "api"] {
        let source = data["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == kind)
            .unwrap();
        assert_eq!(
            source["history"],
            serde_json::json!({
                "kind": "bounded_events", "window_days": 90, "maximum_days": 90,
                "first_stale_period": null
            })
        );
    }
    let warning = "cannot establish inactivity at a 90-day cutoff";
    let check = run(&["app", "check", "github-copilot"]);
    assert_eq!(text(&check.stdout).matches(warning).count(), 2);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    fs::write(dir.0.join("api.csv"), "account,user_id,email,license,protected,assigned_on,last_active\nsample-org,101,lee@example.com,copilot,false,2025-01-01,2025-02-01\n").unwrap();
    let preflight = run(&[
        "app",
        "fetch",
        "github-copilot",
        "--roster",
        "api.csv",
        "--as-of",
        &today,
        "--check-only",
    ]);
    let summary = text(&preflight.stdout);
    assert!(preflight.status.success() && summary.contains(warning) && !summary.contains('@'));
    let imported = import(roster, report, "90");
    assert!(imported.status.success() && text(&imported.stdout).contains(warning));
    let audit = run(&["audit", "--app", "github-copilot"]);
    assert!(text(&audit.stdout).contains("proposals: 0 | reviews: 1 | keeps: 2"));
    fs::remove_file(&joined).unwrap();
    fs::write(&profile, original).unwrap();
    for period in ["60", "91"] {
        assert!(!import(roster, report, period).status.success() && !joined.exists());
    }
    for bad in [
        roster.replace("sample-sam", "Sample-Jo"),
        roster.replace("101,", "0101,"),
        roster.replace("pending_cancellation", "unknown"),
        roster.replace("sample-org", "other"),
        roster.replace("copilot,", "member,"),
    ] {
        assert!(!import(&bad, report, "90").status.success() && !joined.exists());
    }
    for bad in [
        report.replace("last_activity_at", "last_authenticated_at"),
        report.replace("sample-sam", "sample-lee"),
        report.replace("sample-jo", "other"),
        report.replace("12-20T10", "12-19T10"),
        report.replacen("T10:", "T11:", 1),
        report.lines().take(3).collect::<Vec<_>>().join("\n"),
        format!("{report}2026-12-20T10:00:00Z,extra,,,\n"),
    ] {
        assert!(!import(roster, &bad, "90").status.success() && !joined.exists());
    }
    let audit = || run(&["audit", "--app", "github-copilot"]);
    for (input, activity) in [
        (
            roster.replace("sample-lee,false", "sample-lee,true"),
            report.to_owned(),
        ),
        (
            roster.replacen("2025-01-01", "2026-10-11", 1),
            report.to_owned(),
        ),
        (
            roster.to_owned(),
            report.replace("2026-10-10", "2026-09-21"),
        ),
        (
            roster.to_owned(),
            report.replace("2026-10-10T01", "2026-12-20T11"),
        ),
        (
            roster.to_owned(),
            report.replace("2026-10-10T01:00:00Z", "unknown"),
        ),
    ] {
        assert!(import(&input, &activity, "90").status.success());
        assert!(text(&audit().stdout).contains("proposals: 0 | reviews: 2 | keeps: 1"));
        fs::remove_file(&joined).unwrap();
    }
    let result = import(roster, report, "90");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(csv.lines().nth(1).unwrap().ends_with(",90,2026-10-10"));
    assert!(csv.lines().nth(3).unwrap().ends_with(",90,"));
    assert!(
        !csv.contains("private")
            && !csv.contains("sample-lee")
            && !csv.contains("pending_cancellation")
    );
    let screen = text(&audit().stdout);
    assert!(
        screen.contains("proposals: 1 | reviews: 1 | keeps: 1") && !screen.contains('@'),
        "{screen}"
    );
    for bad in [
        csv.replace("2026-10-10", "2026-09-21"),
        csv.replace(",90,", ",91,"),
        csv.replace(",101,", ",0101,"),
    ] {
        fs::write(&joined, bad).unwrap();
        assert!(!audit().status.success());
    }
}

#[test]
fn onepassword_reconciles_each_population_and_withholds_uncertain_charges() {
    let dir = Workspace::new("onepassword");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = [
        "app",
        "add",
        "onepassword",
        "--plan",
        "business",
        "--recommended",
        "--coverage-days",
        "120",
    ];
    assert!(!run(&add).status.success());
    let mut bound = add.to_vec();
    bound.extend(["--account", "demo"]);
    let result = run(&bound);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let profile = dir.0.join("seatwise.d/onepassword.toml");
    let settings = fs::read_to_string(&profile).unwrap()
        + "\n[contract]\ncurrency='USD'\nmodel='per_assignment'\n\
           tiers.member={monthly_cents=800}\ntiers.guest={monthly_cents=300,included=20}\n";
    for invalid in [
        settings.replace("included=20", "included=19"),
        settings.replace("last_sign_in_or_use", "last_login"),
        settings.replace("protected = \"protected\"", "protected = \"guest_count\""),
        settings.replace("business", "teams"),
    ] {
        fs::write(&profile, invalid).unwrap();
        assert!(!run(&["app", "check", "onepassword"]).status.success());
    }
    fs::write(&profile, &settings).unwrap();
    let path = dir.0.join("members.csv");
    let result = run(&["app", "roster", "onepassword", "--out", "members.csv"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let header = fs::read_to_string(&path).unwrap();
    assert_eq!(
        header.trim(),
        "email,license,assigned_on,protected,account,user_id,team_status,member_count,guest_count,last_sign_in_or_use"
    );
    let mut roster = format!(
        "{header}\
        ali@example.com,member,2025-01-01,false,demo,m1,active,3,21,2026-12-15\n\
        jo@example.com,member,2025-01-01,false,demo,m2,active,3,21,2026-03-01\n\
        kim@example.com,member,2025-01-01,false,demo,m3,active,3,21,\n"
    );
    for i in 1..=21 {
        roster.push_str(&format!(
            "g{i}@example.com,guest,2025-01-01,true,demo,g{i},active,3,21,\n"
        ));
    }
    let audit = |csv: &str, dest: &str| {
        fs::write(&path, csv).unwrap();
        run(&[
            "audit",
            "--app",
            "onepassword",
            "members.csv",
            "--as-of",
            "2026-12-20",
            "--export",
            dest,
        ])
    };
    let result = audit(&roster, "audit.json");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let screen = text(&result.stdout);
    assert!(screen.contains("proposals: 0 | reviews: 2 | keeps: 22") && !screen.contains('@'));
    let summary = |file: &str| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(dir.0.join(file)).unwrap()).unwrap()["summary"].clone()
    };
    let saved = summary("audit.json");
    assert_eq!(saved["opportunities"]["inactive"], 1);
    let bill = &saved["billing"];
    assert_eq!(bill["inventory"]["guest"]["assigned"], 21);
    assert_eq!(bill["current_monthly_cents"], 2700);
    assert_eq!(bill["renewal_annual_savings_cents"], 0);
    for (id, status, file) in [
        ("m3", "pending", "pending.json"),
        ("g21", "suspended", "suspended.json"),
    ] {
        let mixed = roster.replace(&format!("{id},active"), &format!("{id},{status}"));
        assert!(audit(&mixed, file).status.success());
        let report = summary(file);
        assert!(report["billing"].is_null());
        assert!(
            report["limitation"]
                .as_str()
                .unwrap()
                .contains("billing status")
        );
    }
    for invalid in [
        roster.replace(",3,21,", ",4,20,"),
        roster.replace(
            "g21@example.com,guest,2025-01-01,true,demo,g21,",
            "ali@example.com,guest,2025-01-01,true,demo,m1,",
        ),
        roster.replace("m2,active", "m2,pending"),
        roster.replace("m1,active", ",active"),
        roster.replace("demo,m1", "other,m1"),
        roster.replace("last_sign_in_or_use", "unrelated_data"),
    ] {
        let result = audit(&invalid, "invalid.json");
        assert!(!result.status.success() && !text(&result.stderr).contains('@'));
        assert!(!dir.0.join("invalid.json").exists());
    }
}

#[test]
fn mural_conflicting_work_dates_cannot_enter_a_handoff_or_renewal_savings() {
    let dir = Workspace::new("mural");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let add = run(&[
        "app",
        "add",
        "mural",
        "--plan",
        "enterprise-tiered",
        "--recommended",
        "--account",
        "studio",
        "--coverage-days",
        "120",
        "--csv",
        "members.csv",
        "--as-of",
        &today,
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    let profile = dir.0.join("seatwise.d/mural.toml");
    let settings = fs::read_to_string(&profile).unwrap()
        + "\n[contract]\ncurrency='USD'\nmodel='prepaid'\nfixed_monthly_cents=5000\n\
           tiers.full={monthly_cents=2000,purchased=3}\n\
           tiers.limited={monthly_cents=0,unlimited=true}\n";
    fs::write(profile, settings).unwrap();
    let starter = run(&["app", "roster", "mural", "--out", "members.csv"]);
    assert!(starter.status.success(), "{}", text(&starter.stderr));
    let members = dir.0.join("members.csv");
    let roster = fs::read_to_string(&members).unwrap();
    fs::write(
        members,
        format!(
            "{roster}\
             lee@example.com,full,2020-01-01,false,studio,m1,enterprise-tiered,{today},active,member,false,0,3,0,{today},true,2021-01-01,2021-02-01\n\
             sam@example.com,full,2020-01-01,false,studio,m2,enterprise-tiered,{today},active,member,false,0,3,0,{today},true,2021-02-01,2021-02-01\n\
             pat@example.com,full,2020-01-01,true,studio,m3,enterprise-tiered,{today},active,company-admin,false,0,3,0,,false,,\n"
        ),
    ).unwrap();
    let result = run(&[
        "audit",
        "--app",
        "mural",
        "--show",
        "follow-ups",
        "--report-details",
        "proposals",
        "--export",
        "review.json",
    ]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let output = text(&result.stdout);
    assert!(output.contains("Record 2: full | reconcile Mural Full-only work"));
    assert!(!output.contains('@') && !output.contains("2021-"));
    let review: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("review.json")).unwrap()).unwrap();
    assert_eq!(review["summary"]["changes"], 1);
    assert_eq!(
        review["summary"]["billing"]["renewal_split"]["from_changes_cents"],
        24000
    );
    let select = |n: &str| {
        run(&[
            "review",
            "--app",
            "mural",
            "--from",
            "review.json",
            "--record",
            n,
            "--export",
            "manual.json",
        ])
    };
    assert!(!select("2").status.success());
    assert!(!dir.0.join("manual.json").exists());
    let selected = select("3");
    assert!(selected.status.success(), "{}", text(&selected.stderr));
    let work: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("manual.json")).unwrap()).unwrap();
    assert_eq!(work["items"][0]["target"], "limited");
}

#[test]
fn hubspot_requires_independent_view_only_checks_and_reprices_only_at_renewal() {
    let dir = Workspace::new("hubspot");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let add = |plan: &str| {
        run(&[
            "app",
            "add",
            "hubspot",
            "--plan",
            plan,
            "--recommended",
            "--account",
            "1042",
            "--coverage-days",
            "120",
            "--csv",
            "seats.csv",
            "--as-of",
            &today,
        ])
    };
    assert!(!add("legacy").status.success());
    let result = add("professional-seats");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let profile = dir.0.join("seatwise.d/hubspot.toml");
    let settings = fs::read_to_string(&profile).unwrap()
        + "\n[contract]\ncurrency='USD'\nmodel='prepaid'\n\
        tiers.sales={monthly_cents=6000,purchased=6,minimum=4}\n\
        tiers.view-only={monthly_cents=0,unlimited=true}\n";
    fs::write(&profile, &settings).unwrap();
    let seats = dir.0.join("seats.csv");
    let result = run(&["app", "roster", "hubspot", "--out", "seats.csv"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let header = fs::read_to_string(&seats).unwrap();
    assert_eq!(
        header.trim_end(),
        "email,license,assigned_on,protected,account,user_id,hubspot_status,super_admin,view_only_ready,last_active,last_paid_feature"
    );
    let roster = format!(
        "{header}\
        lee@example.com,sales,2020-01-01,false,1042,101,active,false,true,{today},2021-01-01\n\
        ali@example.com,sales,2020-01-01,false,1042,102,active,true,true,{today},2021-01-01\n\
        kim@example.com,sales,2020-01-01,false,1042,103,pending,false,true,2021-01-01,2021-01-01\n\
        sam@example.com,sales,2020-01-01,false,1042,104,active,false,,{today},2021-01-01\n\
        pat@example.com,sales,2020-01-01,false,1042,105,active,false,true,{today},\n\
        jo@example.com,view-only,2020-01-01,false,1042,106,active,false,false,,\n"
    );
    fs::write(&seats, &roster).unwrap();
    let result = run(&[
        "audit",
        "--app",
        "hubspot",
        "--report-details",
        "records",
        "--export",
        "review.json",
    ]);
    assert!(
        result.status.success() && !text(&result.stdout).contains('@'),
        "{}",
        text(&result.stderr)
    );
    let read = |name: &str| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let report = read("review.json");
    assert_eq!(report["summary"]["changes"], 1);
    assert_eq!(report["summary"]["reviews"], 4);
    assert_eq!(report["records"][0]["classification"], "underutilized");
    for item in &report["records"].as_array().unwrap()[1..5] {
        assert!(item["target"].is_null());
        assert_eq!(item["classification"], "insufficient_evidence");
    }
    let select = |record: &str| {
        run(&[
            "review",
            "--app",
            "hubspot",
            "--from",
            "review.json",
            "--record",
            record,
            "--export",
            "manual.json",
        ])
    };
    assert!(!select("3").status.success());
    let result = select("2");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let work = read("manual.json");
    assert_eq!(work["items"][0]["target"], "view-only");
    assert!(
        work["application_guidance"]
            .as_str()
            .unwrap()
            .contains("email logging")
    );
    let bill = &work["selected_scenario"]["billing"];
    assert_eq!(bill["next_month_savings_cents"], 0);
    assert_eq!(bill["inventory"]["view-only"]["projected"], 2);
    assert_eq!(bill["inventory"]["view-only"]["additional_needed"], 0);
    assert_eq!(bill["inventory"]["sales"]["reusable_after"], 2);
    assert_eq!(bill["renewal_split"]["without_changes_cents"], 72000);
    assert_eq!(bill["renewal_split"]["from_changes_cents"], 72000);
    let audit = || run(&["audit", "--app", "hubspot"]);
    for restricted in [
        settings.replace("account = \"1042\"", ""),
        settings.replace("coverage_days = 120", ""),
        settings.replace("coverage_days = 120", "coverage_days = 89"),
        settings.replace("owner = \"manual\"", "owner = \"okta\""),
    ] {
        fs::write(&profile, restricted).unwrap();
        assert!(text(&audit().stdout).contains("proposals: 0"));
    }
    for invalid in [
        settings.replace("unlimited=true", "purchased=10"),
        settings
            .replace("prepaid", "per_assignment")
            .replace("purchased=6,", "")
            .replace(",unlimited=true", ""),
        settings.replace("last_paid_feature", "last_login"),
        settings.replace("protected = \"protected\"", "protected = \"super_admin\""),
        settings.replace("professional-seats", "starter-seats"),
    ] {
        fs::write(&profile, invalid).unwrap();
        assert!(!run(&["app", "check", "hubspot"]).status.success());
    }
    fs::write(&profile, settings).unwrap();
    fs::write(
        &seats,
        roster
            .replace("jo@example.com", "lee@example.com")
            .replace(",106,", ",101,"),
    )
    .unwrap();
    assert!(text(&audit().stdout).contains("proposals: 0"));
    for invalid in [
        roster.replace(",106,", ",101,"),
        roster.replace(",1042,", ",1043,"),
    ] {
        fs::write(&seats, invalid).unwrap();
        assert!(!audit().status.success());
    }
}

#[test]
fn smartsheet_distinguishes_paid_use_from_views_without_projecting_recovery() {
    let dir = Workspace::new("smartsheet");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str| {
        run(&[
            "app",
            "add",
            "smartsheet",
            "--plan",
            plan,
            "--account",
            "example-plan",
            "--recommended",
            "--signal-days",
            "last_paid_activity=120",
            "--coverage-days",
            "120",
            "--csv",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    assert!(!add("legacy").status.success());
    let result = add("business");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let profile = dir.0.join("seatwise.d/smartsheet.toml");
    let settings = fs::read_to_string(&profile).unwrap()
        + "\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.member={monthly_cents=1300,purchased=5}\n";
    fs::write(&profile, &settings).unwrap();
    let check = run(&["app", "check", "smartsheet", "--json"]);
    assert!(check.status.success(), "{}", text(&check.stderr));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let source = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "smartsheet")
        .unwrap();
    assert_eq!(
        source["supplied"],
        serde_json::json!(["last_activity", "last_paid_activity"])
    );
    assert_eq!(source["roster_activity"], serde_json::json!([]));
    assert_eq!(source["periods"]["range"]["minimum"], 120);
    let roster = "account,user_id,email,license,assigned_on,protected,assigned_members\n\
        example-plan,101,jo@example.com,member,2025-01-01,false,5\n\
        example-plan,102,lee@example.com,member,2025-01-01,false,5\n\
        example-plan,103,kit@example.com,member,2025-01-01,false,5\n\
        example-plan,104,sam@example.com,member,2025-01-01,false,5\n\
        example-plan,105,kim@example.com,member,2025-01-01,false,5\n";
    let users = "UserID,Email,User Status,Seat Type,Billing,System Admin,Group Admin,Last Activity (UTC),Last Paid Activity (UTC),Department\n\
        101,JO@example.com,Active,Member,Paid,N,N,2026-12-01 10:00:00,2026-08-22T13:00:00Z,private\n\
        102,lee@example.com,Active,Member,Paid,N,N,2026-03-01T10:10:00Z,2026-02-01T11:10:00Z,private\n\
        103,kit@example.com,Active,Member,Paid,N,N,2026-12-04T13:00:00Z,2026-08-23T13:00:00Z,private\n\
        104,sam@example.com,Active,Member,Paid,N,N,2026-06-01T12:00:00Z,,private\n\
        105,kim@example.com,Active,Member,Paid,Y,N,2026-07-01T12:00:00Z,2026-06-01T12:00:00Z,private\n\
        106,pat@example.com,Active,Provisional Member,Converts this cycle,N,N,,,private\n\
        107,ash@example.com,Active,Contributor,Free,N,N,,,private\n\
        108,max@example.com,Active,Guest,Free,N,N,,,private\n\
        109,dev@example.com,Pending,,Free,N,N,,,private\n";
    let path = dir.0.join("joined.csv");
    let import = |roster: &str, report: &str, period: &str| {
        fs::write(dir.0.join("seats.csv"), roster).unwrap();
        fs::write(dir.0.join("users.csv"), report).unwrap();
        run(&[
            "app",
            "import",
            "smartsheet",
            "--format",
            "smartsheet",
            "--roster",
            "seats.csv",
            "--report",
            "users.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            period,
            "--out",
            "joined.csv",
        ])
    };
    assert!(!import(roster, users, "119").status.success());
    for invalid in [
        users.replace("106,", "101,"),
        users.replace("pat@", "Jo@"),
        users.replace("101,", "110,"),
        users.replace("Member,Paid,Y", "Member,Free,Y"),
        users.replace("Contributor,Free", "Contributor,Unknown"),
        users.replace("Contributor,Free", "Contributor,Paid"),
        users.replace("Provisional Member,Converts this cycle", "Member,Paid"),
        users.replace("Member,Paid,Y", "Guest,Free,Y"),
        users.replace("Last Paid Activity (UTC)", "Last Login (UTC)"),
        users.replace("2026-08-22", "2026-12-21"),
        users.replace("2026-08-22T13:00:00Z", "08/22/2026"),
    ] {
        let result = import(roster, &invalid, "120");
        assert!(!result.status.success() && !text(&result.stderr).contains('@') && !path.exists());
    }
    for invalid in [
        roster.replace("member,", "guest,"),
        roster.replace("example-plan,", "another-plan,"),
        roster.replace(",5\n", ",6\n"),
        roster.replacen(",5\n", ",4\n", 1),
        roster.replace("assigned_members", "purchased"),
    ] {
        assert!(!import(&invalid, users, "120").status.success() && !path.exists());
    }
    let saved = import(roster, users, "120");
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let csv = fs::read_to_string(&path).unwrap();
    assert!(!csv.contains("private") && !csv.contains("pat@") && !csv.contains("ash@"));
    let result = run(&[
        "audit",
        "--app",
        "smartsheet",
        "--export",
        "report.json",
        "--report-details",
        "records",
    ]);
    assert!(
        result.status.success() && !text(&result.stdout).contains('@'),
        "{}",
        text(&result.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("report.json")).unwrap()).unwrap();
    let summary = &report["summary"];
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["reviews"], 4);
    assert_eq!(summary["opportunities"]["underutilized"], 1);
    assert_eq!(summary["opportunities"]["inactive"], 1);
    assert_eq!(summary["billing"]["inventory"]["member"]["projected"], 5);
    assert_eq!(summary["billing"]["renewal_annual_savings_cents"], 0);
    assert_eq!(report["records"].as_array().unwrap().len(), 5);
    let selection = run(&[
        "review",
        "--app",
        "smartsheet",
        "--from",
        "report.json",
        "--record",
        "2",
        "--export",
        "work.json",
    ]);
    assert!(!selection.status.success() && !dir.0.join("work.json").exists());
    for (record, expected) in report["records"].as_array().unwrap().iter().zip([
        "underutilized",
        "inactive",
        "retained",
        "insufficient_evidence",
        "insufficient_evidence",
    ]) {
        assert_eq!(record["classification"], expected);
        assert!(record["target"].is_null());
    }
    for invalid in [
        csv.replace("last_paid_activity", "last_login"),
        csv.replace(",120,", ",119,"),
        csv.replace(",105,", ",0105,"),
        csv.replace("false,5,", "false,6,"),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(!run(&["audit", "--app", "smartsheet"]).status.success());
    }
    for invalid in [
        settings.replace("tiers.member", "tiers.provisional"),
        settings.replace("\"review\"", "\"deactivate\""),
    ] {
        fs::write(&profile, invalid).unwrap();
        assert!(!run(&["app", "check", "smartsheet"]).status.success());
    }
}

#[test]
fn webex_reconciles_one_sites_suite_users_without_confusing_access_with_paid_usage() {
    let dir = Workspace::new("webex");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str| {
        run(&[
            "app",
            "add",
            "webex",
            "--plan",
            plan,
            "--account",
            "lab-site",
            "--recommended",
            "--coverage-days",
            "120",
        ])
    };
    assert!(!add("free").status.success());
    assert!(add("suite").status.success());
    let check = run(&["app", "check", "webex", "--json"]);
    assert!(check.status.success() && !text(&check.stdout).contains("lab-site"));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "webex")
        .unwrap();
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_paid_feature"])
    );
    assert_eq!(
        native["supplied"],
        serde_json::json!(["last_service_access"])
    );
    assert_eq!(info["capabilities"]["changes"], "unsupported");

    let roster = "account,user_id,email,license,assigned_on,protected,last_paid_feature\n\
        lab-site,usr1,lee@example.com,suite,2025-01-01,false,2026-05-02\n\
        lab-site,usr2,jo@example.com,suite,2025-01-01,false,2026-12-15\n\
        lab-site,usr3,kim@example.com,suite,2025-01-01,false,2026-05-03\n\
        lab-site,usr4,sam@example.com,suite,2025-01-01,false,\n\
        lab-site,usr5,kit@example.com,suite,2025-01-01,false,2026-04-01\n";
    let users = "User ID/Email (Required),User Status,Last Service Accessed Time,Days since Last Service Accessed,lab-site.webex.com - WebEx Suite,other - WebEx Suite\n\
        jo@example.com,Active,2026-02-10T13:00:00Z,313,TRUE,FALSE\n\
        kim@example.com,Pending,2026-05-03T14:40:00Z,231,TRUE,FALSE\n\
        extra@example.com,Active,,1,FALSE,TRUE\n\
        kit@example.com,Active,2026-12-17T10:00:00Z,3,TRUE,FALSE\n\
        sam@example.com,Active,,230,TRUE,TRUE\n\
        LEE@example.com,Active,2026-03-01T00:15:00+01:00,295,TRUE,TRUE\n";
    let import = |seats: &str, report: &str| {
        fs::write(dir.0.join("roster.csv"), seats).unwrap();
        fs::write(dir.0.join("users.csv"), report).unwrap();
        run(&[
            "app",
            "import",
            "webex",
            "--format",
            "webex",
            "--roster",
            "roster.csv",
            "--report",
            "users.csv",
            "--period",
            "120",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    let path = dir.0.join("joined.csv");
    for invalid in [
        users.replace("lab-site.webex.com", "another"),
        users.replace("other - WebEx Suite", "lab-site - WebEx Suite"),
        users.replace(
            "lab-site.webex.com - WebEx Suite",
            "lab-site - WebEx Suite (Suspended)",
        ),
        users.replace("1,FALSE,TRUE", "1,TRUE,TRUE"),
        users.replace("extra@", "lee@"),
        users.replace("295,TRUE", "295,"),
        users.replace("313,TRUE", "313,FALSE"),
        users.replace("2026-02-10", "2026-12-21"),
        users.replace("2026-02-10T13:00:00Z", "2026-02-10"),
    ] {
        let result = import(roster, &invalid);
        assert!(!result.status.success() && !text(&result.stderr).contains('@') && !path.exists());
    }
    for invalid in [
        roster.replace("usr2", "usr1"),
        roster.replace("lab-site", "other"),
        roster.replace("last_paid_feature", "last_sign_in"),
        roster.replace(",suite,", ",basic,"),
    ] {
        assert!(!import(&invalid, users).status.success() && !path.exists());
    }
    let saved = import(roster, users);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let csv = fs::read_to_string(&path).unwrap();
    assert!(!csv.contains("extra@") && !csv.contains("Pending") && !csv.contains("other -"));
    assert_eq!(
        csv.lines()
            .skip(1)
            .map(|line| line.rsplit(',').next().unwrap())
            .collect::<Vec<_>>(),
        ["2026-02-28", "2026-02-10", "", "", "2026-12-17"]
    );
    let audit = || {
        run(&[
            "audit",
            "--app",
            "webex",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let result = audit();
    let summary = text(&result.stdout);
    assert!(
        result.status.success()
            && summary.contains("proposals: 0 | reviews: 4 | keeps: 1")
            && summary.contains("Inactive: 1 |")
            && !summary.contains('@'),
        "{summary}"
    );
    fs::write(&path, csv.replace("usr3", "usr1")).unwrap();
    assert!(!audit().status.success());
    fs::write(&path, &csv).unwrap();
    let profile = dir.0.join("seatwise.d/webex.toml");
    let settings = fs::read_to_string(&profile).unwrap();
    fs::write(&profile, settings.replace("\"review\"", "\"unassign\"")).unwrap();
    assert!(!audit().status.success());
}

#[test]
fn intercom_import_requires_the_full_population_and_complete_redacted_login_search() {
    let dir = Workspace::new("intercom");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = run(&[
        "app",
        "add",
        "intercom",
        "--account",
        "sample123",
        "--plan",
        "advanced",
        "--recommended",
        "--coverage-days",
        "120",
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    let check = run(&["app", "check", "intercom", "--json"]);
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "intercom")
        .unwrap();
    assert_eq!(native["history"]["first_stale_period"], 91);
    assert_eq!(native["history"]["maximum_days"], 365);
    assert_eq!(info["capabilities"]["activity_api"], "unsupported");
    assert!(!text(&check.stdout).contains("sample123"));
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,lite_seats,lite_limit,team_members,product_scope,last_full_work\n\
        jo@example.com,seat,2025-01-01,false,sample123,101,active,member,full,2,1,20,3,advanced,2026-09-02\n\
        lee@example.com,seat,2025-01-01,false,sample123,102,active,member,full,2,1,20,3,advanced,2026-09-03\n";
    fs::write(dir.0.join("full.csv"), roster).unwrap();
    let report = r#"{
        "app_id":"sample123","as_of":"2026-12-20","intercom_version":"2.19",
        "teammates":{"type":"admin.list","admins":[
            {"type":"admin","id":"103","email":"lite@example.com","has_inbox_seat":false},
            {"type":"admin","id":"102","email":"lee@example.com","has_inbox_seat":true},
            {"type":"admin","id":"101","email":"JO@example.com","has_inbox_seat":true}]},
        "query":{"created_at_after":1787443199,"created_at_before":1797811200,
                 "event_types":["admin_login_success","admin_mobile_login_success"]},
        "pages":[
            {"type":"activity_log.list","pages":{"page":1,"per_page":2,"total_pages":2},"activity_logs":[
                {"type":"admin_activity_log_event","id":"e1","performed_by":{"type":"admin","id":"101","email":"jo@example.com"},"created_at":1797811199,"activity_type":"admin_mobile_login_success"},
                {"type":"admin_activity_log_event","id":"e2","performed_by":{"type":"admin","id":"103","email":"lite@example.com"},"created_at":1797638400,"activity_type":"admin_login_success"}]},
            {"type":"activity_log.list","pages":{"page":2,"per_page":2,"total_pages":2},"activity_logs":[
                {"type":"admin_activity_log_event","id":"e3","performed_by":{"type":"admin","id":"101","email":"jo@example.com"},"created_at":1787443200,"activity_type":"admin_login_success"}]}
        ]}"#;
    let import = |data: &str| {
        fs::write(dir.0.join("logs.json"), data).unwrap();
        run(&[
            "app",
            "import",
            "intercom",
            "--format",
            "intercom",
            "--roster",
            "full.csv",
            "--report",
            "logs.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--out",
            "checked.csv",
        ])
    };
    let saved = dir.0.join("checked.csv");
    let mut missing: serde_json::Value = serde_json::from_str(report).unwrap();
    missing["pages"].as_array_mut().unwrap().pop();
    let mut positional: serde_json::Value = serde_json::from_str(report).unwrap();
    positional["teammates"]["admins"][0] =
        serde_json::json!(["admin", "103", "lite@example.com", false]);
    for invalid in [
        missing.to_string(),
        positional.to_string(),
        report.replace("2.19", "2.18"),
        report.replace("sample123", "sample456"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("1787443199", "1787443200"),
        report.replace("1797811199", "1797811200"),
        report.replace("1787443200", "1787443199"),
        report.replace("admin_mobile_login_success", "admin_login_failure"),
        report.replace("\"page\":2", "\"page\":1"),
        report.replace("\"per_page\":2", "\"per_page\":3"),
        report.replace("e3", "e1"),
        report.replace("\"activity_type\":", "\"metadata\":{},\"activity_type\":"),
        report.replace("\"id\":\"103\"", "\"id\":\"101\""),
        report.replace("lite@example.com", "Jo@example.com"),
        report.replace("\"102\"", "\"109\""),
        report.replace("\"email\":\"jo@", "\"email\":\"lee@"),
        report.replace("\"has_inbox_seat\":false", "\"has_inbox_seat\":true"),
        report.replace(
            "\"has_inbox_seat\":true",
            "\"has_inbox_seat\":false,\"has_inbox_seat\":true",
        ),
    ] {
        let out = import(&invalid);
        assert_eq!(out.status.code(), Some(1), "{invalid}");
        assert!(!saved.exists() && out.stdout.is_empty() && !text(&out.stderr).contains('@'));
    }
    let out = import(report);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let joined = fs::read_to_string(&saved).unwrap();
    assert!(joined.lines().nth(1).unwrap().ends_with(",120,2026-12-20"));
    assert!(joined.lines().nth(2).unwrap().ends_with(",120,"));
    assert!(!joined.contains("lite@") && !joined.contains("admin_mobile"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "intercom",
            "checked.csv",
            "--as-of",
            "2026-12-20",
            "--show",
            "follow-ups",
        ])
    };
    let summary = text(&audit().stdout);
    assert!(summary.contains("proposals: 0 | reviews: 2 | keeps: 0"));
    assert!(
        summary.contains("Inactive: 0")
            && summary.contains("login alone")
            && !summary.contains('@')
    );
    for changed in [
        joined.replace(",120,2026-12-20", ",120,2026-08-22"),
        joined.replace(",120,", ",366,"),
        joined.replace(",full,2,1,20,3,", ",full,2,1,20,4,"),
    ] {
        fs::write(&saved, changed).unwrap();
        assert!(!audit().status.success());
    }
}

#[test]
fn github_cloud_checks_the_whole_report_before_saving_private_roster_evidence() {
    let dir = Workspace::new("cloud-licenses");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let mut add = vec![
        "app",
        "add",
        "github",
        "--plan",
        "cloud-personal",
        "--recommended",
        "--coverage-days",
        "120",
    ];
    assert!(!run(&add).status.success());
    add.extend(["--account", "sample-cloud"]);
    assert!(run(&add).status.success());
    let check = run(&["app", "check", "github", "--json"]);
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(info["capabilities"]["native_format"], "github-licenses");
    assert_eq!(info["capabilities"]["activity_import"], "unsupported");
    assert!(
        run(&[
            "app",
            "roster",
            "github",
            "--source",
            "github-licenses",
            "--out",
            "roster.csv"
        ])
        .status
        .success()
    );
    let roster = dir.0.join("roster.csv");
    let header = fs::read_to_string(&roster).unwrap();
    fs::write(&roster, format!("{header}lee@example.com,seat,2025-01-01,true,sample-cloud,101,active,owner,1,0,0,cloud-personal,example-lee,\n")).unwrap();
    let report = "GitHub com login,GitHub com verified domain emails,GitHub com member roles,GitHub com enterprise roles,GitHub com user,License type,Total user accounts,GitHub com orgs with pending invites,Enterprise server user,Enterprise server user ids,Visual studio subscription user,Ghe license active,GitHub com saml name\n\
        example-lee,lee@example.com,example-team:Member,Owner,true,Enterprise,1,,false,,false,false,private-name\n";
    let saved = dir.0.join("checked.csv");
    let import = |data: &str| {
        fs::write(dir.0.join("licenses.csv"), data).unwrap();
        run(&[
            "app",
            "import",
            "github",
            "--format",
            "github-licenses",
            "--roster",
            "roster.csv",
            "--report",
            "licenses.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--out",
            "checked.csv",
        ])
    };
    for invalid in [
        report.replace("Member,Owner", "Member,Member"),
        report.replace("lee@example.com", "\"lee@example.com,alias@example.com\""),
        report.replace("false,false,private-name", "false,true,private-name"),
        report.replace("GitHub com saml name", "GitHub com login"),
        format!(
            "{report}extra,other@example.com,other:Member,Member,true,Enterprise,1,,false,,false,false,other\n"
        ),
    ] {
        let out = import(&invalid);
        assert!(!out.status.success() && !saved.exists());
        assert!(!text(&out.stderr).contains('@') && !text(&out.stderr).contains("example-lee"));
    }
    assert!(import(report).status.success());
    let joined = fs::read_to_string(&saved).unwrap();
    assert!(joined.contains(",cloud-personal,,github,github,2026-12-20,120"));
    for private in [
        "github_login",
        "example-lee",
        "example-team",
        "private-name",
    ] {
        assert!(!joined.contains(private));
    }
    assert!(!import(report).status.success());
    assert_eq!(fs::read_to_string(&saved).unwrap(), joined);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            saved.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn google_workspace_reconciles_skus_without_counting_logins_as_paid_work() {
    use serde_json::json;

    let dir = Workspace::new("google-workspace");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "app",
            "add",
            "google-workspace",
            "--name",
            "office",
            "--account",
            "C123",
            "--plan",
            "business-standard",
            "--recommended",
            "--coverage-days",
            "120",
        ])
        .status
        .success()
    );
    let check = run(&["app", "check", "office", "--json"]);
    assert!(check.status.success() && !text(&check.stdout).contains("C123"));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(info["capabilities"]["native_sku"], "1010020028");
    assert!(
        info["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["format"] == "google-workspace"
                && s["google_licenses_limit"] == 1000
                && s["google_service_events"]
                    == json!(["last_gmail_reply", "last_drive_work", "last_meet_call"]))
    );

    let roster = "email,license,assigned_on,protected,account,user_id,licenses_assigned,last_active\n\
        lee@example.com,business-standard,2025-01-01,false,C123,101,5,2026-12-13\n\
        jo@example.com,business-standard,2025-01-01,false,C123,102,5,2026-06-01\n\
        kim@example.com,business-standard,2025-01-01,false,C123,103,5,2026-06-02\n\
        sam@example.com,business-standard,2025-01-01,true,C123,104,5,2026-06-03\n\
        pat@example.com,business-standard,2025-01-01,false,C123,105,5,2026-06-04\n";
    let license = |name| json!({"productId":"Google-Apps","skuId":"1010020028","userId":format!("{name}@example.com")});
    let user = |id, name, login| {
        json!({
            "id":id, "customerId":"C123", "primaryEmail":format!("{name}@example.com"),
            "isAdmin":false,"isDelegatedAdmin":id=="104","suspended":false,"archived":false,"lastLoginTime":login
        })
    };
    let old = "2026-08-01T00:00:00Z";
    let snapshot = json!({
        "customer_id":"C123", "as_of":"2026-12-20",
        "pages":[{"items":[license("jo"),license("kim")],"nextPageToken":"marker"},
                 {"pageToken":"marker","items":[license("sam"),license("lee"),license("pat")]}],
        "users":[user("105","pat","2026-12-11T01:02:03Z"), user("104","sam",old),
                 user("101","lee",old),user("103","kim","1970-01-01T00:00:00Z"),user("102","jo",old)]
    });
    let joined = dir.0.join("joined.csv");
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let preflight = |options: &[&str]| {
        let mut args = vec![
            "app",
            "fetch",
            "office",
            "--roster",
            "roster.csv",
            "--as-of",
            &day,
            "--google-licenses",
            "report.json",
            "--check-only",
        ];
        args.extend_from_slice(options);
        run(&args)
    };
    assert_eq!(preflight(&[]).status.code(), Some(2));
    assert_eq!(
        preflight(&["--require-report", "other.json", "--period", "120"])
            .status
            .code(),
        Some(2)
    );
    let mut pages = snapshot.clone();
    pages["as_of"] = json!(day);
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    fs::write(dir.0.join("report.json"), pages.to_string()).unwrap();
    let check = || preflight(&["--period", "120"]);
    assert_eq!(check().status.code(), Some(1));
    pages.as_object_mut().unwrap().remove("users");
    fs::write(dir.0.join("report.json"), pages.to_string()).unwrap();
    let checked = check();
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    let summary = text(&checked.stdout);
    assert!(summary.contains("GET requests: 5") && summary.contains("No credential read"));
    assert!(!summary.contains('@') && !summary.contains("C123") && !summary.contains("2026-"));
    assert!(!joined.exists());
    let reconcile = |options: &[&str]| {
        let mut args = vec![
            "app",
            "import",
            "office",
            "--format",
            "google-workspace",
            "--roster",
            "roster.csv",
            "--report",
            "report.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
        ];
        args.extend_from_slice(options);
        run(&args)
    };
    let import = |csv: &str, report: &serde_json::Value| {
        fs::write(dir.0.join("roster.csv"), csv).unwrap();
        fs::write(dir.0.join("report.json"), report.to_string()).unwrap();
        reconcile(&["--out", "joined.csv"])
    };
    for (path, value) in [
        ("/customer_id", json!("C456")),
        ("/as_of", json!("2026-12-19")),
        ("/pages/0/items/0/productId", json!("101047")),
        (
            "/pages/0/items/0",
            json!(["Google-Apps", "1010020028", "jo@example.com"]),
        ),
        ("/pages/1/items/0/skuId", json!("1010020025")),
        ("/pages/1/items/0/userId", json!("JO@example.com")),
        ("/pages/1/items/0/userId", json!("alias@example.com")),
        ("/pages/1/pageToken", json!("skipped")),
        ("/pages/0/nextPageToken", json!(null)),
        ("/pages/1/items", json!([])),
        ("/users/0/id", json!("999")),
        (
            "/users/0",
            json!([
                "105",
                "C123",
                "pat@example.com",
                old,
                false,
                false,
                false,
                false
            ]),
        ),
        ("/users/0/id", json!("104")),
        ("/users/0/primaryEmail", json!("lee@example.com")),
        ("/users/0/customerId", json!("C456")),
        ("/users/0/isAdmin", json!(true)),
        ("/users/0/archived", json!(true)),
        ("/users/0/suspended", json!(true)),
        ("/users/0/lastLoginTime", json!("2026-12-21T00:00:00Z")),
    ] {
        let mut bad = snapshot.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let out = import(roster, &bad);
        assert!(
            !out.status.success() && !joined.exists() && !text(&out.stderr).contains('@'),
            "{path}"
        );
    }
    let mut extra = snapshot.clone();
    extra["users"]
        .as_array_mut()
        .unwrap()
        .push(user("106", "unlicensed", old));
    let mut unfinished = snapshot.clone();
    unfinished["pages"][1]["nextPageToken"] = json!("more");
    let mut null_marker = snapshot.clone();
    null_marker["pages"][1]["nextPageToken"] = json!(null);
    let mut partial = snapshot.clone();
    partial["pages"][1]["items"].as_array_mut().unwrap().pop();
    let mut unknown = snapshot.clone();
    unknown["users"][0]
        .as_object_mut()
        .unwrap()
        .remove("archived");
    for bad in [extra, unfinished, null_marker, partial, unknown] {
        assert!(!import(roster, &bad).status.success() && !joined.exists());
    }
    for bad in [
        roster.replace("true", "false"),
        roster.replace('\n', ",notes\n"),
        roster.replace("last_active", "last_access"),
        roster.replace(",5,", ",4,"),
        roster.replace("business-standard", "enterprise-standard"),
        roster
            .replace("101,", "temp,")
            .replace("102,", "101,")
            .replace("temp,", "102,"),
    ] {
        assert!(!import(&bad, &snapshot).status.success() && !joined.exists());
    }
    let out = import(roster, &snapshot);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(!csv.contains("marker") && !csv.contains("1970-01-01"));
    let verify = || reconcile(&["--verify", "joined.csv"]);
    let checked = verify();
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    assert!(text(&checked.stdout).contains("Exact CSV match: 5 assignments"));
    assert!(text(&checked.stdout).contains(&sha256(csv.as_bytes())));
    assert!(!text(&checked.stdout).contains('@') && !text(&checked.stdout).contains("C123"));
    for conflict in [
        &["--check-only"][..],
        &["--audit"],
        &["--deliver"],
        &["--out", "other.csv"],
    ] {
        let result = reconcile(&[&["--verify", "joined.csv"][..], conflict].concat());
        assert_eq!(result.status.code(), Some(2));
    }
    assert!(!dir.0.join("other.csv").exists());
    let audit = || {
        run(&[
            "audit",
            "--app",
            "office",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let out = audit();
    let summary = text(&out.stdout);
    assert!(
        out.status.success()
            && summary.contains("proposals: 0 | reviews: 3 | keeps: 2")
            && summary.contains("Inactive: 1 |")
            && !summary.contains('@')
            && !summary.contains("C123"),
        "{summary}"
    );
    let follow = run(&[
        "audit",
        "--app",
        "office",
        "joined.csv",
        "--as-of",
        "2026-12-20",
        "--show",
        "follow-ups",
    ]);
    assert!(text(&follow.stdout).contains("recent Google login alone"));
    for changed in [
        csv.replacen("2026-08-01", "2026-08-02", 1),
        csv.replace('\n', "\r\n"),
    ] {
        fs::write(&joined, &changed).unwrap();
        assert_eq!(text(&audit().stdout), summary);
        let failed = verify();
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty());
        assert!(text(&failed.stderr).contains("differs from the rebuilt import"));
        assert!(!text(&failed.stderr).contains('@') && !text(&failed.stderr).contains("2026-"));
        assert_eq!(fs::read_to_string(&joined).unwrap(), changed);
    }
    fs::remove_file(&joined).unwrap();
    assert_eq!(verify().status.code(), Some(1));
    assert!(!joined.exists());
    let not_file = reconcile(&["--verify", "."]);
    assert_eq!(not_file.status.code(), Some(1));
    assert!(not_file.stdout.is_empty() && text(&not_file.stderr).contains("regular file"));
    let mut supplement = snapshot.clone();
    supplement["service_events"] = json!([{
        "id":{"applicationName":"drive","customerId":"C123","time":"2026-12-19T00:00:00Z","uniqueQualifier":"17"},
        "actor":{"profileId":"102","email":"jo@example.com","callerType":"USER"},
        "isAgenticAction":false,
        "events":[{"type":"access","name":"create","parameters":[{"name":"primary_event","boolValue":true}]}]
    }]);
    let mut wrong = supplement.clone();
    wrong["service_events"][0]["actor"]["profileId"] = json!("104");
    let failed = import(roster, &wrong);
    assert!(!failed.status.success() && !joined.exists() && !text(&failed.stderr).contains('@'));
    assert!(import(roster, &supplement).status.success());
    assert!(verify().status.success());
    let out = audit();
    let summary = text(&out.stdout);
    assert!(out.status.success() && summary.contains("proposals: 0 | reviews: 2 | keeps: 3"));
    assert!(
        summary.contains("Inactive: 0 |")
            && !summary.contains('@')
            && !summary.contains("2026-12-19")
    );
    for changed in [
        csv.lines().take(5).collect::<Vec<_>>().join("\n"),
        csv.replacen(",5,", ",4,", 1),
        csv.replace("business-standard", "business-plus"),
    ] {
        fs::write(&joined, changed).unwrap();
        assert!(!audit().status.success());
    }
}

#[test]
fn workspace_portfolios_recheck_both_editions_before_reporting_or_reviewing() {
    use serde_json::Value;
    let dir = Workspace::new("workspace-editions");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let file = |name: &str| dir.0.join(name);
    fs::create_dir(file("seatwise.d")).unwrap();
    let header =
        "email,license,assigned_on,protected,account,user_id,licenses_assigned,last_active";
    for (key, plan, id, rate) in [
        ("field", "enterprise-plus", "102", 2200),
        ("office", "business-standard", "101", 1200),
    ] {
        fs::write(
            file(&format!("seatwise.d/{key}.toml")),
            format!(
                "version=1\napplication='google-workspace'\nworkspace='{key}'\naccount='C123'\n\
             csv='{key}.csv'\nas_of='{day}'\n[policy]\nplan='{plan}'\n\
             signals=['last_login','last_active']\nlicenses.{plan}.inactive='review'\n\
             coverage_days=120\n[contract]\ncurrency='USD'\nmodel='per_assignment'\n\
             tiers.{plan}.monthly_cents={rate}\n"
            ),
        )
        .unwrap();
        fs::write(file(&format!("{key}.csv")), format!(
            "{header},seatwise_app,seatwise_workspace,seatwise_as_of,seatwise_period,last_login\n\
             {key}@example.com,{plan},2025-01-01,true,C123,{id},1,,google-workspace,{key},{day},120,\n"
        )).unwrap();
    }
    fs::write(
        file("seatwise.d/extra.toml"),
        format!(
            "version=1\napplication='custom'\nworkspace='extra'\ncsv='extra.csv'\nas_of='{day}'\n\
         policy.licenses.pro.inactive='unassign'\n"
        ),
    )
    .unwrap();
    fs::write(
        file("extra.csv"),
        "email,license,assigned_on,protected,last_active\n\
        jo@example.com,pro,2020-01-01,false,2021-01-01\n",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "proposals",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let review =
        |args: &[&str]| run(&[&["review", "--all", "--from", "audit.json"][..], args].concat());
    let prepare = review(&["--decision-template", "--export", "pending.json"]);
    assert!(prepare.status.success(), "{}", text(&prepare.stderr));
    let preview = || review(&["--decisions", "pending.json", "--preview", "--json"]);
    let output = preview();
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let totals = &result["totals"];
    assert_eq!(totals["audited"], 3);
    assert_eq!(totals["changes"], 0);
    assert_eq!(totals["currencies"]["USD"]["current_monthly_cents"], 3400);
    assert!(!text(&output.stdout).contains('@') && !text(&output.stdout).contains("C123"));

    let offer = "[contract]\nmodel='per_assignment'\ncurrency='USD'\ntiers.business-standard.monthly_cents=1500";
    let compare = || {
        run(&[
            "contracts",
            "compare",
            "office",
            "--terms",
            "offer.toml",
            "--json",
        ])
    };
    fs::write(
        file("offer.toml"),
        format!("{offer}\ntiers.extra.monthly_cents=1200"),
    )
    .unwrap();
    assert!(!compare().status.success());
    fs::write(file("offer.toml"), offer).unwrap();
    let result: Value = serde_json::from_slice(&compare().stdout).unwrap();
    assert_eq!(result["proposed"]["audited"], 1);
    assert_eq!(
        result["proposed"]["currencies"]["USD"]["current_monthly_cents"],
        1500
    );
    assert_eq!(result["difference"]["monthly_cents"], 300);
    let field = fs::read_to_string(file("field.csv")).unwrap();
    for invalid in [
        field.replace("102", "101"),
        field.replace("field@", "OFFICE@"),
        format!(
            "{header},last_login\nfield@example.com,enterprise-plus,2025-01-01,true,C123,102,1,,\n"
        ),
    ] {
        fs::write(file("field.csv"), invalid).unwrap();
        let refused = compare();
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty() && !text(&refused.stderr).contains('@'));
        let failed = run(&[
            "report",
            "--all",
            "--only",
            "office,field",
            "--export",
            "invalid.json",
        ]);
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty() && !file("invalid.json").exists());
        let error = text(&failed.stderr);
        assert!(
            error.contains("Workspace editions") && !error.contains('@') && !error.contains("C123"),
            "{error}"
        );
        let blocked = preview();
        assert!(!blocked.status.success() && blocked.stdout.is_empty());
    }
    assert!(run(&["audit", "--all", "--only", "field"]).status.success());

    let settings = file("seatwise.d/field.toml");
    let inbox = file("incoming");
    fs::create_dir(&inbox).unwrap();
    fs::write(
        &settings,
        fs::read_to_string(&settings).unwrap().replace(
            &format!("csv='field.csv'\nas_of='{day}'"),
            "inbox='incoming'",
        ),
    )
    .unwrap();
    let deliver = || {
        run(&[
            "app",
            "deliver",
            "field",
            "--csv",
            "field.csv",
            "--as-of",
            &day.to_string(),
        ])
    };
    for invalid in [
        fs::read_to_string(file("field.csv")).unwrap(),
        field.replace(",102,", ",101,"),
        field.replace("field@", "OFFICE@"),
    ] {
        fs::write(file("field.csv"), invalid).unwrap();
        let preview = run(&[
            "app",
            "deliver",
            "field",
            "--csv",
            "field.csv",
            "--as-of",
            &day.to_string(),
            "--check-only",
            "--json",
        ]);
        assert_eq!(preview.status.code(), Some(1));
        assert!(preview.stdout.is_empty());
        let blocked = deliver();
        assert_eq!(blocked.status.code(), Some(1));
        assert_eq!(preview.stderr, blocked.stderr);
        let error = text(&blocked.stderr);
        assert!(
            error.contains("native format") && !error.contains('@') && !error.contains("C123"),
            "{error}"
        );
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    }
    fs::write(file("field.csv"), &field).unwrap();
    let accepted = deliver();
    assert!(accepted.status.success(), "{}", text(&accepted.stderr));
    assert_eq!(
        fs::read_to_string(inbox.join(format!("people-{day}.csv"))).unwrap(),
        field
    );
    assert!(run(&["audit", "--all"]).status.success());
}

#[test]
fn gemini_only_joins_individual_events_to_confirmed_expanded_assignments() {
    let dir = Workspace::new("gemini");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str| {
        run(&[
            "app",
            "add",
            "gemini",
            "--plan",
            plan,
            "--account",
            "C123",
            "--recommended",
            "--coverage-days",
            "120",
        ])
    };
    assert!(!add("business-starter").status.success());
    assert!(add("business-standard").status.success());
    let check = run(&["app", "check", "gemini", "--json"]);
    assert!(check.status.success() && !text(&check.stdout).contains("C123"));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "gemini")
        .unwrap();
    assert_eq!(native["license"], "expanded");
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_other_ai_use"])
    );
    assert_eq!(native["history"]["first_stale_period"], 91);
    assert_eq!(native["history"]["maximum_days"], 180);

    let roster = "account,user_id,email,license,assigned_on,protected,last_other_ai_use\n\
        C123,123456789012345678901,lee@example.com,expanded,2025-01-01,false,2026-09-03\n\
        C123,222,jo@example.com,expanded,2025-01-01,false,2026-09-01\n\
        C123,333,kim@example.com,expanded,2025-01-01,false,2026-09-02\n";
    let event = |id, email, time, qualifier| {
        serde_json::json!({
            "kind":"audit#activity", "ipAddress":"192.0.2.1",
            "id":{"customerId":"C123", "applicationName":"gemini_in_workspace_apps",
                  "time":time, "uniqueQualifier":qualifier},
            "actor":{"profileId":id, "email":email, "callerType":"USER"},
            "events":[{"type":"ai_usage_event","name":"feature_utilization"}]
        })
    };
    let first = serde_json::json!({"kind":"reports#activities","nextPageToken":"opaque","items":[
        event("123456789012345678901","LEE@example.com","2026-12-18T23:00:00-05:00","-1"),
        event("999","unbilled@example.com","1788220800","2")
    ]});
    let last = serde_json::json!({"kind":"reports#activities","items":[
        event("222","jo@example.com","1788220800","3"),
        event("123456789012345678901","lee@example.com","1788220800","4")
    ]});
    let pages = format!("{first}\n{last}");
    let joined = dir.0.join("joined.csv");
    let import = |csv: &str, data: &str, end: &str, days: &str| {
        fs::write(dir.0.join("roster.csv"), csv).unwrap();
        fs::write(dir.0.join("events.json"), data).unwrap();
        run(&[
            "app",
            "import",
            "gemini",
            "--format",
            "gemini",
            "--roster",
            "roster.csv",
            "--report",
            "events.json",
            "--as-of",
            end,
            "--period",
            days,
            "--out",
            "joined.csv",
        ])
    };
    let end = "2026-12-20";
    for (path, value) in [
        ("/id/customerId", serde_json::json!("C456")),
        ("/id/applicationName", serde_json::json!("login")),
        ("/id/time", serde_json::json!("2026-08-22T23:59:59Z")),
        ("/id/time", serde_json::json!("2026-12-21T00:00:00Z")),
        ("/id/time", serde_json::json!("bad")),
        (
            "/actor/profileId",
            serde_json::json!("105250506097979753968"),
        ),
        ("/actor/profileId", serde_json::json!("999")),
        ("/actor/email", serde_json::json!("unbilled@example.com")),
        ("/actor/callerType", serde_json::json!("KEY")),
        ("/events/0/name", serde_json::json!("different")),
        ("/events/0/type", serde_json::json!("different")),
    ] {
        let mut bad = first.clone();
        *bad["items"][0].pointer_mut(path).unwrap() = value;
        let out = import(roster, &format!("{bad}\n{last}"), end, "120");
        assert!(
            !out.status.success() && !joined.exists() && !text(&out.stderr).contains('@'),
            "{path}"
        );
    }
    let mut agent = first.clone();
    agent["items"][0]["isAgenticAction"] = true.into();
    let mut impersonated = first.clone();
    impersonated["items"][0]["actor"]["applicationInfo"] =
        serde_json::json!({"impersonation":true});
    let mut failed = first.clone();
    failed["items"][0]["events"][0]["status"] = serde_json::json!({"eventStatus":"FAILED"});
    for bad in [
        first.to_string(),
        format!("{pages}\n{last}"),
        format!("{first}\n{pages}"),
        pages.replace("\"-1\"", "\"oops\""),
        pages.replace("\"4\"", "\"3\""),
        format!("{agent}\n{last}"),
        format!("{impersonated}\n{last}"),
        format!("{failed}\n{last}"),
    ] {
        assert!(!import(roster, &bad, end, "120").status.success() && !joined.exists());
    }
    for bad in [
        roster.replace("expanded", "workspace"),
        roster.replace("C123", "C456"),
        roster.replace("333", "105250506097979753968"),
        roster.replace("last_other_ai_use", "login"),
    ] {
        assert!(!import(&bad, &pages, end, "120").status.success() && !joined.exists());
    }
    for days in ["89", "181"] {
        assert!(!import(roster, &pages, end, days).status.success() && !joined.exists());
    }
    let out = import(roster, &pages, end, "120");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(csv.lines().nth(1).unwrap().ends_with(",120,2026-12-19"));
    assert!(csv.lines().nth(2).unwrap().ends_with(",120,2026-09-01"));
    assert!(csv.lines().nth(3).unwrap().ends_with(",120,"));
    assert!(!csv.contains("unbilled") && !csv.contains("192.0.2.1") && !csv.contains("opaque"));
    let audit = || run(&["audit", "--app", "gemini", "joined.csv", "--as-of", end]);
    let result = audit();
    let summary = text(&result.stdout);
    assert!(
        result.status.success()
            && summary.contains("proposals: 0 | reviews: 2 | keeps: 1")
            && summary.contains("Inactive: 1")
            && !summary.contains('@'),
        "{summary}"
    );
    for bad in [
        csv.replace("333", "105250506097979753968"),
        csv.replace(",120,2026-09-01", ",120,2026-08-22"),
        csv.replace("expanded", "workspace"),
    ] {
        fs::write(&joined, bad).unwrap();
        assert!(!audit().status.success());
    }
    fs::write(&joined, &csv).unwrap();
    let profile = dir.0.join("seatwise.d/gemini.toml");
    let config = fs::read_to_string(&profile).unwrap();
    let priced = format!(
        "{config}\n[contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.expanded.monthly_cents=1000\n"
    );
    fs::write(&profile, &priced).unwrap();
    let result = audit();
    assert!(result.status.success() && text(&result.stdout).contains("current monthly 30.00"));
    fs::write(
        &profile,
        format!("{priced}tiers.workspace.monthly_cents=500\n"),
    )
    .unwrap();
    assert!(!audit().status.success());
}

#[test]
fn docker_desktop_checks_product_assignments_and_analytics_not_organization_seats() {
    let dir = Workspace::new("docker");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str| {
        run(&[
            "app",
            "add",
            "docker",
            "--plan",
            plan,
            "--account",
            "studio",
            "--recommended",
            "--coverage-days",
            "90",
        ])
    };
    assert!(!add("unknown").status.success());
    assert!(add("business").status.success());
    let profile = dir.0.join("seatwise.d/docker.toml");
    let config = fs::read_to_string(&profile).unwrap();
    let check = || run(&["app", "check", "docker", "--json"]);
    for bad in [
        config.replace("last_browser_login", "last_active"),
        config.replace("review", "unassign"),
        format!(
            "{config}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.desktop={{purchased=6,monthly_cents=1000}}\n"
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!check().status.success());
    }
    let roster = "email,license,assigned_on,protected,account,user_id,licenses_assigned,desktop_coverage,docker_id,last_other_use\n\
        lee@example.com,desktop,2025-01-01,false,studio,u1,5,true,lab-lee,2026-01-01\n\
        jo@example.com,desktop,2025-01-01,false,studio,u2,5,true,lab-jo,2026-01-01\n\
        pat@example.com,desktop,2025-01-01,false,studio,u3,5,true,lab-pat,2026-12-19\n\
        kim@example.com,desktop,2025-01-01,true,studio,u4,5,true,lab-kim,\n\
        ren@example.com,desktop,2025-01-01,false,studio,u5,5,false,lab-ren,2026-01-01\n";
    let report = "Username,Email,Type,Role,Last Logged-in Date,Last Seen Date,Opted Out Analytics,Teams\n\
        lab-jo,jo@example.com,Member,Member,2026-02-01,2026-03-01,true,private\n\
        lab-lee,LEE@example.com,Member,Member,2026-02-01,2026-03-01,false,private\n\
        lab-kim,kim@example.com,Member,Owner,,,false,private\n\
        lab-pat,pat@example.com,Member,Member,2026-01-01,2026-02-01,false,private\n\
        lab-ren,ren@example.com,Member,Member,2026-01-01,2026-02-01,false,private\n";
    let joined = dir.0.join("joined.csv");
    let import = |assignments: &str, data: &str, period: &str| {
        fs::write(dir.0.join("roster.csv"), assignments).unwrap();
        fs::write(dir.0.join("insights.csv"), data).unwrap();
        run(&[
            "app",
            "import",
            "docker",
            "--format",
            "docker",
            "--roster",
            "roster.csv",
            "--report",
            "insights.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            period,
            "--out",
            "joined.csv",
        ])
    };
    fs::write(&profile, config.replace("business", "team")).unwrap();
    assert!(check().status.success());
    assert!(!import(roster, report, "90").status.success());
    fs::write(&profile, &config).unwrap();
    for period in ["89", "93"] {
        assert!(!import(roster, report, period).status.success());
    }
    for bad in [
        report.replace("lab-pat", "lab-lee"),
        report.replace("Member,Member", "Invitee,Member"),
        report.replace("Member,Member", "Member,Owner"),
        report.replace("Opted Out Analytics", "Desktop"),
        report.replace("jo@", "lee@"),
        report.lines().take(5).collect::<Vec<_>>().join("\n"),
    ] {
        let result = import(roster, &bad, "90");
        assert!(
            !result.status.success() && !joined.exists() && !text(&result.stderr).contains('@')
        );
    }
    for bad in [
        roster.replace(",5,", ",6,"),
        roster.replace("u1,", "u2,"),
        roster.replace("studio,", "other,"),
        roster.replace(",5,false,", ",5,unknown,"),
        roster.replace(",desktop,", ",invite,"),
    ] {
        assert!(!import(&bad, report, "90").status.success() && !joined.exists());
    }
    let result = import(roster, report, "90");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let content = fs::read_to_string(&joined).unwrap();
    assert!(!content.contains("private") && !content.contains("lab-"));
    assert!(
        content
            .lines()
            .nth(1)
            .unwrap()
            .ends_with(",90,2026-03-01,2026-02-01")
    );
    assert!(content.lines().nth(2).unwrap().ends_with(",90,,2026-02-01"));
    let audit = run(&[
        "audit",
        "--app",
        "docker",
        "joined.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "summary.json",
    ]);
    assert!(audit.status.success() && !text(&audit.stdout).contains('@'));
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("summary.json")).unwrap()).unwrap();
    let summary = &data["summary"];
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["reviews"], 3);
    assert_eq!(summary["keeps"], 2);
    assert_eq!(summary["opportunities"]["inactive"], 1);
    assert!(summary["billing"].is_null());
}

#[test]
fn linear_counts_paid_guests_and_disallows_free_conversions_and_suspension() {
    let dir = Workspace::new("linear");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let setup = run(&[
        "app",
        "add",
        "linear",
        "--plan",
        "business",
        "--account",
        "studio",
        "--recommended",
        "--coverage-days",
        "120",
    ]);
    assert!(setup.status.success(), "{}", text(&setup.stderr));
    let profile = dir.0.join("seatwise.d/linear.toml");
    let config = format!(
        "{}\n[contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.seat={{monthly_cents=1200}}\n",
        fs::read_to_string(&profile).unwrap()
    );
    for invalid in [
        config.replace("review", "suspend"),
        config.replace("last_contribution", "last_login"),
        config.replace("\"protected\"", "\"guest_seats\""),
        config.replace("monthly_cents=1200", "monthly_cents=1200,included=1"),
        config.replace("tiers.seat", "tiers.guest"),
        config.replace("\"business\"", "\"free\""),
    ] {
        fs::write(&profile, &invalid).unwrap();
        assert!(
            !run(&["app", "check", "linear"]).status.success(),
            "{invalid}"
        );
    }
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,guest_seats,last_contribution,last_workspace_use\n\
        lee@example.com,seat,2025-01-01,true,studio,u1,active,admin,3,1,,\n\
        jo@example.com,seat,2025-01-01,true,studio,u2,active,team-owner,3,1,,\n\
        kim@example.com,seat,2025-01-01,false,studio,u3,active,guest,3,1,2026-09-01,2026-09-01\n";
    let audit = |csv: &str| {
        fs::write(dir.0.join("members.csv"), csv).unwrap();
        run(&[
            "audit",
            "--app",
            "linear",
            "members.csv",
            "--as-of",
            "2026-12-20",
            "--export",
            "result.json",
        ])
    };
    fs::write(&profile, config.replace("\"business\"", "\"basic\"")).unwrap();
    assert!(
        !audit(&roster.replace("team-owner", "member"))
            .status
            .success()
    );
    fs::write(&profile, &config).unwrap();
    for invalid in [
        roster.replace(",guest,", ",member,"),
        roster.replace(",3,1,", ",3,0,"),
        roster.replace(",true,studio,u2", ",false,studio,u2"),
        roster.replace(",admin,", ",owner,"),
        roster.replace(",seat,", ",free,"),
        roster.replace(",active,", ",left,"),
    ] {
        let result = audit(&invalid);
        assert!(!result.status.success() && !text(&result.stderr).contains('@'));
    }
    let result = audit(roster);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("result.json")).unwrap()).unwrap();
    let summary = &report["summary"];
    assert_eq!(summary["opportunities"]["inactive"], 1);
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["billing"]["current_monthly_cents"], 3600);
    assert_eq!(summary["billing"]["renewal_annual_savings_cents"], 0);
}

#[test]
fn calendly_separates_invitee_activity_and_pending_demand_from_host_use_and_spare_seats() {
    let dir = Workspace::new("calendly");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let setup = run(&[
        "app",
        "add",
        "calendly",
        "--plan",
        "teams",
        "--account",
        "studio",
        "--recommended",
        "--coverage-days",
        "120",
    ]);
    assert!(setup.status.success(), "{}", text(&setup.stderr));
    let profile = dir.0.join("seatwise.d/calendly.toml");
    let config = format!(
        "{}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{monthly_cents=1500,purchased=5}}\n",
        fs::read_to_string(&profile).unwrap()
    );
    for invalid in [
        config.replace("review", "deactivate"),
        config
            .replace("prepaid", "per_assignment")
            .replace(",purchased=5", ""),
        config.replace(
            "purchased=5",
            "purchased=5,access_loss_releases_license=true",
        ),
    ] {
        fs::write(&profile, &invalid).unwrap();
        assert!(
            !run(&["app", "check", "calendly"]).status.success(),
            "{invalid}"
        );
    }
    fs::write(&profile, &config).unwrap();
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,pending_invites,last_invitee_booking,last_scheduling_work\n\
        lee@example.com,seat,2025-01-01,true,studio,u1,active,owner,4,0,,\n\
        jo@example.com,seat,2025-01-01,true,studio,u2,active,manager,4,0,,\n\
        pat@example.com,seat,2025-01-01,false,studio,u3,active,user,4,0,2026-12-19,2026-09-01\n\
        kim@example.com,seat,2025-01-01,false,studio,u4,active,user,4,0,2026-09-01,2026-12-19\n";
    let audit = |csv: &str, out| {
        fs::write(dir.0.join("active.csv"), csv).unwrap();
        run(&[
            "audit",
            "--app",
            "calendly",
            "active.csv",
            "--as-of",
            "2026-12-20",
            "--export",
            out,
        ])
    };
    for invalid in [
        roster.replace("manager", "owner"),
        roster.replace(",true,studio,u2", ",false,studio,u2"),
        roster.replace("owner,4,0", "owner,4,1"),
        roster.replace(",active,", ",pending,"),
        roster.replace(",4,0,", ",4,,"),
        roster.replace("last_scheduling_work", "event_name"),
    ] {
        assert!(
            !audit(&invalid, "invalid.json").status.success(),
            "{invalid}"
        );
    }
    for (csv, out, pending) in [
        (roster.to_owned(), "clear.json", false),
        (roster.replace(",4,0,", ",4,1,"), "pending.json", true),
    ] {
        let result = audit(&csv, out);
        assert!(result.status.success(), "{}", text(&result.stderr));
        assert!(!text(&result.stdout).contains('@'));
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.0.join(out)).unwrap()).unwrap();
        let summary = &report["summary"];
        assert_eq!(summary["reviews"], 1);
        assert_eq!(summary["keeps"], 3);
        assert_eq!(summary["opportunities"]["inactive"], 0);
        assert_eq!(summary["changes"], 0);
        if pending {
            assert!(summary["billing"].is_null());
            assert!(summary["limitation"].as_str().unwrap().contains("pending"));
        } else {
            assert_eq!(summary["billing"]["inventory"]["seat"]["projected"], 4);
            assert_eq!(
                summary["billing"]["renewal_split"]["without_changes_cents"],
                18000
            );
            assert_eq!(summary["billing"]["renewal_split"]["from_changes_cents"], 0);
        }
    }
}

#[test]
fn freshdesk_counts_only_active_full_time_support_agents_and_never_releases_a_seat() {
    let dir = Workspace::new("freshdesk");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = [
        "app",
        "add",
        "freshdesk",
        "--plan",
        "pro",
        "--recommended",
        "--coverage-days",
        "120",
    ];
    assert!(!run(&add).status.success());
    assert!(
        run(&[&add[..], &["--account", "help"]].concat())
            .status
            .success()
    );
    let profile = dir.0.join("seatwise.d/freshdesk.toml");
    let config = format!(
        "{}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.full-time={{purchased=5,monthly_cents=2000}}\n",
        fs::read_to_string(&profile).unwrap()
    );
    for bad in [
        config.replace("\"pro\"", "\"omni\""),
        config.replace("last_reply_or_note", "last_login"),
        config.replace("protected = \"protected\"", "protected = \"agent_role\""),
        config.replace("review", "deactivate"),
        config.replace("tiers.full-time", "tiers.occasional"),
        config
            .replace("prepaid", "per_assignment")
            .replace("purchased=5,", ""),
        config.replace(
            "purchased=5",
            "purchased=5,access_loss_releases_license=true",
        ),
    ] {
        fs::write(&profile, &bad).unwrap();
        assert!(
            !run(&["app", "check", "freshdesk"]).status.success(),
            "{bad}"
        );
    }
    fs::write(&profile, config).unwrap();
    let roster = "email,license,assigned_on,protected,account,user_id,agent_status,agent_role,full_time_used,last_reply_or_note,last_other_work\n\
        lee@example.com,full-time,2025-01-01,false,help,u1,active,agent,4,2026-02-11,2026-01-12\n\
        jo@example.com,full-time,2025-01-01,false,help,u2,active,agent,4,2026-12-19,2026-03-01\n\
        pat@example.com,full-time,2025-01-01,true,help,u3,active,privileged,4,,\n\
        kim@example.com,full-time,2025-01-01,false,help,u4,active,agent,4,,2026-03-01\n";
    let audit = |csv: &str| {
        fs::write(dir.0.join("agents.csv"), csv).unwrap();
        run(&[
            "audit",
            "--app",
            "freshdesk",
            "agents.csv",
            "--as-of",
            "2026-12-20",
            "--export",
            "result.json",
        ])
    };
    let path = dir.0.join("result.json");
    for bad in [
        roster.replace(",help,", ",other,"),
        roster.replace("u2,", "u1,"),
        roster.replace("u2,", ","),
        roster.replace("jo@", "lee@"),
        roster.replace("full-time", "occasional"),
        roster.replace(",active,", ",deactivated,"),
        roster.replace(",privileged,4", ",privileged,5"),
        roster.replace(",4,", ",5,"),
        roster.replace(",true,", ",false,"),
        roster.replace(",agent,", ",integration,"),
        roster.replace("last_other_work", "ticket_body"),
    ] {
        let rejected = audit(&bad);
        assert!(!rejected.status.success() && !path.exists(), "{bad}");
        assert!(!text(&rejected.stderr).contains('@'));
    }
    let result = audit(roster);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let output = text(&result.stdout);
    assert!(!output.contains('@') && !output.contains("2026-12-19"));
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let summary = &report["summary"];
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["keeps"], 2);
    assert_eq!(summary["reviews"], 2);
    assert_eq!(summary["opportunities"]["inactive"], 1);
    let bill = &summary["billing"];
    assert_eq!(bill["inventory"]["full-time"]["projected"], 4);
    assert_eq!(bill["next_month_savings_cents"], 0);
    assert_eq!(bill["renewal_split"]["without_changes_cents"], 24000);
    assert_eq!(bill["renewal_split"]["from_changes_cents"], 0);
}

#[test]
fn airtable_editor_import_checks_complete_account_and_each_batch() {
    use serde_json::{Value, json};
    let dir = Workspace::new("airtable");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let added = run(&[
        "app",
        "add",
        "airtable",
        "--plan",
        "enterprise-scale",
        "--account",
        "entExample",
        "--recommended",
        "--coverage-days",
        "180",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,active_viewers,portal_editors,active_users,pending_invites,product_scope,last_paid_work\n\
        jo@example.com,seat,2025-01-01,true,entExample,usrJo,active,admin,editor,2,1,0,3,0,organization,\n\
        lee@example.com,seat,2025-01-01,false,entExample,usrLee,active,member,editor,2,1,0,3,0,organization,2026-08-30\n";
    fs::write(dir.0.join("editors.csv"), roster).unwrap();
    let data = json!({
        "as_of":"2026-12-20",
        "enterprise":{"id":"entExample","rootEnterpriseAccountId":"entExample",
            "descendantEnterpriseAccountIds":[],"userIds":["usrLee","usrKim","usrJo"]},
        "batches":[
            {"enterpriseAccountId":"entExample","users":[
                {"id":"usrKim","state":"provisioned","licenseType":"viewerRestricted","isServiceAccount":false},
                {"id":"usrLee","state":"provisioned","licenseType":"editor","isServiceAccount":false,"isAdmin":false,
                 "email":"LEE@example.com","lastActivityTime":"2026-08-31T23:59:59-01:00"}
            ]},
            {"enterpriseAccountId":"entExample","users":[
                {"id":"usrJo","state":"provisioned","licenseType":"editor","isServiceAccount":false,"isAdmin":true,
                 "email":"jo@example.com","lastActivityTime":null}
            ]}
        ]
    });
    let import = |value: &Value| {
        fs::write(dir.0.join("snapshot.json"), value.to_string()).unwrap();
        run(&[
            "app",
            "import",
            "airtable",
            "--format",
            "airtable",
            "--roster",
            "editors.csv",
            "--report",
            "snapshot.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "180",
            "--out",
            "joined.csv",
        ])
    };
    let path = dir.0.join("joined.csv");
    for (pointer, replacement) in [
        ("/as_of", json!("2026-12-19")),
        ("/enterprise/id", json!("entWrong")),
        ("/enterprise/rootEnterpriseAccountId", json!("entParent")),
        (
            "/enterprise/descendantEnterpriseAccountIds",
            json!(["entChild"]),
        ),
        ("/enterprise/userIds/0", json!("usrJo")),
        ("/enterprise/userIds/0", json!("usrOther")),
        ("/batches/1/enterpriseAccountId", json!("entWrong")),
        ("/batches/1/users", json!([])),
        ("/batches/1/users/0/id", json!("usrLee")),
        ("/batches/0/users/0/licenseType", json!("portalEditor")),
        ("/batches/0/users/1/licenseType", json!("builder")),
        ("/batches/0/users/1/state", json!("deactivated")),
        ("/batches/0/users/1/isServiceAccount", json!(true)),
        ("/batches/0/users/1/isAdmin", json!(true)),
        ("/batches/0/users/1/email", json!("other@example.com")),
        (
            "/batches/0/users/1/lastActivityTime",
            json!("2026-12-21T00:00:00Z"),
        ),
    ] {
        let mut bad = data.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        let result = import(&bad);
        assert!(!result.status.success() && !path.exists(), "{pointer}");
        let message = text(&result.stderr);
        assert!(
            !message.contains('@')
                && !message.contains("usrLee")
                && !message.contains("entExample")
        );
    }
    let mut bad = data.clone();
    bad["batches"][0]["users"][1]["isAgentUser"] = json!(true);
    assert!(!import(&bad).status.success());
    let mut unredacted = data.clone();
    unredacted["batches"][0]["users"][0]["email"] = json!("kim@example.com");
    assert!(!import(&unredacted).status.success());
    let mut missing = data.clone();
    missing["batches"][1]["users"][0]
        .as_object_mut()
        .unwrap()
        .remove("lastActivityTime");
    assert!(!import(&missing).status.success());
    let mut partial = data.clone();
    partial["batches"].as_array_mut().unwrap().pop();
    assert!(!import(&partial).status.success());
    let result = import(&data);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let joined = fs::read_to_string(&path).unwrap();
    assert!(joined.contains("2026-09-01") && !joined.contains("usrKim"));
    let audit = run(&[
        "audit",
        "--app",
        "airtable",
        "joined.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let summary = text(&audit.stdout);
    assert!(
        summary.contains("proposals: 0 | reviews: 1 | keeps: 1") && summary.contains("Inactive: 1")
    );
    assert!(!summary.contains('@') && !summary.contains("usrLee"));
    let profile = dir.0.join("seatwise.d/airtable.toml");
    let original = fs::read_to_string(&profile).unwrap();
    fs::write(&profile, format!("{original}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{purchased=3, monthly_cents=1000}}\n")).unwrap();
    assert!(!run(&["app", "check", "airtable"]).status.success());
}

#[test]
fn cursor_import_checks_every_page_user_and_completed_day_before_reporting_activity() {
    use serde_json::{Value, json};
    let dir = Workspace::new("cursor");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let added = run(&[
        "app",
        "add",
        "cursor",
        "--plan",
        "enterprise",
        "--account",
        "7011",
        "--recommended",
        "--days",
        "30",
        "--coverage-days",
        "31",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let check = run(&["app", "check", "cursor", "--json"]);
    let info: Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "cursor")
        .unwrap();
    assert_eq!(native["history"]["first_stale_period"], 31);
    assert_eq!(native["roster_activity"], json!(["last_paid_work"]));
    assert_eq!(native["supplied"], json!(["last_daily_activity"]));
    assert!(!text(&check.stdout).contains("7011"));
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,nonpaid_members,nonpaid_admins,team_members,pending_invites,product_scope,last_paid_work\n\
        lee@example.com,seat,2025-01-01,false,7011,101,active,member,contract-paid,2,1,1,3,0,single-human-team,2026-08-01\n\
        jo@example.com,seat,2025-01-01,false,7011,102,active,member,contract-paid,2,1,1,3,0,single-human-team,2026-08-01\n";
    fs::write(dir.0.join("team.csv"), roster).unwrap();
    let stamp = |n: i64| 1_795_132_800_000_i64 + n * 86_400_000;
    let window = |from: i64, until: i64| {
        let mut paid = Vec::new();
        let mut excluded = Vec::new();
        for n in (from..until).rev() {
            let day = jiff::civil::date(2026, 11, 20)
                .checked_add(jiff::Span::new().days(n))
                .unwrap()
                .to_string();
            paid.push(json!({"userId":101,"email":"LEE@example.com","day":day,"date":stamp(n),"isActive":n==0}));
            paid.push(json!({"userId":102,"email":"jo@example.com","day":day,"date":stamp(n),"isActive":false}));
            excluded.push(json!({"userId":903,"day":day,"date":stamp(n)}));
        }
        let page = |n, data: Vec<Value>| {
            json!({
                "period":{"startDate":stamp(from), "endDate":stamp(until)},
                "pagination":{"page":n,"pageSize":2,"totalUsers":3,"totalPages":2,
                    "hasNextPage":n==1,"hasPreviousPage":n==2},
                "data":data
            })
        };
        json!({"pages":[page(1,paid),page(2,excluded)]})
    };
    let report = json!({"team_id":"7011","day_basis":"UTC","nonpaid_user_ids":[903],
        "windows":[window(0,30),window(30,31)]});
    let import = |value: &Value| {
        fs::write(dir.0.join("usage.json"), value.to_string()).unwrap();
        run(&[
            "app",
            "import",
            "cursor",
            "--format",
            "cursor",
            "--roster",
            "team.csv",
            "--report",
            "usage.json",
            "--period",
            "31",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    let joined = dir.0.join("joined.csv");
    for (pointer, bad) in [
        ("/team_id", json!("999")),
        ("/day_basis", json!("local")),
        ("/nonpaid_user_ids", json!([101])),
        ("/nonpaid_user_ids", json!([903, 903])),
        ("/windows", json!([window(0, 31)])),
        ("/windows", json!([window(0, 30)])),
        ("/windows", json!([window(0, 29), window(30, 31)])),
        ("/windows", json!([window(0, 30), window(29, 31)])),
        (
            "/windows/1/pages",
            json!([report["windows"][1]["pages"][0]]),
        ),
        ("/windows/1/pages/1/period/startDate", json!(stamp(29))),
        ("/windows/1/pages/1/pagination/page", json!(1)),
        ("/windows/1/pages/0/pagination/hasNextPage", json!(false)),
        ("/windows/1/pages/0/pagination/pageSize", json!(0)),
        ("/windows/1/pages/1/pagination/totalUsers", json!(2)),
        ("/windows/1/pages/0/pagination", Value::Null),
        ("/windows/1/pages/0/data/0/isActive", Value::Null),
        ("/windows/1/pages/0/data/0/email", json!("jo@example.com")),
        ("/windows/1/pages/0/data/0/userId", json!(888)),
        ("/windows/1/pages/0/data/0/date", json!(stamp(30) / 1000)),
        ("/windows/1/pages/0/data/0/day", json!("2026-12-19")),
        (
            "/windows/1/pages/1/data/0",
            json!({"userId":903,"day":"2026-12-20","date":stamp(30),"email":"private@example.com"}),
        ),
        (
            "/windows/1/pages/1/data/0",
            report["windows"][1]["pages"][0]["data"][0].clone(),
        ),
        (
            "/windows/0/pages/0/data/0",
            report["windows"][0]["pages"][0]["data"][2].clone(),
        ),
        (
            "/windows/0/pages/0/data/0",
            json!({"userId":101,"day":"2026-12-19","date":stamp(29),"email":"lee@example.com","isActive":true,"mostUsedModel":"private"}),
        ),
        (
            "/windows/0/pages/1/data",
            json!(&report["windows"][0]["pages"][1]["data"].as_array().unwrap()[..29]),
        ),
    ] {
        let mut invalid = report.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        let result = import(&invalid);
        assert_eq!(result.status.code(), Some(1), "{pointer}");
        assert!(
            !joined.exists() && result.stdout.is_empty() && !text(&result.stderr).contains('@')
        );
    }
    let result = import(&report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(csv.lines().nth(1).unwrap().ends_with(",31,2026-11-20"));
    assert!(csv.lines().nth(2).unwrap().ends_with(",31,"));
    assert!(!csv.contains("903"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "cursor",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let summary = text(&audit().stdout);
    assert!(
        summary.contains("proposals: 0 | reviews: 2 | keeps: 0")
            && summary.contains("Inactive: 1")
            && !summary.contains('@'),
        "{summary}"
    );
    fs::write(&joined, csv.replace("2026-11-20", "2026-11-19")).unwrap();
    assert_eq!(audit().status.code(), Some(1));
    fs::remove_file(&joined).unwrap();
    let mut recent = report;
    recent["windows"][1]["pages"][0]["data"][0]["isActive"] = json!(true);
    assert!(import(&recent).status.success());
    assert!(text(&audit().stdout).contains("Inactive: 0"));
    let path = dir.0.join("seatwise.d/cursor.toml");
    let profile = fs::read_to_string(&path).unwrap();
    for bad in [
        profile.replace("review", "deactivate"),
        profile.replace("last_paid_work", "last_login"),
        format!(
            "{profile}\n[contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.seat.monthly_cents=2000\n"
        ),
    ] {
        fs::write(&path, bad).unwrap();
        assert_eq!(audit().status.code(), Some(1));
    }
}

#[test]
fn postman_import_requires_complete_scoped_pages_and_joins_by_user_id() {
    use serde_json::{Value, json};
    let dir = Workspace::new("postman");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let added = run(&[
        "app",
        "add",
        "postman",
        "--plan",
        "enterprise",
        "--account",
        "7009",
        "--recommended",
        "--coverage-days",
        "180",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let check = run(&["app", "check", "postman", "--json"]);
    let info: Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "postman")
        .unwrap();
    assert_eq!(native["periods"]["one_of"], json!([180]));
    assert_eq!(native["history"]["first_stale_period"], 180);
    assert_eq!(native["roster_activity"], json!(["last_team_work"]));
    assert!(!text(&check.stdout).contains("7009"));
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,support_users,team_members,pending_invites,product_scope,last_team_work\n\
        jo@example.com,seat,2025-01-01,true,7009,101,active,super-admin,4,1,5,0,team-members-only,\n\
        lee@example.com,seat,2025-01-01,false,7009,102,active,developer,4,1,5,0,team-members-only,2026-09-01\n\
        kim@example.com,seat,2025-01-01,false,7009,103,active,developer,4,1,5,0,team-members-only,2026-08-30\n\
        pat@example.com,seat,2025-01-01,false,7009,104,active,developer,4,1,5,0,team-members-only,2026-08-31\n";
    fs::write(dir.0.join("team.csv"), roster).unwrap();
    let page = |offset, rows: Value| {
        json!({"data":{"summary":{
            "pagination":{"total":2,"offset":offset,"limit":1,"has_more":offset == 0},
            "schema":{"columns":[
                {"name":"primary_tasks","type":"STRING"},
                {"name":"last_active_ts","type":"TIMESTAMP"},
                {"name":"team_joining_date","type":"DATE"},
                {"name":"user_id","type":"STRING"}
            ]},
            "rows":rows
        }}})
    };
    let report = json!({
        "query":{"teamId":"7009","resource":"user","metrics":"active_users","view":"detailed","workspaceType":"all","duration":"last_180_days"},
        "as_of":"2026-12-20","day_basis":"UTC",
        "pages":[
            page(0, json!([["private detail","2026-12-21T01:00:00+02:00","2024-06-01","103"]])),
            page(1, json!([["private detail","2026-06-24","2024-06-01","102"]]))
        ]
    });
    let import = |value: &Value| {
        fs::write(dir.0.join("activity.json"), value.to_string()).unwrap();
        run(&[
            "app",
            "import",
            "postman",
            "--format",
            "postman",
            "--roster",
            "team.csv",
            "--report",
            "activity.json",
            "--period",
            "180",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    let joined = dir.0.join("joined.csv");
    for (pointer, bad) in [
        ("/query/teamId", json!("7008")),
        ("/query/workspaceType", json!("internal")),
        ("/query/metrics", json!("members")),
        ("/query/duration", json!("last_30_days")),
        ("/day_basis", json!("local")),
        ("/as_of", json!("2026-12-19")),
        ("/pages", json!([report["pages"][0]])),
        ("/pages/0/data/summary/pagination/has_more", json!(false)),
        ("/pages/1/data/summary/pagination/offset", json!(0)),
        ("/pages/1/data/summary/pagination/total", json!(1)),
        ("/pages/1/data/summary/rows/0/3", json!("103")),
        ("/pages/1/data/summary/rows/0/3", json!("999")),
        ("/pages/1/data/summary/rows/0/1", json!("2026-06-23")),
        ("/pages/1/data/summary/rows/0/2", json!("2026-06-25")),
        ("/pages/0/data/summary/rows/0/2", json!("2026-09-01")),
        ("/pages/1/data/summary/rows/0/1", json!("2026-12-21")),
        ("/pages/0/data/summary/rows/0", json!(["102"])),
        (
            "/pages/0/data/summary/schema/columns/0/name",
            json!("user_id"),
        ),
        (
            "/pages/1/data/summary/schema/columns/1/type",
            json!("INTEGER"),
        ),
    ] {
        let mut invalid = report.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        let failed = import(&invalid);
        assert_eq!(failed.status.code(), Some(1), "{pointer}");
        assert!(
            failed.stdout.is_empty()
                && !text(&failed.stderr).contains("private detail")
                && !joined.exists()
        );
    }
    let result = import(&report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(!csv.contains("private detail"));
    assert!(csv.lines().nth(2).unwrap().ends_with(",180,2026-06-24"));
    assert!(csv.lines().nth(3).unwrap().ends_with(",180,2026-12-20"));
    assert!(csv.lines().nth(4).unwrap().ends_with(",180,"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "postman",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let result = audit();
    let summary = text(&result.stdout);
    assert!(
        result.status.success()
            && summary.contains("proposals: 0 | reviews: 3 | keeps: 1")
            && summary.contains("Inactive: 1")
            && !summary.contains('@'),
        "{summary}"
    );
    for bad in [
        csv.replace("2026-06-24", "2026-06-23"),
        csv.replace(",180,", ",120,"),
    ] {
        fs::write(&joined, bad).unwrap();
        assert_eq!(audit().status.code(), Some(1));
    }
    fs::remove_file(&joined).unwrap();
    let mut empty = report.clone();
    empty["pages"] = json!([page(0, json!([]))]);
    empty["pages"][0]["data"]["summary"]["pagination"] =
        json!({"offset":0, "limit":100, "total":0, "has_more":false});
    assert!(import(&empty).status.success());
    let result = audit();
    assert!(result.status.success() && text(&result.stdout).contains("Inactive: 0"));
    fs::write(&joined, csv).unwrap();
    let profile = dir.0.join("seatwise.d/postman.toml");
    let settings = fs::read_to_string(&profile).unwrap();
    for bad in [
        settings.replace("enterprise", "team"),
        settings.replace("review", "unassign"),
        settings.replace("last_team_work", "last_sign_in"),
        format!(
            "{settings}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{monthly_cents=1000,purchased=5}}\n"
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert_eq!(audit().status.code(), Some(1));
    }
}

#[test]
fn asana_import_checks_login_scope_pagination_identity_and_retention() {
    let dir = Workspace::new("asana");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let added = run(&[
        "app",
        "add",
        "asana",
        "--plan",
        "enterprise-plus",
        "--account",
        "org-01",
        "--recommended",
        "--days",
        "60",
        "--coverage-days",
        "80",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let check = run(&["app", "check", "asana", "--json"]);
    assert!(check.status.success() && !text(&check.stdout).contains("org-01"));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = info["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["format"] == "asana")
        .unwrap();
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_org_work"])
    );
    assert_eq!(native["history"]["first_stale_period"], 61);
    assert_eq!(native["history"]["maximum_days"], 90);
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,billing_owner,active_seats,active_guests,active_viewers,paused_seats,joined_users,pending_invites,product_scope,last_org_work\n\
        jo@example.com,seat,2025-01-01,true,org-01,u1,active,super-admin,true,4,2,1,0,7,0,organization,\n\
        lee@example.com,seat,2025-01-01,false,org-01,u2,active,member,false,4,2,1,0,7,0,organization,2026-10-04\n\
        kim@example.com,seat,2025-01-01,false,org-01,u3,active,member,false,4,2,1,0,7,0,organization,2026-12-05\n\
        kai@example.com,seat,2025-01-01,false,org-01,u4,active,member,false,4,2,1,0,7,0,organization,2026-10-03\n";
    fs::write(dir.0.join("org.csv"), roster).unwrap();
    let login = |gid, user, email, time| {
        serde_json::json!({
            "gid":gid, "created_at":time, "event_type":"user_login_succeeded",
            "actor":{"actor_type":"user","gid":user,"email":email},
            "resource":{"resource_type":"user","gid":user},"context":{"context_type":"web"}
        })
    };
    let log = serde_json::json!({
        "workspace_gid":"org-01","start_at":"2026-10-02T00:00:00Z","end_at":"2026-12-21T00:00:00Z",
        "pages":[
            {"data":[login("e1","u2","lee@example.com","2026-10-02T00:00:00Z"),
                     login("e2","u3","kim@example.com","2026-10-05T00:00:00Z")],
             "next_page":{"offset":"page2"}},
            {"offset":"page2","data":[login("e3","other","guest@example.com","2026-10-06T00:00:00Z"),
                                      login("e4","u3","KIM@example.com","2026-12-21T01:00:00+02:00")],
             "next_page":{"offset":"page3"}},
            {"offset":"page3","data":[],"next_page":{"offset":"page3"}}
        ]
    });
    let import = |s: &str| {
        fs::write(dir.0.join("log.json"), s).unwrap();
        run(&[
            "app",
            "import",
            "asana",
            "--format",
            "asana",
            "--roster",
            "org.csv",
            "--report",
            "log.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "80",
            "--out",
            "joined.csv",
        ])
    };
    let joined = dir.0.join("joined.csv");
    let mut truncated = log.clone();
    truncated["pages"].as_array_mut().unwrap().pop();
    let mut continued = log.clone();
    continued["pages"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"offset":"page3","data":[]}));
    let log = log.to_string();
    for invalid in [
        truncated.to_string(),
        continued.to_string(),
        log.replace("page3", "page2"),
        log.replacen("page2", "skipped", 1),
        log.replace("org-01", "org-02"),
        log.replace("2026-12-21T00", "2026-12-20T00"),
        log.replace("2026-10-02T00:00:00Z", "2026-10-01T00:00:00Z"),
        log.replace("01:00:00+02:00", "02:00:00+02:00"),
        log.replace("2026-10-06", "2026-10-04"),
        log.replace("e4", "e2"),
        log.replace("guest@example.com", "kim@example.com"),
        log.replace("KIM@example.com", "other@example.com"),
        log.replacen("\"u2\"", "\"u3\"", 1),
        log.replace("user_login_succeeded", "user_login_failed"),
        log.replace("\"web\"", "\"api\""),
        log.replace("\"actor\":", "\"details\":{},\"actor\":"),
    ] {
        let out = import(&invalid);
        assert_eq!(out.status.code(), Some(1), "{invalid}");
        assert!(out.stdout.is_empty() && !text(&out.stderr).contains('@') && !joined.exists());
    }
    let ok = import(&log);
    assert!(ok.status.success(), "{}", text(&ok.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(csv.lines().nth(3).unwrap().ends_with(",80,2026-12-20"));
    assert!(csv.lines().nth(4).unwrap().ends_with(",80,"));
    assert!(!csv.contains("guest@") && !csv.contains("page2"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "asana",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let result = audit();
    let summary = text(&result.stdout);
    assert!(
        result.status.success()
            && summary.contains("proposals: 0 | reviews: 2 | keeps: 2")
            && summary.contains("Inactive: 1")
            && !summary.contains('@'),
        "{summary}"
    );
    for invalid in [
        csv.replace(",80,2026-10-02", ",80,2026-10-01"),
        csv.replace(",80,", ",91,"),
    ] {
        fs::write(&joined, invalid).unwrap();
        assert!(!audit().status.success());
    }
    fs::write(&joined, csv).unwrap();
    let profile = dir.0.join("seatwise.d/asana.toml");
    let config = fs::read_to_string(&profile).unwrap();
    for bad in [
        config.replace("enterprise-plus", "enterprise"),
        config.replace("review", "unassign"),
        config.replace("last_org_work", "last_seen"),
        format!(
            "{config}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{monthly_cents=1000,purchased=5}}\n"
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!audit().status.success());
    }
}

#[test]
fn monday_reconciles_paid_work_management_before_reading_credentials() {
    let dir = Workspace::new("monday");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |id: &str| {
        run(&[
            "app",
            "add",
            "monday",
            "--plan",
            "standard",
            "--account",
            id,
            "--recommended",
            "--coverage-days",
            "120",
        ])
    };
    assert!(!add("0042").status.success());
    assert!(add("32456").status.success());
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let check = |csv: &str| {
        fs::write(dir.0.join("work.csv"), csv).unwrap();
        run(&[
            "app",
            "fetch",
            "monday",
            "--roster",
            "work.csv",
            "--check-only",
            "--as-of",
            &today,
        ])
    };
    let roster = "email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,active_guests,active_viewers,seats_used,pending_invites,product_scope,last_board_work\n\
        jo@example.com,seat,2025-01-01,true,32456,101,active,admin,2,7,1,3,0,work-management-only,\n\
        lee@example.com,seat,2025-01-01,false,32456,102,active,member,2,7,1,3,0,work-management-only,2025-02-01\n";
    let output = check(roster);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let summary = text(&output.stdout);
    assert!(
        summary.contains("2 assignments checked locally") && summary.contains("activity on 1.")
    );
    assert!(!summary.contains('@') && !summary.contains("32456"));
    for bad in [
        roster.replace(",true,", ",false,"),
        roster.replace(",admin,", ",member,"),
        roster.replace(",member,", ",owner,"),
        roster.replace(",active,", ",pending,"),
        roster.replace(",0,work-", ",1,work-"),
        roster.replace(",2,7,", ",3,7,"),
        roster.replace(",7,1,3,", ",8,1,3,"),
        roster.replacen(",7,1,", ",7,2,", 1),
        roster.replace("work-management-only", "multiple"),
        roster.replace("102,", "101,"),
        roster.replace("last_board_work", "board_titles"),
    ] {
        let rejected = check(&bad);
        assert_eq!(rejected.status.code(), Some(1), "{bad}");
        assert!(rejected.stdout.is_empty() && !text(&rejected.stderr).contains('@'));
    }
    let profile = dir.0.join("seatwise.d/monday.toml");
    let config = fs::read_to_string(&profile).unwrap();
    for bad in [
        config.replace("review", "unassign"),
        config.replace("last_board_work", "last_login"),
        format!(
            "{config}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{monthly_cents=1000,purchased=5}}\n"
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!run(&["app", "check", "monday"]).status.success());
    }
}

#[test]
fn clickup_enterprise_matches_standard_members_and_does_not_price_empty_seats() {
    let dir = Workspace::new("clickup");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str, account: &str| {
        run(&[
            "app",
            "add",
            "clickup",
            "--plan",
            plan,
            "--account",
            account,
            "--recommended",
            "--coverage-days",
            "120",
        ])
    };
    assert!(!add("unknown", "7001").status.success());
    assert!(!add("enterprise", "studio").status.success());
    assert!(add("enterprise", "7001").status.success());
    let profile = dir.0.join("seatwise.d/clickup.toml");
    let config = fs::read_to_string(&profile).unwrap();
    for bad in [
        config.replace("review", "unassign"),
        config.replace("last_workspace_work", "last_login"),
        format!(
            "{config}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.seat={{monthly_cents=1000,purchased=5}}\n"
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!run(&["app", "check", "clickup"]).status.success());
    }
    let roster = "account,user_id,email,license,protected,assigned_on,member_status,member_role,active_seats,guest_seats,last_workspace_work\n\
        7001,101,lee@example.com,seat,true,2025-01-01,active,owner,4,2,\n\
        7001,102,jo@example.com,seat,false,2025-01-01,active,member,4,2,2026-01-01\n\
        7001,103,kim@example.com,seat,false,2025-01-01,active,member,4,2,2026-01-01\n\
        7001,104,sam@example.com,seat,false,2025-01-01,active,member,4,2,2026-01-01\n";
    let user = |id: u64, name: &str, last: Option<&str>| {
        serde_json::json!({"member":{"user":{
            "id":id,"email":format!("{name}@example.com"),"role":if id == 101 {1} else {3},
            "username":"private","date_joined":"1735689600000","last_active":last
        }}})
    };
    let report = serde_json::json!({
        "team_id":"7001","as_of":"2026-12-20",
        "seats":{"members":{"filled_members_seats":4,"total_member_seats":5,"empty_member_seats":1},
                 "guests":{"filled_guest_seats":2,"total_guest_seats":"Infinity","empty_guest_seats":"Infinity"}},
        "users":[user(104,"sam",None),user(102,"JO",Some("1767225600000")),
                 user(101,"lee",None),user(103,"kim",Some("1797292800000"))]
    }).to_string();
    let joined = dir.0.join("activity.csv");
    let import = |inventory: &str, json: &str| {
        fs::write(dir.0.join("members.csv"), inventory).unwrap();
        fs::write(dir.0.join("snapshot.json"), json).unwrap();
        run(&[
            "app",
            "import",
            "clickup",
            "--format",
            "clickup",
            "--roster",
            "members.csv",
            "--report",
            "snapshot.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--out",
            "activity.csv",
        ])
    };
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let preflight = |snapshot: &str| {
        fs::write(dir.0.join("snapshot.json"), snapshot).unwrap();
        run(&[
            "app",
            "fetch",
            "clickup",
            "--roster",
            "members.csv",
            "--as-of",
            &today,
            "--require-report",
            "snapshot.json",
            "--period",
            "120",
            "--check-only",
        ])
    };
    let current = report.replace("2026-12-20", &today);
    fs::write(&profile, config.replace("enterprise", "max")).unwrap();
    assert!(run(&["app", "check", "clickup"]).status.success());
    assert!(!import(roster, &report).status.success());
    assert!(text(&preflight(&current).stderr).contains("no live reader"));
    fs::write(&profile, config).unwrap();
    let checked = preflight(&current);
    assert!(checked.status.success(), "{}", text(&checked.stderr));
    let message = text(&checked.stdout);
    assert!(message.contains("6 read requests") && message.contains("No credential read"));
    assert!(!message.contains('@') && !message.contains("7001"));
    assert!(
        !preflight(&current.replace("lee@", "other@"))
            .status
            .success()
    );
    for invalid in [
        report.replace("7001", "7002"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("\"empty_member_seats\":1", "\"empty_member_seats\":2"),
        report.replace("\"filled_guest_seats\":2", "\"filled_guest_seats\":0"),
        report.replace("\"role\":3", "\"role\":2"),
        report.replace("\"role\":3", "\"role\":3,\"custom_role\":{\"id\":42}"),
        report.replace("\"1735689600000\"", "null"),
        report.replace("JO@", "other@"),
        report.replace("\"id\":102", "\"id\":104"),
    ] {
        let result = import(roster, &invalid);
        assert!(
            !result.status.success() && !joined.exists() && !text(&result.stderr).contains('@')
        );
    }
    for invalid in [
        roster.replace(",true,", ",false,"),
        roster.replace(",owner,", ",admin,"),
        roster.replace(",active,", ",pending,"),
        roster.replace(",member,", ",guest,"),
        roster.replace(",4,2,", ",5,2,"),
        roster.replace("7001,102,", "7001,0102,"),
    ] {
        assert!(!import(&invalid, &report).status.success() && !joined.exists());
    }
    let result = import(roster, &report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data = fs::read_to_string(&joined).unwrap();
    assert!(!data.contains("private") && data.contains(",2026-12-15"));
    let audit = run(&[
        "audit",
        "--app",
        "clickup",
        "activity.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(!text(&audit.stdout).contains('@'));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("audit.json")).unwrap()).unwrap();
    assert_eq!(saved["summary"]["changes"], 0);
    assert_eq!(saved["summary"]["reviews"], 3);
    assert_eq!(saved["summary"]["opportunities"]["inactive"], 1);
    assert!(saved["summary"]["billing"].is_null());
}

#[test]
fn zendesk_reconciles_paid_agents_and_distinguishes_token_access_from_work() {
    let dir = Workspace::new("zendesk");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |plan: &str, account: &str| {
        run(&[
            "app",
            "add",
            "zendesk",
            "--plan",
            plan,
            "--account",
            account,
            "--recommended",
            "--coverage-days",
            "120",
        ])
    };
    assert!(!add("unknown", "demo").status.success());
    assert!(!add("suite", "-bad").status.success());
    assert!(add("support", "demo").status.success());
    let profile = dir.0.join("seatwise.d/zendesk.toml");
    let config = fs::read_to_string(&profile).unwrap();
    let contract = "\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.agent={monthly_cents=1000,purchased=5}\n";
    for bad in [
        config.replace("review", "unassign"),
        config.replace("last_agent_work", "last_ticket"),
        format!(
            "{config}{}",
            contract.replace(
                "purchased=5",
                "purchased=5,access_loss_releases_license=true"
            )
        ),
        format!(
            "{config}{}",
            contract
                .replace("prepaid", "per_assignment")
                .replace(",purchased=5", "")
        ),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!run(&["app", "check", "zendesk"]).status.success());
    }
    fs::write(&profile, format!("{config}{contract}")).unwrap();
    let roster = "account,user_id,email,license,protected,assigned_on,suspended,seats_used,last_agent_work\n\
        demo,101,lee@example.com,agent,false,2025-01-01,false,5,2026-01-01\n\
        demo,102,jo@example.com,agent,false,2025-01-01,false,5,2026-01-01\n\
        demo,103,pat@example.com,agent,false,2025-01-01,true,5,\n\
        demo,104,kim@example.com,agent,true,2025-01-01,false,5,\n\
        demo,105,sam@example.com,agent,false,2025-01-01,false,5,2026-12-15\n";
    let user = |id: u64, name: &str, login: Option<&str>| {
        serde_json::json!({
            "id":id,"url":format!("https://demo.zendesk.com/api/v2/users/{id}.json"),
            "active":true, "email":format!("{name}@example.com"), "notes":"private",
            "role":if id == 104 {"admin"} else {"agent"}, "suspended":id==103,
            "last_login_at":login
        })
    };
    let old = Some("2026-02-03T04:05:06Z");
    let first = serde_json::json!({"users":[user(104,"kim",None),user(102,"JO",Some("2026-12-17T23:00:00-05:00"))]});
    let second =
        serde_json::json!({"users":[user(105,"sam",old),user(101,"lee",old),user(103,"pat",None)]});
    let batches = format!("{first}\n{second}");
    let joined = dir.0.join("joined.csv");
    let import = |roster: &str, report: &str| {
        fs::write(dir.0.join("roster.csv"), roster).unwrap();
        fs::write(dir.0.join("users.json"), report).unwrap();
        run(&[
            "app",
            "import",
            "zendesk",
            "--format",
            "zendesk",
            "--roster",
            "roster.csv",
            "--report",
            "users.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--out",
            "joined.csv",
        ])
    };
    for bad in [
        first.to_string(),
        format!("{batches}\n{first}"),
        batches.replace("demo.zendesk.com", "wrong.zendesk.com"),
        batches.replace("users/101.", "users/102."),
        batches.replace("lee@", "another@"),
        batches.replace("\"admin\"", "\"end-user\""),
        batches.replace("\"agent\"", "\"admin\""),
        batches.replace("\"agent\"", "\"agent\",\"role_type\":1"),
        batches.replace("\"agent\"", "\"agent\",\"role_type\":0"),
        batches.replace("\"agent\"", "\"agent\",\"shared_agent\":true"),
        batches.replace("\"agent\"", "\"agent\",\"chat_only\":true"),
        batches.replace("\"active\":true", "\"active\":false"),
        batches.replace("\"suspended\":true", "\"suspended\":false"),
    ] {
        let result = import(roster, &bad);
        assert!(
            !result.status.success() && !joined.exists() && !text(&result.stderr).contains('@')
        );
    }
    for bad in [
        roster.replace(",5,", ",6,"),
        roster.replace(",102,", ",101,"),
        roster.replace(",101,", ",0101,"),
        roster.replace("last_agent_work", "last_access"),
    ] {
        assert!(!import(&bad, &batches).status.success() && !joined.exists());
    }
    let extra = roster
        .replace("account,user_id", "account,notes,user_id")
        .replace("demo,", "demo,private,");
    let blocked = import(&extra, &batches);
    assert!(!joined.exists() && text(&blocked.stderr).contains("unexpected Zendesk column"));
    let result = import(roster, &batches);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let contents = fs::read_to_string(&joined).unwrap();
    assert!(!contents.contains("private") && !contents.contains("https://"));
    assert!(
        contents
            .lines()
            .nth(2)
            .unwrap()
            .ends_with(",120,2026-12-18")
    );
    let audit = run(&[
        "audit",
        "--app",
        "zendesk",
        "joined.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "audit.json",
        "--report-details",
        "records",
    ]);
    assert!(audit.status.success() && !text(&audit.stdout).contains('@'));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("audit.json")).unwrap()).unwrap();
    let summary = &report["summary"];
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["reviews"], 3);
    assert_eq!(summary["keeps"], 2);
    assert_eq!(summary["opportunities"]["inactive"], 1);
    assert_eq!(summary["billing"]["inventory"]["agent"]["assigned"], 5);
    assert_eq!(summary["billing"]["renewal_annual_savings_cents"], 0);
    assert!(
        report["records"][1]["reason"]
            .as_str()
            .unwrap()
            .contains("API token")
    );
    assert!(
        report["records"][2]["reason"]
            .as_str()
            .unwrap()
            .contains("still consumes")
    );
}

#[test]
fn outreach_joins_only_complete_unlocked_users_and_never_falls_back_to_previous_sign_in() {
    let dir = Workspace::new("outreach");
    let inbox = dir.0.join("inbox");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let roster = "account,user_id,email,license,protected,assigned_on,last_outreach_activity\n\
        team-1,user-a,lee@example.com,seat,false,2025-01-01,2026-02-10\n\
        team-1,user-b,jo@example.com,seat,false,2025-01-01,2026-01-11\n";
    let first = r#"{"meta":{"count":2,"count_truncated":false},"links":{"next":"opaque"},"data":[
        {"type":"user","id":102,"attributes":{"userGuid":"user-b","email":"JO@example.com","locked":false,
        "currentSignInAt":"2026-12-18T23:05:00-05:00","lastSignInAt":"2026-01-02T01:02:03Z","title":"private"}}]}"#;
    let last = r#"{"meta":{"count":2,"count_truncated":false},"links":{"next":null},"data":[
        {"type":"user","id":101,"attributes":{"userGuid":"user-a","email":"lee@example.com","locked":false,
        "currentSignInAt":"2026-03-01T00:00:00Z","lastSignInAt":null}}]}"#;
    let pages = format!("{first}\n{last}");
    let joined = dir.0.join("joined.csv");
    let import = |roster: &str, json: &str| {
        fs::write(dir.0.join("roster.csv"), roster).unwrap();
        fs::write(dir.0.join("users.json"), json).unwrap();
        run(&[
            "app",
            "import",
            "outreach",
            "--format",
            "outreach",
            "--roster",
            "roster.csv",
            "--report",
            "users.json",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--out",
            "joined.csv",
        ])
    };
    assert!(
        run(&[
            "app",
            "add",
            "outreach",
            "--account",
            "team-1",
            "--recommended",
            "--coverage-days",
            "120",
            "--inbox",
            "inbox",
        ])
        .status
        .success()
    );
    let profile = dir.0.join("seatwise.d/outreach.toml");
    let config = fs::read_to_string(&profile).unwrap();
    let check = || {
        let out = run(&["app", "check", "outreach", "--json"]);
        assert!(out.status.success() && !text(&out.stdout).contains("team-1"));
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        report["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["format"] == "outreach")
            .cloned()
    };
    let source = check().unwrap();
    assert_eq!(source["supplied"], serde_json::json!(["last_sign_in"]));
    assert_eq!(
        source["roster_activity"],
        serde_json::json!(["last_outreach_activity"])
    );
    assert_eq!(source["license"], "seat");
    for bad in [
        first.to_owned(),
        last.to_owned(),
        format!("{first}\n{first}"),
        pages.replace("\"count\":2", "\"count\":1"),
        pages.replace("truncated\":false", "truncated\":true"),
        pages.replace(r#"{"count":2,"count_truncated":false}"#, "[2,false]"),
        pages.replace(r#""meta":"#, r#""errors":[{}],"meta":"#),
        pages.replace(r#""locked":false"#, r#""locked":true,"locked":false"#),
        pages.replace("\"opaque\"", "null"),
        pages.replace("\"next\":null", "\"next\":\"another-page\""),
        pages.replace("locked\":false", "locked\":true"),
        pages.replace("user-b", "user-a"),
        pages.replace("user-a", "user-c"),
        pages.replace(":101,", ":102,"),
        pages.replace("JO@", "lee@"),
        pages.replace("JO@", "other@"),
        format!("{pages}\nnot-json"),
    ] {
        let out = import(roster, &bad);
        assert!(!out.status.success() && !joined.exists() && !text(&out.stderr).contains('@'));
    }
    for bad in [
        roster.replace("team-1", "team-2"),
        roster.replace("last_outreach_activity", "last_login"),
        roster.replace(",seat,", ",other,"),
    ] {
        assert!(!import(&bad, &pages).status.success() && !joined.exists());
    }
    for uncertain in [
        "null",
        "\"2024-12-31T00:00:00Z\"",
        "\"2026-12-21T00:00:00Z\"",
        "\"2025-12-31T00:00:00Z\"",
        "\"bad\"",
    ] {
        let data = pages.replace("\"2026-12-18T23:05:00-05:00\"", uncertain);
        assert!(import(roster, &data).status.success());
        assert!(
            fs::read_to_string(&joined)
                .unwrap()
                .lines()
                .last()
                .unwrap()
                .ends_with(",120,")
        );
        fs::remove_file(&joined).unwrap();
    }
    let out = import(roster, &pages);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let csv = fs::read_to_string(&joined).unwrap();
    assert!(csv.lines().nth(1).unwrap().ends_with(",120,2026-03-01"));
    assert!(csv.lines().nth(2).unwrap().ends_with(",120,2026-12-19"));
    assert!(!csv.contains("private") && !csv.contains("opaque"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "outreach",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let out = audit();
    let screen = text(&out.stdout);
    assert!(
        out.status.success()
            && screen.contains("proposals: 0 | reviews: 1 | keeps: 1")
            && screen.contains("Inactive: 1")
            && !screen.contains('@'),
        "{screen}"
    );
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let delivered = run(&[
        "app",
        "import",
        "outreach",
        "--format",
        "outreach",
        "--roster",
        "roster.csv",
        "--report",
        "users.json",
        "--as-of",
        &day,
        "--period",
        "120",
        "--deliver",
    ]);
    assert!(delivered.status.success(), "{}", text(&delivered.stderr));
    assert!(!text(&delivered.stdout).contains('@'));
    assert_eq!(
        fs::read_to_string(inbox.join(format!("people-{day}.csv"))).unwrap(),
        csv.replace("2026-12-20", &day)
    );
    fs::write(profile, config.replace("review", "unassign")).unwrap();
    assert!(check().is_none());
    assert!(!audit().status.success());
}

#[test]
fn salesforce_reader_requires_explicit_domain_and_complete_license_bindings() {
    let dir = Workspace::new("salesforce-reader");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let org = "00D000000000001EAA";
    let add = [
        "app",
        "add",
        "salesforce",
        "--account",
        org,
        "--plan",
        "enterprise",
        "--recommended",
        "--coverage-days",
        "90",
    ];
    let label = "example-crm";
    let fetch = [
        "app",
        "fetch",
        "salesforce",
        "--roster",
        "people.csv",
        "--as-of",
        &day,
        "--check-only",
    ];
    let plan = || {
        let output = run(&["app", "list", "--json"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(!text(&output.stdout).contains(org) && !text(&output.stdout).contains(label));
        let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        data["profiles"]["salesforce"]["api_signal"].clone()
    };
    assert!(run(&add).status.success());
    assert!(plan().is_null());
    assert!(text(&run(&fetch).stderr).contains("My Domain"));
    let profile = dir.0.join("seatwise.d/salesforce.toml");
    fs::remove_file(&profile).unwrap();
    let with_domain = |domain| run(&[&add[..], &["--salesforce-domain", domain]].concat());
    assert!(!with_domain("example.com").status.success() && !profile.exists());
    assert!(with_domain(label).status.success());
    assert_eq!(plan(), "last_login");
    let check = run(&["app", "check", "salesforce", "--json"]);
    assert!(!text(&check.stdout).contains(label) && !text(&check.stdout).contains(org));
    let setup: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(setup["reader_reference"], "salesforce");
    let roster = "account,user_id,salesforce_license_id,email,license,protected,assigned_on,last_active\n\
        00D000000000001EAA,005000000000001AAA,100000000000001AAA,lee@example.com,salesforce,false,2025-01-01,2025-05-01\n\
        00D000000000001EAA,00500000000000BAAQ,100000000000001AAA,jo@example.com,salesforce,true,2025-01-01,\n";
    let path = dir.0.join("people.csv");
    for bad in [
        roster.replace("salesforce_license_id", "other"),
        roster.replace("00BAAQ", "00BAAA"),
        roster.replace("last_active", "last_login"),
        roster.replacen(",salesforce,", ",platform,", 1),
        roster.replacen("100000000000001AAA", "100000000000002AAA", 1),
        roster.replace("100000000000001AAA", "not-an-id"),
        roster.replace("100000000000001AAA", "100000000000001AAA "),
        roster.replace(org, "00D000000000002EAA"),
    ] {
        fs::write(&path, bad).unwrap();
        let output = run(&fetch);
        assert!(!output.status.success() && !text(&output.stderr).contains('@'));
    }
    fs::write(path, roster).unwrap();
    let output = run(&fetch);
    let shown = text(&output.stdout);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        shown.contains(
            "2 assignments checked locally. Missing or invalid independent activity on 1."
        )
    );
    assert!(shown.contains("No credential read") && !shown.contains('@') && !shown.contains(org));
    let config = fs::read_to_string(&profile).unwrap();
    for disabled in [
        config.replace("enterprise", "unknown"),
        config.replace("review", "unassign"),
        config.replace("last_active", "other_activity"),
        config.replace("assigned_on", "salesforce_license_id"),
    ] {
        fs::write(&profile, disabled).unwrap();
        assert!(plan().is_null());
        assert!(!run(&fetch).status.success());
    }
}

#[test]
fn salesforce_user_export_corroborates_base_licenses_and_only_flags_inactivity() {
    let dir = Workspace::new("salesforce");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let roster = "account,user_id,salesforce_license_id,email,license,protected,assigned_on,last_active\n\
        00D000000000001EAA,005000000000001AAA,100000000000001AAA,lee@example.com,salesforce,false,2025-01-01,2026-01-10\n\
        00D000000000001EAA,00500000000000BAAQ,100000000000001AAA,jo@example.com,salesforce,false,2025-01-01,2026-12-19\n";
    let users = "Id,Email,IsActive,HasUserVerifiedEmail,Profile.UserLicenseId,Profile.UserLicense.Status,LastLoginDate,Extra\n\
        00500000000000BAAQ,jo@example.com,true,true,100000000000001AAA,Active,2026-04-01T01:00:00Z,private\n\
        005000000000001AAA,LEE@example.com,true,true,100000000000001AAA,Active,2026-04-02T01:00:00.000+0000,private\n";
    let output = dir.0.join("crm.csv");
    let import = |roster: &str, report: &str| {
        fs::write(dir.0.join("roster.csv"), roster).unwrap();
        fs::write(dir.0.join("users.csv"), report).unwrap();
        run(&[
            "app",
            "import",
            "salesforce",
            "--format",
            "salesforce",
            "--roster",
            "roster.csv",
            "--report",
            "users.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            "90",
            "--out",
            "crm.csv",
        ])
    };
    let added = run(&[
        "app",
        "add",
        "salesforce",
        "--plan",
        "enterprise",
        "--account",
        "00D000000000001EAA",
        "--recommended",
        "--coverage-days",
        "90",
        "--csv",
        "crm.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let profile = dir.0.join("seatwise.d/salesforce.toml");
    let config = fs::read_to_string(&profile).unwrap();
    let guide = || {
        let check = run(&["app", "check", "salesforce", "--json"]);
        assert!(check.status.success(), "{}", text(&check.stderr));
        assert!(!text(&check.stdout).contains("00D000000000001"));
        let data: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
        data["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == "native")
            .cloned()
    };
    let native = guide().unwrap();
    assert_eq!(native["format"], "salesforce");
    assert!(
        native["roster"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "salesforce_license_id")
    );
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_active"])
    );
    assert_eq!(native["supplied"], serde_json::json!(["last_login"]));
    for bad in [
        config.replace("enterprise", "unknown"),
        config.replace("001EAA", "001AAA"),
        config.replace("review", "unassign"),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(guide().is_none());
        assert!(!import(roster, users).status.success() && !output.exists());
    }
    fs::write(&profile, &config).unwrap();
    for bad in [
        users.replace("LEE@", "alex@"),
        users.replace("005000000000001AAA", "005000000000002AAA"),
        users.replace("001AAA,Active", "002AAA,Active"),
        users.replace("true,true", "false,true"),
        users.replace(",Active,", ",Disabled,"),
        users.replace("Profile.UserLicenseId", "ProfileId"),
        users.lines().take(2).collect::<Vec<_>>().join("\n"),
        format!("{users}{}\n", users.lines().last().unwrap()),
    ] {
        let result = import(roster, &bad);
        assert!(!result.status.success() && !output.exists());
        assert!(!text(&result.stderr).contains('@'));
    }
    for bad in [
        roster.replace("001EAA", "002EAA"),
        roster.replace("00BAAQ", "00BAAA"),
        roster.replace("last_active", "other"),
        roster.replace("salesforce_license_id", "other"),
        roster.replace("100000000000001AAA", " 100000000000001AAA"),
        roster.replacen(",salesforce,", ",other,", 1),
    ] {
        assert!(!import(&bad, users).status.success() && !output.exists());
    }
    for unclear in [
        users.replace("true,true", "true,false"),
        users.replace("2026-04-02", "2024-01-01"),
        users.replace("2026-04-02", "2026-12-21"),
        users.replace("2026-04-02T01:00:00.000+0000", ""),
        users.replace("+0000", ""),
    ] {
        assert!(import(roster, &unclear).status.success());
        assert!(
            fs::read_to_string(&output)
                .unwrap()
                .lines()
                .nth(1)
                .unwrap()
                .ends_with("90,")
        );
        fs::remove_file(&output).unwrap();
    }
    let imported = import(roster, users);
    assert!(imported.status.success(), "{}", text(&imported.stderr));
    let rows = fs::read_to_string(&output).unwrap();
    assert!(!rows.contains("private") && !rows.contains("100000000000001AAA"));
    assert!(rows.lines().nth(1).unwrap().ends_with("90,2026-04-02"));
    let audit = run(&["audit", "--app", "salesforce"]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let summary = text(&audit.stdout);
    assert!(
        summary.contains("proposals: 0 | reviews: 1 | keeps: 1"),
        "{summary}"
    );
    assert!(summary.contains("Inactive: 1 |") && !summary.contains('@'));
    fs::write(&profile, config.replace("review", "unassign")).unwrap();
    assert!(!run(&["audit", "--app", "salesforce"]).status.success());
}

#[test]
fn zoominfo_distinguishes_per_user_activity_from_credit_consumption() {
    let dir = Workspace::new("zoominfo");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let result = run(&[
        "app",
        "add",
        "zoominfo",
        "--recommended",
        "--coverage-days",
        "120",
    ]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let check = run(&["app", "check", "zoominfo", "--json"]);
    let data: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(data["capabilities"]["changes"], "unsupported");
    assert!(data["capabilities"]["native_format"].is_null());
    assert_eq!(data["provisioning"]["status"], "conditional");
    let roster = "email,license,protected,assigned_on,last_login,last_active,credits\n\
        lee@example.com,seat,false,2025-01-01,2026-09-04,2026-12-16,0\n\
        jo@example.com,seat,false,2025-01-01,2026-12-18,2026-09-04,0\n\
        sam@example.com,seat,false,2025-01-01,2026-09-04,,0\n\
        kim@example.com,seat,false,2025-01-01,2026-09-04,2026-09-08,0\n";
    fs::write(dir.0.join("usage.csv"), roster).unwrap();
    let result = run(&[
        "audit",
        "--app",
        "zoominfo",
        "usage.csv",
        "--as-of",
        "2026-12-20",
        "--report-details",
        "records",
        "--export",
        "findings.json",
    ]);
    assert!(
        result.status.success() && !text(&result.stdout).contains('@'),
        "{}",
        text(&result.stderr)
    );
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("findings.json")).unwrap()).unwrap();
    assert_eq!(data["summary"]["changes"], 0);
    assert_eq!(data["summary"]["reviews"], 2);
    assert_eq!(data["summary"]["opportunities"]["inactive"], 1);
    assert_eq!(data["records"][0]["outcome"], "keep");
    assert_eq!(data["records"][1]["outcome"], "keep");
    assert_eq!(
        data["records"][2]["classification"],
        "insufficient_evidence"
    );
    assert_eq!(data["records"][3]["classification"], "inactive");
}

#[test]
fn dropbox_reconciles_team_license_usage_including_invitations_and_suspensions() {
    let dir = Workspace::new("dropbox");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let roster = format!(
        "user_id,email,license,protected,assigned_on,team_status,licenses_used,last_team_activity,last_active\n\
        u1,lee@example.com,team,false,2024-01-01,active,4,2024-02-01,2024-02-01\n\
        u2,jo@example.com,team,false,2024-01-01,active,4,2024-02-01,{today}\n\
        u3,sam@example.com,team,false,2024-01-01,suspended,4,2024-02-01,2024-02-01\n\
        u4,kim@example.com,team,false,{today},invited,4,,\n"
    );
    let added = run(&[
        "app",
        "add",
        "dropbox",
        "--plan",
        "business-plus",
        "--recommended",
        "--coverage-days",
        "120",
        "--csv",
        "team.csv",
        "--as-of",
        &today,
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let profile = dir.0.join("seatwise.d/dropbox.toml");
    let config = format!(
        "{}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.team={{ monthly_cents=1700, purchased=4 }}\n",
        fs::read_to_string(&profile).unwrap()
    );
    for bad in [
        config.replace("review", "suspend"),
        config.replace("last_active", "licenses_used"),
        config.replace("business-plus", "individual"),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!run(&["app", "check", "dropbox"]).status.success());
    }
    fs::write(&profile, &config).unwrap();
    let check = run(&["app", "check", "dropbox", "--json"]);
    let data: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(data["capabilities"]["changes"], "unsupported");
    assert_eq!(data["provisioning"]["status"], "conditional");
    assert!(data["sources"].as_array().unwrap().iter().all(|s| {
        s["license"] == "team"
            && s["roster"]
                .as_array()
                .unwrap()
                .iter()
                .any(|h| h == "licenses_used")
            && s["roster"]
                .as_array()
                .unwrap()
                .iter()
                .any(|h| h == "team_status")
    }));
    let path = dir.0.join("team.csv");
    let audit = || {
        run(&[
            "audit",
            "--app",
            "dropbox",
            "--export",
            "reviewed.json",
            "--report-details",
            "records",
        ])
    };
    for bad in [
        roster.lines().take(4).collect::<Vec<_>>().join("\n"),
        roster.replacen(",4,", ",5,", 1),
        roster.replace("team_status", "role"),
        roster.replace("suspended", "deleted"),
        roster.replace("licenses_used", "licenses_purchased"),
        roster.replace(",team,", ",free,"),
    ] {
        fs::write(&path, bad).unwrap();
        let failure = audit();
        assert!(
            !failure.status.success()
                && !text(&failure.stderr).contains('@')
                && !dir.0.join("reviewed.json").exists()
        );
    }
    fs::write(&path, &roster).unwrap();
    let result = audit();
    assert!(
        result.status.success() && !text(&result.stdout).contains('@'),
        "{}",
        text(&result.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("reviewed.json")).unwrap()).unwrap();
    let summary = &report["summary"];
    assert_eq!(summary["changes"], 0);
    assert_eq!(summary["reviews"], 3);
    assert_eq!(summary["opportunities"]["inactive"], 1);
    assert_eq!(summary["billing"]["inventory"]["team"]["assigned"], 4);
    assert_eq!(summary["billing"]["inventory"]["team"]["projected"], 4);
    assert_eq!(summary["billing"]["inventory"]["team"]["unused_now"], 0);
    assert_eq!(summary["billing"]["renewal_annual_savings_cents"], 0);
    assert_eq!(report["records"][1]["outcome"], "keep");
    assert!(
        report["records"][2]["reason"]
            .as_str()
            .unwrap()
            .contains("suspended member")
    );
    assert!(
        report["records"][3]["reason"]
            .as_str()
            .unwrap()
            .contains("pending invitation")
    );
    let selection = run(&[
        "review",
        "--app",
        "dropbox",
        "--from",
        "reviewed.json",
        "--record",
        "2",
        "--preview",
        "--json",
    ]);
    assert!(
        !selection.status.success() && text(&selection.stderr).contains("only proposed records")
    );
}

#[test]
fn box_user_details_keep_inactive_accounts_billable_and_never_offer_a_handoff() {
    let dir = Workspace::new("box");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let today = day.to_string();
    let roster = "account,user_id,email,license,protected,assigned_on,last_active\n\
        12345,101,lee@example.com,managed,false,2024-01-01,2024-02-01\n\
        12345,102,jo@example.com,managed,false,2024-01-01,2024-02-01\n\
        12345,103,sam@example.com,managed,false,2024-01-01,2024-02-01\n";
    let report = format!(
        "User ID,Email,User Type,Status,Co-admin Permissions,Group Admin Permissions,Last Activity,Groups\n\
        102,jo@example.com,Managed User,Active,,,{today}T00:00:00Z,private\n\
        103,sam@example.com,Managed User,Inactive,,,2024-03-01,private\n\
        101,LEE@example.com,Managed User,Active,,,2024-04-01,private\n"
    );
    let joined = dir.0.join("joined.csv");
    let import = |seats: &str, users: &str| {
        fs::write(dir.0.join("roster.csv"), seats).unwrap();
        fs::write(dir.0.join("report.csv"), users).unwrap();
        run(&[
            "app",
            "import",
            "box",
            "--format",
            "box",
            "--roster",
            "roster.csv",
            "--report",
            "report.csv",
            "--as-of",
            &today,
            "--period",
            "120",
            "--out",
            "joined.csv",
        ])
    };
    let added = run(&[
        "app",
        "add",
        "box",
        "--plan",
        "business-plus",
        "--account",
        "12345",
        "--recommended",
        "--coverage-days",
        "120",
        "--csv",
        "joined.csv",
        "--as-of",
        &today,
    ]);
    assert!(added.status.success(), "{}", text(&added.stderr));
    let profile = dir.0.join("seatwise.d/box.toml");
    let config = format!(
        "{}\n[contract]\ncurrency='USD'\nmodel='prepaid'\ntiers.managed={{ monthly_cents=2000, purchased=3 }}\n",
        fs::read_to_string(&profile).unwrap()
    );
    for bad in [
        config.replace("business-plus", "starter"),
        config.replace("12345", "site"),
    ] {
        fs::write(&profile, bad).unwrap();
        let guide = run(&["app", "check", "box", "--json"]);
        let data: serde_json::Value = serde_json::from_slice(&guide.stdout).unwrap();
        assert!(
            data["sources"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["kind"] != "native")
        );
        assert!(!import(roster, &report).status.success() && !joined.exists());
    }
    fs::write(&profile, &config).unwrap();
    let check = run(&["app", "check", "box", "--json"]);
    assert!(!text(&check.stdout).contains("12345"));
    let guide: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let native = guide["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "native")
        .unwrap();
    assert_eq!(native["format"], "box");
    assert_eq!(native["license"], "managed");
    assert_eq!(native["supplied"], serde_json::json!(["last_box_activity"]));
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_active"])
    );
    assert_eq!(guide["capabilities"]["changes"], "unsupported");
    for bad in [
        report.replace("101,", "102,"),
        report.replace("101,", "104,"),
        report.replace("LEE@", "jo@"),
        report.replace("Managed User", "Unmanaged User"),
        report.replace("Groups", "User Email"),
        report.replace("Group Admin Permissions", "Other"),
        report.lines().take(3).collect::<Vec<_>>().join("\n"),
        format!("{report}104,ali@example.com,Admin,Active,,,2024-03-01,private\n"),
    ] {
        let result = import(roster, &bad);
        assert!(!result.status.success() && !joined.exists());
        assert!(!text(&result.stderr).contains('@'));
    }
    for bad in [
        roster.replace("12345", "12346"),
        roster.replace("managed", "other"),
        roster.replace("last_active", "other"),
    ] {
        assert!(!import(&bad, &report).status.success() && !joined.exists());
    }
    for unclear in [
        report.replace("Managed User", "Admin"),
        report.replace("Managed User", "Co-admin"),
        report.replace("Active,,,", "Active,,group,"),
        report.replace("Active,,,", "Active,admin,,"),
        report.replace("2024-04-01", ""),
        report.replace("2024-04-01", "04/01/2024"),
        report.replace("2024-04-01", &day.tomorrow().unwrap().to_string()),
    ] {
        assert!(import(roster, &unclear).status.success());
        assert!(
            fs::read_to_string(&joined)
                .unwrap()
                .lines()
                .nth(1)
                .unwrap()
                .ends_with("120,")
        );
        fs::remove_file(&joined).unwrap();
    }
    let result = import(roster, &report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let contents = fs::read_to_string(&joined).unwrap();
    assert!(!contents.contains("private") && !contents.contains("2024-03-01"));
    let audit = run(&[
        "audit",
        "--app",
        "box",
        "--export",
        "reviewed.json",
        "--report-details",
        "records",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(!text(&audit.stdout).contains('@'));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("reviewed.json")).unwrap()).unwrap();
    assert_eq!(saved["summary"]["opportunities"]["inactive"], 1);
    assert_eq!(saved["summary"]["changes"], 0);
    assert_eq!(saved["summary"]["reviews"], 2);
    assert_eq!(
        saved["summary"]["billing"]["inventory"]["managed"]["projected"],
        3
    );
    assert_eq!(
        saved["summary"]["billing"]["renewal_annual_savings_cents"],
        0
    );
    assert_eq!(saved["records"][0]["classification"], "inactive");
    assert_eq!(saved["records"][0]["outcome"], "review");
    assert_eq!(saved["records"][1]["outcome"], "keep");
    assert_eq!(
        saved["records"][2]["classification"],
        "insufficient_evidence"
    );
    let selection = run(&[
        "review",
        "--app",
        "box",
        "--from",
        "reviewed.json",
        "--record",
        "2",
        "--preview",
        "--json",
    ]);
    assert!(!selection.status.success() && selection.stdout.is_empty());
    assert!(text(&selection.stderr).contains("only proposed records"));
    for bad in [
        contents.replace(",101,", ",00101,"),
        contents.replace(",120,", ",89,"),
        contents.replace(",managed,", ",guest,"),
    ] {
        fs::write(&joined, bad).unwrap();
        assert!(!run(&["audit", "--app", "box"]).status.success());
    }
}

#[test]
fn atlassian_import_uses_only_the_selected_product_site_and_ordinary_active_users() {
    let dir = Workspace::new("atlassian");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let roster = "account,user_id,email,license,protected,assigned_on,last_active\n\
        sample,acct:1,lee@example.com,user,false,2025-01-01,2026-07-01\n";
    let directory = "User id,email,User status,Org role,Jira - sample,Last seen in Jira - sample,Confluence - sample,Last seen in Confluence - sample,Last seen in Jira - other,Group membership\n\
        acct:2,jo@example.com,Active,None,None,Never accessed,Guest,1 Jul 2026,19 Dec 2026,private\n\
        acct:1,LEE@example.com,Active,None,User,9 Jul 2026,User,19 Dec 2026,20 Dec 2026,private\n";
    let joined = dir.0.join("joined.csv");
    let import = |app: &str, report: &str, seats: &str| {
        fs::write(dir.0.join("users.csv"), report).unwrap();
        fs::write(dir.0.join("seats.csv"), seats).unwrap();
        run(&[
            "app",
            "import",
            app,
            "--format",
            "atlassian",
            "--roster",
            "seats.csv",
            "--report",
            "users.csv",
            "--period",
            "120",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    for (app, expected) in [("jira", "2026-07-09"), ("confluence", "2026-12-19")] {
        assert!(
            run(&[
                "app",
                "add",
                app,
                "--account",
                "sample",
                "--plan",
                "standard"
            ])
            .status
            .success()
        );
        let profile = dir.0.join(format!("seatwise.d/{app}.toml"));
        let config = format!(
            "{}\n[policy.licenses.user]\ninactive = \"remove_access\"\n",
            fs::read_to_string(&profile).unwrap()
        );
        for bad in [
            config.replace("remove_access", "deactivate"),
            config.replace("standard", "free"),
        ] {
            fs::write(&profile, bad).unwrap();
            assert!(!run(&["app", "check", app]).status.success());
        }
        fs::write(&profile, &config).unwrap();
        assert!(text(&run(&["app", "check", app]).stdout).contains("--format atlassian"));
        let result = import(app, directory, roster);
        assert!(result.status.success(), "{}", text(&result.stderr));
        let data = fs::read_to_string(&joined).unwrap();
        assert!(data.trim_end().ends_with(expected), "{data}");
        assert!(!data.contains("private") && !data.contains("jo@"));
        let audit = || run(&["audit", "--app", app, "joined.csv", "--as-of", "2026-12-20"]);
        let result = audit();
        let counts = if app == "jira" {
            "reviews: 1 | keeps: 0"
        } else {
            "reviews: 0 | keeps: 1"
        };
        assert!(text(&result.stdout).contains(counts) && !text(&result.stdout).contains('@'));
        fs::write(&joined, data.replace("last_active", "other")).unwrap();
        assert!(!audit().status.success());
        fs::remove_file(&joined).unwrap();
    }
    for bad in [
        directory.replace("Jira - sample", "Jira - different"),
        directory.replace("Last seen in Jira - sample", "Last seen"),
        directory.replace("Group membership", "Group name"),
        directory.replace("acct:1", "acct:2"),
        directory.replace("acct:1", "acct:3"),
        directory.replace("LEE@", "jo@"),
        directory.replace("LEE@", "other@"),
        directory.replace("User status", "Org role"),
    ] {
        let result = import("jira", &bad, roster);
        assert!(!result.status.success() && !joined.exists());
        assert!(!text(&result.stderr).contains('@'));
    }
    for bad in [
        roster.replace("sample", "different"),
        roster.replace("last_active", "last_jira"),
        roster.replace(",user,", ",admin,"),
    ] {
        assert!(!import("jira", directory, &bad).status.success() && !joined.exists());
    }
    for unclear in [
        directory.replace(",Active,", ",Suspended,"),
        directory.replace(",None,User,", ",Site Admin,User,"),
        directory.replace(",User,", ",\"User, Admin\","),
        directory.replace(",User,", ",Guest,"),
        directory.replace("9 Jul 2026", "Never accessed"),
        directory.replace("9 Jul 2026", "31 Feb 2026"),
        directory.replace("9 Jul 2026", "21 Dec 2026"),
        directory.replace("9 Jul 2026", "07/09/2026"),
    ] {
        assert!(import("jira", &unclear, roster).status.success());
        assert!(
            fs::read_to_string(&joined)
                .unwrap()
                .trim_end()
                .ends_with("120,")
        );
        fs::remove_file(&joined).unwrap();
    }
    assert!(
        run(&[
            "app",
            "add",
            "jira",
            "--name",
            "legacy",
            "--signal",
            "last_jira",
            "--account",
            "sample",
            "--plan",
            "standard",
        ])
        .status
        .success()
    );
    assert!(!import("legacy", directory, roster).status.success() && !joined.exists());
    fs::write(
        dir.0.join("legacy.csv"),
        roster.replace("last_active", "last_jira"),
    )
    .unwrap();
    assert!(
        run(&[
            "audit",
            "--app",
            "legacy",
            "legacy.csv",
            "--as-of",
            "2026-12-20"
        ])
        .status
        .success()
    );
}

#[test]
fn notion_member_activity_is_scoped_and_never_infers_inactivity_from_missing_views() {
    let dir = Workspace::new("notion");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let workspace = "aaaaaaaa-1111-4111-8111-000000000001";
    let member = "bbbbbbbb-2222-4222-8222-000000000002";
    let guest = "cccccccc-3333-4333-8333-000000000003";
    assert!(
        run(&[
            "app",
            "add",
            "notion",
            "--account",
            workspace,
            "--plan",
            "enterprise",
            "--signal-days",
            "last_active=365"
        ])
        .status
        .success()
    );
    let profile = dir.0.join("seatwise.d/notion.toml");
    let config = format!(
        "{}\n[policy.licenses.member]\ninactive = \"remove_access\"\n",
        fs::read_to_string(&profile).unwrap()
    );
    fs::write(&profile, &config).unwrap();
    let roster = format!(
        "account,user_id,email,license,assigned_on,protected,last_active\n\
        {workspace},{member},lee@example.com,member,2025-01-01,false,2026-01-01\n"
    );
    let report = format!(
        "workspace_id,start_date,end_date,user_id,email,current_role,page_views,page_edits,active_days,last_recorded_activity_at,current_teamspaces\n\
        {workspace},2026-07-01,2026-12-20,{guest},guest@example.com,page_guest,0,0,0,,private\n\
        {workspace},2026-07-01,2026-12-20,{member},LEE@example.com,member,0,2,2,2026-12-18T23:30:00-02:00,private\n"
    );
    let joined = dir.0.join("joined.csv");
    let import = |users: &str, seats: &str| {
        fs::write(dir.0.join("users.csv"), users).unwrap();
        fs::write(dir.0.join("members.csv"), seats).unwrap();
        run(&[
            "app",
            "import",
            "notion",
            "--format",
            "notion",
            "--roster",
            "members.csv",
            "--report",
            "users.csv",
            "--period",
            "173",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    for bad in [
        report.replacen(workspace, guest, 1),
        report.replace(member, guest),
        report.replace(member, "bad-id"),
        report.replace(guest, "00000000-0000-0000-0000-000000000000"),
        report.replace(guest, &guest.to_ascii_uppercase()),
        report.replace("guest@", "lee@"),
        report
            .replace("current_teamspaces", "time_zone")
            .replace("private", "America/Seattle"),
        report.replace("page_guest", "member"),
        report.replace("2026-07-01", "2026-07-02"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("page_edits", "page_views"),
    ] {
        let result = import(&bad, &roster);
        assert!(!result.status.success() && !joined.exists());
        assert!(!text(&result.stderr).contains('@'));
    }
    for bad in [
        roster.replace("last_active", "other"),
        roster.replace("member,", "guest,"),
        roster.replace(member, guest),
    ] {
        assert!(!import(&report, &bad).status.success() && !joined.exists());
    }
    for bad in [
        config.replace("enterprise", "business"),
        config.replace("remove_access", "unassign"),
        config.replace("enterprise", "unknown"),
    ] {
        fs::write(&profile, bad).unwrap();
        assert!(!import(&report, &roster).status.success() && !joined.exists());
    }
    fs::write(&profile, config).unwrap();
    let audit = || {
        run(&[
            "audit",
            "--app",
            "notion",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    for unclear in [
        report.replace(",member,", ",membership_admin,"),
        report.replace(",member,", ",restricted_member,"),
        report.replace(",member,", ",owner,"),
        report.replace(",member,", ",unrecognized,"),
        report.replace(",0,2,2,", ",18446744073709551615,2,2,"),
        report.replace(",0,2,2,", ",0,bad,1,"),
        report.replace(",0,2,2,", ",0,0,0,"),
        report.replace(",0,2,2,", ",0,1,2,"),
        report.replace("2026-12-18T23:30:00-02:00", ""),
        report.replace("2026-12-18", "2026-12-20"),
        report.replace("2026-12-18", "2026-06-30"),
    ] {
        assert!(import(&unclear, &roster).status.success());
        assert!(
            fs::read_to_string(&joined)
                .unwrap()
                .trim_end()
                .ends_with("173,")
        );
        assert!(text(&audit().stdout).contains("proposals: 0 | reviews: 1 | keeps: 0"));
        fs::remove_file(&joined).unwrap();
    }
    let result = import(&report, &roster);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data = fs::read_to_string(&joined).unwrap();
    assert!(data.trim_end().ends_with("173,2026-12-19"));
    assert!(!data.contains("guest") && !data.contains("private"));
    let result = audit();
    assert!(text(&result.stdout).contains("proposals: 0 | reviews: 0 | keeps: 1"));
    assert!(!text(&result.stdout).contains('@'));
    for edited in [
        data.replace(member, "u1"),
        data.replace("member,", "guest,"),
        data.replace("last_active", "other"),
        data.replace(",173,", ",366,"),
        data.replace("2026-12-19", "2026-06-30"),
    ] {
        fs::write(&joined, edited).unwrap();
        assert!(!audit().status.success());
    }
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    fs::write(
        &joined,
        data.replace("2026-12-20", &today).replace("2026-12-19", ""),
    )
    .unwrap();
    let current = run(&["audit", "--app", "notion", "joined.csv", "--as-of", &today]);
    assert!(!current.status.success() && text(&current.stderr).contains("completed UTC day"));
}

#[test]
fn chatgpt_import_checks_workspace_and_matches_both_identifiers_without_exposing_usage() {
    let dir = Workspace::new("chatgpt");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let app = "chatgpt-enterprise";
    assert!(
        run(&[
            "app",
            "add",
            app,
            "--name",
            "ai",
            "--plan",
            "edu",
            "--account",
            "W1"
        ])
        .status
        .success()
    );
    let profile = dir.0.join("seatwise.d/ai.toml");
    let config = format!(
        "{}\n[policy.licenses.chatgpt]\ninactive = \"remove_access\"\n",
        fs::read_to_string(&profile).unwrap()
    );
    fs::write(&profile, &config).unwrap();
    let check = run(&["app", "check", "ai"]);
    assert!(check.status.success() && text(&check.stdout).contains("--format chatgpt"));
    let roster = "user_id,account,email,license,assigned_on,protected,last_active\n\
        u1,W1,jo@example.com,chatgpt,2025-01-01,false,2026-08-01\n\
        u2,W1,lee@example.com,chatgpt,2025-01-01,false,2026-12-19\n\
        u3,W1,sam@example.com,chatgpt,2025-01-01,false,2026-08-01\n";
    let report = "cadence,period_start,period_end,account_id,public_id,email,user_role,user_status,seat_type,is_active,first_day_active_in_period,last_day_active_in_period,messages,department\n\
        Date Range,2026-07-01,2026-12-20,W1,u2,LEE@example.com,member,active,ChatGPT,true,2026-07-02,2026-07-02,1,private\n\
        Date Range,2026-07-01,2026-12-20,W1,u3,sam@example.com,member,active,ChatGPT,false,,,0,private\n\
        Date Range,2026-07-01,2026-12-20,W1,u1,jo@example.com,member,active,ChatGPT,true,2026-08-01,2026-12-19,3,private\n";
    let output = dir.0.join("joined.csv");
    let import = |data: &str, input: &str, format: &str| {
        fs::write(dir.0.join("roster.csv"), input).unwrap();
        fs::write(dir.0.join("report.csv"), data).unwrap();
        run(&[
            "app",
            "import",
            "ai",
            "--format",
            format,
            "--roster",
            "roster.csv",
            "--report",
            "report.csv",
            "--period",
            "173",
            "--as-of",
            "2026-12-20",
            "--out",
            "joined.csv",
        ])
    };
    for bad in [
        report.replace("Date Range", "Partial Monthly"),
        report.replacen("W1,", "W2,", 1),
        report.replace("2026-07-01", "2026-07-02"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("u1,", "U1,"),
        report.replace("u1,", "u2,"),
        report.replace("LEE@", "jo@"),
        report.replace("LEE@", "unknown@"),
        report.replace("ChatGPT", "Codex"),
        report.replace("department", "messages"),
        report.replace("user_role", "role"),
        report.lines().take(3).collect::<Vec<_>>().join("\n"),
    ] {
        let result = import(&bad, roster, "chatgpt");
        assert!(!result.status.success() && !output.exists());
        assert!(!text(&result.stderr).contains('@'));
    }
    assert!(
        !import(report, &roster.replace("W1,", "W2,"), "chatgpt")
            .status
            .success()
    );
    assert!(
        !import(
            report,
            &roster.replace("last_active", "last_message"),
            "chatgpt"
        )
        .status
        .success()
    );
    assert!(!import(report, roster, "graph").status.success());
    let result = import(report, roster, "chatgpt");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(!text(&result.stdout).contains('@'));
    let joined = fs::read_to_string(&output).unwrap();
    assert!(!joined.contains("private") && !joined.contains("department"));
    assert!(joined.lines().nth(1).unwrap().ends_with("173,2026-12-19"));
    let audit = || {
        run(&[
            "audit",
            "--app",
            "ai",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    let result = audit();
    assert!(text(&result.stdout).contains("proposals: 0 | reviews: 1 | keeps: 2"));
    assert!(!text(&result.stdout).contains('@'));
    for bad in [
        joined.replace("last_active", "other_date"),
        joined.replace("last_message", "other_signal"),
        joined.replace(",chatgpt,", ",codex,"),
        joined.replace("173,2026-07-02", "173,2026-06-30"),
        joined.replace("W1,", "W2,"),
    ] {
        fs::write(&output, bad).unwrap();
        assert!(!audit().status.success());
    }
    fs::write(&output, &joined).unwrap();
    fs::write(
        &profile,
        config
            .replace("\"edu\"", "\"business\"")
            .replace("remove_access", "keep"),
    )
    .unwrap();
    assert!(!audit().status.success());
    fs::write(&profile, config.replace("remove_access", "unassign")).unwrap();
    assert!(!run(&["app", "check", "ai"]).status.success());
}

#[test]
fn claude_single_tier_discovery_requires_an_organization_and_independent_use() {
    let dir = Workspace::new("claude-usage");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |account: &str| {
        run(&[
            "app",
            "add",
            "claude",
            "--plan",
            "enterprise-usage",
            "--account",
            account,
            "--recommended",
            "--coverage-days",
            "180",
        ])
    };
    let account = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    assert!(!add("personal").status.success());
    assert!(add(account).status.success());
    let check = run(&["app", "check", "claude", "--json"]);
    assert!(!text(&check.stdout).contains(account));
    let info: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let sources = info["sources"].as_array().unwrap();
    assert_eq!(info["reader_reference"], "claude");
    let reader = sources.iter().find(|s| s["kind"] == "api").unwrap();
    let native = sources.iter().find(|s| s["format"] == "claude").unwrap();
    for field in ["roster", "roster_activity", "supplied", "date", "license"] {
        assert_eq!(reader[field], native[field], "{field}");
    }
    assert_eq!(reader["history"]["first_stale_period"], 180);
    assert_eq!(reader["history"]["maximum_days"], 180);
    assert_eq!(native["date"], "completed_day");
    assert_eq!(native["history"]["first_stale_period"], 91);
    assert_eq!(native["periods"]["range"]["maximum"], 366);
    assert_eq!(
        native["supplied"],
        serde_json::json!(["last_claude_activity"])
    );
    assert_eq!(
        native["roster_activity"],
        serde_json::json!(["last_other_use"])
    );
    assert!(
        run(&[
            "app",
            "roster",
            "claude",
            "--source",
            "claude",
            "--out",
            "seats.csv"
        ])
        .status
        .success()
    );
    let headers = fs::read_to_string(dir.0.join("seats.csv")).unwrap();
    assert!(headers.contains("pending_invites,purchased_seats,activity_through,last_other_use"));
    assert!(!headers.contains("last_claude_activity"));
    let profile = dir.0.join("seatwise.d/claude.toml");
    let settings = fs::read_to_string(&profile).unwrap();
    fs::write(&profile, settings.replace("days = 90", "days = 367")).unwrap();
    let long = run(&["app", "check", "claude"]);
    assert!(text(&long.stdout).contains("at most 366 days"));
    assert!(
        !run(&[
            "app", "roster", "claude", "--source", "claude", "--out", "long.csv"
        ])
        .status
        .success()
    );
    assert!(!dir.0.join("long.csv").exists());
}

#[test]
fn claude_team_downgrades_are_not_available_on_single_tier_enterprise() {
    let dir = Workspace::new("claude");
    let run = |args: &[&str]| run_in(&dir.0, args);
    for (plan, status) in [("team", "unsupported"), ("enterprise", "documented")] {
        let output = run(&["app", "catalog", "claude", "--plan", plan, "--json"]);
        let catalog: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let entry = &catalog["applications"][0];
        assert_eq!(entry["provisioning"]["status"], status);
        assert!(entry["capabilities"]["native_format"].is_null());
        let options = entry["capabilities"]["manual_policy"]["options"]
            .as_array()
            .unwrap();
        let downgrade = options.iter().find(|o| o["action"] == "downgrade");
        assert_eq!(downgrade.is_some(), plan == "team");
        if let Some(option) = downgrade {
            assert_eq!(option["license"], "premium");
            assert_eq!(option["target"], "standard");
            assert_eq!(option["access_loss"], false);
        }
        assert!(
            run(&["app", "add", "claude", "--plan", plan, "--name", plan])
                .status
                .success()
        );
        let file = dir.0.join(format!("seatwise.d/{plan}.toml"));
        let original = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            format!(
                "{original}\n[policy.licenses.premium]\ninactive='downgrade'\ntarget='standard'\n\
             [policy.licenses.standard]\ninactive='keep'\n"
            ),
        )
        .unwrap();
        let check = run(&["app", "check", plan]);
        assert_eq!(
            check.status.success(),
            plan == "team",
            "{}",
            text(&check.stderr)
        );
    }
}

#[test]
fn named_figma_audit_reuses_policy_and_never_mixes_export_dates() {
    let dir = report_workspace("named-figma");
    let add = [
        "app",
        "add",
        "figma",
        "--name",
        "design",
        "--csv",
        "people.csv",
        "--as-of",
        "2026-12-20",
    ];
    let added = run_in(&dir.0, &add);
    assert!(added.status.success());
    assert!(text(&added.stdout).contains("Run `seatwise audit --app design`."));
    assert!(!run_in(&dir.0, &add).status.success());
    let named = run_in(&dir.0, &["audit", "--app", "design"]);
    let legacy = run_in(&dir.0, &["audit", "people.csv", "--as-of", "2026-12-20"]);
    assert!(named.status.success() && !named.stdout.is_empty());
    assert_eq!(named.stdout, legacy.stdout);
    for args in [
        vec!["audit", "--app", "design", "--as-of", "2026-12-21"],
        vec!["audit", "--app", "../design"],
        vec!["app", "add", "unknown"],
    ] {
        assert!(!run_in(&dir.0, &args).status.success());
    }
}

fn mapped_workspace(label: &str) -> Workspace {
    let dir = Workspace::new(label);
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::create_dir(dir.0.join("examples")).unwrap();
    fs::copy(
        "examples/custom.toml",
        dir.0.join("seatwise.d/training.toml"),
    )
    .unwrap();
    fs::copy(
        "examples/licenses.sample.csv",
        dir.0.join("examples/licenses.sample.csv"),
    )
    .unwrap();
    dir
}

fn review_inputs<const N: usize>(
    dir: &Workspace,
    names: [&'static str; N],
) -> [(&'static str, Vec<u8>); N] {
    names.map(|name| (name, fs::read(dir.0.join(name)).unwrap()))
}

#[test]
fn proposal_only_handoff_checks_hidden_inputs_and_does_not_restore_activity() {
    use serde_json::{Value, json};
    let dir = mapped_workspace("private-proposals");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let policy = include_str!("../examples/custom.toml")
        .replace("2026-12-20", &day)
        .replace("last_login", "private-header");
    fs::write(dir.0.join("seatwise.d/training.toml"), policy).unwrap();
    let roster = "user_id,email,license,protected,assigned_on,private-header,last_use,last_premium\n\
        member-a,lee@example.com,pro,false,2020-01-01,2020-02-02,2020-02-04,2020-02-01\n\
        member-b,jo@example.com,pro,true,2020-01-01,,,\n\
        member-c,kim@example.com,pro,false,2020-01-01,,,\n";
    let inventory = dir.0.join("examples/licenses.sample.csv");
    fs::write(&inventory, roster).unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "training",
        "--show",
        "proposals",
        "--report-details",
        "proposals",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let screen = text(&audit.stdout);
    assert_eq!(screen.matches("  Record ").count(), 1);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let saved = read("audit.json");
    let rows = saved["records"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["record"], 2);
    assert_eq!(rows[0]["action"], "downgrade");
    assert_eq!(rows[0]["target"], "basic");
    assert_eq!(rows[0]["access_loss_review"], false);
    let export = |file: &str, n: &str, extra: &[&str]| {
        let args = [
            "review",
            "--app",
            "training",
            "--from",
            file,
            "--record",
            n,
            "--export",
            "queue.json",
        ];
        run(&[&args[..], extra].concat())
    };
    for option in ["--emails", "--middleware"] {
        let denied = export("audit.json", "2", &[option]);
        assert!(text(&denied.stderr).contains("proposal-only"));
    }
    for record in ["3", "4", "2,2"] {
        assert!(!export("audit.json", record, &[]).status.success());
    }
    let mut altered = saved.clone();
    altered["records"][0]["target"] = json!("other");
    fs::write(dir.0.join("altered.json"), altered.to_string()).unwrap();
    assert!(!export("altered.json", "2", &[]).status.success());
    fs::write(&inventory, roster.replace("member-b", "other-id")).unwrap();
    assert!(!export("audit.json", "2", &[]).status.success());
    assert!(!dir.0.join("queue.json").exists());
    fs::write(&inventory, roster).unwrap();
    let result = export("audit.json", "2", &[]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let mut queue = read("queue.json");
    assert_eq!(queue["version"], 2);
    assert_eq!(queue["items"][0]["target"], "basic");
    for private in [
        "@",
        "member-",
        "private-header",
        "last_premium",
        "last_active",
        "2020-02",
        "2020-01",
    ] {
        assert!(!screen.contains(private));
        assert!(!saved.to_string().contains(private));
        assert!(!queue.to_string().contains(private));
    }
    let verify = |path: &str| {
        run(&[
            "verify",
            "--app",
            "training",
            "--worklist",
            "queue.json",
            "--before",
            "examples/licenses.sample.csv",
            "--template",
            "--as-of",
            &day,
            "--export",
            path,
        ])
    };
    assert!(verify("valid.csv").status.success());
    queue["items"][0]["action"] = json!("unassign");
    fs::write(dir.0.join("queue.json"), queue.to_string()).unwrap();
    assert!(!verify("invalid.csv").status.success());
    assert!(!dir.0.join("invalid.csv").exists());
}

#[test]
fn follow_ups_isolate_manual_records_without_authorizing_handoffs_or_disclosing_activity() {
    use serde_json::{Value, json};
    let dir = mapped_workspace("follow-ups");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    fs::write(dir.0.join("seatwise.toml"), PREPAID).unwrap();
    assert!(
        run(&[
            "app",
            "add",
            "figma",
            "--csv",
            "people.csv",
            "--as-of",
            "2026-12-20"
        ])
        .status
        .success()
    );
    let baseline = run(&["audit", "--all", "--export", "summary.json"]);
    assert!(baseline.status.success());
    let reports = run(&[
        "audit",
        "--all",
        "--report-details",
        "follow-ups",
        "--export",
        "follow.json",
    ]);
    assert!(reports.status.success(), "{}", text(&reports.stderr));
    assert_eq!(reports.stdout, baseline.stdout);
    let portfolio = read("follow.json");
    assert_eq!(portfolio["totals"], read("summary.json")["totals"]);
    assert_eq!(portfolio["detail_level"], "follow_ups");
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/training.toml",
            "seatwise.d/figma.toml",
            "examples/licenses.sample.csv",
            "seatwise.toml",
            "people.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let follow_ups = saved.follow_ups(jiff::civil::date(2026, 12, 20)).unwrap();
    assert_eq!(portfolio["totals"], json!(follow_ups.portfolio.totals));
    for key in ["figma", "training"] {
        let cases: Vec<_> = follow_ups.cases[key]
            .iter()
            .map(|case| case.json())
            .collect();
        assert_eq!(portfolio["reports"][key]["records"], json!(cases));
    }
    let mapped = &portfolio["reports"]["training"];
    assert_eq!(
        mapped["records"],
        json!([{
            "record":4, "license":"pro", "reason":"missing, invalid or future activity",
            "classification":"insufficient_evidence",
            "unresolved_activity":[{"kind":"ordinary","csv_column":6}]
        }])
    );
    let figma = &portfolio["reports"]["figma"]["records"];
    assert_eq!(figma.as_array().unwrap().len(), 4);
    assert!(
        figma
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["decision"] == "Review")
    );
    for restricted in ["@", "2026-04-01", "last_premium", "review_id", "user_id"] {
        assert!(!portfolio.to_string().contains(restricted), "{restricted}");
    }
    let screen = run(&[
        "audit",
        "--all",
        "--show",
        "follow-ups",
        "--export",
        "again.json",
    ]);
    let output = text(&screen.stdout);
    assert!(screen.status.success() && !output.contains('@'));
    assert_eq!(output.matches("  Record ").count(), 5);
    assert!(output.contains("CSV column 6") && output.contains("Figma Slides"));
    assert_eq!(
        read("again.json")["reports"],
        read("summary.json")["reports"]
    );
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let profile = dir.0.join("seatwise.d/training.toml");
    fs::write(
        &profile,
        fs::read_to_string(&profile)
            .unwrap()
            .replace("2026-12-20", &today),
    )
    .unwrap();
    assert!(
        run(&[
            "audit",
            "--app",
            "training",
            "--report-details",
            "follow-ups",
            "--export",
            "one.json"
        ])
        .status
        .success()
    );
    assert!(read("one.json").get("review_id").is_none());
    let rejected = run(&[
        "review",
        "--app",
        "training",
        "--from",
        "one.json",
        "--record",
        "3",
        "--export",
        "queue.json",
    ]);
    assert!(text(&rejected.stderr).contains("--report-details records"));
    assert!(!dir.0.join("queue.json").exists());
    let scheduled = run(&[
        "audit",
        "--all",
        "--scheduled",
        "--report-details",
        "follow-ups",
        "--export",
        "auto.json",
    ]);
    assert_eq!(scheduled.status.code(), Some(2));
    assert!(!dir.0.join("auto.json").exists());
}

#[test]
fn follow_ups_locate_missing_and_reordered_signals_without_echoing_untrusted_data() {
    let dir = mapped_workspace("follow-up-positions");
    let run = |args: &[&str]| run_in(&dir.0, args);
    fs::write(
        dir.0.join("mapped.csv"),
        "last_premium,email,assigned_on,last_use,license,protected\n\
        bad@example.com,lee@example.com,2025-01-01,2026-03-01,pro,false\n",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "training",
        "mapped.csv",
        "--as-of",
        "2026-12-20",
        "--show",
        "follow-ups",
        "--export",
        "mapped.json",
        "--report-details",
        "follow-ups",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let displayed = text(&audit.stdout);
    assert!(
        displayed.contains("Missing general activity column")
            && displayed.contains("premium activity in CSV column 1")
    );
    let report = fs::read_to_string(dir.0.join("mapped.json")).unwrap();
    let data: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(
        data["records"][0]["unresolved_activity"],
        serde_json::json!([
            {"kind":"ordinary","csv_column":null},{"kind":"premium","csv_column":1}
        ])
    );
    assert!(!displayed.contains('@') && !report.contains('@'));

    fs::write(dir.0.join("seatwise.toml"), PREPAID).unwrap();
    let people = fs::read_to_string(SAMPLE).unwrap();
    for (csv, file, reason) in [
        (
            people.replace("2026-12-16T08:30:00Z", "2099-09-17T08:30:00Z"),
            "future.json",
            "future date",
        ),
        (
            people
                .replace("2026-12-16T08:31:00Z", "private@example.com")
                .replace("2fa_enabled", "last_seen_private@example.com"),
            "unknown.json",
            "unrecognized activity column",
        ),
    ] {
        fs::write(dir.0.join("people.csv"), csv).unwrap();
        let result = run(&[
            "audit",
            "people.csv",
            "--as-of",
            "2026-12-20",
            "--show",
            "follow-ups",
            "--report-details",
            "follow-ups",
            "--export",
            file,
        ]);
        assert!(result.status.success(), "{}", text(&result.stderr));
        for output in [
            text(&result.stdout),
            fs::read_to_string(dir.0.join(file)).unwrap(),
        ] {
            assert!(
                output.contains(reason) && !output.contains('@') && !output.contains("2099-09-17"),
                "{output}"
            );
        }
    }
}

#[test]
fn external_collector_requires_exact_coverage_and_preserves_roster_protections() {
    let dir = mapped_workspace("signals");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let roster = "user_id,email,license,assigned_on,protected,private_note\n\
        u1,lee@example.com,pro,2025-01-01,false,private\n\
        u2,jo@example.com,pro,2025-01-01,false,private\n\
        u3,sam@example.com,pro,2025-01-01,true,private\n";
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    let template = |period: &str| {
        run(&[
            "app",
            "template",
            "training",
            "--roster",
            "roster.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            period,
            "--out",
            "blank.csv",
        ])
    };
    assert!(!template("89").status.success());
    fs::write(dir.0.join("roster.csv"), roster.replace("u3,", "=1+1,")).unwrap();
    let refused = template("120");
    assert_eq!(refused.status.code(), Some(1));
    assert!(text(&refused.stderr).contains("formula-like"));
    assert!(!text(&refused.stderr).contains("=1+1") && refused.stdout.is_empty());
    assert!(!dir.0.join("blank.csv").exists());
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    let result = template("120");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(!text(&result.stdout).contains('@'));
    assert!(!template("120").status.success());
    let file = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    let header = "format,application,workspace,account,as_of,period,user_id,email,license,last_login,last_use,last_premium";
    let scope = "signals-v1,custom,sample,,2026-12-20,120";
    assert_eq!(
        file,
        format!(
            "{header}\n{scope},u1,lee@example.com,pro,,,\n{scope},u2,jo@example.com,pro,,,\n{scope},u3,sam@example.com,pro,,,\n"
        )
    );
    let last = "2026-01-01";
    let report = format!(
        "{header}\n{scope},u3,sam@example.com,pro,{last},{last},{last}\n\
        {scope},u1,LEE@example.com,pro,2026-12-19,{last},{last}\n\
        {scope},u2,jo@example.com,pro,{last},,{last}\n"
    );
    let join = |data: &str, options: &[&str]| {
        fs::write(dir.0.join("activity.csv"), data).unwrap();
        let mut args = vec![
            "app",
            "import",
            "training",
            "--format",
            "signals-v1",
            "--roster",
            "roster.csv",
            "--report",
            "activity.csv",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
        ];
        args.extend_from_slice(options);
        run(&args)
    };
    let import = |data: &str| join(data, &["--out", "joined.csv"]);
    let check = |data: &str| join(data, &["--check-only"]);
    assert_eq!(join(&report, &[]).status.code(), Some(2));
    assert_eq!(
        join(&report, &["--check-only", "--out", "joined.csv"])
            .status
            .code(),
        Some(2)
    );
    let discovery = run(&["app", "check", "training", "--json"]);
    let settings: serde_json::Value = serde_json::from_slice(&discovery.stdout).unwrap();
    for source in settings["sources"].as_array().unwrap() {
        if source["kind"] == "signals-v2" {
            let bound = header.replace(",license,", ",license,spec_sha256,");
            assert_eq!(
                source["collector_columns"],
                serde_json::json!(bound.split(',').collect::<Vec<_>>())
            );
        } else if source["kind"] == "signals-v1" {
            assert_eq!(
                source["collector_columns"],
                serde_json::json!(header.split(',').collect::<Vec<_>>())
            );
        } else {
            assert!(source.get("collector_columns").is_none());
        }
    }
    let result = check(&report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(
        text(&result.stdout).trim(),
        "Import checked: 3 assignments. No file written. Check ownership and other subscriptions separately."
    );
    assert!(result.stderr.is_empty() && !dir.0.join("joined.csv").exists());
    for conflict in [
        &["--audit", "--check-only"][..],
        &["--audit", "--deliver"],
        &["--audit", "--out", "joined.csv"],
    ] {
        assert_eq!(join(&report, conflict).status.code(), Some(2));
    }
    let wrong_policy = join(&report, &["--audit", "--config", "other.toml"]);
    assert_eq!(wrong_policy.status.code(), Some(1));
    assert!(wrong_policy.stdout.is_empty());
    let direct = join(&report, &["--audit"]);
    assert!(direct.status.success(), "{}", text(&direct.stderr));
    let totals = text(&direct.stdout);
    assert!(totals.contains("USD | current monthly 109.00") && totals.contains("No file written."));
    assert!(!totals.contains('@') && !totals.contains("2026-12-19") && !totals.contains("private"));
    assert!(!dir.0.join("joined.csv").exists());
    fs::write(
        dir.0.join("roster.csv"),
        roster.replace("protected", "unknown"),
    )
    .unwrap();
    let incomplete = check(&report);
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(incomplete.stdout.is_empty());
    assert!(text(&incomplete.stderr).contains("every mapped roster"));
    let incomplete = join(&report, &["--audit"]);
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(incomplete.stdout.is_empty());
    let incomplete = import(&report);
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(text(&incomplete.stderr).contains("every mapped roster"));
    assert!(!dir.0.join("joined.csv").exists());
    fs::write(dir.0.join("roster.csv"), roster).unwrap();
    for invalid in [
        report.replace("signals-v1", "signals-v2"),
        report.replace("custom", "gong"),
        report.replace("sample,", "other,"),
        report.replace("sample,,", "sample,T1,"),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace(",120,", ",90,"),
        report.replace("u1,", "u2,"),
        report.replace("u1,", "u4,"),
        report.replace("LEE@", "someone@"),
        report.replace("pro,", "basic,"),
        report.replace("last_use", "last_other"),
        report.replace("2026-12-19", "2026-12-21"),
        report.lines().take(3).collect::<Vec<_>>().join("\n"),
        format!("{report}{scope},u4,kim@example.com,pro,,,\n"),
    ] {
        let refused = check(&invalid);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty() && !text(&refused.stderr).contains('@'));
        let output = import(&invalid);
        assert!(!output.status.success() && !text(&output.stderr).contains('@'));
        assert!(!dir.0.join("joined.csv").exists());
    }
    let result = import(&report);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(!import(&report).status.success());
    let joined = fs::read_to_string(dir.0.join("joined.csv")).unwrap();
    assert!(
        joined
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("u1,lee@example.com,pro,2025-01-01,false,private,signals-v1,")
    );
    let audit = run(&[
        "audit",
        "--app",
        "training",
        "joined.csv",
        "--as-of",
        "2026-12-20",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert!(text(&audit.stdout).contains("proposals: 1 | reviews: 1 | keeps: 1"));
    assert!(!text(&audit.stdout).contains('@'));
    assert_eq!(totals.replace("No file written. ", ""), text(&audit.stdout));
}

#[test]
fn collector_formats_are_public_but_profile_columns_determine_eligibility() {
    let dir = Workspace::new("collector-formats");
    let run = |args: &[&str]| run_in(&dir.0, args);
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let profile = dir.0.join("seatwise.d/private-team.toml");
    fs::write(&profile, "unfinished").unwrap();
    let output = run(&["app", "collector-formats", "--json"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(output.stderr.is_empty());
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data, seatwise::apps::collector::formats_json());
    assert_eq!(data["kind"], "collector_formats");
    assert_eq!(data["version"], 1);
    let layouts = data["formats"].as_array().unwrap();
    assert_eq!(layouts.len(), 2);
    let layout = |key| layouts.iter().find(|l| l["format"] == key).unwrap();
    assert!(layout("signals-v1")["specification"].is_null());
    assert_eq!(
        layout("signals-v2")["specification"],
        serde_json::json!({"kind":"collector_spec", "version":1, "sha256_column":"spec_sha256"})
    );
    fs::write(
        &profile,
        "version=1\napplication='custom'\nworkspace='private-team'\n\
        policy.signals=['spec_sha256']\npolicy.licenses.pro.inactive='review'\n",
    )
    .unwrap();
    assert_eq!(
        run(&["app", "collector-formats", "--json"]).stdout,
        output.stdout
    );
    let check = run(&["app", "check", "private-team", "--json"]);
    assert!(check.status.success(), "{}", text(&check.stderr));
    let settings: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    let sources = settings["sources"].as_array().unwrap();
    assert!(!sources.iter().any(|s| s["kind"] == "signals-v2"));
    let legacy = sources.iter().find(|s| s["kind"] == "signals-v1").unwrap();
    // An activity column can make a v1 header look like a bound prefix.
    assert_eq!(
        legacy["collector_columns"],
        layout("signals-v2")["fixed_columns"]
    );
    let guide = run(&["app", "check", "private-team"]);
    assert!(text(&guide.stdout).contains("Rename the spec_sha256 activity column"));
}

#[test]
fn isolated_collector_needs_both_owner_pins_but_no_workspace() {
    let owner = mapped_workspace("owner-exports");
    let dir = Workspace::new("isolated-collector");
    fs::write(
        owner.0.join("team.csv"),
        "user_id,email,license,assigned_on,protected\n\
        u1,lee@example.com,pro,2025-01-01,false\n\
        u2,jo@example.com,basic,2025-02-01,true\n",
    )
    .unwrap();
    let spec = run_in(
        &owner.0,
        &["app", "check", "training", "--collector-spec", "spec.json"],
    );
    let template = run_in(
        &owner.0,
        &[
            "app",
            "template",
            "training",
            "--format",
            "signals-v2",
            "--roster",
            "team.csv",
            "--period",
            "120",
            "--as-of",
            "2026-12-20",
            "--out",
            "blank.csv",
        ],
    );
    for (output, name) in [(spec, "spec.json"), (template, "blank.csv")] {
        assert!(output.status.success(), "{}", text(&output.stderr));
        let bytes = fs::read(owner.0.join(name)).unwrap();
        assert!(text(&output.stdout).contains(&sha256(&bytes)));
        fs::write(dir.0.join(name), bytes).unwrap();
    }
    drop(owner);
    let spec = fs::read_to_string(dir.0.join("spec.json")).unwrap();
    let blank = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    let spec_pin = sha256(spec.as_bytes());
    let template_pin = sha256(blank.as_bytes());
    let report = blank.replacen(",,,\n", ",2026-12-10,2026-12-11,2025-01-01\n", 1);
    let request = |pin: &str, options: &[&str]| {
        let mut args = vec![
            "app",
            "check-collector",
            "--spec",
            "spec.json",
            "--spec-sha256",
            &spec_pin,
            "--template",
            "blank.csv",
            "--template-sha256",
            pin,
            "--period",
            "120",
            "--as-of",
            "2026-12-20",
            "--json",
        ];
        args.extend_from_slice(options);
        run_in(&dir.0, &args)
    };
    let before = request(&template_pin, &["--request-only"]);
    assert!(before.status.success(), "{}", text(&before.stderr));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&before.stdout).unwrap(),
        serde_json::json!({"kind":"collector_request","version":1,"format":"signals-v2",
            "assignments":2,"ordinary_fields":4,"premium_fields":1,"bundled_fields":0})
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    for options in [&[][..], &["--request-only", "--report", "missing.csv"]] {
        assert_eq!(request(&template_pin, options).status.code(), Some(2));
    }
    let check = |spec_pin: &str, template_pin: &str, report: &str| {
        fs::write(dir.0.join("report.csv"), report).unwrap();
        run_in(
            &dir.0,
            &[
                "app",
                "check-collector",
                "--spec",
                "spec.json",
                "--spec-sha256",
                spec_pin,
                "--template",
                "blank.csv",
                "--template-sha256",
                template_pin,
                "--report",
                "report.csv",
                "--period",
                "120",
                "--as-of",
                "2026-12-20",
                "--json",
            ],
        )
    };
    let good = check(&spec_pin, &template_pin, &report);
    assert!(good.status.success(), "{}", text(&good.stderr));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&good.stdout).unwrap(),
        serde_json::json!({"kind":"collector_check","version":1,"format":"signals-v2",
            "assignments":2,"dated_fields":3,"unknown_fields":2})
    );
    let reject = |output: Output| {
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error = text(&output.stderr);
        assert!(
            !error.contains('@')
                && !error.contains("sample")
                && !error.contains(&spec_pin)
                && !error.contains(&template_pin)
                && !error.contains("2026-12-10"),
            "{error}"
        );
    };
    reject(check(&spec_pin, &spec_pin, &report));
    reject(request(&spec_pin, &["--request-only"]));
    reject(check(&template_pin, &template_pin, &report));
    for altered in [
        report.replace(",,,\n", ",,,2026-12-12\n"),
        report.replace(&spec_pin, &template_pin),
        report.replace("2026-12-20", "2026-12-19"),
        report.replace("120,", "119,"),
        report.replace("signals-v2", "signals-v1"),
        report.replace("last_login,last_use", "last_use,last_login"),
    ] {
        reject(check(&spec_pin, &template_pin, &altered));
    }
    let truncate = |csv: &str| csv.lines().take(2).collect::<Vec<_>>().join("\n");
    fs::write(dir.0.join("blank.csv"), truncate(&blank)).unwrap();
    reject(check(&spec_pin, &template_pin, &truncate(&report)));
    fs::write(dir.0.join("blank.csv"), &report).unwrap();
    reject(request(&sha256(report.as_bytes()), &["--request-only"]));
    reject(check(&spec_pin, &sha256(report.as_bytes()), &report));
    for bad in [
        spec.replace("\"version\": 1", "\"version\": 2"),
        spec.replace("\"version\": 1", "\"version\": 1, \"version\": 1"),
        spec.replace("\"minimum_period_days\": 90", "\"minimum_period_days\": 30"),
        spec.replace(
            "\"coverage_days\": null,",
            "\"coverage_days\": null, \"private\": 1,",
        ),
        format!("{spec}\n"),
    ] {
        let pin = sha256(bad.as_bytes());
        let changed = blank.replace(&spec_pin, &pin);
        fs::write(dir.0.join("spec.json"), bad).unwrap();
        fs::write(dir.0.join("blank.csv"), &changed).unwrap();
        reject(check(
            &pin,
            &sha256(changed.as_bytes()),
            &report.replace(&spec_pin, &pin),
        ));
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
}

#[test]
fn collector_spec_blocks_reinterpreting_the_same_columns_after_import() {
    let dir = mapped_workspace("collector-spec");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let config = dir.0.join("seatwise.d/training.toml");
    let original = fs::read_to_string(&config).unwrap();
    let spec = dir.0.join("spec.json");
    let save = || run(&["app", "check", "training", "--collector-spec", "spec.json"]);
    for args in [
        &["app", "check", "--all", "--collector-spec", "spec.json"][..],
        &[
            "app",
            "check",
            "training",
            "--json",
            "--collector-spec",
            "spec.json",
        ],
    ] {
        assert_eq!(run(args).status.code(), Some(2));
        assert!(!spec.exists());
    }
    let result = save();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let bytes = fs::read(&spec).unwrap();
    let pin = sha256(&bytes);
    assert!(text(&result.stdout).contains(&pin));
    assert!(!text(&result.stdout).contains("last_premium"));
    assert!(!text(&bytes).contains("monthly_cents") && !text(&bytes).contains("downgrade"));
    assert!(!save().status.success());
    assert_eq!(fs::read(&spec).unwrap(), bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(spec.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    fs::write(
        dir.0.join("roster.csv"),
        "user_id,email,license,assigned_on,protected\n\
         u1,lee@example.com,pro,2025-01-01,false\n\
         u2,jo@example.com,basic,2025-02-01,true\n",
    )
    .unwrap();
    let collect = |command, extra: &[&str]| {
        let mut args = vec![
            "app",
            command,
            "training",
            "--format",
            "signals-v2",
            "--as-of",
            "2026-12-20",
            "--period",
            "120",
            "--roster",
            "roster.csv",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let template = collect("template", &["--out", "blank.csv"]);
    assert!(template.status.success(), "{}", text(&template.stderr));
    assert!(text(&template.stdout).contains("--format signals-v2"));
    let blank = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    assert_eq!(blank.matches(&pin).count(), 2);
    let complete = blank.replacen(",,,\n", ",2026-12-19,2026-12-16,2026-09-01\n", 1);
    let import = |data: &str, out: &str| {
        fs::write(dir.0.join("dates.csv"), data).unwrap();
        collect("import", &["--report", "dates.csv", "--out", out])
    };
    for bad in [
        complete.replace(",,,\n", ",,,2026-12-01\n"),
        complete.replace(
            &format!("basic,{pin}"),
            &format!("basic,{}", "0".repeat(64)),
        ),
        complete.replace("signals-v2", "signals-v1"),
    ] {
        let failed = import(&bad, "wrong.csv");
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty() && !dir.0.join("wrong.csv").exists());
    }
    assert!(import(&complete, "joined.csv").status.success());
    let audit = || {
        run(&[
            "audit",
            "--app",
            "training",
            "joined.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    assert!(text(&audit().stdout).contains("proposals: 1 | reviews: 0 | keeps: 1"));
    let joined = fs::read_to_string(dir.0.join("joined.csv")).unwrap();
    fs::write(
        dir.0.join("joined.csv"),
        joined.replacen(&format!("signals-v2:{pin}"), "signals-v1", 1),
    )
    .unwrap();
    assert_eq!(audit().status.code(), Some(1));
    fs::write(dir.0.join("joined.csv"), joined).unwrap();
    for changed in [
        original.replace(
            "premium_activity = \"last_premium\"",
            "bundled_activity = ['last_premium']",
        ),
        original.replace("days = 90", "days = 89"),
    ] {
        fs::write(&config, changed).unwrap();
        for result in [import(&complete, "wrong.csv"), audit()] {
            assert_eq!(result.status.code(), Some(1));
            assert!(result.stdout.is_empty());
            let message = text(&result.stderr);
            assert!(
                message.contains("specification")
                    && !message.contains('@')
                    && !message.contains(&pin),
                "{message}"
            );
        }
        assert!(!dir.0.join("wrong.csv").exists());
    }
}

#[test]
fn mapped_audit_separates_dormancy_from_feature_usage_and_keeps_exports_private() {
    let dir = mapped_workspace("mapped");
    let output = run_in(
        &dir.0,
        &[
            "audit", "--app", "training", "--show", "changes", "--export", "out.json",
        ],
    );
    let screen = text(&output.stdout);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(screen.contains("proposals: 2 | reviews: 1 | keeps: 2"));
    assert!(screen.contains("Record 2") && screen.contains("pro -> basic"));
    assert!(
        screen.contains("active without recent premium")
            && screen.contains("all configured activity outside")
    );
    assert_eq!(screen.matches('@').count(), 2);
    let file = fs::read_to_string(dir.0.join("out.json")).unwrap();
    assert!(!file.contains('@') && !file.contains("records"));
    let input = dir.0.join("examples/licenses.sample.csv");
    let original = fs::read_to_string(&input).unwrap();
    for csv in [
        original.replace("false", ""),
        original
            .replace("2026-04-01", "2099-01-01")
            .replace("2026-06-01", ""),
        original.replace("pro,2026-", "unknown,2026-"),
    ] {
        fs::write(&input, csv).unwrap();
        let result = run_in(&dir.0, &["audit", "--app", "training"]);
        assert!(result.status.success() && text(&result.stdout).contains("proposals: 0"));
    }
    fs::write(
        &input,
        format!(
            "{}\n{}",
            original.trim(),
            original
                .lines()
                .nth(1)
                .unwrap()
                .to_uppercase()
                .replace("PRO", "pro")
        ),
    )
    .unwrap();
    let duplicate = run_in(&dir.0, &["audit", "--app", "training"]);
    assert!(!duplicate.status.success() && !text(&duplicate.stderr).contains('@'));
}

#[test]
fn a_dependent_addon_keeps_its_base_out_of_worklists_and_savings() {
    let dir = mapped_workspace("bundle");
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let path = dir.0.join("seatwise.d/training.toml");
    fs::write(&path,format!(
        "version=1\napplication='custom'\nworkspace='sample'\ncsv='roster.csv'\nas_of='{today}'\n\
        [policy.signal_days]\nmail=180\n[policy.licenses]\nbase={{inactive='unassign', bundled_activity=['mail']}}\n\
        extra={{inactive='remove_addon', requires='base'}}\n\
        [contract]\nmodel='per_assignment'\ncurrency='USD'\n\
        tiers.base={{monthly_cents=3000}}\ntiers.extra={{monthly_cents=500}}\n"
    )).unwrap();
    let header = "user_id,email,license,protected,assigned_on,last_active,mail\n";
    let addon = "u1,lee@example.com,extra,false,2020-01-01,2020-02-01,\n";
    let base = "u1,LEE@example.com,base,false,2020-01-01,2020-02-01,2020-03-01\n";
    let audit = |data: &str| {
        fs::write(dir.0.join("roster.csv"), data).unwrap();
        run(&[
            "audit",
            "--app",
            "training",
            "--export",
            "records.json",
            "--report-details",
            "records",
        ])
    };
    for invalid in [
        format!("{header}{addon}"),
        format!("{header}{addon}{}", base.replace("u1", "u2")),
    ] {
        let result = audit(&invalid);
        assert!(!result.status.success() && !text(&result.stderr).contains('@'));
        assert!(!dir.0.join("records.json").exists());
    }
    let result = audit(&format!("{header}{addon}{base}"));
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("proposals: 1 | reviews: 1 | keeps: 0"));
    let review = |selection: &str| {
        run(&[
            "review",
            "--app",
            "training",
            "--from",
            "records.json",
            "--record",
            selection,
            "--export",
            "work.json",
        ])
    };
    assert!(!review("2,3").status.success());
    assert!(!review("3").status.success());
    let result = review("2");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let work: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("work.json")).unwrap()).unwrap();
    assert_eq!(work["items"][0]["retain_base_license"], "base");
    assert_eq!(work["signal_days"]["mail"], 180);
    assert_eq!(
        work["selected_scenario"]["billing"]["next_month_savings_cents"],
        500
    );
    assert_eq!(
        work["selected_scenario"]["billing"]["inventory"]["base"]["projected"],
        1
    );
    assert!(!work.to_string().contains('@'));
    fs::write(dir.0.join("roster.csv"), format!("{header}{base}")).unwrap();
    let later = run(&["audit", "--app", "training"]);
    assert!(text(&later.stdout).contains("estimated next-month savings 30.00"));
}

#[test]
fn saved_directory_diagnostics_require_one_profile_and_no_other_comparison() {
    for args in [
        &[][..],
        &["--all"],
        &["desk", "--show-records"],
        &["desk", "--okta-users", "map.toml", "report.json"],
        &["desk", "--okta-groups", "map.toml", "report.json"],
        &["desk", "--entra-roles", "map.toml", "report.json"],
        &["desk", "--entra-groups", "map.toml", "report.json"],
        &["desk", "--csv", "pending.csv"],
    ] {
        for saved in ["--saved-direct", "--saved-groups"] {
            let mut command = vec!["app", "ownership", saved];
            command.extend_from_slice(args);
            let output = seatwise(&command);
            assert_eq!(output.status.code(), Some(2), "{command:?}");
        }
    }
    let both = seatwise(&[
        "app",
        "ownership",
        "art",
        "--saved-direct",
        "--saved-groups",
    ]);
    assert_eq!(both.status.code(), Some(2));
}

#[test]
fn dated_provider_delivery_requires_an_explicit_count_and_exclusive_operation() {
    for command in ["okta-users", "entra-roles"] {
        for args in [
            &[][..],
            &["--out", "file.json", "--expect-count", "2"],
            &["--check-only", "--expect-count", "2"],
            &["--login"],
            &["--logout"],
        ] {
            let mut input = vec!["app", command, "desk", "--deliver"];
            input.extend_from_slice(args);
            assert_eq!(seatwise(&input).status.code(), Some(2), "{input:?}");
        }
    }
}

#[test]
fn linked_direct_evidence_binds_base_reviews_and_blocks_incomplete_schedules() {
    check_linked_okta_evidence(false);
}

#[test]
fn linked_okta_groups_bind_base_reviews_and_block_incomplete_schedules() {
    check_linked_okta_evidence(true);
}

fn check_linked_okta_evidence(group: bool) {
    use serde_json::{Value, json};
    let (kind, grant, diagnostic, error) = if group {
        (
            "group",
            "00gExamplePro",
            "--saved-groups",
            "assignment groups disagree",
        )
    } else {
        (
            "direct",
            "grant-a",
            "--saved-direct",
            "direct assignments disagree",
        )
    };
    let dir = Workspace::new(&format!("linked-okta-{kind}"));
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let map = "version=1\napplication='custom'\nworkspace='desk'\naccount='desk42'\n\
        domain='desk-example.okta.com'\napp_id='0oaExampleDesk'\nattribute='tier'\ntiers.pro='Pro'";
    let base = format!(
        "version=1\napplication='gong'\nworkspace='main'\naccount='desk42'\ncsv='base.csv'\nas_of='{day}'\n\
         [policy.licenses]\npaid={{inactive='downgrade',target='free'}}\nfree={{inactive='keep'}}\n\
         [required_by.desk]\napplication='custom'\nworkspace='desk'\nlicense='pro'\nbase='paid'"
    );
    let addon = format!(
        "version=1\napplication='custom'\nworkspace='desk'\naccount='desk42'\ncsv='desk.csv'\nas_of='{day}'\n\
         grants={{assignments='roles.csv',memberships='members.csv'}}\n\
         [policy]\nowner='okta'\nlicenses.pro.inactive='review'\n\
         [{kind}_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='users.json'",
        sha256(map.as_bytes())
    );
    let seats = "account,user_id,email,license,assigned_on,protected,last_active\n\
        desk42,u1,rio@example.com,paid,2020-01-01,false,2021-01-01\n\
        desk42,u2,ani@example.com,paid,2020-01-01,false,2021-01-01\n";
    let users = "account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        desk42,u1,rio@example.com,pro,2020-01-01,true,desk-example.okta.com,00uExampleA,\n";
    let roles = format!(
        "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        {day},desk-example.okta.com,{grant},okta,{kind},custom,desk,pro\n"
    );
    let members = format!(
        "as_of,authority_id,grant_id,user_id,email,inherited\n\
        {day},desk-example.okta.com,{grant},00uExampleA,rio@example.com,false\n"
    );
    let mut report = json!({
        "kind":"okta_app_users","version":1,"as_of":day.to_string(),"domain":"desk-example.okta.com",
        "app":{"id":"0oaExampleDesk","status":"ACTIVE"},"complete":true,"total":1,
        "pages":[{"has_more":false,"value":[{"id":"00uExampleA","externalId":"u1","scope":"USER",
            "status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"tier":"Pro"}}]}]
    });
    if group {
        report["pages"][0]["value"][0]["scope"] = json!("GROUP");
        report = json!({
            "kind":"okta_groups","version":1,"as_of":day.to_string(),"domain":"desk-example.okta.com",
            "app_id":"0oaExampleDesk","complete":true,"total":1,"users":report,
            "pages":[{"has_more":false,"value":[{"id":grant,"priority":1,"profile":{"tier":"Pro"}}]}],
            "groups":[{"id":grant,"type":"OKTA_GROUP","apps":["0oaExampleDesk"],"roles":[],"rules":[],
                "push_mappings":[],"dedicated":true,"complete":true,"total":1,
                "pages":[{"has_more":false,"value":[{"id":"00uExampleA","status":"ACTIVE","rules":[]}]}]}]
        });
    }
    let original = report.to_string();
    let files = [
        ("seatwise.d/base.toml", base.as_str()),
        ("base.csv", seats),
        ("seatwise.d/desk.toml", addon.as_str()),
        ("desk.csv", users),
        ("roles.csv", &roles),
        ("members.csv", &members),
        ("map.toml", map),
        ("users.json", &original),
    ];
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    for (path, bytes) in files {
        fs::write(dir.0.join(path), bytes).unwrap();
    }
    let host = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, data)| (*name, data.as_bytes())),
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let saved: Value =
        serde_json::from_slice(&fs::read(dir.0.join("audit.json")).unwrap()).unwrap();
    for key in ["base", "desk"] {
        let offline: Value =
            serde_json::from_slice(&host.records_audit(day, key).unwrap()).unwrap();
        assert_eq!(saved["reports"][key]["review_id"], offline["review_id"]);
    }
    let preview = || {
        run(&[
            "review",
            "--app",
            "base",
            "--from",
            "audit.json",
            "--record",
            "3",
            "--preview",
        ])
    };
    let valid = preview();
    assert!(valid.status.success(), "{}", text(&valid.stderr));
    let path = dir.0.join("users.json");
    fs::write(&path, format!("{original}\n")).unwrap();
    assert!(run(&["audit", "--app", "base"]).status.success());
    assert!(!preview().status.success());

    let accounts = if group {
        let members = &mut report["groups"][0];
        members["total"] = json!(2);
        members["pages"][0]["value"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"00uExampleB","status":"ACTIVE","rules":[]}));
        &mut report["users"]
    } else {
        &mut report
    };
    let mut extra = accounts["pages"][0]["value"][0].clone();
    extra["id"] = json!("00uExampleB");
    extra["externalId"] = json!("u2");
    accounts["pages"][0]["value"]
        .as_array_mut()
        .unwrap()
        .push(extra);
    accounts["total"] = json!(2);
    fs::write(path, report.to_string()).unwrap();
    for args in [
        &["audit", "--app", "base", "--export", "blocked.json"][..],
        &[
            "audit",
            "--all",
            "--only",
            "base",
            "--export",
            "blocked.json",
        ],
        &["audit", "--all", "--scheduled", "--export", "blocked.json"],
    ] {
        let blocked = run(args);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(text(&blocked.stderr).contains(error));
        assert!(!dir.0.join("blocked.json").exists());
    }
    let check = run(&["app", "check", "--all", "--show-settings-pin", "--json"]);
    assert_eq!(check.status.code(), Some(3));
    let result: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(result["blocked_at"], "inputs");
    assert_eq!(result.get("settings_pin"), Some(&Value::Null));

    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    fs::write(
        dir.0.join("seatwise.d/desk.toml"),
        addon.replace(
            &format!("csv='desk.csv'\nas_of='{day}'"),
            "inbox='incoming'",
        ),
    )
    .unwrap();
    let day = day.to_string();
    let refused = run(&[
        "app", "deliver", "desk", "--csv", "desk.csv", "--as-of", &day,
    ]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(text(&refused.stderr).contains(&format!("{diagnostic} --csv")));
    let diagnostic = run(&[
        "app",
        "ownership",
        "desk",
        diagnostic,
        "--csv",
        "desk.csv",
        "--as-of",
        &day,
        "--json",
    ]);
    assert_eq!(diagnostic.status.code(), Some(3));
    let result: Value = serde_json::from_slice(&diagnostic.stdout).unwrap();
    assert_eq!(result["counts"]["unexpected"], 1);
    assert_eq!(result["reconciled"], false);
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);

    let daily = dir.0.join("daily");
    fs::create_dir(&daily).unwrap();
    let file = daily.join(format!("assignments-{day}.json"));
    let folder = dir.0.join("directory").join(&day);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("roles.csv"), &roles).unwrap();
    fs::write(
        dir.0.join("seatwise.d/desk.toml"),
        addon
            .replace("report='users.json'", "report_inbox='daily'")
            .replace(
                &format!("csv='desk.csv'\nas_of='{day}'"),
                "inbox='incoming'\ngrant_inbox='directory'",
            ),
    )
    .unwrap();
    let check = run(&["app", "check", "desk", "--json"]);
    assert!(check.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&check.stdout).unwrap()["report_inbox"],
        true
    );
    assert!(!text(&check.stdout).contains("daily"));
    let deliver = || {
        run(&[
            "app", "deliver", "desk", "--csv", "desk.csv", "--as-of", &day,
        ])
    };
    fs::write(&file, &original).unwrap();
    assert!(!deliver().status.success());
    fs::remove_file(&file).unwrap();
    fs::write(folder.join("members.csv"), &members).unwrap();
    fs::write(daily.join("assignments-2000-01-01.json"), &original).unwrap();
    assert!(!deliver().status.success());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("assignments-2000-01-01.json", &file).unwrap();
        assert!(!deliver().status.success());
        fs::remove_file(&file).unwrap();
    }
    fs::write(&file, &original).unwrap();
    #[cfg(unix)]
    {
        fs::rename(&daily, dir.0.join("archive")).unwrap();
        std::os::unix::fs::symlink("archive", &daily).unwrap();
        assert!(!deliver().status.success());
        fs::remove_file(&daily).unwrap();
        fs::rename(dir.0.join("archive"), &daily).unwrap();
    }
    assert!(deliver().status.success());
    assert!(run(&["audit", "--app", "base"]).status.success());
    fs::remove_file(folder.join("members.csv")).unwrap();
    assert!(!run(&["audit", "--app", "base"]).status.success());
    fs::write(folder.join("members.csv"), &members).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(!run(&["audit", "--app", "base"]).status.success());
    assert_eq!(
        run(&["app", "check", "--all", "--json"]).status.code(),
        Some(3)
    );
}

#[test]
fn linked_addons_protect_base_seats_even_outside_the_selected_portfolio() {
    let dir = mapped_workspace("linked");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let profile = dir.0.join("seatwise.d/training.toml");
    let base = format!(
        "version=1\napplication='microsoft-365'\nworkspace='suite'\naccount='tenant-1'\n\
         csv='suite.csv'\nas_of='{today}'\n[policy.licenses]\n\
         pro={{inactive='downgrade',target='basic'}}\nbasic={{inactive='keep'}}\n\
         [contract]\nmodel='per_assignment'\ncurrency='USD'\n\
         tiers.pro={{monthly_cents=3000}}\ntiers.basic={{monthly_cents=1000}}\n\
         [required_by.assistant]\napplication='microsoft-365-copilot'\nworkspace='ai'\n\
         license='copilot'\nbase='pro'\n"
    );
    fs::write(&profile, &base).unwrap();
    let linked = dir.0.join("seatwise.d/assistant.toml");
    let addon = format!(
        "version=1\napplication='microsoft-365-copilot'\nworkspace='ai'\naccount='tenant-1'\n\
         csv='extra.csv'\nas_of='{today}'\n[policy.licenses]\ncopilot={{inactive='remove_addon'}}\n"
    );
    fs::write(&linked, &addon).unwrap();
    let header = "account,user_id,email,license,protected,assigned_on,last_active\n";
    let seats = format!(
        "{header}tenant-1,u1,lee@example.com,pro,false,2020-01-01,2021-01-01\n\
        tenant-1,u2,jo@example.com,pro,false,2020-01-01,2021-01-01\n"
    );
    fs::write(dir.0.join("suite.csv"), &seats).unwrap();
    let extra =
        format!("{header}tenant-1,u1,LEE@example.com,copilot,false,2020-01-01,2021-01-01\n");
    let path = dir.0.join("extra.csv");
    let audit = || {
        run(&[
            "audit",
            "--all",
            "--only",
            "training",
            "--report-details",
            "records",
            "--export",
            "linked.json",
        ])
    };
    assert!(!audit().status.success());
    fs::File::create(&path)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let oversized = run(&["audit", "--app", "training", "--export", "linked.json"]);
    assert_eq!(oversized.status.code(), Some(1));
    assert!(
        text(&oversized.stderr).contains("64 MiB"),
        "{}",
        text(&oversized.stderr)
    );
    assert!(!dir.0.join("linked.json").exists());
    for invalid in [
        extra.replace("u1", "u2"),
        extra.replace("LEE@", "missing@"),
        extra.replace("copilot", "different"),
        extra.replace("tenant-1", "tenant-2"),
        extra.replace("u1", ""),
        header.to_owned(),
    ] {
        fs::write(&path, invalid).unwrap();
        let bad = audit();
        assert!(!bad.status.success() && !text(&bad.stderr).contains('@'));
        assert!(!dir.0.join("linked.json").exists());
    }
    fs::write(&path, &extra).unwrap();
    for invalid in [
        addon.replace("tenant-1", "tenant-2"),
        addon.replace("'ai'", "'other'"),
        addon.replace(&today.to_string(), "2020-01-01"),
        addon.replace("microsoft-365-copilot", "custom"),
    ] {
        fs::write(&linked, invalid).unwrap();
        assert!(!audit().status.success());
    }
    fs::write(&linked, &addon).unwrap();
    let roster = |key: &str| {
        let output = run(&[
            "app",
            "check",
            "--all",
            "--show-mapped-pin",
            "--show-roster-pin",
            key,
            "--json",
        ]);
        assert!(output.status.success(), "{}", text(&output.stdout));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let assistant = roster("assistant");
    let pin = assistant["roster_pin"].as_str().unwrap();
    let suite = roster("training");
    assert_ne!(suite["roster_pin"], pin);
    assert_ne!(suite["mapped_pin"], pin);
    assert_eq!(suite["mapped_pin"], assistant["mapped_pin"]);
    let pinned = format!("scheduled_roster_sha256='{pin}'\n{addon}");
    let metered = format!(
        "usage='separate.csv'\n{pinned}\n[contract]\nmodel='per_assignment'\ncurrency='USD'\n\
         tiers.copilot.monthly_cents=1000\nmeters.calls={{basis='consumption',included=20,block_size=5,block_cents=70}}"
    );
    fs::write(&linked, &metered).unwrap();
    fs::write(dir.0.join("offer.toml"), "[contract]\nmodel='per_assignment'\ncurrency='USD'\ntiers.pro.monthly_cents=2500\ntiers.basic.monthly_cents=500").unwrap();
    let compare = || {
        run(&[
            "contracts",
            "compare",
            "training",
            "--terms",
            "offer.toml",
            "--json",
        ])
    };
    let quote: serde_json::Value = serde_json::from_slice(&compare().stdout).unwrap();
    assert_eq!(quote["invoice_profiles"], serde_json::json!(["training"]));
    assert_eq!(quote["proposed"]["cost"]["monthly_cents"], 5000);
    assert_eq!(quote["proposed"]["audited"], 2);
    assert_eq!(quote["proposed"]["reviews"], 1);
    assert_eq!(quote["proposed"]["changes"], 1);
    let rates = &metered[metered.find("[contract]").unwrap()..];
    fs::write(dir.0.join("addon.toml"), rates).unwrap();
    let missing = run(&[
        "contracts",
        "compare",
        "assistant",
        "--terms",
        "addon.toml",
        "--json",
    ]);
    assert!(!missing.status.success() && missing.stdout.is_empty());
    assert!(text(&missing.stderr).contains("metered usage statement"));
    fs::write(&linked, &pinned).unwrap();
    fs::write(&path, extra.replace("u1,LEE@", "u2,jo@")).unwrap();
    let refused = compare();
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    let blocked = run(&[
        "app",
        "check",
        "--all",
        "--show-roster-pin",
        "training",
        "--json",
    ]);
    assert_eq!(blocked.status.code(), Some(3));
    let diagnostic: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(diagnostic["profiles"]["assistant"], "roster_mismatch");
    assert_eq!(diagnostic["blocked_at"], "assignments");
    assert_eq!(diagnostic.get("roster_pin"), Some(&serde_json::Value::Null));
    for scope in [&["--app", "training"][..], &["--all", "--only", "training"]] {
        let job = run(&[
            &["audit"][..],
            scope,
            &["--scheduled", "--export", "blocked.json"],
        ]
        .concat());
        assert_eq!(job.status.code(), Some(1));
        assert!(text(&job.stderr).contains("saved roster pin mismatch"));
        assert!(job.stdout.is_empty() && !dir.0.join("blocked.json").exists());
    }
    fs::write(&path, &extra).unwrap();
    fs::write(&linked, &addon).unwrap();
    let start = run(&["app", "roster", "training", "--out", "starter.csv"]);
    assert!(start.status.success(), "{}", text(&start.stderr));
    assert!(
        fs::read_to_string(dir.0.join("starter.csv"))
            .unwrap()
            .contains("user_id")
    );
    let result = audit();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data = fs::read_to_string(dir.0.join("linked.json")).unwrap();
    assert!(!data.contains('@') && !data.contains("tenant-1"));
    let report: serde_json::Value = serde_json::from_str(&data).unwrap();
    let entry = &report["reports"]["training"];
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/training.toml",
            "seatwise.d/assistant.toml",
            "suite.csv",
            "extra.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let complete = saved.decision_template(today).unwrap();
    let portfolio: serde_json::Value = serde_json::from_slice(&complete.audit_json).unwrap();
    assert_eq!(
        portfolio["reports"]["training"]["review_id"],
        entry["review_id"]
    );
    assert_eq!(complete.sheet.items().len(), 2);
    assert_eq!(report["totals"]["audited"], 2);
    assert_eq!(entry["summary"]["changes"], 1);
    assert_eq!(
        entry["summary"]["billing"]["next_month_savings_cents"],
        2000
    );
    assert!(
        entry["records"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("linked add-on")
    );
    assert!(entry["records"][0]["target"].is_null());
    let review = |record: &str| {
        run(&[
            "review",
            "--app",
            "training",
            "--from",
            "linked.json",
            "--record",
            record,
            "--preview",
        ])
    };
    assert!(!review("2").status.success());
    let allowed = review("3");
    assert!(allowed.status.success(), "{}", text(&allowed.stderr));
    let work = run(&[
        "review",
        "--app",
        "training",
        "--from",
        "linked.json",
        "--record",
        "3",
        "--export",
        "queue.json",
    ]);
    assert!(work.status.success(), "{}", text(&work.stderr));
    let verify = || {
        run(&[
            "verify",
            "--app",
            "training",
            "--before",
            "suite.csv",
            "--worklist",
            "queue.json",
            "--as-of",
            &today.to_string(),
            "--template",
            "--export",
            "observations.csv",
        ])
    };
    fs::write(&path, extra.replace("2021-01-01", "2021-01-02")).unwrap();
    let drift = review("3");
    assert!(!drift.status.success() && text(&drift.stderr).contains("review mismatch"));
    let mismatch = verify();
    assert!(
        !mismatch.status.success() && text(&mismatch.stderr).contains("worklist does not match")
    );
    let snapshot = run(&[
        "snapshot",
        "--app",
        "training",
        "--worklist",
        "queue.json",
        "--export",
        "base.assignments.json",
    ]);
    assert!(text(&snapshot.stderr).contains("worklist does not match"));
    assert!(!dir.0.join("base.assignments.json").exists());
    assert!(!dir.0.join("observations.csv").exists());
    fs::write(&path, &extra).unwrap();
    let restored = verify();
    assert!(restored.status.success(), "{}", text(&restored.stderr));
    let scheduled = run(&[
        "audit",
        "--app",
        "training",
        "--scheduled",
        "--export",
        "daily.json",
    ]);
    assert_eq!(
        scheduled.status.code(),
        Some(3),
        "{}",
        text(&scheduled.stderr)
    );
    assert!(text(&scheduled.stdout).contains("proposals: 1 | reviews: 1"));

    let all = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "both.json",
    ]);
    assert!(all.status.success(), "{}", text(&all.stderr));
    let bundle = run(&[
        "review",
        "--all",
        "--from",
        "both.json",
        "--select",
        "training:3,assistant:2",
        "--export",
        "both-queue.json",
    ]);
    assert!(bundle.status.success(), "{}", text(&bundle.stderr));
    let before = dir.0.join("before");
    fs::create_dir(&before).unwrap();
    fs::write(before.join("training.csv"), &seats).unwrap();
    fs::write(
        before.join("assistant.csv"),
        extra.replace("2021-01-01", "2021-01-02"),
    )
    .unwrap();
    let templates = || {
        run(&[
            "verify",
            "--all",
            "--worklist",
            "both-queue.json",
            "--before",
            "before",
            "--as-of",
            &today.to_string(),
            "--template",
            "--export",
            "pending",
        ])
    };
    assert!(!templates().status.success());
    assert!(!dir.0.join("pending").exists());
    fs::write(before.join("assistant.csv"), &extra).unwrap();
    // A later delivery must not replace the original roster in either side of the link.
    fs::write(&path, extra.replace("2021-01-01", "2021-01-02")).unwrap();
    let result = templates();
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(dir.0.join("pending/training.csv").is_file());
    assert!(dir.0.join("pending/assistant.csv").is_file());
}

fn middleware_simulation(label: &str) -> (Workspace, jiff::civil::Date, serde_json::Value) {
    use serde_json::json;

    let dir = Workspace::new(label);
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let day = today.to_string();
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir(&profiles).unwrap();
    fs::write(profiles.join("ops.toml"), format!(
        "version=1\napplication='custom'\nworkspace='ops'\naccount='orgA'\n\
        grants={{bound='rules.csv'}}\ncsv='roster.csv'\nas_of='{day}'\n\
        [policy]\nowner='middleware'\ncoverage_days=180\n\
        licenses.pro.inactive='downgrade'\nlicenses.pro.target='basic'\nlicenses.basic.inactive='keep'"
    )).unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "account,user_id,email,license,assigned_on,protected,last_active\n\
        orgA,app-1,lee@example.com,pro,2020-01-01,false,2020-03-01\n\
        orgA,app-2,jo@example.com,pro,2020-01-01,true,2020-03-01\n",
    )
    .unwrap();
    let grants = format!(
        "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        {day},custom,ops,orgA,app-1,lee@example.com,pro,middleware,middleware,flowA,rule1\n\
        {day},custom,ops,orgA,app-2,jo@example.com,pro,middleware,middleware,flowA,rule2\n"
    );
    let rules = dir.0.join("rules.csv");
    fs::write(&rules, &grants).unwrap();
    for command in [
        vec![
            "audit",
            "--app",
            "ops",
            "--report-details",
            "records",
            "--export",
            "audit.json",
        ],
        vec![
            "review",
            "--app",
            "ops",
            "--from",
            "audit.json",
            "--record",
            "2",
            "--middleware",
            "--export",
            "review.json",
        ],
    ] {
        let result = run(&command);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let review = fs::read(dir.0.join("review.json")).unwrap();
    let response = json!({
        "kind":"middleware_dry_run","version":1,"worklist_sha256":sha256(&review),
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA",
        "as_of":day,"complete":true,"effects":[{"user_id":"app-1","grant_id":"rule1",
            "license":"pro","action":"downgrade","target":"basic","access_active":true,"admin":false}]
    });
    (dir, today, response)
}

#[test]
fn middleware_grants_and_application_outcomes_must_both_match() {
    use seatwise::apps::verification::Replay;
    use serde_json::{Value, json};
    let (dir, today, simulation) = middleware_simulation("workflow-observations");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = today.to_string();
    let save = |path: &str, value: &Value| {
        let bytes = serde_json::to_vec(value).unwrap();
        fs::write(dir.0.join(path), &bytes).unwrap();
        sha256(&bytes)
    };
    let dry_pin = save("dry.json", &simulation);
    let captured = run(&[
        "snapshot",
        "--app",
        "ops",
        "--worklist",
        "review.json",
        "--dry-run",
        "dry.json",
        "--dry-run-sha256",
        &dry_pin,
        "--export",
        "before.json",
    ]);
    assert!(captured.status.success(), "{}", text(&captured.stderr));
    let read = |name: &str| fs::read(dir.0.join(name)).unwrap();
    let snapshot = read("before.json");
    let pin = sha256(&snapshot);
    let request = read("review.json");
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("retired")).unwrap();
    let effective = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,{day},app-1,lee@example.com,pro,false,true,false\n\
        custom,ops,orgA,{day},app-1,lee@example.com,basic,true,true,false\n\
        custom,ops,orgA,{day},app-2,jo@example.com,pro,true,true,false\n"
    );
    let verify = |csv: &str, name: &str, whole| {
        fs::write(dir.0.join("effective.csv"), csv).unwrap();
        let mut args = vec![
            "verify",
            "--app",
            "ops",
            "--worklist",
            "review.json",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            &pin,
            "--as-of",
            &day,
            "--observed",
            "effective.csv",
            "--export",
            name,
        ];
        if whole {
            args.push("--whole-inventory");
        }
        let output = run(&args);
        assert!(
            matches!(output.status.code(), Some(0 | 3)),
            "{}",
            text(&output.stderr)
        );
        sha256(&read(name))
    };
    let history = |receipt: &str, digest: &str, extra: &[&str]| {
        let mut args = vec![
            "app",
            "replay",
            "--worklist",
            "review.json",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            &pin,
            "--receipt",
            receipt,
            "--receipt-sha256",
            digest,
            "--observed",
            "effective.csv",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let receipt = verify(&effective, "checked.json", true);
    let row = json!({
        "user_id":"app-1","grant_id":"rule1","license":"pro","source_grants":[],
        "target":"basic","target_grants":["rule-basic"],"identity_active":true,
        "access_active":true,"admin":false,"dedicated":true
    });
    let mut grants = json!({
        "kind":"middleware_observations","version":1,"receipt_sha256":receipt,
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA",
        "as_of":day,"complete":true,"observations":[row]
    });
    let actual = save("actual.json", &grants);
    let check = |receipt_name: &str, digest: &str, actual_pin: &str| {
        history(
            receipt_name,
            digest,
            &[
                "--middleware-observed",
                "actual.json",
                "--middleware-sha256",
                actual_pin,
                "--json",
            ],
        )
    };
    let result = check("checked.json", &receipt, &actual);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let result_json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result_json["version"], 2);
    assert_eq!(result_json["exact_match"], true);
    assert_eq!(result_json["effective"]["matched"], 2);
    assert_eq!(
        result_json["middleware"],
        json!({"matched":1,"differs":0,"incomplete":0,"unexpected":0})
    );
    let plain = history(
        "checked.json",
        &receipt,
        &[
            "--middleware-observed",
            "actual.json",
            "--middleware-sha256",
            &actual,
        ],
    );
    assert!(text(&plain.stdout).contains("Middleware grants: 1 matched"));
    for private in [
        "ops", "app-1", "orgA", "rule", "flowA", "@", &actual, &receipt, &pin,
    ] {
        assert!(!text(&result.stdout).contains(private) && !text(&plain.stdout).contains(private));
    }
    for args in [
        ["--middleware-observed", "actual.json"],
        ["--middleware-sha256", &actual],
    ] {
        assert_eq!(
            history("checked.json", &receipt, &args).status.code(),
            Some(2)
        );
    }
    let wrong = check("checked.json", &receipt, &dry_pin);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(wrong.stdout.is_empty());

    let replay = Replay::parse_pinned(
        &snapshot,
        &pin,
        &request,
        &read("checked.json"),
        &receipt,
        today,
    )
    .unwrap();
    let compare = |json: &str| {
        replay.check_with_middleware(
            effective.as_bytes(),
            json.as_bytes(),
            &sha256(json.as_bytes()),
        )
    };
    for (field, replacement) in [
        ("grant_id", json!("different")),
        ("source_grants", json!(["rule1"])),
        ("target", Value::Null),
        ("target", json!("other")),
        ("target_grants", json!([])),
        ("target_grants", json!(["RULE1"])),
        ("target_grants", json!(["rule-basic", "other"])),
        ("access_active", json!(false)),
        ("identity_active", json!(false)),
        ("admin", json!(true)),
        ("dedicated", json!(false)),
    ] {
        let mut changed = grants.clone();
        changed["observations"][0][field] = replacement;
        let summary = compare(&changed.to_string()).unwrap();
        assert_eq!(summary.effective.needs_review, 0);
        assert_eq!(summary.middleware.differs, 1, "{field}");
        assert!(!summary.exact_match());
    }
    let mut changed = grants.clone();
    changed["observations"][0]["user_id"] = json!("app-2");
    let summary = compare(&changed.to_string()).unwrap();
    assert_eq!(
        (summary.middleware.incomplete, summary.middleware.unexpected),
        (1, 1)
    );
    changed["observations"]
        .as_array_mut()
        .unwrap()
        .push(row.clone());
    let summary = compare(&changed.to_string()).unwrap();
    assert_eq!(
        (summary.middleware.matched, summary.middleware.unexpected),
        (1, 1)
    );
    assert!(!summary.exact_match());
    for (field, replacement) in [
        ("application", json!("slack")),
        ("workspace", json!("other")),
        ("account", json!("orga")),
        ("authority_id", json!("flowB")),
        ("as_of", json!("2020-01-01")),
        ("receipt_sha256", json!(pin)),
        ("complete", json!(false)),
        ("observations", json!([row, row])),
        (
            "observations",
            json!([[
                "app-1",
                "rule1",
                "pro",
                [],
                "basic",
                ["rule-basic"],
                true,
                true,
                false,
                true
            ]]),
        ),
    ] {
        let mut invalid = grants.clone();
        invalid[field] = replacement;
        assert!(compare(&invalid.to_string()).is_err(), "{field}");
    }
    let original = grants.to_string();
    for invalid in [
        original.replace("\"target\":\"basic\",", ""),
        original.replace("\"source_grants\":[]", "\"source_grants\":null"),
        original.replace("\"admin\":false", "\"admin\":true,\"admin\":false"),
        original.replace("\"rule-basic\"", "\"rule-basic\",\"RULE-basic\""),
        original.replace("\"admin\":false", "\"admin\":false,\"extra\":true"),
    ] {
        assert_ne!(invalid, original);
        assert!(compare(&invalid).is_err());
    }
    let mut stale = grants.clone();
    stale["observations"][0]["source_grants"] = json!(["rule1"]);
    let output = check("checked.json", &receipt, &save("actual.json", &stale));
    assert_eq!(output.status.code(), Some(3));
    let verdict: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(verdict["exact_match"], false);
    assert_eq!(verdict["effective"]["matched"], 2);
    assert_eq!(verdict["middleware"]["differs"], 1);

    let selected = verify(&effective, "selected.json", false);
    grants["receipt_sha256"] = json!(selected);
    let refused = check("selected.json", &selected, &save("actual.json", &grants));
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    let lost = effective.replace("jo@example.com,pro,true", "jo@example.com,pro,false");
    let failed = verify(&lost, "lost.json", true);
    grants["receipt_sha256"] = json!(failed);
    let result = check("lost.json", &failed, &save("actual.json", &grants));
    assert_eq!(result.status.code(), Some(3));
    let verdict: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(verdict["exact_match"], false);
    assert_eq!(verdict["middleware"]["matched"], 1);
    assert_eq!(
        verdict["effective"]["applications"]["custom"]["unselected"]["differs"],
        1
    );
    let changed = check("checked.json", &receipt, &save("actual.json", &stale));
    assert_eq!(changed.status.code(), Some(1));
    assert!(changed.stdout.is_empty());
}

#[test]
fn middleware_snapshot_requires_pinned_exact_effects_and_preserves_the_original_subject() {
    use serde_json::json;
    let (dir, today, response) = middleware_simulation("middleware-snapshot");
    let day = today.to_string();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let profiles = dir.0.join("seatwise.d");
    let rules = dir.0.join("rules.csv");
    let grants = fs::read_to_string(&rules).unwrap();
    let simulation = dir.0.join("effects.json");
    let snapshot = dir.0.join("before.json");
    let capture = |extra: &[&str]| {
        let mut args = vec![
            "snapshot",
            "--app",
            "ops",
            "--worklist",
            "review.json",
            "--export",
            "before.json",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let replay = |report: &serde_json::Value, pin: &str| {
        fs::write(&simulation, report.to_string()).unwrap();
        capture(&["--dry-run", "effects.json", "--dry-run-sha256", pin])
    };
    let pin = sha256(response.to_string().as_bytes());
    assert_eq!(capture(&[]).status.code(), Some(1));
    assert_eq!(
        capture(&["--dry-run", "effects.json"]).status.code(),
        Some(2)
    );
    assert_eq!(replay(&response, &"0".repeat(64)).status.code(), Some(1));
    let mut admin = response.clone();
    admin["effects"][0]["admin"] = json!(true);
    let mut missing = response.clone();
    missing["effects"] = json!([]);
    let mut stale = response.clone();
    stale["as_of"] = json!(today.yesterday().unwrap().to_string());
    for altered in [admin, missing, stale] {
        assert_eq!(
            replay(&altered, &sha256(altered.to_string().as_bytes()))
                .status
                .code(),
            Some(1)
        );
    }
    fs::write(&rules, grants.replace("rule2", "other-rule")).unwrap();
    assert_eq!(replay(&response, &pin).status.code(), Some(1));
    assert!(!snapshot.exists());
    fs::write(&rules, grants).unwrap();
    let result = replay(&response, &pin);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let bytes = fs::read(&snapshot).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["kind"], "middleware_assignment_snapshot");
    assert_eq!(saved["dry_run_sha256"], pin);
    assert!(text(&result.stdout).contains(&sha256(&bytes)));
    assert!(!text(&bytes).contains('@') && !text(&bytes).contains("rule1"));
    fs::rename(profiles, dir.0.join("retired")).unwrap();
    for path in [rules, simulation, dir.0.join("roster.csv")] {
        fs::remove_file(path).unwrap();
    }
    let check = |data: &[u8], args: &[&str]| {
        fs::write(&snapshot, data).unwrap();
        let digest = sha256(data);
        let mut options = vec![
            "verify",
            "--app",
            "ops",
            "--worklist",
            "review.json",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            &digest,
            "--as-of",
            &day,
            "--whole-inventory",
        ];
        options.extend_from_slice(args);
        run(&options)
    };
    let template = ["--template", "--export", "blank.csv"];
    let swapped = text(&bytes).replace("\"app-1\":", "\"app-0\":");
    assert_eq!(check(swapped.as_bytes(), &template).status.code(), Some(1));
    assert!(!dir.0.join("blank.csv").exists());
    assert!(check(&bytes, &template).status.success());
    let blank = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    assert!(blank.contains("app-1,,basic,,,") && blank.contains("app-2,,pro,,,"));
    fs::write(dir.0.join("observed.csv"), format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,{day},app-1,lee@example.com,pro,false,true,false\n\
        custom,ops,orgA,{day},app-1,lee@example.com,basic,true,true,false\n\
        custom,ops,orgA,{day},app-2,jo@example.com,pro,false,true,false\n"
    )).unwrap();
    let result = check(
        &bytes,
        &["--observed", "observed.csv", "--export", "receipt.json"],
    );
    assert_eq!(result.status.code(), Some(3), "{}", text(&result.stderr));
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["version"], 4);
    assert_eq!(receipt["dry_run_sha256"], pin);
    assert_eq!(receipt["snapshot_sha256"], sha256(&bytes));
    assert_eq!(receipt["records"], json!({"2":"matches","3":"differs"}));
    assert_eq!(receipt["selected_records"], json!([2]));
    assert!(!receipt.to_string().contains("app-"));
    use seatwise::apps::verification::{Coverage, Snapshot};
    let replay = Snapshot::parse_pinned(
        &bytes,
        &sha256(&bytes),
        &fs::read(dir.0.join("review.json")).unwrap(),
        Some("ops"),
        today,
        today,
    )
    .unwrap();
    let whole = Coverage::WholeInventory;
    assert_eq!(replay.templates(whole).unwrap()["ops"], blank.as_bytes());
    let csv = fs::read(dir.0.join("observed.csv")).unwrap();
    let result = replay
        .compare(&[("ops", csv.as_slice())].into(), whole)
        .unwrap();
    assert_eq!(result.receipt, receipt);
}

#[test]
fn middleware_request_uses_only_accepted_records_and_requires_the_private_audit() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    let (dir, today, _) = middleware_simulation("middleware-request");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| fs::read(dir.0.join(name)).unwrap();
    let save = |name: &str, data: &[u8]| fs::write(dir.0.join(name), data).unwrap();
    let roster = format!(
        "{}orgA,app-3,ren@example.com,pro,2020-01-01,false,2020-03-01\n",
        text(&read("roster.csv"))
    );
    let grants = format!(
        "{}{today},custom,ops,orgA,app-3,ren@example.com,pro,middleware,middleware,flowA,rule3\n",
        text(&read("rules.csv"))
    );
    save("roster.csv", roster.as_bytes());
    save("rules.csv", grants.as_bytes());
    for args in [
        vec![
            "audit",
            "--app",
            "ops",
            "--report-details",
            "records",
            "--export",
            "records.json",
        ],
        vec![
            "audit",
            "--all",
            "--report-details",
            "proposals",
            "--export",
            "proposals.json",
        ],
        vec![
            "review",
            "--all",
            "--from",
            "proposals.json",
            "--decision-template",
            "--export",
            "pending.json",
        ],
        vec![
            "review",
            "--app",
            "ops",
            "--from",
            "records.json",
            "--record",
            "4",
            "--middleware",
            "--export",
            "expected.json",
        ],
    ] {
        let result = run(&args);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let export = |records: &str, extra: &[&str]| {
        let mut args = vec![
            "review",
            "--all",
            "--from",
            "proposals.json",
            "--decisions",
            "reply.json",
            "--middleware-records",
            records,
            "--export",
            "request.json",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let pending = read("pending.json");
    save("reply.json", &pending);
    assert_eq!(export("records.json", &[]).status.code(), Some(2));
    assert_eq!(
        export("records.json", &["--sheet-sha256", &sha256(&pending)])
            .status
            .code(),
        Some(1)
    );
    let mut sheet = DecisionSheet::parse(&pending).unwrap();
    sheet
        .record("ops", 2, Decision::Declined, Some("case-2"))
        .unwrap();
    sheet
        .record("ops", 4, Decision::Accepted, Some("case-4"))
        .unwrap();
    let (reply, pin) = sheet.export().unwrap();
    save("reply.json", &reply);
    let pinned = ["--sheet-sha256", &pin];
    assert_eq!(
        export("records.json", &["--sheet-sha256", &sha256(&pending)])
            .status
            .code(),
        Some(1)
    );
    for flag in [
        "--include-access-loss",
        "--emails",
        "--preview",
        "--middleware",
    ] {
        assert_eq!(
            export("records.json", &["--sheet-sha256", &pin, flag])
                .status
                .code(),
            Some(2)
        );
    }
    let altered = text(&read("records.json")).replacen("2020-03-01", "2020-02-01", 1);
    save("altered.json", altered.as_bytes());
    let inputs = review_inputs(&dir, ["seatwise.d/ops.toml", "roster.csv", "rules.csv"]);
    let workspace = seatwise::apps::portfolio::Workspace::from_files(
        inputs.iter().map(|(key, b)| (*key, b.as_slice())),
    )
    .unwrap();
    let proposals = read("proposals.json");
    let records = workspace.records_audit(today, "ops").unwrap();
    assert_eq!(records, read("records.json"));
    assert!(!text(&records).contains('@'));
    let prepare = |sheet: &[u8], digest: &str, evidence: &[u8]| {
        workspace.middleware_request(today, &proposals, sheet, digest, evidence)
    };
    assert!(prepare(&pending, &sha256(&pending), &records).is_err());
    assert!(prepare(&reply, &sha256(&pending), &records).is_err());
    assert!(prepare(&reply, &pin, &[records.as_slice(), b"\n"].concat()).is_err());
    for invalid in [
        "audit.json",
        "proposals.json",
        "pending.json",
        "altered.json",
    ] {
        assert!(prepare(&reply, &pin, &read(invalid)).is_err());
        let result = export(invalid, &pinned);
        assert_eq!(result.status.code(), Some(1), "{invalid}");
        assert!(result.stdout.is_empty());
    }
    save("rules.csv", grants.replace("rule2", "other").as_bytes());
    assert_eq!(export("records.json", &pinned).status.code(), Some(1));
    assert!(!dir.0.join("request.json").exists());
    save("rules.csv", grants.as_bytes());
    let result = export("records.json", &pinned);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(read("request.json"), read("expected.json"));
    let (bytes, digest) = prepare(&reply, &pin.to_ascii_uppercase(), &records).unwrap();
    assert_eq!(bytes, read("expected.json"));
    assert_eq!(digest, sha256(&bytes));
    let request = text(&read("request.json"));
    for value in ["app-1", "app-2", "rule1", "rule2", "case-", "@"] {
        assert!(!request.contains(value));
    }
    for value in ["app-", "rule3", "flowA", "case-", "@"] {
        assert!(!text(&result.stdout).contains(value));
    }
}

#[test]
fn exact_middleware_effects_must_also_match_every_accepted_decision() {
    use seatwise::apps::{
        middleware::Simulation,
        portfolio::{Workspace as Offline, decisions::Decision},
        verification::{Coverage, Snapshot},
    };
    use serde_json::{Value, json};

    let (dir, today, effects) = middleware_simulation("middleware-decisions");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| fs::read(dir.0.join(name)).unwrap();
    let other = dir.0.join("other.csv");
    let roster = "email,user_id,license,assigned_on,protected,last_active\n\
        sol@example.com,app-8,pro,2020-01-01,false,2020-03-01\n";
    fs::write(&other, roster).unwrap();
    fs::write(
        dir.0.join("seatwise.d/other.toml"),
        format!(
            "version=1\napplication='custom'\nworkspace='other'\ncsv='other.csv'\nas_of='{today}'\n\
        [policy]\ncoverage_days=180\nlicenses.pro.inactive='unassign'"
        ),
    )
    .unwrap();
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/ops.toml",
            "seatwise.d/other.toml",
            "roster.csv",
            "rules.csv",
            "other.csv",
        ],
    );
    let workspace = Offline::from_files(files.iter().map(|(key, b)| (*key, b.as_slice()))).unwrap();
    let mut request = workspace.decision_template(today).unwrap();
    fs::write(dir.0.join("proposals.json"), &request.audit_json).unwrap();
    let worklist = read("review.json");
    let records = workspace.records_audit(today, "ops").unwrap();
    assert_eq!(records, read("audit.json"));
    let prepare = |sheet: &[u8], pin: &str, records: &[u8]| {
        workspace.middleware_request(today, &request.audit_json, sheet, pin, records)
    };
    let dry_run = serde_json::to_vec(&effects).unwrap();
    let pin = sha256(&dry_run);
    fs::write(dir.0.join("effects.json"), &dry_run).unwrap();
    let export = |digest: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            "proposals.json",
            "--decisions",
            "reply.json",
            "--sheet-sha256",
            digest,
            "--middleware-records",
            "audit.json",
            "--export",
            "workflow.json",
        ])
    };
    let capture = |sheet_pin: &str, extra: &[&str]| {
        let mut args = vec![
            "snapshot",
            "--app",
            "ops",
            "--worklist",
            "review.json",
            "--dry-run",
            "effects.json",
            "--dry-run-sha256",
            &pin,
            "--from",
            "proposals.json",
            "--decisions",
            "reply.json",
            "--sheet-sha256",
            sheet_pin,
            "--export",
            "before.json",
        ];
        args.extend_from_slice(extra);
        run(&args)
    };
    let archive = |sheet: &[u8], sheet_pin: &str, simulation_pin: &str| {
        workspace.archive_middleware_decisions(
            today,
            &request.audit_json,
            sheet,
            sheet_pin,
            Simulation {
                worklist: &worklist,
                dry_run: &dry_run,
                dry_run_sha256: simulation_pin,
            },
        )
    };
    for ops in [false, true] {
        let mut wrong = workspace.decision_template(today).unwrap().sheet;
        wrong
            .record("other", 2, Decision::Accepted, Some("case-9"))
            .unwrap();
        if ops {
            wrong
                .record("ops", 2, Decision::Accepted, Some("case-8"))
                .unwrap();
        }
        let (bytes, digest) = wrong.export().unwrap();
        fs::write(dir.0.join("reply.json"), &bytes).unwrap();
        assert_eq!(capture(&digest, &[]).status.code(), Some(1));
        assert_eq!(export(&digest).status.code(), Some(1));
        assert!(prepare(&bytes, &digest, &records).is_err());
        assert!(archive(&bytes, &digest, &pin).is_err());
    }
    request
        .sheet
        .record("ops", 2, Decision::Accepted, Some("case-8"))
        .unwrap();
    request
        .sheet
        .record("other", 2, Decision::Declined, Some("case-9"))
        .unwrap();
    let (reply, sheet_pin) = request.sheet.export().unwrap();
    fs::write(dir.0.join("reply.json"), &reply).unwrap();
    assert_eq!(
        capture(&sheet_pin, &["--include-access-loss"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(capture(&pin, &[]).status.code(), Some(1));
    assert!(archive(&reply, &sheet_pin, &sheet_pin).is_err());
    let unrelated = workspace.records_audit(today, "other").unwrap();
    assert!(prepare(&reply, &sheet_pin, &unrelated).is_err());
    fs::write(&other, roster.replace("app-8", "app-7")).unwrap();
    let changed = review_inputs(&dir, files.each_ref().map(|(key, _)| *key));
    let drift = Offline::from_files(changed.iter().map(|(key, b)| (*key, b.as_slice()))).unwrap();
    assert_eq!(drift.records_audit(today, "ops").unwrap(), records);
    assert!(
        drift
            .middleware_request(today, &request.audit_json, &reply, &sheet_pin, &records)
            .is_err()
    );
    assert_eq!(capture(&sheet_pin, &[]).status.code(), Some(1));
    assert_eq!(export(&sheet_pin).status.code(), Some(1));
    assert!(!dir.0.join("workflow.json").exists());
    assert!(!dir.0.join("before.json").exists());
    fs::write(&other, roster).unwrap();
    assert!(export(&sheet_pin).status.success());
    assert_eq!(read("workflow.json"), worklist);
    let result = capture(&sheet_pin, &[]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved = read("before.json");
    let checked = archive(&reply, &sheet_pin, &pin).unwrap();
    let (private_request, digest) = prepare(&reply, &sheet_pin, &records).unwrap();
    assert_eq!(private_request, worklist);
    assert_eq!(digest, checked.worklist_sha256);
    assert_eq!(checked.snapshot_json, saved);
    assert_eq!(checked.worklist_json, worklist);
    assert_eq!(checked.portfolio.subscriptions.len(), 2);
    assert_eq!(checked.portfolio.totals.changes, 1);
    let doc: Value = serde_json::from_slice(&saved).unwrap();
    let binding = json!({"audit_sha256":sha256(&request.audit_json), "sheet_sha256":sheet_pin});
    assert_eq!(doc["version"], 2);
    assert_eq!(doc["dry_run_sha256"], pin);
    assert_eq!(doc["decisions"], binding);
    assert_eq!(doc["profiles"].as_object().unwrap().len(), 1);
    for private in ["case-", "rule1", "app-8", "@"] {
        assert!(!text(&saved).contains(private) && !text(&result.stdout).contains(private));
    }
    let parse = |bytes: &[u8]| {
        Snapshot::parse_pinned(bytes, &sha256(bytes), &worklist, Some("ops"), today, today)
    };
    let unbound = text(&saved).replace(&format!("\"dry_run_sha256\":\"{pin}\","), "");
    assert!(parse(unbound.as_bytes()).is_err());
    let observed = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,{today},app-1,lee@example.com,pro,false,true,false\n\
        custom,ops,orgA,{today},app-1,lee@example.com,basic,true,true,false\n\
        custom,ops,orgA,{today},app-2,jo@example.com,pro,true,true,false\n"
    );
    let result = parse(&saved)
        .unwrap()
        .compare(
            &[("ops", observed.as_bytes())].into(),
            Coverage::WholeInventory,
        )
        .unwrap();
    assert_eq!(result.needs_review, 0);
    assert_eq!(result.receipt["version"], 6);
    assert_eq!(result.receipt["decisions"], binding);
    assert_eq!(result.receipt["dry_run_sha256"], pin);
    assert_eq!(result.receipt["snapshot_sha256"], checked.snapshot_sha256);
    assert_eq!(result.receipt["worklist_sha256"], checked.worklist_sha256);
    let reproduce = |receipt: &[u8]| {
        seatwise::apps::verification::Replay::parse_pinned(
            &saved,
            &checked.snapshot_sha256,
            &worklist,
            receipt,
            &sha256(receipt),
            today,
        )
        .unwrap()
        .check(&[("ops", observed.as_bytes())].into())
    };
    let (bytes, _) = result.export().unwrap();
    let history = reproduce(&bytes).unwrap();
    let app = &history.applications["custom"];
    assert_eq!(app.selected.matched, 1);
    assert_eq!(app.unselected.as_ref().unwrap().matched, 1);
    for field in [
        "/dry_run_sha256",
        "/decisions/sheet_sha256",
        "/decisions/audit_sha256",
    ] {
        let mut changed = result.receipt.clone();
        *changed.pointer_mut(field).unwrap() = json!("a".repeat(64));
        assert!(reproduce(&serde_json::to_vec_pretty(&changed).unwrap()).is_err());
    }
}

#[test]
fn receiver_rechecks_dedicated_middleware_rules_without_the_sender_workspace() {
    use serde_json::json;
    let (dir, today, _) = middleware_simulation("receiver-grants");
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("retired")).unwrap();
    let day = today.to_string();
    let request_pin = sha256(&fs::read(dir.0.join("review.json")).unwrap());
    let snapshot_pin = "a".repeat(64);
    let route = json!({
        "kind":"middleware_route","version":1,"snapshot_sha256":snapshot_pin,
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA",
        "grant_id":"rule1","license":"pro","action":"downgrade","target":"basic",
        "target_grant_id":"rule-basic","dedicated":true,"preserves_access":true
    });
    let route_bytes = serde_json::to_vec(&route).unwrap();
    let route_pin = sha256(&route_bytes);
    fs::write(dir.0.join("route.json"), route_bytes).unwrap();
    let id = sha256(
        json!([
            "seatwise-middleware-v1",
            day,
            "custom",
            "orgA",
            "app-1",
            "pro"
        ])
        .to_string()
        .as_bytes(),
    );
    let submission = serde_json::to_vec_pretty(&json!({
        "kind":"middleware_submission","version":1,"request_id":id,"as_of":day,
        "user_id":"app-1","worklist_sha256":request_pin,"route_sha256":route_pin,
        "route":route,"requires_receiver_approval":true
    }))
    .unwrap();
    let name = format!("request-{id}.json");
    let pin = sha256(&submission);
    fs::write(dir.0.join(&name), submission).unwrap();
    let check = |extra: &[&str]| {
        let mut args = vec![
            "app",
            "check-submission",
            "--submission",
            &name,
            "--submission-sha256",
            &pin,
            "--worklist",
            "review.json",
            "--worklist-sha256",
            &request_pin,
            "--route",
            "route.json",
            "--route-sha256",
            &route_pin,
            "--snapshot-sha256",
            &snapshot_pin,
        ];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    assert!(check(&[]).status.success());
    for incomplete in [
        ["--current-grants", "current.csv"],
        ["--current-grants-sha256", &pin],
        ["--current-access", "access.csv"],
        ["--current-access-sha256", &pin],
    ] {
        assert_eq!(check(&incomplete).status.code(), Some(2));
    }
    let access_args = [
        "--current-access",
        "access.csv",
        "--current-access-sha256",
        &pin,
    ];
    assert_eq!(check(&access_args).status.code(), Some(2));
    let verify = |csv: &str, access: Option<&str>, expected: i32| {
        fs::write(dir.0.join("current.csv"), csv).unwrap();
        let grant_pin = sha256(csv.as_bytes());
        let mut args = vec![
            "--current-grants",
            "current.csv",
            "--current-grants-sha256",
            &grant_pin,
        ];
        let access_pin;
        if let Some(observed) = access {
            fs::write(dir.0.join("access.csv"), observed).unwrap();
            access_pin = sha256(observed.as_bytes());
            args.extend([
                "--current-access",
                "access.csv",
                "--current-access-sha256",
                &access_pin,
            ]);
        }
        let result = check(&args);
        assert_eq!(
            result.status.code(),
            Some(expected),
            "{csv}\n{}",
            text(&result.stderr)
        );
        let summary = text(&result.stdout);
        match expected {
            0 => assert!(
                summary.contains(if access.is_some() {
                    "Current grants and application observations confirm"
                } else {
                    "Current grants confirm"
                }) && summary.contains("obtain separate approval")
            ),
            3 => assert!(
                summary.contains("Stop and reconcile")
                    && !summary.contains("Submission matches")
                    && !summary.contains("Current grants confirm")
            ),
            _ => assert!(summary.is_empty()),
        }
        for private in ["@", "app-1", "rule1", "rule-basic", "orgA", "flowA", &id] {
            assert!(!summary.contains(private) && !text(&result.stderr).contains(private));
        }
    };
    let compare = |csv: &str, expected| verify(csv, None, expected);
    let base = fs::read_to_string(dir.0.join("rules.csv")).unwrap();
    let grants = format!(
        "{base}{day},custom,ops,orgA,app-3,ren@example.com,basic,middleware,middleware,flowA,rule-basic\n"
    );
    compare(&grants, 0);
    let bad_pin = check(&[
        "--current-grants",
        "current.csv",
        "--current-grants-sha256",
        &pin,
    ]);
    assert_eq!(bad_pin.status.code(), Some(1));
    assert!(bad_pin.stdout.is_empty());
    compare(&grants.replace(&day, "2001-01-01"), 1);
    compare(&base, 3);
    for changed in [
        grants.replace("orgA", "orgB"),
        grants.replace("flowA", "flowB"),
        grants.replace("rule1", "other"),
        grants.replace("rule-basic", "other"),
        grants.replace("app-1", "app-9"),
        grants.replace("app-2", "app-1"),
        grants.replace("app-3,ren", "app-1,lee"),
        grants.replace("flowA,rule-basic", "flowB,rule-basic"),
        format!(
            "{grants}{day},custom,ops,orgA,app-1,lee@example.com,pro,middleware,middleware,flowA,other\n"
        ),
        format!(
            "{grants}{day},custom,other,orgB,app-7,kit@example.com,extra,middleware,middleware,flowA,rule1\n"
        ),
        format!(
            "{grants}{day},custom,other,orgB,app-7,kit@example.com,extra,middleware,middleware,flowA,rule-basic\n"
        ),
    ] {
        compare(&changed, 3);
    }

    let header =
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n";
    let who = format!("custom,ops,orgA,{day},app-1,lee@example.com");
    let source = format!("{who},pro,true,true,false\n");
    let target = format!("{who},basic,false,true,false\n");
    let access = format!("{header}{target}{source}");
    verify(&grants, Some(&access), 0);
    let grant_pin = sha256(grants.as_bytes());
    for (extra, code) in [
        (&access_args[..2], 2),
        (&access_args[2..], 2),
        (&access_args[..], 1),
    ] {
        let mut args = vec![
            "--current-grants",
            "current.csv",
            "--current-grants-sha256",
            &grant_pin,
        ];
        args.extend_from_slice(extra);
        let output = check(&args);
        assert_eq!(output.status.code(), Some(code));
        assert!(output.stdout.is_empty());
    }
    verify(&grants.replace("rule1", "other"), Some(&access), 3);
    for differing in [
        format!("{header}{source}"),
        format!("{header}{target}"),
        access.replace("pro,true", "pro,false"),
        access.replace("basic,false", "basic,true"),
        access.replace("pro,true,true", "pro,true,false"),
        access.replace("basic,false,true,false", "basic,false,true,true"),
        format!("{access}{who},extra,true,true,false\n"),
    ] {
        verify(&grants, Some(&differing), 3);
    }
    for invalid in [
        access.replace("orgA", "orgB"),
        access.replace("app-1", "app-2"),
        access.replace("lee@", "kit@"),
        access.replace(&day, "2001-01-01"),
        format!("{access}{source}"),
        format!("{access}{}", source.replace("app-1", "app-2")),
    ] {
        verify(&grants, Some(&invalid), 1);
    }
    let multiple = format!(
        "{grants}{day},custom,ops,orgA,app-1,lee@example.com,extra,middleware,middleware,flowA,rule-extra\n"
    );
    verify(&multiple, Some(&access), 3);
    verify(
        &multiple,
        Some(&format!("{access}{who},extra,true,true,false\n")),
        0,
    );
}

#[test]
fn middleware_submission_needs_closed_decisions_and_the_exact_dedicated_rule() {
    use seatwise::apps::{
        middleware::Simulation,
        portfolio::{Workspace as Offline, decisions::Decision},
        verification::{Coverage, Replay, Snapshot},
    };
    use serde_json::{Value, json};

    let (dir, today, mut effects) = middleware_simulation("middleware-queue");
    let write = |file: &str, bytes: &[u8]| fs::write(dir.0.join(file), bytes).unwrap();
    let read = |file: &str| fs::read(dir.0.join(file)).unwrap();
    let roster = format!(
        "{}orgA,app-3,ren@example.com,basic,2020-01-01,false,2020-03-01\n",
        text(&read("roster.csv")).replace("true", "false")
    );
    let grants = format!(
        "{}{today},custom,ops,orgA,app-3,ren@example.com,basic,middleware,middleware,flowA,rule-basic\n",
        text(&read("rules.csv"))
    );
    write("roster.csv", roster.as_bytes());
    write("rules.csv", grants.as_bytes());
    let files = review_inputs(&dir, ["seatwise.d/ops.toml", "roster.csv", "rules.csv"]);
    let workspace =
        Offline::from_files(files.iter().map(|(key, data)| (*key, data.as_slice()))).unwrap();
    let mut review = workspace.decision_template(today).unwrap();
    write("all.json", &review.audit_json);
    review
        .sheet
        .record("ops", 2, Decision::Accepted, Some("case-1"))
        .unwrap();
    let (pending, pending_pin) = review.sheet.export().unwrap();
    let (request, request_pin) = workspace
        .middleware_request(
            today,
            &review.audit_json,
            &pending,
            &pending_pin,
            &workspace.records_audit(today, "ops").unwrap(),
        )
        .unwrap();
    write("request.json", &request);
    effects["worklist_sha256"] = json!(request_pin);
    let dry_run = serde_json::to_vec(&effects).unwrap();
    write("dry.json", &dry_run);
    let outbox = dir.0.join("queue");
    fs::create_dir(&outbox).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&outbox, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let archive = |response: &[u8], pin: &str| {
        write("sheet.json", response);
        let saved = workspace
            .archive_middleware_decisions(
                today,
                &review.audit_json,
                response,
                pin,
                Simulation {
                    worklist: &request,
                    dry_run: &dry_run,
                    dry_run_sha256: &sha256(&dry_run),
                },
            )
            .unwrap();
        write("linked.json", &saved.snapshot_json);
        saved.snapshot_sha256
    };
    let route = |pin: &str| {
        json!({
            "kind":"middleware_route","version":1,"snapshot_sha256":pin,
            "application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA",
            "grant_id":"rule1","license":"pro","action":"downgrade","target":"basic",
            "target_grant_id":"rule-basic","dedicated":true,"preserves_access":true
        })
    };
    let preview = |pin: &str, mapping: &Value, extra: &[&str]| {
        let bytes = serde_json::to_vec(mapping).unwrap();
        write("queue/seatwise-route.json", &bytes);
        let route_pin = sha256(&bytes);
        let mut args = vec![
            "app",
            "submit",
            "--app",
            "ops",
            "--from",
            "all.json",
            "--decisions",
            "sheet.json",
            "--worklist",
            "request.json",
            "--dry-run",
            "dry.json",
            "--snapshot",
            "linked.json",
            "--snapshot-sha256",
            pin,
            "--outbox",
            "queue",
            "--route-sha256",
            &route_pin,
        ];
        args.extend_from_slice(extra);
        let output = run_in(&dir.0, &args);
        if extra.is_empty() {
            let current = review_inputs(&dir, ["seatwise.d/ops.toml", "roster.csv", "rules.csv"]);
            let host =
                Offline::from_files(current.iter().map(|(key, data)| (*key, data.as_slice())))
                    .unwrap();
            let result = host.preview_submission(
                today,
                &seatwise::apps::middleware::SubmissionInputs {
                    profile: "ops",
                    audit_json: &read("all.json"),
                    decisions: &read("sheet.json"),
                    worklist: &read("request.json"),
                    dry_run: &read("dry.json"),
                    snapshot: &read("linked.json"),
                    snapshot_sha256: pin,
                    route: &bytes,
                    route_sha256: &route_pin,
                    hold_figma: false,
                },
            );
            assert_eq!(result.is_ok(), output.status.success(), "{mapping}");
        }
        assert_eq!(fs::read_dir(&outbox).unwrap().count(), 1);
        assert_eq!(read("queue/seatwise-route.json"), bytes);
        output
    };
    let pending_snapshot = archive(&pending, &pending_pin);
    let blocked = preview(&pending_snapshot, &route(&pending_snapshot), &[]);
    assert!(
        text(&blocked.stderr).contains("finish all decisions"),
        "{}",
        text(&blocked.stderr)
    );
    review
        .sheet
        .record("ops", 3, Decision::Declined, Some("case-2"))
        .unwrap();
    let (reply, reply_pin) = review.sheet.export().unwrap();
    let pin = archive(&reply, &reply_pin);
    let mapping = route(&pin);
    let result = preview(&pin, &mapping, &[]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("Nothing queued"));
    assert!(text(&result.stdout).contains("1 selected proposal"));
    for private in ["@", "flowA", "orgA", "rule1", "app-1", "case-1", &pin] {
        assert!(!text(&result.stdout).contains(private));
    }
    assert!(text(&preview(&pin, &mapping, &["--send"]).stderr).contains("interactive terminal"));
    for (field, value) in [
        ("snapshot_sha256", json!(pending_snapshot)),
        ("account", json!("orgB")),
        ("grant_id", json!("rule2")),
        ("preserves_access", json!(false)),
        ("dedicated", json!(false)),
        ("target_grant_id", json!("RULE1")),
        ("target_grant_id", json!("another-basic-rule")),
        ("target_grant_id", Value::Null),
        ("extra", json!(true)),
    ] {
        let mut invalid = mapping.clone();
        invalid[field] = value;
        let blocked = preview(&pin, &invalid, &[]);
        assert_eq!(blocked.status.code(), Some(1), "{invalid}");
        assert!(blocked.stdout.is_empty());
    }
    write("rules.csv", grants.replace("rule2", "changed").as_bytes());
    assert_eq!(preview(&pin, &mapping, &[]).status.code(), Some(1));
    write("rules.csv", grants.as_bytes());
    write("dry.json", &pending);
    assert_eq!(preview(&pin, &mapping, &[]).status.code(), Some(1));

    let before = read("linked.json");
    let observed = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,{today},app-1,lee@example.com,pro,false,true,false\n\
        custom,ops,orgA,{today},app-1,lee@example.com,basic,true,true,false\n\
        custom,ops,orgA,{today},app-2,jo@example.com,pro,true,true,false\n\
        custom,ops,orgA,{today},app-3,ren@example.com,basic,true,true,false\n"
    );
    let (receipt, digest) =
        Snapshot::parse_pinned(&before, &pin, &request, Some("ops"), today, today)
            .unwrap()
            .compare(
                &[("ops", observed.as_bytes())].into(),
                Coverage::WholeInventory,
            )
            .unwrap()
            .export()
            .unwrap();
    let replay = Replay::parse_pinned(&before, &pin, &request, &receipt, &digest, today).unwrap();
    let route_bytes = read("queue/seatwise-route.json");
    for rule in ["rule-basic", "unexpected-basic"] {
        let actual = serde_json::to_vec(&json!({
            "kind":"middleware_observations","version":1,"receipt_sha256":digest,
            "application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA",
            "as_of":today.to_string(),"complete":true,"observations":[{
                "user_id":"app-1","grant_id":"rule1","license":"pro","source_grants":[],
                "target":"basic","target_grants":[rule],"identity_active":true,
                "access_active":true,"admin":false,"dedicated":true
            }]
        }))
        .unwrap();
        assert!(
            replay
                .check_with_middleware(observed.as_bytes(), &actual, &sha256(&actual))
                .unwrap()
                .exact_match()
        );
        let both = replay
            .check_with_route(
                observed.as_bytes(),
                &actual,
                &sha256(&actual),
                &route_bytes,
                &sha256(&route_bytes),
            )
            .unwrap();
        assert_eq!(both.effective.matched, 3);
        assert_eq!(both.exact_match(), rule == "rule-basic");
    }
}

#[test]
fn middleware_reviews_bind_one_authority_to_the_original_application_subjects() {
    let dir = Workspace::new("bound-grants");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let add = run(&[
        "app",
        "add",
        "custom",
        "--name",
        "ops",
        "--account",
        "orgA",
        "--owner",
        "hybrid",
        "--bound-grants",
        "rules.csv",
        "--csv",
        "roster.csv",
        "--coverage-days",
        "180",
        "--as-of",
        &today,
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    let profile = dir.0.join("seatwise.d/ops.toml");
    let configured = format!(
        "{}\n[policy.licenses.pro]\ninactive='unassign'\n\
        [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=2000\n",
        fs::read_to_string(&profile).unwrap()
    );
    fs::write(&profile, &configured).unwrap();
    let check = run(&["app", "check", "ops", "--json"]);
    let settings: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(
        settings["grant_inputs"]["files"],
        serde_json::json!(["bound-flat"])
    );
    assert!(!text(&check.stdout).contains("orgA"));
    let inventory = dir.0.join("roster.csv");
    let roster = "account,user_id,email,license,assigned_on,protected,last_active\n\
        orgA,app-1,lee@example.com,pro,2020-01-01,false,2020-03-01\n\
        orgA,app-2,jo@example.com,pro,2020-01-01,false,2020-03-01\n\
        orgA,app-3,kim@example.com,pro,2020-01-01,false,2020-03-01\n";
    fs::write(&inventory, roster).unwrap();
    let grants = dir.0.join("rules.csv");
    let effects = format!(
        "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        {today},custom,ops,orgA,app-1,LEE@example.com,pro,middleware,middleware,flowA,rule1\n\
        {today},custom,ops,orgA,app-2,jo@example.com,pro,middleware,middleware,flowB,rule2\n\
        {today},custom,ops,orgA,app-3,kim@example.com,pro,direct,direct,console,license3\n"
    );
    fs::write(&grants, &effects).unwrap();
    let audit = |file| {
        run(&[
            "audit",
            "--app",
            "ops",
            "--report-details",
            "records",
            "--export",
            file,
        ])
    };
    let review = |from, records, out, flags: &[&str]| {
        let mut args = vec![
            "review", "--app", "ops", "--from", from, "--record", records, "--export", out,
        ];
        args.extend_from_slice(flags);
        run(&args)
    };
    let load = |name: &str| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let result = audit("audit.json");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(
        review("audit.json", "2", "manual.json", &[])
            .status
            .success()
    );
    for info in [
        text(&result.stdout),
        load("audit.json").to_string(),
        load("manual.json").to_string(),
    ] {
        assert!(
            !["orgA", "app-1", "rule1", "flowA", "@"]
                .iter()
                .any(|s| info.contains(s))
        );
    }
    for (selection, flags) in [
        ("2,3", vec!["--middleware"]),
        ("4", vec!["--middleware"]),
        ("2", vec!["--middleware", "--emails"]),
        ("2", vec!["--middleware", "--include-access-loss"]),
    ] {
        assert!(
            !review("audit.json", selection, "rejected.json", &flags)
                .status
                .success()
        );
    }
    let result = review("audit.json", "2", "work.json", &["--middleware"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(!text(&result.stdout).contains("app-1"));
    let mut work = load("work.json");
    assert_eq!(work["kind"], "middleware_review_only");
    assert_eq!(work["authority_id"], "flowA");
    assert_eq!(work["account"], "orgA");
    assert_eq!(
        work["items"],
        serde_json::json!([{"record":2,"user_id":"app-1","grant_id":"rule1",
        "license":"pro","target":null,"action":"unassign"}])
    );
    assert!(
        !["@", "2020-03-01", "app-2", "billing", "flowB"]
            .iter()
            .any(|s| work.to_string().contains(s))
    );
    let verify = |file, out, mode, evidence| {
        run(&[
            "verify",
            "--app",
            "ops",
            "--worklist",
            file,
            "--before",
            "roster.csv",
            mode,
            evidence,
            "--as-of",
            &today,
            "--export",
            out,
        ])
    };
    let observed = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,{today},app-1,lee@example.com,pro,false,true,false\n"
    );
    fs::write(dir.0.join("observed.csv"), observed).unwrap();
    let verify_access = |file, out| verify(file, out, "--observed", "observed.csv");
    let result = verify_access("work.json", "receipt.json");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(load("receipt.json")["matched"], 1);
    let simulation = |file, out| verify(file, out, "--dry-run", "simulation.json");
    let mut forecast = serde_json::json!({
        "kind":"middleware_dry_run", "version":1, "complete":true,
        "worklist_sha256":load("receipt.json")["worklist_sha256"], "as_of":today,
        "application":"custom", "account":"orgA", "workspace":"ops", "authority_id":"flowA",
        "effects":[{"user_id":"app-1","license":"pro","grant_id":"rule1",
            "action":"unassign","target":null,"access_active":true,"admin":false}]
    });
    let path = dir.0.join("simulation.json");
    fs::write(&path, forecast.to_string()).unwrap();
    let result = simulation("work.json", "dry-run.json");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("Simulation only"));
    let receipt = load("dry-run.json");
    assert_eq!(receipt["kind"], "middleware_dry_run_comparison");
    assert_eq!(receipt["exact_match"], true);
    assert_eq!(receipt["records"]["2"], "matches");
    assert!(!simulation("manual.json", "rejected.json").status.success());
    let mut extra = forecast["effects"][0].clone();
    extra["user_id"] = serde_json::json!("unexpected-user");
    forecast["effects"].as_array_mut().unwrap().push(extra);
    fs::write(&path, forecast.to_string()).unwrap();
    let result = simulation("work.json", "extra.json");
    assert_eq!(result.status.code(), Some(3));
    let receipt = load("extra.json");
    assert_eq!(receipt["exact_match"], false);
    assert_eq!(receipt["matched"], 1);
    assert_eq!(receipt["unexpected_effects"], serde_json::json!([2]));
    for output in [text(&result.stdout), receipt.to_string()] {
        assert!(
            !["orgA", "app-1", "flowA", "rule1", "unexpected-user"]
                .iter()
                .any(|id| output.contains(id))
        );
    }
    forecast["complete"] = serde_json::json!(false);
    fs::write(&path, forecast.to_string()).unwrap();
    assert_eq!(
        simulation("work.json", "rejected.json").status.code(),
        Some(1)
    );
    forecast["complete"] = serde_json::json!(true);
    fs::write(&path, forecast.to_string()).unwrap();
    work["items"][0]["user_id"] = serde_json::json!("app-2");
    fs::write(dir.0.join("edited.json"), work.to_string()).unwrap();
    assert!(
        !verify_access("edited.json", "rejected.json")
            .status
            .success()
    );
    assert!(!simulation("edited.json", "rejected.json").status.success());
    fs::write(&grants, effects.replace("rule1", "another")).unwrap();
    assert!(!verify_access("work.json", "rejected.json").status.success());
    assert_eq!(
        simulation("work.json", "rejected.json").status.code(),
        Some(1)
    );
    assert!(
        !review("audit.json", "2", "rejected.json", &["--middleware"])
            .status
            .success()
    );
    fs::write(&grants, &effects).unwrap();
    fs::write(&inventory, roster.replace("app-1", "app-new")).unwrap();
    let compared = run(&["app", "ownership", "ops", "--json", "--show-records"]);
    assert_eq!(compared.status.code(), Some(3));
    let discrepancy: serde_json::Value = serde_json::from_slice(&compared.stdout).unwrap();
    assert_eq!(
        discrepancy["records"]["blocked"],
        serde_json::json!([{
        "inventory":2,"reason":"mismatch","source":{"grant":2}}])
    );
    assert!(audit("changed.json").status.success());
    let changed = load("changed.json");
    assert_eq!(changed["summary"]["changes"], 2);
    assert!(changed["summary"]["billing"].is_null());
    assert!(
        !review("changed.json", "2", "rejected.json", &[])
            .status
            .success()
    );
    fs::write(&inventory, roster.replace("orgA", "orgB")).unwrap();
    fs::write(&profile, configured.replace("orgA", "orgB")).unwrap();
    assert!(!audit("rejected.json").status.success());
    fs::write(&inventory, roster).unwrap();
    let legacy = effects
        .replace("account,user_id,", "")
        .replace("orgA,app-1,", "")
        .replace("orgA,app-2,", "")
        .replace("orgA,app-3,", "");
    fs::write(&grants, legacy).unwrap();
    fs::write(&profile, &configured).unwrap();
    assert!(!audit("rejected.json").status.success());
    fs::write(
        &profile,
        format!(
            "version=1\napplication='custom'\nworkspace='ops'\naccount='orgA'\n\
         grants='rules.csv'\ncsv='roster.csv'\nas_of='{today}'\n[policy]\n\
         owner='hybrid'\ncoverage_days=180\nlicenses.pro.inactive='unassign'"
        ),
    )
    .unwrap();
    assert!(audit("legacy.json").status.success());
    assert!(
        review("legacy.json", "2", "ordinary.json", &[])
            .status
            .success()
    );
    assert!(
        !review("legacy.json", "2", "rejected.json", &["--middleware"])
            .status
            .success()
    );
    assert!(!dir.0.join("rejected.json").exists());
}

#[test]
fn handoffs_are_selected_private_and_bound_to_the_reviewed_inventory() {
    let dir = mapped_workspace("handoff");
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let profile = dir.0.join("seatwise.d/training.toml");
    let original = fs::read_to_string(&profile)
        .unwrap()
        .replace("\r\n", "\n")
        .replace("2026-12-20", &today)
        .replace("owner = \"manual\"", "owner = \"hybrid\"\nmax_changes = 1");
    fs::write(&profile, &original).unwrap();
    let inventory = dir.0.join("examples/licenses.sample.csv");
    let csv = "owner,email,license,assigned_on,protected,last_login,last_use,last_premium\nokta,lee@example.com,pro,2020-01-01,false,2020-03-01,2020-04-01,2020-03-01\n,jo@example.com,pro,2020-01-01,false,2020-03-01,2020-04-01,2020-03-01\n";
    fs::write(&inventory, csv).unwrap();
    let audit = |file: &str| {
        run_in(
            &dir.0,
            &[
                "audit",
                "--app",
                "training",
                "--export",
                file,
                "--report-details",
                "records",
            ],
        )
    };
    let output = audit("review.json");
    assert!(
        text(&output.stdout).contains("proposals: 1 | reviews: 1"),
        "{}",
        text(&output.stderr)
    );
    let review = |from, record, extra: &[&str]| {
        let mut args = vec![
            "review",
            "--app",
            "training",
            "--from",
            from,
            "--record",
            record,
            "--export",
            "queue.json",
        ];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    for selection in ["2,2", "2,3", "3", "4"] {
        assert!(!review("review.json", selection, &[]).status.success());
    }
    let mut edited: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("review.json")).unwrap()).unwrap();
    edited["summary"]["billing"]["next_month_savings_cents"] = serde_json::json!(99999);
    fs::write(dir.0.join("edited.json"), edited.to_string()).unwrap();
    assert!(!review("edited.json", "2", &[]).status.success());
    fs::write(&inventory, csv.replace("lee@", "lynn@")).unwrap();
    assert!(!review("review.json", "2", &[]).status.success());
    fs::write(&inventory, csv).unwrap();
    let risky = original.replace(
        "inactive = \"downgrade\"\ntarget = \"basic\"\npremium_activity = \"last_premium\"",
        "inactive = \"deactivate\"",
    );
    fs::write(&profile, &risky).unwrap();
    assert!(!review("review.json", "2", &[]).status.success());
    assert!(text(&audit("missing.json").stdout).contains("proposals: 0 | reviews: 2"));
    assert!(
        !review("missing.json", "2", &["--include-access-loss"])
            .status
            .success()
    );
    fs::write(
        &profile,
        format!(
            "grants = 'routes.csv'\naccess_checks = 'impact.csv'\n{}",
            risky.replace("max_changes = 1", "max_changes = 1\ncoverage_days = 90")
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("routes.csv"),
        format!(
            "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        {today},custom,sample,lee@example.com,pro,okta,group,example,team1\n"
        ),
    )
    .unwrap();
    let roster = csv
        .replace("owner,email", "user_id,owner,email")
        .replace("okta,lee@", "u1,okta,lee@")
        .replace("\n,jo@", "\nu2,,jo@");
    fs::write(&inventory, &roster).unwrap();
    let impact = dir.0.join("impact.csv");
    let template = run_in(
        &dir.0,
        &[
            "app",
            "grant-formats",
            "--template",
            "access-checks",
            "--out",
            "impact.csv",
        ],
    );
    assert!(template.status.success(), "{}", text(&template.stderr));
    let header = fs::read_to_string(&impact).unwrap();
    let checks = format!(
        "{header}{today},custom,sample,,u1,lee@example.com,pro,okta,deactivate,true,true,true,true,true,true\n"
    );
    for invalid in [
        header,
        checks.replace("isolated", "restorable"),
        checks.replace(&today, "2020-01-01"),
        checks.replace("sample,", "east,"),
        format!("{checks}{}\n", checks.lines().nth(1).unwrap()),
    ] {
        fs::write(&impact, invalid).unwrap();
        assert!(!audit("invalid.json").status.success());
    }
    for (i, incomplete) in [
        checks.replace("deactivate", "suspend"),
        checks.replace(",u1,", ",u2,"),
        checks.replace(",okta,", ",entra,"),
        checks.replace(
            "true,true,true,true,true,true",
            "true,true,true,true,false,true",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(&impact, incomplete).unwrap();
        assert!(
            text(&audit(&format!("hold-{i}.json")).stdout).contains("proposals: 0 | reviews: 2")
        );
    }
    fs::write(&impact, &checks).unwrap();
    fs::write(&inventory, roster.replace("u2,", "u1,")).unwrap();
    assert!(text(&audit("ids.json").stdout).contains("proposals: 0 | reviews: 2"));
    fs::write(&inventory, &roster).unwrap();
    assert!(text(&audit("new.json").stdout).contains("proposals: 1 | reviews: 1"));
    let minimized = run_in(
        &dir.0,
        &[
            "audit",
            "--app",
            "training",
            "--show",
            "proposals",
            "--report-details",
            "proposals",
            "--export",
            "proposals.json",
        ],
    );
    assert!(minimized.status.success(), "{}", text(&minimized.stderr));
    assert!(text(&minimized.stdout).contains("access loss: separate review required"));
    let proposals = fs::read_to_string(dir.0.join("proposals.json")).unwrap();
    assert!(!proposals.contains('@') && !proposals.contains("team1"));
    let proposals: serde_json::Value = serde_json::from_str(&proposals).unwrap();
    assert_eq!(proposals["records"][0]["access_loss_review"], true);
    assert!(!review("proposals.json", "2", &[]).status.success());
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&[
            "audit",
            "--all",
            "--report-details",
            "proposals",
            "--export",
            "full.json",
        ])
        .status
        .success()
    );
    let review_all =
        |args: &[&str]| run(&[&["review", "--all", "--from", "full.json"][..], args].concat());
    assert!(
        review_all(&["--decision-template", "--export", "pending.json"])
            .status
            .success()
    );
    let mut sheet: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("pending.json")).unwrap()).unwrap();
    assert_eq!(sheet["items"][0]["proposal"]["access_loss_review"], true);
    sheet["items"][0]["reference"] = serde_json::json!("review-42");
    let sheet_preview = |decision: &str, flag: bool| {
        let mut data = sheet.clone();
        data["items"][0]["decision"] = serde_json::json!(decision);
        fs::write(dir.0.join("external.json"), data.to_string()).unwrap();
        let mut args = vec!["--decisions", "external.json", "--preview"];
        if flag {
            args.push("--include-access-loss");
        }
        review_all(&args)
    };
    assert!(!sheet_preview("accepted", true).status.success());
    assert!(
        !sheet_preview("accepted_access_loss", false)
            .status
            .success()
    );
    let acknowledged = sheet_preview("accepted_access_loss", true);
    assert!(
        acknowledged.status.success(),
        "{}",
        text(&acknowledged.stderr)
    );
    assert!(text(&acknowledged.stdout).contains("access loss: separate review required"));
    let pin = sha256(&fs::read(dir.0.join("external.json")).unwrap());
    let reviewed = ["--decisions", "external.json", "--sheet-sha256", &pin];
    fs::write(
        dir.0.join("offer.toml"),
        &original[original.find("[contract]").unwrap()..],
    )
    .unwrap();
    let comparison = [
        &[
            "contracts",
            "compare",
            "training",
            "--terms",
            "offer.toml",
            "--from",
            "full.json",
            "--json",
        ][..],
        &reviewed,
    ]
    .concat();
    let blocked = run(&comparison);
    assert!(!blocked.status.success() && blocked.stdout.is_empty());
    assert!(text(&blocked.stderr).contains("--include-access-loss"));
    let acknowledged = run(&[&comparison[..], &["--include-access-loss"]].concat());
    assert!(
        acknowledged.status.success(),
        "{}",
        text(&acknowledged.stderr)
    );
    let quote: serde_json::Value = serde_json::from_slice(&acknowledged.stdout).unwrap();
    assert_eq!(quote["decisions"]["counts"]["accepted_access_loss"], 1);
    assert_eq!(quote["current"]["changes"], 1);
    assert_eq!(quote["current"], quote["proposed"]);
    let quantities = [
        &reviewed[..],
        &["--preview", "--quantities", "training:pro"],
    ]
    .concat();
    for extra in [&[][..], &["--feasible"]] {
        let refused = review_all(&[&quantities[..], extra].concat());
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(text(&refused.stderr).contains("accepted access loss"));
    }
    assert_eq!(
        review_all(&[&quantities[..], &["--include-access-loss"]].concat())
            .status
            .code(),
        Some(2)
    );
    let grouped = [&reviewed[..], &["--preview", "--by-application"]].concat();
    let dashboard = ["--dashboard", "risk.html"];
    let refused = review_all(&[&grouped[..], &dashboard].concat());
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(!dir.0.join("risk.html").exists());
    let allowed = [&grouped[..], &["--include-access-loss"]].concat();
    assert!(text(&review_all(&allowed).stdout).contains("1 with potential access loss"));
    let result = review_all(&[&allowed[..], &["--json"], &dashboard].concat());
    let risk: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(risk["access_loss"], serde_json::json!({"custom":1}));
    let html = fs::read_to_string(dir.0.join("risk.html")).unwrap();
    assert!(html.contains("custom: 1 with potential access loss. Separate review required."));
    let notices = [&reviewed[..], &["--preview", "--notice-within", "30"]].concat();
    let refused = review_all(&notices);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let allowed = review_all(&[&notices[..], &["--include-access-loss", "--json"]].concat());
    let risk: serde_json::Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert_eq!(risk["access_loss"], 1);
    assert!(
        review_all(
            &[
                &reviewed[..],
                &["--include-access-loss", "--export", "loss.json"]
            ]
            .concat()
        )
        .status
        .success()
    );
    let capture = |flags: &[&str]| {
        run(&[
            &[
                "snapshot",
                "--all",
                "--worklist",
                "loss.json",
                "--from",
                "full.json",
                "--export",
                "loss-before.json",
            ][..],
            &reviewed,
            flags,
        ]
        .concat())
    };
    assert_eq!(capture(&[]).status.code(), Some(1));
    assert!(!dir.0.join("loss-before.json").exists());
    let saved_loss = capture(&["--include-access-loss"]);
    assert!(saved_loss.status.success(), "{}", text(&saved_loss.stderr));
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/training.toml",
            "examples/licenses.sample.csv",
            "routes.csv",
            "impact.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let day = today.parse().unwrap();
    let audit_bytes = fs::read(dir.0.join("full.json")).unwrap();
    assert_eq!(
        saved.decision_template(day).unwrap().audit_json,
        audit_bytes
    );
    let reply = fs::read(dir.0.join("external.json")).unwrap();
    let response = seatwise::apps::portfolio::decisions::DecisionSheet::parse(&reply).unwrap();
    assert!(
        saved
            .capture_decisions(day, &audit_bytes, &reply, &pin, false)
            .is_err()
    );
    let capture = saved
        .capture_decisions(day, &audit_bytes, &reply, &pin, true)
        .unwrap();
    assert!(
        saved
            .archive_decisions(day, &audit_bytes, &reply, &pin, false)
            .is_err()
    );
    let handoff = saved
        .archive_decisions(day, &audit_bytes, &reply, &pin, true)
        .unwrap();
    assert_eq!(
        handoff.worklist_json,
        fs::read(dir.0.join("loss.json")).unwrap()
    );
    assert_eq!(
        handoff.snapshot_json,
        fs::read(dir.0.join("loss-before.json")).unwrap()
    );
    let archive: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("loss-before.json")).unwrap()).unwrap();
    assert_eq!(
        archive["profiles"]["training"]["baseline"],
        serde_json::json!(capture.baselines["training"])
    );
    assert!(
        saved
            .preview_decisions(day, &audit_bytes, &response, false)
            .is_err()
    );
    assert_eq!(
        saved
            .preview_decisions(day, &audit_bytes, &response, true)
            .unwrap()
            .totals
            .changes,
        1
    );
    let routes = dir.0.join("routes.csv");
    let original_routes = fs::read_to_string(&routes).unwrap();
    fs::write(&routes, format!(
        "{original_routes}{today},custom,sample,lee@example.com,addon,okta,group,example,extra\n"
    )).unwrap();
    let incomplete = audit("incomplete.json");
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(text(&incomplete.stderr).contains("app ownership"));
    assert!(!text(&incomplete.stderr).contains('@'));
    assert!(!dir.0.join("incomplete.json").exists());
    assert!(
        !review("new.json", "2", &["--include-access-loss"])
            .status
            .success()
    );
    assert!(!dir.0.join("queue.json").exists());
    fs::write(&routes, original_routes).unwrap();
    fs::write(&impact, format!("{checks}\n")).unwrap();
    assert!(!sheet_preview("accepted_access_loss", true).status.success());
    assert!(
        !review("proposals.json", "2", &["--include-access-loss"])
            .status
            .success()
    );
    assert!(
        !review("new.json", "2", &["--include-access-loss"])
            .status
            .success()
    );
    fs::write(&impact, &checks).unwrap();
    assert!(!review("new.json", "2", &[]).status.success());
    let mut preview = vec![
        "review",
        "--app",
        "training",
        "--from",
        "new.json",
        "--record",
        "2",
        "--preview",
    ];
    let blocked = run_in(&dir.0, &preview);
    assert!(!blocked.status.success() && blocked.stdout.is_empty());
    preview.push("--include-access-loss");
    let warning = run_in(&dir.0, &preview);
    assert!(warning.status.success(), "{}", text(&warning.stderr));
    assert!(
        text(&warning.stdout).contains("1 pro: deactivate (access loss: separate review required)")
    );
    assert!(!text(&warning.stdout).contains('@'));
    assert!(!dir.0.join("queue.json").exists());
    let result = review("new.json", "2", &["--include-access-loss"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved = fs::read_to_string(dir.0.join("queue.json")).unwrap();
    assert!(!saved.contains('@') && saved.contains("okta") && saved.contains("SCIM"));
    let data: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        data["selected_scenario"]["billing"]["inventory"]["pro"]["projected"],
        2
    );
    let capture = || {
        run(&[
            "snapshot",
            "--app",
            "training",
            "--worklist",
            "queue.json",
            "--export",
            "before.assignments.json",
        ])
    };
    let snapshot = dir.0.join("before.assignments.json");
    let grants = fs::read(&routes).unwrap();
    fs::write(&routes, [grants.as_slice(), b"\n"].concat()).unwrap();
    assert!(!capture().status.success() && !snapshot.exists());
    fs::write(&routes, grants).unwrap();
    let output = capture();
    assert!(output.status.success(), "{}", text(&output.stderr));
    fs::remove_file(&impact).unwrap();
    fs::remove_file(&routes).unwrap();
    let pin = sha256(&fs::read(&snapshot).unwrap());
    fs::write(dir.0.join("after.csv"), format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
         custom,sample,,{today},u1,lee@example.com,pro,false,false,false\n"
    )).unwrap();
    let replay = run(&[
        "verify",
        "--app",
        "training",
        "--worklist",
        "queue.json",
        "--snapshot",
        "before.assignments.json",
        "--snapshot-sha256",
        &pin,
        "--observed",
        "after.csv",
        "--as-of",
        &today,
        "--export",
        "checked.json",
    ]);
    assert_eq!(replay.status.code(), Some(3), "{}", text(&replay.stderr));
    let receipt = fs::read_to_string(dir.0.join("checked.json")).unwrap();
    assert!(receipt.contains("access_review") && !receipt.contains("team1"));
}

#[test]
fn manual_verification_requires_explicit_source_destination_identity_and_retained_access() {
    let dir = mapped_workspace("verify");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let before = "user_id,email,license,protected,assigned_on,last_login,last_use,last_premium\n\
        sample-id,lee@example.com,pro,false,2020-01-01,2020-03-02,2020-04-01,2020-02-01\n\
        sample-id,lee@example.com,other,true,2020-01-01,,,\n";
    fs::write(dir.0.join("before.csv"), before).unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "training",
        "before.csv",
        "--as-of",
        &date,
        "--export",
        "audit.json",
        "--report-details",
        "records",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let review = run(&[
        "review",
        "--app",
        "training",
        "--from",
        "audit.json",
        "--csv",
        "before.csv",
        "--as-of",
        &date,
        "--record",
        "2",
        "--export",
        "queue.json",
    ]);
    assert!(review.status.success(), "{}", text(&review.stderr));
    let template = |output: &str| {
        run(&[
            "verify",
            "--app",
            "training",
            "--worklist",
            "queue.json",
            "--before",
            "before.csv",
            "--as-of",
            &date,
            "--template",
            "--export",
            output,
        ])
    };
    let prepared = template("check.csv");
    assert!(prepared.status.success(), "{}", text(&prepared.stderr));
    assert!(!text(&prepared.stdout).contains("sample-id") && !text(&prepared.stdout).contains('@'));
    let blank = fs::read_to_string(dir.0.join("check.csv")).unwrap();
    assert_eq!(
        blank.lines().skip(1).collect::<Vec<_>>(),
        ["basic", "other", "pro"]
            .map(|license| format!("custom,sample,,{date},sample-id,,{license},,,"))
    );
    assert!(!template("check.csv").status.success());
    assert!(!template("bad.json").status.success());
    let observed = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,sample,,{date},sample-id,lee@example.com,pro,false,true,false\n\
        custom,sample,,{date},sample-id,lee@example.com,basic,true,true,false\n\
        custom,sample,,{date},sample-id,lee@example.com,other,true,true,false\n"
    );
    let verify = |data: &str, path: &str| {
        fs::write(dir.0.join("effective.csv"), data).unwrap();
        run(&[
            "verify",
            "--app",
            "training",
            "--worklist",
            "queue.json",
            "--before",
            "before.csv",
            "--observed",
            "effective.csv",
            "--as-of",
            &date,
            "--export",
            path,
        ])
    };
    for invalid in [
        blank,
        observed.replace("sample-id", "other-id"),
        observed.replace("lee@", "sam@"),
        observed.replace(",sample,", ",east,"),
        observed.replace(&date, "2020-01-01"),
        observed.replace(",pro,", ",basic,"),
    ] {
        assert_eq!(verify(&invalid, "bad.json").status.code(), Some(1));
        assert!(!dir.0.join("bad.json").exists());
    }
    let missing = observed
        .lines()
        .filter(|l| !l.contains(",pro,"))
        .collect::<Vec<_>>()
        .join("\n");
    for (data, status, path) in [
        (missing, "incomplete", "missing.json"),
        (
            observed.replace("basic,true", "basic,false"),
            "differs",
            "absent.json",
        ),
        (
            observed.replace("other,true", "other,false"),
            "differs",
            "collateral.json",
        ),
        (
            observed.replace("pro,false,true,false", "pro,false,false,false"),
            "differs",
            "blocked.json",
        ),
        (
            observed.replace("pro,false,true,false", "pro,false,true,true"),
            "differs",
            "admin.json",
        ),
        (observed.clone(), "matches", "good.json"),
    ] {
        let output = verify(&data, path);
        assert_eq!(
            output.status.code(),
            Some(if status == "matches" { 0 } else { 3 }),
            "{}",
            text(&output.stderr)
        );
        let raw = fs::read_to_string(dir.0.join(path)).unwrap();
        assert!(
            !raw.contains('@') && !raw.contains("sample-id") && !text(&output.stdout).contains('@')
        );
        let receipt: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(receipt["records"]["2"], status);
    }
    assert!(!verify(&observed, "good.json").status.success());
    let queue = dir.0.join("queue.json");
    let saved = fs::read_to_string(&queue).unwrap();
    fs::write(&queue, saved.replace("\"basic\"", "\"different\"")).unwrap();
    assert!(!verify(&observed, "bad.json").status.success());
    assert!(!template("altered.csv").status.success() && !dir.0.join("altered.csv").exists());
    fs::write(&queue, saved).unwrap();
    fs::write(
        dir.0.join("before.csv"),
        before.replace("2020-03-02", "2020-03-03"),
    )
    .unwrap();
    assert!(!verify(&observed, "bad.json").status.success());
    assert!(!dir.0.join("bad.json").exists());
}

#[test]
fn whole_inventory_verification_includes_protected_users_without_expanding_the_worklist() {
    let dir = Workspace::new("whole-inventory");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(
        dir.0.join("seatwise.d/ops.toml"),
        format!(
            "version=1\napplication='custom'\nworkspace='ops'\naccount='orgA'\n\
         csv='before.csv'\nas_of='{date}'\n[policy]\nowner='direct'\ncoverage_days=180\n\
         licenses.pro.inactive='unassign'"
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("before.csv"),
        "account,user_id,email,license,assigned_on,protected,last_active\n\
         orgA,selected-id,lee@example.com,pro,2020-01-01,false,2020-03-01\n\
         orgA,protected-id,jo@example.com,pro,2020-01-01,true,2020-03-01\n\
         orgA,protected-id,jo@example.com,other,2020-01-01,true,2020-03-01\n",
    )
    .unwrap();
    for args in [
        &[
            "audit",
            "--app",
            "ops",
            "--report-details",
            "records",
            "--export",
            "audit.json",
        ][..],
        &[
            "review",
            "--app",
            "ops",
            "--from",
            "audit.json",
            "--record",
            "2",
            "--export",
            "queue.json",
        ],
    ] {
        let result = run(args);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let verify = |flags: &[&str], dest: &str| {
        let mut args = vec![
            "verify",
            "--app",
            "ops",
            "--worklist",
            "queue.json",
            "--before",
            "before.csv",
            "--as-of",
            &date,
            "--export",
            dest,
        ];
        args.extend_from_slice(flags);
        run(&args)
    };
    assert_eq!(
        verify(
            &["--whole-inventory", "--dry-run", "invalid.json"],
            "bad.json"
        )
        .status
        .code(),
        Some(2)
    );
    assert!(
        verify(&["--template", "--whole-inventory"], "blank.csv")
            .status
            .success()
    );
    let blank = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    assert_eq!(blank.matches("protected-id,,").count(), 2);
    assert!(!blank.contains('@') && !blank.contains("true") && !blank.contains("false"));
    let selected = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
         custom,ops,orgA,{date},selected-id,lee@example.com,pro,false,true,false\n"
    );
    let retained = format!(
        "custom,ops,orgA,{date},protected-id,jo@example.com,pro,true,true,false\n\
         custom,ops,orgA,{date},protected-id,jo@example.com,other,true,true,false\n"
    );
    for (other, status, code) in [
        (String::new(), "incomplete", 3),
        (
            retained.replace("pro,true,true", "pro,false,false"),
            "differs",
            3,
        ),
        (retained, "matches", 0),
    ] {
        fs::write(dir.0.join("after.csv"), format!("{selected}{other}")).unwrap();
        let file = format!("{status}.json");
        let result = verify(&["--whole-inventory", "--observed", "after.csv"], &file);
        assert_eq!(result.status.code(), Some(code), "{}", text(&result.stderr));
        let raw = fs::read_to_string(dir.0.join(&file)).unwrap();
        for data in [&text(&result.stdout), &raw] {
            assert!(
                !data.contains('@')
                    && !data.contains("protected-id")
                    && !data.contains("selected-id")
            );
        }
        let receipt: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(receipt["version"], 2);
        assert_eq!(receipt["coverage"], "whole_inventory");
        assert_eq!(receipt["selected_records"], serde_json::json!([2]));
        assert_eq!(
            receipt["records"],
            serde_json::json!({"2":"matches","3":status,"4":status})
        );
        assert_eq!(receipt["needs_review"], if code == 0 { 0 } else { 2 });
        if status == "differs" {
            let result = verify(&["--observed", "after.csv"], "bad.json");
            assert_eq!(result.status.code(), Some(1));
            assert!(text(&result.stderr).contains("--whole-inventory"));
            assert!(!dir.0.join("bad.json").exists());
        }
    }
}

#[test]
fn pinned_assignment_snapshot_verifies_without_the_original_workspace() {
    let dir = Workspace::new("snapshot");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let now = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let date = now.to_string();
    let csv = "user_id,email,license,assigned_on,protected,last_active,notes\n\
        first,lee@example.com,paid,2020-01-01,false,2020-03-01,private-note\n\
        second,jo@example.com,paid,2020-01-01,true,,\n";
    let profiles = dir.0.join("seatwise.d");
    let inbox = dir.0.join("inbox");
    fs::create_dir(&profiles).unwrap();
    fs::create_dir(&inbox).unwrap();
    let roster = inbox.join(format!("people-{date}.csv"));
    fs::write(&roster, csv).unwrap();
    fs::write(
        profiles.join("ops.toml"),
        "version=1\napplication='custom'\nworkspace='ops'\ninbox='inbox'\n\
        [policy]\nowner='direct'\ncoverage_days=180\nlicenses.paid.inactive='unassign'",
    )
    .unwrap();
    let audit = run(&[
        "audit",
        "--app",
        "ops",
        "--report-details",
        "proposals",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let review = run(&[
        "review",
        "--app",
        "ops",
        "--from",
        "audit.json",
        "--record",
        "2",
        "--export",
        "queue.json",
    ]);
    assert!(review.status.success(), "{}", text(&review.stderr));
    let capture = || {
        run(&[
            "snapshot",
            "--app",
            "ops",
            "--worklist",
            "queue.json",
            "--export",
            "before.json",
        ])
    };
    let snapshot = dir.0.join("before.json");
    fs::write(&roster, csv.replace("jo@", "pat@")).unwrap();
    assert!(!capture().status.success() && !snapshot.exists());
    fs::write(&roster, csv).unwrap();
    let output = capture();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let raw = fs::read(&snapshot).unwrap();
    let pin = sha256(&raw);
    let log = text(&output.stdout);
    assert!(log.contains(&pin) && !log.contains("first") && !log.contains("second"));
    for field in ["@", "2020-03-01", "private-note", "last_active", "inbox"] {
        assert!(!text(&raw).contains(field));
    }
    assert!(!capture().status.success());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(snapshot.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    fs::rename(profiles, dir.0.join("retired")).unwrap();
    fs::remove_file(roster).unwrap();
    let check = |stamp: &str, args: &[&str], dest: &str| {
        let mut options = vec![
            "verify",
            "--app",
            "ops",
            "--worklist",
            "queue.json",
            "--snapshot",
            "before.json",
            "--as-of",
            stamp,
            "--export",
            dest,
        ];
        options.extend_from_slice(args);
        run(&options)
    };
    for args in [
        vec!["--template"],
        vec![
            "--template",
            "--snapshot-sha256",
            &pin,
            "--before",
            "unused.csv",
        ],
        vec!["--dry-run", "unused.json", "--snapshot-sha256", &pin],
    ] {
        assert_eq!(check(&date, &args, "bad.csv").status.code(), Some(2));
    }
    let template = ["--snapshot-sha256", &pin, "--template", "--whole-inventory"];
    assert!(
        !check(&now.yesterday().unwrap().to_string(), &template, "bad.csv")
            .status
            .success()
    );
    fs::write(&snapshot, [raw.as_slice(), b" "].concat()).unwrap();
    assert!(text(&check(&date, &template, "bad.csv").stderr).contains("expected SHA-256"));
    for invalid in [
        text(&raw).replace("\"record\":3", "\"record\":2"),
        text(&raw).replace("\"action\":\"unassign\"", "\"action\":\"deactivate\""),
        text(&raw).replace("\"target\":null", "\"target\":\"basic\""),
        text(&raw).replace("\"application\":\"custom\"", "\"application\":\"figma\""),
        text(&raw).replace("\"version\":1", "\"version\":2"),
    ] {
        assert_ne!(invalid.as_bytes(), raw);
        fs::write(&snapshot, &invalid).unwrap();
        let edited = sha256(invalid.as_bytes());
        let result = check(
            &date,
            &["--snapshot-sha256", &edited, "--template"],
            "bad.csv",
        );
        assert_eq!(result.status.code(), Some(1));
        assert!(!dir.0.join("bad.csv").exists());
    }
    fs::write(&snapshot, &raw).unwrap();
    let worklist = dir.0.join("queue.json");
    let original = fs::read(&worklist).unwrap();
    fs::write(&worklist, [original.as_slice(), b" "].concat()).unwrap();
    assert!(!check(&date, &template, "bad.csv").status.success());
    assert!(!dir.0.join("bad.csv").exists());
    fs::write(worklist, original).unwrap();
    let result = check(&date, &template, "blank.csv");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let blank = fs::read_to_string(dir.0.join("blank.csv")).unwrap();
    assert!(blank.contains(",second,,paid,,,") && !blank.contains('@'));
    let observed = format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,,{date},first,Lee@example.com,paid,false,true,false\n\
        custom,ops,,{date},second,jo@example.com,paid,false,true,false\n"
    );
    let observation = dir.0.join("effective.csv");
    let mut args = vec!["--snapshot-sha256", &pin, "--observed", "effective.csv"];
    fs::write(&observation, observed.replace("Lee@", "other@")).unwrap();
    assert!(text(&check(&date, &args, "wrong.json").stderr).contains("identity"));
    fs::write(&observation, observed).unwrap();
    assert!(text(&check(&date, &args, "wrong.json").stderr).contains("--whole-inventory"));
    assert!(!dir.0.join("wrong.json").exists());
    args.push("--whole-inventory");
    let result = check(&date, &args, "receipt.json");
    assert_eq!(result.status.code(), Some(3), "{}", text(&result.stderr));
    let raw = fs::read_to_string(dir.0.join("receipt.json")).unwrap();
    assert!(!raw.contains("first") && !raw.contains("second") && !raw.contains('@'));
    let receipt: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(receipt["version"], 3);
    assert_eq!(receipt["snapshot_sha256"], pin);
    assert_eq!(
        receipt["records"],
        serde_json::json!({"2":"matches","3":"differs"})
    );
    assert_eq!(receipt["selected_records"], serde_json::json!([2]));
    let receipt_pin = sha256(raw.as_bytes());
    assert!(text(&result.stdout).contains(&format!("Receipt SHA-256: {receipt_pin}")));
    let replay = |snapshot_pin: &str, digest: &str| {
        run(&[
            "app",
            "replay",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            snapshot_pin,
            "--receipt",
            "receipt.json",
            "--receipt-sha256",
            digest,
            "--observed",
            "effective.csv",
            "--worklist",
            "queue.json",
            "--json",
        ])
    };
    let history = replay(&pin, &receipt_pin);
    assert_eq!(history.status.code(), Some(3), "{}", text(&history.stderr));
    let counts: serde_json::Value = serde_json::from_slice(&history.stdout).unwrap();
    assert_eq!(counts["kind"], "historical_receipt_replay");
    assert_eq!(counts["applications"]["custom"]["selected"]["matched"], 1);
    assert_eq!(counts["applications"]["custom"]["unselected"]["differs"], 1);
    for value in ["ops", "first", "second", "record", "@", &pin, &receipt_pin] {
        assert!(!text(&history.stdout).contains(value), "{value}");
    }
    for wrong in [replay(&pin, &pin), replay(&receipt_pin, &receipt_pin)] {
        assert_eq!(wrong.status.code(), Some(1));
        assert!(wrong.stdout.is_empty());
    }
    for edited in [
        raw.replace("\"differs\"", "\"matches\""),
        raw.replace("\"matched\": 1", "\"matched\": 2, \"matched\": 1"),
        raw.replace("\"whole_inventory\"", "\"selection\""),
        format!("{raw}\n"),
    ] {
        assert_ne!(raw, edited);
        fs::write(dir.0.join("receipt.json"), &edited).unwrap();
        let refused = replay(&pin, &sha256(edited.as_bytes()));
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
}

#[test]
fn portfolio_verification_requires_complete_inputs_and_reports_unresolved_selections() {
    let dir = mapped_workspace("verify-bundle");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let before = dir.0.join("before");
    let observed = dir.0.join("observed");
    fs::create_dir(&before).unwrap();
    fs::create_dir(&observed).unwrap();
    let policy = fs::read_to_string("examples/custom.toml")
        .unwrap()
        .replace("2026-12-20", &date);
    let effective = |profile: &str| {
        format!(
            "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,{profile},,{date},id-{profile},lee@example.com,pro,false,true,false\n\
        custom,{profile},,{date},id-{profile},lee@example.com,basic,true,true,false\n"
        )
    };
    for key in ["training", "sales"] {
        fs::write(
            dir.0.join(format!("seatwise.d/{key}.toml")),
            policy
                .replace("\"sample\"", &format!("\"{key}\""))
                .replace("examples/licenses.sample.csv", &format!("before/{key}.csv")),
        )
        .unwrap();
        fs::write(
            before.join(format!("{key}.csv")),
            format!(
                "user_id,email,license,protected,assigned_on,last_login,last_use,last_premium\n\
             id-{key},lee@example.com,pro,false,2020-01-01,2020-02-01,2020-03-01,2020-04-01\n"
            ),
        )
        .unwrap();
    }
    for args in [
        &[
            "audit",
            "--all",
            "--report-details",
            "records",
            "--export",
            "audit.json",
        ][..],
        &[
            "review",
            "--all",
            "--from",
            "audit.json",
            "--select",
            "training:2,sales:2",
            "--emails",
            "--export",
            "bundle.json",
        ],
    ] {
        let result = run(args);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let compare = |scope: &[&str], name: &str| {
        let mut args = vec![
            "verify",
            "--worklist",
            "bundle.json",
            "--before",
            "before",
            "--observed",
            "observed",
            "--as-of",
            &date,
            "--export",
            name,
        ];
        args.extend_from_slice(scope);
        run(&args)
    };
    for args in [
        &[][..],
        &["--all", "--app", "training"],
        &["--all", "--template"],
    ] {
        assert_eq!(compare(args, "bad.json").status.code(), Some(2));
    }
    let template = |path: &str| {
        run(&[
            "verify",
            "--all",
            "--worklist",
            "bundle.json",
            "--before",
            "before",
            "--template",
            "--as-of",
            &date,
            "--export",
            path,
        ])
    };
    let templates = dir.0.join("templates");
    assert!(template("templates").status.success());
    assert!(!template("templates").status.success());
    assert_eq!(fs::read_dir(&templates).unwrap().count(), 2);
    for key in ["training", "sales"] {
        let file = templates.join(format!("{key}.csv"));
        let blank = fs::read_to_string(&file).unwrap();
        assert_eq!(
            blank.lines().skip(1).collect::<Vec<_>>(),
            ["basic", "pro"].map(|tier| format!("custom,{key},,{date},id-{key},,{tier},,,"))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&templates, &file] {
                assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
            }
        }
    }
    let last = before.join("training.csv");
    let source = fs::read(&last).unwrap();
    let capture = || {
        run(&[
            "snapshot",
            "--all",
            "--worklist",
            "bundle.json",
            "--export",
            "frozen.json",
        ])
    };
    fs::write(&last, "incomplete").unwrap();
    assert!(!capture().status.success() && !dir.0.join("frozen.json").exists());
    assert!(!template("partial").status.success() && !dir.0.join("partial").exists());
    fs::write(&last, source).unwrap();
    let captured = capture();
    assert!(captured.status.success(), "{}", text(&captured.stderr));
    let frozen = fs::read(dir.0.join("frozen.json")).unwrap();
    assert!(!text(&frozen).contains('@'));
    #[cfg(unix)]
    {
        let original = dir.0.join("original.csv");
        fs::rename(&last, &original).unwrap();
        std::os::unix::fs::symlink(&original, &last).unwrap();
        assert!(!template("linked").status.success() && !dir.0.join("linked").exists());
        fs::remove_file(&last).unwrap();
        fs::rename(original, &last).unwrap();
    }
    let blocked = || {
        let result = compare(&["--all"], "bad.json");
        assert_eq!(result.status.code(), Some(1), "{}", text(&result.stderr));
        assert!(result.stdout.is_empty() && !dir.0.join("bad.json").exists());
    };
    fs::write(observed.join("sales.csv"), effective("sales")).unwrap();
    blocked();
    let training = observed.join("training.csv");
    fs::write(&training, effective("sales")).unwrap();
    blocked();
    fs::write(&training, effective("training")).unwrap();
    let extra = before.join("extra.csv");
    fs::write(&extra, "").unwrap();
    blocked();
    fs::remove_file(extra).unwrap();
    let bundle = dir.0.join("bundle.json");
    let original = fs::read_to_string(&bundle).unwrap();
    fs::write(
        &bundle,
        original.replace("\"training\":", "\"../training\":"),
    )
    .unwrap();
    blocked();
    fs::write(&bundle, original.replace("\"basic\"", "\"wrong\"")).unwrap();
    blocked();
    fs::write(&bundle, original).unwrap();
    let mut hash = None;
    for (data, outcome, status, matched) in [
        (
            effective("training").replace("basic,true", "basic,false"),
            "differs",
            3,
            1,
        ),
        (effective("training"), "matches", 0, 2),
    ] {
        fs::write(&training, data).unwrap();
        let file = format!("{outcome}.json");
        let result = compare(&["--all"], &file);
        assert_eq!(
            result.status.code(),
            Some(status),
            "{}",
            text(&result.stderr)
        );
        let raw = fs::read_to_string(dir.0.join(&file)).unwrap();
        assert!(
            !raw.contains('@')
                && !raw.contains("id-training")
                && !text(&result.stdout).contains('@')
        );
        let receipt: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(receipt["kind"], "manual_portfolio_comparison");
        assert_eq!(receipt["matched"], matched);
        assert_eq!(receipt["needs_review"], 2 - matched);
        assert_eq!(receipt["profiles"]["training"]["records"]["2"], outcome);
        assert_eq!(receipt["profiles"]["sales"]["records"]["2"], "matches");
        assert_eq!(
            receipt["profiles"]["sales"]["worklist_sha256"],
            receipt["worklist_sha256"]
        );
        let digest = &receipt["profiles"]["training"]["observations_sha256"];
        assert_ne!(hash.replace(digest.clone()).as_ref(), Some(digest));
    }
    let single = run(&[
        "verify",
        "--app",
        "training",
        "--worklist",
        "bundle.json",
        "--before",
        "before/training.csv",
        "--observed",
        "observed/training.csv",
        "--as-of",
        &date,
        "--export",
        "single.json",
    ]);
    assert!(single.status.success(), "{}", text(&single.stderr));
    let read = |path: &str| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(dir.0.join(path)).unwrap()).unwrap()
    };
    assert_eq!(
        read("single.json"),
        read("matches.json")["profiles"]["training"]
    );
    assert!(read("matches.json").get("coverage").is_none());
    assert!(
        compare(&["--all", "--whole-inventory"], "whole.json")
            .status
            .success()
    );
    let whole = read("whole.json");
    assert_eq!(whole["version"], 2);
    assert_eq!(whole["coverage"], "whole_inventory");
    assert_eq!(
        whole["profiles"]["training"]["selected_records"],
        serde_json::json!([2])
    );
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("retired")).unwrap();
    let pin = sha256(&frozen);
    let replay = |scope: &[&str], path: &str| {
        let mut args = vec![
            "verify",
            "--worklist",
            "bundle.json",
            "--snapshot",
            "frozen.json",
            "--snapshot-sha256",
            &pin,
            "--observed",
            "observed",
            "--as-of",
            &date,
            "--export",
            path,
        ];
        args.extend_from_slice(scope);
        run(&args)
    };
    let partial = replay(&["--app", "training"], "bad.json");
    assert!(
        text(&partial.stderr).contains("snapshot does not match")
            && !dir.0.join("bad.json").exists()
    );
    let replayed = replay(&["--all"], "replay.json");
    assert!(replayed.status.success(), "{}", text(&replayed.stderr));
    let receipt = read("replay.json");
    assert_eq!(receipt["coverage"], "selection");
    assert_eq!(receipt["matched"], 2);
    for key in ["sales", "training"] {
        assert_eq!(receipt["profiles"][key]["snapshot_sha256"], pin);
        assert_eq!(
            receipt["profiles"][key]["records"],
            whole["profiles"][key]["records"]
        );
    }
    let digest = sha256(&fs::read(dir.0.join("replay.json")).unwrap());
    let historical = || {
        run(&[
            "app",
            "replay",
            "--snapshot",
            "frozen.json",
            "--snapshot-sha256",
            &pin,
            "--receipt",
            "replay.json",
            "--receipt-sha256",
            &digest,
            "--observed",
            "observed",
            "--worklist",
            "bundle.json",
            "--json",
        ])
    };
    let output = historical();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let summary: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(summary["coverage"], "selection");
    assert_eq!(summary["applications"]["custom"]["selected"]["matched"], 2);
    assert!(summary["applications"]["custom"]["unselected"].is_null());
    assert!(!text(&output.stdout).contains("sales") && !text(&output.stdout).contains("training"));
    fs::write(observed.join("extra.csv"), effective("sales")).unwrap();
    let refused = historical();
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    fs::remove_file(observed.join("extra.csv")).unwrap();
    fs::remove_file(observed.join("training.csv")).unwrap();
    let refused = historical();
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
}

#[test]
fn renewal_alerts_use_notice_dates_without_reading_inventory_or_exposing_accounts() {
    let dir = Workspace::new("renewal-alerts");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let scheduled = |path: &str| run(&["renewals", "--scheduled", "--export", path]);
    assert!(!scheduled("empty.json").status.success());
    assert!(!dir.0.join("empty.json").exists());
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir(&profiles).unwrap();
    let write = |key: &str, days: Option<i64>| {
        let mut config = format!(
            "version=1\napplication='custom'\nworkspace='{key}'\n\
            account='private-{key}'\ninbox='unavailable'\n[policy]\n"
        );
        if let Some(days) = days {
            let renewal = today
                .checked_add(jiff::Span::new().days(days + 30))
                .unwrap();
            config.push_str(&format!("[renewal]\ndate='{renewal}'\nnotice_days=30\n"));
        }
        fs::write(profiles.join(format!("{key}.toml")), config).unwrap();
    };
    write("later", Some(91));
    assert!(scheduled("clear.json").status.success());
    write("missing", None);
    assert_eq!(scheduled("gap.json").status.code(), Some(3));
    write("boundary", Some(90));
    write("expired", Some(-5));
    write("now", Some(0));
    let output = scheduled("due.json");
    assert_eq!(output.status.code(), Some(3), "{}", text(&output.stderr));
    let screen = text(&output.stdout);
    assert!(screen.contains("5 profiles | 3 matching | 1 without terms"));
    assert!(!screen.contains("boundary"));
    let file = dir.0.join("due.json");
    let saved = fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("private-") && !saved.contains("unavailable"));
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["within_days"], 90);
    assert_eq!(report["missing"], serde_json::json!(["missing"]));
    let notices = &report["notices"];
    assert_eq!(notices[0]["days_remaining"], -5);
    assert_eq!(notices[1]["notice_deadline"], today.to_string());
    assert_eq!(notices[2]["profile"], "boundary");
    assert_eq!(scheduled("due.json").status.code(), Some(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    let on_day = run(&["renewals", "--within", "0"]);
    assert!(on_day.status.success());
    let text = text(&on_day.stdout);
    assert!(
        text.contains("deadline passed")
            && text.contains("due today")
            && !text.contains("boundary")
    );
    assert!(!run(&["renewals", "--scheduled"]).status.success());
}

#[test]
fn renewal_pin_blocks_a_false_all_clear_before_writing_or_disclosing_a_replacement() {
    let dir = Workspace::new("renewal-continuity");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let capture = ["renewals", "--show-notice-pin", "--export", "review.json"];
    assert_eq!(run(&capture).status.code(), Some(1));
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir(&profiles).unwrap();
    let profile = |key, date| {
        format!(
            "version=1\napplication='figma'\nworkspace='{key}'\nconfig='{key}.toml'\n\
         [renewal]\ndate='{date}'\nnotice_days=30\n"
        )
    };
    fs::write(profiles.join("east.toml"), profile("east", "9999-01-01")).unwrap();
    let west = profiles.join("west.toml");
    fs::write(&west, profile("west", "2020-01-01")).unwrap();
    let shown = run(&capture);
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    let saved = fs::read_to_string(dir.0.join("review.json")).unwrap();
    assert!(!saved.contains(".toml"));
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["version"], 3);
    assert_eq!(report["notice_checked"], false);
    let pin = report["notice_pin"].as_str().unwrap();
    assert!(text(&shown.stdout).contains(pin));
    let check = |expected: &str, days: &str, file: &str| {
        run(&[
            "renewals",
            "--scheduled",
            "--within",
            days,
            "--expect-notice-pin",
            expected,
            "--export",
            file,
        ])
    };
    let due = check(&pin.to_uppercase(), "90", "due.json");
    assert_eq!(due.status.code(), Some(3));
    assert!(!text(&due.stdout).contains(pin) && !text(&due.stdout).contains("west"));
    let verified: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("due.json")).unwrap()).unwrap();
    assert_eq!(verified["notice_pin"], pin);
    assert_eq!(verified["notice_checked"], true);
    assert_eq!(verified["notices"][0]["profile"], "west");
    let refused = |expected: &str, days: &str| {
        let output = check(expected, days, "refused.json");
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty() && !dir.0.join("refused.json").exists());
        let message = text(&output.stderr);
        assert!(!message.contains(pin) && !message.contains("west"));
    };
    refused(pin, "0");
    refused("invalid", "90");
    fs::remove_file(&west).unwrap();
    refused(pin, "90");
    fs::write(&west, profile("west", "9999-01-01")).unwrap();
    refused(pin, "90");
    assert!(
        run(&["renewals", "--scheduled", "--export", "ordinary.json"])
            .status
            .success()
    );
    let old_format = fs::read_to_string(dir.0.join("ordinary.json")).unwrap();
    assert!(!old_format.contains("notice_pin") && !old_format.contains("notice_checked"));
    for args in [
        &[
            "renewals",
            "--scheduled",
            "--show-notice-pin",
            "--export",
            "invalid.json",
        ][..],
        &["renewals", "--show-notice-pin", "--expect-notice-pin", pin],
        &["renewals", "--scheduled", "--expect-notice-pin", pin],
    ] {
        assert_eq!(run(args).status.code(), Some(2));
    }
    assert!(!dir.0.join("invalid.json").exists());
}

#[test]
fn renewal_pin_binds_each_shared_member_but_counts_the_invoice_only_once() {
    let dir = shared_agreement("renewal-agreement");
    let profiles = dir.0.join("seatwise.d");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let capture = run(&[
        "renewals",
        "--within",
        "65535",
        "--show-notice-pin",
        "--export",
        "all.json",
    ]);
    assert!(capture.status.success(), "{}", text(&capture.stderr));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("all.json")).unwrap()).unwrap();
    assert_eq!(report["profiles"], 2);
    assert_eq!(report["notices"].as_array().unwrap().len(), 1);
    assert_eq!(report["notices"][0]["profile"], "agreement/suite");
    let pin = report["notice_pin"].as_str().unwrap();
    let check = || run(&["renewals", "--within", "65535", "--expect-notice-pin", pin]);
    let suite = profiles.join("agreements/suite.toml");
    let terms = fs::read_to_string(&suite).unwrap();
    fs::write(
        &suite,
        terms.replace(
            "\"custom/east\", \"gong/west\"",
            "\"gong/west\", \"custom/east\"",
        ),
    )
    .unwrap();
    assert!(check().status.success());
    fs::write(
        &suite,
        terms.replace("notice_days = 60", "notice_days = 61"),
    )
    .unwrap();
    assert!(text(&check().stderr).contains("renewal settings changed"));
    fs::write(&suite, terms).unwrap();
    let west = profiles.join("west.toml");
    let original = fs::read_to_string(&west).unwrap();
    fs::write(&west, format!("account='private-west'\n{original}")).unwrap();
    let drift = check();
    assert_eq!(drift.status.code(), Some(1));
    assert!(text(&drift.stderr).contains("renewal settings changed"));
    assert!(!text(&drift.stderr).contains("private-west"));
}

#[test]
fn renewal_calendar_is_a_private_filtered_snapshot_not_an_invitation() {
    let dir = Workspace::new("calendar");
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir(&profiles).unwrap();
    let write = |key: &str, date: &str, days: u16| {
        let config = format!(
            "version=1\napplication='custom'\nworkspace='hidden-{days}'\n\
            account='private-{days}'\ninbox='unavailable'\n[policy]\n\
            [renewal]\ndate='{date}'\nnotice_days={days}\n"
        );
        fs::write(profiles.join(format!("{key}.toml")), config).unwrap();
    };
    let run = |name: &str| run_in(&dir.0, &["renewals", "--within", "0", "--export", name]);
    write("later", "9999-12-31", 10);
    assert!(!run("empty.ics").status.success());
    assert!(!dir.0.join("empty.ics").exists());
    let key = "z".repeat(64);
    write(&key, "2024-03-01", 1);
    write("same-day", "2024-03-01", 0);
    fs::write(
        profiles.join("unknown.toml"),
        "version=1\napplication='custom'\nworkspace='no-terms'\n[policy]\n",
    )
    .unwrap();
    let result = run("review.ics");
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("2 matching | 1 without terms"));
    let path = dir.0.join("review.ics");
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
    assert!(raw.ends_with("END:VCALENDAR\r\n"));
    assert!(
        raw.split("\r\n")
            .all(|line| line.len() <= 75 && !line.contains(['\n', '\r']))
    );
    let calendar = raw.replace("\r\n ", "");
    let events = calendar
        .split("BEGIN:VEVENT\r\n")
        .skip(1)
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 3);
    for (event, date, label) in [
        (events[0], "20240229", format!("Notice deadline: {key}")),
        (events[1], "20240301", format!("Review renewal: {key}")),
        (events[2], "20240301", "Notice and renewal: same-day".into()),
    ] {
        assert!(event.contains(&format!("DTSTART;VALUE=DATE:{date}\r\n")));
        assert!(event.contains(&format!("SUMMARY:{label}\r\n")));
        for field in [
            "CLASS:PRIVATE",
            "STATUS:TENTATIVE",
            "TRANSP:TRANSPARENT",
            "END:VEVENT",
        ] {
            assert!(event.lines().any(|s| s == field));
        }
    }
    for omitted in [
        "unknown",
        "later",
        "private-",
        "hidden-",
        "unavailable",
        "ATTENDEE",
        "METHOD:",
        "VALARM",
    ] {
        assert!(!calendar.contains(omitted));
    }
    let ids = |s: &str| {
        s.lines()
            .filter(|s| s.starts_with("UID:"))
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(ids(&raw).len(), 3);
    assert!(run("again.ics").status.success());
    assert_eq!(
        ids(&raw),
        ids(&fs::read_to_string(dir.0.join("again.ics")).unwrap())
    );
    assert!(!run("review.ics").status.success());
    assert_eq!(raw, fs::read_to_string(&path).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(
        !run_in(
            &dir.0,
            &["renewals", "--scheduled", "--export", "scheduled.ics"]
        )
        .status
        .success()
    );
    assert!(!dir.0.join("scheduled.ics").exists());
    write("invalid", "0001-01-01", 5);
    assert!(!run("invalid.ics").status.success());
    assert!(!dir.0.join("invalid.ics").exists());
}

#[test]
fn figma_profiles_reject_conflicting_tenants_on_setup_and_after_policy_changes() {
    let dir = Workspace::new("figma-account");
    let policy = dir.0.join("seatwise.toml");
    fs::write(&policy, DIRECT).unwrap();
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let add = |account| {
        run(&[
            "app",
            "add",
            "figma",
            "--account",
            account,
            "--csv",
            "people.csv",
            "--as-of",
            "2026-12-20",
        ])
    };
    assert!(!add("456").status.success());
    assert!(!dir.0.join("seatwise.d/figma.toml").exists());
    assert!(add("123").status.success());
    assert!(run(&["app", "check", "figma", "--json"]).status.success());
    fs::write(
        &policy,
        ENTRA.replace("figma_tenant_id = \"123\"", "figma_tenant_id = \"456\""),
    )
    .unwrap();
    for args in [
        &["app", "check", "figma", "--json"][..],
        &["contracts", "list", "--json", "--export", "report.json"],
        &["audit", "--app", "figma", "--export", "report.json"],
        &["audit", "--all", "--export", "report.json"],
        &[
            "contracts",
            "snapshot",
            "--from-month",
            "2025-01",
            "--through-month",
            "2025-02",
            "--export",
            "report.json",
        ],
    ] {
        let result = run(args);
        let diagnostic = text(&result.stderr);
        assert!(
            diagnostic.contains("Figma tenant does not match"),
            "{diagnostic}"
        );
        assert!(!diagnostic.contains("456") && !diagnostic.contains("123"));
        assert!(!result.status.success() && !dir.0.join("report.json").exists());
    }
}

#[test]
fn repeated_subscription_bindings_block_renewal_and_invoice_totals_before_filtering() {
    let dir = mapped_workspace("overlap");
    let profiles = dir.0.join("seatwise.d");
    let training = profiles.join("training.toml");
    let first = format!(
        "account='dept-west'\n{}",
        fs::read_to_string(&training).unwrap()
    );
    fs::write(&training, &first).unwrap();
    let other = profiles.join("other.toml");
    fs::write(dir.0.join("paid.csv"),
        "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\ncustom,sample,2025-02,USD,10000,9000,true\n").unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let notices = [
        "renewals",
        "--scheduled",
        "--within",
        "0",
        "--export",
        "notices.json",
    ];
    let invoices = [
        "contracts",
        "reconcile",
        "--invoices",
        "paid.csv",
        "--export",
        "totals.json",
    ];
    for extra in [
        first.replace("dept-west", "east"),
        first
            .replace("dept-west", "DEPT-WEST")
            .replace("workspace = \"sample\"", "workspace = \"east\""),
    ] {
        fs::write(&other, extra).unwrap();
        for args in [&notices[..], &invoices[..]] {
            let output = run(args);
            assert_eq!(output.status.code(), Some(1));
            assert!(
                output.stdout.is_empty() && text(&output.stderr).contains("duplicate subscription")
            );
            assert!(!dir.0.join(args.last().unwrap()).exists());
        }
    }
    fs::write(
        &other,
        first.replace("application = \"custom\"", "application = \"gong\""),
    )
    .unwrap();
    assert!(matches!(run(&notices).status.code(), Some(0 | 3)));
    assert!(run(&invoices).status.success());
}

#[test]
fn mapped_contract_separates_topups_renewal_floors_and_inconsistent_inventory() {
    let dir = mapped_workspace("contracts");
    let args = ["audit", "--app", "training"];
    let normal = run_in(&dir.0, &args);
    let screen = text(&normal.stdout);
    assert!(
        screen.contains("current monthly 109.00")
            && screen.contains("next-month savings -4.50")
            && screen.contains("renewal savings 378.00")
            && screen.contains("without assignment changes USD 270.00 | from proposals USD 108.00"),
        "{screen}"
    );
    let deadline = run_in(&dir.0, &["renewals"]);
    assert!(text(&deadline.stdout).contains("2027-11-02"));
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path).unwrap();
    for edited in [
        config.replace("maximum = 5", "maximum = 2"),
        config.replace("purchased = 5", "purchased = 3"),
    ] {
        fs::write(&path, edited).unwrap();
        let out = run_in(&dir.0, &args);
        assert!(out.status.success() && text(&out.stdout).contains("No cost estimate"));
    }
    fs::write(
        &path,
        config
            .replace("prepaid", "per_assignment")
            .replace("purchased = 5, ", "")
            .replace("purchased = 2, ", ""),
    )
    .unwrap();
    let screen = text(&run_in(&dir.0, &args).stdout);
    assert!(screen.contains("next-month savings 9.00"));
    assert!(screen.contains("without assignment changes USD 0.00 | from proposals USD 108.00"));
}

#[test]
fn renewal_proposals_can_cost_more_than_keeping_every_assignment() {
    let dir = mapped_workspace("renewal-increase");
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path)
        .unwrap()
        .replace("minimum = 3", "minimum = 4");
    fs::write(&path, &config).unwrap();
    let run = || run_in(&dir.0, &["audit", "--app", "training"]);
    let screen = text(&run().stdout);
    assert!(screen.contains("renewal savings 162.00"));
    assert!(screen.contains("without assignment changes USD 270.00 | from proposals USD -108.00"));
    fs::write(&path, config.replace("days = 90", "days = 730")).unwrap();
    let screen = text(&run().stdout);
    assert!(screen.contains("proposals: 0"));
    assert!(screen.contains("without assignment changes USD 270.00 | from proposals USD 0.00"));
}

#[test]
fn included_assignments_are_not_purchases_or_discount_band_units() {
    let dir = mapped_workspace("included");
    let path = dir.0.join("seatwise.d/training.toml");
    let terms = fs::read_to_string(&path)
        .unwrap()
        .replace("prepaid", "per_assignment")
        .replace("purchased = 5, ", "")
        .replace(
            "purchased = 2",
            "included = 2, planned_additions = 2, bands = [{ after = 1, monthly_cents = 400 }]",
        );
    fs::write(&path, &terms).unwrap();
    let result = run_in(&dir.0, &["report", "--all", "--export", "included.json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("included.json")).unwrap()).unwrap();
    let bill = &data["reports"]["training"]["summary"]["billing"];
    assert_eq!(bill["current_monthly_cents"], 8200);
    assert_eq!(bill["next_month_savings_cents"], 1350);
    assert_eq!(bill["renewal_annual_savings_cents"], 16200);
    assert_eq!(bill["cost_avoidance_monthly_cents"], -270);
    let stock = &bill["inventory"]["basic"];
    assert_eq!(stock["assigned"], 1);
    assert_eq!(stock["projected"], 3);
    assert!(stock["purchased"].is_null() && stock["unused_now"].is_null());
    assert_eq!(stock["additional_needed"], 0);
    let list = run_in(&dir.0, &["contracts", "list"]);
    assert!(text(&list.stdout).contains("first 2 included"));
    let register: serde_json::Value =
        serde_json::from_slice(&run_in(&dir.0, &["contracts", "list", "--json"]).stdout).unwrap();
    let basic = &register["profiles"]["training"]["pricing"]["tiers"]["basic"];
    assert_eq!(register["with_tier_gaps"], 0);
    assert_eq!(basic["included"], 2);
    assert_eq!(basic["bands"][0]["monthly_cents"], 400);
    assert_eq!(basic["planned_additions"], 2);
    for invalid in [
        terms.replace("included = 2", "included = 6"),
        terms.replace("included = 2", "included = 2, minimum = 1"),
        terms
            .replace("per_assignment", "prepaid")
            .replace("minimum = 3", "minimum = 3, purchased = 5")
            .replace("included = 2", "included = 2, purchased = 4"),
        format!("{terms}\n[contract.commitment]\ntiers=['pro','basic']\nmaximum=12\n"),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(
            !run_in(&dir.0, &["app", "check", "training"])
                .status
                .success()
        );
    }
}

#[test]
fn unlimited_free_destinations_preserve_assignments_without_prepaid_stock_or_topups() {
    let dir = mapped_workspace("unlimited");
    let path = dir.0.join("seatwise.d/training.toml");
    let terms = fs::read_to_string(&path).unwrap().replace(
        "monthly_cents = 500, purchased = 2, maximum = 5",
        "monthly_cents = 0, unlimited = true",
    );
    let run = |args: &[&str]| run_in(&dir.0, args);
    fs::write(&path, &terms).unwrap();
    let result = run(&["report", "--all", "--export", "unlimited.json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("unlimited.json")).unwrap()).unwrap();
    let free = &report["reports"]["training"]["summary"]["billing"]["inventory"]["basic"];
    assert_eq!(free["assigned"], 1);
    assert_eq!(free["projected"], 3);
    assert!(free["purchased"].is_null());
    let costs = &report["totals"]["currencies"]["USD"];
    assert_eq!(costs["prepaid"]["purchased"], 5);
    assert_eq!(costs["prepaid"]["reclaimable"], 2);
    assert_eq!(costs["prepaid"]["additional_needed"], 0);
    assert_eq!(costs["next_month_savings_cents"], 0);
    assert_eq!(costs["renewal_split"]["from_changes_cents"], 21600);
    assert!(run(&["app", "history", "unlimited.json"]).status.success());
    for invalid in [
        terms.replace("unlimited = true", "unlimited = false"),
        terms.replace("monthly_cents = 0,", "monthly_cents = 1,"),
        terms.replace("unlimited = true", "unlimited = true, purchased = 0"),
        terms.replace("unlimited = true", "unlimited = true, maximum = 5"),
        format!("{terms}\n[contract.commitment]\ntiers=['pro','basic']\nmaximum=10\n"),
        format!(
            "{terms}\n[contract.true_up]\nstart='2025-01-01'\nfrequency='annual'\ntiers.basic={{opening=0,annual_cents=100}}\n"
        ),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(!run(&["contracts", "list"]).status.success());
    }
}

#[test]
fn shared_commitments_price_each_scenario_without_creating_spare_licenses() {
    let dir = mapped_workspace("seat-commitment");
    let path = dir.0.join("seatwise.d/training.toml");
    let terms = format!(
        "{}\n[contract.commitment]\ntiers=['pro','basic']\nminimum=7\nmaximum=8\nshortfall_monthly_cents=500\n",
        fs::read_to_string(&path).unwrap()
    );
    let run = |args: &[&str]| run_in(&dir.0, args);
    fs::write(&path, &terms).unwrap();
    let list = run(&["contracts", "list"]);
    assert!(
        text(&list.stdout).contains("Combined billable seats (pro, basic): minimum 7 | maximum 8")
    );
    let result = run(&["report", "--all", "--export", "shared.json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("shared.json")).unwrap()).unwrap();
    let costs = &saved["totals"]["currencies"]["USD"];
    assert_eq!(costs["current_monthly_cents"], 10900);
    assert_eq!(costs["next_month_savings_cents"], -450);
    assert_eq!(costs["renewal_annual_savings_cents"], 32400);
    assert_eq!(
        costs["renewal_split"],
        serde_json::json!({
            "without_changes_cents":16200, "from_changes_cents":16200
        })
    );
    assert_eq!(costs["prepaid"]["reclaimable"], 2);
    assert_eq!(costs["prepaid"]["additional_needed"], 1);
    assert!(run(&["app", "history", "shared.json"]).status.success());

    let per_assignment = terms
        .replace("prepaid", "per_assignment")
        .replace("purchased = 5, ", "planned_additions = 2, ")
        .replace("purchased = 2, ", "");
    fs::write(&path, per_assignment).unwrap();
    let audit = ["audit", "--app", "training"];
    let screen = text(&run(&audit).stdout);
    assert!(
        screen.contains("current monthly 95.50")
            && screen.contains("next-month savings 13.50")
            && screen.contains("monthly cost avoidance on planned additions: USD 13.50"),
        "{screen}"
    );
    for capped in [
        terms.replace("maximum=8", "maximum=7"),
        terms.replace("purchased = 5", "purchased = 5, planned_additions = 3"),
    ] {
        fs::write(&path, capped).unwrap();
        let result = run(&audit);
        assert!(
            result.status.success()
                && text(&result.stdout).contains("exceed the shared allocation cap")
        );
    }
    for invalid in [
        terms.replace("'pro','basic'", "'pro','pro'"),
        terms.replace("'basic'", "'unknown'"),
        terms.replace("maximum=8", "maximum=6"),
        terms.replace("minimum=7", "minimum=0"),
        terms.replace(
            "monthly_cents = 500",
            "monthly_cents = 500, bands = [{ after=3, monthly_cents=400 }]",
        ),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(!run(&["contracts", "list"]).status.success());
    }
}

#[test]
fn graduated_prices_respect_spend_floor_and_separate_growth_from_topups() {
    let dir = mapped_workspace("bands");
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path).unwrap()
        .replace("discount_bps = 1000", "discount_bps = 1000\nminimum_monthly_cents = 8000\nproration = { remaining_days = 5, period_days = 30 }")
        .replace("purchased = 5", "purchased = 5, planned_additions = 2, bands = [{ after = 3, monthly_cents = 1500 }]");
    fs::write(&path, &config).unwrap();
    let result = run_in(
        &dir.0,
        &["audit", "--app", "training", "--export", "costs.json"],
    );
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("costs.json")).unwrap()).unwrap();
    let bill = &data["summary"]["billing"];
    assert_eq!(bill["current_monthly_cents"], 10000);
    assert_eq!(bill["next_month_savings_cents"], -450);
    assert_eq!(bill["renewal_annual_savings_cents"], 12000);
    assert_eq!(bill["renewal_split"]["without_changes_cents"], 12000);
    assert_eq!(bill["renewal_split"]["from_changes_cents"], 0);
    assert_eq!(bill["prorated_top_up_cents"], 75);
    assert_eq!(bill["cost_avoidance_monthly_cents"], 1350);
    let portfolio = run_in(&dir.0, &["report", "--all", "--export", "portfolio.json"]);
    assert!(portfolio.status.success(), "{}", text(&portfolio.stderr));
    assert!(text(&portfolio.stdout).contains("monthly cost avoidance USD 13.50"));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("portfolio.json")).unwrap()).unwrap();
    let costs = &saved["totals"]["currencies"]["USD"];
    assert_eq!(costs["growth"]["cost_avoidance_monthly_cents"], 1350);
    assert_eq!(costs["next_month_savings_cents"], -450);
    assert!(
        run_in(&dir.0, &["app", "history", "portfolio.json"])
            .status
            .success()
    );
    for bad in [
        config.replace("after = 3", "after = 0"),
        config.replace("1500", "2500"),
        config.replace("remaining_days = 5", "remaining_days = 31"),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(!run_in(&dir.0, &["contracts", "list"]).status.success());
    }
}

#[test]
fn measured_charges_use_prior_month_blocks_and_never_inflate_license_savings() {
    let dir = mapped_workspace("meters");
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path)
        .unwrap()
        .replace("version = 1", "version = 1\nusage = \"usage.csv\"")
        .replace("2026-12-20", "2026-01-31");
    let config = format!(
        "{config}\n[contract.meters]\n\
        hosts = {{ basis = 'active_users', included = 2, block_size = 1, block_cents = 120 }}\n\
        credits = {{ basis = 'consumption', included = 100, block_size = 10, block_cents = 55 }}\n"
    );
    fs::write(&path, &config).unwrap();
    let csv = "application,workspace,month,meter,basis,units\n\
        custom,sample,2025-12,hosts,active_users,4\n\
        custom,sample,2025-12,credits,consumption,111\n";
    let usage = dir.0.join("usage.csv");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let audit = ["audit", "--app", "training"];
    assert!(!run(&audit).status.success());
    for bad in [
        csv.replace("sample", "west"),
        csv.replace("2025-12", "2026-01"),
        csv.replace("hosts,active_users", "hosts,consumption"),
        csv.replace("credits,consumption", "hosts,active_users"),
        csv.replace("111", "18446744073709551615"),
        csv.lines().take(2).collect::<Vec<_>>().join("\n"),
    ] {
        fs::write(&usage, bad).unwrap();
        let result = run(&audit);
        assert!(result.status.success() && text(&result.stdout).contains("No cost estimate"));
    }
    fs::write(&usage, csv).unwrap();
    let result = run(&["report", "--all", "--export", "meters.csv"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report = fs::read_to_string(dir.0.join("meters.csv")).unwrap();
    assert!(
        report.contains("USD,112.50,") && report.contains("2025-12,2.40,1.10"),
        "{report}"
    );
    let without = run(&audit);
    fs::write(
        &usage,
        csv.replace("111", "99").replace("users,4", "users,2"),
    )
    .unwrap();
    let included = run(&audit);
    assert!(text(&included.stdout).contains("current monthly 109.00"));
    let savings = |r: &std::process::Output| {
        text(&r.stdout)
            .split_once("estimated next-month savings ")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(savings(&without), savings(&included));
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let month = today.first_of_month().yesterday().unwrap().to_string();
    let fresh = csv.replace("2025-12", &month[..7]);
    fs::write(&usage, &fresh).unwrap();
    fs::write(&path, config.replace("2026-01-31", &today.to_string())).unwrap();
    assert!(
        run(&[
            "audit",
            "--app",
            "training",
            "--report-details",
            "records",
            "--export",
            "audit.json"
        ])
        .status
        .success()
    );
    let select = [
        "review",
        "--app",
        "training",
        "--from",
        "audit.json",
        "--record",
        "2",
        "--export",
        "work.json",
    ];
    // Both readings round to the same block charge, but the underlying evidence changed.
    fs::write(&usage, fresh.replace("consumption,111", "consumption,112")).unwrap();
    assert!(!run(&select).status.success() && !dir.0.join("work.json").exists());
    fs::write(&usage, &fresh).unwrap();
    assert!(run(&select).status.success());
    fs::write(&path, config.replace("block_size = 10", "block_size = 0")).unwrap();
    assert!(!run(&audit).status.success());
}

#[test]
fn financial_statements_must_be_regular_files_within_the_evidence_limit() {
    let dir = mapped_workspace("statement-limits");
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path).unwrap();
    fs::write(path, format!("{config}\n[contract.true_up]\nstart='2024-01-01'\nfrequency='annual'\ntiers.pro={{opening=5,annual_cents=21600}}\n")).unwrap();
    fs::File::create(dir.0.join("oversized.csv"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let template = run_in(
        &dir.0,
        &[
            "contracts",
            "template",
            "training",
            "--out",
            "peak.offer.toml",
        ],
    );
    assert!(template.status.success(), "{}", text(&template.stderr));
    for command in [
        vec!["contracts", "true-up", "--app", "training", "--peaks"],
        vec![
            "contracts",
            "true-up",
            "--app",
            "training",
            "--terms",
            "peak.offer.toml",
            "--peaks",
        ],
        vec!["contracts", "reconcile", "--invoices"],
    ] {
        for source in ["seatwise.d", "oversized.csv"] {
            let mut args = command.clone();
            args.extend([source, "--export", "totals.json"]);
            let output = run_in(&dir.0, &args);
            assert!(!output.status.success() && output.stdout.is_empty());
            assert!(text(&output.stderr).contains("regular file of at most 64 MiB"));
            assert!(!dir.0.join("totals.json").exists());
        }
    }
}

#[test]
fn peak_offer_compares_annual_charges_without_publishing_partial_results() {
    let dir = mapped_workspace("peak-offer");
    let path = dir.0.join("seatwise.d/training.toml");
    let profile = format!(
        "{}\n[contract.true_up]\nstart='2024-01-01'\nfrequency='annual'\ntiers.pro={{opening=5,annual_cents=21600}}\n",
        fs::read_to_string(&path).unwrap()
    );
    fs::write(&path, &profile).unwrap();
    let offered = profile[profile.find("[contract]").unwrap()..].replace("21600", "16200");
    let terms = dir.0.join("terms.toml");
    let statement = dir.0.join("statement.csv");
    let header = "application,workspace,currency,start,end_exclusive,license,peak\n";
    let row = "custom,sample,USD,2024-01-01,2025-01-01,pro,9\n";
    let valid = format!("{header}{row}");
    let compare = || {
        run_in(
            &dir.0,
            &[
                "contracts",
                "true-up",
                "--app",
                "training",
                "--peaks",
                "statement.csv",
                "--terms",
                "terms.toml",
                "--json",
                "--export",
                "comparison.json",
            ],
        )
    };
    let export = dir.0.join("comparison.json");
    let refuse = || {
        let result = compare();
        assert!(!result.status.success() && result.stdout.is_empty() && !export.exists());
    };
    fs::write(&statement, &valid).unwrap();
    fs::write(&terms, &offered).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&terms)
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    refuse();
    fs::write(&terms, &offered).unwrap();
    for invalid in [
        header.to_owned(),
        format!("{valid}{row}"),
        valid.replace("sample", "other"),
        format!("{valid}custom,sample,USD,2025-01-01,2026-01-01,pro,9\n"),
    ] {
        fs::write(&statement, invalid).unwrap();
        refuse();
    }
    fs::write(&statement, &valid).unwrap();
    let result = compare();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let bytes = fs::read(&export).unwrap();
    assert_eq!(
        report,
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
    );
    assert_eq!(report["current"]["estimated_charge_cents"], 86400);
    assert_eq!(report["proposed"]["estimated_charge_cents"], 64800);
    assert_eq!(report["difference_cents"], -21600);
    let occupied = compare();
    assert!(!occupied.status.success() && occupied.stdout.is_empty());
    assert_eq!(fs::read(export).unwrap(), bytes);
    assert_eq!(fs::read_to_string(path).unwrap(), profile);
    assert_eq!(fs::read_to_string(terms).unwrap(), offered);
    assert_eq!(fs::read_to_string(statement).unwrap(), valid);
}

#[test]
fn peak_true_up_preserves_high_water_counts_and_separates_charges_from_savings() {
    let dir = mapped_workspace("true-up");
    let path = dir.0.join("seatwise.d/training.toml");
    let terms = format!(
        "{}\n[contract.true_up]\nstart = \"2024-01-01\"\nfrequency = \"quarterly\"\ntiers.pro = {{ opening = 5, annual_cents = 21600 }}\n",
        fs::read_to_string(&path).unwrap()
    );
    let header = "application,workspace,currency,start,end_exclusive,license,peak\n";
    let q1 = "custom,sample,USD,2024-01-01,2024-04-01,pro,7\n";
    let q2 = "custom,sample,USD,2024-04-01,2024-07-01,pro,6\n";
    let q3 = "custom,sample,USD,2024-07-01,2024-10-01,pro,8\n";
    let q4 = "custom,sample,USD,2024-10-01,2025-01-01,pro,9\n";
    let csv = format!("{header}{q4}{q2}{q3}{q1}");
    let estimate = |data: &str, name: &str| {
        fs::write(dir.0.join("peaks.csv"), data).unwrap();
        run_in(
            &dir.0,
            &[
                "contracts",
                "true-up",
                "--app",
                "training",
                "--peaks",
                "peaks.csv",
                "--export",
                name,
            ],
        )
    };
    assert!(!estimate(&csv, "peak.json").status.success());
    fs::write(&path, &terms).unwrap();
    for bad in [
        csv.replace(q2, ""),
        format!("{csv}{q3}"),
        csv.replace("2024-04-01", "2024-04-02"),
        csv.replace("sample", "another"),
        csv.replace("USD", "CAD"),
        csv.replace("pro", "basic"),
    ] {
        let output = estimate(&bad, "peak.json");
        assert!(
            !output.status.success()
                && output.stdout.is_empty()
                && !dir.0.join("peak.json").exists()
        );
    }
    let output = estimate(&csv, "peak.json");
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("estimated term-to-date overage USD 378.00"));
    let data = fs::read(dir.0.join("peak.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(saved["estimated_charge_cents"], 37800);
    assert_eq!(saved["periods"][1]["additional"], 0);
    assert_eq!(saved["periods"][2]["covered"], 7);
    assert_eq!(saved["periods"][3]["charge_cents"], 0);
    assert!(!estimate(&csv, "peak.json").status.success());
    assert_eq!(fs::read(dir.0.join("peak.json")).unwrap(), data);
    fs::write(&path, terms.replace("quarterly", "annual")).unwrap();
    assert!(!estimate(&csv, "year.json").status.success());
    let annual = format!("{header}custom,sample,USD,2024-01-01,2025-01-01,pro,9\n");
    let output = estimate(&annual, "year.json");
    assert!(output.status.success() && text(&output.stdout).contains("overage USD 864.00"));
}

fn shared_agreement(label: &str) -> Workspace {
    let dir = Workspace::new(label);
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir_all(profiles.join("agreements")).unwrap();
    fs::write(
        profiles.join("agreements/suite.toml"),
        r#"
id = "suite"
currency = "USD"
members = ["custom/east", "gong/west"]
minimum_monthly_cents = 6800
fixed_monthly_cents = 500
[renewal]
date = "2028-01-01"
notice_days = 60
"#,
    )
    .unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    for (key, app, terms, rows) in [
        (
            "east",
            "custom",
            r#"
[policy.licenses.pro]
inactive = "downgrade"
target = "basic"
[policy.licenses.basic]
inactive = "keep"
[contract]
currency = "USD"
model = "prepaid"
tiers.pro = { monthly_cents = 2000, purchased = 3 }
tiers.basic = { monthly_cents = 500, purchased = 0 }
"#,
            "jo@example.com,pro,false,2020-01-01,2020-02-02\npat@example.com,pro,true,2020-01-01,2020-02-02\n",
        ),
        (
            "west",
            "gong",
            r#"
[policy.licenses.standard]
inactive = "unassign"
[contract]
currency = "USD"
model = "per_assignment"
tiers.standard = { monthly_cents = 3000 }
"#,
            "kim@example.com,standard,false,2020-01-01,2020-02-02\n",
        ),
    ] {
        fs::write(profiles.join(format!("{key}.toml")), format!(
            "version=1\napplication='{app}'\nworkspace='{key}'\ncsv='{key}.csv'\nas_of='{today}'\nagreement='suite'\n{terms}"
        )).unwrap();
        fs::write(
            dir.0.join(format!("{key}.csv")),
            format!("email,license,protected,assigned_on,last_active\n{rows}"),
        )
        .unwrap();
    }
    dir
}

#[test]
fn contract_comparison_prices_the_whole_invoice_and_preserves_private_inputs() {
    use serde_json::{Value, json};

    let dir = shared_agreement("compare-shared");
    let path = |file: &str| dir.0.join(file);
    let files = [
        "seatwise.d/east.toml",
        "seatwise.d/west.toml",
        "seatwise.d/agreements/suite.toml",
        "east.csv",
        "west.csv",
    ];
    let saved = files.map(|file| fs::read(path(file)).unwrap());
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let workspace = seatwise::apps::portfolio::Workspace::from_files(
        files.into_iter().zip(saved.iter().map(Vec::as_slice)),
    )
    .unwrap();
    let offer = "[contract]\ncurrency='USD'\nmodel='prepaid'\n\
        tiers.pro={monthly_cents=2500,purchased=3}\ntiers.basic={monthly_cents=500,purchased=0}";
    fs::write(path("offer.toml"), offer).unwrap();
    let args = ["contracts", "compare", "east", "--terms", "offer.toml"];
    let run = |extra: &[&str]| run_in(&dir.0, &[&args[..], extra].concat());
    let output = run(&["--json", "--export", "quote.json"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report,
        serde_json::to_value(workspace.compare_pricing(today, "east", offer).unwrap()).unwrap()
    );
    let exported = fs::read(path("quote.json")).unwrap();
    assert_eq!(report, serde_json::from_slice::<Value>(&exported).unwrap());
    assert_eq!(report["kind"], "contract_comparison");
    assert_eq!(report["version"], 1);
    assert!(report.get("unchanged").is_none());
    assert_eq!(report["invoice_profiles"], json!(["east", "west"]));
    assert_eq!(
        report["current"]["currencies"]["USD"]["current_monthly_cents"],
        9500
    );
    assert_eq!(
        report["proposed"]["currencies"]["USD"]["current_monthly_cents"],
        11000
    );
    assert_eq!(
        report["difference"],
        json!({
            "currency":"USD","monthly_cents":1500,"next_month_cents":1200,"renewal_annual_cents":0
        })
    );
    let screen = text(&run(&[]).stdout);
    assert!(screen.contains("15.00 more per month") && screen.contains("12.00 more next month"));
    assert!(screen.contains("from proposals USD"));
    let retained = text(&run(&["--unchanged"]).stdout);
    assert!(retained.contains("without assignment changes USD 240.00"));
    assert!(!retained.contains("proposals"));
    let held: Value = serde_json::from_slice(&run(&["--unchanged", "--json"]).stdout).unwrap();
    assert_eq!(held["version"], 2);
    assert_eq!(held["unchanged"], true);
    assert_eq!(
        held,
        serde_json::to_value(
            workspace
                .compare_pricing_unchanged(today, "east", offer)
                .unwrap()
        )
        .unwrap()
    );
    assert_eq!(held["current"]["changes"], 0);
    assert_eq!(held["proposed"]["changes"], 0);
    assert_eq!(
        held["difference"],
        json!({
            "currency":"USD","monthly_cents":1500,"next_month_cents":1500,"renewal_annual_cents":12000
        })
    );
    for private in ["@", ".csv", "offer.toml", "review_id", "records"] {
        assert!(!screen.contains(private) && !report.to_string().contains(private));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path("quote.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    let failed = run(&["--json", "--export", "quote.json"]);
    assert!(!failed.status.success() && failed.stdout.is_empty());
    let wrong_config = run(&["--config", "another.toml", "--json"]);
    assert!(!wrong_config.status.success() && wrong_config.stdout.is_empty());
    assert_eq!(fs::read(path("quote.json")).unwrap(), exported);
    assert_eq!(saved, files.map(|file| fs::read(path(file)).unwrap()));
    assert_eq!(fs::read_dir(path("seatwise.d")).unwrap().count(), 3);
    for invalid in [
        offer.replace("USD", "EUR"),
        format!("{offer}\nfixed_monthly_cents=1"),
        format!("[policy]\ndays=5\n{offer}"),
        format!("account='unwanted'\n{offer}"),
        format!("{offer}\nunknown=true"),
        format!("{offer}\n{offer}"),
        format!("{offer}\n#{}", "x".repeat(1024 * 1024)),
    ] {
        fs::write(path("offer.toml"), &invalid).unwrap();
        assert!(workspace.compare_pricing(today, "east", &invalid).is_err());
        let rejected = run(&["--json", "--export", "invalid.json"]);
        assert_eq!(rejected.status.code(), Some(1));
        assert!(rejected.stdout.is_empty() && !path("invalid.json").exists());
    }
    for unavailable in [
        offer.replace("tiers.basic", "tiers.spare"),
        offer.replace("500,purchased=0", "2800,purchased=0"),
    ] {
        fs::write(path("offer.toml"), unavailable).unwrap();
        let report: Value = serde_json::from_slice(&run(&["--json"]).stdout).unwrap();
        assert_eq!(report["proposed"]["currencies"], json!({}));
        assert_eq!(report["proposed"]["without_estimate"], 2);
        assert!(report["proposed"]["limitation"].is_string() && report["difference"].is_null());
        let retained: Value =
            serde_json::from_slice(&run(&["--json", "--unchanged"]).stdout).unwrap();
        assert_eq!(retained, held);
    }
    fs::write(
        path("offer.toml"),
        offer.replace("tiers.pro", "tiers.spare"),
    )
    .unwrap();
    let missing: Value = serde_json::from_slice(&run(&["--json", "--unchanged"]).stdout).unwrap();
    assert!(missing["difference"].is_null() && missing["proposed"]["cost"].is_null());
    fs::write(
        path("offer.toml"),
        offer.replace("purchased=3", "purchased=4"),
    )
    .unwrap();
    let shared = format!(
        "{}\n[commitment]\ntiers=['custom/east/pro','gong/west/standard']\nmaximum=4",
        text(&saved[2])
    );
    fs::write(path(files[2]), shared).unwrap();
    let blocked: Value = serde_json::from_slice(&run(&["--json"]).stdout).unwrap();
    assert_eq!(
        blocked["proposed"]["agreements"]["suite"]["above_cap"],
        true
    );
    assert!(blocked["difference"].is_null());
    let held: Value = serde_json::from_slice(&run(&["--unchanged", "--json"]).stdout).unwrap();
    assert_eq!(held["proposed"]["agreements"]["suite"]["above_cap"], true);
    assert!(held["difference"].is_null());
    fs::write(
        path(files[1]),
        text(&saved[1]).replace(&today.to_string(), &today.yesterday().unwrap().to_string()),
    )
    .unwrap();
    let failed = run(&["--json"]);
    assert!(!failed.status.success() && failed.stdout.is_empty());
    assert!(text(&failed.stderr).contains("same UTC"));
}

#[test]
fn contract_comparison_keeps_figma_policy_and_distinguishes_missing_from_free() {
    use serde_json::Value;

    let dir = Workspace::new("compare-figma");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(dir.0.join("seatwise.d/design.toml"),
        "version=1\napplication='figma'\nworkspace='studio'\nconfig='policy.toml'\ncsv='people.csv'\nas_of='2026-12-20'").unwrap();
    fs::copy("examples/people.sample.csv", dir.0.join("people.csv")).unwrap();
    let policy = dir.0.join("policy.toml");
    fs::write(&policy, "figma_plan='organization'").unwrap();
    let run = |terms: &str| {
        fs::write(dir.0.join("offer.toml"), terms).unwrap();
        run_in(
            &dir.0,
            &[
                "contracts",
                "compare",
                "design",
                "--terms",
                "offer.toml",
                "--json",
            ],
        )
    };
    let first: Value = serde_json::from_slice(&run(PREPAID).stdout).unwrap();
    assert!(first["difference"].is_null() && first["current"]["limitation"].is_string());
    assert_eq!(
        first["proposed"]["currencies"]["USD"]["current_monthly_cents"],
        22600
    );
    assert_eq!(
        first["proposed"]["currencies"]["USD"]["next_month_savings_cents"],
        -1000
    );
    assert_eq!(
        fs::read_to_string(&policy).unwrap(),
        "figma_plan='organization'"
    );
    fs::write(&policy, PREPAID).unwrap();
    let free = "[billing]\nmodel='per_assignment'\ncurrency='USD'\nmonthly_price_cents={full=0,dev=0,collab=0}";
    let quote: Value = serde_json::from_slice(&run(free).stdout).unwrap();
    assert_eq!(quote["difference"]["monthly_cents"], -22600);
    assert_eq!(quote["difference"]["next_month_cents"], -23600);
    assert_eq!(quote["proposed"]["changes"], quote["current"]["changes"]);
    let held = run_in(
        &dir.0,
        &[
            "contracts",
            "compare",
            "design",
            "--terms",
            "offer.toml",
            "--unchanged",
            "--json",
        ],
    );
    let held: Value = serde_json::from_slice(&held.stdout).unwrap();
    assert_eq!(held["current"]["changes"], 0);
    assert_eq!(held["current"]["reviews"], quote["current"]["reviews"]);
    assert_eq!(held["difference"]["next_month_cents"], -22600);
    assert_eq!(held["difference"]["renewal_annual_cents"], -241800);
    let insufficient: Value =
        serde_json::from_slice(&run(&PREPAID.replace("full = 8", "full = 1")).stdout).unwrap();
    assert!(insufficient["proposed"]["limitation"].is_string());
    assert!(insufficient["difference"].is_null());
    for invalid in [
        format!("{DIRECT}\n{PREPAID}"),
        PREPAID.replace("USD", "usd"),
        free.replace("per_assignment", "prepaid"),
    ] {
        let failed = run(&invalid);
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty());
    }
    assert_eq!(fs::read_to_string(policy).unwrap(), PREPAID);
}

#[test]
fn pricing_templates_copy_only_negotiated_terms_and_never_become_settings() {
    let dir = shared_agreement("offer-templates");
    let path = |name: &str| dir.0.join(name);
    let template = |profile: &str, to: &str, extra: &[&str]| {
        run_in(
            &dir.0,
            &[&["contracts", "template", profile, "--out", to][..], extra].concat(),
        )
    };
    let design = "version=1\napplication='figma'\nworkspace='studio'\nconfig='private.toml'";
    fs::write(path("seatwise.d/design.toml"), design).unwrap();
    fs::write(path("private.toml"), format!("{DIRECT}\n{PREPAID}")).unwrap();
    fs::remove_file(path("east.csv")).unwrap();
    for (key, name, table, flags) in [
        ("design", "design.offer.toml", "billing", &[][..]),
        ("east", "rates.offer.toml", "contract", &[]),
        ("west", "suite.offer.toml", "agreement", &["--agreement"]),
    ] {
        let made = template(key, name, flags);
        assert!(made.status.success(), "{}", text(&made.stderr));
        let data = fs::read_to_string(path(name)).unwrap();
        let parsed: toml::Table = toml::from_str(&data).unwrap();
        assert_eq!(parsed.len(), 1);
        let terms = &parsed[table];
        match table {
            "billing" => assert_eq!(terms["purchased"]["full"].as_integer(), Some(8)),
            "contract" => assert_eq!(terms["tiers"]["basic"]["purchased"].as_integer(), Some(0)),
            _ => assert_eq!(terms["minimum_monthly_cents"].as_integer(), Some(6800)),
        }
        for private in [
            "tenant_id",
            "allowed_user_ids",
            ".csv",
            "policy",
            "members",
            "renewal",
            "@",
        ] {
            assert!(!data.contains(private) && !text(&made.stdout).contains(private));
        }
        assert!(!template("west", name, &[]).status.success());
        assert_eq!(fs::read_to_string(path(name)).unwrap(), data);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path(name)).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
    for name in [
        "seatwise.toml",
        "seatwise.d/bad.offer.toml",
        "seatwise.d/agreements/bad.offer.toml",
    ] {
        let refused = template("east", name, &[]);
        assert!(!refused.status.success() && !path(name).exists());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("seatwise.d", path("alias")).unwrap();
        assert!(
            !template("east", "alias/new.offer.toml", &[])
                .status
                .success()
        );
        assert!(!path("seatwise.d/new.offer.toml").exists());
    }
    let out = "new.offer.toml";
    for flags in [
        &["--agreement"][..],
        &["--directory", "unused.csv"],
        &["--config", "unused.toml"],
    ] {
        assert!(!template("design", out, flags).status.success());
    }
    fs::write(path("private.toml"), DIRECT).unwrap();
    assert!(!template("design", out, &[]).status.success());
    fs::write(
        path("seatwise.d/design.toml"),
        design.replace("private.toml", out),
    )
    .unwrap();
    assert!(!template("east", out, &[]).status.success());
    assert!(!path(out).exists());
}

#[test]
fn contract_register_lists_shared_terms_once_and_native_stock_without_inventories() {
    use serde_json::{Value, json};

    let dir = shared_agreement("contract-register");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let profiles = dir.0.join("seatwise.d");
    for file in ["east.csv", "west.csv"] {
        fs::remove_file(dir.0.join(file)).unwrap();
    }
    fs::write(
        profiles.join("training.toml"),
        include_str!("../examples/connector.toml"),
    )
    .unwrap();
    fs::write(
        profiles.join("design.toml"),
        "version=1\napplication='figma'\nworkspace='studio'\nconfig='private.toml'\ninbox='people'",
    )
    .unwrap();
    fs::write(dir.0.join("private.toml"), format!("{DIRECT}\n{PREPAID}")).unwrap();
    let args = ["contracts", "list", "--json", "--export", "terms.json"];
    let output = run(&args);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let path = dir.0.join("terms.json");
    let original = fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&original).unwrap(), report);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    assert_eq!(report["kind"], "contract_register");
    assert_eq!(report["version"], 1);
    assert_eq!(report["contracts"], 3);
    assert_eq!(report["without_pricing"], 1);
    assert_eq!(report["with_tier_gaps"], 0);
    assert_eq!(report["without_renewal"], 2);
    let rows = &report["profiles"];
    assert_eq!(rows.as_object().unwrap().len(), 4);
    assert_eq!(rows["training"]["pricing"], Value::Null);
    assert_eq!(rows["design"]["plan"], "enterprise");
    let figma = &rows["design"]["pricing"];
    assert_eq!(figma["source"], "figma");
    assert_eq!(
        figma["tiers"]["Full"],
        json!({"monthly_cents":2450,"purchased":8})
    );
    assert_eq!(
        figma["tiers"]["View"],
        json!({"monthly_cents":0,"purchased":null})
    );
    assert_eq!(rows["east"]["pricing"]["tiers"]["basic"]["purchased"], 0);
    assert_eq!(rows["west"]["pricing"]["model"], "per_assignment");
    for key in ["east", "west"] {
        assert_eq!(rows[key]["agreement"], "suite");
        assert!(rows[key]["renewal"].is_null() && rows[key]["notice_deadline"].is_null());
    }
    assert_eq!(report["agreements"].as_object().unwrap().len(), 1);
    let suite = &report["agreements"]["suite"];
    assert_eq!(suite["fixed_monthly_cents"], 500);
    assert_eq!(suite["renewal"]["notice_days"], 60);
    assert_eq!(suite["notice_deadline"], "2027-11-02");
    let screen = text(&run(&["contracts"]).stdout);
    assert_eq!(screen, text(&run(&["contracts", "list"]).stdout));
    assert_eq!(screen.matches("give notice by 2027-11-02").count(), 1);
    assert!(screen.contains("Full: 2450 cents/month | purchased 8"));
    for private in [
        "demo-team",
        "private.toml",
        "allowed_user_ids",
        "tenant_id",
        "123",
        "last_login",
        ".csv",
        "@",
    ] {
        assert!(
            !screen.contains(private) && !report.to_string().contains(private),
            "{private}"
        );
    }
    for invalid in [
        args,
        ["contracts", "list", "--json", "--export", "rates.csv"],
    ] {
        let refused = run(&invalid);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
    }
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(!dir.0.join("rates.csv").exists());
}

#[test]
fn contract_register_distinguishes_unused_rules_from_unpriced_downgrades() {
    use serde_json::{Value, json};

    let dir = mapped_workspace("contract-coverage");
    let path = dir.0.join("seatwise.d/training.toml");
    let profile = fs::read_to_string(&path).unwrap();
    let read = |args: &[&str]| {
        let output = run_in(&dir.0, args);
        assert!(output.status.success(), "{}", text(&output.stderr));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let list = || read(&["contracts", "list", "--json"]);
    let forecast = || read(&["report", "--all", "--by-application", "--json"]);
    let original = forecast();
    let unused = "\n[policy.licenses.plus]\ninactive='keep'\n";
    fs::write(&path, format!("{profile}{unused}")).unwrap();
    assert_eq!(
        list()["profiles"]["training"]["unpriced_policy_tiers"],
        json!(["plus"])
    );
    assert_eq!(forecast(), original);

    let (partial, _) = profile.split_once("tiers.basic =").unwrap();
    fs::write(&path, format!("{partial}{unused}")).unwrap();
    let gaps = list();
    assert_eq!(gaps["without_pricing"], 0);
    assert_eq!(gaps["with_tier_gaps"], 1);
    assert_eq!(
        gaps["profiles"]["training"]["unpriced_policy_tiers"],
        json!(["basic", "plus"])
    );
    assert_eq!(forecast()["without_estimate"], 1);

    fs::write(
        &path,
        format!("{partial}tiers.basic={{monthly_cents=0,unlimited=true}}\n"),
    )
    .unwrap();
    assert_eq!(list()["with_tier_gaps"], 0);
    assert_eq!(forecast()["without_estimate"], 0);
}

#[test]
fn contract_register_counts_shared_pricing_gaps_once_and_names_each_missing_rate() {
    let dir = shared_agreement("contract-gaps");
    let profiles = dir.0.join("seatwise.d");
    let update = |name: &str, from: &str, to: &str| {
        let path = profiles.join(name);
        let data = fs::read_to_string(&path).unwrap();
        fs::write(path, data.replace(from, to)).unwrap();
    };
    update("west.toml", "tiers.standard", "tiers.other");
    let register = || {
        let out = run_in(&dir.0, &["contracts", "list", "--json"]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let west_only = register();
    assert_eq!(west_only["with_tier_gaps"], 1);
    assert_eq!(
        west_only["profiles"]["east"]["unpriced_policy_tiers"],
        serde_json::json!([])
    );
    update("east.toml", "tiers.basic", "tiers.spare");
    let both = register();
    assert_eq!(both["contracts"], 1);
    assert_eq!(both["with_tier_gaps"], 1);
    assert_eq!(both["without_pricing"], 0);
    assert_eq!(both["agreements"]["suite"]["fixed_monthly_cents"], 500);
    assert_eq!(both["agreements"]["suite"]["notice_deadline"], "2027-11-02");
    let screen = text(&run_in(&dir.0, &["contracts"]).stdout);
    for (key, tier) in [("east", "basic"), ("west", "standard")] {
        assert_eq!(
            both["profiles"][key]["unpriced_policy_tiers"],
            serde_json::json!([tier])
        );
        assert!(screen.contains(&format!("No rate for policy tiers: {tier}.")));
    }
    let summary = text(&run_in(&dir.0, &["contracts", "list", "--export", "terms.json"]).stdout);
    assert!(summary.contains("1 with tier gaps") && !summary.contains("basic"));
}

#[test]
fn contract_listing_validates_all_effective_tenants_before_disclosing_any_terms() {
    let dir = Workspace::new("contract-tenants");
    let profiles = dir.0.join("seatwise.d");
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(text(&run(&["contracts"]).stdout).contains("No profiles"));
    let empty = run(&["contracts", "list", "--json", "--export", "terms.json"]);
    assert_eq!(empty.status.code(), Some(1));
    assert!(empty.stdout.is_empty() && !dir.0.join("terms.json").exists());
    fs::create_dir(&profiles).unwrap();
    fs::copy("examples/custom.toml", profiles.join("training.toml")).unwrap();
    for key in ["west", "zeta"] {
        fs::write(
            profiles.join(format!("{key}.toml")),
            format!("version=1\napplication='figma'\nworkspace='{key}'\nconfig='{key}.toml'"),
        )
        .unwrap();
    }
    fs::write(dir.0.join("west.toml"), DIRECT).unwrap();
    for policy in [None, Some("token='private@example.com'"), Some(DIRECT)] {
        if let Some(contents) = policy {
            fs::write(dir.0.join("zeta.toml"), contents).unwrap();
        }
        for args in [
            &["contracts"][..],
            &["contracts", "list", "--json", "--export", "terms.json"],
        ] {
            let output = run(args);
            assert_eq!(output.status.code(), Some(1));
            assert!(output.stdout.is_empty() && !dir.0.join("terms.json").exists());
            assert!(!text(&output.stderr).contains("private@"));
        }
    }
    fs::write(dir.0.join("zeta.toml"), DIRECT.replace("123", "456")).unwrap();
    let saved = run(&["contracts", "list", "--export", "terms.json"]);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    assert!(!text(&saved.stdout).contains("training"));
    let terms: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("terms.json")).unwrap()).unwrap();
    let profile = &terms["profiles"]["training"];
    assert_eq!(profile["pricing"]["discount_bps"], 1000);
    assert_eq!(profile["pricing"]["tiers"]["pro"]["maximum"], 10);
    assert_eq!(profile["notice_deadline"], "2027-11-02");
}

#[test]
fn application_overview_keeps_cross_product_invoices_out_of_product_costs() {
    let dir = shared_agreement("overview");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let args = ["report", "--all", "--by-application", "--json"];
    let mut save = args.to_vec();
    save.extend(["--export", "overview.json"]);
    let result = run(&save);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let path = dir.0.join("overview.json");
    let bytes = fs::read(&path).unwrap();
    assert_eq!(
        data,
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
    );
    for private in ["@", "suite", "\"east\"", "\"west\"", "profile", "workspace"] {
        assert!(!text(&result.stdout).contains(private), "{private}");
    }
    assert_eq!(data["kind"], "application_overview");
    assert_eq!(data["version"], 1);
    assert_eq!(data["without_estimate"], 0);
    assert_eq!(data["cross_application"], data["currencies"]);
    assert_eq!(data["currencies"]["USD"]["current_monthly_cents"], 9500);
    assert_eq!(
        data["currencies"]["USD"]["renewal_annual_savings_cents"],
        26400
    );
    let apps = &data["applications"];
    assert_eq!(apps["custom"]["prepaid"]["reclaimable"], 1);
    assert_eq!(apps["custom"]["prepaid"]["additional_needed"], 1);
    assert!(apps["gong"]["prepaid"].is_null());
    for key in ["custom", "gong"] {
        assert_eq!(apps[key]["currencies"], serde_json::json!({}));
        assert_eq!(apps[key]["priced_across_applications"], 1);
        assert_eq!(apps[key]["without_estimate"], 0);
    }
    let mut selected = args.to_vec();
    selected.extend(["--only", "east"]);
    let partial: serde_json::Value = serde_json::from_slice(&run(&selected).stdout).unwrap();
    assert_eq!(partial["applications"]["custom"]["changes"], 1);
    assert_eq!(partial["applications"]["custom"]["without_estimate"], 1);
    assert_eq!(
        partial["applications"]["custom"]["priced_across_applications"],
        0
    );
    assert_eq!(partial["currencies"], serde_json::json!({}));
    assert_eq!(partial["cross_application"], serde_json::json!({}));
    assert!(partial["applications"]["custom"]["prepaid"].is_null());
    assert!(!run(&["app", "history", "overview.json"]).status.success());
    let html = [&args[..], &["--export", "overview.html"]].concat();
    let grouped = run(&html);
    assert_eq!(grouped.stdout, result.stdout);
    assert!(grouped.status.success(), "{}", text(&grouped.stderr));
    let dashboard = dir.0.join("overview.html");
    let page = fs::read_to_string(&dashboard).unwrap();
    assert!(page.contains("default-src 'none'"));
    assert_eq!(page.matches("<td>95.00</td>").count(), 2);
    for scope in ["Cross-application invoices", "Portfolio total"] {
        assert!(page.contains(&format!("{scope}</th><td>USD</td><td>2</td><td>95.00</td>")));
    }
    for private in ["suite", "east", "west", "example.com", "2020-02", "<script"] {
        assert!(!page.contains(private), "{private}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            dashboard.metadata().unwrap().permissions().mode() & 0o077,
            0
        );
    }
    assert!(!run(&html).status.success());
    assert_eq!(fs::read_to_string(dashboard).unwrap(), page);
    selected.extend(["--export", "partial.html"]);
    assert!(run(&selected).status.success());
    let page = fs::read_to_string(dir.0.join("partial.html")).unwrap();
    assert!(page.contains("Subscriptions without estimates: 1"));
    assert!(!page.contains("95.00") && !page.contains("Forecast by currency"));
    for invalid in [
        &["report", "--all", "--json"][..],
        &["report", "--by-application", "--json"],
        &[
            "report",
            "--all",
            "--by-application",
            "--directory",
            "users.csv",
        ],
        &[
            "report",
            "--all",
            "--by-application",
            "--export",
            "invalid.csv",
        ],
        &[
            "report",
            "--all",
            "--by-application",
            "--export",
            "invalid.htm",
        ],
    ] {
        let result = run(invalid);
        assert!(
            !result.status.success() && result.stdout.is_empty(),
            "{invalid:?}"
        );
    }
    assert!(!dir.0.join("invalid.htm").exists() && !dir.0.join("invalid.csv").exists());
    assert!(!run(&save).status.success());
    assert_eq!(fs::read(path).unwrap(), bytes);
    fs::remove_file(dir.0.join("west.csv")).unwrap();
    let result = run(&[
        "report",
        "--all",
        "--by-application",
        "--export",
        "blocked.json",
    ]);
    assert!(!result.status.success() && result.stdout.is_empty());
    assert!(!dir.0.join("blocked.json").exists());
}

#[test]
fn application_overview_groups_workspaces_without_converting_currencies_or_netting_stock() {
    let dir = mapped_workspace("grouped");
    let run = |args: &[&str]| run_in(&dir.0, args);
    for (key, code) in [("north", "CAD"), ("south", "USD")] {
        let profile = include_str!("../examples/custom.toml")
            .replace("sample", key)
            .replace("USD", code)
            .replace("2026-12-20", "2026-12-21");
        fs::write(dir.0.join(format!("seatwise.d/{key}.toml")), profile).unwrap();
        let roster = include_str!("../examples/licenses.sample.csv")
            .replace("@example.com", &format!("@{key}.example.com"));
        fs::write(dir.0.join(format!("examples/licenses.{key}.csv")), roster).unwrap();
    }
    let out = run(&["report", "--all", "--by-application", "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let app = &data["applications"]["custom"];
    assert_eq!(app["subscriptions"], 3);
    assert_eq!(app["assigned"], 15);
    assert_eq!(app["oldest_inventory"], "2026-12-20");
    assert_eq!(app["newest_inventory"], "2026-12-21");
    assert_eq!(app["currencies"], data["currencies"]);
    assert_eq!(app["currencies"]["USD"]["current_monthly_cents"], 21800);
    assert_eq!(app["currencies"]["CAD"]["next_month_savings_cents"], -450);
    assert_eq!(app["prepaid"]["reclaimable"], 6);
    assert_eq!(app["prepaid"]["additional_needed"], 3);
    assert_eq!(app["prepaid"]["spares_used"], 3);
    let screen = run(&["report", "--all", "--by-application"]);
    let display = text(&screen.stdout);
    assert!(display.contains("custom | subscriptions: 3 | inventory 2026-12-20 to 2026-12-21"));
    assert!(!display.contains("training") && !display.contains('@'));
    for file in ["app.html", "portfolio.json"] {
        assert!(run(&["report", "--all", "--export", file]).status.success());
    }
    assert!(
        run(&[
            "app",
            "history",
            "portfolio.json",
            "--dashboard",
            "old.html"
        ])
        .status
        .success()
    );
    let page = fs::read_to_string(dir.0.join("app.html")).unwrap();
    assert!(page.contains("Subscriptions grouped by application"));
    assert!(page.contains("CAD 378.00<br>USD 756.00"));
    assert_eq!(page, fs::read_to_string(dir.0.join("old.html")).unwrap());
    assert!(
        run(&[
            "report",
            "--all",
            "--by-application",
            "--export",
            "apps.html"
        ])
        .status
        .success()
    );
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("detached")).unwrap();
    assert!(
        run(&[
            "app",
            "history",
            "portfolio.json",
            "--by-application",
            "--dashboard",
            "replayed.html"
        ])
        .status
        .success()
    );
    let page = fs::read_to_string(dir.0.join("apps.html")).unwrap();
    assert_eq!(
        page,
        fs::read_to_string(dir.0.join("replayed.html")).unwrap()
    );
    assert!(page.contains("2026-12-20 to 2026-12-21"));
    assert!(page.contains("custom</th><td>CAD</td><td>1</td><td>109.00</td><td>-4.50</td><td>378.00</td><td>270.00</td><td>108.00</td>"));
    assert!(page.contains("custom</th><td>USD</td><td>2</td><td>218.00</td>"));
    assert!(page.contains(
        "custom</th><td>3</td><td>21</td><td>6</td><td>6</td><td>3</td><td>9</td><td>3</td>"
    ));
    for private in [
        "training",
        "sample",
        "north",
        "south",
        "example.com",
        "last_premium",
    ] {
        assert!(!page.contains(private), "{private}");
    }
}

#[test]
fn contracts_outlook_counts_one_shared_invoice_without_current_files_or_local_names() {
    let dir = shared_agreement("renewal-outlook");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let profiles = dir.0.join("seatwise.d");
    let terms = profiles.join("agreements/suite.toml");
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let renewal = today.checked_add(jiff::Span::new().days(60)).unwrap();
    fs::write(
        &terms,
        fs::read_to_string(&terms)
            .unwrap()
            .replace("2028-01-01", &renewal.to_string()),
    )
    .unwrap();
    assert!(
        run(&["report", "--all", "--export", "summary.json"])
            .status
            .success()
    );
    assert!(
        run(&[
            "audit",
            "--all",
            "--report-details",
            "records",
            "--export",
            "details.json"
        ])
        .status
        .success()
    );
    fs::rename(profiles, dir.0.join("archived")).unwrap();
    let args = [
        "contracts",
        "outlook",
        "--from",
        "summary.json",
        "--within",
        "0",
    ];
    let export = [&args[..], &["--export", "renewal.json", "--json"]].concat();
    let result = run(&export);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let path = dir.0.join("renewal.json");
    let saved = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
        data
    );
    assert_eq!(data["kind"], "renewal_outlook");
    let due = &data["in_window"];
    assert_eq!(due["contracts"], 1);
    assert_eq!(due["subscriptions"], 2);
    assert_eq!(due["applications"], serde_json::json!(["custom", "gong"]));
    assert_eq!(due["first_deadline"], today.to_string());
    let usd = &due["currencies"]["USD"];
    assert_eq!(usd["current_monthly_cents"], 9500);
    assert_eq!(usd["renewal_split"]["without_changes_cents"], 24000);
    assert_eq!(usd["renewal_split"]["from_changes_cents"], 2400);
    assert_eq!(usd["prepaid"]["additional_needed"], 1);
    let screen = run(&args);
    assert!(text(&screen.stdout).contains("potential annual renewal savings 264.00"));
    for private in ["suite", "east", "west", "@"] {
        assert!(!text(&saved).contains(private) && !text(&screen.stdout).contains(private));
    }
    assert!(!run(&export).status.success());
    assert_eq!(fs::read(path).unwrap(), saved);
    let mut changed: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("summary.json")).unwrap()).unwrap();
    changed["reports"]["east"]["notice_deadline"] = serde_json::Value::Null;
    fs::write(dir.0.join("invalid.json"), changed.to_string()).unwrap();
    for from in ["details.json", "invalid.json", "renewal.json"] {
        let failed = run(&[
            "contracts",
            "outlook",
            "--from",
            from,
            "--json",
            "--export",
            "invalid-output.json",
        ]);
        assert!(!failed.status.success() && failed.stdout.is_empty());
        assert!(!dir.0.join("invalid-output.json").exists());
    }
}

#[test]
fn shared_agreement_prices_each_scenario_once_and_binds_review_and_history() {
    let dir = shared_agreement("shared-billing");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    for file in ["summary.json", "report.csv", "report.html"] {
        let output = run(&["report", "--all", "--export", file]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(!text(&output.stdout).contains('@'));
        assert!(
            !fs::read_to_string(dir.0.join(file))
                .unwrap()
                .contains("example.com")
        );
    }
    let saved = read("summary.json");
    assert_eq!(saved["version"], 4);
    let usd = &saved["totals"]["currencies"]["USD"];
    assert_eq!(usd["subscriptions"], 2);
    assert_eq!(usd["current_monthly_cents"], 9500);
    assert_eq!(usd["next_month_savings_cents"], 2200);
    assert_eq!(usd["renewal_annual_savings_cents"], 26400);
    assert_eq!(
        usd["renewal_split"],
        serde_json::json!({"without_changes_cents":24000,"from_changes_cents":2400})
    );
    assert_eq!(usd["prepaid"]["additional_needed"], 1);
    assert_eq!(saved["reports"]["east"]["notice_deadline"], "2027-11-02");
    assert!(saved["reports"]["east"]["summary"]["billing"].is_null());
    let csv = fs::read_to_string(dir.0.join("report.csv")).unwrap();
    assert_eq!(csv.matches("USD,95.00,22.00,264.00").count(), 1);
    assert!(csv.contains(",agreement,suite,") && !csv.contains("60.00,-5.00"));
    let history = run(&[
        "app",
        "history",
        "summary.json",
        "--dashboard",
        "history.html",
    ]);
    assert!(history.status.success(), "{}", text(&history.stderr));
    assert_eq!(
        fs::read(dir.0.join("report.html")).unwrap(),
        fs::read(dir.0.join("history.html")).unwrap()
    );
    for (field, value) in [
        (
            "/reports/west/summary/agreement/terms/id",
            serde_json::json!("other"),
        ),
        (
            "/reports/east/notice_deadline",
            serde_json::json!("2027-11-03"),
        ),
        (
            "/reports/east/summary/agreement/before_agreement/inventory/pro/assigned",
            serde_json::json!(1),
        ),
        (
            "/totals/agreements/suite/billing/current_monthly_cents",
            serde_json::json!(9000),
        ),
    ] {
        let mut altered = saved.clone();
        *altered.pointer_mut(field).unwrap() = value;
        fs::write(dir.0.join("altered.json"), altered.to_string()).unwrap();
        assert!(
            !run(&["app", "history", "altered.json"]).status.success(),
            "{field}"
        );
    }

    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "records.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let preview = |selected: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            "records.json",
            "--select",
            selected,
            "--preview",
            "--json",
        ])
    };
    let result = preview("east:2,west:2");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let selected: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(selected["version"], 2);
    assert_eq!(selected["totals"], read("summary.json")["totals"]);
    let partial: serde_json::Value = serde_json::from_slice(&preview("east:2").stdout).unwrap();
    assert!(partial["totals"]["currencies"]["USD"].is_null());
    assert_eq!(partial["totals"]["without_estimate"], 1);
    let terms = dir.0.join("seatwise.d/agreements/suite.toml");
    fs::write(
        &terms,
        fs::read_to_string(&terms).unwrap().replace("6800", "7100"),
    )
    .unwrap();
    let changed = preview("east:2,west:2");
    assert!(!changed.status.success() && changed.stdout.is_empty());
    assert!(run(&["app", "history", "summary.json"]).status.success());
}

#[test]
fn pooled_invoice_prices_selected_quantities_and_withholds_totals_above_the_cap() {
    let dir = shared_agreement("pooled-billing");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let terms = dir.0.join("seatwise.d/agreements/suite.toml");
    let original = fs::read_to_string(&terms).unwrap();
    let configure = |tiers: &str, min: u32, fee: u32| {
        fs::write(&terms, format!(
            "{original}\n[commitment]\ntiers=[{tiers}]\nminimum={min}\nshortfall_monthly_cents={fee}\nmaximum=4\n"
        )).unwrap();
    };
    let tiers = "'custom/east/pro','gong/west/standard'";
    for invalid in [
        "'custom/east/pro','custom/east/basic'",
        "'custom/east/pro','gong/other/standard'",
        "'custom/east/pro','gong/west/unknown'",
        "'custom/east/pro','gong/west/standard','custom/east/pro'",
        "'pro','standard'",
    ] {
        configure(invalid, 4, 500);
        assert!(!run(&["contracts", "list"]).status.success(), "{invalid}");
    }
    configure(tiers, 4, 1200);
    fs::write(
        dir.0.join("offer.toml"),
        "[agreement]\nid='suite'\ncurrency='USD'\nminimum_monthly_cents=0\nfixed_monthly_cents=500",
    )
    .unwrap();
    let compare = ["contracts", "compare", "east", "--terms", "offer.toml"];
    let all = text(&run(&compare).stdout);
    assert!(all.contains("3 at renewal unchanged | 1 at renewal after proposals"));
    let held = text(&run(&[&compare[..], &["--unchanged"]].concat()).stdout);
    assert!(held.contains("4 now | 4 next month | 3 at renewal unchanged"));
    assert!(!held.contains("at renewal after") && !held.contains("from proposals"));
    let listed = run(&["contracts", "list"]);
    assert!(text(&listed.stdout).contains("net shortfall 1200"));
    for file in ["pool.json", "pool.csv", "pool.html"] {
        let result = run(&["report", "--all", "--export", file]);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let saved = read("pool.json");
    assert_eq!(saved["version"], 5);
    let bill = &saved["totals"]["agreements"]["suite"]["billing"];
    assert_eq!(
        bill["pool"],
        serde_json::json!({"current":4,"next":3,"retained":3,"renewal":1})
    );
    assert_eq!(bill["current_monthly_cents"], 9500);
    assert_eq!(bill["next_month_savings_cents"], 1300);
    assert_eq!(
        bill["renewal_split"],
        serde_json::json!({"without_changes_cents":9600,"from_changes_cents":16800})
    );
    let csv = fs::read_to_string(dir.0.join("pool.csv")).unwrap();
    assert_eq!(csv.matches(",suite,4,3,3,1,false").count(), 1);
    assert!(
        fs::read_to_string(dir.0.join("pool.html"))
            .unwrap()
            .contains("Pooled billable seats: 4 now")
    );
    let mut changed = saved.clone();
    changed["reports"]["east"]["summary"]["agreement"]["minimums"] = serde_json::json!({});
    fs::write(dir.0.join("changed.json"), changed.to_string()).unwrap();
    assert!(!run(&["app", "history", "changed.json"]).status.success());

    let audit = [
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "records.json",
    ];
    assert!(run(&audit).status.success());
    let preview = [
        "review",
        "--all",
        "--from",
        "records.json",
        "--select",
        "east:2",
        "--unchanged",
        "west",
        "--preview",
        "--json",
    ];
    let result = run(&preview);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let held: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(held["version"], 3);
    let selected = &held["totals"]["agreements"]["suite"]["billing"];
    assert_eq!(selected["pool"]["renewal"], 2);
    assert_eq!(selected["renewal_annual_savings_cents"], 13200);

    configure(&format!("{tiers},'custom/east/basic'"), 0, 0);
    assert!(!run(&preview).status.success());
    assert!(run(&["app", "history", "pool.json"]).status.success());
    let result = run(&["report", "--all", "--export", "at-cap.json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(
        read("at-cap.json")["totals"]["agreements"]["suite"]["billing"]["pool"]["next"],
        4
    );
    let mut capped_audit = audit;
    capped_audit[5] = "capped.json";
    assert!(run(&capped_audit).status.success());
    let mut capped_preview = preview;
    capped_preview[3] = "capped.json";
    let result = run(&capped_preview);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let totals = &data["totals"];
    assert_eq!(totals["changes"], 1);
    assert_eq!(totals["without_estimate"], 2);
    assert_eq!(totals["currencies"], serde_json::json!({}));
    assert_eq!(totals["agreements"]["suite"]["above_cap"], true);
    assert!(totals["agreements"]["suite"]["billing"].is_null());
}

#[test]
fn offline_reply_checks_pin_both_files_and_disclose_only_counts() {
    use serde_json::json;
    let dir = Workspace::new("reply-check");
    let mut reply = json!({
        "kind":"manual_review_decisions","version":1,"audit_sha256":"ab".repeat(32),
        "items":[
            {"proposal":{"profile":"private","record":2,"license":"paid","target":null,
                "action":"suspend","owner":"okta","access_loss_review":true},
             "decision":"pending","reference":null}
        ]
    });
    let sent = reply.to_string();
    fs::write(dir.0.join("sent.json"), &sent).unwrap();
    let original = sha256(sent.as_bytes());
    reply["items"][0]["decision"] = json!("accepted_access_loss");
    reply["items"][0]["reference"] = json!("case-4");
    let check = |original_pin: &str, returned: &str, reply_pin: &str| {
        fs::write(dir.0.join("reply.json"), returned).unwrap();
        run_in(
            &dir.0,
            &[
                "decide",
                "reply.json",
                "--sheet-sha256",
                reply_pin,
                "--check-against",
                "sent.json",
                "--original-sha256",
                original_pin,
                "--json",
            ],
        )
    };
    let returned = reply.to_string();
    let pin = sha256(returned.as_bytes());
    let result = check(&original, &returned, &pin);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap(),
        json!({"kind":"decision_reply_check","version":1,"newly_recorded":1,
            "counts":{"pending":0,"accepted":0,"declined":0,"accepted_access_loss":1}})
    );
    for output in [
        check(&pin, &returned, &pin),
        check(&original, &returned, &original),
    ] {
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(text(&output.stderr).contains("expected SHA-256"));
    }
    for changed in [
        returned.replace("okta", "entra"),
        returned.replace(&"ab".repeat(32), &"cd".repeat(32)),
    ] {
        let output = check(&original, &changed, &sha256(changed.as_bytes()));
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = text(&output.stderr);
        assert!(
            error.contains("preserve") && !error.contains("private") && !error.contains("case-4")
        );
    }
    for args in [
        vec!["--json"],
        vec!["--original-sha256", &original],
        vec!["--check-against", "sent.json", "--sheet-sha256", &pin],
        vec![
            "--check-against",
            "sent.json",
            "--original-sha256",
            &original,
        ],
    ] {
        assert_eq!(
            run_in(&dir.0, &[&["decide", "reply.json"][..], &args].concat())
                .status
                .code(),
            Some(2)
        );
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    assert_eq!(fs::read_to_string(dir.0.join("sent.json")).unwrap(), sent);
}

#[test]
fn feasible_quantities_exclude_only_blocked_counts_on_the_full_shared_invoice() {
    use seatwise::apps::portfolio::{Workspace, decisions::Decision};
    use serde_json::{Value, json};
    let dir = shared_agreement("feasible-quantities");
    let terms = dir.0.join("seatwise.d/agreements/suite.toml");
    let original = fs::read_to_string(&terms).unwrap();
    fs::write(&terms, format!(
        "{original}\n[commitment]\ntiers=['custom/east/pro','custom/east/basic','gong/west/standard']\nmaximum=4\n"
    )).unwrap();
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/west.toml",
            "seatwise.d/east.toml",
            "seatwise.d/agreements/suite.toml",
            "west.csv",
            "east.csv",
        ],
    );
    let saved =
        Workspace::from_files(files.iter().map(|(name, bytes)| (*name, bytes.as_slice()))).unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let mut request = saved.decision_template(day).unwrap();
    fs::write(dir.0.join("audit.json"), &request.audit_json).unwrap();
    request
        .sheet
        .record("east", 2, Decision::Accepted, Some("case-7"))
        .unwrap();
    let (bytes, pin) = request.sheet.export().unwrap();
    fs::write(dir.0.join("reply.json"), &bytes).unwrap();
    let run = |flags: &[&str]| {
        run_in(
            &dir.0,
            &[
                &[
                    "review",
                    "--all",
                    "--from",
                    "audit.json",
                    "--decisions",
                    "reply.json",
                    "--sheet-sha256",
                    &pin,
                    "--preview",
                ][..],
                flags,
            ]
            .concat(),
        )
    };
    let strict = run(&["--quantities", "east:pro", "--json"]);
    assert!(!strict.status.success() && strict.stdout.is_empty());
    assert_eq!(run(&["--feasible"]).status.code(), Some(2));
    let flags = ["--quantities", "east:pro", "--feasible", "--json"];
    for extra in [
        &["--export", "not-saved.json"][..],
        &["--notice-within", "30"],
        &["--include-access-loss"],
        &["--by-application"],
    ] {
        assert_eq!(run(&[&flags[..3], extra].concat()).status.code(), Some(2));
    }
    assert!(!dir.0.join("not-saved.json").exists());
    let out = run(&flags);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    let offline = saved
        .compare_feasible_quantities(day, &request.audit_json, &request.sheet, "east", "pro")
        .unwrap();
    assert_eq!(result["version"], 2);
    assert_eq!(result["decisions"]["sheet_sha256"], pin);
    assert_eq!(result["comparison"], json!(offline.comparison));
    assert_eq!(
        result["above_cap"],
        json!([{"quantity":1,"limit":"agreement"}])
    );
    assert_eq!(offline.comparison.estimates.len(), 1);
    assert_eq!(offline.comparison.best_renewal_quantity, 0);
    assert_eq!(offline.comparison.current_monthly_cents, 9500);
    let screen = run(&flags[..3]);
    assert!(text(&screen.stdout).contains("Above agreement cap (not priced): 1"));
    for private in ["case-7", "east", "west", "suite", "@"] {
        assert!(!text(&out.stdout).contains(private));
        assert!(!text(&screen.stdout).contains(private));
    }
    assert_eq!(fs::read(dir.0.join("reply.json")).unwrap(), bytes);
    // Holding West at zero leaves East's accepted top-up above the pool cap.
    request
        .sheet
        .record("west", 2, Decision::Accepted, Some("case-8"))
        .unwrap();
    assert!(
        saved
            .compare_feasible_quantities(
                day,
                &request.audit_json,
                &request.sheet,
                "west",
                "standard"
            )
            .is_err()
    );
    fs::write(dir.0.join("west.csv"), b"").unwrap();
    let stale = run(&flags);
    assert!(!stale.status.success() && stale.stdout.is_empty());
}

#[test]
fn quantity_mix_reprices_a_pooled_invoice_without_moving_pending_seats() {
    use seatwise::apps::portfolio::{Workspace as Saved, decisions::Decision};
    use serde_json::{Value, json};
    let dir = shared_agreement("quantity-mix");
    let append = |path: &str, extra: &str| {
        let path = dir.0.join(path);
        let before = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("{before}{extra}")).unwrap();
    };
    append(
        "seatwise.d/east.toml",
        "\ntiers.plus = { monthly_cents = 3500, purchased = 1 }\n\
        [policy.licenses.plus]\ninactive='downgrade'\ntarget='basic'\n",
    );
    append(
        "east.csv",
        "sol@example.com,plus,false,2020-01-01,2020-02-02\n",
    );
    append(
        "seatwise.d/agreements/suite.toml",
        "\n[commitment]\nmaximum=6\n\
        tiers=['custom/east/pro','custom/east/plus','custom/east/basic','gong/west/standard']\n",
    );
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/west.toml",
            "seatwise.d/east.toml",
            "seatwise.d/agreements/suite.toml",
            "west.csv",
            "east.csv",
        ],
    );
    let saved =
        Saved::from_files(files.iter().map(|(name, bytes)| (*name, bytes.as_slice()))).unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let mut request = saved.decision_template(day).unwrap();
    fs::write(dir.0.join("audit.json"), &request.audit_json).unwrap();
    for record in [2, 4] {
        request
            .sheet
            .record("east", record, Decision::Accepted, Some("case-7"))
            .unwrap();
    }
    let (reply, pin) = request.sheet.export().unwrap();
    fs::write(dir.0.join("reply.json"), &reply).unwrap();
    let preview_with_pin = |digest: &str, tiers: &str, flags: &[&str]| {
        run_in(
            &dir.0,
            &[
                &[
                    "review",
                    "--all",
                    "--from",
                    "audit.json",
                    "--decisions",
                    "reply.json",
                    "--sheet-sha256",
                    digest,
                    "--preview",
                    "--quantities",
                    tiers,
                ][..],
                flags,
            ]
            .concat(),
        )
    };
    let run = |tiers: &str, flags: &[&str]| preview_with_pin(&pin, tiers, flags);
    let tiers = "east:pro,plus";
    let strict = run(tiers, &["--json"]);
    assert!(!strict.status.success() && strict.stdout.is_empty());
    let result = run(tiers, &["--feasible", "--json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let preview: Value = serde_json::from_slice(&result.stdout).unwrap();
    let mix = saved
        .compare_quantity_mix(
            day,
            &request.audit_json,
            &request.sheet,
            "east",
            &["pro", "plus"],
        )
        .unwrap();
    assert_eq!(preview["kind"], "decision_quantity_mix");
    assert_eq!(preview["version"], 1);
    assert_eq!(preview["decisions"]["pending"], 1);
    assert_eq!(preview["decisions"]["sheet_sha256"], pin);
    assert_eq!(preview["comparison"], json!(mix));
    assert_eq!(mix.current_monthly_cents, 13000);
    assert_eq!(mix.subscriptions, 2);
    assert_eq!(mix.best_renewal_quantities, [0, 1]);
    assert_eq!(mix.best_without_increase.unwrap(), [0, 0]);
    assert_eq!(mix.estimates.len(), 3);
    assert_eq!(mix.estimates[1].total.renewal_annual_savings_cents, 60000);
    assert_eq!(
        mix.estimates[1].total.incremental_annual_savings_cents,
        36000
    );
    assert_eq!(mix.estimates[1].total.next_month_savings_cents, -500);
    assert_eq!(mix.estimates[1].total.destination_purchases, 1);
    assert_eq!(
        json!(mix.above_cap),
        json!([{"quantities":[1,1],"limit":"agreement"}])
    );
    let screen = run(tiers, &["--feasible"]);
    assert!(
        text(&screen.stdout)
            .contains("Best renewal mix: 0,1 | without increasing next month's bill: 0,0")
    );
    for private in ["case-7", "suite", "east", "west", "@", "last_active"] {
        assert!(!text(&result.stdout).contains(private));
        assert!(!text(&screen.stdout).contains(private));
    }
    for invalid in [
        "east:pro,pro",
        "east:pro,",
        "east:pro,basic",
        "east:pro,west:standard",
    ] {
        let out = run(invalid, &["--feasible", "--json"]);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    assert_eq!(run(tiers, &["--export", "mix.json"]).status.code(), Some(2));
    assert!(!dir.0.join("mix.json").exists());
    assert_eq!(fs::read(dir.0.join("reply.json")).unwrap(), reply);
    // Accepting the other subscription's unassignment frees one pooled unit.
    request
        .sheet
        .record("west", 2, Decision::Accepted, Some("case-8"))
        .unwrap();
    let all = saved
        .compare_quantity_mix(
            day,
            &request.audit_json,
            &request.sheet,
            "east",
            &["pro", "plus"],
        )
        .unwrap();
    assert_eq!(all.estimates.len(), 4);
    assert!(all.above_cap.is_empty());
    assert_eq!(all.estimates[3].total.destination_purchases, 2);
    assert_eq!(all.estimates[3].total.renewal_annual_savings_cents, 68400);
    assert_eq!(all.best_renewal_quantities, [0, 1]);
    let (all_bytes, all_pin) = request.sheet.export().unwrap();
    fs::write(dir.0.join("reply.json"), &all_bytes).unwrap();
    let stale = run(tiers, &["--feasible", "--json"]);
    assert!(!stale.status.success() && stale.stdout.is_empty());
    let invoice = |west: &str, flags: &[&str]| {
        preview_with_pin(
            &all_pin,
            west,
            &[&["--quantities", tiers][..], flags].concat(),
        )
    };
    let west = "west:standard";
    let strict = invoice(west, &["--json"]);
    assert!(!strict.status.success() && strict.stdout.is_empty());
    let result = invoice(west, &["--feasible", "--json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    let offline = saved
        .compare_invoice_mix(
            day,
            &request.audit_json,
            &request.sheet,
            &[("west", &["standard"]), ("east", &["pro", "plus"])],
        )
        .unwrap();
    assert_eq!(report["kind"], "decision_quantity_mix");
    assert_eq!(report["version"], 2);
    assert_eq!(report["comparison"], json!(offline));
    assert_eq!(offline.source_members, [1, 2, 2]);
    let mix = offline.comparison;
    assert_eq!(mix.application, "agreement");
    assert_eq!(mix.best_renewal_quantities, [1, 0, 1]);
    assert_eq!(mix.estimates.len(), 7);
    assert_eq!(mix.estimates[6].total.renewal_annual_savings_cents, 68400);
    assert_eq!(mix.estimates[6].total.destination_purchases, 2);
    assert_eq!(
        json!(mix.above_cap),
        json!([{"quantities":[0,1,1],"limit":"agreement"}])
    );
    let screen = invoice(west, &["--feasible"]);
    assert!(text(&screen.stdout).contains("Subscription 1: unassign standard"));
    assert!(text(&screen.stdout).contains("Best renewal mix: 1,0,1"));
    for private in ["case-7", "case-8", "suite", "east", "west", "@"] {
        assert!(!text(&result.stdout).contains(private));
        assert!(!text(&screen.stdout).contains(private));
    }
    for invalid in ["east:plus", "west:pro", "missing:standard"] {
        let out = invoice(invalid, &["--feasible", "--json"]);
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    assert_eq!(
        invoice(west, &["--export", "mix.json"]).status.code(),
        Some(2)
    );
    assert!(!dir.0.join("mix.json").exists());
    assert_eq!(fs::read(dir.0.join("reply.json")).unwrap(), all_bytes);
    fs::write(dir.0.join("west.csv"), b"").unwrap();
    let stale = invoice(west, &["--feasible", "--json"]);
    assert!(!stale.status.success() && stale.stdout.is_empty());
    fs::write(dir.0.join("reply.json"), reply).unwrap();
    let stale = run(tiers, &["--feasible", "--json"]);
    assert!(!stale.status.success() && stale.stdout.is_empty());
}

#[test]
fn quantity_preview_reprices_the_whole_invoice_and_never_exports_a_worklist() {
    use seatwise::apps::portfolio::decisions::Decision;
    use serde_json::Value;

    let dir = shared_agreement("review-quantities");
    let run = |extra: &[&str]| {
        run_in(
            &dir.0,
            &[
                &[
                    "review",
                    "--all",
                    "--from",
                    "audit.json",
                    "--decisions",
                    "reply.json",
                ][..],
                extra,
            ]
            .concat(),
        )
    };
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/west.toml",
            "seatwise.d/east.toml",
            "seatwise.d/agreements/suite.toml",
            "west.csv",
            "east.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let mut request = saved.decision_template(day).unwrap();
    fs::write(dir.0.join("audit.json"), &request.audit_json).unwrap();
    request
        .sheet
        .record("east", 2, Decision::Accepted, Some("case-7"))
        .unwrap();
    let (bytes, pin) = request.sheet.export().unwrap();
    fs::write(dir.0.join("reply.json"), &bytes).unwrap();
    let flags = [
        "--preview",
        "--quantities",
        "east:pro",
        "--sheet-sha256",
        &pin,
    ];
    let screen = run(&flags);
    assert!(screen.status.success(), "{}", text(&screen.stderr));
    assert!(
        text(&screen.stdout)
            .contains("Best renewal quantity: 1 | without increasing next month's bill: 0")
    );
    let result = run(&[&flags[..], &["--json"]].concat());
    let preview: Value = serde_json::from_slice(&result.stdout).unwrap();
    let report = &preview["comparison"];
    assert_eq!(preview["version"], 1);
    assert!(preview.get("above_cap").is_none());
    let feasible = run(&[&flags[..], &["--feasible", "--json"]].concat());
    let within: Value = serde_json::from_slice(&feasible.stdout).unwrap();
    assert_eq!(within["comparison"], *report);
    assert_eq!(within["above_cap"], serde_json::json!([]));
    assert_eq!(preview["decisions"]["sheet_sha256"], pin);
    assert_eq!(preview["decisions"]["pending"], 1);
    let offline = saved
        .compare_quantities(day, &request.audit_json, &request.sheet, "east", "pro")
        .unwrap();
    assert_eq!(report, &serde_json::to_value(offline).unwrap());
    assert_eq!(report["subscriptions"], 2);
    assert_eq!(report["current_monthly_cents"], 9500);
    assert_eq!(
        report["estimates"][0]["renewal_annual_savings_cents"],
        24000
    );
    // The shared spend floor absorbs all but USD 2/month of the tier difference.
    assert_eq!(
        report["estimates"][1]["incremental_annual_savings_cents"],
        2400
    );
    assert_eq!(report["estimates"][1]["next_month_savings_cents"], -500);
    for private in ["case-7", "suite", "east", "west", "@", "last_active"] {
        assert!(!text(&result.stdout).contains(private));
        assert!(!text(&screen.stdout).contains(private));
    }
    for extra in [
        &["--quantities", "east:pro", "--export", "not-saved.json"][..],
        &["--quantities", "east:pro", "--preview", "--by-application"],
        &[
            "--quantities",
            "east:pro",
            "--preview",
            "--notice-within",
            "90",
        ],
    ] {
        assert_eq!(run(extra).status.code(), Some(2));
    }
    for tier in ["east", "east:basic", "west:standard", "missing:pro"] {
        let result = run(&["--preview", "--quantities", tier]);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    assert!(!dir.0.join("not-saved.json").exists());
    assert_eq!(fs::read(dir.0.join("reply.json")).unwrap(), bytes);

    request
        .sheet
        .record("west", 2, Decision::Accepted, Some("case-8"))
        .unwrap();
    fs::write(dir.0.join("reply.json"), request.sheet.to_json().unwrap()).unwrap();
    let stale = run(&flags);
    assert!(!stale.status.success() && stale.stdout.is_empty());
    let tied = saved
        .compare_quantities(day, &request.audit_json, &request.sheet, "east", "pro")
        .unwrap();
    assert_eq!(tied.best_renewal_quantity, 0);
    assert_eq!(tied.estimates[1].incremental_annual_savings_cents, 0);
    let west = saved
        .compare_quantities(day, &request.audit_json, &request.sheet, "west", "standard")
        .unwrap();
    assert_eq!(west.best_renewal_quantity, 1);
    assert_eq!(west.estimates[0].next_month_savings_cents, -500);
    assert_eq!(west.estimates[1].next_month_savings_cents, 2200);
    fs::write(dir.0.join("west.csv"), b"").unwrap();
    let changed = run(&flags[..3]);
    assert!(!changed.status.success() && changed.stdout.is_empty());
}

#[test]
fn reviewed_offer_requires_the_complete_pinned_sheet_and_rechecks_declined_members() {
    use seatwise::apps::portfolio::{PricingReview, decisions::Decision};
    use serde_json::{Value, json};

    let dir = shared_agreement("reviewed-offer");
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/east.toml",
            "seatwise.d/west.toml",
            "seatwise.d/agreements/suite.toml",
            "east.csv",
            "west.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let mut request = saved.decision_template(day).unwrap();
    let (pending, pending_pin) = request.sheet.export().unwrap();
    request
        .sheet
        .record("east", 2, Decision::Accepted, Some("case-42"))
        .unwrap();
    request
        .sheet
        .record("west", 2, Decision::Declined, Some("case-43"))
        .unwrap();
    let (reply, pin) = request.sheet.export().unwrap();
    let terms = "[agreement]\nid='suite'\ncurrency='USD'\nminimum_monthly_cents=10000\nfixed_monthly_cents=500";
    let expected = saved
        .compare_decision_pricing(
            day,
            "west",
            terms,
            PricingReview {
                audit_json: &request.audit_json,
                response: &reply,
                sheet_sha256: &pin,
                hold_figma: false,
                include_access_loss: false,
            },
        )
        .unwrap();
    let path = |name: &str| dir.0.join(name);
    fs::write(path("audit.json"), &request.audit_json).unwrap();
    fs::write(path("reply.json"), &reply).unwrap();
    fs::write(path("offer.toml"), terms).unwrap();
    let run = |extra: &[&str]| {
        run_in(
            &dir.0,
            &[
                &["contracts", "compare", "west", "--terms", "offer.toml"][..],
                extra,
            ]
            .concat(),
        )
    };
    let flags = [
        "--from",
        "audit.json",
        "--decisions",
        "reply.json",
        "--sheet-sha256",
        &pin,
    ];
    let result = run(&[&flags[..], &["--json", "--export", "accepted.json"]].concat());
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report, serde_json::to_value(expected).unwrap());
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&fs::read(path("accepted.json")).unwrap()).unwrap()
    );
    assert_eq!(report["version"], 3);
    assert!(report.get("unchanged").is_none());
    assert_eq!(report["current"]["changes"], 1);
    assert_eq!(report["current"]["cost"]["next_month_cents"], 10000);
    assert_eq!(
        report["difference"],
        json!({"currency":"USD","monthly_cents":1000,"next_month_cents":500,"renewal_annual_cents":38400})
    );
    for private in ["case-42", "case-43", "@", "record", "review_id"] {
        assert!(!text(&result.stdout).contains(private));
    }
    let screen = text(&run(&flags).stdout);
    assert!(screen.contains("After accepted decisions only"));
    assert!(screen.contains("accepted changes: 1"));
    assert!(screen.contains("from accepted changes USD 24.00"));
    assert!(!screen.contains("proposals"));
    fs::write(path("reply.json"), &pending).unwrap();
    let held = run(&[&flags[..5], &[pending_pin.as_str(), "--json"]].concat());
    assert!(held.status.success(), "{}", text(&held.stderr));
    let held: Value = serde_json::from_slice(&held.stdout).unwrap();
    assert_eq!(held["decisions"]["counts"]["pending"], 2);
    assert_eq!(held["current"]["changes"], 0);
    assert_eq!(held["current"]["cost"]["next_month_cents"], 9500);
    let blocked = |args: &[&str]| {
        let output = run(&[args, &["--export", "blocked.json"]].concat());
        assert!(
            !output.status.success() && output.stdout.is_empty() && !path("blocked.json").exists()
        );
    };
    blocked(&flags[..4]);
    blocked(&flags[2..]);
    blocked(&[&flags[..], &["--unchanged"]].concat());
    blocked(&[&flags[..], &["--hold-figma"]].concat());
    fs::write(path("reply.json"), [&reply[..], b"\n"].concat()).unwrap();
    blocked(&flags);
    let (partial, partial_pin) =
        seatwise::apps::portfolio::decisions::DecisionSheet::parse(&pending)
            .unwrap()
            .into_profile("east")
            .unwrap()
            .export()
            .unwrap();
    fs::write(path("reply.json"), partial).unwrap();
    blocked(&[&flags[..5], &[partial_pin.as_str()]].concat());
    fs::write(path("reply.json"), reply).unwrap();
    let extra = path("seatwise.d/extra.toml");
    fs::write(&extra, include_bytes!("../examples/custom.toml")).unwrap();
    blocked(&flags);
    fs::remove_file(extra).unwrap();
    for (name, original) in &files {
        assert_eq!(&fs::read(path(name)).unwrap(), original);
    }
    fs::write(
        path("west.csv"),
        fs::read_to_string(path("west.csv"))
            .unwrap()
            .replace("kim@", "lee@"),
    )
    .unwrap();
    blocked(&flags);
}

#[test]
fn reviewed_offer_cannot_replace_an_enrolled_roster_even_with_a_fresh_audit() {
    use seatwise::apps::portfolio::PricingReview;

    let dir = Workspace::new("reviewed-roster");
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let terms = "[contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1000";
    let profile = format!(
        "version=1\napplication='custom'\nworkspace='west'\naccount='sample'\n\
         csv='west.csv'\nas_of='{day}'\nscheduled_roster_sha256='{}'\n\
         policy.licenses.pro.inactive='unassign'\n{terms}",
        "0".repeat(64)
    );
    let rows = "account,user_id,email,license,protected,assigned_on,last_active\n\
        sample,u1,lee@example.com,pro,false,2020-01-01,2020-02-02\n";
    let files = [
        ("seatwise.d/west.toml", profile.as_bytes()),
        ("west.csv", rows.as_bytes()),
    ];
    let workspace = seatwise::apps::portfolio::Workspace::from_files(files).unwrap();
    let request = workspace.decision_template(day).unwrap();
    let (reply, pin) = request.sheet.export().unwrap();
    let error = workspace
        .compare_decision_pricing(
            day,
            "west",
            terms,
            PricingReview {
                audit_json: &request.audit_json,
                response: &reply,
                sheet_sha256: &pin,
                hold_figma: false,
                include_access_loss: false,
            },
        )
        .unwrap_err();
    assert!(error.contains("saved roster pin mismatch"), "{error}");
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    for (name, bytes) in files {
        fs::write(dir.0.join(name), bytes).unwrap();
    }
    fs::write(dir.0.join("offer.toml"), terms).unwrap();
    fs::write(dir.0.join("audit.json"), request.audit_json).unwrap();
    fs::write(dir.0.join("reply.json"), reply).unwrap();
    let refused = run_in(
        &dir.0,
        &[
            "contracts",
            "compare",
            "west",
            "--terms",
            "offer.toml",
            "--from",
            "audit.json",
            "--decisions",
            "reply.json",
            "--sheet-sha256",
            &pin,
            "--json",
        ],
    );
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(
        text(&refused.stderr).contains("saved roster pin mismatch"),
        "{}",
        text(&refused.stderr)
    );
}

#[test]
fn decision_sheets_recheck_even_declined_profiles_and_reprice_the_complete_invoice() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    use serde_json::{Value, json};
    let dir = shared_agreement("decision-sheet");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let review =
        |args: &[&str]| run(&[&["review", "--all", "--from", "audit.json"][..], args].concat());
    let check = |sheet: &Value, mode: &[&str]| {
        fs::write(dir.0.join("sheet.json"), sheet.to_string()).unwrap();
        review(&[&["--decisions", "sheet.json"][..], mode].concat())
    };
    let preview = ["--preview", "--json"];
    let export = ["--export", "bundle.json"];
    assert!(
        run(&[
            "audit",
            "--all",
            "--report-details",
            "proposals",
            "--export",
            "audit.json",
        ])
        .status
        .success()
    );
    let output = review(&["--decision-template", "--export", "pending.json"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let bytes = fs::read(dir.0.join("pending.json")).unwrap();
    assert!(text(&output.stdout).contains(&sha256(&bytes)));
    let redirected = run(&["decide", "pending.json"]);
    assert!(!redirected.status.success() && redirected.stdout.is_empty());
    assert!(text(&redirected.stderr).contains("interactive terminal"));
    let mut sheet = read("pending.json");
    assert_eq!(sheet["items"].as_array().unwrap().len(), 2);
    for (item, key) in sheet["items"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["east", "west"])
    {
        assert_eq!(item["proposal"]["profile"], key);
        assert_eq!(item["proposal"]["record"], 2);
        assert_eq!(item["decision"], "pending");
        assert!(item["reference"].is_null());
    }
    let audit = fs::read(dir.0.join("audit.json")).unwrap();
    assert_eq!(sheet["audit_sha256"], sha256(&audit));
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/west.toml",
            "seatwise.d/east.toml",
            "seatwise.d/agreements/suite.toml",
            "west.csv",
            "east.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let generated = saved.decision_template(day).unwrap();
    assert_eq!(text(&generated.audit_json), text(&audit));
    assert_eq!(serde_json::to_vec_pretty(&generated.sheet).unwrap(), bytes);
    assert!(
        !review(&["--decision-template", "--export", "pending.json"])
            .status
            .success()
    );
    for private in ["@", "2020-02", "last_active", "monthly_cents"] {
        assert!(!sheet.to_string().contains(private));
    }
    let pending = check(&sheet, &preview);
    assert!(pending.status.success(), "{}", text(&pending.stderr));
    let baseline: Value = serde_json::from_slice(&pending.stdout).unwrap();
    assert_eq!(baseline["decisions"]["pending"], 2);
    assert_eq!(baseline["totals"]["changes"], 0);
    let pending_page = check(
        &sheet,
        &[
            "--preview",
            "--by-application",
            "--dashboard",
            "pending.html",
        ],
    );
    assert!(
        pending_page.status.success(),
        "{}",
        text(&pending_page.stderr)
    );
    let page = fs::read_to_string(dir.0.join("pending.html")).unwrap();
    assert!(page.contains("0 accepted, 0 declined, 2 pending"));
    assert!(page.contains("Kept includes proposals left unchanged"));
    assert!(page.contains("95.00</td><td>0.00</td><td>240.00</td><td>240.00</td><td>0.00</td>"));
    assert!(page.contains("From selection") && !page.contains("From proposals"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            dir.0
                .join("pending.html")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    let notices = ["--preview", "--notice-within", "90", "--json"];
    let pending: Value = serde_json::from_slice(&check(&sheet, &notices).stdout).unwrap();
    assert_eq!(pending["decisions"], baseline["decisions"]);
    let band = match (jiff::civil::date(2027, 11, 2) - day).get_days() {
        ..0 => "overdue",
        0..=90 => "in_window",
        _ => "later",
    };
    assert_eq!(
        pending["outlook"][band]["currencies"],
        baseline["totals"]["currencies"]
    );
    assert!(!check(&sheet, &export).status.success());
    sheet["items"][0]["decision"] = json!("accepted");
    assert!(!check(&sheet, &export).status.success());
    let mut external = DecisionSheet::parse(&bytes).unwrap();
    assert_eq!(external.audit_sha256(), sha256(&audit));
    external
        .record("east", 2, Decision::Accepted, Some("review-12"))
        .unwrap();
    external
        .record("west", 2, Decision::Declined, Some("review-21"))
        .unwrap();
    sheet = serde_json::from_slice(&external.to_json().unwrap()).unwrap();
    let result = check(&sheet, &preview);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let forecast: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(forecast["version"], 5);
    let offline = saved
        .preview_decisions(day, &audit, &external, false)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&offline.totals).unwrap(),
        forecast["totals"]
    );
    assert_eq!(forecast["decisions"]["accepted"], 1);
    assert_eq!(forecast["decisions"]["declined"], 1);
    assert_eq!(
        forecast["decisions"]["sheet_sha256"],
        sha256(sheet.to_string().as_bytes())
    );
    let pin = forecast["decisions"]["sheet_sha256"].as_str().unwrap();
    let pinned_notices = [&notices[..], &["--sheet-sha256", pin]].concat();
    let result_json = check(&sheet, &pinned_notices);
    let result_text = check(&sheet, &notices[..3]);
    assert!(
        result_json.status.success(),
        "{}",
        text(&result_json.stderr)
    );
    assert!(text(&result_text.stdout).contains("Accepted changes only"));
    assert!(text(&result_text.stdout).contains("contracts: 1 | subscriptions: 2"));
    let checked: Value = serde_json::from_slice(&result_json.stdout).unwrap();
    assert_eq!(checked["kind"], "decision_renewal_preview");
    assert_eq!(checked["decisions"], forecast["decisions"]);
    assert_eq!(checked["audit_date"], day.to_string());
    let due = &checked["outlook"][band];
    assert_eq!(due["contracts"], 1);
    assert_eq!(due["applications"], json!(["custom", "gong"]));
    assert_eq!(due["currencies"], forecast["totals"]["currencies"]);
    assert_eq!(due["currencies"]["USD"]["next_month_savings_cents"], -500);
    let offline_notice = saved
        .decision_forecast(day, &audit, &external, false)
        .unwrap();
    assert_eq!(
        checked["outlook"],
        serde_json::to_value(offline_notice.renewal_outlook(90).unwrap()).unwrap()
    );
    for private in [
        "suite",
        "east",
        "west",
        "review-12",
        "review-21",
        "@",
        "last_active",
    ] {
        assert!(!text(&result_json.stdout).contains(private));
        assert!(!text(&result_text.stdout).contains(private));
    }
    for bad in [
        &["--notice-within", "30", "--export", "no.json"][..],
        &["--notice-within", "30", "--preview", "--by-application"],
        &["--notice-within", "65536", "--preview"],
    ] {
        assert_eq!(check(&sheet, bad).status.code(), Some(2));
    }
    assert_eq!(
        review(&["--select", "east:2", "--preview", "--notice-within", "0"])
            .status
            .code(),
        Some(2)
    );
    assert!(!dir.0.join("no.json").exists());
    let grouped = ["--preview", "--by-application", "--sheet-sha256", pin];
    let screen = check(&sheet, &grouped);
    assert!(screen.status.success(), "{}", text(&screen.stderr));
    assert!(text(&screen.stdout).contains("Cross-application invoices"));
    let report = check(&sheet, &[&grouped[..], &["--json"]].concat());
    let dashboard = [&grouped[..], &["--json", "--dashboard", "selection.html"]].concat();
    let saved_preview = check(&sheet, &dashboard);
    assert!(
        saved_preview.status.success(),
        "{}",
        text(&saved_preview.stderr)
    );
    assert_eq!(saved_preview.stdout, report.stdout);
    let page = fs::read_to_string(dir.0.join("selection.html")).unwrap();
    assert!(page.contains("1 accepted, 1 declined, 0 pending"));
    assert!(
        page.contains("Selection total</th><td>USD</td><td>2</td><td>95.00</td><td>-5.00</td>")
    );
    assert!(page.contains("No worklist saved or changes authorized"));
    for private in [
        pin,
        &sha256(&audit),
        "review-12",
        "review-21",
        "2020-02-02",
        "example.com",
        "suite",
        "east",
        "west",
        "all proposed changes",
    ] {
        assert!(!page.contains(private), "{private}");
    }
    assert!(!check(&sheet, &dashboard).status.success());
    assert_eq!(
        fs::read_to_string(dir.0.join("selection.html")).unwrap(),
        page
    );
    for invalid in [
        &["--dashboard", "invalid.html", "--preview"][..],
        &["--dashboard", "invalid.html", "--by-application"],
        &["--dashboard", "invalid.html", "--export", "no.json"],
        &[
            "--dashboard",
            "invalid.html",
            "--preview",
            "--by-application",
            "--notice-within",
            "30",
        ],
        &[
            "--dashboard",
            "invalid.json",
            "--preview",
            "--by-application",
        ],
    ] {
        let result = check(&sheet, invalid);
        assert!(
            !result.status.success() && result.stdout.is_empty(),
            "{invalid:?}"
        );
    }
    assert!(!dir.0.join("invalid.html").exists() && !dir.0.join("invalid.json").exists());
    let grouped_json: Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(grouped_json["kind"], "application_selection_preview");
    assert_eq!(grouped_json["scope"], "reviewed_portfolio");
    assert_eq!(grouped_json["decisions"], forecast["decisions"]);
    assert_eq!(grouped_json["currencies"], forecast["totals"]["currencies"]);
    assert_eq!(
        grouped_json["cross_application"],
        grouped_json["currencies"]
    );
    assert_eq!(grouped_json["applications"]["gong"]["changes"], 0);
    assert_eq!(grouped_json["applications"]["custom"]["changes"], 1);
    assert_eq!(
        grouped_json["applications"],
        serde_json::to_value(offline.by_application().unwrap()).unwrap()["applications"]
    );
    for private in [
        "east",
        "west",
        "suite",
        "review-12",
        "review-21",
        "@",
        "last_active",
    ] {
        assert!(
            !text(&report.stdout).contains(&format!("\"{private}\"")),
            "{private}"
        );
        assert!(!text(&screen.stdout).contains(private), "{private}");
    }
    assert!(!text(&report.stdout).contains('@'));
    let partial = review(&[
        "--select",
        "east:2",
        "--preview",
        "--by-application",
        "--dashboard",
        "selected.html",
        "--json",
    ]);
    let scope: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(scope["scope"], "selected_subscriptions");
    assert_eq!(scope["without_estimate"], 1);
    assert_eq!(scope["currencies"], json!({}));
    assert!(scope.get("decisions").is_none());
    let page = fs::read_to_string(dir.0.join("selected.html")).unwrap();
    assert!(page.contains("Only selected subscriptions"));
    assert!(page.contains("Subscriptions without estimates: 1"));
    assert!(!page.contains("95.00") && !page.contains("Decisions:"));
    let complete = review(&[
        "--select",
        "east:2",
        "--unchanged",
        "west",
        "--preview",
        "--by-application",
        "--json",
    ]);
    let held: Value = serde_json::from_slice(&complete.stdout).unwrap();
    assert_eq!(held["applications"], grouped_json["applications"]);
    assert_eq!(held["cross_application"], grouped_json["cross_application"]);
    assert_eq!(
        check(&sheet, &["--by-application", "--export", "no.json"])
            .status
            .code(),
        Some(2)
    );
    assert!(!dir.0.join("no.json").exists());
    assert!(
        DecisionSheet::parse_pinned(sheet.to_string().as_bytes(), &pin.to_ascii_uppercase())
            .is_ok()
    );
    assert!(
        DecisionSheet::parse_pinned(&external.to_json().unwrap(), external.audit_sha256()).is_err()
    );
    let pinned = ["--sheet-sha256", pin, "--export", "bundle.json"];
    let mut replaced = sheet.clone();
    replaced["items"][1]["decision"] = json!("accepted");
    let refused = check(
        &replaced,
        &[&grouped[..], &["--dashboard", "stale.html"]].concat(),
    );
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(!dir.0.join("stale.html").exists());
    let refused = check(&replaced, &pinned_notices);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let refused = check(&replaced, &pinned);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(text(&refused.stderr).contains("expected SHA-256"));
    assert!(!dir.0.join("bundle.json").exists());
    assert_eq!(forecast["totals"]["changes"], 1);
    assert_eq!(forecast["scenarios"]["west"]["by_license"], json!({}));
    assert_eq!(
        forecast["totals"]["agreements"]["suite"]["billing"]["next_month_savings_cents"],
        -500
    );
    for private in ["@", "review-12", "review-21", "\"record\""] {
        assert!(!text(&result.stdout).contains(private));
    }
    for (path, replacement) in [
        ("/audit_sha256", json!("00".repeat(32))),
        ("/version", json!(2)),
        ("/items/0/decision", json!("accepted_access_loss")),
        ("/items/0/proposal/target", json!("free")),
        ("/items/1/proposal/owner", json!("okta")),
        ("/items/1/proposal/profile", json!("westward")),
        ("/items/1/proposal/record", json!(3)),
        ("/items/1/reference", json!("private@example.com")),
        ("/items/1", sheet["items"][0].clone()),
        ("/items", json!([sheet["items"][0]])),
    ] {
        let mut changed = sheet.clone();
        *changed.pointer_mut(path).unwrap() = replacement;
        if let Ok(reply) = DecisionSheet::parse(changed.to_string().as_bytes()) {
            assert!(
                saved.preview_decisions(day, &audit, &reply, false).is_err(),
                "{path}"
            );
        }
        let refused = check(&changed, &export);
        assert!(
            !refused.status.success() && refused.stdout.is_empty(),
            "{path}"
        );
        assert!(!text(&refused.stderr).contains('@'));
    }
    assert_eq!(
        check(&sheet, &["--preview", "--select", "west:2"])
            .status
            .code(),
        Some(2)
    );
    fs::write(dir.0.join("audit.json"), read("audit.json").to_string()).unwrap();
    assert!(!check(&sheet, &export).status.success());
    let edited = text(&audit).replace(
        "\"notice_deadline\": \"2027-11-02\"",
        "\"notice_deadline\": null",
    );
    assert_ne!(edited.as_bytes(), audit);
    fs::write(dir.0.join("audit.json"), edited).unwrap();
    assert!(
        !review(&["--decision-template", "--export", "wrong.json"])
            .status
            .success()
    );
    assert!(!dir.0.join("wrong.json").exists());
    fs::write(dir.0.join("audit.json"), audit).unwrap();
    let west = dir.0.join("west.csv");
    let original = fs::read_to_string(&west).unwrap();
    fs::write(&west, original.replace("kim@", "new@")).unwrap();
    let drift = check(&sheet, &preview);
    assert!(!drift.status.success() && drift.stdout.is_empty());
    let drift = check(&sheet, &grouped);
    assert!(!drift.status.success() && drift.stdout.is_empty());
    let drift = check(&sheet, &pinned_notices);
    assert!(!drift.status.success() && drift.stdout.is_empty());
    assert!(!check(&sheet, &export).status.success());
    assert!(!dir.0.join("bundle.json").exists());
    fs::write(west, original).unwrap();
    assert!(check(&sheet, &pinned).status.success());
    assert!(
        review(&["--select", "east:2", "--export", "one.json"])
            .status
            .success()
    );
    assert_eq!(read("bundle.json"), read("one.json"));
    assert_eq!(
        read("bundle.json")["worklists"].as_object().unwrap().len(),
        1
    );
}

#[test]
fn decision_snapshot_rejects_a_different_valid_bundle_and_drift_outside_the_selection() {
    use serde_json::{Value, json};
    let dir = shared_agreement("pinned-decisions");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| fs::read(dir.0.join(name)).unwrap();
    for file in ["east.csv", "west.csv"] {
        let roster: String = text(&read(file))
            .lines()
            .enumerate()
            .map(|(n, row)| {
                if n == 0 {
                    format!("user_id,{row}\n")
                } else {
                    format!("id-{n},{row}\n")
                }
            })
            .collect();
        fs::write(dir.0.join(file), roster).unwrap();
    }
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "proposals",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let review =
        |args: &[&str]| run(&[&["review", "--all", "--from", "audit.json"][..], args].concat());
    assert!(
        review(&["--decision-template", "--export", "pending.json"])
            .status
            .success()
    );
    let mut sheet: Value = serde_json::from_slice(&read("pending.json")).unwrap();
    for (i, decision) in ["accepted", "declined"].into_iter().enumerate() {
        sheet["items"][i]["decision"] = json!(decision);
        sheet["items"][i]["reference"] = json!("case-42");
    }
    fs::write(dir.0.join("reply.json"), sheet.to_string()).unwrap();
    let pin = sha256(&read("reply.json"));
    let decisions = ["--decisions", "reply.json", "--sheet-sha256", &pin];
    assert!(
        review(&[&decisions[..], &["--export", "accepted.json"]].concat())
            .status
            .success()
    );
    assert!(
        review(&["--select", "west:2", "--export", "other.json"])
            .status
            .success()
    );
    let before = dir.0.join("before.json");
    let capture = |file: &str, extra: &[&str]| {
        run(&[
            &[
                "snapshot",
                "--worklist",
                file,
                "--from",
                "audit.json",
                "--export",
                "before.json",
            ][..],
            extra,
        ]
        .concat())
    };
    let checked = [&["--all"][..], &decisions].concat();
    for flags in [
        vec!["--all", "--decisions", "reply.json"],
        [&["--app", "east"][..], &decisions].concat(),
    ] {
        assert_eq!(capture("accepted.json", &flags).status.code(), Some(2));
    }
    let swapped = capture("other.json", &checked);
    assert_eq!(swapped.status.code(), Some(1));
    assert!(text(&swapped.stderr).contains("accepted decisions"));
    assert!(swapped.stdout.is_empty());
    let mut full = sheet.clone();
    full["items"][1]["decision"] = json!("accepted");
    fs::write(dir.0.join("both.json"), full.to_string()).unwrap();
    let omitted = capture(
        "accepted.json",
        &[
            "--all",
            "--decisions",
            "both.json",
            "--sheet-sha256",
            &sha256(&read("both.json")),
        ],
    );
    assert_eq!(omitted.status.code(), Some(1));
    assert!(text(&omitted.stderr).contains("accepted decisions"));
    let west = read("west.csv");
    fs::write(dir.0.join("west.csv"), text(&west).replace("kim@", "new@")).unwrap();
    assert_eq!(capture("accepted.json", &checked).status.code(), Some(1));
    fs::write(dir.0.join("west.csv"), west).unwrap();
    fs::write(
        dir.0.join("reply.json"),
        sheet.to_string().replace("case-42", "case-43"),
    )
    .unwrap();
    assert_eq!(capture("accepted.json", &checked).status.code(), Some(1));
    assert!(!before.exists());
    fs::write(dir.0.join("reply.json"), sheet.to_string()).unwrap();
    let saved = capture("accepted.json", &checked);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let original = read("before.json");
    let snapshot: Value = serde_json::from_slice(&original).unwrap();
    let binding = json!({"sheet_sha256":pin, "audit_sha256":sha256(&read("audit.json"))});
    assert_eq!(snapshot["version"], 2);
    assert_eq!(snapshot["decisions"], binding);
    assert!(snapshot["profiles"].get("west").is_none());
    assert!(!text(&original).contains("case-42") && !text(&original).contains('@'));

    let day = snapshot["captured_on"].as_str().unwrap();
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/agreements/suite.toml",
            "seatwise.d/east.toml",
            "seatwise.d/west.toml",
            "east.csv",
            "west.csv",
        ],
    );
    let workspace = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let result = workspace
        .capture_decisions(
            day.parse().unwrap(),
            &read("audit.json"),
            &read("reply.json"),
            &pin,
            false,
        )
        .unwrap();
    assert_eq!(result.baselines.len(), 1);
    assert_eq!(
        json!(result.baselines["east"]),
        snapshot["profiles"]["east"]["baseline"]
    );
    let handoff = workspace
        .archive_decisions(
            day.parse().unwrap(),
            &read("audit.json"),
            &read("reply.json"),
            &pin.to_ascii_uppercase(),
            false,
        )
        .unwrap();
    assert_eq!(handoff.worklist_json, read("accepted.json"));
    assert_eq!(handoff.worklist_sha256, sha256(&read("accepted.json")));
    assert_eq!(handoff.snapshot_json, original);
    assert_eq!(handoff.snapshot_sha256, sha256(&original));
    assert_eq!(handoff.portfolio.totals, result.portfolio.totals);
    let both = read("both.json");
    let combined = workspace
        .archive_decisions(
            day.parse().unwrap(),
            &read("audit.json"),
            &both,
            &sha256(&both),
            false,
        )
        .unwrap();
    assert_eq!(combined.portfolio.totals.changes, 2);
    let combined_work: Value = serde_json::from_slice(&combined.worklist_json).unwrap();
    assert_eq!(
        combined_work["worklists"]["east"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        combined_work["worklists"]["west"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let preview = review(&[&decisions[..], &["--preview", "--json"]].concat());
    assert!(preview.status.success(), "{}", text(&preview.stderr));
    let forecast: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(json!(result.portfolio.totals), forecast["totals"]);
    assert_eq!(result.audit_sha256, binding["audit_sha256"]);
    assert_eq!(result.sheet_sha256, binding["sheet_sha256"]);
    let observed = dir.0.join("observed");
    fs::create_dir(&observed).unwrap();
    fs::write(observed.join("east.csv"), format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
         custom,east,,{day},id-1,jo@example.com,pro,false,true,false\n\
         custom,east,,{day},id-1,jo@example.com,basic,true,true,false\n"
    )).unwrap();
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("retired")).unwrap();
    for name in ["audit.json", "reply.json", "east.csv", "west.csv"] {
        fs::remove_file(dir.0.join(name)).unwrap();
    }
    let verify = |data: &[u8]| {
        fs::write(&before, data).unwrap();
        run(&[
            "verify",
            "--all",
            "--worklist",
            "accepted.json",
            "--snapshot",
            "before.json",
            "--snapshot-sha256",
            &sha256(data),
            "--observed",
            "observed",
            "--as-of",
            day,
            "--export",
            "receipt.json",
        ])
    };
    for invalid in [
        text(&original).replace(&pin, "invalid"),
        text(&original).replace("\"version\":2", "\"version\":1"),
    ] {
        assert_eq!(verify(invalid.as_bytes()).status.code(), Some(1));
        assert!(!dir.0.join("receipt.json").exists());
    }
    let compared = verify(&original);
    assert!(compared.status.success(), "{}", text(&compared.stderr));
    let receipt: Value = serde_json::from_slice(&read("receipt.json")).unwrap();
    use seatwise::apps::verification::{Coverage, Snapshot};
    let historical = run(&[
        "app",
        "replay",
        "--snapshot",
        "before.json",
        "--snapshot-sha256",
        &sha256(&original),
        "--receipt",
        "receipt.json",
        "--receipt-sha256",
        &sha256(&read("receipt.json")),
        "--observed",
        "observed",
        "--worklist",
        "accepted.json",
    ]);
    assert!(historical.status.success(), "{}", text(&historical.stderr));
    assert!(text(&historical.stdout).contains("Reproduced receipt v5"));
    assert!(text(&historical.stdout).contains("Selection only"));
    let date = day.parse().unwrap();
    let replay = Snapshot::parse_pinned(
        &original,
        &sha256(&original),
        &read("accepted.json"),
        None,
        date,
        date,
    )
    .unwrap();
    let csv = read("observed/east.csv");
    let result = replay
        .compare(&[("east", csv.as_slice())].into(), Coverage::Selection)
        .unwrap();
    assert_eq!(
        serde_json::to_vec_pretty(&result.receipt).unwrap(),
        read("receipt.json")
    );
    for result in [&receipt, &receipt["profiles"]["east"]] {
        assert_eq!(result["version"], 5);
        assert_eq!(result["decisions"], binding);
        assert_eq!(result["snapshot_sha256"], sha256(&original));
        assert_eq!(result["matched"], 1);
    }
}

#[test]
fn scoped_decision_sheets_keep_other_teams_private_and_in_the_shared_forecast() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    use serde_json::Value;
    let dir = shared_agreement("scoped-decisions");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let bytes = |name: &str| fs::read(dir.0.join(name)).unwrap();
    let review =
        |args: &[&str]| run(&[&["review", "--all", "--from", "audit.json"][..], args].concat());
    assert!(
        run(&[
            "audit",
            "--all",
            "--report-details",
            "proposals",
            "--export",
            "audit.json"
        ])
        .status
        .success()
    );
    let team = |key, decision, path| {
        let file = format!("{key}.pending.json");
        let output = review(&[
            "--decision-template",
            "--for-profile",
            key,
            "--export",
            &file,
        ]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        let mut sheet = DecisionSheet::parse(&bytes(&file)).unwrap();
        assert_eq!(sheet.audit_sha256(), sha256(&bytes("audit.json")));
        assert_eq!(sheet.items().len(), 1);
        assert_eq!(sheet.items()[0].proposal.profile, key);
        sheet
            .record(key, 2, decision, Some("private-case"))
            .unwrap();
        let reply = sheet.to_json().unwrap();
        fs::write(dir.0.join(path), &reply).unwrap();
        sha256(&reply)
    };
    let east = team("east", Decision::Accepted, "east reply.json");
    let west = team("west", Decision::Declined, "west.json");
    let first = ["--collect-decisions", "east", "east reply.json", &east];
    let second = ["--collect-decisions", "west", "west.json", &west];
    let save = |args: &[&str], path: &str| review(&[args, &["--export", path]].concat());
    let preview = |path| review(&["--decisions", path, "--preview", "--json"]);
    assert!(!preview("east reply.json").status.success());
    for args in [
        vec!["--decision-template", "--for-profile", "missing"],
        vec!["--collect-decisions", "west", "east reply.json", &east],
        vec!["--collect-decisions", "east", "east reply.json", &west],
        [first, first].concat(),
        [first, ["--collect-decisions", "west", "west.json", &east]].concat(),
    ] {
        let result = save(&args, "blocked.json");
        assert_eq!(result.status.code(), Some(1), "{}", text(&result.stderr));
        assert!(result.stdout.is_empty() && !dir.0.join("blocked.json").exists());
    }
    for args in [
        vec!["--collect-decisions", "east", "east reply.json"],
        vec!["--for-profile", "east", "--decisions", "west.json"],
        vec!["--select", "east:2", "--sheet-sha256", &east],
        vec!["--decision-template", "--sheet-sha256", &east],
        vec!["--unchanged", "east", "--decision-template"],
        [&first[..], &["--decision-template"]].concat(),
        [&first[..], &["--for-profile", "east"]].concat(),
        [&first[..], &["--include-access-loss"]].concat(),
    ] {
        assert_eq!(
            save(&args, "blocked.json").status.code(),
            Some(2),
            "{args:?}"
        );
    }
    let single = run(&[
        "review",
        "--app",
        "east",
        "--from",
        "audit.json",
        "--decisions",
        "west.json",
        "--export",
        "blocked.json",
    ]);
    assert_eq!(single.status.code(), Some(2));
    assert!(!dir.0.join("blocked.json").exists());
    let mut last_totals = None;
    for (file, replies, pending) in [
        ("partial.json", first.to_vec(), 1),
        ("both.json", [second, first].concat(), 0),
    ] {
        let saved = save(&replies, file);
        assert!(saved.status.success(), "{}", text(&saved.stderr));
        assert!(text(&saved.stdout).contains(&sha256(&bytes(file))));
        assert!(!text(&saved.stdout).contains("private-case"));
        let result = preview(file);
        assert!(result.status.success(), "{}", text(&result.stderr));
        let data: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(data["decisions"]["pending"], pending);
        assert_eq!(data["decisions"]["declined"], 1 - pending);
        assert_eq!(data["decisions"]["accepted"], 1);
        assert_eq!(
            data["totals"]["agreements"]["suite"]["billing"]["next_month_savings_cents"],
            -500
        );
        if let Some(previous) = last_totals.replace(data["totals"].clone()) {
            assert_eq!(previous, data["totals"]);
        }
    }
    assert!(!save(&first, "both.json").status.success());
    fs::write(
        dir.0.join("west.csv"),
        text(&bytes("west.csv")).replace("kim@", "changed@"),
    )
    .unwrap();
    assert!(!save(&first, "blocked.json").status.success());
    assert!(!dir.0.join("blocked.json").exists());
}

#[test]
fn decision_limits_count_only_accepted_items_and_still_recheck_empty_profiles() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    let dir = Workspace::new("decision-limits");
    let profiles = dir.0.join("seatwise.d");
    fs::create_dir(&profiles).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    for (key, count, limit) in [("east", 251, 250), ("west", 251, 251), ("quiet", 1, 1)] {
        fs::write(profiles.join(format!("{key}.toml")), format!(
            "version=1\napplication='custom'\nworkspace='{key}'\ncsv='{key}.csv'\nas_of='{today}'\n\
             [policy]\nmax_changes={limit}\n[policy.licenses.pro]\ninactive='unassign'\n"
        )).unwrap();
        let mut csv = String::from("email,license,protected,assigned_on,last_active\n");
        for i in 0..count {
            csv.push_str(&format!(
                "{key}{i}@example.com,pro,{},2020-01-01,2020-02-02\n",
                key == "quiet"
            ));
        }
        fs::write(dir.0.join(format!("{key}.csv")), csv).unwrap();
    }
    let run = |args: &[&str]| run_in(&dir.0, args);
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "proposals",
        "--export",
        "audit.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let template = run(&[
        "review",
        "--all",
        "--from",
        "audit.json",
        "--decision-template",
        "--export",
        "pending.json",
    ]);
    assert!(template.status.success(), "{}", text(&template.stderr));
    let mut sheet = DecisionSheet::parse(&fs::read(dir.0.join("pending.json")).unwrap()).unwrap();
    assert_eq!(sheet.items().len(), 502);
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/east.toml",
            "seatwise.d/west.toml",
            "seatwise.d/quiet.toml",
            "east.csv",
            "west.csv",
            "quiet.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let original = fs::read(dir.0.join("audit.json")).unwrap();
    let preview = |sheet: &DecisionSheet| {
        fs::write(dir.0.join("decisions.json"), sheet.to_json().unwrap()).unwrap();
        run(&[
            "review",
            "--all",
            "--from",
            "audit.json",
            "--decisions",
            "decisions.json",
            "--preview",
            "--json",
        ])
    };
    for key in ["east", "west"] {
        for record in 2..=252 {
            sheet
                .record(key, record, Decision::Accepted, Some("case-42"))
                .unwrap();
        }
    }
    assert!(text(&preview(&sheet).stderr).contains("selection exceeds the handoff limit"));
    sheet.record("east", 252, Decision::Pending, None).unwrap();
    assert!(text(&preview(&sheet).stderr).contains("portfolio handoff limit"));
    assert!(
        saved
            .preview_decisions(today, &original, &sheet, false)
            .is_err()
    );
    sheet
        .record("west", 252, Decision::Declined, Some("case-43"))
        .unwrap();
    let output = preview(&sheet);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let accepted: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(accepted["totals"]["changes"], 500);
    let forecast = saved
        .preview_decisions(today, &original, &sheet, false)
        .unwrap();
    assert_eq!(
        serde_json::to_value(forecast.totals).unwrap(),
        accepted["totals"]
    );
    assert_eq!(accepted["scenarios"]["quiet"]["summary"]["keeps"], 1);
    let quiet = dir.0.join("quiet.csv");
    fs::write(
        &quiet,
        fs::read_to_string(&quiet)
            .unwrap()
            .replace("quiet0", "quiet1"),
    )
    .unwrap();
    let refused = preview(&sheet);
    assert!(!refused.status.success() && refused.stdout.is_empty());
}

#[test]
fn agreement_preview_rechecks_explicitly_unchanged_members_without_selecting_their_proposals() {
    let dir = shared_agreement("shared-preview");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "review.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let preview = |held: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            "review.json",
            "--select",
            "east:2",
            "--unchanged",
            held,
            "--preview",
            "--json",
        ])
    };
    let result = preview("west");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["totals"]["changes"], 1);
    assert_eq!(
        data["scenarios"]["west"]["by_license"],
        serde_json::json!({})
    );
    assert_eq!(
        data["totals"]["agreements"]["suite"]["billing"]["next_month_savings_cents"],
        -500
    );
    assert_eq!(
        data["totals"]["currencies"]["USD"]["current_monthly_cents"],
        9500
    );
    assert!(!text(&result.stdout).contains('@'));
    for key in ["east", "west,west"] {
        assert!(!preview(key).status.success());
    }
    let path = dir.0.join("west.csv");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap().replace("kim@", "other@"),
    )
    .unwrap();
    let result = preview("west");
    assert!(!result.status.success() && result.stdout.is_empty());
    assert!(text(&result.stderr).contains("review mismatch"));
}

#[test]
fn agreement_omits_incomplete_costs_without_dropping_findings_or_duplicating_reminders() {
    let dir = shared_agreement("shared-coverage");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    for file in ["due.json", "due.ics"] {
        assert!(run(&["renewals", "--export", file]).status.success());
    }
    let due = read("due.json");
    assert_eq!(due["profiles"], 2);
    assert_eq!(due["notices"].as_array().unwrap().len(), 1);
    assert_eq!(due["notices"][0]["profile"], "agreement/suite");
    let calendar = fs::read_to_string(dir.0.join("due.ics"))
        .unwrap()
        .replace("\r\n ", "");
    assert_eq!(calendar.matches("BEGIN:VEVENT").count(), 2);
    assert!(calendar.contains("SUMMARY:Notice deadline: agreement/suite"));
    let only = |file: &str| run(&["audit", "--all", "--only", "west", "--export", file]);
    assert!(only("partial.json").status.success());
    let partial = read("partial.json");
    assert_eq!(partial["totals"]["changes"], 1);
    assert_eq!(partial["totals"]["without_estimate"], 1);
    assert!(
        partial["totals"]["currencies"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    let path = dir.0.join("seatwise.d/west.toml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, original.replace("agreement='suite'", "")).unwrap();
    assert!(!only("standalone.json").status.success());
    assert!(!dir.0.join("standalone.json").exists());
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    for (file, config) in [
        (
            "mismatch.json",
            original.replace(&date.to_string(), &date.yesterday().unwrap().to_string()),
        ),
        (
            "unpriced.json",
            original.replace("tiers.standard", "tiers.other"),
        ),
    ] {
        fs::write(&path, config).unwrap();
        let result = run(&["audit", "--all", "--export", file]);
        assert!(result.status.success(), "{}", text(&result.stderr));
        let data = read(file);
        assert_eq!(data["totals"]["changes"], 2);
        assert_eq!(data["totals"]["without_estimate"], 2);
        assert!(data["totals"]["agreements"]["suite"]["billing"].is_null());
        assert!(data["totals"]["currencies"].as_object().unwrap().is_empty());
    }
}

#[test]
fn agreement_floor_can_absorb_every_proposal_but_still_supplies_a_price() {
    let dir = shared_agreement("shared-floor");
    let terms = dir.0.join("seatwise.d/agreements/suite.toml");
    let original = fs::read_to_string(&terms).unwrap();
    fs::write(&terms, original.replace("6800", "10000")).unwrap();
    let result = run_in(&dir.0, &["audit", "--all", "--export", "costs.json"]);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("costs.json")).unwrap()).unwrap();
    let totals = &saved["totals"];
    assert_eq!(totals["changes"], 2);
    assert_eq!(totals["without_estimate"], 0);
    assert_eq!(totals["currencies"]["USD"]["current_monthly_cents"], 10500);
    assert_eq!(totals["currencies"]["USD"]["next_month_savings_cents"], 0);
    assert_eq!(
        totals["currencies"]["USD"]["renewal_annual_savings_cents"],
        0
    );
    for invalid in [
        original.replace("gong/west", "figma/west"),
        original.replace("gong/west", "custom/east"),
        original.replace("suite", "other"),
    ] {
        fs::write(&terms, invalid).unwrap();
        assert!(!run_in(&dir.0, &["audit", "--app", "east"]).status.success());
    }
    fs::write(&terms, &original).unwrap();
    fs::write(
        terms.with_file_name("also.toml"),
        original.replace("suite", "also"),
    )
    .unwrap();
    assert!(!run_in(&dir.0, &["audit", "--app", "east"]).status.success());
}

#[test]
fn agreement_invoices_reject_member_charges_and_require_complete_consistent_bindings() {
    let dir = shared_agreement("shared-invoice");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let pay = |rows: &str| {
        fs::write(
            dir.0.join("paid.csv"),
            format!(
                "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n{rows}"
            ),
        )
        .unwrap();
        run(&[
            "contracts",
            "reconcile",
            "--invoices",
            "paid.csv",
            "--export",
            "out.json",
        ])
    };
    let invoice = "agreement,suite,2025-01,USD,9500,7300,true\n";
    let west = dir.0.join("seatwise.d/west.toml");
    let original = fs::read_to_string(&west).unwrap();
    for invalid in [
        original.replace("USD", "CAD"),
        original.replace("agreement='suite'", ""),
        original.replace("agreement='suite'", "agreement='../suite'"),
        original.replace("[contract]", "[contract]\nfixed_monthly_cents=500"),
        original.replace("workspace='west'", "workspace='south'"),
        original.replace("3000", "3000, planned_additions=1"),
    ] {
        fs::write(&west, invalid).unwrap();
        let result = pay(invoice);
        assert!(
            !result.status.success()
                && result.stdout.is_empty()
                && !dir.0.join("out.json").exists()
        );
    }
    fs::remove_file(&west).unwrap();
    assert!(!pay(invoice).status.success());
    fs::write(&west, original).unwrap();
    assert!(!pay(&invoice.repeat(2)).status.success());
    assert!(
        !pay(&format!("{invoice}gong,west,2025-01,USD,3000,0,true\n"))
            .status
            .success()
    );
    assert!(
        text(&run(&["contracts", "list"]).stdout)
            .contains("Agreement suite | USD | 2 subscriptions")
    );
    let result = pay(&format!(
        "{invoice}agreement,suite,2025-02,USD,9500,8300,false\n"
    ));
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved = fs::read_to_string(dir.0.join("out.json")).unwrap();
    assert!(!saved.contains("suite") && !saved.contains("8300"));
    let data: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["version"], 3);
    assert_eq!(data["shared_subscriptions"], 2);
    assert_eq!(data["agreements"], 1);
    assert_eq!(data["months"]["2025-01"]["USD"]["configured"], 1);
    assert_eq!(
        data["months"]["2025-01"]["USD"]["realized_savings_cents"],
        2200
    );
    assert_eq!(data["months"]["2025-02"]["USD"]["pending"], 1);
}

#[test]
fn invoice_reconciliation_requires_closed_matched_periods_and_omits_pending_spend() {
    let dir = mapped_workspace("invoices");
    let csv = "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\ncustom,sample,2025-02,USD,12300,10500,true\ncustom,sample,2025-03,USD,55555,11111,false\n";
    let reconcile = |data: &str| {
        fs::write(dir.0.join("cost.csv"), data).unwrap();
        run_in(
            &dir.0,
            &[
                "contracts",
                "reconcile",
                "--invoices",
                "cost.csv",
                "--export",
                "confirmed.json",
            ],
        )
    };
    for bad in [
        csv.replace("2025-03", "2025-02"),
        csv.replace("2025-02", "2099-02"),
        csv.replace("USD", "CAD"),
        csv.replace("sample", "other"),
    ] {
        let out = reconcile(&bad);
        assert!(
            !out.status.success()
                && out.stdout.is_empty()
                && !dir.0.join("confirmed.json").exists()
        );
    }
    let out = reconcile(csv);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("realized savings 18.00"));
    let data = fs::read_to_string(dir.0.join("confirmed.json")).unwrap();
    assert!(!data.contains("55555") && !data.contains("11111"));
    let saved: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(saved["months"]["2025-03"]["USD"]["pending"], 1);
    assert!(
        saved["months"]["2025-03"]["USD"]
            .get("realized_savings_cents")
            .is_none()
    );
    assert_eq!(
        saved["months"]["2025-02"]["USD"]["realized_savings_cents"],
        1800
    );
}

#[test]
fn invoice_period_includes_empty_months_and_never_filters_unexpected_rows() {
    let dir = shared_agreement("invoice-period");
    let header = "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n";
    let path = dir.0.join("period.json");
    let run = |csv: &str, args: &[&str]| {
        fs::write(dir.0.join("paid.csv"), csv).unwrap();
        let mut command = vec![
            "contracts",
            "reconcile",
            "--invoices",
            "paid.csv",
            "--export",
            "period.json",
        ];
        command.extend_from_slice(args);
        run_in(&dir.0, &command)
    };
    let window = ["--from-month", "2024-11", "--through-month", "2025-03"];
    let csv = format!(
        "{header}agreement,suite,2024-12,USD,9500,7300,true\n\
         agreement,suite,2025-02,USD,9500,9900,true\n\
         agreement,suite,2025-03,USD,9500,1500,false\n"
    );
    for args in [
        &window[..2],
        &window[2..],
        &["--from-month", "2024-11", "--through-month", "2025-02"],
        &["--from-month", "2025-01", "--through-month", "2025-03"],
        &["--from-month", "2025-03", "--through-month", "2024-11"],
        &["--from-month", "2024-11", "--through-month", "2025-3"],
    ] {
        let out = run(&csv, args);
        assert!(!out.status.success() && out.stdout.is_empty() && !path.exists());
    }
    let out = run(&csv, &window);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains(
        "Total 2024-11 through 2025-03 | USD | 2/5 confirmed | 1 pending | 2 missing | partial: baseline 190.00 | paid 172.00 | realized savings 18.00"
    ));
    let saved = fs::read_to_string(path).unwrap();
    assert!(!saved.contains("suite") && !saved.contains("1500"));
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["version"], 4);
    assert_eq!(report["months"].as_object().unwrap().len(), 5);
    assert_eq!(
        report["period"]["currencies"]["USD"]["realized_savings_cents"],
        1800
    );
    for missing in ["2024-11", "2025-01"] {
        assert_eq!(
            report["months"][missing]["USD"],
            serde_json::json!({"configured":1,"confirmed":0,"pending":0,"missing":1})
        );
    }
}

#[test]
fn saved_invoice_scopes_follow_a_split_without_reading_current_profiles() {
    let dir = shared_agreement("historic-invoices");
    let capture = |first: &str, last: &str, output: &str| {
        run_in(
            &dir.0,
            &[
                "contracts",
                "snapshot",
                "--from-month",
                first,
                "--through-month",
                last,
                "--export",
                output,
            ],
        )
    };
    let shared = "joint.billing.json";
    let separate = "split.billing.json";
    assert!(capture("2025-01", "2025-01", shared).status.success());
    let original = fs::read_to_string(dir.0.join(shared)).unwrap();
    assert!(!original.contains("monthly_cents") && !original.contains("example.com"));
    assert!(!capture("2025-02", "2025-03", shared).status.success());
    assert_eq!(fs::read_to_string(dir.0.join(shared)).unwrap(), original);
    let profiles = dir.0.join("seatwise.d");
    for key in ["east", "west"] {
        let path = profiles.join(format!("{key}.toml"));
        let policy = fs::read_to_string(&path)
            .unwrap()
            .replace("agreement='suite'", "");
        fs::write(path, policy).unwrap();
    }
    assert!(!capture("2025-02", "2025-03", separate).status.success());
    fs::remove_file(profiles.join("agreements/suite.toml")).unwrap();
    assert!(capture("2025-02", "2025-03", separate).status.success());
    fs::write(profiles.join("east.toml"), "unreadable = [").unwrap();
    let header = "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n";
    let rows = "agreement,suite,2025-01,USD,9500,7300,true\n\
                custom,east,2025-02,USD,6000,5500,true\n\
                gong,west,2025-02,USD,3000,1234,false\n";
    let out = dir.0.join("period.json");
    let run = |input: &str, args: &[&str]| {
        fs::write(dir.0.join("paid.csv"), format!("{header}{input}")).unwrap();
        let mut command = vec![
            "contracts",
            "reconcile",
            "--invoices",
            "paid.csv",
            "--export",
            "period.json",
        ];
        command.extend_from_slice(args);
        run_in(&dir.0, &command)
    };
    let flags = [
        "--scope",
        separate,
        "--scope",
        shared,
        "--from-month",
        "2025-01",
        "--through-month",
        "2025-03",
    ];
    for bad in [&flags[..4], &flags[2..], &flags[4..]] {
        assert!(!run(rows, bad).status.success() && !out.exists());
    }
    for bad in [
        "agreement,suite,2025-02,USD,9500,7300,true\n",
        "custom,east,2025-01,USD,6000,5500,true\n",
        "gong,west,2025-03,CAD,3000,2900,true\n",
    ] {
        let result = run(bad, &flags);
        assert!(!result.status.success() && result.stdout.is_empty() && !out.exists());
    }
    for change in [
        original.replace("suite", "new"),
        original.replace("\"version\": 1", "\"version\": 2"),
        original.replace("2025-01", "2025-02"),
    ] {
        fs::write(dir.0.join(shared), change).unwrap();
        assert!(!run(rows, &flags).status.success() && !out.exists());
    }
    fs::write(dir.0.join(shared), original).unwrap();
    let result = run(rows, &flags);
    assert!(result.status.success(), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains("2/5 confirmed | 1 pending | 2 missing"));
    let saved = fs::read_to_string(&out).unwrap();
    for private in ["east", "west", "suite", "1234"] {
        assert!(!saved.contains(private) && !text(&result.stdout).contains(private));
    }
    let report: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["version"], 5);
    assert_eq!(report["scopes"][0]["shared_subscriptions"], 2);
    assert_eq!(report["scopes"][1]["agreements"], 0);
    assert_eq!(report["months"]["2025-01"]["USD"]["configured"], 1);
    assert_eq!(report["months"]["2025-03"]["USD"]["missing"], 2);
    assert_eq!(
        report["period"]["currencies"]["USD"]["realized_savings_cents"],
        2700
    );
    #[cfg(unix)]
    for path in [dir.0.join(shared), dir.0.join(separate), out] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
}

#[test]
fn invoice_coverage_includes_absent_currencies_and_distinguishes_zero_from_unknown() {
    let dir = mapped_workspace("invoice-coverage");
    let profiles = dir.0.join("seatwise.d");
    let policy = fs::read_to_string(profiles.join("training.toml")).unwrap();
    for (name, currency) in [("east", "USD"), ("west", "CAD"), ("unpriced", "")] {
        let profile = if currency.is_empty() {
            policy.split("[contract]").next().unwrap()
        } else {
            &policy
        };
        fs::write(
            profiles.join(format!("{name}.toml")),
            profile
                .replace("workspace = \"sample\"", &format!("workspace = \"{name}\""))
                .replace("USD", currency),
        )
        .unwrap();
    }
    fs::write(
        dir.0.join("paid.csv"),
        "application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
         custom,sample,2025-02,USD,9000,9700,true\n\
         custom,west,2025-03,CAD,7400,7400,true\n\
         custom,east,2025-03,USD,9900,9500,false\n",
    )
    .unwrap();
    let out = run_in(
        &dir.0,
        &[
            "contracts",
            "reconcile",
            "--invoices",
            "paid.csv",
            "--export",
            "actual.json",
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let screen = text(&out.stdout);
    assert!(
        screen.contains("1/2 confirmed | 0 pending | 1 missing | partial:")
            && screen.contains("realized savings -7.00"),
        "{screen}"
    );
    assert!(screen.contains("0/1 confirmed | 0 pending | 1 missing | no confirmed amounts"));
    let saved = fs::read_to_string(dir.0.join("actual.json")).unwrap();
    assert!(!saved.contains("9900") && !saved.contains("sample") && !saved.contains("west"));
    let data: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["version"], 2);
    assert_eq!(data["unpriced"], 1);
    let months = &data["months"];
    assert_eq!(
        months["2025-02"]["CAD"],
        serde_json::json!({"configured":1,"confirmed":0,"pending":0,"missing":1})
    );
    assert_eq!(months["2025-02"]["USD"]["realized_savings_cents"], -700);
    assert_eq!(
        months["2025-03"]["USD"],
        serde_json::json!({"configured":2,"confirmed":0,"pending":1,"missing":1})
    );
    assert_eq!(months["2025-03"]["CAD"]["realized_savings_cents"], 0);
}

fn capture_directory_snapshot(direct: bool) -> (Workspace, jiff::civil::Date, String, String) {
    use seatwise::apps::portfolio::decisions::Decision;
    let dir = Workspace::new(if direct {
        "direct-decisions"
    } else {
        "group-decisions"
    });
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let profile = format!(
        "version=1\napplication='custom'\nworkspace='studio'\naccount='tenant'\n\
        csv='users.csv'\nas_of='{day}'\ngrants={{assignments='roles.csv',memberships='members.csv'}}\n\
        [policy]\nowner='entra'\ncoverage_days=180\n\
        licenses.pro={{inactive='downgrade',target='basic'}}\nlicenses.basic.inactive='keep'"
    );
    let users = "account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        tenant,u1,lea@example.com,pro,2020-01-01,false,west,principal-1,2020-02-01\n\
        tenant,u2,ira@example.com,pro,2020-01-01,false,west,principal-2,2020-02-01\n\
        tenant,u3,jo@example.com,basic,2020-01-01,true,west,principal-3,\n";
    let roles = format!(
        "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        {day},west,source-id,entra,group,custom,studio,pro\n\
        {day},west,target-id,entra,group,custom,studio,basic\n"
    );
    let members = format!(
        "as_of,authority_id,grant_id,user_id,email,inherited\n\
        {day},west,source-id,principal-1,lea@example.com,false\n\
        {day},west,source-id,principal-2,ira@example.com,false\n\
        {day},west,target-id,principal-3,jo@example.com,false\n"
    );
    let (roles, members, flag) = if direct {
        let mut roles = roles.replace(",group,", ",direct,");
        roles.push_str(&format!(
            "{day},west,second-id,entra,direct,custom,studio,pro\n"
        ));
        (
            roles,
            members.replace("source-id,principal-2", "second-id,principal-2"),
            "--directory-direct",
        )
    } else {
        (roles, members, "--directory-groups")
    };
    let files = [
        ("seatwise.d/studio.toml", profile.as_bytes()),
        ("users.csv", users.as_bytes()),
        ("roles.csv", roles.as_bytes()),
        ("members.csv", members.as_bytes()),
    ];
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    for (path, bytes) in files {
        fs::write(dir.0.join(path), bytes).unwrap();
    }
    let host = seatwise::apps::portfolio::Workspace::from_files(files).unwrap();
    let mut request = host.decision_template(day).unwrap();
    request
        .sheet
        .record("studio", 2, Decision::Declined, Some("hold-1"))
        .unwrap();
    request
        .sheet
        .record("studio", 3, Decision::Accepted, Some("review-2"))
        .unwrap();
    let (reply, pin) = request.sheet.export().unwrap();
    let archive = if direct {
        host.archive_direct_decisions(day, &request.audit_json, &reply, &pin, false)
    } else {
        host.archive_group_decisions(day, &request.audit_json, &reply, &pin, false)
    }
    .unwrap();
    fs::write(dir.0.join("audit.json"), request.audit_json).unwrap();
    fs::write(dir.0.join("reply.json"), reply).unwrap();
    fs::write(dir.0.join("queue.json"), archive.worklist_json).unwrap();
    let capture = [
        "snapshot",
        "--all",
        flag,
        "--worklist",
        "queue.json",
        "--from",
        "audit.json",
        "--decisions",
        "reply.json",
        "--sheet-sha256",
        &pin,
        "--export",
        "group.json",
    ];
    let snapshot = dir.0.join("group.json");
    if direct {
        assert_eq!(
            run(&[&capture[..], &["--directory-groups"]].concat())
                .status
                .code(),
            Some(2)
        );
        assert_eq!(
            run(&[&capture[..5], &capture[11..]].concat()).status.code(),
            Some(2)
        );
    }
    assert_eq!(
        run(&[&capture[..], &["--include-access-loss"]].concat())
            .status
            .code(),
        Some(2)
    );
    for (name, source) in [("roles.csv", &roles), ("members.csv", &members)] {
        fs::write(dir.0.join(name), source.replace("target-id", "other-id")).unwrap();
    }
    assert_eq!(run(&capture).status.code(), Some(1));
    assert!(!snapshot.exists());
    for (path, bytes) in files {
        fs::write(dir.0.join(path), bytes).unwrap();
    }
    let captured = run(&capture);
    assert!(captured.status.success(), "{}", text(&captured.stderr));
    assert_eq!(fs::read(snapshot).unwrap(), archive.snapshot_json);
    (dir, day, pin, archive.snapshot_sha256)
}

#[test]
fn direct_snapshot_matches_the_offline_host_and_requires_both_exports_for_routing() {
    let (dir, day, _, digest) = capture_directory_snapshot(true);
    let run = |args: &[&str]| run_in(&dir.0, args);
    let inputs = [
        "--worklist",
        "queue.json",
        "--snapshot",
        "group.json",
        "--snapshot-sha256",
        &digest,
    ];
    let export = ["--export", "routing.json"];
    let routing = dir.0.join("routing.json");
    let review = [&["app", "direct-review"][..], &inputs, &export].concat();
    for incomplete in [
        &[][..],
        &["--before-app", "before.csv"],
        &["--before-directory", "before.json"],
    ] {
        assert_eq!(
            run(&[&review[..], incomplete].concat()).status.code(),
            Some(2)
        );
    }
    assert_eq!(
        run(&[&["app", "group-review"][..], &inputs, &export].concat())
            .status
            .code(),
        Some(1)
    );
    assert!(!routing.exists());
    let date = day.to_string();
    let blank = run(&[
        &[
            "verify",
            "--all",
            "--whole-inventory",
            "--directory-template",
            "--as-of",
            &date,
            "--export",
            "before.json",
        ][..],
        &inputs,
    ]
    .concat());
    assert!(blank.status.success(), "{}", text(&blank.stderr));
    let path = dir.0.join("before.json");
    let mut report: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(report["kind"], "directory_direct_observations");
    assert!(!report.to_string().contains("second-id"));
    fs::write(dir.0.join("before.csv"), format!(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,studio,tenant,{day},u1,lea@example.com,pro,true,true,false\n\
        custom,studio,tenant,{day},u2,ira@example.com,pro,true,true,false\n\
        custom,studio,tenant,{day},u2,ira@example.com,basic,false,true,false\n\
        custom,studio,tenant,{day},u3,jo@example.com,basic,true,true,false\n"
    )).unwrap();
    let before = [
        "--before-app",
        "before.csv",
        "--before-directory",
        "before.json",
    ];
    let checked = [&review[..], &before].concat();
    let check = || run(&checked);
    assert_eq!(check().status.code(), Some(1));
    assert!(!routing.exists());
    report["complete"] = true.into();
    report["supports_in_place"] = true.into();
    for (i, (grant, tier)) in [
        ("source-id", "pro"),
        ("second-id", "pro"),
        ("target-id", "basic"),
    ]
    .into_iter()
    .enumerate()
    {
        report["observations"][i] = serde_json::json!({
            "user_id":format!("u{}", i+1), "directory_user_id":format!("principal-{}", i+1),
            "identity_active":true, "app_assigned":true, "admin":false, "direct_only":true, "isolated":true,
            "grant_ids":[grant], "direct_licenses":[tier], "effective_licenses":[tier],
        });
    }
    fs::write(&path, report.to_string()).unwrap();
    let provider = [
        "--before-provider",
        "fresh.json",
        "--before-provider-sha256",
        &sha256(b"{}"),
    ];
    fs::write(dir.0.join("fresh.json"), b"{}").unwrap();
    for partial in [&provider[..2], &provider[2..]] {
        assert_eq!(
            run(&[checked.as_slice(), partial].concat()).status.code(),
            Some(2)
        );
    }
    let blocked = run(&[checked.as_slice(), &provider].concat());
    assert_eq!(blocked.status.code(), Some(1));
    assert!(text(&blocked.stderr).contains("direct_check"));
    assert!(!routing.exists());
    let saved = check();
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let bytes = fs::read(&routing).unwrap();
    assert!(text(&saved.stdout).contains(&sha256(&bytes)));
    assert!(!text(&saved.stdout).contains("Provider handoff"));
    assert!(!text(&saved.stdout).contains("principal-"));
    assert!(text(&bytes).contains("second-id"));
    for private in [
        "principal-1",
        "principal-3",
        "source-id",
        "target-id",
        "review-2",
        "@",
    ] {
        assert!(!text(&bytes).contains(private));
    }
    assert_eq!(check().status.code(), Some(1));
    assert_eq!(fs::read(routing).unwrap(), bytes);
}

#[test]
fn group_snapshot_matches_the_offline_host_and_detects_drift_outside_the_acceptance() {
    let (dir, day, pin, snapshot_pin) = capture_directory_snapshot(false);
    let run = |args: &[&str]| run_in(&dir.0, args);
    let export = |digest: &str| {
        run(&[
            "app",
            "group-review",
            "--worklist",
            "queue.json",
            "--snapshot",
            "group.json",
            "--snapshot-sha256",
            digest,
            "--export",
            "route.json",
        ])
    };
    let routing = dir.0.join("route.json");
    assert_eq!(export(&pin).status.code(), Some(1));
    assert!(!routing.exists());
    let saved = export(&snapshot_pin);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    let bytes = fs::read(&routing).unwrap();
    assert!(text(&saved.stdout).contains(&sha256(&bytes)));
    assert!(text(&bytes).contains("principal-2"));
    for private in ["principal-1", "principal-3", "review-2", "@"] {
        assert!(!text(&bytes).contains(private));
    }
    assert!(!text(&saved.stdout).contains("principal-"));
    assert_eq!(export(&snapshot_pin).status.code(), Some(1));
    assert_eq!(fs::read(routing).unwrap(), bytes);

    let date = day.to_string();
    let template = |digest: &str, flags: &[&str]| {
        let mut args = vec![
            "verify",
            "--directory-template",
            "--worklist",
            "queue.json",
            "--snapshot",
            "group.json",
            "--snapshot-sha256",
            digest,
            "--as-of",
            &date,
            "--export",
            "blank.json",
        ];
        args.extend_from_slice(flags);
        run(&args)
    };
    let whole = ["--all", "--whole-inventory"];
    let path = dir.0.join("blank.json");
    for flags in [
        &["--all"][..],
        &["--app", "studio", "--whole-inventory"],
        &["--all", "--whole-inventory", "--template"],
        &["--all", "--whole-inventory", "--observed", "here"],
        &[
            "--all",
            "--whole-inventory",
            "--directory-observed",
            "here.json",
        ],
    ] {
        assert_eq!(template(&snapshot_pin, flags).status.code(), Some(2));
    }
    assert_eq!(template(&pin, &whole).status.code(), Some(1));
    assert!(!path.exists());
    let prepared = template(&snapshot_pin, &whole);
    assert!(prepared.status.success(), "{}", text(&prepared.stderr));
    let data = fs::read(&path).unwrap();
    let blank: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(blank["observations"][2]["user_id"], "u3");
    assert_eq!(blank["snapshot_sha256"], snapshot_pin);
    assert_eq!(blank["owner"], "entra");
    assert!(text(&prepared.stdout).contains("No comparison performed"));
    assert!(!text(&prepared.stdout).contains("u3"));
    for private in [
        "principal-",
        "target-id",
        "source-id",
        "review-2",
        "email",
        "@",
    ] {
        assert!(!text(&data).contains(private));
    }
    assert_eq!(template(&snapshot_pin, &whole).status.code(), Some(1));
    assert_eq!(fs::read(path).unwrap(), data);
}

#[test]
fn directory_snapshots_bind_the_member_and_all_group_dependencies_to_review() {
    let dir = Workspace::new("directory-routes");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let args = [
        "app",
        "add",
        "zoom",
        "--owner",
        "hybrid",
        "--recommended",
        "--coverage-days",
        "180",
        "--csv",
        "seats.csv",
        "--as-of",
        &date,
        "--assignments",
        "roles.csv",
        "--memberships",
        "members.csv",
    ];
    assert!(!run(&args[..args.len() - 2]).status.success());
    assert!(run(&args).status.success());
    let assignments = format!(
        "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        {date},example-directory,g1,okta,group,zoom,zoom,licensed\n\
        {date},example-directory,g1,okta,group,gong,west,paid\n\
        {date},example-directory,g2,okta,group,zoom,zoom,licensed\n\
        {date},example-directory,g3,okta,dynamic,zoom,zoom,licensed\n\
        {date},example-directory,a1,okta,direct,zoom,zoom,licensed\n"
    );
    let members = format!(
        "as_of,authority_id,grant_id,user_id,email,inherited\n\
        {date},example-directory,g1,d1,one@example.com,false\n\
        {date},example-directory,g2,d2,two@example.com,false\n\
        {date},example-directory,g2,d3,three@example.com,true\n\
        {date},example-directory,g3,d4,four@example.com,false\n\
        {date},example-directory,a1,d5,five@example.com,false\n"
    );
    let mut roster = "email,authority_id,directory_user_id,license,protected,assigned_on,last_active,last_hosted,last_paid_feature\n".to_owned();
    for (i, name) in ["one", "two", "three", "four", "five"].iter().enumerate() {
        roster.push_str(&format!("{name}@example.com,example-directory,d{},licensed,false,2020-01-01,2020-02-01,2020-03-01,2020-04-01\n",i+1));
    }
    let roles = dir.0.join("roles.csv");
    let users = dir.0.join("members.csv");
    let seats = dir.0.join("seats.csv");
    fs::write(&roles, &assignments).unwrap();
    fs::write(&seats, &roster).unwrap();
    let audit = ["audit", "--all", "--only", "zoom"];
    for bad in [
        members.replace("d2,", "d1,"),
        members.replace("g2,", "g9,"),
        members.replace(&date, "2020-01-01"),
        members.lines().take(5).collect::<Vec<_>>().join("\n"),
    ] {
        fs::write(&users, bad).unwrap();
        let result = run(&audit);
        assert!(!result.status.success() && !text(&result.stderr).contains('@'));
    }
    fs::write(&users, &members).unwrap();
    fs::write(&seats, roster.replace("d2,", "other,")).unwrap();
    assert!(text(&run(&audit).stdout).contains("proposals: 1 | reviews: 4"));
    fs::write(&seats, roster).unwrap();
    let result = run(&[
        "audit",
        "--app",
        "zoom",
        "--report-details",
        "records",
        "--export",
        "check.json",
    ]);
    assert!(
        text(&result.stdout).contains("proposals: 2 | reviews: 3"),
        "{}",
        text(&result.stderr)
    );
    let review = [
        "review",
        "--app",
        "zoom",
        "--from",
        "check.json",
        "--record",
        "3,6",
        "--export",
        "work.json",
    ];
    fs::write(&users, format!("{members}\n")).unwrap();
    assert!(!run(&review).status.success());
    fs::write(&users, &members).unwrap();
    fs::write(&roles, assignments.replace("west", "east")).unwrap();
    assert!(!run(&review).status.success());
    fs::write(&roles, assignments).unwrap();
    assert!(run(&review).status.success());
    let queue = fs::read_to_string(dir.0.join("work.json")).unwrap();
    assert!(!queue.contains('@') && !queue.contains("example-directory"));
    let value: serde_json::Value = serde_json::from_str(&queue).unwrap();
    assert_eq!(value["items"][0]["grant"], "group");
    assert_eq!(value["items"][1]["grant"], "direct");
    let assignments = fs::read_to_string(&roles).unwrap();
    let mut stale_review = review;
    *stale_review.last_mut().unwrap() = "stale.json";
    let profile = dir.0.join("seatwise.d/zoom.toml");
    let settings = fs::read_to_string(&profile).unwrap();
    fs::write(
        &profile,
        settings.replace("plan = \"unknown\"", "plan = \"business\""),
    )
    .unwrap();
    let stale = run(&stale_review);
    assert!(!stale.status.success() && text(&stale.stderr).contains("review mismatch"));
    fs::write(&profile, settings).unwrap();
    for owner in ["google", "onelogin", "jumpcloud", "keycloak"] {
        fs::write(&roles, assignments.replace("okta", owner)).unwrap();
        let output = run(&["audit", "--app", "zoom", "--show", "changes"]);
        assert!(text(&output.stdout).contains("proposals: 2 | reviews: 3"));
        assert!(
            text(&output.stdout)
                .to_lowercase()
                .contains(&format!("owner: {owner}"))
        );
        let stale = run(&stale_review);
        assert!(!stale.status.success() && text(&stale.stderr).contains("review mismatch"));
    }
    fs::write(&roles, assignments.replace("okta", "direct_scim")).unwrap();
    assert!(!run(&audit).status.success());
}

#[test]
fn portfolio_ownership_separates_missing_grants_and_native_profiles_without_partial_output() {
    let dir = Workspace::new("portfolio-ownership");
    let root = dir.0.join("seatwise.d");
    fs::create_dir(&root).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let all = ["app", "ownership", "--all", "--json"];
    let date = "2026-01-01";
    for args in [
        &["app", "ownership"][..],
        &["app", "ownership", "--all", "east"],
        &["app", "ownership", "--all", "--csv", "roster.csv"],
        &["app", "ownership", "--all", "--as-of", date],
        &["app", "ownership", "--csv", "roster.csv", "--as-of", date],
    ] {
        assert_eq!(run(args).status.code(), Some(2), "{args:?}");
    }
    fs::write(
        root.join("design.toml"),
        "version=1\napplication='figma'\nworkspace='design'\nconfig='private.toml'\n",
    )
    .unwrap();
    assert_eq!(run(&all).status.code(), Some(1));
    fs::write(
        root.join("sales.toml"),
        "version=1\napplication='custom'\nworkspace='sales'\n[policy]\n",
    )
    .unwrap();
    assert_eq!(run(&all).status.code(), Some(3));
    fs::write(
        root.join("east.toml"),
        format!(
            "version=1\napplication='custom'\nworkspace='east'\ncsv='roster.csv'\nas_of='{date}'\n\
         grants='evidence.csv'\n[policy]\nowner='okta'\n"
        ),
    )
    .unwrap();
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let row = format!("{date},custom,east,lee@example.com,pro,okta,group,private-dir,first\n");
    let evidence = dir.0.join("evidence.csv");
    fs::write(&evidence, format!("{header}{row}")).unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "email,license\nlee@example.com,pro\n",
    )
    .unwrap();
    let incomplete = run(&all);
    assert_eq!(
        incomplete.status.code(),
        Some(3),
        "{}",
        text(&incomplete.stderr)
    );
    let partial: serde_json::Value = serde_json::from_slice(&incomplete.stdout).unwrap();
    assert_eq!(partial["mapped_reconciled"], false);
    assert_eq!(partial["checked"]["east"]["reconciled"], true);
    assert_eq!(partial["unconfigured"], serde_json::json!(["sales"]));
    assert_eq!(partial["figma"], serde_json::json!(["design"]));
    fs::remove_file(root.join("sales.toml")).unwrap();
    assert!(run(&all).status.success());
    fs::write(
        &evidence,
        format!("{header}{row}{}", row.replace("lee@", "jo@")),
    )
    .unwrap();
    let inputs = review_inputs(
        &dir,
        [
            "seatwise.d/east.toml",
            "seatwise.d/design.toml",
            "roster.csv",
            "evidence.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        inputs.iter().map(|(name, data)| (*name, data.as_slice())),
    )
    .unwrap();
    let sdk = saved.ownership(date.parse().unwrap()).unwrap();
    for details in [false, true] {
        let mut args = all.to_vec();
        if details {
            args.push("--show-records");
        }
        let result = run(&args);
        assert_eq!(result.status.code(), Some(3));
        let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(json, sdk.json(details));
        assert_eq!(json["kind"], "portfolio_ownership");
        let entry = &json["checked"]["east"];
        assert_eq!(entry["counts"]["grant_only"], 1);
        assert_eq!(entry.get("records").is_some(), details);
        if details {
            assert_eq!(
                entry["records"]["grant_only"],
                serde_json::json!([{"grant":3}])
            );
        }
        for private in ["@", "private", "first", ".csv", "savings"] {
            assert!(!text(&result.stdout).contains(private));
        }
    }
    fs::write(
        root.join("west.toml"),
        "version=1\napplication='custom'\nworkspace='west'\n\
        grants='unavailable.csv'\ncsv='missing.csv'\nas_of='2026-01-01'\n[policy]\nowner='okta'",
    )
    .unwrap();
    for args in [&all[..], &all[..3]] {
        let error = run(args);
        assert_eq!(error.status.code(), Some(1));
        assert!(error.stdout.is_empty() && text(&error.stderr).contains("profile west"));
    }
}

#[test]
fn ownership_compares_both_directions_without_reporting_people_or_projecting_costs() {
    let dir = Workspace::new("ownership");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = "2026-01-01";
    let add = [
        "app",
        "add",
        "custom",
        "--owner",
        "hybrid",
        "--grants",
        "grants.csv",
        "--csv",
        "inventory.csv",
        "--as-of",
        day,
    ];
    assert!(run(&add).status.success());
    let grants = format!(
        "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
         {day},custom,custom,lee@example.com,pro,okta,group,tenant,shared1\n\
         {day},gong,sales,lee@example.com,paid,okta,group,tenant,shared1\n\
         {day},custom,custom,jo@example.com,pro,okta,dynamic,tenant,team2\n\
         {day},custom,custom,kim@example.com,pro,direct_scim,direct,client,assignment3\n\
         {day},custom,custom,pat@example.com,pro,okta,group,tenant,team4\n\
         {day},custom,custom,pat@example.com,pro,okta,group,tenant,team5\n"
    );
    fs::write(dir.0.join("grants.csv"), &grants).unwrap();
    let input = "email,license,owner\nlee@example.com,pro,okta\njo@example.com,pro,okta\n\
                 kim@example.com,pro,entra\nsam@example.com,pro,okta\n";
    fs::write(dir.0.join("inventory.csv"), input).unwrap();
    let args = ["app", "ownership", "custom", "--json"];
    let out = run(&args);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["kind"], "assignment_ownership");
    assert_eq!(report["version"], 1);
    assert!(report.get("records").is_none());
    assert_eq!(report["reconciled"], false);
    assert_eq!(
        report["counts"],
        serde_json::json!({
            "inventory":4, "grant_only":1, "matched":{},
            "blocked":{"missing":1,"indirect":1,"shared":1,"mismatch":1}
        })
    );
    let screen = run(&args[..3]);
    assert_eq!(screen.status.code(), Some(3));
    assert!(text(&screen.stdout).contains("Grant-only assignments"));
    assert!(!text(&screen.stdout).contains("Inventory 2"));
    let details = run(&["app", "ownership", "custom", "--show-records", "--json"]);
    assert_eq!(details.status.code(), Some(3));
    let records: serde_json::Value = serde_json::from_slice(&details.stdout).unwrap();
    assert_eq!(records["version"], 2);
    assert_eq!(records["counts"], report["counts"]);
    assert_eq!(
        records["records"],
        serde_json::json!({
            "blocked":[
                {"inventory":2,"reason":"shared","source":{"grant":2}},
                {"inventory":3,"reason":"indirect","source":{"grant":4}},
                {"inventory":4,"reason":"mismatch","source":{"grant":5}},
                {"inventory":5,"reason":"missing","source":null}
            ],
            "grant_only":[{"grant":6}]
        })
    );
    let locations = run(&["app", "ownership", "custom", "--show-records"]);
    assert_eq!(locations.status.code(), Some(3));
    assert!(text(&locations.stdout).contains("Absent from inventory | grant 6"));
    assert!(text(&locations.stdout).contains("Inventory 5 | no grant"));
    for result in [&out, &screen, &details, &locations] {
        for private in [
            "@",
            "tenant",
            "shared1",
            "assignment3",
            "grants.csv",
            "savings",
        ] {
            assert!(!text(&result.stdout).contains(private));
        }
    }
    assert_eq!(
        run(&["audit", "--all", "--only", "custom"]).status.code(),
        Some(1)
    );
    let clean = grants
        .lines()
        .filter(|line| line.starts_with("as_of") || line.contains("kim@"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dir.0.join("grants.csv"), clean).unwrap();
    fs::write(
        dir.0.join("one.csv"),
        "email,license\nkim@example.com,pro\n",
    )
    .unwrap();
    let mut override_args = args.to_vec();
    override_args.extend(["--csv", "one.csv", "--as-of", day]);
    let result = run(&override_args);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["reconciled"], true);
    assert_eq!(report["counts"]["matched"]["direct_scim"]["direct"], 1);
    let mut resolved = override_args.clone();
    resolved.push("--show-records");
    let result = run(&resolved);
    assert!(result.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["records"],
        serde_json::json!({"blocked":[], "grant_only":[]})
    );
    *override_args.last_mut().unwrap() = "2025-12-31";
    assert_eq!(run(&override_args).status.code(), Some(1));
    override_args.push("--show-records");
    let invalid = run(&override_args);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    assert_eq!(run(&args).status.code(), Some(3));
}

#[test]
fn reused_user_id_blocks_ownership_pricing_and_manual_selection() {
    let dir = Workspace::new("reused-user");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    fs::write(dir.0.join("seatwise.d/east.toml"), format!(
        "version=1\napplication='custom'\nworkspace='east'\ncsv='inventory.csv'\nas_of='{day}'\n\
         grants='grants.csv'\n[policy]\nowner='hybrid'\ncoverage_days=90\n\
         licenses.pro.inactive='unassign'\n[contract]\nmodel='per_assignment'\n\
         currency='USD'\ntiers.pro.monthly_cents=2000\n"
    )).unwrap();
    fs::write(
        dir.0.join("grants.csv"),
        format!(
            "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
         {day},custom,east,lee@example.com,pro,direct,direct,app,one\n\
         {day},custom,east,jo@example.com,pro,direct,direct,app,two\n"
        ),
    )
    .unwrap();
    let inventory = dir.0.join("inventory.csv");
    let rows = "user_id,email,license,assigned_on,protected,last_active\n\
                subject1,lee@example.com,pro,2024-01-01,false,2024-02-01\n\
                subject1,jo@example.com,pro,2024-01-01,true,2024-02-01\n";
    fs::write(&inventory, rows).unwrap();
    let ownership = ["app", "ownership", "east", "--show-records", "--json"];
    let out = run(&ownership);
    assert_eq!(out.status.code(), Some(3));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["counts"]["blocked"]["mismatch"], 2);
    assert_eq!(report["records"]["blocked"][1]["source"]["grant"], 3);
    let audit = run(&[
        "audit",
        "--app",
        "east",
        "--report-details",
        "records",
        "--export",
        "review.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let portfolio = run(&["audit", "--all", "--only", "east"]);
    for result in [&audit, &portfolio] {
        let summary = text(&result.stdout);
        assert!(
            summary.contains("proposals: 0 | reviews: 1 | keeps: 1"),
            "{summary}"
        );
        assert!(
            summary.contains("ambiguous application user_id"),
            "{summary}"
        );
        assert!(!summary.contains("240.00"));
    }
    let review = run(&[
        "review",
        "--app",
        "east",
        "--from",
        "review.json",
        "--record",
        "2",
        "--export",
        "work.json",
    ]);
    assert!(!review.status.success() && !dir.0.join("work.json").exists());
    for result in [&out, &audit, &portfolio, &review] {
        for data in [&result.stdout, &result.stderr] {
            assert!(!text(data).contains('@') && !text(data).contains("subject1"));
        }
    }
    fs::write(inventory, rows.replace("subject1,jo", "subject2,jo")).unwrap();
    assert!(run(&ownership).status.success());
    assert!(
        text(&run(&["audit", "--app", "east"]).stdout)
            .contains("potential annual renewal savings 240.00")
    );
}

#[test]
fn nested_group_dependencies_block_filtered_proposals_and_bind_review_inputs() {
    let dir = Workspace::new("nested-grants");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let args = [
        "app",
        "add",
        "zoom",
        "--owner",
        "hybrid",
        "--recommended",
        "--coverage-days",
        "180",
        "--csv",
        "seats.csv",
        "--as-of",
        &day,
        "--group-links",
        "parents.csv",
        "--grants",
        "workflow.csv",
        "--assignments",
        "roles.csv",
        "--memberships",
        "members.csv",
    ];
    assert!(!run(&args[..args.len() - 4]).status.success());
    let output = run(&args);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let settings = text(&run(&["app", "check", "zoom", "--json"]).stdout);
    assert!(!settings.contains("parents.csv") && !settings.contains("workflow.csv"));
    let settings = serde_json::from_str::<serde_json::Value>(&settings).unwrap();
    assert_eq!(settings["group_links"], true);
    assert_eq!(settings["mixed_grants"], true);
    assert_eq!(
        settings["grant_inputs"],
        serde_json::json!({
            "format": "grants-v1", "files": ["assignments", "memberships", "group-links", "flat"]
        })
    );
    fs::write(
        dir.0.join("roles.csv"),
        format!(
            "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
         {day},dir,g1,google,group,zoom,zoom,licensed\n\
         {day},dir,g2,google,group,gong,sales,paid\n\
         {day},dir,a1,google,direct,zoom,zoom,licensed\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("members.csv"),
        format!(
            "as_of,authority_id,grant_id,user_id,email,inherited\n\
         {day},dir,g1,u1,lee@example.com,false\n\
         {day},dir,g2,u1,lee@example.com,true\n\
         {day},dir,a1,u2,jo@example.com,false\n"
        ),
    )
    .unwrap();
    fs::write(dir.0.join("seats.csv"),
        "email,authority_id,directory_user_id,license,protected,assigned_on,last_active,last_hosted,last_paid_feature\n\
         lee@example.com,dir,u1,licensed,false,2020-01-01,2020-02-01,2020-03-01,2020-04-01\n\
         jo@example.com,dir,u2,licensed,false,2020-01-01,2020-02-01,2020-03-01,2020-04-01\n\
         sam@example.com,,,licensed,false,2020-01-01,2020-02-01,2020-03-01,2020-04-01\n"
    ).unwrap();
    let path = dir.0.join("parents.csv");
    let links = format!("as_of,authority_id,child_group_id,parent_group_id\n{day},dir,g1,g2\n");
    let audit = [
        "audit",
        "--all",
        "--only",
        "zoom",
        "--report-details",
        "records",
        "--export",
        "audit.json",
    ];
    assert!(!run(&audit).status.success());
    assert!(!dir.0.join("audit.json").exists());
    fs::write(&path, &links).unwrap();
    assert!(!run(&audit).status.success());
    let flat = dir.0.join("workflow.csv");
    let workflow = format!(
        "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
         {day},zoom,zoom,sam@example.com,licensed,middleware,middleware,automation,g1\n"
    );
    fs::write(&flat, &workflow).unwrap();
    let out = run(&audit);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("proposals: 2 | reviews: 1") && !text(&out.stdout).contains('@')
    );
    let saved = fs::read_to_string(dir.0.join("audit.json")).unwrap();
    assert!(saved.contains("nested group") && !saved.contains('@'));
    let review = [
        "review",
        "--all",
        "--from",
        "audit.json",
        "--select",
        "zoom:3,zoom:4",
        "--export",
        "manual.json",
    ];
    let mut blocked = review;
    blocked[5] = "zoom:2";
    assert!(!run(&blocked).status.success());
    fs::write(&path, format!("{links}\n")).unwrap();
    let stale = run(&review);
    assert!(!stale.status.success() && text(&stale.stderr).contains("review mismatch"));
    assert!(!dir.0.join("manual.json").exists());
    fs::write(path, links).unwrap();
    fs::write(&flat, workflow.replace(",g1", ",g2")).unwrap();
    let stale = run(&review);
    assert!(!stale.status.success() && text(&stale.stderr).contains("review mismatch"));
    assert!(!dir.0.join("manual.json").exists());
    fs::write(flat, workflow).unwrap();
    let out = run(&review);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let work = fs::read_to_string(dir.0.join("manual.json")).unwrap();
    assert!(!work.contains('@') && !work.contains("parents.csv") && !work.contains("automation"));
    let bundle: serde_json::Value = serde_json::from_str(&work).unwrap();
    let items = &bundle["worklists"]["zoom"]["items"];
    assert_eq!(items[0]["owner"], "google");
    assert_eq!(items[1]["owner"], "middleware");
    assert!(
        items[1]["route"]
            .as_str()
            .unwrap()
            .contains("workflow owner")
    );
}

#[test]
fn split_grant_exports_cannot_hide_a_shared_group_or_revive_an_old_worklist() {
    let dir = Workspace::new("split-grants");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let grant = |app: &str, key: &str, authority: &str| {
        format!("{today},{app},{key},lee@example.com,pro,okta,group,{authority},group1\n")
    };
    for (key, app) in [("east", "custom"), ("west", "gong")] {
        let profile = format!(
            "version=1\napplication='{app}'\nworkspace='{key}'\ncsv='{key}.csv'\nas_of='{today}'\n\
             grants='{key}-grants.csv'\n[policy]\nowner='hybrid'\ncoverage_days=90\n\
             licenses.pro.inactive='unassign'\n[contract]\nmodel='per_assignment'\n\
             currency='USD'\ntiers.pro.monthly_cents=2000\n"
        );
        fs::write(dir.0.join(format!("seatwise.d/{key}.toml")), profile).unwrap();
        fs::write(
            dir.0.join(format!("{key}.csv")),
            format!(
                "user_id,email,license,protected,assigned_on,last_active\n\
                 {key}01,lee@example.com,pro,false,2025-01-01,2025-03-01\n"
            ),
        )
        .unwrap();
    }
    let east = grant("custom", "east", "example-directory");
    let west = grant("gong", "west", "example-directory");
    let a = dir.0.join("east-grants.csv");
    let b = dir.0.join("west-grants.csv");
    fs::write(&a, format!("{header}{east}")).unwrap();
    fs::write(&b, format!("{header}{}", grant("gong", "west", "other"))).unwrap();
    let export = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "review.json",
    ]);
    assert!(export.status.success(), "{}", text(&export.stderr));
    assert!(text(&export.stdout).contains("potential annual renewal savings 480.00"));
    let select = [
        "review",
        "--all",
        "--from",
        "review.json",
        "--select",
        "east:2",
        "--export",
        "work.json",
    ];
    assert!(run(&select).status.success());
    let reject_east = |diagnostic: &str| {
        for args in [
            &["audit", "--all", "--export", "wrong.json"][..],
            &["audit", "--all", "--only", "east"],
            &["audit", "--app", "east"],
            &["app", "ownership", "east", "--show-records", "--json"],
            &["report", "--all", "--export", "wrong.csv"],
            &[
                "review",
                "--all",
                "--from",
                "review.json",
                "--select",
                "east:2",
                "--preview",
                "--json",
            ],
            &[
                "review",
                "--all",
                "--from",
                "review.json",
                "--select",
                "east:2",
                "--export",
                "wrong.json",
            ],
            &[
                "verify",
                "--app",
                "east",
                "--worklist",
                "work.json",
                "--template",
                "--before",
                "east.csv",
                "--as-of",
                &today.to_string(),
                "--export",
                "blank.csv",
            ],
        ] {
            let out = run(args);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            assert!(out.stdout.is_empty());
            let error = text(&out.stderr);
            assert!(error.contains(diagnostic), "{args:?}: {error}");
            for private in ["@", "example-directory", "group1", "group2", "-grants.csv"] {
                assert!(!error.contains(private));
            }
        }
        for path in ["wrong.json", "wrong.csv", "blank.csv"] {
            assert!(!dir.0.join(path).exists());
        }
    };
    let separate = grant("gong", "west", "other").replace(",okta,", ",entra,");
    let competing = grant("custom", "east", "other")
        .replace(",okta,", ",entra,")
        .replace("group1", "group2");
    fs::write(&b, format!("{header}{separate}{competing}")).unwrap();
    assert!(run(&["audit", "--all", "--only", "west"]).status.success());
    reject_east("incomplete grant coverage");
    // A declaration alone cannot override a known assignment in another export.
    let config = dir.0.join("seatwise.d/east.toml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        original
            .replace("grants='east-grants.csv'\n", "")
            .replace("hybrid", "direct"),
    )
    .unwrap();
    assert!(text(&run(&["audit", "--app", "east"]).stderr).contains("incomplete grant coverage"));
    let invalid = dir.0.join("seatwise.d/invalid.toml");
    fs::write(&invalid, "invalid").unwrap();
    assert!(
        text(&run(&["audit", "--app", "east"]).stderr).contains("cannot establish grant coverage")
    );
    fs::remove_file(invalid).unwrap();
    fs::write(&config, original).unwrap();
    // Combining both complete sources exposes the duplicate route for review.
    fs::write(&a, format!("{header}{east}{separate}{competing}")).unwrap();
    let check = run(&["app", "ownership", "east", "--json"]);
    assert_eq!(check.status.code(), Some(3));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&check.stdout).unwrap()["counts"]["blocked"]["conflicting"],
        1
    );
    let combined = run(&["audit", "--all"]);
    assert!(combined.status.success(), "{}", text(&combined.stderr));
    assert!(text(&combined.stdout).contains("USD (2 priced) | monthly 40.00 | estimated next-month savings 20.00 | potential annual renewal savings 240.00"));
    fs::write(&a, format!("{header}{east}")).unwrap();
    fs::write(&b, format!("{header}{west}")).unwrap();
    reject_east("inconsistent grant snapshots");
    assert!(!run(&["audit", "--all", "--only", "west"]).status.success());
    let partial = ["audit", "--all", "--only", "east"];
    let yesterday = today.yesterday().unwrap().to_string();
    for changed in [
        west.replace("example-directory", "EXAMPLE-DIRECTORY"),
        east.replace(&today.to_string(), &yesterday),
        east.repeat(2),
    ] {
        fs::write(&b, format!("{header}{changed}")).unwrap();
        let out = run(&partial);
        assert!(text(&out.stderr).contains("inconsistent grant snapshots"));
    }
    // A disagreement confined to two other sources should not block East.
    fs::write(
        dir.0.join("seatwise.d/other.toml"),
        "version=1\napplication='custom'\nworkspace='other'\ngrants='other.csv'\n[policy]\n",
    )
    .unwrap();
    fs::write(&b, format!("{header}{}", grant("gong", "west", "other"))).unwrap();
    fs::write(
        dir.0.join("other.csv"),
        format!("{header}{}", grant("custom", "other", "other")),
    )
    .unwrap();
    assert!(run(&partial).status.success());
    assert!(!run(&["audit", "--app", "west"]).status.success());
    fs::remove_file(dir.0.join("seatwise.d/other.toml")).unwrap();
    fs::write(&a, format!("{header}{east}{west}")).unwrap();
    let extra = grant("custom", "other", "separate");
    fs::write(
        &b,
        format!("{header}{west}{east}{extra}").replace("lee@", "Lee@"),
    )
    .unwrap();
    let shared = run(&["audit", "--all"]);
    assert!(shared.status.success(), "{}", text(&shared.stderr));
    assert!(text(&shared.stdout).contains("proposals: 0 | reviews: 2"));
    let ownership = run(&["app", "ownership", "east", "--json"]);
    assert_eq!(ownership.status.code(), Some(3));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&ownership.stdout).unwrap()["counts"]["blocked"]
            ["shared"],
        1
    );
}

#[test]
fn shared_group_blocks_even_a_scoped_audit_and_changed_grants_invalidate_portfolio_review() {
    let dir = mapped_workspace("authority");
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let path = dir.0.join("seatwise.d/training.toml");
    let policy = fs::read_to_string(&path)
        .unwrap()
        .replace("2026-12-20", &today)
        .replace("owner = \"manual\"", "owner = \"hybrid\"")
        .replace("version = 1", "version = 1\ngrants = \"grants.csv\"");
    fs::write(&path, &policy).unwrap();
    fs::write(
        dir.0.join("seatwise.d/sales.toml"),
        policy
            .replace("custom", "gong")
            .replace("\"sample\"", "\"west\""),
    )
    .unwrap();
    let grants = format!(
        "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n\
        {today},custom,sample,ada@example.com,pro,okta,group,tenant,A\n\
        {today},custom,sample,sam@example.com,pro,entra,attribute,other,B\n\
        {today},gong,west,ada@example.com,pro,okta,group,tenant,A\n\
        {today},gong,west,sam@example.com,pro,direct_scim,direct,scim-tenant,C\n"
    );
    fs::write(dir.0.join("grants.csv"), &grants).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let scoped = run(&["audit", "--all", "--only", "training"]);
    assert!(
        text(&scoped.stdout).contains("proposals: 1 | reviews: 2"),
        "{}",
        text(&scoped.stderr)
    );
    let audit = run(&[
        "audit",
        "--all",
        "--report-details",
        "records",
        "--export",
        "review.json",
    ]);
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    let review = |records: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            "review.json",
            "--select",
            records,
            "--export",
            "bundle.json",
        ])
    };
    for bad in [
        "training:3,sales:2",
        "training:3,training:3",
        "training:3,missing:3",
    ] {
        assert!(!review(bad).status.success() && !dir.0.join("bundle.json").exists());
    }
    fs::write(
        dir.0.join("grants.csv"),
        grants.replace("tenant,C", "tenant,D"),
    )
    .unwrap();
    assert!(!review("sales:3,training:3").status.success() && !dir.0.join("bundle.json").exists());
    fs::write(dir.0.join("grants.csv"), grants).unwrap();
    let result = review("sales:3,training:3");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let file = fs::read_to_string(dir.0.join("bundle.json")).unwrap();
    assert!(!file.contains('@') && !file.contains("tenant,C"));
    let saved: serde_json::Value = serde_json::from_str(&file).unwrap();
    let item = &saved["worklists"]["sales"]["items"][0];
    assert_eq!(item["owner"], "direct_scim");
    assert!(item.get("activity").is_none());
    assert!(item["route"].as_str().unwrap().contains("SCIM client"));
    assert_eq!(
        saved["worklists"]["training"]["items"][0]["grant"],
        "attribute"
    );
    assert_eq!(
        saved["worklists"]["training"]["items"][0]["classification"],
        "inactive"
    );
}

#[test]
fn portfolio_history_compares_saved_forecasts_without_exposing_subscription_details() {
    let dir = shared_agreement("portfolio-trends");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let export = |name| {
        let output = run(&["report", "--all", "--export", name]);
        assert!(output.status.success(), "{}", text(&output.stderr));
    };
    export("earlier.json");
    let earlier = dir.0.join("earlier.json");
    let mut first: serde_json::Value =
        serde_json::from_slice(&fs::read(&earlier).unwrap()).unwrap();
    let day: jiff::civil::Date = first["run_date"].as_str().unwrap().parse().unwrap();
    let yesterday = day.yesterday().unwrap().to_string();
    first["run_date"] = yesterday.clone().into();
    for entry in first["reports"].as_object_mut().unwrap().values_mut() {
        entry["summary"]["as_of"] = yesterday.clone().into();
    }
    fs::write(&earlier, first.to_string()).unwrap();
    let terms = dir.0.join("seatwise.d/agreements/suite.toml");
    fs::write(
        &terms,
        fs::read_to_string(&terms)
            .unwrap()
            .replace("fixed_monthly_cents = 500", "fixed_monthly_cents = 600"),
    )
    .unwrap();
    let roster = dir.0.join("west.csv");
    fs::write(
        &roster,
        fs::read_to_string(&roster)
            .unwrap()
            .replace("2020-02-02", ""),
    )
    .unwrap();
    export("later.json");
    let screen = run(&[
        "app",
        "history",
        "later.json",
        "earlier.json",
        "--dashboard",
        "compare.html",
    ]);
    assert!(screen.status.success(), "{}", text(&screen.stderr));
    let dashboard = fs::read_to_string(dir.0.join("compare.html")).unwrap();
    for line in [
        "audited +0 | proposals -1 | reviews +1",
        "USD (2 priced) | monthly cost change 1.00",
    ] {
        assert!(text(&screen.stdout).contains(line) && dashboard.contains(line));
    }
    let result = run(&["app", "history", "--json", "later.json", "earlier.json"]);
    assert!(result.status.success() && result.stderr.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["kind"], "portfolio_history");
    assert_eq!(report["runs"][0]["run_date"], yesterday);
    let interval = &report["trends"][0];
    assert_eq!(interval["to"], day.to_string());
    assert_eq!(interval["currencies"]["USD"]["current_monthly_cents"], 100);
    assert_eq!(interval["reviews_delta"], 1);
    for private in [
        "suite",
        "west",
        "east",
        "custom",
        "agreement",
        "@",
        "2020-02",
    ] {
        assert!(!text(&result.stdout).contains(private));
    }
    let invalid = run(&[
        "app",
        "history",
        "--json",
        "later.json",
        "earlier.json",
        "later.json",
    ]);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());

    let grouped = [
        "app",
        "history",
        "--by-application",
        "later.json",
        "earlier.json",
    ];
    let mut json = grouped.to_vec();
    json.push("--json");
    let output = run(&json);
    assert!(output.status.success() && output.stderr.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["kind"], "application_history");
    assert_eq!(report["version"], 2);
    assert_eq!(
        report["runs"][&yesterday]["applications"]["gong"]["assigned"],
        1
    );
    let interval = &report["trends"][0];
    assert_eq!(interval["from"], yesterday);
    assert_eq!(interval["to"], day.to_string());
    assert_eq!(
        interval["cross_application"]["USD"]["current_monthly_cents"],
        100
    );
    assert_eq!(interval["applications"]["gong"]["reviews_delta"], 1);
    assert_eq!(interval["applications"]["gong"]["proposals_delta"], -1);
    assert!(interval["applications"]["gong"]["prepaid"].is_null());
    let stock = serde_json::json!({
        "subscriptions":1, "purchased":0, "unused_now":0, "reclaimable":0,
        "spares_used":0, "reusable_after":0, "additional_needed":0
    });
    assert_eq!(interval["applications"]["custom"]["prepaid"], stock);
    assert_eq!(
        interval["applications"]["custom"]["currencies"],
        serde_json::json!({})
    );
    let screen = run(&grouped);
    assert!(text(&screen.stdout).contains("gong | assigned +0 | proposals -1 | reviews +1"));
    assert!(text(&screen.stdout).contains("Prepaid | subscriptions: 1 | purchased +0"));
    for output in [output, screen] {
        for private in [
            "suite", "\"west\"", "\"east\"", "west /", "east /", "@", "2020-02",
        ] {
            assert!(!text(&output.stdout).contains(private), "{private}");
        }
    }
    let mut dashboard = json.clone();
    dashboard.extend(["--dashboard", "grouped.html"]);
    let saved = run(&dashboard);
    assert!(saved.status.success(), "{}", text(&saved.stderr));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved.stdout).unwrap(),
        report
    );
    let page = fs::read_to_string(dir.0.join("grouped.html")).unwrap();
    assert!(page.contains("gong</th><td>+0</td><td>-1</td><td>+1</td>"));
    assert!(page.contains("Cross-application invoices</th><td>USD</td><td>2</td><td>1.00</td>"));
    assert!(page.contains("custom prepaid changes"));
    for private in [
        "suite",
        "east",
        "west",
        "example.com",
        "2020-02",
        "later.json",
    ] {
        assert!(!page.contains(private), "{private}");
    }

    // The same priced subscriptions now have separate invoices. The portfolio
    // remains comparable but neither subtotal has like-for-like coverage.
    fs::remove_file(terms).unwrap();
    for key in ["east", "west"] {
        let path = dir.0.join(format!("seatwise.d/{key}.toml"));
        let profile = fs::read_to_string(&path)
            .unwrap()
            .replace("agreement='suite'\n", "");
        fs::write(path, profile).unwrap();
    }
    export("split.json");
    let profile = dir.0.join("seatwise.d/east.toml");
    fs::write(
        &profile,
        fs::read_to_string(&profile)
            .unwrap()
            .replace("basic", "starter"),
    )
    .unwrap();
    export("different.json");
    fs::rename(dir.0.join("seatwise.d"), dir.0.join("detached")).unwrap();
    let changed_tiers = run(&[
        "app",
        "history",
        "--by-application",
        "earlier.json",
        "different.json",
        "--dashboard",
        "different.html",
    ]);
    assert!(text(&changed_tiers.stdout).contains("Prepaid: not comparable"));
    let page = fs::read_to_string(dir.0.join("different.html")).unwrap();
    assert!(page.contains("custom prepaid seats are not comparable"));
    assert_eq!(
        page.matches("Not comparable: priced subscriptions changed")
            .count(),
        3
    );
    let mut compare = vec!["app", "history", "--json", "earlier.json", "split.json"];
    let overall: serde_json::Value = serde_json::from_slice(&run(&compare).stdout).unwrap();
    assert_eq!(
        overall["trends"][0]["currencies"]["USD"]["current_monthly_cents"],
        -500
    );
    compare.push("--by-application");
    let split: serde_json::Value = serde_json::from_slice(&run(&compare).stdout).unwrap();
    let interval = &split["trends"][0];
    assert_eq!(interval["applications"]["custom"]["prepaid"], stock);
    let changed = serde_json::json!({"USD": null});
    assert_eq!(interval["cross_application"], changed);
    for key in ["custom", "gong"] {
        assert_eq!(interval["applications"][key]["currencies"], changed);
    }
    compare.push("earlier.json");
    compare.extend(["--dashboard", "invalid.html"]);
    let invalid = run(&compare);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert!(!dir.0.join("invalid.html").exists());
}

#[test]
fn executive_exports_and_history_remain_local_and_aggregate_only() {
    let dir = mapped_workspace("executive");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let current = run(&["review", "--app", "training"]);
    assert!(text(&current.stdout).contains("proposals: 2") && !text(&current.stdout).contains('@'));
    for output in ["summary.html", "summary.csv", "summary.json"] {
        let args = ["report", "--all", "--export", output];
        let result = run(&args);
        assert!(result.status.success(), "{}", text(&result.stderr));
        assert!(!run(&args).status.success());
        let file = fs::read_to_string(dir.0.join(output)).unwrap();
        assert!(!file.contains("example.com") && !file.contains("last_premium"));
    }
    let table = fs::read_to_string(dir.0.join("summary.csv")).unwrap();
    assert!(table.contains("USD,109.00,-4.50,378.00"));
    assert!(
        table
            .lines()
            .nth(1)
            .unwrap()
            .ends_with(",7,2,2,1,3,1,270.00,108.00")
    );
    let html = fs::read_to_string(dir.0.join("summary.html")).unwrap();
    assert!(
        html.contains("default-src 'none'")
            && !html.contains("<script")
            && html.contains("USD -4.50")
            && html.contains("<dt>Reclaimable</dt><dd>2</dd>")
            && html.contains("<dt>Extra needed</dt><dd>1</dd>")
            && html.contains("USD 270.00 without assignment changes, USD 108.00 from proposals")
            && html.contains("Capacity / training")
    );
    assert!(
        run(&[
            "app",
            "history",
            "summary.json",
            "--dashboard",
            "from-history.html"
        ])
        .status
        .success()
    );
    assert_eq!(
        html,
        fs::read_to_string(dir.0.join("from-history.html")).unwrap()
    );
    let mut tampered: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("summary.json")).unwrap()).unwrap();
    let costs = &tampered["totals"]["currencies"]["USD"];
    assert_eq!(
        costs["prepaid"],
        serde_json::json!({
            "subscriptions":1, "purchased":7, "unused_now":2, "reclaimable":2,
            "spares_used":1, "reusable_after":3, "additional_needed":1
        })
    );
    assert!(costs.get("growth").is_none());
    assert_eq!(tampered["version"], 3);
    assert_eq!(costs["renewal_split"]["from_changes_cents"], 10800);
    for field in [
        "/reports/training/summary/billing",
        "/reports/training/summary/billing/inventory/pro",
    ] {
        let mut expanded = tampered.clone();
        expanded.pointer_mut(field).unwrap()["email"] = serde_json::json!("private@example.com");
        fs::write(dir.0.join("extra.json"), expanded.to_string()).unwrap();
        let rejected = run(&["app", "history", "extra.json", "--dashboard", "extra.html"]);
        assert!(!rejected.status.success() && !dir.0.join("extra.html").exists());
        assert!(rejected.stdout.is_empty() && !text(&rejected.stderr).contains('@'));
    }
    let mut inconsistent = tampered.clone();
    let bad = serde_json::json!({"without_changes_cents":27000, "from_changes_cents":37800});
    inconsistent["reports"]["training"]["summary"]["billing"]["renewal_split"] = bad.clone();
    inconsistent["totals"]["currencies"]["USD"]["renewal_split"] = bad;
    fs::write(dir.0.join("inflated.json"), inconsistent.to_string()).unwrap();
    assert!(!run(&["app", "history", "inflated.json"]).status.success());
    let mut legacy = tampered.clone();
    legacy["reports"]["training"]["summary"]["billing"]
        .as_object_mut()
        .unwrap()
        .remove("renewal_split");
    legacy["totals"]["currencies"]["USD"]
        .as_object_mut()
        .unwrap()
        .remove("renewal_split");
    fs::write(dir.0.join("missing-split.json"), legacy.to_string()).unwrap();
    assert!(
        !run(&["app", "history", "missing-split.json"])
            .status
            .success()
    );
    legacy["version"] = serde_json::json!(2);
    fs::write(dir.0.join("v2.json"), legacy.to_string()).unwrap();
    let v2 = run(&["app", "history", "v2.json", "--dashboard", "v2.html"]);
    assert!(v2.status.success() && !text(&v2.stdout).contains("from proposals"));
    legacy["totals"]["currencies"]["USD"]
        .as_object_mut()
        .unwrap()
        .remove("prepaid");
    fs::write(dir.0.join("incomplete.json"), legacy.to_string()).unwrap();
    assert!(!run(&["app", "history", "incomplete.json"]).status.success());
    legacy["version"] = serde_json::json!(1);
    fs::write(dir.0.join("legacy.json"), legacy.to_string()).unwrap();
    let old = run(&[
        "app",
        "history",
        "legacy.json",
        "--dashboard",
        "legacy.html",
    ]);
    assert!(old.status.success(), "{}", text(&old.stderr));
    let old_html = fs::read_to_string(dir.0.join("legacy.html")).unwrap();
    assert!(old_html.contains("USD 378.00") && !old_html.contains("from proposals"));
    assert_eq!(old_html, fs::read_to_string(dir.0.join("v2.html")).unwrap());
    let outlook = run(&["contracts", "outlook", "--from", "legacy.json"]);
    assert!(outlook.status.success());
    assert!(text(&outlook.stdout).contains("potential annual renewal savings 378.00"));
    assert!(!text(&outlook.stdout).contains("from proposals"));
    legacy["reports"]["training"]["summary"]["billing"]["inventory"]["pro"]["unused_now"] =
        serde_json::json!(5);
    fs::write(dir.0.join("conflict.json"), legacy.to_string()).unwrap();
    assert!(!run(&["app", "history", "conflict.json"]).status.success());
    tampered["reports"]["training"]["notice_deadline"] = serde_json::json!("not a date");
    fs::write(dir.0.join("bad.json"), tampered.to_string()).unwrap();
    assert!(
        !run(&["app", "history", "bad.json", "--dashboard", "bad.html"])
            .status
            .success()
    );
    assert!(
        !run(&[
            "audit",
            "--all",
            "--report-details",
            "emails",
            "--export",
            "bad.html"
        ])
        .status
        .success()
    );
    assert!(!dir.0.join("bad.html").exists());
}

const PREPAID: &str = r#"
    [billing]
    model = "prepaid"
    currency = "USD"
    monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
    purchased = { full = 8, dev = 2, collab = 2 }
"#;

fn report_workspace(label: &str) -> Workspace {
    let dir = Workspace::new(label);
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    fs::write(dir.0.join("seatwise.toml"), PREPAID).unwrap();
    dir
}

#[test]
fn selection_preview_reprices_only_selected_assignments_and_separates_currencies() {
    let dir = mapped_workspace("selection-preview");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let path = dir.0.join("seatwise.d/training.toml");
    let policy = fs::read_to_string(&path)
        .unwrap()
        .replace("2026-12-20", &today);
    fs::write(&path, &policy).unwrap();
    fs::write(
        dir.0.join("seatwise.d/sales.toml"),
        policy.replace("custom", "gong"),
    )
    .unwrap();
    fs::write(
        dir.0.join("seatwise.d/events.toml"),
        policy.replace("custom", "zoom").replace("USD", "CAD"),
    )
    .unwrap();
    fs::write(
        dir.0.join("seatwise.d/unpriced.toml"),
        policy
            .split("[contract]")
            .next()
            .unwrap()
            .replace("custom", "outreach"),
    )
    .unwrap();
    let report = run(&[
        "audit",
        "--all",
        "--report-details",
        "emails",
        "--export",
        "detailed.json",
    ]);
    assert!(report.status.success(), "{}", text(&report.stderr));
    let preview = |selection: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            "detailed.json",
            "--select",
            selection,
            "--preview",
            "--json",
        ])
    };
    let result = preview("training:3,sales:2,sales:3,events:3,unpriced:3");
    assert!(result.status.success(), "{}", text(&result.stderr));
    let output = text(&result.stdout);
    for sensitive in [
        "@",
        "last_active",
        "last_login",
        "review_id",
        "\"records\"",
        "\"items\"",
    ] {
        assert!(!output.contains(sensitive), "{sensitive}");
    }
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["kind"], "manual_selection_preview");
    assert_eq!(data["version"], 1);
    assert_eq!(data["totals"]["changes"], 5);
    assert_eq!(data["totals"]["without_estimate"], 1);
    let usd = &data["totals"]["currencies"]["USD"];
    assert_eq!(usd["subscriptions"], 2);
    assert_eq!(usd["prepaid"]["reclaimable"], 3);
    assert_eq!(usd["prepaid"]["additional_needed"], 1);
    assert_eq!(usd["next_month_savings_cents"], -450);
    let selected = run(&[
        "review",
        "--all",
        "--from",
        "detailed.json",
        "--select",
        "training:3,sales:2,sales:3",
        "--preview",
    ]);
    assert!(selected.status.success(), "{}", text(&selected.stderr));
    let screen = text(&selected.stdout);
    let (sales, training) = screen.split_once("training / custom").unwrap();
    assert!(sales.contains("basic: 1 assigned now"));
    assert!(
        sales.contains(
            "3 assigned after proposals | 1 unused now | 0 reusable after | 1 extra needed"
        )
    );
    assert!(
        training.contains(
            "2 assigned after proposals | 1 unused now | 0 reusable after | 0 extra needed"
        )
    );
    assert!(!screen.contains('@') && !screen.contains("last_login"));
    assert_eq!(
        usd["renewal_split"],
        serde_json::json!({
            "without_changes_cents":54000, "from_changes_cents":27000
        })
    );
    assert_eq!(
        data["totals"]["currencies"]["CAD"]["renewal_annual_savings_cents"],
        43200
    );
    assert_eq!(
        data["scenarios"]["sales"]["by_license"]["pro"],
        serde_json::json!({
            "action":"downgrade", "target":"basic", "assignments":2, "access_loss_review":false
        })
    );
    let single = preview("training:3");
    let subset: serde_json::Value = serde_json::from_slice(&single.stdout).unwrap();
    assert_eq!(subset["totals"]["audited"], 5);
    assert_eq!(
        subset["totals"]["currencies"]["USD"]["next_month_savings_cents"],
        0
    );
    assert!(subset["totals"]["currencies"].get("CAD").is_none());
    let mut selection = vec![
        "review",
        "--app",
        "training",
        "--from",
        "detailed.json",
        "--record",
        "3",
    ];
    for invalid in [
        &["--preview", "--export", "queue.json"][..],
        &["--preview", "--emails"],
        &["--json", "--export", "queue.json"],
        &["--json"],
        &[],
    ] {
        let mut args = selection.clone();
        args.extend_from_slice(invalid);
        assert_eq!(run(&args).status.code(), Some(2), "{args:?}");
    }
    assert!(!dir.0.join("queue.json").exists());
    selection.extend(["--export", "queue.json"]);
    assert!(run(&selection).status.success());
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("queue.json")).unwrap()).unwrap();
    assert_eq!(
        data["scenarios"]["training"]["summary"],
        saved["selected_scenario"]
    );
    fs::write(path, policy.replace("USD", "EUR")).unwrap();
    let stale = preview("sales:3,training:3");
    assert!(!stale.status.success() && stale.stdout.is_empty());
    assert!(text(&stale.stderr).contains("review mismatch"));
}

fn mixed_workspace(label: &str) -> (Workspace, String) {
    let dir = mapped_workspace(label);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let training = dir.0.join("seatwise.d/training.toml");
    fs::write(
        &training,
        fs::read_to_string(&training)
            .unwrap()
            .replace("2026-12-20", &today),
    )
    .unwrap();
    let policy = dir.0.join("seatwise.toml");
    let people = dir.0.join("people.csv");
    let roster = fs::read_to_string(SAMPLE)
        .unwrap()
        .replace("2026-12-16", &today);
    fs::write(&people, &roster).unwrap();
    fs::write(&policy, PREPAID).unwrap();
    assert!(
        run(&[
            "app",
            "add",
            "figma",
            "--csv",
            "people.csv",
            "--as-of",
            &today
        ])
        .status
        .success()
    );
    (dir, today)
}

#[test]
fn mixed_decision_sheets_hold_figma_but_recheck_its_costs_and_original_evidence() {
    use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
    use serde_json::{Value, json};
    let (dir, today) = mixed_workspace("mixed-decisions");
    let day = today.parse().unwrap();
    let read = |path: &str| fs::read(dir.0.join(path)).unwrap();
    let review = |args: &[&str]| {
        run_in(
            &dir.0,
            &[
                &["review", "--all", "--from", "audit.json", "--hold-figma"][..],
                args,
            ]
            .concat(),
        )
    };
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/training.toml",
            "examples/licenses.sample.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    assert!(saved.decision_template(day).is_err());
    assert!(saved.records_audit(day, "figma").is_err());
    assert!(saved.records_audit(day, "missing").is_err());
    assert!(!text(&saved.records_audit(day, "training").unwrap()).contains("figma"));
    let request = saved.decision_template_holding_figma(day).unwrap();
    let audit = run_in(
        &dir.0,
        &[
            "audit",
            "--all",
            "--report-details",
            "proposals",
            "--export",
            "audit.json",
        ],
    );
    assert!(audit.status.success(), "{}", text(&audit.stderr));
    assert_eq!(read("audit.json"), request.audit_json);
    let original: Value = serde_json::from_slice(&request.audit_json).unwrap();
    let native = original["reports"]["figma"]["records"].as_array().unwrap();
    assert!(!native.is_empty());
    let pending = review(&["--decision-template", "--export", "pending.json"]);
    assert!(pending.status.success(), "{}", text(&pending.stderr));
    assert!(text(&pending.stdout).contains("Figma held unchanged"));
    let bytes = read("pending.json");
    assert_eq!(serde_json::to_vec_pretty(&request.sheet).unwrap(), bytes);
    assert!(!text(&bytes).contains("figma"));
    let mut reply = DecisionSheet::parse(&bytes).unwrap();
    assert_eq!(reply.items().len(), 2);
    assert!(
        reply
            .record("figma", 6, Decision::Accepted, Some("case-1"))
            .is_err()
    );
    reply
        .record("training", 3, Decision::Accepted, Some("case-2"))
        .unwrap();
    let response = reply.to_json().unwrap();
    fs::write(dir.0.join("reply.json"), &response).unwrap();
    let pin = sha256(&response);
    let compare = |extra: &[&str]| {
        run_in(
            &dir.0,
            &[
                &[
                    "contracts",
                    "compare",
                    "figma",
                    "--terms",
                    "offer.toml",
                    "--from",
                    "audit.json",
                    "--decisions",
                    "reply.json",
                    "--sheet-sha256",
                    &pin,
                    "--json",
                ][..],
                extra,
            ]
            .concat(),
        )
    };
    let terms = saved
        .pricing_template("figma", false)
        .unwrap()
        .replace("2450", "2550");
    fs::write(dir.0.join("offer.toml"), &terms).unwrap();
    assert!(!compare(&[]).status.success());
    let offer = compare(&["--hold-figma"]);
    assert!(offer.status.success(), "{}", text(&offer.stderr));
    let priced: Value = serde_json::from_slice(&offer.stdout).unwrap();
    assert_eq!(priced["decisions"]["figma_held"], true);
    assert_eq!(priced["decisions"]["counts"]["accepted"], 1);
    assert_eq!(priced["current"]["changes"], 0);
    assert_eq!(priced["invoice_profiles"], json!(["figma"]));
    assert_eq!(priced["difference"]["next_month_cents"], 800);
    assert_eq!(
        priced,
        serde_json::to_value(
            saved
                .compare_decision_pricing(
                    day,
                    "figma",
                    &terms,
                    seatwise::apps::portfolio::PricingReview {
                        audit_json: &request.audit_json,
                        response: &response,
                        sheet_sha256: &pin,
                        hold_figma: true,
                        include_access_loss: false,
                    }
                )
                .unwrap()
        )
        .unwrap()
    );
    let combined = review(&[
        "--collect-decisions",
        "training",
        "reply.json",
        &sha256(&response),
        "--export",
        "combined.json",
    ]);
    assert!(combined.status.success(), "{}", text(&combined.stderr));
    let forecast = review(&["--decisions", "combined.json", "--preview", "--json"]);
    assert!(forecast.status.success(), "{}", text(&forecast.stderr));
    let output: Value = serde_json::from_slice(&forecast.stdout).unwrap();
    assert_eq!(output["version"], 6);
    assert_eq!(
        output["decisions"]["figma_held"],
        json!({"subscriptions":1,"proposals":native.len()})
    );
    assert_eq!(output["scenarios"]["figma"]["seat_transitions"], json!([]));
    let quantities = |tier| {
        review(&[
            "--decisions",
            "combined.json",
            "--preview",
            "--quantities",
            tier,
            "--json",
        ])
    };
    let comparison: Value = serde_json::from_slice(&quantities("training:pro").stdout).unwrap();
    assert_eq!(comparison["decisions"], output["decisions"]);
    assert_eq!(comparison["comparison"]["current_monthly_cents"], 10900);
    let refused = quantities("figma:full");
    assert!(!refused.status.success() && refused.stdout.is_empty());
    let grouped = review(&[
        "--decisions",
        "combined.json",
        "--preview",
        "--by-application",
        "--dashboard",
        "held.html",
        "--json",
    ]);
    let apps: Value = serde_json::from_slice(&grouped.stdout).unwrap();
    assert_eq!(apps["decisions"], output["decisions"]);
    assert_eq!(apps["applications"]["figma"]["changes"], 0);
    assert_eq!(apps["applications"]["custom"]["changes"], 1);
    assert_eq!(apps["currencies"], output["totals"]["currencies"]);
    assert_eq!(apps["figma_non_scim_changes"], 0);
    assert!(!text(&grouped.stdout).contains("training"));
    let page = text(&read("held.html"));
    assert!(page.contains("1 accepted, 0 declined, 1 pending"));
    assert!(page.contains("Figma held unchanged. Subscriptions: 1."));
    assert!(page.contains(&format!(
        "Proposals outside the decision sheet: {}",
        native.len()
    )));
    assert!(!page.contains("training") && !page.contains("case-2"));
    let notices = [
        "--decisions",
        "combined.json",
        "--preview",
        "--notice-within",
        "0",
        "--json",
    ];
    let outlook: Value = serde_json::from_slice(&review(&notices).stdout).unwrap();
    assert_eq!(outlook["decisions"], output["decisions"]);
    assert_eq!(
        outlook["outlook"]["undated"]["applications"],
        json!(["figma"])
    );
    let offline = saved
        .decision_forecast(day, &request.audit_json, &reply, false)
        .unwrap();
    assert_eq!(
        outlook["outlook"],
        serde_json::to_value(offline.renewal_outlook(0).unwrap()).unwrap()
    );
    assert_eq!(output["totals"]["audited"], 17);
    assert_eq!(output["totals"]["changes"], 1);
    let usd = &output["totals"]["currencies"]["USD"];
    assert_eq!(usd["current_monthly_cents"], 33500);
    assert_eq!(
        usd["renewal_split"],
        json!({"without_changes_cents":56400,"from_changes_cents":16200})
    );
    let preview = saved
        .preview_decisions(day, &request.audit_json, &reply, false)
        .unwrap();
    assert_eq!(
        serde_json::to_value(preview.totals).unwrap(),
        output["totals"]
    );
    let export = review(&["--decisions", "combined.json", "--export", "bundle.json"]);
    assert!(export.status.success(), "{}", text(&export.stderr));
    let bundle: Value = serde_json::from_slice(&read("bundle.json")).unwrap();
    assert_eq!(
        bundle["worklists"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["training"]
    );

    let mut forged: Value = serde_json::from_slice(&response).unwrap();
    forged["items"][0]["proposal"]["profile"] = json!("figma");
    fs::write(dir.0.join("forged.json"), forged.to_string()).unwrap();
    let denied = |args: &[&str]| {
        let result = review(&[args, &["--export", "refused.json"]].concat());
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(!dir.0.join("refused.json").exists());
    };
    denied(&["--decisions", "forged.json"]);
    denied(&["--decision-template", "--for-profile", "figma"]);
    denied(&["--select", "training:3"]);
    for (file, replacement) in [
        ("seatwise.toml", format!("{PREPAID}\n# edited\n")),
        (
            "people.csv",
            text(&read("people.csv")).replace("Avery Example", "Avery Sample"),
        ),
    ] {
        let original = read(file);
        fs::write(dir.0.join(file), &replacement).unwrap();
        denied(&["--decisions", "combined.json"]);
        let changed = compare(&["--hold-figma", "--export", "refused.json"]);
        assert!(!changed.status.success() && changed.stdout.is_empty());
        assert!(!dir.0.join("refused.json").exists());
        let changed = review(&[
            "--decisions",
            "combined.json",
            "--preview",
            "--by-application",
            "--dashboard",
            "drift.html",
        ]);
        assert!(!changed.status.success() && changed.stdout.is_empty());
        assert!(!dir.0.join("drift.html").exists());
        let blocked = review(&notices);
        assert!(!blocked.status.success() && blocked.stdout.is_empty());
        let drift =
            seatwise::apps::portfolio::Workspace::from_files(files.iter().map(|(name, bytes)| {
                (
                    *name,
                    if *name == file {
                        replacement.as_bytes()
                    } else {
                        bytes.as_slice()
                    },
                )
            }))
            .unwrap();
        assert!(
            drift
                .preview_decisions(day, &request.audit_json, &reply, false)
                .is_err()
        );
        fs::write(dir.0.join(file), original).unwrap();
    }
}

#[test]
fn mixed_selection_binds_figma_inputs_and_never_exports_a_partial_bundle() {
    let (dir, today) = mixed_workspace("mixed-selection");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let training = dir.0.join("seatwise.d/training.toml");
    let policy = dir.0.join("seatwise.toml");
    let people = dir.0.join("people.csv");
    let roster = fs::read_to_string(&people).unwrap();
    let selection = "training:3,figma:4,figma:6";
    let preview = |file: &str, records: &str| {
        run(&[
            "review",
            "--all",
            "--from",
            file,
            "--select",
            records,
            "--preview",
            "--json",
        ])
    };
    for level in ["records", "emails", "proposals", "follow-ups", "summary"] {
        let file = format!("{level}.json");
        let audit = run(&[
            "audit",
            "--all",
            "--export",
            &file,
            "--report-details",
            level,
        ]);
        assert!(audit.status.success(), "{}", text(&audit.stderr));
        if level == "proposals" {
            let contents = fs::read_to_string(dir.0.join(&file)).unwrap();
            let refused = run(&[
                "review",
                "--all",
                "--from",
                &file,
                "--decision-template",
                "--export",
                "decisions.json",
            ]);
            assert!(!refused.status.success() && !dir.0.join("decisions.json").exists());
            assert!(text(&refused.stderr).contains("Figma uses separate approvals"));
            for restricted in ["@", "2026-05-04", "last_premium", "last_active", "Avery"] {
                assert!(!contents.contains(restricted));
            }
            let saved: serde_json::Value = serde_json::from_str(&contents).unwrap();
            let settings = fs::read_to_string(&training).unwrap();
            let native = fs::read_to_string(dir.0.join("seatwise.d/figma.toml")).unwrap();
            let workspace = seatwise::apps::portfolio::Workspace::from_files([
                ("seatwise.d/training.toml", settings.as_bytes()),
                ("seatwise.d/figma.toml", native.as_bytes()),
                ("seatwise.toml", PREPAID.as_bytes()),
                ("people.csv", roster.as_bytes()),
                (
                    "examples/licenses.sample.csv",
                    include_bytes!("../examples/licenses.sample.csv"),
                ),
            ])
            .unwrap();
            let review = workspace.review(today.parse().unwrap()).unwrap();
            for key in ["figma", "training"] {
                let records = &saved["reports"][key]["records"];
                assert_eq!(
                    *records,
                    serde_json::to_value(&review.proposals[key]).unwrap()
                );
                assert_eq!(
                    records.as_array().unwrap().len() as u64,
                    saved["reports"][key]["summary"]["changes"]
                        .as_u64()
                        .unwrap()
                );
            }
            assert_eq!(
                saved["totals"],
                serde_json::to_value(&review.portfolio.totals).unwrap()
            );
        }
        let result = preview(&file, selection);
        if matches!(level, "follow-ups" | "summary") {
            assert!(!result.status.success() && result.stdout.is_empty());
            assert!(
                !fs::read_to_string(dir.0.join(file))
                    .unwrap()
                    .contains("review_id")
            );
            continue;
        }
        assert!(result.status.success(), "{}", text(&result.stderr));
        let output = text(&result.stdout);
        for private in [
            "@",
            "review_id",
            "\"record\"",
            "2026-05-04",
            "Avery",
            "people.csv",
        ] {
            assert!(!output.contains(private));
        }
        let result: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(result["version"], 4);
        let design = &result["scenarios"]["figma"];
        assert_eq!(
            design["seat_transitions"],
            serde_json::json!([
                {"current":"Full","target":"Dev","count":1},
                {"current":"Full","target":"View","count":1}
            ])
        );
        assert_eq!(design["non_scim_changes"], 1);
        if level == "proposals" {
            let by_app = run(&[
                "review",
                "--all",
                "--from",
                &file,
                "--select",
                selection,
                "--preview",
                "--by-application",
                "--dashboard",
                "figma-selected.html",
                "--json",
            ]);
            let apps: serde_json::Value = serde_json::from_slice(&by_app.stdout).unwrap();
            assert_eq!(apps["figma_non_scim_changes"], 1);
            assert_eq!(apps["applications"]["figma"]["changes"], 2);
            assert_eq!(apps["currencies"], result["totals"]["currencies"]);
            let page = fs::read_to_string(dir.0.join("figma-selected.html")).unwrap();
            assert!(page.contains("Figma: 1 without confirmed SCIM provisioning. Separate approval and verification required."));
            assert!(!page.contains("example.com") && !page.contains("Figma held unchanged"));
        }
        assert!(design.get("by_license").is_none());
        assert_eq!(
            result["scenarios"]["training"]["by_license"]["pro"]["assignments"],
            1
        );
        let totals = &result["totals"];
        assert_eq!(totals["audited"], 17);
        assert_eq!(totals["changes"], 3);
        let usd = &totals["currencies"]["USD"];
        assert_eq!(usd["current_monthly_cents"], 33500);
        assert_eq!(usd["next_month_savings_cents"], -1000);
        assert_eq!(
            usd["renewal_split"],
            serde_json::json!({
                "without_changes_cents":56400, "from_changes_cents":63000
            })
        );
    }
    let single = [
        "review",
        "--app",
        "figma",
        "--from",
        "records.json",
        "--record",
        "6",
    ];
    let one = run(&[single.as_slice(), &["--preview"]].concat());
    assert!(one.status.success() && text(&one.stdout).contains("Full -> View"));
    for args in [
        &[
            "review",
            "--all",
            "--from",
            "records.json",
            "--select",
            selection,
        ][..],
        &single,
    ] {
        let export = run(&[args, &["--export", "queue.json"]].concat());
        assert!(text(&export.stderr).contains("preview-only") && export.stdout.is_empty());
        assert!(!dir.0.join("queue.json").exists());
    }
    for invalid in ["figma:6,figma:6", "figma:2", "figma:0"] {
        let result = preview("records.json", invalid);
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    let mismatch = |file: &str| {
        let result = preview(file, selection);
        assert!(!result.status.success() && result.stdout.is_empty());
        assert!(text(&result.stderr).contains("Figma review mismatch"));
    };
    let mut altered: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("records.json")).unwrap()).unwrap();
    altered["reports"]["figma"]["records"][0]["decision"] = serde_json::json!("Change");
    fs::write(dir.0.join("altered.json"), altered.to_string()).unwrap();
    mismatch("altered.json");
    fs::write(&people, roster.replace("Avery Example", "Avery Sample")).unwrap();
    mismatch("records.json");
    mismatch("proposals.json");
    fs::write(people, roster).unwrap();
    fs::write(
        policy,
        format!("{PREPAID}\n[safety]\nmax_changes_per_run=10"),
    )
    .unwrap();
    mismatch("records.json");
}

#[test]
fn portfolio_preserves_native_and_mapped_math_privacy_and_currency_boundaries() {
    let dir = mapped_workspace("portfolio");
    fs::copy(SAMPLE, dir.0.join("people.csv")).unwrap();
    fs::write(dir.0.join("seatwise.toml"), PREPAID).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let add = run_in(
        &dir.0,
        &[
            "app",
            "add",
            "figma",
            "--csv",
            "people.csv",
            "--as-of",
            &today,
        ],
    );
    assert!(add.status.success(), "{}", text(&add.stderr));
    let path = dir.0.join("seatwise.d/training.toml");
    let config = fs::read_to_string(&path)
        .unwrap()
        .replace("2026-12-20", &today);
    fs::write(&path, &config).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap()
    };
    let scheduled = run(&["audit", "--all", "--scheduled", "--export", "all.json"]);
    assert_eq!(
        scheduled.status.code(),
        Some(3),
        "{}",
        text(&scheduled.stderr)
    );
    let saved = read("all.json");
    assert!(!text(&scheduled.stdout).contains('@') && !saved.to_string().contains('@'));
    assert_eq!(saved["totals"]["audited"], 17);
    assert_eq!(
        saved["totals"]["currencies"]["USD"]["current_monthly_cents"],
        33500
    );
    assert_eq!(
        saved["totals"]["currencies"]["USD"]["prepaid"]["purchased"],
        19
    );
    assert_eq!(
        saved["totals"]["currencies"]["USD"]["prepaid"]["subscriptions"],
        2
    );
    assert_eq!(
        saved["totals"]["currencies"]["USD"]["renewal_split"]["without_changes_cents"],
        56400
    );
    assert_eq!(
        saved["reports"]["training"]["summary"]["billing"]["inventory"]["basic"]["additional_needed"],
        1
    );
    assert_eq!(
        saved["reports"]["figma"]["summary"]["billing"]["inventory"]["Full"]["purchased"],
        8
    );
    assert!(run(&["app", "history", "all.json"]).status.success());
    assert!(
        !run(&["app", "history", "all.json", "all.json"])
            .status
            .success()
    );
    fs::write(&path, config.replace("USD", "CAD")).unwrap();
    let separate = run(&[
        "audit",
        "--all",
        "--export",
        "split.json",
        "--report-details",
        "records",
    ]);
    assert!(separate.status.success(), "{}", text(&separate.stderr));
    let split = read("split.json");
    assert_eq!(
        split["totals"]["currencies"]["CAD"]["prepaid"]["purchased"],
        7
    );
    assert_eq!(
        split["totals"]["currencies"]["USD"]["prepaid"]["purchased"],
        12
    );
    assert_eq!(
        split["totals"]["currencies"]["CAD"]["current_monthly_cents"],
        10900
    );
    assert_eq!(
        split["totals"]["currencies"]["USD"]["current_monthly_cents"],
        22600
    );
    assert_eq!(
        split["totals"]["currencies"]["USD"]["renewal_split"]["without_changes_cents"],
        29400
    );
    assert_eq!(
        split["totals"]["currencies"]["CAD"]["renewal_split"]["without_changes_cents"],
        27000
    );
    assert!(
        run(&["report", "--all", "--export", "split.html"])
            .status
            .success()
    );
    let page = fs::read_to_string(dir.0.join("split.html")).unwrap();
    assert!(
        page.contains("CAD 109.00")
            && page.contains("USD 226.00")
            && page.contains("Capacity / figma")
    );
    assert!(
        run(&[
            "report",
            "--all",
            "--only",
            "training",
            "--export",
            "only.html"
        ])
        .status
        .success()
    );
    let page = fs::read_to_string(dir.0.join("only.html")).unwrap();
    assert!(page.contains("CAD 109.00") && !page.contains("USD"));
    assert!(!split.to_string().contains('@') && split["reports"]["training"]["records"].is_array());
    assert!(!run(&["app", "history", "split.json"]).status.success());
    let review = run(&[
        "review",
        "--app",
        "training",
        "--from",
        "split.json",
        "--record",
        "3",
        "--export",
        "queue.json",
    ]);
    assert!(review.status.success(), "{}", text(&review.stderr));
    assert_eq!(
        read("queue.json")["selected_scenario"]["billing"]["inventory"]["basic"]["additional_needed"],
        0
    );
    assert_eq!(
        read("queue.json")["selected_scenario"]["billing"]["renewal_split"],
        serde_json::json!({
            "without_changes_cents":27000, "from_changes_cents":16200
        })
    );
    let invalid = run(&["--directory", "missing.csv", "audit", "--all"]);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    fs::write(dir.0.join("seatwise.d/figma.toml"), "invalid").unwrap();
    let selected = run(&["audit", "--all", "--only", "training", "--show", "changes"]);
    assert!(text(&selected.stdout).contains('@') && !text(&selected.stdout).contains("figma"));
    assert!(text(&selected.stderr).contains("ownership is declaration-only"));
    fs::write(dir.0.join("seatwise.d/figma.toml"), "grants = 42").unwrap();
    let selected = run(&["audit", "--all", "--only", "training"]);
    assert!(text(&selected.stderr).contains("invalid grant settings"));
    assert!(selected.stdout.is_empty());
}

#[test]
fn portfolio_fails_without_partial_output_for_duplicate_missing_or_stale_inventories() {
    let dir = mapped_workspace("portfolio-block");
    let path = dir.0.join("seatwise.d/training.toml");
    let other = dir.0.join("seatwise.d/another.toml");
    let config = fs::read_to_string(&path).unwrap();
    for bad in [
        config.clone(),
        config.replace("sample\"", "duplicate\""),
        config
            .replace("sample\"", "another\"")
            .replace("licenses.sample.csv", "missing.csv"),
    ] {
        fs::write(&other, bad).unwrap();
        let failed = run_in(
            &dir.0,
            &[
                "audit",
                "--all",
                "--show",
                "all",
                "--export",
                "partial.json",
            ],
        );
        assert!(
            !failed.status.success()
                && failed.stdout.is_empty()
                && !dir.0.join("partial.json").exists()
        );
    }
    fs::remove_file(other).unwrap();
    fs::write(path, config.replace("2026-12-20", "2001-01-01")).unwrap();
    for flags in [
        vec!["--scheduled"],
        vec!["--app", "training"],
        vec!["--only", "missing"],
        vec!["--only", "training,training"],
    ] {
        let mut args = vec!["audit", "--all", "--export", "partial.json"];
        args.extend(flags);
        assert!(!run_in(&dir.0, &args).status.success() && !dir.0.join("partial.json").exists());
    }
}

#[test]
fn pinned_collector_rejects_a_complete_legacy_replacement_in_the_inbox() {
    let dir = Workspace::new("pinned-collector");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let inbox = dir.0.join("inbox");
    fs::create_dir(&inbox).unwrap();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let path = dir.0.join("seatwise.d/workshop.toml");
    let profile = "version=1\napplication='custom'\nworkspace='workshop'\naccount='demo-team'\n\
                   inbox='inbox'\n[policy]\nlicenses.pro.inactive='unassign'\n";
    fs::write(&path, profile).unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "user_id,email,license,assigned_on,protected,account\n\
         u1,lee@example.com,pro,2020-01-01,false,demo-team\n",
    )
    .unwrap();
    let join = |format, destination: &[&str]| {
        let mut args = vec![
            "app",
            "import",
            "workshop",
            "--format",
            format,
            "--roster",
            "roster.csv",
            "--report",
            "activity.csv",
            "--period",
            "120",
            "--as-of",
            &day,
        ];
        args.extend_from_slice(destination);
        run(&args)
    };
    let activity = dir.0.join("activity.csv");
    let report = format!(
        "format,application,workspace,account,as_of,period,user_id,email,license,last_active\n\
        signals-v1,custom,workshop,demo-team,{day},120,u1,lee@example.com,pro,2021-01-01\n"
    );
    fs::write(&activity, &report).unwrap();
    assert!(
        join("signals-v1", &["--out", "legacy.csv"])
            .status
            .success()
    );
    let exported = run(&["app", "check", "workshop", "--collector-spec", "spec.json"]);
    assert!(exported.status.success());
    let pin = sha256(&fs::read(dir.0.join("spec.json")).unwrap());
    let pinned = format!("{profile}collector_spec_sha256='{pin}'\n");
    fs::write(&path, &pinned).unwrap();
    let guide = run(&["app", "check", "workshop", "--json"]);
    assert!(guide.status.success(), "{}", text(&guide.stderr));
    assert!(!text(&guide.stdout).contains(&pin));
    let data: serde_json::Value = serde_json::from_slice(&guide.stdout).unwrap();
    assert_eq!(data["sources"].as_array().unwrap().len(), 1);
    assert_eq!(data["sources"][0]["kind"], "signals-v2");
    assert_eq!(data["collector_pinned"], true);
    assert!(!join("signals-v1", &["--deliver"]).status.success());
    assert!(
        !run(&[
            "app",
            "deliver",
            "workshop",
            "--csv",
            "legacy.csv",
            "--as-of",
            &day
        ])
        .status
        .success()
    );
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    fs::write(
        &activity,
        report
            .replace("signals-v1", "signals-v2")
            .replace("license,last_active", "license,spec_sha256,last_active")
            .replace("pro,2021", &format!("pro,{pin},2021")),
    )
    .unwrap();
    let published = join("signals-v2", &["--deliver"]);
    assert!(published.status.success(), "{}", text(&published.stderr));
    let check = || run(&["app", "check", "--all", "--json"]);
    assert!(check().status.success());
    let delivered = inbox.join(format!("people-{day}.csv"));
    for replacement in [
        fs::read(dir.0.join("legacy.csv")).unwrap(),
        b"user_id,email,license,assigned_on,protected,account,last_active\n\
          u1,lee@example.com,pro,2020-01-01,false,demo-team,2021-01-01\n"
            .to_vec(),
    ] {
        fs::write(&delivered, replacement).unwrap();
        let stopped = check();
        assert_eq!(stopped.status.code(), Some(3));
        assert!(text(&stopped.stdout).contains("invalid_evidence"));
        let audit = run(&["audit", "--all", "--scheduled", "--export", "blocked.json"]);
        assert_eq!(audit.status.code(), Some(1));
        assert!(!dir.0.join("blocked.json").exists());
    }
    fs::write(&path, format!("{pinned}days=89\n")).unwrap();
    let changed = run(&["app", "check", "workshop", "--collector-spec", "wrong.json"]);
    assert_eq!(changed.status.code(), Some(1));
    assert!(!dir.0.join("wrong.json").exists());
    assert!(!text(&changed.stderr).contains(&pin));
}

#[test]
fn collector_delivery_checks_the_join_against_previously_reviewed_assignments() {
    let dir = Workspace::new("collector-population");
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = day.yesterday().unwrap();
    let day = day.to_string();
    assert!(
        run(&[
            "app",
            "add",
            "custom",
            "--account",
            "demo-team",
            "--inbox",
            "incoming"
        ])
        .status
        .success()
    );
    let original = "email,user_id,account,license,assigned_on,protected,last_active\n\
        lee@example.com,u1,demo-team,seat,2020-01-01,false,\n\
        kit@example.com,u2,demo-team,seat,2020-01-01,true,\n";
    fs::write(inbox.join(format!("people-{prior}.csv")), original).unwrap();
    assert!(
        run(&["audit", "--all", "--export", "approved.json"])
            .status
            .success()
    );
    let verified: serde_json::Value = serde_json::from_slice(
        &run(&["app", "check", "--all", "--show-mapped-pin", "--json"]).stdout,
    )
    .unwrap();
    let pin = verified["mapped_pin"].as_str().unwrap();
    let import = |extra: &[&str]| {
        let args = [
            "app",
            "import",
            "custom",
            "--format",
            "signals-v1",
            "--roster",
            "roster.csv",
            "--report",
            "report.csv",
            "--as-of",
            &day,
            "--period",
            "120",
        ];
        run(&[&args[..], extra].concat())
    };
    let input = |second: Option<&str>| {
        let mut roster = "email,user_id,account,license,assigned_on,protected\n\
            lee@example.com,u1,demo-team,seat,2020-01-01,false\n"
            .to_owned();
        let mut report = format!(
            "format,application,workspace,account,as_of,period,user_id,email,license,last_active\n\
            signals-v1,custom,custom,demo-team,{day},120,u1,lee@example.com,seat,{day}\n"
        );
        if let Some(id) = second {
            roster.push_str(&format!(
                "kit@example.com,{id},demo-team,seat,2020-01-01,true\n"
            ));
            report.push_str(&format!(
                "signals-v1,custom,custom,demo-team,{day},120,{id},kit@example.com,seat,\n"
            ));
        }
        fs::write(dir.0.join("roster.csv"), roster).unwrap();
        fs::write(dir.0.join("report.csv"), report).unwrap();
    };
    let counts = ["--expect-counts-from", "approved.json"];
    let both = [counts, ["--expect-roster-pin", pin]].concat();
    let profile = dir.0.join("seatwise.d/custom.toml");
    let original_profile = fs::read_to_string(&profile).unwrap();
    let guarded = format!("scheduled_roster_sha256='{pin}'\n{original_profile}");
    for (second, reason) in [
        (None, "inventory counts changed"),
        (Some("u3"), "roster pin mismatch"),
    ] {
        input(second);
        assert!(import(&["--check-only"]).status.success());
        for mode in ["--check-only", "--deliver"] {
            let blocked = import(&[&[mode], &both[..]].concat());
            assert_eq!(blocked.status.code(), Some(1));
            assert!(
                blocked.stdout.is_empty() && text(&blocked.stderr).contains(reason),
                "{}",
                text(&blocked.stderr)
            );
            assert!(!text(&blocked.stderr).contains(pin));
            assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
        }
        fs::write(&profile, &guarded).unwrap();
        for args in [
            &["--check-only"][..],
            &["--check-only", "--show-roster-pin"],
            &["--deliver"],
        ] {
            let blocked = import(args);
            assert_eq!(blocked.status.code(), Some(1));
            assert!(
                blocked.stdout.is_empty()
                    && text(&blocked.stderr).contains("saved roster pin mismatch")
            );
        }
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
        fs::write(&profile, &original_profile).unwrap();
    }
    input(Some("u2"));
    for args in [
        &["--verify", "saved.csv", "--expect-roster-pin", pin][..],
        &["--audit", "--expect-counts-from", "approved.json"],
        &["--out", "saved.csv", "--expect-roster-pin", pin],
        &["--deliver", "--show-roster-pin"],
    ] {
        assert_eq!(import(args).status.code(), Some(2));
    }
    let capture = import(&[counts, ["--check-only", "--show-roster-pin"]].concat());
    let screen = text(&capture.stdout);
    assert!(screen.contains(pin) && screen.contains("counts match") && !screen.contains('@'));
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    fs::write(&profile, &guarded).unwrap();
    assert!(text(&import(&["--check-only"]).stdout).contains("Reviewed roster matches"));
    let published = import(&[&["--deliver"], &both[..]].concat());
    assert!(published.status.success(), "{}", text(&published.stderr));
    assert!(!text(&published.stdout).contains(pin));
    let saved = format!("incoming/people-{day}.csv");
    assert!(import(&["--verify", &saved]).status.success());
}

#[test]
fn collector_delivery_requires_a_valid_join_and_a_dedicated_fresh_inbox() {
    let dir = Workspace::new("deliver-collector");
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&["app", "add", "custom", "--inbox", "incoming"])
            .status
            .success()
    );
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let roster =
        "email,user_id,license,assigned_on,protected\nlee@example.com,u1,seat,2020-01-01,false\n";
    let report = format!(
        "format,application,workspace,account,as_of,period,user_id,email,license,last_active\n\
         signals-v1,custom,custom,,{day},120,u1,lee@example.com,seat,2021-01-01\n"
    );
    let roster_file = dir.0.join("roster.csv");
    let report_file = dir.0.join("signals.csv");
    fs::write(&roster_file, roster).unwrap();
    fs::write(&report_file, &report).unwrap();
    let import = |date: &str, report: &str, destination: &[&str]| {
        let mut args = vec![
            "app",
            "import",
            "custom",
            "--format",
            "signals-v1",
            "--roster",
            "roster.csv",
            "--report",
            report,
            "--as-of",
            date,
            "--period",
            "120",
        ];
        args.extend_from_slice(destination);
        let result = run(&args);
        for stream in [&result.stdout, &result.stderr] {
            assert!(!text(stream).contains('@') && !text(stream).contains("incoming"));
        }
        result
    };
    for extra in [
        &["--deliver", "--check-only"][..],
        &["--deliver", "--out", "extra.csv"],
    ] {
        assert_eq!(import(&day, "signals.csv", extra).status.code(), Some(2));
    }
    assert!(!dir.0.join("extra.csv").exists());
    let deliver = || import(&day, "signals.csv", &["--deliver"]);
    for path in [
        format!("incoming/./people-{day}.csv"),
        "incoming/people-bad.csv".into(),
    ] {
        let blocked = import(&day, "signals.csv", &["--out", &path]);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(text(&blocked.stderr).contains("reserved for inbox delivery"));
        assert!(!dir.0.join(path).exists());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&inbox, dir.0.join("alias")).unwrap();
        let path = format!("alias/people-{day}.csv");
        assert_eq!(
            import(&day, "signals.csv", &["--out", &path]).status.code(),
            Some(1)
        );
        fs::remove_file(dir.0.join("alias")).unwrap();
    }
    let separate = format!("people-{day}.csv");
    assert!(
        import(&day, "signals.csv", &["--out", &separate])
            .status
            .success()
    );
    fs::remove_file(dir.0.join(separate)).unwrap();
    fs::write(&report_file, report.replace(&day, "2023-01-01")).unwrap();
    assert_eq!(
        import("2023-01-01", "signals.csv", &["--deliver"])
            .status
            .code(),
        Some(1)
    );
    fs::write(&report_file, report.replace("u1,", "wrong,")).unwrap();
    assert_eq!(deliver().status.code(), Some(1));
    fs::write(&report_file, &report).unwrap();
    fs::write(&roster_file, roster.replace("protected", "other")).unwrap();
    assert_eq!(deliver().status.code(), Some(1));
    fs::write(&roster_file, roster).unwrap();
    fs::write(inbox.join("signals.csv"), &report).unwrap();
    assert_eq!(
        import(&day, "incoming/signals.csv", &["--deliver"])
            .status
            .code(),
        Some(1)
    );
    fs::remove_file(inbox.join("signals.csv")).unwrap();
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    let result = deliver();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let saved = inbox.join(format!("people-{day}.csv"));
    let bytes = fs::read(&saved).unwrap();
    assert!(text(&bytes).contains("signals-v1,custom,custom,"));
    let verify = || import(&day, "signals.csv", &["--verify", saved.to_str().unwrap()]);
    let checked = verify();
    assert!(checked.status.success() && text(&checked.stdout).contains(&sha256(&bytes)));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
    fs::write(report_file, report.replace("2021-01-01", "2022-01-01")).unwrap();
    let drift = verify();
    assert_eq!(drift.status.code(), Some(1));
    assert!(
        drift.stdout.is_empty() && text(&drift.stderr).contains("differs from the rebuilt import")
    );
    assert_eq!(deliver().status.code(), Some(1));
    assert_eq!(fs::read(saved).unwrap(), bytes);
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    assert!(
        run(&["app", "check", "--all", "--expect-date", &day])
            .status
            .success()
    );
}

#[test]
fn grant_inbox_rolls_over_with_the_inventory_and_binds_impact_bytes() {
    use serde_json::Value;
    let dir = Workspace::new("daily-grants");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = today.yesterday().unwrap().to_string();
    let day = today.to_string();
    let root = dir.0.join("private-grants");
    let current = root.join(&day);
    let older = root.join(&prior);
    let inbox = dir.0.join("incoming");
    fs::create_dir_all(&older).unwrap();
    fs::create_dir_all(&current).unwrap();
    fs::create_dir(&inbox).unwrap();
    let add = run(&[
        "app",
        "add",
        "custom",
        "--name",
        "sketch",
        "--account",
        "team",
        "--owner",
        "direct",
        "--inbox",
        "incoming",
        "--grant-inbox",
        "private-grants",
        "--bound-grants",
        "roles.csv",
        "--access-checks",
        "impact.csv",
    ]);
    assert!(add.status.success(), "{}", text(&add.stderr));
    let check = run(&["app", "check", "sketch", "--json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&check.stdout).unwrap()["grant_inbox"],
        true
    );
    assert!(!text(&check.stdout).contains("private-grants"));
    let inventory = "account,user_id,email,license,assigned_on,protected,last_active\n\
        team,u1,kit@example.org,pro,2025-01-01,false,2025-02-02\n";
    fs::write(dir.0.join("seats.csv"), inventory).unwrap();
    let grants = |stamp: &str| {
        format!(
            "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        {stamp},custom,sketch,team,u1,kit@example.org,pro,direct,direct,vendor,private-grant\n"
        )
    };
    let impact = |stamp: &str| {
        format!(
            "{}\n{stamp},custom,sketch,team,u1,kit@example.org,pro,direct,deactivate,true,true,true,true,true,true\n",
            seatwise::apps::grants::schema::ACCESS_CHECKS
                .columns
                .join(",")
        )
    };
    fs::write(older.join("roles.csv"), grants(&prior)).unwrap();
    fs::write(older.join("impact.csv"), impact(&prior)).unwrap();
    let deliver = |stamp: &str| {
        run(&[
            "app",
            "deliver",
            "sketch",
            "--csv",
            "seats.csv",
            "--as-of",
            stamp,
        ])
    };
    let owners = || run(&["app", "ownership", "sketch", "--json"]);
    let capture = || {
        let output = run(&["app", "check", "--all", "--show-settings-pin", "--json"]);
        assert!(output.status.success(), "{}", text(&output.stdout));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["settings_pin"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = deliver(&prior);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let pin = capture();
    let original = owners();
    assert!(original.status.success() && text(&original.stdout).contains(&prior));
    fs::write(dir.0.join("impact.csv"), impact(&day)).unwrap();
    fs::write(current.join("roles.csv"), grants(&day)).unwrap();
    assert_eq!(deliver(&day).status.code(), Some(1));
    fs::write(current.join("impact.csv"), impact(&prior)).unwrap();
    assert_eq!(deliver(&day).status.code(), Some(1));
    fs::write(current.join("impact.csv"), impact(&day)).unwrap();
    fs::write(current.join("roles.csv"), grants(&prior)).unwrap();
    assert_eq!(deliver(&day).status.code(), Some(1));
    assert_eq!(owners().stdout, original.stdout);
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    fs::write(current.join("roles.csv"), grants(&day)).unwrap();
    assert_eq!(capture(), pin);
    assert!(deliver(&day).status.success());
    assert_eq!(capture(), pin);
    assert!(text(&owners().stdout).contains(&day));
    assert_eq!(
        fs::read_to_string(older.join("roles.csv")).unwrap(),
        grants(&prior)
    );
    let historical = run(&[
        "app",
        "ownership",
        "sketch",
        "--csv",
        "seats.csv",
        "--as-of",
        &prior,
        "--json",
    ]);
    assert_eq!(
        historical.stdout,
        original.stdout,
        "{}",
        text(&historical.stderr)
    );
    let review = |file: &str| {
        let result = run(&[
            "audit",
            "--app",
            "sketch",
            "--report-details",
            "records",
            "--export",
            file,
        ]);
        assert!(result.status.success(), "{}", text(&result.stderr));
        let report: Value = serde_json::from_slice(&fs::read(dir.0.join(file)).unwrap()).unwrap();
        report["review_id"].as_str().unwrap().to_owned()
    };
    let saved = review("before.json");
    fs::write(older.join("impact.csv"), "broken").unwrap();
    assert_eq!(review("historical.json"), saved);
    fs::write(current.join("impact.csv"), format!("{}\n", impact(&day))).unwrap();
    let changed = review("after.json");
    assert_ne!(changed, saved);
    fs::write(current.join("roles.csv"), format!("{}\n", grants(&day))).unwrap();
    assert_ne!(review("reformatted.json"), changed);
    #[cfg(unix)]
    for path in [
        &root,
        &current,
        &current.join("roles.csv"),
        &current.join("impact.csv"),
    ] {
        let saved = dir.0.join("retained");
        fs::rename(path, &saved).unwrap();
        std::os::unix::fs::symlink(&saved, path).unwrap();
        assert!(!run(&["audit", "--app", "sketch"]).status.success());
        fs::remove_file(path).unwrap();
        fs::rename(&saved, path).unwrap();
    }
    fs::remove_file(current.join("impact.csv")).unwrap();
    let blocked = run(&["app", "check", "--all", "--show-settings-pin", "--json"]);
    assert_eq!(blocked.status.code(), Some(3));
    assert!(text(&blocked.stdout).contains("invalid_evidence"));
    assert!(!text(&blocked.stdout).contains("private-grant"));
    assert!(
        !run(&["audit", "--all", "--scheduled", "--export", "blocked.json"])
            .status
            .success()
    );
    assert!(!dir.0.join("blocked.json").exists());
}

#[test]
fn grant_inbox_distinguishes_sources_and_blocks_split_authority_days() {
    let dir = Workspace::new("grant-inbox-shared");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = today.yesterday().unwrap().to_string();
    let day = today.to_string();
    let header = "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n";
    let row = |date: &str, key: &str, authority: &str| {
        format!("{date},custom,{key},{key}@example.org,pro,okta,group,{authority},{key}-group\n")
    };
    let deliver = |key: &str, date: &str| {
        run(&[
            "app",
            "deliver",
            key,
            "--csv",
            &format!("{key}.csv"),
            "--as-of",
            date,
        ])
    };
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let profile = |key: &str, root: &str| {
        format!(
            "version=1\napplication='custom'\nworkspace='{key}'\ninbox='{key}'\n\
         grant_inbox='{root}'\ngrants='roles.csv'\n[policy]\nowner='okta'\nlicenses.pro.inactive='keep'"
        )
    };
    for key in ["east", "west"] {
        fs::create_dir(dir.0.join(key)).unwrap();
        fs::write(
            dir.0.join(format!("seatwise.d/{key}.toml")),
            profile(key, "shared"),
        )
        .unwrap();
        fs::write(
            dir.0.join(format!("{key}.csv")),
            format!(
                "email,user_id,license,assigned_on,protected,last_active\n\
            {key}@example.org,{key}-id,pro,2025-01-01,false,2025-03-01\n"
            ),
        )
        .unwrap();
    }
    for date in [&prior, &day] {
        let folder = dir.0.join("shared").join(date);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("roles.csv"),
            format!(
                "{header}{}{}",
                row(date, "east", "org"),
                row(date, "west", "org")
            ),
        )
        .unwrap();
    }
    for key in ["east", "west"] {
        let result = deliver(key, &prior);
        assert!(result.status.success(), "{}", text(&result.stderr));
    }
    let all = || run(&["app", "ownership", "--all", "--json"]);
    let scoped = || run(&["audit", "--all", "--only", "east"]);
    assert!(all().status.success());
    assert!(deliver("east", &day).status.success());
    assert!(!all().status.success());
    assert!(text(&scoped().stderr).contains("inconsistent grant snapshots"));
    assert!(deliver("west", &day).status.success());
    assert!(all().status.success() && scoped().status.success());
    let west = dir.0.join("seatwise.d/west.toml");
    fs::write(&west, profile("west", "separate")).unwrap();
    fs::remove_file(dir.0.join(format!("west/people-{day}.csv"))).unwrap();
    assert!(!scoped().status.success());
    let other = dir.0.join("separate").join(&prior);
    fs::create_dir_all(&other).unwrap();
    fs::remove_file(dir.0.join(format!("east/people-{day}.csv"))).unwrap();
    fs::copy(
        dir.0.join(format!("shared/{prior}/roles.csv")),
        other.join("roles.csv"),
    )
    .unwrap();
    assert!(all().status.success());
    assert!(!deliver("east", &day).status.success());
    let staged = dir.0.join("separate").join(&day);
    fs::create_dir(&staged).unwrap();
    for authority in ["other", "org"] {
        fs::write(
            staged.join("roles.csv"),
            format!("{header}{}", row(&day, "west", authority)),
        )
        .unwrap();
        assert!(!deliver("east", &day).status.success());
        assert!(all().status.success());
    }
    fs::copy(
        dir.0.join(format!("shared/{day}/roles.csv")),
        staged.join("roles.csv"),
    )
    .unwrap();
    assert!(deliver("east", &day).status.success());
    assert_eq!(
        run(&["app", "check", "--all", "--json"]).status.code(),
        Some(3)
    );
    assert!(deliver("west", &day).status.success());
    assert!(all().status.success());
    fs::remove_file(dir.0.join(format!("west/people-{day}.csv"))).unwrap();
    fs::write(
        other.join("roles.csv"),
        format!("{header}{}", row(&prior, "east", "second")),
    )
    .unwrap();
    assert!(text(&scoped().stderr).contains("incomplete grant coverage"));
    fs::write(
        other.join("roles.csv"),
        format!("{header}{}", row(&prior, "west", "second")),
    )
    .unwrap();
    fs::write(
        dir.0.join(format!("shared/{day}/roles.csv")),
        format!("{header}{}", row(&day, "east", "org")),
    )
    .unwrap();
    assert!(all().status.success() && scoped().status.success());
    assert!(run(&["audit", "--all"]).status.success());
}

#[test]
fn oversized_evidence_never_reserves_an_inbox_or_creates_an_unverifiable_export() {
    let dir = Workspace::new("evidence-limit");
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    assert!(
        run(&["app", "add", "custom", "--inbox", "incoming"])
            .status
            .success()
    );
    let large = |path| {
        fs::File::create(path)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap()
    };
    let oversized = |args: &[&str]| {
        let result = run(args);
        assert_eq!(result.status.code(), Some(1));
        let message = text(&result.stderr);
        assert!(
            message.contains("64 MiB") && !message.contains('@'),
            "{message}"
        );
        assert!(!dir.0.join("saved.csv").exists());
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    };
    large(dir.0.join("roster.csv"));
    fs::write(dir.0.join("report.csv"), "").unwrap();
    let import = [
        "app",
        "import",
        "custom",
        "--format",
        "signals-v1",
        "--roster",
        "roster.csv",
        "--report",
        "report.csv",
        "--as-of",
        &day,
        "--period",
        "120",
    ];
    for mode in [
        &["--check-only"][..],
        &["--deliver"],
        &["--audit"],
        &["--out", "saved.csv"],
    ] {
        oversized(&[&import[..], mode].concat());
    }
    let deliver = [
        "app",
        "deliver",
        "custom",
        "--csv",
        "roster.csv",
        "--as-of",
        &day,
    ];
    oversized(&deliver);
    oversized(&["audit", "--app", "custom", "roster.csv", "--as-of", &day]);
    let csv =
        "email,user_id,license,assigned_on,protected\nlee@example.com,u1,seat,2020-01-01,false\n";
    fs::write(dir.0.join("roster.csv"), csv).unwrap();
    large(dir.0.join("report.csv"));
    oversized(&[&import[..], &["--out", "saved.csv"]].concat());
    fs::write(
        dir.0.join("report.csv"),
        format!(
            "format,application,workspace,account,as_of,period,user_id,email,license,last_active\n\
         signals-v1,custom,custom,,{day},120,u1,lee@example.com,seat,{day}\n"
        ),
    )
    .unwrap();
    let delivered = run(&[&import[..], &["--deliver"]].concat());
    assert!(delivered.status.success(), "{}", text(&delivered.stderr));
    let path = format!("incoming/people-{day}.csv");
    assert!(
        run(&[&import[..], &["--verify", &path]].concat())
            .status
            .success()
    );
}

#[test]
fn inbox_delivery_checks_complete_mapped_inputs_and_never_replaces_an_export() {
    let dir = Workspace::new("deliver");
    let inbox = dir.0.join("private-folder");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let yesterday = today.yesterday().unwrap();
    let day = today.to_string();
    let previous = yesterday.to_string();
    let deliver = |file: &str, date: &str| {
        let result = run(&["app", "deliver", "custom", "--csv", file, "--as-of", date]);
        for stream in [&result.stdout, &result.stderr] {
            let message = text(stream);
            assert!(
                !message.contains("private-folder") && !message.contains('@'),
                "{message}"
            );
        }
        result
    };
    assert!(
        run(&[
            "app",
            "add",
            "custom",
            "--account",
            "sample",
            "--inbox",
            "private-folder"
        ])
        .status
        .success()
    );
    let check = run(&["app", "check", "custom", "--json"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&check.stdout).unwrap()["inventory"],
        "inbox"
    );
    assert!(!text(&check.stdout).contains("private-folder"));
    let input = dir.0.join("input.csv");
    fs::write(
        &input,
        "email,license,account\nlee@example.com,pro,sample\n",
    )
    .unwrap();
    assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
    let data = "email,license,account,assigned_on,protected,last_active\nlee@example.com,pro,sample,2020-01-01,false,\n";
    fs::write(&input, data.replace("sample", "other")).unwrap();
    assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
    fs::write(&input, data).unwrap();
    for date in ["2000-01-01", "9999-01-01"] {
        assert_eq!(deliver("input.csv", date).status.code(), Some(1));
    }
    let misdated = format!("people-{previous}.csv");
    fs::write(dir.0.join(&misdated), data).unwrap();
    assert_eq!(deliver(&misdated, &day).status.code(), Some(1));
    let second = dir.0.join("seatwise.d/second.toml");
    fs::write(
        &second,
        "version=1\napplication='custom'\nworkspace='second'\ninbox='./private-folder'\n[policy]",
    )
    .unwrap();
    assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
    fs::write(
        &second,
        format!("version=1\napplication='custom'\nworkspace='second'\ncsv='private-folder/people-{day}.csv'\nas_of='{day}'\n[policy]"),
    )
    .unwrap();
    assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
    fs::remove_file(second).unwrap();
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    for name in ["people-bad.csv", "people-9999-01-01.csv"] {
        let invalid = inbox.join(name);
        fs::write(&invalid, "not a valid export").unwrap();
        assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
        fs::remove_file(invalid).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&input, dir.0.join("link.csv")).unwrap();
        assert_eq!(deliver("link.csv", &day).status.code(), Some(1));
        let profile = dir.0.join("seatwise.d/custom.toml");
        let settings = fs::read_to_string(&profile).unwrap();
        symlink(&inbox, dir.0.join("alias")).unwrap();
        fs::write(&profile, settings.replace("private-folder", "alias/.")).unwrap();
        assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
        fs::write(profile, settings).unwrap();
    }
    let stage = inbox.join(".seatwise-delivery.tmp");
    fs::write(&stage, b"another writer").unwrap();
    assert_eq!(deliver("input.csv", &day).status.code(), Some(1));
    assert_eq!(fs::read(&stage).unwrap(), b"another writer");
    fs::remove_file(&stage).unwrap();
    let result = deliver("input.csv", &day);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let delivered = inbox.join(format!("people-{day}.csv"));
    fs::write(&input, data.replace("lee@", "different@")).unwrap();
    for date in [&day, &previous] {
        assert_eq!(deliver("input.csv", date).status.code(), Some(1));
    }
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(&delivered).unwrap(), data);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            delivered.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let scheduled = run(&[
        "audit",
        "--all",
        "--scheduled",
        "--export",
        "scheduled.json",
    ]);
    assert_eq!(
        scheduled.status.code(),
        Some(3),
        "{}",
        text(&scheduled.stderr)
    );
    assert!(text(&scheduled.stdout).contains("1 audited"));
    assert!(!text(&scheduled.stdout).contains('@'));
}

#[test]
fn inbox_delivery_preview_pins_the_checked_csv_policy_date_and_local_inbox() {
    use serde_json::{Value, json};

    let dir = Workspace::new("delivery-preview");
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let today = day.to_string();
    let yesterday = day.yesterday().unwrap().to_string();
    let incoming = dir.0.join("private-inbox");
    let other = dir.0.join("alternate");
    fs::create_dir(&incoming).unwrap();
    fs::create_dir(&other).unwrap();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let profile = dir.0.join("seatwise.d/team.toml");
    let settings = "version=1\napplication='custom'\nworkspace='team'\n\
        inbox='private-inbox'\n[policy]\ndays=90\ncoverage_days=120\nlicenses.pro.inactive='review'";
    fs::write(&profile, settings).unwrap();
    let file = dir.0.join("roster.csv");
    let csv = "email,license,assigned_on,protected,last_active\n\
        lee@example.com,pro,2020-01-01,false,2021-01-01\n";
    fs::write(&file, csv).unwrap();
    let deliver = |date: &str, extra: &[&str]| {
        let mut args = vec![
            "app",
            "deliver",
            "team",
            "--csv",
            "roster.csv",
            "--as-of",
            date,
        ];
        args.extend_from_slice(extra);
        let result = run_in(&dir.0, &args);
        for stream in [&result.stdout, &result.stderr] {
            let message = text(stream);
            assert!(
                !message.contains('@')
                    && !message.contains("private-inbox")
                    && !message.contains("2021-01-01")
            );
        }
        result
    };
    assert_eq!(deliver(&today, &["--json"]).status.code(), Some(2));
    let unidentified = deliver(&today, &["--check-only", "--show-roster-pin", "--json"]);
    assert_eq!(unidentified.status.code(), Some(1));
    assert!(
        unidentified.stdout.is_empty() && text(&unidentified.stderr).contains("stable user_id")
    );
    let preview = || deliver(&today, &["--check-only", "--json"]);
    let result = preview();
    assert!(result.status.success(), "{}", text(&result.stderr));
    let parsed: Value = serde_json::from_slice(&result.stdout).unwrap();
    let pin = parsed["delivery_pin"].as_str().unwrap();
    assert_eq!(pin.len(), 64);
    assert_eq!(
        parsed,
        json!({
            "kind": "inventory_delivery_check", "version": 1, "profile": "team",
            "as_of": today, "audited": 1, "excluded": 0, "changes": 0,
            "reviews": 1, "keeps": 0, "activity_gaps": false, "delivery_pin": pin,
        })
    );
    let publish = |stamp: &str| deliver(stamp, &["--expect-delivery-pin", pin]);
    let reject = |stamp: &str| {
        let blocked = publish(stamp);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(
            blocked.stdout.is_empty() && text(&blocked.stderr).contains("delivery pin mismatch")
        );
    };
    reject(&yesterday);
    fs::write(&file, csv.replace("lee@", "another@")).unwrap();
    reject(&today);
    let stale = deliver(
        &today,
        &["--check-only", "--json", "--expect-delivery-pin", pin],
    );
    assert!(!stale.status.success() && stale.stdout.is_empty());
    fs::write(&file, csv.replace('\n', "\r\n")).unwrap();
    reject(&today);
    fs::write(&file, csv).unwrap();
    for changed in [
        settings.replace("90", "91"),
        settings.replace("private-inbox", "alternate"),
    ] {
        fs::write(&profile, changed).unwrap();
        reject(&today);
    }
    fs::write(&profile, settings).unwrap();
    let verified = deliver(
        &today,
        &["--check-only", "--json", "--expect-delivery-pin", pin],
    );
    assert!(verified.status.success());
    assert_eq!(result.stdout, verified.stdout);
    assert!(
        !deliver(&today, &["--expect-delivery-pin", ""])
            .status
            .success()
    );
    for inbox in [&incoming, &other] {
        assert_eq!(fs::read_dir(inbox).unwrap().count(), 0);
    }
    assert!(publish(&today).status.success());
    assert_eq!(
        fs::read_to_string(incoming.join(format!("people-{today}.csv"))).unwrap(),
        csv
    );
    let duplicate = preview();
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(duplicate.stdout.is_empty() && text(&duplicate.stderr).contains("same day"));
}

#[test]
fn inbox_delivery_checks_one_roster_and_full_scope_before_reserving_a_day() {
    use serde_json::Value;

    let (dir, day) = mixed_workspace("delivery-population");
    let prior = day
        .parse::<jiff::civil::Date>()
        .unwrap()
        .yesterday()
        .unwrap();
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let settings = "version=1\napplication='custom'\nworkspace='west'\naccount='private-org'\n\
        inbox='incoming'\n[policy]\ncoverage_days=120\nlicenses.pro.inactive='review'";
    let profile = dir.0.join("seatwise.d/training.toml");
    fs::write(&profile, settings).unwrap();
    let headers = "account,user_id,email,license,protected,assigned_on,last_active\n";
    let first = "private-org,u1,lee@example.com,pro,false,2020-01-01,2021-01-01\n";
    let second = "private-org,u2,kim@example.com,pro,true,2020-01-01,\n";
    let original = format!("{headers}{first}{second}");
    let previous = inbox.join(format!("people-{prior}.csv"));
    fs::write(&previous, &original).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&["audit", "--all", "--export", "trusted.json"])
            .status
            .success()
    );
    let reference = dir.0.join("trusted.json");
    let saved = fs::read(&reference).unwrap();
    let baseline: Value = serde_json::from_slice(
        &run(&["app", "check", "--all", "--show-mapped-pin", "--json"]).stdout,
    )
    .unwrap();
    let pin = baseline["mapped_pin"].as_str().unwrap();
    // The local key can change, and other subscriptions need not have rolled over yet.
    let renamed = dir.0.join("seatwise.d/desk.toml");
    fs::rename(&profile, &renamed).unwrap();
    fs::remove_file(dir.0.join("people.csv")).unwrap();
    let file = dir.0.join("candidate.csv");
    let deliver = |extra: &[&str]| {
        let args = [
            "app",
            "deliver",
            "desk",
            "--csv",
            "candidate.csv",
            "--as-of",
            &day,
        ];
        let result = run(&[&args[..], extra].concat());
        for bytes in [&result.stdout, &result.stderr] {
            let output = text(bytes);
            assert!(
                !output.contains('@')
                    && !output.contains("private-org")
                    && !output.contains("trusted.json")
                    && !output.contains("2021-01-01"),
                "{output}"
            );
        }
        result
    };
    let counts = ["--expect-counts-from", "trusted.json"];
    let roster = ["--expect-roster-pin", pin];
    let both = [counts, roster].concat();
    let check = ["--check-only", "--json"];
    let blocked = |extra: &[&str], reason: &str| {
        let result = deliver(extra);
        assert_eq!(
            result.status.code(),
            Some(1),
            "{extra:?}: {}",
            text(&result.stderr)
        );
        assert!(
            result.stdout.is_empty() && text(&result.stderr).contains(reason),
            "{}",
            text(&result.stderr)
        );
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    };
    fs::write(&file, format!("{headers}{first}")).unwrap();
    blocked(&counts, "inventory counts changed");
    blocked(&[counts, check].concat(), "inventory counts changed");
    fs::write(
        &file,
        format!(
            "{original}{}",
            second.replace("u2", "u3").replace("kim@", "third@")
        ),
    )
    .unwrap();
    blocked(&counts, "inventory counts changed");
    fs::write(&file, original.replace(",u2,", ",u3,")).unwrap();
    assert!(deliver(&[counts, check].concat()).status.success());
    blocked(&both, "roster pin mismatch");
    blocked(&[&both[..], &check].concat(), "roster pin mismatch");
    blocked(&["--expect-roster-pin", "bad"], "lowercase hexadecimal");
    assert_eq!(deliver(&["--show-roster-pin"]).status.code(), Some(2));
    assert_eq!(
        deliver(&[
            "--check-only",
            "--show-roster-pin",
            "--expect-roster-pin",
            pin
        ])
        .status
        .code(),
        Some(2)
    );

    let current = format!("{headers}{second}{first}").replace("2021-01-01", &day);
    fs::write(&file, &current).unwrap();
    fs::write(&renamed, settings.replace("'west'", "'east'")).unwrap();
    blocked(&counts, "portfolio scope changed");
    fs::write(&renamed, settings).unwrap();
    let preview = |extra: &[&str]| -> Value {
        let result = deliver(&[extra, &check].concat());
        assert!(result.status.success(), "{}", text(&result.stderr));
        serde_json::from_slice(&result.stdout).unwrap()
    };
    let shown = preview(&["--expect-counts-from", "trusted.json", "--show-roster-pin"]);
    assert_eq!(shown["roster_pin"], pin);
    assert_eq!(shown["roster_checked"], false);
    let checked = preview(&both);
    assert_eq!(checked["version"], 2);
    assert_eq!(checked["audited"], 2);
    assert_eq!(checked["counts_checked"], true);
    assert_eq!(checked["roster_checked"], true);
    assert!(checked["roster_pin"].is_null());
    assert_eq!(shown["delivery_pin"], checked["delivery_pin"]);
    let publish = [
        "--expect-delivery-pin",
        checked["delivery_pin"].as_str().unwrap(),
    ];
    blocked(&[counts, publish].concat(), "delivery pin mismatch");
    blocked(&[roster, publish].concat(), "delivery pin mismatch");
    let guarded = [counts, roster, publish].concat();
    fs::write(&reference, [&saved[..], b"\n"].concat()).unwrap();
    blocked(&guarded, "delivery pin mismatch");
    fs::write(&reference, b"{}").unwrap();
    blocked(&guarded, "portfolio");
    let mut future: Value = serde_json::from_slice(&saved).unwrap();
    future["run_date"] = prior
        .checked_add(jiff::Span::new().days(2))
        .unwrap()
        .to_string()
        .into();
    fs::write(&reference, serde_json::to_vec(&future).unwrap()).unwrap();
    blocked(&guarded, "portfolio");
    fs::remove_file(&reference).unwrap();
    blocked(&guarded, "cannot inspect delivery input");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&file, &reference).unwrap();
        blocked(&guarded, "not links");
        fs::remove_file(&reference).unwrap();
    }
    fs::write(&reference, saved).unwrap();
    assert!(deliver(&guarded).status.success());
    assert_eq!(
        fs::read_to_string(inbox.join(format!("people-{day}.csv"))).unwrap(),
        current
    );
    assert_eq!(fs::read_to_string(previous).unwrap(), original);
}

#[test]
fn inbox_delivery_checks_excluded_guests_and_verified_figma_assignments() {
    use serde_json::Value;

    let dir = report_workspace("delivery-guests");
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = day.yesterday().unwrap();
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    assert!(
        run(&["app", "add", "figma", "--inbox", "incoming"])
            .status
            .success()
    );
    let policy = format!("{PREPAID}\n[policies]\nguest_handling='exclude'\n");
    fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
    let file = dir.0.join("people.csv");
    let people = fs::read_to_string(&file).unwrap();
    fs::write(inbox.join(format!("people-{prior}.csv")), &people).unwrap();
    assert!(
        run(&["audit", "--all", "--export", "approved.json"])
            .status
            .success()
    );
    let stamp = day.to_string();
    let deliver = |extra: &[&str]| {
        let base = [
            "app",
            "deliver",
            "figma",
            "--as-of",
            &stamp,
            "--csv",
            "people.csv",
            "--expect-counts-from",
            "approved.json",
        ];
        run(&[&base[..], extra].concat())
    };
    fs::write(
        &file,
        people
            .lines()
            .filter(|line| !line.contains(",guest,"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    assert!(text(&deliver(&[]).stderr).contains("inventory counts changed"));
    fs::write(&file, &people).unwrap();
    let capture = ["--show-roster-pin", "--check-only", "--json"];
    let incomplete = deliver(&capture);
    assert!(
        incomplete.stdout.is_empty() && text(&incomplete.stderr).contains("verified directory")
    );
    let settings = dir.0.join("seatwise.d/figma.toml");
    let original = fs::read_to_string(&settings).unwrap();
    fs::write(
        &settings,
        format!("{original}\naccount='123'\nfigma_directory='directory.csv'\n"),
    )
    .unwrap();
    let mut directory = "as_of,email,figma_user_id,email_verified,department,groups\n".to_owned();
    for (i, row) in people.lines().skip(1).enumerate() {
        let email = row.split(',').nth(1).unwrap();
        directory.push_str(&format!("{day},{email},{},true,Design,-\n", i + 40));
    }
    let path = dir.0.join("directory.csv");
    fs::write(&path, &directory).unwrap();
    let result = deliver(&capture);
    assert!(result.status.success(), "{}", text(&result.stderr));
    let reviewed: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(reviewed["excluded"], 1);
    let guard = [
        "--expect-roster-pin",
        reviewed["roster_pin"].as_str().unwrap(),
    ];
    fs::write(
        &path,
        directory.replace("harper@example.net,47,", "harper@example.net,947,"),
    )
    .unwrap();
    let blocked = deliver(&guard);
    assert!(blocked.stdout.is_empty() && text(&blocked.stderr).contains("roster pin mismatch"));
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    let pin = guard[1];
    let bound = fs::read_to_string(&settings).unwrap();
    fs::write(
        &settings,
        format!("scheduled_roster_sha256='{pin}'\n{bound}"),
    )
    .unwrap();
    assert!(text(&deliver(&[]).stderr).contains("saved roster pin mismatch"));
    assert!(deliver(&capture).stdout.is_empty());
    fs::write(&path, &directory).unwrap();
    assert!(deliver(&[]).status.success());
    let scheduled: Value = serde_json::from_slice(
        &run(&[
            "app",
            "check",
            "--all",
            "--show-figma-pin",
            "--show-roster-pin",
            "figma",
            "--json",
        ])
        .stdout,
    )
    .unwrap();
    assert_eq!(scheduled["figma_pin"], reviewed["roster_pin"]);
    assert_eq!(scheduled["roster_pin"], reviewed["roster_pin"]);
    fs::write(
        &path,
        directory.replace("harper@example.net,47,", "harper@example.net,947,"),
    )
    .unwrap();
    let result = run(&[
        "app",
        "check",
        "--all",
        "--show-figma-pin",
        "--show-settings-pin",
        "--json",
    ]);
    assert_eq!(result.status.code(), Some(3));
    let check: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(check["profiles"]["figma"], "roster_mismatch");
    assert_eq!(check["blocked_at"], "figma_continuity");
    assert!(check["figma_pin"].is_null() && check["settings_pin"].is_null());
    for scope in [&["--all"][..], &["--app", "figma"]] {
        let job = run(&[
            &["audit"],
            scope,
            &["--scheduled", "--export", "blocked.json"],
        ]
        .concat());
        assert_eq!(job.status.code(), Some(1));
        assert!(job.stdout.is_empty() && text(&job.stderr).contains("saved roster pin mismatch"));
        assert!(!dir.0.join("blocked.json").exists());
    }
    assert!(run(&["audit", "--app", "figma"]).status.success());
}

#[test]
fn saved_roster_blocks_substitution_at_delivery_and_again_at_scheduled_pickup() {
    use serde_json::Value;

    let dir = Workspace::new("saved-roster");
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    fs::create_dir(dir.0.join("seatwise.d")).unwrap();
    let day = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let path = dir.0.join("seatwise.d/west.toml");
    let settings = "version=1\napplication='custom'\nworkspace='west'\naccount='test'\ninbox='incoming'\npolicy.licenses.pro.inactive='review'\n";
    fs::write(&path, settings).unwrap();
    let csv = dir.0.join("candidate.csv");
    let header = "account,user_id,email,license,protected,assigned_on,last_active\n";
    let first = "test,u1,lee@example.com,pro,false,2020-01-01,2023-01-01\n";
    let second = "test,u2,kit@example.com,pro,true,2020-01-01,\n";
    let original = format!("{header}{first}{second}");
    let changed = original.replace(",u2,", ",u3,");
    let deliver = |extra: &[&str]| {
        run(&[
            &[
                "app",
                "deliver",
                "west",
                "--csv",
                "candidate.csv",
                "--as-of",
                &day,
            ][..],
            extra,
        ]
        .concat())
    };
    let preview = ["--check-only", "--json"];
    let capture = |rows: &str| {
        fs::write(&csv, rows).unwrap();
        let out = deliver(&["--check-only", "--show-roster-pin", "--json"]);
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        result["roster_pin"].as_str().unwrap().to_owned()
    };
    let pin = capture(&original);
    let replacement = capture(&changed);
    let saved = format!("scheduled_roster_sha256='{pin}'\n{settings}");
    let inspect = ["app", "check", "west", "--json"];
    for invalid in [
        saved.replace(&pin, &"A".repeat(64)),
        saved.replace(&pin, "bad"),
        saved.replace("account='test'\n", ""),
    ] {
        fs::write(&path, invalid).unwrap();
        assert_eq!(run(&inspect).status.code(), Some(1));
    }
    fs::write(&path, &saved).unwrap();
    let profile = run(&inspect);
    let info: Value = serde_json::from_slice(&profile.stdout).unwrap();
    assert_eq!(info["scheduled_roster_pinned"], true);
    assert!(!text(&profile.stdout).contains(&pin));
    for args in [
        &[][..],
        &preview,
        &["--check-only", "--show-roster-pin"],
        &["--expect-roster-pin", &replacement],
    ] {
        let blocked = deliver(args);
        assert_eq!(blocked.status.code(), Some(1));
        assert!(
            blocked.stdout.is_empty()
                && text(&blocked.stderr).contains("saved roster pin mismatch")
        );
    }
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    fs::write(
        &csv,
        format!("{header}{second}{first}").replace("2023-01-01", &day),
    )
    .unwrap();
    let result = deliver(&preview);
    let checked: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(checked["roster_checked"], true);
    assert!(checked["roster_pin"].is_null() && !text(&result.stdout).contains(&pin));
    assert_eq!(
        deliver(&["--expect-roster-pin", &replacement])
            .status
            .code(),
        Some(1)
    );
    let accept = [
        "--expect-delivery-pin",
        checked["delivery_pin"].as_str().unwrap(),
    ];
    fs::write(&path, settings).unwrap();
    assert_eq!(deliver(&accept).status.code(), Some(1));
    fs::write(&path, &saved).unwrap();
    assert!(deliver(&accept).status.success());
    let job = ["--scheduled", "--export", "blocked.json"];
    let single = ["audit", "--app", "west"];
    let override_csv = [&single[..], &["candidate.csv", "--as-of", &day]].concat();
    fs::write(&csv, &changed).unwrap();
    assert!(run(&["app", "check", "--all"]).status.success());
    assert_eq!(
        run(&[&override_csv[..], &job].concat()).status.code(),
        Some(1)
    );
    assert!(!dir.0.join("blocked.json").exists());

    let delivered = inbox.join(format!("people-{day}.csv"));
    fs::write(&delivered, &changed).unwrap();
    let status = run(&[
        "app",
        "check",
        "--all",
        "--show-roster-pin",
        "west",
        "--show-mapped-pin",
        "--show-settings-pin",
        "--json",
    ]);
    assert_eq!(status.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(report["version"], 9);
    assert_eq!(report["roster_profile"], "west");
    assert_eq!(report.get("roster_pin"), Some(&Value::Null));
    assert_eq!(report["blocked_at"], "assignments");
    assert_eq!(report["profiles"]["west"], "roster_mismatch");
    assert!(report["settings_pin"].is_null() && report["mapped_pin"].is_null());
    for private in [&pin[..], &replacement, "@", "incoming", "2020-01-01"] {
        assert!(!text(&status.stdout).contains(private));
    }
    for scope in [
        &single[..],
        &["audit", "--all"],
        &["audit", "--all", "--only", "west"],
    ] {
        let blocked = run(&[scope, &job].concat());
        assert_eq!(blocked.status.code(), Some(1));
        assert!(
            blocked.stdout.is_empty()
                && text(&blocked.stderr).contains("saved roster pin mismatch")
        );
        assert!(!dir.0.join("blocked.json").exists());
        assert!(run(scope).status.success());
    }
    fs::write(
        &delivered,
        original
            .replace("user_id,", "")
            .replace("u1,", "")
            .replace("u2,", ""),
    )
    .unwrap();
    let missing = run(&["app", "check", "--all", "--json"]);
    assert_eq!(missing.status.code(), Some(3));
    assert!(text(&missing.stdout).contains("unidentified_assignments"));
}

#[test]
fn capture_one_saved_roster_requires_a_ready_portfolio_but_not_ids_on_other_profiles() {
    use serde_json::Value;
    let (dir, day) = mixed_workspace("first-roster-pin");
    save_bound_assignment(&dir, &day, "art");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = ["app", "check", "--all", "--json"];
    let capture = |key: &str| run(&[&check[..], &["--show-roster-pin", key]].concat());
    let baseline: Value =
        serde_json::from_slice(&run(&[&check[..], &["--show-mapped-pin"]].concat()).stdout)
            .unwrap();
    assert_eq!(baseline["version"], 5);
    assert!(baseline.get("roster_pin").is_none());
    let pin = baseline["mapped_pin"].as_str().unwrap();
    assert_eq!(capture("missing").status.code(), Some(1));
    assert_eq!(
        run(&["app", "check", "training", "--show-roster-pin", "training"])
            .status
            .code(),
        Some(2)
    );
    let roster = dir.0.join("seatwise.d/other.toml");
    fs::write(&roster, format!("version=1\napplication='custom'\nworkspace='other'\nas_of='{day}'\ncsv='second.csv'\n[policy]\nowner='manual'")).unwrap();
    let blocked = capture("training");
    assert_eq!(blocked.status.code(), Some(3));
    assert!(!text(&blocked.stdout).contains(pin));
    fs::write(
        dir.0.join("second.csv"),
        "email,license,assigned_on,protected,last_active\nkit@example.com,pro,2020-01-01,true,\n",
    )
    .unwrap();
    let result = capture("training");
    assert!(result.status.success(), "{}", text(&result.stdout));
    let captured: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(captured["version"], 9);
    assert_eq!(captured["roster_pin"], pin);
    assert_eq!(captured["roster_profile"], "training");
    assert!(!text(&result.stdout).contains('@'));
    assert!(captured.get("mapped_pin").is_none());
    let unbound = capture("other");
    assert_eq!(unbound.status.code(), Some(3));
    assert!(text(&unbound.stdout).contains("unidentified_assignments"));
    assert!(!text(&unbound.stdout).contains(pin));
}

#[test]
fn inbox_delivery_preserves_the_previous_figma_inventory_on_a_rejected_refresh() {
    let dir = report_workspace("deliver-figma");
    let inbox = dir.0.join("incoming");
    fs::create_dir(&inbox).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = today.yesterday().unwrap();
    let deliver = |date: jiff::civil::Date| {
        run_in(
            &dir.0,
            &[
                "app",
                "deliver",
                "figma",
                "--csv",
                "people.csv",
                "--as-of",
                &date.to_string(),
            ],
        )
    };
    assert!(
        run_in(&dir.0, &["app", "add", "figma", "--inbox", "incoming"])
            .status
            .success()
    );
    assert!(deliver(prior).status.success());
    let check = || {
        run_in(
            &dir.0,
            &[
                "app",
                "deliver",
                "figma",
                "--csv",
                "people.csv",
                "--as-of",
                &today.to_string(),
                "--check-only",
                "--json",
            ],
        )
    };
    let preview = check();
    assert!(preview.status.success() && !text(&preview.stdout).contains('@'));
    let json: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let pin = json["delivery_pin"].as_str().unwrap();
    let config = dir.0.join("seatwise.toml");
    fs::write(&config, format!("{PREPAID}\n# changed\n")).unwrap();
    let changed = run_in(
        &dir.0,
        &[
            "app",
            "deliver",
            "figma",
            "--csv",
            "people.csv",
            "--as-of",
            &today.to_string(),
            "--expect-delivery-pin",
            pin,
        ],
    );
    assert!(changed.stdout.is_empty() && text(&changed.stderr).contains("delivery pin mismatch"));
    fs::write(&config, PREPAID).unwrap();
    let file = dir.0.join("people.csv");
    let data = fs::read_to_string(&file).unwrap();
    fs::write(&file, data.replace("casey@example.com", "bad-email")).unwrap();
    let refused = deliver(today);
    let blocked = check();
    assert!(blocked.stdout.is_empty() && blocked.stderr == refused.stderr);
    assert_eq!(refused.status.code(), Some(1));
    assert!(text(&refused.stderr).contains("quarantined"));
    assert_eq!(fs::read_dir(&inbox).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(inbox.join(format!("people-{prior}.csv"))).unwrap(),
        data
    );
    fs::write(file, &data).unwrap();
    assert!(deliver(today).status.success());
    let result = run_in(&dir.0, &["audit", "--app", "figma"]);
    assert!(result.status.success() && text(&result.stdout).contains(&today.to_string()));
}

#[test]
fn all_profile_check_diagnoses_deliveries_without_echoing_private_inputs() {
    use serde_json::{Value, json};
    let dir = Workspace::new("input-check");
    let root = dir.0.join("seatwise.d");
    let check = |args: &[&str]| run_in(&dir.0, &[&["app", "check"][..], args].concat());
    let all = || check(&["--all", "--json"]);
    assert_eq!(all().status.code(), Some(1));
    assert_eq!(check(&[]).status.code(), Some(2));
    assert_eq!(check(&["demo", "--all"]).status.code(), Some(2));
    fs::create_dir(&root).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let write = |key: &str, source: &str| {
        fs::write(
            root.join(format!("{key}.toml")),
            format!("version=1\napplication='custom'\nworkspace='{key}'\n{source}\n[policy]\n"),
        )
        .unwrap();
    };
    let inbox = dir.0.join("private-box");
    fs::create_dir(&inbox).unwrap();
    let delivered = inbox.join(format!("people-{}.csv", today.yesterday().unwrap()));
    fs::write(
        &delivered,
        "email,license,assigned_on,protected,last_active\nlee@example.com,pro,2020-01-01,true,\n",
    )
    .unwrap();
    write("demo", "inbox='private-box'");
    let ok = all();
    assert!(ok.status.success(), "{}", text(&ok.stderr));
    let ready: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(ready["scheduled_attention"], false);
    assert_eq!(ready["profiles"]["demo"], "checked");
    assert_eq!(
        check(&["--all", "--config", "other.toml"]).status.code(),
        Some(1)
    );
    let bad = root.join("bad.toml");
    fs::write(&bad, "unexpected = 'private-value' [").unwrap();
    write("missing", "");
    write("inbox", "inbox='missing-folder'");
    let date = today.to_string();
    for (key, day) in [
        ("old", "2001-01-01"),
        ("future", "9999-01-01"),
        ("absent", date.as_str()),
    ] {
        write(
            key,
            &format!("csv='private-person@example.com.csv'\nas_of='{day}'"),
        );
    }
    let blocked = all();
    assert_eq!(blocked.status.code(), Some(3));
    assert!(blocked.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&blocked.stdout).unwrap(),
        json!({
            "kind":"portfolio_check", "version":1, "run_date":today.to_string(),
            "ready":false, "blocked_at":"inputs", "scheduled_attention":null,
            "profiles":{"absent":"unreadable","bad":"invalid_profile","demo":"input_only",
                        "future":"invalid_date","inbox":"inbox_unavailable","missing":"missing_source","old":"invalid_date"}
        })
    );
    let screen = check(&["--all"]);
    assert_eq!(screen.status.code(), Some(3));
    let message = text(&screen.stdout);
    assert!(message.contains("app edit missing") && message.contains("app check bad"));
    assert!(!message.contains('@') && !message.contains("private-") && screen.stderr.is_empty());
    fs::remove_file(bad).unwrap();
    fs::File::create(inbox.join(format!("people-{today}.csv")))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let oversized = all();
    assert_eq!(oversized.status.code(), Some(3));
    assert!(oversized.stderr.is_empty() && !text(&oversized.stdout).contains("private-box"));
    let result: Value = serde_json::from_slice(&oversized.stdout).unwrap();
    assert_eq!(result["profiles"]["demo"], "unreadable");
    fs::write(
        inbox.join(format!("people-{today}.csv")),
        "private-header\n",
    )
    .unwrap();
    let refused: Value = serde_json::from_slice(&all().stdout).unwrap();
    assert_eq!(refused["profiles"]["demo"], "invalid_evidence");
}

#[test]
fn all_profile_check_rehearses_the_same_mixed_inputs_and_attention_as_scheduling() {
    use serde_json::Value;
    let (dir, day) = mixed_workspace("rehearse-mixed");
    let check = || run_in(&dir.0, &["app", "check", "--all", "--json"]);
    let before = fs::read_dir(&dir.0).unwrap().count();
    let output = check();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["ready"], true);
    assert_eq!(data["scheduled_attention"], true);
    assert_eq!(
        data["profiles"],
        serde_json::json!({"figma":"attention","training":"attention"})
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), before);
    let scheduled = |file| run_in(&dir.0, &["audit", "--all", "--scheduled", "--export", file]);
    assert_eq!(scheduled("actual.json").status.code(), Some(3));
    let inputs = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/training.toml",
            "examples/licenses.sample.csv",
        ],
    );
    let workspace = seatwise::apps::portfolio::Workspace::from_files(
        inputs.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let today = day.parse().unwrap();
    let offline = workspace.scheduled(today).unwrap();
    assert_eq!(
        workspace.check_scheduled(today, None, None).unwrap().json(),
        data
    );
    assert_eq!(data["scheduled_attention"], offline.needs_attention);
    assert_eq!(
        fs::read(dir.0.join("actual.json")).unwrap(),
        offline.summary_json
    );
    let pinned = run_in(
        &dir.0,
        &[
            "audit",
            "--all",
            "--scheduled",
            "--expect-date",
            &day,
            "--export",
            "pinned.json",
        ],
    );
    assert_eq!(pinned.status.code(), Some(3));
    assert_eq!(
        fs::read(dir.0.join("pinned.json")).unwrap(),
        workspace.scheduled_for(today, today).unwrap().summary_json
    );
    let mut history = seatwise::apps::portfolio::History::new(today);
    history.add(&offline.summary_json).unwrap();
    let guarded = run_in(
        &dir.0,
        &[
            "app",
            "check",
            "--all",
            "--expect-scope",
            "actual.json",
            "--expect-date",
            &day,
            "--json",
        ],
    );
    assert!(guarded.status.success(), "{}", text(&guarded.stderr));
    assert_eq!(
        workspace
            .check_scheduled(today, Some(today), Some(&history))
            .unwrap()
            .json(),
        serde_json::from_slice::<Value>(&guarded.stdout).unwrap()
    );
    assert_eq!(
        history.runs().next().unwrap().1,
        &workspace.audit(today).unwrap().totals
    );
    assert!(
        history
            .add(
                &workspace
                    .decision_template_holding_figma(today)
                    .unwrap()
                    .audit_json
            )
            .is_err()
    );
    let second = dir.0.join("seatwise.d/second.toml");
    fs::write(&second, format!("version=1\napplication='figma'\nworkspace='second'\nconfig='seatwise.toml'\ncsv='people.csv'\nas_of='{day}'\n")).unwrap();
    let blocked = check();
    assert_eq!(blocked.status.code(), Some(3));
    let data: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(data["ready"], false);
    assert!(data["scheduled_attention"].is_null());
    assert_eq!(data["profiles"]["second"], "invalid_evidence");
    assert_eq!(data["profiles"]["training"], "input_only");
    assert_eq!(scheduled("blocked.json").status.code(), Some(1));
    assert!(!dir.0.join("blocked.json").exists());
    fs::remove_file(second).unwrap();
    fs::write(dir.0.join("seatwise.toml"), "bad = 'private@example.com'").unwrap();
    let invalid = check();
    assert_eq!(invalid.status.code(), Some(3));
    assert!(!text(&invalid.stdout).contains('@') && invalid.stderr.is_empty());
}

#[test]
fn scheduled_scope_tracks_application_and_workspace_before_saving_any_report() {
    use serde_json::{Value, json};
    let (dir, day) = mixed_workspace("expected-scope");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = || {
        run(&[
            "app",
            "check",
            "--all",
            "--json",
            "--expect-scope",
            "baseline.json",
        ])
    };
    let job = || {
        run(&[
            "audit",
            "--all",
            "--scheduled",
            "--expect-scope",
            "baseline.json",
            "--expect-date",
            &day,
            "--export",
            "daily.json",
        ])
    };
    let baseline = dir.0.join("baseline.json");
    let daily = dir.0.join("daily.json");
    assert_eq!(check().status.code(), Some(1));
    assert!(
        run(&["audit", "--all", "--export", "baseline.json"])
            .status
            .success()
    );
    let root = dir.0.join("seatwise.d");
    let renamed = root.join("renamed.toml");
    fs::rename(root.join("figma.toml"), &renamed).unwrap();
    let pass = check();
    assert!(pass.status.success(), "{}", text(&pass.stderr));
    let ready: Value = serde_json::from_slice(&pass.stdout).unwrap();
    assert_eq!(ready["version"], 2);
    assert_eq!(ready["scope"], json!({"missing":0,"unexpected":0}));
    assert_eq!(ready["scheduled_attention"], true);
    assert_eq!(job().status.code(), Some(3));
    assert!(daily.exists());
    fs::remove_file(&daily).unwrap();

    let original = fs::read_to_string(&renamed).unwrap();
    fs::remove_file(&renamed).unwrap();
    assert!(run(&["app", "check", "--all"]).status.success());
    for unexpected in [0, 1] {
        if unexpected == 1 {
            fs::write(
                &renamed,
                original.replace("workspace = \"figma\"", "workspace = \"private-tenant\""),
            )
            .unwrap();
        }
        let blocked = check();
        assert_eq!(blocked.status.code(), Some(3));
        let report: Value = serde_json::from_slice(&blocked.stdout).unwrap();
        assert_eq!(
            report["scope"],
            json!({"missing":1,"unexpected":unexpected})
        );
        assert_eq!(report["blocked_at"], "scope");
        assert_eq!(report["ready"], false);
        assert_eq!(report["profiles"]["training"], "input_only");
        assert!(report["scheduled_attention"].is_null());
        assert!(!text(&blocked.stdout).contains("private-tenant") && blocked.stderr.is_empty());
        let failed = job();
        assert_eq!(failed.status.code(), Some(1));
        assert!(text(&failed.stderr).contains("portfolio scope changed"));
        assert!(failed.stdout.is_empty() && !daily.exists());
    }
    fs::write(&renamed, original).unwrap();
    fs::write(&baseline, b"{\"private@example.com\":true}").unwrap();
    for invalid in [check(), job()] {
        assert_eq!(invalid.status.code(), Some(1));
        assert!(!text(&invalid.stderr).contains('@') && invalid.stdout.is_empty());
    }
    assert!(!daily.exists());
}

#[test]
fn scheduled_counts_block_truncated_rosters_before_saving_a_forecast() {
    use seatwise::apps::portfolio::History;
    use serde_json::{Value, json};
    let (dir, day) = mixed_workspace("expected-counts");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = || {
        run(&[
            "app",
            "check",
            "--all",
            "--expect-scope",
            "approved.json",
            "--expect-counts",
            "--json",
        ])
    };
    let job = || {
        run(&[
            "audit",
            "--all",
            "--scheduled",
            "--expect-counts",
            "--expect-scope",
            "approved.json",
            "--expect-date",
            &day,
            "--export",
            "guarded.json",
        ])
    };
    assert!(
        run(&["audit", "--all", "--export", "approved.json"])
            .status
            .success()
    );
    let original = fs::read(dir.0.join("approved.json")).unwrap();
    let daily = dir.0.join("guarded.json");
    fs::rename(
        dir.0.join("seatwise.d/training.toml"),
        dir.0.join("seatwise.d/new.toml"),
    )
    .unwrap();
    let ready = check();
    assert!(ready.status.success(), "{}", text(&ready.stderr));
    assert_eq!(
        serde_json::from_slice::<Value>(&ready.stdout).unwrap()["counts_match"],
        true
    );
    assert_eq!(job().status.code(), Some(3));
    fs::remove_file(&daily).unwrap();

    let inventory = dir.0.join("examples/licenses.sample.csv");
    let rows = fs::read_to_string(&inventory).unwrap();
    fs::write(
        &inventory,
        rows.lines().take(5).collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    assert!(
        run(&["app", "check", "--all", "--expect-scope", "approved.json"])
            .status
            .success()
    );
    let blocked = check();
    assert_eq!(blocked.status.code(), Some(3));
    assert!(blocked.stderr.is_empty());
    let report: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(
        report,
        json!({
            "kind":"portfolio_check","version":3,"run_date":day,
            "scope":{"missing":0,"unexpected":0},"counts_match":false,
            "ready":false,"blocked_at":"counts","scheduled_attention":null,
            "profiles":{"new":"count_mismatch","figma":"attention"}
        })
    );
    let result = job();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty() && !daily.exists());
    assert!(
        text(&result.stderr).contains("inventory counts changed")
            && !text(&result.stderr).contains('@')
    );

    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/new.toml",
            "examples/licenses.sample.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let today = day.parse().unwrap();
    let mut history = History::new(today);
    history.add(&original).unwrap();
    assert_eq!(
        saved
            .check_scheduled_counts(today, None, &history)
            .unwrap()
            .json(),
        report
    );
    assert!(
        saved
            .scheduled_with_counts(today, Some(today), &history)
            .is_err()
    );
    fs::remove_file(inventory).unwrap();
    let unavailable: Value = serde_json::from_slice(&check().stdout).unwrap();
    assert_eq!(unavailable["blocked_at"], "inputs");
    assert!(unavailable["counts_match"].is_null());
    assert_eq!(fs::read(dir.0.join("approved.json")).unwrap(), original);
}

#[test]
fn scheduled_ownership_rechecks_protected_assignments_before_saving_mixed_reports() {
    use seatwise::apps::portfolio::{History, Schedule};
    use serde_json::{Value, json};
    let (dir, day) = mixed_workspace("ownership-required");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let profile = dir.0.join("seatwise.d/training.toml");
    let grants = dir.0.join("grants.csv");
    let daily = dir.0.join("daily.json");
    let check = || run(&["app", "check", "--all", "--require-ownership", "--json"]);
    let blocked = || {
        let result = run(&[
            "audit",
            "--all",
            "--scheduled",
            "--require-ownership",
            "--export",
            "daily.json",
        ]);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty() && !daily.exists());
        assert!(text(&result.stderr).contains("ownership") && !text(&result.stderr).contains('@'));
    };
    let missing: Value = serde_json::from_slice(&check().stdout).unwrap();
    assert_eq!(missing["profiles"]["training"], "unresolved_ownership");
    assert_eq!(missing["mapped_reconciled"], false);
    blocked();
    fs::remove_file(&profile).unwrap();
    assert_eq!(check().status.code(), Some(3));
    blocked();

    fs::write(
        &profile,
        format!(
            "version=1\napplication='custom'\nworkspace='west'\ncsv='roster.csv'\nas_of='{day}'\n\
            account='org'\ngrants={{bound='grants.csv'}}\n[policy]\nowner='direct'"
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "account,user_id,email,license,protected\n\
        org,u1,lee@example.com,pro,true\n",
    )
    .unwrap();
    let original = format!(
        "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        {day},custom,west,org,u1,lee@example.com,pro,direct,direct,vendor,assignment-1\n"
    );
    fs::write(&grants, &original).unwrap();
    assert_eq!(
        run(&["audit", "--all", "--scheduled", "--export", "approved.json"])
            .status
            .code(),
        Some(3)
    );
    let reference = fs::read(dir.0.join("approved.json")).unwrap();
    let flags = [
        "--expect-scope",
        "approved.json",
        "--expect-counts",
        "--expect-date",
        &day,
        "--require-ownership",
    ];
    let ready = || run(&[&["app", "check", "--all", "--json"][..], &flags].concat());
    let schedule = || {
        run(&[
            &["audit", "--all", "--scheduled", "--export", "daily.json"][..],
            &flags,
        ]
        .concat())
    };
    let pass = ready();
    assert!(pass.status.success(), "{}", text(&pass.stderr));
    assert_eq!(
        serde_json::from_slice::<Value>(&pass.stdout).unwrap()["mapped_reconciled"],
        true
    );
    assert_eq!(schedule().status.code(), Some(3));
    assert_eq!(fs::read(&daily).unwrap(), reference);
    fs::remove_file(&daily).unwrap();

    // Same subscription, email, entitlement and counts, but a different application user.
    fs::write(&grants, original.replace(",u1,", ",u2,")).unwrap();
    assert!(
        run(&[
            "app",
            "check",
            "--all",
            "--expect-scope",
            "approved.json",
            "--expect-counts"
        ])
        .status
        .success()
    );
    let mismatch = schedule();
    assert_eq!(mismatch.status.code(), Some(1));
    assert!(mismatch.stdout.is_empty() && !daily.exists());
    let result = ready();
    assert_eq!(result.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        report,
        json!({
            "kind":"portfolio_check","version":4,"run_date":day,"ready":false,
            "scope":{"missing":0,"unexpected":0},"counts_match":true,
            "blocked_at":"ownership","scheduled_attention":null,"mapped_reconciled":false,
            "profiles":{"training":"unresolved_ownership","figma":"attention"}
        })
    );
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/training.toml",
            "roster.csv",
            "grants.csv",
        ],
    );
    let saved = seatwise::apps::portfolio::Workspace::from_files(
        files.iter().map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let today = day.parse().unwrap();
    let mut history = History::new(today);
    history.add(&reference).unwrap();
    let options = Schedule {
        expected_date: Some(today),
        reference: Some(&history),
        expect_counts: true,
        require_ownership: true,
    };
    assert_eq!(saved.check_schedule(today, options).unwrap().json(), report);
    assert!(saved.run_schedule(today, options).is_err());
    fs::remove_file(grants).unwrap();
    let unreadable: Value = serde_json::from_slice(&ready().stdout).unwrap();
    assert_eq!(unreadable["blocked_at"], "inputs");
    assert!(unreadable["mapped_reconciled"].is_null());
    assert!(unreadable["counts_match"].is_null());
}

#[test]
fn scheduled_mapped_pin_stops_a_replacement_even_when_all_grants_and_counts_match() {
    use seatwise::apps::portfolio::{History, Schedule, Workspace as Saved};
    use serde_json::Value;
    let (dir, day) = mixed_workspace("mapped-pin");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let profile = dir.0.join("seatwise.d/training.toml");
    fs::remove_file(&profile).unwrap();
    let show = ["app", "check", "--all", "--show-mapped-pin", "--json"];
    let figma_only = run(&show);
    assert_eq!(figma_only.status.code(), Some(3));
    assert!(serde_json::from_slice::<Value>(&figma_only.stdout).unwrap()["mapped_pin"].is_null());
    fs::write(profile, format!(
        "version=1\napplication='custom'\nworkspace='west'\ncsv='roster.csv'\nas_of='{day}'\n\
        account='org'\ngrants={{bound='grants.csv'}}\n[policy]\nowner='direct'\ncoverage_days=120\n\
        [policy.licenses.pro]\ninactive='unassign'\n[contract]\ncurrency='USD'\nmodel='per_assignment'\n\
        tiers.pro={{monthly_cents=4000}}"
    )).unwrap();
    let deliver = |id: &str, activity: &str| {
        fs::write(
            dir.0.join("roster.csv"),
            format!(
                "account,user_id,email,license,protected,assigned_on,last_active\n\
            org,{id},lee@example.com,pro,false,2020-01-01,{activity}\n"
            ),
        )
        .unwrap();
        fs::write(dir.0.join("grants.csv"), format!(
            "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
            {day},custom,west,org,{id},lee@example.com,pro,direct,direct,vendor,item-1\n"
        )).unwrap();
    };
    deliver("u1", &day);
    let capture = run(&show);
    assert!(capture.status.success(), "{}", text(&capture.stderr));
    let result: Value = serde_json::from_slice(&capture.stdout).unwrap();
    let pin = result["mapped_pin"].as_str().unwrap();
    assert_eq!(result["version"], 5);
    assert!(!text(&capture.stdout).contains('@'));
    let guard = ["--expect-mapped-pin", pin];
    let job = ["audit", "--all", "--scheduled", "--export"];
    assert_eq!(
        run(&[&job[..], &["approved.json"], &guard].concat())
            .status
            .code(),
        Some(3)
    );
    let approved = fs::read(dir.0.join("approved.json")).unwrap();
    assert!(!text(&approved).contains(pin));
    let flags = [
        "--expect-scope",
        "approved.json",
        "--expect-counts",
        "--require-ownership",
    ];
    let check = || run(&[&["app", "check", "--all", "--json"][..], &flags, &guard].concat());
    assert!(check().status.success());
    deliver("replacement", "2025-01-01");
    let mismatch = check();
    assert_eq!(mismatch.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&mismatch.stdout).unwrap();
    assert_eq!(report["blocked_at"], "assignments");
    assert_eq!(report["counts_match"], true);
    assert_eq!(report["mapped_reconciled"], true);
    assert!(report["mapped_pin"].is_null());
    let blocked = run(&[&job[..], &["blocked.json"], &flags, &guard].concat());
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && !dir.0.join("blocked.json").exists());
    for private in [pin, "replacement", "lee@", "480.00"] {
        assert!(
            !text(&blocked.stderr).contains(private) && !text(&mismatch.stdout).contains(private)
        );
    }
    let today = day.parse().unwrap();
    let mut history = History::new(today);
    history.add(&approved).unwrap();
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/training.toml",
            "roster.csv",
            "grants.csv",
        ],
    );
    let saved = Saved::from_files(files.iter().map(|(key, data)| (*key, data.as_slice()))).unwrap();
    let options = Schedule {
        reference: Some(&history),
        expect_counts: true,
        require_ownership: true,
        ..Default::default()
    };
    assert_eq!(
        saved
            .check_schedule_with_pin(today, options, Some(pin))
            .unwrap()
            .json(),
        report
    );
    assert!(saved.run_schedule_with_pin(today, options, pin).is_err());
    assert!(saved.run_schedule(today, options).is_ok());
    assert_eq!(run(&[&show[..], &guard].concat()).status.code(), Some(2));
}

#[test]
fn scheduled_ownership_pin_blocks_a_replacement_group_without_exposing_the_grant() {
    use serde_json::Value;
    let (dir, day) = mixed_workspace("ownership-pin");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let show = ["app", "check", "--all", "--json", "--show-ownership-pin"];
    let unavailable = run(&show);
    assert_eq!(unavailable.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&unavailable.stdout).unwrap();
    assert_eq!(report["blocked_at"], "ownership");
    assert!(report["ownership_pin"].is_null());

    let bind = |group: &str| save_bound_assignment(&dir, &day, group);
    bind("reviewed-group");
    let capture = run(&show);
    assert!(capture.status.success(), "{}", text(&capture.stderr));
    let result: Value = serde_json::from_slice(&capture.stdout).unwrap();
    assert_eq!(result["version"], 6);
    assert!(result.get("mapped_pin").is_none());
    let pin = result["ownership_pin"].as_str().unwrap();
    let guard = ["--expect-ownership-pin", pin];
    let check = || run(&[&show[..4], &guard].concat());
    let job = || {
        run(&[
            &["audit", "--all", "--scheduled", "--export", "daily.json"][..],
            &guard,
        ]
        .concat())
    };
    assert!(check().status.success());
    bind("replacement-group");
    let changed = check();
    assert_eq!(changed.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&changed.stdout).unwrap();
    assert_eq!(report["blocked_at"], "grant_continuity");
    assert_eq!(report["mapped_reconciled"], true);
    assert!(report["ownership_pin"].is_null());
    let blocked = job();
    assert_eq!(blocked.status.code(), Some(1));
    assert!(blocked.stdout.is_empty() && !dir.0.join("daily.json").exists());
    for private in [pin, "group", "demo-idp", "lee@"] {
        assert!(
            !text(&blocked.stderr).contains(private) && !text(&changed.stdout).contains(private)
        );
    }
    bind("reviewed-group");
    assert_eq!(job().status.code(), Some(3));
    assert!(
        !fs::read_to_string(dir.0.join("daily.json"))
            .unwrap()
            .contains(pin)
    );
    for extra in [
        &guard[..],
        &["--show-mapped-pin"],
        &["--expect-mapped-pin", pin],
    ] {
        assert_eq!(run(&[&show[..], extra].concat()).status.code(), Some(2));
    }
    assert_eq!(
        run(&["app", "check", "training", "--show-ownership-pin"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run(&["app", "check", "--all", "--expect-ownership-pin", "invalid"])
            .status
            .code(),
        Some(1)
    );
}

fn save_bound_assignment(dir: &Workspace, day: &str, group: &str) {
    fs::write(
        dir.0.join("seatwise.d/training.toml"),
        format!(
            "version=1\napplication='custom'\nworkspace='west'\ncsv='roster.csv'\nas_of='{day}'\n\
             account='org'\ngrants={{bound='grants.csv'}}\n[policy]\nowner='okta'\ncoverage_days=120"
        ),
    )
    .unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        "account,user_id,email,license,protected,assigned_on,last_active\n\
         org,u1,lee@example.com,pro,true,2020-01-01,\n",
    )
    .unwrap();
    fs::write(dir.0.join("grants.csv"), format!(
        "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
         {day},custom,west,org,u1,lee@example.com,pro,okta,group,demo-idp,{group}\n"
    )).unwrap();
}

#[test]
fn scheduled_settings_pin_blocks_policy_and_price_drift_on_the_same_roster() {
    use seatwise::apps::portfolio::{MappedPin, Schedule, SchedulePins, Workspace as Saved};
    use serde_json::Value;

    let (dir, day) = mixed_workspace("schedule-settings");
    let today: jiff::civil::Date = day.parse().unwrap();
    save_bound_assignment(&dir, &day, "reviewed-group");
    let training = dir.0.join("seatwise.d/training.toml");
    let profile = format!(
        "{}\ndays=180\nlicenses.pro.inactive='downgrade'\nlicenses.pro.target='basic'\n\
         licenses.basic.inactive='keep'\n\
         [contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=4000\n\
         tiers.basic.monthly_cents=500",
        fs::read_to_string(&training)
            .unwrap()
            .replace("coverage_days=120", "coverage_days=365")
    );
    fs::write(&training, &profile).unwrap();
    let activity = today.checked_sub(jiff::Span::new().days(110)).unwrap();
    fs::write(
        dir.0.join("roster.csv"),
        format!(
            "account,user_id,email,license,protected,assigned_on,last_active\n\
         org,u1,lee@example.com,pro,false,2020-01-01,{activity}\n"
        ),
    )
    .unwrap();
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = ["app", "check", "--all", "--json"];
    let job = ["audit", "--all", "--scheduled", "--export"];
    let capture = run(&[&check[..], &["--show-settings-pin", "--show-ownership-pin"]].concat());
    assert!(capture.status.success(), "{}", text(&capture.stderr));
    let report: Value = serde_json::from_slice(&capture.stdout).unwrap();
    assert_eq!(report["version"], 8);
    let pin = report["settings_pin"].as_str().unwrap();
    let grant = report["ownership_pin"].as_str().unwrap();
    assert_ne!(pin, grant);
    let guard = ["--expect-settings-pin", pin];
    let ownership = ["--expect-ownership-pin", grant];
    assert_eq!(
        run(&[&job[..], &["original.json"], &guard, &ownership].concat())
            .status
            .code(),
        Some(3)
    );
    let original = fs::read(dir.0.join("original.json")).unwrap();
    assert!(!text(&original).contains(pin));
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "seatwise.d/training.toml",
            "roster.csv",
            "grants.csv",
        ],
    );
    let saved =
        Saved::from_files(files.iter().map(|(name, bytes)| (*name, bytes.as_slice()))).unwrap();
    let pins = SchedulePins {
        settings: Some(pin),
        mapped: Some(MappedPin::Ownership(grant)),
        figma: None,
    };
    let options = Schedule::default();
    assert!(
        saved
            .check_schedule_with_pins(today, options, pins.expectations())
            .unwrap()
            .ready()
    );
    assert_eq!(
        saved
            .run_schedule_with_pins(today, options, pins)
            .unwrap()
            .summary_json,
        original
    );
    let counts = ["--expect-scope", "original.json", "--expect-counts"];
    let changed = || {
        let mismatch = run(&[&check[..], &guard, &counts, &["--show-ownership-pin"]].concat());
        assert_eq!(
            mismatch.status.code(),
            Some(3),
            "{}",
            text(&mismatch.stderr)
        );
        let report: Value = serde_json::from_slice(&mismatch.stdout).unwrap();
        assert_eq!(report["blocked_at"], "settings");
        assert_eq!(report["counts_match"], true);
        assert_eq!(report["mapped_reconciled"], true);
        assert!(report["settings_pin"].is_null() && report["ownership_pin"].is_null());
        assert!(report["scheduled_attention"].is_null());
        let failed = run(&[&job[..], &["blocked.json"], &guard, &ownership].concat());
        assert_eq!(failed.status.code(), Some(1));
        assert!(failed.stdout.is_empty() && !dir.0.join("blocked.json").exists());
        for private in [pin, grant, "@", "reviewed-group", "roster.csv", "4000"] {
            assert!(
                !text(&mismatch.stdout).contains(private)
                    && !text(&failed.stderr).contains(private)
            );
        }
    };
    let roster = saved
        .check_schedule_with_roster_pin(today, options, pins.expectations(), "training")
        .unwrap()
        .roster_pin
        .unwrap();
    fs::write(
        &training,
        format!("scheduled_roster_sha256='{roster}'\n{profile}"),
    )
    .unwrap();
    changed();
    let current = run(&[
        &check[..],
        &["--show-settings-pin", "--show-roster-pin", "training"],
    ]
    .concat());
    let enrolled: Value = serde_json::from_slice(&current.stdout).unwrap();
    assert_eq!(enrolled["roster_pin"], roster);
    fs::write(&training, &profile).unwrap();
    let removed = run(&[
        &check[..],
        &[
            "--expect-settings-pin",
            enrolled["settings_pin"].as_str().unwrap(),
            "--show-roster-pin",
            "training",
        ],
    ]
    .concat());
    let refused: Value = serde_json::from_slice(&removed.stdout).unwrap();
    assert_eq!(refused["blocked_at"], "settings");
    assert_eq!(refused.get("roster_pin"), Some(&Value::Null));
    fs::write(&training, format!("scheduled_day='today'\n{profile}")).unwrap();
    changed();
    fs::write(&training, profile.replace("\ndays=180", "\ndays=90")).unwrap();
    changed();
    assert_eq!(
        run(&[&job[..], &["roster-only.json"], &ownership].concat())
            .status
            .code(),
        Some(3)
    );
    let proposals = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes).unwrap()["reports"]["training"]["summary"]["changes"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(proposals(&original), 0);
    assert_eq!(
        proposals(&fs::read(dir.0.join("roster-only.json")).unwrap()),
        1
    );
    fs::write(&training, profile.replace("4000", "8000")).unwrap();
    changed();
    fs::write(&training, &profile).unwrap();
    fs::write(dir.0.join("seatwise.toml"), PREPAID.replace("2450", "2600")).unwrap();
    changed();
    assert_eq!(
        run(&[&check[..], &["--expect-settings-pin", "bad"]].concat())
            .status
            .code(),
        Some(1)
    );
    for args in [
        [&check[..], &guard, &["--show-settings-pin"]].concat(),
        [&["app", "check", "training"][..], &guard].concat(),
        [&["app", "check"][..], &["--show-settings-pin"]].concat(),
        [&["audit", "--all", "--export", "blocked.json"][..], &guard].concat(),
        [&["audit", "--all", "--scheduled"][..], &guard].concat(),
        [&job[..], &["blocked.json", "--only", "training"], &guard].concat(),
        [&job[..], &["blocked.json", "--show", "all"], &guard].concat(),
    ] {
        assert_eq!(run(&args).status.code(), Some(2), "{args:?}");
    }
    assert!(!dir.0.join("blocked.json").exists());
}

#[test]
fn scheduled_figma_pin_combines_with_grants_and_rejects_equal_count_identity_drift() {
    use seatwise::apps::portfolio::{MappedPin, Schedule, Workspace as Saved};
    use serde_json::Value;
    let (dir, day) = mixed_workspace("figma-pin");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let check = ["app", "check", "--all", "--json"];
    let show = ["--show-figma-pin", "--show-ownership-pin"];
    let job = ["audit", "--all", "--scheduled", "--export"];
    let profile = dir.0.join("seatwise.d/figma.toml");
    let original = fs::read_to_string(&profile).unwrap();
    let name = dir.0.join("directory.csv");
    let sample = fs::read_to_string(dir.0.join("people.csv")).unwrap();
    let mut directory = "as_of,email,figma_user_id,email_verified,department,groups\n".to_owned();
    for (n, row) in sample.lines().skip(1).enumerate() {
        let email = row.split(',').nth(1).unwrap();
        directory.push_str(&format!("{day},{email},{},true,Design,-\n", n + 40));
    }
    fs::write(&name, &directory).unwrap();
    save_bound_assignment(&dir, &day, "reviewed-group");
    let capture = || run(&[&check[..], &show].concat());
    let blocked: Value = serde_json::from_slice(&capture().stdout).unwrap();
    assert_eq!(blocked["profiles"]["figma"], "incomplete_figma");
    assert!(blocked["figma_pin"].is_null() && blocked["ownership_pin"].is_null());
    fs::write(
        &profile,
        format!("{original}\naccount='123'\nfigma_directory='directory.csv'\n"),
    )
    .unwrap();
    let ready = capture();
    assert!(ready.status.success(), "{}", text(&ready.stderr));
    let result: Value = serde_json::from_slice(&ready.stdout).unwrap();
    let figma = result["figma_pin"].as_str().unwrap();
    let grants = result["ownership_pin"].as_str().unwrap();
    assert_eq!(result["version"], 7);
    assert!(!text(&ready.stdout).contains('@'));
    let flags = [
        "--expect-figma-pin",
        figma,
        "--expect-ownership-pin",
        grants,
    ];
    assert_eq!(
        run(&[&job[..], &["approved.json"], &flags].concat())
            .status
            .code(),
        Some(3)
    );
    let summary = fs::read(dir.0.join("approved.json")).unwrap();
    assert!(!text(&summary).contains(figma) && !text(&summary).contains(grants));
    let files = review_inputs(
        &dir,
        [
            "seatwise.d/figma.toml",
            "seatwise.toml",
            "people.csv",
            "directory.csv",
            "seatwise.d/training.toml",
            "roster.csv",
            "grants.csv",
        ],
    );
    let saved = Saved::from_files(files.iter().map(|(key, data)| (*key, data.as_slice()))).unwrap();
    let today = day.parse().unwrap();
    let schedule = Schedule::default();
    assert_eq!(
        saved
            .check_schedule_with_figma_pin(today, schedule, None, Some(MappedPin::Ownership(None)))
            .unwrap()
            .json(),
        result
    );
    assert_eq!(
        saved
            .run_schedule_with_figma_pin(today, schedule, figma, Some(MappedPin::Ownership(grants)))
            .unwrap()
            .summary_json,
        summary
    );
    assert!(
        saved
            .run_schedule_with_figma_pin(today, schedule, figma, Some(MappedPin::Ownership(figma)))
            .is_err()
    );
    fs::write(&name, directory.replace(",40,true", ",940,true")).unwrap();
    let counts = ["--expect-scope", "approved.json", "--expect-counts"];
    assert!(
        run(&[&check[..], &counts, &flags[2..]].concat())
            .status
            .success()
    );
    let changed = run(&[&check[..], &counts, &flags].concat());
    let report: Value = serde_json::from_slice(&changed.stdout).unwrap();
    assert_eq!(changed.status.code(), Some(3));
    assert_eq!(report["blocked_at"], "figma_continuity");
    assert_eq!(report["counts_match"], true);
    assert_eq!(report["mapped_reconciled"], true);
    assert!(report["figma_pin"].is_null() && report["scheduled_attention"].is_null());
    let failed = run(&[&job[..], &["blocked.json"], &counts, &flags].concat());
    assert_eq!(failed.status.code(), Some(1));
    assert!(failed.stdout.is_empty() && !dir.0.join("blocked.json").exists());
    for private in [figma, grants, "@", "940", "Design"] {
        assert!(
            !text(&failed.stderr).contains(private) && !text(&changed.stdout).contains(private)
        );
    }
    assert_eq!(
        run(&[&check[..], &["--expect-figma-pin", "invalid"]].concat())
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        run(&[&check[..], &show, &flags[..2]].concat())
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run(&["app", "check", "figma", "--show-figma-pin"])
            .status
            .code(),
        Some(2)
    );
    fs::remove_file(profile).unwrap();
    assert_eq!(capture().status.code(), Some(3));
}

#[test]
fn expected_scope_is_never_ignored_on_partial_or_interactive_audits() {
    let dir = Workspace::new("scope-flags");
    for args in [
        &["app", "check", "demo"][..],
        &["audit", "--all", "--export", "out.json"],
        &[
            "audit",
            "--all",
            "--scheduled",
            "--only",
            "demo",
            "--export",
            "out.json",
        ],
        &[
            "audit",
            "--app",
            "demo",
            "--scheduled",
            "--export",
            "out.json",
        ],
        &[
            "audit",
            "--scheduled",
            "--inbox",
            "input",
            "--export",
            "out.json",
        ],
        &[
            "audit",
            "--scheduled",
            "file.csv",
            "--as-of",
            "2026-12-20",
            "--export",
            "out.json",
        ],
        &[
            "audit",
            "--all",
            "--report-details",
            "summary",
            "--export",
            "out.json",
        ],
    ] {
        for flags in [
            &["--expect-scope", "approved.json"][..],
            &["--expect-counts"],
            &["--expect-scope", "approved.json", "--expect-counts"],
            &["--require-ownership"],
            &["--expect-mapped-pin", &"a".repeat(64)],
            &["--expect-ownership-pin", &"a".repeat(64)],
            &["--expect-figma-pin", &"a".repeat(64)],
        ] {
            let result = run_in(&dir.0, &[args, flags].concat());
            assert_eq!(result.status.code(), Some(2), "{args:?} {flags:?}");
        }
    }
    for args in [
        &["app", "check", "--all", "--expect-counts"][..],
        &[
            "audit",
            "--all",
            "--scheduled",
            "--expect-counts",
            "--export",
            "out.json",
        ],
    ] {
        assert_eq!(run_in(&dir.0, args).status.code(), Some(2));
    }
    assert!(!dir.0.join("out.json").exists());
}

#[test]
fn scheduled_days_guard_each_profile_without_relabeling_the_newest_file() {
    use serde_json::Value;
    let dir = Workspace::new("scheduled-days");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let prior = today.yesterday().unwrap().to_string();
    let day = today.to_string();
    let csv =
        "email,license,assigned_on,protected,last_active\nlee@example.com,pro,2020-01-01,true,\n";
    assert_eq!(
        run(&["app", "add", "custom", "--scheduled-day", "latest"])
            .status
            .code(),
        Some(2)
    );
    for (key, rule, contents) in [
        ("sales", "today", csv.to_owned()),
        ("meetings", "yesterday", csv.replace("lee@", "sam@")),
    ] {
        let inbox = dir.0.join(key);
        fs::create_dir(&inbox).unwrap();
        fs::write(inbox.join(format!("people-{prior}.csv")), contents).unwrap();
        let add = run(&[
            "app",
            "add",
            "custom",
            "--name",
            key,
            "--inbox",
            key,
            "--scheduled-day",
            rule,
        ]);
        assert!(add.status.success(), "{}", text(&add.stderr));
        let settings = run(&["app", "check", key, "--json"]);
        assert_eq!(
            serde_json::from_slice::<Value>(&settings.stdout).unwrap()["scheduled_day"],
            rule
        );
    }
    let check = || run(&["app", "check", "--all", "--json"]);
    let job = |selection: &[&str]| {
        run(&[
            &["audit", "--scheduled", "--export", "result.json"][..],
            selection,
        ]
        .concat())
    };
    let blocked = |key: &str| {
        let result = check();
        assert_eq!(result.status.code(), Some(3));
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap()["profiles"][key],
            "invalid_date"
        );
        for selection in [&["--all"][..], &["--all", "--only", key], &["--app", key]] {
            let failed = job(selection);
            assert_eq!(failed.status.code(), Some(1));
            assert!(failed.stdout.is_empty() && !dir.0.join("result.json").exists());
        }
        assert!(run(&["audit", "--app", key]).status.success());
    };
    blocked("sales");
    fs::write(dir.0.join(format!("sales/people-{today}.csv")), csv).unwrap();
    assert!(check().status.success());
    let previous = format!("sales/people-{prior}.csv");
    let override_result = job(&[
        "--app",
        "sales",
        &previous,
        "--as-of",
        &prior,
        "--expect-date",
        &prior,
    ]);
    assert_eq!(override_result.status.code(), Some(1));
    assert!(text(&override_result.stderr).contains("requires today's UTC inventory"));
    assert!(!dir.0.join("result.json").exists());
    for date in [&day, &prior] {
        assert_eq!(
            job(&["--all", "--expect-date", date]).status.code(),
            Some(1)
        );
    }
    assert!(job(&["--all"]).status.success());
    let file = dir.0.join("result.json");
    let saved: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["reports"]["sales"]["summary"]["as_of"], day);
    assert_eq!(saved["reports"]["meetings"]["summary"]["as_of"], prior);
    fs::remove_file(file).unwrap();
    fs::write(
        dir.0.join(format!("meetings/people-{today}.csv")),
        csv.replace("lee@", "sam@"),
    )
    .unwrap();
    blocked("meetings");
}

#[test]
fn scheduled_date_checks_use_the_newest_delivery_and_never_redate_an_inventory() {
    use serde_json::{Value, json};
    let dir = Workspace::new("expected-day");
    let run = |args: &[&str]| run_in(&dir.0, args);
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let day = today.to_string();
    let prior = today.yesterday().unwrap().to_string();
    let inbox = dir.0.join("private-box");
    fs::create_dir(&inbox).unwrap();
    let export = |date: &str| inbox.join(format!("people-{date}.csv"));
    let csv =
        "email,license,assigned_on,protected,last_active\nlee@example.com,pro,2020-01-01,true,\n";
    fs::write(export(&prior), csv).unwrap();
    fs::write(dir.0.join("fixed.csv"), csv.replace("lee@", "sam@")).unwrap();
    for args in [
        &[
            "app",
            "add",
            "custom",
            "--name",
            "daily",
            "--inbox",
            "private-box",
        ][..],
        &[
            "app",
            "add",
            "custom",
            "--name",
            "fixed",
            "--csv",
            "fixed.csv",
            "--as-of",
            &day,
        ],
    ] {
        assert!(run(args).status.success());
    }
    let check =
        |expected: &str| run(&["app", "check", "--all", "--json", "--expect-date", expected]);
    let audit = |args: &[&str], expected: &str| {
        run(&[
            &[
                "audit",
                "--scheduled",
                "--expect-date",
                expected,
                "--export",
                "run.json",
            ][..],
            args,
        ]
        .concat())
    };
    assert!(run(&["app", "check", "--all"]).status.success());
    for (expected, blocked) in [(&day, "daily"), (&prior, "fixed")] {
        let failed = check(expected);
        assert_eq!(failed.status.code(), Some(3));
        let result: Value = serde_json::from_slice(&failed.stdout).unwrap();
        assert_eq!(result["profiles"][blocked], "invalid_date");
        assert_eq!(result["ready"], false);
        assert_eq!(result["blocked_at"], "inputs");
        assert!(result["scheduled_attention"].is_null());
        assert!(!text(&failed.stdout).contains("private-box") && failed.stderr.is_empty());
        for args in [&["--all"][..], &["--app", blocked]] {
            let refused = audit(args, expected);
            assert_eq!(refused.status.code(), Some(1));
            assert!(text(&refused.stderr).contains("expected UTC export date"));
            assert!(!dir.0.join("run.json").exists());
        }
    }
    assert!(
        audit(&["--all", "--only", "daily"], &prior)
            .status
            .success()
    );
    let report = dir.0.join("run.json");
    let saved: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    assert_eq!(saved["reports"]["daily"]["summary"]["as_of"], prior);
    fs::remove_file(&report).unwrap();
    fs::write(export(&day), csv).unwrap();
    assert_eq!(audit(&["--app", "daily"], &prior).status.code(), Some(1));
    let ready = check(&day);
    assert!(ready.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&ready.stdout).unwrap()["profiles"],
        json!({"daily":"checked","fixed":"checked"})
    );
    assert!(audit(&["--all"], &day).status.success());
    let original = fs::read(&report).unwrap();
    for bad_day in ["2000-01-01", "9999-01-01"] {
        let refused = audit(&["--all"], bad_day);
        assert_eq!(refused.status.code(), Some(1));
        assert!(text(&refused.stderr).contains("expected UTC export date"));
    }
    assert_eq!(fs::read(report).unwrap(), original);
    for args in [
        &["audit", "--all", "--expect-date", &day][..],
        &["app", "check", "daily", "--expect-date", &day],
        &[
            "audit",
            "--all",
            "--expect-date",
            &day,
            "--show",
            "summary",
            "--export",
            "skip.json",
        ],
        &[
            "audit",
            "--all",
            "--expect-date",
            &day,
            "--report-details",
            "emails",
            "--export",
            "skip.json",
        ],
    ] {
        assert_eq!(run(args).status.code(), Some(2), "{args:?}");
    }
    assert!(!dir.0.join("skip.json").exists());
    assert_eq!(check("2026-02-29").status.code(), Some(2));
}

#[test]
fn scheduled_audits_are_offline_private_and_distinguish_findings_from_errors() {
    let dir = report_workspace("scheduled");
    fs::write(dir.0.join("seatwise.toml"), ENTRA).unwrap();
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date()
        .to_string();
    let audit = |date: &str, file: &str| {
        run_in(
            &dir.0,
            &[
                "audit",
                "--scheduled",
                "people.csv",
                "--as-of",
                date,
                "--export",
                file,
            ],
        )
    };
    let output = audit(&today, "findings.json");
    assert_eq!(output.status.code(), Some(3), "{}", text(&output.stderr));
    assert!(output.stderr.is_empty());
    assert!(!text(&output.stdout).contains(['@', '\x1b']));
    let path = dir.0.join("findings.json");
    let saved = fs::read_to_string(&path).unwrap();
    let data: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(data["as_of"], today);
    assert_eq!(data["detail_level"], "summary");
    assert!(data.get("recommendations").is_none() && !saved.contains('@'));
    assert_eq!(audit(&today, "findings.json").status.code(), Some(1));
    assert_eq!(fs::read_to_string(path).unwrap(), saved);

    let admin = include_str!("../examples/people.sample.csv")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    let csv = dir.0.join("people.csv");
    fs::write(&csv, &admin).unwrap();
    assert!(audit(&today, "clear.json").status.success());
    let yesterday = today
        .parse::<jiff::civil::Date>()
        .unwrap()
        .yesterday()
        .unwrap();
    assert!(
        audit(&yesterday.to_string(), "yesterday.json")
            .status
            .success()
    );
    fs::write(&csv, format!("{admin}\nshort,row")).unwrap();
    assert_eq!(audit(&today, "incomplete.json").status.code(), Some(3));
    // Protected admins produce no change or review, but the report can still be incomplete.
    fs::write(&csv, admin.replace("last_seen_weave", "unrelated")).unwrap();
    assert_eq!(audit(&today, "gaps.json").status.code(), Some(3));
    fs::write(&csv, &admin).unwrap();
    fs::write(
        dir.0.join("seatwise.toml"),
        PREPAID.replace("full = 8", "full = 0"),
    )
    .unwrap();
    assert_eq!(audit(&today, "stock.json").status.code(), Some(3));
    for date in ["2000-01-01", "9999-01-01"] {
        let output = audit(date, "invalid.json");
        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains("today or yesterday"));
        assert!(!dir.0.join("invalid.json").exists());
    }
    fs::remove_file(csv).unwrap();
    let failed = audit(&today, "missing.json");
    assert_eq!(failed.status.code(), Some(1));
    assert!(text(&failed.stderr).contains("cannot open People CSV"));
    assert!(!dir.0.join("missing.json").exists());
}

#[test]
fn delivered_people_csv_uses_the_export_stamp_not_mtime_or_an_older_fallback() {
    let dir = report_workspace("inbox");
    let today = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    let args = [
        "audit",
        "--scheduled",
        "--inbox",
        ".",
        "--export",
        "summary.json",
    ];
    assert!(!run_in(&dir.0, &args).status.success());
    let file = |d| dir.0.join(format!("people-{d}.csv"));
    fs::copy(SAMPLE, file(today.yesterday().unwrap())).unwrap();
    fs::write(file(today), "truncated").unwrap();
    assert_eq!(run_in(&dir.0, &args).status.code(), Some(1));
    fs::copy(SAMPLE, file(today)).unwrap();
    let prior = today.yesterday().unwrap().to_string();
    let mut pinned = args.to_vec();
    pinned.extend(["--expect-date", &prior]);
    let mismatch = run_in(&dir.0, &pinned);
    assert_eq!(mismatch.status.code(), Some(1));
    assert!(text(&mismatch.stderr).contains("expected UTC export date"));
    assert!(!dir.0.join("summary.json").exists());
    let result = run_in(&dir.0, &args);
    assert_eq!(result.status.code(), Some(3), "{}", text(&result.stderr));
    assert!(text(&result.stdout).contains(&today.to_string()));
    let mut invalid = args.to_vec();
    invalid.extend(["--as-of", "2026-12-20"]);
    assert_eq!(run_in(&dir.0, &invalid).status.code(), Some(2));
}

#[test]
fn recent_file_activity_only_adds_review_and_never_fills_blank_evidence() {
    let dir = report_workspace("activity");
    let date = jiff::tz::TimeZone::UTC
        .to_datetime(jiff::Timestamp::now())
        .date();
    fs::write(
        dir.0.join("seatwise.toml"),
        "figma_plan='enterprise'\nactivity_org_id='12'\n",
    )
    .unwrap();
    let people = crate::text(&fs::read(dir.0.join("people.csv")).unwrap());
    let rows = people
        .lines()
        .filter(|r| r.starts_with("name,") || r.contains("jules@") || r.contains("casey@"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("2026-12-16", "2000-01-01")
        .replace("2025-09-12", "2000-01-01")
        .replace("2024-06-02", "1999-01-01");
    fs::write(dir.0.join("people.csv"), rows).unwrap();
    fs::write(dir.0.join("directory.csv"),format!("as_of,email,figma_user_id,email_verified,department,groups\n{date},casey@example.com,42,true,Design,-\n{date},jules@example.com,43,true,Design,-\n")).unwrap();
    let path = dir.0.join("activity.json");
    let day = date.to_string();
    let run = || {
        run_in(
            &dir.0,
            &[
                "--directory",
                "directory.csv",
                "--activity",
                "activity.json",
                "audit",
                "people.csv",
                "--as-of",
                &day,
                "--show",
                "all",
            ],
        )
    };
    let mut data =
        serde_json::json!({"version":1,"org_id":"12","from":day,"through":day,"file_activity":[]});
    fs::write(&path, data.to_string()).unwrap();
    let empty = run();
    assert!(
        text(&empty.stdout).contains("Full -> View")
            && text(&empty.stdout).contains("no dated product activity"),
        "{}",
        text(&empty.stderr)
    );
    data["file_activity"] = serde_json::json!([["42", day]]);
    fs::write(&path, data.to_string()).unwrap();
    let signal = text(&run().stdout);
    assert!(signal.contains("file created or duplicated") && !signal.contains("Full -> View"));
    let cli = |args: &[&str]| run_in(&dir.0, args);
    let sources = [
        "--figma-directory",
        "directory.csv",
        "--figma-activity",
        "activity.json",
    ];
    assert!(
        !cli(&[&["app", "add", "custom"][..], &sources].concat())
            .status
            .success()
    );
    assert!(
        !cli(&["app", "add", "figma", "--figma-activity", "activity.json"])
            .status
            .success()
    );
    fs::create_dir(dir.0.join("inbox")).unwrap();
    let added = cli(&[
        &[
            "app",
            "add",
            "figma",
            "--inbox",
            "inbox",
            "--account",
            "123",
        ][..],
        &sources,
    ]
    .concat());
    assert!(added.status.success(), "{}", text(&added.stderr));
    let settings = cli(&["app", "check", "figma", "--json"]);
    let metadata: serde_json::Value = serde_json::from_slice(&settings.stdout).unwrap();
    assert_eq!(metadata["figma_directory"], true);
    assert_eq!(metadata["figma_activity"], true);
    assert!(!text(&settings.stdout).contains("activity.json"));
    let deliver = [
        "app",
        "deliver",
        "figma",
        "--csv",
        "people.csv",
        "--as-of",
        &day,
    ];
    fs::write(&path, data.to_string().replace("\"42\"", "\"99\"")).unwrap();
    assert!(!cli(&deliver).status.success());
    assert_eq!(fs::read_dir(dir.0.join("inbox")).unwrap().count(), 0);
    fs::write(&path, data.to_string()).unwrap();
    assert!(cli(&deliver).status.success());
    assert_eq!(
        text(&cli(&["audit", "--app", "figma", "--show", "all"]).stdout),
        signal
    );
    assert!(
        !cli(&["audit", "--app", "figma", "--directory", "directory.csv"])
            .status
            .success()
    );
    let portfolio = cli(&["audit", "--all"]);
    let summary = text(&portfolio.stdout);
    assert!(
        summary.contains("proposals: 0 | reviews: 2 | keeps: 0"),
        "{summary}"
    );
    assert!(!summary.contains('@') && !summary.to_lowercase().contains("design"));
    let private = cli(&[
        "audit",
        "--app",
        "figma",
        "--departments",
        "--export",
        "dept.json",
    ]);
    assert!(private.status.success() && !text(&private.stdout).contains("design"));
    let details = fs::read_to_string(dir.0.join("dept.json")).unwrap();
    assert!(details.contains("Department: design") && !details.contains('@'));
    assert!(cli(&["app", "check", "--all"]).status.success());
    data["org_id"] = serde_json::json!("13");
    fs::write(&path, data.to_string()).unwrap();
    assert!(!run().status.success());
    assert_eq!(cli(&["app", "check", "--all"]).status.code(), Some(3));
    assert!(
        !cli(&["audit", "--all", "--scheduled", "--export", "unsafe.json"])
            .status
            .success()
    );
    assert!(!dir.0.join("unsafe.json").exists());
}

#[test]
fn scheduling_requires_explicit_inputs_and_cannot_expose_personal_details() {
    let dir = report_workspace("scheduled-arguments");
    let args = [
        "audit",
        "--scheduled",
        "people.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        "report.json",
    ];
    for omit in [2..3, 3..5, 5..7] {
        let mut partial = args.to_vec();
        partial.drain(omit);
        assert_eq!(run_in(&dir.0, &partial).status.code(), Some(2));
    }
    for flag in [["--show", "all"], ["--report-details", "emails"]] {
        let mut details = args.to_vec();
        details.extend(flag);
        assert_eq!(run_in(&dir.0, &details).status.code(), Some(2));
    }
    assert!(!dir.0.join("report.json").exists());
}

fn export(dir: &Workspace, path: &str, flags: &[&str]) -> Output {
    let mut args = vec![
        "audit",
        "people.csv",
        "--as-of",
        "2026-12-20",
        "--export",
        path,
    ];
    args.extend(flags);
    run_in(&dir.0, &args)
}

fn workbook(bytes: &[u8]) -> BTreeMap<String, String> {
    let archive = rawzip::ZipArchive::from_slice(bytes).unwrap();
    let mut parts = BTreeMap::new();
    let mut entries = archive.entries();
    while let Some(header) = entries.next_entry().unwrap() {
        let part = archive.get_entry(header.wayfinder()).unwrap();
        let mut xml = String::new();
        part.verifying_reader(part.data())
            .read_to_string(&mut xml)
            .unwrap();
        parts.insert(text(header.file_path().as_ref()), xml);
    }
    parts
}

#[test]
fn departments_are_dated_opt_in_aggregates_not_terminal_or_scheduled_output() {
    let dir = report_workspace("departments");
    let header = "as_of,email,figma_user_id,email_verified,department,groups\n";
    let csv = format!(
        "{header}2026-12-20,casey@example.com,42,true,Engineering,Staff\n2026-12-19,emery@example.com,43,true,Private,-\n"
    );
    fs::write(dir.0.join("directory.csv"), &csv).unwrap();
    let args = ["--directory", "directory.csv", "--departments"];
    for ext in ["json", "csv", "html", "md", "xlsx"] {
        let file = format!("private.{ext}");
        let output = export(&dir, &file, &args);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(!text(&output.stdout).contains("engineering"));
        let data = fs::read(dir.0.join(file)).unwrap();
        let saved = if ext == "xlsx" {
            workbook(&data).into_values().collect::<String>()
        } else {
            text(&data)
        };
        assert!(
            saved.contains("Department: engineering") && saved.contains("No department evidence")
        );
        assert!(
            !saved.contains("@example.") && !saved.contains("private") && !saved.contains("staff"),
            "{ext}"
        );
        if ext == "json" {
            let summary: serde_json::Value = serde_json::from_slice(&data).unwrap();
            let dept = &summary["usage"][3];
            assert_eq!(dept["seats"]["Full"]["assigned"], 1);
            assert_eq!(dept["seats"]["Dev"]["projected"], 1);
            assert_eq!(dept["paid_active"], 1);
            assert_eq!(summary["non_scim_changes"], 2);
        }
    }
    assert!(export(&dir, "public.json", &args[..2]).status.success());
    assert!(
        !fs::read_to_string(dir.0.join("public.json"))
            .unwrap()
            .contains("engineering")
    );
    assert!(
        !export(
            &dir,
            "scheduled.json",
            &[
                "--scheduled",
                "--departments",
                "--directory",
                "directory.csv"
            ]
        )
        .status
        .success()
    );
    fs::write(
        dir.0.join("directory.csv"),
        format!("{csv}2026-12-20,other@example.com,42,true,Private,-\n"),
    )
    .unwrap();
    let bad = export(&dir, "bad.json", &args);
    assert!(!bad.status.success() && !text(&bad.stderr).contains('@'));
}

#[test]
fn local_history_rejects_duplicate_months_and_never_publishes_private_report_fields() {
    let dir = report_workspace("history");
    assert!(export(&dir, "first.json", &[]).status.success());
    assert!(
        export(&dir, "details.json", &["--report-details", "emails"])
            .status
            .success()
    );
    let mut prior: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("first.json")).unwrap()).unwrap();
    prior["as_of"] = serde_json::json!("2026-11-01");
    prior["mapping_version"] = serde_json::json!("<script>private@example.com</script>");
    prior.as_object_mut().unwrap().remove("usage");
    fs::write(dir.0.join("older.json"), prior.to_string()).unwrap();
    let run = |other| {
        run_in(
            &dir.0,
            &[
                "history",
                "--report",
                "first.json",
                "--report",
                other,
                "--dashboard",
                "index.html",
            ],
        )
    };
    assert!(!run("first.json").status.success());
    assert!(!run("details.json").status.success());
    let output = run("older.json");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let html = fs::read_to_string(dir.0.join("index.html")).unwrap();
    assert!(
        html.contains("2026-12-20")
            && html.contains("Activity count unavailable")
            && html.contains("Assigned")
    );
    assert!(
        !html.contains("<script")
            && !html.contains("@example.")
            && !html.contains("USD")
            && !html.contains("http://")
    );
    assert!(!run("older.json").status.success());
    let costs = |file| {
        run_in(
            &dir.0,
            &[
                "history",
                "--report",
                "first.json",
                "--report",
                "older.json",
                "--financials",
                "--dashboard",
                file,
            ],
        )
    };
    assert!(costs("prices.html").status.success());
    let prices = fs::read_to_string(dir.0.join("prices.html")).unwrap();
    assert!(
        prices.contains("USD 822.00")
            && prices.contains("Guests occupy")
            && !prices.contains("@example.")
    );
    prior["billing"]["currency"] = serde_json::json!("EUR");
    fs::write(dir.0.join("older.json"), prior.to_string()).unwrap();
    assert!(!costs("mixed.html").status.success());
    prior["seats"][0]["projected"] = serde_json::json!(999);
    fs::write(dir.0.join("older.json"), prior.to_string()).unwrap();
    assert!(
        !run_in(&dir.0, &["history", "--report", "older.json"])
            .status
            .success()
    );
}

#[test]
fn every_format_separates_terminal_and_file_consent() {
    let dir = report_workspace("privacy");
    for ext in ["json", "csv", "html", "md", "xlsx"] {
        for (level, flags) in [
            ("summary", ["--show", "all"]),
            ("proposals", ["--report-details", "proposals"]),
            ("follow_ups", ["--report-details", "follow-ups"]),
            ("records", ["--report-details", "records"]),
            ("emails", ["--report-details", "emails"]),
        ] {
            let name = format!("{level}.{ext}");
            let output = export(&dir, &name, &flags);
            assert!(output.status.success(), "{name}: {}", text(&output.stderr));
            let screen = text(&output.stdout);
            assert_eq!(screen.contains("casey@example.com"), level == "summary");
            assert!(screen.contains("USD 0.00") && screen.contains("USD 822.00"));
            let path = dir.0.join(&name);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
            }
            let bytes = fs::read(path).unwrap();
            let saved = match ext {
                "xlsx" => {
                    let parts = workbook(&bytes);
                    assert_eq!(
                        parts.contains_key("xl/worksheets/sheet2.xml"),
                        level != "summary"
                    );
                    let overview = &parts["xl/worksheets/sheet1.xml"];
                    assert!(overview.contains("<f>ROUND((B20-B21)*D20,2)</f><v>822.00</v>"));
                    parts.into_values().collect::<String>()
                }
                "json" => {
                    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                    assert_eq!(json["billing"]["annual_renewal_savings_cents"], 82200);
                    assert_eq!(json["billing"]["additional_monthly_cost_cents"], 1000);
                    assert_eq!(json["detail_level"], level);
                    if level == "summary" {
                        assert!(json.get("recommendations").is_none());
                    } else if level == "proposals" {
                        let rows = json["recommendations"].as_array().unwrap();
                        assert_eq!(
                            rows.iter()
                                .map(|r| r["record"].as_u64().unwrap())
                                .collect::<Vec<_>>(),
                            [4, 6, 7]
                        );
                        assert!(rows.iter().all(|r| r["decision"] == "Change"));
                    } else if level == "follow_ups" {
                        let records: Vec<_> = json["recommendations"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|row| row["record"].as_u64().unwrap())
                            .collect();
                        assert_eq!(records, [5, 10, 11, 13]);
                    } else {
                        let change = &json["recommendations"][2];
                        assert_eq!(change["record"], 4);
                        assert_eq!(change["target"], "Dev");
                        assert_eq!(change["confidence"], "High");
                    }
                    text(&bytes)
                }
                "csv" => {
                    let rows = csv::Reader::from_reader(&bytes[..])
                        .records()
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap();
                    assert!(
                        rows.iter()
                            .any(|r| &r[1] == "annual_renewal_savings_cents" && &r[2] == "82200")
                    );
                    text(&bytes)
                }
                _ => {
                    let document = text(&bytes);
                    assert!(document.contains("USD 822.00"));
                    document
                }
            };
            assert_eq!(saved.contains("@example."), level == "emails", "{name}");
            assert_eq!(
                saved.contains("Dev Mode use on 2026-12-16"),
                matches!(level, "records" | "emails"),
                "{name}"
            );
            if level == "proposals" {
                assert!(saved.contains("Activity details omitted"), "{name}");
                assert!(!saved.contains("2026-05-04") && !saved.contains("Figma Slides activity"));
            } else if level == "follow_ups" {
                assert!(saved.contains("Figma Slides activity"), "{name}");
                assert!(
                    saved.contains("Manual follow-ups") || saved.contains("follow_ups"),
                    "{name}"
                );
                assert!(!screen.contains("Figma Slides activity"));
            }
            assert!(!saved.contains("Casey Example"));
        }
    }
}

#[test]
fn assignment_reports_keep_signed_savings_and_label_increases() {
    let dir = report_workspace("increase");
    let policy = r#"
        [billing]
        model = "per_assignment"
        currency = "EUR"
        monthly_price_cents = { full = 500, dev = 1251, collab = 0 }
    "#;
    fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
    // Fewer paid assignments need not lower the bill at negotiated rates.
    let output = export(&dir, "cost.json", &[]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).lines().any(|line| {
        line.contains("Estimated next bill increase") && line.ends_with("EUR 2.51")
    }));
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.0.join("cost.json")).unwrap()).unwrap();
    assert_eq!(json["changes"], 3);
    assert_eq!(json["billing"]["next_month_savings_cents"], -251);
    assert!(json["seats"][0].get("purchased").is_none());

    assert!(export(&dir, "cost.csv", &[]).status.success());
    let mut csv = csv::Reader::from_path(dir.0.join("cost.csv")).unwrap();
    let row = csv
        .records()
        .map(Result::unwrap)
        .find(|r| &r[1] == "next_month_savings_cents")
        .unwrap();
    assert_eq!(&row[2], "-251");
}

#[test]
fn detailed_exports_redact_bad_values_and_keep_untrusted_email_literal() {
    let dir = report_workspace("escaping");
    let sample = include_str!("../examples/people.sample.csv")
        .replace("casey@example.com", "\"=one,<tag>|two@example.com\"")
        .replace("2026-12-16T08:31:00Z", "private-cell@example.org")
        .replace("last_seen_weave", "last_seen_private-header@example.org");
    fs::write(dir.0.join("people.csv"), sample).unwrap();
    for ext in ["json", "csv", "html", "md", "xlsx"] {
        let name = format!("review.{ext}");
        let output = export(&dir, &name, &["--report-details", "emails"]);
        assert!(output.status.success(), "{}", text(&output.stderr));
        let bytes = fs::read(dir.0.join(name)).unwrap();
        let saved = if ext == "xlsx" {
            workbook(&bytes).remove("xl/worksheets/sheet2.xml").unwrap()
        } else {
            text(&bytes)
        };
        assert!(!saved.contains("private-cell") && !saved.contains("private-header"));
        assert!(saved.contains("invalid value") && saved.contains("unrecognized activity column"));
        match ext {
            "csv" => {
                let mut csv = csv::Reader::from_reader(&bytes[..]);
                let row = csv
                    .records()
                    .map(Result::unwrap)
                    .find(|r| &r[5] == "4")
                    .unwrap();
                assert_eq!(&row[6], "'=one,<tag>|two@example.com");
            }
            "html" => assert!(saved.contains("=one,&lt;tag&gt;|two@example.com")),
            "md" => assert!(saved.contains("=one,&lt;tag&gt;\\|two@example.com")),
            "xlsx" => {
                assert!(saved.contains("<t>=one,&lt;tag&gt;|two@example.com</t>"));
                assert!(!saved.contains("<f>"));
            }
            _ => {
                let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let row = &json["recommendations"][2];
                assert_eq!(row["decision"], "Review");
                assert!(row["target"].is_null() && row["confidence"].is_null());
            }
        }
    }
}

#[test]
fn bad_report_requests_never_overwrite_or_leave_partial_files() {
    let dir = report_workspace("refusal");
    let output = run_in(
        &dir.0,
        &[
            "audit",
            "people.csv",
            "--as-of",
            "2026-12-20",
            "--report-details",
            "emails",
        ],
    );
    assert!(!output.status.success() && text(&output.stderr).contains("--export"));
    assert!(!export(&dir, "report.txt", &[]).status.success());
    assert!(!dir.0.join("report.txt").exists());
    let output = export(&dir, "people.csv", &[]);
    assert!(!output.status.success() && text(&output.stderr).contains("already exists"));
    assert_eq!(
        fs::read(dir.0.join("people.csv")).unwrap(),
        fs::read(SAMPLE).unwrap()
    );

    let policy = PREPAID
        .replace("2450", "4294967295")
        .replace("full = 8", "full = 4294967295");
    fs::write(dir.0.join("seatwise.toml"), policy).unwrap();
    let output = export(&dir, "large.xlsx", &[]);
    assert!(!output.status.success() && text(&output.stderr).contains("precision"));
    assert!(!dir.0.join("large.xlsx").exists());
    assert!(export(&dir, "large.json", &[]).status.success());
}
