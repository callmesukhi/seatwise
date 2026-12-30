# Seatwise release notes

## 0.1.0 (prerelease)

Evaluate Seatwise with a local Figma People CSV. [Verify a prerelease archive or build from source](docs/install.md), then try the [sample audit](docs/first-audit.md#try-the-sample) without credentials.

### Audit and report locally

- Create an audit-only policy with `init`, check a Figma People CSV with `doctor` and review recommendations with `audit`. Each recommendation explains the activity behind it. Incomplete or ambiguous evidence goes to manual review.
- Adjust inactivity windows by product, protect specific people and administrators, and allow time for new hires and newly assigned seats. Invalid identities, duplicate emails and unknown seats are quarantined.
- [Export reports](docs/reports.md) as HTML, CSV, JSON, Markdown or Excel. Screen and file output default to totals. Contract terms are optional; prepaid estimates distinguish reusable capacity from potential savings at renewal.
- Run `audit --scheduled` from an external scheduler. Exit `3` means the summary was saved and needs attention.

### Review and verify changes (experimental)

- Choose one seat owner: [Figma Direct](docs/figma-direct.md) for explicitly listed user IDs, [Okta](docs/okta.md) or [Microsoft Entra ID](docs/entra.md) for dedicated assignment groups. Live commands support commercial Figma Enterprise only.
- Dry run is on and both change directions are off by default. [Saved plans](docs/approvals.md) are rechecked against the CSV, policy and live assignments. Applying changes always requires a fresh export, terminal selection and typed confirmation.
- Keep a private pre-change snapshot and execution receipt. `verify --snapshot` checks the current state without retrying or undoing writes.

### Known limitations

The integrations have been exercised with synthetic responses, not live tenants. Identity provider synchronization can lag or leave overlapping memberships. There are no unattended changes or automatic rollbacks. Moving someone to View must preserve access and doesn't reduce a prepaid subscription mid-term.

Check [GitHub Releases](https://github.com/callmesukhi/seatwise/releases) for `v0.1.0` assets. Linux x64, macOS Apple silicon and Intel, and Windows x64 archives are unsigned and not notarized. SHA-256 checksums detect corruption, not publisher identity. There is no registry package.
