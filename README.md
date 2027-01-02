# Seatwise

Seatwise audits application licenses locally from the command line. It explains which licenses to keep, which to change and which need human review. Add contract terms to estimate costs and reusable capacity.

**Start offline.** No account, API token or network connection is needed to audit a file. Seatwise doesn't upload your CSV or reports and has no telemetry.

> [!IMPORTANT]
> **1.0.0-dev is not a stable release.** For published builds, see the [0.2.0 guide](https://github.com/callmesukhi/seatwise/blob/v0.2.0/README.md) or [0.1.0 guide](https://github.com/callmesukhi/seatwise/blob/v0.1.0/README.md). All live integrations are experimental and opt-in. The new readers have been exercised with synthetic responses, not certified against live tenants.

**Try `seatwise demo`** or choose **32** at first launch. The [built-in example](docs/first-audit.md#try-the-demo) shows why downgrading two seats can save less than downgrading one. It needs no files or credentials.

Run `seatwise home` to create or reopen [Seatwise Workspace](docs/install.md#open-your-home-workspace) in your home folder. Confirm the location before continuing. For a different organization, run `seatwise` in its own trusted private directory instead.

Choose **0** to compare plans offline or **1** to connect an application. Search by name, key or category and pick a number. At the subscription prompt, type `?2` to preview the second plan without selecting it. For scripts, [inspect an exact edition](docs/applications.md#compare-plans-before-setup) with `seatwise app plans zoom --plan pro-workplace --json`.

To [find plans by capability](docs/applications.md#find-plans-by-capability), type `:filters` at the application search prompt. For example, `seatwise app catalog --with reader,downgrade` lists editions with both an optional activity reader and a named downgrade to review.

Press **?** at home for all tasks, or search with `?renewal savings`, `?verify csv` or `?okta drift`. Enter a matching task number to start. Type `:list` for saved profiles or `:setup` to [plan collection across subscriptions](docs/applications.md#plan-collection-before-an-audit) before the first inventory arrives. For scripts, use `seatwise app list --json`. With inventories configured, type `:refresh` to update the overview from local files.

Choose **2** to [find a saved subscription](docs/applications.md#find-a-saved-subscription). Type `?figma` to filter, then enter a displayed number or profile key. If you haven't saved an inventory, use a one-time CSV and UTC export date or press Enter to return home.

Before a scheduled audit, use `:days` or `seatwise app list --scheduled` to [match readers and file formats to UTC dates](docs/applications.md#plan-scheduled-collection). This reads settings only.

**Already have a named-seat CSV?** Choose `custom` and type `:csv` at the last-use prompt. [Pick columns by number](docs/applications.md#map-an-existing-csv), distinguish premium features from included services, and preview how your inactivity windows and contract affect the audit before saving.

**Connecting another Figma subscription?** Choose **1**, select Figma and give it a distinct profile key. Type `:file` to choose an existing policy or `:new` to [create a separate one](docs/first-audit.md#guided-setup). Review the policy and local audit totals before saving.

For scripts, `seatwise app add figma --name design --config seatwise.toml` registers an existing policy. Run `seatwise audit --app design people.csv --as-of YYYY-MM-DD` with your People CSV and its UTC export date. Each profile in `seatwise.d/` uses paths relative to the working directory. Supply `--csv FILE --as-of YYYY-MM-DD` or `--inbox DIR` when adding a profile to save a default source. Override both the CSV and its date together. Existing Figma commands continue to work without profiles.

Use `seatwise app edit design` setting **3** to [require a verified Figma directory and optional file activity](docs/applications.md#save-figma-evidence). Single and portfolio audits then use the same evidence, including scheduled runs. Choose **4** to [add or replace Figma pricing](docs/applications.md#update-a-subscription) in a dedicated local policy.

**Comparing contract offers?** Choose **37** to copy saved prices into a private template and [compare the full invoice](docs/applications.md#compare-contract-offers) without changing settings. `seatwise contracts compare PROFILE --terms new.offer.toml` models all proposals. Add `--unchanged` to keep every assignment, or use **37**, option **5** to model only accepted decisions from a fresh workspace review. Use **17** to edit [shared terms](docs/applications.md#shared-commercial-agreements) or **18** to see what moving subscriptions or splitting an invoice would cost.

## Choose an application

| Evidence path | Applications |
|---|---|
| Native People CSV, optional supplemental activity | Figma |
| [Named users, overlapping product profiles and API allocations](docs/applications.md#adobe-creative-cloud) | Adobe Creative Cloud Pro for teams and Enterprise named-user bundles (review only) |
| [Counted paid organization users](docs/applications.md#canva-enterprise) and offline Admin API activity and sign-in dates | Canva Enterprise (review only) |
| [Paid Suite assignments](docs/applications.md#lucidchart-and-lucidspark) and optional offline license reconciliation | Lucidchart and Lucidspark on Lucid Suite Enterprise (review only) |
| Mapped inventory with optional read-only API enrichment | GitLab.com, [Miro Enterprise](docs/applications.md#miro-enterprise) |
| [On-call duties and qualifying incident actions](docs/applications.md#datadog-incident-response), optional offline Seats v2 reconciliation | Datadog Incident Response bundle (review only, no peak billing estimate) |
| Organization member activity from offline JSON or an optional API, including reads without posts | [Slack Enterprise+](docs/applications.md#slack-enterprise-member-activity) (review only) |
| Mapped paid roles, offline billing flags and optional access logs | [Slack self-service Fair Billing](docs/applications.md#slack-fair-billing) (review only). Other Slack profiles retain custom rules. |
| Mapped core seats, independent non-call use and optional [daily call stats](docs/applications.md#gong-daily-call-activity) | [Gong Foundation](docs/applications.md#gong-foundation-seats) (review only). Other Gong profiles use operator-defined rules. |
| [Paid edition reconciliation](docs/applications.md#google-workspace-editions) with local Licensing pages and saved Directory users or [opt-in lookups by ID](docs/applications.md#complete-a-workspace-edition-with-directory-lookups), optional [Gmail, Drive and Meet activity](docs/applications.md#add-google-workspace-service-events) and [multiple editions per customer](docs/applications.md#combine-editions-for-one-google-customer), or mapped inventory with optional bulk Directory reads | Google Workspace Business and Enterprise Starter, Standard and Plus (native edition audits are review only) |
| [Counted Workplace licenses](docs/applications.md#zoom-workplace-licenses), Meetings Basic eligibility and optional [host report intervals](docs/applications.md#zoom-host-reports) | Zoom Pro, Business and Enterprise (manual proposals only). Existing custom profiles remain available. |
| Offline [license inventory CSV](docs/applications.md#github-enterprise-cloud-licenses) plus independent dated work | GitHub Enterprise Cloud on GitHub.com (personal or managed accounts, review only) |
| Offline [organization activity report](docs/applications.md#github-copilot-organization-activity) or optional seats API | GitHub Copilot Business and Enterprise (90-day retention) |
| [Counted suite assignments](docs/applications.md#microsoft-365-suite-licenses) from offline JSON or an [optional Graph inventory read](docs/applications.md#collect-microsoft-365-license-assignments), optional [activity CSV](docs/applications.md#join-microsoft-365-service-activity) and independent use of other workloads | Microsoft 365 SPE_E3 and SPE_E5 (review only) |
| Mapped roster with offline [Graph usage CSV](docs/applications.md#offline-microsoft-graph-reports) | Other Microsoft 365 profiles, Microsoft Teams |
| Offline Graph CSV import or optional read-only Graph enrichment | Microsoft 365 Copilot (licensed add-on only) |
| Offline [workspace user report](docs/applications.md#chatgpt-workspace-analytics) plus independent activity | ChatGPT Enterprise and Edu (standard ChatGPT seats) |
| Offline [user activity CSV](docs/applications.md#notion-member-activity) plus independent activity | Notion Enterprise (Admin API analytics beta) |
| Offline [directory user export](docs/applications.md#atlassian-cloud-directory) plus independent activity | Jira Cloud and Confluence Cloud (one product and site at a time) |
| Offline [User Details report](docs/applications.md#box-managed-accounts) plus independent activity | Box Business and above (managed users, review only) |
| [Active User CSV or optional REST query](docs/applications.md#salesforce-base-licenses) plus independent CRM activity | Salesforce base licenses (review only) |
| [Unlocked users](docs/applications.md#outreach-unlocked-seats) from offline JSON or an optional read-only API, plus independent work | Outreach (review only) |
| Mapped [paid package seats](docs/applications.md#salesloft-package-seats), registration, login and human work | Salesloft Advanced and Premier (review only) |
| [Full paid seats](docs/applications.md#apollo-organization) and optional offline identity checks, excluding free Billing and Seat Managers | Apollo Organization (review only) |
| [Activated sales licenses](docs/applications.md#linkedin-sales-navigator), optional Admin Center CSV and independent work | LinkedIn Sales Navigator Advanced and Advanced Plus (review only) |
| [Show Many Users](docs/applications.md#zendesk-agent-seats) from saved JSON or optional OAuth reads by ID, plus independent agent work | Zendesk Suite and Support (paid agent review only) |
| [Accepted Full seats](docs/applications.md#intercom-full-seats), independent work and optional offline teammate and login JSON | Intercom Essential, Advanced and Expert (review only; Lite counted separately) |
| Mapped [full-time support agents](docs/applications.md#freshdesk-full-time-agents), replies, notes and other work | Freshdesk Growth, Pro and Enterprise (review only, no day passes) |
| [Group allocations and fulfillment work](docs/applications.md#servicenow-itsm-fulfiller-users) compared with purchased subscriptions | ServiceNow ITSM Fulfiller Users (review only) |
| Mapped [paid workspace members](docs/applications.md#linear-workspace-members), including paid guests | Linear Basic, Business and Enterprise (review only) |
| [Accepted organization members](docs/applications.md#asana-organization-seats), successful logins and independent work | Asana paid organizations (optional redacted audit log import for qualifying Enterprise plans, review only) |
| [Workspace member activity](docs/applications.md#clickup-workspace-members), independent work and seat counts | ClickUp Enterprise (mapped, offline JSON or optional API) and Max (mapped only), no pricing or changes |
| [Account activity and board work](docs/applications.md#monday-work-management) with optional GraphQL enrichment | monday.com Work Management (single paid product, guest-seat reconciliation, review only) |
| Mapped [active users and pending invitations](docs/applications.md#calendly-organization-seats), bookings and scheduling work | Calendly paid organizations (review only) |
| [Assigned product licenses](docs/applications.md#docker-product-licenses) with independent activity and optional Business Desktop Insights CSV | Docker Team and Business (review only, no seat pricing) |
| [Named licenses](docs/applications.md#jetbrains-named-licenses), independent IDE work and optional redacted JetBrains Account JSON | IntelliJ IDEA Ultimate commercial subscriptions (review only) |
| [Concurrent IDE use](docs/applications.md#jetbrains-license-vault-cloud) from a usage statistics CSV | JetBrains standalone License Vault Cloud (aggregate usage only, not named assignments or savings) |
| [Paid team roles](docs/applications.md#postman-team-seats) and independent team work | Postman Team and Enterprise (optional offline Enterprise Active users JSON, review only) |
| [Paid team seats](docs/applications.md#cursor-team-seats) with independent paid work and optional Enterprise daily usage JSON | Cursor legacy Teams, Teams on The X Subscription and Enterprise (review only) |
| [Workspace permissions or organization Editors](docs/applications.md#airtable-paid-collaborators) and independent paid work | Airtable Team, Business and Enterprise Scale (optional offline Enterprise Scale JSON, review only) |
| Offline [Gemini Workspace events](docs/applications.md#gemini-in-workspace) plus independent activity | Google AI Expanded Access (paid add-on review only) |
| Offline [Control Hub user management CSV](docs/applications.md#webex-suite) plus independent paid-feature activity | Webex Suite (one site, review only) |
| Offline [Seat type report](docs/applications.md#smartsheet-paid-members) with general and paid use | Smartsheet paid Members (current seat model, review only) |
| Mapped [current seats](docs/applications.md#hubspot-seats), activity and View-Only eligibility | HubSpot Starter, Professional and Enterprise (manual proposals only) |
| [Full and Limited Members](docs/applications.md#mural-tiered-members), company activity and platform fee | Mural Enterprise with confirmed tiered pricing (manual proposals only) |
| Mapped [direct users and account work](docs/applications.md#mailchimp-marketing-seats) | Mailchimp Marketing Free, Essentials, Standard and Premium (review only, no per-seat savings) |
| [Included owner and additional seats](docs/applications.md#semrush-one-seats), sign-ins and human work | Semrush One Starter, Pro+ and Advanced (review only) |
| [Marketing Users and additional packs](docs/applications.md#marketo-engage-users), optional offline identity and API-only checks | Adobe Marketo Engage standard Select, Prime and Ultimate (review only) |
| [Recruiting permissions and human work](docs/applications.md#greenhouse-recruiting-users), optional offline Harvest v3 user checks | Greenhouse Recruiting Core, Plus and Pro (review only) |
| [Active users and roles](docs/applications.md#lever-users-and-sign-ins) with or without Audit Events sign-ins, plus independent recruiting work | Lever Basic, LeverTRM and LeverTRM for Enterprise (review only) |
| [Activated Searcher permissions](docs/applications.md#linkedin-recruiter-searchers), visits and paid search work | LinkedIn Recruiter without Hiring Assistant (review only) |
| [User Activity CSV and separate account work](docs/applications.md#docusign-esignature-senders) | Docusign eSignature Standard and Business Pro (sender review only; Viewers still use seats) |
| [Team and Adoption Reports](docs/applications.md#1password-business) mapped to members and guests | 1Password Business (review only) |
| [Enrolled users, reservations and available licenses](docs/applications.md#lastpass-company-licenses) | LastPass Teams, Business and Business Max (review only) |
| [Counted team roster](docs/applications.md#dropbox-team-licenses) and mapped activity | Dropbox team plans (review only) |
| Mapped [Usage Insights](docs/applications.md#zoominfo-usage-insights) login and activity dates | ZoomInfo (review only) |
| [Enterprise Analytics](docs/applications.md#claude-enterprise-activity) from saved pages or an optional 180-day reader, plus a counted seat roster | Claude single-tier Enterprise (review only); mapped CSV for Team and other Enterprise plans |
| [Compare aggregate contract quantities](docs/applications.md#compare-contract-quantities) without user profiles or savings estimates | CrowdStrike Falcon and Jamf devices, Workday employee counts and Flex Credits |
| Operator-supplied named-seat evidence and rules | Custom applications |

**Device, workforce or credit contracts:** choose **1** and the product, then `:new` to save terms and `:template` to prepare a statement. [Compare several contracts](docs/applications.md#compare-several-contracts-together) with **36** or `seatwise contracts capacity`. Use [two dates](docs/applications.md#compare-two-statement-dates) to see changes in device or employee counts and additional credit consumption. Each purchase keeps its own units and term.

**Mapped applications never change access.** Choose what counts as use and who controls the assignment, then configure license rules, prices, minimums, caps and renewal dates. [Application workspaces](docs/applications.md) explains how to normalize exports, evaluate evidence and prepare a manual handoff. A catalog entry does not guarantee API access or mean Seatwise parses that vendor's raw export.

For a [directory group downgrade](docs/applications.md#verify-a-directory-group-downgrade), use **27** then **9** to save the original groups, **13** to recheck both systems before sharing one person's routing, and **11-12** to verify and replay the outcome. If both groups may safely coexist, **16** [checks the destination seat during overlap](docs/applications.md#check-a-directory-group-overlap). A Basic seat still fails final verification if the directory grants Pro.

For a [direct IdP assignment](docs/applications.md#verify-a-direct-idp-downgrade), **27** then **18-19** saves and rechecks the original personal grants before administrator review. Verify with **11** and replay with **20**. This requires the same grant ID before and after an in-place downgrade. Seatwise makes no directory changes.

```sh
seatwise app plans slack
seatwise app catalog slack --plan business-plus
seatwise app check sales
seatwise app check --all
seatwise audit --app sales --export reviewed.json --report-details records
seatwise audit --all --show follow-ups
seatwise audit --all --export portfolio.json
seatwise report --all --by-application
seatwise report --all --by-application --export applications.html
seatwise report --all --export overview.html
seatwise contracts list --export terms.json
seatwise renewals --within 90
seatwise renewals --export renewals.ics
seatwise renewals --scheduled --export deadlines.json
```

Choose **33** or run [`report --all --by-application`](docs/applications.md#compare-applications) to combine workspaces by product. It keeps currencies separate and shows shared invoices without guessing each product's share. For a private dashboard without local names, choose **7** then `:apps` for current figures or **8** then `:html` for [saved audits](docs/applications.md#compare-portfolio-runs). The ordinary `overview.html` includes subscription details.

To see the cost of just the changes you selected, use `review --all --preview --by-application` with your selection or [returned decision sheet](docs/applications.md#record-external-review-decisions). Add `--dashboard selection.html` for a private forecast. In **24**, enter `:apps` for the terminal or `:html` to save the forecast. Pending and declined assignments stay on the bill.

Compare [plan capabilities](docs/applications.md#compare-plans-before-setup) offline with `app plans KEY`, or enter `?` at the setup subscription prompt. **Dates** shows what a report or API supplies and what you need to collect separately. The commands after the catalog search assume a configured `sales` profile and saved inputs. Before collecting data, use [`seatwise app check sales`](docs/applications.md#choose-a-source-for-a-saved-profile) to see which fields, activity dates and reporting periods fit that profile. `seatwise app roster sales --out roster.csv` creates an empty mapped CSV with those headers. For a credential-free example, try the [five-assignment sample](docs/applications.md#first-mapped-audit).

If your organization collects usage separately, [compare collector formats](docs/applications.md#compare-collector-formats) with `seatwise app collector-formats` before setup. For a configured profile, [export the private tier mapping](docs/applications.md#bind-activity-to-the-tier-mapping) with `seatwise app check sales --collector-spec spec.json`. Use `--format signals-v2` on both `app template` and `app import` to catch changed activity definitions, even when the CSV headers stay the same. [Compare v1 and v2 outputs](docs/applications.md#check-a-collector-upgrade) before switching. [Existing `signals-v1` files](docs/applications.md#external-activity-collectors) still work unless you [require a reviewed mapping](docs/applications.md#require-a-reviewed-mapping) for the subscription.

The collector can [check your request](docs/applications.md#check-a-collector-request) before gathering any dates with `app check-collector --request-only`, then [check the completed report](docs/applications.md#check-a-collector-response) with `--report FILE` instead. Neither needs your workspace. As the owner, use `app import --check-only` to check the join against your original roster, `--audit` for totals with ownership checks and pricing, `--out FILE` to save a private CSV, or `--deliver` to send it straight to the profile's inbox. The [custom connector example](docs/applications.md#check-a-custom-connector) shows how a shared group blocks a downgrade.

[Verify a saved import](docs/applications.md#verify-a-saved-import) by repeating the import with `--verify FILE` or entering `:verify` in task **13**. Seatwise rebuilds the CSV offline and checks every byte without overwriting the file.

**Just need totals?** Enter `:audit` at the output prompt in task **13**. [File imports](docs/applications.md#external-activity-collectors) stay offline. [`app fetch --audit`](docs/applications.md#explicit-read-only-activity-enrichment-experimental) reads the vendor API with your saved credential. Both skip saving the joined CSV and leave your default inventory unchanged.

**Setting up portfolio audits?** Choose [**`:use`**](docs/applications.md#save-the-first-inventory) at the one-time path prompt in **2** to copy a Figma People export or completed mapped CSV, or at the output prompt in **13** after an import or activity read. Review the totals and date. Enter declines the save. If you confirm, **3** can use the private snapshot immediately. This never replaces a saved CSV or inbox.

Before switching readers, [compare two saved `app fetch` outputs](docs/applications.md#compare-saved-reader-output) offline with **31** or `app compare-connector PROFILE --format api`. A changed activity date or protection flag can leave audit totals unchanged. For Claude single-tier Enterprise, ClickUp Enterprise, Outreach, Salesforce, Slack Enterprise+, GitHub Copilot, Google Workspace and Zendesk, you can also [check one saved read against a vendor report](docs/applications.md#compare-a-vendor-report-with-a-saved-reader) with `--format native-to-api`.

Matching files can both lack activity dates. Check the [date counts](docs/applications.md#distinguish-agreement-from-missing-dates) in the terminal or use `--json --reader-coverage` for either comparison.

Use a [reference pin](docs/applications.md#pin-a-connector-reference) to evaluate a replacement connector. To [reproduce the exact exports and findings](docs/applications.md#reproduce-a-reviewed-comparison), choose **31** and `:freeze`, then `:replay` with the separately retained comparison pin.

For repeat comparisons, [pin the reviewed reference](docs/applications.md#pin-a-connector-reference) with `--show-reference-pin`, then require it with `--expect-reference-pin SHA256`. This catches changes to the common roster or policy even when both outputs still match.

To [stop conflicting data before use](docs/applications.md#require-a-report-during-collection), add `--require-report FILE --period DAYS` to `app fetch` for those sources. Start with `--check-only` to validate both files offline.

For recurring audits, type `:inbox` at the inventory prompt. Each profile needs its own private folder. [Preview a delivery](docs/applications.md#deliver-an-inventory) with **29** or `seatwise app deliver sales --csv joined.csv --as-of YYYY-MM-DD --check-only`. For stable rosters, [check counts and assignments](docs/applications.md#check-the-population-before-delivery) with `--expect-counts-from approved.json` and `--expect-roster-pin SHA256` before taking the day's slot. Keep those checks and replace `--check-only` with `--expect-delivery-pin SHA256` using the delivery pin from the preview. Stop on delivery failure, then check all inputs with **28** before scheduling.

To skip the intermediate CSV, use those count and roster checks with `app import` or `app fetch`. Start offline with `--check-only`, then repeat the checks with `--deliver`. Only the latter contacts the vendor for `app fetch`. In **13**, choose `:both` instead of `:deliver` to check both references.

To [require the same assignments on every delivery and scheduled audit](docs/applications.md#save-a-reviewed-roster), run `seatwise app check --all --show-roster-pin sales` with fresh inventories. Independently verify the complete roster, then save its private pin with `seatwise app edit sales`, setting **21**. A replacement user blocks the run even if the headcount stays the same.

For [daily assignment evidence](docs/applications.md#keep-assignments-by-inventory-date), use `--grant-inbox DIR` or enter `:inbox` at the assignment prompt. Prepare `DIR/YYYY-MM-DD/` before delivering that day's inventory. Yesterday's audit keeps using yesterday's files.

If one vendor reports today and another reports yesterday, [set each profile's required UTC day](docs/applications.md#require-a-different-day-per-profile) with `app edit` setting **17**. Otherwise either day qualifies, so yesterday's file could hide a missed refresh.

To catch changed inactivity rules or prices while allowing fresh activity, [pin the reviewed settings](docs/applications.md#check-scheduled-settings) with `seatwise app check --all --show-settings-pin`. Pass the saved digest to scheduled audits with `--expect-settings-pin SHA256`.

To [review proposals](docs/applications.md#review-proposals-without-activity-dates) without emails or individual activity dates, choose **14** or use `--show proposals`. Save the same level of detail with `--report-details proposals`. To [investigate manual reviews](docs/applications.md#investigate-manual-reviews), choose **23** or use `--show follow-ups`. These findings are not selectable.

For an external review across mapped applications, choose **24** or use [`review --decision-template`](docs/applications.md#record-external-review-decisions). Reviewers can run `seatwise decide pending.decisions.json` (**25**) without the roster or a configured workspace. Use `review --decisions` with the returned file to forecast accepted changes. Add [`--hold-figma`](docs/applications.md#keep-figma-in-an-external-forecast) to keep Figma costs in the forecast without sharing Figma proposals. Decisions don't authorize changes. Figma keeps its separate approval path.

For [separate teams](docs/applications.md#review-separate-subscriptions-privately), use **26** or `--for-profile` to share only one subscription's proposals. [Check a reply offline](docs/applications.md#check-a-reply-without-the-workspace) with **25** then `:check`, or `decide --check-against`. Use `--collect-decisions` to combine independently checked replies. Missing replies stay pending.

For assignment data from a directory, application or script, run [`seatwise app grant-formats`](docs/applications.md#assignment-connector-files). It lists the CSV columns and can create blank files before you configure any profiles. Connector authors can [check an export](docs/applications.md#check-an-assignment-export-before-sharing-it) with `app check-grants` or **21** then `:check`. Use [`--reference`](docs/applications.md#compare-assignment-exports-without-a-roster) or `:compare` for the same day. For [changes between daily CSVs](docs/applications.md#diagnose-changes-between-grant-deliveries), add `--reference-as-of` and `--reference-count` or choose `:history`. With the roster, [compare connector outputs](docs/applications.md#compare-connector-outputs) using **31** or `seatwise app compare-connector`.

For Entra or Okta JSON, [compare independent provider reports](docs/applications.md#compare-independent-provider-reports) with `app compare-provider` or **21** then `:provider`. A replaced Entra group assignment or changed Okta priority can leave membership CSVs unchanged. Use the same frozen input and independently retained map and reference digests.

To [investigate a blocked schedule](docs/applications.md#diagnose-changes-between-provider-deliveries), use `--as-of` for the reviewed report and `--candidate-as-of` for the later delivery, or **21** then `:drift`. The breakdown shows which assignment fields changed without printing identities or replacing the reviewed pin.

If a provisioning workflow manages access, [match grants by application account and user ID](docs/applications.md#middleware-reviews-with-stable-identities). Save one private request with `review --middleware` or [build it from the team's decisions](docs/applications.md#prepare-a-workflow-request-from-decisions) with **24**, then `:middleware`. [Compare the simulation](docs/applications.md#compare-a-middleware-dry-run) with `verify --dry-run`. Use **27**, then **5** to [check it against those decisions and save the original assignments](docs/applications.md#check-a-simulation-against-external-decisions). None of these commands queues a request.

Use **35** or [`seatwise app submit`](docs/applications.md#submit-a-request-to-local-middleware) to preview **one** access-preserving change. Only explicit terminal confirmation can queue it in a trusted local directory. The receiver can [check the request, current grants and effective application access](docs/applications.md#check-a-received-request) offline with `seatwise app check-submission`. It must independently approve and perform any change. Use **27**, then **8** to check the exact workflow rule and the resulting application access.

Workflow owners can integrate an [experimental Rust receiver](docs/applications.md#run-a-trusted-workflow-receiver) with their own approval service and conditional assignment operation. The CLI never runs it. Use **27**, then **23** to [replay a completed receiver journal](docs/applications.md#replay-a-completed-receiver-journal) offline, including unchanged grants and protected users.

For subscriptions with [bundles and add-ons](docs/applications.md#bundles-and-add-ons), check use of every included service. [Link a separate add-on roster](docs/applications.md#protect-a-base-in-another-profile) to protect the base license even when auditing just the base subscription.

Choose **5** or run `seatwise contracts list` to [check saved terms](docs/applications.md#contracts-and-deadlines) before the first inventory arrives. See purchased quantities, missing tier rates and notice deadlines. To add a confirmed rate without replacing the contract, use `seatwise app edit PROFILE` and choose **5**. Use `contracts list --json` for scripts or `--export terms.json` for a new private file. The register contains local names and negotiated rates, not actual spend.

To [protect scheduled renewal alerts](docs/applications.md#protect-a-renewal-schedule), review all subscriptions and run `seatwise renewals --show-notice-pin`. Add `--expect-notice-pin SHA256` to your scheduled command with that value. A missing subscription, changed notice period or different lookahead now stops the report instead of silently dropping a deadline.

Model [seat minimums and caps](docs/applications.md#shared-seat-commitments) across tiers of one subscription. If several subscriptions share one invoice, run `seatwise contracts agreement suite` to [group them under one agreement](docs/applications.md#shared-commercial-agreements) and count its fee, spending floor and renewal once. [Combined seat commitments](docs/applications.md#quantity-commitments-across-subscriptions) account for shortfall fees without pooling access. Add `--members` to change the group or split it into separate invoices.

For standalone prepaid contracts, [estimate peak-seat overages](docs/applications.md#estimate-peak-seat-overages) from completed billing periods. Add `--terms peak.offer.toml` to `seatwise contracts true-up --app training --peaks peaks.csv` to compare the same peaks under an offer. A lower overage doesn't necessarily mean a lower total bill.

[Compare portfolio runs](docs/applications.md#compare-portfolio-runs) with **8** or `seatwise app history earlier.json later.json --json`. Changes in forecast costs are shown only for currencies with the same priced subscriptions.

Use `seatwise contracts outlook --from portfolio.json --within 90` to [group forecasts by notice deadline](docs/applications.md#plan-renewals-from-a-saved-audit). The window starts on the saved audit date. Overdue, later and undated contracts stay separate.

After reviewers respond, add `--preview --notice-within 90` to `review --all --from proposals.json --decisions reviewed.decisions.json` (**24**, then `:outlook`). This [recalculates renewals from today](docs/applications.md#plan-renewals-after-review) using only accepted changes, while keeping pending and declined seats on the bill.

To [compare accepted quantities](docs/applications.md#compare-accepted-quantities), use `--preview --quantities sample:pro` instead (**24**, then `:quantities`). See which count offers the largest reduction at renewal and which avoids a higher bill next month. Add `--feasible` (or choose `:feasible`) to rank only counts that fit the contract.

If two tiers compete for the same spare seat, [price them together](docs/applications.md#compare-competing-tiers) with `--quantities desk:pro,plus`. For [subscriptions sharing an invoice](docs/applications.md#compare-subscriptions-on-one-invoice), use `--quantities east:pro --quantities west:pro`. Seatwise keeps each subscription's stock separate without choosing people or changing decisions.

[Reconcile paid invoices](docs/applications.md#reconcile-paid-invoices) independently of projections. Use `contracts reconcile --invoices paid.csv --from-month 2025-01 --through-month 2025-03` to spot missing months and total confirmed savings by currency. Before regrouping subscriptions, [save the old billing scope](docs/applications.md#when-invoices-change) so earlier months still count the right invoices.

The [sample renewal forecast](docs/applications.md#contracts-and-deadlines) shows why the breakdown matters. Of the USD 378 annual opportunity, USD 270 comes from dropping unused capacity without changing anyone's license. The two proposed downgrades account for the other USD 108. Choose **Review proposals across profiles** or use [`review --preview`](docs/applications.md#manual-handoff-and-ownership) to compare selected changes across subscriptions. You can [include Figma in a forecast](docs/applications.md#preview-figma-alongside-mapped-proposals), but only mapped selections can become manual worklists.

Before manual work, [save the original assignments](docs/applications.md#save-original-assignments) with `seatwise snapshot` or option **27**. For external decisions, choose **27**, then **4**, to [check the whole bundle against the accepted selection](docs/applications.md#bind-a-snapshot-to-external-decisions). Keep the printed snapshot digest separately. You can then verify the worklist even after refreshing profiles, inventories or grant exports.

After separately approved manual work, use [`verify --template`](docs/applications.md#compare-the-outcome-of-manual-work) to list the entitlements to check. Fill the blank states from independent application exports, then use `verify --all` to compare every selected subscription. Add [`--whole-inventory`](docs/applications.md#check-users-outside-the-selection) to both commands to check every original assignment, including protected users outside the selection.

Keep the receipt digest separately when you verify an assignment snapshot. [Replay a past comparison](docs/applications.md#replay-a-historical-receipt) with `seatwise app replay` or **27** then **6** to check the original evidence without reopening the workspace. For a workflow-managed change, choose **27** then **7** to [check for rules that could restore the old license](docs/applications.md#check-independent-middleware-grants) even when the app shows the right seat.

For a directory downgrade, keep the **Group review SHA-256** from the pre-change check. Use **27** then **14** to [replay the handoff and both systems' outcomes](docs/applications.md#replay-checked-routing-and-outcomes) without exposing the member's IDs again. Use **17** with the separate **Group overlap SHA-256** to include the intermediate check.

If the original audit required Okta or Entra evidence, [check a fresh provider report before sharing routing](docs/applications.md#recheck-okta-or-entra-before-routing). Choose **27 > 21** for groups or **27 > 22** for direct assignments. Retain the **Provider handoff SHA-256** separately, along with the routing digest, reviewed map, before and after reports and their individual digests. [Replay all three sources](docs/applications.md#replay-independent-provider-reports) with **27 > 24** for groups or **27 > 25** for direct grants. Enter `:handoff` at the map prompt to require the exact pre-change files, even without the original workspace.

## Quick start

Check [GitHub Releases](https://github.com/callmesukhi/seatwise/releases) for prerelease downloads. To try one without Rust, [verify and extract the archive](docs/install.md#verify-a-prerelease-archive), then run the [sample audit](docs/first-audit.md#try-the-sample). Binaries are unsigned and not notarized.

From a [verified development archive](docs/install.md#install-the-verified-cli-for-your-user), double-click `install.command` on macOS or `install.cmd` on Windows, or run `./seatwise install --welcome` on Linux. Choose **1** for the demo, **2** for an existing folder or **3** to create or reopen `Seatwise Workspace` in your home folder. No `PATH` changes are needed. You can reopen the launcher while the installed copy matches. These installers are not in v0.2.0.

Keep the verified archive and its executable SHA-256 for [upgrades, rollback](docs/install.md#upgrade-or-roll-back-an-archive-installation) and [removal](docs/install.md#update-or-remove). Removing the CLI does not revoke credentials or erase audit history.

To **build from source**, you'll need Git and Rust 1.85 or newer. Linux also needs `pkg-config` and OpenSSL development headers. See [installation](docs/install.md#prerequisites) for platform prerequisites and `PATH` help.

```sh
git clone https://github.com/callmesukhi/seatwise.git
cd seatwise
cargo install --locked --path .
seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20 --show summary
```

The [sample](examples/people.sample.csv) has 12 fictional people. Expect **3 proposed changes, 4 manual reviews and 5 keeps**. Remove `--show summary` in a terminal to explore the evidence. For example, Casey's recent Dev Mode use supports moving from Full to Dev. Jules has no dated activity, so Seatwise asks for review rather than assuming inactivity.

### Audit your own Figma export

Save your [Figma People CSV](https://help.figma.com/hc/en-us/articles/4420842863255-View-members-and-guests) as `people.csv` in a private directory outside the checkout. From that directory:

```sh
seatwise init
seatwise doctor people.csv
seatwise audit
```

The [setup guide](docs/first-audit.md#guided-setup) covers seat ownership, group mappings, policies and optional billing. `init` defaults to offline audit only; use `init --defaults` to skip the prompts. Neither overwrites an existing policy. `doctor` checks local settings and the import. `audit` asks for the CSV path and its UTC export date. It shows totals first. Choose `p` for proposals or `f` for follow-ups. Other individual views include emails and activity.

| I want to... | Guide |
|---|---|
| Understand recommendations and missing evidence | [First audit and seat requirements](docs/first-audit.md) |
| Set activity windows, grace periods, protected groups or department minimums | [Policy and directory evidence](docs/first-audit.md#adjust-the-policy) and [commented example](examples/seatwise.toml) |
| Review a fresh export, explain one record or exclude people for this run | [Monthly review](docs/first-audit.md#monthly-review) |
| Report on guest or department usage in HTML, CSV, JSON, Markdown or Excel | [Reports and privacy controls](docs/reports.md) |
| Compare prepaid and pay-per-assignment costs | [Billing estimates](docs/reports.md#estimate-billing-impact) |
| Compare months and change receipts or host a private dashboard | [Local history](docs/reports.md#private-history-and-dashboard) |
| Pick up delivered CSVs and run a scheduled audit | [Scheduling and exit codes](docs/reports.md#schedule-an-offline-audit) |
| Supplement a CSV with file creation and duplication events | [Enterprise Activity Logs](docs/reports.md#supplemental-activity-logs) |
| Send counts to a private webhook | [Opt-in notifications](docs/reports.md#optional-aggregate-notifications) |
| Check prerequisites before a live connection | [Readiness and isolated pilot](docs/readiness.md) |
| Approve selected changes or check an interrupted batch | [Plans, receipts and read-only recovery](docs/approvals.md) |
| Check archived Figma Direct, Okta or Entra outcomes against saved file hashes | [Offline `check-receipt`](docs/approvals.md#check-an-archived-execution-receipt) |
| Check approved seats and catch unexpected changes to other Figma users | **34**: [Save or compare independent exports](docs/approvals.md#compare-independent-figma-exports) |
| Check for leftover Okta groups or unexpected Entra roles after a Figma batch | **34**, then **5**: [Compare independent assignments offline](docs/approvals.md#check-independent-okta-or-entra-assignments) |
| Check an isolated pilot against the original decisions, receipt, Figma rosters and applicable IdP grants | **34**, then **7**: [Check one pilot move offline](docs/approvals.md#check-a-single-pilot-move) |
| Check whether original Figma activity and policy support the reviewed proposals | **34**, then **6**: [Reproduce audit decisions offline](docs/approvals.md#reproduce-original-audit-decisions) |
| Integrate another directory | [Rust SDK and local inventory format](docs/providers.md#custom-providers) |
| Diagnose a problem | [Troubleshooting and support](SUPPORT.md) |

## Choose a seat owner

For **Figma**, the People CSV provides activity evidence in every mode. SCIM tells you about assignments, not how people use each product. On commercial Figma Enterprise an optional integration can apply and verify the changes you approve. **Only one system should manage a person's seat.** If ownership is unclear, stay in audit-only mode.

| Owner | `mode` in `seatwise.toml` | What Seatwise can do |
|---|---|---|
| Administrator (default) | `audit_only` | Report locally. You decide what to change manually. |
| [Figma Direct](docs/figma-direct.md) | `figma_direct` | Update the seat role for explicitly listed Figma user IDs not managed by an identity provider. |
| [Okta](docs/okta.md) | `identity_provider` | Move users between dedicated assignment groups. Verify the effective seat in Figma. |
| [Microsoft Entra ID](docs/entra.md) | `identity_provider` | Move users between dedicated security groups. Verify group-derived app roles and the effective Figma seat. |
| [Google Workspace, OneLogin, JumpCloud, PingOne, Keycloak or custom](docs/providers.md) | `identity_provider` | Compare existing assignments with Figma. **Read-only:** membership alone doesn't prove that a change would preserve access. |
| [Multiple owners](docs/approvals.md#hybrid-ownership) | `hybrid` | Route disjoint sets of Figma user IDs within one tenant. Check one owner per batch. Unassigned people stay report-only. |

Check [plan requirements](docs/first-audit.md#plan-requirements) before setting up a connection. If Figma omits email verification, live changes also need an [independent verified email and Figma ID](docs/first-audit.md#trusted-directory-evidence).

## Safety principles

- **A Figma seat change isn't account removal.** Only Full, Dev, Collab and View are valid. In Figma SCIM, `active=false` removes a person from the organization. Seatwise never sends it or changes `figmaAdmin`. View must retain access.
- **No automatic deactivation.** For other applications, selected worklists can flag access loss for separate human review. They do not authorize a change. Never disable someone's organization identity to reclaim an application license.
- **Check assignment owners.** Run [`seatwise app ownership --all`](docs/applications.md#compare-assignment-owners) to find mapped subscriptions without independent evidence. Use `app ownership PROFILE` for one inventory. For [scheduled audits](docs/applications.md#check-all-scheduled-audit-inputs), `--require-ownership` blocks reports if any mapped assignment lacks a matching grant. Use `--expect-ownership-pin` to also catch a replacement group or direct assignment. Include every authority that grants access, even for filtered audits. You can [combine directory and independent grants](docs/applications.md#mixed-assignment-sources) without losing nested group checks. Seatwise cannot detect grants omitted from every export.
- **Cross-check direct assignments offline.** Add [`--entra-roles MAP_TOML REPORT_JSON`](docs/applications.md#compare-direct-entra-app-roles) to compare Entra roles and assignment IDs or [`--okta-users MAP_TOML REPORT_JSON`](docs/applications.md#compare-direct-okta-app-users) to compare linked Okta accounts and tiers. In task **20**, enter `:entra` or `:okta`. To [require matching evidence on every audit](docs/applications.md#require-direct-idp-evidence-for-audits), use `app edit PROFILE` setting **18**. Diagnose saved evidence with `app ownership PROFILE --saved-direct` or task **20** then `:saved`. A match does not authorize changes.
- **Check assignment groups offline.** Use `app ownership PROFILE` with [`--entra-groups MAP REPORT`](docs/applications.md#compare-entra-assignment-groups) for Entra roles and members or [`--okta-groups MAP REPORT`](docs/applications.md#compare-okta-assignment-groups) for Okta tiers, members and linked accounts. In task **20**, enter `:entra-groups` or `:okta-groups`. Require agreement on every audit with `app edit PROFILE` setting **19**. Diagnose saved evidence with `--saved-groups` or **20** then `:saved-groups`. No memberships change.
- **Watch for replacements.** For fixed rosters, [pin reviewed mapped assignments](docs/applications.md#check-all-scheduled-audit-inputs) to catch a replaced user or license at equal counts. For profiles with `direct_check` or `group_check`, use an ownership pin to catch changed provider assignments even if the grant CSV still matches. Review those maps and reports before replacing an older pin. These checks exclude Figma People.
- **Review before writing.** Dry run and admin protection are on by default. Both change directions start disabled. Only `figma`, `okta` and `entra` can change assignments, through `apply` or [monthly selection](docs/approvals.md#monthly-selection). Both paths require fresh data, terminal selection and exact confirmation, even with a saved plan. The default limit is 25 changes per run.
- **Record and verify.** Seatwise saves a private snapshot and execution receipt, rechecks assignments, skips verified targets and stops on uncertainty. An accepted request isn't proof that a seat changed. [Recheck the snapshot](docs/approvals.md#recheck-a-snapshot) without replaying writes.
- **Keep credentials local.** Tokens belong in the OS credential manager, never the policy file. `doctor`, `audit` (including scheduled runs), `history` and ordinary `monthly` stay offline. Provider reads and changes, optional setup connection checks, `monthly --live`, `app fetch`, `activity fetch` and actual webhook delivery require explicit action. Figma GET Users can bind accounts to SCIM even in dry run.
- **Collect direct assignments separately.** If you don't have a first report, use `:new` in setting **18**. Audits will wait for matching evidence. Check the map with [`app okta-users`](docs/applications.md#collect-direct-okta-app-users) or [`app entra-roles`](docs/applications.md#collect-direct-entra-app-roles) followed by `PROFILE --check-only --expect-count N`. In task **20**, enter `:okta-read` or `:entra-read` and use `:saved` for the configured destination. Only `--out`, `--deliver` or a confirmed guided read contacts the provider.
- **[Keep daily provider reports](docs/applications.md#keep-provider-reports-by-inventory-date).** Choose `:inbox` in setting **18** or **19**. Audits require `assignments-YYYY-MM-DD.json` for the exact inventory date. Direct readers can `--deliver` today's report before inventory delivery. Supply group reports independently.

Moving someone to View can free a paid seat for someone else. It [doesn't reduce a prepaid subscription mid-term](https://help.figma.com/hc/en-us/articles/360039960434-Compare-and-manage-seats-in-Figma). Seatwise reports reusable capacity separately from estimated savings.

## Project

Rust applications can [embed the offline audit engine](CONTRIBUTING.md#use-the-audit-library) without linking the terminal, credential manager or live clients.

[Release notes](CHANGELOG.md) · [Release checklist](docs/releasing.md) · [Contributing](CONTRIBUTING.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Private security reporting](SECURITY.md) · [MIT license](LICENSE)

Seatwise is an independent project, not affiliated with or endorsed by the listed vendors.
