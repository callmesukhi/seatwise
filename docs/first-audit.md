# Your first seat audit

An audit answers a local question: which seats does the recorded activity support? It doesn't sign in, fetch activity, change access or send telemetry. You can stop at a report, even if your organization manages seats through an identity provider.

## Try the demo

Run `seatwise demo` from any directory, even if you installed only the executable. Or choose **32** from the home menu. The demo audits a fictional Figma team and a custom subscription entirely in memory. It reads no local profiles and saves nothing. Answer `y` to see the proposals, or use `seatwise demo --show-proposals`.

Of 17 assignments, five have proposals and five need review. Only the custom app has prices. At renewal, resizing unused capacity alone could reduce annual spend by USD 270. Downgrading the inactive user as well would bring that to USD 432. Including the second proposal instead brings the total to USD 378: the Pro minimum still applies and the second downgrade requires buying another Basic license. The next monthly bill would **increase** by USD 4.50. None of these estimates are realized savings.

## Try the sample

After [installation](install.md), run these commands in the checkout or extracted archive. For an archive, replace `seatwise` with `./seatwise` on Linux or macOS, or `.\seatwise.exe` in PowerShell. The commands use the [example policy](../examples/seatwise.toml) and [12 fictional people](../examples/people.sample.csv), not a local `seatwise.toml` or your Figma account.

```sh
seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20 --show summary
```

`doctor` should report **12 imported, 0 quarantined**. It checks the file, not whether each person has enough activity evidence. The audit uses the sample's export date, so its result stays the same when you run it later. In a terminal, progress messages precede this summary:

```text
Seat audit  |  2026-12-20 UTC  |  Read-only
12 audited, 0 excluded, 0 quarantined

    3  Proposed changes
          1  Collab -> View
          1  Full -> Dev
          1  Full -> View
    4  Manual reviews
    5  Keep current seat
  All: 7 of 11 paid seats with recent activity (including views)
  Guests: 0 of 0 paid seats with recent activity (including views)
  2 proposals without confirmed SCIM provisioning. Projections include all proposals, not just automated changes.

No seats changed.
```

Remove `--show summary` to browse in a terminal. Type a letter and press Enter. **Individual views other than proposals and follow-ups show emails and activity.**

| Key | What to look for in the sample |
|---|---|
| `p` | Check proposed seat moves and confidence for records 4, 6 and 7 without emails or activity dates. In scripts, use `--show proposals`. |
| `c` | Casey used Dev Mode recently but last edited a Design file outside the window. Seatwise proposes Full to Dev. Emery has dated but old activity, so Full to View is a medium-confidence proposal. |
| `r` | Jules has no activity dates. That's missing evidence, not proof of inactivity. Devon edited Slides, but the export can't tell us which editing mode. |
| `f` | Investigate the same four reviews by CSV record (5, 10, 11 and 13) without emails or activity dates. In scripts, use `--show follow-ups`. |
| `k` | Avery is a protected administrator. Gray is still in the new-hire grace period. |
| `i` | Explain one CSV record. Try `4` for Casey. The header is record 1; multiline records count once. |
| `x` | Exclude records for this review only. For example, enter `4,6` to remove both proposals. All numbers must be in the current review. |
| `u` | Undo temporary exclusions. Policy exclusions remain in effect. |
| `e` | Save a [report](reports.md). Press Enter at the detail prompt for totals only. |
| `q` or Enter | Leave without making changes. Browsing is never approval. |

For groups larger than five, use `n` and `p` to page through results and Enter to return to the menu. Excluded people still occupy their current seats, but their decisions disappear from subsequent exports and selection. Totals and projections update immediately. Nothing edits the CSV, the policy or a report you already saved.

## Use your own export

1. Create a private working directory **outside** the checkout. On Linux or macOS set `umask 077` before creating the directory; on Windows restrict the directory's inherited permissions. Avoid shared folders and logs.
2. Download the [People CSV from Figma Admin](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests). Save the original as `people.csv` there and note the **UTC date of export**. Use a regular file up to 64 MiB. Don't split the export or omit users. SCIM inventory alone doesn't contain the product activity history.
3. Open a terminal in that directory. Run `init` once, check the import, then start the guided audit:

```sh
seatwise init
seatwise doctor people.csv
seatwise audit
```

`init` creates a new private `seatwise.toml`. If you already have a policy, skip `init`; it never overwrites a file. Use `--config PATH` to select a different policy. `doctor` checks local prerequisites, not credentials or live access. Add `people.csv --as-of YYYY-MM-DD` to check the declared UTC export date and optional directory coverage. See [readiness and isolated pilot](readiness.md).

