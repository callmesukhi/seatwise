"""Rehearse verified native builds in temporary homes without a checkout or build tools."""

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


BINARY = "seatwise.exe" if os.name == "nt" else "seatwise"
BASELINE = "fa7a88445b5ed92648a5b6d87fd1fd788bedf433"
# The v0.2.0 synthetic People export, with LF line endings.
SAMPLE_SHA256 = "f3179dc771e4b19021d0c0318bbe84495a2d7d8cc5be30e092acc7bed6b2874f"
SAMPLE_COUNTS = {"audited": 12, "changes": 3, "reviews": 4, "keeps": 5, "quarantined": 0}


def check_file(path, expected):
    if path.is_symlink() or not path.is_file():
        raise ValueError("Expected a regular executable")
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected.lower():
        raise ValueError("Executable differs from the independently supplied SHA-256")


def environment(home):
    # Don't inherit credentials, toolchains or the user's installation paths.
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR") if k in os.environ}
    env.update({key: str(home) for key in (
        "HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TMP", "TEMP", "TMPDIR")})
    folder = home / ("Seatwise" if os.name == "nt" else ".local") / "bin"
    env["PATH"] = str(folder)
    return env, folder / BINARY


def run(binary, workspace, env, *args, refusal=None):
    result = subprocess.run([binary, *args], cwd=workspace, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, encoding="utf-8", timeout=60)
    if result.returncode != (1 if refusal else 0) or (refusal and refusal not in result.stderr):
        raise ValueError(f"Unexpected result for {args[0]} (exit {result.returncode})")
    if args[0] != "install" and "@" in result.stdout + result.stderr:
        raise ValueError("Unexpected identity in redirected output")
    return result.stdout


def check_upgrade(home, candidate, pin, previous, old_pin, people):
    env, installed = environment(home)
    workspace = home / "existing workspace"
    workspace.mkdir()
    installed.parent.mkdir(parents=True)
    shutil.copy2(previous, installed)
    check_file(installed, old_pin)
    (workspace / "people.csv").write_bytes(people)

    def cli(*args):
        return run(installed, workspace, env, *args)

    def audit(label, *args):
        results = {}
        for level in ("summary", "records"):
            name = f"{label}-{level}.json"
            cli("audit", *args, "--report-details", level, "--export", name)
            results[level] = json.loads((workspace / name).read_bytes())
        return results

    if cli("--version").strip() != "seatwise 0.2.0":
        raise ValueError("Expected the pinned v0.2.0 upgrade baseline")
    cli("init", "--defaults")
    sample = ["people.csv", "--as-of", "2026-12-20"]
    before = audit("before", *sample)
    counts = {k: before["summary"][k] for k in SAMPLE_COUNTS}
    if counts != SAMPLE_COUNTS:
        raise ValueError("Unexpected baseline audit results")
    originals = {p: p.read_bytes() for p in workspace.iterdir()}
    backup = installed.with_name("seatwise.previous" + installed.suffix)
    run(candidate, workspace, env, "install", "--upgrade-from", old_pin)
    check_file(installed, pin)
    check_file(backup, old_pin)
    if audit("after", *sample) != before:
        raise ValueError("Existing Figma policy produced different results after upgrade")
    cli("app", "add", "figma", "--config", "seatwise.toml", "--csv", *sample)
    if audit("named", "--app", "figma") != before:
        raise ValueError("Named Figma profile changed the previous results")
    cli("history", "--report", "before-summary.json", "--dashboard", "history.html")
    html = (workspace / "history.html").read_text(encoding="utf-8")
    if "2026-12-20" not in html or "example.com" in html:
        raise ValueError("Unexpected dashboard for the previous summary")

    saved = {p: p.read_bytes() for p in workspace.rglob("*") if p.is_file()}
    run(candidate, workspace, env, "install", "--remove", pin)
    if (installed.exists() or installed.is_symlink()
            or set(installed.parent.iterdir()) != {backup}
            or {p: p.read_bytes() for p in workspace.rglob("*") if p.is_file()} != saved):
        raise ValueError("Removal must leave the previous executable and workspace intact")
    check_file(backup, old_pin)
    run(candidate, workspace, env, "install")
    check_file(installed, pin)
    check_file(backup, old_pin)
    if audit("reinstalled", "--app", "figma") != before:
        raise ValueError("Reinstall changed the existing subscription's results")
    run(candidate, workspace, env, "install", "--rollback-to", old_pin)
    run(candidate, workspace, env, "install", "--remove", pin,
        refusal="installed executable no longer matches this archive")
    check_file(installed, old_pin)
    if backup.exists() or audit("rollback", *sample) != before or any(
            p.read_bytes() != data for p, data in originals.items()):
        raise ValueError("Rollback did not restore the previous installation and data")
    return counts


