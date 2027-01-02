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
from datetime import datetime, timezone
from pathlib import Path
from tempfile import TemporaryDirectory


BINARY = "seatwise.exe" if os.name == "nt" else "seatwise"
BASELINE = "fa7a88445b5ed92648a5b6d87fd1fd788bedf433"
# The v0.2.0 synthetic People export, with LF line endings.
SAMPLE_SHA256 = "f3179dc771e4b19021d0c0318bbe84495a2d7d8cc5be30e092acc7bed6b2874f"
SAMPLE_COUNTS = {"audited": 12, "changes": 3, "reviews": 4, "keeps": 5, "quarantined": 0}
# Canonical JSON from the pinned v0.2.0 CLI, using the synthetic directory and prepaid policy below.
PROTECTED_REPORTS = {
    "summary": "11d497a76aa2f799a1b29caf62397834e795e09c8a450cfa47bfadbc5d1ad83e",
    "records": "8362f9a22bf0d309c603a8066c066c70010ef4a59f24b314847d1323204327d9",
}
# Frozen workshop inputs from 4b0fa26, normalized to LF on every platform.
WORKSHOP = {
    "connector.toml": "b7f29fc0cb8fd89f52bc89407b6475ee56fee6bd19d076ac3f177bfcfbdbd031",
    "connector.roster.csv": "46f9d21420c0072ea7d3b710c47aa2cc5feb5d0e1e3ef469f90e72f1b538841e",
    "connector.signals.csv": "903a112652f0a42ed92fca8c72611987d9c94927c9f0386fe24b316d9fa91472",
    "connector.signals-v2.csv": "708b7063e6462a8fbe3e7c28353f48e5023406086d1c3d615a4db7bf8e8ddbc1",
    "connector.grants.csv": "ad0f6c3bd1104ee8c910b4da43f9a75398cf5a29283d84671a5661a3b2624ebb",
}
WORKSHOP_OUTPUTS = {
    "joined.csv": "1f801363499291314b76e58779c7a8050991bd66ba4523588ca21bcb20ec893a",
    "collector.json": "76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7",
    "blank-v2.csv": "888490ba0c8bd5329938673fbdf49e54d12b9d5ad35359e5f02702b9fc6d5383",
}
# Compact, key-sorted discovery documents from 262d44e, independent of the catalog.
CONNECTOR_FORMATS = {
    "collector-formats": "68dde725fd28aa446433f04fd562bde2a5292ccee780fbbf2162c15d4f71f902",
    "grant-formats": "cf55b810d37cbd332f6409a16c5dce66d64d702fa98e320b19f699396b37ee89",
}
# LF copies with only the protected activity date or assignment ID changed.
CHANGED_CANDIDATES = {
    "activity": "7a2894264f69db54bb819367b9c2730528271e020823ff9d0505bfdce7b4905f",
    "grants": "6fe4958823d2dbb19336cce92a79dba532e85c4bf658d7511428791a9943dad5",
}
# LF examples from 1ba6229. The ownership vector was calculated separately
# from the four directory grants, the map digests and normalized assignments.
PROVIDER_INPUTS = "f64b7334ff405b3f0cbbba31a159144475a4a43c8251b1976a732ac020cefcd9"
PROVIDER_PIN = "108d576d9284960e63d2150d381028a4af82e8713ba752df657336947d518716"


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


def run(binary, workspace, env, *args, refusal=None, expected=0):
    result = subprocess.run([binary, *args], cwd=workspace, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, encoding="utf-8", timeout=60)
    if result.returncode != (1 if refusal else expected) or (refusal and refusal not in result.stderr):
        raise ValueError(f"Unexpected result for {args[0]} (exit {result.returncode})")
    if args[0] != "install" and "@" in result.stdout + result.stderr:
        raise ValueError("Unexpected identity in redirected output")
    if args[:2] == ("app", "compare-connector") and (
            (not refusal and result.stderr) or (refusal and result.stdout)
            or any(s in result.stderr for s in ("demo-", "app-", "assignment-", "2025-"))):
        raise ValueError("Unexpected connector diagnostics or disclosure")
    return result.stdout


def checked_object(data):
    def unique(pairs):
        obj = dict(pairs)
        if len(obj) != len(pairs):
            raise ValueError("Duplicate field in evidence")
        return obj

    record = json.loads(data, object_pairs_hook=unique)
    if not isinstance(record, dict):
        raise ValueError("Expected one evidence object")
    return record


