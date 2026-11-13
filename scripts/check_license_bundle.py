#!/usr/bin/env python3
"""Check license notices in the source tree, release archives, and wheels."""

from __future__ import annotations

import argparse
import hashlib
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def license_files() -> dict[str, bytes]:
    paths = [ROOT / "LICENSE", ROOT / "THIRD_PARTY_NOTICES.txt"]
    paths.extend(path for path in (ROOT / "LICENSES").rglob("*") if path.is_file())
    required = {
        "LICENSES/dependencies.txt",
        "LICENSES/CPython.txt",
        "LICENSES/Inferno.txt",
        "LICENSES/Rust-stdlib.html",
        "LICENSES/musl.txt",
        "LICENSES/upstream/Apache-2.0.txt",
    }
    result = {str(path.relative_to(ROOT)): path.read_bytes() for path in paths}
    missing = required - result.keys()
    if missing:
        raise SystemExit(f"missing license files: {sorted(missing)}")
    if any(not content.strip() for content in result.values()):
        raise SystemExit("empty license file")
    lock_hash = hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest()
    if (
        f"Cargo.lock SHA-256: {lock_hash}".encode()
        not in result["LICENSES/dependencies.txt"]
    ):
        raise SystemExit("dependency notices do not match Cargo.lock")
    return result


def verify_archive(path: Path) -> None:
    expected = license_files()
    if path.suffix == ".whl":
        with zipfile.ZipFile(path) as archive:
            roots = [
                name.removesuffix("LICENSE")
                for name in archive.namelist()
                if name.endswith(".dist-info/licenses/LICENSE")
            ]
            if len(roots) != 1:
                raise SystemExit("wheel must contain one .dist-info/licenses/LICENSE")
            for name, content in expected.items():
                member = roots[0] + name
                if (
                    archive.namelist().count(member) != 1
                    or archive.read(member) != content
                ):
                    raise SystemExit(f"missing or incorrect wheel license: {name}")
            metadata = archive.read(
                roots[0].removesuffix("licenses/") + "METADATA"
            ).decode()
            for name in expected:
                if f"License-File: {name}" not in metadata.splitlines():
                    raise SystemExit(f"missing License-File metadata: {name}")
    else:
        with tarfile.open(path, "r:gz") as archive:
            names = archive.getnames()
            roots = [
                name.removesuffix("LICENSE")
                for name in names
                if name.count("/") == 1 and name.endswith("/LICENSE")
            ]
            if len(roots) != 1:
                raise SystemExit("archive must contain one top-level LICENSE")
            for name, content in expected.items():
                member = roots[0] + name
                if names.count(member) != 1 or not archive.getmember(member).isfile():
                    raise SystemExit(f"missing archive license: {name}")
                with archive.extractfile(member) as stream:
                    if stream.read() != content:
                        raise SystemExit(f"incorrect archive license: {name}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path)
    args = parser.parse_args()
    if args.archive:
        verify_archive(args.archive)
    else:
        license_files()
    print("License bundle is complete")


if __name__ == "__main__":
    main()
