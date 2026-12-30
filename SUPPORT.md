# Troubleshooting and support

Start with `seatwise --version` and `seatwise --help`. Use `seatwise COMMAND --help` to check syntax. For an interrupted change, **stop, restore dry run and [recheck the original snapshot](docs/approvals.md#recheck-a-snapshot)**. Don't retry `apply` to see what happened.

## Installation

| Symptom | What to check |
|---|---|
| `seatwise` isn't found, or the version looks wrong | Check `command -v seatwise` on Unix or `Get-Command seatwise` in PowerShell. Check Cargo's install directory and `PATH`. A local build without installation needs an explicit executable path. |
| Rust edition, linker or OpenSSL error | Check `rustc --version` (1.85 or newer) and the [native build tools](docs/install.md#prerequisites) for your OS. Build with the committed lockfile. |
| Example files aren't found | Run the sample from the checkout or extracted archive directory, not Cargo's `bin` directory. |
| Checksum or revision mismatch, or the OS blocks the binary | Don't run the binary or bypass security controls. Check the [archive instructions](docs/install.md#verify-a-prerelease-archive) or build from a trusted checkout. |

## Application profiles

Run `seatwise app list` in the private working directory and `seatwise app check PROFILE` to inspect the saved plan and evidence settings offline. A named application is not necessarily a live connector. See the [application guide](docs/applications.md) for required normalized fields, reader prerequisites, JSON-only portfolio exports and notice deadlines. If `review` reports drift, audit the current input again and reselect proposals. Do not relabel an old export or edit a report to force a match.

## Policy and CSV

`seatwise doctor` checks the policy and local prerequisites. `seatwise doctor people.csv` also checks import issues. Add `--as-of YYYY-MM-DD` to check the declared export date and `--directory directory.csv` for export-day coverage. Missing mappings and stale dates are advisory: a valid policy can still be used for discovery and historical audits. Invalid settings, inconsistent activity extracts and import issues exit nonzero. [These checks](docs/readiness.md#check-local-inputs) don't read credentials, prove live access or evaluate recommendations.

| Symptom | Next step |
|---|---|
| Cannot read `seatwise.toml` or file already exists | Check the working directory and `--config PATH`. `init` creates a new policy; edit an existing policy rather than running setup again. |
| Invalid configuration | Check the indicated line against the [example](examples/seatwise.toml). Place `mode` and `figma_plan` before any table. Configure one owner unless using [hybrid](docs/approvals.md#hybrid-ownership), which requires one Figma tenant and non-overlapping ID lists. Don't add credentials. |
| Missing directory evidence | Check the UTC dates, normalized addresses and native IDs in the [independent export](docs/first-audit.md#trusted-directory-evidence). A blank group list means unknown, not no groups. Use `--activity` only with `--directory` and an extract ending on the People export date. |
| Missing or duplicate headers, no usable records | Re-export the original UTF-8 People CSV. Keep its [required and activity columns](docs/first-audit.md#understand-a-decision). A header alone or all records quarantined can't produce an audit. |
| Quarantined records | Check record numbers against the original CSV (header is 1). Check row widths, email addresses and seat names. Every occurrence of a duplicate email after trimming and lowercasing is quarantined. |
| Manual reviews despite a clean import | Check the real UTC export date, grace period dates and activity gaps. Don't fill blank fields with old dates or delete unfamiliar product columns. |
| No input prompts or an unexpected terminal error | Both stdin and stdout must be terminals for prompts. Use `init --defaults` or `audit people.csv --as-of YYYY-MM-DD --show summary` for scripts. Login and approval cannot be piped. |

## Reports and scheduling

| Symptom | Next step |
|---|---|
| Report not saved | Choose a new `.html`, `.csv`, `.json`, `.md` or `.xlsx` path in an existing, writable private directory. Use CSV or JSON if the workbook exceeds Excel limits. |
| Missing estimates | Check `[billing]`, quarantined rows and [purchased quantities by tier](docs/reports.md#estimate-billing-impact). Reusable seats aren't refunds. |
| Scheduled audit exits `3` | The summary was saved. Review it rather than retrying. `1` indicates an execution error and `2` invalid arguments. See [scheduling](docs/reports.md#schedule-an-offline-audit). |
| Export too old or in the future | Use a new export from today or yesterday UTC. Don't change the date to make an old file pass. Ordinary offline audits can use historical dates. |
| Delivered CSV refused | Check [inbox naming](docs/reports.md#delivered-exports), permissions and the newest file. Don't use symlinks or partially written exports. |
| History or notification rejected | Use summary JSON, not a detailed report. Select one report per month for history. Use the original snapshot and matching sibling receipt for batches. Never edit the files to make a check pass. |
| No webhook message | `audit` never sends one. Inspect `notify send --report reports/summary.json --preview` first. Before retrying a real send, check the receiver for prior delivery. |

## Provider commands

Use the setup guide for [Figma Direct](docs/figma-direct.md), [Okta](docs/okta.md), [Microsoft Entra ID](docs/entra.md) or [directory comparisons](docs/providers.md). Live provider commands are experimental and limited to commercial Figma Enterprise.

| Symptom | Next step |
|---|---|
| Token missing, expired or inaccessible | Check the configured tenant, app, auth scheme and OS account. Use the matching `login` in a private terminal; IdPs also need `login --figma`. Seatwise uses macOS Keychain, Windows Credential Manager or the Linux kernel keyring. Linux entries can expire or disappear on reboot. There is no plaintext fallback. |
| Login succeeded but access denied | Login only stores a token. Check its issuer, expiry, scopes and administrator roles. Use `figma inventory` or the provider's `groups` command to check read access. IdP `groups` doesn't check Figma. |
| Mapping mismatch or unsafe group | Compare live IDs, roles, priorities and provisioning settings. Check for rules, nesting and unrelated access. Don't copy changed IDs blindly or switch providers to force a move. |
| Missing, unverified or conflicting primary email | Use an independent verified email-to-Figma-ID binding from today or yesterday when SCIM omits verification. An explicit negative or conflicting match cannot be overridden. Use current evidence for `verify` too. |
| No eligible proposals | Read the skipped reasons. Check membership, identity, ownership, seat agreement and change directions. `Apply disabled` is expected during dry run. A local recommendation isn't live authorization. |
| Plan mismatch | Recheck the CSV, date, policy and current assignments. [Generate a new preview](docs/approvals.md#save-a-live-review-plan) instead of editing the plan. |
| HTTP 429, transport error or interrupted write | Wait before further reads. If a change might have been attempted, keep the [receipt](docs/approvals.md#read-an-execution-receipt) and use `verify` before any further action. |
| Verification fails or leaves unconfirmed targets | Use the original snapshot and matching tenant and group configuration. Check each system and its provisioning logs. A failed read doesn't establish whether a write succeeded. |

## Get help

Seatwise is in early development. For prerelease builds, include the tag and the commit in the archive's `REVISION` file.

- **Questions, bugs and ideas:** search [existing issues](https://github.com/callmesukhi/seatwise/issues) first. For a new report, include the version or commit, OS, sanitized command, expected result, actual result and exit code.
- **Security issues:** follow [SECURITY.md](SECURITY.md). Don't open a public issue.
- **Figma accounts, billing or seat questions:** contact Figma support. Seatwise is not affiliated with Figma.

Never post real People or directory exports, activity extracts, audit reports, dashboards, provider responses, tenant or group IDs, memberships, plans, snapshots, receipts, employee names, email addresses or credentials in an issue. Use synthetic data with reserved domains such as `example.com`.

Seatwise is maintained on a best-effort basis, and there is no commercial support.