def workshop_inputs(directory):
    files = {}
    for name, expected in WORKSHOP.items():
        path = directory / "examples" / name
        if path.is_symlink() or not path.is_file() or path.stat().st_size > 2048:
            raise ValueError(f"Expected the synthetic workshop file {name}")
        data = path.read_bytes().replace(b"\r\n", b"\n")
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"Unexpected workshop contents: {name}")
        files[name] = data
    return files


def workshop_result(source, catalog, changed):
    result = {
        "kind": "connector_comparison", "version": 1, "catalog_version": catalog,
        "assignments": 4, "matches": not changed,
    }
    if source == "grants":
        result.update(format="grants-v1", layout="bound-flat", candidate_reconciled=True,
                      changed_authorities=int(changed))
    else:
        result.update(format="signals-v1-to-v2", changed_assignments=int(changed))
    return result


def connector_evidence(version, catalog):
    # Independent v1 reference vectors. Only the release and catalog vary.
    if type(catalog) is not int or not 1 <= catalog <= 0xffffffff:
        raise ValueError("Invalid workshop catalog revision")
    policy = {
        "plan": "unknown", "owner": "hybrid", "max_changes": 25, "coverage_days": 120,
        "email": "email", "license": "license", "protected": "protected", "assigned": "assigned_on",
        "signals": ["last_use", "last_login"], "days": 90, "grace_days": 30,
        "licenses": {
            "basic": {"inactive": "keep", "target": None, "premium_activity": None},
            "pro": {"inactive": "downgrade", "target": "basic", "premium_activity": "last_export"},
        },
    }

    def reference(key, period, name):
        context = ["seatwise-connector-reference-v1", version, catalog,
                   [1, "custom", "workshop", "demo-team"], policy, ["bound-flat"], {}, None, None,
                   key, "2026-01-31", period, WORKSHOP["connector.roster.csv"], None, WORKSHOP[name]]
        return hashlib.sha256(json.dumps(context, separators=(",", ":")).encode("ascii")).hexdigest()

    evidence = {
        "catalog_version": catalog, "assignments": 4, "outputs": WORKSHOP_OUTPUTS,
        "formats": CONNECTOR_FORMATS,
        "activity_reference": reference("signals-v1-to-v2", 120, "connector.signals.csv"),
        "grants_reference": reference("bound-flat", None, "connector.grants.csv"),
        "changed_assignments": 1, "changed_authorities": 1, "substitutions_refused": 2,
        "comparisons": {},
    }
    for source, name in (("activity", "connector.signals-v2.csv"), ("grants", "connector.grants.csv")):
        for changed, verdict in ((False, "match"), (True, "difference")):
            digest = CHANGED_CANDIDATES[source] if changed else WORKSHOP[name]
            context = ["seatwise-connector-comparison-v1", evidence[f"{source}_reference"], digest,
                       workshop_result(source, catalog, changed), None]
            material = json.dumps(context, sort_keys=True, separators=(",", ":")).encode("ascii")
            evidence["comparisons"][f"{source}_{verdict}"] = hashlib.sha256(material).hexdigest()
    return evidence


