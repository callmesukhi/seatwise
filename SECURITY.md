# Security policy

## Supported versions

Security fixes are made on the `main` branch. Prereleases and temporary workflow artifacts are for evaluation only. When reporting an issue with an archive, include the tag, platform and source commit from `REVISION`.

## Reporting a vulnerability

Please **do not** report security vulnerabilities through public issues, discussions or pull requests.

Use GitHub's [private vulnerability reporting form](https://github.com/callmesukhi/seatwise/security/advisories/new), or open the repository's **Security** tab and select **Report a vulnerability**.

Please include:

- a description of the issue and its impact;
- steps to reproduce it, or a proof of concept;
- the affected version or commit.

Use synthetic data only. Never include real inventories, application profiles, audit reports, provider responses, group memberships, worklists, review plans, snapshots, receipts, employee details or credentials in a report.

## Scope

We are especially interested in issues that could:

- change someone's Okta or Microsoft Entra ID memberships or Figma access unintentionally, including deprovisioning;
- bypass approval, fresh input checks, dry-run or change limits;
- cause a scheduled audit or snapshot verification to change assignments;
- expose credentials or People data;
- compromise the build or its dependencies.

## What to expect

Seatwise is maintained on a best-effort basis. We aim to acknowledge reports within a week, keep you informed while we work on a fix, and credit you when the fix is published unless you'd rather stay anonymous. Please give us a reasonable amount of time to release a fix before you disclose the issue publicly.
