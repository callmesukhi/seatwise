# Reports, billing and scheduled audits

Start with a [local audit](first-audit.md). Reports use the People CSV, policy and any explicitly supplied local evidence. They don't query live assignments or tell you which changes a provider would accept.

## Choose what to save

In a private directory, create a `reports` subdirectory. Use `e` in the audit menu or pass `--export` to save a new file and skip the menu. Replace `YYYY-MM-DD` with the UTC export date.

```sh
seatwise audit people.csv --as-of YYYY-MM-DD --export reports/summary.html
seatwise audit people.csv --as-of YYYY-MM-DD --export reports/review.xlsx --report-details records
```

**`--show` controls the screen. `--report-details` controls the file.** Looking at individual results doesn't opt you into saving them, and requesting a detailed file doesn't print the details.

| `--report-details` | File contents |
|---|---|
| `summary` (default) | Counts, proposed moves, assigned and projected seats by tier, and any configured financial estimates. |
| `proposals` | Full summary plus only proposed moves by record, with current seat, target seat and confidence. No email or individual activity dates. Choose `p` at the export prompt. |
| `follow-ups` | Full summary plus only manual reviews, with record number, current seat and evidence gaps. No email, raw invalid values, unknown header names or individual activity dates. Choose `f` at the export prompt. |
| `records` | Summary plus logical CSV record number, seat, decision, proposed target if any, confidence and evidence or review gaps. |
| `emails` | Everything in `records` plus normalized email addresses. |

