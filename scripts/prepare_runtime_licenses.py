#!/usr/bin/env python3
"""Include the standard-library notices from the active Rust toolchain."""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    sysroot = Path(
        subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    )
    source = sysroot / "share/doc/rust/COPYRIGHT-library.html"
    if not source.is_file():
        raise SystemExit(
            "install rust-docs for the active Rust toolchain before packaging"
        )
    (ROOT / "LICENSES/Rust-stdlib.html").write_bytes(source.read_bytes())
    print("Copied the active Rust standard-library notices")


if __name__ == "__main__":
    main()
