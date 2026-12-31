"""Prepare offline package-manager drafts from one reviewed set of native archives."""

import argparse
import hashlib
import re
import tarfile
import zipfile
from pathlib import Path

from package_candidate import FILES


REPO = "https://github.com/callmesukhi/seatwise"
MAC_ARM = "aarch64-apple-darwin"
MAC_INTEL = "x86_64-apple-darwin"
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc"


def matches_target(target, header):
    if target == WINDOWS:
        offset = int.from_bytes(header[60:64], "little")
        return header.startswith(b"MZ") and header[offset:offset + 6] == b"PE\0\0\x64\x86"
    if target == LINUX:
        return header.startswith(b"\x7fELF\x02\x01") and header[18:20] == b"\x3e\x00"
    cpu = b"\x0c" if target == MAC_ARM else b"\x07"
    return header.startswith(b"\xcf\xfa\xed\xfe" + cpu + b"\0\0\x01")


def verify(directory, version, revision, target):
    windows = target == WINDOWS
    root = f"seatwise-{version}-{revision[:12]}-{target}"
    path = directory / (root + (".zip" if windows else ".tar.gz"))
    checksum = directory / (path.name + ".sha256")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if checksum.read_bytes() != f"{digest}  {path.name}\n".encode("ascii"):
        raise ValueError(f"Wrong checksum or name for {target}")
    binary = "seatwise.exe" if windows else "seatwise"
    files = (*FILES, binary, "install.cmd" if windows else "install.command",
             "REVISION", "BINARY.sha256", "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html")
    expected = {f"{root}/{name}" for name in files}
    folders = {root, f"{root}/docs", f"{root}/examples"}
    # Inspect members in place, never extract or execute a candidate here.
    with (zipfile.ZipFile(path) if windows else tarfile.open(path, "r:gz")) as archive:
        members = archive.infolist() if windows else archive.getmembers()
        for item in members:
            name = item.filename if windows else item.name
            is_dir = item.is_dir() if windows else item.isdir()
            if is_dir:
                folders.remove(name.rstrip("/"))
                continue
            if name not in expected:
                raise ValueError(f"Unexpected or duplicate archive member for {target}")
            expected.remove(name)
            if windows:
                if (item.external_attr >> 16) & 0o170000 not in (0, 0o100000):
                    raise ValueError("Expected a regular ZIP member")
            elif not item.isfile() or (name == f"{root}/{binary}" and not item.mode & 0o111):
                raise ValueError("Expected regular files and an executable CLI")
            if name in (f"{root}/REVISION", f"{root}/BINARY.sha256", f"{root}/{binary}"):
                with (archive.open(item) if windows else archive.extractfile(item)) as stream:
                    data = stream.read(4096)
                    if name == f"{root}/{binary}":
                        executable = hashlib.sha256(data)
                        for chunk in iter(lambda: stream.read(65536), b""):
                            executable.update(chunk)
                if name.endswith("/REVISION"):
                    if data not in (f"{revision}\n".encode(), f"{revision}\r\n".encode()):
                        raise ValueError(f"Wrong source revision for {target}")
                elif name.endswith("/BINARY.sha256"):
                    binary_checksum = data
                elif not matches_target(target, data):
                    raise ValueError(f"Wrong executable format for {target}")
    if expected:
        raise ValueError(f"Missing files for {target}: {sorted(expected)}")
    if binary_checksum != f"{executable.hexdigest()}  {binary}\n".encode("ascii"):
        raise ValueError(f"Wrong executable checksum for {target}")
    return f"{REPO}/releases/download/v{version}/{path.name}", digest, root


def generate(directory, version, revision, output):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError("Package drafts require an exact numeric major.minor.patch release")
    if not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Expected the full reviewed commit SHA")
    packages = {t: verify(directory, version, revision, t)
                for t in (MAC_ARM, MAC_INTEL, LINUX, WINDOWS)}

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
    except (OSError, ValueError, KeyError, tarfile.TarError, zipfile.BadZipFile) as error:
        parser.error(str(error))
