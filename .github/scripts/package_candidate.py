"""Package a native Seatwise install and exercise the extracted files offline."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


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
    "docs/first-audit.md",
    "docs/reports.md",
    "docs/figma-direct.md",
    "docs/okta.md",
    "docs/entra.md",
    "docs/approvals.md",
    "docs/releasing.md",
    "examples/audit.rs",
    "examples/people.sample.csv",
    "examples/seatwise.toml",
)


def smoke_test(directory, binary, version):
    def run(*args):
        return subprocess.check_output(
            [directory / binary, *args], cwd=directory, encoding="utf-8"
        )

    if run("--version").strip() != f"seatwise {version}":
        raise SystemExit("Unexpected version in candidate archive")
    sample = ["examples/people.sample.csv", "--config", "examples/seatwise.toml"]
    run("doctor", *sample)
    output = run(
        "audit", *sample, "--as-of", "2026-12-20", "--show", "summary",
        "--export", "summary.json",
    )
    saved = (directory / "summary.json").read_text(encoding="utf-8")
    report = json.loads(saved)
    expected = {
        "audited": 12,
        "changes": 3,
        "reviews": 4,
        "keeps": 5,
        "excluded": 0,
        "quarantined": 0,
        "detail_level": "summary",
    }
    if any(report.get(key) != value for key, value in expected.items()):
        raise SystemExit("Unexpected sample audit totals or detail level")
    if "@" in output or "@" in saved or "recommendations" in report:
        raise SystemExit("Individual results in sample summary")
    print(output)


def package(target):
    windows = os.name == "nt"
    binary = "seatwise.exe" if windows else "seatwise"
    installed = Path("target/install/bin") / binary
    _, version = subprocess.check_output([installed, "--version"], text=True).split()
    revision = os.environ["GITHUB_SHA"]
    name = f"seatwise-{version}-{revision[:12]}-{target}"
    output = Path("target/candidate")
    output.mkdir()

    with TemporaryDirectory() as temp:
        bundle = Path(temp) / name
        for path in FILES:
            destination = bundle / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
        shutil.copy2(installed, bundle / binary)
        (bundle / "REVISION").write_text(revision + "\n", encoding="ascii")
        archive = Path(
            shutil.make_archive(
                str(output / name), "zip" if windows else "gztar", root_dir=temp, base_dir=name
            )
        )

    with TemporaryDirectory() as temp:
        shutil.unpack_archive(archive, temp)
        smoke_test(Path(temp) / name, binary, version)

    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    checksum = f"{digest}  {archive.name}\n"
    (output / f"{archive.name}.sha256").write_bytes(checksum.encode("ascii"))
    print(checksum, end="")


if __name__ == "__main__":
    package(sys.argv[1])
