"""Synthetic package archives only. No package manager, network or signing identity."""

import hashlib
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import package_manifests as packages


class PackageDrafts(unittest.TestCase):
    revision = "abc12345" * 5
    version = "1.2.3"

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.output = self.root / "drafts"
        self.archives = {}
        self.headers = {
            packages.MAC_ARM: bytes.fromhex("cffaedfe0c000001"),
            packages.MAC_INTEL: bytes.fromhex("cffaedfe07000001"),
            packages.LINUX: b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00",
            packages.WINDOWS: b"MZ" + bytes(58) + b"\x40\0\0\0PE\0\0\x64\x86",
        }
        for target in self.headers:
            self.bundle(target)

    def bundle(self, target, revision=None, header=None, modified=False):
        windows = target == packages.WINDOWS
        name = f"seatwise-{self.version}-{self.revision[:12]}-{target}"
        folder = self.root / name
        for entry in (*packages.FILES, "install.cmd" if windows else "install.command",
                      "THIRD-PARTY-NOTICES.txt", "RUST-STD-NOTICES.html"):
            (folder / entry).parent.mkdir(parents=True, exist_ok=True)
            (folder / entry).write_bytes(b"fixture")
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
        packages.generate(self.root, self.version, self.revision, self.output)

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
