# Okta

Use this experimental integration only when **Okta alone controls the seats** through an existing commercial Figma Enterprise SAML app with SCIM provisioning. Seatwise changes Okta group memberships, never Figma directly. Start with an [offline audit](first-audit.md) and stay in `audit_only` if ownership is uncertain.

## Check the assignments first

Follow [Figma's Okta setup guide](https://help.figma.com/hc/en-us/articles/22773906477591-Manage-seats-via-SCIM-using-Okta). Seatwise doesn't create groups, rename them or configure provisioning.

- The active app needs **Create Users** and **Update User Attributes**. Seatwise checks `PUSH_NEW_USERS` and `PUSH_PROFILE_UPDATES` in the [app's enabled features](https://developer.okta.com/docs/api/openapi/okta-management/management/tags/application/other/getapplication).
- Use exactly four **assignment** groups in priority order **Full, Dev, Collab, View** (highest first). Each assignment profile must set only `seatType`, to the corresponding value. Check its SCIM mapping to `roles.^[type=='seatType'].value` in the core User namespace. **View must grant access.**
- Use static, Okta-managed groups dedicated to this app. Seatwise rejects imported groups, groups granting admin roles or other apps, and groups reused for [Group Push](https://help.figma.com/hc/en-us/articles/25516157472791-Manage-SCIM-groups-in-Okta) on this app. It checks for [group rules](https://help.okta.com/oie/en-us/content/topics/users-groups-profiles/usgp-create-group-rules.htm) that target the groups or reference their IDs in conditions.

Confirm that the app provisions the intended Figma tenant. Check other workflows and rules based on names or patterns yourself. Seatwise can't detect every dependency. Try all four assignments and overlapping memberships with an isolated test user first.

## Connect and map IDs

Edit the top-level `mode` and `figma_plan` in `seatwise.toml` before the first table. For Okta alone, add only `[okta]`; for mixed populations use [hybrid ownership](approvals.md#hybrid-ownership). Keep `dry_run = true`. Replace the fictional values with the lowercase org hostname, app instance ID and downstream tenant ID from Figma **SAML SSO**. Use `okta.com`, `okta-emea.com` or `oktapreview.com`, not a URL, custom domain or `-admin` host.

```toml
mode = "identity_provider"
figma_plan = "enterprise"

[okta]
domain = "seatwise-example.okta.com"
app_id = "0oaExample"
figma_tenant_id = "123"
auth = "oauth"
```

Prefer an [OAuth access token from Okta's org authorization server](https://developer.okta.com/docs/guides/implement-oauth-for-okta/main/). Discovery, preview and verification need `okta.apps.read`, `okta.groups.read`, `okta.roles.read` and `okta.users.read`. Only applying changes needs `okta.groups.manage`. Use the least privileged roles that can see all relevant assignments, groups, users, rules and roles. Restrict membership writes to the four groups. For an Okta API token, set `auth = "ssws"` explicitly; there's no automatic fallback.

```sh
seatwise doctor
seatwise okta login
seatwise okta groups
```

`login` stores an existing token locally through a hidden prompt. It doesn't test or refresh it. `groups` contacts only Okta. Compare the printed IDs and priorities with the app's **Assignments** tab, then copy the reviewed `[okta.groups]` table into your policy. Use immutable IDs, not display names. For example:

```toml
[okta.groups]
full = "00gFull"
dev = "00gDev"
collab = "00gCollab"
view = "00gView"
```

## Preview and verify

Use a separate authorized [Figma SCIM token](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites) for the same tenant. Don't rotate a working provisioning token just to run Seatwise. Enable only the intended direction (`apply_downgrades` or `apply_upgrades`) in `[policies]`, leaving dry run on. If SCIM omits email verification, add `--directory directory.csv` to the preview with an [independent verified binding](first-audit.md#trusted-directory-evidence). Supply the UTC export date:

```sh
seatwise okta login --figma
seatwise okta preview people.csv --as-of YYYY-MM-DD
```

Preview, apply and verification read both systems. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts. In addition to the [common checks](approvals.md#check-eligibility), the CSV email must match the Okta app username and primary email. The active user needs a synchronized **group** assignment. The **Okta app user's `externalId` must match the Figma user ID**. Exactly one mapped membership must agree with the app seat, Figma and export. Individual assignments or conflicting memberships block changes.

Follow [terminal approval](approvals.md#approve-a-batch) with `okta` as the provider. Seatwise adds the destination first. Before removing the source it rechecks ownership, both memberships and the winning seat in Okta and Figma. For Full to View, Full must still win during overlap. For View to Dev, Dev must already be effective. Never remove the last assignment to grant View.

Success requires the destination alone among the four groups, a synchronized app assignment and the target seat in Figma. Seatwise polls briefly, not indefinitely. If stopped, return to dry run and [recheck both systems](approvals.md#recheck-a-snapshot). Both groups might still be present.

`seatwise okta logout` and `seatwise okta logout --figma` forget the separate local tokens, not the upstream credentials.
