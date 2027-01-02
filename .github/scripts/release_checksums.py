"""Prepare an unsigned release checksum list from four independently rehearsed downloads."""

import argparse
import json
import re
import subprocess
import tarfile
import zipfile
from pathlib import Path

from check_install import SAMPLE_COUNTS
from verify_archive import reviewed_files, source_version, verify
from verify_download import MAC_ARM, MAC_INTEL, LINUX, WINDOWS, TARGETS, checksums, regular, require_release


HOSTS = {
    MAC_ARM: ("darwin", "arm64"),
    MAC_INTEL: ("darwin", "x86_64"),
    LINUX: ("linux", "x86_64"),
    WINDOWS: ("win32", "AMD64"),
}


def read_record(path):
    def unique(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError(f"Duplicate field in {path.name}")
        return obj

    with regular(path).open("rb") as file:
        data = file.read(4097)
    if len(data) > 4096:
        raise ValueError(f"Oversized record: {path.name}")
    record = json.loads(data, object_pairs_hook=unique)
    if not isinstance(record, dict):
        raise ValueError(f"Expected one object in {path.name}")
    return record


def prepare(directory, revision, evidence):
    sources = reviewed_files(revision)
    version = source_version(sources)
    require_release(version)
    if evidence.resolve().is_relative_to(directory.resolve()):
        raise ValueError("Keep independent evidence outside the download")
    if {p.name for p in evidence.glob("*.json")} != {"pins.json", *(f"{t}.json" for t in TARGETS)}:
        raise ValueError("Expected only pins.json and one rehearsal JSON per target")
    pins = read_record(evidence / "pins.json")
    if set(pins) != set(TARGETS):
        raise ValueError("Expected independent pins for exactly four release targets")
    archives = {}
    for target in TARGETS:
        pin = pins[target]
        if (not isinstance(pin, dict) or set(pin) != {"archive_sha256", "baseline_sha256"}
                or not all(isinstance(v, str) and re.fullmatch("[0-9a-f]{64}", v) for v in pin.values())):
            raise ValueError(f"Expected archive and v0.2.0 executable SHA-256 pins for {target}")
        _, digest, _, binary = verify(directory, revision, target, sources, pin["archive_sha256"])
        host, machine = HOSTS[target]
        expected = {
            "kind": "installation_rehearsal", "version": 2, "os": host, "machine": machine,
            "revision": revision, "candidate": version, "binary_sha256": binary,
            "baseline": "0.2.0", "baseline_sha256": pin["baseline_sha256"], "audit": SAMPLE_COUNTS,
            "removal": {"fresh": True, "preserved_upgrade": True, "reinstalled": True},
        }
        report = read_record(evidence / f"{target}.json")
        # Compare JSON types too: Python treats false as equal to a count of zero.
        if json.dumps(report, sort_keys=True) != json.dumps(expected, sort_keys=True):
            raise ValueError(f"Installation rehearsal does not match the reviewed files for {target}")
        archives[target] = digest
    with (directory / "SHA256SUMS").open("xb") as file:
        file.write(checksums(version, revision, archives))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="final archives and matching checksum sidecars")
    parser.add_argument("revision", help="full reviewed commit SHA in this local Git repository")
    parser.add_argument("evidence", type=Path, help="separate directory with pins.json and TARGET.json results")
    args = parser.parse_args()
    try:
        prepare(args.directory, args.revision, args.evidence)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, tarfile.TarError,
            zipfile.BadZipFile) as error:
        parser.error(str(error))
    print("Prepared unsigned SHA256SUMS. No signing or publication performed.")
