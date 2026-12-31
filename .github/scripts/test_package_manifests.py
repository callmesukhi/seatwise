"""Synthetic package archives only. No package manager, network or signing identity."""

import hashlib
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import check_install
import package_manifests as packages
import verify_archive as review


class InstallationRehearsal(unittest.TestCase):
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
            run.assert_not_called()


class PackageDrafts(unittest.TestCase):
    revision = "abc12345" * 5
    version = "1.2.3"

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.output = self.root / "drafts"
        self.archives = {}
        self.sources = {name: f"fixture {name}\n".encode() for name in review.SOURCES}
        self.sources["Cargo.toml"] = f'[package]\nversion = "{self.version}"\n'.encode()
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
        path = Path(shutil.make_archive(str(folder), "zip" if windows else "gztar", self.root, name))
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        self.archives[target] = path, digest
        Path(str(path) + ".sha256").write_bytes(f"{digest}  {path.name}\n".encode())

    def generate(self):
        with patch.object(packages, "reviewed_files", return_value=self.sources):
            packages.generate(self.root, self.version, self.revision, self.output)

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
        manifest = (self.output / "callmesukhi.Seatwise.yaml").read_text()
        for target, (path, digest) in self.archives.items():
            text = manifest if target == packages.WINDOWS else formula
            self.assertIn(f"/releases/download/v1.2.3/{path.name}", text)
            self.assertIn(digest, text.lower())
        self.assertIn(self.archives[packages.WINDOWS][0].stem + "\\seatwise.exe", manifest)
        with self.assertRaises(FileExistsError):
            self.generate()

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
