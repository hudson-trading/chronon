#!/usr/bin/env python3
"""Record the final disposition of every Rust comment block on main."""

from __future__ import annotations

import argparse
import csv
import json
import os
import subprocess
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import generate_rust_comment_ledger as comments
import rust_documentation_tsv


ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs/internals/rust-original-comment-ledger.tsv"
MANIFEST = ROOT / "docs/internals/rust-original-comment-ledger-manifest.json"
BASELINE = "6955477ae56b0b3722cbc054c9bb09d6066fe5dc"
FIELDS = [
    "original_block_id",
    "file",
    "original_start_line",
    "original_end_line",
    "original_start_offset",
    "original_end_offset",
    "original_token_count",
    "original_kind_family",
    "original_location",
    "original_context",
    "original_text_sha256",
    "current_block_id",
    "current_file",
    "current_start_line",
    "current_end_line",
    "current_start_offset",
    "current_end_offset",
    "current_token_count",
    "current_kind_family",
    "current_location",
    "current_context",
    "current_text_sha256",
    "mapping_kind",
    "merged_original_block_ids",
    "disposition",
    "review_state",
    "review_scope",
    "reason",
]
DISPOSITIONS = {"restored_exact", "retained_exact", "rewritten_with_evidence"}
MAPPING_KINDS = {"one-to-one", "merge"}


def blocks(rows: list[dict]) -> list[dict]:
    grouped: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        grouped[row["block_id"]].append(row)
    result = []
    for block_id, tokens in grouped.items():
        tokens.sort(key=lambda row: row["start_offset"])
        result.append(
            {
                "block_id": block_id,
                "file": tokens[0]["file"],
                "start_line": tokens[0]["start_line"],
                "end_line": tokens[-1]["end_line"],
                "start_offset": tokens[0]["block_start_offset"],
                "end_offset": tokens[0]["block_end_offset"],
                "token_count": tokens[0]["block_token_count"],
                "kind_family": tokens[0]["block_kind_family"],
                "location": tokens[0]["block_location"],
                "context": tokens[0]["block_context"],
                "text_sha256": tokens[0]["block_text_sha256"],
                "texts": [row["_text"] for row in tokens],
                "syntax_gap": tokens[0]["_syntax_gap"],
                "inline_flags": [row["_inline"] for row in tokens],
            }
        )
    return sorted(
        result, key=lambda row: (row["file"], row["start_offset"], row["end_offset"])
    )


