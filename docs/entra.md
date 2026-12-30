# Microsoft Entra ID

Use this experimental integration only when **Entra alone controls the seats** through an existing Figma Enterprise SAML app in the Microsoft commercial cloud. Seatwise reads Microsoft Graph v1.0 and Figma SCIM. It changes only Entra group memberships, not roles, users, provisioning settings or Figma directly. Start with an [offline audit](first-audit.md).

## Check the app and provisioning

Follow [Figma's Entra setup guide](https://help.figma.com/hc/en-us/articles/22766770509591-Manage-seats-via-SCIM-using-Microsoft-Entra-ID). Test all four assignments, including View and overlapping memberships, with a test user in an isolated tenant.

- Require assignment on the enabled SAML enterprise app. Assign exactly four cloud-only security groups, each to one enabled user app role with value `Full`, `Dev`, `Collab` or `View`. **View must grant access.** Don't assign users directly or give the groups other app grants.
- Use dedicated, static, non-mail-enabled groups without assigned licenses. Seatwise checks for dynamic membership and references to group IDs in dynamic rules, directory synchronization history, role-assignable or restricted groups, nesting and parent memberships.
- Use one active provisioning job with a successful last cycle. Sync **only assigned users and groups**, with user updates enabled, no scoping filters and no group provisioning. Map `objectId` to `externalId` and `AppRoleAssignmentsComplex([appRoleAssignments])` to the multivalued string `roles`, applied **Always**. Don't map `figmaAdmin`. If mapping `active`, use `Not([IsSoftDeleted])`. Leave fallback values for these attributes blank.

Confirm the downstream Figma tenant and provisioning scope yourself. Requiring assignment for sign-in doesn't prove the provisioning scope. Check access packages, privileged access, Conditional Access and outside automation. Graph can't establish every dependency. If membership could affect anything else, stay in `audit_only`.

> [!WARNING]
> Microsoft documents that [AppRoleAssignmentsComplex](https://learn.microsoft.com/entra/identity/app-provisioning/customize-application-attributes#provisioning-a-role-to-a-scim-app) sends a SCIM **add**, not a replace. Removing a group doesn't prove that an old role disappeared in Figma. Verify the effective seat on your test user. Multiple seat roles or an unexpected seat stop the move for review.

## Connect and map IDs

Edit `mode` and `figma_plan` before the first table in `seatwise.toml`. For Entra alone, add only `[entra]`; for mixed populations use [hybrid ownership](approvals.md#hybrid-ownership). Keep `dry_run = true`. Replace the fictional directory tenant ID, enterprise application's **object ID** (not the application/client ID) and downstream tenant ID from Figma **SAML SSO**.

```toml
mode = "identity_provider"
figma_plan = "enterprise"

[entra]
tenant_id = "11111111-1111-1111-1111-111111111111"
service_principal_id = "22222222-2222-2222-2222-222222222222"
figma_tenant_id = "123"
```

Use a short-lived **Microsoft Graph access token** from your organization's approved sign-in process. For delegated access use `Directory.Read.All` for [assignments](https://learn.microsoft.com/graph/api/group-list-approleassignments?view=graph-rest-1.0) and directory reads, and `Synchronization.Read.All` for [provisioning](https://learn.microsoft.com/graph/api/synchronization-synchronizationschema-get?view=graph-rest-1.0). Only approved [membership changes](https://learn.microsoft.com/graph/api/group-post-members?view=graph-rest-1.0) need `GroupMember.ReadWrite.All`. The signed-in account also needs appropriate directory roles and access to the groups. Restrict write authority to those four groups. Don't grant user, directory, application role or provisioning write permissions.

```sh
seatwise doctor
seatwise entra login
seatwise entra groups
```

`login` stores the token locally through a hidden prompt. It doesn't test or refresh it. `groups` contacts only Graph. Compare the printed group and role IDs with **Users and groups** on the enterprise app. Copy the reviewed `[entra.groups]` table into your policy. Store group IDs, not display names or role IDs. For example:

```toml
[entra.groups]
full = "33333333-3333-3333-3333-333333333333"
dev = "44444444-4444-4444-4444-444444444444"
collab = "55555555-5555-5555-5555-555555555555"
view = "66666666-6666-6666-6666-666666666666"
```

## Preview and verify

Use a separate authorized [Figma SCIM token](https://developers.figma.com/docs/rest-api/scim/#scim-prerequisites). Don't rotate a working synchronization token just for Seatwise. Enable only the intended direction (`apply_downgrades` or `apply_upgrades`) under `[policies]` and leave dry run on. If SCIM omits email verification, add `--directory directory.csv` to the preview with an [independent verified binding](first-audit.md#trusted-directory-evidence). Supply the UTC export date:

```sh
seatwise entra login --figma
seatwise entra preview people.csv --as-of YYYY-MM-DD
```

Preview, apply and verification read both systems. Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts. In addition to the [common checks](approvals.md#check-eligibility), the normalized CSV email must match Entra `mail` and the user principal name. **Figma `externalId` must equal the Entra user object ID.** There's no email-only fallback. The enabled member needs exactly one mapped direct membership and matching [group-derived app role](https://learn.microsoft.com/graph/api/user-list-approleassignments?view=graph-rest-1.0) consistent with Figma and the export.

Follow [terminal approval](approvals.md#approve-a-batch) with `entra` as the provider. Seatwise adds the destination first. Entra has no documented seat priority during overlap. Both direct memberships and both app role grants must be present, and Figma must show a single unambiguous source or target seat. Seatwise rechecks ownership and grants before [removing only the source membership reference](https://learn.microsoft.com/graph/api/group-delete-members?view=graph-rest-1.0). It never deletes the directory user.

Success requires destination-only membership and grant plus the target seat in Figma. [Provisioning cycles](https://learn.microsoft.com/entra/identity/app-provisioning/how-provisioning-works) can outlast the brief wait. If stopped, return to dry run and [recheck the snapshot](approvals.md#recheck-a-snapshot) later. Never remove the last assignment to grant View.

`seatwise entra logout` and `seatwise entra logout --figma` forget the local Graph and Figma tokens respectively. They don't revoke upstream credentials.
