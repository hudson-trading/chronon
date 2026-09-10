#!/usr/bin/env python3
"""Check the disposition ledger for every Rust comment block on main."""

from __future__ import annotations

import csv
import json
import os
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import generate_rust_comment_ledger as comments
import generate_rust_comment_preservation_ledger as preservation
import rust_documentation_json
import rust_documentation_tsv


def fail(message: str) -> None:
    raise SystemExit(f"Rust comment preservation check failed: {message}")


def main() -> None:
    if comments.BASELINE != preservation.BASELINE:
        fail("comment ledger and preservation baselines differ")
    if not preservation.LEDGER.is_file() or not preservation.MANIFEST.is_file():
        fail("the preservation ledger or manifest is missing")
    try:
        manifest = rust_documentation_json.loads(preservation.MANIFEST.read_text())
    except (json.JSONDecodeError, rust_documentation_json.DuplicateKeyError) as error:
        fail(f"invalid manifest: {error}")
    if manifest.get("schema_version") != 2:
        fail("unsupported manifest schema")
    if manifest.get("baseline_head") != preservation.BASELINE:
        fail("baseline commit differs")
    if comments.sha256_file(preservation.LEDGER) != manifest.get("ledger_sha256"):
        fail("ledger digest differs")

    try:
        sources = comments.rust_sources()
    except RuntimeError as error:
        fail(str(error))
    if len(sources) != manifest.get("source_file_count"):
        fail("source-file count differs")
    workers = min(32, max(1, os.cpu_count() or 1))
    with ThreadPoolExecutor(max_workers=workers) as executor:
        baseline_parsed = dict(
            executor.map(
                lambda path: comments.inventory_source(
                    path, preservation.baseline_source(path)
                ),
                sources,
            )
        )
        current_parsed = dict(executor.map(comments.inventory_file, sources.items()))

    original_blocks = preservation.blocks(
        [row for path in sources for row in baseline_parsed[path]]
    )
    current_blocks = preservation.blocks(
        [row for path in sources for row in current_parsed[path]]
    )
    current_by_id = {block["block_id"]: block for block in current_blocks}
    if len(current_by_id) != len(current_blocks):
        fail("current comment inventory has duplicate block IDs")
    with preservation.LEDGER.open(newline="") as source:
        reader = csv.DictReader(source, delimiter="\t")
        try:
            rust_documentation_tsv.validate_header(
                reader.fieldnames, preservation.FIELDS
            )
        except ValueError as error:
            fail(f"invalid ledger schema: {error}")
        rows = []
        for line, row in enumerate(reader, 2):
            try:
                rust_documentation_tsv.validate_row(row, line)
            except ValueError as error:
                fail(f"invalid ledger row: {error}")
            rows.append(row)

    if len(rows) != len(original_blocks):
        fail(f"original block count differs: {len(rows)} != {len(original_blocks)}")
    if len({row["original_block_id"] for row in rows}) != len(rows):
        fail("original block IDs are not unique")
    for index, (row, original) in enumerate(zip(rows, original_blocks)):
        identity = (
            row["original_block_id"],
            row["file"],
            int(row["original_start_line"]),
            int(row["original_end_line"]),
            int(row["original_start_offset"]),
            int(row["original_end_offset"]),
            int(row["original_token_count"]),
            row["original_kind_family"],
            row["original_location"],
            row["original_context"],
            row["original_text_sha256"],
        )
        expected = (
            original["block_id"],
            original["file"],
            original["start_line"],
            original["end_line"],
            original["start_offset"],
            original["end_offset"],
            original["token_count"],
            original["kind_family"],
            original["location"],
            original["context"],
            original["text_sha256"],
        )
        if identity != expected:
            fail(f"original block {index} differs")
        if row["review_state"] != "checked":
            fail(f"unchecked original block: {row['original_block_id']}")
        expected_scope, _ = comments.review_scopes(row["file"])
        if row["review_scope"] != expected_scope:
            fail(f"review scope differs: {row['original_block_id']}")
        if row["disposition"] not in preservation.DISPOSITIONS:
            fail(f"invalid disposition: {row['original_block_id']}")
        if not row["reason"].strip():
            fail(f"missing disposition reason: {row['original_block_id']}")
        current = current_by_id.get(row["current_block_id"])
        if current is None:
            fail(f"missing current block: {row['current_block_id']}")
        current_identity = (
            current["block_id"],
            current["file"],
            current["start_line"],
            current["end_line"],
            current["start_offset"],
            current["end_offset"],
            current["token_count"],
            current["kind_family"],
            current["location"],
            current["context"],
            current["text_sha256"],
        )
        recorded_current = (
            row["current_block_id"],
            row["current_file"],
            int(row["current_start_line"]),
            int(row["current_end_line"]),
            int(row["current_start_offset"]),
            int(row["current_end_offset"]),
            int(row["current_token_count"]),
            row["current_kind_family"],
            row["current_location"],
            row["current_context"],
            row["current_text_sha256"],
        )
        if recorded_current != current_identity:
            fail(f"current block location differs: {row['original_block_id']}")
        if row["current_file"] != row["file"]:
            fail(f"comment mapping crosses files: {row['original_block_id']}")
        exact = row["disposition"] in {"restored_exact", "retained_exact"}
        if exact:
            try:
                preservation.validate_exact_mapping(original, current)
            except RuntimeError as error:
                fail(f"{error}: {row['original_block_id']}")

    try:
        preservation.validate_mapping_groups(rows)
        preservation.validate_exact_mapping_order(
            rows,
            {block["block_id"]: block for block in original_blocks},
            current_by_id,
        )
    except RuntimeError as error:
        fail(str(error))

    baseline_hashes = {
        path: comments.sha256_bytes(preservation.baseline_source(path))
        for path in sources
    }
    if baseline_hashes != manifest.get("baseline_files"):
        fail("baseline source hashes differ")
    current_hashes = {
        path: comments.sha256_file(source) for path, source in sources.items()
    }
    if comments.source_tree_hash(current_hashes) != manifest.get(
        "current_source_tree_sha256"
    ):
        fail("current Rust source tree changed after review")
    if sum(len(baseline_parsed[path]) for path in sources) != manifest.get(
        "original_comment_token_count"
    ):
        fail("original comment-token count differs")
    if len(original_blocks) != manifest.get("original_comment_block_count"):
        fail("original comment-block count differs")
    if dict(sorted(Counter(row["disposition"] for row in rows).items())) != manifest.get(
        "disposition_counts"
    ):
        fail("disposition counts differ")
    if dict(sorted(Counter(row["review_scope"] for row in rows).items())) != manifest.get(
        "scope_counts"
    ):
        fail("scope counts differ")

    print(
        f"checked all {len(original_blocks)} original Rust comment blocks "
        f"({manifest['original_comment_token_count']} tokens)"
    )


if __name__ == "__main__":
    main()
