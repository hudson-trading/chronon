#!/usr/bin/env python3
"""Refresh source positions after a comment-only Rust edit."""

from __future__ import annotations

import argparse
import csv
import difflib
import hashlib
import json
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import check_rust_documentation_ledger as ledger_check
import rust_documentation_json
import rust_documentation_tsv


ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs/internals/rust-symbol-ledger.tsv"
MANIFEST = ROOT / "docs/internals/rust-symbol-ledger-manifest.json"
FUNCTION_REVIEW_FIELDS = {
    "row_id",
    "file",
    "kind",
    "qualified_name",
    "source_fingerprint",
    "body_fingerprint",
    "body_decision",
    "cross_scope",
    "note",
}
ADDED_LEDGER_FIELDS = [
    "owner_fingerprint",
    "signature_fingerprint",
    "body_fingerprint",
    "body_review_note",
    "cross_scope",
]
MANIFEST_FIELDS = {
    "baseline_head",
    "enum_count",
    "external_item_macros",
    "field_count",
    "files",
    "function_count",
    "function_review_state",
    "kind_counts",
    "ledger_sha256",
    "macro_generated_count",
    "macro_rules_coverage",
    "row_count",
    "schema_version",
    "source_file_count",
    "source_tree_sha256",
    "syntax_row_count",
}
FILE_MANIFEST_FIELDS = {
    "macro_rows",
    "review_state",
    "rows",
    "sha256",
    "syntax_rows",
}


def mapped_lines(old: Path, new: Path) -> list[int]:
    old_lines = old.read_bytes().splitlines(keepends=True)
    new_lines = new.read_bytes().splitlines(keepends=True)
    mapping = [0] * (len(old_lines) + 1)
    matcher = difflib.SequenceMatcher(a=old_lines, b=new_lines, autojunk=False)
    for tag, old_start, old_end, new_start, new_end in matcher.get_opcodes():
        if tag == "equal":
            for offset in range(old_end - old_start):
                mapping[old_start + offset + 1] = new_start + offset + 1
            continue
        new_count = new_end - new_start
        fallback = min(new_start + 1, max(1, len(new_lines)))
        for offset in range(old_end - old_start):
            mapping[old_start + offset + 1] = (
                new_start + min(offset, new_count - 1) + 1 if new_count else fallback
            )
    if any(line == 0 for line in mapping[1:]):
        raise RuntimeError(f"could not map every line in {old}")
    return mapping


def source_link(value: str) -> tuple[str, int]:
    path, separator, line = value.rpartition(":")
    if not separator or not line.isdigit():
        raise RuntimeError(f"invalid source link: {value}")
    return path, int(line)


def docs_review(row: dict, present: bool) -> str:
    if present:
        return "documented"
    if row["docs_review"] == "not-applicable":
        return "not-applicable"
    return "not-needed"


def digest_parts(*parts: str) -> str:
    digest = hashlib.sha256()
    for part in parts:
        digest.update(part.encode())
        digest.update(b"\0")
    return digest.hexdigest()


def linked_line(value: str, sources: dict[str, Path]) -> str:
    link = ledger_check.source_link(value)
    if link is None or link[0] not in sources:
        return value
    path, line = link
    lines = sources[path].read_text(errors="replace").splitlines()
    if line < 1 or line > len(lines):
        raise RuntimeError(f"source link is outside the file: {value}")
    return f"{value}\0{lines[line - 1].strip()}"


def macro_fingerprints(row: dict, sources: dict[str, Path]) -> tuple[str, str]:
    source = digest_parts(
        row["kind"],
        row["qualified_name"],
        row["visibility"],
        linked_line(row["macro_definition"], sources),
        linked_line(row["source_token"], sources),
    )
    owner = digest_parts(row["file"], row["qualified_name"].rsplit("::", 1)[0])
    return source, owner


