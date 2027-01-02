"""Package a native Seatwise install and exercise the extracted files offline."""

import argparse
import csv
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import zipfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from tempfile import TemporaryDirectory

from check_install import (SAMPLE_COUNTS, check_file, check_provider_schedule, environment, example_files,
                           provider_inputs, rehearse, require_directory_evidence, run as run_isolated)
from package_manifests import homebrew_formula
from verify_archive import FILES, SOURCES, reviewed_files, verify
from verify_download import archive_name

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


def cursor_example(example):
    # Prepend the other 30 days to the guide's last-day excerpt.
    report = json.loads(example.split("```json\n")[1].split("```")[0])
    last = report["windows"][0]["pages"][0]
    start = datetime(2026, 11, 20, tzinfo=timezone.utc)
    data = []
    for offset in range(30):
        day = start + timedelta(days=offset)
        for member in last["data"]:
            row = dict(member, day=day.date().isoformat(), date=int(day.timestamp()) * 1000)
            if member["userId"] == 101 and offset == 0:
                row["isActive"] = True
            data.append(row)
    first = {"period": {"startDate": 1795132800000, "endDate": 1797724800000},
             "pagination": last["pagination"], "data": data}
    report["windows"].insert(0, {"pages": [first]})
    return json.dumps(report)


def roster_pin(output):
    pins = re.findall(r"^Roster pin: ([0-9a-f]{64})$", output, re.MULTILINE)
    if len(pins) != 1 or "@" in output:
        raise SystemExit("Expected one private roster pin without identities")
    return pins[0]


def terminal_confirmation(directory, command, initial, prompt, reply, *, timeout=20):
    import select
    import time

    env, _ = environment(directory)
    env["NO_COLOR"] = "1"
    # Keep the slave open until all output is read. Unix systems differ in
    # how a read on the master behaves when the last slave closes.
    master, slave = os.openpty()
    try:
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=slave, stdout=slave, stderr=slave)
        try:
            if initial:
                os.write(master, initial)
            output = bytearray()
            answered = False
            deadline = time.monotonic() + timeout
            while process.poll() is None or select.select([master], [], [], 0)[0]:
                if time.monotonic() >= deadline:
                    phase = "exit after" if answered else "prompt"
                    raise SystemExit(f"Timed out after {timeout}s waiting for {phase} {prompt!r}")
                if not select.select([master], [], [], 0.1)[0]:
                    continue
                output.extend(os.read(master, 4096))
                if len(output) > 65536:
                    raise SystemExit("Unexpectedly large terminal output")
                if not answered and prompt in output:
                    os.write(master, reply(output))
                    answered = True
            if not answered:
                raise SystemExit("Missing terminal confirmation")
            return process.returncode, output
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    finally:
        os.close(master)
        os.close(slave)


def check_first_workspace(directory, binary):
    with TemporaryDirectory(prefix="seatwise home ") as temp:
        home = Path(temp)
        folder = home / "Seatwise Workspace"
        command = [directory / binary, "install", "--welcome"]
        # Match the portable install timeout: the launcher verifies the archive,
        # the staged binary and the archive again before starting the child CLI.
        status, output = terminal_confirmation(
            home, command, b"3\n\n3\ny\n", b"Enter to quit:", lambda _: b"\n3\n\n\n", timeout=60)
        if (status != 0 or output.count(b"Create and open this empty folder?") != 2
                or output.count(b"Open this existing folder?") != 1
                or output.count(b"Seatwise / Applications") != 1 or b"No profiles yet" not in output
                or folder.is_symlink() or folder.stat().st_mode & 0o777 != 0o700
                or list(folder.iterdir())):
            raise SystemExit("Expected one confirmed private workspace and no automatic reopening")

        env, installed = environment(home)
        run_isolated(installed, folder, env, "init", "--defaults")
        run_isolated(installed, folder, env, "app", "add", "figma", "--name", "studio")
        prompt = b"Open this existing folder?"
        status, output = terminal_confirmation(home, [installed, "home"], b"", prompt, lambda _: b"\n")
        if status or b"Seatwise / Applications" in output or b"studio" in output:
            raise SystemExit("Declining home must not open the workspace")
        for args, initial in ((["home"], b""), ([], b":home\n")):
            status, output = terminal_confirmation(
                home, [installed, *args], initial, prompt, lambda _: b"y\n:home\n\n")
            if (status or b"studio" not in output or b"studio" in output.split(prompt)[0]
                    or output.count(prompt) != 1 or b"Already in Seatwise Workspace" not in output
                    or (home / "seatwise.d").exists()):
                raise SystemExit("Expected only the confirmed workspace, without nested reopening")

        def replace_workspace(_):
            folder.rename(home / "previous workspace")
            folder.mkdir(mode=0o700)
            return b"y\n"

        status, output = terminal_confirmation(home, [installed, "home"], b"", prompt, replace_workspace)
        if status != 1 or b"changed during confirmation" not in output or b"Seatwise / Applications" in output:
            raise SystemExit("Workspace replacement during confirmation must stop the session")


def check_figma_setup(directory, binary):
    with TemporaryDirectory(prefix="seatwise subscriptions ") as temp:
        workspace = Path(temp)
        env, _ = environment(workspace)
        command = [directory / binary, "app"]
        people = (directory / "examples/people.sample.csv").read_bytes()
        (workspace / "people.csv").write_bytes(people)
        run_isolated(command[0], workspace, env, "init", "--defaults")
        run_isolated(command[0], workspace, env, "app", "add", "figma", "--config", "seatwise.toml",
                     "--csv", "people.csv", "--as-of", "2026-12-20")
        profiles = workspace / "seatwise.d"
        previous = (profiles / "figma.toml").read_bytes()
        policy = workspace / "west.toml"
        source = workspace / "west.csv"
        answers = b"1\nfigma\n1\nwest\n:file\nwest.toml\nwest.csv\n2026-12-20\n\n"
        for case in ("policy", "inventory", "confirm"):
            policy.write_bytes(b"figma_plan='organization'\n[policies]\nprotected_users=['casey@west.example.com']\n")
            source.write_bytes(people.replace(b"@example.", b"@west.example."))

            def reply(preview):
                if (b"organization | audit_only" not in preview or b"2  Proposed changes" not in preview
                        or b"@" in preview):
                    raise SystemExit("Expected an aggregate preview with the selected Figma policy")
                if case == "policy":
                    policy.write_bytes(policy.read_bytes() + b"\n")
                if case == "inventory":
                    source.write_bytes(source.read_bytes() + b"\n")
                return b"y\n3\n\n"

            status, output = terminal_confirmation(
                workspace, command, answers, b"Save Figma profile west with this policy?", reply)
            if case == "confirm":
                if status or b"subscriptions: 2 | audited assignments: 24 | proposals: 5" not in output:
                    raise SystemExit("Expected two independently evaluated Figma subscriptions")
            elif status != 1 or b"changed during setup" not in output or (profiles / "west.toml").exists():
                raise SystemExit(f"Figma setup accepted a changed {case}")
            if b"@" in output or (profiles / "figma.toml").read_bytes() != previous:
                raise SystemExit("Figma setup disclosed identities or changed the original profile")

        original = policy.read_bytes()
        editor = [*command, "edit", "west"]
        terms = b"4\n2\nusd\n2450\n1000\n500\n8\n2\n2\n"
        prompt = b"Back up and replace this Figma policy?"

        def change_policy(_):
            policy.write_bytes(original + b"# concurrent edit\n")
            return b"y\n"

        status, output = terminal_confirmation(workspace, editor, terms + b"n\n", prompt, change_policy)
        if (status != 1 or b"settings changed during editing" not in output
                or policy.read_bytes() != original + b"# concurrent edit\n" or list(workspace.glob("*.bak"))):
            raise SystemExit("Expected Figma pricing to stop on a concurrent edit")
        before = policy.read_bytes()
        inventory = source.read_bytes()

        def change_people(preview):
            if b"USD 226.00" not in preview or b"Immediate invoice savings" not in preview or b"@" in preview:
                raise SystemExit("Expected an aggregate prepaid forecast before saving")
            source.write_bytes(inventory + b"\n")
            return b"y\n"

        status, output = terminal_confirmation(workspace, editor, terms + b"y\n", prompt, change_people)
        if (status != 1 or b"preview pricing again" not in output
                or policy.read_bytes() != before or list(workspace.glob("*.bak"))):
            raise SystemExit("Expected pricing to stop on a changed People export")
        source.write_bytes(inventory)
        status, output = terminal_confirmation(workspace, editor, terms + b"y\n", prompt, lambda _: b"y\n")
        backup, = workspace.glob("west.*.bak")
        if (status or b"@" in output or backup.read_bytes() != before
                or any(p.stat().st_mode & 0o777 != 0o600 for p in (policy, backup))):
            raise SystemExit("Expected a private Figma policy and exact backup")
        run_isolated(command[0], workspace, env, "audit", "--app", "west", "--export", "priced.json")
        priced = json.loads((workspace / "priced.json").read_bytes())
        if (priced["changes"] != 2 or priced["billing"]["current_monthly_cents"] != 22600
                or priced["billing"]["immediate_savings_cents"] != 0):
            raise SystemExit("Pricing changed protected decisions or claimed a prepaid refund")
        original = policy.read_bytes()
        status, output = terminal_confirmation(
            workspace, command, b"37\nwest\n3\nwest.offer.toml\n", b"Save a private copy", change_policy)
        if (status != 1 or b"Figma policy changed" not in output or b"@" in output
                or (workspace / "west.offer.toml").exists()):
            raise SystemExit("A changed Figma policy must stop the copy even with identical prices")


def check_mapped_pricing(directory, binary):
    with TemporaryDirectory(prefix="seatwise prices ") as temp:
        workspace = Path(temp)
        profiles = workspace / "seatwise.d"
        profiles.mkdir(mode=0o700)
        original = (directory / "examples/custom.toml").read_bytes().replace(
            b"examples/licenses.sample.csv", b"team.csv")
        settings = profiles / "training.toml"
        settings.write_bytes(original)
        command = [directory / binary, "app"]
        template = workspace / "training.offer.toml"
        status, output = terminal_confirmation(
            workspace, command, b"?contract offers\n37\ntraining\n3\ntraining.offer.toml\n",
            b"Save a private copy", lambda _: b"y\n\n")
        if (status != 0 or b"Private pricing template saved" not in output
                or template.stat().st_mode & 0o077 or b"team.csv" in template.read_bytes()
                or b"[policy]" in template.read_bytes() or settings.read_bytes() != original):
            raise SystemExit("Copy only pricing before the first inventory arrives")
        shutil.copyfile(directory / "examples/licenses.sample.csv", workspace / "team.csv")
        offer = template.read_bytes().replace(b"monthly_cents = 2000", b"monthly_cents = 2500")
        template.write_bytes(offer.replace(b"purchased = 5", b"purchased = 6"))
        status, output = terminal_confirmation(
            workspace, command, b"37\ntraining\n1\ntraining.offer.toml\n",
            b"New private comparison", lambda _: b"\n37\ntraining\n2\ntraining.offer.toml\n\n\n")
        if (status != 0 or b"216.00 more per year at renewal" not in output
                or b"162.00 more per year at renewal" not in output or b"@" in output
                or settings.read_bytes() != original):
            raise SystemExit("Distinguish a new price from a change in assignments")
        usage = workspace / "usage.csv"
        statement = (b"application,workspace,month,meter,basis,units\n"
                     b"custom,sample,2026-11,credits,consumption,111\n")
        usage.write_bytes(statement)
        answers = (b"4\ny\nUSD\nper_assignment\n0\n0\n500\n0\nn\n2000\n0\nn\nn\ny\n"
                   b"usage.csv\ncredits\nconsumption\n100\n10\n55\nn\ny\n")

        def change_usage(preview):
            if (b"current monthly 109.00" not in preview or b"current monthly 86.10" not in preview
                    or b"USD 22.90 less under proposed terms" not in preview or b"@" in preview):
                raise SystemExit("Expected a private comparison including the new usage statement")
            # A changed reading in the same billing block still needs a new review.
            usage.write_bytes(statement.replace(b"111", b"112"))
            return b"y\n"

        status, output = terminal_confirmation(
            workspace, [directory / binary, "app", "edit", "training"], answers,
            b"Back up and replace this profile?", change_usage)
        if (status != 1 or b"preview pricing again" not in output or settings.read_bytes() != original
                or list(profiles.iterdir()) != [settings]):
            raise SystemExit("Expected a changed usage statement to stop the pricing update")

        standalone = original.replace(b"fixed_monthly_cents = 1000", b"fixed_monthly_cents = 0")
        settings.write_bytes(standalone)
        other = profiles / "west.toml"
        other.write_bytes(standalone.replace(b'"sample"', b'"west"').replace(b"team.csv", b"west.csv"))
        roster = workspace / "west.csv"
        roster.write_bytes((workspace / "team.csv").read_bytes().replace(b"@example.", b"@west.example."))

        def change_member(preview):
            if (b"(2 priced) | monthly 198.00" not in preview or b"USD monthly 235.00" not in preview
                    or b"USD 37.00 more under proposed terms" not in preview or b"@" in preview):
                raise SystemExit("Expected both standalone subscriptions and one shared floor and fee")
            roster.write_bytes(roster.read_bytes() + b"\n")
            return b"y\n"

        before = {p: p.read_bytes() for p in profiles.iterdir()}
        status, output = terminal_confirmation(
            workspace, [directory / binary, "contracts", "agreement", "suite"],
            b"training,west\n22000\n1500\n\n\n\ny\n", b"Save this agreement", change_member)
        if (status != 1 or b"preview pricing again" not in output or set(profiles.iterdir()) != set(before)
                or any(p.read_bytes() != data for p, data in before.items())):
            raise SystemExit("Changed evidence must stop grouping before any file is written")

        edition = (b"version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n"
                   b"[policy]\nplan='business-standard'\nsignals=['last_login','last_active']\n"
                   b"coverage_days=120\nlicenses.business-standard.inactive='review'\n")
        office = profiles / "office.toml"
        office.write_bytes(edition)

        def add_edition(_):
            (profiles / "field.toml").write_bytes(edition.replace(b"office", b"field").replace(
                b"business-standard", b"enterprise-plus"))
            return b"y\n"

        status, output = terminal_confirmation(
            workspace, [directory / binary, "app", "edit", "office"],
            b"4\nUSD\nper_assignment\n0\n0\n1200\n0\nn\nn\ny\nusage.csv\ncredits\nconsumption\n100\n10\n55\nn\n",
            b"Back up and replace this profile?", add_edition)
        if (status != 1 or b"cannot combine these editions" not in output
                or office.read_bytes() != edition or list(profiles.glob("*.bak"))):
            raise SystemExit("A new customer edition must stop incompatible pricing before backup")

    with TemporaryDirectory(prefix="seatwise offers ") as temp:
        workspace = Path(temp)
        profiles = workspace / "seatwise.d"
        (profiles / "agreements").mkdir(parents=True)
        suite = profiles / "agreements/suite.toml"
        suite.write_bytes(b'id="suite"\ncurrency="USD"\nmembers=["custom/east","custom/west"]\n'
                          b'fixed_monthly_cents=500\n[renewal]\ndate="2028-01-01"\nnotice_days=60\n')
        member = (b'agreement="suite"\n' + standalone.split(b"[renewal]")[0]
                  + b"[contract]" + standalone.split(b"[contract]")[1])
        for key in ("east", "west"):
            (profiles / f"{key}.toml").write_bytes(
                member.replace(b'"sample"', f'"{key}"'.encode()).replace(b"team.csv", f"{key}.csv".encode()))
        other = profiles / "other.toml"
        other.write_bytes(standalone)
        template = workspace / "suite.offer.toml"
        for choice, path, old, new in [
            (4, profiles / "west.toml", b"2000", b"3000"),
            (4, suite, b"notice_days=60", b"notice_days=70"),
            (3, suite, b"cents=500", b"cents=700"),
            (4, other, b"2000", b"3000"),
        ]:
            before = path.read_bytes()

            def edit_terms(preview):
                if b"Invoice suite includes: east, west." not in preview or old not in before:
                    raise SystemExit("Missing shared offer context")
                path.write_bytes(before.replace(old, new))
                return b"y\n\n"

            status, output = terminal_confirmation(
                workspace, command, f"37\neast\n{choice}\nsuite.offer.toml\n".encode(),
                b"Save a private copy", edit_terms)
            path.write_bytes(before)
            if path == other:
                if status or b"[agreement]" not in template.read_bytes() or b"west" in template.read_bytes():
                    raise SystemExit("Unrelated edits should not block a private shared offer")
            elif status != 1 or b"changed" not in output or template.exists():
                raise SystemExit("Invoice settings changed before template confirmation")


def check_first_inventory(directory, binary):
    with TemporaryDirectory(prefix="seatwise inventory ") as temp:
        workspace = Path(temp)
        env, _ = environment(workspace)
        profiles = workspace / "seatwise.d"
        profiles.mkdir(mode=0o700)
        settings = profiles / "design.toml"
        original = b"# Keep this comment\nversion=1\napplication='figma'\nworkspace='design'\nconfig='policy.toml'\n"
        settings.write_bytes(original)
        shutil.copyfile(directory / "examples/seatwise.toml", workspace / "policy.toml")
        source = workspace / "people.csv"
        people = (directory / "examples/people.sample.csv").read_bytes()
        command = [directory / binary]
        for case in ("cancel", "drift", "confirm"):
            source.write_bytes(people)

            def reply(preview):
                if b"12 audited, 0 excluded, 0 quarantined" not in preview or b"@" in preview:
                    raise SystemExit("Missing or identifying first-inventory preview")
                if case == "drift":
                    source.write_bytes(people + b"\n")
                return b"\n\n" if case == "cancel" else b"y\n3\n\n"

            status, output = terminal_confirmation(
                workspace, command, b"2\ndesign\n:use\nmissing.csv\npeople.csv\nbad\n2026-12-20\n",
                b"use this inventory for audits?", reply)
            expected = {"cancel": b"Cancelled. No files or settings changed.",
                        "drift": b"inventory changed since preview",
                        "confirm": b"subscriptions: 1 | audited assignments: 12"}
            if status != (1 if case == "drift" else 0) or expected[case] not in output or b"@" in output:
                raise SystemExit(f"Unexpected first-inventory result during {case}")
            if case != "confirm" and (list(profiles.iterdir()) != [settings] or settings.read_bytes() != original):
                raise SystemExit(f"Unexpected first-inventory write during {case}")

        backup, = profiles.glob("design.*.bak")
        saved = profiles / "inventory.design.2026-12-20.csv"
        if (set(profiles.iterdir()) != {settings, backup, saved} or saved.samefile(source)
                or saved.read_bytes() != people or source.read_bytes() != people or backup.read_bytes() != original
                or any(p.is_symlink() or p.stat().st_mode & 0o777 != 0o600 for p in profiles.iterdir())):
            raise SystemExit("Expected a private, independent People copy and original profile backup")
        source.unlink()
        audit = run_isolated(command[0], workspace, env, "audit", "--all")
        if "audited assignments: 12 | proposals: 3 | reviews: 4 | keeps: 5" not in audit:
            raise SystemExit("A fresh portfolio audit did not use the saved People inventory")


def check_terminal_submission(directory, binary, submit, outbox, received, identity):
    grants = directory / "workflow.csv"
    original = grants.read_bytes()
    changed = original.replace(b"rule-pro", b"other-rule")
    if original == changed:
        raise SystemExit("Expected a synthetic workflow rule")
    route = outbox / "seatwise-route.json"
    for case in ("cancel", "drift", "confirm"):
        def reply(preview):
            if (b"User ID: app-1" not in preview or b"Source rule: rule-pro" not in preview
                    or b"ops-case-42" in preview or b"lee@example.com" in preview):
                raise SystemExit("Unexpected workflow confirmation fields")
            if case == "drift":
                grants.write_bytes(changed)
            return b"SUBMIT ops 1 \n" if case == "cancel" else b"SUBMIT ops 1\n"

        try:
            status, output = terminal_confirmation(
                directory, [directory / binary, *submit, "--send"], b"", b"Type SUBMIT ops 1", reply)
        finally:
            if case == "drift":
                grants.write_bytes(original)
        if status != (1 if case == "drift" else 0):
            raise SystemExit(f"Unexpected submission status for {case}: {status}")
        if case == "cancel" and b"Cancelled. Nothing queued." not in output:
            raise SystemExit("Whitespace must cancel the exact confirmation")
        if case != "confirm" and list(outbox.iterdir()) != [route]:
            raise SystemExit(f"Unexpected outbox change during {case}")

    queued = outbox / received.name
    reservation = outbox / f".seatwise-{identity}.reserved"
    payload = received.read_bytes()
    if (set(outbox.iterdir()) != {route, queued, reservation} or queued.samefile(reservation)
            or any(p.is_symlink() or p.stat().st_mode & 0o777 != 0o600 or p.read_bytes() != payload
                   for p in (queued, reservation))
            or hashlib.sha256(payload).hexdigest().encode("ascii") not in output
            or b"No execution confirmed" not in output):
        raise SystemExit("Expected exactly one private request and an independent reservation")
    queued.unlink()


def check_submission(directory, binary, run, guide, today, snapshot_pin, worklist):
    sample = guide.split("### Submit a request to local middleware\n", 1)[1]
    route = json.loads(sample.split("```json\n", 1)[1].split("```", 1)[0]
                       .replace("SNAPSHOT_PIN", snapshot_pin))
    outbox = directory / "workflow-outbox"
    outbox.mkdir(mode=0o700)
    path = outbox / "seatwise-route.json"
    path.write_bytes(json.dumps(route).encode("ascii"))
    route_pin = hashlib.sha256(path.read_bytes()).hexdigest()
    submit = ("app", "submit", "--app", "ops", "--from", "ops-proposals.json",
              "--decisions", "ops-reply.json", "--worklist", worklist.name, "--dry-run", "effects.json",
              "--snapshot", "ops-linked.json", "--snapshot-sha256", snapshot_pin,
              "--outbox", outbox.name, "--route-sha256", route_pin)
    preview = run(*submit)
    if ("Nothing queued" not in preview or "1 selected proposal" not in preview
            or any(s in preview for s in ("@", "app-1", "workflow-A", "rule-pro", "ops-case-42", "orgA"))
            or run(*submit, "--send", expected=1) or list(outbox.iterdir()) != [path]):
        raise SystemExit("Preview disclosed private routing or a redirected command queued a request")

    # Encode independently of the sender. The receiver cannot trust the nested
    # route, approval flag, request ID or envelope hash in isolation.
    key = ["seatwise-middleware-v1", today, "custom", "orgA", "app-1", "pro"]
    identity = hashlib.sha256(json.dumps(key, separators=(",", ":")).encode("ascii")).hexdigest()
    work_pin = hashlib.sha256(worklist.read_bytes()).hexdigest()
    received = directory / f"request-{identity}.json"
    for approval in (False, True):
        envelope = dict(kind="middleware_submission", version=1, request_id=identity, as_of=today,
                        user_id="app-1", worklist_sha256=work_pin, route_sha256=route_pin,
                        route=route, requires_receiver_approval=approval)
        received.write_bytes(json.dumps(envelope, sort_keys=True, indent=2).encode("ascii"))
        if approval and os.name == "posix":
            check_terminal_submission(directory, binary, submit, outbox, received, identity)
            if run(*submit, expected=1):
                raise SystemExit("A consumed workflow request must remain reserved")
        check = ("app", "check-submission", "--submission", received.name,
                 "--submission-sha256", hashlib.sha256(received.read_bytes()).hexdigest(),
                 "--worklist", worklist.name, "--worklist-sha256", work_pin,
                 "--route", path, "--route-sha256", route_pin, "--snapshot-sha256", snapshot_pin)
        output = run(*check, expected=0 if approval else 1)
        if (approval and "obtain separate approval" not in output) or (not approval and output):
            raise SystemExit("Unexpected receiver comparison or approval requirement")
        if approval:
            current = directory / "receiver-grants.csv"
            grants = (directory / "workflow.csv").read_bytes()
            for rule, code in ((b"rule-pro", 0), (b"replacement", 3)):
                current.write_bytes(grants.replace(b"rule-pro", rule))
                output = run(*check, "--current-grants", current.name, "--current-grants-sha256",
                             hashlib.sha256(current.read_bytes()).hexdigest(), expected=code)
                if (("Stop and reconcile" if code else "obtain separate approval") not in output
                        or any(s in output for s in ("@", "app-1", "workflow-A", "rule-pro", "orgA", identity))):
                    raise SystemExit("Incorrect or identifying receiver grant comparison")
            current.write_bytes(grants)
            access = directory / "receiver-access.csv"
            sample_csv = sample.split("#### Check a received request\n", 1)[1].split("```csv\n", 1)[1]
            before = sample_csv.split("```", 1)[0].replace("2026-12-20", today)
            for observation, code in ((before, 0), (before.replace("true,true,false", "true,true,true"), 3)):
                access.write_bytes(observation.encode("ascii"))
                output = run(*check, "--current-grants", current.name, "--current-grants-sha256",
                             hashlib.sha256(grants).hexdigest(), "--current-access", access.name,
                             "--current-access-sha256", hashlib.sha256(access.read_bytes()).hexdigest(),
                             expected=code)
                if (("Stop and reconcile" if code else "application observations confirm") not in output
                        or any(s in output for s in ("@", "app-1", "workflow-A", "rule-pro", "orgA", identity))):
                    raise SystemExit("Incorrect or identifying application access comparison")
            access.write_bytes(before.encode("ascii"))
    attempt = dict(as_of=today, request_id=identity,
                   submission_sha256=hashlib.sha256(received.read_bytes()).hexdigest(),
                   grants_sha256=hashlib.sha256(current.read_bytes()).hexdigest(),
                   access_sha256=hashlib.sha256(access.read_bytes()).hexdigest())
    return ("--route", path, "--route-sha256", route_pin), attempt


def check_receiver_journal(directory, run, routed, attempt, receipt, workflow_pin, expected):
    # Encode a synthetic last-license release independently. Never run a workflow.
    before = directory / "receiver-grants.csv"
    after = directory / "after-grants.csv"
    after.write_bytes(before.read_bytes().splitlines(keepends=True)[0])
    start = dict(version=1, event="started", attempt=attempt)
    end = dict(version=1, event="verified", receipt_json=receipt.decode("utf-8"),
               receipt_sha256=hashlib.sha256(receipt).hexdigest(), workflow_sha256=workflow_pin,
               access_sha256=hashlib.sha256((directory / "ops-observed.csv").read_bytes()).hexdigest(),
               grants_sha256=hashlib.sha256(after.read_bytes()).hexdigest())
    journal = directory / "receiver.jsonl"
    expected = dict(expected, version=7, checked_receiver_journal=True)
    for events, code in (([start], 1), ([start, end, end], 1), ([start, end], 0)):
        log = "".join(json.dumps(e, sort_keys=True, separators=(",", ":")) + "\n" for e in events)
        journal.write_bytes(log.encode("utf-8"))
        command = (*routed, "--receiver-journal", journal.name, "--journal-sha256",
                   hashlib.sha256(journal.read_bytes()).hexdigest(), "--before-app", "receiver-access.csv",
                   "--before-grants", before.name, "--after-grants", after.name)
        output = run(*command, expected=code)
        if (code and output) or (not code and json.loads(output) != expected):
            raise SystemExit("Expected only exact, complete receiver journals to produce aggregate results")
    after.write_bytes(before.read_bytes())
    if run(*command, expected=1):
        raise SystemExit("A retained source grant must invalidate receiver replay")


def write_direct_example(directory, guide, heading, key, assignments, report):
    files = example_files(guide, f"direct {heading}", {
        "toml": (f"seatwise.d/{key}.toml", f"{key}-map.toml"),
        "csv": (f"{key}.csv", assignments, f"{key}-members.csv"), "json": (report,),
    })
    for path, data in files.items():
        (directory / path).write_text(data, encoding="ascii")


def check_directory_reader(directory, run, command, other, key, private):
    preflight = ("app", command, key, "--check-only", "--expect-count", "2")
    checked = run(*preflight)
    if "Expecting 2 direct app users" not in checked or "No credential read" not in checked:
        raise SystemExit(f"Expected offline {command} preflight")
    run("app", other, *preflight[2:], expected=1)
    run(*preflight, "--out", "unexpected-users.json", expected=2)
    run(*preflight, "--deliver", expected=2)
    run("app", command, key, "--deliver", "--expect-count", "2", expected=1)
    run(*preflight[:-1], "0", expected=1)
    mapping = directory / f"{key}-map.toml"
    reviewed = mapping.read_bytes()
    mapping.write_bytes(reviewed + b"\n")
    run(*preflight, expected=1)
    mapping.write_bytes(reviewed)
    if any(value in checked for value in private):
        raise SystemExit(f"{command} preflight disclosed private settings")


def check_entra_roles(directory, run, guide):
    write_direct_example(directory, guide, "Entra app roles", "art", "art-roles.csv", "art-graph.json")
    args = ("app", "ownership", "art", "--entra-roles", "art-map.toml", "art-graph.json", "--json")
    output = run(*args)
    expected = {"matched": 2, "missing": 0, "unexpected": 0, "different_role": 0, "replaced": 0}
    result = json.loads(output)
    if result["kind"] != "entra_role_comparison" or not result["reconciled"] or result["counts"] != expected:
        raise SystemExit("Expected two independently matched direct Entra grants")
    require_directory_evidence(directory, run, "art", "art-graph.json")
    check_directory_reader(directory, run, "entra-roles", "okta-users", "art",
                           ("art42", "aaaaaaaa-", "dddddddd-", "Studio.Pro", "art-map"))
    saved = ("app", "ownership", "art", "--saved-direct", "--json")
    if run(*saved) != output:
        raise SystemExit("Saved and explicit Entra comparisons disagree")
    path = directory / "art-graph.json"
    graph = json.loads(path.read_bytes())
    graph["pages"][0]["value"][0]["appRoleId"] = graph["service_principal"]["appRoles"][0]["id"]
    path.write_bytes(json.dumps(graph).encode("ascii"))
    drift = run(*args, expected=3)
    if run(*saved, expected=3) != drift or json.loads(drift)["counts"] != dict(expected, matched=1, different_role=1):
        raise SystemExit("Missed a changed Entra role for a protected principal")
    run("audit", "--app", "art", expected=1)
    if any(private in output + drift for private in ("@", "grant-B", "art42", "cccccccc-", "Studio.Pro")):
        raise SystemExit("Private Entra role evidence in aggregate output")
    graph["pages"][0]["has_more"] = False
    path.write_bytes(json.dumps(graph).encode("ascii"))
    run(*args, expected=1)
    (directory / "seatwise.d/art.toml").unlink()


def write_group_example(directory, guide, provider, key, assignments):
    report = directory / f"{key}-groups.json"
    files = example_files(guide, f"{provider} assignment groups", {
        "csv": (assignments, f"{key}-members.csv"), "json": (report.name,),
    })
    for path, data in files.items():
        (directory / path).write_text(data, encoding="ascii")
    return report


def check_provider_comparison(directory, run, key, reference, field, replacement):
    mapping = directory / f"{key}-map.toml"
    candidate = directory / f"{key}-candidate.json"
    original = reference.read_text(encoding="ascii")
    report = json.loads(original)
    day = report.get("roles", report)["as_of"]
    base = ("app", "compare-provider", "--map", mapping.name, "--json",
            "--map-sha256", hashlib.sha256(mapping.read_bytes()).hexdigest())
    args = (*base, "--as-of", day, "--reference", reference.name, "--reference-sha256")
    pinned = (*args, hashlib.sha256(reference.read_bytes()).hexdigest(), "--candidate")
    run(*pinned, reference.name, expected=1)
    report["groups"].reverse()
    candidate.write_bytes(json.dumps(report).encode("ascii"))
    expected = {"kind": "provider_report_comparison", "version": 1, "reconciled": True,
                "counts": {"matched": 2, "differs": 0, "missing": 0, "unexpected": 0,
                           "changed_groups": 0, "missing_groups": 0, "unexpected_groups": 0}}
    if json.loads(run(*pinned, candidate.name)) != expected:
        raise SystemExit("Group ordering must not affect provider agreement")
    candidate.write_text(original.replace(field, replacement), encoding="ascii")
    expected["counts"]["changed_groups"] = 1
    expected["reconciled"] = False
    if json.loads(run(*pinned, candidate.name, expected=3)) != expected:
        raise SystemExit("Expected a changed provider group binding without membership drift")
    if run(*args, "0" * 64, "--candidate", candidate.name, expected=1):
        raise SystemExit("Invalid provider reference must not return counts")
    earlier = (datetime.fromisoformat(day).date() - timedelta(days=1)).isoformat()
    prior = directory / f"{key}-prior.json"
    prior.write_bytes(original.replace(day, earlier).encode("ascii"))
    compare = (*base, "--as-of", earlier, "--reference", prior.name,
               "--reference-sha256", hashlib.sha256(prior.read_bytes()).hexdigest(), "--candidate", candidate.name)
    if run(*compare, expected=1) or run(*compare, "--candidate-as-of", earlier, expected=1):
        raise SystemExit("Comparing later provider evidence requires an explicit later date")
    history = (*compare, "--candidate-as-of", day)
    changes = {"user_tiers": 0, "entra_direct_assignments": 0, "memberships": 0, "okta_links": 0,
               "okta_statuses": 0, "group_tiers": 0, "entra_group_assignments": 0, "okta_priorities": 0}
    reason = "okta_priorities" if report["kind"] == "okta_groups" else "entra_group_assignments"
    changes[reason] = 1
    expected = {"kind": "provider_report_history", "version": 1, "reference_as_of": earlier,
                "candidate_as_of": day, "unchanged": False, "counts": expected["counts"], "changes": changes}
    if json.loads(run(*history, expected=3)) != expected:
        raise SystemExit("Expected a changed group binding between provider deliveries")
    candidate.write_bytes(reference.read_bytes())
    expected["unchanged"] = True
    expected["counts"]["changed_groups"] = changes[reason] = 0
    if json.loads(run(*history)) != expected:
        raise SystemExit("A later delivery of the same assignments must agree")
    candidate.unlink()
    prior.unlink()


