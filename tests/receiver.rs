//! Synthetic receiver with separate workflow, application and journal state.

use std::fs;
use std::path::PathBuf;

use seatwise::apps::middleware::{
    ReceivedSubmission, Simulation, SubmissionInputs,
    receiver::{
        Attempt, Change, Date, Error, Host, Journal, LocalJournal, ReceiverJournal, State,
        Verified, execute,
    },
};
use seatwise::apps::portfolio::{Portfolio, Workspace, decisions::Decision};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const DAY: &str = "2026-12-20";
const HEADER: &str =
    "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n";
const PRO: &str =
    "2026-12-20,custom,ops,orgA,u1,lee@example.com,pro,middleware,middleware,flow,rule-pro\n";
const BASIC: &str =
    "2026-12-20,custom,ops,orgA,u1,lee@example.com,basic,middleware,middleware,flow,rule-basic\n";
const OTHER: &str =
    "2026-12-20,custom,ops,orgA,u2,kit@example.com,basic,middleware,middleware,flow,rule-basic\n";
const DEPENDENCY: &str =
    "2026-12-20,custom,desk,orgB,u3,ren@example.org,seat,middleware,middleware,flow,rule-desk\n";

fn pin(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut hex = String::new();
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

struct Workflow {
    approval: Option<String>,
    rule: &'static str,
    pro: bool,
    basic: Option<bool>,
    writes: usize,
    fault: &'static str,
    expire_on_start: Option<PathBuf>,
    observed_workflow: Vec<u8>,
}

impl Workflow {
    fn new(approval: String, downgrade: bool) -> Self {
        Self {
            approval: Some(approval),
            rule: PRO,
            pro: true,
            basic: downgrade.then_some(false),
            writes: 0,
            fault: "",
            expire_on_start: None,
            observed_workflow: Vec::new(),
        }
    }

    fn state(&self) -> State {
        let mut grants = HEADER.to_owned();
        let mut access = format!(
            "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
             custom,ops,orgA,{DAY},u1,lee@example.com,pro,{},true,false\n",
            self.pro
        );
        if let Some(basic) = self.basic {
            // Different order than the sender. Both the protected person and
            // the other subscription must survive the operation unchanged.
            grants.push_str(DEPENDENCY);
            grants.push_str(OTHER);
            access.push_str(&format!(
                "custom,ops,orgA,{DAY},u1,lee@example.com,basic,{basic},true,false\n\
                 custom,ops,orgA,{DAY},u2,kit@example.com,basic,true,true,false\n"
            ));
        }
        grants.push_str(self.rule);
        match (self.writes, self.fault) {
            (0, "identity") => access = access.replace("lee@", "different@"),
            (0, "protected-before") => {
                access = access.replace("kit@example.com,basic,true", "kit@example.com,basic,false")
            }
            (0, "destination") => grants = grants.replace("rule-basic", "another"),
            (0, "missing") => {
                access = access
                    .lines()
                    .filter(|l| !l.contains("lee@example.com,basic"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            (0, "dependency-before") | (1, "dependency-after") => {
                grants = grants.replace("rule-desk", "different")
            }
            (1, "admin") => access = access.replace("true,false\n", "true,true\n"),
            (1, "access-lost") => access = access.replace("false,true,false", "false,false,false"),
            (1, "protected-after") => {
                access = access.replace("kit@example.com,basic,true", "kit@example.com,basic,false")
            }
            (1, "duplicate") => grants.push_str(OTHER),
            (1, "stale-dependency") => grants = grants.replacen(DAY, "2026-12-19", 1),
            (1, "empty-file") => grants.clear(),
            _ => {}
        }
        State {
            grants: grants.into_bytes(),
            access: access.into_bytes(),
        }
    }
}

impl Host for Workflow {
    type Fault = ();

    fn today(&self) -> Date {
        if self.fault == "expired"
            || self.writes == 1 && self.fault == "midnight"
            || self
                .expire_on_start
                .as_ref()
                .is_some_and(|path| path.exists())
        {
            return "2026-12-21".parse().unwrap();
        }
        DAY.parse().unwrap()
    }

    fn approve(
        &mut self,
        request: &ReceivedSubmission,
        forecast: &Portfolio,
    ) -> Result<Option<String>, ()> {
        assert_eq!(request.user_id(), "u1");
        assert_eq!(request.source(), ("pro", "rule-pro"));
        assert_eq!(
            forecast.totals.currencies["USD"].next_month_savings_cents,
            if self.basic.is_some() { 1000 } else { 1500 }
        );
        Ok(self.approval.clone())
    }

    fn observe(&mut self, _: &ReceivedSubmission) -> Result<State, ()> {
        if matches!(
            (self.writes, self.fault),
            (0, "before-read") | (1, "unavailable")
        ) {
            return Err(());
        }
        Ok(self.state())
    }

    fn apply_if_current(&mut self, change: Change<'_>) -> Result<(), ()> {
        assert_eq!(change.day(), self.today());
        assert_eq!(change.before().access, self.state().access);
        assert_eq!(change.before().grants, self.state().grants);
        assert_eq!(self.rule, PRO);
        self.writes += 1;
        if self.fault == "interrupted" {
            panic!("synthetic interruption before a write response");
        }
        let next = match change.request().destination() {
            Some(("basic", "rule-basic")) => BASIC,
            None => "",
            _ => panic!("unexpected route"),
        };
        if self.fault != "wrong-rule" {
            self.rule = next;
        }
        if self.fault != "not-synced" {
            self.pro = false;
            self.basic = self.basic.map(|_| true);
        }
        if self.fault == "timeout" {
            return Err(());
        }
        Ok(())
    }

    fn workflow_observations(
        &mut self,
        _: &ReceivedSubmission,
        receipt: &str,
    ) -> Result<Vec<u8>, ()> {
        if self.fault == "workflow-read" {
            return Err(());
        }
        let receipt = if self.fault == "wrong-receipt" {
            self.approval.as_deref().unwrap()
        } else {
            receipt
        };
        let target = (self.rule == BASIC).then_some("basic");
        let targets = if target.is_some() {
            vec!["rule-basic"]
        } else {
            vec![]
        };
        let sources = if self.fault == "still-assigned" || self.rule == PRO {
            vec!["rule-pro"]
        } else {
            vec![]
        };
        self.observed_workflow = json!({
            "kind":"middleware_observations","version":1,"receipt_sha256":receipt,
            "application":"custom","workspace":"ops","account":"orgA","authority_id":"flow",
            "as_of":DAY,"complete":true,"observations":[{
                "user_id":"u1","grant_id":"rule-pro","license":"pro","source_grants":sources,
                "target":target,"target_grants":targets,"identity_active":self.fault != "disabled",
                "access_active":true,"admin":false,"dedicated":true
            }]
        })
        .to_string()
        .into_bytes();
        Ok(self.observed_workflow.clone())
    }
}

fn fixture(action: &str, run: impl FnOnce(&Workspace<'_>, &SubmissionInputs<'_>, &[u8], Workflow)) {
    review(action, true, run);
}

fn review(
    action: &str,
    priced: bool,
    run: impl FnOnce(&Workspace<'_>, &SubmissionInputs<'_>, &[u8], Workflow),
) {
    let downgrade = action == "downgrade";
    let mut profile = format!(
        "version=1\napplication='custom'\nworkspace='ops'\naccount='orgA'\n\
         grants={{bound='workflow.csv'}}\ncsv='ops.csv'\nas_of='{DAY}'\n\
         [policy]\nowner='middleware'\ncoverage_days=180\nlicenses.pro.inactive='{action}'\n"
    );
    let mut people = "account,user_id,email,license,assigned_on,protected,last_active\n\
        orgA,u1,lee@example.com,pro,2025-01-01,false,2025-03-01\n"
        .to_owned();
    let mut grants = format!("{HEADER}{PRO}");
    if downgrade {
        profile.push_str("licenses.pro.target='basic'\nlicenses.basic.inactive='keep'\n");
        people.push_str("orgA,u2,kit@example.com,basic,2025-01-01,true,2025-03-01\n");
        grants.push_str(OTHER);
        grants.push_str(DEPENDENCY);
    }
    if priced {
        profile.push_str(
            "[contract]\ncurrency='USD'\nmodel='per_assignment'\ntiers.pro.monthly_cents=1500\n",
        );
        if downgrade {
            profile.push_str("tiers.basic.monthly_cents=500\n");
        }
    }
    let path = if downgrade {
        profile.insert_str(0, "grant_inbox='daily'\n");
        "daily/2026-12-20/workflow.csv"
    } else {
        "workflow.csv"
    };
    let workspace = Workspace::from_files([
        ("seatwise.d/ops.toml", profile.as_bytes()),
        ("ops.csv", people.as_bytes()),
        (path, grants.as_bytes()),
    ])
    .unwrap();
    let day = DAY.parse().unwrap();
    let mut review = workspace.decision_template(day).unwrap();
    review
        .sheet
        .record("ops", 2, Decision::Accepted, Some("case-1"))
        .unwrap();
    let (reply, sheet_pin) = review.sheet.export().unwrap();
    let (worklist, work_pin) = workspace
        .middleware_request(
            day,
            &review.audit_json,
            &reply,
            &sheet_pin,
            &workspace.records_audit(day, "ops").unwrap(),
        )
        .unwrap();
    let target = downgrade.then_some("basic");
    let dry = json!({
        "kind":"middleware_dry_run","version":1,"worklist_sha256":work_pin,
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"flow",
        "as_of":DAY,"complete":true,"effects":[{"user_id":"u1","grant_id":"rule-pro",
        "license":"pro","action":action,"target":target,"access_active":true,"admin":false}]
    })
    .to_string();
    let archive = workspace
        .archive_middleware_decisions(
            day,
            &review.audit_json,
            &reply,
            &sheet_pin,
            Simulation {
                worklist: &worklist,
                dry_run: dry.as_bytes(),
                dry_run_sha256: &pin(dry.as_bytes()),
            },
        )
        .unwrap();
    let route = json!({
        "kind":"middleware_route","version":1,"snapshot_sha256":archive.snapshot_sha256,
        "application":"custom","workspace":"ops","account":"orgA","authority_id":"flow",
        "grant_id":"rule-pro","license":"pro","action":action,"target":target,
        "target_grant_id":downgrade.then_some("rule-basic"),"dedicated":true,"preserves_access":true
    });
    let raw = route.to_string();
    let inputs = SubmissionInputs {
        profile: "ops",
        audit_json: &review.audit_json,
        decisions: &reply,
        worklist: &worklist,
        dry_run: dry.as_bytes(),
        snapshot: &archive.snapshot_json,
        snapshot_sha256: &archive.snapshot_sha256,
        route: raw.as_bytes(),
        route_sha256: &pin(raw.as_bytes()),
        hold_figma: false,
    };
    let key = pin(br#"["seatwise-middleware-v1","2026-12-20","custom","orgA","u1","pro"]"#);
    let submission = serde_json::to_vec_pretty(&json!({
        "kind":"middleware_submission","version":1,"request_id":key,"as_of":DAY,"user_id":"u1",
        "worklist_sha256":work_pin,"route_sha256":inputs.route_sha256,"route":route,
        "requires_receiver_approval":true
    }))
    .unwrap();
    let (_, approval) = workspace.preview_submission(day, &inputs).unwrap();
    run(
        &workspace,
        &inputs,
        &submission,
        Workflow::new(approval, downgrade),
    );
}

struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("seatwise-receiver-{}-{label}", std::process::id()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        }
        #[cfg(not(unix))]
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn journal(&self) -> Vec<u8> {
        let mut entries = fs::read_dir(&self.0).unwrap();
        let file = entries.next().unwrap().unwrap().path();
        assert!(entries.next().is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        fs::read(file).unwrap()
    }

    fn events(&self) -> Vec<Value> {
        self.journal()
            .split(|&byte| byte == b'\n')
            .filter(|s| !s.is_empty())
            .map(|s| serde_json::from_slice(s).unwrap())
            .collect()
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn receiver_applies_once_and_journals_independent_evidence_including_the_last_release() {
    for action in ["downgrade", "unassign", "remove_addon"] {
        fixture(action, |ws, inputs, submission, mut host| {
            let dir = PrivateDir::new(action);
            let before = host.state();
            let outcome =
                execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0)).unwrap();
            assert_eq!(host.writes, 1);
            assert!(!host.pro);
            assert_eq!(host.rule, if action == "downgrade" { BASIC } else { "" });
            let events = dir.events();
            assert_eq!(events.len(), 2);
            assert_eq!(events[0]["event"], "started");
            assert_eq!(events[0]["attempt"]["grants_sha256"], pin(&before.grants));
            assert_eq!(events[1]["event"], "verified");
            assert_eq!(events[1]["grants_sha256"], pin(&host.state().grants));
            assert_eq!(
                events[1]["receipt_json"].as_str().unwrap().as_bytes(),
                outcome.receipt
            );
            assert_eq!(pin(&outcome.receipt), outcome.receipt_sha256);
            assert_eq!(
                serde_json::from_slice::<Value>(&outcome.receipt).unwrap()["version"],
                6
            );
            let replay = seatwise::apps::verification::Replay::parse_pinned(
                inputs.snapshot,
                inputs.snapshot_sha256,
                inputs.worklist,
                &outcome.receipt,
                &outcome.receipt_sha256,
                "2027-03-19".parse().unwrap(),
            )
            .unwrap();
            let after = host.state();
            let check = |journal: &[u8], grants: &[u8]| {
                replay.check_receiver(
                    &after.access,
                    &host.observed_workflow,
                    &outcome.workflow_sha256,
                    inputs.route,
                    inputs.route_sha256,
                    ReceiverJournal {
                        journal,
                        journal_sha256: &pin(journal),
                        before_app: &before.access,
                        before_grants: &before.grants,
                        after_grants: grants,
                    },
                )
            };
            let mut log = dir.journal();
            assert!(check(&log, &after.grants).unwrap().exact_match());
            assert!(check(&log, &before.grants).is_err());
            log.push(b'\n');
            assert!(check(&log, &after.grants).is_err());
            log.truncate(log.iter().position(|&byte| byte == b'\n').unwrap() + 1);
            assert!(check(&log, &after.grants).is_err());
            let mut restored = Workflow::new(pin(submission), action == "downgrade");
            assert!(matches!(
                execute(
                    ws,
                    inputs,
                    submission,
                    &mut restored,
                    &mut LocalJournal(&dir.0)
                ),
                Err(Error::Reservation)
            ));
            assert_eq!(restored.writes, 0);
            assert_eq!(dir.events(), events);
        });
    }
}

#[test]
fn receiver_refuses_approval_and_precondition_drift_before_reserving() {
    fixture("downgrade", |ws, inputs, submission, mut host| {
        let dir = PrivateDir::new("blocked");
        let mut journal = LocalJournal(&dir.0);
        for fault in [
            "expired",
            "before-read",
            "identity",
            "missing",
            "protected-before",
            "destination",
            "dependency-before",
        ] {
            host.fault = fault;
            assert!(
                matches!(
                    execute(ws, inputs, submission, &mut host, &mut journal),
                    Err(Error::Blocked(_))
                ),
                "{fault}"
            );
        }
        host.fault = "";
        for altered in [
            SubmissionInputs {
                dry_run: b"{}",
                ..*inputs
            },
            SubmissionInputs {
                decisions: b"{}",
                ..*inputs
            },
            SubmissionInputs {
                snapshot: b"{}",
                ..*inputs
            },
            SubmissionInputs {
                route: b"{}",
                ..*inputs
            },
        ] {
            assert!(matches!(
                execute(ws, &altered, submission, &mut host, &mut journal),
                Err(Error::Blocked(_))
            ));
        }
        assert!(matches!(
            execute(ws, inputs, b"{}", &mut host, &mut journal),
            Err(Error::Blocked(_))
        ));
        for approval in [None, Some("a".repeat(64))] {
            host.approval = approval;
            assert!(matches!(
                execute(ws, inputs, submission, &mut host, &mut journal),
                Err(Error::Blocked(_))
            ));
        }
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
        assert_eq!(host.writes, 0);
    });
}

#[test]
fn receiver_needs_a_priced_preview_even_when_the_sender_can_queue() {
    review("unassign", false, |ws, inputs, submission, mut host| {
        let dir = PrivateDir::new("unpriced");
        let result = execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0));
        assert!(matches!(result, Err(Error::Blocked(reason)) if reason.contains("priced")));
        assert_eq!(host.writes, 0);
        assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
    });
}

#[test]
fn receiver_never_converts_an_uncertain_write_or_partial_sync_into_success() {
    for fault in [
        "timeout",
        "not-synced",
        "wrong-rule",
        "disabled",
        "admin",
        "access-lost",
        "protected-after",
        "unavailable",
        "workflow-read",
        "wrong-receipt",
        "still-assigned",
        "midnight",
        "duplicate",
        "dependency-after",
        "stale-dependency",
        "empty-file",
    ] {
        fixture(
            if fault == "empty-file" {
                "unassign"
            } else {
                "downgrade"
            },
            |ws, inputs, submission, mut host| {
                let dir = PrivateDir::new(fault);
                host.fault = fault;
                let error = execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0))
                    .err()
                    .unwrap();
                let (expected, event) = if fault == "timeout" {
                    (Error::Uncertain, "uncertain")
                } else {
                    (Error::Unverified, "unverified")
                };
                assert_eq!(error, expected, "{fault}");
                assert_eq!(host.writes, 1);
                assert_eq!(dir.events()[1]["event"], event);
            },
        );
    }
}

#[test]
fn receiver_workers_share_one_reservation_even_for_different_approved_actions() {
    let dir = PrivateDir::new("concurrent");
    let barrier = std::sync::Barrier::new(2);
    let submit = |action| {
        let mut writes = 0;
        fixture(action, |ws, inputs, submission, mut host| {
            barrier.wait();
            let result = execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0));
            assert!(matches!(result, Ok(_) | Err(Error::Reservation)));
            writes = host.writes;
        });
        writes
    };
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| submit("unassign"));
        let other = submit("remove_addon");
        assert_eq!(worker.join().unwrap() + other, 1);
    });
    assert_eq!(dir.events()[1]["event"], "verified");
}

