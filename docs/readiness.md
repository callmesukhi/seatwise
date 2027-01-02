# Readiness and isolated pilot

Start offline. A valid configuration, successful login or matching group name doesn't establish that a seat change is safe. The live clients are experimental. Synthetic tests exercise the request and response paths, not a real tenant's entitlements, identity links, assignment priority or synchronization.

## Aggregate subscriptions

Rehearse the [quantity comparison](applications.md#compare-contract-quantities) with no profiles. Swap the account, mix Jamf platforms, substitute a partial period for Workday Flex Credits and try buying 101 Falcon Go devices. Each should fail without a report. A complete count above the purchased amount is valid evidence, not authorization to change access.

Cancel each guided save separately, then try submitting a blank statement. It must not count as zero. In the [multi-contract example](applications.md#compare-several-contracts-together), repeat a subscription or change just the second date. Neither a partial summary nor an export should appear. Confirm that term days include the statement day, and that neither account labels nor input paths appear in results.

For [two dates](applications.md#compare-two-statement-dates), swap earlier statements between subscriptions with identical terms. The label mismatch must stop comparison. A declining device count is valid; a declining term-to-date credit count must block the whole report.

## First inventory

For both Figma People and a mapped profile without a source, compare an ordinary one-time audit with the [`:use` preview](applications.md#save-the-first-inventory). Decline the save and confirm there is no new file. Change the CSV or policy at confirmation and expect refusal. Restore it and confirm: check that the private copy and profile backup match their originals, then run **3** and a fresh `audit --all`. Repeat with a completed import in **13** and change an independent grant during confirmation.

## Mapped applications

Skip the inventory during setup and follow the dated audit hint for the saved profile. Compare `app import --audit` with `--out` followed by `audit --app` for the same roster and report. Remove required grant evidence: `--check-only` can still validate the join, but `--audit` must not show a forecast. Cancel a guided reader `:audit` at the default-no confirmation. No credential should be read, vendor contacted or file written on cancellation.

For [reader delivery](applications.md#deliver-an-inventory), check cancellation at `:deliver` and refusal of a busy or shared inbox before credential access. With synthetic responses, change the profile or roster during each of `app fetch --audit`, `--out` and `--deliver`. No stale totals or files should appear. A successful delivery should leave just one dated inventory for offline pickup. A second fetch for the same day must stop before contacting the vendor.

For [guarded delivery](applications.md#check-the-population-before-delivery), remove a protected person from both the roster and report, then substitute a different ID at the same count. With `:both` in **13**, neither should reach the inbox or open credentials. Try `:show` and confirm the preview stays offline. With intercepted Zendesk requests, change only the trusted summary's whitespace during credential lookup and confirm no agent ID is sent.

Before replacing a collector or assignment connector, [replay a frozen snapshot](applications.md#compare-connector-outputs). In **31**, use `:check`, correct a mistyped source number and try selecting the reference twice. The comparison should still require the same pin and a separate candidate. Check reordered rows, a changed date on a protected assignment and a changed grant on an unrelated subscription. Review differences privately; equal totals alone are insufficient.

Keep the [reference pin](applications.md#pin-a-connector-reference) outside the candidate's workspace. Replacing both exports or relaxing the common protection policy must fail a pinned replay. Retain the candidate digest, exact build revision and scope of the exercise. Synthetic matches do not certify tenant access, coverage or permissions.

[Freeze a comparison](applications.md#reproduce-a-reviewed-comparison) with **31** and `:freeze`. Reorder only candidate rows: `:check` with the reference pin should allow the change, while `:replay` with the comparison pin must refuse it. Restore the candidate and repeat. Also freeze a known difference and confirm exact replay still flags the difference.

For [saved reader comparisons](applications.md#compare-saved-reader-output), use the same original roster and two independent `app fetch` CSVs from one frozen source. Change only a protected user's date and expect exit 3 with one difference. Change an original roster field in **both** outputs and expect exit 1 without a result. Neither operation should prompt for credentials. Confirm vendor coverage separately.

For [native report comparisons](applications.md#compare-a-vendor-report-with-a-saved-reader), start with the native roster. Check a changed protected Slack owner date and an Outreach UTC date that crosses midnight. Reject incomplete pages, unknown Copilot cancellation status and supplemental Workspace events instead of silently ignoring them. Two blank observations are still insufficient evidence: confirm `--json --reader-coverage` counts them as `both_unknown`, not `same_date`. Blank only the reader's date and check for a `reference_only` difference.

With [a required report](applications.md#require-a-report-during-collection), try an incorrect Copilot login before connecting. Then use intercepted responses with a reassigned login, missing cancellation status or a missing Workspace user whose original login was blank. Change only the report's whitespace during a matching read. None should produce totals, a file or a delivery. Restore the inputs and compare a successful delivery with the original report offline.

For [Microsoft 365 E3/E5 activity](applications.md#join-microsoft-365-service-activity), compare the two CSVs against one verified license snapshot. Reordering should match. A changed protected user's date should count once when the service date is blank in the roster, but a contradiction with a known roster date should stop the comparison.

Try [inventory delivery](applications.md#deliver-an-inventory) with an incorrect account, a missing activity column and a second delivery for the same day. None should replace an earlier export. Check both the source and delivered file for appropriate access restrictions.

Run `app deliver --check-only --json` with a complete inventory. Confirm the totals independently and verify no file appeared. Change one identity without changing counts, then try the original `--expect-delivery-pin`. Expect refusal without a replacement pin. In **29**, decline publication and then try changing the CSV after preview. Neither attempt should occupy the day. Restore the inputs and verify a successful pinned delivery byte for byte.

Set up two editions on one Google Workspace customer or Microsoft 365 tenant. Confirm **13** offers portfolio destinations only for native evidence. Move a user between editions on different UTC days, then repeat an ID or email across editions on the same day. Only the overlap should block delivery. Correct the rejected file and run `app check --all` after both inboxes advance.

Run [the scheduled input check](applications.md#check-all-scheduled-audit-inputs) before writing a report. Leave one inbox empty and one saved inventory stale. Check that both are identified and no paths or assignments appear. Restore current evidence and compare `scheduled_attention` with `audit --all --scheduled --export NEW.json`. A finding should not block a ready audit.

For mixed-day schedules, require `today` for one profile and `yesterday` for another. Deliver yesterday's files to both. Only the first should report `invalid_date`. Deliver its current export and check both pass. Deliver today's file to the second inbox and confirm the check now blocks it instead of selecting the older file.

Use `app import --deliver` for a fresh native report and a collector file in separate test inboxes. Compare the results with `--out` using the same inputs. Try a missing assignment, a stale export and a second delivery for the same day. No failure should replace the first delivery. In guided setup cancel `:deliver` and verify that nothing is written.

Save a verified summary. Drop one complete row from a synthetic export and add one to another subscription. With `--expect-scope SUMMARY --expect-counts`, the check should identify both profiles despite unchanged portfolio totals. The scheduled job must not save a report or print a forecast.

With `--require-ownership`, change just the application user ID on one protected user's bound grant after a successful check. Keep the email, seat and all counts identical. The scheduled audit must still stop with no output file. Restore the original ID and confirm the guarded report matches the ordinary one.

Capture `app check --all --show-mapped-pin` on reviewed mapped assignments. Change the same ID in **both** roster and grants. Confirm counts and ownership still pass but `--expect-mapped-pin SHA256` stops the scheduled job without a report or replacement pin. Restore the ID and reorder rows. The original pin should work again.

Capture `app check --all --show-ownership-pin` on the same assignments with bound grants. Change just the grant ID for a protected assignment. Ordinary ownership and the mapped pin should still pass, but `--expect-ownership-pin SHA256` must block both the check and scheduled job. Verify the original ownership pin works after restoring the grant and refreshing the export dates.

Compare the [two grant deliveries](applications.md#diagnose-changes-between-grant-deliveries) with independent counts. A date-only refresh should pass. Replace the protected assignment's group in the later file: expect exit 3 and one changed grant ID, with no identifiers in the result. Change only a dependency in an unrelated workspace and verify the full authority comparison still detects it.

With a required Entra group report, replace the same assignment ID in both Graph views without changing the group. With a required Okta report, change just the priority or a synchronized app user's status. Confirm `mapped_reconciled` stays true but the ownership pin blocks reporting. Restore the reviewed values, roll the evidence forward by one day and reverse record order. The original pin should pass.

Try [follow-ups](applications.md#investigate-manual-reviews) on a mixed portfolio. Check the positions against each original CSV, including a reordered signal and a missing column. Confirm no email or individual activity date appears, totals are unchanged, and `review --from` rejects the file.

For [external decisions](applications.md#record-external-review-decisions), leave one profile pending, decline another and accept one proposal. Check that the invoice retains all three profiles and the manual bundle contains only the accepted item. Try changing a declined user's inventory and omitting a pending row. Both must block the whole exchange. Match references to actual review records outside Seatwise. A successful preview is not proof of approval.

In **24**, use `:html` to save the accepted-only forecast. Compare it to `review --all --preview --by-application --json` with the same inputs. Check the scope, access-loss warnings and cost of unchanged assignments. Neither file digest nor any decision reference should appear in the HTML. A changed response with the old `--sheet-sha256` must leave no file.

Before changing anything, [bind a snapshot](applications.md#bind-a-snapshot-to-external-decisions) to the independently checked decision sheet. Substitute a valid manual selection containing a declined item, then omit an accepted profile. Neither bundle should produce a snapshot. Capture the accepted bundle, move it and the snapshot to a fresh directory, and compare independent observations. Match both review digests in each receipt to the separately retained audit and sheet.

When integrating a [Rust host](../CONTRIBUTING.md#use-the-audit-library), compare `Workspace::archive_decisions` with the CLI on the same day, build, workspace and pinned response. Both the bundle and snapshot must match byte for byte. Replay the host's files with `verify --all --whole-inventory` and the CLI's files with `Snapshot::parse_pinned`. A lost protected license must still require review.

Repeat with [Figma held unchanged](applications.md#keep-figma-in-an-external-forecast). Compare its projected and assigned counts, existing unused capacity and excluded proposals. Change one protected person's name in the People CSV or a comment in the policy. Either edit must block the mapped export until you repeat the audit and review.

Run `decide` outside the workspace. Check the sender's digest, stop after one case and resume on the new file. Confirm a blank reference leaves a case pending and `a` cannot accept access loss. Replace the response after preview. Export with the original `--sheet-sha256` must refuse the replacement.

For [separate teams](applications.md#review-separate-subscriptions-privately), check that each sheet contains only the named profile. Swap two responses, omit a proposal, then repeat a profile. None should produce a combined sheet. Collect just one team's response and confirm the other team's assignments stay on the shared invoice unchanged.

For [shared agreements](applications.md#shared-commercial-agreements), verify every application/workspace against the invoice. Try an incomplete selection, a different inventory date and a spending floor above the proposed total. Check that the first two withhold pricing and the last one limits savings. Compare the complete forecast with a selection holding one profile unchanged. Confirm one renewal reminder set and one invoice, never an additional invoice for a member.

For the [application overview](applications.md#compare-applications), check each currency separately. Product subtotals plus cross-application costs should equal the original portfolio total. Remove one member of a shared invoice with `--only`: the remaining assignments should still be counted without any estimate for that invoice.

Export a grouped HTML report in **7** with `:apps`. Recreate it in **8** with `:html` from the same run's ordinary portfolio JSON. The two files should agree and contain no profile, workspace, agreement, tier or person identifiers. Compare two runs spanning an invoice split: affected subtotals should say **Not comparable**, even if the portfolio total is comparable.

For [pooled commitments](applications.md#quantity-commitments-across-subscriptions), cross-check all four billable quantities against the contract. Try a selection that needs a top-up above the shared cap. The affected agreement must keep its findings but lose its estimate. Confirm historical totals survive an edit to the commitment while a detailed review made before the edit cannot be used.

For [competing tiers](applications.md#compare-competing-tiers), compare Pro and Plus together using one spare Basic seat. With a Basic cap of one, only the combined move should be blocked. Raise the cap to two and repeat the audit and review. Moving both should require just one top-up. Verify that the original response cannot be reused and the new reply stays unchanged.

For [competing subscriptions](applications.md#compare-subscriptions-on-one-invoice), first check that either top-up fits but both together exceed the agreement cap. Reverse the selector order and verify the same subscription wins. Give only East a spare Basic seat and confirm that West still needs a purchase. Mixing a standalone profile into the comparison must fail without a price.

Use `contracts agreement ID --members` to swap one subscription, then split the group. Check that cancelled edits leave all original files intact, a partially detached profile blocks combined billing, and the saved standalone fees and reminders survive recovery. Recheck the number of invoices and notice deadlines. A detailed review from the previous group must fail even for the retained member; saved summaries should still open in history.

For [invoice periods](applications.md#reconcile-paid-invoices), leave out an entire month and add one pending payment. Check the missing and pending counts for each currency and verify that only confirmed invoices enter the totals. Compare against independent billing records. Take [billing snapshots](applications.md#when-invoices-change) before and after a split and reconcile in a directory without current profiles. Check that overlapping scopes, a gap and a shared charge after the split all stop the report.

Compare `seatwise app plans miro` with `app check` for both Enterprise editions. Confirm only a verified flexible licensing plan permits a Free Restricted proposal. Use `?` at the subscription prompt to compare editions without selecting one.

For [Mural tiered Members](applications.md#mural-tiered-members), compare the two license counts against the company dashboard, including protected members. Confirm `pending_invites=0` separately. Move Full-only work past the last activity or leave `activity_through` two days behind the inventory. Neither case should generate a proposal or change-related savings. Check the platform fee against the contract even when every Full license is retained.

The CLI does not apply mapped changes, including direct, middleware and IdP routes. Start with `seatwise app catalog KEY --plan PLAN`, `seatwise app check PROFILE` and the [mapped inventory guide](applications.md). Compare imported counts to a complete billing roster, not an activity report. Reconcile apparent savings against the contract and remaining prepaid term. Test unknown licenses, protected users, short retention, multiple grants, missing evidence and conflicting authorities. Confirm `review` rejects a stale or modified inventory and includes only selected proposals. An operator must independently verify all proposed changes, including whether access loss would actually release a license.

Before setup, compare the [assignment templates](applications.md#assignment-connector-files) with `app grant-formats --json` and your connector's output. Reorder headers with their values, then try a missing column, a duplicate header and an empty template. Only the complete reordered export should work. Never supply proposed states as observations.

Run [the standalone grant check](applications.md#check-an-assignment-export-before-sharing-it) on the workshop export without a workspace. Reuse an application ID for two different people, then restore the file and add the documented shared group. Expect two mismatches and one shared blocker respectively, even though both have four scoped assignments. An incorrect independent count must stop without a summary.

With [`--reference`](applications.md#compare-assignment-exports-without-a-roster), reorder the workshop export, then change a grant ID without changing totals. Expect exit 0, then exit 3 with one changed authority and no blockers. Identical exports with a shared group must still return 3.

Rehearse [daily assignments](applications.md#keep-assignments-by-inventory-date) with two subscriptions sharing an authority. Omit a required grant file from today's folder. Delivery must stop without breaking yesterday's audit. Restore all copies and advance one inventory. Readiness must block on the split dates, then recover after the other delivery. Recheck the original settings and ownership pins.

Run `app ownership --all --json` with a matched profile, a mapped profile without grants and a native Figma profile. Only the first should appear in `checked`; expect exit 3 until every mapped subscription has matched evidence. Point the last mapped profile at a missing grant file. Expect exit 1 with no partial comparison.

In an ordinary mapped inventory, reuse a protected person's application ID on another email. Confirm that ownership is unresolved for both, the affected proposal is withheld and the subscription cannot be priced. Restore distinct identities and check the result again.

With [bound grants](applications.md#middleware-reviews-with-stable-identities), retain the email but replace the roster's application ID, then try changing the account on both profile and roster. Neither case should permit a handoff or estimate. Try a legacy grant file, two workflow authorities, an access-loss proposal and a changed grant ID. Reject those middleware exports. Recheck the private file against the original evidence and independent observations; altering a user ID must prevent verification.

For a [workflow simulation](applications.md#compare-a-middleware-dry-run), try a second selection from the same audit, stale inventory, an incomplete response and duplicate effects. Expect rejection, not a receipt. Check a changed destination, privilege change, loss of access and a new unselected user. Even if every selected item matches, an extra effect must prevent an exact match. Never treat the simulation as an observation or approval.

For a [middleware snapshot](applications.md#preserve-a-middleware-review), replace the simulation after review, change a protected user's grant, or try yesterday's simulation. Expect no snapshot. With an exact replay, retain the snapshot digest separately and verify all original assignments in another directory. A lost protected assignment must require review even when the selected change matches.

With [pinned decisions and a simulation](applications.md#check-a-simulation-against-external-decisions), accept a different record, accept another profile or change only a declined profile's inventory. An otherwise exact simulation must not permit capture. Restore the evidence and compare the CLI archive with `Workspace::archive_middleware_decisions`. The v6 receipt should retain the audit, sheet and simulation digests without reviewer references or grant IDs.

Check [actual workflow grants](applications.md#check-independent-middleware-grants) separately after synchronization. Leave the application seat correct and restore the old rule or add another rule granting the same license. Then reverse the test: correct the workflow but remove an unselected user's license in the application. Expect exit 3 in both cases, with only the affected layer reporting a difference. Reject a simulation in place of observations and evidence bound to another receipt.

Rehearse [local submission](applications.md#submit-a-request-to-local-middleware) only in an isolated unwatched outbox. Check that preview, cancellation, redirected `--send`, a pending decision and changing a protected grant during confirmation leave no request. Confirm one synthetic request, check its digest and permissions, and run `app check-submission` in a separate directory. Alter the approval requirement and expect rejection even with a new submission hash. Move the request away and ensure the reservation still blocks another submission. In replay, substitute a different rule for the same tier: the pinned route must detect it.

At the [receiver](applications.md#check-a-received-request), keep the submission unchanged but replace its rule in a fresh `bound-flat` export. Check with `--current-grants` and the new `--current-grants-sha256`. Expect exit 3. Repeat with a shared rule and a partially completed downgrade. Reusing the old digest should fail before comparison.

With matching grants, add `--current-access` and `--current-access-sha256` for a separate application export. Confirm active, non-admin access and all current tiers. Give the user admin rights in the synthetic observations, omit an add-on or omit the explicit unassigned destination. Update the digest each time. Expect exit 3 without a success message or identifying details.

Before piloting a [Rust receiver](applications.md#run-a-trusted-workflow-receiver), demonstrate that competing workers cannot both reserve one assignment, even with different approved actions. Interrupt the host after reservation, lose a write response and prevent the final journal sync. Reconcile independently without a second write. Change a protected user's tier or an unrelated dependency and check that verification stops. [Replay a completed journal](applications.md#replay-a-completed-receiver-journal) offline, then repeat with a truncated log. Synthetic results do not certify an integration: review the host's atomic update, authority boundaries, approval provenance, evidence retention and durable storage separately.

For [nested groups](applications.md#nested-directory-groups), follow one user through an intermediate group into a different application. Audit only the child application. The child grant must stay in review. Omit the parent membership, introduce a cycle and change the links after selection; none should produce a new worklist.

Split one shared group between two configured exports of the same directory. Even `app ownership` and a single-profile audit must reject the disagreement without exposing identities. Restore the complete snapshot in both profiles: both assignments should require review, not show projected savings.

For [direct Entra app roles](applications.md#compare-direct-entra-app-roles), keep both CSV exports unchanged. Change only a protected user's role in Graph, then separately replace the assignment ID. Expect exit 3 with different counts. A wrong resource, group assignment or unfinished page chain must fail without a summary. Never use role agreement to assert that Entra supports an in-place change.

For [Entra collection](applications.md#collect-direct-entra-app-roles), intercept all Graph requests. A different organization ID must stop before reading the app. Try an empty page with a continuation, a changed role definition on the second read, a group assignment and a missing `deletedDateTime`. Only the complete direct assignment list should produce a file. Check that the assignment ID survives and display names do not.

For [Entra assignment groups](applications.md#compare-entra-assignment-groups), swap two members without changing totals. Expect exit 3 and two different groups. Restore membership and change a group's role in both Graph views. Expect one role discrepancy. A contradiction between the two views, shared use, nested membership or an unchecked service principal population must stop the comparison.

For [independent provider reports](applications.md#compare-independent-provider-reports), keep all members unchanged. Replace one Entra group assignment in both directions or change one Okta group priority. Expect two matched users but one changed group and exit 3 in the examples. Repeat with an empty group. Changing the pinned map or reference must stop comparison even when both reports now agree.

With [required group evidence](applications.md#require-entra-group-evidence-for-audits), repeat the swap. `--saved-groups` must show the same counts, while ordinary ownership, delivery, reviews and scheduled forecasts must stop. A passing comparison of an alternate report must not unblock the saved one. Removing the requirement must invalidate the scheduled settings pin.

For [direct Okta app users](applications.md#compare-direct-okta-app-users), swap the two linked account IDs without changing either tier. Expect exit 3 with two account mismatches. Restore the links and change just the protected person's tier. Expect one tier mismatch. Refuse group assignments and unsynchronized users rather than filtering them out.

For both direct readers, use setting **18** with `:new` before the first report exists. Change the mapping or create the destination while the editor waits for confirmation. Neither case should replace the profile. With an unchanged map and new destination, save the requirement, check it offline and decline the guided `:saved` read. Expect no credentials or output, blocked audits and no scheduled forecast until matching evidence arrives.

For [daily provider reports](applications.md#keep-provider-reports-by-inventory-date), retain two days and advance the inventory and grants under the same settings pin. Remove the selected report or swap dates inside it. Expect no forecast, even with another valid file present. With intercepted reads only, test a busy staging file, an occupied destination and a changed inbox. Confirm `--deliver` never replaces evidence and yesterday's bytes remain unchanged.

For [Okta collection](applications.md#collect-direct-okta-app-users), with intercepted responses only, change the app update time, filter a continuation or repeat the tier key. Each must stop collection. A matching read must save only the minimized fields and never replace an existing file.

For [Okta assignment groups](applications.md#compare-okta-assignment-groups), repeat the account swap with `--okta-groups` and `--saved-groups`. Check that the scheduled audit stops. Restore the account links, then change both the group and app user profile for a protected person. Expect one tier difference. Changing only one profile, overlapping memberships, an admin role, a second app, Group Push or a rule must fail without counts.

Repeat both mismatches with [required direct evidence](applications.md#require-direct-idp-evidence-for-audits). Keep the original grants and activity unchanged. Preflight must withhold pins, the scheduled run must not save a report and the original review must not be usable. A rejected delivery must leave the inbox unchanged. Check the completed CSV with `app ownership PROFILE --saved-direct --csv INVENTORY --as-of YYYY-MM-DD`: expect the same discrepancy counts as with explicit files. Restore the assignments and change only the map's whitespace. The old map digest must fail.

Rehearse [direct IdP verification](applications.md#verify-a-direct-idp-downgrade) with two personal grants. Refuse routing if the change requires replacement. Check an unchanged assignment ID after a downgrade, then a recreated grant, an extra effective tier and a protected person's lost access. Reproducing the original routing must not clear those differences.

Rehearse [directory group verification](applications.md#verify-a-directory-group-downgrade) with a protected destination holder. A shared destination must block capture. Check that only the selected member appears in administrator routing. Restore the old group alongside a correct application downgrade, omit the empty source binding, then remove the protected member's access. None may pass. Replay must require both exact exports.

For [pre-change routing](applications.md#recheck-both-systems-before-sharing-routing), give `app group-review` both fresh exports. Try an already assigned destination and a new effective group on the protected assignment. Neither may create a file. With unchanged assignments, compare the v2 routing digests to the original inputs. Confirm the same inputs cannot pass as a successful post-change comparison.

For [provider-checked routing](applications.md#recheck-okta-or-entra-before-routing), keep both observations unchanged. Swap Okta account links or replace a protected person's direct Entra grant in the fresh report. Even with the correct new digest, expect no file. Restore the report and change only the original saved report's whitespace. That must also block export. With matching evidence, compare the routing bytes with a two-export review.

Only the three-export check should print a **Provider handoff SHA-256**. Replay with this pin and the original evidence. Change only whitespace in the archived map or pre-change provider report and update its individual digest. The original handoff must now fail without a summary. Restore the originals before checking the final observations.

For [independent provider replay](applications.md#replay-independent-provider-reports), keep a matching joint receipt and report the old tier in the final provider export. Expect exit 3 with unchanged `effective` counts. Move the last source member, then drop the empty source group, change its Okta priority or replace its Entra assignment ID. Each must still need review. Restore the matching provider evidence and reproduce a receipt with an unrelated access change. The combined verdict must remain unresolved.

Rehearse [group overlap](applications.md#check-a-directory-group-overlap) offline with synthetic files. The destination alone in the application and both direct and effective groups on the selected directory identity should yield a checkpoint. Lose one effective grant, change the protected person's access or leave both seats active: each must block the checkpoint. Retain the original checkpoint pin. Replay with later final observations and confirm that even a valid checkpoint cannot clear a lingering source grant.

For [checked replay](applications.md#replay-checked-routing-and-outcomes), retain the routing digest independently and use a later observation day. Try a snapshot-only routing digest and a reformatted pre-change export. Neither may produce a summary. With original files, a stale upstream grant must still require review even if the handoff reproduced.

Put a second authority's assignment for the selected workspace in another profile's export. The selected audit must stop, even if the selected profile has no grant source. Supply both authorities together. Check that competing assignments for one person and license stay in review while unrelated assignments can still be priced.

For [mixed sources](applications.md#mixed-assignment-sources), check a directory grant against a competing middleware rule. Try the same authority in both files, a stale flat export, and a directory ID on a flat-only roster row. Change a flat grant ID after audit and confirm the old worklist cannot be exported.

Run [the request check](applications.md#check-a-collector-request) with only the original specification and blank template in a separate directory. Try a prefilled date, including on a protected assignment. Then add the response and [check it](applications.md#check-a-collector-response). Try shortening both CSVs by one assignment without changing the owner's pins. Check that this fails. Then use the complete files and put a human date on a synthetic Datadog service. The file check cannot detect the service; the owner's roster-based import must reject the response before saving anything.

For [external collectors](applications.md#external-activity-collectors), compare `collector_columns` with the template header. Reorder the rows of a synthetic report, then try a missing assignment, a swapped ID, a different workspace or an incorrect account. Only the reordered file should pass `app import --check-only`. None should write a file or print identifiers. Confirm no roster-only notes appear in the template and blank signals don't support a proposal. For [ChatGPT](applications.md#chatgpt-workspace-analytics), independently confirm period boundaries and data freshness. Include protected owners and no-message rows, and check that export metadata doesn't leak to the enriched roster. Test each actual export schema before relying on it.

For [Notion](applications.md#notion-member-activity), confirm UTC report generation, the workspace UUID and the full member population excluding page guests. Check that owner, restricted and no-event rows add no activity date. For [Atlassian](applications.md#atlassian-cloud-directory), use different dates for Jira, Confluence and another site, and check that only the requested product and site contribute data. Include a multi-role administrator and a never-accessed account. Independently check noninteractive use and shared access groups.

For [Box](applications.md#box-managed-accounts), confirm the exact exported header names and UTC date representation. Include an inactive managed user, a group admin and a user who views files without a recent login. Check that every paid account remains assigned and no review can become a handoff.

For [Dropbox](applications.md#dropbox-team-licenses), independently match team membership, invitations and suspensions against the used-license count. Omit one invitation and check that the audit stops. Include recent co-authoring outside the activity log. Confirm no status releases capacity or creates a worklist.

For [Salesforce](applications.md#salesforce-base-licenses), reconcile active User counts by base license, verify the organization and check the relationship headers and timestamp format. Include a profile change, duplicate email, unverified email and recent CRM use despite an old login. Confirm the native path never offers a handoff or assumes all active accounts are paid. For an authorized [REST pilot](applications.md#read-salesforce-logins), use an isolated organization with a supported production-format My Domain, not a sandbox. Compare paginated reads with a same-day SOQL export. Check `UsedLicenses` lag, changes during collection, missing visibility, a mismatched organization and refusal to reuse credentials on a different host. Keep the reader experimental until independently verified.

For [Outreach](applications.md#outreach-unlocked-seats), verify the OAuth token's organization and visibility independently. Compare a same-day reader result against a counted offline export across page boundaries. Check timestamp offsets, GUIDs, the full unlocked-seat count and a missing current sign-in despite a known previous sign-in. Include recent sequence activity. A changed email or truncated count must prevent any output file. No user should be offered for a change from either source.

For [ZoomInfo](applications.md#zoominfo-usage-insights), compare the Usage Data filters, time zone and provisioned package against the billed roster. Check a recent user with no credits spent and a missing activity date. Neither should be classified as inactive.

For [Docker](applications.md#docker-product-licenses), compare the assigned product count with unique licensed members, not pending invitations or billed seats. Check actual Business CSV encodings, sync lag, protected roles, missing analytics, opt-outs, browser-only activity and independent registry use. Team must not offer the Business import. Neither plan may project savings.

For [JetBrains named licenses](applications.md#jetbrains-named-licenses), swap two license IDs, drop a page and supply a server assignment. Each must stop the import. Check a same-day reassignment after the last contact and a generated offline code: neither establishes inactivity.

For [JetBrains License Vault Cloud](applications.md#jetbrains-license-vault-cloud), independently verify the vault and UTC period. Try overlapping IDEs on the same allocation, a second allocation for the same user, one open session and a simultaneous handoff. Compare observed concurrency with session intervals, not the dashboard's held licenses. A conflicting user or license for one allocation must stop the report. Check that no machine or user details appear.

For [Zendesk](applications.md#zendesk-agent-seats), reconcile used seats across product roles, including suspended users. Test an unprotected administrator, swapped notification emails, wrong subdomain, duplicate batch and missing user. Check that token-only access cannot establish recent agent work and that no review reduces assigned stock. In an authorized [OAuth pilot](applications.md#read-zendesk-agent-access), confirm the ID disclosure, compare the read to a separate same-day export and verify that cross-batch substitutions, throttling or a changed protected login block delivery.

For [Intercom](applications.md#intercom-full-seats), compare the confirmed Full roster with Inbox flags, accepted Lite population and order form. Try a pending invitation, unprotected owner, missing actor, incomplete page and failed login. Confirm mobile login alone does not justify Full access. No changes or pricing; never test a downgrade on real Personal Macros.

For [Creative Cloud](applications.md#adobe-creative-cloud), compare the named users, distinct product profiles and API allocations with independent Used licenses. Reject repeated aliases, product drift and unprotected admins. Recent offline work should keep a seat; overlapping profiles and incomplete activity coverage require review without changes or savings.

For [Canva Enterprise](applications.md#canva-enterprise), confirm separate organization and paid counts across all teams. Reconcile organization roles and team privileges. Try a missing page, a changed protected ID and an omitted login. The first two must block import; the last must not count as inactivity. Verify coverage through the activity reporting lag. No pricing or changes.

For [Lucid Suite Enterprise](applications.md#lucidchart-and-lucidspark), confirm the account and subscription together. Reconcile paid users, administrative roles, grant dates and independent coverage in both products. An omitted grant must stop import. A missing Lucidspark date must not count as inactivity. Check ownership transfers and automatic license grants separately. No pricing or changes.

For [Salesloft](applications.md#salesloft-package-seats), confirm the team, snapshot, active paid assignments by package and zero pending invitations. Mix packages, drop a protected user or substitute a buyer identifier for a seller in a collector response. Each must block reconciliation. Check unregistered accounts, login-only activity and automated sends separately. No change or pricing should be offered.

For [Apollo Organization](applications.md#apollo-organization), independently count paid seats and free managers. Confirm permission profiles and IDs for both populations. Replace a protected user, change a manager's profile or omit a page. Each must block the import. Access alone needs review, not a role change or savings estimate.

For [Mailchimp Marketing](applications.md#mailchimp-marketing-seats), reconcile direct seats with the Users page, not audience contacts. Try an agency connection, an unprotected integration owner and a Manager on Standard. Each must block the audit. A Viewer with no verified work date needs review, not revocation or an estimate.

For [Docusign eSignature](applications.md#docusign-esignature-senders), verify the account, sender IDs, complete UTC range, role assignments and purchased seats independently. Try a missing Viewer, a changed sender ID and a send outside the range. All should stop the import. Confirm that zero sends do not establish inactivity, and no review changes permissions or forecasts savings.

For [Freshdesk](applications.md#freshdesk-full-time-agents), reconcile active full-time support agents separately from occasional agents, purchased stock and service accounts. Try an unprotected administrator, a paid integration, a recent email reply and a missing date. Verify that unused purchased capacity is the only source of renewal savings.

For [ServiceNow ITSM](applications.md#servicenow-itsm-fulfiller-users), check the distinct subscribers after the daily refresh against measured roles and purchased Fulfiller Users. Try a Requester, an unresolved allocation and an unprotected service owner. Reject all three. Check that login-only activity and incomplete evidence need review and that over-allocation never becomes a proposed change or invoice amount.

For [Linear](applications.md#linear-workspace-members), verify that paid guests count once, protected roles remain and omitting a guest stops the audit. For [Calendly](applications.md#calendly-organization-seats), confirm owner, admin and team privileges separately. Test recent bookings with stale host work and a pending invitation. The booking alone must not establish inactivity and the invitation must suppress estimates.

For [Airtable](applications.md#airtable-paid-collaborators), compare interface-only Commenters across self-serve plans. Check a missing workspace owner and an organization with restricted Viewers and Portal Editors. Try an org unit, an omitted batch, a changed admin flag and an agent account. Require separately confirmed paid work. No pricing or changes.

For [Cursor](applications.md#cursor-team-seats), confirm the billing generation, numeric identities, admin protections and nonpaid population. Check Enterprise daily usage across two windows with an unpaid admin. Verify the actual UTC boundaries, hourly refresh and every user-day. Try a missing inactive row, overlapping windows and a mismatched email. A complete report with no positive days must leave the date unknown. No pricing or changes.

For [Postman](applications.md#postman-team-seats), reconcile effective team roles and support counts independently of occupied or billed seats. Check the actual team filter, permissions, UTC day basis, refresh lag and BYOK coverage. Try a missing page, support ID outside the roster, duplicate role and recent workspace activity without confirmed team work. No pricing or changes.

For [Asana](applications.md#asana-organization-seats), verify the organization, paid assignments, accepted population and protected billing owner separately from logins. Try a pending invitation, an identity mismatch, an omitted final page and a login with stale organization work. Do not use raw logs or copy SAML details. No pricing or changes.

For [ClickUp](applications.md#clickup-workspace-members), match the request Workspace ID and date to every response. Independently compare filled members and guests with the roster. Test a missing member, a custom role, an unprotected admin, a pre-join timestamp and a recent last-active date without recent work. No empty seat should generate a savings estimate. Max must not offer the Enterprise JSON import or API reader. In an authorized Enterprise pilot, compare the OAuth read to an independent snapshot, including protected members. Check that swapped responses, throttling and seat-count drift stop collection without partial results.

For [Webex Suite](applications.md#webex-suite), verify the selected site, full `TRUE` population and email-to-ID bindings independently. Include two sites, a pending user, automatic service access and recent paid use despite an old service date. A partial roster must stop the import. No finding can release a license.

For [Smartsheet](applications.md#smartsheet-paid-members), confirm the seat model, last daily refresh, plan, activity timestamp format and every paid Member against Admin Center. Check a provisional conversion, missing user, administrator and recent viewer with stale paid activity. Confirm underutilization never reduces projected assignments.

For [HubSpot](applications.md#hubspot-seats), check the pricing model, purchased Hubs, stable IDs, competing assignments, Super Admin state, email logging and permission-set ownership. Verify that a pending user and a user with unknown paid activity get no proposal. Confirm View-Only consumes no purchased capacity and no reduction appears on the current invoice.

For [1Password Business](applications.md#1password-business), reconcile member and guest counts separately. Check the 20th and 21st guest, an offline user, a protected owner and a missing adoption date. A pending or suspended entry must suppress pricing. Use only synthetic membership metadata, never vault or item information.

For [LastPass](applications.md#lastpass-company-licenses), compare enrolled and reserved licenses with reported consumption. Try an invitation that consumes no seat, a missing administrator, a service with human activity, an unprotected recovery owner and an offline evidence gap. Confirm that reserved seats aren't counted as available and no review suggests disabling access or claims savings.

For [LinkedIn Recruiter](applications.md#linkedin-recruiter-searchers), replace a Searcher with a Hiring Collaborator, change a protection flag or include a parked seat. Each must stop the audit. Verify that an unsettled report, missing work date or visit alone cannot establish inactivity. Check the full contract and do not transfer real licenses or supply candidate information.

For a [Workspace edition](applications.md#google-workspace-editions), compare the independently counted roster with Licensing pages and Directory users. Try reassigning an email to another ID, mixing SKUs, skipping a page and omitting an admin protection. None should produce a CSV. Drop one row after import and confirm that the audit refuses the incomplete inventory. Check that a recent login without recent service use never produces a change.

[Verify the saved inventory](applications.md#verify-a-saved-import) against the original roster and full report. In a copy, change one old login date by a day without moving it across a policy boundary. Confirm the totals stay the same but verification refuses the copy without disclosing the row or rewriting the file.

For [individual Directory lookups](applications.md#complete-a-workspace-edition-with-directory-lookups), check the planned count without credentials. Cancel before connecting. With intercepted requests, verify one GET per roster ID, no Licensing API calls, identical native import output and no partial delivery on a late rate limit. In a separately authorized pilot, compare with individual Directory records rather than assuming bulk login timestamps are accurate.

For [Workspace service events](applications.md#add-google-workspace-service-events), verify the actual actor and UTC day against the original report. Try an incoming email, a secondary Drive event, an external Meet participant, an automated actor and a mismatched protected identity. None should be imported as work. With an unknown independent service date, removing a recent event must return the user to review, not classify them as inactive.

For two editions on one customer, compare separate and consolidated totals. Use the same UTC inventory date and check a shared invoice is counted once. Repeat a protected ID with a different email, then an email with a different ID. Neither conflict should produce a portfolio, even if both profiles are held unchanged.

For [Gemini](applications.md#gemini-in-workspace), compare the organization-paid add-on roster with the customer, profile IDs and UTC event range. Include a bundled-only user, an assignment without events and out-of-order use across pages. Confirm that only the paid roster remains, missing dates are unknown and no recommendation releases capacity. Test partial pagination, failed events, impersonation and account drift separately.

For [GitHub Enterprise Cloud](applications.md#github-enterprise-cloud-licenses), independently verify the enterprise, export date, login-to-ID bindings and paid population. Mix personal and managed collaborator roles, omit an owner protection, substitute a verified email and add a pending invitation. Each must stop import. Confirm that missing activity remains unknown and no repository names or logins reach the output.

For [GitHub Copilot](applications.md#github-copilot-organization-activity), compare the organization activity export against the full billed roster, including pending cancellations. Check renamed logins, older assignments, missing IDE telemetry and the 90-day boundary. Authentication alone must not supply activity or release a seat.

Exercise [manual outcome comparison](applications.md#compare-the-outcome-of-manual-work) on synthetic data before relying on a worklist. Omit the old tier, then the new one. Simulate a changed ID, disabled access, another entitlement lost and an administrator role change. None may produce a matching receipt. Reconcile against the original roster, not a later export with reordered rows.

Keep the selected user's observations correct but remove a protected user's license. Expect refusal without a receipt in selection mode. With [`--whole-inventory`](applications.md#check-users-outside-the-selection), confirm a private `differs` result for that user's records, then omit their observations entirely and confirm `incomplete` instead. Both comparisons must return exit 3 and leave the selection unchanged.

[Capture the original assignments](applications.md#save-original-assignments) before replacing the working files. Check that a changed grant prevents capture. With only the original worklist, snapshot, independently recorded digest and fresh observations, expect identical record outcomes in a new directory. A replaced snapshot, wrong digest, changed worklist or different profile scope must stop verification without a receipt.

[Replay the original receipt](applications.md#replay-a-historical-receipt) with both retained digests. Confirm an unselected loss still produces exit 3. Change only the casing of an observed email: even if the normalized match is unchanged, the historical check must reject the changed bytes. An expired observation can reproduce its receipt, never create a fresh one.

Before **separately authorized** live read certification, use an isolated test subscription with fake users. Confirm the exact edition, credential permissions, immutable IDs and independent signal coverage. Compare all pages against the admin view. Check that Google admin and suspended accounts stay protected, Slack API traffic isn't mistaken for human activity, and absent Copilot telemetry never triggers removal. Confirm that wrong accounts, partial reads, rate limits and mismatched Copilot rosters produce no enriched file. Inspect the output in a text editor for unintended fields and verify no token, IP address or device data was added. Forget the credential and revoke the test grant. Record the tested revision and limitations privately. Reader approval is not write approval.

For [Microsoft 365 suites](applications.md#microsoft-365-suite-licenses), compare each SKU's consumed count to unique users, including sign-in-disabled accounts. Check a direct plus inherited grant, two groups, a disabled service and a protected admin. Drop one path, change the tenant, substitute an Office SKU and introduce an assignment error. None should produce a joined file. Check that an unrelated Entra group cannot corroborate ownership and recent desktop use prevents an inactivity finding. No prices or proposals.

For an authorized [Graph license read](applications.md#collect-microsoft-365-license-assignments), run `--check-only` before login. Cancel a guided read and confirm there is no credential access or output. Compare the saved JSON with an independent same-day export, including every selected assignment path. Check that an unrelated user, other SKU, display name, subscription object ID and continuation URL are absent. Test incomplete pages, a changed SKU object and a roster edit during collection with intercepted responses. None should save a report. Never use a tenant-wide read to rehearse failures.

With [`--graph-usage`](applications.md#join-microsoft-365-service-activity), compare the joined service dates against a trusted independent roster. Try a stale refresh, a missing protected principal and a conflicting date. None should write a file. An event before the service assignment must not establish inactivity. Keep other suite activity independent.

For [E3 and E5 in one tenant](applications.md#combine-e3-and-e5-in-one-tenant), compare separate same-day imports with the combined assignment counts. Repeat a protected user's ID or principal name in the other edition. Both the portfolio audit and scheduled report must stop. Reconcile the overlap independently, without omitting a license holder.

For Microsoft 365 Copilot, compare **licensed add-ons only**, not unlicensed Chat activity or the base suite. Check the Graph refresh date rather than the download date. Try concealed or reassigned principals, a different tenant, mismatched object IDs, missing directory pages and delayed reports. Never substitute today's date or treat an unknown signal as inactivity.

For GitLab.com, compare the full top-level group's billable membership with the billing view. Include invited, inherited, non-removable and multi-project members, plus an owner protected in the roster. Check pagination headers, hidden emails, recent logins and missing activity. Confirm that namespace-specific evidence remains independent of the API and reconcile peak overages separately.

For [monday Work Management](applications.md#monday-work-management), confirm single-product scope, no pending invitations, paid roles, visibility and the reporting day independently. Match Standard guest counts on either side of a group of four. Check the pinned GraphQL version, a full page followed by another page, a partial response with errors, a hidden member, a changed admin role and a date at the inactivity cutoff. No guest identities in the output, no pricing or changes.

For [Miro](applications.md#miro-enterprise), check active organization membership across pages. Confirm API license keys and UTC assignment dates, missing activity, custom admin roles and guests. Test the keep-only Enterprise policy separately from confirmed flexible licensing. A recommendation for Free Restricted must never become Free, deactivation or a change to group membership.

For [Zoom Workplace](applications.md#zoom-workplace-licenses), drop a protected paid user, change the edition or leave a pending invitation. Each should stop the audit. Keep hosting recent but paid use stale. An unresolved future meeting, recording, add-on or Basic permission should prevent the proposal and its share of renewal savings.

For [Zoom host reports](applications.md#zoom-host-reports), check account-level OAuth `me` resolution, UTC boundaries, reporting lag and paging against the admin reports. Include solo meetings, alternative hosts, a reassigned license, an administrator, a duplicate subscription and an unassigned account. Confirm every paid host appears once per interval. Verify that an empty history, a period spanning the cutoff or missing paid-feature use cannot create a downgrade. Check Basic eligibility and dependent add-ons separately.

For [Slack Fair Billing](applications.md#slack-fair-billing), reconcile paid roles separately from the last computed eligible population. Compare an inactive member with and without eligibility, a protected owner and a guest with API traffic only. Remove a page or switch an excluded user's flag to true. Neither import should write a file. Confirm the access-log reader never queries billing.

For [Slack Enterprise+](applications.md#slack-enterprise-member-activity), compare yesterday's organization-level reader and minimized import against the dashboard, independently verified full-member roles and assignment dates. Check a quiet reader, a poster, a member with no Last active, a recent reassignment and the 90-day boundary. Confirm the token's organization, response IDs, timestamp semantics and both page chains. Test a workspace token, hidden email, changed owner, delayed reporting and rate limits. Require no partial CSV, no unrelated profile fields and no billing claims.

For [Gong Foundation](applications.md#gong-foundation-seats), reconcile company-wide core seats against the active member and free Collaborator totals. Check that a missing protected holder blocks reader preflight and a separate application seat triggers investigation, not an inactivity finding. For [daily Stats](applications.md#gong-daily-call-activity), compare daily activity with the company time zone, including a daylight saving transition. Check a listener, a reviewer, a user who only received feedback, an omitted user and an incomplete reporting day. Confirm that neither roster IDs nor emails are in requests and that the only endpoint is the daily Stats query. Check coaching and non-call usage separately.

For Claude, confirm the actual contract and whether the Team Premium to Standard transition is available. Do not infer it from an Enterprise seat name. For [single-tier Enterprise](applications.md#claude-enterprise-activity), compare the complete paid roster, pending invitations and purchased allocation independently. In an authorized pilot, confirm that a `read:analytics`-only key returns the correct `anthropic-organization-id` on every page. Compare the reader with an independent 180-day capture. Check a missing page, a changed organization, an unavailable last-activity field, an explicit null and a person whose only recent work is outside Analytics. Verify coverage and reporting lag. There must be no change proposal or price.

For bundled services and separate add-ons, test a recently used service and a retained add-on. Neither base should be counted as reclaimable, even if the add-on has its own proposal.

For [Semrush One](applications.md#semrush-one-seats), compare User Management with the purchased extra slots and one included owner. Try a missing owner, a pending invitation and a tool add-on counted as another seat. Check that a recent login alone, incomplete coverage or separately licensed access cannot establish inactivity. Never include actual queries or domains.

For [Marketo Engage](applications.md#marketo-engage-users), confirm the instance's standard allowance, purchased packs and total users independently. Include an API-only integration with no logins. Change its API-only flag, omit an admin and try a different instance in the saved report. Each mismatch must stop the import. Check 25 and 26 users against one additional pack: only the first population leaves a whole pack unused. Verify incomplete Audit Trail coverage cannot establish inactivity.

For [Greenhouse Recruiting](applications.md#greenhouse-recruiting-users), verify the Site Admin roster against both active Harvest listings. Omit a service account or change an agency or admin flag and expect rejection. Check a confidential job coverage gap, an active interviewer and a login without dated work. None should count as inactive or yield a savings estimate.

For [Lever](applications.md#lever-users-and-sign-ins), compare the whole active roster against Settings > Users, including custom roles and approvers. Run `lever-users` without Audit Events. A missing login must stay unknown; a different protected role must stop import. For `lever-activity`, verify add-on access and complete UTC coverage. A failed login or incorrect success count must stop import. Neither format accepts the other's report. Check that a panel timestamp or a recent login alone cannot establish inactivity.

For [Datadog Incident Response](applications.md#datadog-incident-response), reconcile the bundle tab against every saved Seats page. Change a protected user's assignment date and break a cursor link; either must stop import. Confirm a quiet on-call responder stays protected and neither missing channel coverage nor a missing date establishes inactivity. Do not use On-Call actions to test access.

## Check local inputs

Use a private directory, a complete People CSV and its actual UTC export date. These commands don't read credentials or contact any service:

```sh
seatwise doctor
seatwise doctor people.csv --as-of YYYY-MM-DD
seatwise --directory directory.csv doctor people.csv --as-of YYYY-MM-DD
seatwise --directory directory.csv audit people.csv --as-of YYYY-MM-DD --show summary
```

The directory is optional unless your policy or evidence needs it. If using an [Activity Logs extract](reports.md#supplemental-activity-logs), add `--activity files.activity.json` alongside `--directory` on the dated check and audit. The extract must match the configured organization and end on the export date. SCIM inventory and Activity Logs don't replace the People CSV. Missing events never prove inactivity.

`doctor` reports local configuration and import errors, missing mappings, enabled change directions, the batch limit and aggregate directory coverage. It can't check permissions. A missing discovery mapping, incomplete coverage or an old export is advisory, not a failed import. A successful exit doesn't make anyone eligible. The date check uses the declared date, not file metadata. Monthly review, scheduling, saved plans and approval require today or yesterday UTC. Use `audit` for historical exports.

Before connecting:

- Confirm the [Figma plan](first-audit.md#plan-requirements) independently. Professional lacks the People export. Organization can audit; provisioning alone doesn't confer seat management. Only commercial Enterprise is supported for live provider commands. Never point Government or Education credentials at these endpoints.
- Compare totals with the Figma admin view. Resolve quarantines, unfamiliar activity columns and unexpected gaps. For [organizational policies](first-audit.md#trusted-directory-evidence), check group and department coverage on the export day. Confirm verified email and native Figma ID independently when SCIM omits `verified`. Never manufacture a binding from SCIM itself.
- Identify **one owner per person**. Check upstream automation and access dependencies with the administrator. For [hybrid](approvals.md#hybrid-ownership), all owners share one downstream tenant, assignments are explicit and disjoint, and unassigned people are report-only.
- Review the [billing model](reports.md#estimate-billing-impact) against the contract. A released prepaid seat is reusable capacity, not an immediate refund.

For [scheduled Figma continuity](applications.md#check-figma-assignment-continuity), verify the numeric tenant and directory independently. On synthetic inputs, substitute an excluded guest's native ID while keeping the same address, seat and export counts. The reviewed pin must block both preflight and scheduled reporting. Refresh just the activity and UTC day across all exports and confirm the original pin still matches.

## Choose a pilot

Get explicit authorization for a separate test tenant, fictional identities, dedicated groups, the expected result and a recovery owner. Do not use production accounts, shared groups or production tokens. Keep all exports, settings, tokens and execution files out of CI and public issues. **Figma [GET Users](https://developers.figma.com/docs/rest-api/scim-endpoints/#get-users-endpoint) can bind accounts to SCIM even during a preview.** If this is unacceptable, stop at the offline checks.

| Integration | Confirm before the first live read | Required observation |
|---|---|---|
| [Figma Direct](figma-direct.md) | SAML tenant ID, authorized SCIM provisioning token, no upstream seat control. Start with an empty allowlist. | A reviewed native ID, no upstream `externalId`, exactly one seat role and explicit non-admin status. |
| [Okta](okta.md) | Scoped app, group, role and user reads. Four static, dedicated app assignments with Full above Dev above Collab above View. | The synchronized app user links to the Figma ID. The higher-priority seat wins during overlap and View grants access on its own. |
| [Microsoft Entra ID](entra.md) | Commercial Graph directory and synchronization reads. Four dedicated cloud security groups and matching app roles; assigned-only provisioning. | Figma `externalId` matches the Entra object ID. Both memberships and grants coexist during overlap. Figma shows one unambiguous seat. |
| [Other directories and custom SDK](providers.md) | Directory-specific read permissions or a fresh local inventory, the four mapped IDs and a separate SCIM credential for preview. | Compare known, conflicting, inactive and unmapped assignments. Stop at comparison: these APIs don't establish safe removal or continued access. |

Use the provider guide for exact permissions. Store short-lived credentials through the hidden prompts only. Use `figma inventory` or the directory's `groups` command to confirm the intended instance and review immutable IDs. Use a separate Figma SCIM credential for IdP verification. Never rotate a working provisioning token just to test Seatwise. If a read is denied or incomplete, stop and check the scopes and assignment boundaries. Don't infer an empty roster.

## Exercise the safeguards

1. **Start with dry run.** Set `[safety]` to `dry_run = true` and `max_changes_per_run = 1`. Keep administrator protection on. In `[policies]`, enable only the change direction under evaluation. Check the original seat, sign-in, organization membership and admin status independently. Use a fresh export containing a known eligible transition, not a modified production file.
2. **Preview one owner.** Follow [the plan workflow](approvals.md#save-a-live-review-plan) with the same directory and optional activity evidence throughout. Compare all roster counts and the expected target. Check that protected people, admins, guests, missing evidence, mismatched IDs and unassigned hybrid users cannot be selected. Conflicting ownership must fail configuration validation. Unexpected mappings, inherited or dynamic groups and competing assignments are reasons to stop, not to switch to Direct.
3. **Test cancellation.** Only with authorization for a write-capable pilot, grant narrowly scoped assignment access and turn dry run off for the approved window. Use a new snapshot path and the original plan. Cancel at confirmation. Confirm no assignment changed and no execution files were created. Re-enable dry run. A changed policy, export or eligible assignment requires a new preview.
4. **Approve one known move.** In a separate authorized attempt, follow [terminal approval](approvals.md#approve-a-batch). Check the selected identity, target and cost, then type `APPLY 1` only if all agree. Restore dry run immediately afterward, even on failure. Inspect the snapshot and receipt. For IdPs, check destination assignment before source removal and destination-only membership afterward. Check the effective Figma seat independently; a successful API response isn't enough.
5. **Check continuity and recovery.** For a View pilot confirm the account still signs in, remains in the organization and has unchanged admin status. Never remove the last assignment. A delayed sync, interruption or uncertain write requires [read-only verification](approvals.md#recheck-a-snapshot), not another apply. Compare provisioning logs and both memberships before resolving partial state. Exercise interruption and failure paths with synthetic tests rather than disrupting a live write.

Record the build revision, integration, expected and observed outcomes, blocked cases and any pending synchronization in an authorized private location. Retain separate digests at review, execution and observation. Use [`check-receipt --observed`](approvals.md#compare-independent-figma-exports) with independently collected People exports and dated directory bindings to check the approved move and everyone outside the selection. Investigate missing IDs, unexpected joins or changed roles even if the batch completed. Still verify sign-in and upstream grants separately. Mark unobserved cases as untested. Don't attach logs or employee data to public reports. Forget each local credential, including separate `--figma` entries, and revoke temporary grants at the issuer. Keep only the artifacts required by your retention policy.

For Okta and Entra pilots, archive [independent assignment observations](approvals.md#check-independent-okta-or-entra-assignments) for every previewed user, including exclusions. Rehearse an overlap or wrong role with synthetic files. Expect exit 3 even if the observed Figma seats all match.

If retention allows, [reproduce the original decisions](approvals.md#reproduce-original-audit-decisions) with the archived policy, People CSV and any original directory and activity inputs. Verify that restoring dry run preserves the comparison but substituting the next export stops it. A matching decision does not confirm that a provider applied it.

To review all layers together, [check one pilot move](approvals.md#check-a-single-pilot-move) with **34**, then **7**, or `check-receipt --pilot PROVIDER:FROM:TO`. Compare against the intended case and independently retained pins. A skipped move, wider change limit, disabled admin protection or permission to make changes in both directions requires review even if the final seat matches. Record the separate administrator checks regardless of the exit code. If any required file cannot be retained, mark the combined check untested rather than substituting a partial replay.

## Optional automation and sharing

For a stable subscription, [save a reviewed roster](applications.md#save-a-reviewed-roster) in a disposable workspace. Substitute one protected user ID without changing the number of rows. Without passing any roster flags, verify that delivery leaves the slot open. Put the changed file in the test inbox independently: `app check --all` must block and the scheduled audit must save nothing. Restore the reviewed roster before proceeding.

Run a [scheduled audit](reports.md#schedule-an-offline-audit) on a private, completed delivery. Confirm the fresh summary matches the expected population. A well-formed CSV alone can't reveal a missing final row. Check trusted counts or assignment pins before delivery and again before scheduling. The audit never sends a notification. Inspect `seatwise notify send --report reports/summary.json --preview` before authorizing any delivery to a test receiver. Use a dedicated webhook credential, not a Figma token. Review small-population counts for sensitivity.

For [self-hosting](reports.md#private-history-and-dashboard), publish only the generated HTML behind authenticated HTTPS, never the working directory. Check that no individual details are present and financials appear only if explicitly requested. A successful pilot isn't release approval; use the separate [maintainer checklist](releasing.md).
