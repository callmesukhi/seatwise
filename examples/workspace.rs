//! A host supplies the complete snapshot. No CLI features or external parsers.

#![forbid(unsafe_code)]

use seatwise::{
    Seat,
    apps::{
        ConnectorInput, SourceKind,
        contracts::invoices,
        evidence::{Classification, Owner},
        grants::Blocker,
        portfolio::{
            FollowUp, History, Proposal, Schedule, Workspace,
            decisions::{Decision, DecisionSheet},
        },
        verification::{Coverage, Snapshot},
    },
};

fn check_connector() -> Result<(), Box<dyn std::error::Error>> {
    let profile = (
        "seatwise.d/workshop.toml",
        include_bytes!("connector.toml").as_slice(),
    );
    let settings = Workspace::from_files([profile])?;
    let day = "2026-01-31".parse()?;
    let collector = settings
        .sources("workshop")?
        .into_iter()
        .find(|s| s.kind == SourceKind::Collector)
        .ok_or("missing collector")?;
    let signals = include_str!("connector.signals.csv");
    let columns = collector
        .collector_columns
        .ok_or("missing collector columns")?;
    assert_eq!(signals.lines().next().unwrap(), columns.join(","));
    let grants = include_str!("connector.grants.csv");
    let comparison = settings.compare_connector(
        "workshop",
        ConnectorInput::BoundFlat,
        include_bytes!("connector.roster.csv"),
        grants.as_bytes(),
        grants.replace("assignment-3", "replacement-3").as_bytes(),
        day,
    )?;
    assert!(!comparison.matches());
    let inputs = settings.grant_inputs("workshop")?;
    assert_eq!(inputs[0].key, "bound-flat");
    assert_eq!(grants.lines().next().unwrap(), inputs[0].columns.join(","));
    let join = |report: &str| {
        settings.import_report(
            "workshop",
            collector.kind,
            include_bytes!("connector.roster.csv"),
            report.as_bytes(),
            day,
            120,
        )
    };
    assert!(join(&signals.replace("app-9", "other")).is_err());
    let joined = join(signals)?;
    let with_grants = |bytes| {
        Workspace::from_files([
            profile,
            ("joined.csv", joined.as_slice()),
            ("examples/connector.grants.csv", bytes),
        ])
    };
    let snapshot = with_grants(grants.as_bytes())?;
    assert!(snapshot.ownership(day)?.mapped_reconciled());
    let strict = Schedule {
        require_ownership: true,
        ..Schedule::default()
    };
    let pin = snapshot
        .check_schedule_with_pin(day, strict, None)?
        .mapped_pin
        .ok_or("unidentified workshop assignments")?;
    assert!(
        snapshot
            .run_schedule_with_pin(day, strict, &pin)?
            .needs_attention
    );
    let ownership = snapshot
        .check_schedule_with_ownership_pin(day, strict, None)?
        .ownership_pin
        .ok_or("missing workshop grant bindings")?;
    let replaced = grants.replace("group-pro", "other-group");
    let rerouted = with_grants(replaced.as_bytes())?;
    assert!(rerouted.run_schedule_with_pin(day, strict, &pin).is_ok());
    assert!(
        rerouted
            .run_schedule_with_ownership_pin(day, strict, &ownership)
            .is_err()
    );
    let review = snapshot.review(day)?;
    assert!(matches!(
        review.proposals["workshop"].as_slice(),
        [Proposal::Mapped {
            record: 2,
            owner: Owner::Okta,
            classification: Classification::Underutilized,
            ..
        }]
    ));

    // Simulate separate operators exchanging the files and independently
    // communicating their pins. Neither operator is authorizing a write.
    let request = snapshot.decision_template(day)?;
    let (pending, request_pin) = request.sheet.export()?;
    let mut sheet = DecisionSheet::parse_pinned(&pending, &request_pin)?;
    sheet.record("workshop", 2, Decision::Accepted, Some("review-42"))?;
    let (reply, response_pin) = sheet.export()?;
    let returned = DecisionSheet::parse_pinned(&reply, &response_pin)?;
    let counts = request.sheet.check_response(&returned)?;
    assert_eq!((counts.accepted, counts.pending), (1, 0));
    let archive =
        snapshot.archive_decisions(day, &request.audit_json, &reply, &response_pin, false)?;
    let replay = Snapshot::parse_pinned(
        &archive.snapshot_json,
        &archive.snapshot_sha256,
        &archive.worklist_json,
        None,
        day,
        day,
    )?;
    // Independent observations: the downgrade matched, but a protected
    // assignment was lost. The selection alone cannot show that discrepancy.
    let observed =
        b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,workshop,demo-team,2026-01-31,app-7,kit@example.com,pro,false,true,false\n\
        custom,workshop,demo-team,2026-01-31,app-7,kit@example.com,basic,true,true,false\n\
        custom,workshop,demo-team,2026-01-31,app-2,ren@example.com,pro,true,true,false\n\
        custom,workshop,demo-team,2026-01-31,app-9,tay@example.com,pro,false,true,false\n\
        custom,workshop,demo-team,2026-01-31,app-3,sol@example.com,pro,true,true,false\n";
    let evidence = std::collections::BTreeMap::from([("workshop", observed.as_slice())]);
    let receipt = replay.compare(&evidence, Coverage::WholeInventory)?;
    assert_eq!((receipt.matched, receipt.needs_review), (3, 1));
    assert_eq!(
        receipt.receipt["profiles"]["workshop"]["records"]["4"],
        "differs"
    );

    // An Okta assignment cannot be sent to a workflow even with an acceptance.
    let records = snapshot.records_audit(day, "workshop")?;
    assert!(
        snapshot
            .middleware_request(day, &request.audit_json, &reply, &response_pin, &records)
            .is_err()
    );

    // A separate fictional deployment uses a workflow for this assignment.
    // Its change of authority requires a new audit and a new review.
    let workflow_grants = grants.replace(
        "okta,group,demo-idp,group-pro",
        "middleware,middleware,demo-flow,rule-pro",
    );
    let workflow = with_grants(workflow_grants.as_bytes())?;
    let mut review = workflow.decision_template(day)?;
    review
        .sheet
        .record("workshop", 2, Decision::Accepted, Some("review-52"))?;
    let (accepted, pin) = review.sheet.export()?;
    let prepare =
        |audit: &[u8]| workflow.middleware_request(day, &review.audit_json, &accepted, &pin, audit);
    assert!(prepare(&records).is_err());
    let private_audit = workflow.records_audit(day, "workshop")?;
    let (worklist, _) = prepare(&private_audit)?;
    let request_text = std::str::from_utf8(&worklist)?;
    assert!(request_text.contains("rule-pro") && request_text.contains("app-7"));
    for omitted in ["@", "last_export", "review-52", "app-9"] {
        assert!(!request_text.contains(omitted));
    }

    // The same group also supplies an entitlement outside this portfolio.
    let shared = format!(
        "{}\n2026-01-31,custom,archive,demo-archive,x-7,kit@example.com,plus,okta,group,demo-idp,group-pro\n",
        grants.trim_end()
    );
    let changed = with_grants(shared.as_bytes())?;
    let comparison = changed.ownership(day)?;
    assert!(!comparison.mapped_reconciled());
    assert!(changed.run_schedule(day, strict).is_err());
    assert!(
        changed
            .archive_decisions(day, &request.audit_json, &reply, &response_pin, false)
            .is_err()
    );
    assert_eq!(
        comparison.checked["workshop"].counts.blocked[&Blocker::Shared],
        1
    );
    assert!(changed.review(day)?.proposals["workshop"].is_empty());
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    check_connector()?;
    let design = b"version=1\napplication='figma'\nworkspace='design'\n\
        config='seatwise.toml'\ninbox='exports'\n";
    let training_files: [(&str, &[u8]); 2] = [
        ("seatwise.d/training.toml", include_bytes!("custom.toml")),
        (
            "examples/licenses.sample.csv",
            include_bytes!("licenses.sample.csv"),
        ),
    ];
    let design_files = [
        ("seatwise.d/design.toml", design.as_slice()),
        ("seatwise.toml", include_bytes!("seatwise.toml")),
        (
            "exports/people-2026-12-20.csv",
            include_bytes!("people.sample.csv"),
        ),
    ];
    let workspace = Workspace::from_files(design_files.into_iter().chain(training_files))?;
    let today = "2026-12-20".parse()?;
    assert!(workspace.grant_inputs("training")?.is_empty());

    let scheduled = workspace.scheduled(today)?;
    assert!(scheduled.needs_attention);
    let next_day = today.tomorrow()?;
    let mut history = History::new(next_day);
    history.add(&scheduled.summary_json)?;
    let check = workspace.check_scheduled_counts(next_day, Some(today), &history)?;
    if !check.ready() {
        return Err("check subscription changes and audit inputs before scheduling".into());
    }
    let next = workspace.scheduled_with_counts(next_day, Some(today), &history)?;
    assert_eq!(check.scheduled_attention, Ok(next.needs_attention));
    history.add(&next.summary_json)?;
    let trend = history.trends().next().ok_or("missing comparison")?;
    assert_eq!((trend.unchanged_dates, trend.proposals_delta), (2, 0));
    let grouped = history.application_history()?;
    assert_eq!(grouped.trends[0].applications["custom"].unchanged_dates, 1);
    let stock = grouped.trends[0].applications["custom"]
        .prepaid
        .as_ref()
        .ok_or("missing stock comparison")?;
    assert_eq!((stock.reclaimable, stock.additional_needed), (0, 0));
    assert!(grouped.trends[0].applications["figma"].prepaid.is_none());
    assert!(
        grouped.trends[0].applications["figma"]
            .currencies
            .is_empty()
    );
    let review = workspace.review(today)?;
    let report = review.portfolio;
    let (_, totals) = history.runs().next().ok_or("missing scheduled report")?;
    assert_eq!(*totals, report.totals);
    assert_eq!((report.totals.audited, report.totals.changes), (17, 5));
    let overview = report.by_application()?;
    let historical = history.by_application(today)?;
    assert_eq!(overview.applications["figma"].without_estimate, 1);
    assert_eq!(
        overview.applications["custom"].currencies,
        historical.applications["custom"].currencies
    );
    let follow_ups = workspace.follow_ups(today)?;
    assert_eq!(follow_ups.portfolio.totals, report.totals);
    assert_eq!(follow_ups.cases["design"].len(), 4);
    assert!(matches!(
        follow_ups.cases["training"].as_slice(),
        [FollowUp::Mapped { record: 4, unresolved_activity, .. }]
            if unresolved_activity[0].csv_column == Some(6)
    ));
    // Choose two specific proposals from this synthetic snapshot, not row offsets.
    let training = review.proposals["training"]
        .iter()
        .find(|p| {
            matches!(
                p,
                Proposal::Mapped {
                    classification: Classification::Inactive,
                    access_loss_review: false,
                    ..
                }
            )
        })
        .ok_or("no inactive training proposal")?;
    let design = review.proposals["design"]
        .iter()
        .find(|p| {
            matches!(
                p,
                Proposal::Figma {
                    current: Seat::Full,
                    target: Seat::View,
                    ..
                }
            )
        })
        .ok_or("no Full to View proposal")?;
    let preview = workspace.preview(
        today,
        &[
            ("training", &[training.record()]),
            ("design", &[design.record()]),
        ],
    )?;
    assert_eq!(
        (preview.totals.changes, preview.totals.without_estimate),
        (2, 1)
    );
    let usd = &preview.totals.currencies["USD"];
    assert_eq!(usd.current_monthly_cents, 10900);
    assert_eq!(usd.renewal_annual_savings_cents, 43200);

    // Bind both subscriptions, but only share training proposals for review.
    let request = workspace.decision_template_holding_figma(today)?;
    let mut reply = DecisionSheet::parse(&request.sheet.to_json()?)?;
    assert!(
        reply
            .items()
            .iter()
            .all(|i| i.proposal.profile == "training")
    );
    reply.record(
        "training",
        training.record(),
        Decision::Accepted,
        Some("review-42"),
    )?;
    let selected = workspace.preview_decisions(today, &request.audit_json, &reply, false)?;
    assert_eq!((selected.totals.audited, selected.totals.changes), (17, 1));
    assert_eq!(selected.totals.currencies["USD"], *usd);
    let forecast = workspace.decision_forecast(today, &request.audit_json, &reply, false)?;
    let accepted = forecast.renewal_outlook(90)?;
    assert_eq!(accepted.undated.without_estimate, 1);
    assert_eq!(
        accepted.later.currencies["USD"].renewal_annual_savings_cents,
        43200
    );

    let dates = workspace.renewals(today, None)?;
    assert_eq!(dates.missing, ["design"]);
    assert_eq!(dates.notices[0].notice_deadline, "2027-11-02");
    let outlook = history.renewal_outlook(today, 90)?;
    assert_eq!(outlook.in_window.contracts, 0);
    assert_eq!(outlook.undated.without_estimate, 1);
    assert_eq!(
        outlook.later.currencies["USD"].renewal_annual_savings_cents,
        37800
    );
    let paid = b"application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
        custom,sample,2026-11,USD,10900,10900,true\n";
    let invoices = invoices::reconcile(&workspace.billing_scope()?, paid.as_slice(), today, None)?;
    let november = &invoices.months["2026-11"]["USD"];
    let confirmed = november.amounts.as_ref().ok_or("no confirmed invoices")?;
    assert_eq!(confirmed.realized_savings_cents, 0);
    println!(
        "{} proposals, {} selected, {} unpriced subscription. Confirmed November savings: {} USD cents.",
        report.totals.changes,
        preview.totals.changes,
        preview.totals.without_estimate,
        confirmed.realized_savings_cents
    );
    Ok(())
}
