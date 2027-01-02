# Install Seatwise

Check [GitHub Releases](https://github.com/callmesukhi/seatwise/releases) for evaluation builds or [build from source](#prerequisites). There is no published Homebrew, WinGet or crates.io package. Running a local audit needs neither a network connection nor provider credentials.

## Verify a publisher-signed download

**No signed stable release or trusted release key is available yet.** These steps are for future numeric releases with signed checksums. For existing unsigned evaluation builds, see [prerelease verification](#verify-a-prerelease-archive).

Obtain the expected version, full commit and current approved OpenSSH `allowed_signers` file independently of the download. Use a reviewed copy of [`verify_download.py`](../.github/scripts/verify_download.py) from a trusted source. Don't trust a verifier or signer list supplied by an archive. Keep both outside the download directory.

Download just your platform archive, its `.sha256` file, `SHA256SUMS` and `SHA256SUMS.sig` to a new directory. From a separate trusted directory with Python 3.10+ and OpenSSH supporting `ssh-keygen -Y verify` on your `PATH`, run:

```sh
python3 -I -B verify_download.py DOWNLOAD_DIRECTORY aarch64-apple-darwin VERSION FULL_COMMIT_SHA --allowed-signers TRUSTED_SIGNERS
```

Use `python` on Windows. Replace the example target with the [Rust target for your platform](releasing.md#build-temporary-candidates) and omit `v` from the version. The script checks the release signature, exact version, revision, target list and digest of your download without extracting anything. It doesn't need Git, Rust or network access. **Stop on failure.** Don't fall back to the unsigned procedure for a signed release. Check the operating system's publisher and notarization results separately before running the CLI.

## Verify a prerelease archive

**Binaries are unsigned and not notarized.** A checksum detects corruption, not who built the file. If your operating system blocks a download, don't bypass its protections. Build from a trusted checkout instead.

Download the archive matching your machine **and its `.sha256` file** from the same release into an empty directory. Don't use GitHub's automatic **Source code** downloads for these steps.

For development archives with installers, reviewers with a trusted checkout and an independently recorded build digest can [inspect the archive before extraction](releasing.md#inspect-the-inner-archive-without-running-it). This extra check is not required to build from source and does not verify a publisher signature.

| Platform | Filename ending |
|---|---|
| Linux x64 (glibc, OpenSSL 3) | `-x86_64-unknown-linux-gnu.tar.gz` |
| macOS Apple silicon | `-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `-x86_64-apple-darwin.tar.gz` |
| Windows x64 | `-x86_64-pc-windows-msvc.zip` |

**Linux or macOS:** in the download directory, run `sha256sum -c seatwise-*.tar.gz.sha256` on Linux or `shasum -a 256 -c seatwise-*.tar.gz.sha256` on macOS. Stop unless the exact archive name is followed by `OK`. Then extract it:

```sh
tar -xzf seatwise-*.tar.gz
cd seatwise-*/
cat REVISION
```

**Windows PowerShell:** in the download directory, run:

```powershell
$ErrorActionPreference = 'Stop'
$archive = Get-Item .\seatwise-*-x86_64-pc-windows-msvc.zip
$hash = (Get-FileHash -LiteralPath $archive.FullName -Algorithm SHA256).Hash
$line = (Get-Content -Raw -LiteralPath "$($archive.FullName).sha256").TrimEnd()
if ($line -ne "$hash  $($archive.Name)") { throw 'Archive checksum mismatch' }
Expand-Archive -LiteralPath $archive.FullName -DestinationPath .
Set-Location -LiteralPath $archive.BaseName
Get-Content .\REVISION
```

On every platform, **compare `REVISION` with the full commit for the release tag before running the program**. Stop on any mismatch. The archive includes the [MIT license](../LICENSE), `THIRD-PARTY-NOTICES.txt` for Rust dependencies and `RUST-STD-NOTICES.html` for the Rust standard library.

Run `./seatwise --version` on Linux or macOS, or `.\seatwise.exe --version` in PowerShell. Use that executable path in place of `seatwise` for the [sample audit](first-audit.md#try-the-sample). No Rust installation is needed.

### Install the verified CLI for your user

From a **verified** development archive, double-click `install.command` on macOS or `install.cmd` on Windows. On Linux run `./seatwise install --welcome` in a terminal. Older archives, including v0.2.0, don't include installers.

The launcher installs the CLI and offers three choices without requiring `PATH` setup:

1. **Try the offline demo.** Explore the built-in example without reading profiles or saving files.
2. **Open a private workspace by path.** Enter the full path of an existing folder you trust, without quotes. Seatwise opens the application menu there. It doesn't remember the path.
3. **Create or reopen Seatwise Workspace.** No path to type. Check the proposed location (`~/Seatwise Workspace` or `%USERPROFILE%\Seatwise Workspace` on Windows). Confirm to create an empty folder and open the application menu. If the folder already exists, Seatwise asks before opening it. Press Enter to decline either action. Choose **1** in the application menu to connect your first application.

Use a private location outside the archive and installation `bin`, not a link or shared folder. On macOS and Linux, option **3** requests owner-only permissions and refuses group or other access. Windows inherits permissions from the profile folder. Check access and any automatic folder syncing before saving data. Removing the CLI leaves the workspace intact.

Press Enter to finish. Reopening the launcher checks the installed executable against the archive. If the bytes match, it offers the same menu without reinstalling. If they differ, it stops. Use the [upgrade procedure](#upgrade-or-roll-back-an-archive-installation) instead. Keep the verified archive if you plan to reopen it this way.

For a **noninteractive, create-only install**, use `./seatwise install` on Linux or macOS, or `.\seatwise.exe install` on Windows. This command refuses even an identical existing copy. `--welcome` never prompts when input or output is redirected, and cannot be combined with upgrade or rollback.

The installer checks the executable and its staged copy against `BINARY.sha256`. This detects copy errors; it cannot authenticate the program you just ran. It installs only the CLI into `~/.local/bin` or `%LOCALAPPDATA%\Seatwise\bin` and refuses to overwrite an existing file. No administrator rights, network calls or shell edits are needed. Use a trusted per-user directory on a filesystem that supports hard links. Add it to your user `PATH` if needed. Save the printed **executable** SHA-256 for upgrades and keep the extracted guides and examples separately.

Once the command is on your `PATH`, run [`seatwise demo`](first-audit.md#try-the-demo) from an empty directory. The installer doesn't need to copy the example files.

### Open your home workspace

Run `seatwise home` in a terminal. It opens the same folder as launcher option **3**, without the archive or a directory change in your shell. It does not read profiles in the directory you launched it from. Check the displayed location and privacy before confirming creation or reopening. Press Enter to cancel. Redirected input or output is refused.

If you already started `seatwise` in another trusted directory, type `:home` at the application menu to switch. Declining leaves the current menu open. Confirming opens the home workspace with its own settings; quitting ends the session. No profiles are copied. Use `:refresh` if you're already there.

Scripts and scheduled jobs still use their working directory. For this workspace, set it to `~/Seatwise Workspace` on macOS or Linux, or `%USERPROFILE%\Seatwise Workspace` on Windows. Keep separate directories for other organizations.

### Upgrade or roll back an archive installation

Stop Seatwise jobs and [verify the new archive](#verify-a-prerelease-archive) in a fresh directory. From that directory, replace `OLD_SHA256` below with the previous **executable** digest, not the archive checksum. Use the recorded value or hash the executable from a separately verified copy of the old archive (`shasum -a 256 seatwise`, `sha256sum seatwise` or `Get-FileHash .\seatwise.exe`). Don't just trust whatever is currently on `PATH`.

| Operation | Linux or macOS | Windows PowerShell |
|---|---|---|
| Upgrade | `./seatwise install --upgrade-from OLD_SHA256` | `.\seatwise.exe install --upgrade-from OLD_SHA256` |
| Undo that upgrade | `./seatwise install --rollback-to OLD_SHA256` | `.\seatwise.exe install --rollback-to OLD_SHA256` |

Upgrade checks the installed file, reserves `seatwise.previous` (`seatwise.previous.exe` on Windows) beside it, then replaces the executable. It won't overwrite a backup. Keep that copy until you have checked the new version and your existing policies. Move the backup to private storage before another upgrade. If replacement fails, inspect both files before retrying.

For rollback, run the second command from the **same new archive**. It restores the backup in place only if the backup matches the old digest and the installation still matches that archive. Neither command changes policies, credentials or reports. Use the original package manager for other installations.

## Prerequisites

To **build from source**, install Git and [Rust with Cargo](https://www.rust-lang.org/tools/install) (Rust 1.85 or newer). Check `rustc --version` and `cargo --version` in a new terminal. Cargo needs network access to fetch dependencies.

| Platform | Build tools |
|---|---|
| Linux | A C compiler and linker, `pkg-config` and OpenSSL development headers. On Debian or Ubuntu the packages are `build-essential`, `pkg-config` and `libssl-dev`. |
| macOS | Xcode Command Line Tools. Use `xcode-select --install` if they're missing. |
| Windows | The MSVC Rust toolchain, Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK. Use PowerShell for the examples below. |

## Install the command

```sh
git clone https://github.com/callmesukhi/seatwise.git
cd seatwise
cargo install --locked --path .
seatwise --version
seatwise --help
```

`--path .` builds this checkout, not a package with the same name from a registry. The clone defaults to the development branch. To build a specific release, check out its tag before running `cargo install`. `--locked` uses the committed dependency versions. Record `git rev-parse HEAD` to identify the exact source.

Cargo installs the executable, **not** the sample files. Stay in the checkout for the [first audit](first-audit.md). If the command isn't found, check the install path Cargo printed and your `PATH`. The default is `$HOME/.cargo/bin` on Linux and macOS, or `$HOME\.cargo\bin` in PowerShell. A custom Cargo install root changes that location.

## Try it without installing

From the checkout, build once and run the executable directly:

```sh
cargo build --release --locked
```

| Shell | Check the executable |
|---|---|
| Linux or macOS | `./target/release/seatwise --version` |
| Windows PowerShell | `.\target\release\seatwise.exe --version` |

Substitute the executable path for `seatwise` in the guides. Use an absolute path if you change directories. Don't put your organization's CSV or policy in the checkout.

## Update or remove

To update, review the [changes](../CHANGELOG.md). Follow the [archive upgrade steps](#upgrade-or-roll-back-an-archive-installation), or check out the revision you want and repeat the locked install. Recheck `seatwise --version` and `seatwise doctor` with your existing private policy. Generate new previews rather than carrying plans across builds.

Before removing Seatwise, stop scheduled jobs and use the `logout` commands in your [provider guide](../README.md#choose-a-seat-owner) to forget locally stored credentials. Include separate `--figma` entries, `app logout PROFILE`, `app okta-users PROFILE --logout`, `app entra-roles PROFILE --logout`, `app microsoft-licenses PROFILE --logout`, `activity logout` and `notify logout` where configured. Do this before changing connection settings. Revoke upstream access separately.

For an **archive installation**, open a terminal in a separate, [verified copy of the same archive](#verify-a-prerelease-archive). Replace `BINARY_SHA256` with the independently recorded digest of the installed **executable**, not the archive. This is a noninteractive removal, not a preview.

| Linux or macOS | Windows PowerShell |
|---|---|
| `./seatwise install --remove BINARY_SHA256` | `.\seatwise.exe install --remove BINARY_SHA256` |

Only `~/.local/bin/seatwise` or `%LOCALAPPDATA%\Seatwise\bin\seatwise.exe` is removed. The file must match both the supplied digest and the archive executable. Run this only in a trusted per-user directory with no concurrent installations. Seatwise moves the file into a new `.seatwise-remove` directory under `bin` and checks it again before deleting it. If interrupted, inspect that directory and the installation before retrying. Never discard a file whose identity is uncertain.

Removal leaves the rollback copy, extracted archive, shell settings, keychain and workspaces alone. Manage those separately. To roll back after removal, first reinstall the same verified archive, then follow the [rollback steps](#upgrade-or-roll-back-an-archive-installation). For older archives without `--remove`, verify and remove the installed file manually. For package-managed installations use the original package manager, such as `cargo uninstall seatwise` for Cargo. Retain policies, exports and execution history according to your organization's policy.
