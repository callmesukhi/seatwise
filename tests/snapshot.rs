//! Replay a frozen synthetic CLI exchange without CLI features or a workspace.

use std::collections::BTreeMap;

use seatwise::apps::verification::{Coverage, Snapshot};

// Original `review --app ops --record 2` and `snapshot --app ops` bytes.
// Never regenerate these with the parser under test on catalog revisions.
const WORKLIST: &[u8] = br#"{
  "application_guidance": "Manual review only. Configure entitlement rules before proposing changes.",
  "checks": [
    "Obtain approval. Recheck stable identity, current license, ownership, protections, billing and dependencies. Stop on drift.",
    "Snapshot grants and prepare recovery. Review data retention, ownership transfer and continuity before any access loss.",
    "For a downgrade establish and verify the destination first. Never delete accounts or disable an organization identity.",
    "Verify effective access and billing after synchronization. Record the outcome; reconcile before retrying."
  ],
  "items": [
    {
      "access_loss_review": false,
      "action": "unassign",
      "classification": "inactive",
      "grant": null,
      "kind": "mapped",
      "license": "paid",
      "owner": "direct",
      "reason": "all configured activity outside window",
      "record": 2,
      "route": "Confirm no upstream authority. Review the assignment in the application admin console.",
      "target": null
    }
  ],
  "kind": "manual_review_only",
  "plan": "unknown",
  "profile": "ops",
  "review_id": "6def3877223c39e583c55ec775e11c4e2df3c666137b4301d052dc8aeb1ded2c",
  "selected_scenario": {
    "activity_gaps": false,
    "application": "custom",
    "as_of": "2026-12-31",
    "audited": 2,
    "billing": null,
    "changes": 1,
    "excluded": 0,
    "keeps": 1,
    "limitation": null,
    "opportunities": {
      "inactive": 1,
      "overlicensed": null,
      "underutilized": 0
    },
    "quarantined": 0,
    "reviews": 0,
    "workspace": "ops"
  },
  "version": 2
}"#;
const BEFORE: &[u8] = concat!(
    r#"{"kind":"manual_assignment_snapshot","version":1,"captured_on":"2026-12-31","#,
    r#""worklist_sha256":"0c586d653029a79c30547ce554e5cba76db58d64beba101ae479da656c1a23a2","#,
    r#""all":false,"profiles":{"ops":{"review_id":"6def3877223c39e583c55ec775e11c4e2df3c666137b4301d052dc8aeb1ded2c","#,
    r#""inventory_date":"2026-12-31","baseline":{"application":"custom","workspace":"ops","account":null,"users":{"#,
    r#""first":{"email_sha256":"1ab5a40b36ac9ed4997413438142abbd35ae1438e052e93984a8de3a044bd95a","#,
    r#""assignments":[{"record":2,"license":"paid","action":"unassign","target":null}]},"#,
    r#""second":{"email_sha256":"13c78eca2833c70c6844f23dac40d82709b8c4fc63a4b233cc1bb23bebcbc8e2","#,
    r#""assignments":[{"record":3,"license":"paid","action":null,"target":null}]}}}}}}"#,
).as_bytes();
const PIN: &str = "5bae11496851356b638ffe059db9ce49371284686bc51caa30bbdf28b11cb73f";
const EFFECTIVE: &[u8] =
    b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
    custom,ops,,2026-12-31,first,lee@example.com,paid,false,true,false\n\
    custom,ops,,2026-12-31,second,jo@example.com,paid,false,true,false\n";

#[test]
fn offline_replay_reports_the_unintended_loss_without_disclosing_identities() {
    let day = "2026-12-31".parse().unwrap();
    let snapshot = Snapshot::parse_pinned(
        BEFORE,
        &PIN.to_ascii_uppercase(),
        WORKLIST,
        Some("ops"),
        day,
        day.tomorrow().unwrap(),
    )
    .unwrap();
    assert!(snapshot.profiles().eq(["ops"]));
    let whole = Coverage::WholeInventory;
    let templates = snapshot.templates(whole).unwrap();
    let blank = std::str::from_utf8(&templates["ops"]).unwrap();
    assert!(blank.contains(",second,,paid,,,") && !blank.contains('@'));
    let mut evidence = BTreeMap::from([("ops", EFFECTIVE)]);
    assert!(snapshot.compare(&evidence, Coverage::Selection).is_err());
    let comparison = snapshot.compare(&evidence, whole).unwrap();
    assert_eq!((comparison.matched, comparison.needs_review), (1, 1));
    let receipt = comparison.receipt;
    assert_eq!(receipt["version"], 3);
    assert_eq!(receipt["snapshot_sha256"], PIN);
    assert_eq!(receipt["records"]["2"], "matches");
    assert_eq!(receipt["records"]["3"], "differs");
    assert_eq!(receipt["selected_records"].to_string(), "[2]");
    let text = receipt.to_string();
    assert!(!text.contains('@') && !text.contains("first") && !text.contains("second"));
    evidence.insert("other", EFFECTIVE);
    assert!(snapshot.compare(&evidence, whole).is_err());
    evidence.clear();
    assert!(snapshot.compare(&evidence, whole).is_err());
}

#[test]
fn offline_replay_rejects_substitution_and_impossible_observation_dates() {
    let day = "2026-12-31".parse().unwrap();
    let one = Some("ops");
    let parse = |pin: &str, work: &[u8], profile, as_of, now| {
        Snapshot::parse_pinned(BEFORE, pin, work, profile, as_of, now)
    };
    assert!(parse(&"a".repeat(64), WORKLIST, one, day, day).is_err());
    assert!(parse(PIN, WORKLIST, None, day, day).is_err());
    assert!(parse(PIN, WORKLIST, Some("west"), day, day).is_err());
    let other = std::str::from_utf8(WORKLIST)
        .unwrap()
        .replace("direct", "manual");
    assert!(parse(PIN, other.as_bytes(), one, day, day).is_err());
    let next = day.tomorrow().unwrap();
    assert!(parse(PIN, WORKLIST, one, day.yesterday().unwrap(), day).is_err());
    assert!(parse(PIN, WORKLIST, one, next, day).is_err());
    assert!(parse(PIN, WORKLIST, one, day, next.tomorrow().unwrap()).is_err());
}
