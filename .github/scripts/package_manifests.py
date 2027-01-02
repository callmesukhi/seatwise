"""Prepare offline package-manager drafts from one reviewed set of native archives."""

import argparse
import subprocess
import tarfile
import zipfile
from pathlib import Path

from verify_archive import reviewed_files, source_version, verify
from verify_download import MAC_ARM, MAC_INTEL, LINUX, WINDOWS, TARGETS, publisher_pins, require_release


REPO = "https://github.com/callmesukhi/seatwise"
WINGET_SCHEMA = "1.28.0"


def write_winget(output, version, url, digest, root):
    directory = output / "manifests/c/callmesukhi/Seatwise" / version
    directory.mkdir(parents=True)

    def write(kind, suffix, fields):
        # WinGet parses the type case-sensitively, even for the lowercase defaultLocale schema ID.
        schema = f"https://aka.ms/winget-manifest.{kind}.{WINGET_SCHEMA}.schema.json"
        manifest = f'''# yaml-language-server: $schema={schema}

PackageIdentifier: callmesukhi.Seatwise
PackageVersion: "{version}"
{fields}
ManifestType: {kind}
ManifestVersion: {WINGET_SCHEMA}
'''
        (directory / f"callmesukhi.Seatwise{suffix}.yaml").write_bytes(manifest.encode("utf-8"))

    write("version", "", "DefaultLocale: en-US")
    write("defaultLocale", ".locale.en-US", f'''PackageLocale: en-US
Publisher: callmesukhi
PackageName: Seatwise
PackageUrl: {REPO}
License: MIT
LicenseUrl: {REPO}/blob/v{version}/LICENSE
ShortDescription: Audit application licenses and estimate reusable capacity locally.''')
    write("installer", ".installer", f'''Commands:
  - seatwise
Installers:
  - Architecture: x64
    InstallerType: zip
    NestedInstallerType: portable
    NestedInstallerFiles:
      - RelativeFilePath: '{root}\\seatwise.exe'
        PortableCommandAlias: seatwise
    InstallerUrl: {url}
    InstallerSha256: "{digest.upper()}"''')


def generate(directory, version, revision, output, allowed_signers=None):
    require_release(version)
    if len(version) > 128:
        raise ValueError("WinGet package versions cannot exceed 128 characters")
    sources = reviewed_files(revision)
    if source_version(sources) != version:
        raise ValueError("Draft version differs from the reviewed Cargo.toml")
    pins = publisher_pins(directory, revision, version, allowed_signers) if allowed_signers else None
    packages = {}
    for target in TARGETS:
        filename, digest, root, _ = verify(directory, revision, target, sources,
                                          pins[target] if pins else None)
        packages[target] = f"{REPO}/releases/download/v{version}/{filename}", digest, root

    formula = homebrew_formula(version, packages)
    output.mkdir()
    write_winget(output, version, *packages[WINDOWS])
    (output / "seatwise.rb").write_bytes(formula.encode("utf-8"))


def homebrew_formula(version, packages):
    """Render the same install and test blocks for drafts and a local native rehearsal."""
    def source(target):
        if target not in packages:
            return 'raise "No local archive for this architecture"'
        url, digest, _ = packages[target]
        return f'url "{url}"\n      sha256 "{digest}"'

    return f'''class Seatwise < Formula
  desc "Audit application licenses and estimate reusable capacity locally"
  homepage "{REPO}"
  version "{version}"
  license "MIT"

  on_macos do
    on_arm do
      {source(MAC_ARM)}
    end
    on_intel do
      {source(MAC_INTEL)}
    end
  end
  on_linux do
    depends_on arch: :x86_64
    depends_on "openssl@3"
    on_intel do
      {source(LINUX)}
    end
  end

  def install
    bin.install "seatwise"
    doc.install "LICENSE", "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html", "REVISION", "BINARY.sha256"
    pkgshare.install "examples"
  end

  test do
    require "open3"
    cli = (bin/"seatwise").to_s
    output, status = Open3.capture2e(cli, "--version")
    raise "Unexpected Seatwise version" unless status.success? && output.strip == "seatwise #{{version}}"

    examples = pkgshare/"examples"
    args = [cli, "audit", examples/"people.sample.csv", "--config", examples/"seatwise.toml",
            "--as-of", "2026-12-20", "--show", "summary", "--export", "sample.json"]
    output, status = Open3.capture2e(*args.map(&:to_s))
    raise "Sample audit failed or exposed an identity" unless status.success? && !output.include?("@")

    report = JSON.parse((testpath/"sample.json").read)
    counts = report.values_at("audited", "changes", "reviews", "keeps", "quarantined")
    raise "Unexpected sample results" unless counts == [12, 3, 4, 5, 0]
  end
end
'''


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="four inner archives and checksum files")
    parser.add_argument("version", help="reviewed release version without a leading v")
    parser.add_argument("revision", help="full reviewed source SHA")
    parser.add_argument("output", type=Path, help="new directory for review, not publication")
    parser.add_argument("--allowed-signers", type=Path, help="require a trusted signature over all four archives")
    args = parser.parse_args()
    try:
        generate(args.directory, args.version, args.revision, args.output, args.allowed_signers)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, tarfile.TarError,
            zipfile.BadZipFile) as error:
        parser.error(str(error))
    print("Drafts only.", "Publisher signature verified." if args.allowed_signers
          else "Publisher signature not checked.")
