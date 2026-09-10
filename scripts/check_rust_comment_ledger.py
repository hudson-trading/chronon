#!/usr/bin/env python3
"""Check that the Rust comment ledger matches every parser comment token."""

from __future__ import annotations

import csv
import hashlib
import json
import os
import re
import shutil
import subprocess
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import rust_documentation_json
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
REQUIRED_COLUMNS = {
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
}
REQUIRED_REVIEW_COLUMNS = {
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
}
HARD_STYLE_PATTERNS = {
    "em dash": re.compile("\N{EM DASH}"),
    "en dash": re.compile("\N{EN DASH}"),
    "load-bearing": re.compile(r"\bload[ -]bearing\b", re.IGNORECASE),
    "belt and suspenders": re.compile(r"\bbelt and suspenders\b", re.IGNORECASE),
    "footgun": re.compile(r"\bfootgun\b", re.IGNORECASE),
    "chatbot opening": re.compile(r"\b(?:certainly|great question)!", re.IGNORECASE),
    "chatbot closing": re.compile(
        r"\b(?:I hope this helps|Would you like me to|Let me know if)\b",
        re.IGNORECASE,
    ),
    "internal citation": re.compile(
        r"(?:\bturn\d+(?:search|view)\d+\b|contentReference|oaicite|"
        r"oai_citation|attributableIndex|\[cite:\s*\d+\]|\[span_\d+\]|"
        r"grok_card|ppl-ai-file-upload|:::writing)"
    ),
    "template placeholder": re.compile(r"(?:\[Your Name\]|INSERT_URL_HERE)"),
}


def fail(message: str) -> None:
    raise SystemExit(f"Rust comment ledger check failed: {message}")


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


def comment_family(kind: str) -> str:
    return "doc" if "doc" in kind else "internal"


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
        text = row["text"].encode()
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


def searchable_comment_text(text: str) -> str:
    stripped = text.lstrip()
    if stripped.startswith(("///", "//!")):
        stripped = stripped[3:]
    elif stripped.startswith("//"):
        stripped = stripped[2:]
    else:
        for prefix in ("/**", "/*!", "/*"):
            if stripped.startswith(prefix):
                stripped = stripped[len(prefix) :]
                break
        if stripped.endswith("*/"):
            stripped = stripped[:-2]
        stripped = "\n".join(
            line.lstrip().removeprefix("*") for line in stripped.splitlines()
        )
    return " ".join(stripped.split())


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


def parse_comments(item: tuple[str, Path]) -> tuple[str, list[dict]]:
    path, source_path = item
    source = source_path.read_bytes()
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
    if any(node.get("kind") == "ERROR" for node in walk_nodes(tree)):
        raise RuntimeError(f"{path}: syntax tree contains an error node")
    rows = []
    ancestors: list[dict] = []

    def visit(node: dict) -> None:
        ancestors.append(node)
        for child in node.get("children", []):
            if child.get("type") == "Node":
                visit(child)
                continue
            if child.get("kind") != "COMMENT":
                continue
            text = child.get("text", "")
            start, end = child["start"], child["end"]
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
            rows.append(
                {
                    "file": path,
                    "start_line": start[1] + 1,
                    "end_line": end[1] + 1,
                    "start_offset": start[0],
                    "end_offset": end[0],
                    "kind": comment_kind(text),
                    "location": "function-body"
                    if in_body
                    else "declaration-or-module",
                    "context": context,
                    "preview": normalized_preview(text),
                    "text_sha256": sha256_bytes(text.encode()),
                    "text": text,
                }
            )
        ancestors.pop()

    visit(tree)
    rows.sort(key=lambda row: (row["start_offset"], row["end_offset"]))
    groups: list[list[dict]] = []
    for row in rows:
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
    return path, rows


def walk_nodes(node: dict):
    yield node
    for child in node.get("children", []):
        if child.get("type") == "Node":
            yield from walk_nodes(child)


