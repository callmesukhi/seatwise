"""Synthetic archives and disposable test keys. No release downloads or publication."""

import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import unittest
import zipfile
from pathlib import Path, PureWindowsPath
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_install
import package_candidate as candidate
import package_manifests as packages
import release_checksums as release
import verify_archive as review
import verify_run
from verify_download import archive_name


class InstallationRehearsal(unittest.TestCase):
    def test_changed_format_is_refused_before_loading_the_workshop(self):
        with TemporaryDirectory() as temp, patch.object(check_install, "run") as run:
            workspace = Path(temp) / "workshop"
            run.return_value = '{"kind":"collector_formats","version":1,"formats":[]}'
            with self.assertRaisesRegex(ValueError, "contract changed: collector-formats"):
                check_install.check_connectors("seatwise", workspace, {}, "1.2.3", {})
            self.assertFalse(any(workspace.iterdir()))

    def test_both_pins_revision_sidecar_and_sample_are_required_before_running_anything(self):
        with TemporaryDirectory() as temp, patch.object(check_install, "run") as run:
            directory = Path(temp)
            candidate = directory / check_install.BINARY
            candidate.write_bytes(b"new")
            previous = directory / "previous"
            previous.write_bytes(b"old")
            sample = directory / "people.csv"
            sample.write_bytes(b"not the approved sample")
            pin = hashlib.sha256(candidate.read_bytes()).hexdigest()
            old_pin = hashlib.sha256(previous.read_bytes()).hexdigest()
            revision = "abcd" * 10
            (directory / "REVISION").write_text(revision + "\n", encoding="ascii")
            sidecar = directory / "BINARY.sha256"
            sidecar.write_bytes(f"{pin}  {candidate.name}\n".encode("ascii"))
            for current, old, sha, message in [
                (old_pin, old_pin, revision, "independently supplied"),
                (pin, pin, revision, "independently supplied"),
                (pin, old_pin, "0" * 40, "revision"),
                (pin, old_pin, revision, "synthetic People sample"),
            ]:
                with self.assertRaisesRegex(ValueError, message):
                    check_install.rehearse(directory, "1.0.0", sha, current, previous, old, sample)
            sidecar.write_bytes(b"stale")
            with self.assertRaisesRegex(ValueError, "checksum file"):
                check_install.rehearse(directory, "1.0.0", revision, pin, previous, old_pin, sample)
            sidecar.write_bytes(f"{pin}  {candidate.name}\n".encode("ascii"))
            examples = Path(__file__).resolve().parents[2] / "examples"
            sample = examples / "people.sample.csv"
            (directory / "examples").mkdir()
            for name in check_install.WORKSHOP:
                data = (examples / name).read_bytes().replace(b"\r\n", b"\n")
                (directory / "examples" / name).write_bytes(data.replace(b"\n", b"\r\n"))
            self.assertEqual(check_install.workshop_inputs(directory),
                             check_install.workshop_inputs(examples.parent))
            (directory / "docs").mkdir()
            guide = directory / "docs/applications.md"
            data = (examples.parent / "docs/applications.md").read_bytes().replace(b"\r\n", b"\n")
            guide.write_bytes(data.replace(b"\n", b"\r\n"))
            self.assertEqual(check_install.provider_inputs(directory),
                             check_install.provider_inputs(examples.parent))
            guide.write_bytes(data.replace(b"link-A", b"link-C"))
            with self.assertRaisesRegex(ValueError, "provider example contents"):
                check_install.rehearse(directory, "1.0.0", revision, pin, previous, old_pin, sample)
            fixture = directory / "examples/connector.grants.csv"
            fixture.write_bytes(fixture.read_bytes().replace(b"assignment-9", b"other-9"))
            with self.assertRaisesRegex(ValueError, "workshop contents"):
                check_install.rehearse(directory, "1.0.0", revision, pin, previous, old_pin, sample)
            fixture.unlink()
            with self.assertRaisesRegex(ValueError, "workshop file"):
                check_install.rehearse(directory, "1.0.0", revision, pin, previous, old_pin, sample)
            run.assert_not_called()