Use `--show proposals` for proposed seat changes or `--show follow-ups` for manual reviews on screen. In JSON, `detail_level: "follow_ups"` means `recommendations` contains only the records to investigate. Counts and projections still describe the full audit. To [preview a Figma selection](applications.md#preview-figma-alongside-mapped-proposals), save a portfolio JSON rather than a standalone People report.

Record 1 is the header. A multiline CSV record counts once; excluded and quarantined records leave gaps. Record numbers can identify people when combined with the source file. Even summaries can contain contract prices. Use a new filename every time. Files are created with mode `0600` on Unix; restrict the parent directory's permissions on Windows. Keep reports out of version control and shared logs.

| Extension | How to use it |
|---|---|
| `.html`, `.md` | Read a standalone HTML file offline or view a Markdown document. |
| `.json` | Read the summary, `seats`, `transitions` and billing fields. `recommendations` appears only for detailed reports. |
| `.csv` | Filter the `section` column for `audit`, `usage`, `transition`, `seat`, `billing` or `recommendation`. Formula-like emails get a leading apostrophe. |
| `.xlsx` | Open the workbook in a spreadsheet application that recalculates formulas. Emails are text. For data beyond Excel's precision or size limits, use CSV or JSON. |

## License utilization

Every report counts assignments and projections per tier for all accepted people and separately for guests, even those excluded by policy. **Active paid** is the number of paid assignees with at least one dated use or edit in that product's configured window. Views count as use, not proof that a paid license is required. Missing dates don't prove inactivity. `non_scim_changes` counts proposals without affirmative CSV provisioning, not the total blocked by a live provider.

For named department totals, add `--directory directory.csv --departments` to an audit with `--export`, or just `--departments` for a single Figma profile with a [saved directory](applications.md#save-figma-evidence). Only matching export-day department evidence is used; missing evidence has a separate row. Department names and small groups can be sensitive, so they are opt-in, never printed in the summary or included in scheduled reports. JSON uses `usage` (absent tiers have zero assignments); CSV uses section `usage` with the population in `target`.

## Estimate billing impact

Without `[billing]` there are no price estimates. Use a complete export for the population covered by the contract. The starting inventory counts **all accepted rows**, even excluded guests. The projection assumes every proposed move and leaves all other seats unchanged. If any records are quarantined or assignments exceed purchases in any tier, Seatwise withholds capacity and cost estimates but still makes recommendations.

For a named Figma profile, use [subscription setting 4](applications.md#update-a-subscription) to compare rates against the saved export before saving. In Rust, `summary.with_billing(config.billing())` recalculates the financials without reevaluating the decisions. To try the calculation manually, add this table to a **copy** of the [example policy](../examples/seatwise.toml). These are fictional amounts, not Figma prices:

```toml
[billing]
model = "prepaid"
currency = "USD"
monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
purchased = { full = 8, dev = 2, collab = 2 }
```

Use a three-letter uppercase currency and whole, nonnegative monthly prices for all paid tiers. Prices and `_cents` fields in exports are hundredths of the currency (2450 means 24.50). View is free. Negative savings mean a cost increase.

For the [sample](first-audit.md#try-the-sample), Full assignments fall from 7 to 5, Dev rises from 2 to 3 and Collab falls from 2 to 1. What that means depends on the contract:

- **Prepaid:** set `model = "prepaid"` and include `purchased`. Moving to View [doesn't reduce a subscription mid-term](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Three Full seats would be reusable, but they don't cover the extra Dev seat, which could cost USD 10.00 per month. Immediate savings are zero. Potential renewal savings are `(226.00 - 157.50) × 12 = USD 822.00` per year, **including** USD 294.00 of already unused capacity.
- **Per assignment:** set `model = "per_assignment"` and remove `purchased`. Use this only if the next full month is billed on actual assignments. At the same rates, the projected monthly cost falls from USD 201.50 to USD 157.50.

The estimates assume unchanged prices and exclude taxes and proration. Prices never change a recommendation.

[Monthly review](first-audit.md#monthly-review) recalculates projections after temporary exclusions. With Figma Direct, Okta or Entra live checks and valid billing terms, the terminal compares **all remaining proposals** with **only those passing individual provider checks**, before the batch limit. The latter is a scenario, not approval or a guarantee that writes will succeed. Before confirmation you see the cost of just the selected subset. The exported report always uses all remaining proposals, not the live subset. Use snapshots and receipts to track actual outcomes.

## Private history and dashboard

```sh
seatwise history --report reports/nov.json --report reports/dec.json \
  --snapshot snapshots/batch.json --dashboard reports/index.html
```

Choose one summary JSON per UTC month for the same population and comparable product windows. Seatwise sorts the exports, checks seat and transition totals and rejects duplicate months or detailed reports. Older summaries may not have activity counts. Monthly points are snapshots, not unique users across months. A partial inventory is flagged. No employee database or background collection is involved.

Use `--snapshot` repeatedly to include change batches, with or without reports. Keep the corresponding `.receipt.jsonl` beside each original pre-change JSON. Seatwise checks the snapshot digest, approval, attempt order and results. A missing terminal event means interruption, not success. The digest ties the files together but is not a signature. Use `--show-records` for record numbers and transitions **in the terminal only**. Use provider `verify` for live status.

To check the original files against independently retained digests, use [`check-receipt`](approvals.md#check-an-archived-execution-receipt). Unlike `history`, this checks the full saved preview for a plan-linked approval and distinguishes completed batches from stopped or interrupted ones by exit code.

For plan-linked approvals, [capture independent Figma exports](approvals.md#compare-independent-figma-exports) with `capture-observations` or guided task **34**. Keep the manifest digest private and separate. Later, `check-receipt --observed` reports selected and unselected outcomes without printing that digest. An unexpected change outside the selection requires investigation even if every recorded operation succeeded.

With [separately pinned Okta or Entra observations](approvals.md#check-independent-okta-or-entra-assignments), v4 also reports `observations.idp.selected` and `observations.idp.excluded`. These count the same proposals from the upstream perspective. Don't add them to the Figma population or treat an absent `idp` section in an older report as a match.

With [original audit inputs](approvals.md#reproduce-original-audit-decisions), v5 reports `policy.selected`, `policy.excluded` and `policy.other_proposals`. Only requested observation layers appear. Even a completed receipt with matching seats needs investigation if the reviewed reasons or confidence don't reproduce.

`--dashboard` creates a new, standalone, read-only HTML file without scripts, external requests, department names or individual records. Expand a month for assignments, guest consumption and projections. Add `--financials` to include monthly cost and savings comparisons in both the terminal and dashboard (one currency, no conversion, negative savings are increases). Costs are omitted by default.

Open the dashboard locally or put **only that file** behind authenticated HTTPS on a private static host. Do not serve the reports directory. No access control is built into the file.

## Schedule an offline audit

For multiple saved profiles, first [check the entire workspace](applications.md#check-all-scheduled-audit-inputs) with `seatwise app check --all`. This does not write a report. Exit 3 from the **check** means blocked inputs, unlike exit 3 from the **audit** below. Add `--expect-scope approved.json` to both the check and `audit --all --scheduled` to stop if any application/workspace pair differs from a trusted full summary.

Use cron, launchd or Task Scheduler to run `audit --scheduled` **once per completed export**. Seatwise doesn't install a job, fetch data, read credentials or contact providers, even in a live management mode. It requires the CSV, the actual UTC export date (**today or yesterday**) and a new report path. It never prompts and rejects both `--show` and `--report-details`.

For example, put `seatwise.toml`, a complete `people.csv`, its export date in `people.export-date` (one line, `YYYY-MM-DD`) and a `reports` directory in a private working directory. Point a Unix scheduler at a script like this, replacing both absolute paths:

```sh
#!/bin/sh
set -eu
umask 077
cd /path/to/private-directory
exported=$(cat people.export-date)
exec /path/to/seatwise audit --scheduled people.csv \
  --as-of "$exported" --export "reports/audit-$exported.json"
```

Supply the CSV and date together before the job starts. Never substitute the scheduler's clock or the file modification time. This example saves one report per export date; choose a different filename for a second run. On Windows, set the task's working directory and use the absolute path to `seatwise.exe`. Protect scheduler logs too.

To prevent yesterday's file from standing in for a missed refresh, add `--expect-date YYYY-MM-DD` to `audit --scheduled` and [the portfolio check](applications.md#check-all-scheduled-audit-inputs). This compares the actual date of each selected inventory with the required batch date. It does not replace `--as-of`, change the freshness window or select an older inbox file. A mismatch exits 1 from the audit without saving a report.

For a recurring job with different vendor reporting days, [require today or yesterday per profile](applications.md#require-a-different-day-per-profile) instead. The rule applies to named profiles, not a standalone People CSV.

| Exit | Meaning for `audit --scheduled` |
|---|---|
| `0` | Summary saved. No findings need attention. |
| `3` | Summary saved. Check proposed changes, manual reviews, quarantined records, activity column gaps or withheld estimates. |
| `1` | Execution failed, for example a stale date, unusable CSV, invalid policy or existing output file. |
| `2` | Invalid command-line arguments. |

Treat `3` as a request to review the report, **not** a failed job to retry. Ordinary `audit` still succeeds with findings. Never schedule provider changes: [approval requires a terminal](approvals.md).

### Delivered exports

For saved application profiles, use [`seatwise app deliver`](applications.md#deliver-an-inventory) to validate and copy each completed CSV to its own inbox. Stop on delivery failure even if a previous file still qualifies. Run the portfolio check after all deliveries succeed.

An administrator or trusted delivery job can finish writing a complete export outside a private inbox, then atomically rename it to `people-YYYY-MM-DD.csv` using the **actual UTC export date**. Run `seatwise audit --scheduled --inbox incoming --export reports/new.json` with a new output name each time. Seatwise chooses today's file over yesterday's, refuses future, malformed or non-regular deliveries, and never substitutes an older file for a broken new one. It cannot authenticate filenames; restrict write access. This does not scrape Figma or download a People CSV.

### Optional aggregate notifications

Set `webhook_url = "https://notify.example.com/hooks/seatwise"` at the top of the policy, replacing the example with a trusted receiver. Use a lowercase DNS name and a non-secret path of lowercase letters, digits, underscores, hyphens and slashes, with no query, fragment, embedded credentials or custom port. Use a **dedicated** bearer token for that exact URL, not a provider credential. Forget it before changing the URL.

```sh
seatwise notify send --report reports/dec.json --preview
seatwise notify login
seatwise notify send --report reports/dec.json
seatwise notify send --snapshot snapshots/batch.json --preview
seatwise notify logout
```

Only `notify send` without `--preview` makes a request. It POSTs one JSON object with `version: 1`, the UTC date and either `event: "seatwise.audit"` with totals (audited, excluded, quarantined, changes, reviews, keeps, activity gaps) and a `limited` flag, or `event: "seatwise.batch"` with recorded outcome counts and an `interrupted` flag. No raw reports, identifiers, organization labels, prices or reasons are sent. Counts can still be sensitive for small groups. A 2xx response indicates acceptance, not delivery to a person. No redirects or automatic retries.

For automation, explicitly invoke `notify send --report` only after the scheduled audit returns 0 or 3, with that run's new JSON path and the same OS credential store. `--preview` prints only the payload and never reads credentials. Scheduled audits themselves stay offline.

### Supplemental Activity Logs

Only Enterprise organization admins using their own [internal OAuth application](https://developers.figma.com/docs/rest-api/activity-logs/) with `org:activity_log_read` should use this integration. At the **top** of the policy set `figma_plan = "enterprise"` and `activity_org_id = "123"` with the real organization ID, not the SAML tenant. Keep the extract restricted to authorized admins.

```sh
seatwise activity login
seatwise activity fetch --from 2026-09-01 --through 2026-12-20 --out reports/dec.activity.json
seatwise --directory directory.csv --activity reports/dec.activity.json audit people.csv --as-of 2026-12-20
seatwise activity logout
```

`fetch` alone makes [paginated GETs](https://developers.figma.com/docs/rest-api/activity-logs-endpoints/) for `fig_file_create` and `fig_file_duplicate`. It keeps just the latest UTC day per identified, non-support actor, not names, emails, IP addresses or file data. A current-day extract stops at collection time. The through date must match the CSV. Use the same flags on preview and apply; review plans bind the evidence. Recent [creation or duplication](https://developers.figma.com/docs/rest-api/activity-logs-action-types/) within either the Design or FigJam window, or missing verified directory IDs, prompts review for unprotected users. These events don't distinguish products, cover edits or prove paid usage. No event is never evidence of inactivity. The People CSV remains required.