def check_entra_groups(directory, run, guide):
    write_direct_example(directory, guide, "Entra app roles", "art", "art-roles.csv", "art-graph.json")
    report = write_group_example(directory, guide, "Entra", "art", "art-roles.csv")
    check_provider_comparison(directory, run, "art", report, "link-A", "link-C")
    args = ("app", "ownership", "art", "--entra-groups", "art-map.toml", report.name, "--json")
    expected = {"matched": 2, "different_group": 0, "different_role": 0, "missing": 0,
                "unexpected": 0, "missing_groups": 0, "unexpected_groups": 0}
    output = run(*args)
    result = json.loads(output)
    if result["kind"] != "entra_group_comparison" or not result["reconciled"] or result["counts"] != expected:
        raise SystemExit("Expected two independently matched Entra group members")
    run("app", "ownership", "art", "--entra-roles", "art-map.toml", "art-graph.json", expected=1)
    require_directory_evidence(directory, run, "art", report.name, "group_check")
    saved = ("app", "ownership", "art", "--saved-groups", "--json")
    if run(*saved) != output:
        raise SystemExit("Saved and explicit Entra group comparisons disagree")
    run("app", "ownership", "art", "--saved-direct", expected=1)
    data = json.loads(report.read_bytes())
    first, second = (group["pages"][0]["value"][0] for group in data["groups"])
    first["id"], second["id"] = second["id"], first["id"]
    report.write_bytes(json.dumps(data).encode("ascii"))
    drift = run(*args, expected=3)
    if run(*saved, expected=3) != drift or json.loads(drift)["counts"] != dict(expected, matched=0, different_group=2):
        raise SystemExit("Missed swapped Entra group members")
    run("audit", "--app", "art", expected=1)
    run("app", "ownership", "art", "--json", expected=1)
    if any(private in output + drift for private in ("@", "art42", "link-B", "cccccccc-", "eeeeeeee-", "Studio.")):
        raise SystemExit("Private Entra group evidence in aggregate output")
    grants = data["groups"][0]["appRoleAssignments"]
    grants.append(dict(grants[0], id="other", resourceId="99999999-9999-9999-9999-999999999999"))
    report.write_bytes(json.dumps(data).encode("ascii"))
    run(*args, expected=1)
    (directory / "seatwise.d/art.toml").unlink()


def check_okta_users(directory, run, guide):
    write_direct_example(directory, guide, "Okta app users", "desk", "desk-grants.csv", "desk-users.json")
    args = ("app", "ownership", "desk", "--okta-users", "desk-map.toml", "desk-users.json", "--json")
    output = run(*args)
    expected = {"matched": 2, "missing": 0, "unexpected": 0, "different_account": 0, "different_tier": 0}
    result = json.loads(output)
    if result["kind"] != "okta_user_comparison" or not result["reconciled"] or result["counts"] != expected:
        raise SystemExit("Expected two independent Okta account and tier matches")
    require_directory_evidence(directory, run, "desk", "desk-users.json")
    check_directory_reader(directory, run, "okta-users", "entra-roles", "desk",
                           ("desk", "00u", "0oa", "okta.com", "licenseTier"))
    saved = ("app", "ownership", "desk", "--saved-direct", "--json")
    if run(*saved) != output:
        raise SystemExit("Saved and explicit Okta comparisons disagree")
    path = directory / "desk-users.json"
    report = json.loads(path.read_bytes())
    first, second = (page["value"][0] for page in report["pages"])
    first["externalId"], second["externalId"] = second["externalId"], first["externalId"]
    path.write_bytes(json.dumps(report).encode("ascii"))
    drift = run(*args, expected=3)
    result = json.loads(drift)
    if run(*saved, expected=3) != drift or result["reconciled"] or result["counts"] != dict(expected, matched=0, different_account=2):
        raise SystemExit("Missed swapped Okta application account links")
    run("app", "ownership", "desk", "--json", expected=1)
    run("audit", "--app", "desk", "--export", "blocked-links.json", expected=1)
    if (directory / "blocked-links.json").exists():
        raise SystemExit("Unexpected report for unreconciled direct assignments")
    if any(private in output + drift for private in ("@", "desk-1", "00uExample", "desk42", "Professional", "okta.com")):
        raise SystemExit("Private Okta app user data in aggregate output")
    first["syncState"] = "OUT_OF_SYNC"
    path.write_bytes(json.dumps(report).encode("ascii"))
    run(*args, expected=1)
    (directory / "seatwise.d/desk.toml").unlink()


def check_okta_groups(directory, run, guide):
    today = datetime.now(timezone.utc).date().isoformat()
    guide = guide.replace("2026-12-20", today)
    write_direct_example(directory, guide, "Okta app users", "desk", "desk-grants.csv", "desk-users.json")
    path = write_group_example(directory, guide, "Okta", "desk", "desk-grants.csv")
    check_provider_comparison(directory, run, "desk", path, '"priority":1', '"priority":2')
    args = ("app", "ownership", "desk", "--okta-groups", "desk-map.toml", path.name, "--json")
    expected = {"matched": 2, "different_account": 0, "different_group": 0, "different_tier": 0,
                "missing": 0, "unexpected": 0, "missing_groups": 0, "unexpected_groups": 0}
    output = run(*args)
    result = json.loads(output)
    if result["kind"] != "okta_group_comparison" or not result["reconciled"] or result["counts"] != expected:
        raise SystemExit("Expected two independently matched Okta group members")
    require_directory_evidence(directory, run, "desk", path.name, "group_check")
    saved = ("app", "ownership", "desk", "--saved-groups", "--json")
    if run(*saved) != output:
        raise SystemExit("Saved and explicit Okta group comparisons disagree")
    inbox = directory / "desk-daily"
    inbox.mkdir()
    profile = directory / "seatwise.d/desk.toml"
    profile.write_text(profile.read_text(encoding="ascii").replace(
        f'report="{path.name}"', f'report_inbox="{inbox.name}"'
    ), encoding="ascii")
    (inbox / "assignments-2000-01-01.json").write_bytes(path.read_bytes())
    run(*saved, expected=1)
    path = path.rename(inbox / f"assignments-{today}.json")
    args = (*args[:-2], str(path.relative_to(directory)), "--json")
    if run(*saved) != output:
        raise SystemExit("The dated group report must match the same inventory day")
    check_provider_routing(directory, run, today, path)
    report = json.loads(path.read_bytes())
    first, second = report["users"]["pages"][0]["value"]
    first["externalId"], second["externalId"] = second["externalId"], first["externalId"]
    path.write_bytes(json.dumps(report).encode("ascii"))
    drift = run(*args, expected=3)
    if run(*saved, expected=3) != drift or json.loads(drift)["counts"] != dict(expected, matched=0, different_account=2):
        raise SystemExit("Missed swapped accounts for Okta group members")
    if any(private in output + drift for private in ("@", "desk-1", "00uExample", "00gExample", "desk42", "Professional", "okta.com")):
        raise SystemExit("Disclosed Okta group evidence")
    run("audit", "--app", "desk", "--export", "blocked-groups.json", expected=1)
    if (directory / "blocked-groups.json").exists():
        raise SystemExit("Unexpected report for unreconciled Okta groups")
    report["groups"][0]["pages"][0]["value"][0]["rules"] = ["rule"]
    path.write_bytes(json.dumps(report).encode("ascii"))
    run(*saved, expected=1)
    (directory / "seatwise.d/desk.toml").unlink()


def directory_decision(directory, run, key, *, direct):
    prefix = f"{key}-direct" if direct else key
    run("audit", "--all", "--only", key, "--report-details", "proposals", "--export", f"{prefix}-audit.json")
    scope = ("--all", "--from", f"{prefix}-audit.json")
    run("review", *scope, "--decision-template", "--export", f"{prefix}-sheet.json")
    sheet = json.loads((directory / f"{prefix}-sheet.json").read_bytes())
    item, = sheet["items"]
    item.update(decision="accepted", reference=f"{key}-case")
    reply = directory / f"{prefix}-reply.json"
    reply.write_bytes(json.dumps(sheet).encode("ascii"))
    decisions = (*scope, "--decisions", reply.name, "--sheet-sha256", hashlib.sha256(reply.read_bytes()).hexdigest())
    run("review", *decisions, "--export", f"{prefix}-queue.json")
    work = ("--worklist", f"{prefix}-queue.json")
    snapshot = directory / f"{prefix}-snapshot.json"
    flag = "--directory-direct" if direct else "--directory-groups"
    output = run("snapshot", *decisions, *work, flag, "--export", snapshot.name)
    pin = hashlib.sha256(snapshot.read_bytes()).hexdigest()
    inputs = (*work, "--snapshot", snapshot.name, "--snapshot-sha256", pin)
    return inputs, output


def check_provider_routing(directory, run, today, saved):
    profile = directory / "seatwise.d/desk.toml"
    profile.write_text(profile.read_text(encoding="ascii").replace(
        'licenses.pro.inactive = "review"', "coverage_days=180\nlicenses.pro={inactive='downgrade',target='basic'}"
    ), encoding="ascii")
    people = directory / "desk.csv"
    people.write_text(people.read_text(encoding="ascii").replace("2026-12-18", "2025-05-01"), encoding="ascii")
    inputs, _ = directory_decision(directory, run, "desk", direct=False)
    (directory / "desk-before.csv").write_text(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n"
        f"custom,desk,desk42,{today},desk-1,rio@example.com,pro,true,true,false\n"
        f"custom,desk,desk42,{today},desk-1,rio@example.com,basic,false,true,false\n"
        f"custom,desk,desk42,{today},desk-2,ani@example.com,basic,true,true,false\n", encoding="ascii")
    groups = {"pro": "00gExamplePro", "basic": "00gExampleBasic"}
    before = {
        "kind": "directory_group_observations", "version": 1, "snapshot_sha256": inputs[-1],
        "as_of": today, "application": "custom", "workspace": "desk", "account": "desk42",
        "owner": "okta", "authority_id": "seatwise-example.okta.com", "complete": True,
        "bindings": [{"license": tier, "group_id": group, "dedicated_static": True}
                     for tier, group in groups.items()],
        "observations": [{"user_id": user, "directory_user_id": principal, "identity_active": True,
                          "app_assigned": True, "group_only": True, "direct_groups": [groups[tier]],
                          "effective_groups": [groups[tier]]}
                         for user, principal, tier in (("desk-1", "00uExampleA", "pro"),
                                                       ("desk-2", "00uExampleB", "basic"))],
    }
    (directory / "desk-before.json").write_bytes(json.dumps(before).encode("ascii"))
    route = directory / "desk-routing.json"
    command = ("app", "group-review", *inputs)
    observations = ("--before-app", "desk-before.csv", "--before-directory", "desk-before.json")
    checked = (*command, *observations, "--export", route.name)
    fresh = directory / "desk-current.json"
    report = json.loads(saved.read_bytes())
    data = json.dumps(report).encode("ascii")
    pin = hashlib.sha256(data).hexdigest()
    proof = ("--before-provider", fresh.name, "--before-provider-sha256", pin)
    run(*command, *proof, "--export", route.name, expected=2)
    run(*checked, *proof[:2], expected=2)
    run(*checked, *proof[2:], expected=2)
    run(*checked, "--before-provider", str(saved.relative_to(directory)), "--before-provider-sha256",
        hashlib.sha256(saved.read_bytes()).hexdigest(), expected=1)
    changed = json.loads(data)
    changed["pages"][0]["value"][0]["priority"] = 9
    fresh.write_bytes(json.dumps(changed).encode("ascii"))
    run(*checked, *proof[:-1], hashlib.sha256(fresh.read_bytes()).hexdigest(), expected=1)
    if route.exists():
        raise SystemExit("A changed Okta priority must block routing even with unchanged members")
    first, second = report["users"]["pages"][0]["value"]
    first["externalId"], second["externalId"] = second["externalId"], first["externalId"]
    fresh.write_bytes(json.dumps(report).encode("ascii"))
    run(*checked, *proof, expected=1)
    run(*checked, *proof[:-1], hashlib.sha256(fresh.read_bytes()).hexdigest(), expected=1)
    first["externalId"], second["externalId"] = "other-account", "desk-1"
    fresh.write_bytes(json.dumps(report).encode("ascii"))
    run(*checked, *proof[:-1], hashlib.sha256(fresh.read_bytes()).hexdigest(), expected=1)
    fresh.write_bytes(data)
    original = saved.read_bytes()
    saved.write_bytes(original + b"\n")
    run(*checked, *proof, expected=1)
    saved.write_bytes(original)
    if route.exists():
        raise SystemExit("Conflicting Okta evidence produced routing")
    output = run(*checked, *proof)
    portable = directory / "desk-portable.json"
    plain = run(*command, *observations, "--export", portable.name)
    if route.read_bytes() != portable.read_bytes() or "Provider handoff" in plain:
        raise SystemExit("Provider check changed the portable routing format")
    review_pin = hashlib.sha256(route.read_bytes()).hexdigest()
    map_pin = hashlib.sha256((directory / "desk-map.toml").read_bytes()).hexdigest()
    handoff = hashlib.sha256(b"seatwise-provider-handoff-v1\0" + (review_pin + map_pin + pin).encode("ascii")).hexdigest()
    if f"Provider handoff SHA-256: {handoff}" not in output.splitlines():
        raise SystemExit("Missing independent provider handoff digest")
    if ("provider exports match" not in output or hashlib.sha256(route.read_bytes()).hexdigest() not in output
            or any(s in output for s in ("@", "desk-1", "00uExample", "00gExample", pin))
            or any(s in route.read_text(encoding="ascii") for s in ("desk-2", "00uExampleB", pin))):
        raise SystemExit("Expected private single-person routing after independent Okta comparison")
    check_provider_replay(directory, run, inputs, observations, route, proof, today, handoff)


def check_provider_replay(directory, run, inputs, observations, route, proof, today, handoff):
    folder = directory / "desk-observed"
    folder.mkdir()
    (folder / "desk.csv").write_text(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n"
        f"custom,desk,desk42,{today},desk-1,rio@example.com,pro,false,true,false\n"
        f"custom,desk,desk42,{today},desk-1,rio@example.com,basic,true,true,false\n"
        f"custom,desk,desk42,{today},desk-2,ani@example.com,basic,true,true,false\n", encoding="ascii")
    upstream = directory / "desk-directory.json"
    normalized = json.loads((directory / "desk-before.json").read_bytes())
    normalized["observations"][0].update(direct_groups=["00gExampleBasic"], effective_groups=["00gExampleBasic"])
    upstream.write_bytes(json.dumps(normalized).encode("ascii"))
    observed = (*inputs, "--observed", folder.name, "--directory-observed", upstream.name)
    receipt = directory / "desk-verified.json"
    run("verify", "--all", "--whole-inventory", *observed, "--as-of", today, "--export", receipt.name)
    replay = ("app", "replay", *observed, "--receipt", receipt.name, "--receipt-sha256",
              hashlib.sha256(receipt.read_bytes()).hexdigest(), *observations, "--group-review-sha256",
              hashlib.sha256(route.read_bytes()).hexdigest(), "--json")
    original = json.loads(run(*replay))
    if original["version"] != 4 or original["matched"] != 2 or original["needs_review"]:
        raise SystemExit("Expected both normalized assignments to match")
    mapping = directory / "desk-map.toml"
    post = directory / "desk-final.json"
    check = (*replay, "--provider-map", mapping.name, "--provider-map-sha256",
             hashlib.sha256(mapping.read_bytes()).hexdigest(), *proof, "--after-provider", post.name)
    if run(*check, expected=2):
        raise SystemExit("Unpinned provider report produced a summary")
    post.write_bytes((directory / "desk-current.json").read_bytes())
    stale = (*check, "--after-provider-sha256", hashlib.sha256(post.read_bytes()).hexdigest())
    drift = run(*stale, expected=3)
    report = json.loads(drift)
    if (report["version"] != 8 or report["exact_match"] or not report["checked_group_review"]
            or report["effective"]["needs_review"] or report["after_provider"]["differs"] != 1):
        raise SystemExit("Retained provider membership must override a clean normalized comparison")
    binding = ("--provider-handoff-sha256", handoff)
    if run(*replay, *binding, expected=2):
        raise SystemExit("Provider handoff without reports produced a summary")
    if json.loads(run(*stale, *binding, expected=3)) != dict(report, version=9, checked_provider_handoff=True):
        raise SystemExit("A valid handoff must not override stale final membership")
    final = json.loads(post.read_bytes())
    source, target = final["groups"]
    source["total"], target["total"] = 0, 2
    target["pages"][0]["value"].append(source["pages"][0]["value"].pop())
    final["users"]["pages"][0]["value"][1]["profile"]["licenseTier"] = "Basic"
    post.write_bytes(json.dumps(final).encode("ascii"))
    if run(*stale, expected=1):
        raise SystemExit("Changed provider report passed an old digest")
    result = run(*check, "--after-provider-sha256", hashlib.sha256(post.read_bytes()).hexdigest())
    report = json.loads(result)
    if (not report["exact_match"] or report["before_provider"]["matched"] != 2
            or report["after_provider"]["matched"] != 2
            or any(s in drift + result for s in ("@", "desk", "00uExample", "00gExample", "okta.com", proof[-1]))):
        raise SystemExit("Expected a private aggregate match after an independent group downgrade")
    verified = (*check, "--after-provider-sha256", hashlib.sha256(post.read_bytes()).hexdigest())
    if json.loads(run(*verified, *binding)) != dict(report, version=9, checked_provider_handoff=True):
        raise SystemExit("Expected only the additional handoff check in v9")
    if run(*verified, binding[0], proof[-1], expected=1):
        raise SystemExit("A report digest cannot stand in for the handoff")
    for flag in ("--provider-map", "--before-provider"):
        replacement = list(verified)
        path = directory / replacement[replacement.index(flag) + 1]
        changed = directory / ("repinned-" + path.name)
        changed.write_bytes(path.read_bytes() + b"\n")
        replacement[replacement.index(flag) + 1] = changed.name
        replacement[replacement.index(flag + "-sha256") + 1] = hashlib.sha256(changed.read_bytes()).hexdigest()
        if json.loads(run(*replacement)) != report or run(*replacement, *binding, expected=1):
            raise SystemExit("Re-pinned evidence must match v8 but fail the original handoff")


def capture_directory(directory, run, guide, today, *, direct):
    example = guide.split("### Verify a directory group downgrade\n", 1)[1].split("\n### ", 1)[0]
    example = example.replace("2026-12-20", today)
    profile = directory / "seatwise.d/studio.toml"
    profile.write_text(example.split("```toml\n", 1)[1].split("```", 1)[0], encoding="ascii")
    people, roles, members, actual, before = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    if direct:
        example = guide.split("### Verify a direct IdP downgrade\n", 1)[1].split("\n### ", 1)[0]
        example = example.replace("2026-12-20", today)
        roles, members = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    for name, content in (("studio.csv", people), ("studio-roles.csv", roles), ("studio-members.csv", members)):
        (directory / name).write_text(content, encoding="ascii")
    inputs, output = directory_decision(directory, run, "studio", direct=direct)
    profile.unlink()
    report = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0].replace("SNAPSHOT_PIN", inputs[-1]))
    return inputs, output, report, actual, before


def check_directory_direct(directory, run, guide):
    today = datetime.now(timezone.utc).date().isoformat()
    inputs, output, report, actual, before = capture_directory(directory, run, guide, today, direct=True)
    original = directory / "personal-before.json"
    (directory / "personal-before.csv").write_text(before, encoding="ascii")
    evidence = ("--before-app", "personal-before.csv", "--before-directory", original.name)
    route = directory / "personal-routing.json"
    check = ("app", "direct-review", *inputs, *evidence, "--export", route.name)
    original.write_bytes(json.dumps(dict(report, supports_in_place=False)).encode("ascii"))
    run(*check, expected=1)
    if route.exists():
        raise SystemExit("Cannot replace a direct assignment to change a tier")
    original.write_bytes(json.dumps(report).encode("ascii"))
    output += run(*check)
    review = json.loads(route.read_bytes())
    review_pin = hashlib.sha256(route.read_bytes()).hexdigest()
    if (review["grant_id"] != "grant-a" or review_pin not in output
            or any(s in str(review) for s in ("person-2", "app-2", "grant-b", "@", "studio-case"))
            or (os.name != "nt" and route.stat().st_mode & 0o077)):
        raise SystemExit("Expected one private personal assignment for review")
    folder = directory / "personal-observed"
    folder.mkdir()
    (folder / "studio.csv").write_text(actual, encoding="ascii")
    upstream = directory / "personal-after.json"
    observed = (*inputs, "--observed", folder.name, "--directory-observed", upstream.name)
    selected = report["observations"][0]
    selected["direct_licenses"] = ["basic"]
    for code in (3, 0):
        selected["effective_licenses"] = ["basic", "pro"] if code else ["basic"]
        upstream.write_bytes(json.dumps(report).encode("ascii"))
        receipt = directory / f"personal-result-{code}.json"
        output += run("verify", "--all", "--whole-inventory", *observed, "--as-of", today,
                      "--export", receipt.name, expected=code)
        replay = ("app", "replay", *observed, "--receipt", receipt.name, "--receipt-sha256",
                  hashlib.sha256(receipt.read_bytes()).hexdigest(), "--json", *evidence,
                  "--direct-review-sha256", review_pin)
        summary = json.loads(run(*replay, expected=code))
        if (summary["version"] != 6 or summary["receipt_version"] != 8 or not summary["checked_direct_review"]
                or summary["needs_review"] != int(bool(code))
                or any(s in output + str(summary) for s in ("@", "app-1", "person-1", "grant-a", "studio-case"))):
            raise SystemExit("Direct replay must check the effective grant without exposing private IDs")
    run(*replay, "--group-review-sha256", review_pin, expected=2)
    original.write_bytes(original.read_bytes() + b"\n")
    if run(*replay, expected=1):
        raise SystemExit("Reformatted direct observations produced a checked replay")


def check_directory_groups(directory, run, guide):
    today = datetime.now(timezone.utc).date().isoformat()
    inputs, output, report, actual, before = capture_directory(directory, run, guide, today, direct=False)
    snapshot = directory / "studio-snapshot.json"
    pin = inputs[-1]
    route = directory / "studio-routing.json"
    output += run("app", "group-review", *inputs, "--export", route.name)
    routing = json.loads(route.read_bytes())
    if (routing["directory_user_id"] != "person-1" or routing["user_id"] != "app-1"
            or routing["source_group_id"] != "group-pro" or routing["target_group_id"] != "group-basic"
            or any(s in str(routing) for s in ("person-2", "app-2", "@", "studio-case"))
            or hashlib.sha256(route.read_bytes()).hexdigest() not in output
            or (os.name != "nt" and any(f.stat().st_mode & 0o077 for f in (route, snapshot)))):
        raise SystemExit("Expected private single-person directory review")
    folder = directory / "studio-observed"
    folder.mkdir()
    (folder / "studio.csv").write_text(actual, encoding="ascii")
    blank = directory / "studio-blank.json"
    output += run("verify", "--all", "--whole-inventory", *inputs, "--as-of", today,
                  "--directory-template", "--export", blank.name)
    expected = dict(report, complete=False)
    for field, key in (("bindings", "license"), ("observations", "user_id")):
        expected[field] = [{k: row[k] if k == key else None for k in row}
                           for row in sorted(report[field], key=lambda row: row[key])]
    if (json.loads(blank.read_bytes()) != expected or (os.name != "nt" and blank.stat().st_mode & 0o077)):
        raise SystemExit("Directory template must be private and leave all observed states blank")
    run("verify", "--all", "--whole-inventory", *inputs, "--as-of", today, "--observed", folder.name,
        "--directory-observed", blank.name, "--export", "studio-invalid.json", expected=1)
    if (directory / "studio-invalid.json").exists():
        raise SystemExit("Blank directory template produced a receipt")
    upstream = directory / "studio-directory.json"
    original = directory / "studio-before.csv"
    original.write_text(before, encoding="ascii")
    checked = directory / "studio-checked.json"
    preflight = ("app", "group-review", *inputs, "--export", checked.name)
    run(*preflight, "--before-app", original.name, expected=2)
    run(*preflight, "--before-directory", upstream.name, expected=2)
    preflight += ("--before-app", original.name, "--before-directory", upstream.name)
    upstream.write_bytes(json.dumps(report).encode("ascii"))
    run(*preflight, expected=1)
    if checked.exists():
        raise SystemExit("Directory drift allowed routing")
    initial = json.loads(upstream.read_bytes())
    initial["observations"][0].update(direct_groups=["group-pro"], effective_groups=["group-pro"])
    upstream.write_bytes(json.dumps(initial).encode("ascii"))
    output += run(*preflight)
    expected = dict(routing, version=2, before_app_sha256=hashlib.sha256(original.read_bytes()).hexdigest(),
                    before_directory_sha256=hashlib.sha256(upstream.read_bytes()).hexdigest())
    if json.loads(checked.read_bytes()) != expected or hashlib.sha256(checked.read_bytes()).hexdigest() not in output:
        raise SystemExit("Expected private routing pinned to both pre-change exports")
    before_groups = directory / "studio-before.json"
    before_groups.write_bytes(upstream.read_bytes())
    proof = ("--before-app", original.name, "--before-directory", before_groups.name,
             "--group-review-sha256", hashlib.sha256(checked.read_bytes()).hexdigest())
    checkpoint = directory / "studio-overlap-check.json"
    intermediate = directory / "studio-overlap.json"
    effective = directory / "studio-overlap.csv"
    effective.write_text(actual, encoding="ascii")
    during = ("--overlap-app", effective.name, "--overlap-directory", intermediate.name)
    check = ("app", "check-group-overlap", *inputs, *proof, *during, "--export", checkpoint.name)
    initial["observations"][0]["direct_groups"].append("group-basic")
    intermediate.write_bytes(json.dumps(initial).encode("ascii"))
    run(*check, expected=1)
    if checkpoint.exists():
        raise SystemExit("Direct membership without the effective grant passed the overlap check")
    initial["observations"][0]["effective_groups"].insert(0, "group-basic")
    intermediate.write_bytes(json.dumps(initial).encode("ascii"))
    output += run(*check)
    checkpoint_pin = hashlib.sha256(checkpoint.read_bytes()).hexdigest()
    expected = {"kind": "directory_group_overlap_check", "version": 1, "as_of": today,
                "assignments": 2, "group_review_sha256": proof[-1],
                "overlap_app_sha256": hashlib.sha256(effective.read_bytes()).hexdigest(),
                "overlap_directory_sha256": hashlib.sha256(intermediate.read_bytes()).hexdigest()}
    if (json.loads(checkpoint.read_bytes()) != expected or checkpoint_pin not in output
            or (os.name != "nt" and checkpoint.stat().st_mode & 0o077)):
        raise SystemExit("Expected a private, independently pinned intermediate checkpoint")
    run(*check, expected=1)
    overlap = (*during, "--overlap-sha256", checkpoint_pin)
    observed = (*inputs, "--observed", folder.name, "--directory-observed", upstream.name)
    for code in (0, 3):
        if code:
            report["observations"][0]["effective_groups"].append("group-pro")
        upstream.write_bytes(json.dumps(report).encode("ascii"))
        receipt = directory / f"studio-receipt-{code}.json"
        output += run("verify", "--all", "--whole-inventory", *observed, "--as-of", today,
                      "--export", receipt.name, expected=code)
        command = ("app", "replay", *observed, "--receipt", receipt.name, "--receipt-sha256",
                   hashlib.sha256(receipt.read_bytes()).hexdigest(), "--json")
        replay = run(*command, expected=code)
        summary = json.loads(replay)
        combined = run(*command, *proof, expected=code)
        full = run(*command, *proof, *overlap, expected=code)
        if (summary["version"] != 1 or summary["receipt_version"] != 7 or summary["needs_review"] != int(bool(code))
                or json.loads(combined) != dict(summary, version=4, checked_group_review=True)
                or json.loads(full) != dict(summary, version=5, checked_group_review=True, checked_group_overlap=True)
                or any(s in output + replay + combined + full for s in ("@", "app-1", "person-1", "group-pro", "studio-case"))
                or any(s in combined + full for s in (pin, proof[-1], checkpoint_pin))):
            raise SystemExit("Expected joint group and application results without private IDs")
    run(*command, *overlap, expected=2)
    for i in range(0, len(overlap), 2):
        run(*command, *proof, *overlap[:i], *overlap[i + 2:], expected=2)
    effective.write_bytes(effective.read_bytes() + b"\n")
    if run(*command, *proof, *overlap, expected=1):
        raise SystemExit("Edited overlap evidence produced a replay result")
    for i in range(0, len(proof), 2):
        run(*command, *proof[:i], *proof[i + 2:], expected=2)
    if run(*command, *proof[:-1], hashlib.sha256(route.read_bytes()).hexdigest(), expected=1):
        raise SystemExit("Snapshot-only routing must not reproduce checked routing")
    before_groups.write_bytes(before_groups.read_bytes() + b"\n")
    if run(*command, *proof, expected=1):
        raise SystemExit("Reformatted pre-change evidence produced a replay result")