def read_function_reviews(paths: list[Path] | None) -> dict[str, dict]:
    if not paths:
        return {}
    result = {}
    for path in paths:
        with path.open(newline="") as source:
            reader = csv.DictReader(source, delimiter="\t")
            try:
                rust_documentation_tsv.validate_header(
                    reader.fieldnames, FUNCTION_REVIEW_FIELDS
                )
            except ValueError as error:
                raise RuntimeError(f"invalid function review {path}: {error}") from error
            for line, row in enumerate(reader, 2):
                try:
                    rust_documentation_tsv.validate_row(row, line)
                except ValueError as error:
                    raise RuntimeError(f"invalid function review {path}: {error}") from error
                if row["row_id"] in result:
                    raise RuntimeError(f"duplicate function review: {row['row_id']}")
                result[row["row_id"]] = row
    return result


def validate_input_manifest(
    manifest: object,
    *,
    ledger_sha256: str,
    source_paths: set[str],
) -> dict:
    if not isinstance(manifest, dict):
        raise RuntimeError("symbol ledger manifest is not an object")
    if set(manifest) != MANIFEST_FIELDS:
        missing = sorted(MANIFEST_FIELDS - set(manifest))
        unknown = sorted(set(manifest) - MANIFEST_FIELDS)
        raise RuntimeError(
            f"symbol ledger manifest fields differ; missing={missing}, unknown={unknown}"
        )
    if manifest["schema_version"] != 3:
        raise RuntimeError("unsupported symbol ledger manifest schema")
    if manifest["baseline_head"] != ledger_check.BASELINE:
        raise RuntimeError("symbol ledger baseline differs")
    if manifest["function_review_state"] != "checked":
        raise RuntimeError("symbol ledger function reviews are not checked")
    if manifest["ledger_sha256"] != ledger_sha256:
        raise RuntimeError("symbol ledger digest does not match its manifest")
    files = manifest["files"]
    if not isinstance(files, dict):
        raise RuntimeError("symbol ledger file inventory is not an object")
    if set(files) != source_paths or manifest["source_file_count"] != len(source_paths):
        raise RuntimeError("symbol ledger source set differs")
    recorded_hashes = {}
    for path, entry in files.items():
        if not isinstance(entry, dict) or set(entry) != FILE_MANIFEST_FIELDS:
            raise RuntimeError(f"symbol ledger file metadata differs: {path}")
        if entry["review_state"] != "checked":
            raise RuntimeError(f"symbol ledger file is not checked: {path}")
        file_hash = entry["sha256"]
        if (
            not isinstance(file_hash, str)
            or len(file_hash) != 64
            or any(character not in "0123456789abcdef" for character in file_hash)
        ):
            raise RuntimeError(f"symbol ledger file digest is invalid: {path}")
        recorded_hashes[path] = file_hash
    if ledger_check.source_tree_hash(recorded_hashes) != manifest["source_tree_sha256"]:
        raise RuntimeError("symbol ledger source-tree digest does not match")
    return manifest


