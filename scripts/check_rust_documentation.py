#!/usr/bin/env python3
"""Run every checked Rust documentation ledger."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
CHECKS = (
    "test_rust_documentation_json.py",
    "test_rust_documentation_tsv.py",
    "test_rust_comment_preservation.py",
    "test_rust_documentation_ledger.py",
    "check_rust_code_tokens_unchanged.py",
    "check_rust_documentation_ledger.py",
    "check_rust_comment_ledger.py",
    "check_rust_comment_preservation.py",
)


def main() -> None:
    for script in CHECKS:
        result = subprocess.run(
            [sys.executable, str(ROOT / "scripts" / script)],
            cwd=ROOT,
            check=False,
        )
        if result.returncode != 0:
            raise SystemExit(result.returncode)


if __name__ == "__main__":
    main()
