# Seatwise

Open-source, local-first Figma seat auditing and license optimization.

Seatwise analyzes Figma's admin People CSV export on your machine, explains which seat each person needs and flags missing evidence for human review. Later releases will be able to apply approved changes through whichever system already manages your seats.

> [!IMPORTANT]
> **Status: early development.** The CLI and Rust library support read-only CSV audits. The CLI also estimates costs and exports reports. Seatwise makes no network calls and changes no seats. It writes only the policy you create with `init` and reports you explicitly save.

Seatwise is a working name. It is an independent project and is not affiliated with or endorsed by Figma.

## Workflow

**Audit → Recommend → Apply and verify.**

1. **Audit.** Import the People CSV and evaluate each person's recent activity against your policies.
2. **Recommend.** Propose the lowest seat tier that covers what each person actually uses, with the reason and evidence behind it.
3. **Apply and verify** (planned). After you approve a subset of changes, apply them through the system that manages each person's seat, then confirm the seat Figma actually shows.

The audit engine does not know or care which identity provider you use. It only decides which seat a person needs. Separate integrations decide how to apply a change.

### Management modes

| Mode | Config value | How changes happen |
|---|---|---|
| Audit only | `audit_only` | Seatwise reports. Administrators make changes manually. This is the default. |
| Figma Direct (planned) | `figma_direct` | Seatwise updates seats through Figma's SCIM API for people whose seats no identity provider controls. |
| Identity provider (planned) | `identity_provider` | Seatwise changes group membership in your identity provider (for example Okta or Microsoft Entra ID), and your existing SCIM sync updates Figma. |
| Hybrid (planned) | – | Some people are managed through an identity provider and others directly, for example contractors or guests. |

Whatever the mode, one person's seat is only ever managed by one system.

### Plan requirements

The configuration validator checks the declared `figma_plan`. It doesn't connect to Figma or verify individual users' eligibility.

| `figma_plan` | `audit_only` | `figma_direct` or `identity_provider` |
|---|---|---|
| Not specified | Allowed | Plan required |
| `professional` | No People CSV | Not supported |
| `organization` | Allowed | No SCIM seat management |
| `enterprise`, `government`, `education_k12` | Allowed | Allowed |

Audits require a [People CSV export](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests). SCIM provisioning alone is not enough for [SCIM seat management](https://help.figma.com/hc/en-us/articles/22773906477591-Manage-seats-via-SCIM-using-Okta). Direct changes will also require a SCIM-managed member whose seat isn't controlled by an identity provider.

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

The audit engine and future integrations follow these rules:

- **One system per seat.** Never let two systems manage the same person's seat.
- **Downgrading never deprovisions.** A seat change can only move someone between Full, Dev, Collab and View. Seatwise cannot express deactivating someone (in Figma's SCIM API, `active=false` removes the person from the organization), removing them, or changing an admin role.
- **Dry run by default, approval always.** Nothing changes without explicit approval, and approval cannot be switched off.
- **Change limits.** A run that would make more changes than `max_changes_per_run` stops for additional review.
- **Snapshot before changes.** Previous seats and group memberships are recorded so changes can be reverted.
- **Idempotent changes.** Retrying an interrupted run never duplicates a change.
- **Verify the effective seat.** An accepted API request is not the same as a changed seat; Seatwise checks what Figma actually shows.
- **Missing evidence goes to a human.** Ambiguous or missing data is flagged for review, never guessed.
- **Protected people.** Admins are protected by default, and new hires and newly assigned seats get grace periods.
- **Local-first, no telemetry.** Your People data stays on your machine.
- **Credentials in the OS keychain.** Tokens never go in configuration files.

### Freed capacity is not the same as savings

Moving someone to View frees a paid seat for someone else, but according to Figma it [doesn't reduce the number of seats in your subscription](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Seatwise separates reusable capacity from [estimated bill changes](#estimate-billing-impact). It never assumes public list prices or treats a recommendation as an actual saving.

## Quick start

There are no releases yet. To build from source you need [Rust](https://www.rust-lang.org/tools/install) 1.85 or later:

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

## Configuration

`init` creates `seatwise.toml` in the current directory. `doctor` and `audit` require that file. Use `--config <PATH>` with any command to choose a different location. Edit the file to customize individual product windows or protect specific users. [`examples/seatwise.toml`](examples/seatwise.toml) documents the settings and defaults. Unknown keys are rejected, and credentials never belong in the file.

[`examples/people.sample.csv`](examples/people.sample.csv) is a small synthetic People CSV. Everyone in it is fictional, all addresses use reserved example domains, and the values are illustrative.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0. Feasibility | Confirm API capabilities, licensing, release approval and test environments. |
| 1. Audit engine | CSV audits, configurable policies, interactive CLI, local reports and billing estimates available. |
| 2. Figma Direct | SCIM inventory, supported seat updates, approval and verification. |
| 3. Identity providers | Okta and Microsoft Entra ID integrations, group mapping by immutable group IDs, and sync verification. |
| 4. Automation | Scheduled audits, notifications, approval workflows and recovery. |
| 5. Community | Provider SDK, additional identity providers and an optional self-hosted dashboard. |

SCIM provides identity and seat information, but not the product-level activity history in the People CSV, so the CSV remains the activity source.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please read the [Code of Conduct](CODE_OF_CONDUCT.md), and report security issues as described in [SECURITY.md](SECURITY.md). For help, see [SUPPORT.md](SUPPORT.md).

## License

[MIT](LICENSE)
