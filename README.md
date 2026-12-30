# Seatwise

Seatwise audits Figma seats locally from the command line. Give it a People CSV and it explains which seats to keep, which to change and which need human review. Add contract terms to estimate costs and reusable capacity.

**Start offline.** No account, API token or network connection is needed to audit a file. Seatwise doesn't upload your CSV or reports and has no telemetry.

> [!IMPORTANT]
> **Early development.** Prereleases are for evaluation. Live integrations are experimental, opt-in and limited to commercial Figma Enterprise. They have been tested with synthetic responses, not live tenants.

## Quick start

Check [GitHub Releases](https://github.com/callmesukhi/seatwise/releases) for prerelease downloads. To try one without Rust, [verify and extract the archive](docs/install.md#verify-a-prerelease-archive), then run the [sample audit](docs/first-audit.md#try-the-sample). Binaries are unsigned and not notarized.

To **build from source**, you'll need Git and Rust 1.85 or newer. Linux also needs `pkg-config` and OpenSSL development headers. See [installation](docs/install.md#prerequisites) for platform prerequisites and `PATH` help.

```sh
git clone https://github.com/callmesukhi/seatwise.git
cd seatwise
cargo install --locked --path .
seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20 --show summary
```

The [sample](examples/people.sample.csv) has 12 fictional people. Expect **3 proposed changes, 4 manual reviews and 5 keeps**. Remove `--show summary` in a terminal to explore the evidence. For example, Casey's recent Dev Mode use supports moving from Full to Dev. Jules has no dated activity, so Seatwise asks for review rather than assuming inactivity.

### Audit your own export

Save your [Figma People CSV](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests) as `people.csv` in a private directory outside the checkout. From that directory:

```sh
seatwise init
seatwise doctor people.csv
seatwise audit
```

The [setup guide](docs/first-audit.md#guided-setup) covers seat ownership, group mappings, policies and optional billing. `init` defaults to offline audit only; use `init --defaults` to skip the prompts. Neither overwrites an existing policy. `doctor` checks the import. `audit` asks for the CSV path and its UTC export date. It shows totals first. Individual views include emails and activity.

| I want to... | Guide |
|---|---|
| Understand recommendations and missing evidence | [First audit and seat requirements](docs/first-audit.md) |
| Adjust activity windows, grace periods or protected users | [Policy settings](docs/first-audit.md#adjust-the-policy) and [commented example](examples/seatwise.toml) |
| Review a fresh export, explain one record or exclude people for this run | [Monthly review](docs/first-audit.md#monthly-review) |
| Save HTML, CSV, JSON, Markdown or Excel | [Reports and privacy controls](docs/reports.md) |
| Compare prepaid and pay-per-assignment costs | [Billing estimates](docs/reports.md#estimate-billing-impact) |
| Run a one-shot job from an OS scheduler | [Scheduled audits and exit codes](docs/reports.md#schedule-an-offline-audit) |
| Approve selected changes or check an interrupted batch | [Plans, receipts and read-only recovery](docs/approvals.md) |
| Diagnose a problem | [Troubleshooting and support](SUPPORT.md) |

## Choose a seat owner

The People CSV provides activity evidence in every mode. SCIM tells you about assignments, not how people use each product. The audit recommends a seat; an optional integration can apply and verify the changes you approve. **Only one system should manage a person's seat.** If ownership is unclear, stay in audit-only mode.

| Owner | `mode` in `seatwise.toml` | What Seatwise can do |
|---|---|---|
| Administrator (default) | `audit_only` | Report locally. You decide what to change manually. |
| [Figma Direct](docs/figma-direct.md) | `figma_direct` | Update the seat role for explicitly listed Figma user IDs not managed by an identity provider. |
| [Okta](docs/okta.md) | `identity_provider` | Move users between dedicated assignment groups. Verify the effective seat in Figma. |
| [Microsoft Entra ID](docs/entra.md) | `identity_provider` | Move users between dedicated security groups. Verify group-derived app roles and the effective Figma seat. |

For mixed populations, [hybrid management](docs/approvals.md#hybrid-ownership) routes disjoint sets of Figma user IDs to named providers. Check [plan requirements](docs/first-audit.md#plan-requirements) before setting up a connection.

## Safety principles

- **A seat change isn't account removal.** Only Full, Dev, Collab and View are valid. In Figma SCIM, `active=false` removes a person from the organization. Seatwise never sends it or changes `figmaAdmin`. View must retain access.
- **Review before writing.** Dry run and admin protection are on by default. Both change directions start disabled. Only `figma`, `okta` and `entra` can change assignments, through `apply` or [monthly selection](docs/approvals.md#monthly-selection). Both paths require fresh data, terminal selection and exact confirmation, even with a saved plan. The default limit is 25 changes per run.
- **Record and verify.** Seatwise saves a private snapshot and execution receipt, rechecks assignments, skips verified targets and stops on uncertainty. An accepted request isn't proof that a seat changed. [Recheck the snapshot](docs/approvals.md#recheck-a-snapshot) without replaying writes.
- **Keep credentials local.** Tokens belong in the OS credential manager, never the policy file. Only explicit provider commands can contact remote services.

Moving someone to View can free a paid seat for someone else. It [doesn't reduce a prepaid subscription mid-term](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Seatwise reports reusable capacity separately from estimated savings.

## Project

Future work includes notifications, more identity providers, a provider SDK and an optional self-hosted dashboard. None of these are required for local audits.

[Release notes](CHANGELOG.md) · [Release checklist](docs/releasing.md) · [Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Private security reporting](SECURITY.md) · [MIT license](LICENSE)

Seatwise is an independent project, not affiliated with or endorsed by Figma.
