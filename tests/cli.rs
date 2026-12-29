//! End-to-end tests for the `seatwise` binary.

use std::fs;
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
    for subcommand in ["audit", "init", "doctor"] {
        assert!(
            stdout.contains(subcommand),
            "help is missing {subcommand}:\n{stdout}"
        );
    }
    assert!(stdout.contains("never deactivates"), "{stdout}");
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
