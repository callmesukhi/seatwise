"""Prepare offline package-manager drafts from one reviewed set of native archives."""

import argparse
import re
import subprocess
import tarfile
import zipfile
from pathlib import Path

from verify_archive import MAC_ARM, MAC_INTEL, LINUX, WINDOWS, TARGETS, reviewed_files, source_version, verify


REPO = "https://github.com/callmesukhi/seatwise"


def generate(directory, version, revision, output):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError("Package drafts require an exact numeric major.minor.patch release")
    sources = reviewed_files(revision)
    if source_version(sources) != version:
        raise ValueError("Draft version differs from the reviewed Cargo.toml")
    packages = {}
    for target in TARGETS:
        filename, digest, root, _ = verify(directory, revision, target, sources)
        packages[target] = f"{REPO}/releases/download/v{version}/{filename}", digest, root

    def source(target):
        url, digest, _ = packages[target]
        return f'url "{url}"\n      sha256 "{digest}"'

    formula = f'''class Seatwise < Formula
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
    assert_equal "seatwise #{{version}}", shell_output("#{{bin}}/seatwise --version").strip
  end
end
'''
    url, digest, root = packages[WINDOWS]
    manifest = f'''PackageIdentifier: callmesukhi.Seatwise
PackageVersion: "{version}"
PackageLocale: en-US
Publisher: callmesukhi
PackageName: Seatwise
PackageUrl: {REPO}
License: MIT
LicenseUrl: {REPO}/blob/v{version}/LICENSE
ShortDescription: Audit application licenses and estimate reusable capacity locally.
Commands:
  - seatwise
Installers:
  - Architecture: x64
    InstallerType: zip
    NestedInstallerType: portable
    NestedInstallerFiles:
      - RelativeFilePath: '{root}\\seatwise.exe'
        PortableCommandAlias: seatwise
    InstallerUrl: {url}
    InstallerSha256: "{digest.upper()}"
ManifestType: singleton
ManifestVersion: 1.9.0
'''
    output.mkdir()
    (output / "seatwise.rb").write_bytes(formula.encode("utf-8"))
    (output / "callmesukhi.Seatwise.yaml").write_bytes(manifest.encode("utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="four inner archives and checksum files")
    parser.add_argument("version", help="reviewed release version without a leading v")
    parser.add_argument("revision", help="full reviewed source SHA")
    parser.add_argument("output", type=Path, help="new directory for review, not publication")
    args = parser.parse_args()
    try:
        generate(args.directory, args.version, args.revision, args.output)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError,
            zipfile.BadZipFile) as error:
        parser.error(str(error))
