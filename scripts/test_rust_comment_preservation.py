#!/usr/bin/env python3
"""Regression tests for exact Rust comment preservation mappings."""

from __future__ import annotations

import unittest

import generate_rust_comment_preservation_ledger as preservation


def block(
    texts: list[str],
    *,
    syntax_gap: int = 4,
    inline_flags: list[bool] | None = None,
) -> dict:
    return {
        "file": "sample.rs",
        "start_line": 1,
        "texts": texts,
        "token_count": len(texts),
        "syntax_gap": syntax_gap,
        "inline_flags": inline_flags or [False] * len(texts),
    }


def row(
    original_block_id: str,
    current_block_id: str,
    *,
    original_offset: int,
    current_offset: int,
) -> dict:
    return {
        "file": "sample.rs",
        "disposition": "restored_exact",
        "original_block_id": original_block_id,
        "current_block_id": current_block_id,
        "original_start_line": str(original_offset),
        "original_start_offset": str(original_offset),
        "original_end_offset": str(original_offset + 1),
        "current_start_offset": str(current_offset),
    }


class ExactMappingTests(unittest.TestCase):
    def test_interleaved_tokens_are_not_exact(self) -> None:
        original = block(["// first", "// second"])
        current = block(["// first", "// inserted", "// second"])

        with self.assertRaisesRegex(RuntimeError, "text differs"):
            preservation.validate_exact_mapping(original, current)

    def test_syntax_gap_must_stay_the_same(self) -> None:
        original = block(["// marker"], syntax_gap=4)
        current = block(["// marker"], syntax_gap=5)

        with self.assertRaisesRegex(RuntimeError, "syntax gap"):
            preservation.validate_exact_mapping(original, current)

    def test_inline_placement_must_stay_the_same(self) -> None:
        original = block(["// marker"], inline_flags=[True])
        current = block(["// marker"], inline_flags=[False])

        with self.assertRaisesRegex(RuntimeError, "inline placement"):
            preservation.validate_exact_mapping(original, current)

    def test_repeated_markers_cannot_swap_order(self) -> None:
        rows = [
            row("first", "current-first", original_offset=100, current_offset=300),
            row("second", "current-second", original_offset=200, current_offset=250),
        ]
        originals = {
            "first": block(["// marker"]),
            "second": block(["// marker"]),
        }
        current = {
            "current-first": block(["// marker"]),
            "current-second": block(["// marker"]),
        }

        with self.assertRaisesRegex(RuntimeError, "maps backward"):
            preservation.validate_exact_mapping_order(rows, originals, current)

    def test_merged_slices_must_keep_original_order(self) -> None:
        rows = [
            row("first", "merged", original_offset=100, current_offset=300),
            row("second", "merged", original_offset=200, current_offset=300),
        ]
        originals = {
            "first": block(["// first"]),
            "second": block(["// second"]),
        }
        current = {"merged": block(["// second", "// first"])}

        with self.assertRaisesRegex(RuntimeError, "out of order"):
            preservation.validate_exact_mapping_order(rows, originals, current)

    def test_ambiguous_slice_is_rejected(self) -> None:
        rows = [row("marker", "merged", original_offset=100, current_offset=300)]
        originals = {"marker": block(["// marker"])}
        current = {"merged": block(["// marker", "// marker"])}

        with self.assertRaisesRegex(RuntimeError, "ambiguous"):
            preservation.validate_exact_mapping_order(rows, originals, current)


if __name__ == "__main__":
    unittest.main()