#[cfg(unix)]
#[test]
fn local_journal_rejects_shared_and_symlinked_directories() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = PrivateDir::new("permissions");
    let link = dir.0.join("alias");
    symlink(&dir.0, &link).unwrap();
    fixture("unassign", |ws, inputs, submission, mut host| {
        assert!(matches!(
            execute(
                ws,
                inputs,
                submission,
                &mut host,
                &mut LocalJournal(&link.join("."))
            ),
            Err(Error::Reservation)
        ));
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o750)).unwrap();
        assert!(matches!(
            execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0)),
            Err(Error::Reservation)
        ));
        assert_eq!(host.writes, 0);
    });
}

#[test]
fn receiver_expiry_after_reservation_is_journaled_without_a_write() {
    fixture("unassign", |ws, inputs, submission, mut host| {
        let dir = PrivateDir::new("expire-on-start");
        let value: Value = serde_json::from_slice(submission).unwrap();
        let id = value["request_id"].as_str().unwrap();
        host.expire_on_start = Some(dir.0.join(format!("workflow-{id}.jsonl")));
        assert!(matches!(
            execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0)),
            Err(Error::Expired)
        ));
        assert_eq!(host.writes, 0);
        assert_eq!(dir.events()[1]["event"], "expired");
    });
}

