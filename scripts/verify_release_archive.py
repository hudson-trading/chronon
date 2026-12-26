#!/usr/bin/env python3
"""Verify one cargo-dist archive on its native build runner."""

from __future__ import annotations

import argparse
import hashlib
import re
import stat
import subprocess
import tarfile
import tempfile
from pathlib import Path, PurePosixPath

COMMANDS = ("chronon", "chronon-query")
REQUIRED_FILES = {"CHANGELOG.md", "LICENSE", "README.md", *COMMANDS}
GLIBC_VERSION = re.compile(r"GLIBC_(\d+(?:\.\d+)*)")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def version_tuple(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in version.split("."))


def command_output(*command: str | Path) -> str:
    return subprocess.check_output(command, text=True, stderr=subprocess.STDOUT).strip()


def verify_members(members: list[tarfile.TarInfo], root: PurePosixPath) -> None:
    files = set()
    for member in members:
        path = PurePosixPath(member.name)
        if path.is_absolute() or ".." in path.parts:
            raise SystemExit(f"unsafe archive member: {member.name}")
        if member.issym() or member.islnk():
            raise SystemExit(f"release archives may not contain links: {member.name}")
        if not member.isfile():
            continue
        if path.name in COMMANDS:
            if path.parent != root or path.name in files:
                raise SystemExit(
                    f"expected exactly one executable at {root / path.name}"
                )
            if not member.mode & stat.S_IXUSR:
                raise SystemExit(f"the packaged {path.name} binary is not executable")
        files.add(path.name)
    missing = REQUIRED_FILES - files
    if missing:
        raise SystemExit(f"{root}.tar.gz is missing: {sorted(missing)}")


def verify_linux_binary(binary: Path, archive_name: str, max_glibc: str | None) -> None:
    if "linux-musl" in archive_name:
        dynamic = command_output("readelf", "-d", binary)
        if "(NEEDED)" in dynamic:
            raise SystemExit(f"{binary.name} has dynamic dependencies:\n{dynamic}")
        program_headers = command_output("readelf", "-l", binary)
        if "INTERP" in program_headers:
            raise SystemExit(f"{binary.name} has a dynamic loader:\n{program_headers}")
    else:
        linkage = command_output("ldd", binary)
        if "not found" in linkage:
            raise SystemExit(
                f"{binary.name} has an unresolved Linux library:\n{linkage}"
            )
    if max_glibc:
        symbols = command_output("objdump", "-T", binary)
        required_versions = {
            version_tuple(match) for match in GLIBC_VERSION.findall(symbols)
        }
        if not required_versions:
            raise SystemExit(
                f"could not determine the glibc baseline for {binary.name}"
            )
        required = max(required_versions)
        maximum = version_tuple(max_glibc)
        if required > maximum:
            rendered = ".".join(str(part) for part in required)
            raise SystemExit(
                f"{binary.name} requires glibc {rendered}, newer than "
                f"the supported {max_glibc} baseline"
            )


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--max-glibc")
    arguments = parser.parse_args()

    checksum_path = arguments.archive.with_name(arguments.archive.name + ".sha256")
    expected_checksum = checksum_path.read_text().split()[0]
    actual_checksum = sha256(arguments.archive)
    if actual_checksum != expected_checksum:
        raise SystemExit(f"checksum mismatch for {arguments.archive.name}")

    with tarfile.open(arguments.archive, "r:gz") as archive:
        root = PurePosixPath(arguments.archive.name.removesuffix(".tar.gz"))
        members = archive.getmembers()
        verify_members(members, root)
        with tempfile.TemporaryDirectory() as temporary_directory:
            archive.extractall(temporary_directory, members=members, filter="data")
            for name in COMMANDS:
                binary = Path(temporary_directory, root, name)
                output = command_output(binary, "--version")
                if output != f"{name} {arguments.version}":
                    raise SystemExit(f"unexpected version output for {name}: {output}")
                if "linux" in arguments.archive.name:
                    verify_linux_binary(
                        binary, arguments.archive.name, arguments.max_glibc
                    )

    print(f"verified {arguments.archive.name} ({actual_checksum})")


if __name__ == "__main__":
    main()