### Guided setup

When you **connect Figma from the application menu**, choose a profile key, then a policy. Enter uses the displayed path (`seatwise.toml` by default) or starts setup there if it's missing. Type `:file` to choose another trusted policy, including a v0.2.0 policy, `:new` to create `seatwise.figma.PROFILE.toml` in the working directory, or `-` to cancel. Existing files are never overwritten.

For a new policy, choose your plan. Professional lacks the [required People export](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests), so setup stops without writing files. Organization and `unknown` go straight to offline audit settings. Only commercial Enterprise offers live setup, still off by default. A known edition is saved as `figma_plan` even for an offline audit. Standalone `seatwise init` starts at step 1.

1. Press Enter for **audit only**, or choose Figma Direct, an identity provider or [hybrid ownership](approvals.md#hybrid-ownership). Live setup requires commercial Enterprise and the Figma SAML tenant ID. For hybrid, enter distinct owner keys, for example `figma,okta`.
2. Map existing assignments by ID. Enter the four group IDs for Okta or Entra, or leave them for discovery. [Comparison-only directories](providers.md) need four group or role IDs up front. List direct owners and each hybrid population by **native Figma user ID**. Empty lists allow no changes; don't rename groups or guess who owns an assignment.
3. Choose common or per-product activity windows, grace periods, guest handling, the change limit and optional [organizational protections](#trusted-directory-evidence).
4. Skip estimates or enter [contract prices and capacity](reports.md#estimate-billing-impact). Rates are monthly, in hundredths of the currency. If you skip this step, you can [add pricing later](applications.md#update-a-subscription) for a named profile with its own local policy.
5. Review the local settings. Each connection defaults to **stay offline**. Only an explicit check reads saved credentials or prompts privately to save or replace them. Checks read live group mappings where applicable and Figma inventory. Figma GET Users can bind accounts to SCIM. Confirm discovered group IDs only after reviewing the assignments. Saved tokens remain in the OS store even if you cancel the file. Read access doesn't prove safe changes.

Confirm file creation. Every new policy starts with dry run and administrator protection on, upgrades and downgrades off. If you deferred mapping, use `seatwise okta groups` or `seatwise entra groups` after login and review the returned IDs before adding them to the policy.

Connecting a profile is a separate decision. Review the plan, management mode, billing currency and protection counts. Provide the People export and optional [independent evidence](applications.md#save-figma-evidence) for a local preview, or skip the inventory to set it up later. **Enter at the final save prompt declines the profile.** A policy you already created stays available for `:file`.

At the audit prompts enter `people.csv` and the actual export date, not today's date or the last activity date. You can audit historical data. [Scheduled audits](reports.md#schedule-an-offline-audit), saving live review plans and applying changes require an export from today or yesterday UTC.

### Monthly review

Run `seatwise monthly` in a terminal with **today's or yesterday's UTC export**. You can also supply `people.csv --as-of YYYY-MM-DD` or use `--inbox incoming` for [delivered exports](reports.md#delivered-exports). Use `audit` instead for the historical sample.

The six steps check freshness, reconcile identities, evaluate activity, show financial impact, let you review or export decisions and finish with the outcome. **The default is offline**, even with a live provider configured. `--directory directory.csv` shows how many imported people have verified IDs on the export date. This is not live verification.

For an optional live comparison, add `--live figma`, `--live okta`, `--live entra` or one [comparison-only directory](providers.md) such as `--live google`. For `--live custom`, also supply `--inventory private.inventory.json`. Review the prompt before allowing reads: Figma can bind accounts to SCIM. Without `--snapshot`, even an eligible change cannot be applied. See [how to enable selection](approvals.md#monthly-selection).

### Without prompts

For a **new** policy use `seatwise init --defaults`. With either input or output redirected, `init` requires `--defaults` and `audit` needs both a path and `--as-of` or a trusted `--inbox`. Replace `YYYY-MM-DD` below.

```sh
seatwise audit people.csv --as-of YYYY-MM-DD --show summary
```

Any `--show` skips the menu. Redirected output defaults to totals, including configured financial estimates. `--show changes`, `reviews`, `keeps` or `all` explicitly include personal details. Use `NO_COLOR=1` for plain terminal output. [File detail](reports.md#choose-what-to-save) is independent of the screen.

## Adjust the policy

Edit the existing keys in `seatwise.toml`, then run `seatwise doctor`. Use a regular UTF-8 file up to 1 MiB, including comments. Unknown keys are rejected. Keep credentials out of this file. The [commented example](../examples/seatwise.toml) shows every product and the optional settings.

| Setting | Default and effect |
|---|---|
| `mode` | `audit_only`. A local audit gives the same recommendations regardless of provider, dry run, allowed change directions or batch size. |
| `[inactivity_days]` | 90 days per product, adjustable from 30 to 730. A 90-day window includes the export day and the preceding 89 UTC dates. |
| `[policies]` grace periods | `new_hire_grace_days` and `new_paid_seat_grace_days` are each 30 days (0 to 365; 0 disables that window). A person in either applicable window keeps the current seat. |
| `protect_admins`, `protected_users` | Administrators are protected by default. To keep specific people on their seats, set `protected_users = ["casey@example.com"]` under `[policies]`. |
| `guest_handling` | `report_only` keeps guests' seats. `exclude` omits guest decisions; `include` evaluates guests like members. Live changes still require a non-admin member. |
| `[safety]` and change directions | `dry_run = true`, `max_changes_per_run = 25` (1 to 500). `apply_upgrades` and `apply_downgrades` under `[policies]` both default to `false`. |

### Trusted directory evidence

Supply a private **independent** directory export with `--directory directory.csv` on `doctor`, `audit`, `monthly`, preview, apply and verification commands. Never infer verification from the People CSV or generate this file from the SCIM response it is meant to check. Use a trusted administrator-controlled source. For example:

```csv
as_of,email,figma_user_id,email_verified,department,groups
2026-12-20,casey@example.com,42,true,Engineering,Developers;On call
2026-12-20,emery@example.com,,true,Marketing,-
```

Use one row per normalized address. IDs are unique native Figma IDs; omit the ID for offline-only people. Use `true` only for independently verified addresses. List all effective groups separated by semicolons. `-` means confirmed no groups; a blank means unknown. Malformed rows or duplicate identities invalidate the file. The Rust API is `config.with_directory(reader)`.

```toml
[policies]
protected_groups = ["On call"]
minimum_seat_by_department = { Engineering = "Dev", Marketing = "Collab" }
```

Group and department matching ignores case and surrounding whitespace. Protected people keep their seat. A department minimum can raise the activity-based target but can't lower it or resolve missing evidence. When these rules need missing group or department data, including a missing row for the export date, Seatwise requests review.

### Plan requirements

`figma_plan` describes the plan you declare, not a live entitlement check. For an audit you can omit it. `organization` supports audits only; `professional` lacks the required People export. `enterprise`, `government` and `education_k12` pass the SCIM plan check in the policy, but live commands support **commercial Enterprise only**. Never use Government credentials with this client. See [SCIM seat management](https://help.figma.com/hc/en-us/articles/360048787534) and [Figma's SCIM schema](https://developers.figma.com/docs/rest-api/scim-supported-schemas/).

## Understand a decision

The importer expects UTF-8 CSV. Column order doesn't matter. Required headers are `name`, `email`, `role`, `date_added`, `seat_type`, `paid_seat_date_assigned` and `scim_provisioned`. Keep the product columns too: see the [sample header](../examples/people.sample.csv). Missing or unfamiliar `last_seen_*` or `last_edit_*` columns are evidence gaps. See [import troubleshooting](../SUPPORT.md#policy-and-csv).

Seatwise checks protections first. For everyone else, invalid or future dates, missing dates needed for grace periods, missing activity columns or no dated activity require review. Dates and timestamps are evaluated in UTC. An old date is different from a blank cell: a recent view with a blank corresponding edit date blocks a downgrade. Dev Mode has no edit column.

Seatwise combines all recent requirements and picks the lowest qualifying seat in the order View, Collab, Dev, Full. This order follows the [seat comparison](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma), not your contract prices.

| Recent activity | Requirement |
|---|---|
| Editing Figma Design files | Full |
| Using Dev Mode | Dev or Full |
| Editing FigJam | Collab, Dev or Full |
| Viewing Design, FigJam or Slides | Any seat, subject to the evidence checks above |
| Editing Slides | Review: [design mode](https://help.figma.com/hc/en-us/articles/24170630629911-Explore-Figma-Slides) requires Full, but the CSV doesn't distinguish modes. |
| Make, Sites, Buzz or Weave | Review: the recorded activity doesn't establish a single minimum tier. |

Before July 2026, Design dates could include Make activity. If those dates are still in either window, Seatwise asks for review. When all dated activity is outside its windows and the evidence checks pass, View is sufficient. Check the reasons before acting; a [billing projection](reports.md#estimate-billing-impact) isn't permission to move anyone.