def validate_review(row: dict, review: dict, *, has_body: bool, comments: int) -> None:
    identity = (
        review["file"],
        review["kind"],
        review["qualified_name"],
        review["source_fingerprint"],
        review["body_fingerprint"],
    )
    expected = (
        row["file"],
        row["kind"],
        row["qualified_name"],
        row["source_fingerprint"],
        row["body_fingerprint"],
    )
    if identity != expected:
        raise RuntimeError(f"stale function review: {row['row_id']}")
    if review["body_decision"] not in ledger_check.BODY_DECISIONS - {""}:
        raise RuntimeError(f"invalid body decision: {row['row_id']}")
    if not has_body and review["body_decision"] != "declaration-only":
        raise RuntimeError(f"bodyless function review differs: {row['row_id']}")
    if has_body and review["body_decision"] == "declaration-only":
        raise RuntimeError(f"function body was classified as absent: {row['row_id']}")
    if review["body_decision"] == "explained-by-comments" and not comments:
        raise RuntimeError(f"function review cites missing comments: {row['row_id']}")
    if review["body_decision"] == "no-comment-needed" and comments:
        raise RuntimeError(f"commented function was classified as uncommented: {row['row_id']}")
    expected_cross = ledger_check.cross_review_scope(row["review_scope"])
    if review["cross_scope"] != expected_cross:
        raise RuntimeError(f"wrong function cross-review scope: {row['row_id']}")
    if not review["note"].strip():
        raise RuntimeError(f"function review note is missing: {row['row_id']}")


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Refresh a reviewed symbol ledger after comments change."
    )
    parser.add_argument(
        "--previous-source-root",
        type=Path,
        required=False,
        help="snapshot of the Rust tree represented by the current ledger",
    )
    parser.add_argument(
        "--function-reviews",
        nargs="+",
        type=Path,
        help="partition TSVs with one semantic review per function body",
    )
    args = parser.parse_args()
    previous_root = (
        args.previous_source_root.resolve() if args.previous_source_root else None
    )

    try:
        sources = ledger_check.rust_sources()
    except RuntimeError as error:
        raise SystemExit(str(error)) from error
    try:
        manifest = rust_documentation_json.loads(MANIFEST.read_text())
        manifest = validate_input_manifest(
            manifest,
            ledger_sha256=ledger_check.sha256(LEDGER),
            source_paths=set(sources),
        )
    except (OSError, json.JSONDecodeError, rust_documentation_json.DuplicateKeyError, RuntimeError) as error:
        raise SystemExit(f"invalid symbol ledger proof: {error}") from error

    with LEDGER.open(newline="") as source:
        reader = csv.DictReader(source, delimiter="\t")
        try:
            rust_documentation_tsv.validate_header(
                reader.fieldnames, ledger_check.REQUIRED_COLUMNS
            )
        except ValueError as error:
            raise SystemExit(f"invalid symbol ledger: {error}") from error
        fields = list(reader.fieldnames)
        rows = []
        for line, row in enumerate(reader, 2):
            try:
                rust_documentation_tsv.validate_row(row, line)
            except ValueError as error:
                raise SystemExit(f"invalid symbol ledger: {error}") from error
            rows.append(row)
    row_ids = [row["row_id"] for row in rows]
    if len(row_ids) != len(set(row_ids)):
        raise SystemExit("symbol ledger contains duplicate row IDs")
    for field in ADDED_LEDGER_FIELDS:
        if field not in fields:
            fields.append(field)
    fields.remove("review_state")
    fields.append("review_state")
    for row in rows:
        for field in ADDED_LEDGER_FIELDS:
            row.setdefault(field, "")
    current_hashes = {path: ledger_check.sha256(source) for path, source in sources.items()}
    manifest_is_current = all(
        manifest["files"][path]["sha256"] == current_hashes[path] for path in sources
    )
    line_maps = None
    if not manifest_is_current:
        if previous_root is None:
            raise SystemExit("--previous-source-root is required for a stale ledger")
        line_maps = {}
        for path, current in sources.items():
            previous = previous_root / path
            if not previous.is_file():
                raise SystemExit(f"previous source is missing: {path}")
            if ledger_check.sha256(previous) != manifest["files"][path]["sha256"]:
                raise SystemExit(f"previous source does not match the ledger: {path}")
            line_maps[path] = mapped_lines(previous, current)
        result = subprocess.run(
            ["python3", str(ROOT / "scripts/check_rust_code_tokens_unchanged.py")],
            cwd=ROOT,
            check=False,
        )
        if result.returncode != 0:
            raise SystemExit("Rust code-token check failed before ledger refresh")

    workers = min(32, max(1, os.cpu_count() or 1))
    with ThreadPoolExecutor(max_workers=workers) as executor:
        parsed = dict(
            executor.map(
                lambda item: ledger_check.syntax_inventory(*item), sources.items()
            )
        )

    syntax_rows: dict[str, list[dict]] = {path: [] for path in sources}
    for row in rows:
        if row["origin"] == "syntax":
            syntax_rows[row["file"]].append(row)

    for path, actual_items in parsed.items():
        recorded = sorted(syntax_rows[path], key=lambda row: int(row["syntax_index"]))
        if len(recorded) != len(actual_items):
            raise SystemExit(
                f"declaration count changed in {path}: {len(recorded)} != {len(actual_items)}"
            )
        for index, (row, actual) in enumerate(zip(recorded, actual_items)):
            identity = (
                ledger_check.SYNTAX_KINDS[row["kind"]],
                ledger_check.ledger_syntax_name(row),
            )
            if identity != (actual["kind"], actual["name"]):
                raise SystemExit(
                    f"declaration {index} changed in {path}: "
                    f"{identity!r} != {(actual['kind'], actual['name'])!r}"
                )
            row["line"] = str(actual["line"])
            row["row_id"] = ledger_check.syntax_row_id(path, index, actual)
            row["source_offset"] = str(actual["offset"])
            row["doc_present"] = "yes" if actual["doc_present"] else "no"
            row["docs_review"] = docs_review(row, actual["doc_present"])
            row["source_fingerprint"] = actual["source_fingerprint"]
            row["owner_fingerprint"] = actual["owner_fingerprint"]
            row["signature_fingerprint"] = actual["signature_fingerprint"]
            row["body_fingerprint"] = actual["body_fingerprint"]
            if row["kind"] in ledger_check.FUNCTION_KINDS:
                row["internal_comment_tokens"] = str(actual["comments"])
            else:
                row["body_review"] = ""
                row["body_decision"] = ""
                row["body_review_note"] = ""
                row["cross_scope"] = ""

    def map_line(path: str, old_line: int) -> int:
        assert line_maps is not None
        mapping = line_maps[path]
        if old_line < 1 or old_line >= len(mapping):
            raise RuntimeError(f"line outside previous source: {path}:{old_line}")
        return mapping[old_line]

    for row in rows:
        if row["origin"] != "macro-generated":
            continue
        if line_maps is not None:
            row["line"] = str(map_line(row["file"], int(row["line"])))
            for field in ("macro_definition", "source_token"):
                link = ledger_check.source_link(row[field])
                if link is not None:
                    path, line = link
                    row[field] = f"{path}:{map_line(path, line)}"
        row["source_fingerprint"], row["owner_fingerprint"] = macro_fingerprints(
            row, sources
        )
        row["row_id"] = ledger_check.macro_row_id(row)
        if row["kind"] in ledger_check.FUNCTION_KINDS:
            row["signature_fingerprint"] = row["source_fingerprint"]
            row["body_fingerprint"] = row["source_fingerprint"]
        else:
            row["signature_fingerprint"] = ""
            row["body_fingerprint"] = ""
            row["body_review"] = ""
            row["body_decision"] = ""
            row["body_review_note"] = ""
            row["cross_scope"] = ""

    if line_maps is not None:
        for macro in manifest["macro_rules_coverage"]:
            macro["line"] = map_line(macro["file"], int(macro["line"]))

    reviews = read_function_reviews(args.function_reviews)
    function_rows = [row for row in rows if row["kind"] in ledger_check.FUNCTION_KINDS]
    if reviews and set(reviews) != {row["row_id"] for row in function_rows}:
        missing = sorted({row["row_id"] for row in function_rows} - set(reviews))
        extra = sorted(set(reviews) - {row["row_id"] for row in function_rows})
        raise SystemExit(
            f"function-review coverage differs; missing={missing[:20]}, extra={extra[:20]}"
        )
    actual_by_position = {
        (path, index): actual
        for path, items in parsed.items()
        for index, actual in enumerate(items)
    }
    for row in function_rows:
        if reviews:
            if row["origin"] == "syntax":
                actual = actual_by_position[(row["file"], int(row["syntax_index"]))]
                has_body = actual["has_body"]
                comments = actual["comments"]
            else:
                has_body = True
                comments = int(row["internal_comment_tokens"])
            review = reviews[row["row_id"]]
            validate_review(row, review, has_body=has_body, comments=comments)
            row["body_review"] = "checked"
            row["body_decision"] = review["body_decision"]
            row["body_review_note"] = review["note"].strip()
            row["cross_scope"] = review["cross_scope"]
        else:
            row["body_review"] = "pending"
            row["body_decision"] = ""
            row["body_review_note"] = ""
            row["cross_scope"] = ""

    with LEDGER.open("w", newline="") as target:
        writer = csv.DictWriter(
            target, fieldnames=fields, delimiter="\t", lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows(rows)

    hashes = current_hashes
    for path, file_hash in hashes.items():
        manifest["files"][path]["sha256"] = file_hash
    manifest["source_tree_sha256"] = ledger_check.source_tree_hash(hashes)
    manifest["schema_version"] = 3
    manifest["function_review_state"] = "checked" if reviews else "pending"
    manifest["ledger_sha256"] = ledger_check.sha256(LEDGER)
    MANIFEST.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    print(f"refreshed {len(rows)} declaration rows across {len(sources)} Rust files")


if __name__ == "__main__":
    main()