def check_connectors(installed, workspace, env, version, files):
    def app(*args, **kwargs):
        return run(installed, workspace, env, "app", *args, **kwargs)

    workspace.mkdir()
    for command, digest in CONNECTOR_FORMATS.items():
        description = checked_object(app(command, "--json"))
        data = json.dumps(description, sort_keys=True, separators=(",", ":")).encode("ascii")
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"Connector format contract changed: {command}")
    if any(workspace.iterdir()):
        raise ValueError("Connector discovery wrote files before setup")
    (workspace / "seatwise.d").mkdir()
    (workspace / "examples").mkdir()
    profile = workspace / "seatwise.d/workshop.toml"
    profile.write_bytes(files["connector.toml"])
    for name, data in files.items():
        (workspace / "examples" / name).write_bytes(data)

    catalog = checked_object(app("check", "workshop", "--json"))["catalog_version"]
    evidence = connector_evidence(version, catalog)
    common = ("workshop", "--roster", "examples/connector.roster.csv", "--as-of", "2026-01-31")
    period = ("--period", "120")
    join = ("import", *common, *period, "--format", "signals-v1", "--report", "examples/connector.signals.csv")
    app(*join, "--out", "joined.csv")
    app("check", "workshop", "--collector-spec", "collector.json")
    app("template", *common, *period, "--format", "signals-v2", "--out", "blank-v2.csv")
    for name, digest in WORKSHOP_OUTPUTS.items():
        path = workspace / name
        if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Workshop output changed: {name}")

    verified = app(*join, "--verify", "joined.csv")
    if "Exact CSV match: 4 assignments" not in verified or WORKSHOP_OUTPUTS["joined.csv"] not in verified:
        raise ValueError("Could not reproduce the saved workshop inventory")
    changed_csv = (workspace / "joined.csv").read_bytes().replace(b"2025-10-09", b"2025-10-08")
    (workspace / "changed.csv").write_bytes(changed_csv)
    if (app(*join, "--verify", "changed.csv", refusal="differs from the rebuilt import")
            or (workspace / "changed.csv").read_bytes() != changed_csv):
        raise ValueError("Unexpected output or write while checking a changed inventory")

    for source, key, original, candidate, change in (
        ("activity", "signals-v1-to-v2", "connector.signals.csv", "connector.signals-v2.csv",
         (b"2025-10-09", b"2025-10-08")),
        ("grants", "bound-flat", "connector.grants.csv", "connector.grants.csv",
         (b"assignment-9", b"other-9")),
    ):
        pin = evidence[f"{source}_reference"]
        grants = source == "grants"
        args = ("compare-connector", *common, "--json", "--format", key, "--candidate", "candidate.csv")
        if not grants:
            args += period
        reference = ("--reference", f"examples/{original}")
        guard = ("--expect-reference-pin", pin)
        path = workspace / "candidate.csv"

        def compare(expected, *options):
            output = app(*args, *reference, *options, expected=0 if expected["matches"] else 3)
            if json.dumps(checked_object(output), sort_keys=True) != json.dumps(expected, sort_keys=True):
                raise ValueError(f"Unexpected workshop comparison: {key}")

        for changed, verdict in ((False, "match"), (True, "difference")):
            data = files[candidate].replace(*change) if changed else files[candidate]
            path.write_bytes(data)
            expected = dict(workshop_result(source, catalog, changed), version=2, seatwise_version=version,
                            as_of="2026-01-31", period=None if grants else 120, reference_pin=pin,
                            reference_checked=changed, candidate_sha256=hashlib.sha256(data).hexdigest())
            compare(expected, *(guard if changed else ("--show-reference-pin",)))
            exact = evidence["comparisons"][f"{source}_{verdict}"]
            frozen = dict(expected, version=4, comparison_pin=exact, reference_checked=True)
            compare(dict(frozen, comparison_checked=False), *guard, "--show-comparison-pin")
            compare(dict(frozen, comparison_checked=True), *guard, "--expect-comparison-pin", exact)
            if not changed:
                crlf = data.replace(b"\n", b"\r\n")
                path.write_bytes(crlf)
                compare(dict(expected, reference_checked=True, candidate_sha256=hashlib.sha256(crlf).hexdigest()),
                        *guard)
                app(*args, *reference, "--expect-comparison-pin", exact, refusal="connector comparison changed")
        (workspace / "replacement.csv").write_bytes(files[original].replace(*change))
        app(*args, "--reference", "replacement.csv", *guard, refusal="connector reference changed")
    if workshop_inputs(workspace) != files or profile.read_bytes() != files["connector.toml"]:
        raise ValueError("Workshop reference files changed during comparison")
    return evidence


def example_files(guide, heading, paths):
    _, marker, section = guide.partition(f"### Compare {heading}\n")
    section = section.split("\n### ", 1)[0]
    files = {}
    for language, names in paths.items():
        blocks = section.split(f"```{language}\n")[1:]
        if not marker or len(blocks) != len(names):
            raise ValueError(f"Check the documented {heading} example")
        for name, block in zip(names, blocks):
            files[name] = block.split("```", 1)[0]
    return files


def provider_inputs(directory):
    path = directory / "docs/applications.md"
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 2 * 1024 * 1024:
        raise ValueError("Expected the application guide with synthetic provider examples")
    guide = path.read_text(encoding="utf-8")
    files = example_files(guide, "direct Entra app roles", {
        "toml": ("seatwise.d/art.toml", "art-map.toml"),
        "csv": ("art.csv", "art-roles.csv", "art-members.csv"),
    })
    files.update(example_files(guide, "Entra assignment groups", {
        "csv": ("art-roles.csv", "art-members.csv"), "json": ("art-groups.json",),
    }))
    files.update(example_files(guide, "direct Okta app users", {
        "toml": ("seatwise.d/desk.toml", "desk-map.toml"),
        "csv": ("desk.csv", "desk-grants.csv", "desk-members.csv"), "json": ("desk-users.json",),
    }))
    if hashlib.sha256(json.dumps(files, sort_keys=True).encode("ascii")).hexdigest() != PROVIDER_INPUTS:
        raise ValueError("Unexpected provider example contents")
    return files


