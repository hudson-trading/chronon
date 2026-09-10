#!/usr/bin/env python3
"""Regression tests for proof-ledger TSV schemas."""

from __future__ import annotations

import unittest

import rust_documentation_tsv


class TsvHeaderTests(unittest.TestCase):
    def test_exact_header_is_accepted(self) -> None:
        rust_documentation_tsv.validate_header(["id", "state"], {"id", "state"})

    def test_duplicate_column_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "duplicate TSV columns"):
            rust_documentation_tsv.validate_header(
                ["id", "state", "state"], {"id", "state"}
            )

    def test_unknown_column_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "unknown=\\['extra'\\]"):
            rust_documentation_tsv.validate_header(
                ["id", "state", "extra"], {"id", "state"}
            )

    def test_extra_row_column_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "row 2 has extra fields"):
            rust_documentation_tsv.validate_row(
                {"id": "one", "state": "checked", None: ["extra"]}, 2
            )


if __name__ == "__main__":
    unittest.main()