#[test]
fn receiver_restart_cannot_resubmit_an_interrupted_attempt() {
    fixture("downgrade", |ws, inputs, submission, mut host| {
        let dir = PrivateDir::new("interrupted");
        host.fault = "interrupted";
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0))
        }));
        assert!(crash.is_err());
        assert_eq!(host.writes, 1);
        assert_eq!(dir.events().len(), 1);
        assert_eq!(dir.events()[0]["event"], "started");
        host.fault = "";
        assert!(matches!(
            execute(ws, inputs, submission, &mut host, &mut LocalJournal(&dir.0)),
            Err(Error::Reservation)
        ));
        assert_eq!(host.writes, 1);
    });
}

#[test]
fn receiver_storage_faults_block_the_write_or_withhold_success() {
    struct BrokenJournal(bool);
    impl Journal for BrokenJournal {
        type Entry = ();
        type Fault = ();
        fn start(&mut self, _: &Attempt) -> Result<(), ()> {
            self.0.then_some(()).ok_or(())
        }
        fn finish(&mut self, _: (), result: &Result<Verified, Error>) -> Result<(), ()> {
            assert!(result.is_ok());
            Err(())
        }
    }
    fixture("downgrade", |ws, inputs, submission, mut host| {
        assert!(matches!(
            execute(ws, inputs, submission, &mut host, &mut BrokenJournal(false)),
            Err(Error::Reservation)
        ));
        assert_eq!(host.writes, 0);
        assert!(matches!(
            execute(ws, inputs, submission, &mut host, &mut BrokenJournal(true)),
            Err(Error::Journal)
        ));
        assert_eq!(host.writes, 1);
    });
}
