"""Exercise missing notices and stale metadata at distribution boundaries."""

import hashlib
import io
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_license_bundle as bundle
from generate_licenses import render


class LicenseBundleTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)
        self.files = bundle.license_files()

    def wheel(self, files, *, metadata_files=None):
        path = self.directory / "chronon.whl"
        prefix = "chronon-0.16.0.dist-info/"
        if metadata_files is None:
            metadata_files = files
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr(
                prefix + "METADATA",
                "\n".join(f"License-File: {name}" for name in metadata_files),
            )
            for name, content in files.items():
                archive.writestr(prefix + "licenses/" + name, content)
        return path

    def archive(self, files):
        path = self.directory / "chronon.tar.gz"
        with tarfile.open(path, "w:gz") as archive:
            for name, content in files.items():
                member = tarfile.TarInfo("chronon/" + name)
                member.size = len(content)
                archive.addfile(member, io.BytesIO(content))
        return path

    def test_complete_wheel_and_source_archive(self):
        bundle.verify_archive(self.wheel(self.files))
        bundle.verify_archive(self.archive(self.files))

    def test_mit_only_distribution_is_rejected(self):
        for build in (self.wheel, self.archive):
            with self.subTest(format=build.__name__):
                with self.assertRaisesRegex(SystemExit, "missing"):
                    bundle.verify_archive(build({"LICENSE": self.files["LICENSE"]}))

    def test_license_file_without_wheel_metadata_is_rejected(self):
        with self.assertRaisesRegex(SystemExit, "License-File metadata"):
            bundle.verify_archive(self.wheel(self.files, metadata_files=["LICENSE"]))

    def test_truncated_notice_is_rejected(self):
        files = dict(self.files)
        files["LICENSES/dependencies.txt"] = b"incomplete notice"
        for build in (self.wheel, self.archive):
            with self.subTest(format=build.__name__):
                with self.assertRaisesRegex(SystemExit, "incorrect"):
                    bundle.verify_archive(build(files))

    def test_duplicate_license_is_rejected(self):
        path = self.archive(self.files)
        with tarfile.open(path, "r:gz") as archive:
            members = [
                (member.name, archive.extractfile(member).read())
                for member in archive.getmembers()
            ]
        with tarfile.open(path, "w:gz") as archive:
            for name, content in members + [members[0]]:
                member = tarfile.TarInfo(name)
                member.size = len(content)
                archive.addfile(member, io.BytesIO(content))
        with self.assertRaisesRegex(SystemExit, "one top-level LICENSE"):
            bundle.verify_archive(path)

    def test_dependency_update_requires_new_notices(self):
        (self.directory / "LICENSES/upstream").mkdir(parents=True)
        for name, content in self.files.items():
            path = self.directory / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        (self.directory / "Cargo.lock").write_text("changed dependency version")
        with patch.object(bundle, "ROOT", self.directory):
            with self.assertRaisesRegex(SystemExit, "do not match Cargo.lock"):
                bundle.license_files()

    def test_unknown_missing_license_needs_review(self):
        package = {
            "name": "new-dependency",
            "version": "1.0.0",
            "license": "MIT",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
        }
        data = {
            "licenses": [
                {
                    "id": "MIT",
                    "text": "template",
                    "source_path": None,
                    "used_by": [{"crate": package}],
                }
            ]
        }
        with self.assertRaisesRegex(SystemExit, "add a reviewed clarification"):
            render(data, {})

    def test_modified_clarification_is_rejected(self):
        package = {
            "name": "example",
            "version": "1.0.0",
            "license": "MIT",
            "source": "registry+https://github.com/rust-lang/crates.io-index",
        }
        data = {
            "licenses": [
                {
                    "id": "MIT",
                    "text": "template",
                    "source_path": None,
                    "used_by": [{"crate": package}],
                }
            ]
        }
        clarifications = {
            "example@1.0.0:MIT": {
                "declared": "MIT",
                "file": "LICENSE",
                "selected": "MIT",
                "sha256": hashlib.sha256(b"different text").hexdigest(),
            }
        }
        with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
            render(data, clarifications)


if __name__ == "__main__":
    unittest.main()