class PackageDrafts(unittest.TestCase):
    revision = "abc12345" * 5
    version = "1.2.3"

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "archives"
        self.evidence = Path(temp.name) / "evidence"
        self.evidence.mkdir()
        self.output = self.root / "drafts"
        self.winget = self.output / "manifests/c/callmesukhi/Seatwise" / self.version
        self.installer = self.winget / "callmesukhi.Seatwise.installer.yaml"
        self.archives = {}
        self.sources = {name: f"fixture {name}\n".encode() for name in review.SOURCES}
        self.sources["Cargo.toml"] = f'[package]\nversion = "{self.version}"\n'.encode()
        self.sources["src/apps.rs"] = b"pub const CATALOG_VERSION: u32 = 74;\n"
        self.headers = {
            packages.MAC_ARM: bytes.fromhex("cffaedfe0c000001"),
            packages.MAC_INTEL: bytes.fromhex("cffaedfe07000001"),
            packages.LINUX: b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00",
            packages.WINDOWS: b"MZ" + bytes(58) + b"\x40\0\0\0PE\0\0\x64\x86",
        }
        for target in self.headers:
            self.bundle(target)

    def bundle(self, target, revision=None, header=None, modified=False, replace=None):
        windows = target == packages.WINDOWS
        name = f"seatwise-{self.version}-{self.revision[:12]}-{target}"
        folder = self.root / name
        installer = "install.cmd" if windows else "install.command"
        for entry in (*review.FILES, installer,
                      "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"):
            (folder / entry).parent.mkdir(parents=True, exist_ok=True)
            data = self.sources.get(entry, b"fixture")
            if windows:
                data = data.replace(b"\n", b"\r\n")
            (folder / entry).write_bytes((replace or {}).get(entry, data))
        (folder / installer).chmod(0o755)
        (folder / "REVISION").write_text((revision or self.revision) + "\n", encoding="ascii")
        binary = folder / ("seatwise.exe" if windows else "seatwise")
        payload = (header or self.headers[target]) + bytes(8192)
        binary.write_bytes(payload + (b"changed" if modified else b""))
        checksum = hashlib.sha256(payload).hexdigest()
        (folder / "BINARY.sha256").write_bytes(f"{checksum}  {binary.name}\n".encode("ascii"))
        binary.chmod(0o755)
        # Windows cannot set POSIX executable bits on the staged Mac/Linux fixtures.
        path = self.root / (name + (".zip" if windows else ".tar.gz"))
        path.unlink(missing_ok=True)
        candidate.write_archive(folder, path)
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        self.archives[target] = path, digest
        Path(str(path) + ".sha256").write_bytes(f"{digest}  {path.name}\n".encode())

    def generate(self, signers=None):
        with patch.object(packages, "reviewed_files", return_value=self.sources):
            packages.generate(self.root, self.version, self.revision, self.output, signers)

    def run_inputs(self):
        repo = {"id": 27, "full_name": "callmesukhi/seatwise"}
        run = {
            "id": 42, "path": ".github/workflows/release-candidate.yml", "event": "workflow_dispatch",
            "run_attempt": 1, "head_branch": "main", "head_sha": self.revision,
            "repository": repo, "head_repository": repo, "status": "completed", "conclusion": "success",
        }
        records = []
        responses = {}
        for index, (target, (archive, _)) in enumerate(self.archives.items(), 1):
            wrapper = io.BytesIO()
            with zipfile.ZipFile(wrapper, "w") as outer:
                outer.write(archive, archive.name)
                outer.write(str(archive) + ".sha256", archive.name + ".sha256")
            data = wrapper.getvalue()
            responses[f"artifacts/{index}/zip"] = data
            records.append({
                "id": index, "name": f"seatwise-{target}", "expired": False, "size_in_bytes": len(data),
                "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
                "workflow_run": {"id": 42, "head_sha": self.revision, "head_branch": "main",
                                 "repository_id": 27, "head_repository_id": 27},
            })
        return run, records, responses

    def collect(self, run, records, responses):
        responses["runs/42"] = json.dumps(run)
        responses["runs/42/artifacts"] = json.dumps({"total_count": len(records), "artifacts": records})
        with patch.object(verify_run, "reviewed_files", return_value=self.sources), \
                patch.object(verify_run, "fetch", side_effect=responses.__getitem__):
            return verify_run.collect(42, self.revision, self.output)

    def test_candidate_download_binds_four_outer_zips_to_one_reviewed_run(self):
        run, records, responses = self.run_inputs()
        for change in [{"path": ".github/workflows/ci.yml"}, {"event": "pull_request"},
                       {"head_branch": "other"}, {"head_sha": "f" * 40}, {"run_attempt": 2},
                       {"conclusion": "failure"}, {"head_repository": {"id": 19}}]:
            with self.assertRaisesRegex(ValueError, "first-attempt"):
                self.collect(run | change, records, responses)
        last = records[-1]
        for change in [{"expired": True}, {"id": records[0]["id"]}, {"name": records[0]["name"]},
                       {"workflow_run": last["workflow_run"] | {"id": 43}},
                       {"digest": "sha256:" + "0" * 64}]:
            with self.assertRaises(ValueError):
                self.collect(run, [*records[:-1], last | change], responses)
        self.assertFalse(self.output.exists())
        receipt = self.collect(run, records[::-1], responses)
        self.assertEqual(len(list(self.output.iterdir())), 8)
        for target, (archive, digest) in self.archives.items():
            self.assertEqual(receipt["targets"][target]["archive_sha256"], digest)
            self.assertEqual((self.output / archive.name).read_bytes(), archive.read_bytes())
        with self.assertRaisesRegex(ValueError, "new output"):
            self.collect(run, records, responses)

    def test_matching_actions_digest_does_not_excuse_unexpected_files_or_invalid_payloads(self):
        run, records, responses = self.run_inputs()
        wrapper = io.BytesIO(responses["artifacts/4/zip"])
        with zipfile.ZipFile(wrapper, "a") as outer:
            outer.writestr("extra", b"unexpected")
        data = wrapper.getvalue()
        responses["artifacts/4/zip"] = data
        records[-1].update(size_in_bytes=len(data), digest="sha256:" + hashlib.sha256(data).hexdigest())
        with self.assertRaisesRegex(ValueError, "only the archive"):
            self.collect(run, records, responses)
        self.bundle(packages.WINDOWS, modified=True)
        with self.assertRaisesRegex(ValueError, "executable checksum"):
            self.collect(*self.run_inputs())
        self.assertFalse(self.output.exists())

    def test_repackaging_preserves_bytes_without_local_ownership_or_file_times(self):
        for target, (archive, _) in self.archives.items():
            root, _ = archive_name(self.version, self.revision, target)
            bundle = self.root / root
            (bundle / "unrelated.csv").write_text("not part of the release")
            first = self.evidence / archive.name
            candidate.write_archive(bundle, first)
            for path in bundle.rglob("*"):
                if path.is_file():
                    os.utime(path, (1600000000, 1600000000))
                    path.chmod(0o600)
            archive.unlink()
            candidate.write_archive(bundle, archive)
            self.assertEqual(archive.read_bytes(), first.read_bytes())
            digest = hashlib.sha256(first.read_bytes()).hexdigest()
            Path(str(archive) + ".sha256").write_bytes(f"{digest}  {archive.name}\n".encode())
            review.verify(self.root, self.revision, target, self.sources, digest)
            if target == packages.WINDOWS:
                with zipfile.ZipFile(archive) as output:
                    for entry in output.infolist():
                        self.assertEqual(entry.date_time, (1980, 1, 1, 0, 0, 0))
                        self.assertEqual(entry.external_attr >> 16, 0o100644)
            else:
                with tarfile.open(archive) as output:
                    for entry in output:
                        self.assertEqual((entry.uid, entry.gid, entry.uname, entry.gname, entry.mtime),
                                         (0, 0, "", "", 0))
                        executable = entry.name in (f"{root}/seatwise", f"{root}/install.command")
                        self.assertEqual(entry.mode, 0o755 if executable else 0o644)

    def rehearsals(self):
        pins = {}
        for target, (host, machine) in release.HOSTS.items():
            baseline = hashlib.sha256(f"previous {target}".encode()).hexdigest()
            pins[target] = {"archive_sha256": self.archives[target][1], "baseline_sha256": baseline}
            result = {
                "os": host, "machine": machine, "revision": self.revision, "candidate": self.version,
                "binary_sha256": hashlib.sha256(self.headers[target] + bytes(8192)).hexdigest(),
                "baseline": "0.2.0", "baseline_sha256": baseline, "kind": "installation_rehearsal",
                "version": 7, "audit": {"audited": 12, "changes": 3, "keeps": 5, "reviews": 4, "quarantined": 0},
                "protected_reports": {
                    "summary": "11d497a76aa2f799a1b29caf62397834e795e09c8a450cfa47bfadbc5d1ad83e",
                    "records": "8362f9a22bf0d309c603a8066c066c70010ef4a59f24b314847d1323204327d9",
                },
                "removal": {"fresh": True, "preserved_upgrade": True, "reinstalled": True},
                "provider_schedule": {
                    "ownership_pin": "108d576d9284960e63d2150d381028a4af82e8713ba752df657336947d518716",
                    "blocked": 2, "audited": 4, "reinstalled": True,
                },
                "connectors": {
                    "catalog_version": 74, "assignments": 4, "outputs": check_install.WORKSHOP_OUTPUTS,
                    "formats": {
                        "collector-formats": "68dde725fd28aa446433f04fd562bde2a5292ccee780fbbf2162c15d4f71f902",
                        "grant-formats": "cf55b810d37cbd332f6409a16c5dce66d64d702fa98e320b19f699396b37ee89",
                    },
                    "activity_reference": "e1492f40ee49393ca6a3288069d2198b4cd9afef584da7eb2852e4b5302bdab1",
                    "grants_reference": "c59a144b9b573a3e44821ca9b5ce247b662f628e51ebac09b346b1b4bffbc114",
                    "comparisons": {
                        "activity_match": "244c79c8d10244e49d6d33b9eb39ba836f9383016823e6aa992690b2ada3f1a5",
                        "activity_difference": "4c98c068ecdc608055485ba8a0cd228c26244302244c2ed8af0c2a2e522e77e8",
                        "grants_match": "b640dd46537a8d5517c9f6a3f9073dd0915d5a03c36912c8c53734c99e1fac0b",
                        "grants_difference": "3fd3a1c32f412334823cf62a37c51e3fc58f44e7c7409ae6cc0386c879d0d00a",
                    },
                    "changed_assignments": 1, "changed_authorities": 1, "substitutions_refused": 2,
                },
            }
            (self.evidence / f"{target}.json").write_text(json.dumps(result), encoding="ascii")
        (self.evidence / "pins.json").write_text(json.dumps(pins), encoding="ascii")

    def prepare(self):
        with patch.object(release, "reviewed_files", return_value=self.sources):
            release.prepare(self.root, self.revision, self.evidence)

    def test_release_checksums_require_independent_pins_and_matching_native_rehearsals(self):
        self.rehearsals()
        receipt = self.evidence / f"{packages.WINDOWS}.json"
        original = receipt.read_bytes()
        receipt.unlink()
        with self.assertRaisesRegex(ValueError, "one rehearsal"):
            self.prepare()
        receipt.write_bytes(original)
        extra = self.evidence / "other.json"
        extra.write_bytes(original)
        with self.assertRaisesRegex(ValueError, "one rehearsal"):
            self.prepare()
        extra.unlink()
        for key, value in [("baseline_sha256", "a" * 64), ("binary_sha256", "b" * 64),
                           ("revision", self.revision[:12] + "0" * 28), ("candidate", "1.2.4"),
                           ("machine", "arm64"), ("os", "darwin"), ("version", True), ("version", 6)]:
            result = json.loads(original)
            result[key] = value
            receipt.write_text(json.dumps(result), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        receipt.write_bytes(original.replace(b'"quarantined": 0', b'"quarantined": false'))
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            self.prepare()
        legacy = json.loads(original)
        legacy["connectors"].pop("formats")
        for version in [7, 6]:
            legacy["version"] = version
            receipt.write_text(json.dumps(legacy), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy = json.loads(original)
        for level in ("summary", "records"):
            changed = json.loads(original)
            changed["protected_reports"][level] = "a" * 64
            receipt.write_text(json.dumps(changed), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy.pop("protected_reports")
        for version in [7, 5]:
            legacy["version"] = version
            receipt.write_text(json.dumps(legacy), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy = json.loads(original)
        legacy["connectors"].pop("comparisons")
        for version in [7, 4]:
            legacy["version"] = version
            receipt.write_text(json.dumps(legacy), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy.pop("provider_schedule")
        for version in [4, 3]:
            legacy["version"] = version
            receipt.write_text(json.dumps(legacy), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy.pop("connectors")
        for version in [3, 2]:
            legacy["version"] = version
            receipt.write_text(json.dumps(legacy), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        legacy.pop("removal")
        legacy["version"] = 1
        receipt.write_text(json.dumps(legacy), encoding="ascii")
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            self.prepare()
        receipt.write_bytes(original.replace(b'"preserved_upgrade": true', b'"preserved_upgrade": false'))
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            self.prepare()
        receipt.write_bytes(original.replace(b'"version": 7', b'"version": 7,"version": 1'))
        with self.assertRaisesRegex(ValueError, "Duplicate field"):
            self.prepare()
        for key, value in [("ownership_pin", "a" * 64), ("blocked", 1), ("audited", 3), ("reinstalled", 1)]:
            result = json.loads(original)
            result["provider_schedule"][key] = value
            receipt.write_text(json.dumps(result), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        for key, value in [("changed_assignments", True), ("changed_authorities", 0),
                           ("substitutions_refused", 1), ("outputs", {}), ("catalog_version", 73),
                           ("activity_reference", "a" * 64), ("grants_reference", "b" * 64)]:
            result = json.loads(original)
            result["connectors"][key] = value
            receipt.write_text(json.dumps(result), encoding="ascii")
            with self.assertRaisesRegex(ValueError, "rehearsal"):
                self.prepare()
        result = json.loads(original)
        pins = result["connectors"]["comparisons"]
        pins["activity_difference"] = pins["activity_match"]
        receipt.write_text(json.dumps(result), encoding="ascii")
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            self.prepare()
        receipt.write_bytes(original)
        self.sources["src/apps.rs"] = b"pub const CATALOG_VERSION: u32 = 75;\n"
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            self.prepare()
        self.sources["src/apps.rs"] = b"pub const CATALOG_VERSION: u32 = 74;\n"
        self.bundle(packages.LINUX, header=self.headers[packages.LINUX] + b"rebuilt")
        with self.assertRaisesRegex(ValueError, "independently supplied"):
            self.prepare()
        self.sources["Cargo.toml"] = b'[package]\nversion = "1.0.0-dev"\n'
        with self.assertRaisesRegex(ValueError, "numeric"):
            self.prepare()
        self.assertFalse((self.root / "SHA256SUMS").exists())

    def test_signed_checksums_cover_exact_release_and_all_drafts(self):
        self.rehearsals()
        self.prepare()
        sums = self.root / "SHA256SUMS"
        original = sums.read_bytes()
        self.assertEqual(original.splitlines()[0], f"# Seatwise {self.revision}".encode())
        with self.assertRaises(FileExistsError):
            self.prepare()

        key = self.evidence / "fixture"
        signers = self.evidence / "allowed_signers"
        env = {k: v for k, v in os.environ.items() if k != "SSH_AUTH_SOCK"}
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", key],
                       stdin=subprocess.DEVNULL, env=env, check=True, timeout=15)
        public = key.with_suffix(".pub").read_bytes()
        signers.write_bytes(b"seatwise-release " + public)

        def sign(data, namespace="seatwise-release-v1"):
            signature = subprocess.run(["ssh-keygen", "-Y", "sign", "-f", key, "-n", namespace],
                                       input=data, env=env, check=True, capture_output=True, timeout=15)
            (self.root / "SHA256SUMS.sig").write_bytes(signature.stdout)
            sums.write_bytes(data)

        sign(original, "other")
        with self.assertRaisesRegex(ValueError, "signature"):
            self.generate(signers)
        for data in [original.replace(self.revision.encode(), (self.revision[:12] + "0" * 28).encode()),
                     original.replace(b"1.2.3", b"1.2.4"), original + original.splitlines(True)[1]]:
            sign(data)
            with self.assertRaisesRegex(ValueError, "Signed release|four publisher"):
                self.generate(signers)
        sign(original)
        signers.write_bytes(b"unrelated " + public)
        with self.assertRaisesRegex(ValueError, "signature"):
            self.generate(signers)
        signers.write_bytes(b"seatwise-release " + public)
        with self.assertRaisesRegex(ValueError, "outside the download"):
            self.generate(shutil.copy(signers, self.root / "untrusted"))
        sums.write_bytes(original + b"\n")
        with self.assertRaisesRegex(ValueError, "signature"):
            self.generate(signers)
        sums.write_bytes(original)
        target = packages.WINDOWS
        path = self.archives[target][0]
        saved = path.read_bytes()
        sidecar = Path(str(path) + ".sha256")
        saved_checksum = sidecar.read_bytes()
        self.bundle(target, header=self.headers[target] + b"replaced")
        with self.assertRaisesRegex(ValueError, "independently supplied"):
            self.generate(signers)
        self.assertFalse(self.output.exists())
        path.write_bytes(saved)
        sidecar.write_bytes(saved_checksum)
        self.generate(signers)
        self.assertIn(saved_checksum[:64].upper(), self.installer.read_bytes())

        # A user needs only one download, not the source checkout or the other targets.
        script = shutil.copy(Path(__file__).with_name("verify_download.py"), self.evidence)
        single = self.root / "single"
        single.mkdir()
        for file in [path, sidecar, sums, self.root / "SHA256SUMS.sig"]:
            shutil.copy(file, single)
        command = [sys.executable, "-I", "-B", script, single, target, self.version, self.revision,
                   "--allowed-signers", signers]
        result = subprocess.run(command, cwd=self.evidence, capture_output=True, check=True)
        self.assertIn(saved_checksum.strip(), result.stdout)
        (single / "SHA256SUMS.sig").unlink()
        refused = subprocess.run(command, cwd=self.evidence, capture_output=True)
        self.assertEqual((refused.returncode, refused.stdout), (2, b""))
        self.assertIn(b"SHA256SUMS.sig", refused.stderr)

    def test_recorded_digest_is_independent_of_the_download_and_its_sidecar(self):
        target = packages.LINUX
        path, pin = self.archives[target]
        filename, digest, _, binary = review.verify(self.root, self.revision, target, self.sources, pin.upper())
        self.assertEqual((filename, digest), (path.name, pin))
        self.assertEqual(binary, hashlib.sha256(self.headers[target] + bytes(8192)).hexdigest())
        self.bundle(target, header=self.headers[target] + b"new build")
        with self.assertRaisesRegex(ValueError, "independently supplied"):
            review.verify(self.root, self.revision, target, self.sources, pin)

    def test_matching_digests_cannot_excuse_changed_source_files_or_missing_notices(self):
        for target, name in [(packages.WINDOWS, "install.cmd"), (packages.MAC_ARM, "install.command"),
                             (packages.LINUX, "examples/custom.toml"), (packages.WINDOWS, "docs/install.md")]:
            self.bundle(target, replace={name: b"changed"})
            with self.assertRaisesRegex(ValueError, "differs from reviewed source"):
                self.generate()
            self.bundle(target)
        self.bundle(packages.LINUX, replace={"RUST-STD-NOTICES.html": b""})
        with self.assertRaisesRegex(ValueError, "Empty notice"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_draft_version_must_match_the_source_release(self):
        self.sources["Cargo.toml"] = b'[package]\nversion = "1.2.3-dev"\n'
        with self.assertRaisesRegex(ValueError, "reviewed Cargo.toml"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_drafts_pin_archive_urls_hashes_and_nested_executable(self):
        self.generate()
        formula = (self.output / "seatwise.rb").read_text()
        manifest = self.installer.read_text()
        for target, (path, digest) in self.archives.items():
            text = manifest if target == packages.WINDOWS else formula
            self.assertIn(f"/releases/download/v1.2.3/{path.name}", text)
            self.assertIn(digest, text.lower())
        self.assertIn(self.archives[packages.WINDOWS][0].stem + "\\seatwise.exe", manifest)
        with self.assertRaises(FileExistsError):
            self.generate()

    @unittest.skipUnless(shutil.which("ruby"), "requires Ruby's YAML parser")
    def test_winget_resolves_one_portable_command_inside_the_reviewed_zip(self):
        self.generate()
        version = self.winget / "callmesukhi.Seatwise.yaml"
        locale = self.winget / "callmesukhi.Seatwise.locale.en-US.yaml"
        self.assertEqual(set(self.winget.iterdir()), {version, locale, self.installer})
        parsed = subprocess.check_output([
            "ruby", "-ryaml", "-rjson", "-e",
            "puts JSON.generate(ARGV.map { |path| YAML.safe_load(File.read(path)) })",
            version, locale, self.installer,
        ], timeout=30)
        release, metadata, manifest = json.loads(parsed)
        for path, record, kind in [(version, release, "version"), (locale, metadata, "defaultLocale"),
                                   (self.installer, manifest, "installer")]:
            self.assertEqual(path.read_text().splitlines()[0],
                             f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.{kind}.{packages.WINGET_SCHEMA}.schema.json")
            self.assertEqual(record["PackageIdentifier"], "callmesukhi.Seatwise")
            self.assertEqual(record["PackageVersion"], self.version)
            self.assertEqual(record["ManifestType"], kind)
            self.assertEqual(record["ManifestVersion"], packages.WINGET_SCHEMA)
        self.assertEqual(release["DefaultLocale"], metadata["PackageLocale"])
        self.assertEqual(metadata["PackageLocale"], "en-US")
        self.assertEqual(metadata["LicenseUrl"], f"{packages.REPO}/blob/v{self.version}/LICENSE")
        archive, digest = self.archives[packages.WINDOWS]
        installer, = manifest["Installers"]
        self.assertEqual(installer["InstallerUrl"], f"{packages.REPO}/releases/download/v{self.version}/{archive.name}")
        self.assertEqual(installer["InstallerSha256"], digest.upper())
        self.assertEqual((installer["Architecture"], installer["InstallerType"],
                          installer["NestedInstallerType"]), ("x64", "zip", "portable"))
        nested, = installer["NestedInstallerFiles"]
        self.assertEqual(manifest["Commands"], ["seatwise"])
        self.assertEqual(nested["PortableCommandAlias"], "seatwise")
        executable = PureWindowsPath(nested["RelativeFilePath"])
        self.assertEqual(executable.parts, (archive.stem, "seatwise.exe"))
        with zipfile.ZipFile(archive) as payload:
            self.assertEqual(payload.read(executable.as_posix()), self.headers[packages.WINDOWS] + bytes(8192))

    @unittest.skipUnless(sys.platform == "win32", "requires Windows and WinGet")
    def test_winget_client_validates_the_manifest_directory(self):
        client = os.environ.get("SEATWISE_TEST_WINGET", "winget")
        version = subprocess.check_output([client, "--version"], text=True, timeout=30).strip()
        match = re.fullmatch(r"v(\d+)\.(\d+)\.\d+", version)
        self.assertIsNotNone(match, f"Unexpected WinGet version: {version}")
        self.assertGreaterEqual(tuple(map(int, match.groups())), (1, 28), "Use WinGet 1.28 or newer")
        print(f"Community manifest validator: WinGet {version}", flush=True)
        self.generate()
        self.validate_winget(client)

    @unittest.skipUnless(sys.platform == "win32", "requires Windows and WinGet")
    def test_winget_portable_fields_are_compatible_with_the_1_10_schema(self):
        # Exercise the same fields on older clients. Never ship this test-only draft.
        with patch.object(packages, "WINGET_SCHEMA", "1.10.0"):
            self.generate()
        self.validate_winget("winget")

    def validate_winget(self, client):
        subprocess.run([client, "validate", "--manifest", self.winget, "--disable-interactivity"],
                       stdin=subprocess.DEVNULL, check=True, timeout=60)

    @unittest.skipUnless(sys.platform == "darwin" and shutil.which("brew"), "requires Homebrew on macOS")
    def test_homebrew_selects_and_stages_the_correct_archive_for_each_platform(self):
        self.generate()
        env = dict(os.environ, HOMEBREW_NO_AUTO_UPDATE="1", HOMEBREW_NO_ANALYTICS="1",
                   HOMEBREW_NO_INSTALL_FROM_API="1")
        script = Path(__file__).with_name("check_formula.rb").resolve()
        output = subprocess.check_output(["brew", "ruby", script], cwd=self.output,
                                         env=env, timeout=90, text=True)
        selections = json.loads(output)
        for target, platform in [(packages.MAC_ARM, "macos-arm"), (packages.MAC_INTEL, "macos-intel"),
                                 (packages.LINUX, "linux-intel")]:
            path, digest = self.archives[target]
            self.assertEqual(selections[platform], {
                "name": "seatwise", "version": self.version,
                "url": f"{packages.REPO}/releases/download/v{self.version}/{path.name}",
                "sha256": digest, "dependencies": ["openssl@3"] if target == packages.LINUX else [],
            })
            staged = self.output / platform
            executable = staged / "bin/seatwise"
            self.assertTrue(os.access(executable, os.X_OK))
            self.assertEqual(executable.read_bytes(), self.headers[target] + bytes(8192))
            self.assertEqual((staged / "doc/REVISION").read_text().strip(), self.revision)
            for name in ("LICENSE", "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html", "BINARY.sha256"):
                self.assertGreater((staged / "doc" / name).stat().st_size, 0)
            for name in ("examples/people.sample.csv", "examples/seatwise.toml"):
                self.assertEqual((staged / "pkgshare" / name).read_bytes(), self.sources[name])

    def test_wrong_checksum_revision_architecture_or_development_build_has_no_output(self):
        with self.assertRaises(ValueError):
            packages.generate(self.root, "1.0.0-dev", self.revision, self.output)
        self.archives[packages.WINDOWS][0].write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.generate()
        self.bundle(packages.WINDOWS, revision=self.revision[:12] + "0" * 28)
        with self.assertRaisesRegex(ValueError, "revision"):
            self.generate()
        self.bundle(packages.MAC_ARM, header=self.headers[packages.MAC_INTEL])
        with self.assertRaisesRegex(ValueError, "executable"):
            self.generate()
        self.assertFalse(self.output.exists())

    def test_executable_must_match_the_inner_digest_even_when_archive_checksum_matches(self):
        for target in (packages.WINDOWS, packages.LINUX):
            self.bundle(target, modified=True)
            with self.assertRaisesRegex(ValueError, "executable checksum"):
                self.generate()
            self.assertFalse(self.output.exists())
            self.bundle(target)


if __name__ == "__main__":
    unittest.main()
