# Application workspaces

Run `seatwise` in a terminal, or search `seatwise app catalog [text]`. Work in a trusted private directory per organization. Keep the `seatwise.d` subdirectory and all reports outside source control. Profile and CSV paths are relative to the **working directory**, not the profile. Profiles contain no credentials. Keep the same working directory in scheduled jobs.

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

### Evidence contract

Supply a complete inventory, one assignment per normalized email and license key. Join activity and protections to your authoritative inventory first. Never treat an event log, login-only list or a list of active users as the roster. Normalize vendor timestamps to UTC `YYYY-MM-DD`. Duplicate assignments, malformed rows or invalid identities reject the whole input. Map the following headers by name in `[policy]`:

| Key | Default | Meaning |
|---|---|---|
| `email` | `email` | Unique person within this subscription |
| `license` | `license` | Exact normalized tier or add-on key |
| `protected` | `protected` | Explicit `true` for administrators, shared accounts, guests or other exclusions, `false` only after review |
| `assigned` | `assigned_on` | Date this entitlement was assigned |
| `signals` | `["last_active"]` | Last meaningful activity date columns. Choose signals and coverage appropriate to the subscription. |

The export day is day zero. A date exactly `days` old is outside the window (default 90; range 30–730). Respect `grace_days` (default 30; range 0–365). Missing, invalid or future evidence never establishes inactivity. One recent signal rules out inactivity. For a `downgrade`, a separately mapped `premium_activity` date can show that someone uses the app but not the paid feature. A recent premium signal protects the license. Leave the rule unset if retention or coverage cannot support that inference.

`inactive` can be `keep`, `downgrade` (requires a different `target` with a keep rule), `unassign`, `remove_addon`, `remove_access`, `suspend` or `deactivate`. All mapped actions are **manual recommendations only**. Never represent Figma with this schema. Use `app add figma --config seatwise.toml`; its typed seat changes, People CSV, protected users, per-product evidence and approvals stay separate.

## Contracts and deadlines

Use `seatwise contracts list` and `seatwise renewals --within 90` from the private directory. An optional `[renewal]` table on any profile records a quoted `date` and `notice_days` (0–730). Deadlines are calendar days, not business days. Passed deadlines stay visible; renewals are never assumed.

For Figma use [native billing](reports.md#estimate-billing-impact). For mapped applications see [the example](../examples/custom.toml). Each subscription has its own `[contract]`, currency and `tiers`, including zero-cost tiers. Supply negotiated monthly equivalents in hundredths, a per-tier `minimum` commitment and optional `maximum` allocation. Enter `purchased` for every prepaid tier and omit it for `per_assignment`. Apply `discount_bps` (100 basis points = 1%) to the total monthly seat amount before adding `fixed_monthly_cents`; rounding is to the nearest hundredth, ties up.

The example buys five pro and two basic seats. The proposals free two pro assignments but require one extra basic purchase. The current monthly commitment is USD 109.00; the next full month **costs USD 4.50 more**. At renewal, keeping a minimum of three pro seats and buying three basic seats could reduce the annualized bill by USD 378.00, including previously unused capacity. These are alternatives, not additive or realized savings. Missing rates, impossible inventory or a cap violation withhold estimates. Removal of access, suspension and deactivation do not count as reclaimed unless a tier explicitly sets `access_loss_releases_license = true` after contract review. Neither model accounts for taxes, mid-cycle proration, usage-based charges, pooled bundles or tiered true-ups. Omit pricing if the model does not fit.
