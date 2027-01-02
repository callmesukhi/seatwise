# Maintainer release checklist

A candidate is a build for evaluation, not permission to publish. The manual workflow has read-only repository access. It doesn't create tags, sign binaries, publish packages or create GitHub releases. Keep `publish = false` in `Cargo.toml`.

## Review the source

- [ ] Pick a reviewed `main` commit. Record its full SHA, check the package version against the lockfile and [release notes](../CHANGELOG.md), and confirm the [installation guide](install.md) works in a clean checkout.
- [ ] Check all CI jobs **on that SHA**: format, Clippy, Linux/macOS (both architectures)/Windows tests, minimum Rust version and dependency policy. Review advisories, licenses, bans and sources, not just the build result. See [contributor checks](../CONTRIBUTING.md#development-setup).
- [ ] Confirm the [standalone workspace client](../examples/workspace.rs) runs offline in its own Cargo package with Seatwise as its sole direct dependency. Expect five proposals, two selected, one unpriced subscription and zero confirmed November savings. Check the resolved graph for CLI, keychain and live client dependencies.
- [ ] Recheck Figma's published seat requirements, the mapping version and any new CSV columns. Run the [sample](first-audit.md#try-the-sample) and compare the counts, reasons, report privacy and [billing example](reports.md#estimate-billing-impact). Confirm `init --defaults` still creates an audit-only, dry-run policy.
- [ ] Inspect `FILES` in `.github/scripts/verify_archive.py`. Include the MIT license, linked guides and synthetic examples. Exclude real exports, local configuration, reports, provider data, credentials, plans, snapshots and receipts. Treat artifacts and logs on this public repository as public.
- [ ] Check distribution rights and notices **before running the workflow**. Review each target's `cargo metadata --locked --format-version 1 --filter-platform <target>` against the crate license files, including additional notices. Update `CRATE_NOTICES` for exceptions to `LICENSE-MIT`. The archive includes notices for the resolved graph (including build dependencies) and the compiler's `COPYRIGHT-library.html`, not the raw metadata or local paths.

## Build temporary candidates

Open **Actions > Release candidate > Run workflow** and select **main**. Other refs skip packaging. Check the run's commit against the reviewed SHA; if `main` has moved, review the new commit before using its artifacts. No provider access or signing secrets are needed.

| Native runner | Rust target | Archive |
|---|---|---|
| Ubuntu 24.04 x64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| macOS 15 Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| macOS 15 Intel | `x86_64-apple-darwin` | `.tar.gz` |
| Windows 2025 x64 | `x86_64-pc-windows-msvc` | `.zip` |

Packaging uses a sorted file allowlist and fixed metadata. Unix files use mode `0644` except the CLI and launcher (`0755`). Tar and gzip timestamps are zero, tar has no local owner or group names, and ZIP uses its 1980 epoch. Repacking identical payloads with the same Python and compression toolchain should give identical inner archives. This does not establish reproducible compilation, signing or provenance. Compare the executable, notices and bundled source files separately when investigating a difference.

Each job installs from the locked checkout, packages the CLI, extracts it in a new directory and runs `--version`, `doctor`, a Figma summary, a two-application portfolio and history. It checks prepaid capacity, renewal savings with and without changes, a reordered `signals-v1` import, ChatGPT and Notion workspace reports, Box, Outreach and Salesforce review-only decisions, GitHub Copilot organization activity, separate Jira and Confluence dates from one directory export and a quarterly peak estimate. The shared agreement rehearsal checks two workspaces, one floor and fee, a member held unchanged and one consolidated invoice. It installs in a temporary home, compares executable bytes, moves the installed copy aside, reinstalls and audits the existing profile. Synthetic inputs and reports generated during these checks stay outside the archive. A successful candidate job uploads `seatwise-<target>` for seven days. Don't promote a partial set or mix runs.

Before extraction, both workflows check the archive layout, version, revision, installer, documentation and examples against the Git commit. Ordinary CI uses `--smoke-only` on a temporary debug archive and discards it. Outside Actions, local `--smoke-only` uses working files so contributors can test uncommitted changes. The archive also exercises renewal JSON and iCalendar exports, Miro source discovery and `app fetch --check-only` for Miro, monday Work Management and Zoom without a credential or vendor connection. The Miro `enterprise-flp` preview must match the full plan comparison and saved profile and show the Free Restricted destination. A synthetic two-subscription selection goes through preview and manual bundle export. CI fills copies of the generated verification templates from independent synthetic account states and checks the `verify --all` receipt.

The extracted CLI generates header-only assignment rosters for mapped, external collector, native import and API paths. CI fills these with synthetic evidence before use. The Miro reader must reject `--deliver` without a saved inbox before reading the roster or requesting credentials. Dropbox, ZoomInfo and a two-page Gemini event import must each flag one inactive assignment without reclaiming a license. Workspace Business Standard must match two license pages to four Directory IDs, flag inactivity and distinguish login-only use. A separate filtered Workspace audit must protect all three linked Gemini users, including the one without an event. Webex must isolate a single site, and Smartsheet must distinguish inactivity from underuse without proposing a change. HubSpot must forecast a free View-Only destination without a purchase or current invoice reduction. The 1Password Business example must count the included guest without charging for it or proposing any changes. Invoice reconciliation covers an unpriced subscription, missing invoices, a pending month with no confirmed amounts and a confirmed month with zero savings.

The [saved reader comparison](applications.md#compare-saved-reader-output) must match identical exports, detect one changed date on a newly protected Miro assignment and reject the same roster edit in both files. The [native report cross-check](applications.md#compare-a-vendor-report-with-a-saved-reader) must accept reordered reader rows for Claude Enterprise, ClickUp Enterprise, Outreach, Salesforce, Slack Enterprise+, Google Workspace, Zendesk and GitHub Copilot. Check the original aggregate JSON and [date coverage](applications.md#distinguish-agreement-from-missing-dates) with `--reader-coverage`. Omitting one known candidate date must move exactly one assignment from `same_date` to `reference_only` and return exit 3. No credentials are needed.

The [Google Licensing preflight](applications.md#complete-a-workspace-edition-with-directory-lookups) must report four planned Directory requests without accessing credentials or disclosing identities. A `users` field, even an empty list, must block this route.

The [guarded Outreach preflight](applications.md#require-a-report-during-collection) must check counted pages offline and refuse missing or insufficient coverage without a token or live request.

The [Salesforce preflight](applications.md#read-salesforce-logins) must check the two synthetic base assignments against the SOQL report without reading credentials or disclosing the domain or organization. Expect one review, one keep and no proposed changes.

Before delivery, the [collection calendar](applications.md#plan-scheduled-collection) must offer Outreach reads only for today, retain yesterday's file option and flag a conflicting date for Figma. The scheduled audit rehearsal must reject yesterday's Figma file when today is required, then accept today's Figma delivery alongside a mapped subscription requiring yesterday. Check the actual dates in the saved summary.

Compare `app collector-formats --json` with both workshop CSV headers and the private specification version. The workshop collector must request eight ordinary and four premium dates. Its completed response contains eleven dates and one unknown. Neither check should identify users or the account.
The LastPass example must separate seven enrolled users and two reservations from three available licenses. Reject an inconsistent reservation count and never suggest access changes or invoice savings.
The [Claude Enterprise example](applications.md#claude-enterprise-activity) must match the saved inventory, show 13 available seats after invitations, distinguish one inactive user from one missing observation, and reject a truncated report without writing a file. Check the roster and 180-day report offline. Detect one changed reader date and refuse a 181-day reference without contacting Claude.
The LinkedIn Recruiter example must reject a Hiring Collaborator and distinguish one inactive Searcher from three other reviews without exposing activity dates, estimating savings or proposing changes.
The ServiceNow ITSM example must report two excess allocations, four reviews and one inactive user. Reject an unrefreshed allocation and never suggest removing a role or group.
The standalone Jamf example must reject a blank statement, compare 43 macOS devices with 40 purchased, omit the account label from the comparison and refuse a mismatched platform. Reject named-seat setup for aggregate subscriptions.
Pair it with the Workday credit pool. Check one contract above purchase, one below, and 12 and 102 covered days respectively. A repeated pair must not create an export.
Compare November 30 with December 20. The v2 report must distinguish a net decrease of three devices from 110 additional credits consumed. A decreasing cumulative reading must stop the export.
The Zendesk example must flag stale work despite recent API activity, count suspended agents and propose no changes. Its offline reader check must disclose one GET with agent IDs without printing those IDs or contacting Zendesk.
The Intercom example must exclude the Lite teammate, retain four Full assignments and identify two reviews, only one inactive, without prices or changes.
The Mailchimp Standard example must count five direct users, flag one inactive Author and send the Viewer with missing evidence to review without exposing individual dates or estimating savings.
The Marketo Engage example must count all six users including the protected API-only account, report one unused pack without pricing and reject a changed API-only flag.
The Greenhouse Recruiting example must reconcile eight active users, reject a conflicting service listing and distinguish one inactive user from a login-only user and incomplete job coverage without prices or proposals.
The Lever example must reconcile roles, keep four users, flag only one inactive user across four reviews and reject failed sign-ins without generating an inventory. Without Audit Events, the same active population and blank login dates must yield five reviews and no inactive users, both in memory and from the saved CSV. Changing a protected role must block both paths. Check that the workshop's in-memory audit respects the collector pin and blocks the shared-group downgrade.
The Datadog Incident Response example must reconcile two seat pages and keep four users across seven assignments. Expect one inactive user, two incomplete reviews, no prices or proposals and no output file for a changed protected assignment.
The Salesloft Advanced example must reject a mixed package and distinguish one inactive seller from login-only and onboarding reviews. Confirm no changes or pricing.
The Canva Enterprise example must reconcile two user pages against five paid assignments and one exclusion. Expect one inactive user, two additional reviews, no proposals and no pricing.

The Lucid Suite example must reconcile four licenses with a separately ordered directory. Expect two keeps and two reviews, only one inactive, without pricing or proposals.
The Gong Foundation sample must count five core seats, exclude two free Collaborators and reject inconsistent company totals. Only one review is inactive; separate application seats and incomplete coverage require investigation.
The Slack Fair Billing example must reject a billing-eligible exclusion. Expect four eligible members across five paid roles, two reviews, one inactive finding and no savings estimate.
The Slack Enterprise+ example must reject a workspace-scoped response. Keep the quiet reader and protected owner, and distinguish an inactive member from one with missing activity. Expect two reviews and no pricing or changes.
The Creative Cloud Enterprise example must reconcile five named users to seven used licenses, identify an overlapping profile and reject a missing API allocation.
The Microsoft 365 example must reject an omitted assignment path, then count six E3 assignment paths as five licensed users. The additional Graph CSV must reconstruct the four service dates without changing other suite activity. Removing one Graph date must change one assignment with an empty service-date roster and stop comparison with a conflicting populated roster. Combining disjoint E3 and E5 rosters in one tenant must yield ten assignments, six reviews, four keeps, no proposals and no estimates.

The same E3/E5 pair must appear as one Microsoft 365 entry in `report --all --by-application --json`, with two unpriced subscriptions and no local profile keys or tenant identifiers. The offline `app microsoft-licenses` preflight must reject an incorrect holder count. Comparing two licensing snapshots must detect a changed disabled plan on the protected administrator without disclosing the plan or principal.
The Sales Navigator Advanced Plus example must reject a revoked license, reconcile five active assignments and distinguish one inactive holder from onboarding and coverage reviews without disclosing seat identifiers.
`contracts list --json --export register.json` must show the same private terms in both outputs, with five East and four West Pro seats, one shared fee of 1000 cents and a 2027-11-02 notice deadline. Removing East's Basic rate must flag that tier and one shared invoice without changing the shared terms or the count of contracts without pricing.
Check the independently computed [notice pin](applications.md#protect-a-renewal-schedule) for the Custom and Figma samples. The scheduled report must flag the missing Figma terms without logging the key or pin. Changing Custom's notice period must stop the export.
`contracts outlook` on the shared invoice summary must place both subscriptions and one invoice in the same notice window, preserving the entire USD forecast without the local agreement ID.
Check `--by-application` HTML from the same report and its single-run history byte for byte. The pooled comparison should show the USD 120 decline in annual renewal opportunity, not actual expenditure. Neither grouped dashboard should contain local profile or agreement names.

Compare the reviewed dashboard with the complete shared invoice. Accepting one change and leaving the other pending should show a USD 5 next-month cost increase instead of USD 10. Check that the page omits the ticket reference and both review digests.
`review --preview --notice-within 90` must match the East-only change with West held unchanged on that invoice. In the mixed example, Figma stays undated and unpriced, not a zero-cost subscription.
`--preview --quantities east:pro` on the same reply must show one downgrade for the best renewal result but zero to avoid an additional USD 5 next month. Check that the shared floor limits the incremental annual benefit to USD 120.
With a new nine-seat pooled cap including East Basic and both Pro tiers, rebuild the audit and reply. The strict comparison should stop. Adding `--feasible` should price zero alone and list one downgrade as exceeding the agreement cap.
Include West Basic too and set the cap to ten. Rebuild the review with both proposals accepted. [Vary East and West together](applications.md#compare-subscriptions-on-one-invoice): either top-up should fit alone, `1,1` should exceed the cap and only `0,0` should avoid a higher bill.
For [competing tiers](applications.md#compare-competing-tiers), the extracted CLI must rank `0,1` first, report USD 360 annual gain over zero and exclude `1,1` without assigning it a price.
The Docusign eSignature example must retain the Admin and Viewer, distinguish one inactive Sender from two other reviews and omit send counts from the joined roster.
The GitHub Enterprise Cloud example must reconcile four assignments across two organizations, including a protected owner and a paid collaborator, without copying logins or repository names. Only one of the two reviews should count as inactive.
The standalone JetBrains usage sample must count four All Products Pack sessions across three distinct allocations with a peak of two for 1,800 seconds and 16,200 allocation-seconds of use.
The separate JetBrains Account example must reject a server assignment, reconcile four named licenses, classify only one of two reviews as inactive and omit license IDs from the joined CSV.
The Mural tiered example must keep the platform fee, hold a stale report for review and propose one Full to Limited conversion. Existing capacity and the proposal each contribute USD 240 at renewal, with no current invoice reduction.

The Zoom Workplace example must reconcile five paid licenses, hold the add-on and unknown Basic cases for review, and propose one downgrade. Existing capacity and the proposal each contribute USD 192 at renewal, with no current invoice reduction.

`app deliver --check-only --json` must show twelve audited assignments without writing a file. A mismatched `--expect-delivery-pin` must leave the day open and the matching pin must deliver the exact synthetic People CSV. `app check --all --json` must distinguish the empty inbox from that fresh delivery with findings, without printing the inbox path or personal details. A mismatched `--expect-date`, a new subscription outside `--expect-scope` or a truncated People export under `--expect-counts` must block both the check and the scheduled report.

Before publication, `--expect-counts-from` must refuse a truncated People file and `--expect-roster-pin` must refuse a replaced mapped user even at the same count. Check that both slots remain available for correctly guarded delivery.
The `signals-v1` import must reject a wrong roster pin without occupying the slot. Save the reviewed `scheduled_roster_sha256` on the profile. Without an explicit roster flag, `--deliver` must publish a joined inventory, pass the exact-date check and reproduce the scheduled mapped pin without exposing identities or the inbox path. `app check --all --show-roster-pin fresh --json` must return that same pin in v9. Check that the Claude file import and offline reader preflight produce the same roster pin.
Add `--require-ownership` to that check and scheduled job. Without independent grants the check must identify an ownership blocker and the job must produce neither forecast nor report.
Pin the mapped roster independently. Replace a user ID in the delivered inventory without changing counts. The original pin must now block the check and the job, without returning a replacement value. Even without the explicit guard, require `roster_mismatch`, a null roster pin and no single-profile scheduled report.

With saved Figma evidence, the single and portfolio audits must both flag the recent file event for review. Removing that event must leave the assignment and settings pins intact. Changing only the design inactivity window must block the combined v8 check and the scheduled job at `settings`. Restore the policy. Replacing the verified native ID must then block both the v7 check and the scheduled job, with no new pin or report.
Pin the assignment and its bound Okta group together. Changing only the group ID must block both jobs at grant continuity even though the current owner still matches.
`app ownership --all` must flag profiles without independent grants and report the same nested group discrepancy as the single-profile comparison, without CSV locations by default.
The [connector example](applications.md#check-a-custom-connector) must reject a swapped protected identity, reconcile four assignments, propose only record 2 and withdraw that proposal when the group also serves another workspace. `app compare-connector` must accept reordered outputs and detect a changed protected activity date and a replacement grant ID without disclosing them.

For both comparisons, [pin the reference](applications.md#pin-a-connector-reference), independently check the candidate file digest and replace both exports with the same changed data. The pinned check must refuse the substitution without printing a result.

For [exact replay](applications.md#reproduce-a-reviewed-comparison), changing only candidate row order must fail without output. Independently reconstruct comparison pins for each native-to-reader example, including reader coverage. Replaying an unchanged mismatch must still exit 3.

Adding the [Workspace service events](applications.md#add-google-workspace-service-events) must retain all four assignments without disclosing their activity. Substituting incoming mail for the reply must fail. Combining the original Business Standard example with Enterprise Plus for the same Google customer must yield five assignments, two reviews, three keeps, no proposals and USD 70 in synthetic monthly costs.
The Freshdesk example must retain four full-time assignments and attribute renewal opportunity only to the unused fifth seat.
Linear must bill all three users, including the guest. Calendly must retain three assignments, flag the booking-only case for review and withhold estimates when invitations are pending.
ClickUp must reconcile three standard assignments and two guest seats, with two reviews, one inactive member and no pricing or changes. The offline Enterprise reader check must show five planned requests without reading a credential.
The Asana example must reconcile three paid assignments against seven joined users and distinguish a recent login from actual organization work. Expect two reviews, one inactive member and no pricing or changes.
Postman must count four paid users and exclude one support user. Expect one keep, three reviews, only one inactive user and no estimates or proposals.
Airtable must count the interface Commenter on Team and reconcile three Enterprise Scale Editors against five people. Expect two Editor reviews, one inactive person and no pricing or proposals.
Cursor must reconcile 31 days across two windows, exclude the nonpaid admin and distinguish one inactive user from one unknown. Expect two reviews, no proposals and no pricing. Its follow-ups should identify one unresolved activity signal only for the unknown user.
The combined sample follow-ups must identify mapped record 4 and Figma records 5, 10, 11 and 13 without emails, individual activity dates, review IDs or changes to portfolio totals.
The mixed proposal-only preview must count the selected Full-to-View move and one mapped downgrade, keep the unpriced subscription out of currency totals and refuse the entire manual bundle. For mapped-only selections, verify the v2 bundle omits personal evidence and produces the same comparison as v1, bound to its own digest.
With `--hold-figma`, the external sheet must omit all Figma cases. Preview v6 must count the unchanged unpriced subscription and the excluded proposals. The bundle must match the explicit mapped selection.
The [decision-bound snapshot](applications.md#bind-a-snapshot-to-external-decisions) must reject a missing hold flag or a missing held profile before capture. Later, replay without the workspace must return the same assignment results and both review digests in the v5 receipt.
The [group overlap check](applications.md#check-a-directory-group-overlap) must reject a direct-only destination grant and save a private checkpoint once the grant is effective. Replay v5 must reproduce the checkpoint without identifiers, keep the v7 receipt's final discrepancies and refuse changed intermediate bytes.

For [personal IdP assignments](applications.md#verify-a-direct-idp-downgrade), the extracted CLI must refuse routing without in-place support. With a stable grant, replay v6 must reproduce both the stale effective Pro result (exit 3) and the corrected Basic result (exit 0), without exposing private identifiers.
The [Entra role example](applications.md#compare-direct-entra-app-roles) must match both direct assignments, flag a protected user's changed role and reject broken pagination without disclosing personal evidence.
The [Entra group example](applications.md#compare-entra-assignment-groups) must detect swapped members despite unchanged counts and refuse a second app assignment.
With both Entra groups and direct Okta assignments, a replaced group assignment or changed app-user status must block the [pinned schedule](applications.md#check-all-scheduled-audit-inputs) without any report. Restore the original evidence and confirm the same pins allow the export.
For [provider comparisons](applications.md#compare-independent-provider-reports), the extracted CLI must accept reordered groups but report a replaced Entra binding and a changed Okta priority separately from user counts. Refuse a wrong reference digest or the same path twice. A fresh report with a changed priority and a valid new digest must also block provider-checked routing.
For [later provider deliveries](applications.md#diagnose-changes-between-provider-deliveries), require an explicit second date. Check that only the changed Entra assignment or Okta priority is counted, and a date-only refresh reports unchanged assignments.
The [Okta app user example](applications.md#compare-direct-okta-app-users) must match both accounts, detect swapped links and refuse an unsynchronized user without exposing identifiers or profile values.
Check both the [Okta](applications.md#collect-direct-okta-app-users) and [Entra](applications.md#collect-direct-entra-app-roles) readers offline with `--check-only --expect-count 2`. Reject a wrong provider, a zero count, a changed mapping and a simultaneous `--out` without using credentials.
Check that `--deliver` requires a direct report inbox. For [dated group evidence](applications.md#keep-provider-reports-by-inventory-date), ignore the wrong filename even when its contents match. The correct file must restore comparison but cannot serve as a fresh provider recheck.
For [dated assignments](applications.md#keep-assignments-by-inventory-date), withhold today's grant CSV. Inventory delivery must fail despite a fixed file with the same name. Restore today's evidence, advance the inventory and recheck both pins without changing yesterday's CSV.
The [Okta group example](applications.md#compare-okta-assignment-groups) must detect swapped linked accounts and reject a rule-controlled membership.
The [provider routing check](applications.md#recheck-okta-or-entra-before-routing) must refuse a changed Okta link for a protected person, a swapped pair, an incorrect digest and altered original evidence. Matching reports must produce the same private routing as the two-export check.
For [provider replay](applications.md#replay-independent-provider-reports), expect v8 to report a lingering Okta membership with exit 3 even when v4 matches both users. Refuse an unpinned or changed final export. Check that the corrected report with an empty source group returns exit 0 without identifiers.
With `--provider-handoff-sha256`, require v9 to reproduce the same outcomes and reject a re-pinned map or pre-change report. Independently compute the handoff from the three digests and confirm ordinary two-export routing prints no handoff pin.
With [required direct checks](applications.md#require-direct-idp-evidence-for-audits) or [required group checks](applications.md#require-entra-group-evidence-for-audits), all four examples must audit successfully before drift and refuse an audit afterward. `app ownership PROFILE --saved-direct --json` or `--saved-groups --json` must match the corresponding explicit comparison before and after drift. The Okta mismatch must leave no report.
The private decision sheet must start fully pending and bind the exact audit. Each team's sheet must contain just its proposals. Combining one response must forecast one accepted assignment with the other unchanged. With both accepted, the previous digest must block export. With the new digest the bundle must match the explicit selection and verify against independent observations.
Check the combined sheet against the partial one with [`decide --check-against`](applications.md#check-a-reply-without-the-workspace). Expect two accepted, one newly recorded and no case identifiers. Substituting a different original digest must fail.
The [workshop connector](applications.md#check-a-custom-connector) must reproduce the frozen `signals-v1` join from `1763e40` on every target. The independent offline host must still accept that stored join and its reviewed ownership pin, but reject the same roster with a changed protected grant.
For [`signals-v2`](applications.md#bind-activity-to-the-tier-mapping), independently hash the exported workshop specification and compare it with the frozen reference and all four template rows. Expect the same decisions as v1. Changing `last_export` from premium to bundled must block both a new import and a later audit of the joined file.
Check the [standalone response](applications.md#check-a-collector-response) against both workshop export digests. Expect four assignments, 11 dated fields and one unknown. Replacing a protected ID must fail.

Run the [collector upgrade comparison](applications.md#check-a-collector-upgrade) against the bundled exports. Expect all four assignments to match across versions, one changed assignment after altering a protected date, and rejection of the legacy reference after pinning the profile.
The `grants-v1` headers from `app grant-formats --json` and the generated blank CSVs must match the documented Zoom examples. Before adding profiles, `app check-grants` must flag the nested Zoom group and reject an incorrect workshop count. With `--reference`, a replaced grant ID must return 3 without exposing identifiers; matching workshop exports must pass. A prior-day reference must require `--reference-as-of` and the correct `--reference-count`. A date-only refresh must pass, but replacing a group must flag one changed grant ID. Adding an off-workspace dependency must flag one shared grant. The Zoom ownership comparison must exit 3 with one nested blocker and one direct Google assignment. `--show-records` must locate record 2 in each input without exposing identities. The filtered audit must keep the nested grant in review even though the parent application isn't selected.
Adding a contradictory Gong export for that directory must stop the filtered Zoom audit with exit 1 and no results. A separate Okta export that also assigns the Zoom workspace must stop the single-profile audit until both authorities are included.

In the separate directory comparison fixture, only the direct assignment belongs to Zoom's selected workspace. Replacing an intermediate group ID in the other workspace's memberships and links must report one changed authority and exit 3 even though the selected roster still reconciles.
With the documented mixed-source Zoom roster, expect one nested group, one competing middleware grant and one independent direct proposal.
The [bound middleware example](applications.md#middleware-reviews-with-stable-identities) must export only the selected application and grant IDs for the workflow owner. Changing the roster user ID while keeping the same email must produce an ownership mismatch.
The documented [simulation](applications.md#compare-a-middleware-dry-run) must match only the selected request. An extra user must trigger exit 3 with an unexpected effect number, block snapshot capture and not disclose the identifier in the receipt or terminal. Verify the exact simulation's [snapshot](applications.md#preserve-a-middleware-review) against independent observations after replacing the original roster.
Repeat with the [pinned external decisions](applications.md#check-a-simulation-against-external-decisions). Expect the same observation results and simulation digest, plus the audit and response digests in the v6 receipt.
Preview the documented [local handoff](applications.md#submit-a-request-to-local-middleware) in a new private outbox. Redirected `--send` must fail without publishing. Check an independently encoded submission and reject a changed approval requirement. With the original submission, compare matching and replaced receiver grants without exposing identifiers. With matching grants, check the documented pre-change application observations and reject an administrator. Replay with the original route only for v6, never v4.

On macOS and Linux, the extracted binary exercises [first inventory setup](readiness.md#first-inventory) in a pseudo-terminal. Reject a changed People CSV at confirmation, leave no files on cancellation, and verify the private copy and backup before auditing without the original. Repeat manually on Windows.

The extracted binary also runs in a macOS or Linux pseudo-terminal against a disposable local queue. A trailing space must cancel, and a changed grant at the prompt must prevent publication. Exact confirmation must produce one private request matching the independently encoded bytes and an independent reservation. Removing the request must not reopen the queue for that assignment. Repeat the [interactive rehearsal](readiness.md#mapped-applications) manually on Windows. Never point a rehearsal at a watched outbox.
Use [`app replay`](applications.md#replay-a-historical-receipt) on both the v4 and v6 receipts. Check that each reproduces one selected match without printing private identifiers or hashes.
Repeat both with the [workflow owner's export](applications.md#check-independent-middleware-grants). A stale Pro grant must change the combined verdict to exit 3 without changing the reproduced application counts.
For the routed v6 receipt, [replay an independently encoded v1 receiver journal](applications.md#replay-a-completed-receiver-journal). Expect aggregate replay v7 only for a complete journal and exact grant transition. Missing or duplicate terminal events must fail even with recalculated pins. Retaining the removed source grant must also fail without a summary. This offline rehearsal does not test a live workflow.
For [native execution history](approvals.md#check-an-archived-execution-receipt), check that the same verified result exits 0 with a completion event and 3 without it. A mismatched receipt pin must produce no summary. A plan-bound approval must require its pinned preview and report one selected outcome from two reviewed proposals.
With [independent Figma exports](approvals.md#compare-independent-figma-exports), expect `capture-observations` to save a manifest with exit 3. Independently check the manifest fields and digest, then expect the same findings in a v3 replay with exit 3: one selected match, one unselected match and one unexpected administrator role change despite the completed receipt.
In the [Okta assignment example](approvals.md#check-independent-okta-or-entra-assignments), expect the approved Dev and excluded Full assignments to match. Restore the original Full membership alongside Dev. Only the selected upstream comparison should differ, with exit 3 and no identifiers.
Reproduce both Dev proposals with the [original policy](approvals.md#reproduce-original-audit-decisions). Expect v5 with two matching decisions even when the overlapping assignment still returns exit 3. Changing the configured Dev group must suppress the report.
The [single-move pilot check](approvals.md#check-a-single-pilot-move) must refuse missing Okta observations. Expect `native_pilot_check` v1 and exit 0 for matching synthetic Okta and Entra evidence, then exit 3 for overlapping Okta groups or a wrong Entra role despite matching Figma seats. On Unix, repeat the matching Okta case through task **34**, choice **7**. This exercises offline review, not a tenant integration.
The [whole-inventory comparison](applications.md#check-users-outside-the-selection) must report one lost protected license among four original assignments across two profiles, even though both selected changes match. Selection-only verification must refuse those contradictory observations.
The [assignment snapshot](applications.md#save-original-assignments) must reproduce those four outcomes after removing both the profiles and the source rosters. An incorrect snapshot digest must block even blank template generation.
The shared quantity example must show USD 240 annual renewal opportunity with both downgrades and USD 180 when West is held unchanged. Replay the pooled report in history.
The Docker Business example must match the assigned product roster and distinguish inactivity from browser-only use and missing analytics without pricing the assignments.
For explicit invoice periods, check a month with no records and a partial currency total. The shared invoice must count once per month and pending amounts must not enter the confirmed total. Replay the saved January scope with three independent invoices followed by three months with two invoices each. The four-month report should count nine invoices, not eight or twelve. Confirm that `app plans miro --json` agrees with the saved flexible licensing profile.

Both workflows build [v0.2.0](https://github.com/callmesukhi/seatwise/commit/fa7a88445b5ed92648a5b6d87fd1fd788bedf433) from pinned source in a separate target directory. Each ordinary CI job tests its debug archive; each release job must pass the same upgrade and rollback checks with the **extracted optimized candidate** before upload. The packaging command requires `--upgrade-from target/previous` for retained archives.

The [portable installation rehearsal](#rehearse-on-a-clean-machine) runs as part of both jobs. The old CLI creates a policy and reports from its own sample. The extracted CLI runs `install --upgrade-from` with that executable's digest in a temporary home. The rehearsal checks the rollback copy, compares summaries and individual decisions for direct and named Figma audits and renders the old summary. It [removes the upgraded CLI](install.md#update-or-remove), checks every workspace file and the backup, reinstalls and repeats the named audit. It then rolls back with the original digest, checks that the new archive cannot remove the old executable and verifies the original files and decisions. CI uses the local build digests. It cannot certify a clean machine, live credentials, provider state or every existing policy.

On macOS and Linux, the extracted CLI also [connects a second Figma subscription](first-audit.md#guided-setup) in a temporary terminal. Changing either the policy or People file at confirmation must leave the new profile absent. With both files unchanged, expect 24 audited assignments and five proposals across two policies. A concurrent policy edit or a changed export after the cost preview must stop the pricing update. A fresh, confirmed update must keep a private backup and preserve the protected seat without claiming a prepaid refund.

The extracted terminal also compares prepaid and metered pricing on the same mapped inventory. Changing the proposed usage statement at confirmation must leave the original profile and directory unchanged, even if the new reading falls within the same billing block. When grouping two subscriptions, confirm the monthly comparison counts both original bills and applies the proposed floor and fee once. Changing one inventory at confirmation must prevent agreement creation and both profile updates. Adding a second Google Workspace edition at confirmation must block an incompatible metered contract before backup, even without an inventory.

On macOS and Linux, use task **37** to prepare a private price template before supplying inventory. With the documented rate and stock increase, expect USD 216 more per year at renewal with assignments unchanged, versus USD 162 more with both proposals.

On every target, check that an unedited shared template reproduces the original bill. [Compare the documented shared offer](applications.md#compare-contract-offers) with the two-member sample invoice. Expect USD 45 more per month before changes, USD 35 more next month and USD 900 more annually at renewal after proposals. Removing a destination-only rate must withhold both estimates with proposals, but still allow the unchanged scenario (USD 45 more next month and USD 780 more annually).

With only East accepted and West pending, require the full reviewed invoice to cost USD 195 next month under saved terms and USD 235 under the offer. A newline added to the response must block both output and export. On Unix, task **37**, option **5** must recover from a missing audit path and save the same aggregate comparison without exposing review references.

For a stable release, replace the development suffix only after compatibility review. Validate the published 0.2 Figma workflows, each [application reader](readiness.md#mapped-applications), plan documentation and supported operating systems. Require an approved publisher identity and verify the final platform signatures, macOS notarization and release digests. An unsigned development archive or a synthetic API test is not certification.

## Verify each download

### Check all four downloads together

From a trusted checkout, use the [candidate verifier](../.github/scripts/verify_run.py) with Python 3.10+, Git and GitHub CLI. Independently review the source and select the numeric **run ID** from the Actions URL, not the workflow's display number. Supply a new output directory:

```sh
python3 -B .github/scripts/verify_run.py RUN_ID FULL_COMMIT_SHA NEW_DIRECTORY
```

This maintainer command reads GitHub.com metadata and downloads the four **outer** Actions ZIPs. It requires one successful manual `release-candidate.yml` run from `callmesukhi/seatwise` on the exact `main` revision. It rejects reruns because the artifact list doesn't distinguish attempts. Start a new run instead of mixing artifacts. Each unexpired ZIP must match the recorded size and SHA-256 and contain only the corresponding archive and sidecar. The tool inspects all four **inner** archives against Git before copying the eight files into the new directory. It doesn't run the downloads or extract the executables.

Require exit 0 and retain the `candidate_download` JSON with the run URL. It records the revision, version, artifact IDs and separate outer, inner and executable digests. Check the inner digests against the packaging logs. This ties downloads to GitHub's run records, not to a trusted compiler or publisher. It is **not** a signature, a clean-machine rehearsal or an independent pin for final signed artifacts. If the command fails, discard any incomplete output. For individual checks instead, follow the steps below.

### Download individually

Download **one artifact per empty directory** from the trusted run. Unzip the **outer Actions ZIP** first. It contains `seatwise-<version>-<short-sha>-<target>` with the platform extension and a matching `.sha256` file. The checksum covers the **inner archive**, not the Actions ZIP. Compare it with the digest printed in the packaging step too. A checksum detects corruption, not who built the file.

### Inspect the inner archive without running it

From the root of a trusted local checkout containing the reviewed commit, run this with Git and Python 3.10 or later. Replace the target with one from the table above. Supply the full commit and the **inner archive SHA-256 from the trusted build log**, not a digest copied from the download. Don't run a verification script supplied by the archive.

```sh
python3 -B .github/scripts/verify_archive.py ARCHIVE_DIRECTORY aarch64-apple-darwin FULL_COMMIT_SHA EXPECTED_ARCHIVE_SHA256
```

The command reads the inner archive in place. It checks the independent digest and checksum file, derives the version from the commit's `Cargo.toml`, verifies the full `REVISION`, and compares the launcher, license, guides and examples with Git. Windows text files may use CRLF. It checks for nonempty notices, the expected native executable header and the executable's SHA-256 against `BINARY.sha256`. Record the separate executable digest for upgrades. **Stop on any mismatch** before extraction or installation.

This digest-only check does not prove the executable was compiled from that commit, validate license text or check publisher signatures or notarization. Review those separately. For a [signed release set](#prepare-and-verify-release-checksums), use `--allowed-signers TRUSTED_SIGNERS` **instead of** the final digest argument to authenticate the expected archive digest.

- [ ] Follow the [platform checksum and extraction steps](install.md#verify-a-prerelease-archive), comparing `REVISION` with the reviewed commit before tagging. Check for one top-level directory, the expected files only, both dependency notice files and a runnable CLI. On Unix check the executable bit. Stop on any mismatch.
- [ ] Test on a clean machine of the target architecture, without a Rust installation. Check native runtime requirements, especially glibc and OpenSSL on Linux. Runner success alone doesn't establish compatibility with older systems.
- [ ] From the extracted directory run the following commands, replacing `./seatwise` with `.\seatwise.exe` in PowerShell. Expect the package version, 12 imported, 12 audited, 3 changes, 4 reviews, 5 keeps, no quarantines and no emails. Record the run URL, source SHA, platform, digest and results.

```sh
./seatwise --version
./seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
./seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20 --show summary
```

### Rehearse on a clean machine

From a verified archive, open the [launcher](install.md#install-the-verified-cli-for-your-user) with the user bin off `PATH`. Try the demo, then reopen the same launcher. Expect no replacement and no shell changes. Choose an existing private folder with spaces in its name, check that its profiles open there, and confirm the archive cannot be selected as the workspace. A different installed executable must block the launcher.

In a disposable account choose **3**, decline, then confirm creation. Check permissions and save a synthetic profile. Relaunch, decline reopening, then confirm and check the same profile. From a different directory, repeat with the installed `seatwise home` and `:home` in the application menu. No home profiles should appear before confirmation. Redirected installs must not create a workspace and redirected `home` must fail. Unix archive checks exercise the terminal prompts and reject a workspace directory replaced during confirmation; also rehearse the actual double-click experience on Windows and macOS.

Use an authorized test machine for each supported OS and architecture. This step **runs both binaries**. First verify the candidate and the [v0.2.0 archive](https://github.com/callmesukhi/seatwise/releases/tag/v0.2.0) separately, check their revisions and any required publisher signatures, and extract them to separate trusted directories. Stop if the OS blocks either binary. Record each **executable** SHA-256 from independently verified copies, not the archive checksums or a sidecar alone.

Copy only [`check_install.py`](../.github/scripts/check_install.py) from the trusted reviewed source to a separate directory. It needs Python 3.10 or later, not Git, Rust, a repository or any packages. Replace the placeholders below with the two extracted directories containing `seatwise` or `seatwise.exe`, candidate version without `v`, full commit and both executable digests. Use `python` instead of `python3` on Windows.

```sh
python3 -I -B check_install.py CANDIDATE_DIR VERSION FULL_COMMIT_SHA BINARY_SHA256 PREVIOUS_DIR PREVIOUS_BINARY_SHA256
```

The script checks both executable pins, revision files, candidate checksum file, the pinned synthetic People sample, all five [workshop inputs](https://github.com/callmesukhi/seatwise/tree/4b0fa26c54080d8a8cd2059372552c156e95d723/examples) and the [frozen provider examples](https://github.com/callmesukhi/seatwise/blob/1ba6229ebbb2068ec78cc4f7afcdcdf42f16bb7f/docs/applications.md#compare-entra-assignment-groups) before running anything. It uses temporary homes and a child `PATH` containing only the test installation directory. It checks a fresh install, overwrite refusal, upgrade, existing Figma decisions, named-profile results, history and rollback. It doesn't invoke the click launchers or install into your normal account. Temporary directories are not a sandbox.

The fresh installation must also run [`seatwise demo`](first-audit.md#try-the-demo) in an empty working directory, reproduce the mixed portfolio and next-month price increase, and leave the directory empty. A wrong removal digest must leave the installation intact. The correct digest must leave the temporary `bin` empty.

Before configuring a profile, run `app collector-formats --json` and `app grant-formats --json` in a separate empty workspace. The installed CLI must leave it empty. `connectors.formats` records both SHA-256 values from `CONNECTOR_FORMATS` in `check_install.py`. These cover the complete v1 documents from `262d44e`, serialized as compact JSON with recursively sorted object keys and unchanged array order. Reject duplicate fields. Investigate differences independently rather than refreshing the digests from a candidate.

In that workspace the installed CLI must reproduce the frozen `signals-v1` join, collector specification and blank `signals-v2` template byte for byte. [`app import --verify`](applications.md#verify-a-saved-import) must report the frozen joined CSV digest and reject a copy with a changed protected activity date (exit 1) without rewriting it.

The script normalizes CRLF inputs to LF and independently computes [reference pins](applications.md#pin-a-connector-reference) for the package and catalog versions. Both the collector upgrade and the bound-flat grant comparison must match all four assignments. Changing one protected activity date or assignment ID in a source must return exit 3 and count just that difference. Replacing both sides must be refused against the original pin. This checks synthetic interchange, not live vendor compatibility.

The installed CLI must also [reproduce each comparison](applications.md#reproduce-a-reviewed-comparison) against an independently calculated pin for both exports and the result. Replaying a difference must still return exit 3, not success. Changing only the candidate's line endings to CRLF must pass the reference check but fail exact replay with exit 1 and no result.

After upgrading, the installed CLI must reproduce the independently calculated [ownership pin](applications.md#check-all-scheduled-audit-inputs) for the Entra group and direct Okta examples. Only delivery and activity dates advance. Changing the Entra assignment in both directions or the protected Okta user's status must block the job without a report. Restoring both inputs must allow the audit. The same pin must still work after removal and reinstall.

In a second workspace the old CLI audits the same People sample with a protected directory group, a Dev minimum for Engineering and prepaid quantities. Expect two changes, four reviews and six keeps. The monthly bill is USD 226 with no immediate savings, USD 10 in additional monthly cost and a potential USD 528 annual reduction at renewal. The old dashboard must not expose addresses, group or department names. Both `protected_reports` SHA-256 values (`summary` and `records`) must match `PROTECTED_REPORTS` in `check_install.py` before and after upgrade, through the named profile, after reinstall and on rollback. These cover parsed reports with department totals, serialized as compact, key-sorted JSON, not the raw export files.

Require exit 0 and one `installation_rehearsal` v7 JSON result. Match the version, revision, both executable digests and audit counts to the approved builds. Require `fresh`, `preserved_upgrade` and `reinstalled` under `removal` to be true. Under `connectors`, check both format digests, the output digests, both reference pins, four assignments, one changed assignment, one changed authority and two refused reference substitutions. `connectors.comparisons` must contain four exact pins: `activity_match`, `activity_difference`, `grants_match` and `grants_difference`. Under `provider_schedule`, require the frozen synthetic `ownership_pin`, `blocked: 2`, `audited: 4` and `reinstalled: true`. Never use the example pin for real schedules.

Repeat older rehearsals rather than editing the evidence. Retain the result with the actual OS version, hardware, run URL and launcher checks. The reported `machine` is the Python host architecture, not proof of native execution. A pass is not a signature, notarization or release authorization.

## Prepare and verify release checksums

For a numeric release only, use **final** files after separately approved platform signing, notarization and packaging. Regenerate `BINARY.sha256` after binary signing, then repeat archive inspection and the clean-machine rehearsals. Keep the four inner archives and their `.sha256` sidecars together. In a separate trusted evidence directory, save exactly five JSON files:

- One `TARGET.json` per [Rust target](#build-temporary-candidates), containing the single unedited `check_install.py` result for that platform. Use native Python: `arm64` or `x86_64` on macOS, `x86_64` on Linux, `AMD64` on Windows.
- `pins.json` with the four target keys. Replace every placeholder with the independently recorded lowercase SHA-256 of that **final archive** and the verified v0.2.0 **executable** for that platform. Do not derive these pins from the files under review or from the rehearsal results.

```json
{
  "aarch64-apple-darwin": {"archive_sha256": "ARM_ARCHIVE", "baseline_sha256": "ARM_PREVIOUS"},
  "x86_64-apple-darwin": {"archive_sha256": "INTEL_ARCHIVE", "baseline_sha256": "INTEL_PREVIOUS"},
  "x86_64-unknown-linux-gnu": {"archive_sha256": "LINUX_ARCHIVE", "baseline_sha256": "LINUX_PREVIOUS"},
  "x86_64-pc-windows-msvc": {"archive_sha256": "WINDOWS_ARCHIVE", "baseline_sha256": "WINDOWS_PREVIOUS"}
}
```

From the trusted reviewed checkout:

```sh
python3 -B .github/scripts/release_checksums.py ARCHIVE_DIRECTORY FULL_COMMIT_SHA EVIDENCE_DIRECTORY
```

This creates a new, **unsigned** `SHA256SUMS` only after comparing all four archives with the source, pins, rehearsal versions, host platforms, executable digests, sample audit counts and connector results. It recomputes the expected reference and comparison pins from the frozen examples and the reviewed commit's package and catalog versions, not from the candidate's claims. It checks consistency, not who ran the tests or whether the machines were clean. Inspect the original records independently. Don't mix in CI's source-built baseline or share private evidence with downloads.

**Stop without explicit signing approval.** An authorized publisher can sign the exact `SHA256SUMS` bytes outside CI using [OpenSSH file signing](https://man.openbsd.org/ssh-keygen.1) with namespace `seatwise-release-v1`. Store the detached signature as `SHA256SUMS.sig`. Distribute the current approved public key separately in a trusted `allowed_signers` file, restricted to the principal `seatwise-release` and that namespace. Replace revoked keys through the same independent channel. Never include a private key or accept a signer list from the download.

Use the [standalone verifier](install.md#verify-a-publisher-signed-download) on each download and the authenticated draft command below on the complete set. A valid signature binds the publisher to those archive digests, not compilation provenance, OS signatures, notarization or release approval. Publish both checksum-list files alongside the four archives and their sidecars only after distribution approval.

## Prepare package-manager drafts offline

For a numeric release version only, collect the four **final** inner archives and their four `.sha256` files in a private directory. Match the source checkout to the reviewed revision so the archive allowlist is current. With Python 3.10 or later, run from that checkout:

```sh
python3 -B .github/scripts/package_manifests.py ARCHIVE_DIRECTORY VERSION FULL_COMMIT_SHA NEW_DIRECTORY --allowed-signers TRUSTED_SIGNERS
```

Use the version without `v`. With `--allowed-signers`, the script authenticates the signed list before checking the four archives, embedded revisions, expected member lists, native executable headers and the full executable against `BINARY.sha256`. It writes an offline [Homebrew formula](https://docs.brew.sh/Formula-Cookbook) for a separate tap and a [multi-file WinGet manifest](https://github.com/microsoft/winget-pkgs/tree/master/doc/manifest/schema/1.28.0) for a nested Windows x64 portable executable. It does not fetch release URLs or submit anything. Omitting the flag is for unsigned layout rehearsals only. Never distribute those drafts or reuse a draft from before signing, notarization or repackaging.

On a Mac with Homebrew, run `python3 -B .github/scripts/test_package_manifests.py -k test_homebrew` to rehearse the draft with synthetic archives. CI uses Homebrew's formula loader to simulate both Mac architectures and Linux x64. It checks the selected URL, SHA-256, dependencies and files staged by `install` in temporary directories. It doesn't fetch packages, execute the synthetic binaries, register a tap or write to the Homebrew prefix.

Both Mac jobs also pass `--test-homebrew` to `package_candidate.py`. This runs the generated formula's real `install` and `test` blocks on the extracted **native** executable, using a temporary prefix and home with spaces in their names. The test checks the version, redirected output and sample audit counts. The harness verifies the staged executable's digest and reads the resulting report. This local-only formula uses one archive and is discarded even on success. It does not exercise a tap, downloads, linking or updates, and is never a release draft.

For Windows, the version, `en-US` default locale and installer YAML files replace the previous singleton. Keep them together in `NEW_DIRECTORY/manifests/c/callmesukhi/Seatwise/VERSION`. Windows CI parses the 1.28 drafts with Ruby's YAML parser and checks the URL, ZIP digest and `seatwise` alias against the nested `seatwise.exe` bytes. Preserve `defaultLocale` casing in the YAML schema comment: the client checks it separately from the document.

Windows CI requires native validation of the actual 1.28 drafts and the same fields in a synthetic 1.10 compatibility fixture. **Never submit the compatibility fixture.** Older clients such as WinGet 1.11 only know schemas through 1.10. If the runner is too old, CI downloads [Microsoft's WinGet 1.30.320 bundle](https://github.com/microsoft/winget-cli/releases/tag/v1.30.320), checks its pinned SHA-256 before extraction and uses the unpackaged x64 client only for the 1.28 check. It does not install or register the client. The draft generator remains offline.

Before submission, use an isolated Windows machine with Ruby and WinGet 1.28 or newer. Require both checks to run without warnings, then [validate](https://learn.microsoft.com/windows/package-manager/winget/validate) the **real version directory**, not just the installer file:

```powershell
python -B .github/scripts/test_package_manifests.py -v -k test_winget
winget validate --manifest NEW_DIRECTORY\manifests\c\callmesukhi\Seatwise\VERSION --disable-interactivity
```

Review the proposed publisher and package names and the current [WinGet submission requirements](https://github.com/microsoft/winget-pkgs/blob/master/.github/PULL_REQUEST_TEMPLATE.md). Check the URLs against the approved GitHub release and independently verify the downloaded bytes. In isolated environments validate the real formula with `brew audit` and `brew test`. The formula test checks the installed version and runs a read-only audit with the packaged example policy and People CSV. Expect 12 audited, 3 proposals, 4 reviews, 5 keeps and no quarantines. Check installation, upgrade, removal, notices and the sample audit on each supported platform. Test Linux system libraries separately. A manifest draft does not reserve a name or make the package available. Publication in either channel requires separate approval.

## Before any release

- [ ] Confirm the private enforcement contact in the [Code of Conduct](../CODE_OF_CONDUCT.md#enforcement) is monitored. Separately, confirm GitHub private vulnerability reporting is enabled and the [security reporting link](../SECURITY.md#reporting-a-vulnerability) works.
- [ ] Confirm open-source and distribution approval, project name and trademark clearance, ownership, license obligations and any required third-party notices. Review the supported platforms, security policy and final release notes. Update claims about availability only when they are true.
- [ ] Keep live integrations experimental until separately validated. With explicit authorization, follow the [isolated pilot guide](readiness.md) for each provider. Check blocked identities, cancellation, a single approved move where supported, View retaining access, overlap during synchronization, the effective Figma seat and [read-only recovery](approvals.md#recheck-a-snapshot). Confirm admin status is unchanged. Never use production accounts or put tenant credentials in CI.
- [ ] Decide how to sign, notarize and distribute binaries. Candidates have no publisher signature or notarization. Don't bypass OS protection to run them. If any source or packaging changes, rebuild and verify a new candidate. Signing changes bytes; verify final checksums against the final files.
- [ ] Obtain explicit maintainer approval for the exact revision, version, artifacts and distribution channels **before** tagging, signing or publishing. Registry publication requires a separate decision. Stop here without approval.
- [ ] For a GitHub prerelease, tag the exact approved SHA, not a moving branch. Attach the four verified inner archives and their `.sha256` files to a draft marked **pre-release**. Check the tag, assets, digests, limitations and links before and after publishing. Don't mark it as the latest stable release.
