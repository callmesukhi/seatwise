# Install Seatwise from source

Seatwise is in early development. There is no published binary or registry package yet. Build from a checkout you trust. Installation needs network access to fetch dependencies; running a local audit does not.

## Prerequisites

Install Git and [Rust with Cargo](https://www.rust-lang.org/tools/install) (Rust 1.85 or newer). Check `rustc --version` and `cargo --version` in a new terminal.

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

`--path .` builds this checkout, not a package with the same name from a registry. `--locked` uses the committed dependency versions. The version printed by the binary identifies the package version, not a public release. Record `git rev-parse HEAD` if you need to reproduce the build.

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

To update, review the [changes](../CHANGELOG.md), check out the revision you want and repeat the locked install. Recheck `seatwise --version` and `seatwise doctor` with your existing private policy. Generate new previews rather than carrying plans across builds.

Before removing Seatwise, use the `logout` commands in your [provider guide](../README.md#choose-a-seat-owner) to forget any locally stored credentials. Revoke upstream access separately. `cargo uninstall seatwise` removes the Cargo-installed command, **not** credentials, policies, exports or execution history. Retain or delete those files according to your organization's policy.
