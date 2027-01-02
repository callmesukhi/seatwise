"""Inspect a Seatwise archive offline, without extracting or running its contents."""

import argparse
import hashlib
import io
import re
import subprocess
import tarfile
import zipfile
from pathlib import Path


from verify_download import MAC_ARM, MAC_INTEL, LINUX, WINDOWS, TARGETS, publisher_pins, read_archive

# Never copy an entire checkout, install root or examples directory.
FILES = (
    "LICENSE",
    "README.md",
    "CHANGELOG.md",
    "CODE_OF_CONDUCT.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "SUPPORT.md",
    "docs/install.md",
    "docs/applications.md",
    "docs/first-audit.md",
    "docs/readiness.md",
    "docs/reports.md",
    "docs/figma-direct.md",
    "docs/okta.md",
    "docs/entra.md",
    "docs/providers.md",
    "docs/approvals.md",
    "docs/releasing.md",
    "examples/audit.rs",
    "examples/connector.toml",
    "examples/connector.grants.csv",
    "examples/connector.roster.csv",
    "examples/connector.signals.csv",
    "examples/connector.signals-v2.csv",
    "examples/custom.toml",
    "examples/jetbrains.sample.csv",
    "examples/licenses.sample.csv",
    "examples/microsoft-365.roster.csv",
    "examples/microsoft-365.licenses.json",
    "examples/microsoft-365.usage.csv",
    "examples/provider.rs",
    "examples/people.sample.csv",
    "examples/seatwise.toml",
    "examples/workspace.rs",
)
# The manifest and catalog revision are reviewed inputs, not archive members.
SOURCES = (*FILES, "Cargo.toml", "src/apps.rs", "install.cmd", "install.command")


def reviewed_files(revision):
    if not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Expected the full reviewed commit SHA")
    git = ["git", "--no-replace-objects"]
    if subprocess.check_output([*git, "cat-file", "-t", revision]).strip() != b"commit":
        raise ValueError("Expected a commit, not a tag or tree")
    data = subprocess.check_output([*git, "archive", "--format=tar", revision, "--", *SOURCES])
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as snapshot:
        return {name: snapshot.extractfile(name).read() for name in SOURCES}


def source_version(sources):
    _, section, package = sources["Cargo.toml"].partition(b"[package]")
    package = package.split(b"\n[", 1)[0]
    versions = re.findall(rb'^version = "([0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?)"\r?$',
                          package, re.MULTILINE)
    if not section or len(versions) != 1:
        raise ValueError("Expected the Seatwise package version in the reviewed Cargo.toml")
    return versions[0].decode("ascii")


def matches_target(target, header):
    if target == WINDOWS:
        offset = int.from_bytes(header[60:64], "little")
        return header.startswith(b"MZ") and header[offset:offset + 6] == b"PE\0\0\x64\x86"
    if target == LINUX:
        return header.startswith(b"\x7fELF\x02\x01") and header[18:20] == b"\x3e\x00"
    cpu = b"\x0c" if target == MAC_ARM else b"\x07"
    return header.startswith(b"\xcf\xfa\xed\xfe" + cpu + b"\0\0\x01")


def verify(directory, revision, target, sources, expected_digest=None):
    windows = target == WINDOWS
    root, filename, digest, data = read_archive(directory, source_version(sources), revision,
                                               target, expected_digest)

    binary = "seatwise.exe" if windows else "seatwise"
    installer = "install.cmd" if windows else "install.command"
    originals = {f"{root}/{key}": sources[key] for key in (*FILES, installer)}
    expected = set(originals)
    expected.update(f"{root}/{key}" for key in (
        binary, "REVISION", "BINARY.sha256", "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"))
    folders = {root, f"{root}/docs", f"{root}/examples"}
    contents = io.BytesIO(data)
    with (zipfile.ZipFile(contents) if windows else tarfile.open(fileobj=contents, mode="r:gz")) as archive:
        members = archive.infolist() if windows else archive
        for item in members:
            name = item.filename if windows else item.name
            is_dir = item.is_dir() if windows else item.isdir()
            if is_dir:
                if windows and (item.external_attr >> 16) & 0o170000 not in (0, 0o040000):
                    raise ValueError("Expected a regular ZIP directory")
                folders.remove(name.removesuffix("/"))
                continue
            if name not in expected:
                raise ValueError(f"Unexpected or duplicate archive member for {target}")
            expected.remove(name)
            if windows:
                if (item.external_attr >> 16) & 0o170000 not in (0, 0o100000):
                    raise ValueError("Expected a regular ZIP member")
            elif not item.isfile() or item.mode & 0o6000:
                raise ValueError("Expected regular files without privileged mode bits")
            elif name in (f"{root}/{binary}", f"{root}/{installer}") and not item.mode & 0o100:
                raise ValueError("Expected an executable CLI and installer")
            with (archive.open(item) if windows else archive.extractfile(item)) as stream:
                if name in originals:
                    original = originals[name].replace(b"\r\n", b"\n")
                    actual = stream.read(2 * len(original) + 1)
                    if actual != original and not (windows and actual == original.replace(b"\n", b"\r\n")):
                        raise ValueError(f"File differs from reviewed source: {name}")
                elif name.endswith("/REVISION"):
                    if stream.read(43) not in (f"{revision}\n".encode(), f"{revision}\r\n".encode()):
                        raise ValueError(f"Wrong source revision for {target}")
                elif name.endswith("/BINARY.sha256"):
                    binary_checksum = stream.read(128)
                elif name == f"{root}/{binary}":
                    header = stream.read(4096)
                    if not matches_target(target, header):
                        raise ValueError(f"Wrong executable format for {target}")
                    executable = hashlib.sha256(header)
                    for chunk in iter(lambda: stream.read(65536), b""):
                        executable.update(chunk)
                elif not stream.read(1):
                    raise ValueError(f"Empty notice file: {name}")
    if expected:
        raise ValueError(f"Missing files for {target}: {sorted(expected)}")
    if binary_checksum != f"{executable.hexdigest()}  {binary}\n".encode("ascii"):
        raise ValueError(f"Wrong executable checksum for {target}")
    return filename, digest, root, executable.hexdigest()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="inner archive and adjacent .sha256 file")
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("revision", help="full reviewed commit SHA in this local Git repository")
    pins = parser.add_mutually_exclusive_group(required=True)
    pins.add_argument("sha256", nargs="?", help="archive SHA-256 from an independent trusted record")
    pins.add_argument("--allowed-signers", type=Path, help="trusted OpenSSH release signers outside the download")
    args = parser.parse_args()
    try:
        sources = reviewed_files(args.revision)
        pin = args.sha256
        if args.allowed_signers is not None:
            pin = publisher_pins(args.directory, args.revision, source_version(sources),
                                 args.allowed_signers)[args.target]
        filename, digest, _, binary = verify(
            args.directory, args.revision, args.target, sources, pin)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, tarfile.TarError,
            zipfile.BadZipFile) as error:
        parser.error(str(error))
    print(f"{digest}  {filename}\nRevision: {args.revision}\nExecutable SHA-256: {binary}")
    print("Archive layout and bundled source files match.", "Publisher signature verified."
          if args.allowed_signers else "Publisher signature not checked.")
