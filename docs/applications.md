# Application workspaces

Run `seatwise` in a terminal, or search `seatwise app catalog [text]`. Work in a trusted private directory per organization. Keep the `seatwise.d` subdirectory and all reports outside source control. Profile and CSV paths are relative to the **working directory**, not the profile. Profiles contain no credentials. Keep the same working directory in scheduled jobs.

To use the [home workspace](install.md#open-your-home-workspace) instead, start with `seatwise home` or type `:home` in the application menu. This requires a terminal and confirmation. It doesn't migrate profiles or change where scripts look for settings.

Save each profile, shared agreement and Figma policy as a regular UTF-8 TOML file up to **1 MiB** including comments. This keeps Figma policies within the [receipt replay limit](approvals.md#reproduce-original-audit-decisions). If a file is too large, keep the original privately and remove redundant comments from a working copy, not protections or ownership rules. Recheck settings pins and review any prior decisions before using the copy.

### Choose an application in the terminal

Choose **0** to compare plans without creating a profile or **1** to connect. Search by name, key or category, or press Enter to browse eight results at a time. Use `n` and `p` to page, `/` to search again, or Enter at the selection prompt to cancel. Choose a displayed number or type a matching key. If nothing matches, `custom` starts with your own CSV and rules. For CrowdStrike, Jamf and Workday, **1** opens a [quantity comparison](#compare-contract-quantities) instead of creating a profile.

When connecting, accept the suggested profile key or enter a new one for a separate subscription. Choose a plan by number or key, or `0` when unsure. Enter keeps the current plan (`unknown` on a new profile). Type `-` at either prompt to cancel. At the plan prompt, `?` compares editions, `?NUMBER` or `?KEY` previews one and `?0` shows the fallback. If no editions are listed, `?` also shows the fallback. A preview never selects a plan or saves a file.

For mapped apps you can type an unlisted edition key. Verify its capabilities independently. Choose the system that controls the license by number or owner key, or leave `manual` if unsure. This routes review, not permission to change access. When connecting Figma without an existing policy, [the plan determines which setup options appear](first-audit.md#guided-setup).

For **Figma**, Enter selects the displayed policy path, `:file` selects an existing policy and `:new` starts a dedicated one. Use separate files for different protection rules or commercial terms. Sharing a policy shares future edits, **not** a single invoice. Guided setup saves a known provider tenant ID on the profile and rejects duplicate workspaces, known tenants and shared inventory inboxes. Without a tenant ID, check the subscription independently.

With a dated People CSV or fresh inbox delivery, setup previews the read-only audit and checks the other Figma profiles' available inventories for byte-identical exports (64 MiB per file). Resolve unreadable inputs, duplicates or quarantined rows before saving. Different bytes alone don't prove separate populations. After confirmation Seatwise rechecks the policy, evidence and conflicts. It saves paths, not copies or approvals. Without a current export it can save settings only; verify the evidence later.

After setup the home screen shows common audit and reporting tasks. Type `?` for the full menu or `?` followed by words to search task names and hints, even before setup. For example, `?verify csv` shows **13** and its `:verify` option. `?okta drift` shows **21** and `:drift`. Search ignores case and matches all words in any order. It never runs a task or searches your data. Enter the task number or workspace shortcut separately, or press Enter to quit. Existing task numbers and saved profile keys work without expanding the menu.

At the inventory prompt, enter a complete CSV path and its actual UTC export date, type `:inbox` to [receive recurring deliveries](#deliver-an-inventory), or press Enter to choose later. For mapped apps, enter `?` to inspect the columns and date requirements of each eligible source without selecting one. You can correct an invalid or future date, an unavailable inbox or a missing People or `:csv` file without restarting setup. Enter at the date or inbox directory prompt cancels the operation. To switch sources after setup, use **10** then setting **1**. Skipping the prompt while editing preserves the previous source.

If you skipped inventory during setup, use the **profile key** printed by `app add`, not the vendor name. For example, `seatwise app check sales` lists the requirements for `sales`. Choose **13**, enter `sales`, then **5** for a blank roster. A starter CSV contains only headers. Fill every assignment, including protected users. For a complete mapped inventory, run `seatwise audit --app sales inventory.csv --as-of YYYY-MM-DD` with the real filename and UTC date. For a roster that needs a separate report, use **13** to combine them first. Choose [**`:use`**](#save-the-first-inventory) to preview the result and set up portfolio audits without retyping the date.

### Find a saved subscription

Choose **2** (audit), **4** (review), **9** (requirements), **10** (settings) or **23** (follow-ups). At the profile prompt, `?figma west` searches the profile key, workspace, application name, catalog key and category for both words. Type `?` to clear the filter or `:n` and `:p` to page. Enter a displayed number or a matching profile key, even if only one matches. Press Enter to return home.

These tasks use the same search but only list subscriptions with compatible settings:

| Task | Required settings |
|---|---|
| **12** Estimate peak overages | A standalone prepaid contract with `contract.true_up`. Set the terms in **10**, setting **6**. |
| **13** Prepare evidence or **31** Compare connector outputs | A mapped profile. Use **2** for Figma People. The `:formats` and `:collector` shortcuts in **13** also work without profiles. |
| **20** Compare ownership | Independent grants (**10**, setting **11**). Provider shortcuts then filter by directory, assignment type and required checks. Direct readers need a pinned direct map. |
| **29** Check or deliver an inventory | A saved inventory inbox (**10**, setting **1**). Supply an actual export from today or yesterday UTC. Confirm the offline check, then press Enter at the preview to leave the inbox unchanged. |

Search checks settings, not the evidence files or credentials. In **20** and **23**, `*` always means the **whole portfolio**, not the filtered results. An individual ownership check accepts a one-time inventory. For `*` in **20**, every profile with grants needs a saved inventory source; mapped profiles without grants are reported separately.

The inventory column shows the configured source, not whether the file exists or is current. If it's `not set`, a single-profile audit accepts a one-time CSV without changing settings. Press Enter at the path or date prompt to cancel without writing a report. At the path prompt, enter [`:use`](#save-the-first-inventory) to preview a private copy instead. For mapped applications, `:prepare` cancels the audit and opens that profile's import options. Start the audit again when the CSV is ready.

An all-profile audit needs a saved CSV and date or inbox for **every** profile. Seatwise returns to the menu if setup is incomplete rather than skipping profiles or reporting partial totals.

### Plan collection before an audit

Use `:setup` at home or `seatwise app list --setup` to see what to collect for a **combined** audit. Plain `app list` still shows the short profile list. The home screen names up to five profiles without a saved source. Use **10**, setting **1**, to save a CSV and export date or an inbox.

```sh
seatwise app list --json
seatwise app check sales
seatwise app check --all
```

The first command reads settings only. `collection_plan` JSON v1 contains `catalog_version` and `profiles` keyed by local profile name. An empty workspace returns an empty `profiles` object. A missing inventory is fine; invalid settings, a missing Figma policy, broken add-on links or incomplete agreement bindings stop the plan rather than returning partial results.

| Field | How to use it |
|---|---|
| `inventory` | `null` means no default source. `csv` and `inbox` denote configuration, not a delivery or a freshness check. |
| `formats` | `people` means Figma's People CSV. `mapped` means a completed roster. Other keys are `app import --format` choices. |
| `required_import` | A non-null key is mandatory. A pinned collector requires `signals-v2`. Multiple editions for one Google customer or Microsoft tenant require separate native imports with disjoint holders on the same UTC day. |
| `api_signal` | The date `app fetch` can supply for this setup, or `null`. For example, Outreach needs a compatible account and policy even when the catalog lists conditional API support. |
| `inventory_reader` | Optional assignment collection command, not evidence of use. For example, `microsoft-licenses` collects E3/E5 assignments, not workload activity. |
| `google_licenses_limit` | When present, the maximum holders for [individual Directory lookups](#complete-a-workspace-edition-with-directory-lookups) with local Licensing pages. This produces a native inventory even when `api_signal` is null for a multi-edition customer. |
| `grant_inputs`, `supplements` | Required assignment layouts and other settings that need evidence, such as a separate provider check or linked add-on. |
| `billing`, `shared_invoice`, `renewal` | Pricing model if configured, whether the invoice is shared and whether renewal terms are saved. Shared renewal terms belong to the agreement. |

Use `app check sales` for that **individual** profile's headers and periods. A single-profile option may not qualify for the combined audit. If a pinned collector conflicts with a required native import, the plan stops. Audit those subscriptions separately rather than bypassing the pin.

Prepare mapped evidence with **13**. Of the three commands above, only `app check --all` opens inventories and evaluates scheduled readiness. None contacts vendors or reads credentials. Keep the plan private: it names profiles, declared plans and owners, but omits account IDs, file paths, people and prices.

### Plan scheduled collection

Type `:days` at home or run `seatwise app list --scheduled` **before collecting evidence**. For automation:

```sh
seatwise app list --scheduled --json
seatwise app list --scheduled --expect-date YYYY-MM-DD --json
```

The calendar plans a run **today in UTC**. Each profile can use today or yesterday unless `scheduled_day` restricts it. `--expect-date` adds a requirement for every profile; it never overrides the saved setting. Use `app edit PROFILE`, setting **17**, to change the schedule.

Read the dates as **inventory dates**, not instructions to run every reader today. For example, Outreach can read today's sign-ins, not yesterday's snapshot. If tomorrow's audit needs yesterday, collect and retain today's inventory now. For Slack Enterprise+, both the reader and the native activity report need a completed day. Microsoft 365 Copilot needs the actual report refresh date, even when both dates are listed. Never relabel an older report.

`collection_calendar` JSON v1 lists local profile keys under `profiles`. For each key:

| Field | Meaning |
|---|---|
| `dates` | Each permitted UTC date lists file `formats`, plus the activity `api_signal`, `inventory_reader` and optional `google_licenses_limit` available **if invoked on the run day**. A null or absent reader doesn't exclude a valid earlier delivery. |
| `api_date`, `inventory_date` | The eligible reader's date rule, even when no allowed day fits. `null` means no such reader for the combined audit. |
| `same_day_group` | Profiles sharing a non-null key must use the same date. Linked add-ons and editions in the same tenant or customer can join a group. Its label is the first local profile key in sorted order. |
| `shared_invoice_dates` | Dates common to members of that invoice after enforcing required links. `null` means standalone. An empty list means no shared estimate, not necessarily a blocked audit. |

Exit **3** means at least one profile has no compatible date (`dates` is empty). Other profiles remain visible. Exit **0** means no date conflict, **not** that the audit is ready. The calendar does not open inventories, check the saved CSV's age, select inbox files, verify permissions or contact vendors. Use `app check --all` after delivery with the same optional `--expect-date`. A newer inbox file still takes precedence; Seatwise does not search backwards for a matching date.

### Map an existing CSV

When connecting `custom`, type `:csv` at **Last-use date columns**. Choose a complete local [assignment inventory](#evidence-contract), not an activity log. The picker displays the first record as headers, so check that the file has a header and contains no personal information in it. Use a regular UTF-8 CSV up to 64 MiB with at most 256 distinct, nonempty headers of up to 128 bytes each. Avoid `@` and control characters.

Try [the sample](../examples/licenses.sample.csv) with the export date `2026-12-20`:

1. Choose **1** for email, **2** for license, **4** for protection, **3** for assignment date and **5,6** for last login and use. Confirm the mapping. The numbers are original column positions, even when reserved fields are hidden. The profile stores names, so later exports can reorder columns.
2. Keep the default windows and manual owner. Optionally display license keys and assignment counts (first 25 keys). Set `pro` to `downgrade` to `basic` with premium column **7** (`last_premium`). Add `basic` with `keep`, then finish. Skip window overrides, pricing and renewal.
3. Expect **2 proposals, 1 review and 2 keeps**. One assignment lacks a usable `last_use` date. The preview uses the ordinary audit rules and any supplied contract and ownership evidence. It shows totals, not individual rows. Missing dates do not prove inactivity.

**Try a different policy on the same data.** Choose only **5** as general activity, **7** as premium use and **6** as a bundled service lost in a Pro downgrade. Recent service use protects the assignment even when the premium date is old. Set `last_login` to 45 days, `last_premium` to 180 and `last_use` to 120, with 365 verified days in this example. Expect **1 proposal, 1 review and 3 keeps**. Increase just `last_use` to 300 days: now there are **0 proposals, 1 review and 4 keeps**. The blank date still needs review.

Use original column numbers for bundled services, separated by commas. The premium prompt also accepts an exact nonnumeric header. You can reuse a column across tiers, but not for different purposes within a tier. Each column has one window across the subscription. Confirm coverage for **all** mapped dates, including services you added.

If you opt to show assignment counts, each pricing prompt shows how many seats of that tier are in the CSV. Use the contract for purchased stock, minimums and allocation caps. The preview shows projected assignments and, for finite prepaid tiers, unused seats now, reusable seats after the proposals and extra purchases needed. If pricing is withheld, check the stated reason before relying on any forecast. Declining the counts still lets you preview the overall cost.

Press Enter at a required column selection or decline either confirmation to cancel. Enter skips optional premium and bundled dates. Saving keeps the settings, CSV path and date, not a copy of the data. Setup rejects a file that changed during the preview. Future audits read the file again. Use the ordinary typed mapping instead to configure a subscription without a file or start with a scheduled inbox.

### Save Figma evidence

If you use a [trusted directory](first-audit.md#trusted-directory-evidence) to protect groups, enforce department minimums or reconcile supplemental file activity, save the paths on the **individual Figma profile**. For example, with an Enterprise policy that specifies `activity_org_id`:

```sh
seatwise app add figma --name design --config seatwise.toml --account 123 \
  --csv people.csv --as-of 2026-12-20 \
  --figma-directory verified.csv --figma-activity activity.json
seatwise app check design
seatwise audit --app design
seatwise audit --all
```

Omit `--figma-activity` for directory-only use. Guided setup offers a directory after the inventory prompt, then an extract if the policy supports it. When no tenant is bound, you can supply the numeric Figma tenant ID for [scheduled identity checks](#check-figma-assignment-continuity). It is **not** the Activity Logs organization ID.

For existing profiles use `seatwise app edit design` setting **3**, or set top-level `figma_directory` and optional `figma_activity` paths in the profile. The editor keeps the activity setting on Enter. Use `-` and confirm to stop requiring a source. This doesn't delete any exports or remove the tenant binding. A settings check reports requirements, not the contents or paths of the files.

Unlike an ad hoc `--directory`, the saved CSV (up to 64 MiB) must match **every** People row, including guests and administrators, with a unique native Figma ID and independently verified email on that exact UTC day. Extra identities, missing verification or quarantined records stop the audit. Unknown group or department information still needs review when required by policy.

The optional local `activity fetch` extract (up to 16 MiB) must match the policy's organization, end on the People date and reference only verified directory IDs. Investigate unmatched actors, including former members, rather than deleting rows to force a match. A recent creation or duplication can block a downgrade for review. Missing events never prove inactivity. This never fetches data automatically.

Refresh these files before delivering a new People export, including for an inbox. A named audit uses the saved requirements even with a different People file and date. Don't combine them with one-off `--directory` or `--activity` flags. The home view, portfolios, scheduled checks, delivery and offline `Workspace` use the same sources. Changing either file, even without changing totals, requires a new detailed portfolio audit before preview. These settings do not carry into standalone provider commands: supply independent evidence there explicitly.

## First mapped audit

From a checkout or bundle with fictional data:

```sh
mkdir seatwise.d
cp examples/custom.toml seatwise.d/training.toml
seatwise app list
seatwise audit --app training
seatwise audit --app training --show changes
```

Expect five assignments, two manual proposals, one review and two keeps. For your own application, use `seatwise app add custom --name sales --workspace west --plan team --owner okta --signal last_login --signal last_use` and edit `seatwise.d/sales.toml`. Choose a distinct profile per subscription. Use lowercase keys beginning with a letter, followed by letters, digits or hyphens. Use `[policy.licenses.pro]` etc. as in the example. Unknown tiers are review-only. A declared plan or owner is not proof of permission, provisioning or identity.

Pass a new CSV and `--as-of YYYY-MM-DD` together or configure `inbox` for trusted `people-YYYY-MM-DD.csv` deliveries. A saved date is the **export date**, not a rolling override for a changing file. `audit --app sales --scheduled --export new.json` accepts only fresh inputs, has no network access and returns 3 for findings. Mapped reports are JSON. The screen and file default to totals independently. `--show changes|reviews|keeps|all` reveals personal data; `--report-details records|emails` opts into private detail in the file. A record number is not an identity.

### Review proposals without activity dates

Use `--show proposals` to see the original CSV record numbers, or `--report-details proposals` to save them. The screen and file choices are independent. Both keep the full totals but list **only proposed changes**. For the [sample](#first-mapped-audit), records 2 and 3 are proposals. Record 4 needs investigation and can't be selected.

```sh
seatwise audit --app training --show proposals
seatwise audit --all --report-details proposals --export proposals.json
seatwise review --all --from proposals.json --select training:3 --preview
seatwise review --all --from proposals.json --select training:3 --export queue.json
```

The last two commands require a fresh inventory, not the historical sample. Choose records from the exact audited CSV, counting the header as record 1. Seatwise rechecks the original evidence, even for fields omitted from the report. No email, user or grant ID, activity column name or individual activity date is needed in these files. **Keep them private**: they still contain record numbers, export dates, local keys and any financial projections.

Mapped proposals show the license, action, optional destination, owner type, classification, reason and access-loss warning in JSON. Figma portfolio proposals show the current seat, destination and confidence; they are [preview-only](#preview-figma-alongside-mapped-proposals). Access-loss selections still require `--include-access-loss`, even for a preview.

A proposal-only report produces `manual_review_only` v2 worklists and `manual_portfolio_review_only` v2 bundles. They omit individual activity dates and signal names, including bundled headers. Check the private policy and original evidence before acting. For v1 worklists with activity details, optional `--emails` or a separate `--middleware` request, start with `--report-details records` or `emails`. `verify` checks both manual versions against the original inputs. Don't mix versions in one bundle. A verification template is a separate, more sensitive file containing application user IDs.

### Investigate manual reviews

Choose **23** in the home menu, then a profile key or `*` for all saved inventories. Leave the output path blank to view the list without saving a file. For the same view in scripts:

```sh
seatwise audit --app training --show follow-ups
seatwise audit --all --report-details follow-ups --export investigations.json
```

In the sample, check **record 4, column 6**: the `last_use` cell is blank. The header is record 1. Count logical CSV records, not lines, and use the exact file audited, including any joined activity columns. A new export can reorder both rows and columns.

The screen and file options are independent. Both keep the full audit totals, including configured estimates. Only manual reviews appear in the individual list. Mapped JSON records include the license, classification, reason and `unresolved_activity`. Each unresolved signal gives its kind and one-based `csv_column` (`null` for an absent column), not its header, value or date. An unresolved date can be invalid, earlier than assignment or ambiguous at a cutoff. A review can also have complete dates: check the reason for concerns about ownership, inactivity or paid-feature use. [Figma follow-ups](reports.md#choose-what-to-save) use the current seat and evidence gaps.

Keep the report private. Record numbers can identify people with the roster. These files omit review IDs and cannot be used for `review --from`, verification, scheduled output or aggregate history. Correct evidence at its source and audit again. No follow-up moves a license or counts as a saving.

### Update a subscription

Choose **Edit subscription settings** or run `seatwise app edit training` in an interactive terminal. Update one setting at a time: the inventory and its UTC export date, renewal terms, mapped inactivity and handoff limits, pricing or prepaid peak terms. Updating one tier keeps other rates and terms. Replacing pricing rebuilds the entire contract from the policy's license keys, including any meters, and resets peak terms and access-loss release assumptions. Figma pricing and policy remain in the separate Figma configuration.

For **Figma**, run `seatwise app edit design` with your profile key and choose **4**. Enter leaves pricing unchanged. Otherwise choose prepaid or per assignment, then enter [all three paid rates](reports.md#estimate-billing-impact) and any prepaid quantities. Review the policy path and proposed terms. Confirm only if they also apply to standalone audits using this policy. No inventory or live access is required.

If you saved a CSV or inbox, opt in to **Preview costs** to compare current and proposed pricing against the same assignments and proposals. This reads the local export and any saved directory and activity evidence, checks the saved roster pin if present, and shows aggregate estimates for the export date. Incomplete inventory or insufficient prepaid stock withholds estimates, not recommendations. A changed export, policy or evidence at confirmation stops the save. Skip the preview to configure pricing before data arrives.

Use a regular `.toml` policy directly in your working directory. The editor refuses symbolic links, hard links on Unix and policies referenced by another profile in this workspace. For separate subscriptions using one file, first make a private copy, verify its tenant and protections, and change the appropriate profile's `config` path to the copy. The editor rechecks for conflicts before saving. It backs up the exact policy alongside it, appends first-time billing or rewrites the file to replace existing billing, and leaves the profile unchanged. Replacing billing keeps nonbilling settings but not comments or formatting. Check `seatwise contracts list`, repeat the audit and review any [scheduled settings pin](#check-scheduled-settings) before the next run.

For **mapped subscriptions**, choose **4** for a new contract, **5** for a tier or **14** for a commitment across tiers. With a saved source, choose **Preview costs** before the separate save confirmation. Seatwise evaluates assignments, protections and proposals once and prices them under both sets of terms. Each forecast uses its own metered statement (regular file, up to 64 MiB). Check peak charges separately with `contracts true-up`.

Guided setup and editing protect combined audits for [Google Workspace editions](#combine-editions-for-one-google-customer) and [Microsoft 365 suites](#microsoft-365-suite-licenses) sharing an account. Use distinct editions with native imports, not a pinned external collector. Google pricing can cover only the named tier, without meters, unlimited stock or access-loss terms. Microsoft 365 suite pricing isn't supported. The editor rechecks these settings before saving, even without an inventory or price preview. If existing editions already conflict, you can repair them in stages. Check `seatwise app list --setup` afterward. The audit still needs same-day native inventories with no overlapping users.

The monthly difference compares costs **before any seat changes**. For example, in [the sample](../examples/custom.toml), changing Pro to 2500 cents and six purchased seats increases monthly cost from USD 109 to USD 154. The larger annual renewal opportunity (USD 756 instead of USD 378) is measured against that higher bill. It is not a saving from switching contracts. Different currencies or a missing estimate prevent a cost comparison.

For a shared invoice, the preview includes **all** members and their proposals, not just the profile being edited. Missing profiles or unreadable evidence stop the preview. Different inventory dates, missing rates needed by the audit or a breached allocation cap withhold the affected invoice estimate. Seatwise checks saved roster expectations and rechecks the reviewed settings and evidence before saving. No proposal is approved or applied. Skip the preview to edit without reading inventories.

If the [register](#contracts-and-deadlines) shows a missing rate, check whether your subscription includes that tier. Choose setting **5** and enter its exact policy key to add a rate without replacing pricing. Confirm the currency and model, enter the negotiated terms, then confirm the backup and save. Existing discounts apply. This does not enroll the new tier in a shared commitment or peak billing, configure volume bands or planned additions, or assume that loss of access frees a license. If those terms apply, complete them separately before using estimates. Declining either confirmation leaves the profile unchanged.

For a mapped profile, choose **9** to change header names or ordinary activity columns. Choose **10** to add rules, or explicitly replace an existing proposal, its destination and premium column. This preserves included services, base requirements and contract terms. Configure a downgrade's destination as `keep` in the same edit. Check pricing for any new tiers. Clear overrides for retired columns in **8** first. If you add a signal to an inventory with declared coverage, reconfirm how many days all sources cover. Regenerate any joined CSVs after remapping.

Choose **12** to correct the plan on the **same account**. Check the displayed capabilities and provisioning limits. The editor rejects incompatible rules and configured readers. Revise the rules first if needed. Reconfirm any declared coverage. Changing the plan retains mappings, rules, owner and grant settings, detaches the inventory and impact file, and drops commercial terms and the usage source unless you explicitly keep them. Check all grant and usage exports against the new plan.

Choose **13** to bind, replace or clear an account and start over on the same profile key. This runs setup for a **new workspace** so older reports cannot be compared as the same subscription. Enter a fresh workspace key, not one used for another account, and provide only the new subscription's inputs. No settings are copied. Use **Connect an application** instead to keep both subscriptions active.

Before replacing a reader account, cancel and run `seatwise app logout PROFILE` if you have a saved token. The editor never reads, copies or deletes credentials. If you already switched, restore the backup as `seatwise.d/PROFILE.toml` in a separate private directory to forget the original credential. Revoke access separately at the provider.

Saving defaults to **no**. Confirming creates a private `.bak` copy of the original alongside the profile and replaces the TOML with validated settings. Only the backup retains comments and formatting. Avoid simultaneous edits. Keep backups private, and restore the original profile plus its matching evidence in an isolated working directory to compare older worklists. Re-audit after changing settings.

### Evidence contract

Use regular files of **at most 64 MiB each** for rosters, People and directory CSVs, file imports, grant CSVs and effective-access observations. This includes generated templates and joined inventories: a join can grow beyond either source. Smaller format limits still apply, including 1 MiB for collector specifications and 16 MiB for provider assignment JSON. Keep every assignment and protection; remove only unneeded columns where the format permits. Don't split a population into partial rosters to fit the limit.

Seatwise rejects oversized inputs rather than auditing a prefix. `app check --all` reports an oversized inventory as `unreadable` without printing its path. A rejected delivery leaves the date available for a corrected file. If you placed an oversized file directly in the inbox, pickup stops instead of silently using an older export.

Supply a complete inventory, one assignment per normalized email and license key. Join activity and protections to your authoritative inventory first. Never treat an event log, login-only list or a list of active users as the roster. Normalize vendor timestamps to UTC `YYYY-MM-DD`. Duplicate assignments, malformed rows or invalid identities reject the whole input. Map the following headers by name in `[policy]`:

| Key | Default | Meaning |
|---|---|---|
| `email` | `email` | Unique person within this subscription |
| `license` | `license` | Exact normalized tier or add-on key |
| `protected` | `protected` | Explicit `true` for administrators, shared accounts, guests or other exclusions, `false` only after review |
| `assigned` | `assigned_on` | Date this entitlement was assigned |
| `signals` | `["last_active"]` | Last meaningful activity date columns. Choose signals and coverage appropriate to the subscription. |

Select custom headers during guided setup or map them from the command line. For example, this inventory still needs normalized license keys, boolean flags and UTC dates; mapping changes header names, not values:

```sh
seatwise app add custom --name sales --email-column Principal --license-column Plan \
  --protected-column Excluded --assigned-column "Licensed Since" --signal "Last sale"
seatwise app edit sales
```

Use distinct, trimmed header names. Reserved identity and scope fields such as `user_id`, `account` and `owner` cannot be remapped. These options do not apply to Figma's People export.

If you supply `user_id`, use a stable application ID (1-256 bytes, no whitespace, control characters or `@`). One ID must match one normalized email and vice versa across the whole roster, including protected people. Repeat the pair for multiple licenses held by the same person. Surrounding whitespace in `account`, `user_id`, `authority_id` or `directory_user_id` rejects the whole roster, including before import. Correct the source rather than silently trimming IDs. On an ordinary mapped roster, other blank, invalid or conflicting IDs block the affected proposals and prevent pricing the subscription. Protected assignments remain protected. Flows requiring a complete identity join, including external activity collectors and manual verification, reject ambiguous identities.

The export day is day zero. A date exactly `days` old is outside the window (default 90; range 30–730). Respect `grace_days` (default 30; range 0–365). Missing, invalid or future evidence never establishes inactivity. One recent signal rules out inactivity. For a `downgrade`, a separately mapped `premium_activity` date can show that someone uses the app but not the paid feature. A recent premium signal protects the license. Leave the rule unset if retention or coverage cannot support that inference.

Override the default by column with `signal_days` in `[policy]`, repeated `--signal-days COLUMN=DAYS` flags, or **8** in `app edit`. For example:

```sh
seatwise app add zoom --recommended --coverage-days 180 --days 60 \
  --signal-days last_hosted=120 --signal-days last_paid_feature=180
```

Here, paid feature use 100 days ago protects the license even if the latest login is outside the default window. Each ordinary, premium or bundled date is checked against its own 30-730 day window. The most recent date alone cannot explain every decision. A declared coverage gap blocks proposals for the affected tiers. External collectors must cover the longest configured window; native reports and API limits apply to the columns they supply. Verify coverage of the independent roster columns separately. `app check` shows overrides, and worklists include them alongside the default.

Use `--show keeps` (or another detail group) to see each relevant column, its date and how it compares with its own cutoff. Detailed mapped audit JSON (`--report-details records` or `emails`) includes the same `activity` observations. `recent` is `true` inside the window, `false` at or beyond it, and `null` for blank, invalid, pre-assignment or future dates. Dates before `assigned_on` cannot justify a change, even for a premium feature or bundled service. Dates on the assignment day count. Check the decision reason too: a valid old date does not prove continuous coverage. Summaries and manual worklists omit this per-column breakdown.

`inactive` can be `keep`, `review`, `downgrade` (requires a different `target` with a keep rule), `unassign`, `remove_addon`, `remove_access`, `suspend` or `deactivate`, subject to the application's policy. The CLI recommends mapped changes but never applies them. Access-loss actions always require manual handling. Never represent Figma with this schema. Use `app add figma --config seatwise.toml`; its typed seat changes, People CSV, protected users, per-product evidence and approvals stay separate.

Use `review` to investigate usage without proposing any change. The assignment counts as inactive only when every relevant date is old and `coverage_days` covers each window. For example, `licenses.pro = { inactive = "review", premium_activity = "last_editor" }` flags active users with stale editing as underutilized, without naming a cheaper tier. Missing dates or insufficient coverage mean insufficient evidence. No review is selectable for a worklist or frees projected capacity.

### Bundles and add-ons

Use `seatwise app edit PROFILE` option **7** on existing rules, or set these fields in a mapped profile:

```toml
[policy.licenses.suite]
inactive = "downgrade"
target = "basic"
premium_activity = "last_editor"
bundled_activity = ["last_mail", "last_drive"]

[policy.licenses.basic]
inactive = "keep"

[policy.licenses.analytics]
inactive = "remove_addon"
requires = "suite"
```

For an included service, add its last-use date to the suite row, **not** a separately priced assignment. Only list services lost in the proposed transition. Recent mail or drive use protects the suite even when editor use is old. A missing, invalid or future service date blocks a proposal. Supply these additional columns on the roster for native imports and API enrichment, or in the external collector template.

For a separately licensed add-on in the same inventory, include **both** assignments, with the same `user_id` and email. If any add-on requires a base, every assignment in the inventory needs a stable ID. A missing base or conflicting identity rejects the inventory. The base stays assigned and priced even if the add-on is proposed for removal. Verify the add-on removal independently and audit an updated roster before reconsidering the base. A `keep` rule on an add-on also protects its base. Chains, cycles and dependent downgrade destinations aren't supported. These rules cannot discover omitted assignments.

### Protect a base in another profile

If the add-on has its own roster, **link it from the base profile**. For example, after the [Gemini import](#gemini-in-workspace), save `usage.csv` and its export date on the `gemini` profile using `seatwise app edit gemini` option **1**. Create a separate `google-workspace` profile with the same `account = "C123"` and a rule for the `suite` license. In the base profile's editor, choose **15**, then enter `gemini`, `expanded` and `suite`. Or add this table to the base profile:

```toml
[required_by.gemini]
application = "gemini"
workspace = "gemini"
license = "expanded"
base = "suite"
```

Here `gemini` in the table heading is the local profile key. The application and workspace pin the expected subscription. Use only for **distinct mapped products with the same account and stable ID namespace**. Both complete inventories must include `account`, `user_id` and matching emails. Supply all base assignments, not just those with add-ons. The separate roster must contain only the specified add-on, with a `keep`, `review` or `remove_addon` rule. Don't also put this add-on in the base inventory or include its price twice.

`app check` validates the linked settings without reading the inventories. Even `audit --app` and `audit --all --only` load the linked profile's saved CSV or fresh inbox delivery for the **same UTC export date**. A missing file, empty roster, unmatched assignment or conflicting identity stops the audit. A proposed change to a required base becomes a review, not a projected saving. The add-on's own findings and costs appear only when audited separately or included in the portfolio.

Keep the original linked profile and inventory for verification. A changed link, profile or add-on CSV invalidates a base review or worklist. When a profile appears more than once in a portfolio audit, selection or verification, its settings, UTC date and roster bytes must agree across all reads. A mismatch stops the run without a partial report. This checks repeated inputs, not changes after their last read.

For `verify --all`, if the add-on is also selected in the bundle, its original `PROFILE.csv` in the directory passed to `--before` supplies both the add-on and its base dependency check. A newer delivery cannot replace that copy. Otherwise keep the original add-on evidence at its configured location. This protects declared dependencies only, not unreported assignments. After independently verifying the last add-on was removed or the requirement ended, unlink it with option **15** and re-audit. An empty file never clears protection.

### Manual handoff and ownership

Mapped proposals distinguish inactive assignments from active users without recent premium use. A priced downgrade is also counted as potentially overlicensed; this overlaps the first two counts. Unassigned capacity is separate (`unused_now` per prepaid tier). None of these is a confirmed reduction.

For independent assignment checks, set `grants = "grants.csv"` at profile top level or pass `--grants grants.csv` to `app add`. Supply a trusted, complete export of **all** effects of each grant across applications, even outside the audited portfolio. Normalize stable directory and grant IDs consistently; reuse the same ID across dependent grants. Do not put credentials here. Example:

```csv
as_of,application,workspace,email,license,owner,kind,authority_id,grant_id
2026-12-20,custom,sample,ada@example.com,pro,okta,group,example-directory,group1
2026-12-20,gong,sales,ada@example.com,paid,okta,group,example-directory,group1
```

Both grants require review because the group serves multiple entitlements. The snapshot must match the inventory date. `hybrid` can resolve owners from it when the inventory omits `owner`. Missing, duplicate, conflicting, shared, `dynamic` or `inherited` grants block proposals. A unique `direct`, `group`, `attribute` or `middleware` route must agree with the declared authority. This check cannot discover omitted dependencies. Without a snapshot the route is only a declaration. Recheck upstream before acting.

Use one spelling and one owner per `authority_id`. A `grant_id` must have one spelling and kind within that authority. Matching ignores ASCII case when detecting collisions, not when accepting a route. A static group can serve several people on the same entitlement. A `direct` assignment ID belongs to one person; do not reuse it as a role or tier ID.

**Use one complete, dated snapshot per authority across profiles.** Point profiles at the same export or equivalent copies. A file can include additional directories. Column order, row order and email capitalization can differ across copies, but dates, identifiers, bindings, duplicate counts, effective members and group links must agree. Do not mix flat and separate exports of one directory. Keep the original files byte-for-byte for review.

Mapped audits check grant exports configured in `seatwise.d` even for `--app`, `--only` and profiles with no grant file of their own. This check does not read other inventories. A missing, unreadable or invalid grant export stops the check because its scope cannot be established. Splitting the two rows above between separate files is an error, not two dedicated groups. If no grants are configured, a filtered audit warns about malformed TOML in an unselected profile and uses declared ownership only. Fix the profile before relying on its settings.

**Include every authority that assigns this application and workspace.** For example, if a second profile's Entra export includes a `custom/sample` assignment, `custom/sample` cannot rely on an Okta-only export or a `direct` declaration. Supply complete evidence for that profile using one format per authority. Distinct people can have different owners; competing grants for the same person and license require review. If you cannot reconcile the sources, stop. Incomplete coverage blocks `app ownership`, pricing, preview, worklist creation and verification. After correcting the files, audit again.

**Separate directory exports.** Instead of repeating application assignments for every member, use `--assignments roles.csv --memberships members.csv` when adding a profile, or set `grants = { assignments = "roles.csv", memberships = "members.csv" }` above the profile tables. Use a complete pair of normalized, same-day exports. This is an offline join, not a live IdP scan.

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,example-directory,g1,okta,group,custom,sample,pro
2026-12-20,example-directory,g1,okta,group,gong,sales,paid
2026-12-20,example-directory,a1,okta,direct,custom,sample,pro
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,example-directory,g1,d1,ada@example.com,false
2026-12-20,example-directory,a1,d2,sam@example.com,false
```

Use the directory's stable group ID for `group` or `dynamic`, and a unique assignment ID for `direct` (one user). Include every application binding for populated grants, even outside `--only`. Use distinct authority IDs across directories. Include effective members, marking indirect membership `inherited=true`. Omit only independently verified empty groups from both exports. Unknown grants, uncovered assignments and ambiguous directory identities reject the join.

Set `owner = "hybrid"` in `[policy]` to resolve the owner from the pair, or specify one matching directory (`okta`, `entra`, `pingone`, `google` for Google Workspace, `onelogin`, `jumpcloud`, `keycloak` or `idp` for another provider). These names route manual work; they do not enable a live connector. Each inventory row must match the member's email, `authority_id` and `directory_user_id` (the membership's `user_id`, separate from an application `user_id`). Here `g1` blocks a proposal even when only `custom` is audited. Only `a1` could qualify. Preserve both files unchanged for review and verification.

Other owners are `direct` (application console), `direct_scim` (independent application provisioning client), `middleware`, and `manual` (resolve authority first). For a SCIM client controlled by a directory, choose the upstream directory, not `direct_scim`. For independent SCIM use `kind=direct` in a flat export, not a directory group. Without a grant snapshot, hybrid requires exactly one concrete route in the `owner` column for each proposal. A conflicting owner column, short `coverage_days` relative to the applicable windows, a second proposal to the same destination, or application access loss with other grants requires review. Set `coverage_days` to the shortest continuous period covered by all signals when retention is bounded. Leave missing data blank rather than supplying placeholder dates.

Use `seatwise app edit PROFILE` option **11** to change the owner, replace the complete grant source (including any [group links](#nested-directory-groups)), or attach same-day impact checks. Enter at the assignment prompt keeps the existing grant source. Changing the owner or supplying a replacement export clears the previous impact file setting; supply fresh evidence to reconsider access loss. No evidence files are deleted. Run `app check` to inspect the route and a new audit to check the files.

```sh
seatwise audit --app sales --export reviewed.json --report-details records
seatwise review --app sales --from reviewed.json --record 2,8 --preview
seatwise review --app sales --from reviewed.json --record 2,8 --export queue.json
```

In the terminal home, choose **Review recommendations**, enter a mapped profile and save a new private `.json` audit. With fresh evidence you can list proposals by record number without showing emails, select a subset, preview the updated costs and save a manual worklist. Press Enter to cancel selection or skip the worklist. The original audit remains on disk. During profile setup, optional prompts cover grant evidence, handoff limits, volume bands, forecast additions, minimum spend and prepaid proration.

For one or more profiles, choose **14 Review proposals across profiles**. Enter the profile keys in review order, separated by commas. The menu lists profiles with today's or yesterday's UTC inventory date or a configured inbox. Inboxes must contain a fresh delivery. Save one new [proposal-only audit](#review-proposals-without-activity-dates), then choose proposal numbers for each profile. Enter skips a profile. Declining access loss skips the entire selection for that profile. If you select a Figma proposal, the session ends after the forecast. For mapped-only selections, review the costs by currency before naming a new worklist bundle. Enter at the final prompt keeps only the private audit. Seatwise rechecks selected inputs before the preview and again before saving. Neither file includes emails or individual activity dates.

The equivalent scripted workflow is:

```sh
seatwise audit --all --report-details proposals --export detailed.json
seatwise review --all --from detailed.json --select sales:2,training:3 --preview
seatwise review --all --from detailed.json --select sales:2,training:3 --export bundle.json
```

`--preview` shows counts by license, action and destination, flags access loss, and reprices only the selected proposals. It keeps all other assignments in the selected subscriptions unchanged. Other subscriptions are excluded unless you explicitly include [unchanged agreement members](#shared-commercial-agreements) for pricing. Add `--json` for `manual_selection_preview` with per-profile `scenarios` and currency-separated `totals`, without individual records. Explicit mapped selections use v1 for independent subscriptions, v2 with agreements or v3 with pooled commitments. Neither form saves a worklist. Use `--export` instead of `--preview` to repeat the checks and save mapped instructions.

Selection is always explicit, capped at 500 total and each profile's limit. Every selected worklist must pass the same review checks, including any grant snapshot binding, before prices are shown or the single output file is created. Keep Figma on its separate approval path.

Inspect the report and choose only actual proposal record numbers. Use a saved CSV/date or inbox, or repeat the audit input with `--csv file.csv --as-of YYYY-MM-DD` on `review`. The handoff re-evaluates fresh inputs (today or yesterday UTC), compares the profile, date, inventory and detailed records, and recalculates costs for just the selection against the full roster. `max_changes` defaults to 25 per handoff (1–500). `--emails` explicitly includes addresses. Keep both files private. `--include-access-loss` is required to queue removal of app access, suspension or deactivation for additional review. A worklist is **not approval** and is never executable. Obtain separate approval, recheck the live grant, snapshot and verify manually. Never disable a directory identity. Use the existing [Figma approval flow](approvals.md) for Figma.

### Record external review decisions

Use a decision sheet when different teams review proposals outside Seatwise. Start with fresh mapped profiles, including all members of any shared invoice. Replace `east,west` with your own profile keys. If the audit includes Figma, [hold its seats unchanged](#keep-figma-in-an-external-forecast) or use `--only` to leave it out of the audit.

```sh
seatwise audit --all --only east,west --report-details proposals --export proposals.json
seatwise review --all --from proposals.json --decision-template --export pending.decisions.json
```

Keep the original audit and evidence with the operator. Give authorized reviewers a private copy of `pending.decisions.json` and a trusted way to match the original CSV records to the cases in your review system. The sheet omits identities, activity, prices and assignment IDs. Profile keys and record numbers can still identify people. **A sheet cannot prove who reviewed a case or grant permission to act.** Confirm scope, evidence, reviewer authority and approval independently.

The [offline Rust library](../CONTRIBUTING.md#use-the-audit-library) can also prepare these files and recheck a returned sheet. Use the same build, mapped profiles, evidence and agreement members on both sides. Preserve the original audit bytes even when moving between the CLI and another client.

**Reviewer:** In a private terminal, run `seatwise decide pending.decisions.json` or choose **25**. The command needs only the sheet, not `seatwise.d/`, credentials or network access. Match the input SHA-256 with the sender's saved sheet digest through a separate trusted channel. Add `--sheet-sha256 ORIGINAL_SHA256` to reject a mismatch before opening the editor. Existing decisions and references carry over unchanged. The editor shows pending proposals one at a time:

- Press Enter to skip, `d` to decline or `a` to accept an access-preserving proposal. For separately reviewed access loss, type `access-loss` instead of `a`.
- Enter a nonidentifying reference such as `review-42` for each completed decision. Leaving it blank keeps the proposal pending. Use 1-64 lowercase ASCII letters, digits or hyphens, starting with a letter, excluding reserved device names. Don't paste notes, URLs, emails or credentials.
- Press `f` to finish early or `q` to discard the session. Save to a **new** file such as `reviewed.decisions.json`. Resume by running `seatwise decide` with that file. Return the latest copy privately with its new digest sent separately.

If using an external editor instead, change only `decision` and `reference` on each item. Preserve the `manual_review_decisions` v1 envelope, `audit_sha256`, every `proposal` and the original order.

| Decision | Reference | Effect on forecast |
|---|---|---|
| `pending` (default) | `null` | Keep assigned |
| `declined` | Required | Keep assigned |
| `accepted` | Required | Include an access-preserving change |
| `accepted_access_loss` | Required | Include only a separately reviewed access-loss proposal |

**Operator:** Replace `RESPONSE_SHA256` with the trusted digest of `reviewed.decisions.json`. The optional `--sheet-sha256` pin rejects even a valid replacement sheet. Use the same pin for preview and export. To include any `accepted_access_loss` items, explicitly add `--include-access-loss` to **both** commands. The original grant and impact checks still apply. Ordinary acceptance never qualifies for access loss.

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 --preview --json
seatwise review --all --from proposals.json --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 --export queue.json
```

The mapped preview (`manual_selection_preview` v5) lists counts and SHA-256 digests of the two files in `decisions`, not references or individual rows. The digests detect changes, not authenticity. Check both files against the external review before exporting. Each command rechecks the exact audit, its totals and **every** profile, even those with no accepted items. The audit and inventories must be from today or yesterday UTC. Re-audit after input changes, not by editing dates.

Unlike `--select`, this forecast includes the entire audited scope. If East is accepted and West declined, both remain on the invoice but only East changes. With no acceptances, existing unused capacity may still have renewal value; no worklist can be exported. Accepted items obey each profile's limit and a combined cap of 500. Don't combine a sheet with `--select`, `--unchanged`, `--emails` or `--middleware`.

To [group a selection by application](#compare-applications), add `--by-application` to `review --all --preview`. In **24**, enter the proposal audit, then `:apps` at the decision sheet prompt and supply the complete response. This view never saves a worklist. For a digest check before display, use:

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview --by-application --json
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview --by-application --dashboard accepted.html
seatwise review --all --from proposals.json --select east:2 --unchanged west \
  --preview --by-application --dashboard selected.html
```

Use `--dashboard` with a new `.html` path or enter `:html` instead of `:apps` in **24** for a returned sheet. The page distinguishes all reviewed subscriptions from just the ones you selected. It includes decision counts, held Figma proposals and any access-loss warnings, but no file digests, references, local names or individual records. Prices and small counts can still be sensitive. **Kept** includes proposals left unchanged. **From selection** is the part of the annual renewal opportunity attributable to selected changes, not confirmed savings. Adding `--json` still prints the usual JSON, including review digests for a sheet.

`application_selection_preview` v1 uses the same currency and prepaid fields as the application overview. `scope` is `reviewed_portfolio` for decisions (including both file digests and counts) or `selected_subscriptions` for `--select` (only the selections and any explicit `--unchanged` members). A shared invoice still needs every member. `access_loss` counts affected assignments by application, and `figma_non_scim_changes` counts selected Figma moves without confirmed provisioning. Keep the normal preview for tier details. Neither a forecast nor a digest authorizes access changes.

To [plan renewals after review](#plan-renewals-after-review), use `--notice-within 90` instead of `--by-application`. This groups the repriced invoices by notice deadline relative to today UTC.

If a single workflow manages all accepted changes, you can [prepare its private request from the sheet](#prepare-a-workflow-request-from-decisions) instead of a manual bundle. This requires a separate records audit and a trusted response digest.

The exported [manual bundle](#review-proposals-without-activity-dates) contains only accepted proposals, without review references. Keep the sheet and preview separately. Before acting, [check the bundle against the pinned decisions](#bind-a-snapshot-to-external-decisions). After independently approved manual work, [verify the actual result](#compare-the-outcome-of-manual-work) against the original rosters and independent observations.

In **14**, select proposals and enter `:html` at the worklist prompt for a forecast instead of a bundle. If you selected any Figma proposals, the prompt offers only the forecast. Enter cancels the export without removing the original audit.

For external review, use **14** to save a mapped proposal audit and skip selection with Enter. Choose **24** (`?` shows all tasks), enter that audit and leave the decision sheet path blank to create a pending sheet. Run **24** again with the completed copy to preview and optionally save a bundle. Seatwise rechecks the files and evidence after the preview. Enter at the bundle prompt cancels the export.

### Compare accepted quantities

More changes can mean a smaller reduction at renewal. To find out where that happens, choose **24**, enter the original proposal audit, then `:quantities`, the complete returned decision sheet and a `profile:license` pair. Use the **source** license key, not the destination. To require a specific response digest:

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview --quantities sample:pro
```

Seatwise rechecks the full audit and prices **one invoice** for every count from zero to the number of accepted changes on that tier. Other accepted changes stay fixed, including those on the same invoice. Pending and declined assignments stay put. A shared invoice needs all members on the same inventory date. By default, the comparison stops if any quantity cannot be priced, including when it exceeds an allocation cap.

For the [sample contract](#contracts-and-deadlines) with both Pro downgrades accepted, the current bill is USD 109 per month:

| Pro to Basic | Next month's reduction | Annual reduction at renewal | Annual gain over zero changes |
|---:|---:|---:|---:|
| 0 | USD 0 | USD 270 | USD 0 |
| 1 | USD 0 | USD 432 | USD 162 |
| 2 | -USD 4.50 | USD 378 | USD 108 |

One downgrade uses the spare Basic seat. The second requires a new Basic seat without lowering the Pro minimum. **Added vs zero** isolates this tier's effect from unused capacity and other selections. **Prepaid top-ups** counts additional destination seats needed after all modeled changes, not a currency amount.

The screen shows zero, the accepted count and the best options. `--json` returns `decision_quantity_preview` v1 with decision counts and digests, plus every `comparison.estimates` row in currency hundredths. `best_renewal_quantity` maximizes annual renewal savings, breaking ties by higher next-month savings, then fewer changes. `best_without_increase` uses the same ranking but excludes bills above today's monthly cost. It is `null` if no quantity qualifies. These are estimates, not confirmed savings. Don't add results across tiers: they may draw on the same stock or commitment.

**When a cap prevents the full move**, add `--feasible` to the command above, or use **24** then `:feasible`. For example, if Basic has a maximum of two seats, one is already assigned and one is spare. One downgrade fits and adds USD 162 to the annual renewal opportunity. Two would require a third Basic seat, so Seatwise lists that count as over the tier cap, without estimating savings for it.

With `--feasible --json`, `decision_quantity_preview` v2 puts each count in either `comparison.estimates` or the top-level `above_cap` list, for example `[{"quantity":2,"limit":"tier"}]`. The first limit encountered is `tier` (including planned demand), `subscription` (a shared commitment within the subscription), or `agreement` (a pooled invoice). The screen shows the largest feasible count alongside zero and the best options. Zero changes on this tier must still fit with all other accepted changes. Missing pricing, incomplete evidence and review limits still stop the comparison.

At least one accepted movement on the requested mapped tier is required. Sheets with any accepted access loss are ineligible. For mixed reviews, add `--hold-figma`; Figma remains unchanged and its separate bill is outside this comparison. This preview never chooses people, edits the sheet or exports a worklist. If you want a different selection, review the specific cases separately and obtain a new response and digest before export.

### Compare competing tiers

If two downgrades compete for one spare seat, a single-tier preview assumes the other downgrade goes ahead. Compare the tiers together instead. For one mapped profile, list the **source** keys in order after the colon. Use the same syntax in **24** after `:quantities` or `:feasible`.

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview --quantities desk:pro,plus --feasible --json
```

Suppose a prepaid subscription has one assigned Pro seat (USD 20/month), one assigned Plus seat (USD 35/month) and one spare Basic seat (USD 5/month). Basic has a hard cap of one. Both downgrades were accepted. The current monthly invoice is USD 60.

| Pro moves | Plus moves | Annual reduction at renewal | Added vs zero |
|---:|---:|---:|---:|
| 0 | 0 | USD 60 | USD 0 |
| 0 | 1 | USD 420 | USD 360 |
| 1 | 0 | USD 240 | USD 180 |
| 1 | 1 | Above Basic cap | Not priced |

The USD 60 baseline comes from not renewing the unused Basic seat. Moving only Plus uses that seat, so the annual gain over baseline is USD 360, not USD 420. No feasible option cuts next month's prepaid bill.

Each listed tier must be distinct and have at least one accepted change. All other decisions stay fixed on the complete invoice. Seatwise prices every combination up to **4,096**, counting zero on each tier: two tiers with 63 acceptances each give 64 x 64 combinations. Larger requests fail without sampling. Choose fewer tiers to narrow the question. All zeros must fit, and without `--feasible` any cap violation stops the preview.

With multiple tiers on one profile, `--json` returns `decision_quantity_mix` v1. `comparison.sources` gives the order for every `quantities` array, including those in `comparison.above_cap`. Each row in `comparison.estimates` includes the total `quantity`, counts purchases once per distinct destination and measures incremental savings against all zeros. `best_renewal_quantities` and `best_without_increase` use the single-tier ranking with the fewest total moves, then the smaller count at the first differing position. The screen summarizes large comparisons. Neither format identifies people or changes their approvals.

### Compare subscriptions on one invoice

When two subscriptions compete for the last unit under a [shared cap](#quantity-commitments-across-subscriptions), separate previews can each recommend zero because they assume the other subscription has already used it. Repeat `--quantities` once per profile to price both decisions together. In **24** after `:feasible`, enter `east:pro west:pro` on one line.

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview \
  --quantities east:pro --quantities west:pro --feasible --json
```

Suppose East and West each have one prepaid Pro seat, at USD 20 and USD 35 per month respectively. Each accepted downgrade needs a USD 5 Basic seat. The two prepaid seats still count against a shared maximum of three, so only one purchase fits. The best renewal mix is `0,1`: moving West offers USD 360 a year at renewal versus USD 180 for East. **Both raise next month's bill by USD 5.** Only `0,0` avoids that increase. With a cap of four, `1,1` needs two purchases. A spare in East cannot cover West.

All requested profiles must belong to the same agreement. Include every member in the original audit, with inventories dated the same day. Unlisted members keep their reviewed assignments. The invoice floor, fees and pooled commitment apply once. The 4,096 combination limit covers the entire request, and the all-zero option must fit. Omit `--feasible` to reject the whole comparison if any combination exceeds a cap.

With multiple profiles, `decision_quantity_mix` v2 sets `comparison.application` to `agreement`. `comparison.source_members` identifies which selector each source belongs to, starting at one. For `--quantities east:pro,plus --quantities west:pro`, `[1,1,2]` means East Pro, East Plus, West Pro. Keep the request order with the results: neither the JSON nor the screen includes profile, workspace or agreement names.

### Check a reply without the workspace

Keep the exact sheet you sent, even if it already had some decisions. Compare a returned copy before forwarding it or resuming a review. Choose **25**, enter `:check`, or run:

```sh
seatwise decide reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 \
  --check-against pending.decisions.json --original-sha256 ORIGINAL_SHA256 --json
```

Use the original digest you retained and the reply digest confirmed separately with the reviewer. Both are required. Use the **same scope**: a team's reply needs the sheet sent to that team, not the full portfolio. Any byte change invalidates the corresponding digest. Even with valid digests, Seatwise rejects changed audit identifiers, missing or altered proposals, and edits to earlier decisions or case references.

Exit 0 means the reply is consistent with the original. `decision_reply_check` v1 returns `newly_recorded` and whole-reply `counts` for `pending`, `declined`, `accepted` and `accepted_access_loss`. The two acceptance counts are separate. An unchanged reply is valid with zero new decisions. A mismatch exits 1 without a report. No files are written. This check **does not** validate the underlying audit, reviewer authority or approval. The operator must still recheck the reply against fresh evidence with `review --decisions`.

### Review separate subscriptions privately

If different teams own East and West, keep one `proposals.json` for both. Send each team **only** its own sheet and its digest. Each sheet contains all proposals for that profile and the digest of the full audit, not the other team's entries. The reviewers use `seatwise decide` as above.

```sh
seatwise review --all --from proposals.json --decision-template --for-profile east --export east.decisions.json
seatwise review --all --from proposals.json --decision-template --for-profile west --export west.decisions.json
```

Match each response to the profile you assigned independently of the file. Replace `EAST_SHA256` and `WEST_SHA256` with the **returned** digests confirmed separately with those teams.

```sh
seatwise review --all --from proposals.json \
  --collect-decisions east east-reply.json EAST_SHA256 \
  --collect-decisions west west-reply.json WEST_SHA256 \
  --export combined.decisions.json
seatwise review --all --from proposals.json --decisions combined.decisions.json --sheet-sha256 COMBINED_SHA256 --preview
```

Use the printed **combined** digest for `COMBINED_SHA256` and keep this file with the operator. Collection produces a decision sheet, not a worklist. It rechecks the whole portfolio, rejects duplicate profiles or mismatched replies and writes nothing if any response fails. A team can leave individual items pending, but must return every proposal in order. Omit a team that hasn't responded: its proposals remain pending and its costs still count. Each collection starts from the original audit, so include all desired replies again when another arrives. Apply the same limits and separate access-loss checks at preview and export as for a single sheet.

In **26**, enter the original audit and a profile key to create its sheet. Use **26** again with `*` to combine replies. Enter each profile, returned path and digest, then press Enter at the next profile prompt to finish. Use **24** for preview and manual handoff.

### Keep Figma in an external forecast

Use `--hold-figma` when the finance team needs the whole portfolio but only mapped proposals are up for review. Include at least one Figma profile and one mapped proposal. For example, with `design` and `training`:

```sh
seatwise audit --all --only design,training --report-details proposals --export joint.json
seatwise review --all --from joint.json --hold-figma --decision-template --export pending.json
seatwise decide pending.json
```

Save the reviewer's copy as `reply.json`. Replace `RESPONSE_SHA256` with its independently confirmed digest. Repeat `--hold-figma` for each operator command, including `--collect-decisions` if combining team responses. In options **24** and **26**, confirm the hold when prompted. Enter cancels.

```sh
seatwise review --all --from joint.json --hold-figma --decisions reply.json --sheet-sha256 RESPONSE_SHA256 --preview --json
seatwise review --all --from joint.json --hold-figma --decisions reply.json --sheet-sha256 RESPONSE_SHA256 --export bundle.json
```

The private audit retains the original Figma proposals. Neither the sheet nor the bundle contains them. Preview v6 reports `decisions.figma_held.subscriptions` and `decisions.figma_held.proposals` separately from accepted, declined and pending cases. Figma seats stay assigned, so existing unused stock can still have renewal value but no Figma proposal contributes savings. Unpriced subscriptions still count toward `without_estimate`. Even a Figma profile with zero proposals must match its original policy and People export. Use [separate approvals](approvals.md) for any Figma change.

### Preview Figma alongside mapped proposals

For a Figma profile called `design` and a mapped profile called `training`, start with a fresh portfolio from the current build. Inspect the private report and replace the example record numbers with actual proposals:

```sh
seatwise audit --all --only design,training --report-details records --export mixed.json
seatwise review --all --from mixed.json --select design:6,training:3 --preview
seatwise review --app design --from mixed.json --record 6 --preview --json
```

Only a portfolio with `proposals`, `records` or `emails` can supply Figma selections. Seatwise checks the profile key and settings, exact policy and People CSV bytes, export date, seat mapping, summary and exported decisions. Re-audit after edits, even a change that leaves the totals unchanged. This check detects drift, not the authenticity or completeness of the inputs. Use `--preview` only: a selection containing Figma cannot produce a manual or middleware worklist, even for its mapped subset.

Preview JSON v4 keeps mapped `by_license` counts and gives Figma a `seat_transitions` list and `non_scim_changes` count. One Full seat can move to Dev while another moves to View. Both count toward `safety.max_changes_per_run` and the combined 500-record limit. The forecast keeps unselected seats in inventory and includes pending reviews. It does not check live eligibility, verify provisioning or authorize changes.

### Assignment connector files

Run `seatwise app grant-formats` or choose **21** at home to prepare assignment evidence. The command works before setup and reads no profiles, credentials or exports. It writes a header only, never personal data, decisions or default answers. Choose a new private `.csv` path for each file.

```sh
seatwise app grant-formats --json
seatwise app grant-formats --template assignments --out roles.csv
seatwise app grant-formats --template memberships --out effective.csv
seatwise app grant-formats --template group-links --out links.csv
```

| Template key | Populate from |
|---|---|
| `flat` | Complete assignment effects across applications, including direct and middleware grants |
| `bound-flat` | The same effects with the application's account and immutable user IDs, not directory IDs |
| `assignments` and `memberships` | Directory bindings and effective members with stable directory IDs |
| `group-links` | Direct child-to-parent relationships for [nested groups](#nested-directory-groups) |
| `access-checks` | Independent [impact evidence](#review-potential-access-loss) before considering loss of access |
| `observations` | Effective application state before receiver approval or directory changes, or after manual work for `verify --observed` |

These are normalized Seatwise inputs for mapped applications, not native vendor exports. The `assignment_inputs` JSON (version 1) identifies `grants-v1` independently of the catalog. Read `files[].key`, `columns` and `trim`. Use UTF-8 CSV with each listed header once, in any order, no additional columns and **no version column**. Only `flat` trims surrounding whitespace. Use `YYYY-MM-DD` UTC dates and `true` or `false` for booleans. Empty templates cannot establish coverage or confirm a change.

An offline Rust host can read this same document with `seatwise::apps::grants::schema::formats_json()`. Check the document kind, version and format before selecting a file by key. Each input stream is limited to 64 MiB. Keep any stricter combined limits when checking several files together.

`flat_routes` maps owners to compatible manual grant kinds. `directory_owners` and `directory_kinds` describe separate exports. `indirect` identifies kinds that always require investigation. Compatibility doesn't establish exclusive control or authorize changes. Use `app check PROFILE --json` to see the configured `grant_inputs.files` keys without paths. An empty list means no independent grants were configured, not that no grants exist. Observations are separate from profile settings. For a checklist tied to a specific selection, use [`verify --template`](#compare-the-outcome-of-manual-work) instead.

### Check an assignment export before sharing it

An assignment connector can check its own `grants-v1` files without the administrator's profile, activity data or application roster. Run `seatwise` and choose **21**, then `:check`, or use the CLI. For the [workshop export](#check-a-custom-connector):

```sh
seatwise app check-grants custom --workspace workshop --as-of 2026-01-31 \
  --account demo-team --bound-grants examples/connector.grants.csv --expect-count 4 --json
```

Get `--expect-count` independently. Count distinct **email and license pairs** in the selected application and workspace, including protected people. A person with two licenses counts twice. Supply a positive count, the actual UTC export date and **all** dependencies, even those for other subscriptions.

Use `--grants FILE` for email-only flat exports. Only `--bound-grants FILE` requires and accepts `--account`; the account must match a scoped bound assignment. For a directory, supply `--assignments` and `--memberships` together. Include `--group-links` for nesting. A directory can also have one flat export from separate authorities. For the [nested group example](#nested-directory-groups):

```sh
seatwise app check-grants zoom --workspace meetings --as-of 2026-12-20 \
  --assignments roles.csv --memberships effective.csv --group-links links.csv \
  --expect-count 2 --json
```

`grant_export_check` v1 reports `format`, total `authorities` and `subscriptions` across the files, and scoped `assignments` and `blocked` counts. Each blocked assignment has one primary reason. The Zoom example exits **3** with `{"nested":1}` because the group also supplies a parent outside Zoom. Shared or conflicting grants, indirect routes and ambiguous application IDs also need review.

Exit **1** with no summary means the inputs failed checks, for example a wrong date, incomplete directory join, mismatched count or files above 64 MiB combined. Exit **0** means no blockers were found **in the supplied export**. A missing dependency or a substituted user can leave counts unchanged. Verify coverage independently and have the owner run `seatwise app ownership PROFILE` against the original inventory. This offline check never verifies effective access or authorizes a change.

### Compare assignment exports without a roster

Before switching connectors, run both against the same frozen input. Use **21** then `:compare`, entering the candidate first, or add `--reference` to `app check-grants`. For example, compare your workshop connector's `new.csv` to the bundled reference:

```sh
seatwise app check-grants custom --workspace workshop --as-of 2026-01-31 \
  --account demo-team --bound-grants new.csv --expect-count 4 \
  --reference examples/connector.grants.csv --json
```

For a flat or bound-flat export, supply a separate reference CSV. With `--assignments`, supply a reference **folder** containing exactly `assignments.csv` and `memberships.csv`, plus `group-links.csv`, `flat.csv` or `bound-flat.csv` when those inputs are present in the candidate. Keep the candidate files outside that folder. Each complete set must fit within 64 MiB. Both must pass the same scope, date and independent count checks.

The `grant_export_comparison` v1 result reports scoped `assignments`, `reference_blocked` and `candidate_blocked`. `changed_authorities` counts added, removed or changed authorities across **all** subscriptions. Row and column order don't matter. A replaced grant ID or a change in a different workspace counts even if both scoped totals and routes agree.

Exit **0** (`passed: true`) requires no differences or blockers. Exit **3** means investigate drift or blockers, even the same blocker on both sides. Invalid inputs return **1** without a comparison. Separate paths don't prove independent collection. Two exports can omit the same dependency. The administrator still needs to [reconcile ownership](#compare-assignment-owners) against the application inventory.

#### Diagnose changes between grant deliveries

When an ownership check stops a scheduled audit, compare the original `grants-v1` files with a later delivery. Choose **21** then `:history` (later export first), or supply both dates and both independent assignment counts. For example, if the workshop had four email and license pairs on January 31 and three on February 1:

```sh
seatwise app check-grants custom --workspace workshop --account demo-team \
  --bound-grants new.csv --as-of 2026-02-01 --expect-count 3 \
  --reference examples/connector.grants.csv --reference-as-of 2026-01-31 \
  --reference-count 4 --json
```

Use the same layouts and subscription for both exports. Each date must match **every** file in its set, including dependencies. The earlier date must precede the candidate date, which cannot be in the future. Supply two positive counts even if they're equal. Without the two reference flags, `--reference` still checks the same day and count.

`grant_export_history` v1 reports each day's assignment count and blockers. `changed_authorities` covers all subscriptions, including changes to nested groups or other workspaces. It ignores date rollover and row order, not duplicate rows. `changes` describes only the selected subscription:

- `added` and `removed` count normalized email and license pairs, not people. A change of email or tier can appear as one of each. Seatwise doesn't infer a transfer.
- `routes` counts pairs whose owner, grant kind or primary blocker changed. `sources` counts unblocked pairs switching between flat and directory records.
- `ids_compared` counts pairs with unblocked directory routes on both days or bound-flat routes on both days. `authority_ids`, `grant_ids` and `user_ids` count differing values and can overlap. A directory user ID identifies the upstream subject, not the application account. Email-only flat grants and ambiguous routes still affect the full authority comparison but not these ID counts.

Exit **3** means a difference anywhere or a scoped blocker on either day. Exit **0** means neither was found. Invalid evidence exits **1** without a report. This check doesn't update pins or prove that the same people still have access. Check both application rosters and any required provider JSON separately.

### Compare independent provider reports

Use **21** then `:provider` or `app compare-provider` to check a new exporter against a trusted one. Run both on the same frozen input. Directory CSVs cannot show every provider detail: replacing an Entra group's app-role assignment can leave the group, members and tier unchanged.

Use the same minimized v1 JSON format for both files: [Entra app roles](#compare-direct-entra-app-roles), [Entra groups](#compare-entra-assignment-groups), [Okta app users](#compare-direct-okta-app-users) or [Okta groups](#compare-okta-assignment-groups). Independently confirm coverage, application account, subscription, directory, role mappings and UTC date. Keep the reviewed TOML map and original JSON private. Retain their exact lowercase SHA-256 digests separately, **before** receiving the candidate. Never calculate the expected values from the new delivery.

```sh
seatwise app compare-provider --as-of 2026-12-20 \
  --map art-map.toml --map-sha256 REVIEWED_MAP_SHA256 \
  --reference art-groups.json --reference-sha256 TRUSTED_REPORT_SHA256 \
  --candidate new-groups.json --json
```

The offline check needs no profile, roster or credentials. It uses the pinned map (up to 1 MiB) and reference to select the scope and format. Both complete reports (up to 16 MiB each) must pass the same validation. The reference must include at least one principal. Ordering, pagination boundaries and JSON formatting may differ in the candidate.

`provider_report_comparison` v1 returns aggregate `counts` only. Each directory user counts once as `matched`, `differs`, `missing` or `unexpected` relative to the reference. Compare tiers, membership, Entra direct assignment IDs, and Okta account links and app-user statuses. `changed_groups`, `missing_groups` and `unexpected_groups` separately cover **all** assignment groups, even empty ones. An assigned tier, Entra assignment ID or Okta priority change counts once per group.

Exit **0** means `reconciled: true`. Exit **3** means valid reports differ. For example, replace `link-A` in both directions in the Entra group candidate: both users still match but `changed_groups` is 1. Replacing it in only one direction is inconsistent and returns **1** without counts, as do invalid pins or dates.

Matching reports cannot prove independent collection, detect shared omissions or establish continuing access. Okta app users have no immutable assignment ID here. Still [check ownership](#compare-assignment-owners) against the roster and directory exports. This comparison never approves changes or replaces [replay after a downgrade](#replay-independent-provider-reports).

#### Diagnose changes between provider deliveries

If a scheduled audit stops at `grant_continuity`, compare the report retained when you reviewed the ownership pin with a later delivery. Use **21** then `:drift` or specify **both** dates:

```sh
seatwise app compare-provider --as-of 2026-12-20 --candidate-as-of 2026-12-21 \
  --map art-map.toml --map-sha256 REVIEWED_MAP_SHA256 \
  --reference assignments-2026-12-20.json --reference-sha256 TRUSTED_REPORT_SHA256 \
  --candidate assignments-2026-12-21.json --json
```

The same reviewed map, scope, format and completeness checks apply. Each report must match its own UTC date, including nested exports. The candidate must be later than the reference and no later than today. Never edit a date to make reports comparable. Omit `--candidate-as-of` for the original same-day check.

`provider_report_history` v1 returns `reference_as_of`, `candidate_as_of`, `unchanged`, the same aggregate `counts` and a breakdown of `changes`. Exit **0** means unchanged assignments, **3** means differences, and **1** means invalid evidence. For example, if both members stayed in their groups but Entra replaced `link-A`, expect `matched: 2`, `changed_groups: 1` and `entra_group_assignments: 1`.

For IDs present on both dates, `changes` counts changed `user_tiers`, `entra_direct_assignments`, `memberships`, `okta_links`, `okta_statuses`, `group_tiers`, `entra_group_assignments` and `okta_priorities`. Don't add them: one principal can change both tier and group. Missing and unexpected IDs count separately, not as field changes.

This checks only the endpoints of the interval. It cannot detect temporary changes between reports or explain a different roster, map or directory grant file. It never updates a pin, relaxes same-day routing checks or determines whether a change was approved.

### Middleware reviews with stable identities

An email address can be reassigned. The original `flat` format can check the email and license, but cannot detect a recycled address or a switch to another vendor account. Use `bound-flat` instead when your source independently supplies the exact application account and user IDs. Do not copy these from the roster to manufacture a match.

```sh
seatwise app grant-formats --template bound-flat --out workflow.csv
seatwise app add custom --name ops --account orgA --owner middleware \
  --bound-grants workflow.csv --coverage-days 180 --csv ops.csv --as-of 2026-12-20
seatwise app roster ops --out ops.csv
```

Set a rule in `seatwise.d/ops.toml`, for example by adding this table:

```toml
[policy.licenses.pro]
inactive = "unassign"
```

Complete `workflow.csv` from the workflow owner's export. Include all applications affected by each grant. Supply a single account per application/workspace and a stable `user_id` for each person. Preserve identifier case, including on accounts. Normalize email as usual.

```csv
as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id
2026-12-20,custom,ops,orgA,app-1,lee@example.com,pro,middleware,middleware,workflow-A,rule-pro
```

Independently fill `ops.csv` from the application:

```csv
email,license,assigned_on,protected,account,user_id,last_active
lee@example.com,pro,2025-01-01,false,orgA,app-1,2025-03-01
```

An account mismatch stops the audit. Conflicting user IDs or emails block all assignments for the affected identities, even across licenses, and withhold subscription pricing. Protected assignments stay protected. A profile configured with `grants = { bound = "workflow.csv" }` will not fall back to an email-only file. For [mixed sources](#mixed-assignment-sources), replace `--grants` with `--bound-grants` alongside the directory flags, or use `flat = { bound = "workflow.csv" }` inside the `grants` table. Keep directory IDs separate. In guided setup or `app edit` option **11** on an account-bound profile, confirm the bound layout when entering a flat export.

For this example, replace the date in the profile and grant file with today's UTC date. For real reviews, use fresh exports from the same day (today or yesterday UTC). Confirm the activity coverage, run the audit and inspect the selected proposal:

```sh
seatwise app ownership ops
seatwise audit --app ops --report-details records --export ops-audit.json
seatwise review --app ops --from ops-audit.json --record 2 --preview
seatwise review --app ops --from ops-audit.json --record 2 --middleware --export dry-run.json
```

`--middleware` creates a private `middleware_review_only` v1 JSON file for **one profile and one workflow authority**. It identifies the audit, account, workspace, workflow and date. Each selected item has the record number, application user ID, grant ID, license, proposed action and optional target. It omits email, activity and costs. Use opaque IDs, not addresses or secrets. Only confirmed middleware routes with declared coverage and no access loss qualify. Do not combine this option with `--all`, `--emails` or `--include-access-loss`. The single-profile guided review also offers this export; declining keeps the usual manual worklist without IDs.

This file is **not approval**. The review command sends nothing and never runs the workflow. Keep the original files. Even if the bound export only lists other applications, a mixed roster still needs the configured application account and `user_id` column. Don't pad either ID with whitespace.

### Prepare a workflow request from decisions

When a team has [reviewed a portfolio](#record-external-review-decisions), avoid retyping record numbers. Use the **full** response from your accepted-only preview and its independently confirmed SHA-256. Save a separate records audit for the accepted profile and inspect it privately. Then, instead of the `--record` command above, run:

```sh
seatwise audit --app ops --report-details records --export ops-audit.json
seatwise review --all --from proposals.json \
  --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 \
  --middleware-records ops-audit.json --export dry-run.json
```

In **24**, preview the completed sheet and enter `:middleware` at the worklist prompt. Confirm the response digest and the export of private IDs. If the portfolio includes Figma, hold it unchanged (`--hold-figma` in scripts).

Seatwise rechecks every subscription, including declined and pending cases. Use saved dated inventories or inboxes. The single-profile `records` file must match the current audit byte for byte, including unselected users. A proposal-only, edited or `emails` file won't work. All accepted changes must belong to one middleware authority on that profile and preserve access. Seatwise exports the same private request as an explicit selection, without reviewer references. Keep the review files for the [decision-bound snapshot](#check-a-simulation-against-external-decisions).

An [offline Rust host](../CONTRIBUTING.md#use-the-audit-library) can use `Workspace::records_audit` and `Workspace::middleware_request` for the same files. Keep the individual activity report separate from the reviewer's sheet. The returned request contains private IDs and is for simulation, not execution.

### Compare a middleware dry run

Before anyone acts, ask the workflow owner to simulate the exact request without making changes. Have them report **every effect**, including unexpected users or licenses, not just the intersection with your selection. Never populate effects by copying proposals. If the workflow affects other accounts, applications or identity-provider access, or cannot represent every effect, stop and mark the response incomplete.

Here is a synthetic `effects.json` for the example above. Replace the placeholder with the lowercase SHA-256 of the **original bytes of `dry-run.json`**, including any final newline, not the audit ID. Use the actual UTC simulation date. The owner can compute the digest with `shasum -a 256 dry-run.json` on macOS, `sha256sum dry-run.json` on Linux or `(Get-FileHash .\dry-run.json -Algorithm SHA256).Hash.ToLowerInvariant()` in PowerShell.

```json
{
  "kind": "middleware_dry_run",
  "version": 1,
  "worklist_sha256": "SHA256_OF_ORIGINAL_REQUEST",
  "application": "custom",
  "workspace": "ops",
  "account": "orgA",
  "authority_id": "workflow-A",
  "as_of": "2026-12-20",
  "complete": true,
  "effects": [
    {"user_id": "app-1", "grant_id": "rule-pro", "license": "pro",
     "action": "unassign", "target": null, "access_active": true, "admin": false}
  ]
}
```

Use one named JSON object per application user ID and source license, in any order. `action` must be a string. `target` is the new license for `downgrade`, explicitly `null` for `unassign` and `remove_addon`. Report the resulting access and administrator state. Preserve case and omit personal details. Keep both files private.

```sh
seatwise verify --app ops --worklist dry-run.json --before ops.csv \
  --dry-run effects.json --as-of YYYY-MM-DD --export simulation-check.json
```

Home option **22** runs the same offline comparison. The original inventory and simulation must be from today or yesterday UTC, in that order or the same day. Seatwise rebuilds the selection from the original evidence. It rejects malformed, duplicate, incomplete or incorrectly bound input (exit 1, no receipt). Use one profile, not `--all`. The response limit is 16 MiB.

The private `middleware_dry_run_comparison` v1 receipt lists results by original CSV record. `matches` requires the same grant, action and destination with active, non-admin access. `differs` indicates a conflict. `incomplete` means a selected effect was missing. `unexpected_effects` gives **one-based positions** in the response, not roster records. A different user or source license can produce both a missing and an unexpected effect. Check `exact_match`, not just `matched`: any difference or extra effect returns exit 3. Investigate and repeat the review.

Exit 0 means the reported effects match, **not** that the report is authentic, complete in reality, approved or executed. Check provenance separately. Obtain independent approval and snapshot the original state before any external action.

### Preserve a middleware review

For a simulation from **today UTC**, record `dry_run_sha256` separately from the reviewed, exact-match `simulation-check.json`. Supply the original response, not the comparison receipt. Choose **27**, then **1**, or replace `EFFECTS_PIN` below with that digest:

```sh
seatwise snapshot --app ops --worklist dry-run.json --dry-run effects.json \
  --dry-run-sha256 EFFECTS_PIN --export ops-before.json
```

Seatwise replays every effect and rebuilds the request against the fresh saved inventory, grants and policy. A different response, extra effect, changed grant or stale simulation stops capture. This is for one middleware profile only. Ordinary manual worklists do not accept simulation flags.

The private `middleware_assignment_snapshot` v1 contains the [original assignments](#save-original-assignments) for **all** users and the simulation digest, not the effects or grant IDs. Keep the printed **Snapshot SHA-256** separately. After synchronization, replace `SNAPSHOT_PIN` with that value and compare independent application evidence, even if the original workspace has changed:

```sh
seatwise verify --app ops --worklist dry-run.json --snapshot ops-before.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --whole-inventory \
  --observed effective.csv --export verified.json
```

Use `--template` instead of `--observed effective.csv` with a new `.csv` output to prepare blank observations. The v4 comparison receipt links the request, dry run, snapshot and observation digests. Without a snapshot, [original-roster verification](#compare-the-outcome-of-manual-work) still requires the unchanged inputs. Never use a simulation as evidence of effective access.

### Check a simulation against external decisions

A workflow can simulate the requested changes exactly even if the team declined one of them. To check both, choose **27**, then **5**, or use both independently retained digests:

```sh
seatwise snapshot --app ops --worklist dry-run.json \
  --dry-run effects.json --dry-run-sha256 EFFECTS_PIN \
  --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --export ops-reviewed.json
```

Start with the [full external review](#record-external-review-decisions) and a separate [private request](#middleware-reviews-with-stable-identities) from a records audit of the same inventory. The proposal audit and decision sheet alone cannot export workflow IDs. Use the complete returned sheet, not a team's partial reply. Add `--hold-figma` exactly when the portfolio includes Figma.

Seatwise rechecks every audited subscription, including pending, declined and held assignments. **All** acceptances must match this request for one profile and one workflow authority. No extra records, other accepted profiles or access loss qualify. If the decisions span multiple workflows, use the manual portfolio process instead. A failure saves no snapshot.

Keep the v2 `middleware_assignment_snapshot` and its digest separately. Use `verify --app ops` as above, substituting `ops-reviewed.json` and its digest. The v6 receipt adds `decisions.audit_sha256` and `decisions.sheet_sha256` to the v4 evidence. Check all digests against your retained copies. Neither a digest nor a matching simulation identifies the reviewer, approves a change or proves it took effect.

### Submit a request to local middleware

Use this only with a workflow owner who reviews each submission **before** acting. The file asks for approval. It never directs an automatic write. Seatwise neither runs a script nor calls a service. For a rehearsal use a new, unwatched directory with synthetic inputs.

Start from the [decision-bound snapshot](#check-a-simulation-against-external-decisions). The proposal audit, every included inventory, simulation and snapshot must all be from **today UTC**. Finish all decisions and accept exactly one downgrade, unassignment or add-on removal that preserves access. Reconcile ownership for every assignment in that profile, including protected people. No deactivation, suspension, access loss or Figma submission qualifies.

Ask the receiver to confirm the source and destination rules against the actual workflow, then provide `seatwise-route.json` in a dedicated, privately administered local outbox. Trust the directory and its parents separately. Use a filesystem with hard links, owner-only access (`0700` on Unix) or a private Windows ACL, and no symlink for the directory or route. Verify the receiver, path and digests through a separate trusted channel. A matching hash alone authenticates neither party.

Here the owner confirms that removing `rule-pro` leaves the user's account and application access intact. Replace `SNAPSHOT_PIN` with the lowercase SHA-256 of `ops-reviewed.json` **before** recording the route's own SHA-256. Keep the exact route bytes (up to 1 MiB) separately for replay.

```json
{
  "kind": "middleware_route",
  "version": 1,
  "snapshot_sha256": "SNAPSHOT_PIN",
  "application": "custom",
  "workspace": "ops",
  "account": "orgA",
  "authority_id": "workflow-A",
  "grant_id": "rule-pro",
  "license": "pro",
  "action": "unassign",
  "target": null,
  "target_grant_id": null,
  "dedicated": true,
  "preserves_access": true
}
```

For `remove_addon` also supply both target fields as `null`. For `downgrade` supply the exact tier and a different dedicated rule, for example `"target": "basic", "target_grant_id": "rule-basic"`. The independent bound grant export must already corroborate that rule for an existing assignment on that tier under the same workflow. If the tier is empty or the rule is shared across entitlements, stop and investigate.

Preview with **35** or:

```sh
seatwise app submit --app ops --from proposals.json \
  --decisions reviewed.decisions.json --worklist dry-run.json --dry-run effects.json \
  --snapshot ops-reviewed.json --snapshot-sha256 SNAPSHOT_PIN \
  --outbox workflow-outbox --route-sha256 ROUTE_PIN
```

Add `--hold-figma` exactly when the audit includes Figma. Seatwise uses the snapshot's decision and simulation digests, rechecks the reviewed portfolio including declines and holds, and must reproduce the snapshot byte for byte. Check the accepted-only forecast against the contract. No file is created during preview.

To queue the request, repeat with `--send` in a private terminal or choose to review private IDs in **35**. Verify the displayed path, account, user and rules, then type exactly `SUBMIT ops 1` for this example. Enter cancels. Seatwise checks the inputs again before publishing `request-ID.json` without overwriting. Record the printed submission digest independently. **Queued does not mean received, approved or executed.**

The outbox retains `.seatwise-ID.reserved`, an independent private copy that blocks another request for the same day, application, account, user and source license in that directory. The receiver must ignore hidden files, including `.seatwise-ID.tmp`. Do not remove reservations to retry. After interruption, an error or missing confirmation, reconcile with the receiver before taking any further action. A new day or different outbox does not deduplicate earlier requests.

#### Check a received request

On the same UTC day, use the original request reviewed for simulation, the receiver's archived route and independently confirmed digests. Replace `ID` with the exact request ID. No workspace, full roster or credentials are needed.

```sh
seatwise app check-submission --submission request-ID.json --submission-sha256 SUBMISSION_PIN \
  --worklist dry-run.json --worklist-sha256 REQUEST_PIN \
  --route seatwise-route.json --route-sha256 ROUTE_PIN --snapshot-sha256 SNAPSHOT_PIN
```

The check reconstructs the exact `middleware_submission` v1 bytes and filename. The private file includes the application user ID, request ID, date, worklist and route digests, route and `requires_receiver_approval: true`. It omits emails, activity, financial data and reviewer references. Hash the original route file, not the reformatted object inside the submission.

The queued file can still match after a rule changes. To check the **current assignment**, have the receiver independently export today's complete [bound-flat grants](#middleware-reviews-with-stable-identities), including dependencies outside the application. Keep the CSV private at the receiver. Confirm its digest separately and add both flags:

```sh
seatwise app check-submission --submission request-ID.json --submission-sha256 SUBMISSION_PIN \
  --worklist dry-run.json --worklist-sha256 REQUEST_PIN \
  --route seatwise-route.json --route-sha256 ROUTE_PIN --snapshot-sha256 SNAPSHOT_PIN \
  --current-grants current.csv --current-grants-sha256 CURRENT_PIN
```

The original application user must still hold the source tier through that exact workflow and rule. For a downgrade, another person must hold the destination tier through the reviewed destination rule, and the selected person must not already hold it. Shared rules, competing assignments or ambiguous ID/email links in the subscription stop the check. Omit both grant flags to check only the submission and its bindings.

**Check effective access separately.** A rule can still match after the person loses access or becomes an administrator. Use `seatwise app grant-formats --template observations --out access.csv`. Fill it from today's independent application export for the selected user only, not from the grant export or simulation. For the unassignment above, the person should **still have** Pro before any work:

```csv
application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin
custom,ops,orgA,2026-12-20,app-1,lee@example.com,pro,true,true,false
```

Use today's UTC date. Include every tier held by that user, even unrelated add-ons. For a downgrade, also include the destination with `assigned=false` only if the application confirms it. Never treat a missing row as a negative answer. Keep both grant flags and add `--current-access access.csv --current-access-sha256 ACCESS_PIN` with the independently confirmed digest.

The joint check requires matching account, immutable ID and normalized email, active access, no admin role, and agreement on all assigned tiers. A missing required tier, an unexpected assignment or a disagreement returns exit 3 without identifying anyone. Invalid evidence, including a wrong digest, date, scope or identity, duplicate rows, an empty file or a CSV over 64 MiB, returns exit 1. Independently confirm export completeness and other protections. These checks cannot prove that a later change will preserve access.

Exit 0 means the file matches, **not permission to apply it**. The receiver must authenticate the sender, deduplicate the ID across all queues, check prior outcomes and current assignments, confirm dedicated rules and continued access, and obtain separate approval. After any change, [verify the entire inventory](#preserve-a-middleware-review) using `ops-reviewed.json` and [compare the actual rules](#check-independent-middleware-grants).

### Run a trusted workflow receiver

Only a separately integrated Rust host can call `seatwise::apps::middleware::receiver::execute`. This experimental API is **not** a built-in workflow client. The CLI can queue a request, not execute it. Never use file arrival as authorization. If you cannot make one atomic conditional assignment change, keep the workflow manual.

1. **Rebuild the review.** Supply the complete trusted workspace, original sender inputs and independently pinned snapshot and route, not just the outbox file. Use today's UTC evidence. Unlike submission preview, the receiver requires pricing for every subscription in the reviewed portfolio, including held ones. Configure the contract **before** auditing. The selected profile needs a single `bound-flat` source without mixed directory inputs or access-loss checks.
2. **Approve separately.** The host authenticates the sender, checks earlier outcomes across queues and days, and gets explicit approval for the exact submission and forecast. Only one dedicated downgrade, unassignment or add-on removal qualifies. No Figma change, identity change, access loss or administrator change is permitted.
3. **Check both systems.** Obtain fresh complete grants, including dependencies in other subscriptions, and independent application observations for **everyone** in the selected profile. Include protected users, all their tiers and any unassigned destination. Each CSV is limited to 64 MiB. Both must agree with the original state.
4. **Reserve before writing.** The receiver records the daily request ID durably before handing the host one conditional change. The host must recheck authorization, protections, UTC date and the exact original state atomically with the write. Do not substitute a read followed by an unconditional update.
5. **Verify independently.** Read both systems again after synchronization. Only the selected source and destination may change. A header-only grant CSV is valid only when the change removes the very last grant in the complete export. Still report the absent tier and continued application access explicitly. Supply [independent workflow observations](#check-independent-middleware-grants) bound to the new whole-inventory v6 receipt. Neither the write response nor the simulation is evidence of the outcome.

For a single machine, `LocalJournal` creates `workflow-ID.jsonl` in a separate, existing private directory. Each v1 file starts with `started`. A terminal `expired` means the day changed before the write, `uncertain` means the host could not confirm the write, and `unverified` means independent evidence did not confirm the result. `verified` includes the exact receipt as `receipt_json` and the evidence digests. Retain the original approval, exports and receipt separately and privately. Record the final journal SHA-256 independently.

**Never remove a reservation to retry.** Even an empty or torn file consumes the key. A missing final event, timeout or storage error can leave the actual state unknown. Stop and reconcile with the workflow owner and application administrator. A confirmed assignment is not a confirmed invoice reduction.

### Compare assignment owners

Run `seatwise app ownership sales` (home option **20**) before auditing a mapped profile with independent grants. It reads the saved inventory or inbox. To compare a different snapshot without changing the profile, use `seatwise app ownership sales --csv seats.csv --as-of 2026-12-20 --json`. Grant exports must have the same date. This offline check needs no credentials, impact attestations or billing information.

For the whole portfolio, enter `*` at option **20** or run:

```sh
seatwise app ownership --all
seatwise app ownership --all --json --show-records
```

`--all` uses saved sources only. Each mapped profile with grants needs its dated CSV or fresh inbox. A fixed CSV may be historical, so check the dates before acting. Seatwise compares the complete authority exports across profiles before printing anything. Contradictory snapshots, a missing required file or an authority claiming a subscription that omits it stop the entire check. Use `app check --all` separately for scheduling, linked evidence and financial coverage.

In `portfolio_ownership` JSON, `checked` groups dates, counts and reconciliation results by profile key. `unconfigured` lists mapped profiles without independent grants; their inventories aren't inspected. `figma` lists native profiles for separate provider checks. `mapped_reconciled` requires at least one mapped subscription, no missing sources and every checked assignment matched. Unconfigured profiles return exit 3 even when all checked assignments match. A Figma-only workspace returns exit 1. Version 1 omits record numbers; `--show-records` selects version 2 and adds discrepancies within each checked profile.

The `assignment_ownership` v1 report counts every inventory assignment, including protected and active people. `counts.matched` groups confirmed routes by owner and grant kind. `counts.blocked` counts one primary reason per remaining assignment: `missing`, `shared`, `nested`, `indirect`, `conflicting` or `mismatch` (application ID, declared owner or directory identity). `counts.grant_only` counts distinct email/license pairs in the selected application and workspace that are absent from the inventory. Neither output includes people, grant IDs or directory IDs.

To locate a discrepancy, use `seatwise app ownership sales --show-records` or opt in at the home prompt. Add `--json` for v2: the same counts plus `records.blocked` (inventory record, reason and first matching source or `null`) and `records.grant_only` (first source per missing inventory assignment). A source is a `grant` record in a flat export or an `assignment` and `membership` pair in separate exports. Matched rows are omitted.

Count the CSV header as record 1; embedded newlines in quoted fields do not start a record. Use only the exact files compared. A reference is a starting point, not a list of every duplicate, dependency or parent group. Check all related rows before correcting the exports. Keep references private and rerun after any edit. They are not worklist selections.

Exit codes with or without record numbers:

- **0:** all assignments matched. This does not confirm that the export is complete or that changes are safe.
- **3:** ownership needs review. A blocked route prevents proposals for that assignment. Any grant-only assignment stops the entire subscription audit and pricing, even with a positive access-loss assessment. Reconcile the source exports and rerun. Do not filter away other applications to obtain a match.
- **1:** invalid input, such as mismatched dates, missing files, inconsistent snapshots or incomplete grant coverage.

### Compare direct Entra app roles

If one Entra enterprise application controls a mapped subscription through **one direct app role per user**, compare its assignments against both the application roster and independent directory CSVs. This optional offline check is separate from Figma, Microsoft 365 SKU licensing, and any approval or execution. It does not change an audit or its saved inputs.

Start with a saved profile like `seatwise.d/art.toml`:

```toml
version = 1
application = "custom"
workspace = "art"
account = "art42"
csv = "art.csv"
as_of = "2026-12-20"
grants = { assignments = "art-roles.csv", memberships = "art-members.csv" }

[policy]
owner = "entra"
licenses.pro.inactive = "review"
licenses.basic.inactive = "keep"
```

Use the actual directory tenant and user object IDs (lowercase GUIDs) alongside the application's own stable IDs. The personal grant is the **assignment ID**, not the role ID. Here are `art.csv`, `art-roles.csv` and `art-members.csv` in order. As with ordinary ownership checks, retain all dependencies, not just the rows you want to match.

```csv
account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active
art42,art-1,lea@example.com,pro,2025-01-01,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb,2026-12-18
art42,art-2,ira@example.com,basic,2025-01-01,true,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,cccccccc-cccc-cccc-cccc-cccccccccccc,
```

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,grant-A,entra,direct,custom,art,pro
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,grant-B,entra,direct,custom,art,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,grant-A,bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb,lea@example.com,false
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,grant-B,cccccccc-cccc-cccc-cccc-cccccccccccc,ira@example.com,false
```

Independently review the provisioning rules with the app owner. Save `art-map.toml` **outside** `seatwise.d/` (1 MiB maximum). Bind the tenant and service principal **object ID**, not the client ID. Map each configured tier to one distinct role ID and exact claim value. Never infer a tier from a display name.

```toml
version = 1
application = "custom"
workspace = "art"
account = "art42"
tenant_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
service_principal_id = "dddddddd-dddd-dddd-dddd-dddddddddddd"
roles.pro = { id = "11111111-1111-1111-1111-111111111111", value = "Studio.Pro" }
roles.basic = { id = "22222222-2222-2222-2222-222222222222", value = "Studio.Basic" }
```

Collect the [service principal](https://learn.microsoft.com/graph/api/resources/serviceprincipal?view=graph-rest-1.0), all [role definitions](https://learn.microsoft.com/graph/api/resources/approle?view=graph-rest-1.0) and unfiltered [appRoleAssignedTo](https://learn.microsoft.com/graph/api/serviceprincipal-list-approleassignedto?view=graph-rest-1.0) results independently on the same UTC day. For the Graph v1.0 reads, use approved read access (`Application.Read.All`; delegated users also need a supported directory role). Confirm the tenant separately. Use the resource's incoming assignments, not its own `appRoleAssignments`. Recent changes can take time to replicate.

Save only the fields shown in this Seatwise `entra_app_roles` v1 envelope as `art-graph.json` (16 MiB maximum). Follow [every page](https://learn.microsoft.com/graph/paging), even empty pages. Set `has_more` from the presence of `@odata.nextLink`; never include links or credentials. Check the total independently, preserve page order and require each [assignment](https://learn.microsoft.com/graph/api/resources/approleassignment?view=graph-rest-1.0) to have `deletedDateTime: null`. Mark complete only after checking coverage.

```json
{
  "kind": "entra_app_roles", "version": 1, "as_of": "2026-12-20",
  "tenant_id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa", "complete": true, "total": 2,
  "service_principal": {
    "id": "dddddddd-dddd-dddd-dddd-dddddddddddd", "servicePrincipalType": "Application",
    "accountEnabled": true, "appRoleAssignmentRequired": true,
    "appRoles": [
      {"id":"11111111-1111-1111-1111-111111111111","value":"Studio.Pro","isEnabled":true,"allowedMemberTypes":["User"]},
      {"id":"22222222-2222-2222-2222-222222222222","value":"Studio.Basic","isEnabled":true,"allowedMemberTypes":["User"]}
    ]
  },
  "pages": [
    {"has_more":true,"value":[
      {"id":"grant-B","principalType":"User","principalId":"cccccccc-cccc-cccc-cccc-cccccccccccc","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"22222222-2222-2222-2222-222222222222","deletedDateTime":null}
    ]},
    {"has_more":false,"value":[
      {"id":"grant-A","principalType":"User","principalId":"bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"11111111-1111-1111-1111-111111111111","deletedDateTime":null}
    ]}
  ]
}
```

Run `seatwise app ownership art --entra-roles art-map.toml art-graph.json --json` or choose **20** then `:entra`. This example returns two matches. `entra_role_comparison` v1 counts principals, including protected users. `missing` and `unexpected` are relative to the reconciled roster. `replaced` means the assignment ID changed, even if the role also changed. `different_role` means only the role changed. Any discrepancy returns exit 3. Investigate and collect fresh exports before proceeding.

Unreconciled CSVs, inconsistent page markers or totals, a disabled or optional-assignment resource, disabled or unmapped roles, default access, multiple grants, group or service principal assignments stop the check (exit 1). All role definitions must allow only `User`. Do not filter unsupported rows out. Use ordinary ownership checks for other setups, including Teams and Microsoft 365 Copilot.

Seatwise cannot detect omissions shared by all exports. Agreement does not establish effective access, a paid license, permission to change a grant or support for an in-place role change. This report cannot replace independent before or after observations.

#### Collect direct Entra app roles

Use `app entra-roles` to produce the private `entra_app_roles` v1 file above. This reader is for **direct user assignments to one enterprise application** in the commercial Microsoft cloud. It does not read group memberships, infer Microsoft 365 licenses or change access.

Start with a mapped Entra profile, independent directory grant settings and a [pinned direct check](#require-direct-idp-evidence-for-audits). For a first report, choose **18** in `app edit PROFILE` and enter `:new` at the report prompt. Confirm the assignment count independently, including protected users. Offline preflight checks the profile, map digest, role definitions in the map and count limits. It doesn't load inventory or grants, or verify permissions or actual counts.

```sh
seatwise app entra-roles art --check-only --expect-count 2
```

For an authorized directory, use task **20** then `:entra-read`, or substitute the real profile and count below. Use a short-lived Graph OAuth access token with `Application.Read.All` for [the service principal](https://learn.microsoft.com/graph/api/serviceprincipal-get?view=graph-rest-1.0) and its [incoming assignments](https://learn.microsoft.com/graph/api/serviceprincipal-list-approleassignedto?view=graph-rest-1.0). To confirm the [organization ID](https://learn.microsoft.com/graph/api/organization-list?view=graph-rest-1.0), also use `User.Read` for delegated work or school access or `Organization.Read.All` for app-only access. Delegated users need a supported directory role with visibility of **all** assignments, not just users.

```sh
seatwise app entra-roles art --login
seatwise app entra-roles art --out fresh.json --expect-count 2
seatwise app ownership art --entra-roles art-map.toml fresh.json --json
seatwise app entra-roles art --logout
```

`--login` stores the token unverified in the OS credential manager for this tenant and service principal, separate from Figma and activity readers. Forget it with `--logout` before removing the profile or changing tenants or apps. This does not revoke access upstream.

Only `--out`, [`--deliver`](#keep-provider-reports-by-inventory-date) or a confirmed guided read contacts Graph. GET requests first confirm the tenant, then check the enabled, assignment-required app and its complete user-only role set before and after listing `appRoleAssignedTo`. The reader follows same-collection skip-token links, including after empty pages. It rejects redirects, filters, duplicate grants, missing deletion status, mixed assignment types, mismatched totals, changes to the reviewed settings and UTC rollover. Limits: 1 to 50,000 assignments, 1,000 pages, 10 MiB per response and 16 MiB for the saved report.

Choose a new `.json` path in a private directory. Retain the printed SHA-256 separately for [routing](#recheck-okta-or-entra-before-routing) or [replay](#replay-independent-provider-reports). The report contains IDs and role values, not display names, credentials or continuation URLs. Counts and role checks do not guarantee an atomic or current snapshot. Allow for replication delays and compare against independent, same-day inventory and grant evidence. Collection alone never confirms a downgrade.

### Compare Entra assignment groups

For enterprise apps where one static security group grants each tier, check the directory CSVs against an independent Graph export. This is **not** the direct user check, a Microsoft 365 SKU check or a Figma workflow. [Group-based app assignment](https://learn.microsoft.com/entra/identity/enterprise-apps/assign-user-or-group-access-portal) requires Entra ID P1 or P2. Only direct user members inherit the role, not users in nested groups.

In a separate example workspace reuse **only** `seatwise.d/art.toml`, `art.csv` and `art-map.toml` from [the direct example](#compare-direct-entra-app-roles). Do not configure `direct_check`. Supply these `art-roles.csv` and `art-members.csv` files instead. The grant ID is now the **group object ID**, not the role or assignment ID. Use lowercase GUIDs, one group per tier and one group per person. Include protected users and all dependencies.

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,entra,group,custom,art,pro
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,ffffffff-ffff-ffff-ffff-ffffffffffff,entra,group,custom,art,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb,lea@example.com,false
2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,ffffffff-ffff-ffff-ffff-ffffffffffff,cccccccc-cccc-cccc-cccc-cccccccccccc,ira@example.com,false
```

Collect the following independently in the same tenant and UTC day. Have an authorized directory owner supply the evidence; Seatwise needs no credentials. Use approved read access only. Graph v1.0 lists `Directory.Read.All` for group app role assignments, a broad permission. Check delegated role requirements separately. Follow every page, including empty pages. Never filter away an unsupported member, assignment or dependency.

1. In `roles`, use the same counted `entra_app_roles` layout as above, but require **only** `Group` principals in the application's incoming assignments. Include **every** assigned group, even if empty.
2. For each group, select the [group properties](https://learn.microsoft.com/graph/api/resources/group?view=graph-rest-1.0) below explicitly. Preserve nulls. Flatten all pages of [appRoleAssignments](https://learn.microsoft.com/graph/api/group-list-approleassignments?view=graph-rest-1.0) and [memberOf](https://learn.microsoft.com/graph/api/group-list-memberof?view=graph-rest-1.0) separately. The group must have exactly the incoming grant and no parent. Do not copy the incoming grant into the outgoing list. Check dynamic rules referencing this group, provisioning, external automation and other uses separately. Set `dedicated` only after ruling out shared use.
3. Record counted [direct members](https://learn.microsoft.com/graph/api/group-list-members?view=graph-rest-1.0) with `@odata.type` and `id`. **Graph v1.0 `/members` can omit service principals.** Independently check for them using a complete additional source before setting `service_principals_checked`. A truncated expansion or user-only query is not enough. Stop if coverage is uncertain. Set `complete` only after checking all pages, totals, dependencies and visibility.

Save the minimized Seatwise `entra_groups` v1 envelope as `art-groups.json` (16 MiB maximum):

```json
{
  "kind":"entra_groups","version":1,
  "roles":{
    "kind":"entra_app_roles","version":1,"as_of":"2026-12-20",
    "tenant_id":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa","complete":true,"total":2,
    "service_principal":{
      "id":"dddddddd-dddd-dddd-dddd-dddddddddddd","servicePrincipalType":"Application",
      "accountEnabled":true,"appRoleAssignmentRequired":true,
      "appRoles":[
        {"id":"11111111-1111-1111-1111-111111111111","value":"Studio.Pro","isEnabled":true,"allowedMemberTypes":["User"]},
        {"id":"22222222-2222-2222-2222-222222222222","value":"Studio.Basic","isEnabled":true,"allowedMemberTypes":["User"]}
      ]
    },
    "pages":[{"has_more":false,"value":[
      {"id":"link-B","principalType":"Group","principalId":"ffffffff-ffff-ffff-ffff-ffffffffffff","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"22222222-2222-2222-2222-222222222222","deletedDateTime":null},
      {"id":"link-A","principalType":"Group","principalId":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"11111111-1111-1111-1111-111111111111","deletedDateTime":null}
    ]}]
  },
  "groups":[
    {
      "properties":{
        "id":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","securityEnabled":true,"mailEnabled":false,
        "groupTypes":[],"assignedLicenses":[],"isAssignableToRole":false,"isManagementRestricted":null,
        "visibility":null,"onPremisesSyncEnabled":null,"onPremisesSecurityIdentifier":null,
        "membershipRule":null,"membershipRuleProcessingState":null
      },
      "appRoleAssignments":[{"id":"link-A","principalType":"Group","principalId":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"11111111-1111-1111-1111-111111111111","deletedDateTime":null}],
      "memberOf":[],"dedicated":true,"service_principals_checked":true,"complete":true,"total":1,
      "pages":[{"has_more":false,"value":[{"@odata.type":"#microsoft.graph.user","id":"bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"}]}]
    },
    {
      "properties":{
        "id":"ffffffff-ffff-ffff-ffff-ffffffffffff","securityEnabled":true,"mailEnabled":false,
        "groupTypes":[],"assignedLicenses":[],"isAssignableToRole":false,"isManagementRestricted":null,
        "visibility":null,"onPremisesSyncEnabled":null,"onPremisesSecurityIdentifier":null,
        "membershipRule":null,"membershipRuleProcessingState":null
      },
      "appRoleAssignments":[{"id":"link-B","principalType":"Group","principalId":"ffffffff-ffff-ffff-ffff-ffffffffffff","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"22222222-2222-2222-2222-222222222222","deletedDateTime":null}],
      "memberOf":[],"dedicated":true,"service_principals_checked":true,"complete":true,"total":1,
      "pages":[{"has_more":false,"value":[{"@odata.type":"#microsoft.graph.user","id":"cccccccc-cccc-cccc-cccc-cccccccccccc"}]}]
    }
  ]
}
```

Run `seatwise app ownership art --entra-groups art-map.toml art-groups.json --json` or choose **20**, then `:entra-groups`. The example matches both users. `entra_group_comparison` v1 counts each user once: `matched`, `different_group` (even if the role also changed), `different_role`, `missing` or `unexpected`. `missing_groups` and `unexpected_groups` count group IDs separately, including empty groups. Missing and unexpected are relative to the directory CSVs.

Exit 3 means valid evidence disagrees. Wait for replication and reconcile before proceeding. Invalid evidence, mixed assignments, inconsistent grant directions, nested, dynamic, synced or shared groups and overlapping users fail without a summary (exit 1). This comparison checks supplied files only. It cannot authenticate an export, prove isolation or effective access, or approve a change. To detect a replaced assignment with the same group and role in both Graph views, [compare two provider reports](#compare-independent-provider-reports). The CSV check runs during audits only if you [require group evidence](#require-entra-group-evidence-for-audits). It never replaces independent before and after observations.

### Require Entra group evidence for audits

For an Entra-managed subscription using the [group example](#compare-entra-assignment-groups), run `seatwise app edit art` and choose **19**. Supply the role map, its independently reviewed lowercase SHA-256 and the group report. The editor checks the saved inventory, directory exports and report before offering to save. Alternatively, append this table to `seatwise.d/art.toml` after replacing the placeholder:

```toml
[group_check]
map = "art-map.toml"
map_sha256 = "REPLACE_WITH_REVIEWED_DIGEST"
report = "art-groups.json"
```

Keep the reviewed map separate from daily deliveries. Calculate its digest over the exact approved bytes, for example with `shasum -a 256 art-map.toml`. Replace the report for each inventory date or [keep reports by day](#keep-provider-reports-by-inventory-date). Use **either** `group_check` **or** [direct_check](#require-direct-idp-evidence-for-audits), never both. `app check art --json` shows `group_check: true` without paths or pins; it checks settings, not report contents.

Missing, stale, incomplete or disagreeing evidence blocks ownership checks, inbox delivery, audits and reviews, including a base license that depends on this add-on. `app check --all` exits 3 and withholds new pins. Scheduled audits save no forecast. To diagnose the saved files, choose **20** then `:saved-groups` or run:

```sh
seatwise app ownership art --saved-groups --json
```

Add `--csv complete.csv --as-of YYYY-MM-DD` to inspect a rejected delivery outside the inbox. Use `--entra-groups art-map.toml replacement.json` instead of `--saved-groups` to check a replacement report with the same pinned map. Neither diagnostic changes the saved inputs. Even formatting changes to the report invalidate previous reviews. Use the [scheduled settings pin](#check-scheduled-settings) to detect removal of the requirement and the ownership pin to detect replacement groups or new app-role assignment IDs on existing groups. To remove the check, enter `-` at the map prompt in setting **19**, then confirm removal and profile replacement.

### Compare direct Okta app users

An application roster and a directory export can agree on the person and license even when Okta links that person to a different account in the application. Check this offline for a mapped subscription with one direct, synchronized app assignment per person and one string profile attribute that determines the tier. Confirm that mapping with the application owner. Do not use this for SSO-only assignments, groups, Figma or Microsoft 365 licensing.

Save `seatwise.d/desk.toml`:

```toml
version = 1
application = "custom"
workspace = "desk"
account = "desk42"
csv = "desk.csv"
as_of = "2026-12-20"
grants = { assignments = "desk-grants.csv", memberships = "desk-members.csv" }

[policy]
owner = "okta"
licenses.pro.inactive = "review"
licenses.basic.inactive = "keep"
```

Use independent `desk.csv`, `desk-grants.csv` and `desk-members.csv` files in that order. Keep every person, including protected users, and all grant dependencies. Use the canonical Okta org hostname as `authority_id`. The application `user_id` corresponds to Okta's `externalId`. The directory `user_id` corresponds to Okta's `id`, **not** an assignment ID. Keep the independent grant identifiers from the directory evidence.

```csv
account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active
desk42,desk-1,rio@example.com,pro,2025-01-01,false,seatwise-example.okta.com,00uExampleA,2026-12-18
desk42,desk-2,ani@example.com,basic,2025-01-01,true,seatwise-example.okta.com,00uExampleB,
```

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,seatwise-example.okta.com,grant-one,okta,direct,custom,desk,pro
2026-12-20,seatwise-example.okta.com,grant-two,okta,direct,custom,desk,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,seatwise-example.okta.com,grant-one,00uExampleA,rio@example.com,false
2026-12-20,seatwise-example.okta.com,grant-two,00uExampleB,ani@example.com,false
```

Save `desk-map.toml` outside `seatwise.d/` (1 MiB maximum). Use the app instance ID, not the app name. `licenseTier` is a fictional, app-specific field, not a built-in Okta license property. Supply its exact profile key and one distinct value per configured license.

```toml
version = 1
application = "custom"
workspace = "desk"
account = "desk42"
domain = "seatwise-example.okta.com"
app_id = "0oaExampleDesk"
attribute = "licenseTier"
tiers.pro = "Professional"
tiers.basic = "Basic"
```

Independently collect the [application](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/application/other/getapplication) and [all app users](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/applicationusers/other/listapplicationusers) on the same UTC day with approved `okta.apps.read` access. Confirm the org and app instance separately. Use unfiltered `GET /api/v1/apps/{appId}/users`, following the `Link` header's `next` relation until absent. Set `has_more` accordingly. Check the total independently. Never save credentials, links, cursors, full profiles or raw responses here.

Save just these fields in the Seatwise `okta_app_users` v1 envelope `desk-users.json` (16 MiB maximum):

```json
{
  "kind": "okta_app_users", "version": 1, "as_of": "2026-12-20",
  "domain": "seatwise-example.okta.com", "app": {"id":"0oaExampleDesk","status":"ACTIVE"},
  "complete": true, "total": 2,
  "pages": [
    {"has_more":true,"value":[
      {"id":"00uExampleB","externalId":"desk-2","scope":"USER","status":"PROVISIONED","syncState":"SYNCHRONIZED","profile":{"licenseTier":"Basic"}}
    ]},
    {"has_more":false,"value":[
      {"id":"00uExampleA","externalId":"desk-1","scope":"USER","status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"licenseTier":"Professional"}}
    ]}
  ]
}
```

Run `seatwise app ownership desk --okta-users desk-map.toml desk-users.json --json` or choose **20** then `:okta`. Expect two matches. Swap the `externalId` values and both links differ, even though the CSVs still agree. `okta_user_comparison` v1 counts each Okta user once. A `different_account` takes precedence over `different_tier`. `missing` and `unexpected` are relative to the reconciled inventory. Differences return exit 3.

Incomplete pages, pages over 500 users, conflicting IDs, unknown tiers, extra fields, unreconciled grants or an inactive application stop the check (exit 1). Every app user must be `ACTIVE` or `PROVISIONED`, with `scope = USER`, `syncState = SYNCHRONIZED` and a linked `externalId`. Do not filter out exceptions. Neither status proves effective access. Agreement cannot prove the grant was never replaced, rule out omitted dependencies or authorize changes. This comparison does not change the audit or contact Okta.

#### Collect direct Okta app users

To generate the report above instead of preparing it yourself, set up the [pinned direct check](#require-direct-idp-evidence-for-audits) for an Okta-owned profile. For a first report, choose **18** in `app edit PROFILE` and enter `:new` at the report prompt. The reader checks the profile and map, not the existing report, roster or grants. You can collect after a change without overwriting the original evidence.

Confirm the org, app instance and full assignment count independently, including protected people. Replace `2` with that count. Only the first command is suitable for the synthetic example. For an authorized tenant, use task **20** then `:okta-read`, or:

```sh
seatwise app okta-users desk --check-only --expect-count 2
seatwise app okta-users desk --login
seatwise app okta-users desk --out fresh.json --expect-count 2
seatwise app ownership desk --okta-users desk-map.toml fresh.json --json
seatwise app okta-users desk --logout
```

`--check-only` checks local settings and count limits, not permissions or live assignments. Use a short-lived [org authorization server OAuth token](https://developer.okta.com/docs/guides/implement-oauth-for-okta/main/) with only `okta.apps.read` and read access to the entire app. `--login` saves it unverified through a hidden prompt in the OS credential manager, separate from Figma and activity credentials. Profiles for the same org and app instance share this entry. Use `--logout` before changing the map or removing the profile. This forgets the local token, not the upstream grant.

Only `--out`, [`--deliver`](#keep-provider-reports-by-inventory-date) or a confirmed guided read contacts Okta. It checks the active app ID and `lastUpdated` before and after the unfiltered user list. It follows only same-collection `next` links with an opaque `after` cursor and optional `limit=500`, without redirects. Limits: 1 to 50,000 users, 100 nonempty pages, 500 users per page, 10 MiB per response and 16 MiB for the report. A changed count, app update, invalid assignment, changed settings or UTC rollover stops collection. There are no membership or profile writes.

Use a new `.json` file in a private directory. The report contains the org, app, linked IDs, statuses and mapped tier, not full profiles, credentials or pagination links. Keep its printed SHA-256 separately for [routing](#recheck-okta-or-entra-before-routing) or [replay](#replay-independent-provider-reports). The digest detects byte changes, not provenance. Pagination is not an atomic snapshot. A matching count cannot prove that all the right users were visible. Compare independently with the same day's inventory and grants before using the file for an audit.

### Compare Okta assignment groups

Use this offline check when a single group profile sets a person's tier and Okta links each app user to a stable downstream account. A matching CSV grant alone cannot tell you whether Okta provisioned the right account. This is not for mixed direct and group assignments, Figma, Microsoft 365 licensing or SSO without provisioning.

Reuse `seatwise.d/desk.toml`, `desk.csv` and the independently reviewed `desk-map.toml` from the [direct Okta example](#compare-direct-okta-app-users). Replace `desk-grants.csv` and `desk-members.csv` with the group exports below. Use the actual Okta group ID as `grant_id`. Keep one dedicated group per tier, one direct membership per person and every dependency, including those outside this application.

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,seatwise-example.okta.com,00gExamplePro,okta,group,custom,desk,pro
2026-12-20,seatwise-example.okta.com,00gExampleBasic,okta,group,custom,desk,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,seatwise-example.okta.com,00gExamplePro,00uExampleA,rio@example.com,false
2026-12-20,seatwise-example.okta.com,00gExampleBasic,00uExampleB,ani@example.com,false
```

Collect independent evidence on the same UTC day. Use approved read permissions with visibility into the complete population. Never include tokens, pagination URLs, full profiles or unrelated identifiers. On **every** list follow the opaque `Link` header's `next` relation until absent. Do not filter. For paged fields set `has_more` from that header and check totals independently.

1. With `okta.apps.read`, collect the [app and its users](#compare-direct-okta-app-users) in `users`. Require `scope = GROUP`, a linked `externalId`, synchronized status and the mapped profile value. Collect [app group assignments](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/applicationgroups/other/listapplicationgroupassignments) separately in `pages` (up to 200 per page). Keep each ID, distinct priority and the single tier attribute. Overlap can change which profile wins. Seatwise rejects it rather than guessing from priority.
2. With `okta.groups.read`, confirm each group is an `OKTA_GROUP`. Record all [assigned app IDs](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/group/other/listassignedapplicationsforgroup) in `apps` and all [members](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/group/other/listgroupusers) in the group's `pages` (use `limit=200`). Require active users. Check [rules for each membership](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/group/other/listgrouprulesforuseringroup). An empty result alone does not establish manual control.
3. Check [all org rules](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/grouprule/other/listgrouprules), including inactive rules, for references and targets. Inspect [admin roles](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/roleassignmentbgroup/other/listgroupassignedroles) with `okta.roles.read` and [Group Push mappings](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/grouppushmapping/other/listgrouppushmappings) with `okta.apps.read` and `okta.groups.read`. Record empty `rules`, `roles` and `push_mappings` lists **only** after verifying there are no relevant entries. Confirm no external automation, shared access or other dependencies before declaring `dedicated`. Stop if any check is unavailable or uncertain.

Save the minimized Seatwise `okta_groups` v1 envelope as `desk-groups.json` (16 MiB maximum). Each `complete` covers all data in that section, including dependencies. The nested app users, group assignments and group memberships must agree internally.

```json
{
  "kind":"okta_groups","version":1,"as_of":"2026-12-20",
  "domain":"seatwise-example.okta.com","app_id":"0oaExampleDesk",
  "users":{
    "kind":"okta_app_users","version":1,"as_of":"2026-12-20",
    "domain":"seatwise-example.okta.com","app":{"id":"0oaExampleDesk","status":"ACTIVE"},
    "complete":true,"total":2,
    "pages":[{"has_more":false,"value":[
      {"id":"00uExampleB","externalId":"desk-2","scope":"GROUP","status":"PROVISIONED","syncState":"SYNCHRONIZED","profile":{"licenseTier":"Basic"}},
      {"id":"00uExampleA","externalId":"desk-1","scope":"GROUP","status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"licenseTier":"Professional"}}
    ]}]
  },
  "complete":true,"total":2,
  "pages":[
    {"has_more":true,"value":[{"id":"00gExampleBasic","priority":1,"profile":{"licenseTier":"Basic"}}]},
    {"has_more":false,"value":[{"id":"00gExamplePro","priority":0,"profile":{"licenseTier":"Professional"}}]}
  ],
  "groups":[
    {
      "id":"00gExamplePro","type":"OKTA_GROUP","apps":["0oaExampleDesk"],
      "roles":[],"rules":[],"push_mappings":[],"dedicated":true,"complete":true,"total":1,
      "pages":[{"has_more":false,"value":[{"id":"00uExampleA","status":"ACTIVE","rules":[]}]}]
    },
    {
      "id":"00gExampleBasic","type":"OKTA_GROUP","apps":["0oaExampleDesk"],
      "roles":[],"rules":[],"push_mappings":[],"dedicated":true,"complete":true,"total":1,
      "pages":[{"has_more":false,"value":[{"id":"00uExampleB","status":"ACTIVE","rules":[]}]}]
    }
  ]
}
```

Run `seatwise app ownership desk --okta-groups desk-map.toml desk-groups.json --json` or choose **20** then `:okta-groups`. Both people match. Swap only the `externalId` values: `okta_group_comparison` v1 reports two `different_account` results and exits 3. Each person counts once: changed account takes precedence over changed group, then changed tier. Missing and unexpected users and groups are relative to the directory CSVs. An extra empty group also blocks agreement. An inconsistent report, duplicate membership, unfinished page or unsafe dependency fails without counts (exit 1).

To require agreement on every audit, run `seatwise app edit desk`, choose **19**, then supply `desk-map.toml`, its independently reviewed SHA-256 and `desk-groups.json`. The same [group_check settings and review binding](#require-entra-group-evidence-for-audits) apply. Diagnose with `seatwise app ownership desk --saved-groups --json` or **20** then `:saved-groups`. Never combine `direct_check` and `group_check`. Seatwise cannot authenticate these files, prove isolation or effective access, or detect omitted dependencies. It does not contact Okta or modify memberships.

### Require direct IdP evidence for audits

By default the direct Entra and Okta comparisons are separate diagnostics. To stop an audit when a linked account, assignment or tier disagrees, use `seatwise app edit PROFILE`, setting **18**. This option requires a mapped account, license rules, separate directory assignments and memberships, and `owner = "okta"` or `"entra"`. Use it only when every person has a direct assignment under the same authority. It is not for Figma, Microsoft 365 licensing or groups.

1. Run the [Okta](#compare-direct-okta-app-users) or [Entra](#compare-direct-entra-app-roles) example with your own private files. Check the account, organization, instance and mapping independently. Keep the map outside `seatwise.d/` and separate from daily deliveries.
2. Calculate the SHA-256 of the exact reviewed TOML file, for example with `shasum -a 256 desk-map.toml` or `(Get-FileHash desk-map.toml -Algorithm SHA256).Hash.ToLowerInvariant()`. Keep the lowercase digest in a trusted location. Never derive the expected value from an unreviewed delivery.
3. Enter the map path and reviewed digest. If you have a report, give its path. The editor checks all assignments, including protected people, against the saved inventory and independent grants before offering to back up and replace the profile. Enter cancels at each prompt.

**No report yet?** When adding a direct check for the first time, enter `:new` at the report prompt, then a new `.json` path in an existing private directory. The editor checks the map locally and rechecks it and the destination after you confirm. It does not read credentials, contact the provider or create the report. **Saving blocks audits, including scheduled runs, until the report agrees with the inventory and grants.**

Use task **20**, then `:okta-read` or `:entra-read` and your profile. Check settings with **1**, save the read-only token with **2** if needed, then choose **3** to collect. Enter the independent user count and `:saved` for the configured destination. Check the displayed account and path before confirming. Run `seatwise app ownership PROFILE --saved-direct` to reconcile the result. Readers never overwrite files. Replacements and group checks still require an existing report. To remove a direct requirement, use setting **18**, enter `-` at the map prompt and confirm both prompts.

Alternatively, append this table to `seatwise.d/desk.toml` after replacing the placeholder with the reviewed 64-character digest:

```toml
[direct_check]
map = "desk-map.toml"
map_sha256 = "REPLACE_WITH_REVIEWED_DIGEST"
report = "desk-users.json"
```

For `art`, use `art-map.toml`, its own digest and `art-graph.json`. Replace the report at the configured path for each new inventory day or [keep reports by day](#keep-provider-reports-by-inventory-date). The report and directory exports must match the inventory's UTC date. `app check PROFILE --json` reports `direct_check: true` without revealing paths or pins; it does not check file contents.

Ordinary ownership checks, audits, reviews and worklist reconstruction now require agreement. A base license audit checks required evidence for each linked add-on even when you select only the base profile. Missing, stale, malformed or disagreeing evidence stops the operation (exit 1). `app check --all` instead reports invalid evidence and exits 3 without issuing new pins. A failed scheduled audit produces no forecast.

For discrepancy counts from the **configured** map and report, choose task **20**, enter `:saved` and select the profile, or run:

```sh
seatwise app ownership desk --saved-direct --json
```

If an inbox delivery failed, add `--csv complete.csv --as-of YYYY-MM-DD` to compare the completed inventory outside the inbox, not the previous delivery. This does not publish the CSV. Use `--okta-users MAP REPORT` or `--entra-roles MAP REPORT` **instead** to diagnose a replacement report with the same pinned map. The comparisons exit 0 for agreement, 3 for discrepancies, or 1 for missing or invalid evidence. They never change settings.

Even formatting changes to the map require a new pin. The exact map and report bytes bind each review, so retain both with the original CSVs. A new report requires a new review but does not itself change the [scheduled settings pin](#check-scheduled-settings). Use that pin to detect removal or replacement of the requirement. Importing a CSV alone does not check the provider. [Inbox delivery](#deliver-an-inventory) checks the required evidence **before** publishing. These checks are offline and a match never authorizes a change.

### Keep provider reports by inventory date

To retain earlier Okta or Entra reports, replace `report` with `report_inbox` in **either** `[direct_check]` or `[group_check]`. Keep the reviewed map and its digest. For example, in the `desk` direct check:

```toml
[direct_check]
map = "desk-map.toml"
map_sha256 = "REPLACE_WITH_REVIEWED_DIGEST"
report_inbox = "desk-evidence"
```

Create a private directory for this profile, separate from the map and inventory inbox. In `app edit PROFILE`, choose **18** (direct) or **19** (groups) and enter `:inbox` at the report prompt. Supply the directory, not a filename. Existing checks and groups require matching evidence. To prepare the **first direct** report before collection, enter `:new` then `:inbox`. `app check PROFILE --json` shows `report_inbox: true` without the path.

An inventory dated `2026-12-20` requires `desk-evidence/assignments-2026-12-20.json`, even if a newer report is present. Seatwise never substitutes another date. The directory and report must not be symlinks. A missing file, a non-regular file, the wrong date inside the JSON or a mismatch with the pinned map or grants blocks the audit.

1. Collect the provider evidence **before** delivering the inventory. For groups, supply the complete independently collected group report. For direct assignments, use the matching authorized reader with an independently confirmed count, for example `seatwise app okta-users desk --deliver --expect-count 2` or `seatwise app entra-roles art --deliver --expect-count 2`. Task **20**, reader choice **3**, then `:saved` targets the same file.
2. The reader writes **today's UTC report only**. It syncs a private `assignments-YYYY-MM-DD.tmp` and publishes the complete JSON without replacing an existing report. Use a filesystem that supports hard links. If a staging file remains, check for an active or interrupted delivery before removing it. Never rename a current report to cover a missed day.
3. Supply independent assignment and membership CSVs for the same date, then [deliver the inventory](#deliver-an-inventory) or set the dated CSV. Check `app ownership PROFILE --saved-direct` or `--saved-groups`, then `app check --all` before scheduling. These checks and scheduled audits stay offline.

Changing the configured directory changes the settings pin. Adding a daily file does not. Only the selected report's exact bytes enter that day's review. Retain the map, inventory, grants, reports and separate digests privately according to your retention policy. A filename or digest does not prove provenance. For [pre-change routing](#recheck-okta-or-entra-before-routing), collect a **separate fresh** report after snapshot capture. For direct assignments, use `--out fresh.json` outside the inbox.

### Nested directory groups

A group can have one application assignment and still provide access elsewhere through a parent. For directories with effective nesting, add `--group-links links.csv` to the separate directory exports, or set `group_links = "links.csv"` alongside `assignments` and `memberships` inside `grants`. Guided setup asks for this file after the membership CSV. `app check` reports the setting, not the contents. Without it Seatwise cannot infer relationships between different group IDs.

For example, this synthetic `roles.csv` assigns `hosts` to Zoom and `sales` to Gong. The intermediate `regional` group has no direct app assignment.

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,example-directory,hosts,google,group,zoom,meetings,licensed
2026-12-20,example-directory,sales,google,group,gong,sales,paid
2026-12-20,example-directory,a1,google,direct,zoom,meetings,licensed
```

In `links.csv`, list each direct **child to parent** edge once. Include all populated paths to assigned groups in the same directory, including branches outside the portfolio.

```csv
as_of,authority_id,child_group_id,parent_group_id
2026-12-20,example-directory,hosts,regional
2026-12-20,example-directory,regional,sales
```

In `effective.csv`, include every effective member of every linked group, including intermediate groups. Use one row per person per group and mark `inherited=true` if any path is indirect, even when a direct membership also exists. Check this independently. Do not assume all directories or applications propagate nested assignments.

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,example-directory,hosts,d1,lee@example.com,false
2026-12-20,example-directory,regional,d1,lee@example.com,true
2026-12-20,example-directory,sales,d1,lee@example.com,true
2026-12-20,example-directory,a1,d2,jo@example.com,false
```

Use this mapped `meetings.csv`:

```csv
email,license,assigned_on,protected,authority_id,directory_user_id,last_active,last_hosted,last_paid_feature
lee@example.com,licensed,2025-01-01,false,example-directory,d1,2026-09-01,2026-09-01,2026-09-01
jo@example.com,licensed,2025-01-01,false,example-directory,d2,2026-09-01,2026-09-01,2026-09-01
```

```sh
seatwise app add zoom --name meetings --owner hybrid --recommended --coverage-days 180 \
  --assignments roles.csv --memberships effective.csv --group-links links.csv \
  --csv meetings.csv --as-of 2026-12-20
seatwise app ownership meetings --json  # expected exit 3: one nested grant, one direct match
seatwise app ownership meetings --show-records  # inventory 2, assignment 2, membership 2
seatwise audit --all --only meetings
```

Expect one review and one manual proposal. Lee's group feeds another group, so removing Lee could affect Gong. Only Jo's separate direct assignment is eligible for a proposal. No access changes. Missing parent membership, inconsistent identifiers, cycles, direct user assignments used as groups and paths ending without an application grant stop the audit. Preserve all three exports unchanged through verification. A changed links file requires a new audit even if the decisions stay the same.

### Mixed assignment sources

If some licenses come from directory groups and others from a separate administrator or workflow, keep the directory files intact. Add one complete flat export for the other authorities with `--grants` alongside `--assignments` and `--memberships`. In guided hybrid setup or `app edit` option 11, enter the flat file after the optional links file. In TOML, add `flat = "other.csv"` inside `grants` alongside `assignments` and `memberships`.

For example, in a fresh directory use the [nested Zoom example](#nested-directory-groups) files and this additional `other.csv`:

```csv
as_of,application,workspace,email,license,owner,kind,authority_id,grant_id
2026-12-20,zoom,meetings,jo@example.com,licensed,middleware,middleware,workflow,rule1
2026-12-20,zoom,meetings,sam@example.com,licensed,direct,direct,console,a1
```

Append this row to `meetings.csv` under its existing header:

```csv
sam@example.com,licensed,2025-01-01,false,,,2026-09-01,2026-09-01,2026-09-01
```

```sh
seatwise app add zoom --name meetings --owner hybrid --recommended --coverage-days 180 \
  --assignments roles.csv --memberships effective.csv --group-links links.csv \
  --grants other.csv --csv meetings.csv --as-of 2026-12-20
seatwise app ownership meetings --show-records --json
seatwise audit --app meetings
```

Expect exit 3 from the comparison: Lee's group is nested and Jo has two competing grants. Only Sam can receive a manual proposal. Directory matches require both stable directory fields. Leave `authority_id` and `directory_user_id` blank for flat assignments in the roster, not in the grant export. A stray directory identifier on such a row requires review.

All files must cover the same UTC date. An authority appearing in both formats stops the audit, even if it only differs in capitalization. Record references point to the directory pair first for a conflict across files. Keep all files unchanged for review and verification. This check neither discovers omitted grants nor contacts a provider.

### Review potential access loss

`remove_access`, `suspend` and `deactivate` are never fallback actions. A rule for one of these actions requires explicit `coverage_days` covering the policy, one assignment per person, a unique stable application `user_id`, and an independent, unshared grant matching the owner. Provide a separate same-day impact assessment via `--access-checks impact.csv` or top-level `access_checks = "impact.csv"` alongside the grant source. Without this evidence, even `--include-access-loss` cannot turn a review into a proposal.

```csv
as_of,application,workspace,account,user_id,email,license,owner,action,releases_license,data_preserved,ownership_resolved,restorable,reactivation_prevented,isolated
2026-12-20,custom,sample,,u1,lee@example.com,pro,okta,deactivate,true,true,true,true,true,true
```

Attest each field only after checking that the specific action releases the license, preserves data, resolves all required ownership transfers, allows recovery, won't be reversed by provisioning and affects only this application. Use `false` for unknown or unmet conditions, or omit the row. The action, owner and identity must match. Supply the configured vendor `account` in both files, or leave the assessment account blank when none is configured. Invalid dates, duplicate checks or malformed input stop the audit. Retain the assessment unchanged through review and comparison.

These are operator attestations, not certification. A separate contract setting still governs projected capacity. Access loss always needs independent human verification. Never delete an account or disable a directory identity. Figma and Copilot do not accept access-loss rules.

### Save original assignments

Before anyone changes access or replaces a source file, choose **27** or run `snapshot` from the original working directory. Use the exact mapped worklist or bundle returned by `review`. The command checks the selection against each selected profile's saved CSV or inbox from today or yesterday UTC. It rechecks the policy, linked inventories, authority evidence and commercial inputs. Each original user, including protected users, needs a dedicated stable `user_id`. A failure in any selected profile stops the entire save.

```sh
seatwise snapshot --all --worklist bundle.json --export before.assignments.json
```

Keep the printed **Snapshot SHA-256** separately in a trusted record. Keep the worklist and snapshot private and unmodified. This new JSON file (up to 64 MiB) holds the worklist digest, capture and inventory dates, review IDs, application and account scope, stable user IDs, normalized email digests, original licenses and selected movements. It includes **all users in each selected profile**, not every application in the audit. It doesn't copy raw email fields, activity, arbitrary roster columns, prices or grant exports. The digests are linkable and the IDs identify people. This is not anonymized data, a backup for restoring access or a substitute for approval and a recovery plan.

After synchronization, you can work in a new directory without profiles or source exports. Replace `PIN` with the independently saved snapshot digest, not a digest computed from a returned file. Use the same scope for capture, templates and comparison. For one subscription, replace `--all` with `--app training` throughout and use an individual CSV instead of a directory. A single-profile capture from a bundle still binds the entire original bundle.

```sh
seatwise verify --all --worklist bundle.json --snapshot before.assignments.json \
  --snapshot-sha256 PIN --as-of YYYY-MM-DD --template --export observed
# Fill the blank columns from independent application evidence, not the snapshot.
seatwise verify --all --worklist bundle.json --snapshot before.assignments.json \
  --snapshot-sha256 PIN --as-of YYYY-MM-DD --observed observed --export comparison.json
```

Use today's or yesterday's UTC observation date, no earlier than capture. Verify the order separately for same-day events. Add `--whole-inventory` to both verification commands to check all original users. The v3 manual receipt identifies the snapshot digest and `selection` or `whole_inventory` coverage. It compares against the **archived** selection, not today's policy. A digest checks bytes against the value you saved; it doesn't authenticate the source. Never substitute a snapshot for a fresh middleware dry run, Figma provider verification or permission to make changes. [Middleware snapshots](#preserve-a-middleware-review) require the original simulation at capture.

### Replay a historical receipt

When `verify --snapshot` writes a comparison, retain the printed **Receipt SHA-256** independently, even on exit 3. Keep the original worklist, snapshot, comparison JSON and observation CSVs private and unchanged. If retention rules require deleting the evidence, the receipt alone cannot reproduce it.

To revisit the earlier comparison without loading the original workspace, choose **27** then **6**, or supply both separately stored digests:

```sh
seatwise app replay --worklist bundle.json --snapshot before.assignments.json \
  --snapshot-sha256 SNAPSHOT_PIN --receipt comparison.json \
  --receipt-sha256 RECEIPT_PIN --observed observed --json
```

Use the original directory of `PROFILE.csv` files for a portfolio, even if it has just one profile. For a single-profile manual or middleware comparison, pass one CSV instead. Each input file is limited to 64 MiB unless noted otherwise. Only snapshot comparisons (v3-v8) qualify, not a simulation, provider journal or comparison against a live roster. For [directory group receipts](#verify-a-directory-group-downgrade) (v7) or [direct IdP receipts](#verify-a-direct-idp-downgrade) (v8), also supply the original `--directory-observed` JSON. The pinned files determine the date, scope and coverage. There is no override.

Seatwise repeats the comparison and checks the **entire** receipt, including the original observation digests and any decision and simulation bindings. Even changing line endings can prevent replay. Exit 1 means the evidence couldn't reproduce the receipt. Exit 0 means the receipt reproduced and all counted records matched. Exit 3 means it reproduced with unresolved outcomes: for example, a selected downgrade matched but a protected assignment disappeared.

`historical_receipt_replay` JSON v1 separates `selected` and `unselected` counts by application. `unselected` is `null` for selection-only comparisons, not zero. The summary omits local names, records and digests. It does not recheck today's access, establish who acted, or prove savings. Use `verify` with fresh observations for a new comparison. Don't retry a change based on a historical result.

### Check independent middleware grants

The app can show Basic today while a workflow still grants Pro on the next sync. To check both sides, first [verify the whole inventory](#preserve-a-middleware-review) after synchronization. Retain the v4 or decision-bound v6 receipt and its independent digest. Selection-only and manual receipts do not qualify.

Ask the workflow owner to inspect **actual assignments** on the same UTC day as the application observations. Confirm event order and provenance separately. Supply the receipt digest, not the application CSV. Do not use the proposal, dry run or a success log to fill in observations.

For the `ops` unassignment example, the owner might return this private `workflow-observed.json` (16 MiB maximum). Replace `RECEIPT_PIN` with the lowercase SHA-256 of the original `verified.json` and use the actual observation date:

```json
{
  "kind": "middleware_observations",
  "version": 1,
  "receipt_sha256": "RECEIPT_PIN",
  "application": "custom",
  "workspace": "ops",
  "account": "orgA",
  "authority_id": "workflow-A",
  "as_of": "2026-12-20",
  "complete": true,
  "observations": [
    {"user_id": "app-1", "grant_id": "rule-pro", "license": "pro",
     "source_grants": [], "target": null, "target_grants": [],
     "identity_active": true, "access_active": true, "admin": false, "dedicated": true}
  ]
}
```

- Report one row per application user ID and original license, including **all** selected pairs and any additional effects. `grant_id` identifies the original rule under investigation. Preserve case. Never include names, emails or secrets.
- `source_grants` lists every rule still granting that license, including replacement rules. `[]` means explicitly checked and absent, never unknown. For a downgrade, report the destination and all observed rules granting it, e.g. `"target": "basic", "target_grants": ["rule-basic"]`. For unassignment or add-on removal report `null` and `[]`. An exact downgrade needs one dedicated destination rule distinct from the reviewed source rules. The request does not pin a destination rule ID; check that mapping independently.
- Confirm both the upstream identity and app assignment remain active, with no administrator access. `dedicated` means the workflow rules control only their respective entitlement. If you cannot check the complete effect set, including other users, or there are effects outside this account that the format cannot describe, set `complete` to `false` and investigate.

Get the SHA-256 of the returned file separately from the owner. Choose **27** then **7**, or run:

```sh
seatwise app replay --worklist dry-run.json --snapshot ops-before.json \
  --snapshot-sha256 SNAPSHOT_PIN --receipt verified.json \
  --receipt-sha256 RECEIPT_PIN --observed effective.csv \
  --middleware-observed workflow-observed.json --middleware-sha256 WORKFLOW_PIN --json
```

JSON v2 keeps the original application results under `effective` and counts workflow outcomes under `middleware`. Do not sum the two. Look for `exact_match: true` (exit 0). A missing selection, stale rule, changed grant, lost access, extra effect or downstream discrepancy requires review (exit 3). Invalid scope, incomplete declarations, duplicate assignments, wrong digests and simulations fail without a report (exit 1). The receipt binds the original snapshot, request and simulation. No workspace or credentials are needed. This checks reported effects, not every unchanged upstream assignment, the operator's identity or any financial savings.

For a [local submission](#submit-a-request-to-local-middleware), use **27** then **8**, or add `--route seatwise-route.json --route-sha256 ROUTE_PIN` to the command above. Use the archived receiver route, the decision-bound `ops-reviewed.json` and its matching whole-inventory v6 receipt and digests. JSON v3 also requires the exact destination rule: another rule granting the same tier counts as a difference (exit 3). This checks the historical route and results, not delivery or approval.

### Replay a completed receiver journal

For a [trusted receiver](#run-a-trusted-workflow-receiver) using `LocalJournal`, choose **27** then **23**. Use the original v6 receipt, both pairs of exports, the independent workflow report, the complete two-line journal and separately recorded digests:

```sh
seatwise app replay --worklist dry-run.json --snapshot ops-reviewed.json \
  --snapshot-sha256 SNAPSHOT_PIN --receipt verified.json --receipt-sha256 RECEIPT_PIN \
  --observed effective.csv --middleware-observed workflow-observed.json \
  --middleware-sha256 WORKFLOW_PIN --route seatwise-route.json --route-sha256 ROUTE_PIN \
  --receiver-journal workflow-ID.jsonl --journal-sha256 JOURNAL_PIN \
  --before-app before.csv --before-grants original.csv --after-grants final.csv --json
```

This reconstructs the submission digest and both journal events byte for byte. It checks the original assignments, exact rule transition, unchanged dependencies and resulting access. It does not read current settings, contact the workflow, authenticate the author or prove approval. JSON v7 includes `checked_receiver_journal: true` only on an exact match. A changed export, failed or interrupted attempt, extra line or wrong digest fails without a report (exit 1). Do not treat replay as an instruction to resubmit.

### Bind a snapshot to external decisions

A valid manual worklist can still be the wrong selection. Ordinary `snapshot` checks the selected assignments, not whether a team accepted them. For a [returned decision sheet](#record-external-review-decisions), choose **27**, then **4**, or run the command below. Use the complete `review --all` bundle and the same trusted sheet digest you used at preview and export:

```sh
seatwise snapshot --all --worklist queue.json --from proposals.json \
  --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 \
  --export reviewed.assignments.json
```

Use the combined sheet if teams replied separately. Add `--hold-figma` if the original proposal audit includes Figma, and `--include-access-loss` only for separately reviewed access loss. The guided workflow asks for these confirmations when needed. Seatwise rechecks **every audited profile**, including declined, pending and held subscriptions. The whole bundle must match the accepted items. A different selection, an altered reference, stale evidence or a missing held profile stops capture. For a middleware request instead of a manual bundle, [include the pinned simulation](#check-a-simulation-against-external-decisions).

Keep the printed snapshot digest separately. The `manual_assignment_snapshot` v2 contains only the selected profiles' baselines and adds `decisions.audit_sha256` and `decisions.sheet_sha256`, not reviewer references. Use `verify --all` as above with `queue.json`, `reviewed.assignments.json` and that snapshot digest. The v5 portfolio and profile receipts carry both review digests, even without the original workspace. Check them against your trusted records. They link the comparison to a selection, not to a reviewer's identity, permission to act or proof of execution.

An [offline Rust application](../CONTRIBUTING.md#use-the-audit-library) can generate both files together with `Workspace::archive_decisions`. Use the exact returned bytes and the separately retained snapshot digest with `verify --all`. Never substitute a different export, even if the totals match.

### Verify a directory group downgrade

An application can show Basic while an upstream group still grants Pro. For **one** accepted downgrade, save both assignments before the change and compare both systems after synchronization. Seatwise does not contact the directory or change membership.

Use a mapped subscription with a verified application account, confirmed activity coverage and complete [directory exports](#nested-directory-groups). Include other applications' dependencies and all group links where nesting exists. Every person in the selected subscription, including protected people, must have one seat and one direct static group in the same directory. Each tier needs a different dedicated group with at least one existing member. No shared, indirect, competing or unverified assignments. Do not use this workflow for Figma or access loss.

Synthetic `seatwise.d/studio.toml` (use today's UTC date across the real inputs):

```toml
version = 1
application = "custom"
workspace = "studio"
account = "team42"
csv = "studio.csv"
as_of = "2026-12-20"
grants = { assignments = "studio-roles.csv", memberships = "studio-members.csv" }

[policy]
owner = "okta"
coverage_days = 180
licenses.pro = { inactive = "downgrade", target = "basic" }
licenses.basic.inactive = "keep"
```

`studio.csv` links application users to independently verified directory principals:

```csv
account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active
team42,app-1,lea@example.com,pro,2025-03-01,false,west,person-1,2025-05-01
team42,app-2,ira@example.com,basic,2025-04-01,true,west,person-2,
```

`studio-roles.csv` and `studio-members.csv`, respectively:

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,west,group-pro,okta,group,custom,studio,pro
2026-12-20,west,group-basic,okta,group,custom,studio,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,west,group-pro,person-1,lea@example.com,false
2026-12-20,west,group-basic,person-2,ira@example.com,false
```

[Review today's proposal portfolio](#record-external-review-decisions), resolve every decision, preview the accepted cost and export the accepted bundle `queue.json`. In this example only record 2 is accepted. Use the same independent decision pin and add `--hold-figma` to capture if the portfolio includes Figma. Every reviewed inventory must be from today, even if its proposals were declined. Choose **27** then **9** to capture and **10** for optional administrator routing:

```sh
seatwise snapshot --all --directory-groups --worklist queue.json --from proposals.json \
  --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 --export groups.json
seatwise app group-review --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --export routing.json
```

Keep the printed snapshot SHA-256 separately. **Do not send the snapshot to the administrator.** The private `directory_group_snapshot` v3 includes *everyone's* identifiers. The optional `directory_group_review_only` v1 file includes only the selected person's application and directory IDs, scope, source and destination tiers and group IDs, snapshot digest and checks. It is available on the capture day only. Confirm its digest separately. It describes the saved evidence, not current membership or authorization.

Obtain separate approval and recheck both identities, protected status, role precedence, group dependencies, costs and recovery. Stop if access cannot be preserved. Confirm the destination before removing any source grant. Where both groups may safely coexist, [check the intermediate state](#check-a-directory-group-overlap). Never disable a directory account or change administrator rights.

To prepare both files without the original workspace, choose **27** then **2** for the application CSV (all profiles, whole inventory) and **27** then **15** for the directory JSON. Use the actual observation date and keep the JSON outside the CSV directory:

```sh
seatwise verify --all --whole-inventory --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --template --export observed
seatwise verify --all --whole-inventory --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --directory-template --export directory.json
```

The private directory template identifies the scope, every original application user ID and every tier, **not** their expected assignments. Fill every `null` from independent directory evidence, including principal and group IDs. `null` is not an empty group list. Set `complete` to `true` only after verifying coverage. An unfinished template cannot produce checked routing or a receipt. Use separate, newly collected files for the [pre-change check](#recheck-both-systems-before-sharing-routing) and the post-sync comparison.

After synchronization, independently collect effective application evidence in `observed/studio.csv`:

```csv
application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin
custom,studio,team42,2026-12-20,app-1,lea@example.com,pro,false,true,false
custom,studio,team42,2026-12-20,app-1,lea@example.com,basic,true,true,false
custom,studio,team42,2026-12-20,app-2,ira@example.com,basic,true,true,false
```

Obtain a separate normalized `directory.json` (16 MiB maximum) on that same observation date. Do not derive observations from the snapshot, a request or the application CSV. Replace `SNAPSHOT_PIN` with the independently saved lowercase digest.

```json
{
  "kind": "directory_group_observations", "version": 1, "snapshot_sha256": "SNAPSHOT_PIN",
  "as_of": "2026-12-20", "application": "custom", "workspace": "studio", "account": "team42",
  "owner": "okta", "authority_id": "west", "complete": true,
  "bindings": [
    {"license": "pro", "group_id": "group-pro", "dedicated_static": true},
    {"license": "basic", "group_id": "group-basic", "dedicated_static": true}
  ],
  "observations": [
    {"user_id": "app-1", "directory_user_id": "person-1", "identity_active": true,
     "app_assigned": true, "group_only": true, "direct_groups": ["group-basic"], "effective_groups": ["group-basic"]},
    {"user_id": "app-2", "directory_user_id": "person-2", "identity_active": true,
     "app_assigned": true, "group_only": true, "direct_groups": ["group-basic"], "effective_groups": ["group-basic"]}
  ]
}
```

Recheck every group-to-tier binding **even if a group is now empty**. `dedicated_static` requires a static group with no other effects or nesting. For each original person verify the active directory identity, continuing app assignment and absence of non-group assignment paths (`group_only`). Include every direct membership and every effective group grant for this subscription, not just the expected destination. `[]` means explicitly checked and absent. Never mark incomplete collection as complete.

Choose **27** then **11** to compare, **12** to replay. The observation date may be today or yesterday UTC, no earlier than capture. Verify same-day event order independently.

```sh
seatwise verify --all --whole-inventory --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --observed observed \
  --directory-observed directory.json --export result.json
seatwise app replay --worklist queue.json --snapshot groups.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt result.json --receipt-sha256 RECEIPT_PIN --observed observed \
  --directory-observed directory.json --json
```

The private v7 receipt binds both original exports. Keep its SHA-256 separately. Inspect `application_records`, `directory_records` and the combined `records` under the selected profile. Missing people or bindings need review. If `person-1` still has both groups, record 2 differs even when the application shows Basic. An unexpected change for protected `person-2` also returns exit 3. Invalid scope, substituted identities or a changed file on replay stop the comparison. A match is not proof of execution or savings.

#### Recheck both systems before sharing routing

For a fresh comparison instead of snapshot-only routing, choose **27** then **13** on the capture day, **before** any change. Collect two new independent exports after taking the snapshot. Use a single CSV file here, not the observation directory used by `verify`.

```sh
seatwise app group-review --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --before-app before.csv \
  --before-directory before.json --export checked-routing.json
```

In this example, `before.csv` must explicitly show that Lea still has Pro **and does not have Basic**. Include everyone else at their original tier:

```csv
application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin
custom,studio,team42,2026-12-20,app-1,lea@example.com,pro,true,true,false
custom,studio,team42,2026-12-20,app-1,lea@example.com,basic,false,true,false
custom,studio,team42,2026-12-20,app-2,ira@example.com,basic,true,true,false
```

Use the same `directory_group_observations` v1 schema for `before.json`. Collect the actual direct and effective group lists for every person. Here both lists for `person-1` should be `["group-pro"]`, and both for `person-2` should be `["group-basic"]`. Confirm that both groups are still dedicated and static. A missing destination binding, extra grant, changed identity, lost access or an already completed move stops the export. Reconcile the discrepancy instead of falling back to snapshot-only routing.

The private v2 routing file adds `before_app_sha256` and `before_directory_sha256` to the v1 fields. Retain both original files privately and check these digests separately. Matching files do not prove collection time, current protections, activity, authorization or future synchronization. Verify those independently and collect **new** observations after any change.

#### Recheck Okta or Entra before routing

The two exports above can agree even if Okta now links a directory user to a different application account. To catch that difference, require an independent provider report as a third input. This works for one group downgrade (**27 > 21**) or one [in-place direct downgrade](#verify-a-direct-idp-downgrade) (**27 > 22**).

1. **Before the original audit**, require [group evidence](#require-entra-group-evidence-for-audits) or [direct evidence](#require-direct-idp-evidence-for-audits) with a reviewed map. Keep the original workspace, including its report, intact. The unguarded `studio` example doesn't qualify.
2. **After capture and before any change**, collect all three exports independently on the same UTC day. Save the provider report under a new path. Use the same minimized format as the saved report: [Okta groups](#compare-okta-assignment-groups), [Entra groups](#compare-entra-assignment-groups), [Okta app users](#compare-direct-okta-app-users) or [Entra app roles](#compare-direct-entra-app-roles). Retain the lowercase SHA-256 of the exact new bytes separately.
3. Run the appropriate command in the original workspace:

```sh
seatwise app group-review --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --before-app before.csv --before-directory before.json \
  --before-provider fresh.json --before-provider-sha256 PROVIDER_PIN --export checked-routing.json

seatwise app direct-review --worklist queue.json --snapshot direct.json \
  --snapshot-sha256 SNAPSHOT_PIN --before-app before.csv --before-directory before.json \
  --before-provider fresh.json --before-provider-sha256 PROVIDER_PIN --export direct-review.json
```

Seatwise checks the original profile's review ID, including the saved map, report and inventory. It compares the new report (up to 16 MiB) with the original grants and roster, including protected people. It also [compares both provider reports](#compare-independent-provider-reports). A replaced Entra group assignment, changed Okta priority or app-user status transition stops the export even if every membership still matches. JSON formatting and order can differ. Reconcile changes and audit again rather than dropping the check. Without the two provider flags, routing does not consult the workspace or check provider reports.

Keep **both** printed digests independently. The Group or Direct review SHA-256 still identifies the portable routing (group v2 or direct v1). Only a successful three-export review prints a **Provider handoff SHA-256** as well. It ties that routing to the exact reviewed map and fresh pre-change report without putting provider data in the administrator's file. Keep the original files and their individual pins for [independent replay](#replay-independent-provider-reports). Never reconstruct a missing handoff pin from the archive you are checking.

This is an offline comparison, not a signature. Verify provenance, collection order and current access yourself. Agreement is not approval or permission to change an assignment.

#### Check a directory group overlap

Use this optional check **only** if the administrator has verified that both groups can safely coexist and that the destination takes precedence in the application. Do not create an overlap just to pass the check. If priority, other effects or recovery are uncertain, stop. Seatwise does not add or remove memberships.

After a separately approved destination assignment, while the original grant remains, collect **new** observations for everyone on the UTC capture day. Use the same formats as above. In the example:

- `overlap.json`: both `direct_groups` and `effective_groups` for `person-1` contain exactly `group-pro` and `group-basic`, in either order. Protected `person-2` still has only `group-basic`. Check all dedicated static bindings again.
- `overlap.csv`: the application already shows Basic assigned and Pro explicitly unassigned for Lea, even with both directory groups. Ira still has Basic. Everyone has active, non-administrator access. A second active seat, a missing observation or a direct grant that isn't effective stops the check.

Choose **27** then **16** or run:

```sh
seatwise app check-group-overlap --worklist queue.json --snapshot groups.json \
  --snapshot-sha256 SNAPSHOT_PIN --group-review-sha256 GROUP_REVIEW_PIN \
  --before-app before.csv --before-directory before.json \
  --overlap-app overlap.csv --overlap-directory overlap.json --export checkpoint.json
```

Use the original pre-change exports and the independent **Group review SHA-256** from checked v2 routing. Each application CSV is limited to 64 MiB and each directory JSON to 16 MiB. A failed check writes no checkpoint. Investigate rather than removing the original grant.

Keep the **Group overlap SHA-256** separately. The private `directory_group_overlap_check` v1 contains the date, assignment count and digests of the checked routing and both intermediate exports. It does not prove event order or authorize removal. Verify timing, live access and approval independently. After synchronization, collect **fresh** final evidence for `verify`: the selected person must now have only the destination group. An overlap still fails final verification.

#### Replay checked routing and outcomes

Keep the **Group review SHA-256** printed for `checked-routing.json` separately at handoff. To reproduce that exact routing and the subsequent v7 comparison without loading today's profiles, choose **27** then **14**, or run:

```sh
seatwise app replay --worklist queue.json --snapshot groups.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt result.json --receipt-sha256 RECEIPT_PIN --observed observed \
  --directory-observed directory.json --group-review-sha256 GROUP_REVIEW_PIN \
  --before-app before.csv --before-directory before.json --json
```

Use the single original CSV and directory JSON from **capture day** for `--before-*`. Use the original observation folder and directory JSON from **after sync** for the outcome, even if sync completed later. Seatwise checks everyone in both systems and reconstructs the routing privately. It doesn't need the routing file itself or expose it again. A snapshot-only routing digest, a changed export (even just new line endings) or missing evidence stops replay without a summary.

The opt-in `historical_receipt_replay` v4 summary adds `checked_group_review: true` to the v1 counts. It means the checked routing was reproduced, not that someone received or approved it. Inspect `needs_review`: a stale effective group still returns exit 3. Without the three additional options, v1 replay checks the outcome only.

If you also recorded an intermediate checkpoint, choose **27** then **17** or add `--overlap-app overlap.csv --overlap-directory overlap.json --overlap-sha256 CHECKPOINT_PIN` to the checked replay above. This reproduces the exact checkpoint on capture day before checking the v7 receipt on its own observation date. The v5 summary adds `checked_group_overlap: true` to the checked-routing result. This flag never overrides discrepancies in the final observations. Keep distinct files for all three stages and verify collection order independently.

#### Replay independent provider reports

The application and normalized directory exports can agree while the provider still grants the old tier. Choose **27 > 24** for groups or **27 > 25** for personal grants to check all three sources offline. Start with the [checked routing and receipt](#replay-checked-routing-and-outcomes), not snapshot-only routing. Use the same minimized [Okta or Entra format](#recheck-okta-or-entra-before-routing) for both independent provider exports.

```sh
seatwise app replay --worklist queue.json --snapshot groups.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt result.json --receipt-sha256 RECEIPT_PIN --observed observed \
  --directory-observed directory.json --group-review-sha256 GROUP_REVIEW_PIN \
  --before-app before.csv --before-directory before.json \
  --provider-map original-map.toml --provider-map-sha256 MAP_PIN \
  --before-provider fresh.json --before-provider-sha256 BEFORE_PIN \
  --after-provider final.json --after-provider-sha256 AFTER_PIN --json
```

For [direct assignments](#verify-a-direct-idp-downgrade), add the same six provider options to the direct replay command below, using `--direct-review-sha256` instead of `--group-review-sha256`. For groups you can also supply the three overlap options above. Provider reports cover the endpoints, not the intermediate overlap.

Use the independently reviewed map (up to 1 MiB) and separately retained lowercase SHA-256 values of all three files. Collect the first report on the snapshot day before the change, and the second after synchronization on the receipt's observation day, which may be later. Each report is limited to 16 MiB. Include the full population, even protected people, and every original group, even if now empty. Seatwise checks Okta account links, Entra personal assignment IDs, and continued group bindings including Okta priorities or Entra role assignment IDs. Okta app user IDs are not personal grant IDs. The normalized directory export must still establish personal grant continuity.

**If you retained the provider handoff pin**, add `--provider-handoff-sha256 HANDOFF_PIN` to the command above. In **27 > 24/25**, type `:handoff` at the map prompt. Keep supplying the review digest and all six provider options. Even reformatting the map or pre-change report and updating its individual digest breaks the binding. Stop and investigate a mismatch rather than omitting the option. The final report is collected later and retains its own independent digest.

The `historical_receipt_replay` v8 result keeps the joint receipt counts in `effective` and reports `before_provider` and `after_provider` separately. Requiring the handoff produces v9 with `checked_provider_handoff: true`. Check **`exact_match`**, not just the handoff or `effective.needs_review`. Exit 0 requires agreement throughout. Exit 3 indicates unresolved evidence, including a missing empty group or a changed protected assignment. An invalid pin, wrong scope or day, incomplete pagination or ambiguous membership stops replay without a summary. Without provider options the original replay formats are unchanged.

This compares archived evidence, not today's workspace. The portable snapshot does not identify the provider map independently. Confirm that the supplied map was the one reviewed, that all reports came from the intended sources and that collection order and coverage are trustworthy. A match cannot detect common omissions, prove a check ran at handoff, certify in-place changes, or establish execution or savings.

### Verify a direct IdP downgrade

Use this offline check when the identity provider assigns the application **directly to a person** and can change the tier **in place** on that same grant. The application user ID, directory principal ID and personal grant ID must each remain stable. If the change requires removing or recreating an assignment, even briefly, **stop**. Do not substitute a role ID, user ID or group for the assignment ID. Seatwise does not discover these capabilities, contact a provider or authorize a change.

For a synthetic example, start with the [studio profile and roster](#verify-a-directory-group-downgrade) but replace `studio-roles.csv` and `studio-members.csv` with these two files **before auditing**. The owner is illustrative, not a claim about a particular vendor's role APIs.

```csv
as_of,authority_id,grant_id,owner,kind,application,workspace,license
2026-12-20,west,grant-a,okta,direct,custom,studio,pro
2026-12-20,west,grant-b,okta,direct,custom,studio,basic
```

```csv
as_of,authority_id,grant_id,user_id,email,inherited
2026-12-20,west,grant-a,person-1,lea@example.com,false
2026-12-20,west,grant-b,person-2,ira@example.com,false
```

Reconcile complete directory dependencies, including other applications. Every original person in this subscription must have one seat and one isolated direct assignment under one authority. The destination tier must already have another holder. Shared, mixed, inherited, dynamic and competing grants cannot qualify. Use a verified application account and confirmed activity coverage. Do not use this flow for Figma, access loss or ordinary in-app administration.

[Resolve the full decision sheet](#record-external-review-decisions) against today's audit and inventories, accept only record 2, preview the cost and export the accepted bundle. Choose **27** then **18** to save the private `directory_direct_snapshot` v4. Keep its SHA-256 separately. Add `--hold-figma` exactly when the audit includes Figma.

```sh
seatwise snapshot --all --directory-direct --worklist queue.json --from proposals.json \
  --decisions reviewed.decisions.json --sheet-sha256 RESPONSE_SHA256 --export direct.json
seatwise verify --all --whole-inventory --worklist queue.json --snapshot direct.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --directory-template --export blank.json
```

Choose **27** then **15** for this blank directory template. It supplies scope and application lookup IDs only. Fill the nulls from independent evidence. Use a new file at each stage. This `before.json` example shows the original grants; use today's UTC date and the separately saved lowercase digest:

```json
{
  "kind": "directory_direct_observations", "version": 1, "snapshot_sha256": "SNAPSHOT_PIN",
  "as_of": "2026-12-20", "application": "custom", "workspace": "studio", "account": "team42",
  "owner": "okta", "authority_id": "west", "complete": true, "supports_in_place": true,
  "observations": [
    {"user_id": "app-1", "directory_user_id": "person-1", "identity_active": true,
     "app_assigned": true, "admin": false, "direct_only": true, "isolated": true,
     "grant_ids": ["grant-a"], "direct_licenses": ["pro"], "effective_licenses": ["pro"]},
    {"user_id": "app-2", "directory_user_id": "person-2", "identity_active": true,
     "app_assigned": true, "admin": false, "direct_only": true, "isolated": true,
     "grant_ids": ["grant-b"], "direct_licenses": ["basic"], "effective_licenses": ["basic"]}
  ]
}
```

Set `supports_in_place` only after confirming the specific transition preserves access and the personal grant. `direct_only` excludes other assignment paths, including group or attribute rules. `isolated` excludes effects on other products, roles or resources. Check directory administrator status independently of the application's `admin` flag. List **all** personal grant IDs, directly assigned tiers and effective tiers for this subscription, including unexpected ones. `[]` means checked and absent, never unknown. Confirm completeness, provenance and collection order separately. Each directory JSON is limited to 16 MiB.

On capture day collect [before.csv](#recheck-both-systems-before-sharing-routing) independently from the app. Choose **27** then **19**. Both sources must match for everyone, including protected people. There is no snapshot-only direct routing.

```sh
seatwise app direct-review --worklist queue.json --snapshot direct.json \
  --snapshot-sha256 SNAPSHOT_PIN --before-app before.csv --before-directory before.json \
  --export direct-review.json
```

Keep the **Direct review SHA-256** separately. Share only `directory_direct_review_only` v1 with the administrator, not the snapshot. It identifies one person and grant and binds both pre-change files. Obtain separate approval and recheck live assignment, protections, dependencies, tier mapping, cost and recovery. Never disable the identity, remove access or change admin rights.

After synchronization, collect a fresh [observed/studio.csv](#verify-a-directory-group-downgrade) and independent `after.json` on the same observation day. In this example the two tier lists for `app-1` should now each show only `["basic"]` on `grant-a`. Nothing should change for `app-2`. Do not copy the expected results into either export.

```sh
seatwise verify --all --whole-inventory --worklist queue.json --snapshot direct.json \
  --snapshot-sha256 SNAPSHOT_PIN --as-of YYYY-MM-DD --observed observed \
  --directory-observed after.json --export result.json
seatwise app replay --worklist queue.json --snapshot direct.json --snapshot-sha256 SNAPSHOT_PIN \
  --receipt result.json --receipt-sha256 RECEIPT_PIN --observed observed \
  --directory-observed after.json --direct-review-sha256 DIRECT_REVIEW_PIN \
  --before-app before.csv --before-directory before.json --json
```

Choose **27** then **11** to compare, **12** to replay just the v8 receipt or **20** to reproduce checked routing as well. The latter adds `checked_direct_review: true` in historical replay v6. Keep all raw files and independent pins. Changed bytes stop replay. A stale Pro grant, replacement ID, access loss or missing protected person still returns exit 3 even if checked routing matches. A match proves neither uninterrupted access between exports nor execution or savings.

### Compare the outcome of manual work

If you didn't [save original assignments](#save-original-assignments), use `--before` with a private, immutable copy of the original roster with a dedicated **`user_id`** column of stable application IDs. Keep the original profile, commercial terms and all grant, linked roster and usage evidence unchanged. With either method, after separate approval, manual work and synchronization, obtain **independent, effective** assignment evidence from the application, not an IdP request log.

To see which entitlements to check, choose **15** in the terminal or run one of these commands:

```sh
seatwise verify --app training --worklist queue.json --before original.csv \
  --as-of YYYY-MM-DD --template --export effective.csv
seatwise verify --all --worklist bundle.json --before before \
  --as-of YYYY-MM-DD --template --export observed
```

`--template` rebuilds the original selection and writes a new private CSV or, with `--all`, a new directory of `PROFILE.csv` files. It lists each selected user's stable ID, all their original entitlements and any destination. It **does not verify a change**. Fill `email`, `assigned`, `access_active` and `admin` from the independent export. Never copy the proposed states. If evidence is missing, omit that observation rather than guessing. Check for unexpected additional licenses and include those observations too. Keep the files private and use a CSV parser, not a spreadsheet.

If an account or selected user ID begins like a spreadsheet formula, Seatwise refuses the entire template export. Build the observations directly from the independent source with a CSV parser and use `--observed` instead. Do not prefix, strip or otherwise change IDs.

Choose **11** or use `--observed` to compare the completed files. Example for a `pro` to `basic` move:

```csv
application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin
custom,sample,,2026-12-20,u1,lee@example.com,pro,false,true,false
custom,sample,,2026-12-20,u1,lee@example.com,basic,true,true,false
```

```sh
seatwise verify --app training --worklist queue.json --before original.csv --observed effective.csv --as-of YYYY-MM-DD --export comparison.json
```

Use today's or yesterday's UTC observation date, not earlier than the original inventory. Confirm ordering independently for same-day changes. Supply `account` exactly as configured, otherwise leave it blank. Seatwise rebuilds the selection from the original inputs and requires matching IDs and emails. Include only original principals. Do not infer `assigned=false` from a missing row.

For a portfolio worklist, use `--app` to check one profile or `--all` to compare **every selected profile**. In the terminal choose **11** and enter `*` for the entire bundle. Prepare two private directories, each with exactly one `PROFILE.csv` per selected profile. For the example above, place the unmodified original `sales.csv` and `training.csv` in `before/` and the matching independent exports in `observed/`. Use the same observation day for all profiles. Don't use symlinks.

```sh
seatwise verify --all --worklist bundle.json --before before --observed observed \
  --as-of YYYY-MM-DD --export comparisons.json
```

Missing or extra CSVs, overlapping subscriptions, changed original evidence or invalid observations stop the whole comparison without a partial receipt. A valid comparison writes one private `manual_portfolio_comparison` v1 receipt with aggregate counts and a `profiles` map of individual comparison receipts. Each binds the entire bundle and its own observation file. Exit 3 if any selected record still needs review.

`matches` requires explicit release of the old entitlement, any destination present, other known licenses intact, and active non-admin access. `incomplete` means a state is missing; `differs` means conflicting evidence. Access loss always requires human review (`access_review`). Exit 3 means unresolved records, 1 means invalid inputs or another failure. The private receipt identifies records by original row number and binds the compared files by digest. It is not proof of approval, operator identity, causation, complete data, recovery or invoice reductions. A mismatch is a reason to investigate, never to retry a change automatically.

### Check users outside the selection

By default, only selected users need observations. If your export also shows another original user losing a license, holding an unexpected license, lacking access or having admin privileges, Seatwise stops without a selection-only receipt. It cannot tell whether the access state was intentional or pre-existing. Investigate with `--whole-inventory`:

```sh
seatwise verify --app training --worklist queue.json --before original.csv \
  --whole-inventory --template --as-of YYYY-MM-DD --export all-users.csv
# Fill from the application's independent export, including any unexpected licenses.
seatwise verify --app training --worklist queue.json --before original.csv \
  --whole-inventory --observed all-users.csv --as-of YYYY-MM-DD --export full-check.json
```

In options **15** and **11**, opt in to including all original users. The larger template contains private IDs for everyone, including protected users. It does not add anyone to the worklist. `--all` chooses all profiles in a bundle; `--whole-inventory` chooses all original assignments **within** each profile. Combine them to check both. Neither extends a middleware dry run.

The v2 comparison receipt has `coverage: "whole_inventory"` and lists the original `selected_records` separately for each profile. Totals count original assignment records, not people, destination rows or changes. All records for one person share their outcome. For example, if one selected downgrade matches but evidence for a protected person's two licenses is absent, the receipt has one match and two `incomplete` records (exit 3). An entirely empty export, an unknown user or contradictory identity is invalid (exit 1). Complete coverage still depends on a complete original inventory and independent observations.

## Where to get evidence

Search by product, key or category, e.g. `seatwise app catalog "Security and IT"`. Catalog v79 contains 60 named products and `custom`. A listing is not a certified integration. CrowdStrike, Jamf and Workday use [aggregate quantities](#compare-contract-quantities), not named seats. JetBrains also offers a separate [pool usage report](#jetbrains-license-vault-cloud).

In JSON, `capabilities` describes this build for the requested plan. `supported` means implemented locally, `conditional` requires additional checks, `manual` requires an operator, `unsupported` means not offered here and `unknown` means eligibility is unclear. `plan_keys` are known examples, not exhaustive. `native_format` names a vendor report parser; `native_sku`, when present, identifies the license it checks. `inventory_alternative`, when present, names a second format that checks assignments without supplying any dates. `collector_format` is for normalized external evidence. `pool_report`, when present, names a standalone `app` subcommand, not an assignment import. These are separate from vendor `provisioning`. Regenerate detailed audits before review when the catalog changes.

### Find plans by capability

Choose **0** or **1** and enter `:filters` at the application search prompt. Try `:reader,downgrade zoom` or `:activity-report communication`. Select a product to see all its plans. Search never selects a subscription for you.

```sh
seatwise app catalog --with reader,downgrade
seatwise app catalog communication --with activity-report --with reader --json
seatwise app catalog microsoft-365 --plan spe-e3 --with inventory-reader
```

Each result must meet **all** filters on **one** plan. For example, Claude Team offers Premium to Standard review but only `enterprise-usage` has the activity reader. Neither matches `reader,downgrade`.

| Filter | What this build offers |
|---|---|
| `reader` | Optional `app fetch` activity date or period. Not Figma's supplemental logs. |
| `inventory-reader` | A separate assignment reader, such as `app microsoft-licenses`. Not evidence of use. |
| `report` | A native report parser or Figma People CSV, even if the report only checks assignments. |
| `activity-report` | A base report that supplies activity dates, including People CSV. Excludes inventory checks that need a supplement for dates. |
| `downgrade` | Figma seat review or a named destination, such as Zoom Workplace `licensed` to `basic`. Excludes generic rules. A destination is not necessarily free. |
| `capacity` | A device, employee or credit contract, not individual seats. |

With `--with`, `--plan` restricts results to an exact key. The `unknown` fallback appears only when a product has no listed editions, as with Outreach. No match returns an error without a report. `--json` returns `catalog_matches` v1 with `catalog_version`, the requested `with` filters and one entry per plan in `matches`. Each entry includes plan-specific `application` metadata, `plan`, `capabilities` and `provisioning`. Without `--with`, catalog output is unchanged.

Search runs offline. Use `seatwise app plans APPLICATION --plan PLAN` to check prerequisites. Report and reader availability does not mean the two sources can be compared, that they cover every activity, or that the account allows collection or changes. Check the configured profile with `seatwise app check PROFILE`.

### Compare plans before setup

Choose **0** at home, select an application and enter a plan key to inspect it. Press Enter to return. Alternatively, run `seatwise app plans slack` with an exact catalog key. Unlike `app catalog` search, `app plans zoom` never includes ZoomInfo. Comparing plans does not select an edition, read accounts or create a profile.

```sh
seatwise app plans zoom --plan pro-workplace
seatwise app plans slack --plan enterprise-plus --json
seatwise app plans workday --plan flex-credits
```

`--plan` accepts only an exact listed edition or meter key, or `unknown` to inspect the fallback. Unlisted keys fail rather than returning fallback results. `unknown` is the only row if no editions are listed. Selected `application_plans` v1 JSON contains exactly one row in `plans`, with the edition's evidence link in `application.source` and date columns in `application.signals`. Product notes can cover other editions; use the selected row for eligibility.

Read the **Vendor** column with its provisioning note. For example, Slack Pro can use the optional workspace access-log reader without SCIM, while Enterprise has documented SCIM but cannot use this reader. **Report** names a local report and **Live API** describes optional activity collection. Figma uses the People CSV directly, not `app import`. **Rules** distinguishes operator-defined choices, retention, review and manual proposals. A Miro Enterprise reader does not unlock Free Restricted proposals without confirmed `enterprise-flp`. **Pricing** describes local calculations, not vendor rates or whether a particular agreement is eligible.

`capabilities.inventory_reader`, when present, names a separate `app` subcommand for optional assignment collection. For example, Microsoft 365 `spe-e3` offers `microsoft-licenses` but no live activity reader. A profile must still be eligible for the corresponding native import in `app check PROFILE`.

Read **Dates** before preparing a roster. For example, `seatwise app plans apollo` shows that `apollo-users` supplies no activity dates. Bring both `last_access` and `last_apollo_work` independently. On Slack Enterprise+, either `slack-activity` or the API supplies `last_read_or_post`; bring `last_other_use` separately. A blank date means unknown, not that the user was inactive.

In catalog and plan JSON, `capabilities.native_activity` accompanies `native_format`. `supplied` lists the dates that the base report fills; an empty list means it supplies none. `roster_activity` lists the other base date columns. Optional `supplemental` dates need separate evidence: Microsoft `--graph-usage` can populate four existing roster columns, while Google `service_events` adds positive evidence only. `api_signal` names the single date a conditional `app fetch` reader supplies. It excludes Figma's separate supplemental logs. These are plan capabilities, not permission to collect or a complete profile schema. Check `app check PROFILE --json` under `sources` for eligible paths, tier-specific dates, coverage limits and collector restrictions.

`seatwise app plans freshdesk --json` returns `application_plans` v1 with the catalog revision, application metadata and one `capabilities` and `provisioning` assessment per plan. `pricing_models` lists allowed billing bases (empty when disabled). A non-null `fixed_signals` lists mandatory date columns in order; other plans can still have source- or rule-specific restrictions. Use `app check PROFILE` for the eligible sources after setup.

Run `seatwise app plans claude --plan team --json` to inspect `plans[0].capabilities.manual_policy.options`. These are local rule choices, not executable actions. A non-null `license` or `target` fixes that exact normalized key. For example, Team permits `downgrade` only from `premium` to `standard`. Even an unrestricted downgrade needs a separate destination with a `keep` rule. `access_loss` marks options requiring additional evidence and acknowledgement. `operator_defined: true` means the generic vocabulary applies, not that the vendor offers those operations. Figma returns `manual_policy: null` and uses its own seat-only policy.

For explicit, suggested Seatwise policies use `seatwise app add zoom --recommended --coverage-days 120` or the guided menu. These are not vendor inactivity definitions. Enter the actual continuous coverage of **all** signals. Short coverage blocks proposals. The Zoom policy expects `licensed` and `basic`, with `last_active`, `last_hosted` and a separately validated `last_paid_feature` date. Recent hosting alone does not establish paid feature use. Check recordings, scheduled meetings and the destination's limits before any downgrade. `github-copilot` and `microsoft-365-copilot` offer `copilot` add-on removal only, with the catalog signals; never remove membership or the base suite. Without opt-in, no license rules are inferred. Unknown tiers need review.

`app catalog` lists sources and suggested **normalized** columns. These are not raw-file parsers or vendor inactivity definitions. Choose a threshold and signals that your subscription actually covers. The plan is operator-declared; confirm APIs, role permissions and availability in your tenant. `seatwise app catalog slack --plan pro --json` returns versioned metadata. The provisioning status (`documented`, `conditional`, `unsupported` or `unknown`) applies only to the operation in the accompanying note. For example, a Pro workspace can have access logs without [Slack SCIM](https://docs.slack.dev/admins/scim-api/). [Atlassian Guard](https://support.atlassian.com/security-and-access-policies/docs/atlassian-guard-product-and-plan-availability/) is separate from the product edition. Unknown does not mean unsupported.

`seatwise app check sales` validates the profile and, when an account is configured, checks reader and plan compatibility locally. It does not read credentials, verify upstream permissions or prove a subscription is safe to change. Use `audit` to validate the actual data.

### Compare contract quantities

An administrator who stops signing in does not free a device license or change employee headcount. Run `seatwise app plans KEY` to select the **contract unit** first. Check your actual order against the supported scopes below. These are Seatwise keys, not universal SKU names.

| Application and plan | `unit` | What to report |
|---|---|---|
| [CrowdStrike](https://www.crowdstrike.com/en-us/pricing/falcon-go/) `falcon-go`, `falcon-pro`, `falcon-enterprise` | `device` | Complete device snapshot for one per-device bundle. Go purchases stop at 100; a higher observation still needs review. |
| [Jamf](https://www.jamf.com/pricing/) `jamf-for-mac`, `jamf-for-mobile` | `macos_device`, `mobile_device` respectively | Separate snapshots for each annual business bundle, at least 25 purchased per bundle. Don't count the component products again. |
| [Workday](https://blog.workday.com/en-us/usage-based-ai-pricing.html) `employee-count` | `employee` | Only a simple unweighted employee snapshot explicitly covered by the order. Not logins, self-service users or weighted equivalents. |
| Workday `flex-credits` | `flex_credit` | Whole credits consumed across the complete annual pool from term start through the statement day (`cumulative: true`). Use the Platform Consumption Console, not requests or remaining balance. |

Choose **1** and select the product. Type `:new` to choose a listed meter and save a private contract. On subsequent runs, enter its path instead. Type `:template` at the statement prompt to create a blank statement for a specific date. Each save needs confirmation and a new filename. Neither file is a named profile.

For example, save the following synthetic `capacity.toml` outside `seatwise.d/`. Reuse it for one subscription term. Use a unique non-secret `account` label (1-100 ASCII letters, digits or hyphens) tied to that particular subscription. Dates are UTC and `ends_before` is exclusive. For an annual term, use the same date next year (February 28 after a February 29 start). Use positive whole purchases. Both counts must fit in 32 unsigned bits (at most 4,294,967,295).

```toml
version = 1
application = "jamf"
account = "fleet42"
plan = "jamf-for-mac"
unit = "macos_device"
starts_on = "2026-01-01"
ends_before = "2027-01-01"
purchased = 40
```

Prepare a private `statement.json` from the contract:

```sh
seatwise app capacity jamf --contract capacity.toml --template statement.json --as-of 2026-12-20
```

The template includes the account label but not the purchase count. Check every prefilled field against the actual subscription report, including the scope, counting method and dates. Resolve shared devices or overlapping allocations. Replace `observed: null` with the measured quantity and set `complete: true` only after checking the full population or period. Zero is a measured count, not a substitute for missing data. Do not include device details, employee records or credentials. Both inputs are local Seatwise formats, not vendor exports, limited to 1 MiB each. A completed synthetic statement looks like this:

```json
{
  "kind": "capacity_statement",
  "version": 1,
  "application": "jamf",
  "account": "fleet42",
  "plan": "jamf-for-mac",
  "unit": "macos_device",
  "starts_on": "2026-01-01",
  "ends_before": "2027-01-01",
  "as_of": "2026-12-20",
  "cumulative": false,
  "complete": true,
  "observed": 43
}
```

```sh
seatwise app capacity jamf --contract capacity.toml --statement statement.json --as-of 2026-12-20 --json
```

The `capacity_comparison` v1 reports 43 observed against 40 purchased, three above purchase and zero below. Check the difference with the subscription owner. Neither difference proves an amount owed, spare licenses, savings or compliance. Never remove protection or device management based on these counts. The result contains no account label and is separate from portfolio totals, schedules, proposals and approvals.

`app plans KEY --json` exposes `capabilities.capacity` only for covered plans. `collection: "capacity"` has no named inventory, activity collector or manual policy, even on an unknown plan. **Migrating from a template:** privately archive earlier CrowdStrike, Jamf and Workday profiles outside `seatwise.d/` before loading the workspace. Don't reuse their login-based proposals or prices. Review the changed portfolio scope before replacing trusted summaries or pins.

### Compare several contracts together

Choose **36** to compare complete statements for the same UTC day. Enter each application key, contract path and statement path in order. Choose **yes** to add another subscription or **no** to see the results. Cancelling partway through discards the entire selection.

To try it with the Jamf files above, save this second synthetic purchase as `credits.capacity.toml`:

```toml
version = 1
application = "workday"
account = "pool42"
plan = "flex-credits"
unit = "flex_credit"
starts_on = "2026-04-01"
ends_before = "2027-04-01"
purchased = 1000
```

Generate `credits.capacity.json` and, for this example only, enter 810 whole credits consumed since April 1. Leave `cumulative` true and set `complete` to true. Then compare both orders:

```sh
seatwise app capacity workday --contract credits.capacity.toml --template credits.capacity.json --as-of 2026-12-20
# Complete the statement before continuing.
seatwise contracts capacity --as-of 2026-12-20 \
  --pair jamf capacity.toml statement.json \
  --pair workday credits.capacity.toml credits.capacity.json \
  --export selected.capacity.json
```

Expect **one contract above purchase and one below**. The fleet is three devices over with 12 covered days left. The pool is 190 credits below purchase with 102 covered days left. Days include the statement day. A term end is not a notice deadline. Seatwise never nets the two differences, even for separate purchases of the same product.

Use `--json` for `capacity_overview` v1 on stdout. The private export has the same fields. The `contracts` array follows `--pair` order and omits filenames and subscription labels. Keep the input order privately to identify the rows. Only the supplied pairs are checked; there is no automatic discovery of missing contracts or differently labeled copies. Verify the selection independently. Each label must be unique within its application, ignoring case. A repeated subscription, missing file, incomplete statement or day mismatch stops the whole report before display or export.

### Compare two statement dates

In **36**, enter `:history` at the day prompt. Choose the earlier and later UTC dates, then supply one contract and two complete statements per subscription, earlier file first. Both dates must be in the same term. Use the original statements, not a saved overview: the overview omits the subscription labels needed to match each purchase.

For the synthetic example above, prepare two more statements for November 30. Enter **46** devices and **700** credits consumed since April 1, and mark each complete. In a real comparison collect both readings independently.

```sh
seatwise app capacity jamf --contract capacity.toml --template earlier-fleet.capacity.json --as-of 2026-11-30
seatwise app capacity workday --contract credits.capacity.toml --template earlier-credits.capacity.json --as-of 2026-11-30
# Complete both earlier statements before continuing.
seatwise contracts capacity --since 2026-11-30 --as-of 2026-12-20 \
  --history jamf capacity.toml earlier-fleet.capacity.json statement.json \
  --history workday credits.capacity.toml earlier-credits.capacity.json credits.capacity.json \
  --json
```

The fleet fell from 46 to 43 devices, a **net change of -3**. That doesn't tell you which devices changed or whether any licenses can be removed. The credit meter rose from 700 to 810, so **110 credits** were consumed after November 30 through December 20. If a cumulative meter goes backwards, reconcile the source reports first. Seatwise won't assume a reset, refund or zero usage.

`capacity_overview` v2 adds `since` and one `movement` per contract. Each includes `previous_observed` and either `net_change` for a `snapshot` or `additional_consumed` for a `cumulative` meter. The purchase comparison, contract counts and remaining days still refer to `--as-of`. Use `--history` instead of `--pair` for **every** subscription. One invalid reading blocks the entire output, including `--export`.

### Choose a source for a saved profile

Run `seatwise app check PROFILE --json` before preparing an export. In `application_check` version 1, `capabilities` describes the declared plan. **Use `sources` for the saved mapping**: each path lists the base `roster` fields, `roster_activity` to collect independently, `supplied` columns to omit from the input roster, and the UTC date to use. Keep ownership, grants and impact evidence separately as required. The command shows configured column names but not the vendor account value, file paths or roster contents. Figma uses its own People workflow (`sources: null`).

To start with just the required headers, choose **Prepare, import or fetch activity evidence** then **Create a blank assignment roster**, or copy the command from `seatwise app check PROFILE`. For example, with the `training` profile:

```sh
seatwise app roster training --out inventory.csv
seatwise app roster training --source signals-v1 --out assignments.csv
```

Choose one path. The default `mapped` file includes the activity columns for a direct audit. For `signals-v1` or [`signals-v2`](#bind-activity-to-the-tier-mapping), fill the trusted assignments first, then use `app template` to prepare the separate collector file. For a native report use its format key (for example `--source outreach`); for an eligible reader use `--source api`. These rosters omit dates supplied by that source but include any independent activity columns. No roster data, dates, protection flags or credentials are filled in. Use a new private `.csv` path, populate every assignment from trusted records and include stable `user_id` values for later verification. Rename formula-like headers before export.

For imports, `periods.one_of` lists accepted `--period` values; `periods.range` gives inclusive limits. **An accepted report may still be too short to show inactivity.** Check each source's `history.kind`:

- `bounded_events`: Only dates inside the report count. `window_days` applies to the supplied signal. `first_stale_period` is the shortest accepted period that can contain an event at least that old. A null value means no supported period can do so. `maximum_days` is the import limit or fixed reader period, not a guarantee of complete data.
- `positive_intervals`: The named `signal` marks the end of an `interval_days` range containing activity, not the event date. Count intervals back from the inventory day over `period_days`. If the range crosses the cutoff, recency is unknown.
- `last_seen`: A snapshot can contain an older date than the requested interval. Check actual coverage independently.
- `operator_defined`: For mapped CSVs and external collectors, confirm how the dates were derived.

With a 60-day Notion page window and a 400-day independent `last_active` window, the native report accepts 60-365 completed days. It takes **61** days to include an event 60 days old. The `signals-v1` collector supplies both dates, so it needs at least 400 days. At a 90-day GitHub Copilot cutoff, neither the organization report nor the seats API can show a stale interaction: the oldest retained date is 89 days old. Seatwise warns without changing the policy. Missing dates remain unknown.

### Product signals

| Key | Source or limitation |
|---|---|
| `adobe-creative-cloud` | [Named users](#adobe-creative-cloud) and separate license consumption. Check offline desktop work as well as cloud activity. |
| `airtable` | [Paid collaborators](#airtable-paid-collaborators) across every permission surface or organization-wide Editor seats. Opening a base does not establish paid work. |
| `cursor` | [Paid team seats](#cursor-team-seats), daily activity and independent paid work. Neither request counts nor an active day establish the need for a paid tier. |
| `datadog` | [Incident Response bundle](#datadog-incident-response) assignments, not organization logins. Verify on-call duties and qualifying incident actions separately. |
| `greenhouse`, `lever` | [Greenhouse Recruiting](#greenhouse-recruiting-users) and [Lever](#lever-users-and-sign-ins) access reviews. Verify recruiting work independently of sign-ins. |
| `linkedin-recruiter` | [Activated Recruiter Searchers](#linkedin-recruiter-searchers). A visit alone does not establish paid search use. |
| `servicenow` | [ITSM Fulfiller Users](#servicenow-itsm-fulfiller-users). Reconcile group allocations and measured roles separately from instance logins and fulfillment work. |
| `marketo` | [Marketing Users](#marketo-engage-users) include API-only identities, not contacts. Verify human activity independently of automation. |
| `miro` | [Enterprise organization activity](#miro-enterprise) with independent `last_active`. A last login is not a board edit. |
| `monday` | [Work Management](#monday-work-management) account day and independent board work. Confirm the single-product scope and reconcile guest groups separately. |
| `gong` | [Foundation seat review](#gong-foundation-seats), [daily call activity](#gong-daily-call-activity) or mapped [Stats export](https://help.gong.io/apidocs/stats). Don't substitute a monthly total for a call date. |
| `outreach` | [Unlocked users JSON or REST v2](#outreach-unlocked-seats) plus dated product use. The [admin summary](https://support.outreach.io/support/solutions/articles/159000425762-user-details-activities) covers only 30 days and doesn't supply a last-use date. |
| `salesloft` | [Assigned package seats](#salesloft-package-seats), not available invitations. Separate human work from logins and automated sends. |
| `apollo` | [Organization paid users](#apollo-organization), optional offline user pages and separate work dates. Free managers have administrative access. |
| `linkedin-sales-navigator` | [Activated sales licenses](#linkedin-sales-navigator) on one contract. Admin Center checks assignments; Days Active can include LinkedIn.com. |
| `zoominfo` | Map [Usage Insights](#zoominfo-usage-insights) last login and last activity. Credit consumption is separate from seat use. |
| `zendesk` | [Paid agent seats](#zendesk-agent-seats) from Admin Center with saved Users API responses or [optional reads by ID](#read-zendesk-agent-access). A recent login can be token traffic. |
| `freshdesk` | [Full-time support agents](#freshdesk-full-time-agents) with dated replies or notes and other verified work. Excludes occasional day passes. |
| `linear` | [Workspace members](#linear-workspace-members), including billed guests. Map contributions and other workspace use. |
| `asana` | [Organization seats](#asana-organization-seats). Distinguish accepted paid members from guests, paused users, View only licenses and invitations. Login is not proof of work. |
| `calendly` | [Organization seats](#calendly-organization-seats). Check host work separately from invitee bookings and pending invitations. |
| `docker` | [Team or Business product licenses](#docker-product-licenses), not organization seats. Optional Desktop Insights CSV on Business only. |
| `postman` | [Paid team roles](#postman-team-seats), not the sum of role counts. The Team members sign-in date is not workspace activity. |
| `zoom` | Reconcile [Workplace licenses](#zoom-workplace-licenses). Use [host report intervals](#zoom-host-reports) or supply `last_hosted` from actual dated events. [Active Host totals](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0059073) are not meeting dates or paid-feature evidence. |
| `slack` | [Enterprise+](#slack-enterprise-member-activity) checks organization-wide reads or posts and independent other use. Workspace [access logs](https://docs.slack.dev/reference/methods/team.accessLogs/) include API traffic; combine `last_access` with human `last_active`. [Fair Billing](#slack-fair-billing) checks eligibility separately. |
| `webex` | [Control Hub user management CSV](#webex-suite) for a single Suite site. Service access includes background refreshes. Supply independent paid-feature dates. |
| `smartsheet` | [Seat type CSV](#smartsheet-paid-members) separates general and paid use. Only paid Members count in the roster. |
| `hubspot` | Map [current seats](#hubspot-seats), active status, eligibility for View-Only and dates for both general and paid use. |
| `mural` | Reconcile [tiered Members](#mural-tiered-members) across one company, including Limited Members, and verify coverage through the report lag. |
| `canva` | Compare [organization-wide paid assignments](#canva-enterprise) with separate activity and sign-in dates. Neither team membership nor role proves payment. |
| `lucidchart` | Reconcile [Lucid Suite Enterprise](#lucidchart-and-lucidspark) licenses and check paid work independently in Lucidchart and Lucidspark. |
| `onepassword` | Map [Business adoption](#1password-business) for active members only. Last login includes use. Count guests separately. |
| `google-workspace` | [Reconcile an edition offline](#google-workspace-editions) or [complete local Licensing pages with Directory lookups](#complete-a-workspace-edition-with-directory-lookups). The bulk [Directory reader](https://developers.google.com/workspace/admin/directory/reference/rest/v1/users/list) supplies `last_login` only. Verify service activity separately. |
| `gemini` | [Workspace feature events](#gemini-in-workspace) are not a paid roster or proof that a user needed higher limits. |
| `microsoft-365` | [SPE_E3 and SPE_E5 licensing JSON](#microsoft-365-suite-licenses) checks assignments. Add [Graph usage CSV](#join-microsoft-365-service-activity) for four service dates. Other profiles can import [Graph usage alone](#offline-microsoft-graph-reports). Do not guess anonymized identities. |
| `microsoft-365-copilot` | [Copilot usage detail](https://learn.microsoft.com/microsoft-365/copilot/extensibility/api/admin-settings/reports/copilotreportroot-getmicrosoft365copilotusageuserdetail). Track separately from the base subscription. |
| `salesforce` | [Active User SOQL export](#salesforce-base-licenses) or [optional REST reader](#read-salesforce-logins) for base licenses. For mapped [Login History](https://help.salesforce.com/s/articleView?id=sf.users_login_history.htm&language=en_US&type=5), filter successes, include API activity and check actual use. [Freezing](https://help.salesforce.com/s/articleView?id=users_freeze.htm&language=en_US&type=0) does not release a license. |
| `github` | [Enterprise license CSV](#github-enterprise-cloud-licenses) for inventory only. [Enterprise dormancy](https://docs.github.com/en/enterprise-cloud@latest/admin/managing-accounts-and-repositories/managing-users-in-your-enterprise/managing-dormant-users) is a 30-day classification, not a last-use date. It can miss private Git operations, SSH, token and app access. Check actual usage separately. |
| `github-copilot` | [Organization activity CSV](#github-copilot-organization-activity) or [organization seats API](https://docs.github.com/en/rest/copilot/copilot-user-management). Both need independent evidence. |
| `gitlab` | [Billable group members](https://docs.gitlab.com/api/group_members/#list-all-billable-group-members) include subgroup and project access. Check every role: [Guest is normally billable on Premium, but not on Ultimate if it is the only role](https://docs.gitlab.com/subscriptions/manage_seats/). Verify custom permissions separately. |
| `jira`, `confluence` | [Cloud directory CSV](#atlassian-cloud-directory) per product and site, plus independent evidence. Never substitute the organization-wide date. |
| `chatgpt-enterprise` | [Workspace user reports](#chatgpt-workspace-analytics) measure messages, not every use of a seat. Check the actual workspace and plan. |
| `notion` | [Enterprise user activity](#notion-member-activity) measures page views and edits. Other plans use mapped evidence. |
| `dropbox` | [Team roster and mapped activity](#dropbox-team-licenses). Invitations and suspended members still use licenses. |
| `claude` | For [single-tier Enterprise](#claude-enterprise-activity), use `enterprise-usage` and review only. For `team` and `enterprise`, map the latest dated use across relevant products to `last_active`. Neither zero spend nor a weekly total in [usage analytics](https://support.claude.com/en/articles/12883420-view-usage-analytics-for-team-and-enterprise-plans) establishes a last-use date. |

For [Claude Team](https://support.claude.com/en/articles/12004354-purchase-and-manage-seats-on-team-plans), `premium` to `standard` is a possible manual downgrade. Check capacity, usage limits and reassignment restrictions; an additional Standard seat can cost money and freeing Premium doesn't guarantee a refund. Don't assume [Enterprise](https://support.claude.com/en/articles/13393991-purchase-and-manage-seats-on-enterprise-plans) has these tiers. Confirm legacy agreements separately. Apart from the Team downgrade, Seatwise allows `keep` and separately guarded `remove_access` on the existing `team` and `enterprise` keys. Unrecognized plans allow only `keep`. [SCIM](https://support.claude.com/en/articles/13133195-set-up-jit-or-scim-provisioning) requires Enterprise, not just JIT. Removing a role group can remove membership, while removing a seat group alone may leave the current tier unchanged.

### Compare collector formats

Run `seatwise app collector-formats` before setup, or enter `:formats` at the profile prompt in task **13**. `seatwise app collector-formats --json` describes this build's external activity protocols without reading a profile, inventory or credentials. These are not native vendor files. Figma uses the separate People workflow.

`seatwise::apps::collector::formats_json()` returns the same document in the offline Rust library. As with [assignment files](#assignment-connector-files), stop on an unknown document version or unsupported format. Discovery does not verify a subscription, authenticate an export or grant permission to collect data or change access.

Read `kind: "collector_formats"`, `version: 1` independently of the application catalog. Select `formats[]` by `format`. Each `fixed_columns` array gives the exact ordered prefix, **not** the full header. `assignment_key` identifies one row per `user_id` and `license`. Repeat the scope, UTC inventory day and `period` (continuous days through `as_of`) unchanged on every row. For `activity_order`, append ordinary columns in policy order, then the distinct premium and bundled columns sorted together. Use the indicated UTC date format and `unknown_date` (an empty field) when evidence is missing.

- `signals-v1` has no specification. Leave unrelated tier dates blank even though the legacy importer doesn't enforce this.
- `signals-v2` enforces those blanks (`enforces_tier_blanks`). Its `specification` gives the required [private JSON](#bind-activity-to-the-tier-mapping) kind and version. Fill `sha256_column` with the lowercase SHA-256 of the original document bytes.

For a subscription use `seatwise app check PROFILE --json` instead. Match `sources[].kind` and use its exact `collector_columns`. The catalog's singular `collector_format` is the legacy template default, not an eligibility check. A [pinned profile](#require-a-reviewed-mapping) accepts only v2. A legacy activity column named `spec_sha256` allows only v1: its header can look like a v2 prefix, so never infer the version from the header alone.

### External activity collectors

Use this when a separate script or administrator supplies dated evidence for any mapped application. Seatwise doesn't run the script, transfer credentials or contact a service. Choose **Prepare, import or fetch activity evidence** in the terminal or start with the `training` profile above. Save this independent roster as `roster.csv`, without the activity columns:

```csv
user_id,email,license,assigned_on,protected
u1,lee@example.com,pro,2025-01-01,false
u2,jo@example.com,pro,2025-01-01,false
```

```sh
seatwise app template training --roster roster.csv --period 120 --as-of 2026-12-20 --out blank.csv
```

Seatwise refuses the entire editable template if a signal header, account, user ID or email starts like a spreadsheet formula, even on a protected assignment. Generate the chosen report directly with a CSV library instead. Use `seatwise app check training --json` and read `collector_columns` from the `sources` entry for your format (`signals-v1` in this example). This is the exact ordered report header, not the roster header. Never prefix, rewrite or drop identifiers to get past the check.

Have the trusted collector fill **only the date fields** in a copy called `activity.csv`. Retain every assignment. In both collector formats, leave human dates blank for Datadog, Greenhouse, LastPass and Lever service accounts and Marketo API-only users. The roster identifies these accounts, not the template. A date on any such row stops the entire import, even when protected. For example, for two human users:

```csv
format,application,workspace,account,as_of,period,user_id,email,license,last_login,last_use,last_premium
signals-v1,custom,sample,,2026-12-20,120,u1,lee@example.com,pro,2026-12-19,2026-12-15,2026-09-01
signals-v1,custom,sample,,2026-12-20,120,u2,jo@example.com,pro,2026-09-01,,2026-09-01
```

```sh
seatwise app import training --format signals-v1 --roster roster.csv --report activity.csv --period 120 --as-of 2026-12-20 --check-only
seatwise app import training --format signals-v1 --roster roster.csv --report activity.csv --period 120 --as-of 2026-12-20 --audit
seatwise app import training --format signals-v1 --roster roster.csv --report activity.csv --period 120 --as-of 2026-12-20 --out joined.csv
seatwise app import training --format signals-v1 --roster roster.csv --report activity.csv --period 120 --as-of 2026-12-20 --verify joined.csv
seatwise audit --app training joined.csv --as-of 2026-12-20
```

For **any completed file report**, choose one destination per import:

| Option | Result |
|---|---|
| `--check-only` or `:check` | Check the join and count assignments offline. Does not check independent grants, linked subscriptions, scheduling freshness or costs. |
| `--verify FILE` or `:verify` | Run the same checks and [match an existing inventory byte for byte](#verify-a-saved-import). No writes. |
| `--audit` or `:audit` | Run the single-profile audit offline, including configured grant checks, linked add-ons and applicable pricing. Show totals without individual details or a saved file. Shared agreements still require a portfolio audit for pricing. |
| `:use` (guided only) | [Preview and save the first inventory](#save-the-first-inventory) for a profile without a CSV or inbox. |
| `--out FILE` | Save a new private joined CSV for separate audits, review or history. |
| `--deliver` or `:deliver` | Validate and [publish to the saved inbox](#deliver-an-inventory) for recurring audits. |
| `:counts`, `:roster` or `:both` | [Check a trusted population](#check-the-population-before-delivery) before delivery. A roster pin requires an account and stable IDs. |

In **13**, enter a new `.csv` path or one of the listed `:` choices. `:deliver` needs a configured inbox and an export from today or yesterday UTC. Press Enter to cancel. You can correct a missing file, a mistyped date, an unsupported reporting period or an existing output name without starting over. If a date range falls outside the vendor's available history, recheck both the end date and coverage against the actual report. Never change the dates merely to pass validation.

For several Google Workspace or Microsoft 365 editions on one account, **13** names the required native format before you choose a source. Other sources still support separate audits and exports, but don't offer `:use` or `:deliver`. Choose **3** for a native import. For Google you can also choose **4** then **8** for [individual Directory lookups](#complete-a-workspace-edition-with-directory-lookups). Comparing login activity with a report (**4** then **6**) doesn't turn it into a license inventory.

Every import destination, including `--out`, requires all mapped headers. Leave unknown dates blank. Invalid evidence or changed profile settings stop the import. No destination replaces a saved inventory, creates an approval or proves that the source is complete. To use the result in `audit --all`, configure the saved CSV and date or deliver to the configured inbox.

Expect one downgrade proposal and one review. `period` is the shortest continuous coverage in days through `as_of`, not the age of the oldest event. A missing date means unknown, never a zero-usage claim. Don't invent a date for an empty log. Keep the template, report and joined file private. They contain identities and may contain spreadsheet formulas from your inputs. Use a CSV parser, not a spreadsheet.

The `signals-v1` header has nine fixed columns in the order shown, followed by `policy.signals` in order, then the distinct `premium_activity` and `bundled_activity` names sorted together alphabetically. Leave a tier-specific column blank where that rule doesn't apply. Every assignment needs a stable `user_id` with a one-to-one email mapping. Repeat the ID for multiple licenses. Where configured, `account` must match the profile and roster exactly; otherwise leave it empty. Use one record per ID and license. Report order doesn't matter. Unknown, omitted, duplicated or conflicting assignments, insufficient periods and malformed dates reject the import. The joined file retains roster order, protections, ownership and assignment dates. Re-import after changing signal columns. These checks don't authenticate the collector or establish whether the roster is complete.

Keep the joined CSV intact. During an audit Seatwise rechecks the scope markers and appended signal order against the selected format. It also rechecks required IDs, license types and independent signal headers for applicable native reports. ChatGPT message and Notion page dates must fall inside the imported range; a last-seen snapshot such as Jira can predate the coverage window. These checks catch accidental edits, not forged evidence. Re-import from trusted sources after a schema change.

### Save the first inventory

If the profile has no saved CSV or inbox, choose one of these paths:

- **Already have a complete CSV?** Choose **2**, select the profile and type `:use` instead of a one-time path. Supply the original Figma People export or complete mapped inventory and its actual UTC export date. This copies the entire file (up to 64 MiB), including unused columns. Check for secrets first. Seatwise rejects quarantined People records and rechecks the original bytes and audit evidence after confirmation. The original stays in place. If you choose `:use` during a single-profile report in **4** or **23**, it cancels that report. Start the report again after setup.
- **Combining a roster and activity?** In **13**, choose `:use` instead of an output filename for a completed import or an optional activity fetch. Live readers first ask for separate permission to contact the vendor; declining the save cannot undo a read.

Seatwise shows the single-profile audit totals, the date and the proposed location, `seatwise.d/inventory.PROFILE.YYYY-MM-DD.csv`. Confirm the complete population independently. Enter declines the save.

On confirmation Seatwise rebuilds file imports from the original inputs (each at most 64 MiB) or rechecks local reader inputs without fetching again. It rechecks audit evidence, creates the private CSV, backs up the original profile (including comments) and saves the path and UTC date. If a file already exists, verify it separately. To switch an existing source use **10**, setting **1**.

For multiple Google Workspace or Microsoft 365 editions on one account, use **13** with the native format listed by `:setup`, or copy the intact output of such an import in **2**. The individual Google Directory lookup with local Licensing pages also produces a native inventory. A regular login fetch or plain mapped CSV is not enough. Seatwise checks for overlapping users against other editions already saved for the same day. Check the full set and matching dates in the portfolio audit.

Choose **3** to audit all configured subscriptions. The saved CSV is a fixed snapshot, not a recurring delivery. Check the new settings and dates before scheduling. A historical export can be audited but cannot satisfy a fresh-delivery requirement.

### Verify a saved import

Repeat the original `app import` command with `--verify FILE` instead of `--out` or `--deliver`. In task **13**, enter `:verify` and select the saved or delivered CSV. Use the original profile, trusted roster, full report, format, date, period and any `--graph-usage` supplement. Each input file must be a regular file of at most 64 MiB.

Seatwise rebuilds the inventory offline. An exact match prints the assignment count and CSV SHA-256. A mismatch exits 1 without showing the differing rows or changing either file. A changed date can leave audit totals unchanged. Even different quoting, row order or line endings in the saved CSV will fail this check.

Keep the original evidence independently. Matching the output doesn't authenticate the inputs or check fields omitted from the CSV, such as disabled service IDs on Microsoft assignment paths. To compare two **sources**, use [connector comparisons](#compare-connector-outputs) instead. For ordinary `app fetch` results, use [saved reader comparisons](#compare-saved-reader-output).

### Bind activity to the tier mapping

Use `signals-v2` for new collectors. A date like `last_export` might measure premium work for Pro and bundled activity for another tier. If that meaning changes, the same dates can lead to a different recommendation. Version 2 checks the mapping both when joining the report and when auditing the saved CSV. Version 1 remains the default for `app template` and doesn't check those meanings.

In task **13**, choose **6** to export the private specification, **7** for a blank v2 template or **8** to import the completed file. Or, using the `training` roster above:

```sh
seatwise app check training --collector-spec spec.json
seatwise app template training --format signals-v2 --roster roster.csv \
  --period 120 --as-of 2026-12-20 --out blank-v2.csv
# Fill only the activity dates in a copy named activity-v2.csv.
seatwise app import training --format signals-v2 --roster roster.csv \
  --report activity-v2.csv --period 120 --as-of 2026-12-20 --out joined-v2.csv
seatwise audit --app training joined-v2.csv --as-of 2026-12-20
```

`--collector-spec` writes a new private JSON file without opening the roster. It contains the application, workspace, account (null if unset), plan and field mappings. Share it only with the intended collector. It contains no people, prices, file paths, grant records or proposed actions. For the complete roster and ownership requirements use `app check training --json` separately.

For an external program, read `kind: "collector_spec"`, `version: 1`, `format: "signals-v2"`:

- Use `columns` verbatim. The nine fixed v1 fields are followed by `spec_sha256`, then the activity columns. Set `format` to `signals-v2` and `spec_sha256` to the lowercase SHA-256 of the **original exported bytes** on every row, including protected users. Check it against the value printed at export. Don't reformat the JSON or infer the digest from CSV headers.
- `mapping` names the roster's identity, license, assignment date and protection fields. Supply `ordinary_activity` for every license. For the row's license key, read `licenses[key].premium_activity` (one field or null) and `bundled_activity` (a list). Shared columns appear once in the header. Leave dates outside that tier's rules blank; a value there rejects the report. Leave unknown dates blank too.
- Use `window_days` for effective per-column intervals, `minimum_period_days` for the required report span and `history` for [date interpretation](#choose-a-source-for-a-saved-profile). `coverage_days` is the profile's declared coverage or null, not proof of the report's actual period. Verify continuous coverage and UTC export day separately.

The joined `seatwise_collector` marker is `signals-v2:` followed by the digest. Keep it intact. Mixed versions, different mappings and out-of-tier dates fail even on protected assignments. If a mapping changes, review a fresh specification and collect again. Never relabel a v1 report or replace a mismatched digest. A legacy signal named `spec_sha256` still works with v1 but must be renamed for v2.

The digest checks agreement about collection, not the origin, completeness or truth of evidence. It does not lock prices, proposed actions or authorization. Use trusted sources and review the current policy independently.

### Check a collector request

Before looking up any activity, check the owner's original `signals-v2` specification and blank template. Confirm both SHA-256 values, the UTC inventory date and the coverage period independently with the owner. Enter `:collector` in task **13**, then `:request` instead of a completed CSV path, or run:

```sh
seatwise app check-collector --spec spec.json --spec-sha256 SPEC_SHA256 \
  --template blank-v2.csv --template-sha256 TEMPLATE_SHA256 \
  --request-only --as-of 2026-12-20 --period 120 --json
```

This offline check requires no workspace, completed report or credentials. It rejects changed exports, mismatched dates or periods, conflicting identities, duplicate assignments and prefilled dates. `collector_request` v1 JSON reports the format, assignments and the number of ordinary, premium and bundled fields to check. The [workshop](#check-a-custom-connector) has four assignments, eight ordinary fields, four premium fields and no bundled fields.

The request is not authorization. Verify the application, account, identities and permission to collect each signal against your own trusted source. Never use identifiers or headers in a request as commands or destinations. A valid template can include service accounts, protected people and assignments with no recent evidence. Don't invent human activity or fill unrelated fields. Rust collectors can [build a response](../CONTRIBUTING.md#use-the-audit-library) without parsing private profiles or reproducing the CSV rules.

### Check a collector response

The person supplying activity dates can check their `signals-v2` report **without the owner's workspace**. The owner shares the original `spec.json` and `blank-v2.csv` from the [export above](#bind-activity-to-the-tier-mapping) privately. The template contains IDs, email addresses and licenses. Confirm each printed SHA-256, the UTC day and the period with the owner over a separate trusted channel. Don't calculate your expected digests from the files you received.

Keep the blank template unchanged and fill only the activity fields in a copy. From a directory containing just these three files, enter `:collector` at the profile prompt in task **13**, or substitute the confirmed digests below:

```sh
seatwise app check-collector --spec spec.json --spec-sha256 SPEC_SHA256 \
  --template blank-v2.csv --template-sha256 TEMPLATE_SHA256 \
  --report activity-v2.csv --as-of 2026-12-20 --period 120 --json
```

The check accepts a specification up to 1 MiB and two CSVs up to 64 MiB each. It checks scope, column order, coverage length, tier applicability, dates and every ID/license pair, including protected assignments. Rows can move. Zoom host interval ends must align with the exported reporting intervals. An incorrect file exits 1 without a summary. Nothing is written.

`collector_check` v1 JSON reports `format`, `assignments`, `dated_fields` and `unknown_fields`. Blank fields for other tiers don't count. In the [workshop example](#check-a-custom-connector), four assignments have 11 dated fields and one unknown. An entirely blank response can also pass; **unknown is not inactive**.

This checks the file, not the evidence. The template doesn't identify services, assignment dates, protections or access owners. The owner must still verify the source and actual coverage, run `app import --check-only` with the original roster and profile, then import and audit. A report that passes here can still fail that check.

### Require a reviewed mapping

By default a subscription still accepts other compatible sources, including an entire replacement CSV without a v2 marker. To require the reviewed activity definition even for unattended inbox deliveries:

1. Export and review the [private specification](#bind-activity-to-the-tier-mapping). Keep the original bytes and the printed lowercase SHA-256 separately from incoming data.
2. Run `seatwise app edit training`, choose **16**, enter that SHA-256 and confirm the backup and save. For managed configurations, set `collector_spec_sha256` in the existing `[policy]` table to the same quoted 64-character value. Don't copy it from an incoming report.
3. Check `seatwise app check training --json`. Expect `collector_pinned: true` and only `signals-v2` under `sources`. Use `--source signals-v2` for starter rosters and explicit `--format signals-v2` for templates and imports. Audit a fresh join before resuming scheduled runs.

Pinning rejects raw, legacy, native and live-reader inventories for that profile. It does not convert existing files. An older unbound inbox file blocks a scheduled audit until you supply a valid replacement. This check complements assignment and ownership pins: neither of those checks the meaning of dates.

Pause scheduled runs before changing a pinned mapping. Use setting **16** again to explicitly allow unbound files, make the changes, then review and pin the new specification before resuming. A mismatched pin makes the profile invalid; restore the reviewed profile from its private backup rather than editing the report. Keep the profile itself under trusted change control.

### Check a custom connector

Use the fictional `workshop` subscription to exercise both sides of a connector without a tenant or credentials. In a **fresh copy** of the examples directory's parent, with no existing profiles or `joined.csv`:

```sh
mkdir seatwise.d
cp examples/connector.toml seatwise.d/workshop.toml
seatwise app check workshop --json
seatwise app collector-formats --json
seatwise app grant-formats --json
seatwise app import workshop --format signals-v1 --period 120 --as-of 2026-01-31 \
  --roster examples/connector.roster.csv --report examples/connector.signals.csv --out joined.csv
seatwise app ownership --all --json
seatwise audit --all --show proposals
```

The [roster](../examples/connector.roster.csv) sets the record numbers and protection flags. The [activity export](../examples/connector.signals.csv) is deliberately out of order. The separate [assignment export](../examples/connector.grants.csv) uses `grants-v1` `bound-flat`. In a real integration, derive those bindings independently, not from the roster. To check your own adapter, reproduce the synthetic assignments in its input format, substitute its outputs and compare these results:

| Input | Expected result |
|---|---|
| Complete files | Four matches: three direct and one Okta group. Roster record 2 uses the product but not its premium feature, so Seatwise proposes `pro` to `basic`. Record 3 lacks premium evidence and needs review. Records 4 and 5 stay put. |
| Replace `app-9` with `other` only in the activity export | Even though the user is protected, the join fails. Use `--check-only` instead of `--out` to repeat without writing a file. |
| Restore the activity file. Append the line below only to a disposable copy of the grants file at the configured path | Ownership exits 3 with one `shared` blocker. `--show-records` identifies inventory record 2 and grant record 3. The audit has zero proposals, two reviews and two keeps. |

```csv
2026-01-31,custom,archive,demo-archive,x-7,kit@example.com,plus,okta,group,demo-idp,group-pro
```

The second workspace doesn't need a profile: the extra grant alone shows why removing the first group membership could affect another subscription. Restore the original files after the exercise. A matching result checks these formats and rules, not vendor completeness or permission to change access.

### Compare connector outputs

For guided comparison, run `seatwise`, press `?`, then choose **31**. Select a mapped profile and a compatible file source. The menu shows report coverage requirements or the required grant files. Enter the same snapshot date for both exports and supply one trusted roster, then two separate files or folders. Press Enter at a blank prompt to cancel. Differences return you to the menu after a warning. Use the scripted commands below for exit codes.

You can correct the source number, coverage, date and paths before the comparison reads any exports. A saved reader CSV can be historical even if the live reader requires today's roster. Use the original report window for a native reference. If you select `:check`, correcting a source number keeps the original pin. A changed profile, invalid export or failed pin check stops the comparison.

An adapter upgrade can change a protected user's activity date or a grant ID without changing any audit totals. Run both versions against **the same frozen source**. Keep the checked output separate from the candidate. With the `workshop` profile above, compare your adapter's two files to the synthetic references:

```sh
seatwise app compare-connector workshop --format signals-v1 --period 120 \
  --as-of 2026-01-31 --roster examples/connector.roster.csv \
  --reference examples/connector.signals.csv --candidate candidate.signals.csv --json
seatwise app compare-connector workshop --format bound-flat \
  --as-of 2026-01-31 --roster examples/connector.roster.csv \
  --reference examples/connector.grants.csv --candidate candidate.grants.csv --json
```

For a rehearsal, copy each reference to the corresponding candidate path and reorder only the data rows. Both should match. In the activity copy, change `2025-10-09` to `2025-10-08`. In the grant copy, change `assignment-3` to `replacement-3`. Expect one changed assignment and one changed authority respectively, even though the candidate grants still reconcile.

- **Reports:** use `signals-v1`, `signals-v2` or a native file format listed by `app check PROFILE`, its original roster and `--period` as for `app import`. Each output goes through the same checked import. Both v2 reports must match the current specification. `changed_assignments` counts roster rows with any difference in the resulting fields, including blanks and protected users. Native fields and extra users ignored by that importer are **not** compared.
- **Saved reader output:** use [`api`](#compare-saved-reader-output) for two completed `app fetch` inventories. Omit `--period` and `--licenses`.
- **Vendor report and saved reader output:** use [`native-to-api`](#compare-a-vendor-report-with-a-saved-reader) with the original report as the reference, the saved `app fetch` CSV as the candidate and `--period` for the report.
- **Microsoft 365 E3/E5:** use `microsoft-licenses` for two licensing JSONs. Both must reconcile to the same roster. Seatwise also compares the disabled service IDs on each direct and group path, ignoring order. Moving a restriction between paths or changing several services on one holder counts as one changed assignment. To compare two [Graph activity CSVs](#join-microsoft-365-service-activity) instead, use `microsoft-usage` and `--licenses` with one common licensing JSON.
- **Bound grants:** omit `--period`. Supply two complete `grants-v1` `bound-flat` exports, a profile with an account and a roster with stable application IDs.
- **Directory grants:** omit `--period`. For a profile configured with [directory exports](#nested-directory-groups), supply two separate folders and a trusted inventory with `authority_id` and `directory_user_id`. Each folder must contain exactly `assignments.csv` and `memberships.csv`, plus `group-links.csv` if configured and `flat.csv` or `bound-flat.csv` if a [second source](#mixed-assignment-sources) is configured. These are the layout keys from `app check PROFILE`, not the paths saved in the profile. Don't include access checks, observations, subfolders, links or other files. Limit each folder to 64 MiB total.

```sh
seatwise app compare-connector sales --format directory \
  --as-of 2026-01-31 --roster sales.csv \
  --reference trusted-dir --candidate candidate-dir --json
```

For both grant comparisons, the reference must reconcile to the roster first. Resolve any blocked assignments with `app ownership` rather than dropping rows. `changed_authorities` counts added, missing or changed authorities across the **entire** export, including other subscriptions and duplicate rows. Grant column order, row order and normalized email case don't matter. `candidate_reconciled` checks just the selected subscription. For example, if a nested group's ID changes in another workspace, memberships and links can still agree and the selected roster can still reconcile, but the connector outputs no longer match.

Exit **0** means the normalized evidence matches. Exit **3** means a difference or unresolved candidate grants. An invalid input stops the comparison without a result (exit **1**; syntax errors **2**). `connector_comparison` JSON v1 includes `matches`, catalog version, format and aggregate counts only. Each input must be a regular file of at most 64 MiB. No joined file is written. The command only reads the named profile and supplied files, not saved inventories or other authorities. It doesn't certify the connector, authenticate either source or establish that the original roster was complete.

### Pin a connector reference

Two outputs can match even if someone replaced both files or changed who was protected in the common roster. When testing a new connector against a reviewed snapshot, keep the original evidence and its pin separately from the candidate.

```sh
seatwise app compare-connector workshop --format signals-v1 --period 120 \
  --as-of 2026-01-31 --roster examples/connector.roster.csv \
  --reference examples/connector.signals.csv --candidate candidate.signals.csv \
  --show-reference-pin --json
```

Review the inputs and `matches` before retaining `reference_pin`. Run the same command for each new candidate, **replacing** `--show-reference-pin` with `--expect-reference-pin REVIEWED_SHA256`. In task **31**, enter `:pin` or `:check` at the source prompt, then choose the source number. Never recapture a pin automatically after a mismatch.

The pin binds the exact roster and reference bytes, any common Microsoft licensing JSON, export day, coverage, comparison format, subscription scope, parsed policy, grant layouts, linked add-on settings, configured provider map digests, and Seatwise package and catalog versions. It does not read saved provider evidence or bind local paths, prices or the candidate. Even newline changes to a reference file require review. Record the tested build and connector revision separately: different builds can share a version.

Both flags request `connector_comparison` JSON v2 with `--json`. It adds `seatwise_version`, `as_of`, `period` (null if omitted), `reference_pin`, `reference_checked` (false on capture) and `candidate_sha256`. A changed candidate digest can still mean a normalized match, for example after reordering rows. For a directory, hash each file and then the compact JSON `["seatwise-connector-directory-v1",{...}]` with layout keys sorted by name, without `.csv`, and lowercase SHA-256 hex values. Keep digests private: they can link repeated exports.

A malformed or mismatched pin stops with exit **1** and no comparison or replacement pin. Candidate differences still return **3**. A matching pin proves neither source authenticity nor vendor certification.

### Reproduce a reviewed comparison

Use a **reference pin** to try a new connector. Use a **comparison pin** to reproduce a particular run, including the candidate. For example, reordering candidate rows can preserve every activity date. That should pass the reference check but fail exact replay.

```sh
seatwise app compare-connector workshop --format signals-v1 --period 120 \
  --as-of 2026-01-31 --roster examples/connector.roster.csv \
  --reference examples/connector.signals.csv --candidate candidate.signals.csv \
  --show-comparison-pin --json
```

If you have a reviewed reference pin, also pass `--expect-reference-pin SHA256` so you don't freeze the wrong baseline. Review the evidence, then keep `comparison_pin` in separate trusted storage with the build revision. To repeat the check, replace `--show-comparison-pin` with `--expect-comparison-pin SHA256` using that **comparison** pin. In **31**, use `:freeze` to capture or `:replay` to verify it. No files are saved.

The pin covers everything in the reference pin, the candidate's exact bytes (every named layout for directory grants), the normalized findings and any reader date and protection counts. Moving files is fine; changing line endings is not. A mismatch stops with exit **1** and no result. Don't automatically replace the pin.

`connector_comparison` JSON v4 includes the v2 fields, `comparison_pin`, `comparison_checked` and, for reader comparisons, [coverage](#distinguish-agreement-from-missing-dates) even without `--reader-coverage`. Each `*_checked` flag indicates that its corresponding `--expect-*` value was supplied and matched. **Reproduced does not mean equivalent**: a reviewed difference still returns `matches: false` and exit **3**. A reproduced match returns exit **0**. Neither outcome establishes vendor coverage or authorizes changes.

### Compare saved reader output

Use **31 > Saved app fetch CSVs** when `app check PROFILE` offers an optional API reader. This compares two saved inventories offline. It doesn't read credentials, contact the vendor or require a fresh delivery. Use the **original roster before enrichment** and the actual UTC snapshot date, not the date you're running the comparison.

```sh
seatwise app compare-connector boards --format api --as-of 2026-01-31 \
  --roster boards.csv --reference checked.csv --candidate candidate.csv --json
```

For example, a protected Miro member's `last_miro_activity` moving from January 30 to January 27 can leave both audits at one keep. The comparison still exits **3** with `changed_assignments: 1`. A blank means unknown and differs from a known date. A reader adding protection also counts, at most once per assignment even if the date changed too.

Use the same application, account, profile and frozen vendor evidence. Check the workspace independently: reader files carry the account, application and date but no workspace key. Both files must preserve the original roster columns in order, then append `seatwise_app`, `seatwise_as_of` and the reader's activity column. CSV quoting, line endings and row order can differ. Seatwise matches by `user_id` and license and checks every original field after roster trimming. A reader may add protection only where that adapter allows it. Dropping protection, changing independent activity, omitting a tier or inventing an invalid report date fails even when both files agree. A pinned collector profile cannot use this path.

#### Distinguish agreement from missing dates

Two blank dates match, but neither is evidence of inactivity. For both `api` and `native-to-api`, task **31** and text output show the counts below automatically. To include them in a script, add `--reader-coverage` to `--json`:

```sh
seatwise app compare-connector boards --format api --as-of 2026-01-31 \
  --roster boards.csv --reference checked.csv --candidate candidate.csv \
  --reader-coverage --json
```

`connector_comparison` v3 adds a `reader_coverage` object. These five counts add up to `assignments` (including protected seats), not distinct people:

| Field | Reader signal after normalization |
|---|---|
| `same_date` | Both supplied the same known UTC date. |
| `different_dates` | Both supplied a date, but the dates differ. |
| `reference_only` | Only the trusted source supplied a date. |
| `candidate_only` | Only the candidate supplied a date. |
| `both_unknown` | Neither supplied a usable date for this assignment. |

`protection_changes` is a separate, overlapping count. A date difference and a protection change on one assignment count only once toward `changed_assignments`. Missing dates on both sides alone do not change `matches` or the exit code. These counts describe only the compared signal, not independent roster activity or the completeness of vendor reporting.

Outside [exact replay](#reproduce-a-reviewed-comparison), JSON remains v1 or v2 without `--reader-coverage`. In v3, [reference pins and candidate digests](#pin-a-connector-reference) are still included only when requested. The additional counts don't change the reference pin.

### Compare a vendor report with a saved reader

Use **31 > Native report vs saved app fetch CSV** to check the reader against a separate vendor export without connecting to the vendor. `seatwise app check PROFILE --json` includes `reader_reference` only when the profile offers a reader with a comparable native report. Start with that format's **roster for both collections**, including any extra identity fields. Don't add fields to a previously saved reader file to make it match.

For Salesforce, you can still compare saved files after removing the My Domain label. This doesn't enable live reads. A pin recorded with the previous host will no longer match. To verify that pin, use the original trusted profile for the offline comparison.

For example, keep the [Outreach](#outreach-unlocked-seats) roster `seats.csv`, counted `users.json` pages and a separate `app fetch` result `current.csv` from the same snapshot. Use the original UTC date and verified coverage, not today's date or the age of the oldest sign-in:

```sh
seatwise app compare-connector outreach --format native-to-api \
  --roster seats.csv --reference users.json --candidate current.csv \
  --as-of 2026-12-20 --period 120 --json
```

Seatwise runs the native import in memory. The reference must be the **original report**, not the joined `app import` CSV. The candidate must preserve the original roster as for [two saved readers](#compare-saved-reader-output). Omit `--licenses`. Each assignment with a different normalized UTC date, a missing date on just one side or new reader protection counts once, including protected people. In the example, using the previous sign-in for the first user instead of the current one changes the result even if the audit totals stay the same.

| `reader_reference` | Evidence and limits |
|---|---|
| [`claude`](#claude-enterprise-activity) | Single-tier `enterprise-usage` only. Compare unfiltered per-user rollups for exactly 180 completed UTC days, including explicit nulls. Keep the counts and `last_other_use` independent. |
| [`clickup`](#clickup-workspace-members) | Enterprise seats and Get User snapshot. Check every standard member and compare the UTC Last Active date. Neither a matching date nor stable counts prove Workspace work. |
| [`outreach`](#outreach-unlocked-seats) | Complete unlocked-user pages. Compare `currentSignInAt` by GUID and email, not the previous sign-in. |
| [`salesforce`](#salesforce-base-licenses) | Active User SOQL CSV and REST query for the same production organization. Compare normalized `LastLoginDate` for every base assignment. Keep `salesforce_license_id` and independent `last_active` on the roster. |
| [`slack-activity`](#slack-enterprise-member-activity) | Slack Enterprise+ organization metadata and activity for the same completed day. Use `--period 90`. A read counts even without a post. |
| [`github-copilot`](#github-copilot-organization-activity) | Organization activity CSV, `--period 90`. Independently bind `github_login` to the numeric ID. Every `pending_cancellation` must be `false` because pending seats can have different reporting behavior. Don't drop rows to qualify. |
| [`google-workspace`](#google-workspace-editions) | One paid SKU, independent `licenses_assigned` count, Licensing pages and Directory users. Compare `last_login` only. A report containing `service_events` needs a native-to-native comparison instead. |
| [`zendesk`](#read-zendesk-agent-access) | Complete Show Many Users responses for the paid roster. Compare `last_login_or_api`, not proof of ticket work. Check notification emails, roles and suspension independently. |

A match means the normalized observations and resulting protection agree, not that either source is complete. Two blanks still mean unknown. Confirm the tenant, workspace, identity mapping, coverage and assignment status independently. Directory login alone doesn't establish a paid SKU, and a locally protected row can't show whether the reader also applied protection.

### Require a report during collection

To stop a conflicting read **before** it reaches an audit, file or inbox, add `--require-report FILE --period DAYS` to `app fetch`. This applies to that invocation only. Use the [comparable reports and rosters above](#compare-a-vendor-report-with-a-saved-reader) and the [reader's UTC date](#explicit-read-only-activity-enrichment-experimental). Supply a separate original report of at most 64 MiB, not a joined inventory. For delivery, prepare both inputs outside the inbox.

For example, with today's independently verified Outreach roster and counted pages covering 120 days:

```sh
seatwise app fetch outreach --roster seats.csv --as-of YYYY-MM-DD \
  --require-report users.json --period 120 --check-only
seatwise app fetch outreach --roster seats.csv --as-of YYYY-MM-DD \
  --require-report users.json --period 120 --audit
```

In **13 > 4**, choose **5** to check both files offline. This validates the join, not the live data. Choose **6** for a separate, default-no live fetch. Only proceed with an authorized reader and saved credential. Replace `--audit` with `--out current.csv` or `--deliver` for private inventory output.

Every guarded fetch checks the report locally before opening the credential store. It then compares the normalized UTC activity date and resulting protection for **every** assignment, including protected people. A missing Google Directory user cannot match a blank login. For [Copilot seats](https://docs.github.com/en/rest/copilot/copilot-user-management#list-all-copilot-seat-assignments-for-an-organization), each API login must also match the roster login for that numeric ID, ignoring case, and `pending_cancellation_date` must be explicitly null. An omitted field does not confirm cancellation status.

Disagreement or a change to the report bytes during collection stops the command (exit 1). No audit totals or inventory are produced. Recheck the account, capture times, coverage and identity links before collecting again. Neither the report nor its digest is added to the output. A successful check does not authenticate either source or turn missing activity into evidence of inactivity.

### Check a collector upgrade

Before [requiring a reviewed mapping](#require-a-reviewed-mapping), run the old and new collectors independently on the same frozen source. Review the [v2 specification](#bind-activity-to-the-tier-mapping) against the old collector's actual definitions. Matching dates cannot establish that a legacy collector understood a premium feature the same way.

In **31**, choose **Collector upgrade**. Or try the [workshop profile](#check-a-custom-connector) and bundled reports:

```sh
seatwise app compare-connector workshop --format signals-v1-to-v2 \
  --as-of 2026-01-31 --period 120 --roster examples/connector.roster.csv \
  --reference examples/connector.signals.csv \
  --candidate examples/connector.signals-v2.csv --json
```

Expect `matches: true`, `assignments: 4` and `changed_assignments: 0`. Both reports must pass their own import and audit checks. Only the validated `seatwise_collector` marker differs by design. Changing two dates for one protected assignment counts once. Filling an unknown date also counts as a change. Differences exit **3** even when recommendations match. A wrong digest, swapped versions or incomplete roster join exits **1** without a comparison.

`signals-v1-to-v2` is a comparison mode, not an import format. It never rewrites an export, pins a profile or relaxes a pin. Once pinned, compare two `signals-v2` reports instead. Keep the original specification and evidence private. Don't copy a digest onto a legacy report to make it pass.

### Claude Enterprise activity

Use `enterprise-usage` only after confirming a single [Enterprise seat type](https://support.claude.com/en/articles/13393991-purchase-and-manage-seats-on-enterprise-plans) with separate usage charges. This is a Seatwise plan key, not an API field. Analytics access alone doesn't identify the contract. Keep Team, HIPAA-ready and older Chat/Chat + Claude Code or Standard/Premium agreements separate.

```sh
seatwise app add claude --plan enterprise-usage --recommended \
  --account aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa --coverage-days 180
seatwise app check claude
seatwise app roster claude --source claude --out seats.csv
```

Fill `seats.csv` independently from the assignment inventory. Bind the [organization UUID](https://platform.claude.com/docs/en/api/beta/organization/retrieve) in lowercase. Include every active assigned person once, with the current assignment date and exact tagged user ID. Seatwise accepts `user_` followed by ASCII letters or digits; never rewrite an ID to fit. Normalize roles to `user`, `admin`, `owner`, `primary-owner` or `custom`. Protect everyone except ordinary users, and always protect integration owners. Exclude unassigned members and invitations from the rows. Repeat the independently confirmed counts: active assignments plus pending invitations must fit the purchased allocation (at least 20 seats).

Set `activity_through` only when coverage is verified through the roster day. Supply `last_other_use` from independent evidence of work on this entitlement. Check Chat, unified Chat and Cowork, Code, Office and other applicable surfaces. Account for delayed data, encryption-related gaps and excluded activity such as Code via Bedrock; don't attribute a separate subscription's use to this seat. Leave unknown dates blank.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,pending_invites,purchased_seats,activity_through,last_other_use
jo@example.com,seat,2026-01-10,true,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_ExampleA,2026-12-20,enterprise-usage,active,owner,true,5,2,20,2026-12-20,
kim@example.com,seat,2026-01-10,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_ExampleB,2026-12-20,enterprise-usage,active,user,false,5,2,20,2026-12-20,
lee@example.com,seat,2026-01-10,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_ExampleC,2026-12-20,enterprise-usage,active,user,false,5,2,20,2026-12-20,2026-12-17
pat@example.com,seat,2026-01-10,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_ExampleD,2026-12-20,enterprise-usage,active,user,false,5,2,20,2026-12-20,2026-08-02
rae@example.com,seat,2026-01-10,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,user_ExampleE,2026-12-20,enterprise-usage,active,user,false,5,2,20,2026-12-20,2026-09-01
```

**Offline import.** Have an authorized collector retrieve [List User Activity](https://platform.claude.com/docs/en/api/organization/analytics/users/list) (`GET /v1/organizations/analytics/users`) outside Seatwise. Use an [Enterprise Analytics key](https://platform.claude.com/docs/en/manage-claude/analytics-api) with `read:analytics`, not a Console key. Request the complete organization without `filter[]`, `group_by[]` or single-day `date`. Start on or after 2026-01-01. The range covers up to 366 completed UTC days; `ending_date` is **exclusive**, one day after `--as-of`. Allow for reporting lag and revisions. A 90-day window requires at least 91 days of history to observe an older date.

Save only this **Seatwise capture format** as `activity.json`. The collector records `organization_id`, the request bounds and each request's `page` (null first). Retain each response's `next_page` (null last) and only the fields shown for each individual. Seatwise checks the chain, bounds and exact roster match, not the origin of the file or what was actually requested. Don't supply keys, conversations, raw metrics or spend reports. If the API omits `last_activity_date`, or the populations differ, investigate and use mapped evidence instead of editing the result to fit.

```json
{
  "organization_id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
  "starting_date": "2026-06-24",
  "ending_date": "2026-12-21",
  "pages": [
    {"page": null, "data": [
      {"user":{"type":"user","id":"user_ExampleA","email_address":"jo@example.com"},"distinct_user_count":null,"last_activity_date":null},
      {"user":{"type":"user","id":"user_ExampleB","email_address":"kim@example.com"},"distinct_user_count":null,"last_activity_date":"2026-12-20"},
      {"user":{"type":"user","id":"user_ExampleC","email_address":"lee@example.com"},"distinct_user_count":null,"last_activity_date":"2026-07-03"}
    ], "next_page": "example-next"},
    {"page": "example-next", "data": [
      {"user":{"type":"user","id":"user_ExampleD","email_address":"pat@example.com"},"distinct_user_count":null,"last_activity_date":"2026-06-24"},
      {"user":{"type":"user","id":"user_ExampleE","email_address":"rae@example.com"},"distinct_user_count":null,"last_activity_date":null}
    ], "next_page": null}
  ]
}
```

```sh
seatwise app import claude --format claude --roster seats.csv \
  --report activity.json --as-of 2026-12-20 --period 180 --out joined.csv
seatwise audit --app claude joined.csv --as-of 2026-12-20
```

Of 20 purchased seats, five are assigned and two reserved for invitations, leaving 13 available. The example keeps three seats: one protected owner and two people with recent use. Two need review. Pat has two old dates; Rae's null Analytics date means insufficient evidence, not inactivity. The importer writes `last_claude_activity` only for reported days in the range. A recent date in either source can retain a seat when the other is blank. Never substitute the start date for missing evidence.

This profile makes **no change proposals or savings estimates**. Assigning no seat preserves membership but blocks access. Provisioning may assign a seat again. Releasing an assignment does not reduce the annual purchase; confirm renewal terms and usage charges separately.

**Optional live reader (experimental).** Use the same roster with `app fetch`. It reads exactly **180 completed UTC days** ending on the roster day. The earliest possible `--as-of` is 2026-06-29. For a longer activity cutoff use an offline report or mapped evidence. At a cutoff of 180 days the reader can show recent use or unknowns, not inactivity. Dates before the current assignment cannot establish use of that seat.

First run the offline check. For a live read, the primary owner must enable Analytics and create a dedicated key in claude.ai with [only `read:analytics`](https://platform.claude.com/docs/en/manage-claude/enterprise-admin-api-key-scopes). That scope can also read cost reports; Seatwise requests only user activity. Never use a Console Admin key or a key with membership or write scopes. Verify the scopes yourself. Use the hidden `app login` prompt, not a file or command argument.

```sh
seatwise app fetch claude --roster seats.csv --as-of 2026-12-20 --check-only
seatwise app login claude
seatwise app fetch claude --roster seats.csv --as-of 2026-12-20 --out reader.csv
seatwise app logout claude
```

Replace the example roster and date before connecting. Add `--require-report activity.json --period 180` to the check and fetch to [require agreement](#require-a-report-during-collection) with a separate minimized capture. Both ranges must match even when the observed dates are identical. A check alone never contacts the API.

Only the explicit live fetch sends the key (`x-api-key`, `anthropic-version: 2026-10-21`) to `https://api.anthropic.com/v1/organizations/analytics/users`. It requests the whole organization, not individual roster IDs. Each page must return exactly one matching [`anthropic-organization-id`](https://platform.claude.com/docs/en/api/overview) header. Missing headers, grouped results, absent `last_activity_date`, cursor errors or any difference in the set of ID and email pairs stop collection. Investigate rather than dropping users. Limits: 100 pages of up to 100 users, 10 MiB per response and 64 MiB in total. The CSV retains the roster, application, date and `last_claude_activity`, not the other API metrics.

### ChatGPT workspace analytics

Use the [workspace user report](https://help.openai.com/en/articles/10875114-workspace-analytics-for-chatgpt-enterprise-and-edu) for an Enterprise or Edu workspace with standard ChatGPT seats. In Admin Console, an analytics viewer, admin or owner can choose **Usage > Overview > Export > Workspace reports**. The export ignores page filters. Confirm the exact UTC range, last refresh and account independently. Reports can lag by up to 48 hours. Don't change the date to make a report look fresh.

```sh
seatwise app add chatgpt-enterprise --name writing --plan enterprise --account W1
seatwise app import writing --format chatgpt --roster seats.csv --report users.csv --as-of 2026-12-20 --period 173 --out joined.csv
seatwise audit --app writing joined.csv --as-of 2026-12-20
```

Example `seats.csv` from an independent inventory. Match `user_id` to `public_id` exactly. `last_active` must independently cover relevant use, including tools beyond chat. Leave it blank if unknown.

```csv
account,user_id,email,license,assigned_on,protected,last_active
W1,u1,jo@example.com,chatgpt,2025-01-01,false,2026-12-19
```

Example `users.csv` showing the accepted subset of columns:

```csv
cadence,period_start,period_end,account_id,public_id,email,user_role,user_status,seat_type,is_active,first_day_active_in_period,last_day_active_in_period,messages
Date Range,2026-07-01,2026-12-20,W1,u1,jo@example.com,Member,Active,ChatGPT,true,2026-07-02,2026-08-15,3
```

The importer accepts one `Date Range`, counting both endpoints, with one matching assignment per user. `seat_type` is optional; if present it must say `ChatGPT`. Check that seats have not changed since period end: that field reflects export time. Mixed workspaces, Codex-only and Automation seats are outside this importer. Use the mapped path instead. Account, normalized email, stable ID, coverage or roster mismatches reject the import.

Only a consistent positive message count, `is_active=true` and ordered in-range activity dates for `user_role=Member` and `user_status=Active` supply `last_message`. These values are matched case-insensitively; other encodings stay unknown. The onboarding `role` is ignored. Zero messages, missing evidence and other roles or statuses cannot establish inactivity. Only the date is appended alongside the scope markers. Protect administrators separately in the roster.

New profiles have no rules, so this example needs review. For `chatgpt`, only `keep` and separately guarded `remove_access` are allowed. Switching to [Codex-only](https://help.openai.com/en/articles/8266401-managing-members-workspace-roles-and-seats-in-chatgpt-enterprise-and-edu) removes ChatGPT access. Verify retention, project and GPT ownership and [SCIM scope](https://help.openai.com/en/articles/10011769-scim-provisioning-and-management) before considering loss of access. Tenant assignment changes can affect other workspaces and products. Message counts are not credits or invoice savings.

### Atlassian Cloud directory

Use a separate profile for each [Jira](https://www.atlassian.com/software/jira/pricing) or [Confluence](https://www.atlassian.com/software/confluence/pricing) Cloud subscription (`free`, `standard`, `premium` or `enterprise`). In Atlassian Administration, [export all users](https://support.atlassian.com/security-and-access-policies/docs/export-users-from-a-site/) for the site, including **App access and role** and without pivoting groups. Set `--account` to the exact site label after ` - ` in both column headers. Labels must be alphanumeric or hyphenated. Confirm the organization, site, UTC export date and continuous coverage independently: **the CSV does not prove these**. Use mapped input for other headers, timezones or deployment types.

```sh
seatwise app add jira --plan standard --account sample
seatwise app import jira --format atlassian --roster seats.csv --report directory.csv --period 120 --as-of 2026-12-20 --out jira.csv
seatwise audit --app jira jira.csv --as-of 2026-12-20
```

Example `seats.csv`: use a complete, independently verified roster for this product with one `user` assignment per person. Protect administrators, service accounts and anyone whose other access is unclear.

```csv
account,user_id,email,license,protected,assigned_on,last_active
sample,acct:1,lee@example.com,user,false,2025-01-01,2026-07-01
```

Example `directory.csv`:

```csv
User id,email,User status,Org role,Jira - sample,Last seen in Jira - sample,Confluence - sample,Last seen in Confluence - sample
acct:1,lee@example.com,Active,None,User,9 Jul 2026,User,19 Dec 2026
```

The Jira import adds `last_jira=2026-07-09`, not the Confluence date. A Confluence profile uses `last_confluence` instead. All export IDs and normalized emails must be unique, and every roster user must match both. Extra directory users do not create assignments. Only `Active` users with `Org role=None` and exactly the app role `User` contribute dates. Accept English `D Mon YYYY`, `DD Mon YYYY` or ISO `YYYY-MM-DD`. `Never accessed`, ambiguous or future dates and other roles leave the signal blank.

[Last seen](https://support.atlassian.com/user-management/docs/what-is-the-last-seen-timestamp-in-atlassian-administration/) can lag 24 hours and miss API, email and automation use. Supply an independent `last_active` for the same product and verify coverage. Only `keep` and guarded paid `user` app access reviews (`remove_access`) are supported. Check [all groups that grant access](https://support.atlassian.com/user-management/docs/remove-product-access-for-users/): removing app access can change several memberships. Do not suspend the organization account or assume a subscription reduction. Without rules the example needs review.

### ZoomInfo Usage Insights

Ask an administrator for the per-user **Usage Data** CSV from [Usage Insights](https://help.zoominfo.com/s/article/Overview-of-the-Usage-Insights-Dashboard). Confirm your plan includes the report. Compare the package, provisioning status, dates and email against the full billed roster. Don't drop users missing from the report. Seatwise doesn't read this native export or authenticate the source. Normalize the latest login and activity to UTC dates for the current assignment, leaving uncertain dates blank.

For one confirmed package, use `seat` for each paid assignment. Save this example as `sales.csv`:

```csv
email,license,protected,assigned_on,last_login,last_active
lee@example.com,seat,false,2025-01-02,2026-09-01,2026-12-17
jo@example.com,seat,false,2025-02-03,2026-09-04,2026-09-09
sam@example.com,seat,false,2025-04-06,2026-09-02,
```

```sh
seatwise app add zoominfo --recommended --coverage-days 120
seatwise audit --app zoominfo sales.csv --as-of 2026-12-20
```

With 120 confirmed days of coverage, recent activity retains the first seat despite an older login. The second needs inactivity review; the third lacks evidence. No seat is released. Count neither zero credits nor an empty [credit transactions report](https://www.zoominfo.com/release-notes-hub/unified-credit-report-dashboard) as inactivity. Price usage separately only if your agreement bills for it.

ZoomInfo profiles allow `keep` and `review` only. Check [automatic provisioning](https://help.zoominfo.com/s/article/How-to-Set-Up-Auto-Provisioning-for-Admins) through SCIM or Salesforce subscription sets before relying on the admin console. [Deactivation](https://help.zoominfo.com/s/article/How-to-Manage-Users-from-the-Admin-Portal) removes access. Check every affected product, the user's saved lists, searches and tags, and actual reassignment rights separately.

### LastPass company licenses

Review a single standard [Teams, Business or Business Max plan](https://perspectives.lastpass.com/lastpass-teams-business-max-difference) (`teams`, `business`, `business-max`). Teams is limited to 50 users. This is a mapped roster, not a live reader or raw report import. Exclude personal plans, family benefits, trials and managed companies with [different billing](https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2Fc_lastpass_admins_managed_companies_licenses.html). Replace earlier template profiles. Unknown plans allow only `keep`.

```sh
seatwise app add lastpass --plan business --account company42 --recommended --coverage-days 120
seatwise app roster lastpass --out enrolled.csv
```

Use a non-secret company label. Include **every enabled, enrolled user**, even those with no recent use. Map these to `member_status=active` and `license=seat`, using stable company user IDs. Do not include disabled, external, staged or invited users as enrolled people. Repeat the independently verified plan, UTC snapshot date and [license counts](https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2Fuac_dashboard_rate_charts.html) on each row:

- `active_seats` counts all enrolled users, **not** the dashboard's active users over 30 days.
- `reserved_seats` counts only staged and not-yet-enrolled invitations **consuming** licenses. An invitation to an existing outside account need not consume one. Don't infer reservations from the number of invitations.
- Enrolled plus reserved must match `consumed_seats`. Consumed plus `available_seats` must match `purchased_seats`. If the counts aren't available or don't reconcile, stop rather than deriving missing figures.

Map any administrative role to `admin` and automated identities to `service`; otherwise use `user`. Protect all administrators and services, integration owners, people with recovery or emergency access, and those responsible for shared access. Check [directory groups](https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2FSet_Up_Azure_Active_Directory_Integration.html) for shared folder and policy dependencies.

Use [General reports](https://support.lastpass.com/help/how-do-i-create-general-reports-for-lastpass-enterprise-or-identity-users) with reporting permission. They can include former and external users. Match identities against the current roster and map **dates only**. Distinguish [successful LastPass logins from site logins and failed attempts](https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2Factivity_report_log_messages.html). Supply `last_login` for the former and `last_vault_use` for independently verified human work in the company vault. Leave both blank for services. Never supply vault exports, raw events, site or item details, passwords, provisioning hashes or API keys.

Set `other_use_checked` to `true` only after confirming offline activity, SSO and other access needs. Confirm uninterrupted coverage and its UTC end date in `activity_through`. A 30-day adoption rate cannot establish a person's last activity or 120 days of coverage. Leave unknown dates blank.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,recovery_access,shared_access_owner,active_seats,reserved_seats,consumed_seats,available_seats,purchased_seats,other_use_checked,activity_through,last_login,last_vault_use
kit@example.com,seat,2025-01-01,true,company42,p1,2026-12-20,business,active,admin,false,true,false,7,2,9,3,12,true,2026-12-20,,
sync@example.com,seat,2025-01-01,true,company42,p2,2026-12-20,business,active,service,true,false,false,7,2,9,3,12,true,2026-12-20,,
lin@example.com,seat,2025-01-01,true,company42,p3,2026-12-20,business,active,user,false,false,true,7,2,9,3,12,true,2026-12-20,,
ari@example.com,seat,2025-01-01,false,company42,p4,2026-12-20,business,active,user,false,false,false,7,2,9,3,12,true,2026-12-20,2026-12-08,2026-12-09
bo@example.com,seat,2025-01-01,false,company42,p5,2026-12-20,business,active,user,false,false,false,7,2,9,3,12,true,2026-12-20,2026-09-01,2026-09-02
tay@example.com,seat,2025-01-01,false,company42,p6,2026-12-20,business,active,user,false,false,false,7,2,9,3,12,true,2026-12-20,2026-12-17,2026-09-03
sol@example.com,seat,2025-01-01,false,company42,p7,2026-12-20,business,active,user,false,false,false,7,2,9,3,12,false,2026-12-20,2026-09-04,2026-09-05
```

Run `seatwise audit --app lastpass enrolled.csv --as-of 2026-12-20 --show follow-ups`. Seven enrolled users and two reservations consume nine of twelve licenses, leaving three available, not five. The example flags one inactive user, one recent login without recent vault use and one incomplete review. It makes no proposals. [Disabling a user](https://support.lastpass.com/s/document-item?language=en_US&bundleId=lastpass&topicId=LastPass%2Fuac_concept_terminate_users.html) can free a license but blocks vault access even for administrators. Seatwise does not price these licenses, disable users, remove accounts or transfer data.

### 1Password Business

Use the [Team Report and Overview Report](https://support.1password.com/reports/#team-insight-reports) for one Business account. An owner, administrator or group with **View Administrative Sidebar** can access these reports. Map the full roster to `member` and `guest`, with stable IDs verified separately. Repeat the independently checked **Overview** counts on each row, including guests covered by the plan. Use a non-secret account label. This is a mapped CSV, not a native report reader.

```sh
seatwise app add onepassword --plan business --account team-1 --recommended --coverage-days 120
seatwise app roster onepassword --out members.csv
```

For active members, map [Adoption Report](https://support.1password.com/reports/#create-an-account-adoption-report) **Last login** to the UTC date of last sign-in **or use**. Check the time zone, all pages and actual coverage. Leave uncertain dates blank. Don't substitute the Team Report's last sign-in, extension setup, device counts or failed sign-in attempts. Use only the generated columns. Never supply passwords, Secret Keys, vault details, item usage or security reports.

```csv
email,license,assigned_on,protected,account,user_id,team_status,member_count,guest_count,last_sign_in_or_use
lee@example.com,member,2025-01-01,false,team-1,m1,active,3,1,2026-12-15
jo@example.com,member,2025-01-01,false,team-1,m2,active,3,1,2026-04-01
kim@example.com,member,2025-01-01,false,team-1,m3,active,3,1,
pat@example.com,guest,2025-01-01,true,team-1,g1,active,3,1,
```

Normalize `team_status` to `active`, `pending` or `suspended`. Only active members can have an adoption date, including in `signals-v1`. Pending or suspended rows anywhere in the roster withhold the whole estimate, even for protected users. Include them in the counts rather than dropping them. Protect emergency access, owners and recovery administrators. Check [offline access](https://support.1password.com/add-remove-team-members/#remove-team-members) and [provisioning](https://support.1password.com/provisioning/) separately. No suspension, removal or guest conversion is proposed. Other plans allow only `keep` without pricing.

For [standard self-managed Business billing](https://support.1password.com/membership-billing-policy/#1password-business), first confirm the actual billed populations. Add both rates to `seatwise.d/onepassword.toml`, even when there are no excess guests. These illustrative monthly equivalents are not vendor list prices:

```toml
[contract]
currency = "USD"
model = "per_assignment"
tiers.member = { monthly_cents = 800 }
tiers.guest = { monthly_cents = 300, included = 20 }
```

`seatwise audit --app onepassword members.csv --as-of 2026-12-20` retains Lee and Pat, flags Jo for inactivity review and Kim for missing evidence. The monthly estimate is USD 24.00, with no projected savings. The first 20 guests cost nothing extra; the 21st would add USD 3.00. Members and guests are not interchangeable. This is a recurring estimate, not a prorated invoice, refund or statement of contract terms. Omit pricing for other arrangements.

### HubSpot seats

Confirm [seats-based pricing](https://knowledge.hubspot.com/account-management/manage-seats) first. Use `starter-seats` for Core, or `professional-seats` and `enterprise-seats` for Core plus only the Sales, Service or Revenue seats covered by the corresponding Hub subscriptions. An edition alone does not prove a particular product was purchased. Legacy, unknown and unsuffixed keys allow only `keep`, without pricing. This is a mapped roster or `signals-v1` workflow, not a HubSpot file parser or live integration.

```sh
seatwise app add hubspot --plan starter-seats --account 1042 --recommended --coverage-days 120
seatwise app roster hubspot --out seats.csv
```

Check every assignment in **Users & Teams > Seats** against billing, including pending and deactivated users who still have seats. Supply stable IDs, the current assignment date and independently verified status. Map Last active to `last_active`. For `last_paid_feature`, use the latest verified use of **any** capability lost on View-Only, including editing, managing tools and logging emails. Don't substitute sign-in or guess dates for unused features. Use UTC dates and leave missing evidence blank.

```csv
email,license,assigned_on,protected,account,user_id,hubspot_status,super_admin,view_only_ready,last_active,last_paid_feature
lee@example.com,core,2025-01-01,false,1042,101,active,false,true,2026-12-15,2026-07-01
kim@example.com,core,2025-01-01,false,1042,102,active,true,false,2026-08-01,2026-08-01
jo@example.com,core,2025-01-01,false,1042,103,active,false,false,2026-12-15,2026-12-14
pat@example.com,view-only,2025-01-01,false,1042,104,active,false,false,2026-12-12,
```

Only set `view_only_ready=true` after checking the exact Hub, permission sets, email logging, asset and record ownership, integrations, automations and future responsibilities. View-Only cannot retain Super Admin access. Never remove an admin role, reactivate a user or unassign the application to reclaim a seat. A proposal also requires `hubspot_status=active`, `super_admin=false`, one assignment, a bound account and sufficient declared coverage. For upstream routes supply independent [grant evidence](#manual-handoff-and-ownership). [Okta SCIM](https://knowledge.hubspot.com/user-management/provision-hubspot-users-with-scim-through-okta) can automatically assign a seat based on permissions. Verify the authoritative permission set and effective seat after synchronization.

For the synthetic example, append these fictional terms to `seatwise.d/hubspot.toml`. Guided pricing asks which paid products are contracted and adds the free destination automatically with the preset.

```toml
[contract]
currency = "USD"
model = "prepaid"
tiers.core = { monthly_cents = 2500, purchased = 4, minimum = 2 }
tiers.view-only = { monthly_cents = 0, unlimited = true }
```

Run `seatwise audit --app hubspot seats.csv --as-of 2026-12-20`. Lee has recent general use but stale paid use, so the preset proposes View-Only for manual review. Kim needs investigation; Jo and Pat keep their seats. One unused Core seat plus Lee's potential release would leave two reusable seats. There is **no current invoice reduction**. At renewal, USD 300 per year comes from existing spare capacity and a further USD 300 depends on the proposal. A billing administrator must separately arrange a reduction within the contract minimums. A reassignment can cancel a scheduled reduction.

### Canva Enterprise

Audit one [organization across all teams](https://www.canva.dev/docs/admin/canva-concepts/). Use this review only for an agreement where each active paid user counts once. Confirm the paid assignments and their start dates separately from the organization user list. Don't count individual team memberships, infer billing from role or omit privileged users. Resolve pending invitations first. Other plans permit `keep` only. Remove pricing and change rules from older Canva templates before upgrading.

```sh
seatwise app add canva --plan enterprise --account studio --recommended --coverage-days 120
seatwise app roster canva --source canva --out paid.csv
```

Use a verified, stable organization label as `account`, not a team ID. Repeat the independently confirmed paid count (`active_seats`) and total distinct organization population (`org_users`, including unpaid accounts). Use the Canva user ID and **organization** role. Protect `admin` and `brand_designer` users, service accounts, integration owners and everyone with an [admin or designer role on any team](https://www.canva.dev/docs/admin/api-reference/teams/list-team-members/). Confirm `team_privileged` separately from the organization role.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,team_privileged,service_account,integration_owner,paid,active_seats,org_users,pending_invites,activity_through
ari@example.com,seat,2025-01-10,true,studio,U100,2026-12-20,enterprise,active,admin,true,false,false,true,5,6,0,2026-12-20
ren@example.com,seat,2025-01-10,false,studio,U101,2026-12-20,enterprise,active,member,false,false,false,true,5,6,0,2026-12-20
sol@example.com,seat,2025-01-10,false,studio,U102,2026-12-20,enterprise,active,member,false,false,false,true,5,6,0,2026-12-20
kit@example.com,seat,2025-01-10,false,studio,U103,2026-12-20,enterprise,active,member,false,false,false,true,5,6,0,2026-12-20
tay@example.com,seat,2025-01-10,false,studio,U104,2026-12-20,enterprise,active,member,false,false,false,true,5,6,0,2026-12-20
```

For the optional offline import, collect every unfiltered [List users](https://www.canva.dev/docs/admin/api-reference/users/list-users/) page with `admin:user:read` and [API version](https://www.canva.dev/docs/admin/changelog/) `2026-08-18`. Never supply credentials to Seatwise. Create a minimized `users.json` as below. The outer metadata and request `cursor` are operator-supplied. Replace each distinct continuation token with a different private label, matching the next request. Use `""` for the first request and final response. Keep only IDs for independently confirmed exclusions. Don't include names, SAML fields, team lists or raw audit logs.

```json
{
  "organization":"studio","as_of":"2026-12-20","api_version":"2026-08-18",
  "all_users":true,"excluded_user_ids":["U105"],
  "pages":[
    {"cursor":"","continuation":"second","items":[
      {"id":"U102","email":"sol@example.com","role":"member","last_active_at":1797638400,"last_login_at":1788307200},
      {"id":"U100","email":"ari@example.com","role":"admin"},
      {"id":"U105"}
    ]},
    {"cursor":"second","continuation":"","items":[
      {"id":"U101","email":"ren@example.com","role":"member","last_active_at":1788220800,"last_login_at":1788307200},
      {"id":"U103","email":"kit@example.com","role":"member","last_active_at":1788220800,"last_login_at":1797638400},
      {"id":"U104","email":"tay@example.com","role":"member","last_active_at":1788220800}
    ]}
  ]
}
```

```sh
seatwise app import canva --format canva --roster paid.csv --report users.json --as-of 2026-12-20 --period 120 --out joined.csv
seatwise audit --app canva joined.csv --as-of 2026-12-20 --show follow-ups
```

List users timestamps are Unix **seconds**, not audit-log milliseconds. Opening a design updates activity separately from sign-in. Other actions can appear later at UTC midnight. Verify continuous coverage independently and set `activity_through` to the last complete UTC day. A gap requires review. `last_login_at` can disappear after 270 days. Either date can be unavailable, including for requests from South Korea. Missing does not mean inactive. For windows longer than 270 days use independently retained `last_active` and `last_login` dates with the mapped CSV or `signals-v1`.

Only record 3 has both dates outside the 90-day policy. Record 5 has only a recent login; record 6 lacks a login date. All three need review. The admin and recently active user keep their seats. There is no pricing, live API reader or change proposal. Check design ownership, brand assets and [SCIM eligibility](https://www.canva.dev/docs/scim/) separately; single-team provisioning isn't evidence of multi-team support.

### Lucidchart and Lucidspark

Use `lucidchart` with `enterprise-suite` for **one finite, paid Lucid Suite subscription covering both products**. Confirm that scope in [Admin > Users](https://help.lucid.co/hc/en-us/articles/360049832931-Lucid-admin-panel-User-management) and the agreement. The REST subscription ID doesn't identify the product for you. Don't use this preset for Team, legacy single-product, trial, unlimited or overlapping entitlements. Replace any previous template pricing and change rules. Other plan keys allow only retention.

```sh
seatwise app add lucidchart --plan enterprise-suite --account 815-12345678-abcd-4321-a123-123456789abc --recommended --coverage-days 120
seatwise app roster lucidchart --source lucid-licenses --out paid.csv
```

Bind the numeric REST `accountId`, a hyphen and the lowercase subscription UUID. Independently confirm `active_seats` (assigned Suite licenses, **not** total users), finite `license_total` including add-ons, zero pending invitations and the UTC snapshot date. Include every assigned user once, even protected users. Stop if any assigned person is disabled or unresolved. Use the numeric REST `userId` and UTC grant day, not the SCIM identifier or join date. Map any administrative role, including owner, developer or unknown role, to `admin`; use `user` only for an empty roles list. Protect administrators, service accounts and integration owners.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,service_account,integration_owner,trial,active_seats,license_total,pending_invites,activity_through,last_chart_work,last_spark_work
kit@example.com,seat,2026-01-02,true,815-12345678-abcd-4321-a123-123456789abc,101,2026-12-20,enterprise-suite,active,admin,false,false,false,4,7,0,2026-12-20,,
ren@example.com,seat,2026-01-03,false,815-12345678-abcd-4321-a123-123456789abc,102,2026-12-20,enterprise-suite,active,user,false,false,false,4,7,0,2026-12-20,2026-09-01,2026-09-02
sam@example.com,seat,2026-01-04,false,815-12345678-abcd-4321-a123-123456789abc,103,2026-12-20,enterprise-suite,active,user,false,false,false,4,7,0,2026-12-20,2026-09-01,2026-12-18
lee@example.com,seat,2026-01-05,false,815-12345678-abcd-4321-a123-123456789abc,104,2026-12-20,enterprise-suite,active,user,false,false,false,4,7,0,2026-12-20,2026-09-01,
```

Map the latest verified work requiring a paid license in each product, not login, views, comments or generic board edits. [Limited-access users](https://help.lucid.co/hc/en-us/articles/4402946440852-Limited-access-users-on-an-Enterprise-account) can still edit some Lucidspark boards. Establish continuous coverage separately and record its last complete UTC date in `activity_through`. Missing evidence isn't inactivity. You can audit this CSV directly or use `signals-v1` for the two activity dates.

For an optional inventory cross-check, use read-only Lucid REST v1 data from [List Subscriptions](https://developer.lucid.co/reference/listsubscriptions), [List Licenses for Subscription](https://developer.lucid.co/reference/listsubscriptionlicenses) (`licenses:admin.readonly`) and [List Users](https://developer.lucid.co/reference/listusers) (`account.user:readonly` for account tokens or `account.users:admin.readonly` for admin user tokens). Follow every [next link](https://developer.lucid.co/reference/reference-rest#pagination) before projecting this private Seatwise JSON. Retain just the selected subscription, its complete grant list and the matching directory users. Omit names, avatars, unrelated users and credentials. Supply `captured_at` in UTC, verified `product_scope` and `complete` yourself. These attestations are not vendor fields.

Use `YYYY-MM-DDTHH:MM:SSZ` throughout, optionally with one to nine fractional digits after a decimal point. The subscription must have started but not ended at capture. Each grant must already exist, even if it dates from a previous term.

```json
{
  "captured_at":"2026-12-20T23:59:59Z", "product_scope":"enterprise-suite", "complete":true,
  "subscription":{"id":"12345678-abcd-4321-a123-123456789abc","licenseTotal":7,"licensesUsed":4,"trial":false,"start":"2026-01-01T00:00:00Z","end":"2027-01-01T00:00:00Z"},
  "licenses":[
    {"userId":101,"subscriptionId":"12345678-abcd-4321-a123-123456789abc","created":"2026-01-02T09:00:00Z"},
    {"userId":102,"subscriptionId":"12345678-abcd-4321-a123-123456789abc","created":"2026-01-03T09:00:00Z"},
    {"userId":103,"subscriptionId":"12345678-abcd-4321-a123-123456789abc","created":"2026-01-04T09:00:00Z"},
    {"userId":104,"subscriptionId":"12345678-abcd-4321-a123-123456789abc","created":"2026-01-05T09:00:00Z"}
  ],
  "users":[
    {"accountId":815,"userId":104,"enabled":true,"email":"lee@example.com","roles":[]},
    {"accountId":815,"userId":101,"enabled":true,"email":"kit@example.com","roles":["account-owner"]},
    {"accountId":815,"userId":102,"enabled":true,"email":"ren@example.com","roles":[]},
    {"accountId":815,"userId":103,"enabled":true,"email":"sam@example.com","roles":[]}
  ]
}
```

```sh
seatwise app import lucidchart --format lucid-licenses --roster paid.csv --report licenses.json --as-of 2026-12-20 --period 120 --out joined.csv
seatwise audit --app lucidchart joined.csv --as-of 2026-12-20 --show follow-ups
```

`--period` describes independent activity coverage, not licensing history. Record 3 needs review because both dates are old. Record 4 stays because Lucidspark work is recent. Record 5 lacks Lucidspark evidence. No changes or prices are proposed. Delicensing may require transferring documents and custom shape libraries. Check [automatic grants and upgrades](https://help.lucid.co/hc/en-us/articles/360049426812-Lucid-admin-panel-License-settings) and [SCIM ownership](https://developer.lucid.co/reference/overview-scim) before considering any action. Never disable sign-in to reclaim a license.

### Mural tiered Members

Use `enterprise-tiered` only after confirming [tiered Member pricing](https://support.mural.co/s/article/Murals-evolved-Member-pricing). This is a Seatwise key, not another [Mural edition](https://www.mural.co/pricing). Free, Team+ (`team-plus`), Business, unconfirmed Enterprise and unknown plans allow only keep rules, without pricing. Remove old template change rules and pricing before switching. There is no live reader, native file import or automated conversion.

```sh
seatwise app add mural --plan enterprise-tiered --account studio --recommended --coverage-days 120
seatwise app roster mural --out members.csv
```

Map the **whole company**, not each workspace. Reconcile the [Members report](https://support.mural.co/s/article/Core-reports) with the current company dashboard. Include each active internal member once, by Member ID and email. Verify the license assignment date independently, not account creation or last status change. Repeat the two independently confirmed member counts, company ID, tiered scope and UTC inventory date on every row. Stop for trials, pending assignments, other license types or conflicting counts. Exclude guests and visitors. Protect company and workspace administrators, content owners and services (`company-admin`, `workspace-admin`, `owner`, `service`); use `company-admin` first for overlapping roles.

Example `members.csv` with synthetic evidence:

```csv
email,license,assigned_on,protected,account,user_id,product_scope,snapshot_date,member_status,member_role,trial,pending_invites,full_count,limited_count,activity_through,limited_ready,last_activity,last_full_work
lee@example.com,full,2025-01-01,false,studio,m1,enterprise-tiered,2026-12-20,active,member,false,0,4,1,2026-12-20,true,2026-12-15,2026-07-01
jo@example.com,full,2025-01-01,false,studio,m2,enterprise-tiered,2026-12-20,active,member,false,0,4,1,2026-12-18,true,2026-07-01,2026-06-01
kim@example.com,full,2025-01-01,false,studio,m3,enterprise-tiered,2026-12-20,active,member,false,0,4,1,2026-12-20,false,2026-12-15,2026-12-10
pat@example.com,full,2025-01-01,true,studio,m4,enterprise-tiered,2026-12-20,active,company-admin,false,0,4,1,2026-12-20,false,,
sam@example.com,limited,2025-01-01,false,studio,m5,enterprise-tiered,2026-12-20,active,member,false,0,4,1,2026-12-20,false,,
```

Map **Last Activity Date** across all workspaces to `last_activity`. It can include dashboard use. Supply `last_full_work` independently from verified [Full-only work](https://support.mural.co/s/article/Limited-Member-vs-Full-Member), including facilitation, publishing and creation. A view, login or edit alone doesn't establish a need for Full. For `signals-v1`, supply those two dates in the collector instead. Leave unknown dates blank. The preset checks Full-only use separately; mapping both dates as ordinary signals instead requires both to be stale. Full-only work newer than the reported last activity blocks a downgrade even when both dates are old.

[Reports can lag 24-48 hours](https://support.mural.co/s/article/Get-started-with-Reports). `activity_through` is the last UTC day with **complete** evidence for both signals, not the report generation date. Confirm continuous coverage through `snapshot_date` independently, supplementing missing days, or leave it blank. Set `limited_ready=true` only after checking future duties, ownership, required features, permissions and automatic licensing. Incomplete evidence holds potential downgrades for investigation. Upstream ownership also requires independent [grants](#manual-handoff-and-ownership).

Optional fictional terms for `seatwise.d/mural.toml`, only for a standalone prepaid contract with an explicit platform fee and no cap or additional charge for Limited Members:

```toml
[contract]
currency = "USD"
model = "prepaid"
fixed_monthly_cents = 5000
tiers.full = { monthly_cents = 2000, purchased = 5, minimum = 3 }
tiers.limited = { monthly_cents = 0, unlimited = true }
```

Run `seatwise audit --app mural members.csv --as-of 2026-12-20 --show follow-ups`. Lee is active without recent Full-only work. Jo needs review because coverage ends early. The other three keep their licenses. Monthly cost remains USD 150 including the USD 50 platform fee. At renewal, one existing spare Full license accounts for USD 240 per year and the proposal could free another USD 240. Neither is realized savings.

For approved direct changes, a company admin can [convert to Limited Member](https://support.mural.co/s/article/Upgrade-or-downgrade-Limited-Members-and-Full-Members) under **Manage company > Members**. Permissions remain saved but features may stop working. Never convert to Guest, deactivate, remove app access or change a shared group. For upstream control, verify the authoritative assignment and recheck the effective license after sync.

### Smartsheet paid Members

For the current [seat model](https://help.smartsheet.com/articles/2483245-User-Subscription-Model-System-Admin-overview), use `pro`, `business`, `enterprise` or `advanced-work-management`. A System Admin can [download the Seat type report](https://help.smartsheet.com/articles/2483488-generate-seat-type-report). Don't use the legacy user type report. The file may omit people who never signed in and can lag seat changes by 24 hours. Check the plan, export date and latest activity refresh independently before declaring coverage.

```sh
seatwise app add smartsheet --plan business --account team-1 --recommended --coverage-days 120
seatwise app roster smartsheet --source smartsheet --out members.csv
```

Fill `members.csv` from the complete current paid assignment list. Repeat the [currently assigned Member count](https://help.smartsheet.com/articles/2483246-Manage-users-User-Subscription-Model) from Admin Center on every row. Don't substitute the number purchased or count rows in the delayed report. All three sources (mapped, collector and native) require this count and numeric Smartsheet `UserID` on the listed plans. Use the date the current seat was assigned, not the date the user joined. Protect privileged accounts and people responsible for assets or automations.

```csv
email,license,assigned_on,protected,account,user_id,assigned_members
lee@example.com,member,2025-01-01,false,team-1,101,4
jo@example.com,member,2025-01-01,false,team-1,102,4
kim@example.com,member,2025-01-01,false,team-1,103,4
sam@example.com,member,2025-01-01,false,team-1,104,4
```

Synthetic `seats.csv` with the required [report fields](https://help.smartsheet.com/articles/2483201/User-type-report):

```csv
UserID,Email,User Status,Seat Type,Billing,System Admin,Group Admin,Last Activity (UTC),Last Paid Activity (UTC)
101,lee@example.com,Active,Member,Paid,N,N,2026-12-10T14:00:00Z,2026-12-09T09:15:00Z
102,jo@example.com,Active,Member,Paid,N,N,2026-12-10T15:30:00Z,2026-07-02T07:00:00Z
103,kim@example.com,Active,Member,Paid,N,N,2026-08-10T10:30:00Z,2026-06-02T13:00:00Z
104,sam@example.com,Active,Member,Paid,N,N,2026-05-01T11:00:00Z,
105,pat@example.com,Active,Provisional Member,Converts this cycle,N,N,2026-12-18T09:00:00Z,
```

```sh
seatwise app import smartsheet --format smartsheet --roster members.csv --report seats.csv --as-of 2026-12-20 --period 120 --out usage.csv
seatwise audit --app smartsheet usage.csv --as-of 2026-12-20
```

Both ID and email must match every `Member` billed `Paid`. The CSV doesn't establish plan identity; `account` binds your roster to the profile. Verify the report came from that same plan. If the paid sets differ, refresh the report or use a complete mapped roster with missing dates blank. Don't drop unmatched assignments. Use UTC ISO timestamps (`Z`, `+00:00` or `YYYY-MM-DD HH:MM:SS` in the UTC columns). A missing date stays unknown. Only active users with both admin flags `N` supply dates.

The preset keeps Lee, flags Jo as underutilized (recent general activity but stale paid use), flags Kim as inactive and sends Sam for missing-evidence review. Login and action counts are not substitutes. All four seats remain assigned. Price only `member`, not future provisional conversions, Guests or Contributors. Check [Okta](https://help.smartsheet.com/articles/2482731-configure-Okta-SCIM) or [Entra](https://help.smartsheet.com/articles/2479786-manage-smartsheet-users-through-azure-active-directory) group precedence on Enterprise. Unassigning the application can deactivate the account. Seatwise offers no changes.

### Webex Suite

Use `suite` only for a confirmed, separately billed Webex Suite package. Set `--account` to the exact site label before `.webex.com`. Have a Control Hub administrator [export the full user management CSV](https://help.webex.com/article/e2okky) with site licenses, not a basic user list or a Meetings site administration export. Do not upload the result back to Webex.

```sh
seatwise app add webex --plan suite --account studio --recommended --coverage-days 120
seatwise app roster webex --source webex --out seats.csv
```

Supply the current paid assignments for that site in `seats.csv`. The report identifies users by email, **not immutable ID**. Independently verify each address against the roster's stable `user_id`, particularly after account or email changes. Protect admins and service accounts. Supply the most recent date of relevant paid use across the package, including calling, messaging and hosting. Leave unknown dates blank.

```csv
email,license,assigned_on,protected,account,user_id,last_paid_feature
lee@example.com,suite,2025-01-01,false,studio,u1,2026-12-10
jo@example.com,suite,2025-02-01,false,studio,u2,2026-08-11
kim@example.com,suite,2025-03-01,false,studio,u3,2026-08-12
```

Example `control.csv` using the [documented fields](https://help.webex.com/en-us/article/afv3q8/Control-Hub-user-management-CSV-file-reference):

```csv
User ID/Email (Required),User Status,Last Service Accessed Time,studio - WebEx Suite,other - WebEx Suite
jo@example.com,Active,2026-08-11T17:22:10.064Z,TRUE,FALSE
lee@example.com,Active,2026-08-12T12:00:00Z,TRUE,TRUE
kim@example.com,Pending,,TRUE,FALSE
pat@example.com,Active,2026-12-19T16:00:00Z,FALSE,TRUE
```

```sh
seatwise app import webex --format webex --roster seats.csv --report control.csv --as-of 2026-12-20 --period 120 --out usage.csv
seatwise audit --app webex usage.csv --as-of 2026-12-20
```

Seatwise accepts one `studio - WebEx Suite` or `studio.webex.com - WebEx Suite` column. Its `TRUE` population must match the roster exactly. `FALSE` for this site never adds an assignment, even if another site is enabled. Active accounts supply the UTC service date; missing timestamps and other statuses leave the date unknown. Never substitute the days-since count. The sample keeps Lee, flags Jo for inactivity review and sends Kim for missing-evidence review. Nobody loses access.

`--period` declares independently verified coverage, not a filter on the last-access snapshot. [Service access includes non-interactive token refreshes](https://help.webex.com/en-us/article/pf66vg/Log-and-analyze-user-sign-ins-and-sign-outs). Recent access with stale paid use goes to review, not a keep or an inactivity finding. Check [overlapping license assignments](https://help.webex.com/en-us/article/n3ijtao/) and contracts before pricing multiple sites. [Okta unassignment can deactivate Webex access](https://help.webex.com/en-us/article/nmm9pzdb/Synchronize-Okta-users-into-Control-Hub). No API calls or changes are offered.

### Google Workspace editions

Start with **one paid edition per profile**, not everyone in Directory. `seatwise app plans google-workspace` lists the [Google-Apps SKU](https://developers.google.com/workspace/admin/licensing/v1/how-tos/products) for `business-starter`, `business-standard`, `business-plus`, `enterprise-starter`, `enterprise-standard` and `enterprise-plus`. Verify the commercial agreement independently: some nonprofit subscriptions use the same IDs. Don't count Cloud Identity, Archived User licenses or [AI Expanded Access](#gemini-in-workspace) as base seats.

```sh
seatwise app add google-workspace --name office --plan business-standard --account C123 --recommended --coverage-days 120 --csv office.csv --as-of 2026-12-20
seatwise app check office
seatwise app roster office --source google-workspace --out paid.csv
```

Fill `paid.csv` from an independent assignment inventory. Use the edition key as `license`, the immutable Directory `id` as text, the current primary email and actual assignment date. Repeat the independently confirmed **assigned** count for this SKU, not the number purchased. Include protected people. Mark admins, delegated admins, suspended and archived accounts `true` if listed. Never assume suspension frees a license.

```csv
email,license,assigned_on,protected,account,user_id,licenses_assigned,last_active
lee@example.com,business-standard,2025-01-01,false,C123,101,4,2026-12-18
jo@example.com,business-standard,2025-01-01,false,C123,102,4,2026-08-05
kim@example.com,business-standard,2025-01-01,false,C123,103,4,2026-08-06
sam@example.com,business-standard,2025-01-01,true,C123,104,4,
```

Use `last_active` for the latest verified work across relevant services, not a copy of the login. [Gmail access](https://developers.google.com/workspace/admin/reports/v1/appendix/usage/user/gmail) can include incoming mail, and [Drive ownership metrics](https://developers.google.com/workspace/admin/reports/v1/appendix/usage/user/drive) can reflect someone else's work. Check [report time zones](https://developers.google.com/workspace/admin/reports/reference/rest/v1/userUsageReport/get) and coverage before supplying UTC dates. Leave unknown dates blank.

Have an authorized administrator collect these inputs separately on the same UTC day:

1. Retrieve every [listForProductAndSku](https://developers.google.com/workspace/admin/licensing/reference/rest/v1/licenseAssignments/listForProductAndSku) page for the actual customer, `Google-Apps` and the exact SKU (`1010020028` here). The `apps.licensing` scope is **not read-only**. Never give this credential to Seatwise. If you want Seatwise to perform step 2, use [individual Directory lookups](#complete-a-workspace-edition-with-directory-lookups).
2. For each licensed person, retrieve [Directory users.get](https://developers.google.com/workspace/admin/directory/reference/rest/v1/users/get) by ID using `admin.directory.user.readonly`. Keep only the fields below. [Licensing `userId`](https://developers.google.com/workspace/admin/licensing/reference/rest/v1/licenseAssignments) is a changeable email. Directory `primaryEmail`, Directory `id` and the roster must agree. Exclude unrelated Directory users, not licensed people with missing logins.

Save `office.json` privately. This is a **Seatwise wrapper**, not a raw Google response. Record the request customer and actual export date. Keep nonempty license pages in order. Replace each continuation token with a distinct local label in both `nextPageToken` and the following request's `pageToken`. Omit the first request and final response markers. Don't include credentials, actual tokens or other fields.

```json
{
  "customer_id": "C123", "as_of": "2026-12-20",
  "pages": [
    {"items": [
      {"productId":"Google-Apps","skuId":"1010020028","userId":"jo@example.com"},
      {"productId":"Google-Apps","skuId":"1010020028","userId":"lee@example.com"}
    ], "nextPageToken":"second"},
    {"pageToken":"second", "items": [
      {"productId":"Google-Apps","skuId":"1010020028","userId":"kim@example.com"},
      {"productId":"Google-Apps","skuId":"1010020028","userId":"sam@example.com"}
    ]}
  ],
  "users": [
    {"customerId":"C123","id":"101","primaryEmail":"lee@example.com","isAdmin":false,"isDelegatedAdmin":false,"suspended":false,"archived":false,"lastLoginTime":"2026-08-01T00:00:00Z"},
    {"customerId":"C123","id":"102","primaryEmail":"jo@example.com","isAdmin":false,"isDelegatedAdmin":false,"suspended":false,"archived":false,"lastLoginTime":"2026-08-02T00:00:00Z"},
    {"customerId":"C123","id":"103","primaryEmail":"kim@example.com","isAdmin":false,"isDelegatedAdmin":false,"suspended":false,"archived":false,"lastLoginTime":"2026-12-12T00:00:00Z"},
    {"customerId":"C123","id":"104","primaryEmail":"sam@example.com","isAdmin":false,"isDelegatedAdmin":true,"suspended":false,"archived":false}
  ]
}
```

```sh
seatwise app import office --format google-workspace --roster paid.csv --report office.json --as-of 2026-12-20 --period 120 --out office.csv
seatwise audit --app office office.csv --as-of 2026-12-20 --show follow-ups
```

`--period` declares continuous coverage through the snapshot day for **both** signals, not a filter on the last-login timestamp. A missing or epoch login is unknown. The sample keeps Lee and protected Sam. Jo is inactive by policy. Kim's recent login alone doesn't establish service use. Both need review; neither releases capacity. The import supports only `keep` or `review` on this edition. Other mapped policies remain separate. Check [automatic licensing inherited from organizational units](https://knowledge.workspace.google.com/admin/billing/about-automatic-licensing-for-organizational-units), retention, ownership and dependent services before any manual action. Seatwise checks consistency, not the provenance of the exports, their timestamps or the declared count.

#### Complete a Workspace edition with Directory lookups

[Google warns](https://developers.google.com/workspace/admin/directory/v1/guides/manage-users) that `lastLoginTime` in a bulk user list may be inaccurate. For a paid edition you can explicitly request one [users.get](https://developers.google.com/workspace/admin/directory/reference/rest/v1/users/get) per licensed person instead. Seatwise **sends each immutable roster ID to Google Directory**, not the roster file, emails or Licensing pages. It never calls the Licensing API.

Use today's independently verified `paid.csv` from the edition template above, including the assignment date, protection flag, edition count and `last_active` column. Save today's minimized `licenses.json` with **only** `customer_id`, `as_of` and `pages` from the same wrapper. Omit `users` and `service_events` entirely. Use the complete offline import for supplemental events or more than 1,000 holders. Each input file is limited to 64 MiB.

Replace `YYYY-MM-DD` with today's UTC date and `120` with the actual coverage in days. Never relabel a historical export. Start offline:

```sh
seatwise app fetch office --roster paid.csv --google-licenses licenses.json --period 120 --as-of YYYY-MM-DD --check-only
```

Check the planned request count and confirm your authorization. For a live read, store only an OAuth access token with `admin.directory.user.readonly`. The following fetch uses that token immediately:

```sh
seatwise app login office
seatwise app fetch office --roster paid.csv --google-licenses licenses.json --period 120 --as-of YYYY-MM-DD --out office.csv
seatwise app logout office
```

Alternatively, choose **13**, the profile, then **4**. Choose **7** for the offline check or **8** to review the count and confirm the live read (default **no**). Use `--audit` for totals or `--deliver` for a configured inbox instead of `--out`. A missing user, mismatched ID, customer or primary email, missing protection for a privileged, suspended or archived user, or failed request stops the whole collection. No partial CSV or audit totals are published.

This produces the same native edition CSV as an offline import with matching Directory responses. It qualifies for [combined edition audits](#combine-editions-for-one-google-customer), not `--format api` comparisons. It does not independently check whether the saved license assignments have since changed. `--require-report` is a separate bulk-reader cross-check against a **complete** report; don't combine the two flags. Neither route turns a login into proof of service use.

To [verify `office.csv` offline](#verify-a-saved-import), use `app import office --format google-workspace` with the same roster, date and period, `--report` pointing to an independently retained **complete** snapshot with matching Directory users and no service events, and `--verify office.csv`. The Licensing pages alone cannot reproduce login dates.

#### Add Google Workspace service events

An optional `service_events` array in the same `google-workspace` JSON can confirm recent work. It does **not** replace the independent inventory, license pages, Directory users, login checks or coverage assessment. Keep `last_active` for independently verified service use, including services outside this sample. Leave it blank when unknown. A recent event with a known login can support **Keep** even with that blank. An old event or no event cannot turn a blank into **Inactive**.

An authorized administrator can collect [Reports v1 activities.list](https://developers.google.com/workspace/admin/reports/reference/rest/v1/activities/list) separately with `admin.reports.audit.readonly`. Check edition availability and [reporting delays](https://knowledge.workspace.google.com/admin/reports/data-retention-and-lag-times). Request each application and customer, follow every page, and use explicit UTC ranges of at most 30 days per Gmail request. Don't use daily usage counts as timestamps. This is not a live reader.

Project only these successful, independently verified user actions for the licensed population. Keep one qualifying event per activity ID, using the exact fields below. Exclude failed, delegated, third-party, automated, agent and ambiguous activity **before** projection; don't strip warnings or attribution to make an event qualify. Never include message contents, document names, IPs, meeting IDs, tokens or raw pages. A user actor alone cannot rule out automation.

- [Gmail](https://developers.google.com/workspace/admin/reports/v1/appendix/activity/gmail): first reply (`mail_event_type` 9), not receipt, forwarding or API access.
- [Drive](https://developers.google.com/workspace/admin/reports/v1/appendix/activity/drive): primary `edit` or `create` by the actor, not the owner or a side effect.
- [Meet](https://developers.google.com/workspace/admin/reports/v1/appendix/activity/meet): a positive-duration `call_ended` for the same internal participant by email on `web`, `android` or `ios`. This is participation, not proof of hosting.

For the example above, add this property to a private copy of `office.json` named `office-work.json`:

```json
{
  "service_events": [
    {
      "id":{"applicationName":"gmail","customerId":"C123","time":"2026-12-17T08:00:00Z","uniqueQualifier":"71"},
      "actor":{"profileId":"102","email":"jo@example.com","callerType":"USER"},
      "isAgenticAction":false,
      "events":[{"type":"delivery_type","name":"delivery","parameters":[
        {"name":"event_info","messageValue":{"parameter":[{"name":"mail_event_type","intValue":"9"}]}}
      ]}]
    },
    {
      "id":{"applicationName":"drive","customerId":"C123","time":"2026-12-16T12:05:30.250Z","uniqueQualifier":"72"},
      "actor":{"profileId":"103","email":"kim@example.com","callerType":"USER"},
      "isAgenticAction":false,
      "events":[{"type":"access","name":"edit","parameters":[{"name":"primary_event","boolValue":true}]}]
    },
    {
      "id":{"applicationName":"meet","customerId":"C123","time":"2026-12-19T21:32:00Z","uniqueQualifier":"73"},
      "actor":{"profileId":"101","email":"lee@example.com","callerType":"USER"},
      "isAgenticAction":false,
      "events":[{"type":"call","name":"call_ended","parameters":[
        {"name":"identifier_type","value":"email_address"},
        {"name":"identifier","value":"lee@example.com"},
        {"name":"is_external","boolValue":false},
        {"name":"duration_seconds","intValue":"380"},
        {"name":"device_type","value":"web"}
      ]}]
    }
  ]
}
```

```sh
seatwise app import office --format google-workspace --roster paid.csv --report office-work.json --as-of 2026-12-20 --period 120 --out work.csv
seatwise audit --app office work.csv --as-of 2026-12-20
```

Expect four keeps and no proposals. Each event must match the customer, immutable Directory ID and current primary email, including protected users. Use UTC timestamps with seconds ending in `Z` or whole Unix seconds as strings. Supply only dates on or after assignment and within the last `min(--period, 180)` UTC days including the export day. Seatwise saves the latest UTC date per person and service in `last_gmail_reply`, `last_drive_work` and `last_meet_call`. They use the `last_active` window at audit time. Do not put these fields on the input roster. Missing logins, malformed independent dates and use before assignment still require investigation.

Omit `service_events` to preserve the original output layout. To [compare two collectors](#compare-connector-outputs), use the same layout on both sides (`[]` for no observed events). Changes in service dates count even if the outcome stays the same.

#### Combine editions for one Google customer

If you have [more than one subscription](https://knowledge.workspace.google.com/admin/billing/how-licensing-works), repeat the import for each distinct base SKU using the **exact same customer ID** and a different workspace key. For example, add Enterprise Plus to the Business Standard example above:

```sh
seatwise app add google-workspace --name field --plan enterprise-plus --account C123 --recommended --coverage-days 120 --csv field.csv --as-of 2026-12-20
seatwise app roster field --source google-workspace --out field-paid.csv
```

Complete `field-paid.csv` independently and collect `field.json` for SKU `1010020020`:

```csv
email,license,assigned_on,protected,account,user_id,licenses_assigned,last_active
pat@example.com,enterprise-plus,2025-01-01,false,C123,105,1,2026-12-18
```

```json
{
  "customer_id":"C123","as_of":"2026-12-20",
  "pages":[{"items":[{"productId":"Google-Apps","skuId":"1010020020","userId":"pat@example.com"}]}],
  "users":[{"customerId":"C123","id":"105","primaryEmail":"pat@example.com","isAdmin":false,"isDelegatedAdmin":false,"suspended":false,"archived":false,"lastLoginTime":"2026-12-18T12:00:00Z"}]
}
```

```sh
seatwise app import field --format google-workspace --roster field-paid.csv --report field.json --as-of 2026-12-20 --period 120 --out field.csv
seatwise audit --all --only office,field
```

Expect **five assignments, two reviews, three keeps and no proposals**. Seatwise checks the selected inventories before showing totals. They must be native imports from the same UTC day. A repeated Directory ID **or** normalized primary email stops the audit, even for protected people or missing activity. Reconcile transfers before trying again. A mapped CSV, external collector or Directory-only read cannot establish distinct editions for consolidation. `--only` cannot check omitted profiles.

If pricing is known, configure just the named edition's tier on each profile, without meters, unlimited stock or access-loss terms. For example, at synthetic monthly rates of USD 12 and USD 22 per assignment, the current total is `4 × 12 + 1 × 22 = USD 70`, with no savings from changes. Use a [shared agreement](#shared-commercial-agreements) if both appear on one invoice. Renewal and invoice commands check the declared subscription scopes without reading people's records; they do **not** verify assignment counts or prove the populations are disjoint.

### Gemini in Workspace

Start with the organization's **paid [AI Expanded Access](https://knowledge.workspace.google.com/admin/generative-ai/workspace-with-gemini/ai-expanded-access) assignments**, not everyone who used Gemini. Check the purchase owner, region and Workspace edition: `business-standard`, `business-plus`, `enterprise-standard` or `enterprise-plus`. Use `expanded` for this add-on only. Exclude individual purchases, included features, legacy licenses and Education products. Price the add-on separately, never the base Workspace subscription or shared credits. A change may not reduce the current month's invoice.

```sh
seatwise app add gemini --plan business-standard --account C123 --recommended --coverage-days 120
seatwise app roster gemini --source gemini --out paid.csv
```

Fill the generated roster with the actual customer ID, Google profile IDs as text, primary emails and independent evidence of other qualifying use (for example, higher-limit features outside the audit stream). Leave uncertain dates blank. These are fictional assignments:

```csv
email,license,assigned_on,protected,account,user_id,last_other_ai_use
lee@example.com,expanded,2026-01-01,false,C123,101,2026-09-03
jo@example.com,expanded,2026-02-01,false,C123,102,2026-09-01
kim@example.com,expanded,2026-03-01,false,C123,103,2026-09-02
```

An authorized administrator must independently confirm Reports access, `https://www.googleapis.com/auth/admin.reports.audit.readonly`, reporting lag and full coverage. Save [activities.list](https://developers.google.com/workspace/admin/reports/reference/rest/v1/activities/list) responses for `users/all/applications/gemini_in_workspace_apps` with the customer ID, `eventName=feature_utilization` and exact UTC `startTime` and `endTime`. Include every nonempty page in order, separated by whitespace, with no enclosing array. Follow `nextPageToken` during collection, not in Seatwise. Keep these files private. Seatwise checks page markers but cannot authenticate an export, detect every omitted page or verify the requested range.

Example `events.json` with two pages:

```jsonl
{"kind":"reports#activities","nextPageToken":"example-next","items":[{"id":{"customerId":"C123","applicationName":"gemini_in_workspace_apps","time":"2026-12-18T23:00:00-05:00","uniqueQualifier":"1"},"actor":{"callerType":"USER","profileId":"101","email":"lee@example.com"},"events":[{"type":"ai_usage_event","name":"feature_utilization"}]}]}
{"kind":"reports#activities","items":[{"id":{"customerId":"C123","applicationName":"gemini_in_workspace_apps","time":"2026-09-01T12:15:00Z","uniqueQualifier":"2"},"actor":{"callerType":"USER","profileId":"102","email":"jo@example.com"},"events":[{"type":"ai_usage_event","name":"feature_utilization"}]}]}
```

```sh
seatwise app import gemini --format gemini --roster paid.csv --report events.json --as-of 2026-12-20 --period 120 --out usage.csv
seatwise audit --app gemini usage.csv --as-of 2026-12-20
```

Seatwise keeps Lee's assignment, flags Jo for inactivity review and leaves Kim's missing date unknown. It doesn't propose any changes. Only the latest matching individual [feature event](https://developers.google.com/workspace/admin/reports/v1/appendix/activity/gemini-in-workspace-apps) supplies `last_gemini_activity`. Both ID and email must agree. Unrelated Workspace users add no assignments. Unfinished pagination, duplicate events, ambiguous actors, agent actions and impersonation block import. A completely empty report cannot establish customer identity; use mapped evidence with unknown dates instead.

Use up to 180 completed UTC days starting no earlier than 2025-06-20. Check that data has arrived before declaring coverage. The [Admin console usage summary](https://knowledge.workspace.google.com/admin/generative-ai/review-gemini-usage-in-your-organization) can lag by several days. Neither its 28-day totals nor the legacy Directory last-use column establishes a reliable last event. Even recent Gemini use doesn't establish that someone needs the paid add-on.

### JetBrains named licenses

Use `idea-ultimate` for one JetBrains Account customer with commercial IntelliJ IDEA Ultimate subscriptions (product `II`). This is a Seatwise product key, not a billing plan. Count **every assigned license** for that product across all teams. Confirm one active subscription per person. Stop if the population includes trials, suspended, expired, perpetual-only, server, pooled or key-based licenses. Don't substitute a pack, a team list, unclaimed invitations or the selected rows in a spreadsheet.

```sh
seatwise app add jetbrains --plan idea-ultimate --account 7351 --recommended --coverage-days 120
seatwise app roster jetbrains --source jetbrains-licenses --out named.csv
```

Fill the roster from independent records. Repeat the [customer code](https://sales.jetbrains.com/hc/en-gb/articles/206544829), verified assigned count (`active_seats`) and product code. Use stable person IDs, **not** license IDs, with the current assignment email and UTC assignment date. Resolve aliases and reassignments first. Map organization and team administrators to `admin`, services to `service`, others to `user`. Protect administrators, services and integration owners. `offline_code` means an [offline activation code](https://sales.jetbrains.com/hc/en-gb/articles/39149016986258) was generated, not that it was used. Never include the code.

Supply `last_ide_work` independently: the last verified UTC day this person used paid IDE functionality under this assignment, including offline use. A license contact, login or download doesn't establish work. Leave unverifiable dates blank. Example `named.csv`:

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,product_scope,offline_code,jetbrains_license_id,last_ide_work
kit@example.com,seat,2025-03-01,false,7351,u7,active,user,4,II,false,DEMO-A,2026-09-01
ren@example.com,seat,2025-03-01,false,7351,u2,active,user,4,II,true,DEMO-B,2026-09-02
tay@example.com,seat,2025-03-01,true,7351,u9,active,admin,4,II,false,DEMO-C,
sol@example.com,seat,2025-03-01,false,7351,u3,active,user,4,II,false,DEMO-D,2026-12-17
```

For the optional offline import, have an authorized organization-wide [Viewer](https://sales.jetbrains.com/hc/en-gb/articles/4406854152978) obtain all [Account API v1](https://account.jetbrains.com/api-doc) `GET /api/v1/customer/licenses` pages with the correct `X-Customer-Code`, `productCode=II`, `assigned=true`, no assignee filter and a fixed `perPage` (1-200). Follow pagination outside Seatwise. Verify scope, visibility and snapshot consistency independently. Never supply API credentials, raw headers, activation data or license keys.

Use this **Seatwise wrapper** for the redacted response arrays. Record the actual request scope, export day, page numbers starting at 1 and each `X-Total-Count` as `total_count`. Keep only the shown response fields. Use timestamps with offsets. The subscription must remain valid beyond the export day. Confirm assignment dates and offline flags against the roster; don't invent missing flags. A missing, null or pre-assignment `lastSeenDate` supplies no activity.

```json
{
  "customer_code":"7351","as_of":"2026-12-20","product_code":"II","assigned":true,"per_page":2,
  "pages":[
    {"page":1,"total_count":4,"licenses":[
      {"licenseId":"DEMO-D","product":{"code":"II"},"assignee":{"type":"USER","email":"sol@example.com"},
       "isAvailableToAssign":false,"isSuspended":false,"isTrial":false,
       "subscription":{"isOutdated":false,"validUntilDate":"2027-04-01T00:00:00Z"},
       "lastSeen":{"isOfflineCodeGenerated":false,"lastAssignmentDate":"2025-03-01T12:00:00Z","lastSeenDate":"2026-12-19T08:00:00Z"}},
      {"licenseId":"DEMO-C","product":{"code":"II"},"assignee":{"type":"USER","email":"tay@example.com"},
       "isAvailableToAssign":false,"isSuspended":false,"isTrial":false,
       "subscription":{"isOutdated":false,"validUntilDate":"2027-04-01T00:00:00Z"},
       "lastSeen":{"isOfflineCodeGenerated":false,"lastAssignmentDate":"2025-03-01T12:00:00Z","lastSeenDate":null}}
    ]},
    {"page":2,"total_count":4,"licenses":[
      {"licenseId":"DEMO-B","product":{"code":"II"},"assignee":{"type":"USER","email":"ren@example.com"},
       "isAvailableToAssign":false,"isSuspended":false,"isTrial":false,
       "subscription":{"isOutdated":false,"validUntilDate":"2027-04-01T00:00:00Z"},
       "lastSeen":{"isOfflineCodeGenerated":true,"lastAssignmentDate":"2025-03-01T12:00:00Z","lastSeenDate":"2026-09-02T12:00:00Z"}},
      {"licenseId":"DEMO-A","product":{"code":"II"},"assignee":{"type":"USER","email":"kit@example.com"},
       "isAvailableToAssign":false,"isSuspended":false,"isTrial":false,
       "subscription":{"isOutdated":false,"validUntilDate":"2027-04-01T00:00:00Z"},
       "lastSeen":{"isOfflineCodeGenerated":false,"lastAssignmentDate":"2025-03-01T12:00:00Z","lastSeenDate":"2026-09-01T12:00:00Z"}}
    ]}
  ]
}
```

```sh
seatwise app import jetbrains --format jetbrains-licenses --roster named.csv --report assigned.json --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app jetbrains checked.csv --as-of 2026-12-20 --show follow-ups
```

The import drops license IDs. `--period` is independently confirmed coverage, not an API retention guarantee. The example keeps two assignments and flags two for review. Only Kit has two stale signals without an offline code. Ren needs investigation, not an inactivity label. Recent contact alone with stale work also requires review. [Revocation](https://sales.jetbrains.com/hc/en-gb/articles/207739209) can immediately interrupt access. No license changes or savings estimates are offered.

For mapped CSV, omit `jetbrains_license_id` and include both `last_license_seen` and `last_ide_work`. For `signals-v1`, omit the ID and both dates from the roster and supply the dates through the collector. Other plans allow `keep` only. Replace old JetBrains template change rules and pricing before auditing again.

### JetBrains License Vault Cloud

For one **standalone License Vault Cloud** instance, use **Dashboard > Active users > Export usage statistics** with the **Manage licensing and billing** permission. Select complete days, confirm the UTC boundaries and export after the last day ends. Check that the file covers the whole intended vault and period. It carries no vault ID or proof of completeness. Do not combine vaults or use the JetBrains Account license spreadsheet, IDE Services reports or the denials report.

Choose JetBrains during setup and select usage analysis, use **30** at home, or run:

```sh
seatwise app jetbrains-usage examples/jetbrains.sample.csv \
  --license "All Products Pack" --from 2026-01-10 --through 2026-01-10 --json
```

Use the exact **allocated_license** value, not `user_product`. An All Products Pack license can cover several IDEs. The [fictional sample](../examples/jetbrains.sample.csv) has four matching sessions across three allocation IDs. The two overlapping IDEs on `pool-a` count once. Peak concurrent use was two allocations for 1,800 seconds; total use was 16,200 allocation-seconds (4.5 hours). The separate IntelliJ IDEA license doesn't count toward that pool.

Keep the [usage CSV](https://www.jetbrains.com/help/license-vault-cloud/Reports.html) private. The CLI accepts up to 64 MiB. You can remove every column except `allocation_id`, `allocated_license`, `external_id`, `used_from` and `used_to`. Use stable, nonblank IDs without whitespace or email addresses. An allocation ID must identify the same external user and license throughout, even across machines. Use ISO 8601 timestamps with explicit UTC offsets. Every row must overlap the selected days and have positive duration. Seatwise clips sessions to the requested UTC days and counts an end before a simultaneous start. No matching sessions is an error, not proof of zero demand.

If **any** `used_to` is blank, the product was running at export. Supply the actual export timestamp, for example `--exported-at 2026-01-11T00:30:00Z`. It must cover the entire last UTC day, include all reported stops and not be in the future. Never substitute the current clock or the file modification time. If the export time is unknown, obtain a fresh export.

`jetbrains_usage` v1 reports only the inclusive range and aggregate `usage` for the requested license. Durations round down after summing. No profile, personal records, worklist or financial estimate is created. **This measures concurrent product use, not the peak number of licenses held or needed.** Background IDEs can remain active. Check the allocation dashboard, denials, prepaid versus postpaid stock and [release rules](https://www.jetbrains.com/help/license-vault-cloud/Floating-licensing.html). A license can remain assigned for three days after use without floating licensing. [Floating and postpaid features](https://www.jetbrains.com/help/license-vault-cloud/Plans.html) are separate. Never feed these session peaks into `contracts true-up` as a billing statement.

For [named assignments](#jetbrains-named-licenses), use a separate profile. Never turn these sessions into a roster or assume a missing user is inactive.

### Docker product licenses

In Docker Home, open **Licenses** for one organization and check the **assigned** count for the [Team or Business product](https://docs.docker.com/accounts/organization/manage/manage-licenses/). Count each licensed member once across team, direct and automatic assignments. Do not use organization headcount, analytics totals, AI Governance licenses or purchased seats. [Pending invitations](https://docs.docker.com/accounts/organization/manage/members/) occupy seats but do not consume product licenses. Seatwise does not price this inventory, revoke access or suggest changing an IdP assignment: [SCIM unassignment can deactivate the Docker account](https://docs.docker.com/security/provisioning/scim/).

On Business, an organization or company owner can use **Desktop insights > Export Docker Desktop users** if [Insights](https://docs.docker.com/accounts/organization/insights/) is enabled, sign-in enforced and usage statistics available. Check **Last updated**, not the download date. Data can lag by 24-48 hours. Verify the organization, roster and continuous coverage through that UTC date independently; the CSV does not establish them. The importer caps coverage at 92 days for the three-month view. Do not assume every three-month period covers 90 days.

```sh
seatwise app add docker --plan business --account studio --recommended --coverage-days 90
seatwise app roster docker --source docker --out licenses.csv
```

Fill `licenses.csv` with stable roster IDs, the exact Docker usernames, the independent product count and the latest verified date of other use, including registry and non-Desktop activity. Protect owners, service accounts and special roles. Set `desktop_coverage=false` if continuous reporting is uncertain. Leave missing dates blank.

```csv
email,license,assigned_on,protected,account,user_id,licenses_assigned,desktop_coverage,docker_id,last_other_use
jo@example.com,desktop,2025-01-01,false,studio,u1,4,true,studiojo,2026-02-01
lee@example.com,desktop,2025-01-01,false,studio,u2,4,true,studiolee,2026-03-01
kim@example.com,desktop,2025-01-01,false,studio,u3,4,false,studiokim,2026-03-01
pat@example.com,desktop,2025-01-01,false,studio,u4,4,true,studiopat,2026-12-18
```

Use a private `insights.csv` containing exactly the assigned members. Reconcile unrelated rows separately. If anyone is missing, use the mapped path rather than dropping them. These synthetic values illustrate the accepted subset of the documented columns. Normalize confirmed members to `Member`, dates to UTC `YYYY-MM-DD` and opt-out flags to `true` or `false` if the export differs. Never infer `false` from a blank flag.

```csv
Username,Email,Type,Role,Last Logged-in Date,Last Seen Date,Opted Out Analytics
studiolee,lee@example.com,Member,Member,2026-12-19,2026-03-02,false
studiojo,jo@example.com,Member,Member,2026-01-02,2026-04-10,false
studiokim,kim@example.com,Member,Member,2026-02-03,2026-01-09,true
studiopat,pat@example.com,Member,Member,2026-02-01,2026-02-01,false
```

```sh
seatwise app import docker --format docker --roster licenses.csv --report insights.csv --as-of 2026-12-20 --period 90 --out joined.csv
seatwise audit --app docker joined.csv --as-of 2026-12-20
```

Jo qualifies for inactivity review. Lee's browser sign-in alone does not establish Desktop use, and Kim opted out of analytics. Both require evidence review. Pat has recent independent activity. No changes or savings are proposed.

For `team`, or when Insights cannot cover the population or period, use `--source mapped` or `signals-v1`. Supply `last_desktop`, `last_browser_login` and `last_other_use` separately from trusted evidence. Keep `desktop_coverage=false` for gaps. Other plans allow only `keep`.

### Linear workspace members

For `basic`, `business` and `enterprise`, map one [Members CSV](https://linear.app/docs/exporting-data) per workspace. Use a workspace administrator, or an owner on Enterprise. Do not use an issue export or a team list. This is a mapped or `signals-v1` review, not a native importer. Free and unlisted plans allow only `keep` without pricing.

```sh
seatwise app add linear --plan business --account studio --recommended --coverage-days 120
seatwise app roster linear --out members.csv
```

Independently reconcile the workspace ID, stable user IDs, current assignment dates and [unsuspended paid population](https://linear.app/docs/billing-and-plans). Repeat that total in `active_seats` and its guest subset in `guest_seats` on every row. Include guests at the **same** rate as members. Exclude suspended, departed and pending users. Use `admin` or `member`, plus `guest` and `team-owner` on Business and Enterprise, and `owner` on Enterprise. Map the highest applicable [role](https://linear.app/docs/members-roles). Protect all workspace and team administrators and owners, including inherited team owners. Seatwise requires a protected admin on Basic and Business or a protected owner on Enterprise.

Use the UTC date of the person's last verified contribution, such as a comment they authored, and a separate date for other verified workspace use. An assignee is not necessarily the author. Do not infer individual activity from an issue's update date or from missing logins in the [90-day Enterprise audit log](https://linear.app/docs/audit-log). Leave unavailable dates blank. Never include issue text.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,guest_seats,last_contribution,last_workspace_use
lee@example.com,seat,2025-01-01,true,studio,u1,active,admin,3,1,,
jo@example.com,seat,2025-01-01,false,studio,u2,active,member,3,1,2026-09-01,2026-12-18
kim@example.com,seat,2025-01-01,false,studio,u3,active,guest,3,1,2026-09-01,2026-09-02
```

For this synthetic example, append to `seatwise.d/linear.toml`:

```toml
[contract]
currency = "USD"
model = "per_assignment"
tiers.seat = { monthly_cents = 1200 }
```

Run `seatwise audit --app linear members.csv --as-of 2026-12-20`. One guest needs review, but all three seats still cost USD 36 per month together. Use monthly equivalents for annual agreements. This does not model prorated credits, future invoice adjustments or AI credits. Check [Enterprise SCIM](https://linear.app/docs/scim), team ownership and integrations before any manual decision. Suspension cuts access and can revoke OAuth authorizations. It is never a Seatwise proposal here.

### Cursor team seats

Start with `seatwise app plans cursor`. Cursor's [seat documentation](https://cursor.com/docs/account/teams/members) now describes Grok Build. Confirm the [billing generation](https://cursor.com/docs/account/teams/pricing#legacy-teams-seats) in your own agreement. **Premium alone cannot identify it.**

| Profile plan | Accepted paid `seat_type` | Activity |
|---|---|---|
| `teams-legacy` | `standard`, `premium` | Mapped dates. Only Unpaid Admins count as nonpaid. |
| `teams-x` | `premium`, `super`, `ultra` | Mapped dates. Free members and admins count as nonpaid. |
| `enterprise` | `contract-paid` after checking the agreement | Mapped dates or redacted daily usage JSON |

Use one numeric team ID and one `seat` row per active paid person. Confirm `member_role` independently of the tier. Use `member` or `admin`, protect all admins and reconcile any owner or custom role before mapping. `product_scope=single-human-team` confirms a single team without service accounts or ambiguous roles. Resolve invitations first. Do not include nonpaid users in the roster. Repeat independent counts on each row: `active_seats + nonpaid_members = team_members`. `nonpaid_admins` is a subset of `nonpaid_members`. Account for at least one administrator across both populations.

Use numeric `user_id` values from a trusted independent identity source, such as [organization membership](https://cursor.com/docs/account/organizations/organization-admin-api#list-organization-members) matched to this team. Never infer them from the encoded `user_...` IDs in `GET /teams/members`, or from email alone. Stop if you cannot establish the mapping.

For mapped CSV supply `last_daily_activity` and `last_paid_work`. The latter is the last independently confirmed use of the **paid team entitlement**, not personal activity, sign-in, generated code volume or spend. Use blank dates for unknowns. An active day with stale paid work prompts investigation. Only two known stale dates with sufficient coverage can support an inactive finding. All findings are **keep or review only**. Check pending tier changes, unused capacity, pooled usage and renewal terms separately. Seatwise never prices these seats or requests removal. [Enterprise SCIM](https://cursor.com/docs/account/teams/scim) requires SSO and enablement; unassignment can remove team access.

For a team with [Enterprise Admin API access](https://cursor.com/docs/api), prepare the independent roster **without** `last_daily_activity`. This example uses a 30-day cutoff and 31 completed days ending 2026-12-20:

```sh
seatwise app add cursor --plan enterprise --account 7011 --recommended --days 30 --coverage-days 31
seatwise app roster cursor --source cursor --out team.csv
```

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,nonpaid_members,nonpaid_admins,team_members,pending_invites,product_scope,last_paid_work
lee@example.com,seat,2025-01-01,false,7011,101,active,member,contract-paid,2,1,1,3,0,single-human-team,2026-11-20
jo@example.com,seat,2025-01-01,false,7011,102,active,member,contract-paid,2,1,1,3,0,single-human-team,2026-11-19
```

Collect [daily usage](https://cursor.com/docs/account/teams/admin-api#get-daily-usage-data) separately with authorized team usage read access. **Request both `page` and `pageSize`**; unpaginated results omit inactive members. Verify the team behind the key independently: responses do not identify it. Confirm the hourly aggregates have settled and that the team population and numeric IDs were stable throughout. Never give Seatwise a key or raw usage data.

Wrap redacted responses in `usage.json`. The example shows **only the last one-day window**. Prepend the full preceding 30-day window starting at `1795132800000` and ending at `1797724800000`. The excerpt alone will be rejected.

```json
{
  "team_id": "7011", "day_basis": "UTC", "nonpaid_user_ids": [903],
  "windows": [{"pages": [{
    "period": {"startDate": 1797724800000, "endDate": 1797811200000},
    "pagination": {"page": 1, "pageSize": 1000, "totalUsers": 3, "totalPages": 1,
                   "hasNextPage": false, "hasPreviousPage": false},
    "data": [
      {"userId": 101, "day": "2026-12-20", "date": 1797724800000, "email": "lee@example.com", "isActive": false},
      {"userId": 102, "day": "2026-12-20", "date": 1797724800000, "email": "jo@example.com", "isActive": false},
      {"userId": 903, "day": "2026-12-20", "date": 1797724800000}
    ]
  }]}]
}
```

The importer accepts only consecutive windows of at most 30 days, with inclusive UTC midnight start and exclusive UTC midnight end in epoch milliseconds. These are **Seatwise input requirements**, not assumptions about every vendor export. Verify both bounds and day basis. Keep every page in sequence and exactly one row per person per day, including `false` days. Keep each person on one page per window. Remove all other fields, including email and activity for nonpaid IDs. If the actual export differs, membership changed or there are gaps, use independently verified mapped dates instead. Never invent rows, shift dates or fill missing activity with `false`.

```sh
seatwise app import cursor --format cursor --roster team.csv --report usage.json --period 31 --as-of 2026-12-20 --out joined.csv
seatwise audit --app cursor joined.csv --as-of 2026-12-20
```

Only the most recent `isActive=true` day joins each paid row. No positive day leaves the date blank, not proof of inactivity. In this example, if Lee's only positive day was November 20 and Jo had none, both need review but only Lee counts as inactive. No nonpaid IDs enter the output.

### Airtable paid collaborators

Run `seatwise app plans airtable`. Distinguish self-serve from sales-led Business before setup. Free, unspecified `business` and unknown plans are keep-only. Use one `seat` row per active paid person, with a stable `usr` ID, verified assignment date (not the account creation or join date) and **independent** occupied count `active_seats`. Confirm zero pending invitations, including those outside the admin panel's pending list. Protect owners, administrators and people responsible for critical automations. No pricing, access changes or deactivation. A freed self-serve seat can be reused; it does not reduce the current invoice.

Use mapped dates or `signals-v1` for both signals. `last_content_activity` is the latest qualifying use in the billing scope, not a login. The [Users panel](https://support.airtable.com/articles/5536012687-users-airtable-enterprise-admin-panel) counts actions such as opening a base or viewing an interface, but not loading the home screen or submitting a form. `last_paid_work` must independently show work requiring the paid permission, such as editing a record or, on Team, commenting. Don't substitute a general activity date. Leave unknown dates blank. Recent content activity alone with stale paid work requires review.

**Self-serve:** choose `team` or `business-self-serve` and bind one [workspace ID](https://support.airtable.com/articles/4688931572-finding-airtable-ids) starting with `wsp`. Use only workspaces without Portals. Reconcile [all three permission surfaces](https://support.airtable.com/articles/1636857517-how-airtable-collaborators-impact-billing) for people with access to at least one base or interface. Record the highest confirmed level on each: `none`, `read-only`, `commenter`, `editor`, `creator` (not interfaces), `owner` (workspace only). Include inherited grants. `none` means confirmed absent, not unchecked. At least one workspace owner must be included and protected. **Commenter-only access is billable on Team, not self-serve Business.** Don't use organization-wide activity for a single workspace.

```sh
seatwise app add airtable --name boards --plan team --account wspSample --recommended --coverage-days 180
seatwise app roster boards --out workspace.csv
```

```csv
email,license,assigned_on,protected,account,user_id,member_status,workspace_permission,base_permission,interface_permission,admin,active_seats,pending_invites,product_scope,last_content_activity,last_paid_work
jo@example.com,seat,2025-01-01,true,wspSample,usrJo,active,owner,none,none,false,2,0,workspace-no-portals,,
lee@example.com,seat,2025-01-01,false,wspSample,usrLee,active,read-only,none,commenter,false,2,0,workspace-no-portals,2026-08-31,2026-08-30
```

`seatwise audit --app boards workspace.csv --as-of 2026-12-20` reviews Lee for inactivity and keeps Jo. On self-serve Business the same roster must fail: Lee is not billable.

**Sales-led:** choose `business-sales-led` or `enterprise-scale`. Bind the root enterprise account (`ent`), never a base or [org unit](https://support.airtable.com/articles/3229589304-enterprise-hub-in-airtable). Map the unfiltered active population across the organization. Include every Editor once, including external Editors, using their highest [organization seat](https://support.airtable.com/articles/1046253295-airtable-enterprise-permissions), not base permissions. Use `member_role=admin` for administrators, `owner` for non-admin workspace owners, otherwise `member`. Count both Viewer types in `active_viewers` and Portal Editors separately. Together with Editors they must equal `active_users`. If other licenses, service accounts, agents or unclear terms prevent this reconciliation, stop. Check groups and [IdP sync](https://support.airtable.com/articles/1437991116-managing-users-via-idp-sync) separately; Business does not support group provisioning.

**Optional offline Enterprise Scale import:** for a non-Hub root account, an enterprise admin can supply saved [Get enterprise](https://airtable.com/developers/web/api/get-enterprise) and [Get users by ID or email](https://airtable.com/developers/web/api/get-users-by-id-or-email) responses (`enterprise.account:read` and `enterprise.user:read`). Use the same UTC export date and enterprise account for every request. No token is needed by Seatwise. For mapped input instead, use `--source mapped` and add `last_content_activity` from the Users CSV (UTC).

```sh
seatwise app add airtable --plan enterprise-scale --account entExample --recommended --coverage-days 180
seatwise app roster airtable --source airtable --out editors.csv
```

Fill `editors.csv` independently of the responses:

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,active_viewers,portal_editors,active_users,pending_invites,product_scope,last_paid_work
jo@example.com,seat,2025-01-01,true,entExample,usrJo,active,admin,editor,3,1,1,5,0,organization,
lee@example.com,seat,2025-01-01,false,entExample,usrLee,active,member,editor,3,1,1,5,0,organization,2026-08-30
kim@example.com,seat,2025-01-01,false,entExample,usrKim,active,member,editor,3,1,1,5,0,organization,2026-08-29
```

Prepare `snapshot.json` locally. `as_of`, `enterprise`, `batches` and each batch's request `enterpriseAccountId` are operator-supplied context, not proof of origin. Keep only the response fields shown. Include every enterprise `userIds` entry exactly once across all `users` lists. Preserve `isAgentUser` when returned (absent means false). Never include credentials, names or collaboration details. Keep email, `isAdmin` and `lastActivityTime` only for Editors. If admin status or the license type is unavailable, use independently verified mapped evidence instead.

```json
{
  "as_of":"2026-12-20",
  "enterprise":{"id":"entExample","rootEnterpriseAccountId":"entExample","descendantEnterpriseAccountIds":[],"userIds":["usrJo","usrLee","usrKim","usrSam","usrPat"]},
  "batches":[
    {"enterpriseAccountId":"entExample","users":[
      {"id":"usrLee","email":"lee@example.com","state":"provisioned","licenseType":"editor","isAdmin":false,"isServiceAccount":false,"lastActivityTime":"2026-08-31T10:00:00Z"},
      {"id":"usrSam","state":"provisioned","licenseType":"viewerRestricted","isServiceAccount":false},
      {"id":"usrKim","email":"kim@example.com","state":"provisioned","licenseType":"editor","isAdmin":false,"isServiceAccount":false,"lastActivityTime":"2026-12-15T09:00:00Z"}
    ]},
    {"enterpriseAccountId":"entExample","users":[
      {"id":"usrJo","email":"jo@example.com","state":"provisioned","licenseType":"editor","isAdmin":true,"isServiceAccount":false,"lastActivityTime":null},
      {"id":"usrPat","state":"provisioned","licenseType":"portalEditor","isServiceAccount":false}
    ]}
  ]
}
```

```sh
seatwise app import airtable --format airtable --roster editors.csv --report snapshot.json --as-of 2026-12-20 --period 180 --out joined.csv
seatwise audit --app airtable joined.csv --as-of 2026-12-20
```

Expect three Editors: one protected keep and two reviews. Only Lee is inactive. Kim has recent general activity, not recent confirmed paid work. A null activity timestamp is unknown. The period is your confirmed coverage, not a retention guarantee.

### Postman team seats

Use `team` or `enterprise` for **one team**. Free, Solo and unknown plans are keep-only. Bind the numeric [team ID](https://learning.postman.com/api-docs/api-reference/users/get-authenticated-user), not the organization, workspace or team name. Check [user IDs](https://learning.postman.com/api-docs/api-reference/users/get-team-users) against email addresses independently. Use the current paid assignment date, not the joining date.

Count each active person with an effective [Developer or Super Admin team role](https://learning.postman.com/docs/administration/managing-your-team/team-members/manage-roles/) once, including group grants. Map `member_role` using `+` between distinct roles: `developer`, `admin`, `billing`, `security-manager` and, on Enterprise only, `super-admin`, `community-manager`, `partner-manager`. Protect anyone with a role beyond Developer. Don't translate a workspace role, organization role or undocumented API token into a paid team role.

Repeat the independent counts on each paid `seat` row. `team_members` must equal `active_seats` plus up to two Admin/Billing-only `support_users`. Do not include support users as paid rows. Use `team-members-only` only after ruling out guest, external partner, pending, unclassified and ambiguous assignments. The roster is not a count of billable subscriptions across teams. Check [Auto-Flex and billed seats](https://learning.postman.com/docs/billing/billing/), add-ons, collection owners, integrations, monitors and [SCIM](https://learning.postman.com/docs/administration/scim-provisioning/scim-provisioning-overview/) separately. No pricing, role changes or removals.

Both plans accept mapped dates or `signals-v1`. Supply `last_workspace_activity` and independent `last_team_work` (for example, an attributable collection edit for this team). Use verified UTC days, not monthly totals, automated request counts or the [Team members report](https://learning.postman.com/docs/reports/team-and-organization-reports) "Last active on", which records sign-in. Leave unknown dates blank.

For the optional **offline Enterprise import**, first confirm Organizations is enabled and the collector can see every workspace for this team. [Active users](https://learning.postman.com/docs/reports/reports-overview/) refreshes daily. Verify completed UTC coverage, permissions and any [BYOK gaps](https://learning.postman.com/docs/reports/workspaces-reports/) before using it. If you cannot establish coverage or the day basis, use mapped evidence instead.

```sh
seatwise app add postman --plan enterprise --account 7009 --recommended --coverage-days 180
seatwise app roster postman --source postman --out team.csv
```

Fill the generated `team.csv` without the activity column supplied by Analytics:

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,support_users,team_members,pending_invites,product_scope,last_team_work
jo@example.com,seat,2025-01-01,true,7009,101,active,super-admin,4,1,5,0,team-members-only,
lee@example.com,seat,2025-01-01,false,7009,102,active,developer,4,1,5,0,team-members-only,2026-09-01
kim@example.com,seat,2025-01-01,false,7009,103,active,developer,4,1,5,0,team-members-only,2026-08-30
pat@example.com,seat,2025-01-01,false,7009,104,active,developer,4,1,5,0,team-members-only,2026-08-31
```

Prepare `activity.json` locally. The outer fields are your record of the actual [Analytics request](https://learning.postman.com/api-docs/api-reference/analytics/get-analytics-data), last complete day and time basis, not fields returned by Postman. Use a single `teamId` and all workspaces. Include **every** response page from offset zero, not just the dashboard's top five. Choose `last_30_days` or `last_180_days` to match `--period` and the workspace activity window. A 30-day report cannot demonstrate a 30-day-old event. Never include API keys, request contents or environment data.

```json
{
  "query": {"teamId":"7009","resource":"user","metrics":"active_users","view":"detailed","workspaceType":"all","duration":"last_180_days"},
  "as_of": "2026-12-20",
  "day_basis": "UTC",
  "pages": [
    {"data":{"summary":{
      "pagination":{"offset":0,"limit":100,"total":2,"has_more":false},
      "schema":{"columns":[
        {"name":"user_id","type":"STRING"},
        {"name":"team_joining_date","type":"DATE"},
        {"name":"last_active_ts","type":"TIMESTAMP"}
      ]},
      "rows":[["103","2024-06-01","2026-12-07T10:00:00Z"],["102","2024-06-01","2026-08-18"]]
    }}}
  ]
}
```

```sh
seatwise app import postman --format postman --roster team.csv --report activity.json --as-of 2026-12-20 --period 180 --out joined.csv
seatwise audit --app postman joined.csv --as-of 2026-12-20
```

The importer matches by numeric user ID, not row order. Reconcile unexpected IDs, including any support users in Analytics, before proceeding; don't drop rows to make a page fit. Use mapped evidence if the populations differ. Reported activity must fall within the period. Both dates must respect team membership. The query wrapper cannot prove upstream completeness. The example keeps Jo protected, flags Lee as inactive, and asks for review of Kim's recent activity without recent team work and Pat's missing observation. No license is reclaimed.

### Asana organization seats

Use the [Admin Console](https://asana.com/features/admin-security/admin-console) for **one organization-wide subscription**. Confirm the [workspace](https://developers.asana.com/reference/getworkspace) has `is_organization=true` and use its GID as `--account`. Exclude teams, divisions, mixed plans and ordinary workspaces. The [membership API](https://developers.asana.com/reference/getworkspacemembership) reports `is_active=true` even for unaccepted invitations. Neither this flag nor `created_at` proves paid membership. Confirm zero pending invitations independently before proceeding.

Use `starter`, `advanced`, `enterprise`, `enterprise-compliance` (Enterprise with Compliance Management) or `enterprise-plus`. Personal and unknown plans are keep-only. Use `app roster asana --source mapped` with both `last_login` and `last_org_work`, or supply both via `signals-v1`. Use verified UTC dates only: a successful user login and separately attributable work in this organization, such as a task edit or authored comment. Leave uncertain dates blank. Do not use last activity as a login, a task assignment as work or an empty event stream as evidence of inactivity.

The optional offline login import below is limited to `enterprise-plus` and `enterprise-compliance`. It requires an authorized [service account](https://developers.asana.com/reference/audit-log-api) on the collection side. Seatwise makes no request and needs no credential.

```sh
seatwise app add asana --plan enterprise-plus --account 7003 --recommended --days 60 --coverage-days 80
seatwise app roster asana --source asana --out org.csv
```

Map a `seat` row for each accepted, active paid user with their exact **user** GID (not the membership GID), current paid assignment date and `member`, `admin` or `super-admin` role. Protect all administrators and the [billing owner](https://help.asana.com/s/article/billing), who can also be an administrator. This workflow requires an administrator and exactly one confirmed billing owner on the paid roster. Reconcile four non-overlapping counts with the independently confirmed total of joined users. Only `active_seats` belongs in the roster; do not count purchased but unused capacity. [View only](https://help.asana.com/s/article/view-only) requires an Enterprise edition. Paused licenses can resume on login.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,billing_owner,active_seats,active_guests,active_viewers,paused_seats,joined_users,pending_invites,product_scope,last_org_work
jo@example.com,seat,2025-01-01,true,7003,101,active,super-admin,true,3,2,1,1,7,0,organization,
lee@example.com,seat,2025-01-01,false,7003,102,active,member,false,3,2,1,1,7,0,organization,2026-10-03
kim@example.com,seat,2025-01-01,false,7003,103,active,member,false,3,2,1,1,7,0,organization,2026-10-04
```

For `--format asana`, prepare `logins.json` locally from [Get audit log events](https://developers.asana.com/reference/getauditlogevents), filtered to `user_login_succeeded` for the organization. Record the request GID and inclusive start and exclusive end at UTC midnight. Use at most 90 completed days, beginning no earlier than 2021-10-08. Confirm actual coverage: [90-day rolling retention](https://developers.asana.com/docs/audit-log-events) can truncate the oldest day. At a 90-day cutoff this import cannot demonstrate inactivity.

**Do not pass raw logs.** They can include SAML responses. The wrapper, request offsets and exact field selection below are Seatwise inputs, not a raw export. Keep only direct web, mobile or desktop successes with matching user actor and resource. Stop if attribution is ambiguous, delegated or incomplete. Strip details, names, IP addresses, URLs and all other fields. Replace cursors consistently with distinct local labels. Include each page in order through the first empty `data` page. Stop there even if it returns the same polling cursor.

```json
{
  "workspace_gid":"7003", "start_at":"2026-10-02T00:00:00Z", "end_at":"2026-12-21T00:00:00Z",
  "pages":[
    {"data":[
      {"gid":"701","event_type":"user_login_succeeded","created_at":"2026-10-02T15:00:00Z",
       "actor":{"actor_type":"user","gid":"102","email":"lee@example.com"},
       "resource":{"resource_type":"user","gid":"102"},"context":{"context_type":"web"}},
      {"gid":"702","event_type":"user_login_succeeded","created_at":"2026-12-18T10:00:00Z",
       "actor":{"actor_type":"user","gid":"103","email":"kim@example.com"},
       "resource":{"resource_type":"user","gid":"103"},"context":{"context_type":"mobile"}}
    ],"next_page":{"offset":"page2"}},
    {"offset":"page2","data":[],"next_page":{"offset":"poll"}}
  ]
}
```

```sh
seatwise app import asana --format asana --roster org.csv --report logins.json --as-of 2026-12-20 --period 80 --out joined.csv
seatwise audit --app asana joined.csv --as-of 2026-12-20
```

The latest matching UTC login is retained. Missing logins stay unknown. Users outside the paid roster are ignored only when neither GID nor email matches. Here Jo is protected, Lee meets the inactivity policy and Kim's recent login alone needs investigation. Both unprotected users go to review. No pricing or access changes: check [subscription boundaries and seat blocks](https://help.asana.com/s/article/asana-subscriptions-and-pricing), project responsibilities and upstream ownership separately. [SCIM](https://developers.asana.com/docs/scim) excludes guests from the Users list; deprovisioning removes access.

### ClickUp Workspace members

Use `enterprise` or `max` for one confirmed Workspace. An owner or admin can [export People](https://help.clickup.com/hc/en-us/articles/20498390242583-Export-a-file-of-the-people-in-your-Workspace) and map **Last Active** to `last_active` as a UTC date. The export includes invitees. **Invited By is not the member's ID.** Verify each numeric `user_id`, email, current assignment date and [role](https://help.clickup.com/hc/en-us/articles/25710132309655-Owner-admin-and-member-type-user-roles) independently. Add `last_workspace_work` from other verified activity, such as an authored task update, not just an assignment. Leave uncertain dates blank. Never include task text, shared items or authentication details.

For either plan use a mapped roster or `signals-v1`. Other plans are keep-only. The offline JSON import and optional reader are **Enterprise only**: the [Get User API reference](https://developer.clickup.com/reference/getuser) explicitly names Enterprise. Don't infer API eligibility from the People export or SCIM availability.

```sh
seatwise app add clickup --plan enterprise --account 7001 --recommended --coverage-days 120
seatwise app roster clickup --source clickup --out members.csv
```

Include **all** filled member seats, one joined `owner`, every `admin` and each standard `member`. Protect the owner and admins. Stop if pending invitations, limited members, custom roles or other assignments prevent an exact match. `active_seats` counts filled member seats, not people with recent activity. Record filled guest seats separately as `guest_seats` on every row. Do not include guests as members.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,guest_seats,last_workspace_work
lee@example.com,seat,2025-01-01,true,7001,101,active,owner,3,2,
jo@example.com,seat,2025-01-01,false,7001,102,active,member,3,2,2026-01-01
kim@example.com,seat,2025-01-01,false,7001,103,active,member,3,2,2026-01-01
```

For `--format clickup`, prepare `snapshot.json` locally. Put the [Get Workspace seats](https://developer.clickup.com/reference/getworkspaceseats) response in `seats` and one Get User response per member in `users` (`include_shared=false`). The outer object is a **Seatwise wrapper**, not a vendor response. The responses alone don't prove the Workspace or date. Verify the request paths against the numeric [Workspace ID](https://developer.clickup.com/docs/faq) and supply `team_id` and the UTC snapshot date `as_of`. Do not combine accounts or dates. This synthetic example shows just the relevant fields:

```json
{
  "team_id": "7001",
  "as_of": "2026-12-20",
  "seats": {
    "members": {"filled_members_seats": 3, "total_member_seats": 4, "empty_member_seats": 1},
    "guests": {"filled_guest_seats": 2, "total_guest_seats": 25, "empty_guest_seats": 23}
  },
  "users": [
    {"member":{"user":{"id":103,"email":"kim@example.com","role":3,"date_joined":"1735689600000","last_active":"1797292800000"}}},
    {"member":{"user":{"id":101,"email":"lee@example.com","role":1,"date_joined":"1735689600000","last_active":null}}},
    {"member":{"user":{"id":102,"email":"jo@example.com","role":3,"date_joined":"1735689600000","last_active":"1767225600000"}}}
  ]
}
```

```sh
seatwise app import clickup --format clickup --roster members.csv --report snapshot.json --as-of 2026-12-20 --period 120 --out joined.csv
seatwise audit --app clickup joined.csv --as-of 2026-12-20
```

Both paths read [UTC milliseconds](https://developer.clickup.com/docs/general-time) as strings. Missing, malformed, future or pre-join activity cannot establish inactivity. Independent work dated before the user joined stops collection. Confirm the actual coverage independently; a last-active timestamp doesn't guarantee 120 days of history. Expect two reviews: Jo has stale evidence on both signals, while Kim's recent activity alone doesn't establish Workspace work. The protected owner stays assigned.

To skip assembling the JSON, use today's verified roster in the same format, without `last_active`. Replace `YYYY-MM-DD` with today's UTC date. Use a Workspace-authorized [OAuth access token](https://developer.clickup.com/docs/authentication#oauth-flow) that can read seats and all members, not a personal token or client secret. Obtain it separately and enter it only at the hidden `app login` prompt. Seatwise only sends GET requests; the token itself may grant more access.

```sh
seatwise app fetch clickup --roster members.csv --as-of YYYY-MM-DD --check-only
seatwise app login clickup
seatwise app fetch clickup --roster members.csv --as-of YYYY-MM-DD --audit
seatwise app logout clickup
```

The offline check shows the request count. A live fetch reads `GET /api/v2/team/{team_id}/seats` on `api.clickup.com`, then `GET /api/v2/team/{team_id}/user/{user_id}?include_shared=false` once per roster row and checks seats again. Seatwise limits this path to **1,000 members**. Use the complete offline import for larger Workspaces, never split the roster. A [rate limit](https://developer.clickup.com/docs/rate-limits), mismatched identity or role, or a change in member counts or filled guest seats stops collection without partial output. Stable counts can't detect every membership change. Avoid concurrent edits. To [require a separate snapshot](#require-a-report-during-collection), add `--require-report snapshot.json --period 120` to both fetch commands with the actual same-day snapshot and verified coverage.

No pricing or access changes: [permission controlled guests can require an extra paid member seat](https://help.clickup.com/hc/en-us/articles/6303244318999-Pricing-per-user-role-and-plan) even if it appears empty. Check automations and the authoritative role mapping, including [Okta](https://help.clickup.com/hc/en-us/articles/6305052795287-Okta-SCIM-ClickUp-configuration-guide) or [custom SAML with Entra](https://help.clickup.com/hc/en-us/articles/23249507200791-Custom-SAML-SCIM-configuration-guide).

### Calendly organization seats

Use `professional`, `standard`, `standard-plus`, `teams`, `teams-plus` or `enterprise` for a single paid organization. An owner or admin should [export Active users and Pending users separately](https://calendly.com/help/user-management). Map the data or use `signals-v1`; neither file is a native Seatwise input. Free and unlisted plans allow only `keep` without pricing.

```sh
seatwise app add calendly --plan teams --account studio --recommended --coverage-days 120
seatwise app roster calendly --out active.csv
```

Confirm immutable organization and user IDs and current assignment dates independently. Include one row per active user, including the one `owner` and every `admin`. Normalize [group admins and team managers](https://calendly.com/help/user-roles-and-permissions) to `manager` unless they have a higher role. All three elevated roles require protection. Use `user` otherwise. Protect shared scheduling, routing and integration dependencies. Repeat the independently verified active and pending counts on each row; don't add invitees or pending users as active seats.

Map the last meeting date based on invitee booking only when its UTC meaning is clear. A booking does not establish attendance or host activity. Supply an independent date for actual scheduling work, such as managing event types. A recent booking with stale host work triggers review, not inactivity. Leave missing dates blank. Do not derive dates from days-since fields or 30-day totals that include cancellations. Omit meeting details and personal links.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,pending_invites,last_invitee_booking,last_scheduling_work
lee@example.com,seat,2025-01-01,true,studio,u1,active,owner,3,0,,
jo@example.com,seat,2025-01-01,false,studio,u2,active,user,3,0,2026-12-19,2026-09-02
kim@example.com,seat,2025-01-01,false,studio,u3,active,user,3,0,2026-09-01,2026-09-02
```

For this synthetic example, append to `seatwise.d/calendly.toml`:

```toml
[contract]
currency = "USD"
model = "prepaid"
tiers.seat = { monthly_cents = 1500, purchased = 4 }
```

Run `seatwise audit --app calendly active.csv --as-of 2026-12-20`. Two reviews, one inactive, no changes. Only the unused fourth paid seat contributes to the USD 180 annual renewal opportunity. **Any pending invitation blocks the estimate**: a direct invitation can require a purchase, but [Enterprise SCIM](https://calendly.com/help/scim-user-provisioning-overview) describes taking a seat on acceptance. Check the IdP, SSO and billing records. [Removing a user does not cancel a seat](https://calendly.com/help/how-to-add-or-remove-users-and-seats). A separate free account is not a free organization tier. Managed contracts may require an account manager to change quantities.

### ServiceNow ITSM Fulfiller Users

Use `itsm-fulfiller` only for one instance and one group-allocated [per-user ITSM subscription](https://www.servicenow.com/docs/r/platform-administration/managing-user-subscriptions-v2.html) with the **Fulfiller User** meter. This is a meter, not an edition. Don't combine it with Requesters, Business Stakeholders, other products or [other meter types](https://www.servicenow.com/docs/r/platform-administration/types-subscription-v2.html). Automatic allocation and mixed populations are outside this mapping. Use `keep` only for an unknown plan.

```sh
seatwise app add servicenow --name helpdesk --plan itsm-fulfiller --account desk42 --recommended --coverage-days 120
seatwise app roster helpdesk --out fulfillers.csv
```

Use a non-secret label for this instance and subscription. In [Subscription Management](https://www.servicenow.com/docs/r/australia/platform-administration/subscription-details-v2.html), reconcile the complete **Subscribed users** list against the measured roles, including direct, inherited and custom roles. Wait for the [daily allocation refresh](https://www.servicenow.com/docs/r/platform-administration/allocate-subscriptions-v2.html) after any changes. Only confirm `allocation_current` and `measured_roles_checked` if the lists agree. If any grant or allocation is unresolved, stop rather than omitting the user.

Supply one row per active named human Fulfiller, even if several groups grant access. Repeat the independently verified distinct subscriber count (`active_seats`) and positive subscription purchase count (`purchased_seats`), not the sum of group sizes. Map `user_id` to the user's [sys_id](https://www.servicenow.com/docs/r/platform-administration/c_UniqueRecordIdentifier.html) as 32 lowercase hex digits, not a login name or group ID. Separately confirm a nonempty ServiceNow User ID and no Web service access only flag. Supply the current allocation date and UTC snapshot date even on protected rows. Map administrators to `fulfiller-admin`. Protect them, integration owners and anyone responsible for a queue, service, on-call rotation or other active duty.

Verify the last successful human instance login and the last independent human action requiring ITSM Fulfiller rights, such as resolving another user's incident. Exclude self-service requests, automated updates and activity in other products from `last_fulfiller_work`. Use the shorter verified continuous coverage of the two signals. Leave unknown dates blank. A login at least 365 days old calls for rechecking the active subscriber list, not a longer inactivity estimate. This is separate from the configurable Seatwise policy. Use a mapped CSV or [external collector](#external-activity-collectors), not raw user records or ticket contents.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,allocation,allocation_current,has_user_id,web_service_only,measured_roles_checked,integration_owner,active_responsibilities,active_seats,purchased_seats,activity_through,last_login,last_fulfiller_work
admin@example.com,seat,2025-01-01,true,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1,2026-12-20,itsm-fulfiller,active,fulfiller-admin,group,true,true,false,true,true,false,7,5,2026-12-20,2026-12-11,
duty@example.com,seat,2025-01-01,true,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,true,7,5,2026-12-20,2026-09-04,2026-09-03
support@example.com,seat,2025-01-01,false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,false,7,5,2026-12-20,2026-12-18,2026-12-17
quiet@example.com,seat,2025-01-01,false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,false,7,5,2026-12-20,2026-09-02,2026-09-01
signin@example.com,seat,2025-01-01,false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,false,7,5,2026-12-20,2026-12-15,2026-09-01
partial@example.com,seat,2025-01-01,false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,false,7,5,2026-12-19,2026-09-05,2026-09-03
unknown@example.com,seat,2025-01-01,false,desk42,aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa7,2026-12-20,itsm-fulfiller,active,fulfiller,group,true,true,false,true,false,false,7,5,2026-12-20,2026-12-16,
```

Run `seatwise audit --app helpdesk fulfillers.csv --as-of 2026-12-20 --show follow-ups`. Seven allocated against five purchased means two over-allocated at capture. Of four reviews only one is inactive by policy. This is not a compliance ruling, a bill or evidence that removing a group would free a license. Seatwise does not price this subscription, propose changes or modify access.

### Freshdesk full-time agents

Use `growth`, `pro` or `enterprise` for **current standalone Freshdesk**. This is a mapped CSV or [external collector](#external-activity-collectors) workflow, not a raw report parser or API reader. Other editions, including Omni and legacy plans, have no preset or pricing; use `keep` only.

```sh
seatwise app add freshdesk --plan pro --account help --recommended --coverage-days 120
seatwise app roster freshdesk --out agents.csv
```

In **Admin > Agents**, [export active agents](https://support.freshdesk.com/support/solutions/articles/37591-add-support-agents). Independently reconcile all assigned **full-time support** seats for that helpdesk, including protected agents. Put that count, not purchased capacity, in `full_time_used` on every row. Verify immutable `user_id`, email and current assignment date separately. Map ordinary support staff to `agent`, [administrators, supervisors and privileged roles](https://support.freshdesk.com/support/solutions/articles/96909-manage-agent-roles) to `privileged` and paid agents used for automation to `integration`. The latter two require `protected=true`. Stop if the roster or role is uncertain.

Exclude collaborators, deactivated users, [service accounts](https://support.freshdesk.com/support/solutions/articles/50000014480-service-accounts) and [occasional agents](https://support.freshdesk.com/support/solutions/articles/37602-understand-full-time-vs-occasional-agents). Occasional agents can consume day passes, but email replies can happen without a pass. Never infer inactivity or a free downgrade from pass history.

Supply verified UTC dates for the last reply (including email) or public/private note **authored** by the agent, and other independent work such as an article update or voice interaction. On Pro and Enterprise, [Agent Performance](https://support.freshdesk.com/support/solutions/articles/50000000024-agent-performance-report-in-analytics) can help identify contributions. On Growth use independent records. Ticket assignment, resolution attributed to the current assignee and period totals are not dated evidence of the agent's work. Leave unknown dates blank. Never copy ticket contents or credentials.

```csv
email,license,assigned_on,protected,account,user_id,agent_status,agent_role,full_time_used,last_reply_or_note,last_other_work
lee@example.com,full-time,2025-01-01,false,help,u1,active,agent,4,2026-02-11,2026-01-12
jo@example.com,full-time,2025-01-01,false,help,u2,active,agent,4,2026-12-19,2026-03-01
pat@example.com,full-time,2025-01-01,true,help,u3,active,privileged,4,,
kim@example.com,full-time,2025-01-01,false,help,u4,active,agent,4,,2026-03-01
```

Optionally append this synthetic example to `seatwise.d/freshdesk.toml` for a separately priced full-time seat pool. Use the **purchased** quantity from **Plans and Billing**. Do not include day passes, metered charges or add-ons.

```toml
[contract]
currency = "USD"
model = "prepaid"
tiers.full-time = { purchased = 5, monthly_cents = 2000 }
```

Run `seatwise audit --app freshdesk agents.csv --as-of 2026-12-20`. Expect two keeps and two reviews (one inactive, one missing evidence). All four assignments remain. Only the already unused fifth seat contributes to the USD 240 annual renewal opportunity. No current invoice reduction or worklist results. [Deactivation](https://support.freshdesk.com/support/solutions/articles/50000008338-deactivate-or-delete-support-agents) can unassign tickets and delete schedules without reducing the subscription. Check automations, add-ons, billing and upstream ownership separately.

### Docusign eSignature senders

Use one `standard` or `business-pro` eSignature account, not CLM or an organization-wide export. Other plans allow `keep` only. **DS Viewer is not a free tier.** Each user needs a [subscription seat](https://support.docusign.com/s/articles/FAQ-Seats-and-Users-eSignature?language=en_US). [Closing a user](https://support.docusign.com/s/articles/What-Happens-to-a-Users-Data-Once-the-User-is-Closed?language=en_US) removes access and can delete scheduled reports without reducing the subscription. Check outstanding envelopes, templates, integrations and the [account's SCIM connector](https://support.docusign.com/s/document-item?language=en_US&bundleId=rrf1583359212854&topicId=xuw1746566890048.html). Seatwise offers reviews only. Reconcile renewal terms, [envelope allowances and overages](https://support.docusign.com/s/articles/FAQ-Docusign-overage-charges?language=en_US) separately.

```sh
seatwise app add docusign --plan standard --account aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa --recommended --coverage-days 120
seatwise app roster docusign --source docusign --out assignments.csv
```

In **Admin > Users**, verify every active user and the separate total (`active_seats`). Compare with `purchased_seats` in **Plan and Billing**. This workflow requires enough purchased seats, at most 50, with no pending invitations. Repeat both counts, the plan and the lowercase [API account GUID](https://developers.docusign.com/docs/esign-rest-api/reference/accounts/accounts/get/) on every row. Use lowercase user GUIDs, current emails and current assignment dates. Map only the [standard permission profiles](https://developers.docusign.com/docs/admin-api/admin101/concepts/permission-profiles/): DS Admin (`admin`), DS Sender (`sender`) and DS Viewer (`viewer`). Protect all admins, viewers, integration owners, service accounts and delegated administrators. Don't use a custom permission profile as a proxy for Sender.

Supply `last_other_work` independently: the last verified UTC date of other work by that person in this account, including template use, signing or viewing. A recipient completing an envelope is not work by the sender. Leave unknown dates blank. Example `assignments.csv`:

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,integration_owner,active_seats,purchased_seats,pending_invites,product_scope,last_other_work
ops@example.com,seat,2025-01-01,true,aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa,11111111-1111-4111-8111-111111111111,active,admin,true,5,6,0,standard,2026-12-18
jo@example.com,seat,2025-01-01,false,aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa,22222222-2222-4222-8222-222222222222,active,sender,false,5,6,0,standard,2026-09-02
lee@example.com,seat,2025-01-01,false,aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa,33333333-3333-4333-8333-333333333333,active,sender,false,5,6,0,standard,2026-12-19
sam@example.com,seat,2025-01-01,false,aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa,44444444-4444-4444-8444-444444444444,active,sender,false,5,6,0,standard,2026-09-02
pat@example.com,seat,2025-01-01,true,aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa,55555555-5555-4555-8555-555555555555,active,viewer,false,5,6,0,standard,2026-12-18
```

An administrator with report access should use the [User Activity Report](https://support.docusign.com/s/document-item?language=en_US&bundleId=cnu1642812012214&topicId=gow1581636888152.html) for all senders, adding **Sender User ID** and **User Status**. Independently verify account, filters, freshness, time zone and inclusive period of completed UTC days through the roster date. The six fields do not authenticate the account or range. Keep only these columns in `activity.csv`; never include envelope or recipient details. Use verified UTC dates (`YYYY-MM-DD`) or timestamps ending in `Z` or `+00:00`. Don't assume a local date is UTC.

```csv
Sender User ID,Email,User Status,Templates Created,Envelopes Sent,Last Envelope Sent
11111111-1111-4111-8111-111111111111,ops@example.com,Active,0,1,2026-12-15T12:00:00Z
22222222-2222-4222-8222-222222222222,jo@example.com,Active,0,2,2026-09-01T13:00:00Z
33333333-3333-4333-8333-333333333333,lee@example.com,Active,1,1,2026-09-03T10:00:00Z
44444444-4444-4444-8444-444444444444,sam@example.com,Active,0,0,
55555555-5555-4555-8555-555555555555,pat@example.com,Active,0,0,
```

Require exactly one matching Active row per assignment, including protected users. A positive send count requires a last send inside the period. Zero with no date means unknown, not inactivity. Creating a template during the period contradicts a `last_other_work` date before the period; a count cannot fill in a missing date. If the report omits anyone, includes an older send outside the range or cannot be verified, don't invent rows. Use a mapped roster with `last_envelope_sent` and `last_other_work` or supply both dates through `signals-v1`.

```sh
seatwise app import docusign --format docusign --roster assignments.csv --report activity.csv --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app docusign checked.csv --as-of 2026-12-20 --show follow-ups
```

Expect two protected keeps and three reviews. Only record 3 is inactive. Record 4 has recent other work but no recent send. Record 5 has no verified send date. None releases a seat.

### Slack Enterprise+ member activity

Use `enterprise-plus` for **one organization**, not a workspace or the legacy `enterprise` profile. [Slack counts reading or sending a message](https://slack.com/help/articles/360057638533-Understand-the-data-in-your-Slack-analytics-dashboard) in a channel or DM as activity. A quiet reader can be active with zero posts. Neither access logs nor a billing flag establish that. This review never calculates Fair Billing credits, prices a negotiated contract or changes access.

```sh
seatwise app add slack --name org-chat --plan enterprise-plus --account E77 --recommended --days 30 --coverage-days 90
seatwise app roster org-chat --source slack-activity --out members.csv
```

Verify the full-member population against the contract and admin directory independently. Count each active, paid full member once across workspaces. Include the protected organization `primary-owner` (exactly one), every `owner`, `admin` and `member`. Protect workspace administrators, service accounts and integration owners too, even if their organization role is `member`. Exclude guests, Frontline accounts, invitations, bots, external and deactivated users. If the counts or licensing scope cannot be reconciled, stop. The API does not identify paid seats.

Use the current assignment day, not the account creation day. Confirm coverage through the snapshot. Supply `last_other_use` for independently dated human work outside message reads and posts, such as joining a huddle. Leave unknown dates blank. Never substitute sign-ins, automated traffic or a fabricated date. Synthetic `members.csv`:

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,activity_through,last_other_use
kim@example.com,seat,2025-01-01,true,E77,U71,2026-12-20,enterprise-plus,active,primary-owner,true,4,2026-12-20,
ren@example.com,seat,2025-01-01,false,E77,U72,2026-12-20,enterprise-plus,active,member,false,4,2026-12-20,
jo@example.com,seat,2025-01-01,false,E77,U73,2026-12-20,enterprise-plus,active,member,false,4,2026-12-20,2026-11-10
lee@example.com,seat,2025-01-01,false,E77,W74,2026-12-20,enterprise-plus,active,member,false,4,2026-12-20,2026-11-10
```

For offline import, minimize all pages of [member metadata](https://docs.slack.dev/reference/methods/admin.analytics.members.metadata/) and [member activity](https://docs.slack.dev/reference/methods/admin.analytics.members.activity/) to the fields below. Use an authorized organization user token with `admin.analytics:read`. For both methods omit `team_id`, searches and individual IDs; use `member_types=regular_members,org_owners,org_admins,workspace_owners,workspace_admins`. Set activity `date` and metadata `include_deactivated_since` to the latest completed UTC reporting day. Verify the organization and date independently. Preserve each request cursor starting at `""` and each response's `next_cursor`; omit `response_metadata` on completion. Page boundaries need not match. Do not include tokens, profile details, workspace names or message content.

Synthetic `members.json` (a local envelope, not a raw Slack response):

```json
{
  "enterprise_id":"E77","as_of":"2026-12-20",
  "metadata":[
    {"cursor":"","ok":true,"total_count":4,"members":[
      {"user_id":"U71","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"email":"kim@example.com"},
      {"user_id":"U72","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"email":"ren@example.com"}
    ],"response_metadata":{"next_cursor":"more"}},
    {"cursor":"more","ok":true,"total_count":4,"members":[
      {"user_id":"U73","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"email":"jo@example.com"},
      {"user_id":"W74","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"email":"lee@example.com"}
    ]}
  ],
  "activity":[
    {"cursor":"","ok":true,"date":"2026-12-20","available_date_range":{"start_date":"2026-09-22","end_date":"2026-12-20"},"total_count":4,"members":[
      {"user_id":"U71","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"account_type":"member","is_restricted":false,"is_ultra_restricted":false,"is_primary_owner":true,"is_owner":true,"is_admin":true,"active_day_count":1,"message_count":2,"date_last_active":1797724800},
      {"user_id":"U72","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"account_type":"member","is_restricted":false,"is_ultra_restricted":false,"is_primary_owner":false,"is_owner":false,"is_admin":false,"active_day_count":1,"message_count":0,"date_last_active":1797724800},
      {"user_id":"U73","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"account_type":"member","is_restricted":false,"is_ultra_restricted":false,"is_primary_owner":false,"is_owner":false,"is_admin":false,"active_day_count":0,"message_count":0,"date_last_active":1795132800},
      {"user_id":"W74","team_id":"E77","enterprise_id":"E77","date_created":1600000000,"account_type":"member","is_restricted":false,"is_ultra_restricted":false,"is_primary_owner":false,"is_owner":false,"is_admin":false,"active_day_count":0,"message_count":0}
    ]}
  ]
}
```

```sh
seatwise app import org-chat --format slack-activity --roster members.csv --report members.json --as-of 2026-12-20 --period 90 --out checked-members.csv
seatwise audit --app org-chat checked-members.csv --as-of 2026-12-20 --show follow-ups
```

`--period 90` is the inclusive limit on Slack's **Last active** field, not 90 daily observations. The snapshot must be the latest day in its available range and the range must cover at least those 90 days. A daily `active_day_count` of 1 establishes use that day. A zero by itself establishes nothing about earlier days. An omitted or pre-assignment last-use date cannot establish inactivity. At the default 90-day cutoff this source can only confirm recent use or leave it unknown. For longer histories, supply independently mapped dates. Use shorter windows only when justified by your policy.

Recent verified use on either signal can justify keeping a seat even if the other date is blank. An inactive finding requires both dates and sufficient coverage. Expect two keeps and two reviews. Record 4 last read or posted on November 20, just outside the 30-day window, with no newer other use. Record 5 has no known read or post date. Only record 4 is classified inactive. Neither is a proposed change.

**Optional experimental reader:** use the same roster layout for yesterday UTC, updating the snapshot, assignment and coverage evidence. Replace `YYYY-MM-DD` with yesterday's date.

```sh
seatwise app fetch org-chat --roster members.csv --as-of YYYY-MM-DD --check-only
seatwise app login org-chat
seatwise app fetch org-chat --roster members.csv --as-of YYYY-MM-DD --out latest.csv
seatwise audit --app org-chat latest.csv --as-of YYYY-MM-DD
seatwise app logout org-chat
```

Only an explicit fetch with `--out` contacts Slack. It checks [token scope](https://docs.slack.dev/reference/methods/auth.test/), then retrieves one snapshot using the two methods above, up to 100 pages of 500 members per method. Slack returns additional profile fields and usage counters; the reader discards them. It sends no roster, never requests conversations, and appends only source markers and `last_read_or_post`. Hidden emails, a changed population, unexpected roles, stale data, missing pages, conflicting timestamps and rate limits stop the read without saving partial results. Confirm the actual token scope, plan and terms separately.

### Slack Fair Billing

Choose `pro-fair` or `business-plus-fair` only for a single Pro or Business+ workspace bought on Slack's website by card or self-service invoice. These are Seatwise policy keys, not new Slack editions. Keep `pro` or `business-plus` for custom rules. Don't apply this review to negotiated agreements or Enterprise.

Under [Fair Billing](https://slack.com/help/articles/218915077-Slacks-Fair-Billing-Policy), more than 28 days without Slack use can trigger automatic prorated account credits. They aren't cash refunds. Resuming use can trigger a new charge. Even with no eligible members, a paid workspace has a one-member minimum. Seatwise's configurable inactivity window is **not** Slack's billing calculation. The review never forecasts savings, converts guests or deactivates members.

```sh
seatwise app add slack --name chat --plan pro-fair --account T77 --recommended --coverage-days 120
seatwise app roster chat --source slack-billing --out chat.csv
```

Reconcile `active_seats` against all joined, enabled [paid roles](https://slack.com/help/articles/360018112273-Types-of-roles-in-Slack) on that date, **including people currently ineligible for billing**. Use `member_status=active` for enabled membership, not usage. Protect the single `primary-owner`, every `owner` and `admin`, service accounts and integration owners. Include full members and multi-channel guests. Exclude single-channel guests, bots, pending invitations, external Slack Connect users and deactivated accounts. Verify the exact workspace, user IDs, emails, roles and assignment dates independently. `billable_members` is the separate confirmed count of `billing_active=true` flags, not the invoice quantity.

Synthetic `chat.csv`:

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,billing_active,billable_members,activity_through,last_access,last_active
kim@example.com,seat,2025-01-01,true,T77,U71,2026-12-20,pro-fair,active,primary-owner,true,5,true,4,2026-12-20,,
ren@example.com,seat,2025-01-01,false,T77,U72,2026-12-20,pro-fair,active,member,false,5,true,4,2026-12-20,2026-09-02,2026-09-01
jo@example.com,seat,2025-01-01,false,T77,U73,2026-12-20,pro-fair,active,member,false,5,false,4,2026-12-20,2026-09-02,2026-09-01
lee@example.com,seat,2025-01-01,false,T77,U74,2026-12-20,pro-fair,active,multi-channel-guest,false,5,true,4,2026-12-20,2026-12-18,2026-09-01
kit@example.com,seat,2025-01-01,false,T77,U75,2026-12-20,pro-fair,active,member,false,5,true,4,2026-12-20,2026-12-18,2026-12-17
```

Confirm `activity_through` and continuous coverage. Map `last_active` from verified human use, including reading where evidenced, independently of `last_access`. Leave missing dates blank. You can audit this mapped CSV directly, use `signals-v1` for both dates or `app fetch` for access logs alone. The optional reader never requests billing information.

For a separate offline check, prepare `billing.json` from **all** [team.billableInfo](https://docs.slack.dev/reference/methods/team.billableInfo/) pages, without the `user` filter. An authorized collector needs a workspace user token with `admin`; never include it here. Verify the [token workspace](https://docs.slack.dev/reference/methods/auth.test/) independently. The response lacks workspace, export date and roles. Record `team_id`, UTC `as_of`, confirmation `all_users` and the IDs returned outside the paid-role roster in `excluded_user_ids`. Check exclusions individually; all must report false. Record each request cursor, beginning with `""`. Follow [pagination](https://docs.slack.dev/apis/web-api/pagination/) even on short pages. Record `next_cursor` as `""` only at confirmed completion, including a terminal missing or null cursor. This local envelope is an operator declaration, not proof of collection.

```json
{"team_id":"T77","as_of":"2026-12-20","all_users":true,"excluded_user_ids":["U76"],"pages":[
  {"cursor":"","ok":true,"billable_info":{"U71":{"billing_active":true},"U73":{"billing_active":false},"U74":{"billing_active":true}},"response_metadata":{"next_cursor":"more"}},
  {"cursor":"more","ok":true,"billable_info":{"U72":{"billing_active":true},"U75":{"billing_active":true},"U76":{"billing_active":false}},"response_metadata":{"next_cursor":""}}
]}
```

```sh
seatwise app import chat --format slack-billing --roster chat.csv --report billing.json --as-of 2026-12-20 --period 120 --out checked-chat.csv
seatwise audit --app chat checked-chat.csv --as-of 2026-12-20 --show follow-ups
```

`--period` describes the roster's activity coverage. Billing flags are periodic, not real-time. Expect four eligible members across five assignments. Record 3 needs investigation for stale work despite eligibility. Record 4 also has stale work but was already reported ineligible. Record 5 has recent access only, possibly API traffic. Only records 3 and 5 appear in follow-ups.

### Gong Foundation seats

Choose `foundation` only if the contract lists [Gong Foundation and separate applications](https://help.gong.io/docs/plans-and-seats). Older bundled plans use custom rules, not this preset. For one company, have a tech admin check **Team members** without a workspace filter. Confirm the seat assignments and the Foundation totals in the side panel independently of the [team list export](https://help.gong.io/docs/manage-team-members-in-bulk). Neither an active account nor activity in Stats establishes a paid seat.

```sh
seatwise app add gong --name calls --plan foundation --account us-12345 --recommended --coverage-days 120
seatwise app roster calls --source mapped --out foundation.csv
```

Bind the same verified company label and snapshot date on every row. Include one row per active Foundation holder, with their exact numeric Gong user ID. Map tech and business administrators to `admin`, automation to `service` and ordinary people to `user`. Protect administrators, services and integration owners. Use this workflow only when all active members are either Foundation holders or unseated Collaborators. Check `active_seats` against contracted `purchased_seats`. Add the separate free `collaborators` count to `active_seats` to reconcile `team_members`. Never add a row for a Collaborator or a second row for an additional application.

Synthetic `foundation.csv`:

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,application_seat,active_seats,purchased_seats,collaborators,team_members,activity_through,last_gong_activity,last_active
kim@example.com,seat,2025-01-01,true,us-12345,401,2026-12-20,foundation,active,admin,true,false,5,6,2,7,2026-12-20,,
ren@example.com,seat,2025-01-01,false,us-12345,402,2026-12-20,foundation,active,user,false,false,5,6,2,7,2026-12-20,2026-09-02,2026-09-03
jo@example.com,seat,2025-01-01,false,us-12345,403,2026-12-20,foundation,active,user,false,false,5,6,2,7,2026-12-20,2026-09-02,2026-12-17
lee@example.com,seat,2025-01-01,false,us-12345,404,2026-12-20,foundation,active,user,false,true,5,6,2,7,2026-12-20,2026-09-02,2026-09-03
kit@example.com,seat,2025-01-01,false,us-12345,405,2026-12-20,foundation,active,user,false,false,5,6,2,7,2026-12-19,2026-09-02,2026-09-03
```

Set `application_seat=true` for anyone with a separate application such as Engage or Forecast. Verify continuous coverage through `activity_through`. Supply dated call work in `last_gong_activity` and independent non-call work in `last_active`. Leave unknown dates blank. Alternatively, use `signals-v1` for both dates or the [optional Stats reader](#gong-daily-call-activity) for call work only. Offline profiles don't require an API-enabled company or the reader's 118-day limit.

```sh
seatwise audit --app calls foundation.csv --as-of 2026-12-20 --show follow-ups
```

Expect five assignments and two keeps. Only record 3 is inactive by policy. Records 5 and 6 need application-seat and coverage checks respectively. There are no proposals or savings estimates: bundled renewal allowances and later purchases can have different costs.

An unseated Collaborator retains limited access. Removing the IdP app assignment instead [deactivates the account and stops data capture](https://help.gong.io/docs/set-up-team-member-provisioning). Check the [highest-priority provisioning assignment](https://help.gong.io/docs/manage-provisioning-assignments), recording obligations and all workspaces. Automatic updates can affect everyone on the assignment.

### Adobe Creative Cloud

Review one [Creative Cloud Pro for teams](https://www.adobe.com/creativecloud/business/teams/plans.html) product (`teams-pro`) or one [Enterprise named-user](https://helpx.adobe.com/business/enterprise/licensing/licensing-types/named-user-licensing.html) suite (`enterprise-named`). Don't combine products or include shared devices, single apps, trials, invitations or unassigned accounts. Other plans allow `keep` only. There is no live reader, pricing or change workflow.

```sh
seatwise app add adobe-creative-cloud --name studio --plan enterprise-named --account org42 --workspace suite42 --recommended --coverage-days 120
seatwise app roster studio --out creative.csv
```

Use a stable organization label for `account` and a distinct local product key for `--workspace` (`product_key` on every row). In guided setup the workspace defaults to the profile key. Verify the organization, product, assigned and purchased quantities in [Admin Console](https://experienceleague.adobe.com/en/docs/support-resources/adobe-support-tools-guide/adobe-admin-console/admin-console-overview). Map one row per active named user, with a stable non-email ID. Include protected users in `active_seats`, the independently counted number of people. Map privileged and contract owners to `admin`. Protect admins, `service` users and all integration owners.

- **Enterprise:** List each [product profile](https://helpx.adobe.com/business/enterprise/licensing/licensing-overview/product-profiles-and-license-assignment.html) granting this product once per person. Use distinct lowercase local keys joined by `+`. Direct and group paths into the same profile count once. Two profiles can consume two licenses and enable different services. Count API credential allocations separately from the Users tab; never include credentials or their identifiers.
- **Teams:** Set `product_profiles` to `teams` for every user. This case covers one allocation per person and zero API allocations only.

Repeat the independent totals on every row. User allocations plus `api_allocations` must match `used_licenses`. Resolve over-allocation or incomplete counts before auditing. A current assignment report, activation or sign-in is not evidence of creative work.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,product_key,member_status,member_role,integration_owner,active_seats,product_profiles,api_allocations,used_licenses,purchased_seats,activity_through,last_desktop_work,last_cloud_work
ari@example.com,seat,2025-01-01,true,org42,u71,2026-12-20,enterprise-named,suite42,active,admin,true,5,design,1,7,9,2026-12-20,,
ren@example.com,seat,2025-01-01,false,org42,u72,2026-12-20,enterprise-named,suite42,active,user,false,5,design,1,7,9,2026-12-20,2026-09-01,2026-09-02
kit@example.com,seat,2025-01-01,false,org42,u73,2026-12-20,enterprise-named,suite42,active,user,false,5,design+video,1,7,9,2026-12-20,2026-12-18,2026-12-17
sol@example.com,seat,2025-01-01,false,org42,u74,2026-12-20,enterprise-named,suite42,active,user,false,5,video,1,7,9,2026-12-20,2026-12-19,2026-09-02
tay@example.com,seat,2025-01-01,false,org42,u75,2026-12-20,enterprise-named,suite42,active,user,false,5,design,1,7,9,2026-12-18,2026-09-01,2026-09-02
```

Supply verified UTC work dates across the entire bundle, either here or via `signals-v1`. Leave uncertain dates blank. [Content Logs](https://helpx.adobe.com/business/enterprise/reports-logs/content-logs.html) cover cloud assets for the past 90 days, not offline editing or the whole 120-day example. Use separately retained evidence for longer windows. `activity_through` is the last day covered for **both** sources. Never include filenames or asset contents.

`seatwise audit --app studio creative.csv --as-of 2026-12-20 --show follow-ups` reconciles five users, six user allocations and one API allocation against seven used of nine purchased. Only record 3 is inactive. Check overlapping profiles on record 4 and incomplete coverage on record 6. The single-profile console and Rust `Scope::evaluate_inventory` expose the allocation totals. Portfolio assignments and mapped continuity pins reflect named-user rows, not profile paths or API allocations.

Before any separate administrative decision, check cloud assets, storage, all services and the upstream owner. [Entra ID Sync](https://helpx.adobe.com/business/enterprise/identity-sso/integrate-with-microsoft-entra/add-microsoft-entra-id-sync.html) can manage users and groups independently of the product profiles. Never disable a directory identity to reclaim one license.

### LinkedIn Recruiter Searchers

Use one standard **LinkedIn Recruiter** contract without Hiring Assistant. Do not use this mapping for Lite, Recruiter+, staffing editions or Sales Navigator. Other plans allow only `keep`. Rebuild older generic profiles; Seatwise does not price, park, reassign or remove these licenses.

```sh
seatwise app add linkedin-recruiter --name recruiting --plan recruiter \
  --account hiring42 --recommended --coverage-days 120
seatwise app roster recruiting --out searchers.csv
```

Use a non-secret contract label. In [Admin Center](https://www.linkedin.com/help/recruiter/answer/a419308), verify license management and billing permissions separately. Reconcile **all activated Hiring Project Creators with the paid Recruiter Searcher permission** on the snapshot day, including protected and inactive people. This is the population represented by `seat`, not every Recruiter user. Exclude invitations, parked users, Hiring Collaborators and creators without that permission. [Candidate Pipeline Searcher is different](https://www.linkedin.com/help/recruiter/answer/a416468). Never infer a paid assignment from an admin role.

Use a stable user ID, the current permission assignment date and one row per person. Repeat the independently verified activated Searcher count (`active_seats`) and total contracted Searcher permission limit (`searcher_limit`). The difference need not be available: check outstanding invitations and allocations separately. Map creators with any administrative rights to `creator-admin`. Protect them, billing and integration owners, and people responsible for open jobs, projects, interviews or ongoing candidate conversations. Do not supply candidate names, profiles, job details or message contents.

Compare the roster with contract-wide [Usage Details](https://www.linkedin.com/help/recruiter/answer/a412232), not the default report population, which can include parked and inactive seats. Reporting uses UTC, covers up to two years and can lag by 48 hours. Wait for the period to settle or corroborate the gap independently. Set `report_lag_checked=false` if unresolved and `activity_through` to the last fully verified UTC day, not the download date. Never advance the inventory date to meet a schedule.

Map the latest confirmed human visit to this contract (`last_recruiter_visit`) and independently verify use of the paid permission (`last_searcher_work`), such as a human-initiated network search or an InMail requiring Recruiter Searcher. A LinkedIn sign-in, automated message, visit or [aggregate count](https://www.linkedin.com/help/recruiter/answer/a418124) is not a paid work date. Leave unverified dates blank, including when a name is hidden or only totals are available. These are normalized inputs, not a raw XLS import or API connection.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,search_permission,hiring_assistant,billing_owner,integration_owner,active_responsibilities,active_seats,searcher_limit,report_lag_checked,activity_through,last_recruiter_visit,last_searcher_work
kit@example.com,seat,2025-01-01,true,hiring42,r1,2026-12-20,recruiter,active,creator-admin,recruiter-searcher,false,true,true,false,7,10,true,2026-12-20,,
ren@example.com,seat,2025-01-01,true,hiring42,r2,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,true,7,10,true,2026-12-20,,
tay@example.com,seat,2025-01-01,false,hiring42,r3,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,false,7,10,true,2026-12-20,2026-12-18,2026-12-15
lee@example.com,seat,2025-01-01,false,hiring42,r4,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,false,7,10,true,2026-12-20,2026-09-02,2026-09-01
sol@example.com,seat,2025-01-01,false,hiring42,r5,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,false,7,10,true,2026-12-20,2026-12-17,2026-09-01
jo@example.com,seat,2025-01-01,false,hiring42,r6,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,false,7,10,false,2026-12-18,2026-09-02,2026-09-01
ash@example.com,seat,2025-01-01,false,hiring42,r7,2026-12-20,recruiter,active,creator,recruiter-searcher,false,false,false,false,7,10,true,2026-12-20,2026-09-02,
```

Run `seatwise audit --app recruiting searchers.csv --as-of 2026-12-20 --show follow-ups`. Of seven Searchers, three are kept and four need review. Only record 5 is inactive by policy. The others have visits without recent paid work, unresolved reporting lag or missing evidence.

[Parking](https://www.linkedin.com/help/recruiter/answer/a404905) frees a license but interrupts dashboard access. [Reassignment](https://www.linkedin.com/help/recruiter/answer/a404904) transfers permissions and work, including projects, jobs and InMails, and cannot simply be undone. Check [contract action limits and restoration capacity](https://www.linkedin.com/help/recruiter/answer/a414508) with the administrator. Neither action proves invoice savings.

### LinkedIn Sales Navigator

Use one **Advanced** or **Advanced Plus** contract. Other plans allow `keep` only. An [Admin Center license](https://www.linkedin.com/help/sales-navigator/answer/a193618) and an [administrator permission](https://www.linkedin.com/help/sales-navigator/answer/a108077) are separate. A historical usage row, invitation, TeamLink Extend seat or admin-only account is not an activated sales license.

```sh
seatwise app add linkedin-sales-navigator --name sellers --plan advanced-plus --account 57201 --recommended --coverage-days 120
seatwise app roster sellers --source navigator-licenses --out sellers.csv
```

Verify the numeric contract ID, edition (`advanced` or `advanced-plus`), inventory date and **all** activated sales seats against the current contract. Resolve pending invitations first. Repeat the independent activated and purchased counts on every row; do not substitute the monthly assignment limit. Use the exact alphanumeric **Seat ID** for `user_id` only after verifying its binding to the current holder and invited work address. Never substitute a lead, profile or employee ID. Protect licensed full admins (`admin`), sub admins (`reporting`), billing and integration owners. Admins without sales licenses stay outside this roster.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,billing_owner,integration_owner,active_seats,purchased_seats,pending_invites,onboarded,activity_through,last_navigator_work
kim@example.com,seat,2025-01-01,true,57201,S11,2026-12-20,advanced-plus,active,reporting,false,true,5,8,0,true,2026-12-20,
ren@example.com,seat,2025-01-01,false,57201,S12,2026-12-20,advanced-plus,active,user,false,false,5,8,0,true,2026-12-20,2026-09-02
jo@example.com,seat,2025-01-01,false,57201,S13,2026-12-20,advanced-plus,active,user,false,false,5,8,0,true,2026-12-20,2026-12-18
lee@example.com,seat,2025-01-01,false,57201,S14,2026-12-20,advanced-plus,active,user,false,false,5,8,0,false,,
kit@example.com,seat,2025-01-01,false,57201,S15,2026-12-20,advanced-plus,active,user,false,false,5,8,0,true,2026-12-19,2026-09-03
```

Confirm onboarding and the last fully covered UTC date independently. [Usage Reporting](https://www.linkedin.com/help/sales-navigator/answer/a103027) starts at onboarding, can lag, expands longer periods to whole weeks and includes LinkedIn.com activity. Do not turn **Days Active**, searches, SSI, recipient responses or a zero total into a date. Use the latest verified, dated Sales Navigator work on this assignment, such as saving a lead or account. Leave uncertain dates blank. An authorized `signals-v1` collector can supply `last_navigator_work` instead of the roster. [Analytics Services integrations](https://learn.microsoft.com/en-us/linkedin/sales/analytics-services/) require approved SNAP partners; Seatwise does not connect to LinkedIn.

For optional **inventory-only** corroboration, have a full admin prepare `licenses.csv` with only these [Admin Center fields](https://www.linkedin.com/help/sales-navigator/answer/a7762565). Keep all current Sales Navigator licensees, including protected users. This workflow requires an active sales license and inactive TeamLink Extend status on each row. Use an empty permission for ordinary users. Do not upload this file to LinkedIn. It contains no contract ID, edition, date or proof of activation; verify those separately.

```csv
invited_email_address,seat_id,sales_license_current_status,teamlink_extend_license_current_status,admin_permission
jo@example.com,S13,active,inactive,
kim@example.com,S11,active,inactive,reporting
ren@example.com,S12,active,inactive,
lee@example.com,S14,active,inactive,
kit@example.com,S15,active,inactive,
```

```sh
seatwise app import sellers --format navigator-licenses --roster sellers.csv --report licenses.csv --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app sellers checked.csv --as-of 2026-12-20 --show follow-ups
```

`--period` describes independent work coverage, not the license export. Record 3 is inactive by policy; records 5 and 6 need onboarding and freshness checks. Two seats are kept. There are no proposals or savings estimates. [Unassigning a license](https://www.linkedin.com/help/sales-navigator/answer/a156509) ends Sales Navigator access even though prior usage remains visible. It does not reverse the monthly assignment count. Check saved leads, CRM sync and [IdP tags](https://www.linkedin.com/help/sales-navigator/answer/a1657264): the connected IdP controls synced licenses, not administrator permissions.

### Salesloft package seats

Review one paid [Advanced or Premier package](https://help.salesloft.com/s/article/Salesloft-Packages-and-Availability) for one team. Other packages allow `keep` only. These are **Seatwise columns**, not a raw CSV or API import. Don't combine packages or bind the same team twice in a portfolio.

```sh
seatwise app add salesloft --plan advanced --account team42 --recommended --coverage-days 120
seatwise app roster salesloft --out sellers.csv
```

Start with the full [User Management export](https://help.salesloft.com/s/article/Manage-Users). Check the Pending tab separately and resolve pending invitations first. Confirm the [team](https://developers.salesloft.com/docs/api/team-index/), UTC snapshot date and numeric [User IDs](https://developers.salesloft.com/docs/api/users-index/) for sellers, not People IDs for buyers. A non-admin can have restricted visibility. Independently count **all active paid assignments of the selected package**, including protected and unregistered users. Repeat that count as `active_seats`, not the purchased quantity or the available invitations under Current Plan Licenses. Verify `paid` from the agreement and license assignment, never from a role or an account's existence.

[Active does not prove registration](https://help.salesloft.com/s/article/Invite-Users). Confirm `registered` independently; `false` means investigate onboarding, not inactivity. Map [roles](https://help.salesloft.com/s/article/Roles-and-Permissions) to `user` (default User), `admin`, `custom` or `service`. Protect all but ordinary users, and always protect integration owners. Do not add contact, email message or call contents.

`last_login` can stay at session start during daily use. Supply `last_salesloft_work` from dated human activity such as a manually completed call step, coaching, or a forecast submission on Premier. Check [Analytics scope and permissions](https://help.salesloft.com/s/article/Export-Analytics). A period total, a recipient opening a message or an [automated email](https://help.salesloft.com/s/article/Add-an-Email-Step) isn't a date of human use. Leave uncertain dates blank. For `signals-v1` omit both date signals from the roster and supply them through the collector.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,paid,registered,active_seats,pending_invites,last_login,last_salesloft_work
lee@example.com,seat,2025-01-01,true,team42,101,2026-12-20,advanced,active,admin,true,true,true,5,0,,
ari@example.com,seat,2025-01-01,false,team42,102,2026-12-20,advanced,active,user,false,true,true,5,0,2026-09-01,2026-09-02
jo@example.com,seat,2025-01-01,false,team42,103,2026-12-20,advanced,active,user,false,true,true,5,0,2026-12-18,2026-09-02
pat@example.com,seat,2025-01-01,false,team42,104,2026-12-20,advanced,active,user,false,true,true,5,0,2026-09-01,2026-12-19
kit@example.com,seat,2026-12-15,false,team42,105,2026-12-20,advanced,active,user,false,true,false,5,0,,
```

`seatwise audit --app salesloft sellers.csv --as-of 2026-12-20 --show follow-ups` keeps the protected admin and the seller with recent work. Only record 3 is inactive by policy. Record 4 has a recent login but no recent work, and record 6 needs onboarding review. No proposal or savings estimate follows. [Deactivation](https://help.salesloft.com/s/article/Deactivate-Users) disables access even when a license becomes reusable. Check cadence ownership, mailboxes and [upstream provisioning](https://help.salesloft.com/s/article/Auto-User-Provisioning-Integration-with-Okta) separately.

### Apollo Organization

Use this review for **one Organization workspace** with full paid users and, if included in the plan, up to five free [Billing and Seat Managers](https://knowledge.apollo.io/hc/en-us/articles/21231183878797-Assign-and-Manage-Billing-and-Seat-Managers-on-Apollo). Managers can change billing, users and integrations. Never assign that role to reclaim a seller's license. Resolve invitations and [legacy Call Assistant seats](https://knowledge.apollo.io/hc/en-us/articles/33728462295309-Assign-Call-Assistants-to-Your-Team) separately before auditing. No prices, changes or live reads. Other plans allow `keep` only. Back up any older Apollo template, remove contracts and change rules and rebuild the mapping before using this plan.

```sh
seatwise app add apollo --plan organization --account aaaaaaaaaaaaaaaaaaaaaaaa --recommended --coverage-days 120
seatwise app roster apollo --out paid.csv
```

From **Settings > Users & teams > Users**, verify each assignment, account `team_id` (not a sales team name), user ID and permission profile independently. This workflow accepts nonzero 24-character lowercase hexadecimal IDs. Repeat the UTC snapshot date and independent counts on every row. `active_seats` counts active **paid** users, including protected people, not purchased capacity. `active_users` must equal `active_seats` plus `billing_managers`. Omit managers from the paid CSV. Protect `admin`, `custom`, `service` and every integration owner. Only map verified ordinary sellers to `user`.

Use `last_access` for the latest confirmed successful human access, and `last_apollo_work` for the latest dated human work such as a prospect search, manually completed task or seller-placed call. Check [Analytics](https://knowledge.apollo.io/hc/en-us/articles/4410826842381-Use-Analytics-Reports) visibility, dates and attribution for the entire period. Automated sends, credit limits, period totals and account creation do not supply those dates. Leave unknown dates empty; do not use the end of a reporting period. The example assumes 120 continuous days of evidence for both signals.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,permission_set_id,integration_owner,paid,active_seats,billing_managers,active_users,pending_invites,call_assistants,last_access,last_apollo_work
ari@example.com,seat,2025-01-01,true,aaaaaaaaaaaaaaaaaaaaaaaa,100000000000000000000001,2026-12-20,organization,active,admin,bbbbbbbbbbbbbbbbbbbbbbbb,true,true,4,1,5,0,0,,
ren@example.com,seat,2025-01-01,false,aaaaaaaaaaaaaaaaaaaaaaaa,100000000000000000000002,2026-12-20,organization,active,user,cccccccccccccccccccccccc,false,true,4,1,5,0,0,2026-09-03,2026-09-02
kit@example.com,seat,2025-01-01,false,aaaaaaaaaaaaaaaaaaaaaaaa,100000000000000000000003,2026-12-20,organization,active,user,cccccccccccccccccccccccc,false,true,4,1,5,0,0,2026-12-18,2026-09-01
tay@example.com,seat,2025-01-01,false,aaaaaaaaaaaaaaaaaaaaaaaa,100000000000000000000004,2026-12-20,organization,active,user,cccccccccccccccccccccccc,false,true,4,1,5,0,0,2026-12-19,2026-12-18
```

Run `seatwise audit --app apollo paid.csv --as-of 2026-12-20 --show follow-ups`. The protected admin and active seller keep their seats. Ren is inactive by policy; Kit has recent access but no recent work. Both need review.

**Optional identity check.** An authorized collector can use [GET /api/v1/users/search](https://docs.apollo.io/reference/get-a-list-of-users) with endpoint-specific permission or OAuth `users_list`. Do not submit raw responses. In a private `users.json`, supply the verified UTC date, an independently checked `billing_managers` list (`[]` if none), and every page in order, minimized to these fields. Use decimal strings for `page` and `per_page`. The API does not prove which profiles are paid. If pages also include deleted, unverified or other out-of-scope users, stop; never filter pages or adjust totals to make them match.

```json
{
  "as_of": "2026-12-20",
  "billing_managers": [
    {"id":"100000000000000000000005","email":"ops@example.com","permission_set_id":"dddddddddddddddddddddddd"}
  ],
  "pages": [
    {"pagination":{"page":"1","per_page":"3","total_entries":5,"total_pages":2},"users":[
      {"id":"100000000000000000000005","team_id":"aaaaaaaaaaaaaaaaaaaaaaaa","email":"ops@example.com","permission_set_id":"dddddddddddddddddddddddd","deleted":false,"current_email_verified":true},
      {"id":"100000000000000000000003","team_id":"aaaaaaaaaaaaaaaaaaaaaaaa","email":"kit@example.com","permission_set_id":"cccccccccccccccccccccccc","deleted":false,"current_email_verified":true},
      {"id":"100000000000000000000001","team_id":"aaaaaaaaaaaaaaaaaaaaaaaa","email":"ari@example.com","permission_set_id":"bbbbbbbbbbbbbbbbbbbbbbbb","deleted":false,"current_email_verified":true}
    ]},
    {"pagination":{"page":"2","per_page":"3","total_entries":5,"total_pages":2},"users":[
      {"id":"100000000000000000000004","team_id":"aaaaaaaaaaaaaaaaaaaaaaaa","email":"tay@example.com","permission_set_id":"cccccccccccccccccccccccc","deleted":false,"current_email_verified":true},
      {"id":"100000000000000000000002","team_id":"aaaaaaaaaaaaaaaaaaaaaaaa","email":"ren@example.com","permission_set_id":"cccccccccccccccccccccccc","deleted":false,"current_email_verified":true}
    ]}
  ]
}
```

```sh
seatwise app import apollo --format apollo-users --roster paid.csv --report users.json \
  --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app apollo checked.csv --as-of 2026-12-20 --show follow-ups
```

The result contains only the four paid assignments and their independent dates. `--period` describes that evidence, not API history. Before any separate [administrative decision](https://knowledge.apollo.io/hc/en-us/articles/4409130537101-Add-Manage-and-Deactivate-Users), check sequences, deals, scheduled messages, mailboxes and reporting lines. [SCIM](https://knowledge.apollo.io/hc/en-us/articles/15570877535757-Configure-SCIM-User-Provisioning-for-SSO) requires SAML SSO with Okta or Entra and does not manage permission profiles or SCIM groups. Deactivation does not itself [reduce the subscription](https://knowledge.apollo.io/hc/en-us/articles/4677130104333-Customize-and-Manage-Your-Apollo-Plan).

### Greenhouse Recruiting users

Review one Recruiting organization on [Core, Plus or Pro](https://www.greenhouse.com/pricing). This is an access review, not an estimate of billable recruiter seats. `seat` means one active user, **not** a job, candidate, subscription unit or permission level. Legacy editions and Onboarding are outside this preset.

```sh
seatwise app add greenhouse --plan plus --account hire42 --recommended --coverage-days 120
seatwise app roster greenhouse --source greenhouse-users --out team.csv
```

Start with a [Site Admin export of users and permissions](https://support.greenhouse.io/hc/en-us/articles/200521129-Export-a-list-of-users-and-permissions). A Job Admin export can omit people. Map it locally to the Seatwise fields below; don't pass the Excel file itself. Confirm the organization, numeric Recruiting **user** IDs, primary emails and active roster independently, including integration users. Resolve invitations, deactivated accounts and missing IDs first. Repeat the verified active and service account counts on every row. Set `site_admin_export=true` only for a complete Site Admin inventory.

Map the highest permission across all jobs to `basic`, `job-admin` or `site-admin`. Protect all administrators, agency users, service accounts, integration owners and anyone with active responsibilities such as scheduled interviews, approvals or outstanding scorecards. If unsure, protect the user and resolve their responsibilities before continuing. Never include candidate, interview or job details.

The [usage report](https://support.greenhouse.io/hc/en-us/articles/204635815-Greenhouse-usage-report) defaults to the current year and only covers jobs the viewer can access. Remove restrictive filters and check the entire period across all jobs, including confidential ones. Set `all_jobs_checked=false` for gaps. Confirm other sources such as referrals and scheduling links through `activity_through`. Use exact UTC dates for successful human sign-ins and attributable work such as submitting a scorecard. Do not turn **Days logged in**, totals, the report end date, calendar ownership or a user record update into a last-use date. Leave unknown dates blank.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,site_admin_export,integration_owner,agency_user,service_account,active_seats,service_accounts,active_responsibilities,all_jobs_checked,activity_through,last_login,last_recruiting_work
admin@example.com,seat,2025-01-01,true,hire42,101,2026-12-20,plus,active,site-admin,true,false,false,false,8,1,false,true,2026-12-20,,
sync@example.com,seat,2025-01-01,true,hire42,102,2026-12-20,plus,active,basic,true,true,false,true,8,1,false,true,2026-12-20,,
agency@example.com,seat,2025-01-01,true,hire42,103,2026-12-20,plus,active,basic,true,false,true,false,8,1,false,true,2026-12-20,,
panel@example.com,seat,2025-01-01,true,hire42,104,2026-12-20,plus,active,basic,true,false,false,false,8,1,true,true,2026-12-20,2026-09-01,2026-09-02
rio@example.com,seat,2025-01-01,false,hire42,105,2026-12-20,plus,active,basic,true,false,false,false,8,1,false,true,2026-12-20,2026-12-01,2026-12-03
eli@example.com,seat,2025-01-01,false,hire42,106,2026-12-20,plus,active,basic,true,false,false,false,8,1,false,true,2026-12-20,2026-09-01,2026-09-02
noa@example.com,seat,2025-01-01,false,hire42,107,2026-12-20,plus,active,basic,true,false,false,false,8,1,false,true,2026-12-20,2026-12-02,2026-09-02
kit@example.com,seat,2025-01-01,false,hire42,108,2026-12-20,plus,active,basic,true,false,false,false,8,1,false,false,2026-12-20,2026-09-01,2026-09-02
```

Audit the mapped roster directly or corroborate it with two independently collected [Harvest v3 user listings](https://harvestdocs.greenhouse.io/reference/get_v3-users) from the same organization and UTC date. Use authorized Site Admin access with `harvest:users:list`. Collect **all pages** with `deactivated=false` and no other population filters. For `users`, set `show_service_accounts=true` and keep only the five fields below, including explicit `agency_id:null` when unaffiliated. For `non_service_ids`, repeat with `show_service_accounts=false` and retain only IDs. Verify both listings are complete and stable. Don't derive one from the other or from the roster. This is a minimized Seatwise wrapper, not a live read or raw API response.

```json
{
  "account":"hire42",
  "as_of":"2026-12-20",
  "non_service_ids":[101,103,104,105,106,107,108],
  "users":[
    {"id":102,"primary_email":"sync@example.com","deactivated":false,"site_admin":false,"agency_id":null},
    {"id":101,"primary_email":"admin@example.com","deactivated":false,"site_admin":true,"agency_id":null},
    {"id":103,"primary_email":"agency@example.com","deactivated":false,"site_admin":false,"agency_id":75},
    {"id":104,"primary_email":"panel@example.com","deactivated":false,"site_admin":false,"agency_id":null},
    {"id":105,"primary_email":"rio@example.com","deactivated":false,"site_admin":false,"agency_id":null},
    {"id":106,"primary_email":"eli@example.com","deactivated":false,"site_admin":false,"agency_id":null},
    {"id":107,"primary_email":"noa@example.com","deactivated":false,"site_admin":false,"agency_id":null},
    {"id":108,"primary_email":"kit@example.com","deactivated":false,"site_admin":false,"agency_id":null}
  ]
}
```

```sh
seatwise app import greenhouse --format greenhouse-users --roster team.csv --report users.json \
  --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app greenhouse checked.csv --as-of 2026-12-20 --show follow-ups
```

The import checks identities, Site Admin status, agency affiliation and service flags. It does not establish job permissions, responsibilities or activity. The period describes the independent activity evidence. Expect five keeps and three reviews: one inactive by local policy, one recent login without recent recruiting work and one incomplete job history. No proposals or savings. [Entra SCIM](https://support.greenhouse.io/hc/en-us/articles/35654588835867-Configure-SCIM-for-Microsoft-Entra-ID) requires Plus or Pro and Entra SSO. It provisions users, not groups. Removing app access can [deactivate the user](https://support.greenhouse.io/hc/en-us/articles/115004791523-Deactivate-a-user), preventing access while retaining historical responsibilities.

### Datadog Incident Response

Use `incident-response` only for a paid, committed **bundle** on a commercial site. Confirm the single Incident Response tab in **Plan & Usage > Seat Management**. The [billing guide](https://docs.datadoghq.com/account_management/billing/incident_response/) distinguishes this bundle from standalone Incident Management and On-Call. They cannot be combined. Don't use this profile for trials, government sites, infrastructure usage or all Datadog members. Unknown plans allow Keep only.

```sh
seatwise app add datadog --plan incident-response --account us1-ops42 --recommended --coverage-days 120
seatwise app roster datadog --source datadog-seats --out duties.csv
```

Use one verified site and organization label throughout. Independently record the tab's **seats in use** (`active_seats`, including protected users) and positive `committed_seats` on every row. The former can exceed the latter. Match active users by lowercase nonzero user UUID and email. Confirm the UTC day of the current assignment (`assigned_on`, the Upgraded date), not a login or account creation. Resolve discrepancies before continuing.

Map each role to `user`, `admin` or `service`. Protect all administrators, services, integration owners, current or upcoming schedule participants, escalation policy members, users configured to receive pages and anyone with ongoing response duties. Check these separately, even for quiet rotations. If uncertain, protect the user until confirmed. Never enter human dates for services.

- `last_on_call_duty`: latest confirmed participation, such as a completed shift. Receiving no pages does not establish inactivity.
- `last_incident_action`: latest verified qualifying action by this person, such as changing severity, adding a timeline comment or assigning an incident task. Simply receiving a task, viewing or creating incidents, joining channels, synced chat and linked Jira comments don't count. Check explicit Datadog app actions in Slack and Teams. Set `other_channels_checked=false` if incomplete.

Supply UTC dates for the current assignment only, with continuous coverage through `snapshot_date`. Leave unknown dates blank. Recent evidence from either product can retain a seat. An inactivity review requires **both** dates outside their windows and sufficient coverage. The example uses seven fictional assignments; fill `duties.csv` with these rows under the generated header:

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,committed_seats,on_call_schedule,escalation_policy,paging_preferences,response_owner,other_channels_checked,activity_through,last_on_call_duty,last_incident_action
quiet@example.com,seat,2026-02-01,true,us1-ops42,20000000-0000-4000-8000-000000000001,2026-12-20,incident-response,active,user,false,7,5,true,false,false,false,true,2026-12-20,,
bridge@example.com,seat,2026-02-01,true,us1-ops42,20000000-0000-4000-8000-000000000002,2026-12-20,incident-response,active,service,true,7,5,false,false,false,false,true,2026-12-20,,
shift@example.com,seat,2026-02-01,false,us1-ops42,20000000-0000-4000-8000-000000000003,2026-12-20,incident-response,active,user,false,7,5,false,false,false,false,true,2026-12-20,2026-12-10,
timeline@example.com,seat,2026-02-01,false,us1-ops42,20000000-0000-4000-8000-000000000004,2026-12-20,incident-response,active,user,false,7,5,false,false,false,false,true,2026-12-20,,2026-12-11
past@example.com,seat,2026-02-01,false,us1-ops42,20000000-0000-4000-8000-000000000005,2026-12-20,incident-response,active,user,false,7,5,false,false,false,false,true,2026-12-20,2026-09-02,2026-09-03
partial@example.com,seat,2026-02-01,false,us1-ops42,20000000-0000-4000-8000-000000000006,2026-12-20,incident-response,active,user,false,7,5,false,false,false,false,true,2026-12-20,,2026-09-03
channels@example.com,seat,2026-02-01,false,us1-ops42,20000000-0000-4000-8000-000000000007,2026-12-20,incident-response,active,user,false,7,5,false,false,false,false,false,2026-12-20,2026-09-02,2026-09-03
```

Audit the CSV directly, or independently reconcile assignments using the optional **offline** `datadog-seats` format. An authorized external collector needs `user_access_read` plus one of `billing_read`, `incident_read` or `on_call_read` for [GET /api/v2/seats/users](https://docs.datadoghq.com/api/latest/seats/get-users-with-seats/) with `product_code=incident_response`. Do not probe On-Call actions: they can automatically claim seats. Seatwise never contacts Datadog.

Save the minimized `seats.json` envelope below. Record the verified account, product request and UTC capture time yourself. Include every nonempty response page in order with a constant positive limit. Replace each distinct opaque cursor with a unique local key reused at the next page, using explicit `null` for the initial cursor and terminal next cursor. Remove names and unrelated fields. Keep exact UTC timestamps with seconds and `Z`. The API has no independent total or activity dates. `--period` refers to your separate activity coverage, not the age of the seat listing.

```json
{
  "account":"us1-ops42","captured_at":"2026-12-20T23:57:00Z","product_code":"incident_response",
  "pages":[
    {"meta":{"limit":4,"cursor":null,"next_cursor":"second"},"data":[
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000002","attributes":{"email":"bridge@example.com","assigned_at":"2026-02-01T08:00:00Z"}},
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000001","attributes":{"email":"quiet@example.com","assigned_at":"2026-02-01T08:01:00Z"}},
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000003","attributes":{"email":"shift@example.com","assigned_at":"2026-02-01T08:02:00Z"}},
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000004","attributes":{"email":"timeline@example.com","assigned_at":"2026-02-01T08:03:00Z"}}
    ]},
    {"meta":{"limit":4,"cursor":"second","next_cursor":null},"data":[
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000005","attributes":{"email":"past@example.com","assigned_at":"2026-02-01T08:04:00Z"}},
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000006","attributes":{"email":"partial@example.com","assigned_at":"2026-02-01T08:05:00Z"}},
      {"type":"seat-users","id":"20000000-0000-4000-8000-000000000007","attributes":{"email":"channels@example.com","assigned_at":"2026-02-01T08:06:00Z"}}
    ]}
  ]
}
```

```sh
seatwise app import datadog --format datadog-seats --roster duties.csv --report seats.json \
  --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app datadog checked.csv --as-of 2026-12-20 --show follow-ups
```

Expect four keeps and three reviews, only one inactive. No proposals or prices. Seven assigned seats against five committed means **two above commitment now**. The CLI and `Scope::evaluate_inventory` (`incident_response`) report current counts only. Even zero excess today cannot rule out earlier overages. Datadog bills peak concurrent assignments over the billing period with committed and on-demand rates. Unassigning now can't undo this month's peak. Check automatic claims, upcoming coverage and Status Pages benefits before reviewing terms. Never [disable a user](https://docs.datadoghq.com/account_management/users/) to reclaim a seat: this revokes application keys and personal access tokens.

### Lever users and sign-ins

Review one Lever Basic (`basic`), LeverTRM (`levertrm`) or LeverTRM for Enterprise (`levertrm-enterprise`) account. `seat` means **active access**, not a billable unit. [Pricing is by quote](https://www.lever.co/pricing). Don't infer a free tier or savings from an Interviewer role. Unknown packages allow Keep only.

```sh
seatwise app add lever --plan levertrm --account talent42 --recommended --coverage-days 120
```

Confirm every active user in **Settings > Users** with a Super Admin. A Super Admin can also [request a user list](https://help.lever.co/s/article/Visual-Insights-Exports). Resolve pending invitations and deactivations first. Reconcile both population counts independently, including protected people. Bind the same account, package and UTC date throughout. Use lowercase Lever user UUIDs, not external directory or candidate IDs. Keep the exact [access role](https://help.lever.co/s/article/Creating-and-managing-custom-roles) in lowercase or the lowercase UUID of a custom role. Protect all administrators, custom roles, services, integration owners, approvers and people with open responsibilities such as opportunity ownership, upcoming interviews and outstanding feedback.

Use confirmed individual work dates such as [feedback submitted](https://help.lever.co/s/article/Visual-Insights-Feedback-dashboard) matched to the right user. A form's creation date, scheduled interview or **All Panel Feedback Submitted At** is not an individual submission. The [Feedback export](https://help.lever.co/s/article/Visual-Insights-Exports) can include drafts and omit manually added feedback. Check other work, including sourcing, referrals and confidential postings. Set `other_work_checked=false` for gaps. Don't attribute human activity to service accounts. Never include candidate data, responses, IP addresses or credentials.

**Without the Audit Events add-on**, use `lever-users` (task **13**, choice **9**). An authorized collector needs only [v1 Users](https://hire.lever.co/developer/documentation#list-all-users) read access (`users:read:admin` for OAuth). Collect all active users across all pages, without filters. From the minimized JSON example below, keep exactly `account`, `as_of`, `complete` and `users`, including each explicit `deactivatedAt:null`. Omit `from`, `login_count` and `logins` entirely, even if empty. A changed role or missing protected user stops the import.

```sh
seatwise app roster lever --source lever-users --out roles.csv
# Independently fill roles.csv and prepare users.json for the same account and UTC day.
seatwise app import lever --format lever-users --roster roles.csv --report users.json \
  --as-of 2026-12-20 --period 120 --out roles-checked.csv
seatwise audit --app lever roles-checked.csv --as-of 2026-12-20 --show follow-ups
```

This roster adds `last_login` before `last_recruiting_work`. Supply both dates independently. Use only successful human sign-ins to this Lever account, not a general IdP login. `--period` describes the independent coverage, not the age of the Users listing. The joined file marks `seatwise_inventory_format=lever-users`. With the eight rows below and all login dates blank, expect five reviews, three keeps and **no inactive users**. If you lack Users access too, use `--source mapped` and audit the completed CSV directly, without claiming independent role reconciliation.

**With the add-on**, the independent `lever-activity` roster omits `last_login`:

```sh
seatwise app roster lever --source lever-activity --out hiring.csv
```

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,service_account,active_seats,super_admins,approval_chain,active_responsibilities,other_work_checked,activity_through,last_recruiting_work
admin@example.com,seat,2025-01-01,true,talent42,10000000-0000-4000-8000-000000000001,2026-12-20,levertrm,active,super admin,false,false,8,1,false,false,true,2026-12-20,
custom@example.com,seat,2025-01-01,true,talent42,10000000-0000-4000-8000-000000000002,2026-12-20,levertrm,active,20000000-0000-4000-8000-000000000001,true,false,8,1,false,false,true,2026-12-20,
panel@example.com,seat,2025-01-01,true,talent42,10000000-0000-4000-8000-000000000003,2026-12-20,levertrm,active,team member,false,false,8,1,true,true,true,2026-12-20,2026-09-02
rio@example.com,seat,2025-01-01,false,talent42,10000000-0000-4000-8000-000000000004,2026-12-20,levertrm,active,interviewer,false,false,8,1,false,false,true,2026-12-20,2026-12-06
eli@example.com,seat,2025-01-01,false,talent42,10000000-0000-4000-8000-000000000005,2026-12-20,levertrm,active,limited team member,false,false,8,1,false,false,true,2026-12-20,2026-09-02
noa@example.com,seat,2025-01-01,false,talent42,10000000-0000-4000-8000-000000000006,2026-12-20,levertrm,active,team member,false,false,8,1,false,false,true,2026-12-20,2026-09-02
kit@example.com,seat,2025-01-01,false,talent42,10000000-0000-4000-8000-000000000007,2026-12-20,levertrm,active,interviewer,false,false,8,1,false,false,true,2026-12-20,2026-09-02
lee@example.com,seat,2025-01-01,false,talent42,10000000-0000-4000-8000-000000000008,2026-12-20,levertrm,active,interviewer,false,false,8,1,false,false,false,2026-12-20,2026-09-02
```

An authorized collector outside Seatwise needs [read-only endpoint access](https://help.lever.co/s/article/Generating-and-using-API-credentials) to [v1 users](https://hire.lever.co/developer/documentation#list-all-users) and [audit events](https://hire.lever.co/developer/documentation#list-all-audit-events) (`users:read:admin`, `audit_events:read:admin` for OAuth). Collect all active users without role or email filters. Retain explicit `deactivatedAt:null`. Independently collect every `user.authentication:succeeded` for those users during the inclusive range of completed UTC days. Check pagination, retention, identity changes and reporting lag. If coverage is uncertain, don't mark the report complete.

Build this **minimized Seatwise wrapper**, not a raw API response. Keep the event ID and `createdAt` (Unix milliseconds); flatten the **actor's** `user.id` and `user.email` to `user_id` and `user_email`, never the target. Confirm `login_count` independently for the same scope. The latest observed success per person supplies `last_login`. No event means unknown, not inactive.

```json
{
  "account":"talent42","from":"2026-08-23","as_of":"2026-12-20","complete":true,
  "users":[
    {"id":"10000000-0000-4000-8000-000000000001","email":"admin@example.com","accessRole":"super admin","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000002","email":"custom@example.com","accessRole":"20000000-0000-4000-8000-000000000001","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000003","email":"panel@example.com","accessRole":"team member","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000004","email":"rio@example.com","accessRole":"interviewer","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000005","email":"eli@example.com","accessRole":"limited team member","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000006","email":"noa@example.com","accessRole":"team member","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000007","email":"kit@example.com","accessRole":"interviewer","deactivatedAt":null},
    {"id":"10000000-0000-4000-8000-000000000008","email":"lee@example.com","accessRole":"interviewer","deactivatedAt":null}
  ],
  "login_count":5,
  "logins":[
    {"id":"30000000-0000-4000-8000-000000000001","type":"user.authentication:succeeded","createdAt":1796342400000,"user_id":"10000000-0000-4000-8000-000000000006","user_email":"noa@example.com"},
    {"id":"30000000-0000-4000-8000-000000000002","type":"user.authentication:succeeded","createdAt":1796342400000,"user_id":"10000000-0000-4000-8000-000000000004","user_email":"rio@example.com"},
    {"id":"30000000-0000-4000-8000-000000000003","type":"user.authentication:succeeded","createdAt":1788393600000,"user_id":"10000000-0000-4000-8000-000000000008","user_email":"lee@example.com"},
    {"id":"30000000-0000-4000-8000-000000000004","type":"user.authentication:succeeded","createdAt":1788134400000,"user_id":"10000000-0000-4000-8000-000000000006","user_email":"noa@example.com"},
    {"id":"30000000-0000-4000-8000-000000000005","type":"user.authentication:succeeded","createdAt":1787443200000,"user_id":"10000000-0000-4000-8000-000000000005","user_email":"eli@example.com"}
  ]
}
```

```sh
seatwise app import lever --format lever-activity --roster hiring.csv --report hiring.json \
  --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app lever checked.csv --as-of 2026-12-20 --show follow-ups
```

Expect four keeps and four reviews: one inactive under the local 90-day policy, one with recent login only, one missing login evidence and one with incomplete work coverage. No proposals or prices. [Okta SAML](https://help.lever.co/s/article/Enabling-a-SAML-integration-with-Okta) isn't group-based role provisioning. [Deactivation](https://help.lever.co/s/article/Adding-and-managing-users) blocks login and may leave approval chains needing updates. Reactivation cannot restore a deleted custom role.

### Marketo Engage users

Review one production instance on standard `select`, `prime` or `ultimate`. First check the sales order against [Adobe's product description](https://helpx.adobe.com/legal/product-descriptions/adobe-marketo-engage---product-description.html). Use these keys **only** for 25 included Marketing Users plus purchased packs of five. Don't pool packs across instances or count Sales Insight, Sales Connect or chat seats. Growth, Performance, Performance Plus and other terms are outside the preset. Other plan keys allow only `keep`. Remove old template pricing and rules.

```sh
seatwise app add marketo --plan prime --account engage42 --recommended --coverage-days 120
seatwise app roster marketo --source marketo-users --out team.csv
```

Use one row per active user across all workspaces. Independently confirm `active_seats` including administrators and [API-only users](https://experienceleague.adobe.com/en/docs/experience-cloud-kcs/kbarticles/ka-29045), the API-only subset, purchased `additional_packs` and the resulting `total_seats`. If the contractual population differs from the roster, stop. Resolve pending invitations, locked or expired accounts and ambiguous identities first. Use the verified instance label and numeric Marketo `id`, not a login, contact ID or `userid`. Reconcile standard users with Adobe Admin Console where applicable and roles with Marketo. Map API-only accounts to `api-only` regardless of permissions. Protect them, other service accounts (`service`), anyone with administrative privileges (`admin`) and integration owners. Include at least one protected human administrator.

These are Seatwise fields, not raw export headers. Record the most recent [successful human login](https://experienceleague.adobe.com/en/docs/marketo/using/product-docs/administration/audit-trail/user-login-history) and attributable work such as editing a program, Smart Campaign or asset. Exclude failed logins, recipient interactions, scheduled runs, API calls and unknown actors. Leave uncertain dates and both API-only dates blank. Use UTC dates, never campaign contents or contact records.

[Audit Trail](https://experienceleague.adobe.com/en/docs/marketo/using/product-docs/administration/audit-trail/audit-trail-overview) shows 30 days and exports up to six months. It misses changes in Web Personalization, Predictive Content and Sales Insight. Set `other_use_checked=true` only when all relevant activity, including use outside the trail, has been checked for the declared period through `activity_through`. Otherwise use `false`. A gap, short history or recent login alone cannot establish inactivity.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,api_only_users,additional_packs,total_seats,pending_invites,other_use_checked,activity_through,last_login,last_marketo_work
lee@example.com,seat,2026-01-01,true,engage42,101,2026-12-20,prime,active,admin,true,6,1,1,30,0,false,,,
sync@example.com,seat,2026-01-01,true,engage42,102,2026-12-20,prime,active,api-only,false,6,1,1,30,0,false,,,
ara@example.com,seat,2026-02-01,false,engage42,103,2026-12-20,prime,active,user,false,6,1,1,30,0,true,2026-12-20,2026-12-16,2026-12-18
kit@example.com,seat,2026-02-01,false,engage42,104,2026-12-20,prime,active,user,false,6,1,1,30,0,true,2026-12-20,2026-09-01,2026-09-02
ren@example.com,seat,2026-02-01,false,engage42,105,2026-12-20,prime,active,user,false,6,1,1,30,0,true,2026-12-20,2026-12-19,2026-09-02
sam@example.com,seat,2026-02-01,false,engage42,106,2026-12-20,prime,active,user,false,6,1,1,30,0,false,2026-12-20,2026-09-01,2026-09-02
```

Audit `team.csv` directly or cross-check it with an independently collected [Get Users](https://experienceleague.adobe.com/en/docs/marketo-developer/marketo/rest/user-management) list. An authorized administrator needs Access Users and Access User Management Api. Check HTTP success and all pages of `GET /userservice/management/v1/users/allusers.json`. Combine the returned arrays, keeping only the three fields below. Add the verified account label and export date in this local wrapper. Seatwise checks every ID, email and API-only flag, not the source's authenticity, permissions or activity. No live calls or credentials.

```json
{
  "account": "engage42",
  "as_of": "2026-12-20",
  "users": [
    {"id":102,"emailAddress":"sync@example.com","apiOnly":true},
    {"id":101,"emailAddress":"lee@example.com","apiOnly":false},
    {"id":103,"emailAddress":"ara@example.com","apiOnly":false},
    {"id":104,"emailAddress":"kit@example.com","apiOnly":false},
    {"id":105,"emailAddress":"ren@example.com","apiOnly":false},
    {"id":106,"emailAddress":"sam@example.com","apiOnly":false}
  ]
}
```

```sh
seatwise app import marketo --format marketo-users --roster team.csv --report users.json \
  --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app marketo checked.csv --as-of 2026-12-20 --show follow-ups
```

`--period` covers the independent activity, not the user list. This example keeps three users and flags three for review. Only one meets the inactivity rule. Six users consume capacity, including one API-only account. One whole additional pack is unused today. That is a contract review prompt, not savings: the base subscription is licensed by contacts. Check future needs, live campaigns, scheduled programs, integrations and add-ons separately. No changes are proposed.

### Semrush One seats

Review one paid [Semrush One subscription](https://www.semrush.com/pricing/seo-ai-search/): Starter (`one-starter`), Pro+ (`one-pro-plus`) or Advanced (`one-advanced`). These keys don't cover standalone SEO, legacy toolkits, trials or Enterprise. Other plans allow only `keep`. Replace old template rules and remove pricing before auditing.

```sh
seatwise app add semrush --plan one-pro-plus --account market42 --recommended --coverage-days 120
seatwise app roster semrush --out team.csv
```

In [User Management](https://www.semrush.com/kb/1409-user-management), check the **used / total** figure independently. `active_seats` includes the owner, admins and users. `total_seats` includes one owner slot plus `additional_seats` purchased on the subscription, even when some are vacant. Don't count shared usage limits, separate tool access or invitations as additional users. Resolve pending invitations first. Use one verified account label and stable user IDs from your records, not project IDs. These are mapped fields, not a native export.

Protect the single owner, admins and integration owners. Set `separate_access=true` for users with separate entitlements such as AI Visibility. Check these separately before treating a seat as idle. Verify [project ownership and sharing](https://www.semrush.com/knowledge-base/en/articles/18180381-how-to-keep-your-semrush-team-on-the-same-page), scheduled reports and provisioning with the owner. Freeing a slot for reuse does not cancel the paid slot. No prices, automatic changes or SCIM support are assumed.

Use the [Activity Log and Query Log](https://www.semrush.com/knowledge-base/en/articles/18183624-how-to-secure-transparency-in-a-team-account) to map login dates separately from verified human work, including interactive searches, exports and other project use. Exclude automated API calls, scheduled deliveries, invitations and role or limit changes. Supply only UTC dates. Never include search terms, domains or project names. Confirm the coverage period independently and leave uncertain dates blank.

```csv
email,license,assigned_on,protected,account,user_id,snapshot_date,product_scope,member_status,member_role,integration_owner,trial,active_seats,total_seats,additional_seats,pending_invites,separate_access,activity_through,last_login,last_semrush_work
lee@example.com,seat,2026-01-01,true,market42,u1,2026-12-20,one-pro-plus,active,owner,false,false,6,7,6,0,false,2026-12-20,,
pat@example.com,seat,2026-01-01,true,market42,u2,2026-12-20,one-pro-plus,active,admin,true,false,6,7,6,0,false,2026-12-20,,
sam@example.com,seat,2026-02-01,false,market42,u3,2026-12-20,one-pro-plus,active,user,false,false,6,7,6,0,false,2026-12-20,2026-12-17,2026-12-18
kit@example.com,seat,2026-02-01,false,market42,u4,2026-12-20,one-pro-plus,active,user,false,false,6,7,6,0,false,2026-12-20,2026-09-01,2026-09-02
ari@example.com,seat,2026-02-01,false,market42,u5,2026-12-20,one-pro-plus,active,user,false,false,6,7,6,0,false,2026-12-20,2026-12-19,2026-09-02
ren@example.com,seat,2026-02-01,false,market42,u6,2026-12-20,one-pro-plus,active,user,false,false,6,7,6,0,true,2026-12-20,2026-09-01,2026-09-02
```

`seatwise audit --app semrush team.csv --as-of 2026-12-20 --show follow-ups` keeps three assignments and flags three for review. Only one has evidence of inactivity. Recent login alone and separate tool access both need investigation.

### Mailchimp Marketing seats

Review one [current Marketing plan](https://mailchimp.com/help/about-mailchimp-pricing-plans/), not a legacy, Pay As You Go or Transactional subscription. Free has one Owner. Essentials allows up to three seats (Owner and Admins). Standard allows up to five and adds Authors and Viewers. Premium allows unlimited seats and adds Managers. Seats are included: changing a role or removing a user does not establish a lower bill. Reconcile contacts, sends and the plan separately. Other plan keys allow `keep` only.

```sh
seatwise app add mailchimp --plan standard --account sample123 --recommended --coverage-days 120
seatwise app roster mailchimp --out team.csv
```

An Owner or Admin should check **Account & billing > Settings > Users**. Resolve pending invitations first. Map each accepted direct seat once, including the single Owner. Repeat the independently verified total in `active_seats` and the exact plan in `product_scope`. [Connected agencies](https://mailchimp.com/help/grant-account-access/) do not use a seat. Never import an audience. Supply stable user IDs and current emails independently, not a username or a contact identifier.

Protect the Owner, Admins, Managers and anyone responsible for integrations. Confirm `integration_owner` for each user without supplying credentials. [Revoking access](https://mailchimp.com/help/manage-user-levels-in-your-account/) also removes the user's [API keys](https://mailchimp.com/help/about-api-keys/). Seatwise never proposes a change here.

Use the last independently verified UTC date of work **by this user in this account**, including authoring or viewing reports. The [API root](https://mailchimp.com/developer/marketing/api/root/list) `last_login` describes the account. Neither it nor a campaign send proves individual use. Leave unknown dates blank. For `signals-v1`, omit `last_account_work` from the roster and supply it via the collector.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,access_type,integration_owner,active_seats,pending_invites,product_scope,last_account_work
lee@example.com,seat,2025-01-01,true,sample123,u1,active,owner,direct,false,5,0,standard,
ari@example.com,seat,2025-01-01,true,sample123,u2,active,admin,direct,true,5,0,standard,
jo@example.com,seat,2025-01-01,false,sample123,u3,active,author,direct,false,5,0,standard,2026-09-01
pat@example.com,seat,2025-01-01,false,sample123,u4,active,viewer,direct,false,5,0,standard,2026-12-17
kim@example.com,seat,2025-01-01,false,sample123,u5,active,viewer,direct,false,5,0,standard,
```

`seatwise audit --app mailchimp team.csv --as-of 2026-12-20 --show follow-ups` returns three keeps and two reviews. Only the Author has evidence of inactivity. The last Viewer's use is unknown.

### Intercom Full seats

Use `essential`, `advanced` or `expert` for one paid workspace on the [current seat model](https://www.intercom.com/help/en/articles/8205716-seats), not a trial, legacy subscription or whole contract. Other plans have no preset or import and permit only `keep`. **Review only:** changing Full to Lite permanently deletes Personal Macros, even if Full is restored. [SCIM deprovisioning](https://www.intercom.com/help/en/articles/5798401-system-for-cross-domain-identity-management-scim-provisioning) can delete the teammate. Check SAML, workspace-specific IdP assignments, exclusions, permissions and conversation routing. A snapshot cannot price daily proration, commitments or overages.

```sh
seatwise app add intercom --plan advanced --account sample123 --recommended --coverage-days 120
seatwise app roster intercom --source intercom --out full.csv
```

In **Settings > Workspace > Teammates**, reconcile all accepted Full assignments against billing. Exclude pending invitations and Lite seats from the rows. Repeat three independent totals: Full (`active_seats`), Lite (`lite_seats`) and all accepted teammates (`team_members`). Set `lite_limit` from the workspace or order form, not the number currently assigned. Essential requires zero; standard Advanced and Expert include 20 and 50 respectively. Use the workspace app ID, numeric teammate ID, current Full assignment date and exact plan. Mark ordinary teammates `member`; protect all [owners](https://www.intercom.com/help/en/articles/15869494-manage-workspace-owners) (`owner`), privileged teammates (`admin`) and automation (`service`). An API `admin` object alone does not establish privilege.

Supply `last_full_work` separately: the latest verified UTC date of work requiring Full access, such as a reply the teammate authored. Viewing a linked conversation or adding an internal note can be possible on Lite. Don't use a passive assignment, a login or the [Teammates CSV Last Active date](https://www.intercom.com/help/en/articles/280-add-remove-delete-or-export-a-teammate), which can reflect an open browser. Leave unknown dates blank. For mapped CSV add `last_login` (successful web or mobile login); for `signals-v1` supply both dates through the collector.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,seat_type,active_seats,lite_seats,lite_limit,team_members,product_scope,last_full_work
lee@example.com,seat,2025-01-01,true,sample123,101,active,owner,full,4,1,20,5,advanced,
jo@example.com,seat,2025-01-01,false,sample123,102,active,member,full,4,1,20,5,advanced,2026-08-30
kim@example.com,seat,2025-01-01,false,sample123,103,active,member,full,4,1,20,5,advanced,2026-12-18
pat@example.com,seat,2025-01-01,false,sample123,104,active,member,full,4,1,20,5,advanced,2026-09-01
```

For the optional offline import, save this **redacted envelope**, not raw logs or the Teammates CSV. Use one independently verified workspace and snapshot date for [GET /admins](https://developers.intercom.com/docs/references/rest-api/api.intercom.io/admins/listadmins) and [POST /admins/activity_logs/search](https://developers.intercom.com/docs/references/rest-api/api.intercom.io/admins/searchactivitylogs) (Intercom-Version `2.19`, `read_admins`). The wrapper records the request version, app ID and date; Seatwise cannot authenticate them. Check that `has_inbox_seat` matches the Full roster exactly and that the other accounts are the counted Lite teammates. Stop on any disagreement.

Use both successful login event types on every page. For `--period N` completed UTC days ending on `--as-of`, set `created_at_before` to the next midnight in Unix seconds and `created_at_after` to that value minus `N * 86400 + 1`. Only events within those N days are accepted. Verify coverage and boundary behavior independently. Seatwise caps imports at 365 days. Retain consecutive pages with a fixed page size, stripping pagination URLs, IPs, names, metadata and descriptions. Unknown or missing actors, duplicate events and mismatched IDs stop the import. No event means unknown, not inactive.

```json
{
  "app_id":"sample123","as_of":"2026-12-20","intercom_version":"2.19",
  "teammates":{"type":"admin.list","admins":[
    {"type":"admin","id":"101","email":"lee@example.com","has_inbox_seat":true},
    {"type":"admin","id":"102","email":"jo@example.com","has_inbox_seat":true},
    {"type":"admin","id":"103","email":"kim@example.com","has_inbox_seat":true},
    {"type":"admin","id":"104","email":"pat@example.com","has_inbox_seat":true},
    {"type":"admin","id":"105","email":"lite@example.com","has_inbox_seat":false}
  ]},
  "query":{"created_at_after":1787443199,"created_at_before":1797811200,
    "event_types":["admin_login_success","admin_mobile_login_success"]},
  "pages":[
    {"type":"activity_log.list","pages":{"page":1,"per_page":2,"total_pages":2},"activity_logs":[
      {"type":"admin_activity_log_event","id":"evt1","performed_by":{"type":"admin","id":"102","email":"jo@example.com"},"created_at":1797724800,"activity_type":"admin_mobile_login_success"},
      {"type":"admin_activity_log_event","id":"evt2","performed_by":{"type":"admin","id":"103","email":"kim@example.com"},"created_at":1797638400,"activity_type":"admin_login_success"}
    ]},
    {"type":"activity_log.list","pages":{"page":2,"per_page":2,"total_pages":2},"activity_logs":[
      {"type":"admin_activity_log_event","id":"evt3","performed_by":{"type":"admin","id":"104","email":"pat@example.com"},"created_at":1788307200,"activity_type":"admin_login_success"}
    ]}
  ]
}
```

Save the JSON as `teammates.json` and run:

```sh
seatwise app import intercom --format intercom --roster full.csv --report teammates.json --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app intercom checked.csv --as-of 2026-12-20 --show follow-ups
```

Expect four Full assignments. The protected owner and recent Full user stay. Record 3 needs review despite a recent mobile login; record 5 is inactive by policy. No changes or estimated savings.

### Zendesk agent seats

Choose `suite` or `support` for a single confirmed [agent seat pool](https://support.zendesk.com/hc/en-us/articles/4408834934554-Understanding-and-checking-agent-seat-usage). Use the lowercase subdomain as the account. These are plan families, not guarantees of API access. Other plans allow only `keep`, without pricing.

In Admin Center, check **Team members > Seats remaining** for the number **used**, not purchased. Independently identify each paid user across products, including the owner, administrators and [suspended agents](https://support.zendesk.com/hc/en-us/articles/4843811949338-Best-practices-for-managing-agent-seats). Light agents and contributors can consume seats through other product roles. Don't assume every `agent` is billed, count a user twice or omit uncertain seats. Stop if you cannot reconcile the pool. Protect owners, admins, integrations and special roles. Check ticket routing, queues, ownership and any [upstream provisioning](https://support.zendesk.com/hc/en-us/articles/11636288096410-Setting-up-and-managing-SCIM-user-provisioning-EAP) independently.

```sh
seatwise app add zendesk --plan suite --account example --recommended --coverage-days 120
seatwise app roster zendesk --source zendesk --out agents.csv
```

Fill `agents.csv` with one row per paid assignment, the same `seats_used` on each row, numeric Zendesk user IDs and independently verified notification emails (not necessarily primary addresses). For `last_agent_work`, use a verified UTC date of actual work across the relevant products, such as a human ticket reply, not a login. Leave unknown dates blank. Never include ticket contents.

```csv
email,license,assigned_on,protected,account,user_id,suspended,seats_used,last_agent_work
jo@example.com,agent,2025-01-01,false,example,101,false,4,2026-02-01
lee@example.com,agent,2025-01-01,false,example,102,false,4,2026-03-07
kim@example.com,agent,2025-01-01,false,example,103,true,4,
pat@example.com,agent,2025-01-01,true,example,104,false,4,
```

An authorized agent with Users API access (`users:read` for OAuth) can separately save [Show Many Users](https://developer.zendesk.com/api-reference/ticketing/users/users/#show-many-users) responses for the same account and UTC date. Request `GET /api/v2/users/show_many?ids=101,102,103,104` with up to 100 paid user IDs at a time. Save one JSON object per batch, separated by newlines, in `users.json`. Keep responses private and omit credentials. Seatwise never follows the resource URLs. These synthetic responses omit unrelated fields:

```json
{"users":[
  {"id":102,"url":"https://example.zendesk.com/api/v2/users/102","role":"agent","email":"lee@example.com","active":true,"suspended":false,"last_login_at":"2026-12-19T10:00:00Z"},
  {"id":101,"url":"https://example.zendesk.com/api/v2/users/101","role":"agent","email":"jo@example.com","active":true,"suspended":false,"last_login_at":"2026-05-12T10:00:00Z"},
  {"id":104,"url":"https://example.zendesk.com/api/v2/users/104","role":"admin","email":"pat@example.com","active":true,"suspended":false,"last_login_at":null},
  {"id":103,"url":"https://example.zendesk.com/api/v2/users/103","role":"agent","email":"kim@example.com","active":true,"suspended":true,"last_login_at":null}
]}
```

```sh
seatwise app import zendesk --format zendesk --roster agents.csv --report users.json --as-of 2026-12-20 --period 120 --out joined.csv
seatwise audit --app zendesk joined.csv --as-of 2026-12-20
```

The import requires every roster identity exactly once. Account, ID, email and suspension must agree. Deleted, shared and end-user records stop the import, as do unprotected admins, chat-only users and users with a `role_type` or `custom_role_id` value. `active` means not deleted, not recently active. Verify the capture date, assignments, complete role information and actual coverage yourself.

`last_login_at` supplies `last_login_or_api`, including requests made with API tokens. You can also map both dates yourself. In the example, Jo has two stale dates, Lee has recent access without recent work and Kim is suspended. All three need review; only Jo is classified inactive. Pat is protected. No proposal releases a seat. For pricing, use a finite prepaid `agent` tier with the contracted **purchased** count, not just used seats.

### Read Zendesk agent access

For Suite or Support, use today's complete [paid agent roster](#zendesk-agent-seats), including suspended and protected staff. Confirm the subdomain, current assignment dates and protection flags. Leave uncertain `last_agent_work` blank and omit `last_login_or_api`. The offline check shows how many requests a live fetch would make:

```sh
seatwise app fetch zendesk --roster agents.csv --as-of YYYY-MM-DD --check-only
```

Only proceed if an authorized agent can read all those users with an OAuth access token scoped to `users:read`. Do not enter an API token or password. **A live fetch sends the numeric IDs in the query string** to `https://<subdomain>.zendesk.com/api/v2/users/show_many`, up to 100 per GET. Consider request logs when authorizing this. Seatwise doesn't send email addresses or work dates, request tickets, follow returned URLs or save the raw responses.

```sh
seatwise app login zendesk
seatwise app fetch zendesk --roster agents.csv --as-of YYYY-MM-DD --audit
seatwise app logout zendesk
```

Each response must cover exactly the requested IDs and pass the offline identity, status and protection checks. Missing, invalid or future access times stay unknown. Use `--out current.csv` instead of `--audit` to save the enriched roster. To [require agreement](#require-a-report-during-collection) with a separate same-day export, add `--require-report users.json --period 120` to both fetch commands, using the actual coverage.

The reader checks the IDs you provide, **not** which people are billed. It cannot detect a paid user omitted from both the roster and the count. Independently verify sharing, special roles, brand coverage and any permissions omitted from the response. Avoid concurrent edits. A failed batch or rate limit stops the read without partial output. For more than 10,000 agents, use the complete offline import rather than splitting the pool.

### Outreach unlocked seats

Outreach [doesn't include sign-ins in its admin CSV](https://support.outreach.io/support/solutions/articles/159000425489-can-user-login-data-be-exported-from-outreach-). Import a saved [REST v2 users response](https://developers.outreach.io/api/reference/user/paths/~1users/get) offline or opt into the experimental reader. Confirm API access for your agreement, `users.read` and visibility of **all** unlocked users. Verify the organization independently: `account` is your local label, not a tenant ID returned by the users endpoint. Both paths require an exact match of all global user GUIDs and normalized emails, including protected users.

For offline import, use `GET /api/v2/users` with `filter[locked]=false`, `count=true` and `fields[user]=userGuid,email,locked,currentSignInAt,lastSignInAt`. For [pagination](https://developers.outreach.io/api/making-requests), save each complete JSON response body in order, separated by newlines in one file. Don't include headers, credentials or a surrounding array. Each page needs the same untruncated `meta.count`, with `links.next` present and non-null only on nonfinal pages. Recollect if membership changed during capture. Import never follows links or reads credentials.

Build `seats.csv` independently for the same UTC day. Use `userGuid` for `user_id`, not the numeric resource ID. Confirm the vendor account, one `seat` per unlocked user and actual assignment dates. Protect privileged and integration accounts. Use dated work such as calls or sequence activity for `last_outreach_activity`, never the sign-in again.

```csv
account,user_id,email,license,protected,assigned_on,last_outreach_activity
team-1,user-a,lee@example.com,seat,false,2025-01-01,2026-02-10
team-1,user-b,jo@example.com,seat,false,2025-01-01,2026-12-18
```

Synthetic `users.json`:

```json
{
  "meta": {"count": 2, "count_truncated": false},
  "data": [
    {"id": 102, "type": "user", "attributes": {"userGuid": "user-b", "email": "jo@example.com", "locked": false, "currentSignInAt": "2026-05-10T09:00:00Z", "lastSignInAt": null}},
    {"id": 101, "type": "user", "attributes": {"userGuid": "user-a", "email": "lee@example.com", "locked": false, "currentSignInAt": "2026-03-01T00:00:00Z", "lastSignInAt": "2026-01-02T01:02:03Z"}}
  ]
}
```

```sh
seatwise app add outreach --account team-1 --recommended --coverage-days 120
seatwise app import outreach --format outreach --roster seats.csv --report users.json --as-of 2026-12-20 --period 120 --out outreach.csv
seatwise audit --app outreach outreach.csv --as-of 2026-12-20
```

Expect one inactive review and one keep, not two inactive users. `currentSignInAt` supplies `last_sign_in` in UTC. `lastSignInAt` is the **previous** sign-in. An absent, malformed, conflicting, pre-assignment or future latest timestamp supplies no date. Confirm the actual continuous coverage separately; a snapshot doesn't establish retention.

For an [explicit read](#explicit-read-only-activity-enrichment-experimental), use the same profile and roster layout, but replace the example with today's independently verified inventory and UTC date. Check the roster first. Store only a short-lived [OAuth access token](https://developers.outreach.io/api/oauth) for the intended organization, never an app secret or refresh token.

```sh
seatwise app fetch outreach --roster seats.csv --as-of YYYY-MM-DD --check-only
seatwise app login outreach
seatwise app fetch outreach --roster seats.csv --as-of YYYY-MM-DD --out current.csv
seatwise audit --app outreach current.csv --as-of YYYY-MM-DD
seatwise app logout outreach
```

The reader requests only the five user fields above from `api.outreach.io`, 50 users per page, at most 100 pages. It extracts a cursor from `links.next` and rebuilds each request at the same endpoint. Count drift, missing or duplicate users, mismatched identities, unreadable cursors and API errors stop the fetch without writing a partial file. The roster stays local. The resulting CSV contains your roster and the dated sign-in signal, not raw responses.

Only `keep` and `review` are accepted for this source, including saved imports. Other mapped policies require separate evidence. [Locking can free a seat](https://support.outreach.io/support/solutions/articles/159000426112-can-users-be-deleted-within-outreach-) but prevents sign-in. Check [prospect and task ownership, sequences and CRM sync](https://support.outreach.io/support/solutions/articles/159000425509-how-to-handle-rep-departures) and contract commitments independently.

### Salesforce base licenses

Use this offline path to investigate active users, **not** to reclaim licenses. A [User](https://developer.salesforce.com/docs/platform/object-reference/references/standard-objects/object-user.html) has one [Profile](https://developer.salesforce.com/docs/platform/object-reference/references/standard-objects/object-profile.html), which determines the base [UserLicense](https://developer.salesforce.com/docs/platform/object-reference/references/standard-objects/object-userlicense.html). This is not a permission set, add-on or invoice report. `IsActive` describes login access, and `LastLoginDate` is the last successful login. Neither proves meaningful CRM activity.

Confirm Enterprise, Unlimited, Performance, Developer or Professional with the Web Services API add-on. An authorized administrator with full visibility into all three objects can export this SOQL query as CSV outside Seatwise using [Salesforce CLI](https://developer.salesforce.com/docs/platform/salesforce-cli-reference/guide/cli_reference_data_query.html) and API v63.0 or later. Use a complete bulk export for large populations. Check the org, UTC export day, exact headers and row counts yourself: the query doesn't attest to scope or freshness.

```sql
SELECT Id, Email, IsActive, HasUserVerifiedEmail, Profile.UserLicenseId,
       Profile.UserLicense.Status, LastLoginDate
FROM User WHERE IsActive = true
```

Use [18-character IDs](https://developer.salesforce.com/docs/platform/object-reference/guide/field-types.html#id-field-type) with the original [case suffix](https://help.salesforce.com/s/articleView?id=000385585&language=en_US&type=1) and [organization and user prefixes](https://help.salesforce.com/s/articleView?id=000385203&language=en_US&type=1). Independently confirm the current assignment dates and map each UserLicense ID to one distinct normalized tier. Protect administrators, service users and integrations. Supply `last_active` from actual product use, not another copy of login data. For example, `roster.csv`:

```csv
account,user_id,salesforce_license_id,email,license,protected,assigned_on,last_active
00D000000000001EAA,005000000000001AAA,100000000000001AAA,lee@example.com,salesforce,false,2025-01-01,2026-01-10
00D000000000001EAA,00500000000000BAAQ,100000000000001AAA,jo@example.com,salesforce,false,2025-01-01,2026-12-19
```

Synthetic `users.csv`:

```csv
Id,Email,IsActive,HasUserVerifiedEmail,Profile.UserLicenseId,Profile.UserLicense.Status,LastLoginDate
00500000000000BAAQ,jo@example.com,true,true,100000000000001AAA,Active,2026-04-01T01:00:00Z
005000000000001AAA,lee@example.com,true,true,100000000000001AAA,Active,2026-04-02T01:00:00.000+0000
```

```sh
seatwise app add salesforce --plan enterprise --account 00D000000000001EAA --recommended --coverage-days 90
seatwise app import salesforce --format salesforce --roster roster.csv --report users.csv --as-of 2026-12-20 --period 90 --out crm.csv
seatwise audit --app salesforce crm.csv --as-of 2026-12-20
```

Expect one inactive review, one keep and zero proposals. The preset reviews the `salesforce` tier; map other base tiers explicitly to `keep` or `review`. Actionable rules make the native source unavailable, including for saved imports. Raw mapped CSVs remain a separate operator-defined path. The license ID is checked and omitted from the joined file. Missing, unverified, malformed, pre-assignment or future logins supply no date. Only explicit UTC timestamps (`Z`, `+00:00`, `+0000`) are accepted. Enter actual continuous coverage, not the age of the oldest login.

### Read Salesforce logins

The experimental reader checks **every active user** against the [same independent roster](#salesforce-base-licenses), including protected, nonhuman and nonbillable accounts. Don't use a paid-only subset. Keep `last_active` separate. A successful login can be an API session, and Salesforce need not update the timestamp for logins less than a minute apart. The reader cannot establish billability or infer administrator protection. It never freezes, deactivates or reassigns an account.

Verify the production [My Domain login URL](https://help.salesforce.com/s/articleView?id=domain_name_url_formats.htm&language=en_US&type=5) in Salesforce Setup and the 18-character organization ID independently. For `LABEL.my.salesforce.com` enter only `LABEL` in lowercase. Seatwise accepts 1-34 ASCII letters, digits or single interior hyphens. It doesn't take URLs, redirects, sandbox or partitioned hosts. Leave `salesforce_domain` unset for offline use. To opt in on an existing profile use `app edit salesforce` setting **20**. Use `app logout salesforce` before changing or clearing the label (`-`); tokens stay bound to the old workspace, organization and host. Changing the label also changes the settings and connector reference pins.

For a new profile, replace the synthetic values, supply today's UTC date and use verified coverage. These commands don't contact Salesforce:

```sh
seatwise app add salesforce --plan enterprise --account 00D000000000001EAA \
  --salesforce-domain example-crm --recommended --coverage-days 90
seatwise app fetch salesforce --roster roster.csv --as-of YYYY-MM-DD --check-only
```

For an authorized read, confirm [API access and edition](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/object_reference/intro_rest_compatible_editions.htm), **API Enabled**, **View Setup and Configuration** and full read visibility for Organization, UserLicense, Profile and User. Use a dedicated least-privilege identity with an [OAuth access token](https://help.salesforce.com/s/articleView?id=sf.remoteaccess_oauth_tokens_scopes.htm&language=en_US&type=5) scoped for `api`. That scope isn't inherently read-only. Enter the token only at the hidden prompt. With the same profile, choose **13 > 4** or run:

```sh
seatwise app login salesforce
seatwise app fetch salesforce --roster roster.csv --as-of YYYY-MM-DD \
  --require-report users.csv --period 90 --out current.csv
seatwise app logout salesforce
```

The example [requires agreement](#require-a-report-during-collection) with a separate same-day SOQL CSV. Omit both report options to collect without it. Unlike the native import, `app fetch` retains all roster fields, including `salesforce_license_id`, and appends `seatwise_app,seatwise_as_of,last_login`. Protect the file. Use `--audit` instead of `--out` for totals only.

The reader sends fixed REST v63.0 [queries](https://developer.salesforce.com/docs/platform/api-rest/guide/resources-query.html), not roster values. It checks [Organization](https://developer.salesforce.com/docs/platform/object-reference/references/standard-objects/object-organization.html) ID and `IsSandbox` first. It matches `UserLicense.UsedLicenses` by license ID before and after reading active users, and requires stable license IDs and statuses. User IDs, emails and active base licenses must match the roster exactly. A null login or unverified email yields a blank date. A missing requested field, incomplete [pagination](https://developer.salesforce.com/docs/platform/api-rest/guide/resources-query-more-results.html), count disagreement or visibility gap that prevents reconciliation stops collection without partial output. Limits: 100 pages per query, 10 MiB per response, 128 MiB total and 10,000 license types. Counts can lag and equal totals don't prove an atomic snapshot. Investigate discrepancies independently rather than dropping accounts.

### Dropbox team licenses

Use `standard`, `business`, `advanced`, `business-plus` or `enterprise`. On these plans, compare your full roster to the [admin dashboard](https://help.dropbox.com/plans/add-licenses-or-space) on the same day. Map one `team` license per distinct member or pending invitation. Include `team_status` (`active`, `invited` or `suspended`) and repeat the dashboard's **used**, not purchased, license count in `licenses_used` on every row. These are Seatwise columns, not a native export format. A count mismatch stops the audit. Matching counts alone don't establish identity or completeness.

On Business and Business Plus, the [member data report](https://help.dropbox.com/storage-space/export-member-data) can help identify statuses and admin roles. Confirm deleted entries are no longer billed before excluding them. Protect admins and integrations. Neither storage volume nor the date someone joined proves activity.

Derive `last_team_activity` from [dated team events](https://help.dropbox.com/account-access/view-activity) and `last_active` from independent meaningful use. File operations are listed only for Business Plus, Advanced and Enterprise. Allow up to 24 hours for events to appear. Check Microsoft co-authoring and third-party Sign activity separately. Leave unknown dates blank.

```csv
email,license,protected,assigned_on,team_status,licenses_used,last_team_activity,last_active
lee@example.com,team,false,2025-01-02,active,4,2026-09-01,2026-09-04
jo@example.com,team,false,2025-02-03,active,4,2026-09-01,2026-12-17
sam@example.com,team,false,2025-04-06,suspended,4,,
kim@example.com,team,false,2026-12-19,invited,4,,
```

```sh
seatwise app add dropbox --plan advanced --recommended --coverage-days 120
seatwise app check dropbox
seatwise audit --app dropbox team.csv --as-of 2026-12-20
```

The preset flags one inactive member, one suspended member and one invitation for separate review. One member has recent use. **All four remain assigned**, with no proposed changes. For `signals-v1`, retain both status and count in the trusted roster and supply a stable `user_id` for each assignment. If invitation IDs aren't available, use mapped CSV instead.

[Suspension](https://help.dropbox.com/security/suspend-member) blocks access without releasing a license. Review shared links, file ownership, retention and [Entra provisioning](https://help.dropbox.com/integrations/microsoft-entra-id) separately from SSO. Check billing terms and team storage before acting on any unused prepaid capacity: reducing licenses can reduce available space.

### Box managed accounts

[Inactive managed accounts are still paid seats](https://docs.box.com/en/box-admin-tools/how-to-guides-for-admins/best-practice-terminating-employees). The Box preset flags inactivity for investigation only. No Box rule can propose a change. Review account ownership, content, collaborators, workflows, retention and [automatic provisioning](https://docs.box.com/en/box-admin-tools/box-security/setting-up-single-sign-on-sso-for-your-organization) separately.

On [Business or above](https://docs.box.com/en/box-admin-tools/reporting-and-insights/running-reports), have an admin or [authorized co-admin](https://docs.box.com/en/box-admin-tools/reporting-and-insights/co-admin-permissions-required-to-run-reports) export [User Details](https://docs.box.com/en/box-admin-tools/reporting-and-insights/user-details-report) for **Managed** users, without group, user or last-login filters. Combine all pages from one run with one header. Include admins and inactive accounts. Use `business`, `business-plus`, `enterprise`, `enterprise-plus` or `enterprise-advanced` and the numeric enterprise ID. Confirm the enterprise, export day and actual continuous coverage independently: the file doesn't establish them. Report data can lag an hour and filenames use local time.

```sh
seatwise app add box --plan business --account 12345 --recommended --coverage-days 120
seatwise app import box --format box --roster managed.csv --report details.csv --as-of 2026-12-20 --period 120 --out box.csv
seatwise audit --app box box.csv --as-of 2026-12-20
```

`managed.csv` is an independent roster with one `managed` license per numeric user ID. Protect administrators in this roster. Supply `last_active` from separate usage evidence.

```csv
account,user_id,email,license,assigned_on,protected,last_active
12345,101,lee@example.com,managed,2025-01-01,false,2026-04-01
12345,102,jo@example.com,managed,2025-01-01,false,2026-07-01
```

`details.csv` must match the entire roster by ID and primary email (`Email` or `User Email`). The importer accepts the English columns below. Use UTC `YYYY-MM-DD` or ISO timestamps ending in `Z` or `+00:00`. Check the export's date format before importing. Normalize other formats independently rather than guessing at ambiguous dates.

```csv
User ID,Email,User Type,Status,Co-admin Permissions,Group Admin Permissions,Last Activity
102,jo@example.com,Managed User,Active,,,2026-12-18
101,lee@example.com,Managed User,Active,,,2026-08-01
```

Expect one inactive review, one keep and no proposals. `Last Activity` includes viewing, downloading, uploading and editing, not just credential entry. Box reports at least seven years of last activity; older values may be blank. Seatwise caps declared coverage at 2,555 days. Only active, ordinary managed users with blank admin permissions supply `last_box_activity`. Restricted or inactive accounts, admins, blank, future or unreadable dates supply no signal. Missing evidence never establishes inactivity.

### Notion member activity

An organization owner with access to the [Enterprise analytics beta](https://www.notion.com/help/download-analytics-reports-with-the-admin-api-beta) can obtain a [user activity CSV](https://developers.notion.com/reference/admin/create-user-activity-analytics-report) with `user-analytics:read`. Use Admin API version `2026-06-01`, not the AI or content report. Seatwise reads the downloaded file only. The [report limits](https://developers.notion.com/reference/admin/analytics-reports) exclude HIPAA workspaces. Request UTC and confirm it independently: the CSV has no timezone field for the range. Use 30-365 completed days, inclusive, covering `last_page_activity`.

```sh
seatwise app add notion --plan enterprise --account aaaaaaaa-1111-4111-8111-000000000001
seatwise app import notion --format notion --roster members.csv --report pages.csv --period 173 --as-of 2026-12-20 --out notes.csv
seatwise audit --app notion notes.csv --as-of 2026-12-20
```

Example `members.csv` with independent `last_active` and a **separate**, trusted paid-member inventory. Include administrators and mark them protected. Verify membership has not changed since the report date.

```csv
account,user_id,email,license,assigned_on,protected,last_active
aaaaaaaa-1111-4111-8111-000000000001,bbbbbbbb-2222-4222-8222-000000000002,lee@example.com,member,2025-01-01,false,2026-08-01
```

Example `pages.csv` (unused fields omitted):

```csv
workspace_id,start_date,end_date,user_id,email,current_role,page_views,page_edits,active_days,last_recorded_activity_at
aaaaaaaa-1111-4111-8111-000000000001,2026-07-01,2026-12-20,bbbbbbbb-2222-4222-8222-000000000002,lee@example.com,member,0,2,2,2026-12-19T08:00:00Z
```

Use lowercase, hyphenated UUIDs. The importer checks unique IDs and emails across the whole file, excludes `page_guest`, then requires a one-to-one match of all remaining identities. Only `member` rows with consistent positive activity and an in-range timestamp supply a UTC date. Other roles, missing timestamps, contradictory counts and zero activity stay unknown. The example needs review until rules are configured.

Only `keep` and, for `member` on Plus, Business or Enterprise, guarded `remove_access` review are available. Never assume a guest retains member access. Check private pages, ownership and [SCIM scope](https://www.notion.com/help/provision-users-and-groups-with-scim) separately. [Released capacity](https://www.notion.com/help/billing) can normally be reused until the next billing cycle, not refunded mid-cycle. Confirm negotiated terms.

### GitHub Enterprise Cloud licenses

Use **Billing & licensing > Licensing** to [download the enterprise license usage CSV](https://docs.github.com/en/enterprise-cloud@latest/billing/how-tos/products/download-license-use), not a Copilot, security or dormant-user report. The [license fields](https://docs.github.com/en/enterprise-cloud@latest/billing/reference/license-reports) don't establish the enterprise slug, export day, numeric user ID or last work date. Verify these independently. `cloud-personal` and `cloud-managed` are Seatwise keys for GitHub.com enterprises with personal accounts and Enterprise Managed Users respectively, not price plans.

```sh
seatwise app add github --name code --plan cloud-personal --account sample-cloud --recommended --coverage-days 120
seatwise app check code
seatwise app roster code --source github-licenses --out paid.csv
```

Fill `paid.csv` with every [license consumer](https://docs.github.com/en/enterprise-cloud@latest/billing/reference/github-license-users) once, even across multiple organizations. `member_status=active` means assigned, **not** recently used. Check `active_seats` independently; `collaborator_seats` is the subset paid only as collaborators. Use `owner` for any enterprise or organization owner, otherwise `member` for organization members or `collaborator` for paid repository-only access. Protect owners, other administrators, automation and uncertain assignments. Use the plan key as `product_scope`.

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,collaborator_seats,pending_invites,product_scope,github_login,last_enterprise_activity
lee@example.com,seat,2025-01-01,false,sample-cloud,101,active,member,4,1,0,cloud-personal,example-lee,2026-12-18
jo@example.com,seat,2025-01-01,false,sample-cloud,102,active,member,4,1,0,cloud-personal,example-jo,2026-07-12
kim@example.com,seat,2025-01-01,false,sample-cloud,103,active,collaborator,4,1,0,cloud-personal,example-kim,
sam@example.com,seat,2025-01-01,true,sample-cloud,104,active,owner,4,1,0,cloud-personal,example-sam,
```

Use independent UTC dates of meaningful work across the enterprise, including private Git and non-browser activity. Never convert a dormant flag into a date. Leave unknown dates blank. `--period` describes actual continuous coverage of that independent evidence, not the age of the license report.

Example `licenses.csv` with just the required report columns:

```csv
GitHub com login,GitHub com verified domain emails,GitHub com member roles,GitHub com enterprise roles,GitHub com user,License type,Total user accounts,GitHub com orgs with pending invites,Enterprise server user,Enterprise server user ids,Visual studio subscription user,Ghe license active
example-jo,jo@example.com,sample-org:Member,Member,true,Enterprise,1,,false,,false,false
example-lee,lee@example.com,"sample-org:Member,other-org:Member",Member,true,Enterprise,1,,false,,false,false
example-sam,sam@example.com,sample-org:Owner,Member,true,Enterprise,1,,false,,false,false
example-kim,kim@example.com,sample-org/example-repo:Collaborator,Outside collaborator,true,Enterprise,1,,false,,false,false
```

Confirm one current login and one matching verified domain email per user. For `cloud-managed`, expect `Repository collaborator` instead of `Outside collaborator`. Stop for pending invitations, Server or Visual Studio subscriptions, GHE.com, ambiguous roles or missing identities. Don't filter out unsupported assignments to make totals match. The import drops logins, repository names and other report-only data. The resulting CSV still contains private roster data.

```sh
seatwise app import code --format github-licenses --roster paid.csv --report licenses.csv --as-of 2026-12-20 --period 120 --out checked.csv
seatwise audit --app code checked.csv --as-of 2026-12-20 --show follow-ups
```

Expect two keeps and two reviews: one inactive member and one collaborator with unknown activity. Neither can generate a worklist item. A snapshot cannot establish usage-based charges across a billing cycle, so these profiles do not project savings. Existing operator-defined GitHub profiles remain separate.

### GitHub Copilot organization activity

Download the [organization activity report](https://docs.github.com/en/copilot/how-tos/administer-copilot/download-activity-report), not an enterprise rollup or a usage metrics export. Use one Business or Enterprise organization and the UTC day of `report_time`. The report has **no organization, immutable ID, email or cancellation status**. Independently verify the organization, complete billing roster, login changes and identity bindings before importing. Protect uncertain assignments.

```sh
seatwise app add github-copilot --plan business --account sample-org \
  --recommended --days 60 --coverage-days 90
seatwise app import github-copilot --format github-copilot --roster billed.csv \
  --report interactions.csv --period 90 --as-of 2026-12-20 --out copilot.csv
seatwise audit --app github-copilot copilot.csv --as-of 2026-12-20
```

`billed.csv` needs one `copilot` add-on per numeric GitHub user ID and an independent date of Copilot usage in `last_active`. Only an explicit `false` in `pending_cancellation` allows the report to supply a date.

```csv
account,user_id,github_login,pending_cancellation,email,license,protected,assigned_on,last_active
sample-org,101,sample-lee,false,lee@example.com,copilot,false,2025-01-01,2026-10-11
sample-org,102,sample-jo,false,jo@example.com,copilot,false,2025-01-01,2026-10-11
```

`interactions.csv` (use UTC timestamps ending in `Z` or `+00:00`):

```csv
report_time,login,last_authenticated_at,last_activity_at,last_surface_used
2026-12-20T10:00:00Z,sample-jo,2026-10-09T00:00:00Z,,Unspecified
2026-12-20T10:00:00Z,sample-lee,2026-12-19T00:00:00Z,2026-10-10T01:00:00Z,IDE
```

This produces one manual add-on proposal and one missing-evidence review. The importer requires one report timestamp and an exact set of unique logins ignoring ASCII case. It discards both roster-only join fields, authentication times and surface metadata. Only `last_activity_at` records interaction. Blanks, malformed values, dates before assignment and timestamps after generation add no evidence.

GitHub [retains activity for 90 days](https://docs.github.com/en/copilot/reference/metrics-data#copilot-activity-report). Events can take 24 hours to appear, and disabled or incomplete IDE telemetry can hide use. Verify independent coverage, including any reporting lag. Both the CSV importer and seats API accept only the last 90 UTC dates including the inventory day. At the default 90-day cutoff a single snapshot can show recent use **but cannot establish inactivity**. The example uses a 60-day policy, not a vendor recommendation. For longer windows use independently collected, dated history in a mapped CSV.

### Microsoft 365 suite licenses

Check the [product identifiers](https://learn.microsoft.com/entra/identity/users/licensing-service-plan-reference), not just the edition name. Each profile covers one tenant-wide SKU, not one purchase order. These keys do **not** cover Office 365, no-Teams or other variants with different identifiers.

| Plan key | `sku_part_number` | `sku_id` |
|---|---|---|
| `spe-e3` | `SPE_E3` | `05e9a617-0261-4cee-bb44-138d3ef5d965` |
| `spe-e5` | `SPE_E5` | `06ebc4ee-1bb5-47dd-8120-11324bc54e06` |

Try the [fictional roster](../examples/microsoft-365.roster.csv) and [license export](../examples/microsoft-365.licenses.json) from the repository or extracted archive:

```sh
seatwise app add microsoft-365 --name productivity --plan spe-e3 \
  --account 10000000-0000-0000-0000-000000000001 --recommended --coverage-days 120
seatwise app import productivity --format microsoft-licenses \
  --roster examples/microsoft-365.roster.csv --report examples/microsoft-365.licenses.json \
  --period 120 --as-of 2026-12-20 --out reconciled.csv
seatwise audit --app productivity reconciled.csv --as-of 2026-12-20 --show follow-ups
```

Six assignment paths account for **five users out of eight enabled units**. Two people have direct assignments, two inherit from one group each, and one has both. Only record 3 is inactive by policy. Records 4 and 5 need investigation for overlapping paths and disabled sign-in respectively. Record 2 has recent use outside the four reported services. The administrator stays protected. No license or invoice changes are proposed.

For your own tenant, generate a blank roster with `seatwise app roster productivity --source microsoft-licenses --out suite.csv`. Use a separate profile and verified account, not the sample tenant. Confirm the following independently:

- Use lowercase, nonzero GUIDs for `account` (Entra tenant, not subscription), `user_id` (Entra object) and assigning groups. Match `email` to the unobscured user principal name, not a mail alias. Confirm the binding has not changed since activity collection.
- Include every effective holder of this SKU once with `license=seat`, `member_status=active` and the actual `assigned_on` date. Record sign-in separately in `account_enabled`. Use `user`, `admin` or `service` for `member_role`. Mark `integration_owner` explicitly and protect all admins, services and integration owners.
- On every row, repeat the UTC `snapshot_date`, both SKU fields, `active_seats` (independent consumed units, including protected and disabled accounts) and `enabled_units` (enabled capacity). Do not infer these totals from the roster.
- In `assignment_paths`, join `direct` and each distinct assigning group GUID with `+`, in any order. Set `services_disabled=true` if **any** path has disabled plans, even if another path enables them. Check effective service access separately.
- Supply the last known UTC dates for Exchange, Teams, SharePoint, OneDrive and `last_other_use` (meaningful use of other entitlements, including desktop apps). `activity_through` is the last day all workloads are covered. `--period` measures independent work history, not the age of the license export. Use the shortest verified coverage across signals. Leave unknown dates blank. Incomplete, future or pre-assignment evidence cannot establish inactivity. A disabled service is not evidence of disuse.

`microsoft-licenses` is an **offline, minimized JSON envelope**, not a raw Graph response. Follow the sample exactly. Collect the selected [subscribed SKU](https://learn.microsoft.com/graph/api/subscribedsku-list?view=graph-rest-1.0) and [users](https://learn.microsoft.com/graph/api/user-list?view=graph-rest-1.0) independently of the roster. Check all pages and retain every [assignment state](https://learn.microsoft.com/graph/api/resources/licenseassignmentstate?view=graph-rest-1.0) for that SKU, including all groups. Set `tenant_id`, `as_of` and `complete: true` only after confirming scope and completeness. Never include credentials, paging links, display names or other SKUs. `LicenseAssignment.Read.All` covers listing SKUs; verify separate directory permissions for the selected user properties. `Reports.Read.All` alone does not prove licensing. Seatwise needs no credentials for these imports.

The selected SKU must be enabled for users with no [warning, suspended or locked-out units](https://learn.microsoft.com/graph/api/resources/licenseunitsdetail?view=graph-rest-1.0). Every path must be `Active` with `error: null` and explicit `assignedByGroup` (`null` for direct). Missing paths, assignment errors or count mismatches stop import. Correct the source rather than omitting problem users. The joined CSV retains roster fields and binding markers, not service plan lists. Keep the original licensing JSONs for [per-path comparison](#compare-connector-outputs).

For an independent [ownership check](#manual-handoff-and-ownership), use `--owner entra` and bound-flat or directory evidence. Set `authority_id` to the tenant GUID and use the same Entra user object ID. A group needs its exact GUID as `grant_id`; direct assignments need distinct direct grant IDs. An email-only grant or a single grant for overlapping paths cannot establish ownership, even for protected users.

Mapped CSV and `signals-v1` are alternatives to the licensing import, not additional proof from Graph. Use only `keep` or `review`. Check group dependencies, device management, security controls, Extra Features, Copilot, mailbox retention and [data consequences](https://learn.microsoft.com/microsoft-365/admin/manage/assign-licenses-to-users) before considering any manual action. Enabled units may span subscriptions and do not establish pricing, renewal quantities or savings. There is no suite activity reader or write path.

#### Collect Microsoft 365 license assignments

Instead of assembling the JSON manually, you can explicitly read **inventory only** from global Microsoft Graph v1.0. This experimental reader handles `spe-e3` or `spe-e5` separately. It reads license properties for **all tenant users**, not just the roster. It never uploads the roster. Use an authorized, independent roster as described above, with `snapshot_date` set to today's UTC date. Keep unknown activity dates blank. In task **13**, choose the profile then **4**, or start offline:

```sh
seatwise app microsoft-licenses productivity --roster suite.csv --check-only
```

The check requires a complete roster and independent counts. It doesn't read credentials, contact Graph or verify the tenant. For an approved read, use a short-lived Graph OAuth token. For app-only access, `Organization.Read.All` covers the [tenant ID](https://learn.microsoft.com/graph/api/organization-list?view=graph-rest-1.0) and [subscribed SKUs](https://learn.microsoft.com/graph/api/subscribedsku-list?view=graph-rest-1.0); use `User.Read.All` for [user properties](https://learn.microsoft.com/graph/api/resources/user?view=graph-rest-1.0). Verify full license visibility. For delegated work or school access, check the required directory roles and least permissions for all three endpoints, including `LicenseAssignment.Read.All` for SKU listing. No write scope or reporting token is needed.

```sh
seatwise app microsoft-licenses productivity --login
seatwise app microsoft-licenses productivity --roster suite.csv --out licenses.json
seatwise app microsoft-licenses productivity --logout
```

`--login` stores an unverified token in the OS credential manager for this tenant and SKU, separate from app roles and Copilot. Only `--out` contacts Graph. Forget the token before changing the profile and revoke it upstream separately.

Seatwise checks the organization, reads the selected SKU before and after paging through users, and compares [effective licenses](https://learn.microsoft.com/graph/api/resources/assignedlicense?view=graph-rest-1.0) with every direct and inherited assignment path for that SKU. Each effective disabled plan must appear on at least one path, and a plan disabled on all paths must appear in the effective list. Overlapping paths still require review. A missing path, conflicting sign-in status, changed total, ambiguous subscription, changed roster or incomplete read stops collection.

A successful read creates a new private JSON file containing only the selected SKU and its holders, including protected and sign-in-disabled users. Keep the printed SHA-256 separately. Graph can [lag recent changes](https://learn.microsoft.com/graph/api/user-list?view=graph-rest-1.0); matching totals are not an atomic snapshot or proof of ownership.

Use the saved file with `app import --format microsoft-licenses`, the same roster, the actual UTC collection day and the verified period of independent activity. Never relabel an older activity report to match a new license read. Use offline import for historical snapshots or larger tenants. Limits: 1 to 50,000 holders, one SKU listing page per read, up to 1,000 user pages, 10 MiB per response, 128 MiB across user pages and 64 MiB each for roster and saved report.

#### Join Microsoft 365 service activity

To avoid copying four dates per person, add the [Graph v1.0 active user detail CSV](https://learn.microsoft.com/graph/api/reportroot-getoffice365activeuserdetail?view=graph-rest-1.0) to the license import. In guided setup choose **13**, the profile and **3**, then opt in to the additional CSV. With the fictional `productivity` profile above:

```sh
seatwise app import productivity --format microsoft-licenses \
  --roster examples/microsoft-365.roster.csv --report examples/microsoft-365.licenses.json \
  --graph-usage examples/microsoft-365.usage.csv --period 180 --as-of 2026-12-20 \
  --out with-usage.csv
```

Use a period export, not the single-day report. Collect it separately with `Reports.Read.All` and the appropriate reporting role. Match **Report Refresh Date** to the license snapshot and roster, not the download date. Confirm the tenant and continuity of each principal independently: the report does not prove either tenant or Entra object ID. Include every licensed principal exactly once, including protected accounts. Other tenant users can appear but are not added to the inventory.

Keep all five headers. Leave Exchange, Teams, SharePoint and OneDrive dates blank to fill them, or supply dates that agree exactly as in the [sample](../examples/microsoft-365.usage.csv). Each service needs its license flag, assignment date and last activity column. Deleted users, missing or invalid dates, unconfirmed licenses and activity before service assignment leave the affected dates unknown. Conflicting roster dates, missing users and duplicate principals stop the import. **Always supply `last_other_use` independently**, leaving it blank if unknown. Graph service dates cannot establish desktop, security or device use.

Use the actual Graph period (30, 90 or 180 days), covering all policy windows. Check `app check PROFILE` for the available choices (`graph_usage_periods` in the native source's JSON); no choice is available beyond 180 days. Verify the period yourself when the CSV omits it. Keep `coverage_days` at the shortest confirmed continuous coverage across all workloads. The combined file contains normalized dates and the same licensing markers, not the original CSV or proof of its origin. Keep the inputs privately for replay.

To check an updated activity collector, choose **31** and **Microsoft 365 Graph activity CSVs**, or supply two exports from the same frozen report:

```sh
seatwise app compare-connector productivity --format microsoft-usage \
  --roster examples/microsoft-365.roster.csv --licenses examples/microsoft-365.licenses.json \
  --reference examples/microsoft-365.usage.csv --candidate candidate.usage.csv \
  --period 180 --as-of 2026-12-20 --json
```

Copy the sample usage CSV to `candidate.usage.csv` and reorder only the data rows. Expect five assignments and zero changes. Add an Exchange activity date of `2026-12-16` to the protected administrator's blank cell. Expect **one** changed assignment (exit 3), even though the person stays protected. A conflict with a nonblank roster date stops comparison (exit 1). Only normalized service dates for that SKU are compared. This does not compare all raw tenant activity, prove the identity behind a principal name or establish that either collector is complete.

#### Combine E3 and E5 in one tenant

Create one `spe-e3` and one `spe-e5` profile with the **same tenant GUID** and different workspace keys. Save each profile's own dated `microsoft-licenses` output as its inventory. For example, with profile keys `east` and `west`, run `seatwise audit --all --only east,west`. Seatwise counts the two SKUs separately and excludes both from financial estimates.

Both imports must cover the same UTC day. Repeated Entra object IDs **or** normalized principal names stop consolidation, even for protected people. A person may have overlapping grants during a transition. Investigate those assignments with individual audits instead of deleting rows to make the totals fit. A second order for the same SKU, generic suite profiles, mapped CSVs and activity-only imports cannot establish separate editions. Filtered audits cannot detect overlap with omitted profiles.

### Offline Microsoft Graph reports

```sh
seatwise app add microsoft-teams --name meetings
seatwise app import meetings --roster trusted.csv --report teams.csv --period 180 --as-of 2026-12-20 --out dated.csv
seatwise audit --app meetings dated.csv --as-of 2026-12-20
```

Configure license rules first. Use Graph v1.0 [Teams user activity detail](https://learn.microsoft.com/graph/api/reportroot-getteamsuseractivityuserdetail?view=graph-rest-1.0) or [Microsoft 365 active user detail](https://learn.microsoft.com/graph/api/reportroot-getoffice365activeuserdetail?view=graph-rest-1.0) from the same trusted tenant. The import never contacts Graph. Supply the actual period in days (7, 30, 90 or 180; at least the inactivity window) and a roster dated at **Report Refresh Date**, not today. The suite report may omit the period, so independently confirm it. Match the roster email to the exact unobscured User Principal Name and, for Teams, supply matching `user_id`. No aliases or partial identity matches. Exclude the catalog activity columns from the roster; the importer adds those dates, not event counts.

Use the four-service `graph` mapping only when Exchange, Teams, OneDrive and SharePoint cover the license's meaningful use. It is not the `spe-e3` or `spe-e5` licensing import. Otherwise map your own evidence. Don't count Teams twice if bundled. Missing usage, deleted users and unconfirmed service licenses don't establish inactivity. Check subscription ownership and completeness separately: dates, period and workspace markers bind local files, not vendor provenance. Keep the output private and use it only as CSV input, not a spreadsheet.

For [Microsoft 365 Copilot usage detail](https://learn.microsoft.com/microsoft-365/copilot/extensibility/api/admin-settings/reports/copilotreportroot-getmicrosoft365copilotusageuserdetail), use a separate roster of licensed add-ons. This report excludes unlicensed Copilot Chat. Neither Copilot profile accepts account or base-suite removal rules.

```sh
seatwise app add microsoft-365-copilot --name assistants --recommended --coverage-days 180
seatwise app import assistants --roster addons.csv --report usage.csv --period 180 --as-of 2026-12-20 --out joined.csv
seatwise audit --app assistants joined.csv --as-of 2026-12-20
```

Use one Graph v1.0 CSV period (90 or 180 days; D7 and D28 cannot cover the minimum 30-day policy). Supply the actual refresh date and exact visible principals. The roster uses `license=copilot` and omits `last_copilot_activity`. Seatwise takes `Last Activity Date`, not a prompt count or the report date. Word and Teams Copilot date headers identify the report. A blank aggregate, a later or malformed feature date, or positive counts with an aggregate outside the report window leaves the signal unknown. The CSV has no immutable ID: independently check identity and reassignment history.

### Explicit read-only activity enrichment (experimental)

Use only after authorizing the integration. No background reads. `app login` uses a hidden prompt and the native credential manager. Only an explicit fetch sends a token to the vendor. Seatwise doesn't upload the roster file, but ClickUp, [Zendesk](#read-zendesk-agent-access) and [Google Workspace with `--google-licenses`](#complete-a-workspace-edition-with-directory-lookups) send roster IDs. `app logout` forgets the local credential; separately revoke it with the vendor.

In a terminal choose **13**, enter an account-bound profile, then choose **4** to see the reader's scope and permissions. Storing a token and fetching activity are separate operations. You can correct the operation, missing input paths, UTC roster date and output choice before confirmation. Use the actual date required by the reader. `:deliver` is available only with an inbox and a date of today or yesterday UTC. Press Enter to cancel.

Check the account, independent signals and UTC date before confirming a fetch (default **no**). The reader may retrieve data for the whole account, not just the people in the roster. To save a new private CSV, supply a filename. Audit it with the matching date or set it as the saved source in `app edit`. For scripted collection:

```sh
seatwise app add google-workspace --name office --account C123 --plan business-standard --recommended --coverage-days 120
seatwise app fetch office --roster trusted.csv --as-of YYYY-MM-DD --check-only
seatwise app login office
seatwise app fetch office --roster trusted.csv --as-of YYYY-MM-DD --out enriched.csv
seatwise audit --app office enriched.csv --as-of YYYY-MM-DD
seatwise app logout office
```

For totals only, replace the `--out` fetch and subsequent audit with `seatwise app fetch office --roster trusted.csv --as-of YYYY-MM-DD --audit`, or enter `:audit` instead of a filename. **This still reads the credential and contacts the vendor.** It applies the same local dependencies and pricing as a single-profile audit, without saving an inventory, changing your saved source or displaying individual assignments.

For a profile with a dedicated inbox, use [`--deliver` or `:deliver`](#deliver-an-inventory) instead to fetch and publish a fresh private inventory in one operation. Choose exactly one destination per fetch.

After the vendor responds, Seatwise rechecks the profile settings, exact roster bytes and the reader's UTC date rule. For compatible profiles, [require agreement with a separate report](#require-a-report-during-collection) to check that input too. If a check fails, it discards the result without printing audit totals, saving a CSV or publishing to the inbox. Review the inputs before fetching again.

Use **Check a roster offline without a token** or `--check-only` instead of `--out` before login. This checks the inventory date, mapped headers, account and stable identity relationships. It reports the number of assignments missing independent activity, not names or dates. Missing activity values remain unknown. It neither opens the credential store nor writes a file. A live fetch repeats these checks before reading the token. Neither operation establishes that the roster is complete, grants are safe or the evidence covers the policy window.

Replace the fictional account and dates. Use today's UTC inventory except for [Claude Enterprise](#claude-enterprise-activity), [Gong](#gong-daily-call-activity), [Zoom](#zoom-host-reports), [Slack Enterprise+](#slack-enterprise-member-activity) and Microsoft 365 Copilot. Include stable `user_id` and `account` columns from an independently verified directory join, plus the independent activity columns shown by `app check PROFILE`. Omit the API-supplied column. Input must be trusted: the new private CSV preserves input fields and is for import, **not opening as a spreadsheet**. Confirm permission to read all pages and protect the output like the original. Never use a username prefix to match accounts.

- Google Workspace: use the actual `C...` customer ID and a Directory API OAuth access token with `admin.directory.user.readonly`. Ordinary fetches check returned customer and email, protect administrative, suspended and archived accounts and append `last_login`. Bulk logins may be inaccurate. This read does not send roster IDs or establish paid membership.
- [Slack Enterprise+](#slack-enterprise-member-activity): use `--account E...` and an organization user token with `admin.analytics:read` for yesterday's member snapshot. This does not use workspace access logs or billing flags.
- [Outreach](#outreach-unlocked-seats): use `users.read`, verify the token's organization separately and supply `last_outreach_activity` for all unlocked seats. The reader appends `last_sign_in`, not a last-work date.
- [Salesforce](#read-salesforce-logins): verify the production My Domain, organization and API access. Match all active users, including protected accounts, to their base license IDs. Supply independent `last_active`; the reader appends `last_login`.
- [ClickUp Enterprise](#clickup-workspace-members): use a Workspace-authorized OAuth access token, numeric `team_id` and complete roster with independent `last_workspace_work`. The reader appends `last_active`.
- [Zendesk Suite and Support](#read-zendesk-agent-access): use `users:read` OAuth access and a counted paid roster with independent `last_agent_work`. The reader appends `last_login_or_api`.
- Slack: `--account T...` with `pro`, `business-plus` or the corresponding [Fair Billing](#slack-fair-billing) key. Use a workspace user token with the broad `admin` scope or offline CSV if that scope is inappropriate. [Token identity](https://docs.slack.dev/reference/methods/auth.test/) must match the workspace. Not for Grid or org tokens. Seatwise requests access logs, discards IP/device details and appends the latest `last_access` per stable ID.
- GitHub Copilot: `--account example-org --plan business` or `enterprise`, GitHub.com organization owner with read access to Copilot seats (classic token: `read:org`). Use the organization login and numeric assignee IDs. Each billed ID must occur exactly once in both sources. Pending cancellations are protected. Corroborate `last_copilot_activity` with independent Copilot usage, not commits or GitHub logins.
- GitLab.com: `seatwise app add gitlab --plan premium --account 42` (replace `42` with the numeric top-level group ID). Premium or Ultimate only. Use a group Owner's [read-only API token](https://docs.gitlab.com/api/rest/authentication/) with `read_api`. Supply one row per billed numeric user ID, including the group ID in `account`. Protect owners and automation in the roster. The reader requires exact ID coverage, matching emails where returned and complete pagination counts (at most 10,000 members). Invited, non-removable, non-active and unfamiliar membership types stay protected. No membership changes, account suspension or deactivation.
- Microsoft 365 Copilot: commercial Graph v1.0 only. Set `--account` to the lowercase Entra tenant GUID when creating the profile. Use a matching `account`, lowercase Entra object GUIDs in `user_id`, and an independent Copilot date in `last_active`. `app fetch` checks the [tenant](https://learn.microsoft.com/graph/api/organization-list?view=graph-rest-1.0), reads the D180 report and checks the exact licensed roster against [directory IDs and UPNs](https://learn.microsoft.com/graph/api/user-list?view=graph-rest-1.0). Use **the actual report refresh date** for both the roster and `--as-of`, even if delayed. A historical report is not a fresh worklist. Confirm UPNs were not reassigned between the report and the directory read.

GitLab's `last_gitlab_activity` takes `last_activity_on` or a later UTC `last_login_at`. Missing or unusable activity dates stay blank even with a login. These account signals cannot establish use in a particular group. Independently supply `last_active` for that namespace. Verify [SCIM and SSO](https://docs.gitlab.com/user/group/saml_sso/scim_setup/) before a group review. Removing access cannot erase a previous [peak seat count](https://docs.gitlab.com/subscriptions/quarterly_reconciliation/).

The Microsoft 365 Copilot reader needs `Reports.Read.All` plus `User.Read` and `User.ReadBasic.All` for delegated work/school access (with appropriate directory and reporting roles), or `Organization.Read.All` and `User.Read.All` alongside `Reports.Read.All` for application access. It reads directory-wide IDs and principal names, not just licensed users. If this is inappropriate, use a separate offline profile without `--account`. The reader rejects redirects and requires an exact refresh date, a report of at most 64 MiB and complete identity coverage. Only trusted roster fields and the activity date plus binding markers are written.

No matching activity leaves the field blank, never proof of inactivity. Readers require an independent signal alongside the API column. Inconsistent tenant or identity, rate limiting, malformed responses or exceeding the 100-page limit fail without saving a partial roster. Audits recheck account, stable ID format and consistency, required protection and independent signal columns, and the exact `seatwise_app,seatwise_as_of,<API signal>` suffix. These are consistency checks, not proof of authenticity. Use a mapped export if the endpoint isn't available. No reader changes licenses.

### Zoom Workplace licenses

Use `pro-workplace`, `business-workplace` or `enterprise-workplace` for **one paid Workplace subscription**. These are Seatwise workflow keys, not separate Zoom editions. The existing `pro`, `business` and `enterprise` keys retain operator-defined policies, not these checks. They reject the four eligibility columns below rather than silently ignore them. Neither workflow changes licenses.

```sh
seatwise app add zoom --name calls --plan pro-workplace --account 87654 --recommended --coverage-days 120
seatwise app roster calls --out calls.csv
```

Map [Users and Pending](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0061789) into the starter CSV. Confirm **all currently assigned paid licenses** independently, including protected users. Repeat that count in `licenses_assigned`, not purchased stock or the number of hosts in a usage report. Set `single_paid_plan=true` only after checking the subscription and ruling out trials or duplicate plans. Stop for pending invitations or non-active paid assignments. Exclude existing Basic and unassigned users. Use the numeric account number, stable 22-character Zoom user IDs and the actual license assignment date. Protect owners, administrators, privileged custom roles (map to `admin`), integrations and service accounts (`service`).

Synthetic `calls.csv`:

```csv
email,license,assigned_on,protected,account,user_id,product_scope,single_paid_plan,snapshot_date,member_status,member_role,licenses_assigned,pending_invites,activity_through,basic_ready,dependent_addons,meetings_cleared,recordings_cleared,last_active,last_hosted,last_paid_feature
lee@example.com,licensed,2025-01-01,false,87654,aaaaaaaaaaaaaaaaaaaaa1,pro-workplace,true,2026-04-30,active,member,5,0,2026-04-30,true,false,true,true,2026-04-25,2026-04-20,2026-01-05
kim@example.com,licensed,2025-01-01,false,87654,aaaaaaaaaaaaaaaaaaaaa2,pro-workplace,true,2026-04-30,active,member,5,0,2026-04-30,true,true,true,true,2026-01-12,2026-01-10,2026-01-07
sam@example.com,licensed,2025-01-01,false,87654,aaaaaaaaaaaaaaaaaaaaa3,pro-workplace,true,2026-04-30,active,member,5,0,2026-04-30,,false,true,true,2026-04-10,2026-04-10,2026-01-05
jo@example.com,licensed,2025-01-01,false,87654,aaaaaaaaaaaaaaaaaaaaa4,pro-workplace,true,2026-04-30,active,member,5,0,2026-04-30,true,false,true,true,2026-04-25,2026-04-22,2026-04-21
pat@example.com,licensed,2025-01-01,true,87654,aaaaaaaaaaaaaaaaaaaaa5,pro-workplace,true,2026-04-30,active,owner,5,0,2026-04-30,,,,,,,
```

Supply the latest general activity, actual hosting and independently verified paid-feature use since assignment. Include hosting and paid use in `last_active`. Confirm complete coverage through `snapshot_date` in `activity_through`. Missing evidence is not proof of disuse. Alternatively, supply the last three columns via `signals-v1`, or use `--host-periods` at setup and [host reports](#zoom-host-reports) for the interval instead of `last_hosted`. The reader supplies none of the eligibility checks.

Before proposing `licensed` to `basic`, Seatwise requires all four checks on the same inventory. Leave unknowns blank for review.

- `basic_ready=true`: confirm [Meetings Basic permissions](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0075916), the 40-minute limit, all other features lost and reassignment constraints. An unassigned user without Basic cannot host.
- `dependent_addons=false`: check [license dependencies](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0064911), including Zoom Webinars and Large Meeting. Removing the base may also remove these entitlements.
- `meetings_cleared=true`: confirm future meetings, recurring series, delegates and alternative hosts can continue as intended.
- `recordings_cleared=true`: confirm [cloud recording access](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0067567), retention and ownership with the administrator. Never include meeting contents or recording URLs.

Use [independent grants](#compare-assignment-owners) for upstream owners. Check SAML rules, group dependencies and renewal minimums separately. Optional fictional terms for `seatwise.d/calls.toml`, **only** for prepaid licenses with uncapped, no-cost Basic permissions. Supply the actual positive renewal minimum and purchased quantity. Leave pricing off if the agreement doesn't fit.

```toml
[contract]
currency = "USD"
model = "prepaid"
tiers.licensed = { monthly_cents = 1600, purchased = 6, minimum = 3 }
tiers.basic = { monthly_cents = 0, unlimited = true }
```

Run `seatwise audit --app calls calls.csv --as-of 2026-04-30 --show follow-ups`. Expect one underutilized host eligible for manual review of a downgrade, two blocked by add-on or Basic evidence and two kept. USD 96 monthly stays unchanged. The USD 384 potential annual reduction at renewal splits evenly between existing unused capacity and the proposal. Confirm [contract changes](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0065952) separately; an assignment change is not an invoice reduction.

### Zoom host reports

Keep using `--recommended` alone for mapped `last_hosted` dates. To use the experimental [Zoom v2 active and inactive host reports](https://developers.zoom.us/docs/api/meetings/#tag/reports/GET/report/users), choose the host-period option in guided setup or add `--host-periods`. Start with a single Pro, Business or Enterprise subscription and replace the example account **number**, not the OAuth account ID. This example is offline:

```sh
seatwise app add zoom --plan pro --account 12345 --recommended --host-periods --coverage-days 120
seatwise app check zoom --json
seatwise app fetch zoom --roster hosts.csv --as-of YYYY-MM-DD --check-only
```

Use **yesterday UTC** for the inventory date. Confirm reports are complete through that day and use the shortest verified continuous coverage across the signals (at most 120 days). Example `hosts.csv`:

```csv
account,user_id,email,license,protected,assigned_on,last_active,last_paid_feature
12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2025-01-01,2025-11-01,
```

Include every paid host exactly once with a 22-character URL-safe Zoom user ID, matching email and `licensed` assignment. Confirm current licenses and protect administrators, service accounts, add-ons and exceptions independently. The reports do not establish roles or feature dependencies. Supply actual activity and paid-feature dates since assignment, not buffered login timestamps. Blank paid-feature evidence means **no downgrade**. Use separate mapped evidence for mixed subscriptions, other entitlement types or uncertain report coverage.

For an explicitly authorized read, use `app login zoom` with an [account-level OAuth](https://developers.zoom.us/docs/api/using-zoom-apis/) admin token with `user:read:user:admin` and `report:read:list_users:admin`. Use `app fetch` as above with `--out enriched.csv` instead of `--check-only`. The reader checks the account number and UTC/GMT caller timezone via [GET /users/me](https://developers.zoom.us/docs/api/users/#tag/users/GET/users/{userId}), protects the caller and rejects a returned duplicate-plan list. Confirm the reporting timezone is also UTC. The only other requests are account-wide `GET /report/users`, active and inactive for five consecutive 24-day ranges, at most 100 report pages total. No roster identifiers are sent. Missing paid users, mismatched identities, types or dates, inconsistent totals and overlapping active/inactive results stop the read.

`last_host_period_end` is the last day of the newest range with a positive meeting count. No positive range or a range starting before assignment leaves it blank. In a Zoom profile, this column always uses the same intervals, even for local CSVs. The oldest period ends 96 days before the inventory date, so choose a hosting window of 30-96 days. At a 90-day cutoff, a range spanning ages 72-95 days needs review. Detailed JSON gives `period_start`, `period_end` and `last: null`; `recent` is null for a range crossing the cutoff. The aggregate `last_active` is blank unless an exact latest date is known.

Recent hosting alone does not prove paid-feature use. The only suggested change is a **manual** `licensed` to `basic` transition. Confirm [Meetings Basic permissions](https://support.zoom.com/hc/en/article?id=zm_kb&sysparm_article=KB0064911), the 40-minute limit, dependent webinars, recordings and scheduled meetings. Unassigned users cannot host. Never substitute unlinking, deactivation or deletion.

### monday Work Management

Use `monday` only after confirming **one paid Work Management product** on Basic, Standard, Pro or Enterprise. Account [user types](https://support.monday.com/hc/en-us/articles/360002144900-User-types-explained) don't establish product assignments on a multi-product account. Exclude trials, mixed products, custom roles and accounts with pending invitations from this workflow. Confirm scope independently; the API cannot do this for you.

```sh
seatwise app add monday --plan standard --account 7002 --recommended --coverage-days 120
seatwise app roster monday --source api --out members.csv
seatwise app fetch monday --roster members.csv --as-of YYYY-MM-DD --check-only
```

Fill the roster before the offline check. Use today's UTC date, the numeric account and user IDs, and one `seat` row per active paid member or admin. Protect admins, automation owners and exceptions. Repeat the independent counts from administration and billing on every row:

```csv
email,license,assigned_on,protected,account,user_id,member_status,member_role,active_seats,active_guests,active_viewers,seats_used,pending_invites,product_scope,last_board_work
lee@example.com,seat,2025-01-01,true,7002,101,active,admin,3,7,2,4,0,work-management-only,
jo@example.com,seat,2025-01-01,false,7002,102,active,member,3,7,2,4,0,work-management-only,2026-01-01
kim@example.com,seat,2025-01-01,false,7002,103,active,member,3,7,2,4,0,work-management-only,2026-01-01
```

`active_seats` counts the three individuals, not the purchased block. Count guests and viewers separately, never as additional rows. Under [guest pricing](https://support.monday.com/hc/en-us/articles/360000305419-Pricing-for-guests), Basic has no guests, Pro and Enterprise add no guest units, and Standard adds one unit per complete group of four. Seven guests make `seats_used` four in this example. An eighth makes it five. Neither number establishes a price or an invoice reduction.

For offline audits use `--source mapped` and also supply `last_account_day`, or send both dates via `signals-v1`. `last_board_work` is independently dated, attributable work such as an authored board update. The [Activity Log export](https://support.monday.com/hc/en-us/articles/115005310745-The-Activity-Log) omits some actions. Do not use an empty log to infer inactivity. Account use without recent board work needs review. Missing, malformed or future dates stay unknown. The account day has no time zone, so Seatwise also asks for review when either adjacent UTC day would change recency or cross assignment.

For an explicitly authorized read, use `app login monday` with an [OAuth 2.1](https://developer.monday.com/apps/docs/oauth-2-1) **access token** with `users:read` and full account visibility, not a refresh token. Replace `--check-only` with `--out joined.csv` and audit that file with the same date. No automatic token renewal. The reader posts only a GraphQL query and page parameters to `https://api.monday.com/v2`, pinned to [2026-10](https://developer.monday.com/api-reference/docs/api-versioning). It requests active and pending [users](https://developer.monday.com/api-reference/reference/users) including guest and viewer identities, in pages of 200. The final short or empty page must arrive within 100 requests. Version drift, query errors, warnings, unconfirmed users, unexpected kinds or inconsistent identities and counts stop the read. Only the roster, binding columns and the calendar date of `last_activity` (`YYYY-MM-DDT00:00:00`) are saved.

No changes or pricing. Before any separate manual decision check board ownership, automations and the upstream owner. [Enterprise SCIM](https://support.monday.com/hc/en-us/articles/360021861660-SCIM-Provisioning-Custom-Setup) deprovisioning can deactivate the account.

### Miro Enterprise

For offline use, map `last_miro_activity` and a separate `last_active` date from a trusted source. Miro's [admin guide](https://help.miro.com/hc/en-us/articles/360017571474-User-management-overview-on-Enterprise-Plan) describes Last activity as opening a board within the subscription and uses a 90-day activity window. It describes the downloaded CSV as including last login. Don't assume these dates are interchangeable or that a board view required editing rights.

Only declare `enterprise-flp` after confirming the [Flexible Licensing Program](https://help.miro.com/hc/en-us/articles/360018622159-License-management-on-the-Flexible-Licensing-Program-FLP) applies. For example, `seatwise app add miro --plan enterprise-flp --recommended --coverage-days 90` suggests reviewing `collaborate` or legacy `full` for a move to `free-restricted` when both signals are stale. Never substitute `free`, which can automatically upgrade. Check editing, board ownership, [SCIM defaults](https://help.miro.com/hc/en-us/articles/37593868431378-SCIM) and automatic upgrades first. Other plans, including `enterprise` without confirmed FLP, support only keep rules. No Miro access changes are executed.

To use the optional [organization members reader](https://developers.miro.com/reference/enterprise-get-organization-members), add `--account 42` at setup, replacing `42` with the numeric organization ID. Use an Enterprise Company Admin's `organizations:read` token with the explicit login and fetch commands above. Supply one row for **every active organization member**, including protected accounts. Use numeric `user_id`, matching `account`, email, assignment date and independent `last_active`. Omit `last_miro_activity`. Use the REST v2 `license` values with underscores changed to hyphens, e.g. `free_restricted` becomes `free-restricted`. Don't guess that `standard` means Collaborate: use mapped CSV for independently verified `collaborate` assignments.

The reader requests active members in pages of 100 and checks IDs, email, license and any returned assignment date against the roster. An unknown license or inconsistent population stops the fetch. The UTC date of `lastActivityAt` supplies `last_miro_activity`; absent dates remain unknown. Anyone other than an internal user with an explicitly empty admin role list stays protected. Confirm billing coverage separately, including any paid assignments outside the active member list.

### Gong daily call activity

Use `seatwise app add gong --account us-12345` with the **company label** from your authorized OAuth `api_base_url_for_customer`, not a URL or workspace ID. The experimental reader supports only `https://us-<digits>.api.gong.io`. Confirm the token and company independently. Use `app login gong` with a tech-admin approved OAuth token scoped to `api:stats:user-actions`, not an unrestricted access key. `app fetch gong` sends a [read-only Stats query](https://help.gong.io/apidocs/retrieve-activity-by-date-range-grouped-by-time-periods) by POST with `DAY`, a date range and optional pagination cursor. It reads company-wide activity without sending roster IDs. Use mapped CSV instead if that scope is inappropriate.

Supply a trusted roster with the same label in `account`, exact numeric Gong IDs in `user_id`, and independent `last_active` dates covering non-call use. Protect admins and automation. Omit `last_gong_activity`. Use a **completed** UTC day for `--as-of`, not today. Wait until after [00:30 the next day in Gong's company time zone](https://help.gong.io/apidocs/stats). The reader requests 120 company days through that date (exclusive end the next day), for inactivity windows of 30-118 days. It requires continuous daily boundaries covering the UTC cutoff; for company days ending before UTC midnight, use a mapped export.

Hosting, attending, listening, sharing, commenting, giving or requesting feedback, reviewing and filling out scorecards count. Receiving feedback alone does not. Seatwise uses the latest possible UTC date of a positive day, not an exact event time. A positive day crossing the inventory cutoff, a user absent from the results or no qualifying activity leaves the signal blank. No matching users, incomplete pages or conflicting IDs stop the import. Recheck recording ownership, other Gong features and any linked workspaces before a manual decision.

## Portfolio audits

When all profiles have saved sources, the interactive home screen computes an offline overview on entry. Type `:refresh` to reread the local profiles and inventories, not to fetch vendor data. Type `:list` to see profile keys, workspaces, plans and owners. Enter a key to audit it or choose **3** for all subscription details. `seatwise review --app sales` opens a fresh profile review without generating a worklist. Redirected output defaults to totals only.

The table shows up to five applications, ranked by manual reviews and then proposals. Choose **33** for the complete [application overview](#compare-applications). Counts and forecasts above and below the table cover the whole portfolio, not just those five. Reclaimable seats cover priced prepaid stock only (`-` means none measured). Monthly costs, next-month changes and potential annual changes at renewal are separate for each currency. For example, a required top-up can make next month more expensive even when renewal would cost less. Check the inventory dates and choose **6** for all notice deadlines, including overdue notices.

```sh
seatwise audit --all --export portfolio.json
seatwise audit --all --only design,training --export selected.json --report-details records
seatwise audit --all --scheduled --export fresh.json
seatwise report --all --export overview.html
seatwise report --all --only design,training --export subscriptions.csv
seatwise app history earlier.json portfolio.json --dashboard history.html
```

`report --all` uses the same offline audit and accepts `.html`, `.csv` or `.json`. The HTML dashboard groups estimates by currency and expands each priced profile's seat counts. The CSV contains one row per subscription plus one financial row per [shared agreement](#shared-commercial-agreements); blank costs are not zero. Neither format contains per-person details. `audit --all` can export the same formats for an ordinary summary; scheduling and detailed output require JSON. History takes only aggregate JSON, not a CSV, dashboard or worklist. Reports expose internal profile keys and commercial terms, so keep them private.

Every profile needs its own saved dated CSV or trusted inbox. `--only` selects specific profile keys. Use a unique workspace per subscription. Duplicate workspaces or byte-identical inventories within one application stop consolidation. Vendor accounts must also be distinct except for separately reconciled [Google Workspace editions](#combine-editions-for-one-google-customer) or [Microsoft 365 E3 and E5](#combine-e3-and-e5-in-one-tenant). Independently check for overlapping bundles and differently formatted copies: Seatwise cannot discover them. Use single-profile audits for overlapping subscriptions. Never price a bundled add-on twice.

Counts are **assignments, not unique people**. Each entry retains its own evidence date and inventory. The portfolio shows only priced subscriptions in each currency subtotal and counts missing estimates separately. For per-assignment billing the annual equivalent is twelve next-month reductions, not additional savings. For prepaid billing next-month savings can be negative due to top-ups. Review deadlines within 90 days, including overdue notices. `--show changes` reveals emails and evidence; `--show proposals` omits them. JSON defaults to totals. Use `--report-details proposals` for proposed changes, `follow-ups` for manual reviews only, or `records` or `emails` for all records. Summaries and follow-ups cannot be selected with `review --from`. Figma uses its own People engine; [save evidence per profile](#save-figma-evidence) instead of passing global directory or activity flags to a portfolio.

**Prepaid capacity** counts each tier separately before adding the counts. In the `training` example, seven purchased seats include two already unused. The proposals free two pro seats but consume one unused basic seat and need one extra basic purchase. That leaves three reusable seats, not four. Surplus pro seats cannot offset the basic purchase. Blank capacity means no prepaid estimate, not zero. **Planned growth** shows the separate monthly cost avoidance only for subscriptions with forecast additions. Do not add it to invoice or renewal savings.

Portfolio JSON version 3 adds `renewal_split` to each priced subscription and its currency total, alongside version 2's `prepaid` and `growth` subtotals. The version of individual audit entries is unchanged. History also reads versions 1 and 2, reconstructing capacity and growth totals from recorded data if necessary. Older reports have no renewal breakdown. Seatwise never substitutes current prices or profiles.

The CLI and [offline Rust library](../CONTRIBUTING.md#use-the-audit-library) exchange the same aggregate JSON (versions 1-5, up to 16 MiB per report). History rejects repeated JSON keys, positional records, unexpected financial fields and inconsistent totals before showing any run. Verify the source separately: a consistent file does not prove that the supplied inventory or prices were accurate.

For [one-shot scheduling](reports.md#schedule-an-offline-audit) use a new summary filename every run. All inputs must be from today or yesterday UTC. No network calls, prompts, writes to vendors or automatic handoffs. Exit 3 means proposals, reviews, evidence gaps, withheld estimates or a notice deadline needing attention. Missing inputs, duplicate coverage or a stale scheduled export fail the batch without a partial report. Use `app history` with one aggregate report per UTC run date and the same set of subscriptions. It displays counts and financial projections in date order, not realized savings.

### Compare applications

Choose **33** or run the following from a configured workspace:

```sh
seatwise report --all --by-application
seatwise report --all --by-application --json
seatwise report --all --by-application --export applications.html
seatwise report --all --only east,west --by-application --export applications.json
```

Each catalog key has one row, even when it covers several subscriptions, editions or currencies. All `custom` profiles share one row; use `--only` to select related profiles. Check the oldest and newest inventory dates before comparing results. **Assigned** counts accepted assignments, including excluded Figma guests. It is neither the number of distinct people nor the number of paid licenses. Quarantined rows are separate. A proposal is not necessarily a freed seat.

For example, two workspaces sharing a USD 95 monthly invoice contribute USD 95 **once**, after fees and minimums. If both use the same application, the application gets that estimate. If one uses Gong and the other is custom, neither gets an invented share. The estimate appears in `cross_application` and is already included in the portfolio's `currencies`. Selecting only one member leaves its decisions visible but its price unknown. A missing price is not zero.

In `application_overview` JSON v1, `activity_gaps` counts subscriptions with incomplete coverage, not people. Each entry in `applications` separates its own `currencies` (amounts in hundredths), the subscription count `priced_across_applications` and `without_estimate`. Its `prepaid` inventory includes finite stock on priced shared invoices, even when the price cannot be divided. Do not add those counts to currency-level stock. The ordinary HTML report and historical dashboards also show a grouped table when an application has multiple subscriptions.

`--json` prints the overview. `--export` in this mode accepts a new private `.html` or `.json` file. In **7**, enter `:apps` before the path. The standalone HTML separates the forecast by currency, assignments by inventory date, evidence and pricing gaps, and finite prepaid stock. A product with no individual estimate can still appear in the assignment and coverage tables. Check **Priced across applications** before interpreting a missing price.

Neither grouped output names people, workspaces, profiles, tiers or agreements. Product names, commercial figures and small counts can still be sensitive. Keep the file private. Use the regular `report --all --export portfolio.json` for history and scheduled scope checks; the grouped file cannot establish which subscriptions were present.

### Compare portfolio runs

Use **8** at home or supply private summary files in any order:

```sh
seatwise app history earlier.json later.json --dashboard comparison.html
seatwise app history earlier.json later.json --json
seatwise app history earlier.json later.json --by-application --json
seatwise app history earlier.json later.json --by-application --dashboard applications.html
```

Each comparison subtracts the earlier run from the next supplied run. Missing days aren't filled in. Check how many inventory dates stayed the same or went backwards before interpreting the differences. A policy edit alone can change proposal counts. A fee increase can raise the monthly forecast even if no assignments changed.

For each currency, Seatwise compares costs only if the **same application/workspace pairs** were priced both times. Changing a local profile name is fine. Replacing one priced subscription with another, switching currency or losing a shared estimate makes the affected currency totals incomparable, even if the priced count hasn't changed. Other currencies still compare. Each shared invoice counts once.

To see increases and decreases that cancel out in the portfolio total, use `--by-application` or enter `:apps` at the first path prompt in **8**. Supply the original portfolio summaries, not grouped exports. This works without today's profiles or prices. The terminal and `--json` omit local names.

For a private HTML comparison choose **8**, then `:html`, a new dashboard path and the original summaries. This combines `--by-application` and `--dashboard`. It shows each run newest first and compares adjacent runs, distinguishing changes in prepaid capacity from changes in the forecast. **Not comparable** means the priced subscriptions or finite tiers changed, not that the difference was zero. With a single summary you get the original grouped view. Without `--by-application`, the dashboard includes subscription and agreement details.

With both `--by-application` and `--json`, `application_history` v2 contains `runs` keyed by UTC run date and a `trends` array, oldest interval first. Each interval compares `applications` separately and keeps `cross_application` invoices together. If two products move from one shared invoice to separate bills, the change in total spend can still be calculated. Their individual price changes and the shared subtotal are `null` for that currency: neither product had its own comparable price before. Assignment, proposal and review differences remain available.

Version 2 adds `prepaid` to each application trend. `subscriptions` counts the subscriptions compared. The other values are signed changes in seats purchased, unused now, reclaimable, spares used, reusable after proposals and additional purchases needed. For example, if a new downgrade would free a Pro seat but there are no Basic spares, both `reclaimable` and `additional_needed` can rise by one. They do not cancel out and neither confirms a payment.

These physical counts can still compare after a currency change or an invoice split. Each workspace must have exactly the same finite tiers in the priced estimates, including tiers with zero purchased seats. A renamed tier, a switch to per-assignment pricing or loss of a shared estimate can make `prepaid` `null`. It is also `null` if neither run had finite stock. Check the two `runs` for coverage. Existing saved portfolio summaries need no migration.

`--json` prints `portfolio_history` v1 with chronological `runs` and `trends`, without profile names, agreement identifiers or individual records. A single run has an empty `trends` array. Amounts are in hundredths of the currency. In `trends[].currencies`, `null` means coverage changed, not zero. For example, an annual opportunity moving from USD 360 to USD 240 yields `renewal_annual_savings_cents: -12000`. That's a smaller forecast, not money spent or saved. Use [confirmed invoices](#reconcile-paid-invoices) for realized savings. Keep comparisons private and retain the original summaries for future comparisons.

### Keep assignments by inventory date

Use `grant_inbox` when replacing a fixed assignment export would break an audit of the previous inventory. For example, register a mapped subscription with two private directories:

```sh
seatwise app add custom --name sketch --account demo-team --owner direct \
  --inbox incoming --grant-inbox directory --bound-grants roles.csv
```

Or type `:inbox` at the **assignment** prompt during setup or `app edit sketch` setting **11**. Enter the grant directory, then just the filenames. Enter at the original prompt keeps the current source when editing. Supplying a fixed path instead switches back to fixed files. Replacing a source clears the old impact setting, not the evidence files. `app check sketch --json` shows `grant_inbox: true` without the path.

For an inventory exported on 2026-12-20 UTC, prepare `directory/2026-12-20/roles.csv` before [delivering the inventory](#deliver-an-inventory). The next day's export belongs in `directory/2026-12-21/roles.csv`. Seatwise reads these files; it doesn't collect, move or delete them. Keep each completed set private and unchanged for as long as its inventory is needed.

This also works with a saved `csv` and `as_of`, or an explicit inventory and date. The selected inventory determines the folder, never the run date or the newest grant folder. Each row must still match the export date. There is no fallback to fixed paths or other days. Without `grant_inbox`, existing paths work as before.

For a mixed directory and application export, the top-level settings might instead be:

```toml
grant_inbox = "assignment-evidence"
grants = { assignments = "roles.csv", memberships = "members.csv", group_links = "links.csv", flat = { bound = "extra.csv" } }
access_checks = "impact.csv"
```

Put **all** configured [assignment CSVs](#assignment-connector-files) and any [impact checks](#review-potential-access-loss) in the same day folder. Use distinct `key.csv` names: a lowercase letter followed by lowercase letters, digits or hyphens, up to 64 characters before `.csv`. No paths or reserved device names. Use regular files of at most 64 MiB each and trusted directories, not symlinks. Keep inventories, reviewed maps and [provider reports](#keep-provider-reports-by-inventory-date) separate. Ownership comparisons don't evaluate impact checks; audits and delivery do.

If several subscriptions use one authority, stage its **complete** export for all of them first. They can share the same grant folder, but each needs its own inventory inbox. Delivery checks matching staged copies for a peer still on yesterday's inventory. Ordinary audits, including filtered ones, reject inconsistent snapshots until all affected inventories advance. Independent authorities can use different dates. For coverage, a profile without a saved date or fresh delivery needs grants for the day being checked, even before its first inventory.

Stop on any failed delivery. After all deliveries, run `seatwise app check --all --expect-date YYYY-MM-DD --json` with the intended date, or [set the day per profile](#require-a-different-day-per-profile). Daily rollover preserves the settings pin; changing the folder or filenames does not. Even formatting changes to the selected files invalidate earlier reviews.

### Deliver an inventory

Use a different **private, trusted directory** for each subscription. Create the directories first, on a filesystem supporting hard links. During setup or `seatwise app edit PROFILE` (setting **1**), type `:inbox` and enter the directory path. Confirm before replacing saved settings. Alternatively, use `--inbox DIR` with `app add`. `app check PROFILE --json` reports `inventory` as `inbox`, `csv` or `null`, never the path.

For example, register an existing Figma policy with an empty `incoming-design` folder:

```sh
seatwise app add figma --name design --config seatwise.toml --inbox incoming-design
seatwise app deliver design --csv complete.csv --as-of YYYY-MM-DD --check-only --json
```

Review `audited` and `excluded` against your independently counted population. A truncated export can end on a complete row. `--check-only` applies the delivery checks, including the inbox, file date, quarantine, required evidence and known same-day edition overlaps. It doesn't stage a file, reserve the day, test write permissions or check the whole portfolio. Omit `--json` for a readable preview.

Replace `SHA256` below with the `delivery_pin` from the reviewed `inventory_delivery_check` v1 result. Keep it privately and independently of the CSV. Unlike a file checksum, the pin binds the local profile key, UTC date, exact CSV bytes, selected profile's audit inputs and resolved inbox. Changes such as a different Figma policy or a new mapped roster with identical counts invalidate it. A pin isn't proof of origin, and isn't portable across installations. Other editions are checked again, not frozen by this pin.

```sh
seatwise app deliver design --csv complete.csv --as-of YYYY-MM-DD --expect-delivery-pin SHA256
seatwise app check --all
seatwise audit --all --scheduled --export reports/new.json
```

Add `--check-only` to the pinned command to recheck without publishing. A mismatch exits 1 without printing a replacement pin or occupying the slot. Without either option, `app deliver` still validates and publishes in one step without comparing a previous preview. Guided delivery checks the pin automatically after you confirm publication.

#### Check the population before delivery

If the roster should stay stable, check it **before** taking the day's slot. A delivery pin alone can faithfully reproduce an incomplete export. Use either or both of these independent checks:

- `--expect-counts-from approved.json` requires the same application/workspace pairs as a [trusted portfolio summary](#check-subscription-scope-and-counts). Seatwise compares audited, excluded and quarantined counts separately for the incoming subscription. Other inventories need not have rolled over. Use a reviewed `audit --all` summary outside the inbox, not the candidate's own totals. Historical summaries remain valid until you retire them. Counts can't detect one user replacing another.
- `--expect-roster-pin ROSTER_SHA256` catches replacements even with matching counts. Capture a private `roster_pin` once by adding `--show-roster-pin` to `app deliver ... --check-only --json` for a complete, independently verified export. This covers **one subscription**, not the entire portfolio. For mapped apps it binds the application, workspace, account, plan, stable user IDs, normalized emails and licenses, including protected assignments. It doesn't check activity, protections or routing. Figma needs a [bound tenant and verified directory](#check-figma-assignment-continuity) and also compares membership, seat dates and protections, including excluded guests.

For example, after reviewing both references, check today's export and repeat the same guards when publishing. Use the new `delivery_pin` for `DELIVERY_SHA256`, not the reusable roster pin.

```sh
seatwise app deliver sales --csv joined.csv --as-of YYYY-MM-DD \
  --expect-counts-from approved.json --expect-roster-pin ROSTER_SHA256 --check-only --json
seatwise app deliver sales --csv joined.csv --as-of YYYY-MM-DD \
  --expect-counts-from approved.json --expect-roster-pin ROSTER_SHA256 --expect-delivery-pin DELIVERY_SHA256
```

Guarded previews use `inventory_delivery_check` v2. `counts_checked` and `roster_checked` identify successful comparisons, including a [saved roster](#save-a-reviewed-roster). `roster_pin` is `null` except on explicit capture. Capture alone isn't a comparison. The delivery pin binds the chosen checks, exact summary bytes if supplied and the roster pin if requested. After capture use `--expect-roster-pin` instead of `--show-roster-pin` to publish. Reordering rows or refreshing activity doesn't change the roster pin but does require a new delivery preview. Keep references and pins private. Investigate legitimate changes independently before replacing a reference; neither check proves the export was complete in the first place.

In **29**, enter `:counts`, `:roster` or `:both` at the check prompt. In **13**, use the same choices **instead of `:deliver`** when selecting a destination for a completed import or activity read. `:roster` and `:both` need a saved account. Type `:show` at the roster prompt to preview a new pin offline without publishing or reading credentials. Otherwise, press Enter at confirmation to cancel.

You can also check a file join or the roster for a reader without exporting an intermediate CSV. For example:

```sh
seatwise app import training --format signals-v1 --roster roster.csv \
  --report activity.csv --as-of YYYY-MM-DD --period 120 --check-only --show-roster-pin
seatwise app fetch office --roster trusted.csv --as-of YYYY-MM-DD --check-only \
  --expect-counts-from approved.json --expect-roster-pin ROSTER_SHA256
```

Use a separate, independently reviewed pin for each subscription. Both commands accept either or both expectations with `--check-only` or `--deliver`. Capture with `--show-roster-pin` is check-only. Direct checks validate local inputs, not the inbox, vendor permissions or completeness. They don't reserve a slot or produce a delivery pin.

To publish, repeat the expectations with `--deliver` instead of `--check-only`. **`app fetch --deliver` contacts the vendor.** It checks the roster before reading credentials and the enriched assignments before publication. If the trusted summary changes during collection, even in formatting, delivery stops. For an exact preview of the finished CSV, use `app import --out` or `app fetch --out` outside the inbox, then `app deliver --check-only --json` and `--expect-delivery-pin` as above.

#### Save a reviewed roster

Use this optional guard when one subscription's assignments should stay fixed, even if others change. It catches a missing protected user or a replacement at the same headcount. For a subscription called `sales`, start with a fresh saved CSV or the newest completed inbox delivery:

```sh
seatwise app check --all --show-roster-pin sales --json
seatwise app edit sales
```

The first command checks the entire schedule offline, including required dates and dependencies. It returns the same private `roster_pin` as a [single delivery check](#check-the-population-before-delivery) without needing an open slot. Only the chosen profile needs pinning evidence unless other guards require it. Mapped profiles need a bound account and stable user IDs. Figma needs a numeric tenant and a saved, verified directory. A mapped pin covers assignments, not activity, protection flags or grant ownership. A Figma pin also covers membership and protections, including excluded guests.

Independently compare the complete assignments with the authoritative source. A pin can't detect an omission that was already present at capture. In setting **21**, enter the reviewed pin and confirm the backup and replacement. Enter `:show` instead to run the first command's check without saving anything. You can also set `scheduled_roster_sha256` to the 64 lowercase hexadecimal characters at the **top level** of the profile TOML. Never use a delivery, settings or ownership pin here. `app check sales --json` reports `scheduled_roster_pinned: true` without revealing the pin or opening inventories.

Seatwise now checks the roster on `app deliver`, `app import` and `app fetch` with `--check-only` or `--deliver`, `app check --all` and `audit --scheduled` for this profile, including a single-profile CSV override. A reader checks before opening credentials for delivery and checks the completed inventory before publication. Explicit expectations add checks; they cannot override the saved pin. A mismatch stops publication or scheduled reporting. Ordinary audits remain available to investigate.

For legitimate turnover, pause the job. Review the new assignments and capture a replacement in a separate private copy of the workspace with only that copy's roster requirement removed. Replace the production pin directly in **21** and recheck the inputs. To retire the requirement, enter `-` and confirm both prompts. Adding, replacing or removing a pin changes the [settings pin](#check-scheduled-settings); keep that independent guard outside the workspace to detect unreviewed edits. Never rotate pins automatically.

#### Prepare a completed inventory

Use **29** at home for guided delivery. Supply the actual export day (today or yesterday UTC), not the download time. Finish writing the source **outside** the inbox. For Figma use the People CSV without quarantined records. For mapped apps, deliver the final roster with every mapped header, not a raw activity report. Leave unknown activity dates blank. Prepare [independent grant files for that day](#keep-assignments-by-inventory-date) and deliver linked add-ons before their bases.

`app roster`, `app template`, `app import --out` and `app fetch --out` won't write `people-*.csv` in any configured inventory inbox. Those names are for delivery, not drafts. You can still export a dated file in a separate directory.

If several editions share a [Google Workspace customer](#combine-editions-for-one-google-customer) or [Microsoft 365 tenant](#combine-e3-and-e5-in-one-tenant), deliver the native `google-workspace` or `microsoft-licenses` inventory for each edition. Check `seatwise app list --setup` first. A plain CSV or login-only reader cannot fill the day's slot. For Google, [individual Directory lookups with local Licensing pages](#complete-a-workspace-edition-with-directory-lookups) also qualify.

Deliver those editions **one at a time**. Seatwise compares IDs and normalized email addresses against other editions whose saved CSV or latest inbox delivery is for that day. A conflict leaves the slot open for a corrected file. An empty inbox or a different date doesn't establish overlap or block rollover. Run `seatwise app check --all` after the final delivery to check the combined dates and identities.

For an [authorized API reader](#explicit-read-only-activity-enrichment-experimental), you can deliver the saved enriched CSV or skip the extra copy. With a saved inbox and credential, choose **13**, the profile, **4**, then **2**. Enter `:deliver` instead of a filename and confirm both the read and publication (default **no**). The scripted equivalent is:

```sh
seatwise app fetch office --roster trusted.csv --as-of YYYY-MM-DD --deliver
```

**This explicitly contacts the vendor.** The roster must be a regular file outside the inbox. The reader's date rule and delivery freshness must both hold. Use `--out` or `--audit` for older reports where the reader allows them. Never relabel a report. Seatwise checks for a dedicated inbox, a busy staging file and same-day or newer deliveries before reading credentials. It rechecks the destination, profile, roster bytes and date after fetching, then validates the enriched inventory before publication. A failed read or validation leaves prior deliveries in place. Scheduled audits never call the reader.

For an offline native report or [external collector](#external-activity-collectors), join the files directly into a saved inbox. Choose **13**, import a report, enter `:deliver` and confirm, or replace `--out FILE` with `--deliver`:

```sh
seatwise app import training --format signals-v1 --roster roster.csv \
  --report activity.csv --as-of YYYY-MM-DD --period 120 --deliver
```

Keep both input files outside the inbox. Use regular files, not symlinks, and the true coverage and UTC date. Seatwise joins the files in memory, runs the same delivery checks and saves only the resulting inventory. `--check-only` is a separate, narrower check of the join, not authorization to publish. Neither a blank template nor a standalone usage report can be delivered this way.

Seatwise checks this profile offline against the completed inventory, then copies those same bytes to `people-YYYY-MM-DD.csv`. It doesn't move the originals, expose a partial CSV or replace an existing delivery. A same-day or newer file, an inconsistent delivery name, a shared inbox or an invalid inventory stops delivery. Keep other writers out; after an interruption inspect any `.seatwise-delivery.tmp` privately before retrying. The full file may contain personal information. Restrict access and apply your retention policy to all copies.

**Stop the job if delivery fails.** A previous day's export may still qualify for pickup. Delivery cannot prove source authenticity, completeness or freshness, and success doesn't mean every assignment is understood or priced. After every required delivery succeeds, [check all profiles](#check-all-scheduled-audit-inputs) together before running the scheduled audit. Only the portfolio check tests combined coverage and totals. Neither step installs a scheduler or changes any license.

### Check all scheduled audit inputs

Before enabling a scheduled portfolio audit, choose **28** at home or run these commands in the same private working directory as the job:

```sh
seatwise app check --all
seatwise app check --all --json
```

Unlike `app check PROFILE`, which checks settings only, `--all` reads the saved evidence. It uses the scheduled audit's UTC freshness rule (today or yesterday), inbox selection, policy, grant and linked inventory checks, duplicate detection and combined pricing. It never contacts a vendor, reads credentials, prompts, writes a report or changes access. It does not check an output path or whether the scheduler can run. The actual job checks the inputs again.

If your batch requires a **single export day**, pass the same independently expected UTC date to both commands:

```sh
seatwise app check --all --expect-date YYYY-MM-DD --json &&
seatwise audit --all --scheduled --expect-date YYYY-MM-DD --export reports/new.json
```

The date must still be today or yesterday UTC. The check reports `invalid_date` for a mismatch. The audit fails without writing a report, even if the check previously succeeded. Seatwise compares the saved date or newest delivery; it never relabels data or searches for an older match. Omit `--expect-date` if different subscriptions legitimately report on different days.

#### Require a different day per profile

Suppose your sales export arrives on the day it covers, but your meeting report covers the previous completed day. Accepting either day could hide a missed sales export. Create separate private inbox directories, then register the two profiles with different UTC day requirements:

```sh
seatwise app add custom --name sales --inbox sales-inbox --scheduled-day today
seatwise app add custom --name meetings --inbox meetings-inbox --scheduled-day yesterday
```

For an existing profile, use `seatwise app edit PROFILE`, setting **17**, or set `scheduled_day = "today"` or `"yesterday"` at the top level of its TOML. Choose `either` in the editor or remove the field to restore the default. `app check PROFILE --json` includes `scheduled_day` only when set. Review changes before replacing a [settings pin](#check-scheduled-settings).

`app check --all` and `audit --scheduled` compare each selected inventory with the UTC day of the run, including a named audit with a one-off CSV. If today's sales file is missing, yesterday's file fails. If the meetings inbox also contains today's file, it fails rather than falling back to yesterday. `--expect-date` adds another requirement; it never overrides a profile. After a UTC rollover, run the check again.

This setting does not collect, date or filter incoming files. Ordinary audits still work as before. Keep evidence for linked subscriptions and shared invoices on the same day where required.

#### Check subscription scope and counts

To detect a **missing or unexpected subscription**, keep an independently reviewed full `audit --all` summary in a private, trusted location. Compare it with your application inventory before enabling the job. Pass the same reference to both commands:

```sh
seatwise app check --all --expect-scope approved.json --json &&
seatwise audit --all --scheduled --expect-scope approved.json --export reports/new.json
```

Seatwise matches the exact set of application and workspace pairs, not the number of profiles or their filenames. Renaming a profile file alone is fine. Changing its workspace blocks the run even if the total count stays the same. Use `--expect-date` alongside this check if needed. `--only` and single-app audits cannot use `--expect-scope`.

Use a [history-compatible summary](#compare-portfolio-runs), not a detailed report, preview or decision sheet. Never refresh the reference automatically. Replace it only after reviewing intentional changes. Seatwise cannot authenticate the file or tell whether the original run omitted subscriptions. This comparison doesn't check vendor account IDs, plans, prices or assigned users. Without a reference, the job audits the profiles it finds.

For a **stable population**, add `--expect-counts` to both commands. This catches an export cut short at a complete row, even if another subscription grows by the same amount. In the [sample](#first-mapped-audit), dropping the last Basic assignment raises the apparent annual opportunity from USD 378 to USD 432 without any real savings.

```sh
seatwise app check --all --expect-scope approved.json --expect-counts --json &&
seatwise audit --all --scheduled --expect-scope approved.json --expect-counts --export reports/new.json
```

Seatwise compares audited assignments, excluded records and quarantined records **separately for each application/workspace**. Assignment counts include protected records and are not unique people or purchased capacity. Additions and removals both block the run. Check changes against the source before approving a new reference. Matching counts cannot detect a replacement user, a different license mix or the same omission in both exports. For changing rosters, leave off `--expect-counts` and reconcile against the current billing inventory independently.

If your organization provides [independent assignment exports](#compare-assignment-owners) for every mapped subscription, require them on the job itself:

```sh
seatwise app check --all --require-ownership --json &&
seatwise audit --all --scheduled --require-ownership --export reports/new.json
```

`--require-ownership` checks every mapped assignment, including protected and retained users, against the grants used for that audit. A declared owner alone doesn't count. A missing export, shared group or identity mismatch stops the job before it prints a forecast or saves a report (exit 1). Use `seatwise app ownership --all --show-records` to investigate. Figma stays in mixed reports but uses separate ownership controls. A Figma-only portfolio can't satisfy this requirement.

Combine this with `--expect-date`, `--expect-scope` and `--expect-counts` as needed. The guard checks **current** ownership, not whether it changed since a prior audit. It can't detect assignments omitted from all inputs or prove that a group is dedicated. Use `bound-flat` to check immutable application IDs, not just email. Leave the flag off for ordinary declaration-only audits.

To catch **replacement users or licenses** even when counts and current grants match, pin the mapped assignments. Use this only when changes should stop an unattended run. Each mapped subscription must have an account binding and stable `user_id` values, including for protected users. Verify the complete rosters against the source, then run once:

```sh
seatwise app check --all --show-mapped-pin --json
```

Keep the 64-character `mapped_pin` in a separate trusted location. It represents the entire set, not individual users. Treat it as private: small rosters can be guessable. Keep job arguments and logs private too. Substitute that **reviewed value** for `SHA256` below. Never generate a new reference as part of the scheduled job.

```sh
seatwise app check --all --expect-mapped-pin SHA256 --json &&
seatwise audit --all --scheduled --expect-mapped-pin SHA256 --export reports/new.json
```

Seatwise compares each application, workspace, account and plan with its user IDs, normalized emails and licenses. A replacement in both roster and grants still blocks the forecast. Row order, local profile filenames, dates and activity changes don't affect the pin. After legitimate staff or license changes, review the new roster before replacing it.

This check **excludes Figma People**, which lacks stable application IDs. At least one mapped subscription is required. Use `--expect-scope` and `--expect-counts` for portfolio coverage, `--require-ownership` for independent grants and `--expect-date` for the export day. A matching pin doesn't authenticate the data or verify roles, protections, policy, owner, billing terms or activity.

To catch a **replacement group or direct assignment** even if the users and licenses are unchanged, use an ownership pin **instead of** a mapped pin. After reviewing both rosters and grants, capture `ownership_pin` once with `seatwise app check --all --show-ownership-pin --json`. Keep it private and separate from deliveries. Supply that reviewed value to both commands:

```sh
seatwise app check --all --expect-ownership-pin SHA256 --json &&
seatwise audit --all --scheduled --expect-ownership-pin SHA256 --export reports/new.json
```

Both ownership pin flags imply `--require-ownership`. Each mapped assignment, including protected users, must have a stable application ID and a matching [directory or bound-flat grant](#compare-assignment-owners). An email-only flat grant isn't enough. The pin covers the mapped assignment fields above plus the source layout, owner, grant kind, authority ID, grant ID and bound subject ID for **each** assignment. In a directory the subject is the upstream user, not the application user. A different group, a transfer to a new authority or swapping direct grants between two users all require review. Fresh dates, activity changes and row order don't change the pin.

For profiles with `direct_check` or `group_check`, the ownership pin also covers the exact reviewed map and the [provider assignments](#compare-independent-provider-reports) for that subscription. Replacing an Entra group assignment, changing Okta group priority or changing even a protected app user's Okta status blocks the schedule at `grant_continuity` even when the directory CSVs still match. Refreshing the report date alongside the inventory or reordering the same records is fine. Adding or removing a required provider check changes the pin.

**Upgrading:** If the portfolio uses either provider check, independently review the maps and reports and capture a new ownership pin before scheduling with this build. Keep the [settings pin](#check-scheduled-settings) too. Portfolios without those checks retain their existing ownership pins. Retain the original reports and map digests separately to [diagnose later differences](#diagnose-changes-between-provider-deliveries).

This isn't a fingerprint of every row in an organization-wide export. Unrelated changes outside the mapped assignments don't rotate it. Normal checks for shared, nested and conflicting grants still apply. Figma, policy protections, activity and billing terms remain outside the pin. [Compare dated grant exports](#diagnose-changes-between-grant-deliveries) and investigate changes against both sources before replacing a trusted pin. Never use a pin as approval to modify access.

#### Check Figma assignment continuity

With at least one Figma profile, [save a verified directory](#save-figma-evidence) and bind the numeric Figma tenant on **every** Figma profile, using `--account` or the policy's configured provider. Independently check both sources, then capture a private `figma_pin` once:

```sh
seatwise app check --all --show-figma-pin --json
```

Retain the 64-character digest separately. Never recapture it automatically. Use the same reviewed value on the preflight and the job:

```sh
seatwise app check --all --expect-figma-pin SHA256 --json &&
seatwise audit --all --scheduled --expect-figma-pin SHA256 --export reports/new.json
```

This checks every identity, even protected users and excluded guests. It binds native IDs to normalized emails, seats, membership dates, paid assignment dates, roles, SCIM status, departments and groups. Supply known roles, join dates and provisioning, valid assignment dates for paid seats, and any groups or departments the policy needs. It also checks workspace, tenant, plan, required activity organization and protection rules (guest handling, administrator protection, protected users and groups, department floors and grace periods).

Changing a seat or replacing an ID stops the job even when headcounts match. New activity, the export day, row order, display names, inactivity windows and prices aren't pinned. A match doesn't establish authenticity, authority to make changes or access to the tenant. Reconcile any differences before adopting a new baseline. For a mixed portfolio add either mapped pin or ownership pin flags to the same commands; both requirements must pass before any requested digest is shown or any report is saved.

#### Check scheduled settings

Use a settings pin when the rules and prices behind a recurring forecast need review. For example, someone last active 110 days ago can go from Keep to a proposed downgrade if the inactivity window changes from 180 to 90 days. Their assignment and grant haven't changed, so neither roster check catches it.

Review the complete workspace and its commercial terms, then capture `settings_pin` once on a ready check:

```sh
seatwise app check --all --show-settings-pin --json
```

Keep that private SHA-256 separately from the deliveries. Substitute the reviewed value for `SHA256` in **both** commands. Never calculate a replacement in the scheduled job.

```sh
seatwise app check --all --expect-settings-pin SHA256 --json &&
seatwise audit --all --scheduled --expect-settings-pin SHA256 --export reports/new.json
```

The pin covers every local profile key, its parsed settings (including source paths, mappings, management rules, limits, prices and renewal terms), and its resolved shared agreement. Profile and agreement comments don't matter; list order does. Figma policy files are pinned **byte for byte**, including comments and line endings. Changing the Seatwise package version, catalog revision or Figma seat mapping version also requires review. These versions don't identify an exact executable.

The inventory `as_of` day and the contents of inventories, usage statements, grants, access checks, directories and activity reports can change. Keep source paths stable; use a configured inbox for dated deliveries. To check assignments as well, add the Figma pin, the mapped or ownership pin, or both Figma and one mapped guard. Settings alone don't require a directory or stable user IDs. A match doesn't authenticate the evidence, approve changes or confirm savings.

#### Read scheduled check results

**Exit 0** means the inputs are ready, even if the audit will have findings. **Exit 3** means the check found a blocker, not that a report exists. Exit 1 means the check could not run, for example with no profiles. Use `seatwise app check PROFILE` to troubleshoot settings, `seatwise app edit PROFILE` to save a source, and `seatwise audit --all` privately for detailed reconciliation errors. Don't change dates to make historical samples pass.

The `portfolio_check` v1 JSON contains `run_date`, `ready`, `blocked_at` (`inputs`, `totals` or `null` by default), `scheduled_attention` and a `profiles` map keyed by local name. Keep those names private. `scheduled_attention` is `null` when blocked; otherwise it predicts whether the scheduled audit would return 3 for findings, a due notice or withheld pricing, including a shared invoice. A [saved roster](#save-a-reviewed-roster) can also block at `assignments` or `figma_continuity` in any version.

With `--expect-scope` the check returns v2. `scope` contains `missing` and `unexpected` counts, or is `null` when invalid profiles prevent comparison. A mismatch sets `blocked_at` to `scope` and exits 3 without evaluating assignments. An unreadable or invalid reference prevents comparison (exit 1). The scheduled audit repeats the comparison and exits 1 without saving a report on failure.

With `--expect-counts` the check returns v3. `counts_match` is `true` for a match, `false` when blocked at `counts`, or `null` if scope, input or totals problems prevent a complete comparison. The check names affected local profiles, not their roster sizes. The scheduled job independently rechecks counts before reporting or saving any estimates.

With `--require-ownership` the check returns v4. `mapped_reconciled` is `true` on success, `false` when blocked at `ownership`, or `null` if another check prevents a complete comparison. Requested scope and count fields are retained. An unreadable grant file or a grant absent from the roster blocks the underlying audit at `inputs` before ownership can be confirmed.

Either mapped pin flag selects v5. `mapped_pin` is populated only for a ready `--show-mapped-pin` check. `blocked_at: "assignments"` means the mapped set is unavailable or different; earlier count and ownership checks can still have passed.

Either ownership pin flag selects v6. `ownership_pin` is populated only for a ready `--show-ownership-pin` check. `blocked_at: "grant_continuity"` means the binding lacks a stable subject or the combined set differs, even if `mapped_reconciled` is `true`. Missing application identities block at `assignments`. Neither comparison returns a replacement pin or individual differences. An invalid SHA-256 fails with exit 1.

Either Figma pin flag selects v7, retaining any requested mapped fields. `figma_pin` is populated only for a ready `--show-figma-pin` check. `blocked_at: "figma_continuity"` means the Figma set is missing, incomplete or different. Invalid saved files still block at `inputs` even without pinning.

Either settings pin flag selects v8, retaining the other requested fields. `settings_pin` is populated only for a ready `--show-settings-pin` check. `blocked_at: "settings"` means the reviewed settings no longer match, even if `counts_match` and `mapped_reconciled` are true. A blocked check returns no new pins. The scheduled job checks again and exits 1 without printing a forecast or saving a report on mismatch. No pins are saved in reports.

`--show-roster-pin PROFILE` selects v9, retaining any other requested fields. `roster_profile` is the local key. `roster_pin` is `null` if **any** check blocks the schedule, including a mismatch with a saved roster. An unknown or invalid target fails with exit 1. Without this option, the existing JSON versions don't gain either field.

| Profile status | Meaning |
|---|---|
| `checked`, `attention` | Evidence evaluated, with `attention` indicating findings or a due notice. Neither guarantees the whole portfolio is ready. |
| `invalid_profile`, `missing_source` | Repair settings or save a dated CSV or inbox. |
| `invalid_date`, `inbox_unavailable`, `unreadable` | Check UTC export dates, inbox contents and local permissions. |
| `invalid_evidence` | The inventory, policy, dependencies or subscription scope failed reconciliation. Check other profiles for conflicts. |
| `count_mismatch` | At least one of the three inventory counts differs from the trusted summary. |
| `unresolved_ownership` | No independent assignment source or at least one assignment without a single matching grant. |
| `unidentified_assignments` | The mapped profile lacks a bound account or unambiguous user IDs for pinning. |
| `roster_mismatch` | The assignments or Figma protections differ from this profile's saved roster. Verify the change independently. |
| `unbound_grant` | At least one matched route lacks a directory or bound-flat subject for pinning. |
| `incomplete_figma` | Supply a numeric tenant, saved directory, complete membership and assignment dates and any protection data required by policy. |
| `input_only` | The file was fresh and readable, but invalid settings, changed scope or a prior reconciliation failure prevented checking its contents. |

### Plan renewals from a saved audit

To see which forecast amounts had notice deadlines in the next 90 days **when the audit ran**, use a trusted aggregate portfolio summary. No current profiles or inventory files are needed for the second command.

```sh
seatwise report --all --export portfolio.json
seatwise contracts outlook --from portfolio.json --within 90
```

Or choose **6**, type `:outlook` instead of a calendar path and enter the summary file and number of days. Enter accepts 90 days. Use `--within 0` for deadlines on the run date only.

The four groups partition the saved report. `in_window` includes both the UTC run date and the final day. `overdue` means the notice deadline had already passed, not that the agreement renewed. `later` covers subsequent deadlines. `undated` means the report had no deadline. For example, a renewal on January 1, 2028 with 60 days' notice has a deadline of November 2, 2027. On a January 1, 2027 audit, the sample's USD 378 annual opportunity falls under **Later** with 90 days, or **In window** with 365 days. Neither is a confirmed invoice reduction.

Each group shows the first deadline if known, oldest inventory date, catalog keys, subscription and contract counts, unpriced subscriptions and forecasts per currency. A shared agreement counts as one contract. An incomplete or unpriced agreement contributes no cost, even if some members have rates. A filtered input covers only the subscriptions saved in it.

Use `--json` or `--export new.json` for private `renewal_outlook` v1 JSON without local names, agreement IDs or personal records. Only ordinary `audit --all` or `report --all` summary JSON (v1-v5, up to 16 MiB) is accepted. Older summaries without a renewal breakdown don't acquire one. This is not a check of today's terms. Use [`renewals`](#contracts-and-deadlines) to identify individual contracts and confirm current deadlines.

### Plan renewals after review

Use a fresh [proposal audit and returned decision sheet](#record-external-review-decisions) to see which opportunities are still available for notice **today**. Replace `RESPONSE_SHA256` with the independently confirmed digest of the complete reply.

```sh
seatwise review --all --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --preview --notice-within 90 --json
```

For screen output, omit `--json`. In **24**, enter the proposal audit, `:outlook` at the sheet prompt, the complete reply and the window (Enter for 90). Use the command for an explicit digest check. The window includes today UTC through day 90. `0` includes today only. A notice due yesterday is overdue even if the audit ran yesterday.

Seatwise rechecks the full reviewed scope, including unchanged subscriptions. An accepted proposal changes the estimate, not the assignment. Pending and declined proposals stay on the bill. Use `--hold-figma` for a mixed review and `--include-access-loss` only after separate review. This preview cannot export a worklist or be combined with `--select` or `--by-application`.

For example, the demo's prepaid subscription has USD 270 of potential annual savings from unused capacity alone. Accepting only the inactive user's downgrade raises that to USD 432. Accepting both brings it down to USD 378 because another Basic seat is needed while the Pro minimum still applies. None of these amounts is confirmed savings.

`decision_renewal_preview` v1 includes the original `audit_date`, the same `decisions` counts and file digests as the normal preview, and `access_loss` as a subset of acceptances. Its `outlook` (`accepted_renewal_outlook` v1) uses the four groups above, with `run_date` set to the recheck date. A shared invoice is counted once. Unpriced subscriptions remain visible without a currency estimate. Neither local identifiers nor individual decisions appear in the report.

## Contracts and deadlines

Choose **5** or run `seatwise contracts` in the private directory to review saved prices, quantities and notice deadlines. You can do this before collecting inventories. Seatwise checks the subscription profiles, linked add-ons, shared agreements and Figma policies (including effective tenants) before listing any terms. Missing or inconsistent settings stop the listing without a partial register. This does not check vendor permissions, assignment counts or invoices.

```sh
seatwise contracts list --json
seatwise contracts list --export terms.json
```

`--json` prints the register. `--export` creates a new private `.json` file without overwriting and prints only a summary unless combined with `--json`. Both require at least one profile. Keep the output private: it includes local names and negotiated rates, but not vendor account fields, source paths, individual activity or provider settings.

In `contract_register` v1, `profiles` is keyed by local profile name. Check `pricing.source` (`mapped` or `figma`) before reading `pricing.tiers`. Prices are in hundredths of the named currency. `pricing: null` means unknown, not free. Figma View costs zero and has no purchased quantity. For paid seats, `purchased: 0` is explicit zero stock; per-assignment billing has no purchased quantity. A license release term does not authorize an access change.

For a profile with an `agreement`, look up that ID in `agreements` for the shared floor, fee, commitments and renewal. Member rates are not separate invoices. `contracts`, `without_pricing`, `with_tier_gaps` and `without_renewal` count each standalone subscription and each shared agreement once. The register covers saved subscription profiles, not separate [aggregate quantity comparisons](#compare-contract-quantities).

`without_pricing` counts contracts with no pricing at all. `with_tier_gaps` counts those with pricing but at least one policy tier missing from a member's rate table. Each profile lists these keys in `unpriced_policy_tiers`. For example, a rate for Pro alone cannot price a Pro-to-Basic downgrade. A missing rate may be intentional for a tier you don't buy. It doesn't prove that anyone has that tier or that the current forecast is incomplete. Check the actual audit and [add confirmed rates](#update-a-subscription) where needed.

Use `seatwise renewals --within 90` to filter deadlines. An optional `[renewal]` table on a standalone profile or shared agreement records a quoted `date` and `notice_days` (0–730). `notice_deadline` uses calendar days, not business days: 60 days before 2028-01-01 is 2027-11-02. Passed deadlines stay visible; renewals are never assumed.

Check renewal notices independently of an audit, even before a roster arrives:

```sh
seatwise renewals --scheduled --within 30 --export reports/deadlines.json
```

Run this from your scheduler with a new file each time. It reads profile settings only. No inbox, credential, vendor or notification service is accessed. The scheduled default is 90 days. Exit **3** means at least one deadline has passed, falls today or is within the inclusive window, or a profile has no renewal terms. Exit **0** means every profile has terms and all deadlines are later. An empty workspace, invalid profile or failed export is an error, not an all-clear. Scheduled output shows only counts and the UTC run date.

Renewal checks and invoice reconciliation reject duplicate workspaces or vendor accounts (case-insensitive) within one application, even outside the selected notice window. [Distinct Google Workspace editions](#combine-editions-for-one-google-customer) can share an exact customer ID. [Microsoft 365 E3 and E5](#combine-e3-and-e5-in-one-tenant) can share a tenant but remain unpriced. Renewal checks use only the account saved in each profile. They cannot find overlapping tenants identified only in separate Figma policy files. Invoice reconciliation and portfolio audits also check the Figma tenant configured there when available. If you set `--account` for Figma, use the exact Figma tenant ID, not a directory tenant ID or workspace nickname. Setup, `app check`, audits and invoice calculations reject a conflict with the configured provider. The People CSV alone cannot prove which tenant it came from.

The private `renewal_notices` JSON (v1, or v2 with shared agreements) lists matching `notices` in deadline order with signed `days_remaining` and lists keys without terms in `missing`. Shared contracts appear once as `agreement/ID`. Negative days mean a missed notice date, not a confirmed renewal. Without `--scheduled`, `--export` is optional, all dates are shown unless filtered, and findings do not change the exit code.

### Protect a renewal schedule

A missing profile can make an overdue contract disappear from an otherwise valid report. Before scheduling, compare `seatwise contracts list` with your full contract list, including dates beyond the alert window. Record a private notice pin for that scope, then require it in the scheduled job:

```sh
seatwise renewals --within 30 --show-notice-pin --export reports/review.json
seatwise renewals --within 30 --expect-notice-pin SHA256
seatwise renewals --within 30 --expect-notice-pin SHA256 --scheduled --export reports/checked.json
```

Replace `SHA256` with the reviewed 64-character `notice_pin`. In **6**, use `:pin` to capture it and `:check` to rehearse the match. Both options default to 90 days. A pin covers **every** profile, including those without terms and each shared member, even when no deadline matches. It binds the profile key, application, workspace, saved account, mapped plan, Figma policy path, agreement ID, renewal date, notice period and window. It ignores the run date, inventory deliveries and prices. It does not read separate Figma policies or prove your list was complete.

With either option, JSON v3 adds `notice_pin` and `notice_checked` (false for capture, true for a match). Scheduled jobs cannot capture pins. A mismatch exits **1** before printing results or writing a file. Investigate missing subscriptions and verify changed terms independently before replacing the pin. Don't recapture it automatically. A match still reports missing terms and approaching or overdue deadlines with scheduled exit **3**.

### Export a renewal calendar

To plan a review in a calendar, choose **Review renewal deadlines** in the menu or run:

```sh
seatwise renewals --within 90 --export reports/renewals.ics
```

The notice deadline determines which subscriptions match, including overdue notices. Each match includes both the notice deadline and the contractual renewal date, even if renewal is later than the window. With zero notice days they share one event. These are tentative all-day reminders that leave you free, not invitations, alarms, cancellation requests or confirmed renewals. The file contains profile keys and dates, not vendor account IDs, prices or people. Protect it just like other reports. Import into a separate private calendar and replace that calendar when terms change; a snapshot cannot remove old events.

Profiles without terms appear on screen only. No calendar is created if no dates match. Scheduled checks require JSON so a missing contract cannot disappear from the results.

### Set subscription prices

For Figma use [native billing](reports.md#estimate-billing-impact). For mapped applications see [the example](../examples/custom.toml). Each subscription has its own `[contract]`, currency and `tiers`, including zero-cost tiers. Supply negotiated monthly equivalents in hundredths, a per-tier `minimum` commitment and optional `maximum` allocation. Enter `purchased` for every finite prepaid tier and omit it for `per_assignment`. Apply `discount_bps` (100 basis points = 1%) to the total monthly seat amount before adding `fixed_monthly_cents`; rounding is to the nearest hundredth, ties up.

For a verified free, unlimited tier in a prepaid subscription, use `tiers.viewer = { monthly_cents = 0, unlimited = true }` or confirm unlimited stock when entering a zero rate. These assignments still appear in inventory and verification but never consume prepaid capacity or require top-ups. Omit purchased quantities, limits, planned growth, release terms, shared commitments and true-ups for that tier. A zero price alone doesn't make a tier unlimited.

For a limited number of included assignments, use `model = "per_assignment"` and, for example, `tiers.guest = { included = 20, monthly_cents = 500 }`. The first 20 assignments cost nothing extra. With 22 guests, two are chargeable and the monthly subtotal is 10.00. Volume bands count only chargeable units, while allocation caps count everyone. This allowance is neither purchased stock nor a minimum. Do not combine it with a tier minimum or shared commitment. Omit `included` when all assignments are charged.

The example buys five pro and two basic seats. The proposals free two pro assignments but require one extra basic purchase. The current monthly commitment is USD 109.00; the next full month **costs USD 4.50 more**. Renewal is a separate forecast, not an immediate refund. In a text `review --preview` by subscription, check each changed prepaid tier: selecting just one downgrade uses the spare basic seat, while selecting both shows `1 extra needed` under basic. Spare pro seats cannot cover that purchase.

| Renewal scenario | Billable quantities | Monthly | Annual reduction vs. current |
|---|---|---:|---:|
| Keep every assignment, drop unused capacity | 4 pro, 1 basic | USD 86.50 | USD 270.00 |
| Also make both changes | 3 pro (minimum), 3 basic | USD 77.50 | USD 378.00 |

Only **USD 108.00** of the USD 378.00 annual opportunity comes from changing assignments. In `renewal_split`, `without_changes_cents` measures the first scenario against current spend and `from_changes_cents` measures the second against the first. These two parts sum to `renewal_annual_savings_cents`. Each scenario reapplies minimums, discounts and pricing bands. The second part can be negative even when the total is positive. Worklists reprice just the selected proposals. Neither forecast is realized savings.

Missing rates, impossible inventory or a cap violation withhold estimates. Removal of access, suspension and deactivation do not count as reclaimed unless a tier explicitly sets `access_loss_releases_license = true` after contract review.

Optional mapped terms (edit the corresponding tables in the profile):

```toml
[contract]
currency = "USD"
model = "prepaid"
minimum_monthly_cents = 8000
proration = { remaining_days = 5, period_days = 30 }

[contract.tiers.pro]
monthly_cents = 2000
purchased = 5
bands = [{ after = 3, monthly_cents = 1500 }]
planned_additions = 2
```

Include all other tiers, even free ones. The first three pro seats cost 20.00 each and only subsequent seats cost 15.00 each. Thresholds increase and rates decrease. The highest destination rate must be below the lowest source rate. The spend minimum applies after discounts and before fixed fees. Proration is optional: the extra recurring prepaid cost times remaining days divided by days in **this** monthly cycle, rounded half up. Update the day counts before each estimate. `planned_additions` models extra demand, not existing assignments. Cost avoidance is the incremental price of that same demand before proposals minus its incremental price after proposals. It can be negative. Do not add it to savings or assume demand will occur. These models exclude taxes, retroactive discounts, pooled bundles and tiered true-ups. Omit pricing if the model does not fit.

### Compare contract offers

Choose **37** (or search `?contract offers`) and select a profile. Choose **3** to copy its saved prices, or **4** for the shared invoice's charges and quantity pool. Edit the copy, then return to **37**. Choose **1** to keep every assignment, **2** to model all proposals or **5** to model only accepted decisions. These comparisons use the same assignments under both sets of terms. Choose **6** to [compare historical peak charges](#estimate-peak-seat-overages) instead. None of these options updates settings, approves recommendations or changes access.

```sh
seatwise contracts template training --out new.offer.toml
# Edit the copy before comparing.
seatwise contracts compare training --terms new.offer.toml --unchanged
seatwise contracts compare training --terms new.offer.toml --json --export comparison.json
```

Save templates to a **new private `*.offer.toml` file outside `seatwise.d/`**. No inventory or usage statement is needed to prepare one. The CLI checks that all referenced Figma policy files exist so a template cannot fill a missing policy path. A template contains pricing only, not account settings, people, file paths, renewal dates or a member list. Protect negotiated prices and any agreement ID and pooled tier names. The copy preserves explicit zero prices and does not fill missing rates. With no saved prices, provide your own offer or add pricing in **10**, setting **4**.

For a shared invoice, **37** lists every billed profile before you confirm the copy. Seatwise rechecks their settings and the full agreement, including the renewal and quantity pool. For Figma it rechecks the exact policy file. If anything changed, prepare the template again. This check does not lock prices for a later comparison: Seatwise compares the edited offer against the terms saved when you run the comparison.

For the [example profile](../examples/custom.toml) saved as `seatwise.d/training.toml`, try this complete replacement in `new.offer.toml`:

```toml
[contract]
currency = "USD"
model = "prepaid"
discount_bps = 1000
fixed_monthly_cents = 1000
tiers.pro = { monthly_cents = 2500, purchased = 6, minimum = 3, maximum = 10 }
tiers.basic = { monthly_cents = 500, purchased = 2, maximum = 5 }
```

The new offer raises monthly spend from USD 109 to USD 154 before any changes. It shows a larger annual renewal opportunity (USD 756 instead of USD 378) because it starts from a higher bill. After both proposals, the annual bill at renewal would be USD 1,092 instead of USD 930. **The offer costs USD 162 more per year.**

With `--unchanged`, the same offer costs **USD 216 more per year** at renewal (USD 1,254 instead of USD 1,038). Seatwise retains all assignments, including those needing review. It can still model reducing unused prepaid stock at renewal. A missing rate for a destination that nobody would occupy does not block this scenario. Missing rates for assigned seats still do.

Supply exactly one pricing table, including its subtables, in a regular UTF-8 TOML file up to 1 MiB. This is a replacement, not a patch. Include every negotiated discount, stock quantity and other applicable term. For Figma, use just the [native `[billing]` table](reports.md#estimate-billing-impact), not the whole policy. For metered contracts, keep the same meter names and bases. Seatwise prices the saved readings at each rate. Current-cycle prorated top-ups are shown separately. Recurring forecasts exclude peak charges. Compare them separately with `contracts true-up --terms FILE` when both contracts have matching settlement periods.

For a member of a [shared agreement](#shared-commercial-agreements), `[contract]` replaces only that member's rates and quantities. To compare shared charges instead, copy them from any member with `seatwise contracts template east --agreement --out suite.offer.toml`. Supply an `[agreement]` table like this for `suite`:

```toml
[agreement]
id = "suite"
currency = "USD"
minimum_monthly_cents = 22000
fixed_monthly_cents = 1500
```

Supply the saved agreement ID and currency and both monthly amounts, even if zero. Include `[agreement.commitment]` for a proposed [quantity pool](#quantity-commitments-across-subscriptions); omitting it models **no pool**. Membership and renewals stay fixed. Both forecasts include the full invoice once.

Use one UTC inventory date across invoice members. Saved roster checks, linked add-ons and same-account editions still apply. Supply all configured grant exports: another subscription's export can also claim this one. For all proposals or `--unchanged`, related inventories outside the invoice protect assignments without adding costs or requiring their meter statements. Dated CSVs may be historical; inboxes require fresh deliveries. Missing required files, conflicting evidence or invalid settings stop the comparison before output.

**Accepted decisions only.** Start with a fresh `audit --all --report-details proposals` covering every saved profile, [collect the decisions](#record-external-review-decisions) and independently confirm the SHA-256 of the complete response. Choose **37**, then **5**, or run:

```sh
seatwise contracts compare training --terms new.offer.toml \
  --from proposals.json --decisions reviewed.decisions.json \
  --sheet-sha256 RESPONSE_SHA256 --json
```

Supply all three review arguments together, without `--unchanged`. Seatwise rechecks the original audit, inventories (today or yesterday UTC), settings and evidence across the **whole workspace**, including usage statements and subscriptions on other invoices. A partial sheet or changed response bytes stop the comparison. Pending and declined assignments stay billed. Add `--hold-figma` exactly when Figma is present: all its assignments stay unchanged, even when comparing a Figma offer. Separately accepted application access loss requires `--include-access-loss` for modeling. The comparison creates no worklist.

The sample illustrates why the selection matters. With only the downgrade on record 3 accepted and record 2 pending, the existing Basic spare covers the move. The saved annual cost at renewal is USD 876 and the offer costs USD 1,038. Both are lower than with two downgrades, which require one additional Basic seat without reducing Pro below its minimum.

`--json` prints `contract_comparison` v1 for all proposals, v2 with `unchanged: true` for retained assignments or v3 with `decisions` for a reviewed comparison. In v3, `decisions` contains the audit and sheet hashes, `figma_held` and workspace-wide `counts` (pending, declined, accepted and accepted with access loss, counted separately). These identify the inputs, not proof of approval. Only `invoice_profiles` contribute to the costs and change counts in `current` and `proposed`.

`--export` creates a new private `.json` file without overwriting. In **37**, correct an occupied path, missing directory or wrong extension at the prompt, or press Enter for screen only. Protect profile keys and financial details. Each forecast's `cost` gives full amounts in currency hundredths: `monthly_cents` before changes, `next_month_cents` for the modeled assignments and `renewal_annual_cents` for those assignments at renewal. Savings are relative to each forecast's own bill.

The terminal separates renewal savings available without moving anyone from the additional effect of all proposals or only accepted changes. With `--unchanged` it shows only the first amount and the corresponding pooled renewal quantity. Counts on the invoice exclude decisions on other bills.

`difference` uses the same fields for **proposed cost minus saved cost**. Positive means the offer costs more. No currency conversion is performed.

A successful comparison can have `difference: null`. Check both `limitation` fields and the currencies. An unpriced assignment, missing destination rate, cap violation or incomplete usage statement withholds the entire affected invoice estimate, not just one member. Missing prices are not zero. These forecasts are not paid invoices or realized savings.

### Shared seat commitments

Some subscriptions count several tiers toward one minimum or cap. Choose **14** in `app edit` after pricing the tiers, or add this table to the [mapped example](../examples/custom.toml):

```toml
[contract.commitment]
tiers = ["pro", "basic"]
minimum = 7
shortfall_monthly_cents = 500
maximum = 8
```

The cap counts **billable quantities**, not people. The seven purchased seats count now; a basic top-up brings the total to eight even though some pro seats are idle. At renewal three pro seats (the tier minimum) and three basic seats count. The one-unit shortfall adds USD 5.00 per month before the 10% discount, lowering the potential annual renewal savings from USD 378.00 to **USD 324.00**. Keeping all assignments would leave a two-unit shortfall, saving USD 162.00 annually. The proposals contribute the remaining USD 162.00. The fee adds no inventory. It does not make a pro seat usable as a basic seat.

Use at least two distinct priced tiers from the same subscription. For a cap alone omit `minimum` and `shortfall_monthly_cents`. A positive minimum requires an explicit positive shortfall rate no greater than the lowest participating marginal price. Seat discounts and the monthly spend floor apply after this charge. Current billing, proposals, renewal and planned demand each use their own totals. A cap violation withholds the estimate. Don't use this model for shared entitlements, retroactive discounts, historical peak charges or agreements spanning profiles.

### Shared commercial agreements

Use this for **one invoice** covering separately priced subscriptions, not a pool of interchangeable seats. Set up each subscription's own tier rates, quantities and discounts first. Leave fixed fees and spend floors at zero on the individual profiles.

In a terminal choose **17** or run `seatwise contracts agreement suite`. For a new agreement, enter the listed profile keys, for example `east,west`. Seatwise uses their common currency and suggests their existing renewal if present. Resolve conflicting renewal dates or notice periods before grouping. Enter the shared monthly minimum and fixed fee in hundredths of the currency, then review every affected workspace and the notice deadline. Saving defaults to **no**.

On confirmation Seatwise creates the shared file first, then backs up and updates the participating profiles, moving renewal reminders to the agreement. This is not one atomic filesystem operation. Avoid simultaneous edits. If interrupted, check the files and private backups, then rerun the same command to finish missing bindings. A conflicting profile or missing workspace must be corrected first. `contracts list` rejects incomplete groups. Never delete just the shared file to undo a migration.

To edit terms, use the same command or choose **2** in `seatwise app edit east`. Press Enter to retain the current value, or `-` at the renewal prompt to remove reminders. This changes only the agreement, not membership or currency. Keep the private `.bak` files and re-audit all members.

When every affected subscription has a saved CSV or inbox, choose **Preview costs** to compare the current and proposed bills before saving. This works when you create an agreement, change its fees, floor or seat commitment, regroup members or split the invoice. If you replace `west` with `north`, both scenarios count `east`, `west` and `north`. The comparison includes `north`'s separate bill before the change and `west`'s separate bill afterwards. Unrelated inventories are not required.

Use one UTC inventory date across those subscriptions. A missing estimate for any of them withholds the combined figure for that scenario, not just the unpriced portion. Review the monthly cost difference separately from potential savings on seat changes. Seatwise rechecks the inputs after confirmation and stops before writing if they changed. Decline the preview to configure terms without reading inventories. A renewal-only edit or recovery from interrupted grouping skips the comparison. Saving terms never approves or changes licenses.

To change which subscriptions share an invoice, use **18** or `seatwise contracts agreement suite --members`. This changes local forecasts and reminders only. First verify the new terms with the vendor. Enter the **complete** list of profile keys that will stay together. For example, if `east,west` previously shared the invoice, entering `east,north` adds `north` and starts a separate invoice for `west`. New members need eligible independent pricing in the same currency. Any existing renewal must match the agreement. Keep at least two profiles including one original member, or enter `-` to retire the agreement and bill every member separately.

Each departing subscription keeps its tier rates, stock and discounts. Enter its own monthly minimum and fixed fee in hundredths (type `0` if none), then its own renewal date and notice days, or `-` for no reminder. Seatwise does not divide up the old fee or copy the shared renewal. The remaining group keeps the existing shared terms. Review all the new invoice scopes before confirming. Enter at the membership, renewal or final confirmation prompt cancels without saving.

Seatwise saves departures first, then replaces or retires the agreement, then binds additions. If interrupted before the group changes, rerun `--members` with the same complete selection and check any already unbound profiles' retained terms. If the new group was saved but an addition is missing its binding, rerun **without** `--members` to finish binding. Don't run other editors during these steps. Verify `seatwise contracts list` and `seatwise renewals`, then recreate detailed audits before reviewing changes. [Save a billing scope](#when-invoices-change) before editing if past invoices need the old membership.

For manual setup put `agreement = "suite"` **above all tables** in each participating profile. Keep each `[contract]` with its own currency, model, tier rates, discounts and quantities. Move the common fee, spend minimum and optional `[renewal]` out of the profiles. Create `seatwise.d/agreements/suite.toml`:

```toml
id = "suite"
currency = "USD"
members = ["custom/east", "custom/west"]
minimum_monthly_cents = 15000
fixed_monthly_cents = 1000

[renewal]
date = "2028-01-01"
notice_days = 60
```

Use at least two distinct `application/workspace` pairs, **not profile filenames**. Different mapped products can share an invoice. The agreement ID must match its filename and follow profile key rules. Run `seatwise contracts list` to check every binding. Both sides must agree, including when auditing just one profile. Use the same currency and renewal cycle. No Figma, independent fixed fees or spend floors, metered charges, peak true-ups, proration or planned additions in this model. Do not enter the same entitlement or allowance in multiple profiles.

Seatwise sums the discounted subscription costs, applies the shared minimum, then adds the fee **once**. It repeats that calculation for the current month, next month, renewal without assignment changes and renewal after proposals. With USD 180.00 in current charges before shared terms, USD 160.00 at renewal without changes and USD 130.00 after proposals, the example bills USD 190.00, 170.00 and 160.00 respectively. Of the USD 360.00 annual opportunity, USD 240.00 comes from unused stock and only USD 120.00 from proposals. The floor absorbs the rest. Capacity stays separate by tier and workspace.

```sh
seatwise audit --all --only east,west --report-details records --export joint.json
seatwise review --all --from joint.json --select east:2 --unchanged west --preview --json
```

Here the profile keys happen to match the workspaces. `--unchanged` rechecks the other member's detailed audit and holds every assignment there, even if it has proposals. The guided portfolio review offers this for skipped members. This is preview-only: omit `--unchanged` when exporting a manual worklist. Editing shared terms invalidates a prior review.

Single-profile audits and incomplete selections still show findings but **no standalone estimate**. Include every member with valid pricing and matching UTC inventory dates to price the group. A missing estimate excludes all in-scope members of that agreement from currency totals and triggers scheduled attention. Invalid bindings stop the operation. Check missing profile files with `contracts list` before scheduling.

Portfolio JSON v4 and selection preview v2 put the combined estimate in `totals.agreements.suite.billing`, already included in `totals.currencies`. A member's `summary.billing` is null. Its `agreement.before_agreement` records component calculations for historical checks, **not** invoice amounts or standalone savings. CSV adds an `agreement` column, leaves member costs blank and puts the combined amounts on the `agreement,suite` application/workspace row. History uses the saved terms, never the current files.

Renewal JSON v2 still counts all `profiles` but lists one notice or missing key (`agreement/suite`) per shared contract. Calendar exports likewise issue just one set of reminders. [Paid invoices](#reconcile-paid-invoices) use the same commercial scope.

#### Quantity commitments across subscriptions

If an invoice requires a combined minimum or cap, use `seatwise contracts agreement suite` and choose to set a billable seat commitment after entering renewal terms. Select exact `application/workspace/tier` keys from at least two subscriptions. Enter the **net** monthly fee per missing seat, not a percentage. To remove the commitment, enter `-` at the tier prompt and confirm the edit. Clear or revise it before removing any participating workspace. For manual setup append this to the shared agreement above:

```toml
[commitment]
tiers = ["custom/east/pro", "custom/west/pro"]
minimum = 9
shortfall_monthly_cents = 1000
maximum = 12
```

Only the named tiers count. Include purchased stock and any top-ups during the term. At renewal count assignments subject to each tier's own minimum. Per-assignment tiers use the greater of assignments and their minimum throughout. The fee is `max(0, minimum - combined units) × shortfall_monthly_cents`. Seatwise adds it **once**, after member discounts but before the invoice spending floor and fixed fee. A shortfall buys no seats and does not let one workspace consume another's inventory.

For example, East buys five Pro seats, West four, and each assigns four. Pro costs USD 20 and Basic USD 5. Each workspace proposes one downgrade. The current nine paid Pro units meet the minimum. Next month, both Basic top-ups cost USD 10 together, with all nine Pro units still billed. Renewing without changes leaves eight Pro units and a USD 10 shortfall fee. Renewing after both proposals leaves six and a USD 30 fee. With the shared terms above, monthly expense is **USD 190 now, 200 next month, 180 at renewal unchanged and 170 after proposals**. Annual opportunity falls from USD 360 to USD 240, split evenly between existing unused stock and proposals. Holding West unchanged in the preview yields USD 180 annually.

For a cap alone omit the minimum and fee. The fee cannot exceed the lowest discounted marginal rate of any participating tier. Do not count free or included tiers or reuse a tier in a subscription-level commitment. If any scenario exceeds the cap, the portfolio retains the findings but excludes the whole agreement from currency estimates. A different selection can fit the cap.

With a pooled commitment, portfolio JSON v5 and preview v3 include the counts in `totals.agreements.suite.billing.pool` (`current`, `next`, `retained`, `renewal`). An over-cap agreement has `above_cap: true` and no billing estimate. CSV adds `pool_` columns on the combined row. Saved member `minimums` let history recalculate the quantities without current profiles. Without pooled terms the earlier output versions are unchanged.

### Metered charges

Meter readings, peak-seat statements and paid invoices each require a regular CSV file of at most 64 MiB. Seatwise rejects oversized statements instead of pricing a partial file. For large invoice histories, split by complete months and reconcile each period separately.

For active-user or consumption charges, configure the meters during guided pricing or add `usage = "usage.csv"` **above all tables** in a mapped profile and append, for example:

```toml
[contract.meters]
hosts = { basis = "active_users", included = 2, block_size = 1, block_cents = 120 }
credits = { basis = "consumption", included = 100, block_size = 10, block_cents = 55 }
```

Provide one aggregate vendor reading per meter, including zeros, for the **complete calendar month before the inventory date**. For the sample's December 2026 inventory:

```csv
application,workspace,month,meter,basis,units
custom,sample,2026-11,hosts,active_users,4
custom,sample,2026-11,credits,consumption,111
```

This adds 2.40 for two billable active users and 1.10 for two started blocks of credits to the monthly estimate. Use the vendor's billable unique-user count, not Seatwise activity counts. Supply net rates: seat discounts, spend floors and proration do not apply to these charges. Do not also price the same usage as a seat. Seatwise holds measured costs constant across projections; reclaiming a license does not prove lower consumption. Missing files stop the audit. Incomplete, duplicate or mismatched readings withhold estimates. Keep the original statement for worklist review and verification.

### Estimate peak-seat overages

Use `seatwise app edit training` and choose **Set or replace peak-seat true-up terms**, or append these terms to the sample prepaid profile. Set the **opening** covered quantity, not the current `purchased` quantity after any true-ups. Use the net annual price per extra seat in hundredths, after all discounts. Replacing the full pricing model clears these terms.

```toml
[contract.true_up]
start = "2024-01-01"
frequency = "quarterly"
tiers.pro = { opening = 5, annual_cents = 21600 }
```

Save the vendor's maximum billable seats per period as `peaks.csv`. Point-in-time audits do not establish a peak. Include every configured true-up tier for every **closed** period of this contract year, even if usage was zero. The end date is the first day of the next period. Quarterly boundaries are three-month multiples from the original start, clamped to the last day of shorter months.

```csv
application,workspace,currency,start,end_exclusive,license,peak
custom,sample,USD,2024-01-01,2024-04-01,pro,7
custom,sample,USD,2024-04-01,2024-07-01,pro,6
custom,sample,USD,2024-07-01,2024-10-01,pro,8
custom,sample,USD,2024-10-01,2025-01-01,pro,9
```

Run `seatwise contracts true-up --app training --peaks peaks.csv --export overage.json` or choose **Estimate peak-seat overages**. In this quarterly model each new high above the opening commitment is charged only for the remaining quarters. The first two extra seats cost USD 324 for nine months. The drop to six does not undo that charge. The eighth seat costs USD 54 for three months. The ninth has no remaining months. Total: **USD 378**. For `frequency = "annual"` supply one peak for the entire closed year instead. A peak of nine costs **USD 864** at the full annual rate.

Use this only for matching twelve-month agreements with constant net overage rates and no separate mid-term purchases, credits or resets. [GitLab's reconciliation guide](https://docs.gitlab.com/subscriptions/quarterly_reconciliation/) illustrates the distinction; use the signed agreement for actual terms. Seatwise rounds each tier's period charge to the nearest hundredth, ties up. This is a cumulative estimate, not the outstanding balance. It does not change the profile, current capacity, projections or paid invoice totals.

**Compare an offer on these same peaks.** Choose **37**, select the profile, then **6**. Supply the vendor statement and a complete `[contract]` offer. No inventory is required. For example, copy the sample contract after adding the quarterly terms above:

```sh
seatwise contracts template training --out peak.offer.toml
# In [contract.true_up.tiers.pro], set opening = 6 and annual_cents = 24000.
seatwise contracts true-up --app training --peaks peaks.csv --terms peak.offer.toml
```

The offer covers one more opening seat but charges USD 240 rather than USD 216 per extra seat per year. The same peaks would cost USD 180 in the first quarter and USD 60 in the third, **USD 240 total instead of USD 378**. The USD 138 difference excludes the cost of buying extra opening coverage. Compare [recurring prices](#compare-contract-offers) separately. This is not an invoice, a forecast of future usage or realized savings.

Both sides must be standalone prepaid contracts for the same subscription. Keep the currency, start date, frequency and set of peak tiers fixed. A missing or duplicate reading, a period that hasn't closed or a peak above either tier's allocation cap blocks comparison. Check combined limits separately: peaks for different tiers need not occur together.

Use `--json` for private machine-readable output or `--export comparison.json` for a new private file. With `--terms`, `peak_charge_comparison` v1 includes the UTC run date, both sets of peak terms, period charges, totals and `difference_cents` (offer minus current, here `-13800`). Without `--terms`, `peak_charge_estimate` v1 reports only the saved contract.

### Reconcile paid invoices

Choose **Reconcile paid invoices** or run `seatwise contracts reconcile --invoices paid.csv --export confirmed.json`. Supply one row per standalone subscription or shared agreement and completed UTC calendar month in its pricing currency. The application and workspace must match; the invoice file is trusted, not fetched or authenticated. For example:

```csv
application,workspace,month,currency,baseline_cents,paid_cents,confirmed
custom,sample,2025-02,USD,12300,10500,true
custom,sample,2025-03,USD,12300,10000,false
```

Use a like-for-like baseline for the same period adjusted for unrelated changes. Set `confirmed` only after independently matching the paid invoice, scope and reduction to the change. Realized savings are confirmed baseline minus paid amount, including increases. Pending amounts are excluded. Totals stay separate by month and currency. Do not combine overlapping contracts or use an audit estimate as an invoice.

For each month present in the CSV, `invoice_reconciliation` JSON v2 counts `configured`, `confirmed`, `pending` and `missing` subscriptions in **every currently configured currency**, even one without a row that month. `unpriced` counts profiles outside those groups. A partial total covers only the confirmed subset. If none are confirmed the amount fields are absent, not zero. In the example, February has USD 18.00 in confirmed savings and March has no confirmed amount. Seatwise doesn't infer skipped months or which contracts existed historically.

With [shared agreements](#shared-commercial-agreements), use `agreement,suite,2025-02,USD,19000,16000,true` for one confirmed consolidated invoice. Do not supply rows for its members. JSON v3 counts **invoices**, not profiles, in each monthly coverage group. `agreements` counts consolidated contracts and `shared_subscriptions` counts the profiles they cover. A missing member profile, conflicting currency or duplicate invoice stops reconciliation rather than reporting a partial agreement.

To check a full quarter, enter the first and last months in menu option 16, or run:

```sh
seatwise contracts reconcile --invoices paid.csv --from-month 2025-01 --through-month 2025-03 --export quarter.json
```

Both endpoints are inclusive and must be completed UTC months. Supply only invoices within that period. With an explicit period, a file containing just the seven headers reports all invoices as missing. A blank file, unmatched invoice or out-of-period row is an error, not a filter. Without dates, the original submitted-month behavior is unchanged.

JSON v4 adds `period.from`, `period.through` and `period.currencies`. With just the sample subscription, January has one missing invoice, February one confirmed and March one pending. The USD period total is **1 of 3 confirmed**, with USD 123.00 baseline, USD 105.00 paid and USD 18.00 realized savings for February only. Missing and pending amounts never count as zero spend. Each shared agreement counts once per month. Without `--scope`, today's billing scope applies to every month. Split reports exceeding 100,000 month/currency groups.

### When invoices change

Suppose East and West shared one invoice in January, then started paying separately in February. Before splitting the agreement, save January's invoice list. After February and March have closed, save the new list. For each command, use the complete set of profiles and agreements that actually applied in those months. If the settings already changed, use a trusted archived copy in a separate private directory. Seatwise cannot reconstruct the old membership from current profiles or payment rows.

```sh
seatwise contracts snapshot --from-month 2025-01 --through-month 2025-01 --export joint.billing.json
# After the split, with the independent profiles:
seatwise contracts snapshot --from-month 2025-02 --through-month 2025-03 --export split.billing.json
seatwise contracts reconcile --invoices paid.csv --from-month 2025-01 --through-month 2025-03 \
  --scope joint.billing.json --scope split.billing.json --export quarter.json
```

In the guided menu, use **19** to save each scope. In **16**, enter the invoice CSV, then `*` at the first-month prompt. Enter one snapshot path at a time, press Enter to finish and supply the full window. Without any paths, Enter cancels.

Use the same seven CSV columns. With just those two subscriptions, the quarter expects **five invoices**: `agreement,suite` in January and the two individual application/workspace pairs in each later month. A member charge in January or a shared charge in February is an error. A month without rows still counts all then-expected invoices as missing. JSON v5 lists the effective ranges and unpriced, shared-subscription and agreement counts in `scopes`. Its `months` and `period.currencies` count each currency only where it applied. The aggregate report omits subscription keys.

Each private `billing_scope` v1 file (up to 16 MiB) stores completed UTC months, application, workspace, plan, currency and agreement keys. It excludes vendor account IDs, users, rates and payments. The checksum detects accidental changes, not who created the file. Verify the source, accounts, dates and completeness independently. Do not reuse keys for unrelated invoices or mix organizations. Each scope needs at least one priced subscription. Snapshots must cover the requested months exactly once, in any order, with no gaps, overlaps or extra months. Mid-month changes are not modeled.

New snapshots and current-profile reports use today's catalog rules. Historical reconciliation checks each trusted snapshot's checksum, structure, dates, invoice keys and currencies without applying later plan restrictions or filling gaps from current profiles. For example, a Linear invoice recorded before the catalog required a specific paid edition still counts for that month. It cannot enable pricing for a new audit.
