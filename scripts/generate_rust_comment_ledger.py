#!/usr/bin/env python3
"""Build the ledger of comments in the Rust source tree."""

from __future__ import annotations

import argparse
import bisect
import csv
import hashlib
import json
import os
import shutil
import subprocess
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import rust_documentation_tsv


ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "docs/internals/rust-comment-ledger.tsv"
REVIEW_LEDGER = ROOT / "docs/internals/rust-comment-review-ledger.tsv"
MANIFEST = ROOT / "docs/internals/rust-comment-ledger-manifest.json"
BASELINE = "6955477ae56b0b3722cbc054c9bb09d6066fe5dc"
SKIP_DIRS = {".git", ".venv", "target"}
DECLARATION_NODES = {
    "CONST",
    "ENUM",
    "EXTERN_BLOCK",
    "FN",
    "IMPL",
    "MACRO_CALL",
    "MACRO_RULES",
    "MODULE",
    "RECORD_FIELD",
    "STATIC",
    "STRUCT",
    "TRAIT",
    "TUPLE_FIELD",
    "TYPE_ALIAS",
    "UNION",
    "VARIANT",
}
FIELDS = [
    "comment_id",
    "block_id",
    "file",
    "start_line",
    "end_line",
    "start_offset",
    "end_offset",
    "kind",
    "location",
    "context",
    "preview",
    "text_sha256",
    "block_start_offset",
    "block_end_offset",
    "block_token_count",
    "block_kind_family",
    "block_location",
    "block_context",
    "block_text_sha256",
    "truth_review",
    "relevance_review",
    "style_review",
    "review_state",
    "primary_scope",
    "cross_scope",
]
REVIEW_FIELDS = [
    "block_id",
    "file",
    "start_line",
    "end_line",
    "start_offset",
    "end_offset",
    "token_count",
    "kind_family",
    "location",
    "context",
    "block_text_sha256",
    "truth_review",
    "relevance_review",
    "style_review",
    "review_state",
    "primary_scope",
    "cross_scope",
    "note",
]
INPUT_REVIEW_FIELDS = {
    "block_id",
    "file",
    "start_line",
    "end_line",
    "start_offset",
    "end_offset",
    "token_count",
    "kind_family",
    "location",
    "context",
    "block_text_sha256",
    "truth_review",
    "relevance_review",
    "style_review",
    "cross_scope",
    "note",
}


