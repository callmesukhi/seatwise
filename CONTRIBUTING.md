# Contributing to Seatwise

Thanks for your interest in Seatwise. The project is in early development, so please open an issue to discuss larger changes before you start on them.

## Development setup

You need [Rust](https://www.rust-lang.org/tools/install) 1.85 or later (the `rust-version` in `Cargo.toml`). Linux CLI builds also need `pkg-config` and OpenSSL development headers. The offline library doesn't require them.

Before you open a pull request, run the same checks as CI:

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo clippy --locked --no-default-features --all-targets -- -D warnings
cargo test --locked --no-default-features
cargo deny check   # optional locally; install with `cargo install cargo-deny --locked`
```

See [installation](docs/install.md) for platform prerequisites. Run the [first audit](docs/first-audit.md#try-the-sample) after changing CLI behavior or examples. Keep the documented commands and expected results in sync.

### Use the audit library

Seatwise isn't published on crates.io. To embed the offline engine from a neighboring checkout without the terminal, OS credential manager, live HTTP clients or workbook exporter, disable the default `cli` feature:

```toml
[dependencies]
seatwise = { path = "../seatwise", default-features = false }
```

Build with `cargo build --locked --no-default-features` in the Seatwise checkout. The default build still includes the CLI. Cargo combines features across dependents, so check `cargo tree -e features -i seatwise` in the consuming project if another dependency might enable `cli`. Discovery still describes compatible CLI readers. `Scope::evaluate` can check their saved output without connecting to a vendor.

To use existing settings, run `cargo run --locked --no-default-features --example workspace`. The [standalone client](examples/workspace.rs) depends only on Seatwise. CI runs it in a separate Cargo workspace with [its own manifest](tests/offline/Cargo.toml), starting from a disposable copy of the reviewed lockfile. It checks mixed selections, mapped decision sheets, notices and confirmed payments without a terminal, keychain, HTTP client or separate TOML parser.

Pass `(&str, &[u8])` pairs to `seatwise::apps::portfolio::Workspace::from_files`. Use unique relative paths from the working directory, including `seatwise.d/KEY.toml` and `seatwise.d/agreements/ID.toml`. Supply a trusted, complete snapshot, not just the profiles you want to change. Names only select supplied bytes; no filesystem lookup, parent traversal or absolute path resolution occurs. `profiles()` returns local keys and private declared scopes. `sources(key)` includes the saved mapping's ownership and linked-ID requirements.

For a mapped profile, `workspace.grant_inputs(key)` describes the configured `grants-v1` files without opening them. For [file imports](docs/applications.md#external-activity-collectors), select `SourceKind::Collector`, `SourceKind::BoundCollector` or `SourceKind::Native` from `sources(key)`. `collector_columns` is the exact header for that collector version. Use a CSV writer for arbitrary field names and values. `workspace.import_report(key, kind, roster, report, date, period)?` performs the same checks as `app import --check-only` and returns private CSV bytes. Validate the actual UTC export day and coverage yourself. Substitute the bytes in a new snapshot before auditing; the original stays unchanged.

For [`signals-v2`](docs/applications.md#bind-activity-to-the-tier-mapping), `let (bytes, pin) = workspace.collector_spec(key)?;` returns the same private JSON and SHA-256 as `app check KEY --collector-spec`. Without saved profiles use `Scope::collector_spec`, `Scope::bound_template` and `Scope::import_bound`. Keep the exact specification bytes stable across hosts: recursively sorted JSON keys, two-space indentation, LF, no final newline. The independent consumer pins the workshop specification and checks that a premium-to-bundled remap blocks a later scheduled audit. Don't regenerate that expectation from the implementation.

`Policy::collector_spec_sha256` optionally requires a [reviewed mapping](docs/applications.md#require-a-reviewed-mapping). With a pin, only `SourceKind::BoundCollector` is offered. Keep preliminary roster inspection inside the join separate from final inventory checks: a roster without activity is valid input to `bound_template` but must never be audited as the pinned inventory.

For [Google Workspace events](docs/applications.md#add-google-workspace-service-events), `Source::google_service_events` lists the optional output columns. Use `import_report` with `NativeReport::GoogleWorkspace` and the minimized `service_events` in the licensing JSON. Keep these positive observations separate from independent coverage. For comparison, include an array on both sides, even if empty.

For [Microsoft 365 suite activity](docs/applications.md#join-microsoft-365-service-activity), use `workspace.import_microsoft_suite(key, roster, licenses, usage, date, period)?` when the native source's `graph_usage_periods` includes the actual report period. The two reports must cover the same tenant and UTC day. Keep all five activity columns and verify `last_other_use` separately. Use `import_report` instead for licensing JSON alone.

For a standalone [JetBrains License Vault pool](docs/applications.md#jetbrains-license-vault-cloud), use `seatwise::apps::jetbrains::analyze(csv, license, from..=through, exported_at, now)?` with `jiff::civil::Date` bounds and `jiff::Timestamp` instants. Pass `Some(actual_export_time)` for open sessions. Keep aggregate usage separate from assignment and billing inputs.

`workspace.audit(today)` uses dated CSVs or the latest delivery from today or yesterday UTC. `workspace.review(today)` returns the same aggregates in `portfolio` and private `proposals` keyed by profile. Match `Proposal::Figma` or `Proposal::Mapped` to inspect the proposed movement, not raw evidence. Use `proposal.record()` only on this snapshot. `workspace.preview(today, &[("training", &[3])])` requires fresh evidence for **all** profiles and holds unselected profiles unchanged. Recreate the workspace after any input change. No result authorizes a change.

Use `workspace.follow_ups(today)?` for [manual investigations](docs/applications.md#investigate-manual-reviews) instead of proposals. The `portfolio` has the same totals; `cases` lists only reviews in original record order for each profile. Match `FollowUp::Figma` for minimized evidence gaps or `FollowUp::Mapped` for the reason and unresolved signals. Each `case.json()` matches a CLI follow-up record. Record and column numbers are one-based and private. Correct the source and audit again; never use a follow-up as a selection.

For an offline scheduled run, `let run = workspace.scheduled(today)?;` requires fresh inventories throughout. Save `run.summary_json` privately to a new file before reporting success. It matches `audit --all --scheduled` for the same inputs, date and build. `run.needs_attention` corresponds to exit 3 after a successful save, including overdue notices, deadlines within 90 days and shared invoices without an estimate. An error is not an empty run.

Use `workspace.scheduled_for(today, expected)?` for a batch that must match one export day (`--expect-date`). Supply the actual UTC run date as `today`. A mismatched fixed date or newest delivery fails the whole run, even when both dates are fresh.

For `--expect-scope` behavior, first add an independently checked complete portfolio summary to `History`. Require `history.compare_scope(workspace.profiles().map(|(_, scope)| scope))?.matches()` before scheduling that same workspace. `ScopeChange` counts missing and unexpected application/workspace pairs, not filenames, accounts or people. Empty history and duplicate pairs are errors.

For `--expect-scope SUMMARY --expect-counts`, use `workspace.check_scheduled_counts(today, expected, &history)?` followed by `workspace.scheduled_with_counts(today, expected, &history)?`. Use `None` for `expected` to allow either fresh day. Both compare scope and per-subscription counts against the most recent trusted **run date**, regardless of insertion order. Count equality doesn't prove identity or completeness. Don't automatically make each new report the reference.

To combine scheduling requirements, use `seatwise::apps::portfolio::Schedule { require_ownership: true, ..Default::default() }` with `workspace.check_schedule(today, options)?` and `workspace.run_schedule(today, options)?`. Set `expected_date`, `reference` and `expect_counts` on the same options as needed. The ownership guard checks the actual audit findings, including protected and unchanged assignments. It requires at least one mapped subscription. Figma remains separate.

For a stable mapped population, capture `workspace.check_schedule_with_pin(today, options, None)?.mapped_pin` only after independent review. Treat `None` as a blocker. On later snapshots, use `workspace.check_schedule_with_pin(today, options, Some(&pin))?` and `workspace.run_schedule_with_pin(today, options, &pin)?`. The latter must recheck the original trusted pin even after a successful preflight. [Assignment pins](docs/applications.md#check-all-scheduled-audit-inputs) exclude Figma and activity, and never enter history JSON.

To also detect grant changes, use `workspace.check_schedule_with_ownership_pin(today, options, None)?.ownership_pin` instead. Compare with `Some(&pin)` and pass the same trusted value to `workspace.run_schedule_with_ownership_pin(today, options, &pin)?`. This always requires reconciled directory or bound-flat grants. `CheckBlocker::GrantContinuity` can occur even when `mapped_reconciled` is true. The two pin types aren't interchangeable.

For [Figma continuity](docs/applications.md#check-figma-assignment-continuity) supply the saved directory and optional activity bytes to `Workspace` by their configured names. Capture `workspace.check_schedule_with_figma_pin(today, options, None, None)?.figma_pin`, then compare with `Some(&pin)` in the third argument. Use `workspace.run_schedule_with_figma_pin(today, options, &pin, None)?` for the job. For mixed checks, the last argument can instead be `Some(MappedPin::Ownership(Some(&grant_pin)))` on preflight and `Some(MappedPin::Ownership(&grant_pin))` on the job. Use `Assignments` instead for an assignment-only mapped guard. The offline compatibility test pins even an excluded guest and accepts a new date and changed activity.

For a full [readiness check](docs/applications.md#check-all-scheduled-audit-inputs), call `workspace.check_scheduled(today, Some(expected), Some(&history))?`. Either expectation can be `None`. Inspect `check.profiles` and `check.scope`, or use `check.json()` for the CLI schema. Only proceed on `check.ready()`, with the same snapshot, date and expectations. `check.scheduled_attention` distinguishes `Ok(false)` (clear), `Ok(true)` (ready with findings or notices) and `Err(CheckBlocker)` (blocked). The check returns no costs or assignment records.

Unlike the CLI, `Workspace::from_files` rejects malformed settings and invalid agreement bindings up front. The in-memory check inspects all deliveries first, then evaluates the complete portfolio. If a delivery or join fails, other fresh files stay `input_only`. Cross-subscription conflicts need not identify a single bad profile. Use `scheduled` or `scheduled_for` privately to diagnose a failed join. A check cannot guarantee a successful export.

Use `let mut history = seatwise::apps::portfolio::History::new(today);` and `history.add(&run.summary_json)?;` for each independently trusted [aggregate report](docs/applications.md#portfolio-audits). `history.runs()` yields dates and totals in date order. `history.subscriptions(date)` returns that day's local keys and summaries. Compare by application and workspace, not local filename. History checks consistency, not authenticity or realized savings. It does not read profiles, infer missing runs or reprice older invoices.

`history.trends()` compares [consecutive supplied runs](docs/applications.md#compare-portfolio-runs), later minus earlier. A currency with changed pricing coverage has a `None` entry, not a zero change. Keep the `unchanged_dates` and `older_dates` counts visible to distinguish run dates from inventory dates.

For [external review](docs/applications.md#record-external-review-decisions), `let request = workspace.decision_template(today)?;` requires a complete, fresh mapped workspace with at least one proposal. For a mixed workspace, `workspace.decision_template_holding_figma(today)?` keeps Figma in the audit but offers only mapped proposals. Keep `request.audit_json` private and byte-for-byte intact. It matches `audit --all --report-details proposals` for the same inputs, date, build and catalog. Send only the required sheet. Native Figma approvals remain separate.

An external reviewer can use `seatwise::apps::portfolio::decisions::{Decision, DecisionSheet}` without the CLI or roster. Use `DecisionSheet::parse_pinned(&bytes, expected_sha256)?` with the independently confirmed **sheet** digest. `audit_sha256()` identifies the original **audit**, not the sheet. Match `items()` to independent review cases. For example, `sheet.record("east", 2, Decision::Accepted, Some("review-42"))?` records one outcome. Return `sheet.to_json()?` privately to the operator. Pin the exact bytes exchanged: reformatting JSON changes its digest. `parse` alone checks format, not authenticity or eligibility.

Load the **current** inputs and call `workspace.preview_decisions(today, &request.audit_json, &reply, false)?` with the verified full response. This reconstructs the audit, checks every proposal in order and prices only accepted movements against all subscriptions. Both the audit and each inventory must still be fresh. Pass `true` only after separately reviewing accepted access loss. The result is a forecast, not approval, a worklist or evidence of execution.

For [per-team review](docs/applications.md#review-separate-subscriptions-privately), call `into_profile("east")` on a fresh pending template. On the operator side, start from the full template and call `merge_profile("east", response)` once per independently verified team. A mismatch leaves that profile untouched. Discard the batch on any error; never infer a team's authority from its reply.

For a [private comparison baseline](docs/applications.md#save-original-assignments), call `seatwise::apps::verification::Baseline::capture(&rows, scope)` after marking unselected proposals as kept. Include every original assignment. `template` and `compare` use the same identity, scope and coverage checks as the original-roster workflow. The host must independently bind the worklist, protect the exact serialized bytes and check dates and provenance before use. The baseline alone isn't a CLI snapshot or authorization.

For [externally reviewed selections](docs/applications.md#bind-a-snapshot-to-external-decisions), use `workspace.capture_decisions(today, &request.audit_json, &response_bytes, &trusted_sheet_sha256, false)?`. Supply the full response, not a single team's reply. This rechecks the exact audit and sheet and requires at least one acceptance. Pass `true` only after separate access-loss review. The returned `portfolio` includes all subscriptions, including unchanged Figma costs. `baselines` contains only selected profiles, each with **all** its original assignments and stable IDs. Keep `audit_sha256` and `sheet_sha256` with the private results. Unlike the CLI, this API doesn't read or validate a worklist. Match any external handoff independently before making changes.

To generate the CLI files instead, call `workspace.archive_decisions(today, &request.audit_json, &response_bytes, &trusted_sheet_sha256, false)?` with the same safeguards. It returns the forecast, `worklist_json` (minimized v2 manual bundle), `snapshot_json` (v2 assignment archive) and both SHA-256 digests. Both files come from the same accepted selection. Keep **both** private and preserve their exact bytes without overwriting earlier files. Store `snapshot_sha256` separately. The bundle omits identities, individual activity and decision references; the snapshot contains stable IDs and linkable email digests. Neither is approval or an executable plan. To compare independent observations, pass the files to `verify --all` or use `None` for `profile` below.

The [standalone example](examples/workspace.rs) uses `let (bytes, pin) = sheet.export()?;` to generate the CLI's pretty JSON and its digest on the sending side. Send the pin independently over a trusted channel. Never re-encode a received sheet to compute an expected pin. The compact `to_json()` encoding remains supported but has a different digest.

To [prepare a private workflow request](docs/applications.md#prepare-a-workflow-request-from-decisions), save `workspace.records_audit(today, "ops")?` separately. Inspect this profile's **complete** activity and ownership evidence before disclosing identifiers. Pass its exact bytes as `records` to `workspace.middleware_request(today, &request.audit_json, &response_bytes, &trusted_sheet_sha256, &records)?`. This returns the private v1 request bytes and SHA-256, not a snapshot. Recheck the forecast, protect the files, and share only the request with the authorized simulation operator. The [standalone example](examples/workspace.rs) shows why archived records from another authority don't qualify.

For a [decision-bound middleware snapshot](docs/applications.md#check-a-simulation-against-external-decisions), supply `seatwise::apps::middleware::Simulation { worklist, dry_run, dry_run_sha256 }` to `workspace.archive_middleware_decisions(today, &request.audit_json, &response_bytes, &trusted_sheet_sha256, simulation)?`. Use the original private request and today's complete simulation, not a receipt. Verify both pins independently. The workspace rebuilds the request from **all** accepted decisions before returning its exact bytes and a v2 snapshot. No access loss or second workflow qualifies. Use `Some("ops")` for a request for `ops` when replaying the snapshot.

Before [submitting to local middleware](docs/applications.md#submit-a-request-to-local-middleware), an offline host can call `let (forecast, expected_sha256) = workspace.preview_submission(today, &inputs)?;`. Supply `seatwise::apps::middleware::SubmissionInputs` with the profile, full proposal audit, decisions, request, simulation, v2 snapshot and receiver route. Confirm the snapshot and route pins independently. Set `hold_figma` exactly when the workspace includes Figma. All inventories must be from today UTC, including held subscriptions. The forecast prices only the accepted proposal against the whole workspace. Compare the expected digest privately with the digest printed after interactive submission. This method neither returns a sendable file nor checks the outbox, authorizes a change or confirms delivery.

For an [offline reply check](docs/applications.md#check-a-reply-without-the-workspace), parse **both** pinned sheets and call `sent.check_response(&reply)?`. Only pending cases may change. `DecisionCounts` separates accepted cases with and without access loss. Compare `sent.counts().pending` with the returned `pending` count for progress. The frozen v1 exchange in `tests/snapshot.rs` must remain readable without CLI dependencies. Compatibility of a sheet or assignment pin does not make an old proposal audit current.

To replay an existing CLI snapshot without a workspace, use `seatwise::apps::verification::{Snapshot, Coverage}`. Call `Snapshot::parse_pinned(&snapshot_bytes, &trusted_snapshot_sha256, &worklist_bytes, profile, as_of, today)?`. Supply the original bytes without reformatting, `Some("ops")` for `--app ops` or `None` for `--all`, and the actual observation and current UTC dates. The observation must be from today or yesterday and cannot predate capture. This checks the saved binding, not current policy, authorization or the provenance of a digest.

Use `snapshot.templates(Coverage::Selection)?` for blank private CSVs. Pass `snapshot.compare(&observations, Coverage::WholeInventory)?` a `BTreeMap<&str, &[u8]>` with exactly the keys in `snapshot.profiles()` and independently collected effective observations. Keep `receipt` private. Treat `needs_review != 0` like CLI exit 3, not successful execution or savings. The [frozen offline example](tests/snapshot.rs) shows why: the selected change matches but a protected user lost a license. Middleware and decision-bound receipts retain their original review digests.

Save `comparison.export()?` as the exact receipt bytes and a separately retained digest. For a [historical replay](docs/applications.md#replay-a-historical-receipt), use `seatwise::apps::verification::Replay::parse_pinned(snapshot_bytes, snapshot_pin, worklist_bytes, receipt_bytes, receipt_pin, today)?` followed by `replay.check(&observations)?`. Only the second step reproduces the receipt. `Replay` returns grouped counts, never a `Snapshot` usable for backdated comparisons. Keep the earlier CLI receipt in `tests/snapshot.rs` independent of the current writer.

For [directory group verification](docs/applications.md#verify-a-directory-group-downgrade), call `workspace.archive_group_decisions(today, audit_json, response, sheet_pin, hold_figma)?`. Set the last argument exactly when Figma is included. Parse the pinned v3 snapshot with `profile = None`. Only `snapshot.group_review(today)?` is intended for the administrator, not the full snapshot. Use `snapshot.compare_groups(application_csv, directory_json)?` for the v7 whole-inventory receipt and `replay.check_groups(application_csv, directory_json)?` with the exact original bytes. Neither method permits a one-sided comparison.

For a whole-inventory v4 or v6 receipt, use `replay.check_with_middleware(original_csv, workflow_json, workflow_pin)?` instead of `check` to also compare [independent workflow grants](docs/applications.md#check-independent-middleware-grants). Use `WorkflowReplay::exact_match()` for the combined verdict. Keep `effective` and `middleware` counts separate. The frozen offline case exercises both a stale source and a replacement grant.

For [local middleware](docs/applications.md#submit-a-request-to-local-middleware), `seatwise::apps::middleware::SubmissionEvidence` takes the original worklist and route bytes, their independent pins and the trusted snapshot pin. `check(today, submission, submission_pin)?` returns the private request ID, not authority to execute. The ID is lowercase SHA-256 of compact UTF-8 JSON `["seatwise-middleware-v1",as_of,application,account,user_id,license]`. The v1 envelope uses sorted keys, two-space indentation, LF separators and no trailing newline. Keep the independent example in `tests/snapshot.rs` compatible. For a whole-inventory v6 receipt use `replay.check_with_route(original_csv, workflow_json, workflow_pin, route_json, route_pin)?` to require the exact receiver rule.

For [native provider logs](docs/approvals.md#check-an-archived-execution-receipt), call `seatwise::receipts::replay(snapshot_bytes, snapshot_pin, receipt_bytes, receipt_pin, today)?` for unbound v1 approvals. For v2 use `replay_with_plan(snapshot_bytes, snapshot_pin, receipt_bytes, receipt_pin, plan_bytes, plan_pin, today)?` in the same module. Supply independently recorded pins for the exact files. Inspect `state`, not just the counts: even all verified results can lack a terminal event. Never use an interrupted or stopped log as a retry queue.

For [whole-roster Figma evidence](docs/approvals.md#compare-independent-figma-exports), call `ReviewedBatch::parse_pinned` with the same arguments as `replay_with_plan`. Check `batch.summary().state` and `batch.compare(observations, now)?.needs_review()` separately. Pass the actual current instant and the four CSVs, manifest and independent pin in `seatwise::receipts::Observations`. The frozen offline case in `tests/snapshot.rs` detects a changed administrator seat despite the verified selected move.

For [independent upstream evidence](docs/approvals.md#check-independent-okta-or-entra-assignments), use `batch.compare_with_idp(observations, idp_bytes, idp_pin, now)?`. Its `needs_review()` covers both layers. `idp.excluded` covers only excluded proposals, not every unselected Figma user. Keep the independently encoded Entra fixture in `tests/snapshot.rs` independent of the parser: swapping only the app role must fail comparison despite matching group membership and Figma seat.

For [original decision checks](docs/approvals.md#reproduce-original-audit-decisions), pass `seatwise::receipts::PolicyInputs { config, people, directory, activity }` to `batch.replay_policy(inputs)?`. Inspect the returned `state` and `policy` separately from observations. The plan writer and reader share a recursively sorted effective-policy encoding. When updating `MAPPING_VERSION`, review the corresponding Okta example in `.github/scripts/package_candidate.py` against the new rules.

At collection, `batch.capture_observations(before, after, tenant_id, observed_at, now)?` takes two `Population` values with independent counts, the confirmed Figma tenant and the actual observation time in canonical UTC. Preserve `manifest` alongside the four original CSVs and `manifest_sha256` separately. Inspect `summary` even when capture succeeds. Replaying with a newly generated pin is not independent verification.

`renewals(today, within_days)` needs only profile and agreement settings. `billing_scope()` additionally reads supplied Figma policies, checks effective tenants and returns private inputs to `invoices::reconcile` and `invoices::Snapshot::capture`. Neither requires inventories. Use the actual UTC day, not a selected export date, for `today`.

Run `cargo run --locked --no-default-features --example audit` from the checkout to try the [Rust example](examples/audit.rs) on the bundled fictional data. It prints individual results. For your own data, pass a file or another `std::io::Read` to `seatwise::read_people`, inspect `people.quarantined()`, then call `seatwise::audit(&people, &config, export_date)`. Supply the UTC export date, not the run date. The library doesn't infer freshness from someone's last activity.

Use `seatwise::report::Report::audit(&people, &config, export_date, false)` for Figma inventory and optional billing. Only `report.summary` is serializable. Keep `report.records` private and request department labels only when needed. `Report::for_records` filters decisions by original CSV record number, not inventory: everyone else keeps their seat. Check `summary.limitation` before interpreting missing costs. A projection is not approval.

For one subscription or a mixed organization, call `seatwise::apps::portfolio::audit(&mapped, &figma)` with complete, independently dated CSVs. Start with `Mapped::new(scope, date, bytes, &policy)` and supply known `grants`, `required_by`, `contract`, `usage` and `agreement` inputs. Include all linked inventories, even across invoices, and every authority that could assign these subscriptions. `Figma` takes original People bytes and a validated `Config`. The result contains summaries, not individual findings, but workspace keys, commercial terms and small counts are still private.

Use `selected: None` to model all proposals on **that subscription**, `Some(&[])` to keep it unchanged, or `Some(&[3])` for a specific proposed record. Use the original CSV record numbers (header = 1), never positions in a filtered report. Explicit selections obey each policy and a combined limit of 500. `report::Summary::for_selection` offers the same behavior for Figma alone. Unlike `Report::for_records`, these scenarios keep unselected proposals in the keep count and preserve manual reviews.

Use `totals.currencies` for costs. Never add agreement components or shared invoices to those totals. Check `totals.without_estimate`, individual limitations and `totals.agreements` before interpreting savings. Invalid contract settings fail the audit; unreconciled stock, incomplete usage evidence and missing agreement members withhold the affected estimate without discarding decisions. The generic `Contract::project` does not enforce vendor restrictions on its own.

Use `portfolio.by_application()?` on an audit or selection, or `history.by_application(run_date)?` on a saved summary, for the [application overview](docs/applications.md#compare-applications). Each currency total includes standalone costs and every priced invoice once. Never allocate a multi-application invoice by member count. Each member retains its physical prepaid inventory, not a share of the invoice price.

Use `history.application_history()?` for [grouped comparisons](docs/applications.md#compare-portfolio-runs). Preserve `None` when membership of an application or cross-application currency subtotal changes, even when the overall cost is comparable. Compare `ApplicationChange::prepaid` separately by the exact finite tier keys in each priced workspace. Do not offset a purchase in one tier against a spare in another.

To integrate another directory, see the [provider SDK](docs/providers.md#custom-providers) and run `cargo run --locked --no-default-features --example provider`. Read private exports with `provider::Local::parse(&bytes, connection, Some(export_date))`, then `Mapping::inspect(&source, connection.groups())`. The export must match both tenants and be from today or yesterday UTC. Resolving a group does not prove that moving a member preserves access.

For [offline assignment connectors](docs/applications.md#assignment-connector-files), use `seatwise::apps::grants::schema::FILES` for the `grants-v1` headers. `schema::flat_routes(owner)` lists compatible manual routes, not verified vendor capabilities. Keep `app grant-formats --json`, readers and templates on these same definitions. Give incompatible changes a new format name. Exercise complete exports through the public API, including comparisons against independent application observations.

The [connector example](docs/applications.md#check-a-custom-connector) is shared by the extracted CLI and `check_connector` in the offline client. Preserve roster ordering, protected subjects and missing signals. Test a group that grants another entitlement outside the local workspace, not just an isolated happy path.

`tests/snapshot.rs` replays a previous CLI's joined `signals-v1` inventory and reviewed `grants-v1` ownership pin in the independent host. The package rehearsal checks the same joined CSV bytes. The mixed-directory fixture also freezes a pin calculated independently: a directory grant binds the upstream subject while `bound-flat` binds the application user. Add a separately versioned fixture for incompatible formats; don't regenerate the old expectations with the code being tested.

For [connector comparisons](docs/applications.md#compare-connector-outputs), call `workspace.compare_connector(key, input, roster, reference, candidate, date)?` on one frozen source. Use `seatwise::apps::ConnectorInput::Report { kind, period }` for collector or native imports, or `ConnectorInput::BoundFlat` for complete bound grants. Check `result.matches()` before relying on equivalent normalized evidence. `result.json()` matches the CLI. Supply separate trusted and candidate outputs; the library doesn't authenticate them.

For `microsoft-usage`, use `workspace.compare_microsoft_usage(key, roster, licenses, [reference, candidate], date, period)?`. Both Graph CSVs use the same reconciled E3/E5 license JSON and the same independent `last_other_use` column. A mismatch with the roster is invalid input, not a count of changed assignments.

Use `workspace.compare_directory(key, roster, &reference, &candidate, date)?` for directory connectors. Supply `BTreeMap<&str, &[u8]>` values keyed by the exact layout names from `workspace.grant_inputs(key)?` except `access-checks`. Both maps must include the same configured supplements and effective group membership, including other applications. The comparison never follows a saved path or returns a person's records.

Use `workspace.ownership(today)?` to [compare every saved mapped subscription](docs/applications.md#compare-assignment-owners). `PortfolioOwnership::mapped_reconciled()` requires independent evidence for all mapped profiles. Inspect `checked`, `unconfigured` and `figma` separately. `json(false)` matches `app ownership --all --json`; `json(true)` adds source records. A comparison doesn't require usage statements, impact attestations or Figma policies, and doesn't replace a complete audit.

For mapped applications, use `apps::grants::Grants::from_directory_with_links` with complete assignments, effective members and [direct group links](docs/applications.md#nested-directory-groups). Call `Grants::check_consistency([&east, &west])` on all snapshots **before** filtering. `Agreement::forecast` checks its supplied members, not other local profiles. `Grants::compare(scope, inventory, policy, date)` returns [aggregate ownership counts](docs/applications.md#compare-assignment-owners), never proposals. Pass the same scoped grants to `Scope::evaluate` for an audit. Test a parent outside the selected application and grants missing from the inventory. Do not infer dedicated ownership from filtered exports.

For [mixed assignments](docs/applications.md#mixed-assignment-sources), call `directory.with_flat_grants(reader)?` once before adding impact checks. If some subscriptions have no grant source, call `Grants::check_coverage([(east_scope, Some(&east)), (west_scope, None)])` instead of `check_consistency`. Supply every relevant subscription before filtering. A declaration cannot override assignments in another profile's directory export. Only proceed when each selected source includes every authority known to assign its application and workspace.

Use `Grants::compare_records` with the same arguments as `Grants::compare` to return `(Ownership, OwnershipRecords)` for troubleshooting. Keep record numbers out of authority fingerprints: reordering CSV records changes their locations, not the assignments they describe.

For [`bound-flat`](docs/applications.md#middleware-reviews-with-stable-identities), use `Grants::read_bound` or `directory.with_bound_flat_grants(reader)?`. Pass the independently configured account in `Scope` to `compare` and `evaluate`. `Grants::resolve` deliberately cannot resolve these grants by email alone. Keep application IDs distinct from directory IDs and exercise conflicting identities on protected assignments as well as proposals.

`apps::middleware::compare_dry_run` compares [reported effects](docs/applications.md#compare-a-middleware-dry-run) with trusted worklist bytes. Revalidate the selection and freshness first. Check `Comparison::exact_match()` rather than just the selected records: additional effects can exist even if every selected record matches. Keep simulations separate from observations and provider receipts.

Pass the full original roster with unselected proposals marked as kept to `apps::verification::template_for` and `compare_for`. `Coverage::Selection` preserves the default scope of `template` and `compare`; `Coverage::WholeInventory` also requires [independent observations for everyone else](docs/applications.md#check-users-outside-the-selection). Never silently discard conflicting evidence outside the selection.

Use `seatwise::apps::contracts::invoices::reconcile` with a complete slice of `Subscription`s, a [paid invoice CSV](docs/applications.md#reconcile-paid-invoices) reader, today's UTC date and either `None` or an inclusive month range such as `Some("2025-01"..="2025-03")`. Include unpriced subscriptions with no currency and supply identical `Agreement` terms on every shared member. The library validates scope without loading profiles or accessing credentials. Invoice evidence is independent of activity forecasts.

For [changes in billing scope](docs/applications.md#when-invoices-change), use `invoices::Snapshot::capture(&subscriptions, today, "2025-01"..="2025-02")` for each verified interval and `invoices::reconcile_history(&snapshots, reader, today, "2025-01"..="2025-03")` for the full window. Snapshots serialize with Serde. Treat them as private, trusted inputs. Check the original vendor account identities at capture; replay cannot recover them.

For a [shared forecast](docs/applications.md#shared-commercial-agreements), call `Agreement::forecast(&[east, west])` with one `AgreementMember` per subscription. Supply the complete, independently verified CSVs, policies, scopes, contracts, grants and `required_by` links for one inventory date. Selections refer to those exact input bytes; don't reuse record numbers across snapshots. This strict API requires linked add-ons on the same invoice. Use `Mapped::shared(member, &terms)` in a portfolio for dependencies outside it. The [external client tests](tests/examples.rs) cover both pricing and linked-base protection.

### Extend the application catalog

`Application::plans()` yields a `PlanAssessment` for each listed edition and the `unknown` fallback. Keep the [plan comparison](docs/applications.md#compare-plans-before-setup), `Application::capabilities(plan)` and profile validation consistent. An edition key is not sufficient to enable a reader, a commercial model or a proposal. Test the unknown plan as well as each supported path.

Start with `seatwise::apps::find` and `seatwise::apps::collector::Scope` for mapped applications. Use `Scope::template` and `Scope::import` with the [signals-v1 format](docs/applications.md#external-activity-collectors), then `Scope::evaluate` with the inventory, policy, UTC date and optional scoped grants. It returns per-assignment `Finding`s, never write handles. The unscoped `evidence::evaluate` is for plain normalized input only. Keep the v1 columns and unknown-date semantics compatible; give breaking formats a new name. Use `app catalog --json` for versioned discovery. A new built-in entry needs an official source, explicit plan limits or unknowns, synthetic coverage and a catalog version bump. Keep application reads explicit, fixed-host and separate from Figma identity providers. Do not turn a mapped proposal into an executable command.

For vendor CSVs, use `Scope::sources` to refine the plan's `capabilities.native_format` for an actual mapped policy and account. `SourceKind::Native` provides the `NativeReport` for `import` with the same scope, policy, trusted roster and dated period. Keep discovery and validation on the same coverage and identity rules. Keep vendor parsing separate from the shared identity join. Cover wrong editions, incomplete or conflicting identities, mismatched periods and unavailable activity. Never propagate unrelated personal or usage fields from vendor reports.

Use `Application::capabilities(plan).manual_policy` and `ManualPolicy::for_license` to discover local choices. Keep restrictions in `src/apps/capabilities.rs`, not in separate CLI prompts. When the catalog offers a preset, `Application::recommended_policy_for(plan)` builds it for the declared plan. Confirm actual coverage before using it. Use `Rule::new` and `Scope::validate_policy` to check a mapped policy before collecting data. The external-consumer test in [`tests/examples.rs`](tests/examples.rs) uses only the public Rust API to join a fixed `signals-v1` exchange, check directory dependencies, project prepaid costs and compare independently observed entitlements. Preserve that interchange when adding new capabilities. The development Rust API is not yet a stable release contract.

## Ground rules

Seatwise can change real people's access to Figma, so contributions must keep these properties:

- **Seat changes only.** Code must never deactivate people, remove them from an organization, or change admin roles. A `SeatChange` can only move someone between Full, Dev, Collab and View. Keep it that way.
- **No guessing.** When evidence is missing or ambiguous, produce a review, not a change.
- **Approval is always required.** Rebuild proposals from the CSV and live assignments. A saved plan is only a comparison, never authorization or a source of changes. Preserve terminal selection and exact confirmation.
- **One owner per seat.** Preserve the Figma Direct ID allowlist and keep Figma read-only in Okta and Entra modes. All writes require a fresh export, snapshot, private receipt, preflight and independent verification. Stop if progress cannot be recorded.
- **Keep the destination assigned.** Verify Okta priority or both Entra memberships and app role grants before removing the source. Entra membership mutations must use `/$ref`; omitting it from DELETE can delete a directory user. Snapshot verification must never write.
- **Local-first.** No telemetry, and no network calls outside an explicitly configured integration. Scheduled audits must stay offline, noninteractive and aggregate-only under every configuration.
- **No secrets in files or logs.** Credentials belong in the operating system's credential manager.
- **Synthetic data only.** Tests, examples and issues must use fictional people with reserved domains such as `example.com`. Never commit or attach a real People CSV export. `.gitignore` excludes CSV files outside `examples/` and `tests/fixtures/` to help with this.
- **Your own work.** Only contribute code and content you have the right to release under the MIT license.

Provider tests use synthetic responses intercepted by `src/figma/scim/mock.rs` and scripted assignments in `src/okta/mock.rs` and `src/entra/mock.rs`. Never require tenant credentials, contact live providers or change the developer's credential store in tests. Keep real provider responses, memberships, plans, snapshots and receipts out of issues and commits.

## Dependencies

Keep dependencies few and well maintained, and explain any new one in your pull request. Every dependency must pass `cargo deny check`, which allows only MIT, Apache-2.0 and Unicode-3.0 licensed crates from crates.io.

## Updating the product-to-seat mapping

When Figma changes its seat types or adds a product, update `src/seat_requirements.rs`. Cite the Figma documentation you used and bump `MAPPING_VERSION`. A product with no published seat requirement must map to manual review.

## Pull requests

- Keep pull requests focused, and include tests for new behavior.
- Update documentation when behavior or configuration changes.
- CI must pass.

For release preparation, follow the [maintainer checklist](docs/releasing.md). Building a candidate does not publish a release.

By contributing, you agree that your contributions are licensed under the [MIT license](LICENSE).
