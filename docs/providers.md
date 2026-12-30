# Directory comparisons and provider SDK

Use a directory comparison when an existing integration synchronizes Figma but you need to check its assignments. It is **read-only**, including when dry run is off. You need commercial Figma Enterprise and a SCIM `externalId` containing the immutable upstream user ID, not an email or an app username. If your integration uses a different link, stay with a local audit.

A group might scope provisioning rather than select a seat. For example, [Google's Figma integration](https://knowledge.workspace.google.com/admin/users/advanced/configure-figma-user-provisioning) can map a custom seat attribute separately from provisioning groups. Removing a group could remove Figma access. None of the directories below proves the seat mapping, overlap priority **and** continued app access through these reads. There is no `apply` for them. Do not switch to Direct to bypass this restriction. For supported assignment changes see [Okta](okta.md), [Entra](entra.md) or [Figma Direct](figma-direct.md).

## Connect one directory

Set the four existing group or role IDs. The following values are fictional:

```toml
mode = "identity_provider"
figma_plan = "enterprise"

[providers.google]
directory_id = "C123"
figma_tenant_id = "123"
groups = { full = "g1", dev = "g2", collab = "g3", view = "g4" }
```

Replace `google` with the corresponding name below. `figma_tenant_id` is the downstream SAML tenant. For [hybrid ownership](approvals.md#hybrid-ownership), use the same short name under `[ownership]`, e.g. `google = ["42"]`. No group rename is needed. A mismatch, unknown membership control or overlapping groups calls for manual investigation, not an inferred seat.

| Directory | `directory_id`, optional `host` and ID format | Read access and comparison |
|---|---|---|
| `google` | Workspace customer ID beginning with `C`; alphanumeric Directory IDs. No host override. | [Admin SDK](https://developers.google.com/workspace/admin/directory/reference/rest/v1/members/hasMember): `admin.directory.user.readonly`, `admin.directory.group.readonly`, `admin.directory.group.member.readonly`. Checks the primary address and customer, direct and nested membership, and member roles. Nested checks have domain restrictions. |
| `onelogin` | OneLogin subdomain only; positive decimal **role** and user IDs. | [Read Users](https://developers.onelogin.com/api-docs/2/users/user-resource/): compare approved active users' `role_ids`, not the department-style `group_id`. Role provenance remains unknown. |
| `jumpcloud` | Organization ID; 24 lowercase hex digits for IDs. Default `console.jumpcloud.com`; also `console.eu.jumpcloud.com` or `console.in.jumpcloud.com`. | [Directory](https://docs.jumpcloud.com/api/1.0/index.yaml) and [graph](https://docs.jumpcloud.com/api/2.0/index.yaml) reads: `users.readonly`, `groups.readonly`. Use a restricted API key. Checks organization, account, membership method and paths. |
| `pingone` | Environment UUID. Default `api.pingone.com`; use the correct [regional host](https://developer.pingidentity.com/pingone-api/foundations/conventions/pingone-api-requests.html) for `ca`, `eu`, `com.au`, `sg` or `asia`. Lowercase UUIDs. | `dir:read:user`, `dir:read:group`, `dir:read:groupMembership` and the required [directory role](https://developer.pingidentity.com/pingone-api/platform/users/group-membership/read-one-group-membership-for-user.html). Checks environment, verified email, account state, group filters, sources and membership type. |
| `keycloak` | Realm name (letters, digits, `_`, `-`); set `host = "sso.example.com"` to your trusted DNS name. Root-hosted HTTPS only. Lowercase user and group UUIDs. | [Admin REST API](https://www.keycloak.org/docs-api/latest/rest-api/index.html): grant only reads of users, groups and user memberships in this realm. Checks email verification, enabled state, nested paths and federation indicators. Doesn't prove effective inherited entitlements. |

Use short-lived OAuth bearer access tokens except for JumpCloud. Verify the endpoint before saving a credential, especially for Keycloak. Use hidden prompts, never command-line arguments. `groups` resolves the four configured IDs; check the returned names locally. `preview` also needs a separate Figma SCIM credential. Figma's GET Users call can bind accounts to SCIM. A trusted [directory CSV](first-audit.md#trusted-directory-evidence) can supply independent email verification when Figma omits it.

```sh
seatwise provider google login
seatwise provider google groups
seatwise provider google login --figma
seatwise --directory directory.csv provider google preview people.csv --as-of YYYY-MM-DD
seatwise provider google logout --figma
seatwise provider google logout
```

Only matched, eligible Figma members with a unique external ID are looked up upstream. The comparison covers imported rows, not only changes. By default only counts are printed. `--show-changes` includes emails and evidence. A **direct assignment** is an observation of membership, not proof that it controls the seat. Financial projections cover all offline recommendations. If a read fails, check ID formats, permissions, pagination and tenant settings. `logout` removes a local credential, not the remote authorization.

## Custom providers

Implement `seatwise::provider::Source` using a trusted Rust application. `Mapping::inspect` resolves exactly four distinct immutable IDs. `Mapping::compare` checks a previously verified Figma user's external ID, normalized email and effective seat against one account and its complete mapped memberships. Reject incomplete reads; don't treat an API error as an empty set. No plugin code is dynamically loaded.

Alternatively serialize `seatwise::provider::Export` as version 1 JSON. The [example adapter](../examples/provider.rs) demonstrates both interfaces. To exercise the local path in a checkout, use the sample policy above with `[providers.custom]` instead of `[providers.google]`, `directory_id = "example"` and the same four IDs:

```sh
cargo run --locked --example provider > sample.inventory.json
seatwise provider custom groups --inventory sample.inventory.json
```

Real inventories contain personal data. Save them privately, not to terminal logs. Supply one unique active-state and membership record per user, unique normalized emails and group IDs, and the configured directory and Figma tenant IDs. IDs are up to 128 ASCII letters, digits, `_` or `-`. Use `unknown` when control or origin cannot be established. Maximum size: 16 MiB. The collection date must be today or yesterday UTC and match the People export date for comparison. Treat the file as trusted administrator input, not proof of access or authority to change it.

`custom groups` reads only the file. For a real comparison use `seatwise provider custom login --figma`, then `seatwise provider custom preview people.csv --as-of YYYY-MM-DD --inventory private.inventory.json`. No upstream token is read. A custom inventory never substitutes for independent Figma email verification.
