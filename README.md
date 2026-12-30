# Seatwise

Open-source, local-first Figma seat auditing and license optimization.

Seatwise analyzes Figma's admin People CSV export on your machine, explains which seat each person needs and flags missing evidence for human review. Make changes manually or use [Figma Direct](#figma-direct), [Okta](#okta) or [Microsoft Entra ID](#microsoft-entra-id) to apply and verify selected changes.

> [!IMPORTANT]
> **Early development.** Setup, diagnostics, CSV audits and reports work offline. Integrations are experimental, opt-in and limited to commercial Figma Enterprise. Only `seatwise figma apply`, `seatwise okta apply` and `seatwise entra apply` can change assignments. These paths have been tested with synthetic responses, not live tenants.

Seatwise is a working name. It is an independent project and is not affiliated with or endorsed by Figma.

## Workflow

**Audit → Recommend → Apply and verify.**

1. **Audit.** Import the People CSV and evaluate each person's recent activity against your policies.
2. **Recommend.** Propose the lowest seat tier that covers what each person actually uses, with the reason and evidence behind it.
3. **Apply and verify.** Select changes, review the evidence and approve the batch in a terminal. Seatwise saves a snapshot, records each attempt in a receipt and checks the effective seats in Figma.

The audit engine does not know or care which identity provider you use. It only decides which seat a person needs. Separate integrations decide how to apply a change.

