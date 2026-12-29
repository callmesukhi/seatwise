# Seatwise

Open-source, local-first Figma seat auditing and license optimization.

Seatwise is designed to analyze Figma's admin People CSV export on your machine, explain which seat each person needs and flag missing evidence for human review. Later releases will be able to apply approved changes through whichever system already manages your seats.

> [!IMPORTANT]
> **Status: early development.** This release is the project foundation: the core types, configuration format and command-line skeleton. The `audit`, `init` and `doctor` commands are placeholders. Seatwise does not read exports, change seats or make any network calls yet.

Seatwise is a working name. It is an independent project and is not affiliated with or endorsed by Figma.

## Planned workflow

**Audit → Recommend → Apply and verify.**

1. **Audit.** Import the People CSV and evaluate each person's recent activity against your policies.
2. **Recommend.** Propose the least expensive seat that covers what each person actually uses, with the reason and evidence behind it.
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

The mapping selects the least expensive seat that covers all supplied activity only when every requirement is known. The header checker flags missing activity columns and unfamiliar `last_seen_*` or `last_edit_*` columns for review. A blank edit date alone is not proof that someone is inactive.

## Safety principles

The types and configuration establish the following rules for future audits and integrations:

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

Moving someone to View frees a paid seat for someone else, but according to Figma it [doesn't reduce the number of seats in your subscription](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Seatwise reports will separate reusable capacity from savings that need a seat reduction at renewal, and will only claim an immediate invoice reduction when your billing terms actually produce one.

## Quick start

There are no releases yet. To build from source you need [Rust](https://www.rust-lang.org/tools/install) 1.85 or later:

```sh
git clone https://github.com/callmesukhi/seatwise.git
cd seatwise
cargo build --release
./target/release/seatwise --help
```

## Configuration

The library can load and validate `seatwise.toml`. The CLI does not load it yet. [`examples/seatwise.toml`](examples/seatwise.toml) documents the settings and defaults. Unknown keys are rejected, and credentials never belong in the file.

[`examples/people.sample.csv`](examples/people.sample.csv) is a small synthetic People CSV. Everyone in it is fictional, all addresses use reserved example domains, and the values are illustrative.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0. Feasibility | Confirm API capabilities, licensing, release approval and test environments. |
| 1. Audit engine | Project foundation (this release), CSV engine, configurable policies, interactive CLI and reports. |
| 2. Figma Direct | SCIM inventory, supported seat updates, approval and verification. |
| 3. Identity providers | Okta and Microsoft Entra ID integrations, group mapping by immutable group IDs, and sync verification. |
| 4. Automation | Scheduled audits, notifications, approval workflows and recovery. |
| 5. Community | Provider SDK, additional identity providers and an optional self-hosted dashboard. |

SCIM provides identity and seat information, but not the product-level activity history in the People CSV, so the CSV remains the activity source.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Please read the [Code of Conduct](CODE_OF_CONDUCT.md), and report security issues as described in [SECURITY.md](SECURITY.md). For help, see [SUPPORT.md](SUPPORT.md).

## License

[MIT](LICENSE)