def require_directory_evidence(directory, run, key, report, setting="direct_check"):
    mapping = f"{key}-map.toml"
    pin = hashlib.sha256((directory / mapping).read_bytes()).hexdigest()
    with (directory / f"seatwise.d/{key}.toml").open("a", encoding="ascii") as profile:
        profile.write(f'\n[{setting}]\nmap="{mapping}"\nmap_sha256="{pin}"\nreport="{report}"\n')
    output = run("app", "check", key, "--json")
    if not checked_object(output).get(setting) or any(v in output for v in (pin, mapping, report)):
        raise ValueError("Missing or over-disclosed directory assignment settings")
    run("audit", "--app", key)


def check_provider_schedule(directory, run, files):
    today = datetime.now(timezone.utc).date().isoformat()
    for name, data in files.items():
        data = data.replace("2026-12-20", today).replace("2026-12-18", today)
        (directory / name).write_bytes(data.encode("ascii"))
    require_directory_evidence(directory, run, "art", "art-groups.json", "group_check")
    require_directory_evidence(directory, run, "desk", "desk-users.json")
    check = ("app", "check", "--all", "--json")
    pins = checked_object(run(*check, "--show-ownership-pin", "--show-settings-pin"))
    if not pins["ready"] or pins["ownership_pin"] != PROVIDER_PIN:
        raise ValueError("Provider ownership differs from the reviewed assignments")
    guard = ("--expect-ownership-pin", PROVIDER_PIN, "--expect-settings-pin", pins["settings_pin"])
    report = directory / "provider-schedule.json"
    audit = ("audit", "--all", "--scheduled", *guard, "--export", report.name)
    blocked = 0
    for name, old, new in (("art-groups.json", b"link-A", b"link-C"),
                           ("desk-users.json", b"PROVISIONED", b"ACTIVE")):
        path = directory / name
        original = path.read_bytes()
        path.write_bytes(original.replace(old, new))
        changed = checked_object(run(*check, *guard, expected=3))
        if (changed["blocked_at"] != "grant_continuity" or changed["mapped_reconciled"] is not True
                or changed["ownership_pin"] is not None or changed["settings_pin"] is not None
                or changed["scheduled_attention"] is not None or changed["ready"] is not False
                or run(*audit, expected=1) or report.exists()):
            raise ValueError("Changed provider assignments must block the schedule without a pin or report")
        blocked += 1
        path.write_bytes(original)
    run(*audit)
    data = report.read_bytes()
    totals = checked_object(data)["totals"]
    if totals["audited"] != 4 or totals["keeps"] != 4 or b"@" in data or PROVIDER_PIN.encode() in data:
        raise ValueError("Expected an aggregate report for four restored assignments")
    return {"ownership_pin": pins["ownership_pin"], "blocked": blocked, "audited": totals["audited"]}


def protected_workspace(folder, people):
    folder.mkdir()
    (folder / "people.csv").write_bytes(people)
    (folder / "studio.toml").write_text("""version = 1
mode = "audit_only"
figma_plan = "organization"
[policies]
protected_groups = ["On call"]
minimum_seat_by_department = { Engineering = "Dev" }
[billing]
model = "prepaid"
currency = "USD"
monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
purchased = { full = 8, dev = 2, collab = 2 }
""", encoding="ascii")
    names = "avery blake casey devon emery finley gray harper indy jules kai lee".split()
    rows = ["as_of,email,figma_user_id,email_verified,department,groups"]
    for user_id, name in enumerate(names, 100):
        domain = "example.net" if name == "harper" else "example.com"
        department = "Engineering" if name == "emery" else "Studio"
        groups = "On call" if name == "casey" else "-"
        rows.append(f"2026-12-20,{name}@{domain},{user_id},true,{department},{groups}")
    (folder / "directory.csv").write_text("\n".join(rows) + "\n", encoding="ascii")


