//! End-to-end tests for the `seatwise` binary.

use std::process::{Command, Output};

fn seatwise(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seatwise"))
        .args(args)
        .output()
        .expect("failed to run seatwise")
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
fn placeholder_subcommands_fail_honestly() {
    for subcommand in ["audit", "init", "doctor"] {
        let output = seatwise(&[subcommand]);
        assert_eq!(output.status.code(), Some(1), "{subcommand} must fail");
        assert!(
            output.stdout.is_empty(),
            "{subcommand} must not print results"
        );
        let stderr = text(&output.stderr);
        assert!(
            stderr.contains(&format!("seatwise {subcommand}: not implemented yet")),
            "{stderr}"
        );
    }
}

#[test]
fn no_arguments_shows_help_and_fails() {
    let output = seatwise(&[]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("Usage"));
}
