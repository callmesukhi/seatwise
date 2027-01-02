"""Verify one Seatwise archive against a publisher-signed release without extracting it."""

import argparse
import hashlib
import re
import shutil
import subprocess
from pathlib import Path


MAC_ARM = "aarch64-apple-darwin"
MAC_INTEL = "x86_64-apple-darwin"
LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc"
TARGETS = (MAC_ARM, MAC_INTEL, LINUX, WINDOWS)


def require_release(version):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError("Expected a numeric major.minor.patch release")


def archive_name(version, revision, target):
    if target not in TARGETS:
        raise ValueError("Unsupported archive target")
    root = f"seatwise-{version}-{revision[:12]}-{target}"
    return root, root + (".zip" if target == WINDOWS else ".tar.gz")


def checksums(version, revision, pins):
    lines = [f"# Seatwise {revision}\n"]
    for target in TARGETS:
        _, name = archive_name(version, revision, target)
        lines.append(f"{pins[target]}  {name}\n")
    return "".join(lines).encode("ascii")


def regular(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected a regular file: {path.name}")
    return path


def publisher_pins(directory, revision, version, allowed_signers):
    """Authenticate the exact bytes before using any digest from the download."""
    require_release(version)
    if not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Expected the full reviewed commit SHA")
    signers = regular(allowed_signers).resolve(strict=True)
    if signers.is_relative_to(directory.resolve()):
        raise ValueError("Use independently trusted allowed signers outside the download")
    with regular(directory / "SHA256SUMS").open("rb") as file:
        data = file.read(2049)
    if len(data) > 2048:
        raise ValueError("Oversized release checksum list")
    signature = regular(directory / "SHA256SUMS.sig").absolute()
    keygen = shutil.which("ssh-keygen")
    if not keygen or Path(keygen).resolve().is_relative_to(directory.resolve()):
        raise ValueError("Install OpenSSH on a trusted PATH outside the download")
    result = subprocess.run(
        [Path(keygen).resolve(), "-Y", "verify", "-I", "seatwise-release", "-n", "seatwise-release-v1",
         "-f", signers, "-s", signature], input=data, capture_output=True, timeout=30,
    )
    if result.returncode:
        raise ValueError("Publisher signature did not verify against the trusted allowed signers")
    lines = data.splitlines()[1:]
    if len(lines) != len(TARGETS) or any(not re.match(rb"[0-9a-f]{64}  ", line) for line in lines):
        raise ValueError("Expected four publisher archive checksums")
    pins = {target: line[:64].decode("ascii") for target, line in zip(TARGETS, lines, strict=True)}
    if data != checksums(version, revision, pins):
        raise ValueError("Signed release differs from the expected version, revision or target set")
    return pins


def read_archive(directory, version, revision, target, expected_digest):
    root, name = archive_name(version, revision, target)
    data = regular(directory / name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if expected_digest is not None and digest != expected_digest.lower():
        raise ValueError("Archive does not match the independently supplied SHA-256")
    with regular(directory / (name + ".sha256")).open("rb") as checksum:
        if checksum.read(512) != f"{digest}  {name}\n".encode("ascii"):
            raise ValueError(f"Wrong checksum or name for {target}")
    return root, name, digest, data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="archive, .sha256, SHA256SUMS and SHA256SUMS.sig")
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("version", help="expected version without v")
    parser.add_argument("revision", help="full reviewed commit SHA")
    parser.add_argument("--allowed-signers", type=Path, required=True, help="independently trusted OpenSSH signers")
    args = parser.parse_args()
    try:
        pins = publisher_pins(args.directory, args.revision, args.version, args.allowed_signers)
        _, name, digest, _ = read_archive(args.directory, args.version, args.revision,
                                          args.target, pins[args.target])
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    print(f"{digest}  {name}\nRevision: {args.revision}")
    print("Publisher signature and archive digest verified. OS signatures and notarization not checked.")