def check_upgrade(home, candidate, pin, previous, old_pin, people, provider_files):
    env, installed = environment(home)
    workspace = home / "existing workspace"
    workspace.mkdir()
    installed.parent.mkdir(parents=True)
    shutil.copy2(previous, installed)
    check_file(installed, old_pin)
    (workspace / "people.csv").write_bytes(people)

    def cli(*args):
        return run(installed, workspace, env, *args)

    def audit(label, *args, folder=workspace):
        results = {}
        for level in ("summary", "records"):
            name = f"{label}-{level}.json"
            run(installed, folder, env, "audit", *args, "--report-details", level, "--export", name)
            results[level] = checked_object((folder / name).read_bytes())
        return results

    studio = workspace / "protected"
    policy = ["--config", "studio.toml"]

    def protected_audit(label, *args):
        reports = audit(label, *args, "--departments", folder=studio)
        digests = {
            k: hashlib.sha256(json.dumps(v, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
            for k, v in reports.items()
        }
        if digests != PROTECTED_REPORTS:
            raise ValueError(f"Protected Figma decisions or prepaid terms changed during {label}")
        return digests

    if cli("--version").strip() != "seatwise 0.2.0":
        raise ValueError("Expected the pinned v0.2.0 upgrade baseline")
    cli("init", "--defaults")
    sample = ["people.csv", "--as-of", "2026-12-20"]
    before = audit("before", *sample)
    counts = {k: before["summary"][k] for k in SAMPLE_COUNTS}
    if counts != SAMPLE_COUNTS:
        raise ValueError("Unexpected baseline audit results")
    protected_workspace(studio, people)
    direct = [*sample, *policy, "--directory", "directory.csv"]
    protected = protected_audit("before", *direct)
    originals = {p: p.read_bytes() for p in workspace.rglob("*") if p.is_file()}
    backup = installed.with_name("seatwise.previous" + installed.suffix)
    run(candidate, workspace, env, "install", "--upgrade-from", old_pin)
    check_file(installed, pin)
    check_file(backup, old_pin)
    if audit("after", *sample) != before:
        raise ValueError("Existing Figma policy produced different results after upgrade")
    cli("app", "add", "figma", "--config", "seatwise.toml", "--csv", *sample)
    if audit("named", "--app", "figma") != before:
        raise ValueError("Named Figma profile changed the previous results")
    protected_audit("after", *direct)
    run(installed, studio, env, "app", "add", "figma", "--name", "design", *policy,
        "--figma-directory", "directory.csv", "--csv", *sample)
    protected_audit("named", "--app", "design")
    cli("history", "--report", "before-summary.json", "--dashboard", "history.html")
    run(installed, studio, env, "history", "--report", "before-summary.json", "--dashboard", "history.html")
    for folder in (workspace, studio):
        html = (folder / "history.html").read_text(encoding="utf-8").lower()
        if "2026-12-20" not in html or any(
                s in html for s in ("example.com", "example.net", "engineering", "studio", "on call")):
            raise ValueError("Unexpected dashboard for the previous summary")

    directory = workspace / "provider schedule"
    (directory / "seatwise.d").mkdir(parents=True)

    def provider(*args, **kwargs):
        return run(installed, directory, env, *args, **kwargs)

    evidence = check_provider_schedule(directory, provider, provider_files)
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
    protected_audit("reinstalled", "--app", "design")
    restored = checked_object(provider("app", "check", "--all", "--expect-ownership-pin", PROVIDER_PIN, "--json"))
    if restored["ready"] is not True or restored["ownership_pin"] is not None:
        raise ValueError("Reinstall did not preserve the reviewed provider schedule")
    evidence["reinstalled"] = True
    run(candidate, workspace, env, "install", "--rollback-to", old_pin)
    run(candidate, workspace, env, "install", "--remove", pin,
        refusal="installed executable no longer matches this archive")
    check_file(installed, old_pin)
    protected_audit("rollback", *direct)
    if backup.exists() or audit("rollback", *sample) != before or any(
            p.read_bytes() != data for p, data in originals.items()):
        raise ValueError("Rollback did not restore the previous installation and data")
    return counts, evidence, protected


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
    files = workshop_inputs(directory)
    provider_files = provider_inputs(directory)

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
        connectors = check_connectors(installed, home / "connector workshop", env, version, files)
        run(candidate, home, env, "install", refusal="without overwriting")
        run(candidate, home, env, "install", "--remove", old_pin, refusal="SHA-256 for --remove")
        check_file(installed, pin)
        run(candidate, home, env, "install", "--remove", pin)
        if any(installed.parent.iterdir()):
            raise ValueError("Fresh removal left installation files behind")
    with TemporaryDirectory(prefix="seatwise upgrade ") as temp:
        counts, providers, protected = check_upgrade(
            Path(temp).resolve(), candidate, pin, previous, old_pin, people, provider_files)
    return {
        "kind": "installation_rehearsal", "version": 7, "os": sys.platform,
        "machine": platform.machine(), "revision": revision, "candidate": version,
        "binary_sha256": pin.lower(), "baseline": "0.2.0", "baseline_sha256": old_pin.lower(),
        "audit": counts, "removal": {"fresh": True, "preserved_upgrade": True, "reinstalled": True},
        "connectors": connectors, "provider_schedule": providers, "protected_reports": protected,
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