def rehearse(directory, version, revision, pin, previous, old_pin, sample):
    candidate = directory / BINARY
    check_file(candidate, pin)
    check_file(previous, old_pin)
    if (not re.fullmatch("[0-9a-f]{40}", revision)
            or (directory / "REVISION").read_text(encoding="ascii") != revision + "\n"):
        raise ValueError("Unexpected candidate revision")
    if (directory / "BINARY.sha256").read_bytes() != f"{pin.lower()}  {BINARY}\n".encode("ascii"):
        raise ValueError("Unexpected candidate checksum file")
    people = sample.read_bytes()
    if hashlib.sha256(people.replace(b"\r\n", b"\n")).hexdigest() != SAMPLE_SHA256:
        raise ValueError("Expected the v0.2.0 synthetic People sample")

    with TemporaryDirectory(prefix="seatwise clean ") as temp:
        home = Path(temp).resolve()
        env, installed = environment(home)
        run(candidate, home, env, "install")
        check_file(installed, pin)
        if run(installed, home, env, "--version").strip() != f"seatwise {version}":
            raise ValueError("Unexpected installed version")
        empty = home / "first run"
        empty.mkdir()
        demo = run(installed, empty, env, "demo")
        if ("17 assignments | 5 proposals | 5 need review | 7 kept" not in demo
                or "raise next month's bill by USD 4.50" not in demo or any(empty.iterdir())):
            raise ValueError("Installed CLI failed the offline portfolio demo")
        run(candidate, home, env, "install", refusal="without overwriting")
        run(candidate, home, env, "install", "--remove", old_pin, refusal="SHA-256 for --remove")
        check_file(installed, pin)
        run(candidate, home, env, "install", "--remove", pin)
        if any(installed.parent.iterdir()):
            raise ValueError("Fresh removal left installation files behind")
    with TemporaryDirectory(prefix="seatwise upgrade ") as temp:
        counts = check_upgrade(Path(temp).resolve(), candidate, pin, previous, old_pin, people)
    return {
        "kind": "installation_rehearsal", "version": 2, "os": sys.platform,
        "machine": platform.machine(), "revision": revision, "candidate": version,
        "binary_sha256": pin.lower(), "baseline": "0.2.0", "baseline_sha256": old_pin.lower(),
        "audit": counts, "removal": {"fresh": True, "preserved_upgrade": True, "reinstalled": True},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="verified extracted candidate directory")
    parser.add_argument("version", help="expected Seatwise version without v")
    parser.add_argument("revision", help="reviewed full source SHA")
    parser.add_argument("sha256", help="independently verified candidate executable SHA-256")
    parser.add_argument("previous", type=Path, help="verified extracted v0.2.0 directory")
    parser.add_argument("previous_sha256", help="independently verified v0.2.0 executable SHA-256")
    args = parser.parse_args()
    try:
        if (args.previous / "REVISION").read_text(encoding="ascii").strip() != BASELINE:
            raise ValueError("Expected the v0.2.0 revision")
        result = rehearse(args.candidate.absolute(), args.version, args.revision, args.sha256,
                          args.previous.absolute() / BINARY, args.previous_sha256,
                          args.previous / "examples/people.sample.csv")
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    print(json.dumps(result, sort_keys=True))