def baseline_source(path: str) -> bytes:
    result = subprocess.run(
        ["git", "show", f"{BASELINE}:{path}"],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        detail = result.stderr.decode(errors="replace").strip()
        raise RuntimeError(f"cannot read {path} at {BASELINE}: {detail}")
    return result.stdout


def read_reviews(paths: list[Path]) -> dict[str, dict]:
    reviews = {}
    required = set(FIELDS) - {"review_state", "review_scope"}
    for path in paths:
        with path.open(newline="") as source:
            reader = csv.DictReader(source, delimiter="\t")
            try:
                rust_documentation_tsv.validate_header(
                    reader.fieldnames,
                    required,
                    optional={"review_state", "review_scope"},
                )
            except ValueError as error:
                raise RuntimeError(f"invalid review ledger {path}: {error}") from error
            for line, row in enumerate(reader, 2):
                try:
                    rust_documentation_tsv.validate_row(row, line)
                except ValueError as error:
                    raise RuntimeError(f"invalid review ledger {path}: {error}") from error
                key = row["original_block_id"]
                if key in reviews:
                    raise RuntimeError(f"duplicate review row: {key}")
                if row["disposition"] not in DISPOSITIONS:
                    raise RuntimeError(f"invalid disposition for {key}: {row['disposition']}")
                if row["mapping_kind"] not in MAPPING_KINDS:
                    raise RuntimeError(f"invalid mapping kind for {key}: {row['mapping_kind']}")
                if not row["reason"].strip():
                    raise RuntimeError(f"missing reason for {key}")
                reviews[key] = row
    return reviews


def is_contiguous_slice(expected: list[str], actual: list[str]) -> bool:
    if not expected:
        return True
    width = len(expected)
    return any(
        actual[index : index + width] == expected
        for index in range(len(actual) - width + 1)
    )


def exact_slice_candidates(original: dict, current: dict) -> list[int]:
    expected = original["texts"]
    actual = current["texts"]
    width = len(expected)
    text_matches = [
        index
        for index in range(len(actual) - width + 1)
        if actual[index : index + width] == expected
    ]
    if not text_matches:
        raise RuntimeError("exact comment text differs")
    if original["syntax_gap"] != current["syntax_gap"]:
        raise RuntimeError("exact comment moved to a different syntax gap")
    matches = [
        index
        for index in text_matches
        if current["inline_flags"][index : index + width]
        == original["inline_flags"]
    ]
    if not matches:
        raise RuntimeError("exact comment inline placement differs")
    return matches


def validate_exact_mapping(original: dict, current: dict) -> None:
    exact_slice_candidates(original, current)


def exact_slice_positions(
    rows: list[dict],
    originals_by_id: dict[str, dict],
    current_by_id: dict[str, dict],
) -> dict[str, int]:
    by_current: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        if row["disposition"] in {"restored_exact", "retained_exact"}:
            by_current[row["current_block_id"]].append(row)

    positions = {}
    for current_block_id, group in by_current.items():
        current = current_by_id[current_block_id]
        group.sort(key=lambda row: int(row["original_start_offset"]))
        candidates = [
            exact_slice_candidates(originals_by_id[row["original_block_id"]], current)
            for row in group
        ]
        solutions: list[list[int]] = []

        def assign(index: int, previous_end: int, selected: list[int]) -> None:
            if len(solutions) > 1:
                return
            if index == len(group):
                solutions.append(selected.copy())
                return
            width = originals_by_id[group[index]["original_block_id"]]["token_count"]
            for start in candidates[index]:
                if start < previous_end:
                    continue
                selected.append(start)
                assign(index + 1, start + width, selected)
                selected.pop()

        assign(0, 0, [])
        if not solutions:
            raise RuntimeError(
                f"exact comment slices are out of order in "
                f"{current['file']}:{current['start_line']}"
            )
        if len(solutions) > 1:
            raise RuntimeError(
                f"exact comment slice is ambiguous in "
                f"{current['file']}:{current['start_line']}"
            )
        for row, position in zip(group, solutions[0]):
            positions[row["original_block_id"]] = position
    return positions


def validate_exact_mapping_order(
    rows: list[dict],
    originals_by_id: dict[str, dict],
    current_by_id: dict[str, dict],
) -> None:
    slice_positions = exact_slice_positions(rows, originals_by_id, current_by_id)
    by_file: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        if row["disposition"] in {"restored_exact", "retained_exact"}:
            by_file[row["file"]].append(row)
    for path, file_rows in by_file.items():
        file_rows.sort(
            key=lambda row: (
                int(row["original_start_offset"]),
                int(row["original_end_offset"]),
            )
        )
        previous = (-1, -1)
        for row in file_rows:
            current = (
                int(row["current_start_offset"]),
                slice_positions[row["original_block_id"]],
            )
            if current < previous:
                raise RuntimeError(
                    f"exact comment order differs in {path}: "
                    f"original line {row['original_start_line']} maps backward"
                )
            previous = current


def original_identity(row: dict) -> tuple:
    return (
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


def block_identity(block: dict) -> tuple:
    return (
        block["block_id"],
        block["file"],
        block["start_line"],
        block["end_line"],
        block["start_offset"],
        block["end_offset"],
        block["token_count"],
        block["kind_family"],
        block["location"],
        block["context"],
        block["text_sha256"],
    )


def current_identity(row: dict) -> tuple:
    return (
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


def validate_mapping_groups(rows: list[dict]) -> None:
    by_current: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        by_current[row["current_block_id"]].append(row)
    for current_block_id, group in by_current.items():
        expected_members = ",".join(sorted(row["original_block_id"] for row in group))
        if len(group) == 1:
            if group[0]["mapping_kind"] != "one-to-one":
                raise RuntimeError(f"single mapping is not one-to-one: {current_block_id}")
            if group[0]["merged_original_block_ids"]:
                raise RuntimeError(f"one-to-one mapping names merge members: {current_block_id}")
            continue
        for row in group:
            if row["mapping_kind"] != "merge":
                raise RuntimeError(f"shared current block lacks merge marker: {current_block_id}")
            if row["merged_original_block_ids"] != expected_members:
                raise RuntimeError(f"merge member list differs: {current_block_id}")


def main() -> None:
    if comments.BASELINE != BASELINE:
        raise SystemExit("comment ledger and preservation baselines differ")
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "review_ledgers",
        nargs="+",
        type=Path,
        help="partition TSVs with one disposition per original block",
    )
    args = parser.parse_args()
    reviews = read_reviews(args.review_ledgers)
    try:
        sources = comments.rust_sources()
    except RuntimeError as error:
        raise SystemExit(str(error)) from error
    workers = min(32, max(1, os.cpu_count() or 1))

    with ThreadPoolExecutor(max_workers=workers) as executor:
        baseline_parsed = dict(
            executor.map(
                lambda path: comments.inventory_source(path, baseline_source(path)),
                sources,
            )
        )
        current_parsed = dict(executor.map(comments.inventory_file, sources.items()))

    original_blocks = blocks(
        [row for path in sources for row in baseline_parsed[path]]
    )
    current_blocks = blocks([row for path in sources for row in current_parsed[path]])
    originals_by_id = {block["block_id"]: block for block in original_blocks}
    current_by_id = {block["block_id"]: block for block in current_blocks}
    if len(originals_by_id) != len(original_blocks):
        raise SystemExit("baseline comment inventory has duplicate block IDs")
    if len(current_by_id) != len(current_blocks):
        raise SystemExit("current comment inventory has duplicate block IDs")
    if set(reviews) != set(originals_by_id):
        missing = sorted(set(originals_by_id) - set(reviews))
        extra = sorted(set(reviews) - set(originals_by_id))
        raise SystemExit(f"review coverage differs; missing={missing[:20]}, extra={extra[:20]}")

    rows = []
    for original in original_blocks:
        review = reviews[original["block_id"]]
        if original_identity(review) != block_identity(original):
            raise SystemExit(f"original block identity differs: {original['block_id']}")
        current = current_by_id.get(review["current_block_id"])
        if current is None:
            raise SystemExit(f"missing current block: {review['current_block_id']}")
        if current_identity(review) != block_identity(current):
            raise SystemExit(f"current block identity differs: {review['current_block_id']}")
        if current["file"] != original["file"]:
            raise SystemExit(f"comment mapping crosses files: {original['block_id']}")
        exact = review["disposition"] in {"restored_exact", "retained_exact"}
        if exact:
            try:
                validate_exact_mapping(original, current)
            except RuntimeError as error:
                raise SystemExit(
                    f"{error} at {original['file']}:{original['start_line']}"
                ) from error
        scope, _ = comments.review_scopes(original["file"])
        rows.append(
            {
                "original_block_id": original["block_id"],
                "file": original["file"],
                "original_start_line": original["start_line"],
                "original_end_line": original["end_line"],
                "original_start_offset": original["start_offset"],
                "original_end_offset": original["end_offset"],
                "original_token_count": original["token_count"],
                "original_kind_family": original["kind_family"],
                "original_location": original["location"],
                "original_context": original["context"],
                "original_text_sha256": original["text_sha256"],
                "current_block_id": current["block_id"],
                "current_file": current["file"],
                "current_start_line": current["start_line"],
                "current_end_line": current["end_line"],
                "current_start_offset": current["start_offset"],
                "current_end_offset": current["end_offset"],
                "current_token_count": current["token_count"],
                "current_kind_family": current["kind_family"],
                "current_location": current["location"],
                "current_context": current["context"],
                "current_text_sha256": current["text_sha256"],
                "mapping_kind": review["mapping_kind"],
                "merged_original_block_ids": review["merged_original_block_ids"],
                "disposition": review["disposition"],
                "review_state": "checked",
                "review_scope": scope,
                "reason": review["reason"].strip(),
            }
        )

    try:
        validate_mapping_groups(rows)
        validate_exact_mapping_order(rows, originals_by_id, current_by_id)
    except RuntimeError as error:
        raise SystemExit(str(error)) from error

    with LEDGER.open("w", newline="") as target:
        writer = csv.DictWriter(
            target, fieldnames=FIELDS, delimiter="\t", lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows(rows)

    baseline_hashes = {
        path: comments.sha256_bytes(baseline_source(path)) for path in sources
    }
    current_hashes = {
        path: comments.sha256_file(source) for path, source in sources.items()
    }
    manifest = {
        "schema_version": 2,
        "baseline_head": BASELINE,
        "source_file_count": len(sources),
        "original_comment_token_count": sum(
            len(baseline_parsed[path]) for path in sources
        ),
        "original_comment_block_count": len(original_blocks),
        "disposition_counts": dict(
            sorted(Counter(row["disposition"] for row in rows).items())
        ),
        "scope_counts": dict(sorted(Counter(row["review_scope"] for row in rows).items())),
        "baseline_files": baseline_hashes,
        "current_source_tree_sha256": comments.source_tree_hash(current_hashes),
        "ledger_sha256": comments.sha256_file(LEDGER),
    }
    MANIFEST.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    print(
        f"wrote dispositions for {len(original_blocks)} original comment blocks "
        f"({manifest['original_comment_token_count']} tokens)"
    )


if __name__ == "__main__":
    main()
