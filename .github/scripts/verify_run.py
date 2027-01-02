"""Download and check all four candidate archives from one reviewed GitHub Actions run."""

import argparse
import hashlib
import io
import json
import re
import shutil
import subprocess
import tarfile
import zipfile
from pathlib import Path
from tempfile import TemporaryDirectory

from verify_archive import reviewed_files, source_version, verify
from verify_download import TARGETS, archive_name


REPOSITORY = "callmesukhi/seatwise"
WORKFLOW = ".github/workflows/release-candidate.yml"
MAX_BYTES = 128 * 1024 * 1024


def fetch(path):
    return subprocess.check_output(
        ["gh", "api", "--hostname", "github.com", f"/repos/{REPOSITORY}/actions/{path}"],
        timeout=120,
    )


def check_run(run_id, revision):
    run = json.loads(fetch(f"runs/{run_id}"))
    if (run["id"] != run_id or run["path"] != WORKFLOW
            or run["repository"]["full_name"] != REPOSITORY
            or run["head_repository"]["id"] != run["repository"]["id"]
            or run["head_repository"]["full_name"] != REPOSITORY
            or run["head_branch"] != "main" or run["head_sha"] != revision
            or run["event"] != "workflow_dispatch" or run["run_attempt"] != 1
            or run["status"] != "completed" or run["conclusion"] != "success"):
        raise ValueError("Expected a successful first-attempt release candidate run on the reviewed main commit")
    return run["repository"]["id"]


def artifacts(run_id, revision):
    repo_id = check_run(run_id, revision)
    listing = json.loads(fetch(f"runs/{run_id}/artifacts"))
    records = listing["artifacts"]
    if (listing["total_count"] != len(TARGETS) or len(records) != len(TARGETS)
            or {a["name"] for a in records} != {f"seatwise-{t}" for t in TARGETS}
            or len({a["id"] for a in records}) != len(TARGETS)):
        raise ValueError("Expected exactly one artifact per candidate target")
    for item in records:
        run = item["workflow_run"]
        if (run["id"] != run_id or run["head_sha"] != revision or run["head_branch"] != "main"
                or run["repository_id"] != repo_id or run["head_repository_id"] != repo_id
                or type(item["id"]) is not int or item["id"] <= 0 or item["expired"] is not False
                or not 0 < item["size_in_bytes"] <= MAX_BYTES
                or not re.fullmatch(r"sha256:[0-9a-f]{64}", item["digest"])):
            raise ValueError("Invalid, unrelated or expired candidate artifact")
    return {a["name"].removeprefix("seatwise-"): a for a in records}


def download(item, directory, filename):
    data = fetch(f"artifacts/{item['id']}/zip")
    if (len(data) != item["size_in_bytes"]
            or "sha256:" + hashlib.sha256(data).hexdigest() != item["digest"]):
        raise ValueError("Actions ZIP does not match the GitHub artifact digest or size")
    with zipfile.ZipFile(io.BytesIO(data)) as wrapper:
        expected = {filename: MAX_BYTES, filename + ".sha256": 512}
        if len(wrapper.infolist()) != len(expected):
            raise ValueError("Expected only the archive and its checksum in the Actions ZIP")
        for entry in wrapper.infolist():
            limit = expected.pop(entry.orig_filename, 0)
            if (not 0 < entry.file_size <= limit or entry.flag_bits & 1
                    or (entry.external_attr >> 16) & 0o170000 not in (0, 0o100000)):
                raise ValueError("Unexpected member in the Actions ZIP")
            with wrapper.open(entry) as source, (directory / entry.orig_filename).open("xb") as output:
                shutil.copyfileobj(source, output)


def collect(run_id, revision, destination):
    if run_id <= 0 or destination.exists() or destination.is_symlink():
        raise ValueError("Supply a positive run ID and a new output directory")
    sources = reviewed_files(revision)
    version = source_version(sources)
    records = artifacts(run_id, revision)
    results = {}
    with TemporaryDirectory() as temp:
        staging = Path(temp)
        for target in TARGETS:
            item = records[target]
            _, filename = archive_name(version, revision, target)
            download(item, staging, filename)
            _, digest, _, binary = verify(staging, revision, target, sources)
            results[target] = {
                "artifact_id": item["id"], "actions_zip_sha256": item["digest"].removeprefix("sha256:"),
                "archive_sha256": digest, "binary_sha256": binary,
            }
        # The artifacts endpoint doesn't identify which attempt produced each file.
        check_run(run_id, revision)
        shutil.copytree(staging, destination)
    return {
        "kind": "candidate_download", "version": 1, "repository": REPOSITORY, "run_id": run_id,
        "revision": revision, "candidate": version, "targets": results,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id", type=int, help="reviewed release-candidate run ID from the Actions URL")
    parser.add_argument("revision", help="independently reviewed full commit SHA")
    parser.add_argument("destination", type=Path, help="new directory for all four verified archives and checksums")
    args = parser.parse_args()
    try:
        receipt = collect(args.run_id, args.revision, args.destination)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError,
            tarfile.TarError, zipfile.BadZipFile) as error:
        parser.error(str(error))
    print(json.dumps(receipt, sort_keys=True))
