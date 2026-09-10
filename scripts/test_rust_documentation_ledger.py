#!/usr/bin/env python3
"""Regression tests for the Rust symbol-ledger manifest."""

from __future__ import annotations

import unittest

import check_rust_documentation_ledger as ledger
import refresh_rust_documentation_ledger as refresh


class ManifestTests(unittest.TestCase):
    def manifest(self, review_state: str) -> dict:
        return {
            "schema_version": 3,
            "baseline_head": ledger.BASELINE,
            "function_review_state": review_state,
        }

    def test_checked_function_reviews_are_accepted(self) -> None:
        ledger.validate_manifest(self.manifest("checked"))

    def test_pending_function_reviews_are_rejected(self) -> None:
        with self.assertRaisesRegex(SystemExit, "not marked checked"):
            ledger.validate_manifest(self.manifest("pending"))


class RefreshInputTests(unittest.TestCase):
    def manifest(self, ledger_digest: str) -> dict:
        file_hash = "1" * 64
        manifest = {
            "baseline_head": ledger.BASELINE,
            "enum_count": 0,
            "external_item_macros": [],
            "field_count": 0,
            "files": {
                "sample.rs": {
                    "macro_rows": 0,
                    "review_state": "checked",
                    "rows": 0,
                    "sha256": file_hash,
                    "syntax_rows": 0,
                }
            },
            "function_count": 0,
            "function_review_state": "checked",
            "kind_counts": {},
            "ledger_sha256": ledger_digest,
            "macro_generated_count": 0,
            "macro_rules_coverage": [],
            "row_count": 0,
            "schema_version": 3,
            "source_file_count": 1,
            "source_tree_sha256": ledger.source_tree_hash({"sample.rs": file_hash}),
            "syntax_row_count": 0,
        }
        return manifest

    def test_refresh_rejects_a_stale_ledger_digest(self) -> None:
        manifest = self.manifest("a" * 64)
        with self.assertRaisesRegex(RuntimeError, "ledger digest"):
            refresh.validate_input_manifest(
                manifest,
                ledger_sha256="b" * 64,
                source_paths={"sample.rs"},
            )

    def test_refresh_rejects_pending_reviews(self) -> None:
        manifest = self.manifest("a" * 64)
        manifest["function_review_state"] = "pending"
        with self.assertRaisesRegex(RuntimeError, "not checked"):
            refresh.validate_input_manifest(
                manifest,
                ledger_sha256="a" * 64,
                source_paths={"sample.rs"},
            )

    def test_refresh_rejects_a_stale_source_tree_digest(self) -> None:
        manifest = self.manifest("a" * 64)
        manifest["source_tree_sha256"] = "b" * 64
        with self.assertRaisesRegex(RuntimeError, "source-tree digest"):
            refresh.validate_input_manifest(
                manifest,
                ledger_sha256="a" * 64,
                source_paths={"sample.rs"},
            )


if __name__ == "__main__":
    unittest.main()
