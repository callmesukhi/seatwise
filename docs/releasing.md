# Maintainer release checklist

**No version has been released.** A candidate is a build for evaluation, not permission to publish. The manual workflow has read-only repository access. It doesn't create tags, sign binaries, publish packages or create GitHub releases. Keep `publish = false` in `Cargo.toml`.

## Review the source

- [ ] Pick a reviewed `main` commit. Record its full SHA, check the package version against the lockfile and [draft notes](../CHANGELOG.md), and confirm the [installation guide](install.md) works in a clean checkout.
- [ ] Check all seven CI jobs **on that SHA**: format, Clippy, Linux/macOS/Windows tests, minimum Rust version and dependency policy. Review advisories, licenses, bans and sources, not just the build result. See [contributor checks](../CONTRIBUTING.md#development-setup).
- [ ] Recheck Figma's published seat requirements, the mapping version and any new CSV columns. Run the [sample](first-audit.md#try-the-sample) and compare the counts, reasons, report privacy and [billing example](reports.md#estimate-billing-impact). Confirm `init --defaults` still creates an audit-only, dry-run policy.
- [ ] Inspect the candidate file list in `.github/scripts/package_candidate.py`. Include the MIT license, linked guides and synthetic examples. Exclude real exports, local configuration, reports, provider data, credentials, plans, snapshots and receipts. Treat artifacts and logs on this public repository as public. Check distribution rights and any required third-party notices **before running the workflow**.

## Build temporary candidates

Once `.github/workflows/release-candidate.yml` is on the default branch, open **Actions > Release candidate > Run workflow** and select **main**. Other refs skip packaging. Check the run's commit against the reviewed SHA; if `main` has moved, review the new commit before using its artifacts. No provider access or signing secrets are needed.

| Native runner | Rust target | Archive |
|---|---|---|
| Ubuntu 24.04 x64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| macOS 15 Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| macOS 15 Intel | `x86_64-apple-darwin` | `.tar.gz` |
| Windows 2025 x64 | `x86_64-pc-windows-msvc` | `.zip` |

Each job installs from the locked checkout, packages the CLI, extracts it in a new directory and runs `--version`, `doctor` and a summary-only audit. The smoke report stays in the temporary directory. A successful job uploads `seatwise-<target>` for seven days. Don't promote a partial set or mix runs.

## Verify each download

Download **one artifact per empty directory** from the trusted run. Unzip the **outer Actions ZIP** first. It contains `seatwise-<version>-<short-sha>-<target>` with the platform extension and a matching `.sha256` file. The checksum covers the **inner archive**, not the Actions ZIP. Compare it with the digest printed in the packaging step too. A checksum detects corruption, not who built the file.

On Linux or macOS, use the matching command and stop unless it reports `OK`:

```sh
sha256sum -c seatwise-*.tar.gz.sha256  # Linux
shasum -a 256 -c seatwise-*.tar.gz.sha256  # macOS
```

```sh
tar -xzf seatwise-*.tar.gz
cd seatwise-*/
cat REVISION
```

On Windows, in PowerShell:

```powershell
$ErrorActionPreference = 'Stop'
$archive = Get-Item .\seatwise-*-x86_64-pc-windows-msvc.zip
$hash = (Get-FileHash -LiteralPath $archive.FullName -Algorithm SHA256).Hash
$line = (Get-Content -Raw -LiteralPath "$($archive.FullName).sha256").TrimEnd()
if ($line -ne "$hash  $($archive.Name)") { throw 'Candidate checksum mismatch' }
Expand-Archive -LiteralPath $archive.FullName -DestinationPath .
Set-Location -LiteralPath $archive.BaseName
Get-Content .\REVISION
```

- [ ] Match `REVISION` to the full reviewed SHA. Check that the archive has one top-level directory, the expected files only and a runnable CLI. On Unix check the executable bit. Stop on any mismatch.
- [ ] Test on a clean machine of the target architecture, without a Rust installation. Check native runtime requirements, especially glibc and OpenSSL on Linux. Runner success alone doesn't establish compatibility with older systems.
- [ ] From the extracted directory run the following commands, replacing `./seatwise` with `.\seatwise.exe` in PowerShell. Expect the package version, 12 imported, 12 audited, 3 changes, 4 reviews, 5 keeps, no quarantines and no emails. Record the run URL, source SHA, platform, digest and results.

```sh
./seatwise --version
./seatwise doctor examples/people.sample.csv --config examples/seatwise.toml
./seatwise audit examples/people.sample.csv --config examples/seatwise.toml --as-of 2026-12-20 --show summary
```

## Before any release

- [ ] **Resolve the private enforcement contact** in the [Code of Conduct](../CODE_OF_CONDUCT.md#enforcement). The placeholder blocks release. Separately, confirm GitHub private vulnerability reporting is enabled and the [security reporting link](../SECURITY.md#reporting-a-vulnerability) works.
- [ ] Confirm open-source and distribution approval, project name and trademark clearance, ownership, license obligations and any required third-party notices. Review the supported platforms, security policy and final release notes. Update claims about availability only when they are true.
- [ ] Keep live integrations experimental until separately validated. With explicit authorization, test each provider in an isolated test tenant with fictional users and dedicated groups. Check blocked identities, cancellation, a single approved move, View retaining access, overlap during synchronization, the effective Figma seat and [read-only recovery](approvals.md#recheck-a-snapshot). Confirm admin status is unchanged. Never use production accounts or put tenant credentials in CI.
- [ ] Decide how to sign, notarize and distribute binaries. Candidates have no publisher signature or notarization. Don't bypass OS protection to run them. If any source or packaging changes, rebuild and verify a new candidate. Signing changes bytes; verify final checksums against the final files.
- [ ] Obtain explicit maintainer approval for the exact revision, version, artifacts and distribution channels **before** tagging, signing or publishing. Registry publication requires a separate decision. Stop here without approval.