def sha256_bytes(value: bytes) -> str:
    return hashlib.sha256(value).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def git_paths(*args: str) -> list[str]:
    result = subprocess.run(
        ["git", *args],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        detail = result.stderr.decode(errors="replace").strip()
        raise RuntimeError(f"git {' '.join(args)} failed: {detail}")
    return sorted(
        value.decode(errors="surrogateescape")
        for value in result.stdout.split(b"\0")
        if value and value.endswith(b".rs")
    )


def filesystem_rust_paths() -> list[str]:
    paths = []
    for path in ROOT.rglob("*.rs"):
        relative = path.relative_to(ROOT)
        if any(part in SKIP_DIRS for part in relative.parts):
            continue
        paths.append(relative.as_posix())
    return sorted(paths)


def require_matching_source_sets() -> list[str]:
    resolved = subprocess.run(
        ["git", "rev-parse", "--verify", f"{BASELINE}^{{commit}}"],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        text=True,
    )
    if resolved.returncode != 0 or resolved.stdout.strip() != BASELINE:
        detail = resolved.stderr.strip()
        raise RuntimeError(f"cannot resolve pinned baseline {BASELINE}: {detail}")

    baseline = git_paths("ls-tree", "-r", "--name-only", "-z", BASELINE)
    tracked = git_paths("ls-files", "--cached", "-z", "--", "*.rs")
    filesystem = filesystem_rust_paths()
    if baseline != tracked or tracked != filesystem:
        baseline_set = set(baseline)
        tracked_set = set(tracked)
        filesystem_set = set(filesystem)
        raise RuntimeError(
            "Rust source sets differ; "
            f"added_since_baseline={sorted(tracked_set - baseline_set)}, "
            f"deleted_since_baseline={sorted(baseline_set - tracked_set)}, "
            f"untracked={sorted(filesystem_set - tracked_set)}, "
            f"missing={sorted(tracked_set - filesystem_set)}"
        )
    return tracked


def rust_sources() -> dict[str, Path]:
    return {path: ROOT / path for path in require_matching_source_sets()}


def source_tree_hash(hashes: dict[str, str]) -> str:
    digest = hashlib.sha256()
    for path, file_hash in hashes.items():
        digest.update(path.encode())
        digest.update(b"\0")
        digest.update(file_hash.encode())
        digest.update(b"\n")
    return digest.hexdigest()


def child_nodes(node: dict) -> list[dict]:
    return [child for child in node.get("children", []) if child.get("type") == "Node"]


def node_tokens(node: dict):
    for child in node.get("children", []):
        if child.get("type") == "Token":
            yield child
        else:
            yield from node_tokens(child)


def direct_name(node: dict) -> str | None:
    name_node = next(
        (child for child in child_nodes(node) if child.get("kind") == "NAME"), None
    )
    if name_node is not None:
        token = next(
            (
                token
                for token in node_tokens(name_node)
                if token.get("kind")
                in {"IDENT", "LIFETIME_IDENT", "SELF_KW", "UNDERSCORE"}
            ),
            None,
        )
        if token is not None:
            return token.get("text")
    if node.get("kind") == "MACRO_CALL":
        path = next(
            (child for child in child_nodes(node) if child.get("kind") == "PATH"), None
        )
        names = [
            token.get("text")
            for token in node_tokens(path or {})
            if token.get("kind") in {"CRATE_KW", "IDENT", "SELF_KW", "SUPER_KW"}
        ]
        return names[-1] if names else None
    return None


def comment_kind(text: str) -> str:
    stripped = text.lstrip()
    if stripped.startswith("//!"):
        return "inner-doc-line"
    if stripped.startswith("///") and not stripped.startswith("////"):
        return "outer-doc-line"
    if stripped.startswith("/*!"):
        return "inner-doc-block"
    if stripped.startswith("/**") and not stripped.startswith("/***"):
        return "outer-doc-block"
    if stripped.startswith("//"):
        return "line"
    return "block"


def comment_family(kind: str) -> str:
    return "doc" if "doc" in kind else "internal"


def review_scopes(path: str) -> tuple[str, str]:
    if path.startswith(
        ("chronon-formats/", "chronon-perf/", "chronon-test-support/", "benches/", "tests/")
    ):
        return "formats-perf-tests", "native-process"
    if path.startswith(
        ("chronon-native-engine/", "chronon-process/", "chronon-suspend/", "chronon-unwind/")
    ):
        return "native-process", "root-python"
    return "root-python", "formats-perf-tests"


def stable_id(*parts: str) -> str:
    digest = hashlib.sha256()
    for part in parts:
        digest.update(part.encode())
        digest.update(b"\0")
    return digest.hexdigest()


def normalized_preview(text: str) -> str:
    return " ".join(text.split())[:120]


def block_text_hash(rows: list[dict]) -> str:
    digest = hashlib.sha256()
    for row in rows:
        text = row["_text"].encode()
        digest.update(len(text).to_bytes(8, "big"))
        digest.update(text)
    return digest.hexdigest()


def block_identity(row: dict) -> tuple:
    return (
        row["block_id"],
        row["file"],
        int(row["start_line"]),
        int(row["end_line"]),
        int(row["start_offset"]),
        int(row["end_offset"]),
        int(row["token_count"]),
        row["kind_family"],
        row["location"],
        row["context"],
        row["block_text_sha256"],
    )


def inventory_source(path: str, source: bytes) -> tuple[str, list[dict]]:
    result = subprocess.run(
        ["rust-analyzer", "parse", "--json"],
        input=source,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        detail = result.stderr.decode(errors="replace").strip()
        raise RuntimeError(f"{path}: rust-analyzer parse failed: {detail}")
    tree = json.loads(result.stdout)
    comments: list[dict] = []
    code_tokens: list[dict] = []
    ancestors: list[dict] = []

    def visit(node: dict) -> None:
        if node.get("kind") == "ERROR":
            raise RuntimeError(f"{path}: syntax error at {node['start']}")
        ancestors.append(node)
        for child in node.get("children", []):
            if child.get("type") == "Node":
                visit(child)
                continue
            if child.get("kind") not in {"COMMENT", "WHITESPACE"}:
                code_tokens.append(
                    {
                        "kind": child.get("kind"),
                        "end_offset": child["end"][0],
                        "ancestors": tuple(
                            ancestor.get("kind", "") for ancestor in ancestors
                        ),
                    }
                )
                continue
            if child.get("kind") == "WHITESPACE":
                continue
            text = child.get("text", "")
            kind = comment_kind(text)
            declarations = [
                ancestor
                for ancestor in ancestors
                if ancestor.get("kind") in DECLARATION_NODES
            ]
            owner = declarations[-1] if declarations else None
            owner_name = direct_name(owner) if owner is not None else None
            context = "file"
            if owner is not None:
                context = owner["kind"].lower()
                if owner_name:
                    context += f":{owner_name}"
            in_function = any(ancestor.get("kind") == "FN" for ancestor in ancestors)
            in_body = in_function and any(
                ancestor.get("kind") == "BLOCK_EXPR" for ancestor in ancestors
            )
            location = "function-body" if in_body else "declaration-or-module"
            start, end = child["start"], child["end"]
            comments.append(
                {
                    "file": path,
                    "start_line": start[1] + 1,
                    "end_line": end[1] + 1,
                    "start_offset": start[0],
                    "end_offset": end[0],
                    "kind": kind,
                    "location": location,
                    "context": context,
                    "preview": normalized_preview(text),
                    "text_sha256": sha256_bytes(text.encode()),
                    "_text": text,
                }
            )
        ancestors.pop()

    visit(tree)
    comments.sort(key=lambda row: (row["start_offset"], row["end_offset"]))

    def is_variant_trailing_comma(index: int) -> bool:
        token = code_tokens[index]
        return (
            token["kind"] == "COMMA"
            and index + 1 < len(code_tokens)
            and code_tokens[index + 1]["kind"] == "R_CURLY"
            and "RECORD_FIELD_LIST" in token["ancestors"]
            and "VARIANT" in token["ancestors"]
        )

    # The documentation pass added a small set of rustfmt trailing commas.
    # Ignore every comma in that syntax position so the baseline and current
    # comment gaps use the same code-token indexes.
    normalized_code_tokens = [
        token
        for index, token in enumerate(code_tokens)
        if not is_variant_trailing_comma(index)
    ]
    code_token_ends = [token["end_offset"] for token in normalized_code_tokens]
    for row in comments:
        line_start = source.rfind(b"\n", 0, row["start_offset"]) + 1
        row["_syntax_gap"] = bisect.bisect_right(
            code_token_ends, row["start_offset"]
        )
        row["_inline"] = bool(source[line_start : row["start_offset"]].strip())

    groups: list[list[dict]] = []
    for row in comments:
        joins_previous = False
        if groups:
            previous = groups[-1][-1]
            between = source[previous["end_offset"] : row["start_offset"]]
            joins_previous = (
                between.strip() == b""
                and between.count(b"\n") <= 1
                and comment_family(previous["kind"]) == comment_family(row["kind"])
                and previous["location"] == row["location"]
                and previous["context"] == row["context"]
            )
        if not joins_previous:
            groups.append([])
        groups[-1].append(row)

    for group in groups:
        first = group[0]
        last = group[-1]
        family = comment_family(first["kind"])
        text_hash = block_text_hash(group)
        block_id = stable_id(
            path,
            str(first["start_offset"]),
            str(last["end_offset"]),
            str(len(group)),
            family,
            first["location"],
            first["context"],
            text_hash,
        )
        for row in group:
            row.update(
                {
                    "block_id": block_id,
                    "block_start_offset": first["start_offset"],
                    "block_end_offset": last["end_offset"],
                    "block_token_count": len(group),
                    "block_kind_family": family,
                    "block_location": first["location"],
                    "block_context": first["context"],
                    "block_text_sha256": text_hash,
                }
            )
            row["comment_id"] = stable_id(
                path,
                str(row["start_offset"]),
                str(row["end_offset"]),
                row["text_sha256"],
            )
    return path, comments


def inventory_file(item: tuple[str, Path]) -> tuple[str, list[dict]]:
    path, source_path = item
    return inventory_source(path, source_path.read_bytes())


def comment_blocks(parsed: dict[str, list[dict]]) -> list[dict]:
    result = []
    for path, comments in parsed.items():
        grouped: dict[str, list[dict]] = {}
        for row in comments:
            grouped.setdefault(row["block_id"], []).append(row)
        for block_id, tokens in grouped.items():
            result.append(
                {
                    "block_id": block_id,
                    "file": path,
                    "start_line": tokens[0]["start_line"],
                    "end_line": tokens[-1]["end_line"],
                    "start_offset": tokens[0]["block_start_offset"],
                    "end_offset": tokens[0]["block_end_offset"],
                    "token_count": tokens[0]["block_token_count"],
                    "kind_family": tokens[0]["block_kind_family"],
                    "location": tokens[0]["block_location"],
                    "context": tokens[0]["block_context"],
                    "block_text_sha256": tokens[0]["block_text_sha256"],
                    "_texts": [token["_text"] for token in tokens],
                    "_syntax_gap": tokens[0]["_syntax_gap"],
                    "_inline_flags": [token["_inline"] for token in tokens],
                }
            )
    return sorted(
        result, key=lambda row: (row["file"], row["start_offset"], row["end_offset"])
    )


def read_reviews(paths: list[Path], blocks: list[dict]) -> dict[str, dict]:
    by_id = {block["block_id"]: block for block in blocks}
    if len(by_id) != len(blocks):
        raise RuntimeError("current comment inventory has duplicate block IDs")
    reviews: dict[str, dict] = {}
    for path in paths:
        with path.open(newline="") as source:
            reader = csv.DictReader(source, delimiter="\t")
            try:
                rust_documentation_tsv.validate_header(
                    reader.fieldnames,
                    INPUT_REVIEW_FIELDS,
                    optional={"review_state", "primary_scope"},
                )
            except ValueError as error:
                raise RuntimeError(f"invalid review ledger {path}: {error}") from error
            for line, row in enumerate(reader, 2):
                try:
                    rust_documentation_tsv.validate_row(row, line)
                except ValueError as error:
                    raise RuntimeError(f"invalid review ledger {path}: {error}") from error
                key = row["block_id"]
                if key in reviews:
                    raise RuntimeError(f"duplicate review row: {key}")
                reviews[key] = row
    if set(reviews) != set(by_id):
        missing = sorted(set(by_id) - set(reviews))
        extra = sorted(set(reviews) - set(by_id))
        raise RuntimeError(
            f"review coverage differs; missing={missing[:20]}, extra={extra[:20]}"
        )

    result = {}
    for block_id, block in by_id.items():
        review = reviews[block_id]
        if block_identity(review) != block_identity(block):
            raise RuntimeError(f"review identity differs: {block_id}")
        expected_cross = review_scopes(block["file"])[1]
        if review["truth_review"] != "verified":
            raise RuntimeError(f"unverified comment block: {block_id}")
        if review["relevance_review"] != "relevant":
            raise RuntimeError(f"irrelevant comment block: {block_id}")
        if review["style_review"] != "clean":
            raise RuntimeError(f"unclean comment block: {block_id}")
        if review["cross_scope"] != expected_cross:
            raise RuntimeError(f"wrong cross-review scope: {block_id}")
        if not review["note"].strip():
            raise RuntimeError(f"review note is missing: {block_id}")
        result[block["block_id"]] = review
    return result


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--reviews",
        nargs="+",
        type=Path,
        help="partition TSVs with one semantic review per current comment block",
    )
    args = parser.parse_args()
    if shutil.which("rust-analyzer") is None:
        raise SystemExit("rust-analyzer is required")

    try:
        sources = rust_sources()
    except RuntimeError as error:
        raise SystemExit(str(error)) from error
    workers = min(32, max(1, os.cpu_count() or 1))
    with ThreadPoolExecutor(max_workers=workers) as executor:
        parsed = dict(executor.map(inventory_file, sources.items()))

    blocks = comment_blocks(parsed)
    reviews = read_reviews(args.reviews, blocks) if args.reviews else {}
    rows = []
    review_rows = []
    review_state = "checked" if args.reviews else "pending"
    for block in blocks:
        primary, cross = review_scopes(block["file"])
        review = reviews.get(block["block_id"])
        review_rows.append(
            {
                **block,
                "truth_review": review["truth_review"] if review else "pending",
                "relevance_review": review["relevance_review"]
                if review
                else "pending",
                "style_review": review["style_review"] if review else "pending",
                "review_state": review_state,
                "primary_scope": primary,
                "cross_scope": review["cross_scope"] if review else "pending",
                "note": review["note"].strip() if review else "",
            }
        )
    for path in sources:
        primary, _ = review_scopes(path)
        for row in parsed[path]:
            review = reviews.get(row["block_id"])
            row.update(
                {
                    "truth_review": review["truth_review"] if review else "pending",
                    "relevance_review": review["relevance_review"]
                    if review
                    else "pending",
                    "style_review": review["style_review"] if review else "pending",
                    "review_state": review_state,
                    "primary_scope": primary,
                    "cross_scope": review["cross_scope"] if review else "pending",
                }
            )
            rows.append(row)

    LEDGER.parent.mkdir(parents=True, exist_ok=True)
    with LEDGER.open("w", newline="") as target:
        writer = csv.DictWriter(
            target, fieldnames=FIELDS, delimiter="\t", lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows({field: row[field] for field in FIELDS} for row in rows)
    with REVIEW_LEDGER.open("w", newline="") as target:
        writer = csv.DictWriter(
            target, fieldnames=REVIEW_FIELDS, delimiter="\t", lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows(
            {field: row[field] for field in REVIEW_FIELDS} for row in review_rows
        )

    hashes = {path: sha256_file(source) for path, source in sources.items()}
    token_counts = Counter(row["file"] for row in rows)
    block_counts = Counter((row["file"], row["block_id"]) for row in rows)
    blocks_by_file = Counter(path for path, _ in block_counts)
    tokens_by_scope = Counter(row["primary_scope"] for row in rows)
    blocks_by_scope = Counter(
        (row["primary_scope"], row["block_id"]) for row in rows
    )
    files_by_scope = Counter(review_scopes(path)[0] for path in sources)
    manifest = {
        "schema_version": 2,
        "baseline_head": BASELINE,
        "source_file_count": len(sources),
        "comment_token_count": len(rows),
        "comment_block_count": len({row["block_id"] for row in rows}),
        "function_body_token_count": sum(
            row["location"] == "function-body" for row in rows
        ),
        "kind_counts": dict(sorted(Counter(row["kind"] for row in rows).items())),
        "scope_counts": {
            scope: {
                "files": files_by_scope[scope],
                "comment_tokens": tokens_by_scope[scope],
                "comment_blocks": sum(
                    block_scope == scope for block_scope, _ in blocks_by_scope
                ),
            }
            for scope in sorted(files_by_scope)
        },
        "review_state": review_state,
        "source_tree_sha256": source_tree_hash(hashes),
        "files": {
            path: {
                "sha256": hashes[path],
                "comment_tokens": token_counts[path],
                "comment_blocks": blocks_by_file[path],
                "review_state": review_state,
            }
            for path in sources
        },
        "ledger_sha256": sha256_file(LEDGER),
        "review_ledger_sha256": sha256_file(REVIEW_LEDGER),
    }
    MANIFEST.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    print(
        f"wrote {len(rows)} comment tokens in {manifest['comment_block_count']} blocks "
        f"from {len(sources)} Rust files ({review_state})"
    )


if __name__ == "__main__":
    main()
