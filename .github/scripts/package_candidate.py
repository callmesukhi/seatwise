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
    "examples/custom.toml",
    "examples/licenses.sample.csv",
    "examples/provider.rs",
    "examples/people.sample.csv",
    "examples/seatwise.toml",
)

# Select MIT where offered, Apache-2.0 for openssl and ryu. Review exceptions
# and additional required notices against the crate contents on lockfile changes.
CRATE_NOTICES = {
    "bytes": ("LICENSE",),
    "console": ("LICENSE",),
    "dialoguer": ("LICENSE",),
    "linux-raw-sys": ("LICENSE-MIT", "COPYRIGHT"),
    "openssl": ("LICENSE-APACHE", "LICENSE"),
    "rawzip": ("LICENSE.txt",),
    "rustix": ("LICENSE-MIT", "COPYRIGHT"),
    "ryu": ("LICENSE-APACHE",),
    "schannel": ("LICENSE.md",),
    "security-framework": ("LICENSE-MIT", "THIRD_PARTY"),
    "strsim": ("LICENSE",),
    "unicode-ident": ("LICENSE-MIT", "LICENSE-UNICODE"),
    "unicode-width": ("LICENSE-MIT", "COPYRIGHT"),
    "ureq-proto": ("LICENSE-MIT.txt",),
}


def write_notices(bundle, metadata):
    sections = []
    for crate in metadata["packages"]:
        if crate["id"] == metadata["resolve"]["root"]:
            continue
        name = crate["name"]
        label = f"{name} {crate['version']}"
        if crate["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise SystemExit(f"Unreviewed source for {label}")
        root = Path(crate["manifest_path"]).parent
        files = {path.name.lower(): path for path in root.iterdir()}
        for filename in CRATE_NOTICES.get(name, ("LICENSE-MIT",)):
            path = files.get(filename.lower())
            if not path or path.is_symlink() or not path.is_file():
                raise SystemExit(f"Missing or invalid {filename} for {label}")
            text = path.read_bytes()
            if not text.strip():
                raise SystemExit(f"Empty {filename} for {label}")
            sections.append(f"== {label} / {path.name} ==\n\n".encode() + text)

    if not sections:
        raise SystemExit("No dependency notices found")
    (bundle / "THIRD-PARTY-NOTICES.txt").write_bytes(b"\n\n".join(sections))
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], encoding="utf-8").strip()
    shutil.copyfile(
        Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html",
        bundle / "RUST-STD-NOTICES.html",
    )


def smoke_test(directory, binary, version):
    def run(*args):
        return subprocess.check_output(
            [directory / binary, *args], cwd=directory, encoding="utf-8"
        )

    for filename in ("THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"):
        if not (directory / filename).stat().st_size:
            raise SystemExit(f"Empty {filename} in candidate archive")
    if run("--version").strip() != f"seatwise {version}":
        raise SystemExit("Unexpected version in candidate archive")
    sample = ["examples/people.sample.csv", "--config", "examples/seatwise.toml"]
    doctor = run("doctor", *sample)
    if "People CSV: 12 imported, 0 quarantined" not in doctor or "@" in doctor:
        raise SystemExit("Unexpected sample import results")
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
    (directory / "seatwise.d").mkdir()
    shutil.copyfile(directory / "examples/custom.toml", directory / "seatwise.d/demo.toml")
    run("app", "add", "figma", "--config", "examples/seatwise.toml", "--csv",
        "examples/people.sample.csv", "--as-of", "2026-12-20")
    portfolio = run("audit", "--all", "--export", "portfolio.json")
    data = (directory / "portfolio.json").read_text(encoding="utf-8")
    totals = json.loads(data)["totals"]
    if totals["audited"] != 17 or totals["changes"] != 5 or "@" in data or "@" in portfolio:
        raise SystemExit("Unexpected portfolio totals or detail level")
    run("app", "history", "portfolio.json", "--dashboard", "history.html")
    run("report", "--all", "--export", "overview.html")
    html = (directory / "overview.html").read_text(encoding="utf-8")
    if "example.com" in html or "USD -4.50" not in html or "default-src 'none'" not in html:
        raise SystemExit("Unexpected dashboard privacy or financial output")
    if html != (directory / "history.html").read_text(encoding="utf-8"):
        raise SystemExit("Dashboard and portfolio summary disagree")
    print(doctor, end="")
    print(output)


def package(target, metadata):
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
        installer = "install.cmd" if windows else "install.command"
        shutil.copyfile(installer, bundle / installer)
        if not windows:
            (bundle / installer).chmod(0o755)
        write_notices(bundle, metadata)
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
        directory = Path(temp) / name
        with TemporaryDirectory() as home:
            env = dict(os.environ, HOME=home, LOCALAPPDATA=home)
            subprocess.run([str(directory / installer)], cwd=directory, env=env, check=True)
            installed = Path(home) / ("Seatwise" if windows else ".local") / "bin" / binary
            if installed.read_bytes() != (directory / binary).read_bytes():
                raise SystemExit("Installed binary differs from the release")

    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    checksum = f"{digest}  {archive.name}\n"
    (output / f"{archive.name}.sha256").write_bytes(checksum.encode("ascii"))
    print(checksum, end="")


if __name__ == "__main__":
    package(sys.argv[1], json.load(sys.stdin.buffer))