def check_evidence(directory, binary, run):
    def complete_roster(profile, source, name, inventory):
        run("app", "roster", profile, "--source", source, "--out", name)
        path = directory / name
        with path.open(encoding="ascii", newline="") as f:
            headers, = csv.reader(f)
        rows = csv.DictReader(inventory.splitlines())
        if sorted(headers) != sorted(rows.fieldnames):
            raise SystemExit(f"Unexpected {profile} starter roster columns for {source}")
        with path.open("a", encoding="ascii", newline="") as f:
            csv.DictWriter(f, fieldnames=headers).writerows(rows)

    def check_reader_reference(profile, native, roster, report, period, dates):
        description = json.loads(run("app", "check", profile, "--json"))
        if description.get("reader_reference") != native:
            raise SystemExit(f"Missing reader comparison for {profile}")
        reader, = (s for s in description["sources"] if s["kind"] == "api")
        with (directory / roster).open(encoding="ascii", newline="") as f:
            header, *rows = csv.reader(f)
        user = header.index("user_id")
        changed_id = next(key for key, day in dates.items() if day)
        saved = directory / f"{profile}-reader.csv"
        command = ("app", "compare-connector", profile, "--format", "native-to-api",
                   "--roster", roster, "--reference", report, "--candidate", saved.name,
                   "--as-of", "2026-12-20", "--period", str(period), "--json")
        for changed in (0, 1):
            with saved.open("w", encoding="ascii", newline="") as f:
                writer = csv.writer(f)
                writer.writerow([*header, "seatwise_app", "seatwise_as_of", *reader["supplied"]])
                for row in reversed(rows):
                    day = "" if changed and row[user] == changed_id else dates[row[user]]
                    writer.writerow([*row, description["application"], "2026-12-20", day])
            result = json.loads(run(*command, expected=3 if changed else 0))
            if result != {"kind": "connector_comparison", "version": 1, "catalog_version": description["catalog_version"],
                          "format": "native-to-api", "assignments": len(dates),
                          "changed_assignments": changed, "matches": not changed}:
                raise SystemExit(f"Unexpected reader comparison or identity disclosure for {profile}")
            coverage = json.loads(run(*command, "--reader-coverage", expected=3 if changed else 0))
            known = sum(bool(value) for value in dates.values())
            if coverage != {**result, "version": 3, "reader_coverage": {
                    "same_date": known - changed, "different_dates": 0, "reference_only": changed,
                    "candidate_only": 0, "both_unknown": len(dates) - known, "protection_changes": 0}}:
                raise SystemExit(f"Reader date coverage differs from the source assignments for {profile}")
            code = 3 if changed else 0
            frozen = json.loads(run(*command, "--show-comparison-pin", expected=code))
            context = ["seatwise-connector-comparison-v1", frozen["reference_pin"],
                       hashlib.sha256(saved.read_bytes()).hexdigest(), result, coverage["reader_coverage"]]
            pin = hashlib.sha256(json.dumps(context, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
            if (frozen["comparison_pin"] != pin or frozen["comparison_checked"]
                    or frozen["reader_coverage"] != coverage["reader_coverage"]):
                raise SystemExit(f"Incorrect frozen reader findings for {profile}")
            replay = json.loads(run(*command, "--reader-coverage", "--expect-comparison-pin", pin, expected=code))
            if replay != dict(frozen, comparison_checked=True):
                raise SystemExit(f"Could not reproduce reader findings for {profile}")

    plans = json.loads(run("app", "plans", "miro", "--json"))
    selected = json.loads(run("app", "plans", "miro", "--plan", "enterprise-flp", "--json"))
    if selected["plans"] != [row for row in plans["plans"] if row["plan"] == "enterprise-flp"]:
        raise SystemExit("Selected Miro edition differs from the full offline comparison")
    if "downgrade full -> free-restricted" not in run("app", "plans", "miro", "--plan", "enterprise-flp"):
        raise SystemExit("Miro Flexible Licensing preview is missing the allowed destination")
    editions = {row["plan"]: row["capabilities"] for row in plans["plans"]}
    if (editions["enterprise"]["changes"] != "unsupported"
            or editions["enterprise-flp"]["changes"] != "manual"):
        raise SystemExit("Miro must require verified flexible licensing for downgrade proposals")
    run("app", "add", "miro", "--plan", "enterprise-flp", "--account", "987654321",
        "--recommended", "--coverage-days", "90")
    guide = run("app", "check", "miro", "--json")
    if editions["enterprise-flp"] != json.loads(guide)["capabilities"]:
        raise SystemExit("Profile capabilities differ from the advertised edition")
    reader, = (s for s in json.loads(guide)["sources"] if s["kind"] == "api")
    if ("reader_reference" in json.loads(guide) or "987654321" in guide or reader["supplied"] != ["last_miro_activity"]
            or [editions["enterprise-flp"]["api_signal"]] != reader["supplied"]
            or reader["roster_activity"] != ["last_active"]):
        raise SystemExit("Incorrect reader inputs or unexpected account disclosure")
    complete_roster("miro", "api", "boards.csv",
        "account,user_id,email,license,assigned_on,protected,last_active\n"
        "987654321,111,jo@example.com,full,2025-01-01,false,\n"
    )
    check = run("app", "fetch", "miro", "--roster", "boards.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat())
    if "activity on 1." not in check or "@" in check or "987654321" in check:
        raise SystemExit("Unexpected offline roster check or identity disclosure")
    with (directory / "boards.csv").open(encoding="ascii", newline="") as f:
        header, assignment = csv.reader(f)
    assignment[header.index("protected")] = "true"
    compare = ("app", "compare-connector", "miro", "--format", "api", "--as-of", "2026-01-31",
               "--roster", "boards.csv", "--reference", "trusted.csv", "--candidate", "reader.csv",
               "--json")
    def save_reader(filename, day):
        with (directory / filename).open("w", encoding="ascii", newline="") as f:
            writer = csv.writer(f)
            writer.writerow([*header, "seatwise_app", "seatwise_as_of", "last_miro_activity"])
            writer.writerow([*assignment, "miro", "2026-01-31", day])

    save_reader("trusted.csv", "2026-01-30")
    save_reader("reader.csv", "2026-01-30")
    if not json.loads(run(*compare))["matches"]:
        raise SystemExit("Identical saved reader evidence must match")
    save_reader("reader.csv", "2026-01-27")
    diff = json.loads(run(*compare, expected=3))
    if diff != {"kind": "connector_comparison", "version": 1, "catalog_version": plans["catalog_version"],
                "format": "api", "assignments": 1, "changed_assignments": 1, "matches": False}:
        raise SystemExit("Saved reader comparison missed protected activity drift or disclosed details")
    assignment[header.index("last_active")] = "2026-01-10"
    for filename in ("trusted.csv", "reader.csv"):
        save_reader(filename, "2026-01-30")
    if run(*compare, expected=1):
        raise SystemExit("Identically altered reader rosters must not produce a comparison")
    fetch = ("app", "fetch", "miro", "--roster", "absent.csv", "--as-of",
             datetime.now(timezone.utc).date().isoformat(), "--deliver")
    run(*fetch, "--check-only", expected=2)
    run(*fetch, "--audit", expected=2)
    refused = subprocess.run([directory / binary, *fetch], cwd=directory, capture_output=True)
    if (refused.returncode != 1 or refused.stdout
            or b"configure a dedicated inbox" not in refused.stderr):
        raise SystemExit("Reader delivery must check its destination before reading the roster")

    run("app", "add", "zoom", "--plan", "pro", "--account", "12345",
        "--recommended", "--host-periods", "--coverage-days", "120")
    (directory / "hosts.csv").write_text(
        "account,user_id,email,license,protected,assigned_on,last_active,last_paid_feature\n"
        "12345,aaaaaaaaaaaaaaaaaaaaa1,lee@example.com,licensed,false,2025-01-01,2025-11-01,\n",
        encoding="ascii"
    )
    yesterday = datetime.now(timezone.utc).date() - timedelta(days=1)
    check = run("app", "fetch", "zoom", "--roster", "hosts.csv", "--check-only",
                "--as-of", yesterday.isoformat())
    if "activity on 1." not in check or "@" in check or "12345" in check:
        raise SystemExit("Unexpected Zoom preflight result or identity disclosure")

    run("app", "add", "box", "--plan", "business", "--account", "12345",
        "--recommended", "--coverage-days", "120")
    (directory / "managed.csv").write_text(
        "account,user_id,email,license,assigned_on,protected,last_active\n"
        "12345,101,lee@example.com,managed,2025-01-01,false,2026-04-01\n"
        "12345,102,jo@example.com,managed,2025-01-01,false,2026-07-01\n", encoding="ascii"
    )
    (directory / "details.csv").write_text(
        "User ID,Email,User Type,Status,Co-admin Permissions,Group Admin Permissions,Last Activity\n"
        "102,jo@example.com,Managed User,Inactive,,,2026-04-01\n"
        "101,lee@example.com,Managed User,Active,,,2026-08-01\n", encoding="ascii"
    )
    run("app", "import", "box", "--format", "box", "--roster", "managed.csv",
        "--report", "details.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "box.csv")
    audit = run("audit", "--app", "box", "box.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 2 | keeps: 0" not in audit
            or "Inactive: 1 |" not in audit or "@" in audit):
        raise SystemExit("Unexpected Box activity classification, recovery or disclosure")

    run("app", "add", "github-copilot", "--plan", "business", "--account", "sample-org",
        "--recommended", "--days", "60", "--coverage-days", "90")
    (directory / "billed.csv").write_text(
        "account,user_id,github_login,pending_cancellation,email,license,protected,assigned_on,last_active\n"
        "sample-org,101,sample-lee,false,lee@example.com,copilot,false,2025-01-01,2026-10-11\n"
        "sample-org,102,sample-jo,false,jo@example.com,copilot,false,2025-01-01,2026-10-11\n",
        encoding="ascii"
    )
    (directory / "interactions.csv").write_text(
        "report_time,login,last_authenticated_at,last_activity_at,last_surface_used\n"
        "2026-12-20T10:00:00Z,sample-jo,2026-10-09T00:00:00Z,,Unspecified\n"
        "2026-12-20T10:00:00Z,sample-lee,2026-12-19T00:00:00Z,2026-10-10T01:00:00Z,IDE\n",
        encoding="ascii"
    )
    run("app", "import", "github-copilot", "--format", "github-copilot", "--roster", "billed.csv",
        "--report", "interactions.csv", "--as-of", "2026-12-20", "--period", "90", "--out", "copilot.csv")
    audit = run("audit", "--app", "github-copilot", "copilot.csv", "--as-of", "2026-12-20")
    if "proposals: 1 | reviews: 1 | keeps: 0" not in audit or "@" in audit:
        raise SystemExit("Unexpected GitHub Copilot evidence or disclosure")
    check_reader_reference("github-copilot", "github-copilot", "billed.csv", "interactions.csv",
                           90, {"101": "2026-10-10", "102": ""})

    guide = (directory / "docs/applications.md").read_text(encoding="utf-8")
    check_directory_groups(directory, run, guide)
    check_directory_direct(directory, run, guide)
    check_entra_roles(directory, run, guide)
    check_entra_groups(directory, run, guide)
    check_okta_users(directory, run, guide)
    check_okta_groups(directory, run, guide)
    schema = json.loads(run("app", "grant-formats", "--json"))
    if schema["format"] != "grants-v1" or "attribute" not in schema["flat_routes"]["okta"]:
        raise SystemExit("Missing offline assignment connector contract")
    columns = {file["key"]: file["columns"] for file in schema["files"]}

    def complete_grants(key, name, content):
        run("app", "grant-formats", "--template", key, "--out", name)
        path = directory / name
        header, rows = content.split("\n", 1)
        if path.read_text(encoding="ascii") != header + "\n" or columns[key] != header.split(","):
            raise SystemExit(f"Unexpected {key} assignment input header")
        with path.open("a", encoding="ascii") as stream:
            stream.write(rows)

    example = guide.split("### Nested directory groups\n", 1)[1].split("\n### ", 1)[0]
    roles, links, members, roster = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    complete_grants("assignments", "roles.csv", roles)
    complete_grants("group-links", "links.csv", links)
    complete_grants("memberships", "effective.csv", members)
    preflight = run("app", "check-grants", "zoom", "--workspace", "meetings", "--as-of", "2026-12-20",
                    "--assignments", "roles.csv", "--memberships", "effective.csv", "--group-links",
                    "links.csv", "--expect-count", "2", "--json", expected=3)
    if json.loads(preflight) != {
            "kind": "grant_export_check", "version": 1, "format": "grants-v1", "authorities": 1,
            "subscriptions": 2, "assignments": 2, "blocked": {"nested": 1}}:
        raise SystemExit("Standalone directory check missed a nested grant or disclosed private fields")
    run("app", "add", "zoom", "--name", "meetings", "--owner", "hybrid", "--recommended",
        "--coverage-days", "180", "--assignments", "roles.csv", "--memberships", "effective.csv",
        "--group-links", "links.csv", "--csv", "meetings.csv", "--as-of", "2026-12-20")
    complete_roster("meetings", "mapped", "meetings.csv", roster)
    ownership = run("app", "ownership", "meetings", "--json", expected=3)
    if (json.loads(ownership)["counts"] != {
            "inventory": 2, "matched": {"google": {"direct": 1}}, "blocked": {"nested": 1}, "grant_only": 0
    } or "@" in ownership or "example-directory" in ownership):
        raise SystemExit("Unexpected ownership counts or disclosure for the nested directory")
    located = run("app", "ownership", "meetings", "--json", "--show-records", expected=3)
    if (json.loads(located)["records"] != {
            "blocked": [{"inventory": 2, "reason": "nested", "source": {"assignment": 2, "membership": 2}}],
            "grant_only": []
    } or "@" in located or "example-directory" in located):
        raise SystemExit("Incorrect source records or disclosure for the nested directory")
    owners = run("app", "ownership", "--all", "--json", expected=3)
    comparison = json.loads(owners)
    if (comparison["mapped_reconciled"] or "miro" not in comparison["unconfigured"]
            or comparison["checked"]["meetings"]["counts"] != json.loads(ownership)["counts"]
            or any(value in owners for value in ("@", "example-directory", "records", "hosts"))):
        raise SystemExit("Missing coverage gap, inconsistent ownership counts or private details")
    audit = run("audit", "--all", "--only", "meetings")
    if "proposals: 1 | reviews: 1" not in audit or "@" in audit or "example-directory" in audit:
        raise SystemExit("Filtered audit must check nested grants without disclosing directory identities")
    # In this separate fixture only the direct assignment belongs to meetings.
    # The nested branch still matters to the directory connector.
    exports = {"assignments": roles.replace(",hosts,google,group,zoom,meetings,", ",hosts,google,group,zoom,other,"),
               "group-links": links, "memberships": members}
    direct_roster = "\n".join(line for line in roster.splitlines() if not line.startswith("lee@"))
    (directory / "direct.csv").write_text(direct_roster, encoding="ascii")
    for name in ("trusted-dir", "candidate-dir"):
        folder = directory / name
        folder.mkdir()
        for layout, content in exports.items():
            (folder / f"{layout}.csv").write_text(content, encoding="ascii")
    replay = ("app", "compare-connector", "meetings", "--format", "directory",
              "--as-of", "2026-12-20", "--roster", "direct.csv", "--reference", "trusted-dir",
              "--candidate", "candidate-dir", "--json")
    if not json.loads(run(*replay))["matches"]:
        raise SystemExit("Matching structured directory exports must reconcile")
    for layout in ("group-links", "memberships"):
        (directory / "candidate-dir" / f"{layout}.csv").write_text(
            exports[layout].replace("regional", "east"), encoding="ascii")
    drift = run(*replay, expected=3)
    changes = json.loads(drift)
    if (changes["layout"] != "directory" or changes["changed_authorities"] != 1
            or not changes["candidate_reconciled"] or changes["matches"]
            or any(value in drift for value in ("@", "regional", "east", "example-directory"))):
        raise SystemExit("Missing nested dependency drift or unexpected directory disclosure")
    run("app", "add", "gong", "--name", "sales-check", "--owner", "hybrid",
        "--grants", "sales-check.csv")
    (directory / "sales-check.csv").write_text(
        "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n"
        "2026-12-20,gong,sales-check,lee@example.com,paid,google,group,example-directory,hosts\n",
        encoding="ascii"
    )
    if run("audit", "--all", "--only", "meetings", expected=1):
        raise SystemExit("Conflicting directory exports must stop a filtered audit before output")
    (directory / "sales-check.csv").write_text(
        "as_of,application,workspace,email,license,owner,kind,authority_id,grant_id\n"
        "2026-12-20,gong,sales-check,lee@example.com,paid,okta,group,second,sales\n"
        "2026-12-20,zoom,meetings,jo@example.com,licensed,okta,direct,second,a2\n",
        encoding="ascii"
    )
    if run("audit", "--app", "meetings", expected=1):
        raise SystemExit("A competing directory must not be hidden by a single-profile audit")
    (directory / "seatwise.d/sales-check.toml").unlink()
    (directory / "sales-check.csv").unlink()

    example = guide.split("### Mixed assignment sources\n", 1)[1].split("\n### ", 1)[0]
    other, additional = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    complete_grants("flat", "other.csv", other)
    (directory / "seatwise.d/meetings.toml").unlink()
    run("app", "add", "zoom", "--name", "meetings", "--owner", "hybrid", "--recommended",
        "--coverage-days", "180", "--assignments", "roles.csv", "--memberships", "effective.csv",
        "--group-links", "links.csv", "--grants", "other.csv", "--csv", "mixed.csv", "--as-of", "2026-12-20")
    complete_roster("meetings", "mapped", "mixed.csv", roster + additional)
    mixed = run("app", "ownership", "meetings", "--json", expected=3)
    if json.loads(mixed)["counts"] != {
            "inventory": 3, "matched": {"direct": {"direct": 1}},
            "blocked": {"nested": 1, "conflicting": 1}, "grant_only": 0
    } or "proposals: 1 | reviews: 2" not in run("audit", "--app", "meetings"):
        raise SystemExit("Mixed grant sources must preserve directory and independent blockers")

    example = guide.split("### Middleware reviews with stable identities\n", 1)[1].split("\n### ", 1)[0]
    today = datetime.now(timezone.utc).date().isoformat()
    effects, roster = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    complete_grants("bound-flat", "workflow.csv", effects.replace("2026-12-20", today))
    run("app", "add", "custom", "--name", "ops", "--account", "orgA", "--owner", "middleware",
        "--bound-grants", "workflow.csv", "--coverage-days", "180", "--csv", "ops.csv", "--as-of", today)
    with (directory / "seatwise.d/ops.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n", 1)[1].split("```", 1)[0])
        profile.write('\n[contract]\ncurrency="USD"\nmodel="per_assignment"\ntiers.pro.monthly_cents=1500\n')
    complete_roster("ops", "mapped", "ops.csv", roster)
    output = run("audit", "--app", "ops", "--report-details", "records", "--export", "ops-audit.json")
    output += run("review", "--app", "ops", "--from", "ops-audit.json", "--record", "2",
                  "--middleware", "--export", "dry-run.json")
    private = directory / "dry-run.json"
    work = json.loads(private.read_bytes())
    if (work["kind"] != "middleware_review_only" or work["account"] != "orgA"
            or work["authority_id"] != "workflow-A" or work["items"] != [
                {"user_id": "app-1", "record": 2, "grant_id": "rule-pro", "license": "pro",
                 "action": "unassign", "target": None}]
            or any(value in output for value in ("@", "app-1", "orgA", "rule-pro"))
            or b"@" in private.read_bytes() or (os.name != "nt" and private.stat().st_mode & 0o077)):
        raise SystemExit("Unexpected middleware selection or disclosure")
    sample = guide.split("### Compare a middleware dry run\n", 1)[1].split("```json\n", 1)[1].split("```", 1)[0]
    report = json.loads(sample.replace("2026-12-20", today).replace(
        "SHA256_OF_ORIGINAL_REQUEST", hashlib.sha256(private.read_bytes()).hexdigest()))
    for extra in (False, True):
        if extra:
            report["effects"].append(dict(report["effects"][0], user_id="extra-user"))
        (directory / "effects.json").write_text(json.dumps(report), encoding="ascii")
        receipt = directory / ("extra.json" if extra else "simulation-check.json")
        output = run("verify", "--app", "ops", "--worklist", private.name, "--before", "ops.csv",
                     "--as-of", today, "--dry-run", "effects.json", "--export", receipt.name,
                     expected=3 if extra else 0)
        data = json.loads(receipt.read_bytes())
        if (data["kind"] != "middleware_dry_run_comparison" or data["exact_match"] != (not extra)
                or data["records"] != {"2": "matches"} or data["unexpected_effects"] != ([2] if extra else [])
                or any(value in output + str(data) for value in ("app-1", "extra-user", "orgA", "rule-pro"))
                or (os.name != "nt" and receipt.stat().st_mode & 0o077)):
            raise SystemExit("Incorrect or identifying middleware simulation comparison")
        saved = directory / ("unexpected.json" if extra else "ops-before.json")
        run("snapshot", "--app", "ops", "--worklist", private.name, "--dry-run", "effects.json",
            "--dry-run-sha256", data["dry_run_sha256"], "--export", saved.name, expected=1 if extra else 0)
        if extra:
            if saved.exists():
                raise SystemExit("Unexpected effects must block middleware snapshot capture")
        else:
            pin = hashlib.sha256(saved.read_bytes()).hexdigest()
            dry_run_pin = data["dry_run_sha256"]
            run("audit", "--all", "--only", "ops", "--report-details", "proposals", "--export", "ops-proposals.json")
            run("review", "--all", "--from", "ops-proposals.json", "--decision-template", "--export", "ops-pending.json")
            sheet = json.loads((directory / "ops-pending.json").read_bytes())
            item, = sheet["items"]
            item.update(decision="accepted", reference="ops-case-42")
            reply = directory / "ops-reply.json"
            reply.write_bytes(json.dumps(sheet).encode("ascii"))
            binding = {"audit_sha256": hashlib.sha256((directory / "ops-proposals.json").read_bytes()).hexdigest(),
                       "sheet_sha256": hashlib.sha256(reply.read_bytes()).hexdigest()}
            derived = directory / "ops-request.json"
            output = run("review", "--all", "--from", "ops-proposals.json", "--decisions", reply.name,
                         "--sheet-sha256", binding["sheet_sha256"], "--middleware-records", "ops-audit.json",
                         "--export", derived.name)
            if (derived.read_bytes() != private.read_bytes()
                    or any(value in output for value in ("app-1", "rule-pro", "ops-case-42", "orgA", "@"))
                    or (os.name != "nt" and derived.stat().st_mode & 0o077)):
                raise SystemExit("Private middleware request differs from the accepted selection or disclosed IDs")
            run("snapshot", "--app", "ops", "--worklist", private.name, "--dry-run", "effects.json",
                "--dry-run-sha256", dry_run_pin, "--from", "ops-proposals.json", "--decisions", reply.name,
                "--sheet-sha256", binding["sheet_sha256"], "--export", "ops-linked.json")
            linked = (directory / "ops-linked.json").read_bytes()
            if b"ops-case-42" in linked or b"rule-pro" in linked or b"@" in linked:
                raise SystemExit("Middleware snapshot disclosed reviewer or grant details")
            linked_pin = hashlib.sha256(linked).hexdigest()
            route_args, attempt = check_submission(directory, binary, run, guide, today, linked_pin, private)
    (directory / "ops.csv").write_text(roster.replace("app-1", "app-2"), encoding="ascii")
    if json.loads(run("app", "ownership", "ops", "--json", expected=3))["counts"]["blocked"] != {"mismatch": 1}:
        raise SystemExit("Recycled email must not identify a middleware assignment")
    (directory / "ops-observed.csv").write_text(
        "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n"
        f"custom,ops,orgA,{today},app-1,lee@example.com,pro,false,true,false\n", encoding="ascii")
    run("verify", "--app", "ops", "--worklist", private.name, "--snapshot", "ops-before.json",
        "--snapshot-sha256", pin, "--observed", "ops-observed.csv", "--as-of", today,
        "--whole-inventory", "--export", "ops-verified.json")
    verified = json.loads((directory / "ops-verified.json").read_bytes())
    if (verified["version"] != 4 or verified["dry_run_sha256"] != dry_run_pin
            or verified["snapshot_sha256"] != pin or verified["records"] != {"2": "matches"}
            or any(value in str(verified) for value in ("app-1", "orgA", "rule-pro", "@"))):
        raise SystemExit("Incorrect middleware snapshot replay or disclosure")
    run("verify", "--app", "ops", "--worklist", private.name, "--snapshot", "ops-linked.json",
        "--snapshot-sha256", linked_pin, "--observed", "ops-observed.csv", "--as-of", today,
        "--whole-inventory", "--export", "ops-linked-verified.json")
    expected = dict(verified, version=6, decisions=binding, snapshot_sha256=linked_pin)
    if json.loads((directory / "ops-linked-verified.json").read_bytes()) != expected:
        raise SystemExit("Decision-bound replay must preserve the exact simulation and independent result")
    for version, snap, digest, receipt in [
        (4, "ops-before.json", pin, "ops-verified.json"),
        (6, "ops-linked.json", linked_pin, "ops-linked-verified.json"),
    ]:
        receipt_pin = hashlib.sha256((directory / receipt).read_bytes()).hexdigest()
        replay = ("app", "replay", "--worklist", private.name, "--snapshot", snap,
                  "--snapshot-sha256", digest, "--receipt", receipt, "--receipt-sha256", receipt_pin,
                  "--observed", "ops-observed.csv", "--json")
        output = run(*replay)
        history = json.loads(output)
        if (history["receipt_version"] != version or history["needs_review"]
                or history["applications"]["custom"]["selected"]["matched"] != 1
                or any(s in output for s in ("@", "ops", "orgA", "app-1", receipt_pin, dry_run_pin))):
            raise SystemExit("Historical workflow comparison lost its scope or exposed private identifiers")
        example = guide.split("### Check independent middleware grants\n", 1)[1]
        grants = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0]
                            .replace("RECEIPT_PIN", receipt_pin).replace("2026-12-20", today))
        actual = directory / "workflow-observed.json"
        for stale in (False, True):
            if stale:
                grants["observations"][0]["source_grants"] = ["rule-pro"]
            actual.write_bytes(json.dumps(grants).encode("ascii"))
            grant_pin = hashlib.sha256(actual.read_bytes()).hexdigest()
            comparison = (*replay, "--middleware-observed", actual.name, "--middleware-sha256", grant_pin)
            output = run(*comparison, expected=3 if stale else 0)
            both = json.loads(output)
            if (both["version"] != 2 or both["exact_match"] != (not stale)
                    or both["effective"] != {k: v for k, v in history.items() if k not in ("kind", "version")}
                    or both["middleware"] != {"matched": int(not stale), "differs": int(stale),
                                              "incomplete": 0, "unexpected": 0}
                    or any(s in output for s in ("@", "ops", "orgA", "app-1", "workflow-A", "rule-pro",
                                                 grant_pin, receipt_pin, dry_run_pin))):
                raise SystemExit("Workflow grants obscured application outcomes or disclosed private data")
            routed = run(*comparison, *route_args, expected=1 if version == 4 else (3 if stale else 0))
            if (version == 4 and routed) or (version == 6 and json.loads(routed) != dict(both, version=3)):
                raise SystemExit("Only decision-bound receipts can reproduce the receiver route")
            if version == 6 and not stale:
                check_receiver_journal(directory, run, (*comparison, *route_args), attempt,
                                       (directory / receipt).read_bytes(), grant_pin, both)

    for app, section, options, reviews in (
        ("dropbox", "Dropbox team licenses", ["--plan", "advanced"], 3),
        ("zoominfo", "ZoomInfo Usage Insights", [], 2),
    ):
        example = guide.split(f"### {section}\n", 1)[1].split("\n### ", 1)[0]
        roster = example.split("```csv\n", 1)[1].split("```", 1)[0]
        run("app", "add", app, *options, "--recommended", "--coverage-days", "120")
        complete_roster(app, "mapped", f"{app}-roster.csv", roster)
        audit = run("audit", "--app", app, f"{app}-roster.csv", "--as-of", "2026-12-20")
        if (f"proposals: 0 | reviews: {reviews} | keeps: 1" not in audit
                or "Inactive: 1 |" not in audit or "@" in audit):
            raise SystemExit(f"Unexpected {app} license count, activity classification or disclosure")

    example = guide.split("### Docker product licenses\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "docker", "--plan", "business", "--account", "studio",
        "--recommended", "--coverage-days", "90")
    _, assignments, insights = example.split("```csv\n")
    complete_roster("docker", "docker", "licenses.csv", assignments.split("```")[0])
    (directory / "insights.csv").write_text(insights.split("```")[0], encoding="ascii")
    run("app", "import", "docker", "--format", "docker", "--roster", "licenses.csv",
        "--report", "insights.csv", "--as-of", "2026-12-20", "--period", "90", "--out", "docker.csv")
    audit = run("audit", "--app", "docker", "docker.csv", "--as-of", "2026-12-20")
    if "proposals: 0 | reviews: 3 | keeps: 1" not in audit or "Inactive: 1 |" not in audit or "@" in audit:
        raise SystemExit("Unexpected Docker license reviews or disclosure")

    example = guide.split("### Zendesk agent seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "zendesk", "--plan", "suite", "--account", "example",
        "--recommended", "--coverage-days", "120")
    complete_roster("zendesk", "zendesk", "agents.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "agents.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    check = run("app", "fetch", "zendesk", "--roster", "agents.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat(),
                "--require-report", "agents.json", "--period", "120")
    if ("GET requests: 1" not in check or "paid agent IDs to Zendesk" not in check
            or "No credential read" not in check or "@" in check or "example" in check):
        raise SystemExit("Unexpected Zendesk reader preflight or identity disclosure")
    check_reader_reference("zendesk", "zendesk", "agents.csv", "agents.json",
                           120, {"101": "2026-05-12", "102": "2026-12-19", "103": "", "104": ""})
    run("app", "import", "zendesk", "--format", "zendesk", "--roster", "agents.csv",
        "--report", "agents.json", "--as-of", "2026-12-20", "--period", "120", "--out", "zendesk.csv")
    audit = run("audit", "--app", "zendesk", "zendesk.csv", "--as-of", "2026-12-20")
    if "proposals: 0 | reviews: 3 | keeps: 1" not in audit or "Inactive: 1 |" not in audit or "@" in audit:
        raise SystemExit("Unexpected Zendesk agent classification or disclosure")

    example = guide.split("### ClickUp Workspace members\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "clickup", "--plan", "enterprise", "--account", "7001",
        "--recommended", "--coverage-days", "120")
    complete_roster("clickup", "clickup", "cu-members.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "cu-snapshot.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    check = run("app", "fetch", "clickup", "--roster", "cu-members.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat())
    if "5 read requests" not in check or "No credential read" not in check or "@" in check or "7001" in check:
        raise SystemExit("Unexpected ClickUp reader preflight or identity disclosure")
    check_reader_reference("clickup", "clickup", "cu-members.csv", "cu-snapshot.json",
                           120, {"101": "", "102": "2026-01-01", "103": "2026-12-15"})
    run("app", "import", "clickup", "--format", "clickup", "--roster", "cu-members.csv",
        "--report", "cu-snapshot.json", "--as-of", "2026-12-20", "--period", "120", "--out", "cu.csv")
    audit = run("audit", "--app", "clickup", "cu.csv", "--as-of", "2026-12-20", "--export", "cu.json")
    summary = json.loads((directory / "cu.json").read_bytes())["summary"]
    if ("@" in audit or summary["changes"] or summary["reviews"] != 2 or summary["keeps"] != 1
            or summary["opportunities"]["inactive"] != 1 or summary.get("billing") is not None):
        raise SystemExit("Unexpected ClickUp member reviews, charges or disclosure")

    example = guide.split("### Asana organization seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "asana", "--plan", "enterprise-plus", "--account", "7003",
        "--recommended", "--days", "60", "--coverage-days", "80")
    complete_roster("asana", "asana", "org.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "logins.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    run("app", "import", "asana", "--format", "asana", "--roster", "org.csv",
        "--report", "logins.json", "--as-of", "2026-12-20", "--period", "80", "--out", "asana.csv")
    audit = run("audit", "--app", "asana", "asana.csv", "--as-of", "2026-12-20", "--export", "asana.json")
    summary = json.loads((directory / "asana.json").read_bytes())["summary"]
    if ("@" in audit or summary["changes"] or summary["reviews"] != 2 or summary["keeps"] != 1
            or summary["opportunities"]["inactive"] != 1 or summary.get("billing") is not None):
        raise SystemExit("Unexpected Asana member reviews, charges or disclosure")

    example = guide.split("### Cursor team seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "cursor", "--plan", "enterprise", "--account", "7011",
        "--recommended", "--days", "30", "--coverage-days", "31")
    complete_roster("cursor", "cursor", "cursor-team.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "cursor-usage.json").write_text(cursor_example(example), encoding="ascii")
    run("app", "import", "cursor", "--format", "cursor", "--roster", "cursor-team.csv",
        "--report", "cursor-usage.json", "--period", "31", "--as-of", "2026-12-20", "--out", "cursor.csv")
    audit = run("audit", "--app", "cursor", "cursor.csv", "--as-of", "2026-12-20",
                "--report-details", "follow-ups", "--export", "cursor.json")
    report = json.loads((directory / "cursor.json").read_bytes())
    summary = report["summary"]
    if ("@" in audit or "Record " in audit or summary["changes"] or summary["reviews"] != 2 or summary["keeps"]
            or [r["classification"] for r in report["records"]] != ["inactive", "insufficient_evidence"]
            or report["records"][0]["unresolved_activity"] or len(report["records"][1]["unresolved_activity"]) != 1
            or summary["opportunities"]["inactive"] != 1 or summary.get("billing") is not None
            or "903" in (directory / "cursor.csv").read_text(encoding="ascii")):
        raise SystemExit("Unexpected Cursor paid seat reviews, charges or disclosure")

    example = guide.split("### Airtable paid collaborators\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "airtable", "--name", "boards", "--plan", "team", "--account", "wspSample",
        "--recommended", "--coverage-days", "180")
    complete_roster("boards", "mapped", "workspace.csv", example.split("```csv\n")[1].split("```")[0])
    audit = run("audit", "--app", "boards", "workspace.csv", "--as-of", "2026-12-20")
    if "@" in audit or "proposals: 0 | reviews: 1 | keeps: 1" not in audit or "Inactive: 1" not in audit:
        raise SystemExit("Unexpected Airtable Team Commenter review")
    run("app", "add", "airtable", "--plan", "enterprise-scale", "--account", "entExample",
        "--recommended", "--coverage-days", "180")
    complete_roster("airtable", "airtable", "editors.csv", example.split("```csv\n")[2].split("```")[0])
    (directory / "snapshot.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    run("app", "import", "airtable", "--format", "airtable", "--roster", "editors.csv",
        "--report", "snapshot.json", "--period", "180", "--as-of", "2026-12-20", "--out", "airtable.csv")
    audit = run("audit", "--app", "airtable", "airtable.csv", "--as-of", "2026-12-20", "--export", "at.json")
    summary = json.loads((directory / "at.json").read_bytes())["summary"]
    if ("@" in audit or summary["changes"] or summary["reviews"] != 2 or summary["keeps"] != 1
            or summary["opportunities"]["inactive"] != 1 or summary.get("billing") is not None):
        raise SystemExit("Unexpected Airtable Editor reconciliation")

    example = guide.split("### Claude Enterprise activity\n", 1)[1].split("\n### ", 1)[0]
    organization = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
    run("app", "add", "claude", "--plan", "enterprise-usage", "--account", organization,
        "--recommended", "--coverage-days", "180")
    complete_roster("claude", "claude", "claude-seats.csv", example.split("```csv\n")[1].split("```")[0])
    pages = json.loads(example.split("```json\n")[1].split("```")[0])
    report = directory / "claude-activity.json"
    report.write_text(json.dumps(pages), encoding="ascii")
    command = ("app", "import", "claude", "--format", "claude", "--roster", "claude-seats.csv",
               "--report", report.name, "--as-of", "2026-12-20", "--period", "180")
    run(*command, "--out", "claude.csv")
    verified = run(*command, "--verify", "claude.csv")
    audit = run("audit", "--app", "claude", "claude.csv", "--as-of", "2026-12-20", "--export", "claude.json")
    summary = json.loads((directory / "claude.json").read_bytes())["summary"]
    if ("5 assigned | 2 pending invitations | 20 purchased | 13 available" not in audit
            or any(key in audit + verified for key in ("@", organization, "user_Example", "2026-07-03"))
            or summary["changes"] or summary["reviews"] != 2 or summary["keeps"] != 3
            or summary["opportunities"]["inactive"] != 1 or summary["billing"] is not None):
        raise SystemExit("Unexpected Claude Enterprise capacity, activity, charges or disclosure")
    preflight = ("app", "fetch", "claude", "--roster", "claude-seats.csv", "--check-only",
                 "--as-of", "2026-12-20", "--require-report", report.name)
    checked = run(*preflight, "--period", "180", "--show-roster-pin")
    if roster_pin(checked) != roster_pin(run(*command, "--check-only", "--show-roster-pin")):
        raise SystemExit("Claude native import and offline reader disagree on assigned seats")
    if ("5 assignments checked locally" not in checked or "No credential read" not in checked
            or any(key in checked for key in ("@", organization, "user_Example", "2026-07-03"))):
        raise SystemExit("Unexpected Claude reader preflight or identity disclosure")
    check_reader_reference("claude", "claude", "claude-seats.csv", report.name, 180,
                           {"user_ExampleA": "", "user_ExampleB": "2026-12-20",
                            "user_ExampleC": "2026-07-03", "user_ExampleD": "2026-06-24", "user_ExampleE": ""})
    pages["starting_date"] = "2026-06-23"
    report.write_text(json.dumps(pages), encoding="ascii")
    run(*preflight, "--period", "181", expected=1)
    pages["starting_date"] = "2026-06-24"
    pages["pages"].pop()
    report.write_text(json.dumps(pages), encoding="ascii")
    run(*command, "--out", "partial-claude.csv", expected=1)
    if (directory / "partial-claude.csv").exists():
        raise SystemExit("Incomplete Claude Analytics produced an inventory")

    example = guide.split("### Postman team seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "postman", "--plan", "enterprise", "--account", "7009",
        "--recommended", "--coverage-days", "180")
    complete_roster("postman", "postman", "pm-team.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "pm-activity.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    run("app", "import", "postman", "--format", "postman", "--roster", "pm-team.csv",
        "--report", "pm-activity.json", "--as-of", "2026-12-20", "--period", "180", "--out", "pm.csv")
    audit = run("audit", "--app", "postman", "pm.csv", "--as-of", "2026-12-20", "--export", "pm.json")
    summary = json.loads((directory / "pm.json").read_bytes())["summary"]
    if ("@" in audit or summary["changes"] or summary["reviews"] != 3 or summary["keeps"] != 1
            or summary["opportunities"]["inactive"] != 1 or summary.get("billing") is not None):
        raise SystemExit("Unexpected Postman team reviews, charges or disclosure")

    example = guide.split("### monday Work Management\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "monday", "--plan", "standard", "--account", "7002",
        "--recommended", "--coverage-days", "120")
    complete_roster("monday", "api", "work.csv", example.split("```csv\n")[1].split("```")[0])
    check = run("app", "fetch", "monday", "--roster", "work.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat())
    if "3 assignments checked locally" not in check or "activity on 1." not in check or "@" in check:
        raise SystemExit("Unexpected monday.com roster preflight or disclosure")

    example = guide.split("### Freshdesk full-time agents\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "freshdesk", "--plan", "pro", "--account", "help",
        "--recommended", "--coverage-days", "120")
    complete_roster("freshdesk", "mapped", "full-time.csv", example.split("```csv\n")[1].split("```")[0])
    with (directory / "seatwise.d/freshdesk.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
    audit = run("audit", "--app", "freshdesk", "full-time.csv", "--as-of", "2026-12-20",
                "--export", "full-time.json")
    bill = json.loads((directory / "full-time.json").read_bytes())["summary"]["billing"]
    if ("proposals: 0 | reviews: 2 | keeps: 2" not in audit or "Inactive: 1 |" not in audit or "@" in audit
            or bill["inventory"]["full-time"]["projected"] != 4 or bill["next_month_savings_cents"] != 0
            or bill["renewal_split"] != {"without_changes_cents": 24000, "from_changes_cents": 0}):
        raise SystemExit("Unexpected Freshdesk agent reviews, charges or disclosure")

    for app, heading, plan, reviews, monthly, annual in (
        ("linear", "Linear workspace members", "business", 1, 3600, 0),
        ("calendly", "Calendly organization seats", "teams", 2, 6000, 18000),
    ):
        example = guide.split(f"### {heading}\n", 1)[1].split("\n### ", 1)[0]
        run("app", "add", app, "--plan", plan, "--account", "studio",
            "--recommended", "--coverage-days", "120")
        inventory = example.split("```csv\n")[1].split("```")[0]
        complete_roster(app, "mapped", f"{app}.csv", inventory)
        with (directory / f"seatwise.d/{app}.toml").open("a", encoding="ascii") as profile:
            profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
        audit = run("audit", "--app", app, f"{app}.csv", "--as-of", "2026-12-20",
                    "--export", f"{app}.json")
        summary = json.loads((directory / f"{app}.json").read_bytes())["summary"]
        bill = summary["billing"]
        if ("@" in audit or summary["changes"] or summary["reviews"] != reviews
                or summary["opportunities"]["inactive"] != 1 or bill["current_monthly_cents"] != monthly
                or bill["inventory"]["seat"]["projected"] != 3
                or bill["renewal_split"] != {"without_changes_cents": annual, "from_changes_cents": 0}):
            raise SystemExit(f"Unexpected {app} membership, review or billing result")
        if app == "calendly":
            complete_roster(app, "mapped", "waiting.csv", inventory.replace(",3,0,", ",3,1,"))
            run("audit", "--app", app, "waiting.csv", "--as-of", "2026-12-20", "--export", "waiting.json")
            waiting = json.loads((directory / "waiting.json").read_bytes())["summary"]
            if waiting.get("billing") is not None or "pending" not in waiting["limitation"]:
                raise SystemExit("Pending Calendly invitations must block pricing")

    example = guide.split("### Compare contract quantities\n", 1)[1].split("\n### ", 1)[0]
    (directory / "capacity.toml").write_text(example.split("```toml\n", 1)[1].split("```", 1)[0], encoding="ascii")
    statement = example.split("```json\n", 1)[1].split("```", 1)[0]
    capacity = ("app", "capacity", "jamf", "--contract", "capacity.toml", "--as-of", "2026-12-20")
    run(*capacity, "--template", "statement.json")
    blank = json.loads((directory / "statement.json").read_bytes())
    if blank != dict(json.loads(statement), complete=False, observed=None):
        raise SystemExit("Unexpected scope or prefilled observation in capacity template")
    command = (*capacity, "--statement", "statement.json", "--json")
    if run(*command, expected=1):
        raise SystemExit("Blank statement treated as a measurement")
    (directory / "statement.json").write_text(statement, encoding="ascii")
    output = run(*command)
    result = json.loads(output)
    if ("fleet42" in output or result["kind"] != "capacity_comparison" or result["version"] != 1
            or result["comparison"] != {"plan": "jamf-for-mac", "unit": "macos_device", "cumulative": False,
                                        "purchased": 40, "observed": 43, "above_purchase": 3, "below_purchase": 0}):
        raise SystemExit("Incorrect or identifying Jamf capacity comparison")
    group = guide.split("### Compare several contracts together\n", 1)[1].split("\n### ", 1)[0]
    (directory / "credits.capacity.toml").write_text(group.split("```toml\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "capacity", "workday", "--contract", "credits.capacity.toml", "--template", "credits.capacity.json",
        "--as-of", "2026-12-20")
    credits = directory / "credits.capacity.json"
    usage = json.loads(credits.read_bytes())
    if usage["cumulative"] is not True or usage["unit"] != "flex_credit":
        raise SystemExit("Expected a cumulative credit statement")
    credits.write_text(json.dumps(dict(usage, observed=810, complete=True)), encoding="ascii")
    fleet = ("--pair", "jamf", "capacity.toml", "statement.json")
    overview = ("contracts", "capacity", "--as-of", "2026-12-20", "--json", *fleet)
    report = directory / "selected.capacity.json"
    if run(*overview, *fleet, "--export", report.name, expected=1) or report.exists():
        raise SystemExit("Repeated capacity subscription produced a report")
    output = run(*overview, "--pair", "workday", "credits.capacity.toml", credits.name, "--export", report.name)
    summary = json.loads(output)
    devices, pool = summary["contracts"]
    if (summary != json.loads(report.read_bytes()) or summary["kind"] != "capacity_overview" or summary["version"] != 1
            or summary["contracts_above_purchase"] != 1 or summary["contracts_below_purchase"] != 1
            or devices["comparison"] != result["comparison"] or pool["comparison"]["below_purchase"] != 190
            or (devices["covered_days_left"], pool["covered_days_left"]) != (12, 102)
            or any(value in output for value in ("fleet42", "pool42", ".toml", ".json"))):
        raise SystemExit("Unexpected mixed capacity results or private scope disclosure")
    earlier = "2026-11-30"
    (directory / "earlier-fleet.capacity.json").write_text(
        json.dumps(dict(json.loads(statement), as_of=earlier, observed=46)), encoding="ascii")
    previous = directory / "earlier-credits.capacity.json"
    previous.write_text(json.dumps(dict(usage, as_of=earlier, observed=700, complete=True)), encoding="ascii")
    interval = ("contracts", "capacity", "--since", earlier, "--as-of", "2026-12-20", "--json",
                "--history", "jamf", "capacity.toml", "earlier-fleet.capacity.json", "statement.json",
                "--history", "workday", "credits.capacity.toml", previous.name, credits.name)
    changes = json.loads(run(*interval))
    fleet_change, credit_change = changes["contracts"]
    if (changes["version"] != 2 or changes["since"] != earlier
            or fleet_change["movement"] != {"kind": "snapshot", "previous_observed": 46, "net_change": -3}
            or credit_change["movement"] != {"kind": "cumulative", "previous_observed": 700, "additional_consumed": 110}
            or fleet_change["comparison"] != devices["comparison"] or credit_change["comparison"] != pool["comparison"]):
        raise SystemExit("Unexpected snapshot or cumulative consumption history")
    previous.write_text(json.dumps(dict(usage, as_of=earlier, observed=811, complete=True)), encoding="ascii")
    if run(*interval, "--export", "invalid.capacity.json", expected=1) or (directory / "invalid.capacity.json").exists():
        raise SystemExit("Decreasing credit consumption produced a report")
    (directory / "statement.json").write_text(statement.replace("macos_device", "mobile_device"), encoding="ascii")
    if run(*command, expected=1) or run("app", "add", "jamf", expected=1):
        raise SystemExit("Mixed platforms or named-seat setup produced a result")

    example = guide.split("### ServiceNow ITSM Fulfiller Users\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "servicenow", "--name", "helpdesk", "--plan", "itsm-fulfiller",
        "--account", "desk42", "--recommended", "--coverage-days", "120")
    complete_roster("helpdesk", "mapped", "fulfillers.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    command = ("audit", "--app", "helpdesk", "fulfillers.csv", "--as-of", "2026-12-20")
    audit = run(*command, "--show", "follow-ups")
    if ("assignments: 7 | proposals: 0 | reviews: 4 | keeps: 3" not in audit
            or "7 allocated | 5 purchased | 2 over-allocated" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "ITSM activity coverage" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "desk42", "aaaaaaa1", "2026-09-02"))):
        raise SystemExit("Unexpected ITSM allocation, review or disclosure")
    fulfillers = directory / "fulfillers.csv"
    fulfillers.write_text(fulfillers.read_text(encoding="ascii").replace(",group,true,", ",group,false,", 1),
                          encoding="ascii")
    run(*command, expected=1)

    example = guide.split("### LinkedIn Recruiter Searchers\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "linkedin-recruiter", "--name", "recruiting", "--plan", "recruiter",
        "--account", "hiring42", "--recommended", "--coverage-days", "120")
    complete_roster("recruiting", "mapped", "searchers.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    command = ("audit", "--app", "recruiting", "searchers.csv", "--as-of", "2026-12-20")
    audit = run(*command, "--show", "follow-ups")
    if ("assignments: 7 | proposals: 0 | reviews: 4 | keeps: 3" not in audit
            or "Inactive: 1 |" not in audit or "visits alone" not in audit or "48-hour" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "hiring42", "2026-09-02"))):
        raise SystemExit("Unexpected Recruiter Searcher findings or disclosure")
    searchers = directory / "searchers.csv"
    searchers.write_text(searchers.read_text(encoding="ascii").replace(",creator,", ",collaborator,", 1),
                         encoding="ascii")
    run(*command, expected=1)

    example = guide.split("### LastPass company licenses\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "lastpass", "--plan", "business", "--account", "company42",
        "--recommended", "--coverage-days", "120")
    complete_roster("lastpass", "mapped", "enrolled.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    command = ("audit", "--app", "lastpass", "enrolled.csv", "--as-of", "2026-12-20")
    audit = run(*command, "--show", "follow-ups")
    if ("assignments: 7 | proposals: 0 | reviews: 3 | keeps: 4" not in audit
            or "7 enrolled + 2 reserved = 9 consumed of 12 purchased | 3 available" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "offline use" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "company42", "2026-09-02"))):
        raise SystemExit("Unexpected LastPass usage, capacity or disclosure")
    enrolled = directory / "enrolled.csv"
    enrolled.write_text(enrolled.read_text(encoding="ascii").replace(",7,2,9,", ",7,0,9,"), encoding="ascii")
    run(*command, expected=1)

    example = guide.split("### 1Password Business\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "onepassword", "--plan", "business", "--account", "team-1",
        "--recommended", "--coverage-days", "120")
    complete_roster("onepassword", "mapped", "team.csv", example.split("```csv\n")[1].split("```")[0])
    with (directory / "seatwise.d/onepassword.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
    audit = run("audit", "--app", "onepassword", "team.csv", "--as-of", "2026-12-20",
                "--export", "adoption.json")
    bill = json.loads((directory / "adoption.json").read_bytes())["summary"]["billing"]
    if ("proposals: 0 | reviews: 2 | keeps: 2" not in audit or "Inactive: 1 |" not in audit or "@" in audit
            or bill["current_monthly_cents"] != 2400 or bill["renewal_annual_savings_cents"] != 0):
        raise SystemExit("Unexpected 1Password Business adoption reviews, guest charges or disclosure")

    example = guide.split("### HubSpot seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "hubspot", "--plan", "starter-seats", "--account", "1042",
        "--recommended", "--coverage-days", "120")
    complete_roster("hubspot", "mapped", "hubspot.csv", example.split("```csv\n")[1].split("```")[0])
    with (directory / "seatwise.d/hubspot.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
    audit = run("audit", "--app", "hubspot", "hubspot.csv", "--as-of", "2026-12-20",
                "--export", "hubspot.json")
    bill = json.loads((directory / "hubspot.json").read_bytes())["summary"]["billing"]
    if ("proposals: 1 | reviews: 1 | keeps: 2" not in audit or "@" in audit
            or bill["next_month_savings_cents"] != 0
            or bill["inventory"]["view-only"]["additional_needed"] != 0
            or bill["inventory"]["core"]["reusable_after"] != 2
            or bill["renewal_split"] != {"without_changes_cents": 30000, "from_changes_cents": 30000}):
        raise SystemExit("Unexpected HubSpot eligibility, capacity, renewal estimate or disclosure")

    example = guide.split("### Canva Enterprise\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "canva", "--plan", "enterprise", "--account", "studio",
        "--recommended", "--coverage-days", "120")
    complete_roster("canva", "canva", "canva-paid.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "canva.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    run("app", "import", "canva", "--format", "canva", "--roster", "canva-paid.csv",
        "--report", "canva.json", "--as-of", "2026-12-20", "--period", "120", "--out", "canva.csv")
    audit = run("audit", "--app", "canva", "canva.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "unpriced" not in audit
            or any(value in audit for value in ("@", "U103", "studio", "2026-09-01"))):
        raise SystemExit("Unexpected Canva activity, pricing or disclosure")

    example = guide.split("### Lucidchart and Lucidspark\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "lucidchart", "--plan", "enterprise-suite",
        "--account", "815-12345678-abcd-4321-a123-123456789abc", "--recommended", "--coverage-days", "120")
    complete_roster("lucidchart", "lucid-licenses", "lucid-paid.csv", example.split("```csv\n")[1].split("```")[0])
    (directory / "lucid.json").write_text(example.split("```json\n")[1].split("```")[0], encoding="ascii")
    run("app", "import", "lucidchart", "--format", "lucid-licenses", "--roster", "lucid-paid.csv",
        "--report", "lucid.json", "--as-of", "2026-12-20", "--period", "120", "--out", "lucid.csv")
    audit = run("audit", "--app", "lucidchart", "lucid.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "shape library" not in audit or "unpriced" not in audit
            or any(value in audit for value in ("@", "12345678-abcd", "2026-09-01"))):
        raise SystemExit("Unexpected Lucid Suite activity, pricing or disclosure")

    example = guide.split("### Mural tiered Members\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "mural", "--plan", "enterprise-tiered", "--account", "studio",
        "--recommended", "--coverage-days", "120")
    complete_roster("mural", "mapped", "mural.csv", example.split("```csv\n")[1].split("```")[0])
    with (directory / "seatwise.d/mural.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
    audit = run("audit", "--app", "mural", "mural.csv", "--as-of", "2026-12-20",
                "--show", "follow-ups", "--export", "mural.json")
    bill = json.loads((directory / "mural.json").read_bytes())["summary"]["billing"]
    if ("proposals: 1 | reviews: 1 | keeps: 3" not in audit or "@" in audit
            or "Record 3: full" not in audit or "reports can lag" not in audit
            or bill["current_monthly_cents"] != 15000 or bill["next_month_savings_cents"] != 0
            or bill["inventory"]["limited"]["projected"] != 2
            or bill["inventory"]["full"]["reusable_after"] != 2
            or bill["renewal_split"] != {"without_changes_cents": 24000, "from_changes_cents": 24000}):
        raise SystemExit("Unexpected Mural membership, activity coverage or renewal opportunity")

    example = guide.split("### Zoom Workplace licenses\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "zoom", "--name", "workplace", "--plan", "pro-workplace",
        "--account", "87654", "--recommended", "--coverage-days", "120")
    complete_roster("workplace", "mapped", "calls.csv", example.split("```csv\n")[1].split("```")[0])
    with (directory / "seatwise.d/workplace.toml").open("a", encoding="ascii") as profile:
        profile.write("\n" + example.split("```toml\n")[1].split("```")[0])
    audit = run("audit", "--app", "workplace", "calls.csv", "--as-of", "2026-04-30",
                "--show", "follow-ups", "--export", "calls.json")
    bill = json.loads((directory / "calls.json").read_bytes())["summary"]["billing"]
    if ("proposals: 1 | reviews: 2 | keeps: 2" not in audit or "@" in audit
            or "dependent Zoom licenses" not in audit or "Meetings Basic permission" not in audit
            or bill["current_monthly_cents"] != 9600 or bill["next_month_savings_cents"] != 0
            or bill["inventory"]["basic"]["projected"] != 1
            or bill["renewal_split"] != {"without_changes_cents": 19200, "from_changes_cents": 19200}):
        raise SystemExit("Unexpected Zoom Workplace eligibility, renewal opportunity or disclosure")

    example = guide.split("### Smartsheet paid Members\n", 1)[1].split("\n### ", 1)[0]
    members, seats = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    run("app", "add", "smartsheet", "--plan", "business", "--account", "team-1",
        "--recommended", "--coverage-days", "120")
    complete_roster("smartsheet", "smartsheet", "sheet-members.csv", members)
    (directory / "sheet-seats.csv").write_text(seats, encoding="ascii")
    run("app", "import", "smartsheet", "--format", "smartsheet", "--roster", "sheet-members.csv",
        "--report", "sheet-seats.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "sheets.csv")
    audit = run("audit", "--app", "smartsheet", "sheets.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 3 | keeps: 1" not in audit
            or "Inactive: 1 | underutilized: 1 |" not in audit or "@" in audit):
        raise SystemExit("Unexpected Smartsheet paid Member reviews or disclosure")

    example = guide.split("### Webex Suite\n", 1)[1].split("\n### ", 1)[0]
    seats, users = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    run("app", "add", "webex", "--plan", "suite", "--account", "studio",
        "--recommended", "--coverage-days", "120")
    complete_roster("webex", "webex", "suite-seats.csv", seats)
    (directory / "control.csv").write_text(users, encoding="ascii")
    run("app", "import", "webex", "--format", "webex", "--roster", "suite-seats.csv",
        "--report", "control.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "webex.csv")
    audit = run("audit", "--app", "webex", "webex.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 2 | keeps: 1" not in audit
            or "Inactive: 1 |" not in audit or "@" in audit or "studio" in audit):
        raise SystemExit("Unexpected Webex site assignment, activity classification or disclosure")

    example = guide.split("### Docusign eSignature senders\n", 1)[1].split("\n### ", 1)[0]
    seats, activity = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    account = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
    run("app", "add", "docusign", "--plan", "standard", "--account", account,
        "--recommended", "--coverage-days", "120")
    complete_roster("docusign", "docusign", "esign-seats.csv", seats)
    esign = ("app", "import", "docusign", "--format", "docusign", "--roster", "esign-seats.csv",
             "--report", "sends.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "esign.csv")
    (directory / "sends.csv").write_text(activity.replace("Active", "Closed", 1), encoding="ascii")
    run(*esign[:-2], "--check-only", expected=1)
    run(*esign, expected=1)
    if (directory / "esign.csv").exists():
        raise SystemExit("Unexpected output for a closed Docusign account user")
    (directory / "sends.csv").write_text(activity, encoding="ascii")
    checked = run(*esign[:-2], "--check-only")
    if ("Import checked: 5 assignments" not in checked or "@" in checked
            or account in checked or (directory / "esign.csv").exists()):
        raise SystemExit("Unexpected output from Docusign import check")
    run(*esign)
    audit = run("audit", "--app", "docusign", "esign.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "unpriced" not in audit
            or "@" in audit or account in audit or "2026-09-03" in audit
            or "Envelopes Sent" in (directory / "esign.csv").read_text()):
        raise SystemExit("Unexpected Docusign assignment, sender classification or disclosure")

    example = guide.split("### Salesloft package seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "salesloft", "--plan", "advanced", "--account", "team42",
        "--recommended", "--coverage-days", "120")
    sellers = example.split("```csv\n", 1)[1].split("```", 1)[0]
    complete_roster("salesloft", "mapped", "sellers.csv", sellers)
    audit = run("audit", "--app", "salesloft", "sellers.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "unregistered" not in audit
            or "unpriced" not in audit or "@" in audit or "team42" in audit or "2026-09-02" in audit):
        raise SystemExit("Unexpected Salesloft package, activity or disclosure")
    (directory / "mixed-sales.csv").write_text(sellers.replace("advanced", "premier", 1), encoding="ascii")
    run("audit", "--app", "salesloft", "mixed-sales.csv", "--as-of", "2026-12-20", expected=1)

    example = guide.split("### Apollo Organization\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "apollo", "--plan", "organization", "--account", "a" * 24,
        "--recommended", "--coverage-days", "120")
    complete_roster("apollo", "apollo-users", "paid-apollo.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    (directory / "apollo.json").write_text(example.split("```json\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "import", "apollo", "--format", "apollo-users", "--roster", "paid-apollo.csv",
        "--report", "apollo.json", "--as-of", "2026-12-20", "--period", "120", "--out", "apollo.csv")
    audit = run("audit", "--app", "apollo", "apollo.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "access alone" not in audit or "unpriced" not in audit
            or "@" in audit or "a" * 24 in audit or "2026-09-02" in audit
            or "ops@example.com" in (directory / "apollo.csv").read_text()):
        raise SystemExit("Unexpected Apollo seat, manager, work evidence or disclosure")
    users = json.loads((directory / "apollo.json").read_text(encoding="ascii"))
    users["pages"][0]["users"][-1]["permission_set_id"] = "c" * 24
    (directory / "changed-apollo.json").write_text(json.dumps(users), encoding="ascii")
    run("app", "import", "apollo", "--format", "apollo-users", "--roster", "paid-apollo.csv",
        "--report", "changed-apollo.json", "--as-of", "2026-12-20", "--period", "120",
        "--out", "mismatched-apollo.csv", expected=1)
    if (directory / "mismatched-apollo.csv").exists():
        raise SystemExit("Apollo permission profile mismatch produced a file")

    example = guide.split("### Adobe Creative Cloud\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "adobe-creative-cloud", "--name", "studio", "--plan", "enterprise-named",
        "--account", "org42", "--workspace", "suite42", "--recommended", "--coverage-days", "120")
    creative = example.split("```csv\n", 1)[1].split("```", 1)[0]
    complete_roster("studio", "mapped", "creative.csv", creative)
    audit = run("audit", "--app", "studio", "creative.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "allocations: 6 user + 1 API = 7 used of 9 purchased" not in audit
            or "Inactive: 1 |" not in audit or "overlapping Creative Cloud" not in audit or "unpriced" not in audit
            or any(value in audit for value in ("@", "u72", "org42", "design+video", "2026-09-02"))):
        raise SystemExit("Unexpected Creative Cloud allocations, reviews or disclosure")
    (directory / "incomplete.csv").write_text(creative.replace(",1,7,9,", ",0,7,9,"), encoding="ascii")
    run("audit", "--app", "studio", "incomplete.csv", "--as-of", "2026-12-20", expected=1)

    tenant = "10000000-0000-0000-0000-000000000001"
    run("app", "add", "microsoft-365", "--name", "productivity", "--plan", "spe-e3",
        "--account", tenant, "--recommended", "--coverage-days", "120",
        "--csv", "reconciled.csv", "--as-of", "2026-12-20")
    complete_roster("productivity", "microsoft-licenses", "suite-users.csv",
                    (directory / "examples/microsoft-365.roster.csv").read_text(encoding="ascii"))
    current = (directory / "suite-users.csv").read_text(encoding="ascii").replace("2026-12-20", today)
    suite = directory / "suite-today.csv"
    suite.write_text(current, encoding="ascii")
    local = ("app", "microsoft-licenses", "productivity", "--roster", suite.name, "--check-only")
    result = run(*local)
    if ("5 assignments" not in result or "No credential read" not in result
            or tenant in result or "@" in result):
        raise SystemExit("Unexpected Microsoft 365 license inventory preflight or disclosure")
    suite.write_text(current.replace(",5,8,", ",4,8,"), encoding="ascii")
    run(*local, expected=1)
    suite.unlink()
    report = "examples/microsoft-365.licenses.json"
    check = ("app", "import", "productivity", "--format", "microsoft-licenses", "--roster",
             "suite-users.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "reconciled.csv")
    conflict = json.loads((directory / report).read_bytes())
    conflict["users"][0]["licenseAssignmentStates"].pop()
    (directory / "partial.json").write_text(json.dumps(conflict), encoding="ascii")
    run(*check, "--report", "partial.json", expected=1)
    if (directory / "reconciled.csv").exists():
        raise SystemExit("Incomplete Microsoft 365 assignment paths produced an inventory")
    run(*check, "--report", report)
    comparison = ("app", "compare-connector", "productivity", "--format", "microsoft-licenses",
                  "--roster", "suite-users.csv", "--as-of", "2026-12-20", "--period", "120",
                  "--reference", report, "--json", "--candidate")
    run(*comparison, "partial.json", expected=1)
    changed = json.loads((directory / report).read_bytes())
    changed["users"][4]["licenseAssignmentStates"][0]["disabledPlans"] = ["40000000-0000-0000-0000-000000000099"]
    (directory / "changed-plan.json").write_text(json.dumps(changed), encoding="ascii")
    drift = run(*comparison, "changed-plan.json", expected=3)
    if json.loads(drift)["changed_assignments"] != 1 or any(s in drift for s in ("@", tenant, "40000000-")):
        raise SystemExit("Missed or disclosed a protected user's changed Microsoft service")
    usage = "examples/microsoft-365.usage.csv"
    roster = (directory / "suite-users.csv").read_text(encoding="ascii")
    blank = roster.replace("2026-09-01,2026-09-02,2026-09-03,2026-09-04,", ",,,,")
    (directory / "empty-dates.csv").write_text(blank, encoding="ascii")
    join_suite = ("app", "import", "productivity", "--format", "microsoft-licenses", "--roster",
                  "empty-dates.csv", "--report", report, "--as-of", "2026-12-20", "--period", "180")
    run(*join_suite, "--graph-usage", usage, "--out", "with-usage.csv")
    run(*join_suite, "--graph-usage", usage, "--verify", "with-usage.csv")
    result = (directory / "with-usage.csv").read_text(encoding="ascii")
    expected = (directory / "reconciled.csv").read_text(encoding="ascii").replace(",120\n", ",180\n")
    if blank == roster or result != expected:
        raise SystemExit("Graph usage did not reconstruct the independent Microsoft 365 dates")
    candidate = (directory / usage).read_text(encoding="ascii").replace("2026-09-01", "", 1)
    (directory / "changed-usage.csv").write_text(candidate, encoding="ascii")
    run(*join_suite, "--graph-usage", "changed-usage.csv", "--verify", "with-usage.csv", expected=1)
    compare_usage = ("app", "compare-connector", "productivity", "--format", "microsoft-usage",
                     "--licenses", report, "--reference", usage, "--candidate", "changed-usage.csv",
                     "--period", "180", "--as-of", "2026-12-20", "--json", "--roster")
    drift = json.loads(run(*compare_usage, "empty-dates.csv", expected=3))
    if drift["matches"] or drift["assignments"] != 5 or drift["changed_assignments"] != 1:
        raise SystemExit("Expected one changed Microsoft 365 activity record")
    run(*compare_usage, "suite-users.csv", expected=1)
    audit = run("audit", "--app", "productivity", "reconciled.csv", "--as-of", "2026-12-20",
                "--show", "follow-ups")
    if ("5 assigned of 8 enabled units | direct only: 2 | one group only: 2 | multiple paths: 1" not in audit
            or "proposals: 0 | reviews: 3 | keeps: 2" not in audit or "Inactive: 1 |" not in audit
            or "disabled Entra account" not in audit or "unpriced" not in audit
            or any(v in audit for v in ("@", tenant, "20000000-", "30000000-", "2026-09-01"))):
        raise SystemExit("Unexpected Microsoft 365 assignment counts, reviews or disclosure")

    run("app", "add", "microsoft-365", "--name", "enterprise", "--plan", "spe-e5",
        "--account", tenant, "--recommended", "--coverage-days", "120",
        "--csv", "enterprise.csv", "--as-of", "2026-12-20")
    for source, target in [("suite-users.csv", "e5.csv"), (report, "e5.json")]:
        data = (directory / source).read_text(encoding="ascii")
        data = data.replace("SPE_E3", "SPE_E5").replace("05e9a617-0261-4cee-bb44-138d3ef5d965",
                                                        "06ebc4ee-1bb5-47dd-8120-11324bc54e06")
        data = data.replace("20000000-", "22000000-").replace("@example.com", "@example.org")
        (directory / target).write_text(data, encoding="ascii")
    run("app", "import", "enterprise", "--format", "microsoft-licenses", "--roster", "e5.csv",
        "--as-of", "2026-12-20", "--period", "120", "--report", "e5.json", "--out", "enterprise.csv")
    run("audit", "--all", "--only", "productivity,enterprise", "--export", "suites.json")
    combined = json.loads((directory / "suites.json").read_bytes())["totals"]
    if ([combined[k] for k in ("audited", "reviews", "keeps", "changes", "without_estimate")]
            != [10, 6, 4, 0, 2] or combined["currencies"]):
        raise SystemExit("Unexpected combined Microsoft 365 assignment counts or pricing")
    summary = run("report", "--all", "--only", "productivity,enterprise", "--by-application", "--json")
    suite = json.loads(summary)["applications"]["microsoft-365"]
    if ([suite[k] for k in ("subscriptions", "assigned", "reviews", "without_estimate")] != [2, 10, 6, 2]
            or suite["currencies"] or any(k in summary for k in ("productivity", "enterprise", tenant, "@"))):
        raise SystemExit("Unexpected application overview or disclosure of Microsoft profile details")

    example = guide.split("### Slack Fair Billing\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "slack", "--name", "chat", "--plan", "pro-fair", "--account", "T77",
        "--recommended", "--coverage-days", "120")
    complete_roster("chat", "slack-billing", "chat.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    billing = example.split("```json\n", 1)[1].split("```", 1)[0]
    check = ("app", "import", "chat", "--format", "slack-billing", "--roster", "chat.csv",
             "--report", "billing.json", "--as-of", "2026-12-20", "--period", "120", "--out", "checked-chat.csv")
    conflict = json.loads(billing)
    conflict["pages"][1]["billable_info"]["U76"]["billing_active"] = True
    (directory / "billing.json").write_text(json.dumps(conflict), encoding="ascii")
    run(*check, expected=1)
    if (directory / "checked-chat.csv").exists():
        raise SystemExit("Unexpected Slack billing output after failed reconciliation")
    (directory / "billing.json").write_text(billing, encoding="ascii")
    run(*check)
    audit = run("audit", "--app", "chat", "checked-chat.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 2 | keeps: 3" not in audit
            or "4 of 5 paid roles" not in audit or "Inactive: 1 |" not in audit
            or "billing lag" not in audit or "API traffic" not in audit or "unpriced" not in audit
            or any(key in audit for key in ("@", "T77", "U72", "2026-09-02"))):
        raise SystemExit("Unexpected Slack eligibility, activity, pricing or disclosure")

    example = guide.split("### Slack Enterprise+ member activity\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "slack", "--name", "org-chat", "--plan", "enterprise-plus", "--account", "E77",
        "--recommended", "--days", "30", "--coverage-days", "90")
    complete_roster("org-chat", "slack-activity", "org-chat.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    members = example.split("```json\n", 1)[1].split("```", 1)[0]
    report = directory / "org-chat.json"
    check = ("app", "import", "org-chat", "--format", "slack-activity", "--roster", "org-chat.csv",
             "--report", report.name, "--as-of", "2026-12-20", "--period", "90", "--out", "org-checked.csv")
    conflict = json.loads(members)
    conflict["activity"][0]["members"][0]["team_id"] = "T77"
    report.write_text(json.dumps(conflict), encoding="ascii")
    run(*check, expected=1)
    if (directory / "org-checked.csv").exists():
        raise SystemExit("Unexpected output after workspace-scoped Slack analytics")
    report.write_text(members, encoding="ascii")
    run(*check)
    check_reader_reference("org-chat", "slack-activity", "org-chat.csv", "org-chat.json",
                           90, {"U71": "2026-12-20", "U72": "2026-12-20", "U73": "2026-11-20", "W74": ""})
    audit = run("audit", "--app", "org-chat", "org-checked.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "Record 4: seat | inactive" not in audit
            or "Record 5: seat | missing" not in audit or "unpriced" not in audit
            or any(key in audit for key in ("@", "E77", "U72", "2026-11-20", "Fair Billing"))):
        raise SystemExit("Unexpected Slack Enterprise+ retention, pricing or disclosure")

    example = guide.split("### Gong Foundation seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "gong", "--name", "calls", "--plan", "foundation", "--account", "us-12345",
        "--recommended", "--coverage-days", "120")
    foundation = example.split("```csv\n", 1)[1].split("```", 1)[0]
    complete_roster("calls", "mapped", "foundation.csv", foundation)
    audit = run("audit", "--app", "calls", "foundation.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "application seats" not in audit or "coverage through" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "us-12345", "2026-09-03"))):
        raise SystemExit("Unexpected Gong Foundation seat count, work evidence or disclosure")
    (directory / "wrong-total.csv").write_text(foundation.replace(",2,7,", ",2,5,"), encoding="ascii")
    run("audit", "--app", "calls", "wrong-total.csv", "--as-of", "2026-12-20", expected=1)

    example = guide.split("### LinkedIn Sales Navigator\n", 1)[1].split("\n### ", 1)[0]
    seats, licenses = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    run("app", "add", "linkedin-sales-navigator", "--name", "sellers", "--plan", "advanced-plus",
        "--account", "57201", "--recommended", "--coverage-days", "120")
    complete_roster("sellers", "navigator-licenses", "navigator.csv", seats)
    check = ("app", "import", "sellers", "--format", "navigator-licenses", "--roster", "navigator.csv",
             "--report", "admin.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "checked-sales.csv")
    (directory / "admin.csv").write_text(licenses.replace(",active,", ",inactive,", 1), encoding="ascii")
    run(*check, expected=1)
    if (directory / "checked-sales.csv").exists():
        raise SystemExit("Revoked Sales Navigator license accepted")
    (directory / "admin.csv").write_text(licenses, encoding="ascii")
    run(*check)
    audit = run("audit", "--app", "sellers", "checked-sales.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 3 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "onboarding" not in audit or "coverage through" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "57201", "S12", "2026-09-02"))):
        raise SystemExit("Unexpected Sales Navigator population, work or disclosure")

    example = guide.split("### Greenhouse Recruiting users\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "greenhouse", "--plan", "plus", "--account", "hire42",
        "--recommended", "--coverage-days", "120")
    complete_roster("greenhouse", "greenhouse-users", "recruiting.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    users = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0])
    report = directory / "recruiting.json"
    report.write_text(json.dumps(users), encoding="ascii")
    command = ("app", "import", "greenhouse", "--format", "greenhouse-users", "--roster", "recruiting.csv",
               "--report", "recruiting.json", "--as-of", "2026-12-20", "--period", "120", "--out")
    run(*command, "greenhouse.csv")
    audit = run("audit", "--app", "greenhouse", "greenhouse.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 8 | proposals: 0 | reviews: 3 | keeps: 5" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "all jobs" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "hire42", "2026-09-02"))):
        raise SystemExit("Unexpected Greenhouse access review, activity coverage or disclosure")
    users["non_service_ids"].append(102)
    report.write_text(json.dumps(users), encoding="ascii")
    run(*command, "mismatched-greenhouse.csv", expected=1)
    if (directory / "mismatched-greenhouse.csv").exists():
        raise SystemExit("Greenhouse service account mismatch produced a file")

    example = guide.split("### Datadog Incident Response\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "datadog", "--plan", "incident-response", "--account", "us1-ops42",
        "--recommended", "--coverage-days", "120")
    complete_roster("datadog", "datadog-seats", "duties.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    seats = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0])
    report = directory / "datadog-seats.json"
    report.write_text(json.dumps(seats), encoding="ascii")
    command = ("app", "import", "datadog", "--format", "datadog-seats", "--roster", "duties.csv",
               "--report", report.name, "--as-of", "2026-12-20", "--period", "120", "--out")
    run(*command, "datadog.csv")
    audit = run("audit", "--app", "datadog", "datadog.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 7 | proposals: 0 | reviews: 3 | keeps: 4" not in audit
            or "7 assigned | 5 committed | 2 above commitment now | billing peak unknown" not in audit
            or "Inactive: 1 |" not in audit or "peak billing" not in audit or "chat apps" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "us1-ops42", "2026-09-02", "20000000-"))):
        raise SystemExit("Unexpected Datadog duty protection, evidence, pricing or disclosure")
    seats["pages"][0]["data"][0]["attributes"]["assigned_at"] = "2026-02-02T08:00:00Z"
    report.write_text(json.dumps(seats), encoding="ascii")
    run(*command, "changed-datadog.csv", expected=1)
    if (directory / "changed-datadog.csv").exists():
        raise SystemExit("Changed protected Datadog assignment produced an inventory")
    with (directory / "duties.csv").open(newline="", encoding="utf-8") as f:
        roster = list(csv.reader(f))
    with (directory / "responders.csv").open("x", newline="", encoding="utf-8") as f:
        csv.writer(f).writerows(row[:-2] for row in roster)
    source = ("datadog", "--format", "signals-v2", "--roster", "responders.csv",
              "--as-of", "2026-12-20", "--period", "120")
    run("app", "template", *source, "--out", "duties-template.csv")
    with (directory / "duties-template.csv").open(newline="", encoding="utf-8") as f:
        dates = list(csv.reader(f))
    service, = [row for row in dates if "bridge@example.com" in row]
    service[-1] = "2026-12-19"
    with (directory / "duties-activity.csv").open("x", newline="", encoding="utf-8") as f:
        csv.writer(f).writerows(dates)
    run("app", "import", *source, "--report", "duties-activity.csv", "--out", "bad-duties.csv", expected=1)
    if (directory / "bad-duties.csv").exists():
        raise SystemExit("Collector attributed human work to a Datadog service account")

    example = guide.split("### Lever users and sign-ins\n", 1)[1].split("\n### ", 1)[0]
    added = run("app", "add", "lever", "--plan", "levertrm", "--account", "talent42",
                "--recommended", "--coverage-days", "120")
    if ("lever-activity" not in added or "lever-users" not in added
            or "app fetch" in added or "talent42" in added):
        raise SystemExit("Unexpected first-inventory options for Lever")
    hiring = example.split("```csv\n", 1)[1].split("```", 1)[0]
    complete_roster("lever", "lever-activity", "hiring.csv", hiring)
    activity = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0])
    report = directory / "hiring.json"
    report.write_text(json.dumps(activity), encoding="ascii")
    command = ("app", "import", "lever", "--format", "lever-activity", "--roster", "hiring.csv",
               "--report", "hiring.json", "--as-of", "2026-12-20", "--period", "120", "--out")
    run(*command, "lever.csv")
    audit = run("audit", "--app", "lever", "lever.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 8 | proposals: 0 | reviews: 4 | keeps: 4" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "panel feedback" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "talent42", "2026-08-23", "10000000-"))):
        raise SystemExit("Unexpected Lever role, sign-in or work evidence review")
    activity["logins"][0]["type"] = "user.authentication:failed"
    report.write_text(json.dumps(activity), encoding="ascii")
    run(*command, "failed-login.csv", expected=1)
    if (directory / "failed-login.csv").exists():
        raise SystemExit("Lever failed sign-in produced an inventory")

    users = {k: activity[k] for k in ("account", "as_of", "complete", "users")}
    report.write_text(json.dumps(users), encoding="ascii")
    independent = "\n".join(line + (",last_login" if i == 0 else ",")
                            for i, line in enumerate(hiring.splitlines()))
    complete_roster("lever", "lever-users", "lever-roles.csv", independent)
    command = ("app", "import", "lever", "--format", "lever-users", "--roster", "lever-roles.csv",
               "--report", "hiring.json", "--as-of", "2026-12-20", "--period", "120", "--out")
    direct = run(*command[:-1], "--audit")
    run(*command, "roles-checked.csv")
    audit = run("audit", "--app", "lever", "roles-checked.csv", "--as-of", "2026-12-20")
    if (direct.replace("No file written. ", "") != audit
            or "assignments: 8 | proposals: 0 | reviews: 5 | keeps: 3" not in audit
            or "Inactive: 0 |" not in audit or "@" in audit):
        raise SystemExit("Lever users alone must not supply missing login evidence")
    users["users"][0]["accessRole"] = "admin"
    report.write_text(json.dumps(users), encoding="ascii")
    run(*command[:-1], "--audit", expected=1)
    run(*command, "changed-role.csv", expected=1)
    if (directory / "changed-role.csv").exists():
        raise SystemExit("Lever protected role drift produced an inventory")

    example = guide.split("### Marketo Engage users\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "marketo", "--plan", "prime", "--account", "engage42",
        "--recommended", "--coverage-days", "120")
    complete_roster("marketo", "marketo-users", "instance.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    users = json.loads(example.split("```json\n", 1)[1].split("```", 1)[0])
    report = directory / "instance.json"
    report.write_text(json.dumps(users), encoding="ascii")
    command = ("app", "import", "marketo", "--format", "marketo-users", "--roster", "instance.csv",
               "--report", "instance.json", "--as-of", "2026-12-20", "--period", "120", "--out")
    run(*command, "marketo.csv")
    audit = run("audit", "--app", "marketo", "marketo.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 6 | proposals: 0 | reviews: 3 | keeps: 3" not in audit
            or "6 of 30 users including 1 API-only | 1 of 1 additional packs unused" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "outside Audit Trail" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "engage42", "2026-09-02"))):
        raise SystemExit("Unexpected Marketo user allowance, activity classification or disclosure")
    users["users"][0]["apiOnly"] = False
    report.write_text(json.dumps(users), encoding="ascii")
    run(*command, "mismatched-marketo.csv", expected=1)
    if (directory / "mismatched-marketo.csv").exists():
        raise SystemExit("Marketo API-only mismatch produced a file")

    example = guide.split("### Semrush One seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "semrush", "--plan", "one-pro-plus", "--account", "market42",
        "--recommended", "--coverage-days", "120")
    complete_roster("semrush", "mapped", "search.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    audit = run("audit", "--app", "semrush", "search.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 6 | proposals: 0 | reviews: 3 | keeps: 3" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "separately licensed" not in audit
            or "unpriced" not in audit or any(key in audit for key in ("@", "market42", "2026-09-02"))):
        raise SystemExit("Unexpected Semrush One seat count, activity classification or disclosure")

    example = guide.split("### Mailchimp Marketing seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "mailchimp", "--plan", "standard", "--account", "sample123",
        "--recommended", "--coverage-days", "120")
    complete_roster("mailchimp", "mapped", "marketing.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    audit = run("audit", "--app", "mailchimp", "marketing.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 5 | proposals: 0 | reviews: 2 | keeps: 3" not in audit
            or "Inactive: 1 |" not in audit or "unpriced" not in audit
            or "@" in audit or "sample123" in audit or "2026-09-01" in audit):
        raise SystemExit("Unexpected Mailchimp seat count, work evidence or disclosure")

    example = guide.split("### Intercom Full seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "intercom", "--plan", "advanced", "--account", "sample123",
        "--recommended", "--coverage-days", "120")
    complete_roster("intercom", "intercom", "full.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    (directory / "teammates.json").write_text(example.split("```json\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "import", "intercom", "--format", "intercom", "--roster", "full.csv",
        "--report", "teammates.json", "--as-of", "2026-12-20", "--period", "120", "--out", "intercom.csv")
    audit = run("audit", "--app", "intercom", "intercom.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "login alone" not in audit or "unpriced" not in audit
            or "@" in audit or "sample123" in audit or "lite@" in (directory / "intercom.csv").read_text()):
        raise SystemExit("Unexpected Intercom Full-seat count, login-only review or disclosure")

    example = guide.split("### JetBrains named licenses\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "jetbrains", "--plan", "idea-ultimate", "--account", "7351",
        "--recommended", "--coverage-days", "120")
    complete_roster("jetbrains", "jetbrains-licenses", "named.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    assigned = example.split("```json\n", 1)[1].split("```", 1)[0]
    pages = directory / "assigned.json"
    pages.write_text(assigned.replace('"USER"', '"SERVER"', 1), encoding="ascii")
    named = ("app", "import", "jetbrains", "--format", "jetbrains-licenses", "--roster", "named.csv",
             "--report", "assigned.json", "--as-of", "2026-12-20", "--period", "120", "--out", "idea.csv")
    run(*named, expected=1)
    if (directory / "idea.csv").exists():
        raise SystemExit("JetBrains server license accepted as a named assignment")
    pages.write_text(assigned, encoding="ascii")
    run(*named)
    audit = run("audit", "--app", "jetbrains", "idea.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    joined = (directory / "idea.csv").read_text()
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "offline activation" not in audit or "unpriced" not in audit
            or any(value in audit for value in ("@", "7351", "DEMO-", "2026-09-02"))
            or "jetbrains_license_id" in joined or "DEMO-" in joined):
        raise SystemExit("Unexpected JetBrains named license review or disclosure")

    example = guide.split("### GitHub Enterprise Cloud licenses\n", 1)[1].split("\n### ", 1)[0]
    roster, licenses = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    run("app", "add", "github", "--name", "code", "--plan", "cloud-personal",
        "--account", "sample-cloud", "--recommended", "--coverage-days", "120")
    complete_roster("code", "github-licenses", "code-paid.csv", roster)
    (directory / "licenses.csv").write_text(licenses, encoding="ascii")
    run("app", "import", "code", "--format", "github-licenses", "--roster", "code-paid.csv",
        "--report", "licenses.csv", "--as-of", "2026-12-20", "--period", "120", "--out", "code.csv")
    audit = run("audit", "--app", "code", "code.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    joined = (directory / "code.csv").read_text(encoding="ascii")
    if ("assignments: 4 | proposals: 0 | reviews: 2 | keeps: 2" not in audit
            or "Inactive: 1 |" not in audit or "@" in audit or "sample-cloud" in audit
            or any(key in joined for key in ("github_login", "example-lee", "sample-org", "example-repo"))):
        raise SystemExit("Unexpected GitHub license reconciliation, activity counts or disclosure")

    example = guide.split("### Google Workspace editions\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "google-workspace", "--name", "office", "--plan", "business-standard",
        "--account", "C123", "--recommended", "--coverage-days", "120",
        "--csv", "office.csv", "--as-of", "2026-12-20")
    complete_roster("office", "google-workspace", "office-paid.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    (directory / "office.json").write_text(example.split("```json\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "import", "office", "--format", "google-workspace", "--roster", "office-paid.csv",
        "--report", "office.json", "--as-of", "2026-12-20", "--period", "120", "--out", "office.csv")
    check_reader_reference("office", "google-workspace", "office-paid.csv", "office.json",
                           120, {"101": "2026-08-01", "102": "2026-08-02", "103": "2026-12-12", "104": ""})
    audit = run("audit", "--app", "office", "office.csv", "--as-of", "2026-12-20", "--show", "follow-ups")
    with (directory / "office.csv").open(encoding="ascii", newline="") as f:
        dates = [row["last_login"] for row in csv.DictReader(f)]
    if (dates != ["2026-08-01", "2026-08-02", "2026-12-12", ""]
            or "proposals: 0 | reviews: 2 | keeps: 2" not in audit or "Inactive: 1 |" not in audit
            or "recent Google login alone" not in audit or "@" in audit or "C123" in audit):
        raise SystemExit("Unexpected Google Workspace edition counts, login classification or disclosure")

    work = json.loads((directory / "office.json").read_text(encoding="ascii"))
    pages = {"customer_id": work["customer_id"], "as_of": today, "pages": work["pages"]}
    licenses = directory / "office-pages.json"
    licenses.write_text(json.dumps(pages), encoding="ascii")
    preflight = ("app", "fetch", "office", "--roster", "office-paid.csv", "--as-of", today,
                 "--google-licenses", licenses.name, "--period", "120", "--check-only")
    summary = run(*preflight)
    if ("GET requests: 4" not in summary or "No credential read" not in summary
            or "@" in summary or "C123" in summary):
        raise SystemExit("Unexpected Workspace lookup count, credential use or disclosure")
    licenses.write_text(json.dumps({**pages, "users": []}), encoding="ascii")
    run(*preflight, expected=1)
    events = example.split("#### Add Google Workspace service events\n", 1)[1]
    work.update(json.loads(events.split("```json\n", 1)[1].split("```", 1)[0]))
    supplemental = directory / "office-work.json"
    supplemental.write_text(json.dumps(work), encoding="ascii")
    if run("app", "compare-connector", "office", "--format", "native-to-api",
           "--roster", "office-paid.csv", "--reference", supplemental.name, "--candidate", "office-reader.csv",
           "--as-of", "2026-12-20", "--period", "120", "--json", expected=1):
        raise SystemExit("Workspace service events must not be compared to login-only output")
    join = ("app", "import", "office", "--format", "google-workspace", "--roster", "office-paid.csv",
            "--report", supplemental.name, "--as-of", "2026-12-20", "--period", "120")
    run(*join, "--out", "office-work.csv")
    audit = run("audit", "--app", "office", "office-work.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 0 | keeps: 4" not in audit or "@" in audit or "2026-12-17" in audit):
        raise SystemExit("Unexpected Workspace service evidence or disclosure")
    work["service_events"][0]["events"][0]["parameters"][0]["messageValue"]["parameter"][0]["intValue"] = "2"
    supplemental.write_text(json.dumps(work), encoding="ascii")
    run(*join, "--check-only", expected=1)

    field = example.split("#### Combine editions for one Google customer\n", 1)[1]
    run("app", "add", "google-workspace", "--name", "field", "--plan", "enterprise-plus",
        "--account", "C123", "--recommended", "--coverage-days", "120",
        "--csv", "field.csv", "--as-of", "2026-12-20")
    complete_roster("field", "google-workspace", "field-paid.csv", field.split("```csv\n", 1)[1].split("```", 1)[0])
    (directory / "field.json").write_text(field.split("```json\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "import", "field", "--format", "google-workspace", "--roster", "field-paid.csv",
        "--report", "field.json", "--as-of", "2026-12-20", "--period", "120", "--out", "field.csv")
    for key, plan, rate in [("office", "business-standard", 1200), ("field", "enterprise-plus", 2200)]:
        with (directory / "seatwise.d" / f"{key}.toml").open("a", encoding="ascii") as f:
            f.write(f'\n[contract]\ncurrency="USD"\nmodel="per_assignment"\ntiers.{plan}.monthly_cents={rate}\n')
    run("audit", "--all", "--only", "office,field", "--export", "editions.json")
    saved = (directory / "editions.json").read_text(encoding="ascii")
    combined = json.loads(saved)["totals"]
    if ([combined[k] for k in ("audited", "reviews", "keeps", "changes")] != [5, 2, 3, 0]
            or combined["currencies"]["USD"]["current_monthly_cents"] != 7000
            or "@" in saved or "C123" in saved):
        raise SystemExit("Unexpected combined Workspace assignments, pricing or disclosure")

    example = guide.split("### Gemini in Workspace\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "gemini", "--plan", "business-standard", "--account", "C123",
        "--recommended", "--coverage-days", "120", "--csv", "gemini.csv", "--as-of", "2026-12-20")
    complete_roster("gemini", "gemini", "gemini-paid.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    (directory / "events.json").write_text(example.split("```jsonl\n", 1)[1].split("```", 1)[0], encoding="ascii")
    run("app", "import", "gemini", "--format", "gemini", "--roster", "gemini-paid.csv",
        "--report", "events.json", "--as-of", "2026-12-20", "--period", "120", "--out", "gemini.csv")
    audit = run("audit", "--app", "gemini", "gemini.csv", "--as-of", "2026-12-20")
    with (directory / "gemini.csv").open(encoding="ascii", newline="") as f:
        dates = [row["last_gemini_activity"] for row in csv.DictReader(f)]
    if (dates != ["2026-12-19", "2026-09-01", ""] or "proposals: 0 | reviews: 2 | keeps: 1" not in audit
            or "Inactive: 1 |" not in audit or "@" in audit or "C123" in audit):
        raise SystemExit("Unexpected Gemini activity dates, reviews or disclosure")

    link = guide.split("### Protect a base in another profile\n", 1)[1].split("```toml\n", 1)[1]
    (directory / "seatwise.d/suite.toml").write_text(
        'version=1\napplication="google-workspace"\nworkspace="main"\naccount="C123"\n'
        'csv="suite.csv"\nas_of="2026-12-20"\n[policy]\nsignals=["last_login","last_active"]\n'
        'licenses.suite.inactive="unassign"\n'
        + link.split("```", 1)[0], encoding="ascii"
    )
    check = json.loads(run("app", "check", "suite", "--json"))
    if check["linked_addons"] != 1:
        raise SystemExit("Missing linked add-on in offline settings check")
    complete_roster("suite", "mapped", "suite.csv",
        "account,user_id,email,license,assigned_on,protected,last_login,last_active\n"
        "C123,101,lee@example.com,suite,2025-01-01,false,2026-01-01,2026-01-02\n"
        "C123,102,jo@example.com,suite,2025-01-01,false,2026-01-01,2026-01-02\n"
        "C123,103,kim@example.com,suite,2025-01-01,false,2026-01-01,2026-01-02\n"
        "C123,104,sam@example.com,suite,2025-01-01,false,2026-01-01,2026-01-02\n"
    )
    audit = run("audit", "--all", "--only", "suite")
    if "proposals: 1 | reviews: 3 | keeps: 0" not in audit or "@" in audit or "C123" in audit:
        raise SystemExit("Linked Gemini assignments did not protect Workspace licenses")

    example = guide.split("### Outreach unlocked seats\n", 1)[1].split("\n### ", 1)[0]
    run("app", "add", "outreach", "--account", "team-1", "--recommended", "--coverage-days", "120")
    complete_roster("outreach", "outreach", "outreach-seats.csv", example.split("```csv\n", 1)[1].split("```", 1)[0])
    check = run("app", "fetch", "outreach", "--roster", "outreach-seats.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat())
    if "2 assignments checked locally" not in check or "@" in check or "team-1" in check:
        raise SystemExit("Unexpected Outreach offline check or identity disclosure")
    (directory / "users.json").write_text(example.split("```json\n", 1)[1].split("```", 1)[0], encoding="ascii")
    guarded = ("app", "fetch", "outreach", "--roster", "outreach-seats.csv", "--check-only",
               "--as-of", datetime.now(timezone.utc).date().isoformat(), "--require-report", "users.json")
    check = run(*guarded, "--period", "120")
    if ("Native report checked" not in check or "No credential read" not in check
            or "@" in check or "team-1" in check or "user-a" in check):
        raise SystemExit("Unexpected guarded reader preflight or identity disclosure")
    run(*guarded, expected=2)
    run(*guarded, "--period", "89", expected=1)
    run("app", "import", "outreach", "--format", "outreach", "--roster", "outreach-seats.csv",
        "--report", "users.json", "--as-of", "2026-12-20", "--period", "120", "--out", "outreach.csv")
    check_reader_reference("outreach", "outreach", "outreach-seats.csv", "users.json",
                           120, {"user-a": "2026-03-01", "user-b": "2026-05-10"})
    audit = run("audit", "--app", "outreach", "outreach.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 1 | keeps: 1" not in audit or "Inactive: 1 |" not in audit
            or "@" in audit or "2026-01-02" in (directory / "outreach.csv").read_text(encoding="ascii")):
        raise SystemExit("Unexpected Outreach sign-in or activity classification")
    example = guide.split("### Salesforce base licenses\n", 1)[1].split("\n### ", 1)[0]
    roster, users = (part.split("```", 1)[0] for part in example.split("```csv\n")[1:])
    (directory / "crm-seats.csv").write_text(roster, encoding="ascii")
    (directory / "crm-users.csv").write_text(users, encoding="ascii")
    run("app", "add", "salesforce", "--plan", "enterprise", "--account", "00D000000000001EAA",
        "--recommended", "--coverage-days", "90", "--salesforce-domain", "example-crm")
    complete_roster("salesforce", "api", "crm-api.csv", roster)
    check = run("app", "fetch", "salesforce", "--roster", "crm-api.csv", "--check-only",
                "--as-of", datetime.now(timezone.utc).date().isoformat(),
                "--require-report", "crm-users.csv", "--period", "90")
    if ("Native report checked" not in check or "2 assignments checked locally" not in check
            or "No credential read" not in check or any(s in check for s in ("@", "example-crm", "00D000"))):
        raise SystemExit("Unexpected Salesforce preflight or disclosure")
    check_reader_reference("salesforce", "salesforce", "crm-api.csv", "crm-users.csv", 90,
                           {"005000000000001AAA": "2026-04-02", "00500000000000BAAQ": "2026-04-01"})
    run("app", "import", "salesforce", "--format", "salesforce", "--roster", "crm-seats.csv",
        "--report", "crm-users.csv", "--as-of", "2026-12-20", "--period", "90", "--out", "crm.csv")
    audit = run("audit", "--app", "salesforce", "crm.csv", "--as-of", "2026-12-20")
    if ("proposals: 0 | reviews: 1 | keeps: 1" not in audit
            or "Inactive: 1 |" not in audit or "@" in audit):
        raise SystemExit("Unexpected Salesforce review or disclosure")

    complete_roster("demo", "signals-v1", "roster.csv",
        "user_id,email,license,assigned_on,protected\n"
        "u1,lee@example.com,pro,2025-01-01,false\n"
        "u2,jo@example.com,pro,2025-01-01,false\n"
    )
    source = ["--roster", "roster.csv", "--as-of", "2026-12-20", "--period", "120"]
    run("app", "template", "demo", *source, "--out", "template.csv")
    with (directory / "template.csv").open(newline="", encoding="utf-8") as f:
        header, first, second = csv.reader(f)
    sources = json.loads(run("app", "check", "demo", "--json"))["sources"]
    if [s["collector_columns"] for s in sources if s["kind"] == "signals-v1"] != [header]:
        raise SystemExit("Collector discovery disagrees with the template")
    if header[-3:] != ["last_login", "last_use", "last_premium"] or any(first[-3:] + second[-3:]):
        raise SystemExit("Unexpected collector template")
    first[-3:] = ["2026-12-19", "2026-12-15", "2026-09-01"]
    second[-3:] = ["2026-09-01", "", "2026-09-01"]
    with (directory / "activity.csv").open("x", newline="", encoding="utf-8") as f:
        csv.writer(f).writerows([header, second, first])
    checked = run("app", "import", "demo", *source, "--format", "signals-v1",
                  "--report", "activity.csv", "--check-only")
    if "Import checked: 2 assignments" not in checked or "@" in checked:
        raise SystemExit("Unexpected collector import check")
    run("app", "import", "demo", *source, "--format", "signals-v1",
        "--report", "activity.csv", "--out", "joined.csv")
    audit = run("audit", "--app", "demo", "joined.csv", "--as-of", "2026-12-20")
    if "proposals: 1 | reviews: 1 | keeps: 0" not in audit or "@" in audit:
        raise SystemExit("Unexpected collector decisions or disclosure")

    run("app", "add", "chatgpt-enterprise", "--plan", "edu", "--account", "W1")
    (directory / "seats.csv").write_text(
        "account,user_id,email,license,assigned_on,protected,last_active\n"
        "W1,u1,jo@example.com,chatgpt,2025-01-01,false,2026-12-19\n", encoding="ascii"
    )
    (directory / "users.csv").write_text(
        "cadence,period_start,period_end,account_id,public_id,email,user_role,user_status,"
        "seat_type,is_active,first_day_active_in_period,last_day_active_in_period,messages,department\n"
        "Date Range,2026-07-01,2026-12-20,W1,u1,jo@example.com,Member,Active,ChatGPT,"
        "true,2026-07-02,2026-08-15,3,private\n", encoding="ascii"
    )
    run("app", "import", "chatgpt-enterprise", "--format", "chatgpt", "--roster", "seats.csv",
        "--report", "users.csv", "--as-of", "2026-12-20", "--period", "173", "--out", "ai.csv")
    joined = (directory / "ai.csv").read_text(encoding="utf-8")
    if not joined.rstrip().endswith(",173,2026-08-15") or "private" in joined:
        raise SystemExit("Incorrect native usage join or unexpected report metadata")

    workspace = "aaaaaaaa-1111-4111-8111-000000000001"
    member = "bbbbbbbb-2222-4222-8222-000000000002"
    owner = "cccccccc-3333-4333-8333-000000000003"
    (directory / "members.csv").write_text(
        "account,user_id,email,license,assigned_on,protected,last_active\n"
        f"{workspace},{member},lee@example.com,member,2025-01-01,false,2026-08-01\n"
        f"{workspace},{owner},jo@example.com,member,2025-01-01,true,2026-08-01\n",
        encoding="ascii"
    )
    (directory / "pages.csv").write_text(
        "workspace_id,start_date,end_date,user_id,email,current_role,page_views,page_edits,"
        "active_days,last_recorded_activity_at,current_teamspaces\n"
        f"{workspace},2026-07-01,2026-12-20,{owner},jo@example.com,owner,2,0,2,2026-07-19T08:00:00Z,private\n"
        f"{workspace},2026-07-01,2026-12-20,{member},lee@example.com,member,0,2,2,2026-12-19T08:00:00Z,private\n",
        encoding="ascii"
    )
    run("app", "add", "notion", "--plan", "enterprise", "--account", workspace)
    run("app", "import", "notion", "--format", "notion", "--roster", "members.csv",
        "--report", "pages.csv", "--as-of", "2026-12-20", "--period", "173", "--out", "notes.csv")
    with (directory / "notes.csv").open(newline="", encoding="utf-8") as f:
        header, first, second = csv.reader(f)
    if (header[-1] != "last_page_activity" or first[-1] != "2026-12-19" or second[-1]
            or "private" in first + second):
        raise SystemExit("Incorrect Notion member or owner activity")
    audit = run("audit", "--app", "notion", "notes.csv", "--as-of", "2026-12-20")
    if "proposals: 0 | reviews: 1 | keeps: 1" not in audit or "@" in audit:
        raise SystemExit("Unexpected Notion decisions or disclosure")

    (directory / "site.csv").write_text(
        "account,user_id,email,license,assigned_on,protected,last_active\n"
        "sample,acct:1,lee@example.com,user,2025-01-01,false,2026-07-01\n", encoding="ascii"
    )
    (directory / "directory.csv").write_text(
        "User id,email,User status,Org role,Jira - sample,Last seen in Jira - sample,"
        "Confluence - sample,Last seen in Confluence - sample,Last seen in Jira - other,Group membership\n"
        "acct:1,lee@example.com,Active,None,User,9 Jul 2026,User,19 Dec 2026,20 Dec 2026,private\n",
        encoding="ascii"
    )
    for app, expected in (("jira", "2026-07-09"), ("confluence", "2026-12-19")):
        run("app", "add", app, "--plan", "standard", "--account", "sample")
        run("app", "import", app, "--format", "atlassian", "--roster", "site.csv",
            "--report", "directory.csv", "--as-of", "2026-12-20", "--period", "120",
            "--out", f"{app}.csv")
        joined = (directory / f"{app}.csv").read_text(encoding="utf-8")
        if not joined.rstrip().endswith(f",120,{expected}") or "private" in joined:
            raise SystemExit(f"Incorrect site activity or unexpected metadata for {app}")
        audit = run("audit", "--app", app, f"{app}.csv", "--as-of", "2026-12-20")
        if "proposals: 0 | reviews: 1 | keeps: 0" not in audit or "@" in audit:
            raise SystemExit(f"Unexpected decisions or disclosure for {app}")
    if os.name != "nt":
        for name in ("template.csv", "joined.csv", "ai.csv", "notes.csv", "jira.csv", "confluence.csv",
                     "deadlines.json", "review.ics", "portfolio.json", "box.csv", "copilot.csv", "crm.csv",
                     "outreach.csv", "gemini.csv", "webex.csv", "sheets.csv", "hubspot.csv", "hubspot.json",
                     "cursor.csv", "cursor.json", "canva.csv", "lucid.csv", "mural.csv", "mural.json", "follow-ups.json"):
            if (directory / name).stat().st_mode & 0o077:
                raise SystemExit(f"Unexpected public permissions on {name}")


def check_manual_bundle(directory, run):
    today = datetime.now(timezone.utc).date().isoformat()
    before = directory / "original rosters"
    observed = directory / "effective licenses"
    before.mkdir()
    observed.mkdir()
    policy = (directory / "examples/custom.toml").read_text(encoding="utf-8")
    for key in ("east", "west"):
        (directory / f"seatwise.d/{key}.toml").write_text(
            policy.replace('"sample"', f'"{key}"').replace("2026-12-20", today)
            .replace("examples/licenses.sample.csv", f"{before.name}/{key}.csv"),
            encoding="utf-8"
        )
        (before / f"{key}.csv").write_text(
            "user_id,email,license,protected,assigned_on,last_login,last_use,last_premium\n"
            f"user-{key},lee@example.com,pro,false,2020-01-01,2020-02-02,2020-02-04,2020-02-01\n"
            f"kept-{key},jo@example.com,pro,true,2020-01-01,,,\n",
            encoding="ascii"
        )
    run("audit", "--all", "--only", "east,west", "--report-details", "records", "--export", "records.json")
    review = ("review", "--all", "--from", "records.json", "--select", "east:2,west:2")
    preview = run(*review, "--preview", "--json")
    if json.loads(preview)["totals"]["changes"] != 2 or "@" in preview:
        raise SystemExit("Unexpected manual selection preview")
    run("app", "add", "figma", "--name", "design", "--csv", "examples/people.sample.csv",
        "--config", "examples/seatwise.toml", "--as-of", today)
    screen = run("audit", "--all", "--only", "design,east,west", "--show", "proposals",
                 "--report-details", "proposals", "--export", "mixed.json")
    private = (directory / "mixed.json").read_text(encoding="utf-8")
    reports = json.loads(private)["reports"]
    if (any([r["record"] for r in reports[k]["records"]] != [2] for k in ("east", "west"))
            or "Record 6: Full -> View (preview only)" not in screen
            or any(s in screen + private for s in ("@", "user-east", "last_login", "2020-02", "2026-05-04"))):
        raise SystemExit("Incorrect proposal scope or personal evidence in minimized review")
    mixed = ("review", "--all", "--from", "mixed.json", "--select", "design:6,east:2")
    output = run(*mixed, "--preview", "--json")
    result = json.loads(output)
    if (result["version"] != 4 or result["totals"]["changes"] != 2
            or result["totals"]["without_estimate"] != 1 or "@" in output or "review_id" in output
            or result["scenarios"]["design"]["seat_transitions"] != [
                {"current": "Full", "target": "View", "count": 1}]):
        raise SystemExit("Unexpected mixed Figma and mapped forecast")
    run(*mixed, "--export", "partial.json", expected=1)
    if (directory / "partial.json").exists():
        raise SystemExit("A Figma selection must prevent the entire manual bundle")
    run("review", "--all", "--from", "mixed.json", "--select", "east:2,west:2",
        "--export", "minimized.json")
    queue = (directory / "minimized.json").read_text(encoding="utf-8")
    if json.loads(queue)["version"] != 2 or any(
            s in queue for s in ("@", "user-east", "last_login", "last_active", "2020-02")):
        raise SystemExit("Unexpected disclosure in proposal-only bundle")
    held = ("review", "--all", "--from", "mixed.json", "--hold-figma")
    run(*held, "--decision-template", "--export", "mixed-sheet.json")
    response = json.loads((directory / "mixed-sheet.json").read_bytes())
    if [i["proposal"]["profile"] for i in response["items"]] != ["east", "west"]:
        raise SystemExit("Figma must stay outside external decisions")
    for item in response["items"]:
        item.update(decision="accepted", reference="case-42")
    (directory / "mixed-reply.json").write_text(json.dumps(response), encoding="utf-8")
    checked = (*held, "--decisions", "mixed-reply.json")
    forecast = json.loads(run(*checked, "--preview", "--json"))
    if (forecast["version"] != 6 or forecast["totals"]["changes"] != 2
            or forecast["totals"]["without_estimate"] != 1
            or forecast["decisions"]["figma_held"] != {"subscriptions": 1, "proposals": len(reports["design"]["records"])}
            or forecast["scenarios"]["design"]["seat_transitions"]):
        raise SystemExit("External decisions must keep the full unchanged Figma inventory")
    products = run(*checked, "--sheet-sha256", forecast["decisions"]["sheet_sha256"],
                   "--preview", "--by-application", "--json")
    selected = json.loads(products)
    if (selected["kind"] != "application_selection_preview" or selected["version"] != 1
            or selected["scope"] != "reviewed_portfolio" or selected["decisions"] != forecast["decisions"]
            or selected["applications"]["figma"]["changes"] != 0
            or selected["applications"]["custom"]["changes"] != 2
            or selected["without_estimate"] != 1 or selected["currencies"] != forecast["totals"]["currencies"]
            or any(s in products for s in ('"east"', '"west"', '"design"', "case-42", "@", "review_id"))):
        raise SystemExit("Incorrect grouped decision forecast or private scope disclosed")
    window = run(*checked, "--sheet-sha256", forecast["decisions"]["sheet_sha256"],
                 "--preview", "--notice-within", "90", "--json")
    preview = json.loads(window)
    outlook = preview["outlook"]
    days = (datetime(2027, 11, 2) - datetime.fromisoformat(outlook["run_date"])).days
    band = outlook["overdue" if days < 0 else "in_window" if days <= 90 else "later"]
    if (preview["kind"] != "decision_renewal_preview" or preview["decisions"] != forecast["decisions"]
            or band["currencies"] != forecast["totals"]["currencies"] or band["contracts"] != 2
            or outlook["undated"]["applications"] != ["figma"] or outlook["undated"]["without_estimate"] != 1
            or outlook["undated"]["currencies"]
            or any(s in window for s in ('"east"', '"west"', '"design"', "case-42", "@", "review_id"))):
        raise SystemExit("Incorrect reviewed notice forecast, Figma hold or disclosure")
    run(*checked, "--export", "mixed-bundle.json")
    if (directory / "mixed-bundle.json").read_text(encoding="utf-8") != queue:
        raise SystemExit("Holding Figma changed the mapped worklists")
    binding = {key: forecast["decisions"][key] for key in ("sheet_sha256", "audit_sha256")}
    capture = ("snapshot", "--all", "--worklist", "mixed-bundle.json", "--from", "mixed.json",
               "--decisions", "mixed-reply.json", "--sheet-sha256", binding["sheet_sha256"])
    run(*capture, "--export", "unconfirmed.json", expected=1)
    if (directory / "unconfirmed.json").exists():
        raise SystemExit("Mixed decision snapshots must explicitly hold Figma")
    run(*capture, "--hold-figma", "--export", "linked.json")
    linked = (directory / "linked.json").read_bytes()
    if (json.loads(linked)["decisions"] != binding or b"case-42" in linked
            or set(json.loads(linked)["profiles"]) != {"east", "west"}):
        raise SystemExit("Incorrect decision snapshot scope or disclosure")
    run("audit", "--all", "--only", "east,west", "--report-details", "proposals",
        "--export", "proposals.json")
    decisions = ("review", "--all", "--from", "proposals.json")
    saved = run(*decisions, "--decision-template", "--export", "pending.json")
    pending = (directory / "pending.json").read_bytes()
    if hashlib.sha256(pending).hexdigest() not in saved:
        raise SystemExit("Missing decision sheet digest")
    sheet = json.loads(pending)
    if (sheet["audit_sha256"] != hashlib.sha256((directory / "proposals.json").read_bytes()).hexdigest()
            or [(i["proposal"]["profile"], i["decision"], i["reference"]) for i in sheet["items"]]
            != [("east", "pending", None), ("west", "pending", None)]):
        raise SystemExit("Incorrect review scope or non-pending default")
    replies = []
    for index, key in enumerate(("east", "west")):
        path = directory / f"{key}.decisions.json"
        run(*decisions, "--decision-template", "--for-profile", key, "--export", path.name)
        team = json.loads(path.read_bytes())
        if team != dict(sheet, items=[sheet["items"][index]]):
            raise SystemExit("Unexpected proposals shared outside the requested team")
        team["items"][0].update(decision="accepted", reference=f"ticket-{42 + index}")
        reply = directory / f"{key} reply.json"
        reply.write_text(json.dumps(team), encoding="utf-8")
        replies.append(("--collect-decisions", key, reply.name, hashlib.sha256(reply.read_bytes()).hexdigest()))
    run(*decisions, *replies[0], "--export", "partial-sheet.json")
    forecast = json.loads(run(*decisions, "--decisions", "partial-sheet.json", "--preview", "--json"))
    if (forecast["version"] != 5 or forecast["decisions"]["pending"] != 1
            or forecast["totals"]["changes"] != 1 or forecast["scenarios"]["west"]["by_license"]
            or forecast["decisions"]["sheet_sha256"] != hashlib.sha256((directory / "partial-sheet.json").read_bytes()).hexdigest()):
        raise SystemExit("An external selection must keep unreviewed assignments unchanged")
    response = directory / "reviewed-sheet.json"
    run(*decisions, *replies[1], *replies[0], "--export", response.name)
    compare = ("decide", response.name, "--sheet-sha256", hashlib.sha256(response.read_bytes()).hexdigest(),
               "--check-against", "partial-sheet.json", "--original-sha256",
               forecast["decisions"]["sheet_sha256"], "--json")
    if json.loads(run(*compare)) != {
            "kind": "decision_reply_check", "version": 1, "newly_recorded": 1,
            "counts": {"accepted": 2, "accepted_access_loss": 0, "declined": 0, "pending": 0}}:
        raise SystemExit("Expected one additional decision without disclosing cases")
    run(*compare[:-2], "0" * 64, "--json", expected=1)
    checked = (*decisions, "--decisions", response.name)
    run(*checked, "--sheet-sha256", forecast["decisions"]["sheet_sha256"],
        "--export", "reviewed-bundle.json", expected=1)
    if (directory / "reviewed-bundle.json").exists():
        raise SystemExit("A changed decision must invalidate the reviewed digest")
    run(*checked, "--sheet-sha256", hashlib.sha256(response.read_bytes()).hexdigest(),
        "--export", "reviewed-bundle.json")
    if (directory / "reviewed-bundle.json").read_text(encoding="utf-8") != queue:
        raise SystemExit("External decisions and explicit selections must produce the same private bundle")
    (directory / "seatwise.d/design.toml").unlink()
    run(*capture, "--hold-figma", "--export", "unconfirmed.json", expected=1)
    if (directory / "unconfirmed.json").exists():
        raise SystemExit("Missing held Figma settings must stop snapshot capture")
    run(*review, "--export", "worklist.json")
    output = run("verify", "--all", "--worklist", "worklist.json", "--before", before.name,
                 "--template", "--as-of", today, "--export", "templates")
    if "No comparison performed" not in output or "user-" in output or "@" in output:
        raise SystemExit("Unexpected verification template summary")
    templates = directory / "templates"
    for key in ("east", "west"):
        path = templates / f"{key}.csv"
        with path.open(encoding="utf-8", newline="") as stream:
            rows = list(csv.DictReader(stream))
        if ([row["license"] for row in rows] != ["basic", "pro"]
                or any(row["user_id"] != f"user-{key}" or row["workspace"] != key
                       or any(row[field] for field in ("email", "assigned", "access_active", "admin"))
                       for row in rows)):
            raise SystemExit("Unexpected prefilled evidence or wrong verification scope")
        if os.name != "nt" and (path.stat().st_mode | templates.stat().st_mode) & 0o077:
            raise SystemExit("Unexpected public permissions on verification templates")
        # Fill a copy of the actual template from a separate synthetic account snapshot.
        effective = {"basic": "true", "pro": "false"}
        with (observed / path.name).open("x", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=rows[0].keys())
            writer.writeheader()
            for row in rows:
                writer.writerow(dict(row, email="lee@example.com", assigned=effective[row["license"]],
                                     access_active="true", admin="false"))
    result = run("verify", "--all", "--worklist", "worklist.json", "--before", before.name,
                 "--observed", observed.name, "--as-of", today, "--export", "comparison.json")
    receipt = json.loads((directory / "comparison.json").read_bytes())
    if (receipt["matched"] != 2 or receipt["needs_review"] != 0
            or set(receipt["profiles"]) != {"east", "west"} or "@" in result):
        raise SystemExit("Unexpected portfolio comparison")
    run("verify", "--all", "--worklist", "reviewed-bundle.json", "--before", before.name,
        "--observed", observed.name, "--as-of", today, "--export", "minimized-comparison.json")
    reduced = json.loads((directory / "minimized-comparison.json").read_bytes())
    minimized_digest = hashlib.sha256((directory / "minimized.json").read_bytes()).hexdigest()
    if (reduced["worklist_sha256"] != minimized_digest
            or reduced["profiles"] != {k: dict(v, worklist_sha256=minimized_digest)
                                       for k, v in receipt["profiles"].items()}):
        raise SystemExit("Minimized worklists must verify the same effective assignments")
    check = ("verify", "--all", "--worklist", "worklist.json", "--before", before.name,
             "--observed", observed.name, "--as-of", today)
    for key, assigned in (("east", "false"), ("west", "true")):
        with (observed / f"{key}.csv").open("a", encoding="ascii", newline="") as stream:
            stream.write(f"custom,{key},,{today},kept-{key},jo@example.com,pro,{assigned},true,false\n")
    run(*check, "--export", "conflict.json", expected=1)
    if (directory / "conflict.json").exists():
        raise SystemExit("Contradictory evidence outside the selection must block the default receipt")
    output = run(*check, "--whole-inventory", "--export", "whole.json", expected=3)
    full = json.loads((directory / "whole.json").read_bytes())
    if (full["version"] != 2 or full["coverage"] != "whole_inventory"
            or full["matched"] != 3 or full["needs_review"] != 1
            or full["profiles"]["east"]["selected_records"] != [2]
            or full["profiles"]["east"]["records"] != {"2": "matches", "3": "differs"}
            or "kept-" in output + str(full) or "@" in output):
        raise SystemExit("Whole-inventory comparison must flag a lost protected license privately")
    snapshot = directory / "before.assignments.json"
    scope = ("--all", "--worklist", "reviewed-bundle.json")
    saved = run("snapshot", *scope, "--export", snapshot.name)
    original = snapshot.read_bytes()
    pin = hashlib.sha256(original).hexdigest()
    if (pin not in saved or minimized_digest not in saved or "user-" in saved
            or any(field in original for field in (b"@", b"last_login", b"2020-02", b"monthly_cents"))):
        raise SystemExit("Missing snapshot binding or unexpected assignment disclosure")
    replay = ("verify", *scope, "--snapshot", snapshot.name, "--as-of", today, "--whole-inventory")
    profiles = directory / "seatwise.d"
    saved_profiles = profiles.rename(directory / "saved profiles")
    saved_rosters = before.rename(directory / "saved rosters")
    try:
        run(*replay, "--snapshot-sha256", "0" * 64, "--template", "--export", "refused", expected=1)
        if (directory / "refused").exists():
            raise SystemExit("Wrong snapshot pin produced private templates")
        run(*replay, "--snapshot-sha256", pin, "--template", "--export", "archived templates")
        run(*replay, "--snapshot-sha256", pin, "--observed", observed.name,
            "--export", "archived.json", expected=3)
        run("verify", "--all", "--worklist", "mixed-bundle.json", "--snapshot", "linked.json",
            "--as-of", today, "--whole-inventory", "--snapshot-sha256", hashlib.sha256(linked).hexdigest(),
            "--observed", observed.name, "--export", "linked-result.json", expected=3)
    finally:
        saved_rosters.rename(before)
        saved_profiles.rename(profiles)
    archived = json.loads((directory / "archived.json").read_bytes())
    if (archived["version"] != 3 or archived["snapshot_sha256"] != pin
            or archived["worklist_sha256"] != minimized_digest
            or archived["matched"] != 3 or archived["needs_review"] != 1
            or any(archived["profiles"][k]["records"] != v["records"] for k, v in full["profiles"].items())):
        raise SystemExit("Pinned replay without profiles must retain every original comparison")
    linked_result = json.loads((directory / "linked-result.json").read_bytes())
    if (linked_result["version"] != 5 or linked_result["decisions"] != binding
            or any(linked_result["profiles"][k]["records"] != v["records"] for k, v in full["profiles"].items())):
        raise SystemExit("Decision replay lost the reviewed inputs or changed the comparison")
    for name in ("records.json", "worklist.json", "comparison.json", "whole.json",
                 snapshot.name, "archived.json", "linked.json", "linked-result.json",
                 "proposals.json", "pending.json", "reviewed-bundle.json", "reviewed-sheet.json",
                 "east.decisions.json", "west.decisions.json", "partial-sheet.json",
                 "mixed.json", "minimized.json", "minimized-comparison.json"):
        path = directory / name
        if b"@" in path.read_bytes() or (os.name != "nt" and path.stat().st_mode & 0o077):
            raise SystemExit(f"Unexpected disclosure in {name}")


def check_invoices(directory, run):
    """Only demo has invoices; east and west are missing, Figma is unpriced."""
    guide = (directory / "docs/applications.md").read_text(encoding="utf-8")
    example = guide.split("### Reconcile paid invoices\n", 1)[1].split("```csv\n", 1)[1]
    invoices = example.split("```", 1)[0] + "custom,sample,2025-04,USD,10500,10500,true\n"
    (directory / "paid.csv").write_text(invoices, encoding="ascii")
    run("contracts", "reconcile", "--invoices", "paid.csv", "--export", "invoices.json")
    path = directory / "invoices.json"
    report = json.loads(path.read_bytes())
    months = report["months"]
    if (report["version"] != 2 or "period" in report or report["unpriced"] != 1
            or months["2025-02"]["USD"]["realized_savings_cents"] != 1800
            or months["2025-03"]["USD"] != {"configured": 3, "confirmed": 0, "pending": 1, "missing": 2}
            or months["2025-04"]["USD"]["realized_savings_cents"] != 0
            or (os.name != "nt" and path.stat().st_mode & 0o077)):
        raise SystemExit("Unexpected invoice coverage, amounts or permissions")
    check_invoice_window(directory, run, "independent", 3, 2, 22800, 21000)
    run("contracts", "snapshot", "--from-month", "2025-01", "--through-month", "2025-01",
        "--export", "separate.billing.json")


def check_invoice_window(directory, run, name, scopes, confirmed, baseline, paid):
    path = f"{name}-period.json"
    run("contracts", "reconcile", "--invoices", "paid.csv", "--from-month", "2025-01",
        "--through-month", "2025-04", "--export", path)
    report = json.loads((directory / path).read_bytes())
    period = report["period"]
    if (report["version"] != 4 or report["unpriced"] != 1
            or (period["from"], period["through"]) != ("2025-01", "2025-04")
            or report["months"]["2025-01"]["USD"] !=
            {"configured": scopes, "confirmed": 0, "pending": 0, "missing": scopes}
            or period["currencies"]["USD"] != {
                "configured": 4 * scopes, "confirmed": confirmed, "pending": 1,
                "missing": 4 * scopes - confirmed - 1, "baseline_cents": baseline,
                "paid_cents": paid, "realized_savings_cents": baseline - paid}):
        raise SystemExit(f"Incorrect {name} invoice coverage or confirmed amounts")


def check_reviewed_offer(directory, binary, pin):
    # Only the two fresh, jointly reviewed subscriptions belong in this workspace.
    with TemporaryDirectory(prefix="seatwise reviewed ") as temp:
        workspace = Path(temp)
        env, _ = environment(workspace)
        for name in ("seatwise.d/agreements/suite.toml", "seatwise.d/east.toml", "seatwise.d/west.toml",
                     "original rosters/east.csv", "original rosters/west.csv",
                     "joint-proposals.json", "joint-reply.json", "offer.toml"):
            path = workspace / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(directory / name, path)
        cli = directory / binary
        args = ("contracts", "compare", "east", "--terms", "offer.toml", "--from", "joint-proposals.json",
                "--decisions", "joint-reply.json", "--sheet-sha256", pin, "--json")
        output = run_isolated(cli, workspace, env, *args)
        report = json.loads(output)
        if (report["version"] != 3 or report["decisions"]["sheet_sha256"] != pin
                or report["decisions"]["counts"] != {"accepted": 1, "declined": 0, "pending": 1,
                                                     "accepted_access_loss": 0}
                or report["current"]["cost"]["next_month_cents"] != 19500
                or report["proposed"]["cost"]["next_month_cents"] != 23500
                or report["difference"]["renewal_annual_cents"] != 90000
                or any(s in output for s in ("ticket-1", "user-east", "record", "worklist"))):
            raise SystemExit("Reviewed offer must include both members but only the accepted downgrade")
        if os.name == "posix":
            answers = f"37\neast\n5\nmissing.json\njoint-proposals.json\njoint-reply.json\n{pin}\noffer.toml\n"
            status, screen = terminal_confirmation(
                workspace, [cli, "app"], answers.encode("ascii"), b"New private comparison",
                lambda _: b"joint-reply.json\naccepted.json\n\n")
            if (status or b"File not found" not in screen or b"After accepted decisions only" not in screen
                    or screen.count(b"New private comparison") != 2 or b"from proposals" in screen
                    or (workspace / "joint-reply.json").read_bytes() != (directory / "joint-reply.json").read_bytes()
                    or b"ticket-1" in screen or b"@" in screen
                    or json.loads((workspace / "accepted.json").read_bytes()) != report):
                raise SystemExit("Guided offer must reproduce the pinned comparison privately")
        with (workspace / "joint-reply.json").open("ab") as reply:
            reply.write(b"\n")
        if (run_isolated(cli, workspace, env, *args, "--export", "invalid.json", refusal="expected SHA-256")
                or (workspace / "invalid.json").exists()):
            raise SystemExit("Response drift must stop the comparison before output")


def check_agreement(directory, binary, run):
    """Reprice the documented joint invoice without allocating it to either workspace."""
    profiles = directory / "seatwise.d"
    guide = (directory / "docs/applications.md").read_text(encoding="utf-8")
    example = guide.split("### Shared commercial agreements\n", 1)[1].split("```toml\n", 1)[1]
    (profiles / "agreements").mkdir()
    (profiles / "agreements/suite.toml").write_text(example.split("```", 1)[0], encoding="ascii")
    for key, purchased in [("east", 5), ("west", 4)]:
        path = profiles / f"{key}.toml"
        profile = path.read_text(encoding="utf-8").split("[renewal]", 1)[0]
        path.write_text(
            'agreement = "suite"\n' + profile + '[contract]\ncurrency = "USD"\nmodel = "prepaid"\n'
            f'tiers.pro = {{ monthly_cents = 2000, purchased = {purchased} }}\n'
            'tiers.basic = { monthly_cents = 500, purchased = 0 }\n', encoding="utf-8"
        )
        with (directory / "original rosters" / f"{key}.csv").open("a", encoding="ascii") as roster:
            # The manual comparison already supplied two of the four assigned Pro seats.
            for n in range(2):
                roster.write(f"{key}-{n},user{n}@example.com,pro,true,2020-01-01,,,\n")
    register = json.loads(run("contracts", "list", "--json", "--export", "register.json"))
    if (register != json.loads((directory / "register.json").read_bytes())
            or register["agreements"]["suite"]["notice_deadline"] != "2027-11-02"
            or register["agreements"]["suite"]["fixed_monthly_cents"] != 1000
            or any(register["profiles"][key]["agreement"] != "suite"
                   or register["profiles"][key]["pricing"]["tiers"]["pro"]["purchased"] != stock
                   for key, stock in (("east", 5), ("west", 4)))):
        raise SystemExit("Contract register must keep shared terms separate from subscription stock")
    east = profiles / "east.toml"
    original = east.read_bytes()
    run("contracts", "template", "east", "--agreement", "--out", "suite.offer.toml")
    draft = (directory / "suite.offer.toml").read_bytes()
    baseline = json.loads(run("contracts", "compare", "west", "--terms", "suite.offer.toml", "--json"))
    if (b"members" in draft or b"renewal" in draft or baseline["table"] != "agreement"
            or baseline["current"] != baseline["proposed"] or baseline["version"] != 1
            or "unchanged" in baseline):
        raise SystemExit("Shared price template must reproduce the original bill without other terms")
    alternative = guide.split("### Compare contract offers\n", 1)[1].split("```toml\n", 2)[2].split("```", 1)[0]
    (directory / "offer.toml").write_text(alternative, encoding="ascii")
    compare = ("contracts", "compare", "east", "--terms", "offer.toml", "--json")
    quote = json.loads(run(*compare, "--export", "quote.json"))
    if (quote != json.loads((directory / "quote.json").read_bytes())
            or quote["table"] != "agreement" or quote["invoice_profiles"] != ["east", "west"]
            or quote["current"]["cost"] != {"currency": "USD", "monthly_cents": 19000,
                                            "next_month_cents": 20000, "renewal_annual_cents": 192000}
            or quote["proposed"]["cost"] != {"currency": "USD", "monthly_cents": 23500,
                                             "next_month_cents": 23500, "renewal_annual_cents": 282000}
            or quote["difference"] != {"currency": "USD", "monthly_cents": 4500,
                                       "next_month_cents": 3500, "renewal_annual_cents": 90000}
            or "@" in json.dumps(quote) or east.read_bytes() != original):
        raise SystemExit("Compare the documented offer against the complete saved invoice without saving")
    east.write_bytes(original.replace(b"tiers.basic =", b"tiers.spare ="))
    retained = json.loads(run(*compare, "--unchanged"))
    if (retained["version"] != 2 or retained["unchanged"] is not True
            or retained["current"]["changes"] or retained["proposed"]["changes"]
            or retained["difference"] != {"currency": "USD", "monthly_cents": 4500,
                                          "next_month_cents": 4500, "renewal_annual_cents": 78000}):
        raise SystemExit("Holding assignments must not require rates for unused downgrade destinations")
    unavailable = json.loads(run(*compare))
    if (unavailable["difference"] is not None
            or any(unavailable[side]["currencies"] or unavailable[side]["cost"] is not None
                   for side in ("current", "proposed"))):
        raise SystemExit("A missing member rate must withhold both invoice estimates")
    partial_terms = json.loads(run("contracts", "list", "--json"))
    if (partial_terms["with_tier_gaps"] != register["with_tier_gaps"] + 1
            or partial_terms["without_pricing"] != register["without_pricing"]
            or partial_terms["profiles"]["east"]["unpriced_policy_tiers"] != ["basic"]
            or partial_terms["profiles"]["west"]["unpriced_policy_tiers"]
            or partial_terms["agreements"] != register["agreements"]):
        raise SystemExit("A missing member rate must flag just the shared invoice and affected tier")
    east.write_bytes(original)
    run("audit", "--all", "--only", "east,west", "--report-details", "records", "--export", "joint.json")
    review = ("review", "--all", "--from", "joint.json", "--select", "east:2", "--preview", "--json")
    partial = json.loads(run(*review))["totals"]
    held = json.loads(run(*review, "--unchanged", "west"))["totals"]
    selected = json.loads(run(*review, "--unchanged", "west", "--by-application",
                              "--dashboard", "joint-direct.html"))
    if (selected["applications"]["custom"]["changes"] != 1
            or selected["applications"]["custom"]["currencies"] != held["currencies"]):
        raise SystemExit("Grouped selection must include held stock and price the shared bill once")
    run("report", "--all", "--only", "east,west", "--export", "joint-summary.json")
    data = (directory / "joint-summary.json").read_bytes()
    summary = json.loads(data)
    totals = summary["totals"]
    usd = totals["currencies"]["USD"]
    if (partial["currencies"] or partial["without_estimate"] != 1
            or held["changes"] != 1 or held["currencies"]["USD"]["next_month_savings_cents"] != -500
            or usd["subscriptions"] != 2 or usd["current_monthly_cents"] != 19000
            or usd["next_month_savings_cents"] != -1000 or usd["renewal_annual_savings_cents"] != 36000
            or usd["renewal_split"] != {"without_changes_cents": 24000, "from_changes_cents": 12000}
            or b"@" in data):
        raise SystemExit("Unexpected shared pricing or partial selection")
    grouped = json.loads(run("report", "--all", "--only", "east,west", "--by-application", "--json",
                             "--export", "apps-joint.html"))
    if (set(grouped["applications"]) != {"custom"} or grouped["cross_application"]
            or grouped["applications"]["custom"]["currencies"] != {"USD": usd}):
        raise SystemExit("Shared invoice did not reconcile to one application")
    page = (directory / "apps-joint.html").read_text(encoding="utf-8")
    if ("custom</th><td>USD</td><td>2</td><td>190.00</td><td>-10.00</td><td>360.00</td>" not in page
            or any(key in page for key in ("east", "west", "suite", "example.com", "<script"))):
        raise SystemExit("Grouped dashboard lost the shared invoice or exposed local details")
    run("app", "history", "joint-summary.json", "--by-application", "--dashboard", "apps-saved.html")
    if (directory / "apps-saved.html").read_text(encoding="utf-8") != page:
        raise SystemExit("Grouped dashboard changed on replay")
    run("app", "history", "joint-summary.json", "--dashboard", "joint.html")
    if b"Agreement suite" not in (directory / "joint.html").read_bytes():
        raise SystemExit("Historical report lost its agreement")
    outlook = json.loads(run("contracts", "outlook", "--from", "joint-summary.json", "--json"))
    day = datetime.fromisoformat(summary["run_date"])
    days = (datetime(2027, 11, 2) - day).days
    band = outlook["overdue" if days < 0 else "in_window" if days <= 90 else "later"]
    if (outlook["within_days"] != 90 or band["contracts"] != 1 or band["subscriptions"] != 2
            or band["currencies"] != {"USD": usd} or "suite" in json.dumps(outlook)):
        raise SystemExit("Renewal outlook must count the shared invoice once at its notice deadline")
    run("audit", "--all", "--only", "east,west", "--report-details", "proposals", "--export", "joint-proposals.json")
    decisions = ("review", "--all", "--from", "joint-proposals.json")
    run(*decisions, "--decision-template", "--export", "joint-sheet.json")
    response = json.loads((directory / "joint-sheet.json").read_bytes())
    response["items"][0].update(decision="accepted", reference="ticket-1")
    reply = directory / "joint-reply.json"
    reply.write_text(json.dumps(response), encoding="ascii")
    reviewed = json.loads(run(*decisions, "--decisions", reply.name, "--preview", "--notice-within", "90",
                              "--sheet-sha256", hashlib.sha256(reply.read_bytes()).hexdigest(), "--json"))
    accepted = reviewed["outlook"]["overdue" if days < 0 else "in_window" if days <= 90 else "later"]
    if (reviewed["decisions"]["pending"] != 1 or accepted["contracts"] != 1 or accepted["subscriptions"] != 2
            or accepted["currencies"] != held["currencies"] or "suite" in json.dumps(reviewed)):
        raise SystemExit("Reviewed outlook must reprice only East but keep both members on one invoice")
    check_reviewed_offer(directory, binary, reviewed["decisions"]["sheet_sha256"])
    forecast = json.loads(run(*decisions, "--decisions", reply.name, "--preview", "--by-application",
                              "--sheet-sha256", reviewed["decisions"]["sheet_sha256"], "--json",
                              "--dashboard", "joint-selection.html"))
    if forecast["applications"] != selected["applications"] or forecast["decisions"] != reviewed["decisions"]:
        raise SystemExit("Reviewed forecast differs from the direct selection")
    for filename, scope in [("joint-direct.html", "Only selected subscriptions"),
                            ("joint-selection.html", "1 accepted, 0 declined, 1 pending")]:
        page = (directory / filename).read_text(encoding="utf-8")
        if (scope not in page
                or ("Selection total</th><td>USD</td><td>2</td><td>190.00</td><td>-5.00</td>"
                    "<td>360.00</td><td>240.00</td><td>120.00</td>") not in page
                or any(key in page for key in ("east", "west", "suite", "ticket-1", "all proposed changes",
                                               "example.com", "<script", response["audit_sha256"],
                                               reviewed["decisions"]["sheet_sha256"]))):
            raise SystemExit("Selection forecast lost the unchanged subscription or exposed review details")
    quantities = json.loads(run(*decisions, "--decisions", reply.name, "--preview", "--quantities", "east:pro",
                                 "--sheet-sha256", hashlib.sha256(reply.read_bytes()).hexdigest(), "--json"))
    options = quantities["comparison"]
    held_tier, moved = options["estimates"]
    if (quantities["decisions"] != reviewed["decisions"] or options["subscriptions"] != 2
            or options["best_renewal_quantity"] != 1 or options["best_without_increase"] != 0
            or held_tier["renewal_annual_savings_cents"] != 24000 or moved["incremental_annual_savings_cents"] != 12000
            or moved["destination_purchases"] != 1 or moved["next_month_savings_cents"] != -500):
        raise SystemExit("Quantity comparison lost the shared spend floor or the Basic purchase")
    with (directory / "paid.csv").open("a", encoding="ascii") as invoices:
        invoices.write("agreement,suite,2025-02,USD,19000,16000,true\n")
    run("contracts", "reconcile", "--invoices", "paid.csv", "--export", "joint-invoices.json")
    report = json.loads((directory / "joint-invoices.json").read_bytes())
    feb = report["months"]["2025-02"]["USD"]
    if (report["version"] != 3 or "period" in report
            or report["shared_subscriptions"] != 2 or report["agreements"] != 1
            or feb["configured"] != 2 or feb["confirmed"] != 2 or feb["realized_savings_cents"] != 4800):
        raise SystemExit("Joint invoice was not counted once alongside the independent subscription")
    check_invoice_window(directory, run, "joint", 2, 3, 41800, 37000)
    run("contracts", "snapshot", "--from-month", "2025-02", "--through-month", "2025-04",
        "--export", "joint.billing.json")
    run("contracts", "reconcile", "--invoices", "paid.csv", "--from-month", "2025-01",
        "--through-month", "2025-04", "--scope", "joint.billing.json", "--scope",
        "separate.billing.json", "--export", "past.json")
    history = (directory / "past.json").read_bytes()
    report = json.loads(history)
    usd = report["period"]["currencies"]["USD"]
    if (report["version"] != 5 or [s["agreements"] for s in report["scopes"]] != [0, 1]
            or report["months"]["2025-01"]["USD"]["missing"] != 3
            or (usd["configured"], usd["confirmed"], usd["pending"], usd["missing"]) != (9, 3, 1, 5)
            or usd["realized_savings_cents"] != 4800 or b"suite" in history or b"east" in history):
        raise SystemExit("Incorrect invoice scope before or after consolidation")

    pool = guide.split("#### Quantity commitments across subscriptions\n", 1)[1].split("```toml\n", 1)[1]
    with (profiles / "agreements/suite.toml").open("a", encoding="ascii") as terms:
        terms.write("\n" + pool.split("```", 1)[0])
    run("report", "--all", "--only", "east,west", "--export", "pooled.json")
    pooled = json.loads((directory / "pooled.json").read_bytes())
    bill = pooled["totals"]["agreements"]["suite"]["billing"]
    if (pooled["version"] != 5 or bill["current_monthly_cents"] != 19000
            or bill["pool"] != {"current": 9, "next": 9, "retained": 8, "renewal": 6}
            or bill["renewal_split"] != {"without_changes_cents": 12000, "from_changes_cents": 12000}):
        raise SystemExit("Incorrect cross-subscription shortfall or renewal savings")
    run("audit", "--all", "--only", "east,west", "--report-details", "records", "--export", "pool-review.json")
    held = json.loads(run("review", "--all", "--from", "pool-review.json", "--select", "east:2",
                          "--unchanged", "west", "--preview", "--json"))
    if held["version"] != 3 or held["totals"]["currencies"]["USD"]["renewal_annual_savings_cents"] != 18000:
        raise SystemExit("Pooled invoice did not retain unselected assignments")
    run("app", "history", "pooled.json", "--dashboard", "pooled.html")
    if b"Pooled billable seats: 9 now" not in (directory / "pooled.html").read_bytes():
        raise SystemExit("Historical report lost the pooled commitment")

    # Model yesterday's synthetic invoice before adding today's pooled minimum.
    prior = json.loads(data)
    prior["run_date"] = str(datetime.fromisoformat(prior["run_date"]).date() - timedelta(days=1))
    for entry in prior["reports"].values():
        entry["summary"]["as_of"] = prior["run_date"]
    (directory / "prior.json").write_text(json.dumps(prior), encoding="ascii")
    result = run("app", "history", "pooled.json", "prior.json", "--json")
    trends = json.loads(result)
    if (trends["kind"] != "portfolio_history" or trends["version"] != 1
            or trends["trends"][0]["currencies"]["USD"] != {
                "subscriptions": 2, "current_monthly_cents": 0, "next_month_savings_cents": 0,
                "renewal_annual_savings_cents": -12000}
            or any(key in result for key in ("east", "west", "suite", "@"))):
        raise SystemExit("Incorrect shared forecast difference or unexpected subscription detail")
    grouped = json.loads(run("app", "history", "pooled.json", "prior.json", "--by-application", "--json",
                             "--dashboard", "apps-changes.html"))
    interval = grouped["trends"][0]
    if (grouped["kind"] != "application_history" or grouped["version"] != 2
            or interval["cross_application"]
            or interval["applications"]["custom"]["prepaid"] != {
                "subscriptions": 2, "purchased": 0, "unused_now": 0, "reclaimable": 0,
                "spares_used": 0, "reusable_after": 0, "additional_needed": 0}
            or interval["applications"]["custom"]["currencies"] != trends["trends"][0]["currencies"]):
        raise SystemExit("Application comparison lost the effect of the pooled commitment")
    page = (directory / "apps-changes.html").read_text(encoding="utf-8")
    if ("custom</th><td>USD</td><td>2</td><td>0.00</td><td>0.00</td><td>-120.00</td>" not in page
            or any(key in page for key in ("east", "west", "suite", "example.com"))):
        raise SystemExit("Grouped history lost the renewal change or exposed local details")

    # The nine prepaid Pro seats already fill the pool. A Basic top-up cannot fit.
    terms = profiles / "agreements/suite.toml"
    original = terms.read_bytes()
    terms.write_text(example.split("```", 1)[0] + '\n[commitment]\nmaximum = 9\n'
                     'tiers = ["custom/east/pro", "custom/west/pro", "custom/east/basic"]\n', encoding="ascii")
    run("audit", "--all", "--only", "east,west", "--report-details", "proposals", "--export", "capped.json")
    decisions = ("review", "--all", "--from", "capped.json")
    run(*decisions, "--decision-template", "--export", "capped-sheet.json")
    response = json.loads((directory / "capped-sheet.json").read_bytes())
    response["items"][0].update(decision="accepted", reference="ticket-1")
    reply = directory / "capped-reply.json"
    reply.write_text(json.dumps(response), encoding="ascii")
    flags = (*decisions, "--decisions", reply.name, "--preview", "--quantities", "east:pro", "--json")
    run(*flags, expected=1)
    feasible = json.loads(run(*flags, "--feasible"))
    if (feasible["version"] != 2 or feasible["above_cap"] != [{"quantity": 1, "limit": "agreement"}]
            or feasible["comparison"]["estimates"] != [held_tier]
            or feasible["comparison"]["best_renewal_quantity"] != 0):
        raise SystemExit("Over-cap quantities must not enter the shared invoice ranking")
    # One more billable unit fits, but each subscription needs its own Basic purchase.
    terms.write_text(example.split("```", 1)[0] + '\n[commitment]\nmaximum = 10\n'
                     'tiers = ["custom/east/pro", "custom/west/pro", "custom/east/basic", "custom/west/basic"]\n',
                     encoding="ascii")
    run("audit", "--all", "--only", "east,west", "--report-details", "proposals", "--export", "pool-mix.json")
    decisions = ("review", "--all", "--from", "pool-mix.json")
    run(*decisions, "--decision-template", "--export", "pool-sheet.json")
    response = json.loads((directory / "pool-sheet.json").read_bytes())
    for item in response["items"]:
        item.update(decision="accepted", reference="case-7")
    reply = directory / "pool-reply.json"
    reply.write_text(json.dumps(response), encoding="ascii")
    flags = (*decisions, "--decisions", reply.name, "--sheet-sha256", hashlib.sha256(reply.read_bytes()).hexdigest(),
             "--preview", "--quantities", "east:pro", "--quantities", "west:pro", "--json")
    run(*flags, expected=1)
    result = json.loads(run(*flags, "--feasible"))
    mix = result["comparison"]
    if (result["version"] != 2 or mix["source_members"] != [1, 2]
            or mix["best_renewal_quantities"] != [0, 1] or mix["best_without_increase"] != [0, 0]
            or mix["above_cap"] != [{"quantities": [1, 1], "limit": "agreement"}]
            or [r["destination_purchases"] for r in mix["estimates"]] != [0, 1, 1]):
        raise SystemExit("Pooled cap must admit either single purchase but never both")
    terms.write_bytes(original)


def check_quantity_mix(directory, run, stamp):
    """Two accepted downgrades compete for a single spare Basic seat."""
    (directory / "seatwise.d/desk.toml").write_text(
        f'version=1\napplication="custom"\nworkspace="desk"\nas_of="{stamp}"\ncsv="desk.csv"\n'
        '[policy]\nowner="manual"\nlicenses.basic.inactive="keep"\n'
        'licenses.pro={inactive="downgrade",target="basic"}\n'
        'licenses.plus={inactive="downgrade",target="basic"}\n'
        '[contract]\ncurrency="USD"\nmodel="prepaid"\n'
        'tiers.pro={monthly_cents=2000,purchased=1}\ntiers.plus={monthly_cents=3500,purchased=1}\n'
        'tiers.basic={monthly_cents=500,purchased=1,maximum=1}\n', encoding="ascii")
    (directory / "desk.csv").write_text(
        "email,license,protected,assigned_on,last_active\nkit@example.com,pro,false,2020-01-01,2021-01-01\n"
        "sol@example.com,plus,false,2020-01-01,2021-01-01\n", encoding="ascii")
    run("audit", "--all", "--only", "desk", "--report-details", "proposals", "--export", "mix.json")
    review = ("review", "--all", "--from", "mix.json")
    run(*review, "--decision-template", "--export", "mix-sheet.json")
    response = json.loads((directory / "mix-sheet.json").read_bytes())
    for item in response["items"]:
        item.update(decision="accepted", reference="case-7")
    reply = directory / "mix-reply.json"
    reply.write_text(json.dumps(response), encoding="ascii")
    flags = (*review, "--decisions", reply.name, "--sheet-sha256", hashlib.sha256(reply.read_bytes()).hexdigest(),
             "--preview", "--quantities", "desk:pro,plus", "--json")
    run(*flags, expected=1)
    mix = json.loads(run(*flags, "--feasible"))["comparison"]
    if (mix["best_renewal_quantities"] != [0, 1] or mix["best_without_increase"] != [0, 1]
            or mix["above_cap"] != [{"quantities": [1, 1], "limit": "tier"}]
            or [row["incremental_annual_savings_cents"] for row in mix["estimates"]] != [0, 36000, 18000]):
        raise SystemExit("Competing downgrades must share one spare seat and one renewal baseline")


def check_peaks(directory, run):
    with (directory / "seatwise.d/demo.toml").open("a", encoding="utf-8") as profile:
        profile.write(
            '\n[contract.true_up]\nstart = "2024-01-01"\nfrequency = "quarterly"\n'
            'tiers.pro = { opening = 5, annual_cents = 21600 }\n'
        )
    (directory / "peaks.csv").write_text(
        "application,workspace,currency,start,end_exclusive,license,peak\n"
        "custom,sample,USD,2024-01-01,2024-04-01,pro,7\n"
        "custom,sample,USD,2024-04-01,2024-07-01,pro,6\n"
        "custom,sample,USD,2024-07-01,2024-10-01,pro,8\n"
        "custom,sample,USD,2024-10-01,2025-01-01,pro,9\n", encoding="ascii"
    )
    command = ("contracts", "true-up", "--app", "demo", "--peaks", "peaks.csv")
    saved = json.loads(run(*command, "--json", "--export", "peak.json"))
    estimate = json.loads((directory / "peak.json").read_bytes())
    if saved != estimate or estimate["kind"] != "peak_charge_estimate" or estimate["estimated_charge_cents"] != 37800:
        raise SystemExit("Unexpected peak charge estimate")
    offer = directory / "peak.offer.toml"
    run("contracts", "template", "demo", "--out", offer.name)
    terms = offer.read_bytes().replace(b"opening = 5", b"opening = 6").replace(b"21600", b"24000")
    offer.write_bytes(terms)
    compare = (*command, "--terms", offer.name)
    screen = run(*compare)
    if ("opening seats: 5 vs 6" not in screen or "216.00 vs 240.00" not in screen
            or "current 378.00 | offer 240.00 | 138.00 less" not in screen):
        raise SystemExit("Show both opening quantities and rates alongside the overage difference")
    quote = json.loads(run(*compare, "--json", "--export", "peak-comparison.json"))
    if (quote != json.loads((directory / "peak-comparison.json").read_bytes())
            or quote["kind"] != "peak_charge_comparison" or quote["version"] != 1
            or quote["current"]["periods"] != estimate["periods"]
            or quote["proposed"]["estimated_charge_cents"] != 24000 or quote["difference_cents"] != -13800):
        raise SystemExit("Compare the same peak statement independently of recurring costs")
    offer.write_bytes(terms.replace(b"quarterly", b"annual"))
    if (run(*compare, "--json", "--export", "invalid-peak.json", expected=1)
            or (directory / "invalid-peak.json").exists()):
        raise SystemExit("Mismatched peak calendars cannot produce a comparison")


def check_connector(directory, run):
    def header(path):
        with (directory / path).open(newline="", encoding="utf-8") as source:
            return next(csv.reader(source))

    preflight = ("app", "check-grants", "custom", "--workspace", "workshop", "--account", "demo-team",
                 "--bound-grants", "examples/connector.grants.csv", "--as-of", "2026-01-31", "--json",
                 "--expect-count")
    run(*preflight, "3", expected=1)
    if json.loads(run(*preflight, "4"))["blocked"]:
        raise SystemExit("Unexpected blockers in the standalone workshop export")
    reference = directory / "trusted-grants.csv"
    original = (directory / "examples/connector.grants.csv").read_bytes()
    reference.write_bytes(original.replace(b"assignment-2", b"other-id"))
    compare = (*preflight, "4", "--reference", reference.name)
    if json.loads(run(*compare, expected=3)) != {
            "kind": "grant_export_comparison", "version": 1, "format": "grants-v1",
            "assignments": 4, "changed_authorities": 1, "reference_blocked": {},
            "candidate_blocked": {}, "passed": False}:
        raise SystemExit("Missed a changed assignment ID or exposed private data")
    reference.write_bytes(original)
    if not json.loads(run(*compare))["passed"]:
        raise SystemExit("Matching workshop grants should pass without a profile")
    earlier = original.replace(b"2026-01-31", b"2026-01-30")
    reference.write_bytes(earlier)
    run(*compare, expected=1)
    history = (*compare, "--reference-as-of", "2026-01-30", "--reference-count")
    run(*history, "3", expected=1)
    if not json.loads(run(*history, "4"))["passed"]:
        raise SystemExit("Date rollover alone changed a workshop grant")
    reference.write_bytes(earlier.replace(b"group-pro", b"previous-group"))
    if json.loads(run(*history, "4", expected=3)) != {
            "kind": "grant_export_history", "version": 1, "format": "grants-v1",
            "reference_as_of": "2026-01-30", "candidate_as_of": "2026-01-31",
            "reference_assignments": 4, "candidate_assignments": 4, "changed_authorities": 1,
            "reference_blocked": {}, "candidate_blocked": {}, "passed": False,
            "changes": {"added": 0, "removed": 0, "routes": 0, "sources": 0,
                        "ids_compared": 4, "authority_ids": 0, "grant_ids": 1, "user_ids": 0}}:
        raise SystemExit("Missed a replacement group between deliveries or exposed private data")
    reference.unlink()
    profile = directory / "seatwise.d/workshop.toml"
    shutil.copyfile(directory / "examples/connector.toml", profile)
    roster = "examples/connector.roster.csv"
    signals = "examples/connector.signals.csv"
    grants = directory / "examples/connector.grants.csv"
    settings = json.loads(run("app", "check", "workshop", "--json"))
    formats = json.loads(run("app", "collector-formats", "--json"))
    layouts = {item["format"]: item for item in formats["formats"]}
    if formats["kind"] != "collector_formats" or formats["version"] != 1 or set(layouts) != {"signals-v1", "signals-v2"}:
        raise SystemExit("Unexpected external activity formats")
    for key, path in (("signals-v1", signals), ("signals-v2", "examples/connector.signals-v2.csv")):
        if layouts[key]["fixed_columns"] + ["last_use", "last_login", "last_export"] != header(path):
            raise SystemExit("Collector format disagrees with the workshop export")
    collector, = [s for s in settings["sources"] if s["kind"] == "signals-v1"]
    if (settings["grant_inputs"] != {"format": "grants-v1", "files": ["bound-flat"]}
            or collector["collector_columns"] != header(signals)
            or collector["roster"] != header(roster)):
        raise SystemExit("Connector discovery disagrees with the reference files")

    compare = ("app", "compare-connector", "workshop", "--roster", roster,
               "--as-of", "2026-01-31", "--json", "--candidate", "candidate.csv")
    candidate = directory / "candidate.csv"
    for reference, options, field, change in (
        (signals, ("--format", "signals-v1", "--period", "120"),
         "changed_assignments", ("2025-10-09", "2025-10-08")),
        ("examples/connector.grants.csv", ("--format", "bound-flat"),
         "changed_authorities", ("assignment-3", "replacement-3")),
    ):
        first, *rows = (directory / reference).read_text(encoding="ascii").splitlines()
        reordered = "\n".join([first, *reversed(rows)])
        args = (*compare, "--reference", reference, *options)
        candidate.write_text(reordered, encoding="ascii")
        if not json.loads(run(*args))["matches"]:
            raise SystemExit("A reordered connector export should match")
        baseline = json.loads(run(*args, "--show-reference-pin"))
        pin = baseline["reference_pin"]
        if (baseline["version"] != 2 or baseline["reference_checked"] or not baseline["matches"]
                or baseline["candidate_sha256"] != hashlib.sha256(candidate.read_bytes()).hexdigest()):
            raise SystemExit("Missing connector reference or incorrect candidate digest")
        guard = ("--expect-reference-pin", pin)
        frozen = json.loads(run(*args, *guard, "--show-comparison-pin"))
        exact = ("--expect-comparison-pin", frozen["comparison_pin"])
        if (frozen["version"] != 4 or not frozen["reference_checked"] or frozen["comparison_checked"]
                or json.loads(run(*args, *exact)) != dict(frozen, reference_checked=False, comparison_checked=True)):
            raise SystemExit("Could not reproduce the reviewed connector comparison")
        shutil.copyfile(directory / reference, candidate)
        if not json.loads(run(*args, *guard))["matches"] or run(*args, *exact, expected=1):
            raise SystemExit("Reordered evidence must fail only the exact comparison check")
        candidate.write_text(reordered.replace(*change), encoding="ascii")
        drift = run(*args, *guard, expected=3)
        result = json.loads(drift)
        if (not result["reference_checked"] or result["reference_pin"] != pin
                or result["candidate_sha256"] != hashlib.sha256(candidate.read_bytes()).hexdigest()
                or result["matches"] or result[field] != 1 or result["assignments"] != 4
                or any(s in drift for s in ("@", "app-9", "demo-", "2025-", "replacement-3"))):
            raise SystemExit("Expected one private connector difference")
        replacement = directory / "substitute.csv"
        shutil.copyfile(candidate, replacement)
        same = (*compare, "--reference", replacement.name, *options)
        if not json.loads(run(*same))["matches"] or run(*same, *guard, expected=1):
            raise SystemExit("Replacing both outputs must not pass a pinned comparison")
        replacement.unlink()
    candidate.unlink()

    upgrade = (*compare, "--reference", signals, "--format", "signals-v1-to-v2", "--period", "120")
    bound_report = (directory / "examples/connector.signals-v2.csv").read_bytes()
    candidate.write_bytes(bound_report)
    upgraded = json.loads(run(*upgrade))
    if (not upgraded["matches"] or upgraded["assignments"] != 4
            or upgraded["changed_assignments"] or upgraded["format"] != "signals-v1-to-v2"):
        raise SystemExit("The independent workshop collector upgrade changed the evidence")
    candidate.write_bytes(bound_report.replace(b"2025-10-09", b"2025-10-08"))
    if json.loads(run(*upgrade, expected=3))["changed_assignments"] != 1:
        raise SystemExit("Collector upgrade missed a protected assignment")
    candidate.write_bytes(bound_report)

    join = ("app", "import", "workshop", "--format", "signals-v1", "--roster", roster,
            "--period", "120", "--as-of", "2026-01-31", "--report")
    swapped = (directory / signals).read_text(encoding="ascii").replace("app-9", "other")
    (directory / "swapped.csv").write_text(swapped, encoding="ascii")
    run(*join, "swapped.csv", "--out", "joined.csv", expected=1)
    if (directory / "joined.csv").exists():
        raise SystemExit("Collector accepted a changed protected identity")
    run(*join, signals, "--out", "joined.csv")
    # Frozen signals-v1 output from the 1763e40 CLI, including roster order,
    # the protected assignment and an unknown premium date.
    if hashlib.sha256((directory / "joined.csv").read_bytes()).hexdigest() != (
            "1f801363499291314b76e58779c7a8050991bd66ba4523588ca21bcb20ec893a"):
        raise SystemExit("Workshop import no longer matches the original signals-v1 join")
    saved = run("app", "check", "workshop", "--collector-spec", "collector.json")
    spec = (directory / "collector.json").read_bytes()
    pin = hashlib.sha256(spec).hexdigest()
    bound, = [s for s in settings["sources"] if s["kind"] == "signals-v2"]
    mapping = layouts["signals-v2"]["specification"]
    document = json.loads(spec)
    if (pin != "76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7"
            or pin not in saved or "demo-team" in saved
            or any(document[k] != mapping[k] for k in ("kind", "version"))
            or bound["collector_columns"] != document["columns"]):
        raise SystemExit("Unexpected private workshop activity specification")
    args = ("workshop", "--format", "signals-v2", "--roster", roster,
            "--period", "120", "--as-of", "2026-01-31")
    saved_template = run("app", "template", *args, "--out", "blank-v2.csv")
    template_pin = hashlib.sha256((directory / "blank-v2.csv").read_bytes()).hexdigest()
    if (template_pin != "888490ba0c8bd5329938673fbdf49e54d12b9d5ad35359e5f02702b9fc6d5383"
            or template_pin not in saved_template):
        raise SystemExit("Unexpected workshop template digest")
    standalone = ("app", "check-collector", "--spec", "collector.json", "--spec-sha256", pin,
                  "--template", "blank-v2.csv", "--template-sha256", template_pin,
                  "--as-of", "2026-01-31", "--period", "120", "--json")
    if json.loads(run(*standalone, "--request-only")) != {
            "kind": "collector_request", "version": 1, "format": "signals-v2",
            "assignments": 4, "ordinary_fields": 8, "premium_fields": 4, "bundled_fields": 0}:
        raise SystemExit("Unexpected collector request counts or disclosure")
    if json.loads(run(*standalone, "--report", "candidate.csv")) != {
            "kind": "collector_check", "version": 1, "format": "signals-v2",
            "assignments": 4, "dated_fields": 11, "unknown_fields": 1}:
        raise SystemExit("Unexpected collector response counts or disclosure")
    candidate.write_bytes(bound_report.replace(b"app-9", b"other"))
    run(*standalone, "--report", "candidate.csv", expected=1)
    candidate.write_bytes(bound_report)
    with (directory / "blank-v2.csv").open(newline="", encoding="utf-8") as source:
        columns, *rows = csv.reader(source)
    if columns != bound["collector_columns"] or len(rows) != 4 or any(row[9] != pin for row in rows):
        raise SystemExit("Incorrect template mapping on one or more assignments")
    with (directory / signals).open(newline="", encoding="utf-8") as source:
        _, *actual = csv.reader(source)
    with (directory / "dates-v2.csv").open("x", newline="", encoding="utf-8") as report:
        writer = csv.writer(report)
        writer.writerow(columns)
        for row in actual:
            writer.writerow(["signals-v2", *row[1:9], pin, *row[9:]])
    run("app", "import", *args, "--report", "dates-v2.csv", "--out", "joined-v2.csv")
    if "proposals: 1 | reviews: 1 | keeps: 2" not in run(
            "audit", "--app", "workshop", "joined-v2.csv", "--as-of", "2026-01-31"):
        raise SystemExit("Unexpected decisions from the bound collector")
    original_profile = profile.read_bytes()
    profile.write_bytes(original_profile.replace(
        b'premium_activity = "last_export"', b'bundled_activity = ["last_export"]'))
    run("app", "import", *args, "--report", "dates-v2.csv", "--check-only", expected=1)
    run("audit", "--app", "workshop", "joined-v2.csv", "--as-of", "2026-01-31",
        "--export", "remapped.json", expected=1)
    if (directory / "remapped.json").exists():
        raise SystemExit("Saved a forecast after reinterpreting a premium signal")
    profile.write_bytes(original_profile.replace(
        b"[policy]", f'[policy]\ncollector_spec_sha256 = "{pin}"'.encode("ascii")))
    run(*upgrade, expected=1)
    candidate.unlink()
    run("app", "import", *args, "--report", "dates-v2.csv", "--check-only")
    run(*join, signals, "--audit", expected=1)
    if "proposals: 1 | reviews: 1 | keeps: 2" not in run(
            "app", "import", *args, "--report", "dates-v2.csv", "--audit"):
        raise SystemExit("In-memory audit did not honor the pinned activity mapping")
    run("audit", "--app", "workshop", "joined-v2.csv", "--as-of", "2026-01-31")
    run("audit", "--app", "workshop", "joined.csv", "--as-of", "2026-01-31", expected=1)
    profile.write_bytes(original_profile)
    owners = ("app", "ownership", "--all", "--json")
    checked = json.loads(run(*owners))
    counts = checked["checked"]["workshop"]["counts"]
    if (not checked["mapped_reconciled"] or counts["inventory"] != 4
            or counts["matched"] != {"direct": {"direct": 3}, "okta": {"group": 1}}):
        raise SystemExit("Expected four reconciled hybrid assignments")
    run("audit", "--all", "--report-details", "proposals", "--export", "connector.json")
    report = (directory / "connector.json").read_bytes()
    entry = json.loads(report)["reports"]["workshop"]
    proposal, = entry["records"]
    if (proposal["record"] != 2 or proposal["owner"] != "okta" or proposal["target"] != "basic"
            or proposal["classification"] != "underutilized" or entry["summary"]["reviews"] != 1
            or entry["summary"]["keeps"] != 2 or b"@" in report or b"app-7" in report):
        raise SystemExit("Unexpected connector proposal or disclosure")

    original = grants.read_bytes()
    grants.write_bytes(original.rstrip() + b"\n2026-01-31,custom,archive,demo-archive,x-7,"
                       b"kit@example.com,plus,okta,group,demo-idp,group-pro\n")
    if json.loads(run(*preflight, "4", expected=3))["blocked"] != {"shared": 1}:
        raise SystemExit("Standalone check missed the shared group in another workspace")
    blocked = json.loads(run(*owners, expected=3))
    if (blocked["mapped_reconciled"] or blocked["checked"]["workshop"]["counts"]["blocked"] != {"shared": 1}
            or "proposals: 0 | reviews: 2 | keeps: 2" not in run("audit", "--all")
            or "proposals: 0 | reviews: 2 | keeps: 2" not in run(*join, signals, "--audit")):
        raise SystemExit("Shared group must prevent the downgrade")
    grants.write_bytes(original)
    profile.unlink()
    (directory / "joined.csv").unlink()


def check_native_receipt(directory, binary, run):
    at = "2026-01-31T12:00:00Z"
    snapshot = json.dumps({
        "version": 1, "provider": "figma_direct", "tenant_id": "731",
        "created_at": at, "export_date": "2026-01-30",
        "changes": [{"record": 4, "user_id": "3751", "previous_seat": "Full", "target_seat": "Dev"}],
    }).encode()
    (directory / "native.json").write_bytes(snapshot)
    pin = hashlib.sha256(snapshot).hexdigest()
    events = [
        dict(event="approved", version=1, provider="figma_direct", snapshot_sha256=pin, records=[4]),
        dict(event="started", record=4),
        dict(event="result", record=4, status="verified"),
        dict(event="completed", verified=1, already_at_target=0),
    ]
    command = ("check-receipt", "--snapshot", "native.json", "--snapshot-sha256", pin,
               "--receipt", "native.receipt.jsonl", "--json", "--receipt-sha256")
    def save_log(rows):
        data = "".join(json.dumps(dict(row, at=at)) + "\n" for row in rows).encode()
        (directory / "native.receipt.jsonl").write_bytes(data)
        return hashlib.sha256(data).hexdigest()

    for state, count, exit_code in [("completed", 4, 0), ("interrupted", 3, 3)]:
        result = json.loads(run(*command, save_log(events[:count]), expected=exit_code))
        if result != dict(kind="native_receipt_replay", version=1, state=state, stopped_step=None,
                          date="2026-01-31", provider="figma_direct", counts={"verified": 1}):
            raise SystemExit("Unexpected historical native execution summary")
    if run(*command, "0" * 64, expected=1):
        raise SystemExit("Reported native outcomes despite a mismatched receipt digest")

    observed = directory / "native-evidence"
    observed.mkdir()

    def save(name, text):
        data = text.encode()
        (observed / name).write_bytes(data)
        return hashlib.sha256(data).hexdigest()

    with (directory / "examples/people.sample.csv").open(encoding="utf-8", newline="") as sample:
        signals = [key for key in next(csv.reader(sample)) if key.startswith(("last_seen_", "last_edit_"))]
    dates = ",".join("2026-01-20" if key == "last_seen_dev_mode" else "" for key in signals)
    people = (f"name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned,{','.join(signals)}\n"
              f"A,a@example.com,member,2024-01-01,Full,2024-01-01,true,{dates}\n"
              f"B,b@example.com,admin,2024-01-01,Full,2024-01-01,false,{dates}\n"
              f"C,c@example.com,member,2024-01-01,Full,2024-01-01,true,{dates}\n")
    ids = ("as_of,email,figma_user_id,email_verified,department,groups\n"
           "2026-01-30,a@example.com,3750,true,,-\n"
           "2026-01-30,b@example.com,3752,true,,-\n"
           "2026-01-30,c@example.com,3751,true,,-\n")
    preview = json.loads(snapshot)
    inputs = dict(csv_sha256=save("before.csv", people), policy_sha256="b" * 64, mapping_version="2026-01-30.1",
                  export_date=preview.pop("export_date"))
    del preview["created_at"], preview["version"]
    preview["changes"][0].update(reason="Example", confidence="High")
    preview["changes"].insert(0, dict(preview["changes"][0], record=2, user_id="3750"))
    plan = json.dumps(dict(version=1, preview=preview, inputs=inputs), sort_keys=True, indent=2).encode()
    (directory / "native.plan.json").write_bytes(plan)
    plan_pin = hashlib.sha256(plan).hexdigest()
    events[0].update(version=2, plan_sha256=plan_pin)
    bound = (*command, save_log(events))
    if run(*bound, expected=1):
        raise SystemExit("Accepted a plan-bound receipt without the original plan")
    reviewed = (*bound, "--plan", "native.plan.json", "--plan-sha256", plan_pin)
    result = json.loads(run(*reviewed))
    if result != dict(kind="native_receipt_replay", version=2, state="completed", stopped_step=None,
                      date="2026-01-31", provider="figma_direct", reviewed_proposals=2, counts={"verified": 1}):
        raise SystemExit("Unexpected plan-bound receipt summary")
    after = people.replace("admin", "member").replace("c@example.com,member,2024-01-01,Full",
                                                      "c@example.com,member,2024-01-01,Dev")
    manifest = dict(version=1, figma_tenant_id="731", receipt_sha256=bound[-1],
                    observed_at="2026-01-31T12:00:01Z", before_count=3, after_count=3,
                    before_directory_sha256=save("before-directory.csv", ids),
                    after_directory_sha256=save("after-directory.csv", ids.replace("01-30", "01-31")),
                    after_sha256=save("after.csv", after))
    captured = json.loads(run("capture-observations", *reviewed[1:], "--observed", observed.name,
                              "--figma-tenant-id", "731", "--observed-at", manifest["observed_at"],
                              "--before-count", "3", "--after-count", "3", expected=3))
    saved = (observed / "observations.json").read_bytes()
    observed_pin = hashlib.sha256(saved).hexdigest()
    if json.loads(saved) != manifest:
        raise SystemExit("Unexpected captured Figma observation manifest")
    compared = json.loads(run(*reviewed, "--observed", observed.name, "--observed-sha256", observed_pin, expected=3))
    execution = {key: value for key, value in result.items() if key not in ("kind", "version")}
    if captured != dict(version=1, kind="native_observation_capture", execution=execution,
                        manifest_sha256=observed_pin, observations=compared["observations"]):
        raise SystemExit("Captured observations do not match the later independent comparison")
    result.update(version=3, observations=dict(observed_date="2026-01-31", added=0,
                                               selected=dict(matched=1, differs=0, missing=0),
                                               unselected=dict(matched=1, differs=1, missing=0)))
    if compared != result:
        raise SystemExit("A verified seat move must not hide a changed administrator role")

    guide = (directory / "docs/approvals.md").read_text(encoding="utf-8")
    sample = guide.split("### Check independent Okta or Entra assignments\n")[1].split("```json\n")[1]
    idp = json.loads(sample.split("```")[0])
    scope = dict(provider="okta", domain="sample.okta.com", app_id="0oaDesign", figma_tenant_id="731")
    move = dict(record=4, figma_user_id="3751", okta_user_id="00uChosen", previous_seat="Full",
                target_seat="Dev", previous_group_id="00gFull", target_group_id="00gDev")
    excluded = dict(move, record=2, figma_user_id="3750", okta_user_id="00uExcluded")
    snapshot = dict(scope, version=1, created_at=at, export_date=inputs["export_date"], changes=[move])
    policy = """mode = "identity_provider"
figma_plan = "enterprise"
[safety]
max_changes_per_run = 1
[policies]
apply_downgrades = true
[okta]
domain = "sample.okta.com"
app_id = "0oaDesign"
figma_tenant_id = "731"
groups = {full="00gFull", dev="00gDev", collab="00gCollab", view="00gView"}
"""
    save("policy.toml", policy)
    inputs.update(mapping_version="2026-12-29.2",
                  policy_sha256="d99eb34c427665c95869c69ed0775a9fdf1fe47a2415e5cb6d9921bbc960de79")
    reason = "Recent activity: Dev Mode use on 2026-01-20 (90-day window)"
    preview = dict(scope, changes=[dict(row, confidence="High", reason=reason) for row in (excluded, move)])
    plan = json.dumps(dict(version=1, preview=preview, inputs=inputs), sort_keys=True, indent=2)
    pin = save("okta.json", json.dumps(snapshot))
    plan_pin = save("okta.plan.json", plan)
    events[0].update(provider="okta", snapshot_sha256=pin, plan_sha256=plan_pin)
    receipt_pin = save_log(events)
    manifest.update(receipt_sha256=receipt_pin, after_sha256=save("after.csv", after.replace(
        "b@example.com,member", "b@example.com,admin")))
    observed_pin = save("observations.json", json.dumps(manifest))
    idp.update(receipt_sha256=receipt_pin, observations_sha256=observed_pin)
    figma = ("check-receipt", "--snapshot", "native-evidence/okta.json", "--snapshot-sha256", pin,
             "--receipt", "native.receipt.jsonl", "--receipt-sha256", receipt_pin,
             "--plan", "native-evidence/okta.plan.json", "--plan-sha256", plan_pin,
             "--observed", observed.name, "--observed-sha256", observed_pin)
    check = (*figma, "--idp-observed", "native-evidence/idp.json", "--idp-sha256")
    original = ("--json", "--original-policy", "native-evidence/policy.toml",
                "--original-people", "native-evidence/before.csv")
    pilot = ("--pilot", "okta:Full:Dev")
    if run(*figma, *original, *pilot, expected=1):
        raise SystemExit("Reported pilot outcomes without independent IdP observations")
    for overlap in (False, True):
        if overlap:
            idp["subjects"][0]["group_ids"].append("00gFull")
        idp_pin = save("idp.json", json.dumps(idp))
        output = run(*check, idp_pin, "--json", expected=3 if overlap else 0)
        result = json.loads(output)
        upstream = dict(selected=dict(matched=int(not overlap), differs=int(overlap), missing=0),
                        excluded=dict(matched=1, differs=0, missing=0))
        if (result["version"] != 4 or result["observations"]["idp"] != upstream
                or result["observations"]["selected"]["matched"] != 1
                or result["observations"]["unselected"]["matched"] != 2
                or any(value in output for value in ("00g", "00u", "3751", "3750", "@", idp_pin))):
            raise SystemExit("Expected separate private-target and excluded Okta grant counts")
        replay = (*check, idp_pin, *original)
        match = dict(matched=1, differs=0, missing=0)
        result.update(version=5, policy=dict(selected=match, excluded=match, other_proposals=0))
        if json.loads(run(*replay, expected=3 if overlap else 0)) != result:
            raise SystemExit("Matching policy must not hide an overlapping upstream assignment")
        evidence = json.loads(run(*replay, *pilot, expected=3 if overlap else 0))
        execution = {k: v for k, v in result.items() if k not in ("kind", "version", "observations")}
        if evidence != {"kind": "native_pilot_check", "version": 1,
                        "expected": {"provider": "okta", "from": "Full", "to": "Dev"},
                        "safeguards": dict(limit_is_one=True, admins_protected=True, expected_direction_only=True),
                        "administrator_checks": ["authorization", "tenant_isolation", "write_attribution", "sign_in",
                                                 "other_app_access", "recovery", "credential_revocation"],
                        "execution": execution, "observations": result["observations"], "needs_review": overlap}:
            raise SystemExit("Unexpected evidence for a single Okta pilot move")
        if os.name == "posix" and not overlap:
            answers = (f"34\n7\nokta:Dev:Dev\nokta:Full:Dev\nnative-evidence/okta.json\n{pin}\n"
                       f"native.receipt.jsonl\n{receipt_pin}\nnative-evidence/okta.plan.json\n{plan_pin}\n"
                       f"native-evidence/policy.toml\nnative-evidence/before.csv\n-\nnative-evidence\n{observed_pin}\n")
            status, screen = terminal_confirmation(
                directory, [directory / binary, "app"], answers.encode("ascii"), b"Independent IdP observations",
                lambda _: f"native-evidence/idp.json\n{idp_pin}\n\n".encode("ascii"))
            if (status or b"expected two different seats" not in screen or b"Pilot Full -> Dev: recorded move" not in screen
                    or b"not certification" not in screen or b"@" in screen or b"00gDev" in screen):
                raise SystemExit("Guided pilot must recheck the original audit, Figma and Okta together")
    save("policy.toml", policy.replace("00gDev", "00gOther"))
    if run(*replay, expected=1):
        raise SystemExit("Replayed a policy with a changed destination group")

    # A separate one-user Entra preview on the same three-person Figma population.
    def guid(n):
        return f"{str(n) * 8}-0000-4000-8000-000000000000"

    save("policy.toml", policy.split("[okta]")[0] + f"""[entra]
tenant_id = "{guid(1)}"
service_principal_id = "{guid(2)}"
figma_tenant_id = "731"
groups = {{full="{guid(4)}", dev="{guid(6)}", collab="{guid(8)}", view="{guid(9)}"}}
""")
    source = dict(seat="Full", group_id=guid(4), role_id=guid(5))
    destination = dict(seat="Dev", group_id=guid(6), role_id=guid(7))
    move = dict(record=4, figma_user_id="3751",
                assignment=dict(entra_user_id=guid(3), source=source, destination=destination))
    scope = dict(provider="entra", tenant_id=guid(1), service_principal_id=guid(2), figma_tenant_id="731")
    snapshot = dict(scope, changes=[move], version=1, export_date=inputs["export_date"], created_at=at)
    preview = dict(scope, changes=[dict(move, confidence="High", reason=reason)])
    inputs["policy_sha256"] = "b36a7cd9b8f1b74dec0d31e9d656cb9a21474755b8741d155aac6a888273d8da"
    pin = save("entra.json", json.dumps(snapshot))
    plan_pin = save("entra.plan.json", json.dumps(dict(version=1, inputs=inputs, preview=preview),
                                                  sort_keys=True, indent=2))
    events[0].update(provider="entra", snapshot_sha256=pin, plan_sha256=plan_pin)
    receipt_pin = save_log(events)
    observed_pin = save("observations.json", json.dumps(dict(manifest, receipt_sha256=receipt_pin)))
    subject = dict(figma_user_id="3751", directory_user_id=guid(3), account_active=True, app_active=True,
                   dedicated=True, group_ids=[guid(6)])
    for role, code in [(7, 0), (5, 3)]:
        subject["grants"] = [dict(seat="Dev", group_id=guid(6), role_id=guid(role))]
        upstream = dict(version=1, provider="entra", directory=guid(1), application_id=guid(2),
                        figma_tenant_id="731", receipt_sha256=receipt_pin, observations_sha256=observed_pin,
                        observed_at="2026-01-31T12:00:02Z", subjects=[subject])
        idp_pin = save("idp.json", json.dumps(upstream))
        output = run("check-receipt", "--pilot", "entra:Full:Dev", *original,
                     "--snapshot", "native-evidence/entra.json", "--snapshot-sha256", pin,
                     "--receipt", "native.receipt.jsonl", "--receipt-sha256", receipt_pin,
                     "--plan", "native-evidence/entra.plan.json", "--plan-sha256", plan_pin,
                     "--observed", observed.name, "--observed-sha256", observed_pin,
                     "--idp-observed", "native-evidence/idp.json", "--idp-sha256", idp_pin, expected=code)
        report = json.loads(output)
        if (report["needs_review"] != (role != 7) or report["observations"]["selected"]["matched"] != 1
                or report["observations"]["idp"]["selected"]["differs"] != int(role != 7)
                or any(item in output for item in (guid(3), guid(role), "3751", "@", idp_pin))):
            raise SystemExit("Matching Entra membership and Figma seat must not hide an incorrect role")


def check_figma_continuity(directory, run, stamp):
    with (directory / "examples/people.sample.csv").open(encoding="utf-8", newline="") as sample:
        header = next(csv.reader(sample))
    with (directory / "design.csv").open("w", encoding="utf-8", newline="") as people:
        writer = csv.DictWriter(people, fieldnames=header)
        writer.writeheader()
        writer.writerow(dict(name="Casey Example", email="casey@example.com", role="member",
                             date_added="2020-01-01", seat_type="Full", paid_seat_date_assigned="2020-01-01",
                             scim_provisioned="true", last_seen_figma="2021-02-03", last_edit_figma="2021-02-03"))
    (directory / "design.toml").write_text("figma_plan='enterprise'\nactivity_org_id='12'\n", encoding="ascii")
    verified = directory / "verified.csv"
    roster = ("as_of,email,figma_user_id,email_verified,department,groups\n"
              f"{stamp},casey@example.com,42,true,Design,-\n")
    verified.write_text(roster, encoding="ascii")
    events = {"version": 1, "org_id": "12", "from": stamp, "through": stamp, "file_activity": [["42", stamp]]}
    activity = directory / "design-activity.json"
    activity.write_text(json.dumps(events), encoding="ascii")
    run("app", "add", "figma", "--name", "design", "--account", "123", "--config", "design.toml",
        "--csv", "design.csv", "--as-of", stamp, "--figma-directory", verified.name, "--figma-activity", activity.name)
    single = run("audit", "--app", "design", "--export", "design-summary.json")
    portfolio = run("audit", "--all")
    check = ("app", "check", "--all", "--json")
    capture = run(*check, "--show-figma-pin")
    pin = json.loads(capture)["figma_pin"]
    if (json.loads((directory / "design-summary.json").read_bytes())["reviews"] != 1
            or "proposals: 0 | reviews: 1" not in portfolio or "@" in single + portfolio + capture or not pin):
        raise SystemExit("Saved Figma file activity did not block the downgrade privately")
    guard = ("--expect-figma-pin", pin)
    settings = json.loads(run(*check, *guard, "--show-settings-pin"))
    if settings["version"] != 8 or not re.fullmatch("[0-9a-f]{64}", settings["settings_pin"]):
        raise SystemExit("Missing private portfolio settings pin")
    combined = (*guard, "--expect-settings-pin", settings["settings_pin"])
    events["file_activity"] = []
    activity.write_text(json.dumps(events), encoding="ascii")
    run(*check, *combined)
    if "proposals: 1 | reviews: 0" not in run("audit", "--all"):
        raise SystemExit("Expected a Figma proposal on dated, stale product evidence")
    policy = directory / "design.toml"
    original = policy.read_bytes()
    policy.write_bytes(original + b"\n[inactivity_days]\ndesign=120\n")
    changed = json.loads(run(*check, *combined, expected=3))
    refused = run("audit", "--all", "--scheduled", *combined, "--export", "drifted-settings.json", expected=1)
    if (changed["blocked_at"] != "settings" or changed["settings_pin"] is not None
            or refused or (directory / "drifted-settings.json").exists()):
        raise SystemExit("Changing only a Figma policy must block a settings-pinned schedule")
    policy.write_bytes(original)
    verified.write_text(roster.replace(",42,true", ",52,true"), encoding="ascii")
    changed = json.loads(run(*check, *guard, expected=3))
    refused = run("audit", "--all", "--scheduled", *guard, "--export", "drifted-figma.json", expected=1)
    if (changed["blocked_at"] != "figma_continuity" or changed["figma_pin"] is not None
            or refused or (directory / "drifted-figma.json").exists()):
        raise SystemExit("Replacing a Figma subject must block the scheduled report")
    (directory / "seatwise.d/design.toml").unlink()


def smoke_test(directory, binary, version):
    def run(*args, expected=0):
        result = subprocess.run(
            [directory / binary, *args], cwd=directory, encoding="utf-8", stdout=subprocess.PIPE
        )
        if result.returncode != expected:
            raise SystemExit(f"Expected exit {expected}, got {result.returncode} for {args}")
        return result.stdout

    for filename in ("THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"):
        if not (directory / filename).stat().st_size:
            raise SystemExit(f"Empty {filename} in candidate archive")
    if run("--version").strip() != f"seatwise {version}":
        raise SystemExit("Unexpected version in candidate archive")
    if os.name == "posix":
        check_first_workspace(directory, binary)
        check_figma_setup(directory, binary)
        check_mapped_pricing(directory, binary)
        check_first_inventory(directory, binary)
    check_native_receipt(directory, binary, run)
    pool = json.loads(run("app", "jetbrains-usage", "examples/jetbrains.sample.csv",
                          "--license", "All Products Pack", "--from", "2026-01-10",
                          "--through", "2026-01-10", "--json"))
    if pool["usage"] != {"sessions": 4, "open_sessions": 0, "allocations": 3,
                         "peak_concurrent": 2, "allocation_seconds": 16200, "peak_seconds": 1800}:
        raise SystemExit("Overlapping products must share their License Vault allocation")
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
    check_provider_schedule(directory, run, provider_inputs(directory))
    (directory / "seatwise.d/art.toml").unlink()
    (directory / "seatwise.d/desk.toml").unlink()
    check_connector(directory, run)
    inbox = directory / "check-inbox"
    inbox.mkdir()
    run("app", "add", "figma", "--name", "trial", "--config", "examples/seatwise.toml",
        "--inbox", inbox.name, "--scheduled-day", "today")
    run("app", "add", "outreach", "--name", "sales", "--account", "team-1", "--recommended",
        "--coverage-days", "120")
    setup = run("app", "list", "--json")
    plan = json.loads(setup)
    rows = plan["profiles"]
    if (plan["kind"] != "collection_plan" or plan["version"] != 1
            or rows["trial"]["inventory"] != "inbox" or rows["trial"]["formats"] != ["people"]
            or rows["sales"]["inventory"] is not None or rows["sales"]["api_signal"] != "last_sign_in"
            or any(value in setup for value in [inbox.name, "team-1", "seatwise.toml", "@"])):
        raise SystemExit("Unexpected collection choices or disclosure before the first delivery")
    calendar = run("app", "list", "--scheduled", "--json")
    dates = json.loads(calendar)
    current = dates["run_date"]
    prior = str(datetime.fromisoformat(current).date() - timedelta(days=1))
    sales = dates["profiles"]["sales"]["dates"]
    if (dates["kind"] != "collection_calendar" or dates["version"] != 1
            or list(dates["profiles"]["trial"]["dates"]) != [current]
            or sales[current]["api_signal"] != "last_sign_in" or sales[prior]["api_signal"] is not None
            or "outreach" not in sales[prior]["formats"]
            or any(value in calendar for value in [inbox.name, "team-1", "seatwise.toml", "@"])):
        raise SystemExit("Incorrect UTC collection options or identifying scheduled plan")
    restricted = json.loads(run("app", "list", "--scheduled", "--json", "--expect-date", prior, expected=3))
    if restricted["profiles"]["trial"]["dates"]:
        raise SystemExit("An exact date must not override a profile's scheduled day")
    (directory / "seatwise.d/sales.toml").unlink()
    check = ("app", "check", "--all", "--json")
    blocked = json.loads(run(*check, expected=3))
    if (blocked["ready"] or blocked["profiles"] != {"trial": "inbox_unavailable"}
            or blocked["scheduled_attention"] is not None):
        raise SystemExit("Missing delivery did not block the scheduled audit check")
    day = datetime.now(timezone.utc).date()
    stamp = str(day)
    delivery = inbox / f"people-{stamp}.csv"
    publish = ("app", "deliver", "trial", "--csv", sample[0], "--as-of", stamp)
    preview = json.loads(run(*publish, "--check-only", "--json"))
    if (preview.get("kind") != "inventory_delivery_check" or preview.get("version") != 1
            or preview.get("audited") != 12 or preview.get("as_of") != stamp
            or not re.fullmatch("[a-f0-9]{64}", preview["delivery_pin"])
            or "@" in str(preview) or inbox.name in str(preview) or any(inbox.iterdir())):
        raise SystemExit("Unexpected delivery preview, identifying output or early publication")
    run(*publish, "--expect-delivery-pin", "0" * 64, expected=1)
    if any(inbox.iterdir()):
        raise SystemExit("A delivery pin mismatch occupied the daily slot")
    delivered = run(*publish, "--expect-delivery-pin", preview["delivery_pin"])
    if (delivery.read_bytes() != (directory / sample[0]).read_bytes()
            or "@" in delivered or inbox.name in delivered):
        raise SystemExit("Unexpected delivered inventory or disclosure")
    wrong_day = str(day - timedelta(days=1))
    previous = inbox / f"people-{wrong_day}.csv"
    delivery.rename(previous)
    stale = json.loads(run(*check, expected=3))
    run("audit", "--app", "trial", "--scheduled", "--export", "missed.json", expected=1)
    if stale["profiles"] != {"trial": "invalid_date"} or (directory / "missed.json").exists():
        raise SystemExit("A missed daily refresh must not reuse yesterday's export")
    previous.rename(delivery)
    prior_inventory = directory / "previous-day.csv"
    prior_inventory.write_text(
        "email,license,assigned_on,protected,last_active\n"
        "lee@example.com,paid,2020-01-01,true,\n", encoding="ascii")
    run("app", "add", "custom", "--name", "meetings", "--csv", prior_inventory.name,
        "--as-of", wrong_day, "--scheduled-day", "yesterday")
    mixed = json.loads(run(*check))
    run("audit", "--all", "--scheduled", "--export", "mixed-days.json", expected=3)
    reports = json.loads((directory / "mixed-days.json").read_bytes())["reports"]
    if (mixed["profiles"] != {"trial": "attention", "meetings": "checked"}
            or reports["meetings"]["summary"]["as_of"] != wrong_day):
        raise SystemExit("Mixed-day scheduling must retain the previous day's inventory date")
    (directory / "seatwise.d/meetings.toml").unlink()
    prior_inventory.unlink()
    mismatch = json.loads(run(*check, "--expect-date", wrong_day, expected=3))
    run("audit", "--all", "--scheduled", "--expect-date", wrong_day,
        "--export", "wrong-day.json", expected=1)
    if (mismatch["profiles"] != {"trial": "invalid_date"}
            or (directory / "wrong-day.json").exists()):
        raise SystemExit("A mismatched delivery date must block the scheduled report")
    checked = run(*check, "--expect-date", stamp)
    result = json.loads(checked)
    if (not result["ready"] or not result["scheduled_attention"]
            or result["profiles"] != {"trial": "attention"} or "@" in checked or inbox.name in checked):
        raise SystemExit("Unexpected scheduled audit check or disclosure")
    run("audit", "--all", "--scheduled", "--export", "reference.json", expected=3)
    guard = ("--expect-scope", "reference.json", "--expect-date", stamp)
    if not json.loads(run(*check, *guard))["ready"]:
        raise SystemExit("Matching subscriptions and delivery should be ready")
    counts = (*guard, "--expect-counts")
    if json.loads(run(*check, *counts)).get("counts_match") is not True:
        raise SystemExit("Expected matching People counts")
    original = delivery.read_bytes()
    delivery.write_bytes(b"".join(original.splitlines(keepends=True)[:-1]))
    short = json.loads(run(*check, *counts, expected=3))
    run("audit", "--all", "--scheduled", *counts, "--export", "short.json", expected=1)
    if (short.get("counts_match") is not False or short["profiles"] != {"trial": "count_mismatch"}
            or (directory / "short.json").exists()):
        raise SystemExit("A truncated People inventory passed count checks")
    cut = directory / "cut.csv"
    delivery.rename(cut)
    population = ("--expect-counts-from", "reference.json")
    run("app", "deliver", "trial", "--csv", cut.name, "--as-of", stamp, *population, expected=1)
    checked = json.loads(run(*publish, *population, "--check-only", "--json"))
    run(*publish, "--expect-delivery-pin", checked["delivery_pin"], expected=1)
    if (checked.get("version") != 2 or checked.get("counts_checked") is not True
            or checked.get("roster_checked") is not False or any(inbox.iterdir())):
        raise SystemExit("Expected a count check without occupying the day")
    run(*publish, *population, "--expect-delivery-pin", checked["delivery_pin"])
    if delivery.read_bytes() != original:
        raise SystemExit("Unexpected inventory after correcting a truncated export")
    cut.unlink()
    run("app", "add", "custom", "--name", "unexpected")
    changed = json.loads(run(*check, *guard, expected=3))
    run("audit", "--all", "--scheduled", *guard, "--export", "drift.json", expected=1)
    if (changed["blocked_at"] != "scope" or changed["scope"] != {"missing": 0, "unexpected": 1}
            or (directory / "drift.json").exists()):
        raise SystemExit("An unexpected subscription must block the scheduled report")
    (directory / "seatwise.d/unexpected.toml").unlink()
    (directory / "seatwise.d/trial.toml").unlink()
    delivery.unlink()
    check_figma_continuity(directory, run, stamp)
    run("app", "add", "custom", "--name", "fresh", "--account", "demo-team", "--inbox", inbox.name)
    (directory / "fresh-roster.csv").write_text(
        "email,user_id,account,license,assigned_on,protected\nlee@example.com,u1,demo-team,seat,2020-01-01,false\n",
        encoding="ascii")
    (directory / "fresh-report.csv").write_text(
        "format,application,workspace,account,as_of,period,user_id,email,license,last_active\n"
        f"signals-v1,custom,fresh,demo-team,{stamp},120,u1,lee@example.com,seat,\n", encoding="ascii")
    join = ("app", "import", "fresh", "--format", "signals-v1", "--roster", "fresh-roster.csv",
            "--report", "fresh-report.csv", "--period", "120", "--as-of", stamp)
    expected_roster = roster_pin(run(*join, "--check-only", "--show-roster-pin"))
    run(*join, "--deliver", "--expect-roster-pin", "0" * 64, expected=1)
    if delivery.exists():
        raise SystemExit("Unreviewed collector assignments occupied a delivery slot")
    profile = directory / "seatwise.d/fresh.toml"
    settings = profile.read_text(encoding="utf-8")
    profile.write_text(f'scheduled_roster_sha256 = "{expected_roster}"\n' + settings, encoding="utf-8")
    joined = run(*join, "--deliver")
    if ("@" in joined or inbox.name in joined or not json.loads(run(*check, "--expect-date", stamp))["ready"]
            or b"signals-v1,custom,fresh," not in delivery.read_bytes()):
        raise SystemExit("Direct collector delivery failed scheduled pickup or disclosed private inputs")
    strict = ("--expect-date", stamp, "--require-ownership")
    missing = json.loads(run(*check, *strict, expected=3))
    refused = run("audit", "--all", "--scheduled", *strict, "--export", "missing.json", expected=1)
    if (missing.get("mapped_reconciled") is not False or missing["blocked_at"] != "ownership"
            or refused or (directory / "missing.json").exists()):
        raise SystemExit("Missing assignment evidence must prevent a guarded forecast")
    capture = json.loads(run(*check, "--show-mapped-pin"))
    pin = capture["mapped_pin"]
    if capture["version"] != 5 or pin != expected_roster:
        raise SystemExit("Scheduled assignments differ from the reviewed collector roster")
    roster_check = (*check, "--show-roster-pin", "fresh")
    captured = json.loads(run(*roster_check))
    if (captured["version"] != 9 or captured["roster_profile"] != "fresh"
            or captured["roster_pin"] != expected_roster):
        raise SystemExit("Scheduled roster capture differs from the direct import")
    pinned = ("--expect-mapped-pin", pin)
    run("audit", "--all", "--scheduled", *pinned, "--export", "matched.json", expected=3)
    delivery.write_bytes(delivery.read_bytes().replace(b",u1,", b",u2,"))
    changed = json.loads(run(*check, *pinned, expected=3))
    refused = run("audit", "--all", "--scheduled", *pinned, "--export", "substitution.json", expected=1)
    if (changed["blocked_at"] != "assignments" or changed["mapped_pin"] is not None
            or refused or (directory / "substitution.json").exists()
            or pin in (directory / "matched.json").read_text(encoding="utf-8")):
        raise SystemExit("Replacing a mapped ID must block reporting without disclosing a new pin")
    drift = json.loads(run(*roster_check, expected=3))
    run("audit", "--app", "fresh", "--scheduled", "--export", "saved-drift.json", expected=1)
    if (drift["profiles"]["fresh"] != "roster_mismatch" or drift["roster_pin"] is not None
            or (directory / "saved-drift.json").exists()):
        raise SystemExit("Saved roster guard allowed a changed assignment or returned a replacement pin")
    settings = settings.replace('owner = "manual"', 'owner = "okta"')
    profile.write_text('grants = { bound = "fresh-grants.csv" }\n' + settings, encoding="utf-8")
    path = directory / "fresh-grants.csv"
    grant = ("as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n"
             f"{stamp},custom,fresh,demo-team,u2,lee@example.com,seat,okta,group,demo-idp,group-one\n")
    path.write_text(grant, encoding="ascii")
    capture = json.loads(run(*check, "--show-ownership-pin"))
    pinned = ("--expect-ownership-pin", capture["ownership_pin"])
    run(*check, *pinned)
    path.write_text(grant.replace("group-one", "group-two"), encoding="ascii")
    changed = json.loads(run(*check, *pinned, expected=3))
    refused = run("audit", "--all", "--scheduled", *pinned, "--export", "rerouted.json", expected=1)
    if (changed["blocked_at"] != "grant_continuity" or changed["ownership_pin"] is not None
            or not changed["mapped_reconciled"] or refused or (directory / "rerouted.json").exists()):
        raise SystemExit("Replacing a grant must block reporting even when ownership reconciles")
    profile.write_text('grant_inbox = "grant-history"\n' + profile.read_text(encoding="utf-8"),
                       encoding="utf-8")
    old_grants = directory / "grant-history" / wrong_day / path.name
    new_grants = directory / "grant-history" / stamp / path.name
    old_grants.parent.mkdir(parents=True)
    new_grants.parent.mkdir()
    old_grants.write_text(grant.replace(stamp, wrong_day), encoding="ascii")
    roster = directory / "fresh-seats.csv"
    roster.write_bytes(delivery.read_bytes())
    delivery.rename(previous)
    previous.write_bytes(previous.read_bytes().replace(stamp.encode(), wrong_day.encode()))
    settings_pin = json.loads(run(*check, "--show-settings-pin"))["settings_pin"]
    publish = ("app", "deliver", "fresh", "--csv", roster.name, "--as-of", stamp)
    run(*publish, expected=1)
    if delivery.exists() or json.loads(run("app", "ownership", "fresh", "--json"))["as_of"] != wrong_day:
        raise SystemExit("Missing dated grants replaced or blocked the prior inventory")
    new_grants.write_text(grant, encoding="ascii")
    run(*check, "--expect-date", wrong_day, *pinned)
    reviewed = json.loads(run(*publish, "--check-only", "--show-roster-pin", "--json"))
    if reviewed["roster_pin"] == pin or not re.fullmatch("[a-f0-9]{64}", reviewed["roster_pin"]):
        raise SystemExit("Expected a different roster pin after the assignment changed")
    run(*publish, "--expect-roster-pin", pin, expected=1)
    if delivery.exists():
        raise SystemExit("A replaced user occupied the delivery slot")
    run(*publish, "--expect-roster-pin", reviewed["roster_pin"], "--expect-delivery-pin", reviewed["delivery_pin"])
    run(*check, *strict, "--expect-settings-pin", settings_pin, *pinned)
    if old_grants.read_text(encoding="ascii") != grant.replace(stamp, wrong_day):
        raise SystemExit("Delivery changed prior grant evidence")
    previous.unlink()
    profile.unlink()
    delivery.unlink()
    inbox.rmdir()
    shutil.copyfile(directory / "examples/custom.toml", directory / "seatwise.d/demo.toml")
    run("app", "add", "figma", "--config", "examples/seatwise.toml", "--csv",
        "examples/people.sample.csv", "--as-of", "2026-12-20")
    run("renewals", "--export", "deadlines.json")
    notices = json.loads((directory / "deadlines.json").read_bytes())
    if (notices["missing"] != ["figma"] or len(notices["notices"]) != 1
            or notices["notices"][0]["notice_deadline"] != "2027-11-02"):
        raise SystemExit("Unexpected renewal date coverage")
    settings = ["seatwise-renewal-notices-v1", 90, [
        ["demo", "custom", "sample", None, "team", None, None, ["2028-01-01", 60]],
        ["figma", "figma", "figma", None, "unknown", "examples/seatwise.toml", None, None],
    ]]
    pin = hashlib.sha256(json.dumps(settings, separators=(",", ":")).encode()).hexdigest()
    if pin not in run("renewals", "--show-notice-pin"):
        raise SystemExit("Expected the reviewed notice scope including the undated subscription")
    guard = ("renewals", "--scheduled", "--expect-notice-pin", pin)
    screen = run(*guard, "--export", "guarded.json", expected=3)
    checked = json.loads((directory / "guarded.json").read_bytes())
    if (checked["version"] != 3 or checked["notice_checked"] is not True
            or checked["notice_pin"] != pin or checked["missing"] != ["figma"]
            or pin in screen or "figma" in screen):
        raise SystemExit("Guarded renewals must retain missing terms without logging the pin or profile")
    demo = directory / "seatwise.d/demo.toml"
    original = demo.read_bytes()
    demo.write_bytes(original.replace(b"notice_days = 60", b"notice_days = 30"))
    if run(*guard, "--export", "notice-drift.json", expected=1) or (directory / "notice-drift.json").exists():
        raise SystemExit("Changed renewal terms must block the report before export")
    demo.write_bytes(original)
    run("renewals", "--export", "review.ics")
    calendar = (directory / "review.ics").read_bytes().replace(b"\r\n ", b"")
    if (calendar.count(b"BEGIN:VEVENT\r\n") != 2 or b"DTSTART;VALUE=DATE:20271102\r\n" not in calendar
            or b"SUMMARY:Notice deadline: demo\r\n" not in calendar or b"figma" in calendar):
        raise SystemExit("Unexpected private renewal calendar")
    stamps = [line[8:] for line in calendar.split(b"\r\n") if line.startswith(b"DTSTAMP:")]
    if len(stamps) != 2 or stamps[0] != stamps[1]:
        raise SystemExit("Missing or inconsistent calendar timestamp")
    datetime.strptime(stamps[0].decode("ascii"), "%Y%m%dT%H%M%SZ")
    portfolio = run("audit", "--all", "--export", "portfolio.json")
    data = (directory / "portfolio.json").read_text(encoding="utf-8")
    summary = json.loads(data)
    totals = summary["totals"]
    if (summary["version"] != 3 or totals["audited"] != 17 or totals["changes"] != 5
            or "@" in data or "@" in portfolio):
        raise SystemExit("Unexpected portfolio totals or detail level")
    if totals["currencies"]["USD"]["renewal_split"] != {
            "without_changes_cents": 27000, "from_changes_cents": 10800}:
        raise SystemExit("Existing spare capacity was attributed to proposed changes")
    prepaid = totals["currencies"]["USD"]["prepaid"]
    if prepaid != {"subscriptions": 1, "purchased": 7, "unused_now": 2, "reclaimable": 2,
                   "spares_used": 1, "reusable_after": 3, "additional_needed": 1}:
        raise SystemExit("Capacity from different tiers was netted together")
    run("app", "history", "portfolio.json", "--dashboard", "history.html")
    screen = run("audit", "--all", "--show", "follow-ups", "--export", "follow-ups.json",
                 "--report-details", "follow-ups")
    saved = (directory / "follow-ups.json").read_text(encoding="utf-8")
    follow = json.loads(saved)
    if (follow["totals"] != totals or "@" in screen + saved or "review_id" in saved
            or "2026-04-01" in screen + saved or "CSV column 6" not in screen
            or [r["record"] for r in follow["reports"]["demo"]["records"]] != [4]
            or [r["record"] for r in follow["reports"]["figma"]["records"]] != [5, 10, 11, 13]):
        raise SystemExit("Unexpected manual reviews, individual activity or changed portfolio totals")
    run("report", "--all", "--export", "overview.html")
    html = (directory / "overview.html").read_text(encoding="utf-8")
    if "example.com" in html or "USD -4.50" not in html or "default-src 'none'" not in html:
        raise SystemExit("Unexpected dashboard privacy or financial output")
    if html != (directory / "history.html").read_text(encoding="utf-8"):
        raise SystemExit("Dashboard and portfolio summary disagree")
    check_manual_bundle(directory, run)
    check_invoices(directory, run)
    check_agreement(directory, binary, run)
    # Finish whole-workspace pricing before the independent reader fixtures reuse accounts.
    check_peaks(directory, run)
    check_evidence(directory, binary, run)
    check_quantity_mix(directory, run, stamp)
    print(doctor, end="")
    print(output)


def write_archive(bundle, archive):
    """Package only the staged payload, without inheriting the builder's file metadata."""
    windows = archive.suffix == ".zip"
    binary = "seatwise.exe" if windows else "seatwise"
    installer = "install.cmd" if windows else "install.command"
    paths = sorted((*FILES, binary, installer, "BINARY.sha256", "REVISION",
                    "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"))
    if windows:
        with zipfile.ZipFile(archive, "x") as output:
            for path in paths:
                entry = zipfile.ZipInfo(f"{bundle.name}/{path}")
                entry.create_system = 3
                entry.external_attr = 0o100644 << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with (bundle / path).open("rb") as source, output.open(entry, "w") as dest:
                    shutil.copyfileobj(source, dest)
        return

    with (archive.open("xb") as raw,
          gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0, compresslevel=6) as compressed,
          tarfile.open(fileobj=compressed, mode="w") as output):
        for path in paths:
            entry = tarfile.TarInfo(f"{bundle.name}/{path}")
            entry.mode = 0o755 if path in (binary, installer) else 0o644
            with (bundle / path).open("rb") as source:
                entry.size = os.fstat(source.fileno()).st_size
                output.addfile(entry, source)


def check_homebrew(directory, archive, target, version, digest, binary_digest):
    """Run the formula against a copy of the verified native payload, not a release URL."""
    if sys.platform != "darwin":
        raise ValueError("The native Homebrew rehearsal requires macOS")
    script = Path(__file__).with_name("check_formula.rb").resolve()
    with TemporaryDirectory(prefix="seatwise formula ") as temp:
        root = Path(temp)
        package = (archive.resolve().as_uri(), digest, directory.name)
        (root / "seatwise.rb").write_text(homebrew_formula(version, {target: package}), encoding="utf-8")
        shutil.copytree(directory, root / "source")
        env = dict(PATH=os.environ["PATH"], HOME=temp, HOMEBREW_LOGS=str(root / "logs"),
                   HOMEBREW_NO_AUTO_UPDATE="1", HOMEBREW_NO_ANALYTICS="1", HOMEBREW_NO_INSTALL_FROM_API="1")
        subprocess.run(["brew", "ruby", "--", script, "native"], cwd=root, env=env,
                       stdin=subprocess.DEVNULL, check=True, timeout=90)
        check_file(root / "native/bin/seatwise", binary_digest)
        report = json.loads((root / "test home/sample.json").read_bytes())
        if {k: report[k] for k in SAMPLE_COUNTS} != SAMPLE_COUNTS:
            raise ValueError("Unexpected native Homebrew sample audit")
        print(f"Homebrew formula installed and tested {version} for {target} in a temporary directory")


def package(target, metadata, bin_dir, output, previous_source=None, *, smoke_only=False, test_homebrew=False):
    windows = os.name == "nt"
    binary = "seatwise.exe" if windows else "seatwise"
    installed = bin_dir / binary
    _, version = subprocess.check_output([installed, "--version"], text=True).split()
    revision = os.environ["GITHUB_SHA"]
    name, filename = archive_name(version, revision, target)
    output.mkdir()

    with TemporaryDirectory() as temp:
        bundle = Path(temp) / name
        for path in FILES:
            destination = bundle / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
        installer = "install.cmd" if windows else "install.command"
        shutil.copyfile(installer, bundle / installer)
        write_notices(bundle, metadata)
        shutil.copyfile(installed, bundle / binary)
        binary_digest = hashlib.sha256((bundle / binary).read_bytes()).hexdigest()
        (bundle / "BINARY.sha256").write_bytes(f"{binary_digest}  {binary}\n".encode("ascii"))
        (bundle / "REVISION").write_text(revision + "\n", encoding="ascii")
        archive = output / filename
        write_archive(bundle, archive)

    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    checksum = f"{digest}  {archive.name}\n"
    (output / f"{archive.name}.sha256").write_bytes(checksum.encode("ascii"))
    if smoke_only and not os.environ.get("GITHUB_ACTIONS"):
        sources = {key: Path(key).read_bytes() for key in SOURCES}
    else:
        sources = reviewed_files(revision)
    verify(output, revision, target, sources, digest)

    with TemporaryDirectory() as temp:
        shutil.unpack_archive(archive, temp)
        directory = Path(temp) / name
        if (directory / "REVISION").read_text(encoding="ascii").strip() != revision:
            raise SystemExit("Unexpected revision in archive")
        extracted = hashlib.sha256((directory / binary).read_bytes()).hexdigest()
        if (directory / "BINARY.sha256").read_bytes() != f"{extracted}  {binary}\n".encode("ascii"):
            raise SystemExit("Unexpected executable checksum in archive")
        if test_homebrew:
            check_homebrew(directory, archive, target, version, digest, binary_digest)
        smoke_test(directory, binary, version)
        with TemporaryDirectory(prefix="seatwise test ") as home:
            env = dict(os.environ, HOME=home, USERPROFILE=home, LOCALAPPDATA=home)
            command = ["cmd.exe", "/d", "/c", installer] if windows else [str(directory / installer)]
            subprocess.run(command, cwd=directory, env=env, stdin=subprocess.DEVNULL, check=True)
            installed = Path(home) / ("Seatwise" if windows else ".local") / "bin" / binary
            if installed.read_bytes() != (directory / binary).read_bytes():
                raise SystemExit("Installed binary differs from the release")
            reopened = subprocess.check_output(command, cwd=directory, env=env,
                                               stdin=subprocess.DEVNULL, encoding="utf-8")
            if ("Already installed" not in reopened or "Try the offline demo" in reopened
                    or (Path(home) / "Seatwise Workspace").exists()
                    or installed.read_bytes() != (directory / binary).read_bytes()):
                raise SystemExit("The launcher must recognize the same installation without prompting in CI")
            previous = installed.with_suffix(".previous")
            installed.rename(previous)
            subprocess.run(command, cwd=directory, env=env, stdin=subprocess.DEVNULL, check=True)
            if installed.read_bytes() != previous.read_bytes():
                raise SystemExit("Reinstall did not preserve the previous executable")
            report = subprocess.check_output(
                [installed, "audit", "--app", "demo", "--export", "reinstalled.json"],
                cwd=directory, env=env, encoding="utf-8"
            )
            if "proposals: 2 | reviews: 1 | keeps: 2" not in report or "@" in report:
                raise SystemExit("Reinstalled CLI could not audit an existing subscription")
        if previous_source is not None:
            previous = previous_source / "target/debug" / binary
            result = rehearse(directory, version, revision, binary_digest,
                              previous, hashlib.sha256(previous.read_bytes()).hexdigest(),
                              previous_source / "examples/people.sample.csv")
            print(json.dumps(result, sort_keys=True))

    print(checksum, end="")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target")
    parser.add_argument("--smoke-only", action="store_true", help="test a debug build without retaining an archive")
    parser.add_argument("--test-homebrew", action="store_true", help="run the Homebrew formula test on a native Mac")
    parser.add_argument("--upgrade-from", type=Path, help="trusted v0.2.0 source with a local debug build")
    args = parser.parse_args()
    if not args.smoke_only and args.upgrade_from is None:
        parser.error("retained candidates require --upgrade-from for upgrade and rollback checks")
    metadata = json.load(sys.stdin.buffer)
    if args.smoke_only:
        with TemporaryDirectory() as scratch:
            package(args.target, metadata, Path("target/debug"), Path(scratch) / "smoke",
                    args.upgrade_from, smoke_only=True, test_homebrew=args.test_homebrew)
    else:
        package(args.target, metadata, Path("target/install/bin"), Path("target/candidate"),
                args.upgrade_from, test_homebrew=args.test_homebrew)
