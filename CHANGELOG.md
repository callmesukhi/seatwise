# Seatwise release notes

## Unreleased (1.0.0-dev)

This is a development build, not a published 1.0 release. The 0.3–0.9 milestones are development commits, not separate downloads.

- [Shared commercial agreements](docs/applications.md#shared-commercial-agreements) combine mapped subscriptions under one spending floor, fixed fee, renewal and invoice. Use `review --all --preview --unchanged PROFILE` to include a member without selecting any of its proposals. Reports with agreements use portfolio v4, preview v2, renewal v2 and invoice v3. Independent reports retain their existing versions.
- Per-assignment contracts can set an `included` quantity per tier. Only excess assignments count toward usage of the tier's marginal rates, including in renewal and growth scenarios.
- Prepaid contracts now accept `unlimited = true` for verified free tiers. These assignments stay in the inventory without consuming purchased capacity or generating top-ups.
- The interactive home shows subscriptions, proposals and currency-separated costs from saved inputs. Search 60 named products plus custom applications by name or category. Of these, 33 are unverified CSV templates, not integrations.
- Catalog v25 adds [1Password Business](docs/applications.md#1password-business). Replace template rules with `keep` or member-only `review`, bind the account and reconcile members and guests separately. Standard pricing includes 20 guests. Regenerate detailed audits and worklists.
- Catalog v24 adds [HubSpot seats](docs/applications.md#hubspot-seats). Replace former template rules with `keep` or an eligible manual downgrade to `view-only`. Only confirmed seats-based plans support pricing and proposals. Regenerate detailed audits and worklists.
- Catalog v23 adds the [Smartsheet Seat type report](docs/applications.md#smartsheet-paid-members). Replace former template rules with `keep` or `review` for paid Members on the current model. Include numeric `user_id` and the independent `assigned_members` count. Price only `member`. The `review` rule now accepts `premium_activity` to distinguish underuse from inactivity without forecasting savings or offering a downgrade.
- Catalog v22 imports [Webex Suite](docs/applications.md#webex-suite) service access from Control Hub by site and email. Replace former Webex template rules with `keep`, or `review` on `suite` with both catalog signals. Recreate detailed audits and worklists.
- New archives include `BINARY.sha256` and an offline [per-user installer](docs/install.md#install-the-verified-cli-for-your-user). `install --upgrade-from` and `install --rollback-to` both require the previous executable's SHA-256. Verify the archive separately first.
- [Link separately inventoried add-ons](docs/applications.md#protect-a-base-in-another-profile) in the base profile with `required_by` or `app edit` option 15. Required seats stay assigned and priced, even in filtered audits. Conflicting snapshots stop a portfolio run. `verify --all` uses the original add-on roster in `--before` for both checks when both profiles are selected.
- Catalog v21 adds offline [Gemini in Workspace](docs/applications.md#gemini-in-workspace) activity JSON. Replace former Gemini template policies with `keep` or `review` for `expanded` on eligible plans. Other plans allow only `keep` without pricing. Don't include base Workspace costs. Regenerate detailed audits and worklists after upgrading.
- `app roster PROFILE --out roster.csv` and guided option 13 create a private header-only CSV for a [selected source](docs/applications.md#choose-a-source-for-a-saved-profile). Use `--source` for native reports, API readers or external collectors.
- Activity before a mapped license's current assignment no longer supports a downgrade or inactivity finding. Detailed audits mark those observations with `recent: null`.
- Catalog v20 adds a [ZoomInfo Usage Insights](docs/applications.md#zoominfo-usage-insights) preset. Map both last login and last activity, not credits. Existing ZoomInfo profiles can retain their date mappings but must use `keep` or `review`. Regenerate detailed audits and worklists with the new catalog.
- Catalog v19 checks [Dropbox team licenses](docs/applications.md#dropbox-team-licenses) against the dashboard total, including pending invitations and suspended members. Replace previous Dropbox template rules with `keep` or `review` on `team` and supply the two new roster fields for recognized team plans. Unknown plans allow only `keep`. Regenerate detailed audits and worklists.
- [Export renewal dates and notice deadlines](docs/applications.md#contracts-and-deadlines) to a private `.ics` calendar without contacting any service. Scheduled checks still require JSON to include missing terms.
- [Invoice reconciliation](docs/applications.md#reconcile-paid-invoices) is available in the terminal menu. JSON v2 distinguishes missing, pending and confirmed invoices across currencies and omits amounts when none are confirmed.
- Catalog v18 imports [Outreach users JSON](docs/applications.md#outreach-unlocked-seats) offline for review only. New profiles use `last_sign_in` alongside `last_outreach_activity`. Earlier single-signal profiles still support mapped CSVs. Regenerate detailed audits and worklists after catalog changes.
- Catalog v17 adds optional [Zoom host reports](docs/applications.md#zoom-host-reports). `--host-periods` uses dated ranges, not invented meeting dates. A range crossing the inactivity cutoff needs review. Existing `last_hosted` profiles stay offline. Regenerate detailed audits and manual worklists after upgrading.
- Catalog v16 distinguishes accepted reporting periods from periods that can [show inactivity](docs/applications.md#choose-a-source-for-a-saved-profile). `app check`, native imports and reader preflight warn about event cutoffs. Saved Gong reader dates must fall inside the same 120-day range as the original read.
- Catalog v15 adds [Salesforce User SOQL CSVs](docs/applications.md#salesforce-base-licenses). Compare active base licenses with a trusted roster. The native path requires independent usage and allows investigation, not changes. Existing mapped rules remain available for separate evidence.
- Catalog v14 adds [GitHub Copilot organization activity CSVs](docs/applications.md#github-copilot-organization-activity). The importer and seats reader enforce the 90-day retention limit on `last_copilot_activity`. Recheck longer windows and regenerate detailed audits before selection.
- `verify --all` or `*` in the guided verification menu compares a whole manual worklist bundle with independent entitlement exports and writes a single private receipt. Invalid inputs produce no partial result.
- `verify --template` and guided option 15 prepare private verification CSVs for a single worklist or a portfolio. Only selected users appear. Emails and observed states stay blank for independent collection.
- Catalog v13 adds offline [Box managed account](docs/applications.md#box-managed-accounts) activity imports. Replace older Box template rules with `keep` or `review` for `managed`. No license changes are offered: inactive managed users are still billed.
- Catalog v12 adds `inactive = "review"` to operator-defined policies. With sufficient coverage it flags inactivity without releasing capacity, forecasting a change or offering a handoff.
- `app check PROFILE --json` and the guided activity menu show [which dates to collect](docs/applications.md#choose-a-source-for-a-saved-profile), which columns to omit and which report periods fit the saved policy, without reading an inventory or contacting a vendor.
- `app fetch --check-only` validates the reader roster offline without a token. Fetches now require the mapped assignment, independent activity and applicable ownership headers before opening the credential store.
- Catalog v11 adds [Miro Enterprise](docs/applications.md#miro-enterprise) organization reads and a manual Free Restricted preset for confirmed flexible licensing. Review earlier Miro template rules: regular Enterprise and unknown plans allow only `keep`. Recreate detailed reports before selection.
- Catalog v10 exposes manual rule choices by plan, license, destination and access risk in `app catalog --json`. The editor and validator use the same restrictions. For Claude, confirm Team or Enterprise before configuring `remove_access`; unrecognized plans now allow only `keep`.
- Catalog v9 adds [Atlassian Cloud directory](docs/applications.md#atlassian-cloud-directory) imports. New Jira and Confluence profiles use per-site activity with independent `last_active`. Existing single-signal CSVs remain mapped only. Review policies: paid `user` access review is the only option beyond keep.
- Catalog v8 adds [Notion Enterprise user activity](docs/applications.md#notion-member-activity) CSV imports. Review former Notion template policies: only keep and guarded paid-member access review are available. Recreate detailed audits after catalog changes.
- Catalog v7 adds an opt-in [Gong daily activity reader](docs/applications.md#gong-daily-call-activity), with independent usage and completed-day checks. Mapped Gong profiles without a reader still work offline.
- Catalog v6 adds offline `--format chatgpt` user reports for Enterprise and Edu and distinguishes Claude Team downgrades from Enterprise licensing. Review existing policies for these two former templates: unsupported actions now fail validation. Recreate detailed reports before manual selection.
- [Mapped inventories](docs/applications.md) distinguish inactivity from underused premium features. Import Microsoft 365, Teams and licensed Microsoft 365 Copilot usage CSVs offline. Optional Google Workspace, Slack, GitHub Copilot, GitLab.com and Microsoft 365 Copilot readers enrich an independently trusted inventory. Both Copilot profiles are add-on-only.
- Configure graduated prices, commitments, proration, planned growth and notice deadlines. Add measured active-user and consumption charges without inferring usage savings from license changes. `contracts reconcile` keeps operator-confirmed invoice differences separate from forecasts.
- [Shared seat commitments](docs/applications.md#shared-seat-commitments) apply a negotiated shortfall charge and combined billing cap across selected tiers of one subscription without pooling their inventory.
- `renewals --scheduled --export notices.json` flags due, overdue and missing notice dates independently of roster delivery. Renewal checks and invoice reconciliation reject repeated workspace or account bindings within an application.
- `contracts true-up` estimates quarterly or annual overages from completed billing periods without treating a subsequent reduction in seats as a refund.
- External collectors can fill a private `signals-v1` template for any mapped application. The importer matches each dated row to an independent assignment by subscription, account, stable ID, email and license. Missing dates stay unknown.
- Protect a suite with `bundled_activity` dates and declare a base license with `requires` on add-ons. The base cannot be reclaimed or counted as savings while a dependent assignment remains.
- Set individual activity windows with `--signal-days` or the subscription editor. Each signal has its own cutoff, and short coverage blocks affected proposals. Offline audits recheck the layout and identity requirements of saved reader and native imports.
- Individual mapped audit details explain the dates and cutoffs for ordinary, premium and bundled signals. Recreate detailed audit files before preparing a worklist. Aggregate reports omit the breakdown.
- `report --all` exports aggregate JSON, HTML or CSV. Compare saved summaries with `app history --dashboard`. Detect shared assignments from a trusted dependency export or join directory grants to effective memberships offline. `review` exports selected manual instructions across profiles, never provider commands.
- `review --preview` shows selected actions, prepaid capacity and financial impact across one or more subscriptions without writing a worklist. `--preview --json` emits only aggregate scenarios and totals by currency.
- The terminal's **Review proposals across profiles** audits chosen subscriptions, asks for proposal numbers separately and rechecks the evidence before previewing and saving one private manual worklist bundle.
- Portfolio JSON v3 separates the annual renewal opportunity available without changing assignments from the additional impact of proposals. Currency totals retain prepaid stock movements and planned growth avoidance. History still reads v1 and v2 summaries without inventing a breakdown. Subscription CSVs append prepaid counts and the two renewal amounts.
- Map nonstandard roster headers during setup or with `app add`. `app edit` backs up an existing subscription before updating mappings, license rules, inputs, limits or commercial terms. The terminal and `verify --app` compare a manual worklist to independent, dated entitlement evidence and save a private comparison receipt. Neither can approve a change or certify access loss.
- Potential access loss needs explicit coverage, a unique identity, independent grant evidence and dated impact checks before manual selection. Configured reader accounts must match the roster even during offline audits.
- Change owners and grant sources in the subscription editor. Manual routes now distinguish direct SCIM, Google Workspace, OneLogin, JumpCloud and Keycloak. The activity menu offers separate credential setup and explicitly confirmed reads on eligible account-bound profiles.
- [Change a plan or replace an account](docs/applications.md#update-a-subscription) in `app edit`. Plan changes recheck rules and detach outdated inputs. Replacing an account starts fresh in a distinct workspace without moving credentials.
- [Verified archives](docs/install.md#install-the-verified-cli-for-your-user) include a per-user installer. No automatic download, update, signing or notarization.

**Upgrading from 0.2.0:** Keep existing Figma policies, snapshots and receipts. No profile migration is required. `seatwise` without arguments in a terminal now opens application selection; use `--help` for help. Existing explicit Figma commands and noninteractive audits retain their behavior. To add a Figma profile, run `seatwise app add figma --name design --config seatwise.toml` in your private directory. Recreate review artifacts with the current build. Do not enable live use without the [separate pilot checks](docs/readiness.md).

## 0.2.0 (prerelease)

**Upgrading from 0.1.0:** Recreate [saved review plans](docs/approvals.md#save-a-live-review-plan) with `preview --save-plan`. Plans now include seat ownership and any directory or Activity Logs evidence in their checks. Keep your [version 1 snapshots](docs/approvals.md#recheck-a-snapshot) and receipts; they remain readable.

- [Guided setup](docs/first-audit.md#guided-setup) covers audit-only, Direct, identity-provider and hybrid management. Optional connection checks default to off. `doctor` checks local prerequisites and, with a CSV and `--as-of`, export freshness and directory coverage.
- Use a [trusted directory CSV](docs/first-audit.md#trusted-directory-evidence) to protect groups, set department seat minimums and verify identities. Live checks now require independent evidence if SCIM omits email verification. Explicitly unverified identities are blocked. Direct also blocks upstream `externalId` assignments.
- [Hybrid ownership](docs/approvals.md#hybrid-ownership) assigns each managed Figma ID to one owner. Live previews compare the whole imported roster. Unassigned people stay report-only.
- [Monthly review](docs/first-audit.md#monthly-review) brings import, optional reconciliation, projections, selection and verification into one terminal session. Explain or exclude individual records without removing their seats from inventory. Compare the projected cost of all proposals, eligible changes and the final selection.
- Reports include paid activity, guest consumption and opt-in department breakdowns. Compare selected summary reports and receipts with `history` or generate a [private static dashboard](docs/reports.md#private-history-and-dashboard).
- Scheduled audits can [pick up delivered exports](docs/reports.md#delivered-exports). Separate, opt-in commands collect supplemental Enterprise Activity Logs and send aggregate-only HTTPS notifications. A People CSV is still required.
- [Compare assignments](docs/providers.md) in Google Workspace, OneLogin, JumpCloud, PingOne, Keycloak or a custom provider using the Rust SDK or versioned JSON. These integrations never modify memberships. Only Figma Direct, Okta and Entra support approved changes.

All live integrations remain experimental. Follow the [isolated pilot guide](docs/readiness.md) before considering live use. No unattended changes, automatic retries of writes or rollbacks are enabled.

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