def main() -> None:
    if not LEDGER.is_file() or not REVIEW_LEDGER.is_file() or not MANIFEST.is_file():
        fail("a ledger or the manifest is missing")
    if shutil.which("rust-analyzer") is None:
        fail("rust-analyzer is required")
    try:
        manifest = rust_documentation_json.loads(MANIFEST.read_text())
    except (json.JSONDecodeError, rust_documentation_json.DuplicateKeyError) as error:
        fail(f"invalid manifest: {error}")
    if manifest.get("schema_version") != 2:
        fail("unsupported manifest schema")
    if manifest.get("baseline_head") != BASELINE:
        fail("baseline commit differs")
    if manifest.get("review_state") != "checked":
        fail("manifest is not marked checked")

    try:
        sources = rust_sources()
    except RuntimeError as error:
        fail(str(error))
    recorded_files = manifest.get("files", {})
    if set(sources) != set(recorded_files):
        added = sorted(set(sources) - set(recorded_files))
        removed = sorted(set(recorded_files) - set(sources))
        fail(f"source set changed; added={added}, removed={removed}")
    if len(sources) != manifest.get("source_file_count"):
        fail("source-file count does not match")

    hashes = {path: sha256_file(source) for path, source in sources.items()}
    changed = [
        path
        for path, file_hash in hashes.items()
        if recorded_files[path].get("sha256") != file_hash
    ]
    if changed:
        fail(f"source changed after review: {', '.join(changed)}")
    if source_tree_hash(hashes) != manifest.get("source_tree_sha256"):
        fail("source-tree digest does not match")
    if sha256_file(LEDGER) != manifest.get("ledger_sha256"):
        fail("ledger digest does not match")
    if sha256_file(REVIEW_LEDGER) != manifest.get("review_ledger_sha256"):
        fail("review-ledger digest does not match")

    with LEDGER.open(newline="") as source:
        reader = csv.DictReader(source, delimiter="\t")
        try:
            rust_documentation_tsv.validate_header(reader.fieldnames, REQUIRED_COLUMNS)
        except ValueError as error:
            fail(f"invalid ledger schema: {error}")
        rows = []
        for line, row in enumerate(reader, 2):
            try:
                rust_documentation_tsv.validate_row(row, line)
            except ValueError as error:
                fail(f"invalid ledger row: {error}")
            rows.append(row)

    ids = [row["comment_id"] for row in rows]
    if len(ids) != len(set(ids)):
        fail("comment IDs are not unique")
    for row in rows:
        if row["file"] not in sources:
            fail(f"unknown source file: {row['file']}")
        if row["review_state"] != "checked":
            fail(f"unchecked comment: {row['comment_id']}")
        if row["truth_review"] != "verified":
            fail(f"unverified comment: {row['comment_id']}")
        if row["relevance_review"] != "relevant":
            fail(f"irrelevant comment retained: {row['comment_id']}")
        if row["style_review"] != "clean":
            fail(f"style review failed: {row['comment_id']}")
        if row["cross_scope"] in {"", "pending"}:
            fail(f"comment lacks a cross-review scope: {row['comment_id']}")

    workers = min(32, max(1, os.cpu_count() or 1))
    try:
        with ThreadPoolExecutor(max_workers=workers) as executor:
            parsed = dict(executor.map(parse_comments, sources.items()))
    except (json.JSONDecodeError, OSError, RuntimeError) as error:
        fail(str(error))

    actual_blocks = {}
    actual_block_count = 0
    for path, comments in parsed.items():
        grouped = {}
        for row in comments:
            grouped.setdefault(row["block_id"], []).append(row)
        for block_id, tokens in grouped.items():
            actual_block_count += 1
            actual_blocks[block_id] = {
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
                "searchable_text": " ".join(
                    searchable_comment_text(token["text"]) for token in tokens
                ),
            }
    if len(actual_blocks) != actual_block_count:
        fail("current comment inventory has duplicate block IDs")
    with REVIEW_LEDGER.open(newline="") as source:
        reader = csv.DictReader(source, delimiter="\t")
        try:
            rust_documentation_tsv.validate_header(
                reader.fieldnames, REQUIRED_REVIEW_COLUMNS
            )
        except ValueError as error:
            fail(f"invalid review-ledger schema: {error}")
        review_rows = []
        for line, row in enumerate(reader, 2):
            try:
                rust_documentation_tsv.validate_row(row, line)
            except ValueError as error:
                fail(f"invalid review-ledger row: {error}")
            review_rows.append(row)
    if len(review_rows) != len(actual_blocks):
        fail(f"reviewed block count differs: {len(review_rows)} != {len(actual_blocks)}")
    if len({row["block_id"] for row in review_rows}) != len(review_rows):
        fail("review ledger contains duplicate block IDs")
    reviews_by_id = {}
    for row in review_rows:
        actual = actual_blocks.get(row["block_id"])
        if actual is None:
            fail(f"review refers to an unknown block: {row['block_id']}")
        if block_identity(row) != block_identity(actual):
            fail(f"review location differs: {row['block_id']}")
        primary_scope, cross_scope = review_scopes(row["file"])
        if row["primary_scope"] != primary_scope or row["cross_scope"] != cross_scope:
            fail(f"review scope differs: {row['block_id']}")
        if row["truth_review"] != "verified":
            fail(f"unverified block: {row['block_id']}")
        if row["relevance_review"] != "relevant":
            fail(f"irrelevant block retained: {row['block_id']}")
        if row["style_review"] != "clean":
            fail(f"unclean block: {row['block_id']}")
        if row["review_state"] != "checked":
            fail(f"unchecked block: {row['block_id']}")
        if not row["note"].strip():
            fail(f"review note is missing: {row['block_id']}")
        for label, pattern in HARD_STYLE_PATTERNS.items():
            if pattern.search(actual["searchable_text"]):
                fail(f"{label} in block {actual['file']}:{actual['start_line']}")
        reviews_by_id[row["block_id"]] = row

    recorded_by_file: dict[str, list[dict]] = {path: [] for path in sources}
    for row in rows:
        recorded_by_file[row["file"]].append(row)
    for path in sources:
        recorded = sorted(
            recorded_by_file[path], key=lambda row: int(row["start_offset"])
        )
        actual = parsed[path]
        if len(recorded) != len(actual):
            fail(f"comment count differs for {path}: {len(recorded)} != {len(actual)}")
        for index, (row, comment) in enumerate(zip(recorded, actual)):
            recorded_identity = (
                row["comment_id"],
                row["block_id"],
                int(row["start_line"]),
                int(row["end_line"]),
                int(row["start_offset"]),
                int(row["end_offset"]),
                row["kind"],
                row["location"],
                row["context"],
                row["preview"],
                row["text_sha256"],
                int(row["block_start_offset"]),
                int(row["block_end_offset"]),
                int(row["block_token_count"]),
                row["block_kind_family"],
                row["block_location"],
                row["block_context"],
                row["block_text_sha256"],
            )
            actual_identity = (
                comment["comment_id"],
                comment["block_id"],
                comment["start_line"],
                comment["end_line"],
                comment["start_offset"],
                comment["end_offset"],
                comment["kind"],
                comment["location"],
                comment["context"],
                comment["preview"],
                comment["text_sha256"],
                comment["block_start_offset"],
                comment["block_end_offset"],
                comment["block_token_count"],
                comment["block_kind_family"],
                comment["block_location"],
                comment["block_context"],
                comment["block_text_sha256"],
            )
            if recorded_identity != actual_identity:
                fail(f"comment {index} differs in {path}")
            primary_scope, cross_scope = review_scopes(path)
            if row["primary_scope"] != primary_scope or row["cross_scope"] != cross_scope:
                fail(f"review scope differs for {path} comment {index}")
            review = reviews_by_id.get(row["block_id"])
            if review is None:
                fail(f"comment lacks a block review: {row['comment_id']}")
            if (
                row["truth_review"],
                row["relevance_review"],
                row["style_review"],
                row["review_state"],
            ) != (
                review["truth_review"],
                review["relevance_review"],
                review["style_review"],
                review["review_state"],
            ):
                fail(f"comment review differs from its block: {row['comment_id']}")
            for label, pattern in HARD_STYLE_PATTERNS.items():
                if pattern.search(comment["text"]):
                    fail(f"{label} in {path}:{comment['start_line']}")

    token_counts = Counter(row["file"] for row in rows)
    block_counts = Counter((row["file"], row["block_id"]) for row in rows)
    blocks_by_file = Counter(path for path, _ in block_counts)
    for path, entry in recorded_files.items():
        if entry.get("review_state") != "checked":
            fail(f"file is not reviewed: {path}")
        if token_counts[path] != entry.get("comment_tokens"):
            fail(f"comment-token count differs for {path}")
        if blocks_by_file[path] != entry.get("comment_blocks"):
            fail(f"comment-block count differs for {path}")

    if len(rows) != manifest.get("comment_token_count"):
        fail("total comment-token count changed")
    block_total = len({row["block_id"] for row in rows})
    if block_total != manifest.get("comment_block_count"):
        fail("total comment-block count changed")
    kind_counts = dict(sorted(Counter(row["kind"] for row in rows).items()))
    if kind_counts != manifest.get("kind_counts"):
        fail("comment-kind counts changed")
    function_body_count = sum(row["location"] == "function-body" for row in rows)
    if function_body_count != manifest.get("function_body_token_count"):
        fail("function-body comment count changed")
    files_by_scope = Counter(review_scopes(path)[0] for path in sources)
    tokens_by_scope = Counter(row["primary_scope"] for row in rows)
    blocks_by_scope = Counter(
        (row["primary_scope"], row["block_id"]) for row in rows
    )
    scope_counts = {
        scope: {
            "files": files_by_scope[scope],
            "comment_tokens": tokens_by_scope[scope],
            "comment_blocks": sum(
                block_scope == scope for block_scope, _ in blocks_by_scope
            ),
        }
        for scope in sorted(files_by_scope)
    }
    if scope_counts != manifest.get("scope_counts"):
        fail("review-scope counts changed")

    print(
        f"checked {len(rows)} Rust comment tokens in {block_total} blocks "
        f"across {len(sources)} files"
    )


if __name__ == "__main__":
    main()
