# Review plans, approval and recovery

Choose **one seat owner per batch** for a commercial Figma Enterprise tenant: [Figma Direct](figma-direct.md), [Okta](okta.md) or [Microsoft Entra ID](entra.md). Each guide explains the required access, ownership checks and credential prompts. All live integrations are experimental. If you only want recommendations, use an [offline audit](first-audit.md).

The examples use `figma`. **For an identity provider, replace `figma` with `okta` or `entra` throughout.** Don't switch to Direct to work around a blocked group change. Preview, apply and verify read live assignments. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts to its SCIM table.

Enter tokens only through the hidden `login` or [setup](first-audit.md#guided-setup) prompts, never in flags, environment variables or files. Seatwise uses macOS Keychain, Windows Credential Manager or the Linux kernel keyring. Linux entries can expire and don't survive reboot. There's no plaintext fallback. `logout` asks before removing a local entry; revoke access separately at the provider.

## Check eligibility

Use a complete People export from the same tenant. Keep `dry_run = true`. Under `[policies]` enable only the directions to consider: `apply_downgrades` and `apply_upgrades` both default to `false`. Check `max_changes_per_run` before previewing. Start with a limit of 1 for an [isolated pilot](readiness.md).

An offline proposal must pass additional checks before you can select it:

- The CSV must identify a SCIM-provisioned member, not a guest or administrator. Keeps and manual reviews aren't actionable.
- The normalized email must match the live Figma `userName` and one unambiguous primary email. If Figma omits `verified`, pass `--directory directory.csv` with a [trusted verified binding](first-audit.md#trusted-directory-evidence) to the same Figma ID from today or yesterday UTC. An explicit `false`, a conflicting binding or a stale directory match blocks the change even when the other source is positive. Figma must report `figmaAdmin: false`. Explicit inactivity blocks changes. If `active` is omitted, SCIM membership and the fresh provisioned member record are required for a write.
- One known `seatType` role must agree with the CSV. The provider must confirm ownership, identity and any group or role mappings. An already effective target doesn't need a write.

Preview compares the whole imported roster (including keeps, reviews and excluded guests) with Figma's eligible identities and seat values. Only proposed moves undergo provider-specific assignment checks. `--show-changes` adds unmatched record numbers and reasons, individual emails, IDs and evidence. Keep terminal history and logs private. **Dry run prevents writes, not live reads.**

### Hybrid ownership

Set `mode = "hybrid"` and `figma_plan = "enterprise"`. Configure the provider blocks for the **same Figma tenant**. Keep Direct IDs in `figma_direct.allowed_user_ids`, and add one list per configured identity provider, for example:

```toml
[ownership]
okta = ["44", "45"]
entra = ["46"]
```

Use native Figma IDs, not emails or directory identifiers. Omit providers you haven't configured. An empty list assigns nobody. Duplicate IDs, cross-tenant connections and unknown providers invalidate the configuration. Unassigned people stay report-only. Run preview, apply and verify separately for each owner with the same policy, using a separate snapshot per batch. Policy changes invalidate saved plans. These routes are an administrator's declaration, not a way to override upstream automation: check for competing systems first.

## Save a live review plan

Create private `plans` and `snapshots` directories. Use `umask 077` on Unix or restrict the directories' inherited permissions on Windows. Replace `YYYY-MM-DD` with the actual UTC export date. A plain preview can examine older exports, but saving a plan and applying changes require **today or yesterday UTC**. The examples use an independent directory file; omit `--directory directory.csv` only if it isn't needed for verification, policies or activity evidence.

```sh
seatwise --directory directory.csv figma preview people.csv --as-of YYYY-MM-DD --save-plan plans/review.plan.json
```

The new JSON file contains **all eligible proposals**, including CSV record numbers, immutable IDs, assignments, previous and target seats, reasons and confidence. It records the export date, mapping version and SHA-256 fingerprints of the CSV bytes and effective policy, including hybrid routes and any directory and Activity Logs evidence. Use the same evidence flags throughout. These are comparisons, not signatures. `--show-changes` affects the screen only.

**A plan is not authorization.** `apply --plan` reads the original CSV and rebuilds proposals from live assignments. The regenerated plan must match byte for byte. Even reformatting the JSON, editing an unused CSV column, changing a limit or changing the set of eligible users stops approval. Changing `dry_run` or report-only billing terms doesn't invalidate the plan. Never edit a plan to select a subset; preview again if anything has changed.

## Monthly selection

You can start with a [monthly review](first-audit.md#monthly-review) instead of going directly to `apply`. For example, preview with dry run on:

```sh
seatwise --directory directory.csv monthly people.csv --as-of YYYY-MM-DD --live figma
```

For approval, use the same safety settings, original inputs and **new** snapshot path required [below](#approve-a-batch). `--plan` is optional; if supplied, the full live comparison must match **before** you can exclude anyone.

```sh
seatwise --directory directory.csv monthly people.csv --as-of YYYY-MM-DD \
  --live figma --snapshot snapshots/before.json --plan plans/review.plan.json
```

Use `i` to inspect a record and its live checks, `x` to temporarily exclude records and `a` to start selection from the eligible remainder. This option appears only if at least one change is eligible. Without approval, quit with `q` or Enter. A comparison-only directory never offers selection or accepts a snapshot. From selection onward, `monthly` and `apply` follow the same steps.

## Approve a batch

Avoid concurrent provisioning or policy changes. Check the provider, tenant and intended directions again. Set `dry_run = false` under `[safety]` only when ready. Use the same CSV and export date and a **new** snapshot filename:

```sh
seatwise --directory directory.csv figma apply people.csv --as-of YYYY-MM-DD --plan plans/review.plan.json --snapshot snapshots/before.json
```

1. **Select people.** Nothing is selected by default. Use the arrows to move, Space to toggle, Enter to review or `q` to cancel. An empty selection cancels. A selection over the limit stops instead of being truncated.
2. **Review the evidence.** Confirm the exact identities, seat ownership, effective assignments, target seats, reasons and file paths. Type the exact displayed confirmation, for example `APPLY 2` for two people. Press Enter instead to cancel. Both input and output must be terminals. Omitting `--plan` skips only the saved comparison, never the live checks or approval.
3. **Check the outcome.** If either execution file already exists or can't be saved, Seatwise sends no changes. It rechecks each assignment, skips an already effective target and verifies changes in Figma. The identity providers add the destination before removing the source and check both systems up to four times per stage, two seconds apart. A failed check, uncertain write, pending sync or receipt error stops further changes with a nonzero exit.

**Return to `dry_run = true` after the attempt, including cancellation or failure.** The CLI doesn't edit your policy. Never schedule `apply` or replay an interrupted batch.

## Read an execution receipt

For the command above, keep the **full original review plan** and these two files:

| File | What it tells you |
|---|---|
| `before.json` | Who was selected, **including people never reached**. Records original and target seats, tenant and user IDs, group IDs for identity providers and app role IDs for Entra. |
| `before.receipt.jsonl` | What Seatwise recorded, one timestamped JSON event per line. `approved` links the provider and ordered record numbers to the SHA-256 of the exact snapshot bytes. |

When `apply` or `monthly` checks `--plan`, the v2 `approved` event also records the SHA-256 of the exact plan compared to the full live preview **before** any exclusions. The snapshot stays at v1 and contains only the selection. Without `--plan`, the approval stays at v1. Older receipts have no plan binding, even if the operator used a plan.

Seatwise saves `started` before each attempt. A `result` of `verified` or `already_at_target` means it observed the target. A finished batch ends with `completed` and counts. `stopped` lists the remaining `not_attempted` records.

| Stopped status or missing event | What is known |
|---|---|
| `not_sent` | The preflight stopped the move before a write. |
| `patch_failed`, `destination_add_failed`, `source_removal_failed` | The named request failed. See `outcome`: `rejected` or `unknown`. An earlier step might have succeeded. |
| `source_removal_not_sent` | The destination add was accepted. Seatwise didn't send the source removal. Check both groups. |
| `pending`, `unverified` | A request was accepted but the target wasn't confirmed. |
| `started` without an outcome, or an incomplete line | The outcome is unknown. Do not infer success or retry. |

Plans, snapshots and receipts omit names, emails and tokens. IDs, record numbers, activity dates and hashes can still identify people. Seatwise creates new files only (`0600` on Unix). Keep these files out of version control, issues and shared logs. Follow your organization's retention policy.

## Check an archived execution receipt

Record the SHA-256 of the plan at review, then the snapshot and final receipt separately in a trusted, private change record. Hash the receipt only after the writer has stopped. Use those saved values later, not hashes calculated from the copies under review. Choose **34**, then **1** (without a plan) or **2** (with a plan), or run:

```sh
seatwise check-receipt --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN --json
```

For a **v1 approval**, omit both plan arguments. Seatwise won't attach a plan retroactively. A **v2 approval** requires both. Seatwise checks the whole plan (up to 16 MiB), including consistent identities and grant mappings across excluded proposals. The snapshot must be an exact ordered subset for the same provider, tenant, application and export date, including original and target seats, users, groups and app roles. Recalculating the original decisions requires [additional evidence](#reproduce-original-audit-decisions).

Both modes check the pinned Figma Direct, Okta or Entra snapshot (up to 1 MiB) and execution log (up to 2 MiB), the approval's snapshot digest and selected records, then the ordered attempts, results and terminal counts. No policy or credentials are needed. For manual and middleware comparison JSON use [`app replay`](applications.md#replay-a-historical-receipt) instead.

`native_receipt_replay` v1 reports the original UTC day, provider, `state`, `stopped_step` and counts. Version 2 adds `reviewed_proposals`, the full preview count before selection. Neither prints identifiers or transitions. A rejected destination add is different from a rejected source removal: in the latter case both groups may still grant access.

| Exit | Interpretation |
|---|---|
| 0 | `completed`. All records were verified or already at target at the time. A skip isn't a write. |
| 3 | `stopped` includes the recorded step. `interrupted` has no terminal event, **even if every result is present**. An open attempt is unknown. |
| 1 | Invalid evidence, including a partial JSONL line, inconsistent record order, a future UTC day or changed bytes. No summary. |

Pins detect changes relative to a trusted copy. They don't authenticate a writer, prove who approved a move, establish current access or authorize a retry. For unresolved outcomes, recheck the actual assignments.

### Reproduce original audit decisions

To check whether the original activity justified the proposed seats, choose **34**, then **6**. Supply the pinned batch and full plan, then the archived policy and exact People export. Enter `-` for an optional source only if it wasn't used at preview. Enter on a blank line cancels.

```sh
seatwise check-receipt --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN \
  --original-policy archive/seatwise.toml --original-people archive/people.csv \
  --original-directory archive/directory.csv --original-activity archive/activity.json --json
```

Omit `--original-activity` if unused and both optional flags if there was no directory. Use regular files, not links: up to 1 MiB for the policy, 64 MiB per CSV and 16 MiB for activity. Seatwise never opens the current workspace policy by default. Keep these files private. The plan binds the effective policy and normalized directory, not their formatting. Billing terms and `dry_run` don't affect that comparison. The People export and activity extract must match byte for byte. A different mapping revision, invalid inputs, quarantined rows, changed owner settings or an exceeded batch limit stop replay without a report. Use the original build when mappings differ.

The offline audit uses the **export date**, not today. It checks every reviewed record's member and provisioning status, applicable ownership and direction rules, original and proposed seats, reason and confidence. For example, a recent file creation requiring review cannot corroborate a downgrade, even on an excluded row. JSON v5 separates `policy.selected` and `policy.excluded` into `matched`, `differs` and `missing` (no audit result for that record). Any difference or missing result returns exit 3. `other_proposals` counts offline changes outside this provider preview. They may have failed live checks or belonged to a different owner and are not discrepancies by themselves.

This check does not reconstruct live identities, provider eligibility or a complete set of live candidates. It cannot validate the accuracy of the source data. Add `--observed` and optionally `--idp-observed` with their pins for independent outcomes. A matching policy never overrides a stopped or interrupted batch or conflicting observations.

### Compare independent Figma exports

A completed batch can still coincide with an unexpected change to someone outside the selection. For a **plan-backed** Figma Direct, Okta or Entra batch, preserve a private folder with exactly these four CSVs (regular files, up to 64 MiB each):

| File | Evidence |
|---|---|
| `before.csv` | Exact original People export. Its bytes must match the reviewed plan. |
| `before-directory.csv` | Independent [verified directory](first-audit.md#trusted-directory-evidence) for everyone in that export, dated on its UTC day. |
| `after.csv` | Complete People export from the same tenant, collected after the writer stopped. |
| `after-directory.csv` | Complete verified directory for that second export on its UTC day. |

At collection, confirm the Figma tenant and each population count separately in the admin view. Record the actual observation time in canonical UTC, strictly after the last receipt event. Don't use the file modification time or the time of the replay.

Choose **34**, then **3**. Supply the original snapshot, receipt and plan with their saved digests, then the private folder, tenant ID, time and independent counts. Review the comparison before confirming. Enter cancels. Seatwise creates a new `observations.json` in that folder without overwriting an existing manifest. Saving evidence of a discrepancy doesn't resolve it. **Keep the printed digest separately.** Creating a new manifest from untrusted copies cannot recover a missing pin.

For a script, use the same inputs at collection. Replace all example values with the independently confirmed ones:

```sh
seatwise capture-observations --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN --observed evidence \
  --figma-tenant-id 731 --observed-at 2026-01-31T12:00:01Z \
  --before-count 3 --after-count 3 --json
```

**Both exit 0 and exit 3 create the file.** Exit 3 means investigate the execution or observation findings, not repeat the capture. Store the private `native_observation_capture` v1 output securely. It contains `manifest_sha256`, `execution` and `observations`, not individual results. Invalid input or an existing manifest stops capture without a new file or digest. This command never contacts a provider.

Alternatively, a trusted collector can supply `observations.json` (v1, at most 1 MiB) alongside the CSVs. Replace the placeholders with the lowercase SHA-256 of the exact files, including line endings:

```json
{
  "version": 1,
  "figma_tenant_id": "731",
  "receipt_sha256": "RECEIPT_PIN",
  "observed_at": "2026-01-31T12:00:01Z",
  "before_count": 3,
  "after_count": 3,
  "before_directory_sha256": "BEFORE_DIRECTORY_PIN",
  "after_sha256": "AFTER_PEOPLE_PIN",
  "after_directory_sha256": "AFTER_DIRECTORY_PIN"
}
```

Keep the manifest digest separately in the private change record. To check this evidence later without credentials or network access, choose **34**, then **4**, or run from any directory:

```sh
seatwise check-receipt --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN \
  --observed evidence --observed-sha256 MANIFEST_PIN --json
```

Seatwise checks the original seat, record, verified Figma ID and provisioned membership for **every** proposal, including exclusions. Each directory must cover exactly its corresponding People export. Unverified identities, quarantines, unknown roles or provisioning states, and missing or future join days stop the comparison without a report. No activity or billing data is required.

`native_receipt_replay` v3 adds `observations`. It joins by immutable Figma ID, not email or row order. `selected` checks approved targets, even for interrupted attempts. `unselected` checks original seats, including admins and guests. Each reports `matched`, `differs` and `missing`; a match also requires unchanged normalized email, join day, organization role and provisioning status. `added` counts new IDs. A replacement ID counts as both missing and added, even with the same email. Any discrepancy **or** a stopped or interrupted execution exits 3. A good observation never converts an interrupted attempt into a completed one.

Counts, tenant and times are operator attestations. The two exports can't establish uninterrupted membership, sign-in, upstream group state, who caused a change or actual savings. Check those separately. Never retry based on this comparison.

### Check independent Okta or Entra assignments

Figma might already show View while the original paid group still grants access. For a plan-backed Okta or Entra batch, collect the assignment evidence separately from the execution log and the Figma exports. Include **every person in the full preview**, even proposals that weren't approved. Don't use the plan's expected values as observations.

Choose **34**, then **5**, or add the last pair of options to the Figma comparison:

```sh
seatwise check-receipt --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN \
  --observed evidence --observed-sha256 MANIFEST_PIN \
  --idp-observed assignments.json --idp-sha256 IDP_PIN --json
```

`assignments.json` is a **private Seatwise projection**, not a raw API response. Have a trusted collector produce a regular JSON file up to 16 MiB. Retain its SHA-256 separately at collection. Use the actual observation time in canonical UTC, after the last recorded event and on the same UTC day as the second Figma export. The two lowercase digests inside the file bind the final receipt and the exact `observations.json`, respectively.

```json
{
  "version": 1,
  "provider": "okta",
  "directory": "sample.okta.com",
  "application_id": "0oaDesign",
  "figma_tenant_id": "731",
  "receipt_sha256": "RECEIPT_PIN",
  "observations_sha256": "MANIFEST_PIN",
  "observed_at": "2026-01-31T12:00:02Z",
  "subjects": [
    {
      "figma_user_id": "3751",
      "directory_user_id": "00uChosen",
      "account_active": true,
      "app_active": true,
      "dedicated": true,
      "group_ids": ["00gDev"],
      "grants": [{"seat": "Dev", "group_id": "00gDev", "role_id": null}]
    },
    {
      "figma_user_id": "3750",
      "directory_user_id": "00uExcluded",
      "account_active": true,
      "app_active": true,
      "dedicated": true,
      "group_ids": ["00gFull"],
      "grants": [{"seat": "Full", "group_id": "00gFull", "role_id": null}]
    }
  ]
}
```

- For [Okta](okta.md), use the org domain, Figma app instance ID and immutable Okta user ID. Verify the app user's link to the Figma ID and synchronized seat profile. Include `role_id: null` in each grant.
- For [Entra](entra.md), use `provider: "entra"`, the directory tenant GUID, Figma **service principal** object ID (not client ID), user object ID and group object IDs. Each grant needs the actual `role_id` for that resource. Use lowercase, nonzero GUIDs. Confirm the downstream identity binding independently.
- `account_active` and `app_active` attest that the directory account and the application assignment are active. `dedicated` requires direct, static, exclusive group control, with no indirect, shared, competing or individually assigned access. If that isn't established, don't report `true`.
- `group_ids` lists **all** direct memberships in the application's assignment groups. `grants` separately lists all effective application grants and the groups they came from. Don't derive one list from the other, omit overlaps or filter to the winning seat. Use `[]` for confirmed absence. If you can't collect trustworthy evidence for someone, omit their entire row so they count as missing.

`native_receipt_replay` v4 adds `observations.idp`. `selected` compares approved targets and `excluded` compares original grants for proposals not approved. A match requires both immutable IDs, all three confirmations, exactly one expected membership and one corresponding grant, including the Entra role. A missing subject, different principal, extra group, absent grant or other discrepancy exits 3, even if the Figma comparison matches. An incomplete execution still exits 3. Duplicate identities, unreviewed subjects, malformed data, wrong scope, wrong day or mismatched pins stop replay without a summary. Figma Direct has no upstream assignment to check.

This is historical, offline corroboration only. Seatwise can't prove collector completeness, concurrent state, access outside the preview or uninterrupted sign-in. For current state, use the read-only checks below.

### Check a single pilot move

After an [authorized isolated pilot](readiness.md#exercise-the-safeguards), choose **34**, then **7**, or use `--pilot PROVIDER:FROM:TO`. Enter the case you intended to test, not a value inferred from the receipt. For example, check a Full to Dev downgrade through Okta:

```sh
seatwise check-receipt --pilot okta:Full:Dev \
  --snapshot snapshots/before.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt snapshots/before.receipt.jsonl --receipt-sha256 RECEIPT_PIN \
  --plan plans/review.plan.json --plan-sha256 PLAN_PIN \
  --original-policy archive/seatwise.toml --original-people evidence/before.csv \
  --observed evidence --observed-sha256 MANIFEST_PIN \
  --idp-observed assignments.json --idp-sha256 IDP_PIN --json
```

Use `figma_direct`, `okta` or `entra` and two different seats (`Full`, `Dev`, `Collab`, `View`). The snapshot must select exactly one move matching the case. Use the full pinned v2 approval evidence, [original audit inputs](#reproduce-original-audit-decisions) including `--original-directory` and `--original-activity` if used, and [both Figma rosters](#compare-independent-figma-exports). For Okta and Entra, [independent assignment evidence](#check-independent-okta-or-entra-assignments) is mandatory for the preview, including exclusions. For Figma Direct, omit both IdP options.

The separate `native_pilot_check` v1 JSON contains the expected case, original policy safeguards, execution and observation counts, `needs_review` and `administrator_checks`. It doesn't include account identifiers, filenames, record numbers or hashes. Without `--pilot`, historical replay still checks only the evidence requested.

| Exit | What the evidence shows |
|---|---|
| 0 | The reviewed policy limited changes to one, protected admins and enabled only the expected direction. The receipt completed with one `verified` result. Every reviewed decision, Figma identity and applicable upstream assignment matched. |
| 3 | `needs_review` is true. Investigate missing safeguards, conflicting or incomplete observations, differing decisions, a stop, interruption or skip. `already_at_target` can complete an ordinary batch but does not demonstrate a write. Never retry on this basis. |
| 1 or 2 | No report. Required evidence is absent or invalid, the case doesn't match the batch, or the arguments are invalid. Do not recreate missing pins from the files under review. |

**Even exit 0 is not certification.** An administrator must verify authorization, tenant isolation, who made the change, actual sign-in, other application access, recovery and credential revocation separately. Check the intended person and tenant against the privately retained approval. The IdP evidence covers the preview, not the whole directory. The check neither contacts a provider nor proves uninterrupted access.

## Recheck a snapshot

Keep dry run on. Choose **only the matching command** with the original pre-change JSON snapshot, not the plan or receipt:

```sh
seatwise --directory directory.csv figma verify --snapshot snapshots/before.json
seatwise --directory directory.csv okta verify --snapshot snapshots/before.json
seatwise --directory directory.csv entra verify --snapshot snapshots/before.json
```

`verify` uses GET requests only. It needs the matching provider configuration, read credentials and current identity evidence, not the People CSV, `--activity` or write permissions. If SCIM omits email verification, supply a **fresh** directory binding even for an old snapshot. It accepts version 1 snapshots without receipts, up to 1 MiB and 500 records. The separate review plan limit is 16 MiB.

Totals describe **current state**, not which actions Seatwise performed. Add `--show-records` to see logical CSV record numbers. Verification exits nonzero unless every target is confirmed.

| Observation | Next step |
|---|---|
| Verified at target | No move needed. For an IdP this requires the destination-only assignment and effective Figma seat. |
| Still at source | Check the receipt. This person might never have been attempted. |
| Synchronization pending | Check provisioning logs and allow the sync cycle to finish. Recheck with `verify`, not `apply`. |
| Both memberships present | Inspect ownership, assignments and effective seat in both systems. Never remove the last assignment to grant View. |
| Needs manual review | Resolve identity, eligibility, mapping or unexpected seat differences with the administrator. |

`verify` never edits the execution files, retries a write, resumes a move or rolls back. Resolve partial moves independently before starting a fresh preview. See [troubleshooting](../SUPPORT.md#provider-commands) if verification itself fails.
