# Getting help

Seatwise is in early development and has no releases yet.

- **Questions, bugs and ideas:** search the existing issues first, then open a new one.
- **Security issues:** follow [SECURITY.md](SECURITY.md). Don't open a public issue.
- **Figma accounts, billing or seat questions:** contact Figma support. Seatwise is not affiliated with Figma.
- **Scheduled audit exited with `3`:** the report was saved and needs review. See [scheduled audit exit codes](README.md#schedule-an-offline-audit).
- **Interrupted change or pending sync:** return to dry run, keep the snapshot and receipt, and run `seatwise <provider> verify --snapshot <PATH>` with `figma`, `okta` or `entra`. Follow the [recovery guidance](README.md#recheck-a-snapshot) before considering another change.

Never post real People CSV exports, audit reports, provider responses, tenant or group IDs, memberships, plans, snapshots, receipts, employee names, email addresses or credentials in an issue. Use synthetic data with reserved domains such as `example.com`.

Seatwise is maintained on a best-effort basis, and there is no commercial support.
