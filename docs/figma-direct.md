# Figma Direct

Use this experimental integration only for a **commercial Figma Enterprise** tenant you administer. It changes a seat through Figma SCIM, not through the regular REST API. SCIM membership doesn't prove who controls a seat. Never list people managed by [Okta](okta.md), [Entra](entra.md) or another provisioning workflow.

## Connect without permitting changes

Start with an [offline audit](first-audit.md). In Figma Admin, find the tenant ID under **SAML SSO** and obtain an authorized **SCIM Provisioning** token, not a personal access token. See [Figma's SCIM prerequisites](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites).

Edit the top-level `mode` and `figma_plan` before the first table in `seatwise.toml`. For Direct alone, add only `[figma_direct]`; for mixed populations use [hybrid ownership](approvals.md#hybrid-ownership). Replace the fictional tenant ID. Keep `[safety]`'s `dry_run = true` and both change directions disabled.

```toml
mode = "figma_direct"
figma_plan = "enterprise"

[figma_direct]
tenant_id = "123"
allowed_user_ids = []
```

`doctor` checks the policy offline. `login` stores a token in the OS credential manager through a hidden terminal prompt. It does not check access. `inventory` connects to Figma and counts SCIM users by seat, not everyone in the CSV.

> [!NOTE]
> `inventory`, `preview`, `apply` and `verify` read `https://www.figma.com/scim/v2/{tenantId}/Users`. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts to the SCIM table even without a seat update. Use `audit` if you want no remote interaction.

```sh
seatwise doctor
seatwise figma login
seatwise figma inventory
```

## Confirm ownership and preview

Use `seatwise figma inventory --show-users` **in a private terminal** to see native Figma IDs, emails and seats. Independently confirm ownership before changing the empty list. For example, `allowed_user_ids = ["42", "43"]` allows just those IDs. Use unique quoted positive decimal IDs of at most 20 digits without leading zeros, not emails or IdP identifiers. Remove IDs before handing control to another system.

Under `[policies]` enable only the direction you intend to review (`apply_downgrades` or `apply_upgrades`). Leave dry run on. If SCIM omits email verification, include `--directory directory.csv` with an [independent verified binding](first-audit.md#trusted-directory-evidence). Use the actual UTC date of the export from this tenant:

```sh
seatwise figma preview people.csv --as-of YYYY-MM-DD
```

The summary distinguishes proposals from people who pass individual checks. `--show-changes` reveals personal details. An empty allowlist permits no changes. In addition to the [common eligibility checks](approvals.md#check-eligibility), the native ID must still be on the list when you apply. Direct also refuses a non-null `externalId` as a possible sign of upstream control. Its absence isn't proof of ownership.

## What an approved change does

Follow [terminal approval](approvals.md#approve-a-batch) with `figma` as the provider. The client queries the individual by email, rechecks the native ID and seat, and skips an already effective target. Its only write is a [seat-only PATCH](https://developers.figma.com/docs/rest-api/scim-endpoints/#patch-users-endpoint) replacing `roles` with the single target `seatType`. It never sends `active` or `figmaAdmin`. A second read must confirm the target. Avoid concurrent changes: this is not an atomic batch.

If stopped, return to dry run and [recheck the snapshot](approvals.md#recheck-a-snapshot). `figma verify` matches the live inventory by native ID. Missing, ineligible or no longer allowlisted accounts require review.

Use `seatwise figma logout` to forget the local token for this tenant. It doesn't revoke the token at Figma.