You can [schedule offline audits](#schedule-an-offline-audit) and [save live previews for review](#review-plans-and-recovery). Neither authorizes a change.

### Management modes

| Mode | Config value | How changes happen |
|---|---|---|
| Audit only | `audit_only` | Seatwise reports. Administrators make changes manually. This is the default. |
| Figma Direct | `figma_direct` | Seatwise updates seats through Figma's SCIM API for explicitly listed members whose seats no identity provider controls. |
| Identity provider | `identity_provider` | Seatwise changes Okta or Microsoft Entra ID assignment group memberships. Your existing SCIM sync updates Figma. |
| Hybrid (planned) | – | Some people are managed through an identity provider and others directly, for example contractors or guests. |

Whatever the mode, one person's seat is only ever managed by one system.

### Plan requirements

The configuration validator checks the declared `figma_plan`. It doesn't connect to Figma or verify individual users' eligibility.

| `figma_plan` | `audit_only` | `figma_direct` or `identity_provider` policy | Live commands |
|---|---|---|---|
| Not specified | Allowed | Plan required | Not supported |
| `professional` | No People CSV | Not supported | Not supported |
| `organization` | Allowed | No SCIM seat management | Not supported |
| `enterprise` | Allowed | Allowed | Figma Direct, Okta or Microsoft Entra ID |
| `government`, `education_k12` | Allowed | Allowed | Not supported |

Audits require a [People CSV export](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests). SCIM provisioning alone is not enough for [SCIM seat management](https://help.figma.com/hc/en-us/articles/360048787534). Figma's [SCIM schema](https://developers.figma.com/docs/rest-api/scim-supported-schemas/) marks seat roles as Enterprise-only, and Figma for Government uses a different host. Don't use Government credentials with this client.

### Which seat covers which activity

Seatwise keeps a versioned product-to-seat mapping based on Figma's [seat comparison](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma):

| Recent activity | Seats that allow it |
|---|---|
| Editing Figma Design files | Full |
| Using Dev Mode | Dev, Full |
| Editing in FigJam | Collab, Dev, Full |
| Editing in Figma Slides | Manual review: the People CSV doesn't show whether the editor used [design mode](https://help.figma.com/hc/en-us/articles/24170630629911-Explore-Figma-Slides), which requires Full |
| Viewing and commenting | Any seat, including View |
| Figma Make, Sites, Buzz or Weave | Manual review: Figma doesn't publish a clear seat requirement |

The mapping selects the lowest qualifying tier (View, Collab, Dev, Full) only when every requirement is known. Contract prices affect estimates, not this ordering. The header checker flags missing activity columns and unfamiliar `last_seen_*` or `last_edit_*` columns for review. A blank edit date alone is not proof that someone is inactive.

## Safety principles

The audit engine and integrations follow these rules:

- **One system per seat.** Never let two systems manage the same person's seat.
- **Downgrading never deprovisions.** A seat change can only move someone between Full, Dev, Collab and View. Seatwise cannot express deactivating someone (in Figma's SCIM API, `active=false` removes the person from the organization), removing them, or changing an admin role.
- **Dry run by default, approval always.** Nothing changes without explicit approval, and approval cannot be switched off.
- **Change limits.** A run that would make more changes than `max_changes_per_run` stops for additional review.
- **Snapshot before changes.** Record selected members' IDs, previous seats and targets, including assignment group IDs for Okta and Entra and app role IDs for Entra. Stop if the snapshot or receipt can't be saved.
- **Idempotent changes.** Skip an already effective target. Stop for review rather than replaying an incomplete group change.
- **Verify the effective seat.** An accepted API request is not the same as a changed seat; Seatwise checks what Figma actually shows.
- **Missing evidence goes to a human.** Ambiguous or missing data is flagged for review, never guessed.
- **Protected people.** Admins are protected by default, and new hires and newly assigned seats get grace periods.
- **Local-first, no telemetry.** Seatwise never uploads the CSV or reports. Only explicit `figma`, `okta` and `entra` commands contact providers.
- **Credentials in the OS keychain.** Tokens never go in configuration files.

### Freed capacity is not the same as savings

Moving someone to View frees a paid seat for someone else, but according to Figma it [doesn't reduce the number of seats in your subscription](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Seatwise separates reusable capacity from [estimated bill changes](#estimate-billing-impact). It never assumes public list prices or treats a recommendation as an actual saving.

## Quick start

There are no releases yet. To build from source you need [Rust](https://www.rust-lang.org/tools/install) 1.85 or later. Linux builds also need `pkg-config` and OpenSSL development headers for native TLS.

```sh
git clone https://github.com/callmesukhi/seatwise.git
cd seatwise
cargo build --release --locked
./target/release/seatwise --help
```

### Try the sample

Use the bundled policy and 12 fictional people. No setup or Figma account is required:

```sh
./target/release/seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
./target/release/seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20
```

The audit starts with counts, not individual identities:

```text
Seat audit  |  2026-12-20 UTC  |  Read-only
12 audited, 0 excluded, 0 quarantined

    3  Proposed changes
          1  Collab -> View
          1  Full -> Dev
          1  Full -> View
    4  Manual reviews
    5  Keep current seat

No seats changed.
```

In a terminal, type `c` for changes, `r` for manual reviews, `k` for keeps or `e` to export a report, then press Enter. Individual details on screen include **email addresses and activity evidence**. For groups larger than five, use `n` and `p` to page through results and Enter to return to the menu. Press Enter or `q` at the menu to finish. Browsing never approves a change.

### Audit your own export

```sh
./target/release/seatwise init
./target/release/seatwise doctor people.csv
./target/release/seatwise audit
```

1. `init` guides you through the inactivity window, new-hire and paid-seat grace periods, and guest handling. Review the choices before saving. Setup always uses audit-only mode, dry run and administrator protection. It never overwrites a file.
2. `doctor` validates the configuration. Add your CSV path to check the schema and imported records. It reports record numbers and import problems, not seat recommendations. It doesn't verify export freshness or connect to Figma.
3. `audit` asks for the CSV path and its **UTC export date**. Use the date you downloaded the export, not the date you run the audit. The command also accepts both inputs as arguments, as in the sample.

### Run without prompts

```sh
./target/release/seatwise init --defaults
./target/release/seatwise audit people.csv --as-of 2026-12-20 --show summary
```

When stdin or stdout isn't a terminal, `init` requires `--defaults` and `audit` requires both the CSV path and `--as-of YYYY-MM-DD`. By default, redirected audits show **aggregate results only**, including any configured billing estimates. To include personal details explicitly, use `--show changes`, `--show reviews`, `--show keeps` or `--show all`. Any `--show` choice skips the menu. Keep sensitive output out of shared logs. Set `NO_COLOR=1` for plain terminal output.

`doctor` exits nonzero for import issues such as missing activity columns, invalid values and quarantined records. `audit` still evaluates usable records, counts quarantined and excluded people separately, and succeeds even when recommendations require manual review. An unreadable configuration, an unusable export or a file with only quarantined records fails the audit.

### Save a report

Choose `e` in the audit menu or use `--export` to save one file and skip the menu. The extension selects standalone HTML (`.html`), CSV (`.csv`), JSON (`.json`), Markdown (`.md`) or Excel (`.xlsx`). Use an existing directory and a new filename. Seatwise never overwrites a file.

```sh
mkdir -p reports
./target/release/seatwise audit people.csv --as-of 2026-12-20 --export reports/summary.html
./target/release/seatwise audit people.csv --as-of 2026-12-20 --export reports/review.xlsx --report-details records
```

**`--show` controls the screen only.** Viewing an email never opts you into saving it. Choose file contents separately:

| `--report-details` | Saved information |
|---|---|
| `summary` (default) | Counts, proposed moves, assigned and projected seats by tier, and any configured financial estimates. |
| `records` | Summary plus each audited person's source CSV record number, seat, decision, proposed target if any, confidence and supporting evidence or review gaps. |
| `emails` | Everything in `records` plus normalized email addresses. |

Record numbers count the header as 1. They can be matched back to the original CSV, so protect detailed reports, even without emails. Summary reports can also contain contract prices. The repository ignores `/reports/`; keep real exports out of version control.

JSON exposes `seats`, `transitions`, `billing` and, only when requested, `recommendations`. CSV has one header; filter `section` for `audit`, `transition`, `seat`, `billing` or `recommendation`. Both use integer hundredths for `_cents` fields. Negative savings mean a cost increase. CSV prefixes formula-like email addresses with an apostrophe; Excel stores them as text. Excel includes recalculating formulas and refuses values beyond its precision or size limits. Use CSV or JSON for larger reports.

### Schedule an offline audit

Have cron, launchd or Task Scheduler run `audit --scheduled` once per new export. Seatwise doesn't install a job, fetch activity, read credentials or contact a provider, even with a live integration configured. It requires the CSV, its actual UTC export date (**today or yesterday**) and a new report path. It never prompts, shows individual records or accepts `--show` or `--report-details`.

For example, put `seatwise.toml`, a complete `people.csv`, its export date in `people.export-date` (one line, `YYYY-MM-DD`) and a `reports` directory in a private working directory. Point your scheduler at a script like this, using absolute paths:

```sh
#!/bin/sh
set -eu
umask 077
cd /path/to/private-directory
exported=$(cat people.export-date)
exec /path/to/seatwise audit --scheduled people.csv \
  --as-of "$exported" --export "reports/audit-$exported.json"
```

Supply the CSV and date together before the job starts. Don't substitute the scheduler's date or the file's modification time. This example saves one report per export date; choose a different filename for a second run. Protect scheduler logs too: totals may include billing terms.

| Exit | Meaning for `audit --scheduled` |
|---|---|
| `0` | Summary saved. No findings need attention. |
| `3` | Summary saved. Check proposed changes, manual reviews, quarantined records, activity column gaps or withheld financial estimates. |
| `1` | Audit or export failed, for example a stale date, unusable CSV, invalid policy or existing output file. |
| `2` | Invalid command-line arguments. |

Treat `3` as a prompt to review the report, not a failed job to retry. Ordinary `audit` still succeeds when it finds changes or reviews.

### Estimate billing impact

Without `[billing]`, audits need no contract information and report no prices. To enable estimates, add your own terms to `seatwise.toml`. These **fictional** amounts illustrate the bundled sample, not Figma pricing:

```toml
[billing]
model = "prepaid"
currency = "USD"
monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
purchased = { full = 8, dev = 2, collab = 2 }
```

Use three uppercase letters for the currency and nonnegative whole numbers for all three paid tiers. Prices are monthly amounts per seat in hundredths of that currency (2450 means 24.50). View is free. Pricing never changes a recommendation.

- **`prepaid`** requires `purchased`. The report compares existing unused seats, reusable seats after the proposals and additional seats needed **within each tier**. Releasing a seat earns no mid-term credit. Potential annual renewal savings are 12 times the difference between the current monthly commitment and projected monthly needs at the same rates. This already includes unused stock; don't add its value again.
- **`per_assignment`** requires omitting `purchased`. Use it only if the next full month is billed on actual assignments. The estimate compares today's assignments with the proposed assignments, including any cost increases.

With the sample and the prepaid terms above, Full goes from 7 to 5 assigned, Dev from 2 to 3 and Collab from 2 to 1. There is **no immediate invoice reduction** and one extra Dev seat may cost USD 10.00 per month. The potential USD 822.00 annual reduction at renewal includes USD 294.00 of already unused capacity. With the same prices billed per assignment, the projected monthly cost falls from USD 201.50 to USD 157.50.

Use a complete export covering the same population as the contract. Projections assume every proposed change and leave all other assignments intact, including excluded guests and manual reviews. Quarantined records or more assignments than purchased in any tier suppress capacity and cost estimates, not the audit findings. Estimates exclude taxes, proration and price changes.

### Audit an export in Rust

Run the [library example](examples/audit.rs) with the bundled synthetic export and default policies:

```sh
cargo run --locked --example audit
```

For your own data, pass a file or another `std::io::Read` to `seatwise::read_people`, inspect `people.quarantined()`, then call `seatwise::audit(&people, &config, export_date)`. Supply the UTC date of the export, not the date you happen to run the audit. The library doesn't infer export freshness from someone's last activity.

### How audits handle evidence

Application settings and batch limits do not filter audit findings.

**Import rules.** Use a UTF-8 CSV with the [documented People columns](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests). Column order doesn't matter. Duplicate headers, missing core columns, unreadable input and a header without records stop the import. The importer sets aside rows with the wrong field count, invalid emails or unknown seats, plus **every** occurrence of a duplicate email after trimming and lowercasing. Record numbers count the header as 1, even with quoted multiline fields. Other people are still audited.

**Evidence rules.** Dates and timestamps are evaluated by UTC calendar day. A 90-day window includes the export day and the previous 89 days. A person protected by policy or in a grace period keeps their seat. Report-only guests get a keep decision; excluded guests get no decision.

For everyone else, missing activity columns, invalid or future dates, missing dates needed for grace periods and completely blank activity require review. Recent viewing with a blank corresponding edit date blocks a downgrade. Dev Mode has no edit column, so its use date counts directly. Before July 2026, Figma included Make activity in Design dates; those dates require review if they still fall within either product's window.

## Review plans and recovery

First configure the **one** provider that owns the seats: [Figma Direct](#figma-direct), [Okta](#okta) or [Microsoft Entra ID](#microsoft-entra-id). The same flags work for all three. Unlike an offline audit, these commands read live assignments. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts to its SCIM table.

Use a private directory. Seatwise creates new files only, with mode `0600` on Unix. On Windows restrict the directory's inherited permissions. Plans, snapshots and receipts omit names, emails and tokens, but IDs, record numbers and activity dates can identify people. Keep the files out of version control and shared logs, and delete them according to your retention policy.

### Save a live review plan

Enable the intended change directions and keep `dry_run = true`. Replace `figma` with `okta` or `entra` as appropriate. Use an export from **today or yesterday UTC** and its real export date.

```sh
umask 077
mkdir -p plans snapshots
./target/release/seatwise figma preview people.csv --as-of YYYY-MM-DD \
  --save-plan plans/review.plan.json
```

The plan contains **all eligible proposals**, including record numbers, provider and tenant identifiers, user IDs, seats, any group or role assignments, reasons and confidence. `--show-changes` is optional and controls only the screen. The JSON plan (up to 16 MiB) also records the export date, mapping version and SHA-256 fingerprints of the CSV bytes and effective policy. These are comparisons, not signatures.

When ready, set `dry_run = false` and supply the original CSV, date and plan:

```sh
./target/release/seatwise figma apply people.csv --as-of YYYY-MM-DD \
  --plan plans/review.plan.json --snapshot snapshots/before.json
```

Seatwise rebuilds the proposals from the CSV and **current live assignments**. An expired export, different CSV bytes, policy or mapping changes, or a different set of eligible proposals stops approval. Even reformatting the plan breaks the byte-for-byte comparison. Preview again rather than editing the file. Changing `dry_run` or report-only billing settings doesn't invalidate the plan.

**A plan is not approval.** With or without `--plan`, you must select the people to change, stay within `max_changes_per_run` and type the exact `APPLY N` confirmation in a terminal. Seatwise rechecks each assignment before changing it.

### Read an execution receipt

An approved `--snapshot snapshots/before.json` creates two files before the first change. If either path already exists or either file can't be saved, no changes are sent.

| File | What it records |
|---|---|
| `before.json` | The original selection, including previous and target seats, **even for people never reached**. |
| `before.receipt.jsonl` | Timestamped events, one JSON object per line. `approved` links the provider and ordered CSV record numbers to the SHA-256 of the snapshot bytes. |

Seatwise saves `started` before processing each person, then `result` (`verified` or `already_at_target`) or `stopped` with the remaining `not_attempted` records. A finished batch ends with `completed` and counts. A receipt write failure stops further processing.

`not_sent` means the preflight stopped a move. `source_removal_not_sent` means the destination add was accepted but Seatwise didn't send a removal. A failed PATCH, destination add or source removal distinguishes `rejected` from `unknown`. `pending` and `unverified` aren't confirmations. **A `started` event without an outcome means the result is unknown.** Don't replay a move based on incomplete history.

### Recheck a snapshot

Return to dry run. Use the matching command with the original pre-change snapshot, not the plan or receipt:

```sh
./target/release/seatwise figma verify --snapshot snapshots/before.json
./target/release/seatwise okta verify --snapshot snapshots/okta-before.json
./target/release/seatwise entra verify --snapshot snapshots/entra-before.json
```

`verify` uses **GET requests only** and checks everyone selected, including unattempted records. It works after the export expires and with earlier version 1 snapshots without receipts (up to 1 MiB and 500 people). It needs the matching provider configuration and read credentials, not the CSV or write permissions. It never changes the receipt, retries a write, resumes a partial move or rolls back.

The totals describe **current state**, not which actions Seatwise performed. Add `--show-records` to see CSV record numbers. A target must be effective in Figma and, for an identity provider, confirmed by the destination-only assignment. Unchanged sources, synchronization still pending, overlapping memberships and uncertain identities or ownership need attention. Anything short of all targets verified exits nonzero. Inspect both systems and provisioning logs before considering a new preview.

## Figma Direct

Use this only for a **commercial Enterprise** tenant you administer. If an identity provider (IdP) assigns someone's seat, leave them out of Figma Direct. SCIM tells Seatwise who is provisioned, not who controls their seat. The People CSV is still the source of activity evidence.

### Connect and preview

In Figma Admin, find the tenant ID under **SAML SSO** and obtain an authorized **SCIM Provisioning** token. This is **not** a personal access token for the regular REST API. See [Figma's SCIM prerequisites](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites).

Edit the top-level settings in `seatwise.toml` before the first table and add `[figma_direct]`. Replace the fictional tenant ID. Keep `dry_run = true` under `[safety]`.

```toml
mode = "figma_direct"
figma_plan = "enterprise"

[figma_direct]
tenant_id = "123"
allowed_user_ids = []
```

`login` takes a hidden terminal prompt, not a flag, file or environment variable. It stores the token locally by tenant and does **not** check remote access. Seatwise uses macOS Keychain, Windows Credential Manager or the Linux kernel keyring. Linux entries can expire and don't survive reboot; log in again if needed. There's no plaintext fallback. `seatwise figma logout` removes the local token after confirmation; revoke it separately at Figma.

> [!NOTE]
> `inventory`, `preview`, `apply` and `verify` read `https://www.figma.com/scim/v2/{tenantId}/Users` over HTTPS. Figma says [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts to its SCIM table. Preview never sends a seat update, but use `audit` instead if you want no remote interaction at all.

```sh
./target/release/seatwise figma login
./target/release/seatwise figma inventory
./target/release/seatwise figma inventory --show-users
./target/release/seatwise figma preview people.csv --as-of 2026-12-20
```

`inventory` checks access and counts SCIM users by seat, not everyone in the CSV. `preview` compares audit proposals with live seats and explains why changes are blocked. Both default to counts. `--show-users` reveals Figma IDs and emails; `preview --show-changes` reveals individual proposals and reasons. Keep detailed output private.

Confirm ownership independently before adding any IDs, for example `allowed_user_ids = ["42", "43"]`. Use quoted, unique decimal Figma user IDs, not emails or IdP IDs. An empty list allows **no changes**. Remove IDs before handing seat management to another system. Under `[policies]`, enable only the intended directions (`apply_downgrades` or `apply_upgrades`); both default to `false`. Preview again before applying. Offline audit findings and billing estimates still include proposals that cannot be applied directly.

### Approve a batch

Use a fresh export from the same tenant. Set `[safety]`'s `dry_run` to `false` only when ready, and check `max_changes_per_run` (default 25). Replace `YYYY-MM-DD` with the actual **UTC export date**, not the run date. Only today or yesterday is accepted for changes; Seatwise relies on the date you supply.

```sh
mkdir -p snapshots
./target/release/seatwise figma apply people.csv --as-of YYYY-MM-DD --snapshot snapshots/before.json
```

1. **Check eligibility.** Only proposed changes for SCIM-provisioned CSV members can be selected. Guests, admins, missing evidence and protected people cannot be changed. The normalized CSV email must match both the SCIM `userName` and primary email. Seatwise requires a listed ID, explicit `figmaAdmin: false` and a single known seat role matching the export. If Figma omits `active`, current SCIM membership plus the fresh provisioned member record is accepted. Explicit inactivity is never accepted.
2. **Select and confirm.** Nothing starts selected. Use the arrows and Space, then Enter to review the selected IDs, emails, seats and evidence. Type the displayed confirmation, for example `APPLY 2`. Press `q` in the selector or Enter at confirmation to cancel. An oversized selection stops the run instead of being truncated. Both input and output must be terminals; there is no unattended approval flag.
3. **Snapshot, update and verify.** Seatwise saves a new private JSON file before any write. For each selected person it queries Figma by email, rechecks identity and seat, and skips an already effective change. The only write is a [seat-only PATCH](https://developers.figma.com/docs/rest-api/scim-endpoints/#patch-users-endpoint) replacing `roles` with the target `seatType`. Seatwise then queries Figma again to verify the effective seat. It never sends `active` or `figmaAdmin`.

Figma doesn't advertise ETags or atomic batches. Avoid concurrent changes. If a check or update fails, Seatwise stops with a nonzero exit. Return to dry run, [read the receipt](#read-an-execution-receipt) and [recheck the snapshot](#recheck-a-snapshot). `figma verify` matches live inventory by native ID. Missing, ineligible or no longer allowlisted accounts require review. Use a new snapshot path for any later batch.

## Okta

Use this mode when **Okta alone controls the seats** through an existing Figma Enterprise SAML app with SCIM provisioning. Seatwise changes only Okta group memberships. It never writes to Figma in this mode. If ownership is unclear, stay in `audit_only`.

### Check the assignment groups

First check [Figma's Okta setup guide](https://help.figma.com/hc/en-us/articles/22773906477591-Manage-seats-via-SCIM-using-Okta). Seatwise doesn't create groups, rename them or configure provisioning.

- The active app must have **Create Users** and **Update User Attributes** enabled. Seatwise checks for `PUSH_NEW_USERS` and `PUSH_PROFILE_UPDATES` in the [app's enabled features](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/application/other/getapplication).
- Use exactly four **assignment** groups, in priority order **Full, Dev, Collab, View** (highest first). Each assignment profile must set only the group attribute `seatType` to the corresponding value. Check its SCIM mapping to `roles.^[type=='seatType'].value` in the core User namespace. View must grant access, not remove it.
- Use static, Okta-managed groups dedicated to this app. Seatwise rejects imported groups, groups granting admin roles or other apps, and groups reused for [Group Push](https://help.figma.com/hc/en-us/articles/25516157472791-Manage-SCIM-groups-in-Okta) on this app. It also rejects groups targeted by [group rules](https://help.okta.com/oie/en-us/content/topics/users-groups-profiles/usgp-create-group-rules.htm) or referenced by ID in their conditions.

Verify that the app provisions the intended Figma tenant and that no other workflow or policy uses these groups. Seatwise can't detect every dependency, including rules based on names or patterns. Test all four assignments with a test user before relying on the integration.

### Connect and map IDs

Set the top-level `mode` and `figma_plan` before the first table in `seatwise.toml`. Configure only `[okta]`, not `[figma_direct]` or `[entra]`. Replace these fictional values before logging in. Use the lowercase org hostname under `okta.com`, `okta-emea.com` or `oktapreview.com`, not a URL, custom domain or `-admin` host. Use the Okta app instance ID and the downstream Figma tenant ID from **SAML SSO**.

```toml
mode = "identity_provider"
figma_plan = "enterprise"

[okta]
domain = "seatwise-example.okta.com"
app_id = "0oaExample"
figma_tenant_id = "123"
auth = "oauth"
```

Prefer an [OAuth access token from Okta's org authorization server](https://developer.okta.com/docs/guides/implement-oauth-for-okta/main/). For discovery, preview and verification, grant `okta.apps.read`, `okta.groups.read`, `okta.roles.read` and `okta.users.read`. Applying changes also requires `okta.groups.manage`. Use the least privileged roles that can see all relevant assignments, rules and roles, and restrict membership writes to the four groups. Seatwise takes an existing token; it doesn't issue or refresh one. Set `auth = "ssws"` explicitly to use an Okta API token instead. There is no automatic fallback.

```sh
./target/release/seatwise okta login
./target/release/seatwise okta groups
```

`groups` contacts only Okta. Compare the printed IDs and priorities with the app's **Assignments** tab. Copy the reviewed `[okta.groups]` table into your policy. Use immutable IDs, not display names. If the live mapping changes, Seatwise stops rather than updating the policy.

```toml
[okta.groups]
full = "00gFull"
dev = "00gDev"
collab = "00gCollab"
view = "00gView"
```

Use `login --figma` for an authorized [Figma SCIM token](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites) for the same tenant. Don't rotate a working provisioning token just to run Seatwise. Both logins use hidden prompts and separate OS credential entries, not flags, files or environment variables. Login stores the token locally without testing it. `seatwise okta logout` and `seatwise okta logout --figma` forget the corresponding local entries, not the upstream credentials.

### Preview, approve and verify

Keep `[safety]`'s `dry_run = true` for preview. Under `[policies]`, enable only the directions to consider for approval (`apply_downgrades` or `apply_upgrades`, both off by default). Replace `YYYY-MM-DD` with the actual UTC export date.

```sh
./target/release/seatwise okta login --figma
./target/release/seatwise okta preview people.csv --as-of YYYY-MM-DD
./target/release/seatwise okta preview people.csv --as-of YYYY-MM-DD --show-changes
```

Preview defaults to counts. `--show-changes` reveals emails, IDs, proposed group moves and evidence; keep it private. Preview and apply read both systems. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind SCIM accounts even though Seatwise sends only GETs to Figma. Use `audit` for offline results.

Only SCIM-provisioned, non-admin CSV members with actionable evidence qualify. Seatwise matches the normalized CSV email to Figma's username and primary email, the Okta app username and Okta primary email. The active Okta user must have a synchronized **group** assignment whose `externalId` matches the Figma user ID. Exactly one mapped membership must agree with the app seat, Figma seat and export. Individual assignments, conflicts, ambiguous identities and unknown admin status block changes.

When ready, use an export from **today or yesterday UTC**, check `max_changes_per_run` (default 25), set `dry_run = false` and avoid concurrent changes. Choose a new JSON file in a private directory.

```sh
mkdir -p snapshots
./target/release/seatwise okta apply people.csv --as-of YYYY-MM-DD --snapshot snapshots/okta-before.json
```

1. **Select and confirm.** Nothing is preselected. Use Space to toggle people and Enter to review IDs, emails, groups and reasons. Confirm the app, tenant and exclusive ownership before typing the exact `APPLY N` shown. Press `q` in the selector or Enter at confirmation to cancel. Oversized selections stop the run.
2. **Save and recheck.** Before any write, Seatwise saves the selected records, provider and tenant IDs, previous and target seats and group IDs, not emails or credentials. It rechecks the assignment before each move and skips an already synchronized target.
3. **Add before removing.** Seatwise adds the destination group and verifies both memberships, their ownership and the winning seat in Okta and Figma before removing the source. For Full to View, Full must still win during overlap. For View to Dev, Dev must already be effective. **Never remove the last assignment to grant View.**
4. **Verify the result.** Success requires only the destination membership among the four, a synchronized Okta assignment and the target seat in Figma. Seatwise checks up to four times per stage, pausing two seconds between reads. A pending sync, failed check or uncertain write stops the batch with a nonzero exit and progress counts.

**If interrupted or stopped:** return to dry run, [read the receipt](#read-an-execution-receipt) and [recheck the snapshot](#recheck-a-snapshot). `okta verify` checks the linked identities, current memberships, assignment ownership, sync state and effective Figma seat. Both groups may still be present. Reconcile any partial move before previewing again.

## Microsoft Entra ID

Use this integration only when **Entra alone controls the seats** through an existing Figma Enterprise SAML app in the Microsoft commercial cloud. Seatwise reads Microsoft Graph v1.0 and Figma SCIM. It changes only Entra group memberships, never roles, users, provisioning settings or Figma directly.

### Check the app and groups

Follow [Figma's Entra setup guide](https://help.figma.com/hc/en-us/articles/22766770509591-Manage-seats-via-SCIM-using-Microsoft-Entra-ID) first. Test all four assignments, including View and overlapping memberships, with a test user in an isolated tenant. The first version supports a deliberately narrow setup:

- Require assignment on the enabled SAML enterprise app. Assign exactly four cloud-only security groups, each to one enabled user app role with value `Full`, `Dev`, `Collab` or `View`. **View must grant access.** No direct user assignments or other app grants to these groups.
- Use dedicated static groups. Seatwise checks for dynamic membership and references to group IDs in dynamic rules, directory synchronization history, role-assignable or restricted groups, nesting, parent memberships and assigned licenses. Don't use mail-enabled groups or groups shared with other resources.
- Use one active provisioning job with a successful last cycle. Sync **only assigned users and groups**, with user updates enabled, no scoping filters and no group provisioning. Map `objectId` to `externalId` and `AppRoleAssignmentsComplex([appRoleAssignments])` to the multivalued string `roles`, applied **Always**. Don't map `figmaAdmin`. If mapping `active`, use `Not([IsSoftDeleted])`. Leave fallback values for these attributes blank.

Confirm the downstream tenant and provisioning scope yourself. Requiring sign-in assignment is **not** proof of provisioning scope. Graph cannot establish every group dependency. Check access packages, privileged access, Conditional Access, outside automation and any other use of these groups. If membership could affect anything else, stay in `audit_only`.

Microsoft documents that [AppRoleAssignmentsComplex](https://learn.microsoft.com/entra/identity/app-provisioning/customize-application-attributes#provisioning-a-role-to-a-scim-app) sends a SCIM **add**, not a replace. Don't assume that removing a group removes an old role in Figma. Verify the effective seat on your test user before using this workflow. Multiple seat roles or an unexpected seat stop the move for review.

### Connect and review the mapping

Set `mode` and `figma_plan` at the top of `seatwise.toml`. Configure only `[entra]`, not `[okta]` or `[figma_direct]`. Replace the fictional directory tenant ID, enterprise application's **object ID** (not the application/client ID), and Figma tenant ID from **SAML SSO**.

```toml
mode = "identity_provider"
figma_plan = "enterprise"

[entra]
tenant_id = "11111111-1111-1111-1111-111111111111"
service_principal_id = "22222222-2222-2222-2222-222222222222"
figma_tenant_id = "123"
```

Use a short-lived **Microsoft Graph access token** from your organization's approved sign-in process. For delegated access, use `Directory.Read.All` for [assignments](https://learn.microsoft.com/graph/api/group-list-approleassignments?view=graph-rest-1.0) and directory reads, and `Synchronization.Read.All` for [provisioning](https://learn.microsoft.com/graph/api/synchronization-synchronizationschema-get?view=graph-rest-1.0). Only `apply` needs `GroupMember.ReadWrite.All` for [membership changes](https://learn.microsoft.com/graph/api/group-post-members?view=graph-rest-1.0). The signed-in account also needs appropriate directory roles and access to the groups. Restrict its write authority to those four groups. Don't grant user, directory, application role or provisioning write permissions. Incomplete evidence blocks changes.

```sh
./target/release/seatwise entra login
./target/release/seatwise entra groups
```

`groups` contacts only Graph. Compare the printed group and role IDs with **Users and groups** on the enterprise app. Copy the reviewed `[entra.groups]` table into your policy. No renaming is needed. Seatwise stops on a mapping mismatch instead of editing your file.

```toml
[entra.groups]
full = "33333333-3333-3333-3333-333333333333"
dev = "44444444-4444-4444-4444-444444444444"
collab = "55555555-5555-5555-5555-555555555555"
view = "66666666-6666-6666-6666-666666666666"
```

Use `login --figma` for a separate authorized [Figma SCIM token](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites). Don't rotate a working synchronization token just for Seatwise. Both logins use hidden terminal prompts and separate OS credential entries, not files, flags or environment variables. Login stores but doesn't test or refresh credentials. Repeat it when a token expires. `seatwise entra logout` and `seatwise entra logout --figma` forget the respective local entries without revoking the tokens.

### Preview and approve

Keep `dry_run = true` for preview. Enable only the intended directions in `[policies]` (`apply_downgrades` or `apply_upgrades`, both off by default). Replace `YYYY-MM-DD` with the actual UTC export date.

```sh
./target/release/seatwise entra login --figma
./target/release/seatwise entra preview people.csv --as-of YYYY-MM-DD
./target/release/seatwise entra preview people.csv --as-of YYYY-MM-DD --show-changes
```

Preview shows totals unless you request `--show-changes`, which reveals emails, IDs and evidence. Preview, apply and verify use Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint), which can bind SCIM accounts. Use `audit` for offline results.

Only actionable proposals for provisioned, non-admin members qualify. The normalized CSV email must match Figma's username and primary email, Entra `mail` and the user principal name. Figma `externalId` **must equal the Entra user object ID**. There is no email-only fallback. The enabled member must have exactly one mapped direct membership and matching [group-derived app role](https://learn.microsoft.com/graph/api/user-list-approleassignments?view=graph-rest-1.0), consistent with Figma and the export.

Use an export from **today or yesterday UTC**, check `max_changes_per_run`, avoid concurrent changes and set `dry_run = false` only when ready. Choose a new JSON file in a private directory.

```sh
mkdir -p snapshots
./target/release/seatwise entra apply people.csv --as-of YYYY-MM-DD --snapshot snapshots/entra-before.json
```

1. **Select and confirm.** Use Space to select people, Enter to review the evidence, IDs and group moves, and the exact displayed `APPLY N` to confirm ownership and approve. Nothing is preselected. Oversized batches stop. Seatwise saves a private snapshot of the selection, including tenant, app, user, group and role IDs, not emails or tokens.
2. **Add before removing.** Seatwise rechecks each assignment and skips a verified target. It adds the destination, then verifies both direct memberships and both app role grants. Entra has no documented seat priority during overlap. Figma must report one unambiguous source or target seat. Seatwise rechecks ownership and both grants before [removing only the original membership reference](https://learn.microsoft.com/graph/api/group-delete-members?view=graph-rest-1.0). If it can't confirm the destination, it doesn't send the removal.
3. **Verify the effective seat.** Success requires destination-only membership and app role plus the target seat in Figma. Seatwise makes up to four observations per stage, two seconds apart. A failed check, uncertain write or pending sync stops the batch with a nonzero exit. No automatic write retries, rollbacks or resumption.

### Recheck after synchronization

Return to dry run. [Provisioning cycles](https://learn.microsoft.com/entra/identity/app-provisioning/how-provisioning-works) can outlast the CLI wait. [Read the receipt](#read-an-execution-receipt) and use the original snapshot to check current state later, even after the export expires. This command sends **GET requests only**. It never finishes a partial move or approves another change.

```sh
./target/release/seatwise entra verify --snapshot snapshots/entra-before.json
./target/release/seatwise entra verify --snapshot snapshots/entra-before.json --show-records
```

The snapshot includes everyone selected, **not** just users reached before a stop. Verification reports totals for confirmed targets, pending sync, unchanged sources (possibly unattempted), overlapping memberships and manual review. `--show-records` adds CSV record numbers. Anything short of all targets verified exits nonzero. Review both systems and the provisioning logs before acting on any partial move. Never remove the last assignment to grant View.

## Configuration

`init` creates `seatwise.toml` in the current directory. `doctor` and `audit` require that file. Use `--config <PATH>` with any command to choose a different location. Edit the file to customize individual product windows or protect specific users. [`examples/seatwise.toml`](examples/seatwise.toml) documents the settings and defaults. Unknown keys are rejected, and credentials never belong in the file.

[`examples/people.sample.csv`](examples/people.sample.csv) is a small synthetic People CSV. Everyone in it is fictional, all addresses use reserved example domains, and the values are illustrative.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0. Feasibility | Confirm API capabilities, licensing, release approval and test environments. |
| 1. Audit engine | CSV audits, configurable policies, interactive CLI, local reports and billing estimates available. |
| 2. Figma Direct | Experimental Enterprise SCIM inventory, interactive approval, seat-only updates and verification available. |
| 3. Identity providers | Experimental Okta and Microsoft Entra ID group moves with independent Figma verification available. |
| 4. Automation | One-shot scheduled audits, review plans, execution receipts and read-only recovery available. Notifications planned. |
| 5. Community | Provider SDK, additional identity providers and an optional self-hosted dashboard. |

SCIM provides identity and seat information, but not the product-level activity history in the People CSV, so the CSV remains the activity source.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please read the [Code of Conduct](CODE_OF_CONDUCT.md), and report security issues as described in [SECURITY.md](SECURITY.md). For help, see [SUPPORT.md](SUPPORT.md).

## License

[MIT](LICENSE)
