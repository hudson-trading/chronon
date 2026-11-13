#!/usr/bin/env python3
"""Collect dependency notices from the locked source packages with cargo-about."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ABOUT_VERSION = "0.9.3"
# These native sources have terms beyond their Rust wrapper's license field.
NATIVE_LICENSES = {
    "zstd-sys": ["LICENSE.BSD-3-Clause", "zstd/LICENSE"],
    "libmimalloc-sys": ["c_src/mimalloc/v2/LICENSE", "c_src/mimalloc/v3/LICENSE"],
    "ring": [
        "LICENSE",
        "LICENSE-BoringSSL",
        "LICENSE-other-bits",
        "third_party/fiat/LICENSE",
        "src/polyfill/once_cell/LICENSE-MIT",
    ],
}


def source_url(package: dict) -> str:
    source = package["source"]
    if source.startswith("registry+"):
        name, version = package["name"], package["version"]
        return f"https://static.crates.io/crates/{name}/{name}-{version}.crate"
    if source.startswith("git+"):
        repository, revision = source.removeprefix("git+").rsplit("#", 1)
        return f"{repository.split('?')[0]}/archive/{revision}.tar.gz"
    raise SystemExit(f"unsupported dependency source: {source}")


def render(data: dict, clarifications: dict) -> str:
    packages = {}
    selected = defaultdict(set)
    sections = defaultdict(set)
    used_clarifications = set()
    for block in data["licenses"]:
        for usage in block["used_by"]:
            package = usage["crate"]
            if not package["source"]:
                continue
            identity = f"{package['name']} {package['version']}"
            packages[identity] = package
            license_id, text = block["id"], block["text"]
            provenance = "License text from the locked source package."
            if not block["source_path"]:
                key = f"{package['name']}@{package['version']}:{license_id}"
                clarification = clarifications.get(key)
                if clarification is None:
                    raise SystemExit(
                        f"missing license text: {key}; add a reviewed clarification"
                    )
                if clarification["declared"] != package["license"]:
                    raise SystemExit(f"license declaration changed: {key}")
                content = (ROOT / clarification["file"]).read_bytes()
                if hashlib.sha256(content).hexdigest() != clarification["sha256"]:
                    raise SystemExit(f"license text checksum mismatch: {key}")
                text = content.decode("utf-8")
                license_id = clarification["selected"]
                provenance = "License source: " + clarification["source"]
                used_clarifications.add(key)
            selected[identity].add(license_id)
            sections[(license_id, text.strip(), provenance)].add(identity)

    unused = set(clarifications) - used_clarifications
    if unused:
        raise SystemExit(f"remove obsolete license clarifications: {sorted(unused)}")

    lock_hash = hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest()
    output = [
        "Dependency licenses",
        "===================",
        "",
        f"Cargo.lock SHA-256: {lock_hash}",
        f"Generator: cargo-about {ABOUT_VERSION}; scripts/generate_licenses.py",
        "",
        "This inventory covers the workspace with all features for the release targets.",
        "It includes build dependencies. Individual binaries can contain fewer packages.",
        "Each dependency retains its own license. Source links identify exact versions.",
        "The sections below include additional license texts when a package omits them.",
        "",
        "Package inventory",
        "-----------------",
        "",
    ]
    for identity, package in sorted(packages.items()):
        if selected[identity] & {"CDDL-1.0", "MPL-2.0"}:
            url = source_url(package)
            for notice in ("THIRD_PARTY_NOTICES.txt", "docs/licenses.md"):
                if url not in (ROOT / notice).read_text():
                    raise SystemExit(
                        f"update source-access instructions in {notice}: {identity}"
                    )
        if package["name"] == "inferno":
            original = Path(package["manifest_path"]).parent / "LICENSE"
            if original.read_bytes() != (ROOT / "LICENSES/Inferno.txt").read_bytes():
                raise SystemExit(
                    "update LICENSES/Inferno.txt from the locked Inferno source"
                )
        output.extend(
            [
                identity,
                f"Declared license: {package['license']}",
                f"Included license terms: {' AND '.join(sorted(selected[identity]))}",
                f"Source: {source_url(package)}",
                "",
            ]
        )
    for (license_id, text, provenance), names in sorted(sections.items()):
        output.extend(
            [
                "=" * 72,
                license_id,
                "Packages: " + ", ".join(sorted(names)),
                provenance,
                "",
                text,
                "",
            ]
        )
    for identity, package in sorted(packages.items()):
        for relative in NATIVE_LICENSES.get(package["name"], []):
            path = Path(package["manifest_path"]).parent / relative
            output.extend(
                [
                    "=" * 72,
                    f"Bundled native code: {identity} / {relative}",
                    f"Source: {source_url(package)}",
                    "",
                    path.read_text().strip(),
                    "",
                ]
            )
    return "\n".join(output)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    version = subprocess.check_output(["cargo-about", "--version"], text=True).strip()
    if version != f"cargo-about {ABOUT_VERSION}":
        raise SystemExit(f"install cargo-about {ABOUT_VERSION}; found {version}")
    # Fetch first. The license scan itself needs no network or upstream API access.
    subprocess.run(["cargo", "fetch", "--locked"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as temporary:
        output = Path(temporary) / "licenses.json"
        subprocess.run(
            [
                "cargo-about",
                "generate",
                "--locked",
                "--offline",
                "--workspace",
                "--all-features",
                "--fail",
                "--format",
                "json",
                "-o",
                str(output),
            ],
            cwd=ROOT,
            check=True,
        )
        data = json.loads(output.read_text())
    clarifications = json.loads(
        (ROOT / "scripts/license_clarifications.json").read_text()
    )
    rendered = render(data, clarifications)
    path = ROOT / "LICENSES/dependencies.txt"
    if args.check:
        if not path.exists() or path.read_bytes() != rendered.encode("utf-8"):
            raise SystemExit(
                "dependency notices are stale; run python3 scripts/generate_licenses.py"
            )
    else:
        path.write_bytes(rendered.encode("utf-8"))
    print(f"{'Checked' if args.check else 'Updated'} {path.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
