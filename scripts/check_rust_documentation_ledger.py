#!/usr/bin/env python3
"""Check the Rust documentation ledger against the current syntax tree."""

from __future__ import annotations

import csv
import hashlib
import json
import os
import re
import shutil
import subprocess
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import rust_documentation_json
import rust_documentation_tsv


ROOT = Path(__file__).resolve().parent.parent
BASELINE = "6955477ae56b0b3722cbc054c9bb09d6066fe5dc"
LEDGER = ROOT / "docs/internals/rust-symbol-ledger.tsv"
MANIFEST = ROOT / "docs/internals/rust-symbol-ledger-manifest.json"
SKIP_DIRS = {".git", ".venv", "target"}
FUNCTION_KINDS = {
    "foreign_function",
    "free_function",
    "impl_function",
    "nested_function",
    "trait_function",
}
REQUIRED_COLUMNS = {
    "row_id",
    "file",
    "line",
    "kind",
    "qualified_name",
    "visibility",
    "origin",
    "doc_present",
    "docs_review",
    "body_review",
    "body_decision",
    "internal_comment_tokens",
    "review_state",
    "review_scope",
    "syntax_index",
    "source_offset",
    "source_fingerprint",
    "owner_fingerprint",
    "signature_fingerprint",
    "body_fingerprint",
    "body_review_note",
    "cross_scope",
    "macro_definition",
    "source_token",
}
DOCS_REVIEWS = {"documented", "not-applicable", "not-needed"}
BODY_DECISIONS = {
    "",
    "declaration-only",
    "explained-by-comments",
    "no-comment-needed",
}
SYNTAX_KINDS = {
    "const": "const",
    "enum": "enum",
    "enum_variant": "variant",
    "foreign_function": "fn",
    "foreign_module": "extern_block",
    "free_function": "fn",
    "impl": "impl",
    "impl_const": "const",
    "impl_function": "fn",
    "impl_macro": "macro_call",
    "impl_type": "type_alias",
    "item_macro_invocation": "macro_call",
    "macro_definition": "macro_definition",
    "module": "module",
    "nested_function": "fn",
    "static": "static",
    "struct": "struct",
    "struct_field": "field",
    "trait": "trait",
    "trait_const": "const",
    "trait_function": "fn",
    "trait_type": "type_alias",
    "type_alias": "type_alias",
    "variant_field": "field",
}
RAW_SYNTAX_KINDS = {
    "CONST": "const",
    "ENUM": "enum",
    "EXTERN_BLOCK": "extern_block",
    "FN": "fn",
    "IMPL": "impl",
    "MACRO_RULES": "macro_definition",
    "MODULE": "module",
    "RECORD_FIELD": "field",
    "STATIC": "static",
    "STRUCT": "struct",
    "TRAIT": "trait",
    "TUPLE_FIELD": "field",
    "TYPE_ALIAS": "type_alias",
    "UNION": "union",
    "VARIANT": "variant",
}


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def stable_id(*parts: str) -> str:
    digest = hashlib.sha256()
    for part in parts:
        digest.update(part.encode())
        digest.update(b"\0")
    return digest.hexdigest()[:20]


def git_paths(*args: str) -> list[str]:
    result = subprocess.run(
        ["git", *args],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        text=True,
    )
    if result.returncode != 0:
        detail = result.stderr.strip()
        raise RuntimeError(f"git {' '.join(args)} failed: {detail}")
    return sorted(path for path in result.stdout.splitlines() if path.endswith(".rs"))


def rust_sources() -> dict[str, Path]:
    filesystem = {}
    for path in ROOT.rglob("*.rs"):
        relative = path.relative_to(ROOT)
        if any(part in SKIP_DIRS for part in relative.parts):
            continue
        filesystem[relative.as_posix()] = path
    baseline = git_paths("ls-tree", "-r", "--name-only", BASELINE)
    tracked = git_paths("ls-files")
    if set(baseline) != set(tracked) or set(baseline) != set(filesystem):
        raise RuntimeError(
            "Rust source sets differ; "
            f"baseline_only={sorted(set(baseline) - set(filesystem))}, "
            f"filesystem_only={sorted(set(filesystem) - set(baseline))}, "
            f"tracked_only={sorted(set(tracked) - set(baseline))}"
        )
    return {path: filesystem[path] for path in baseline}


def source_tree_hash(hashes: dict[str, str]) -> str:
    digest = hashlib.sha256()
    for path, file_hash in hashes.items():
        digest.update(path.encode())
        digest.update(b"\0")
        digest.update(file_hash.encode())
        digest.update(b"\n")
    return digest.hexdigest()


def fail(message: str) -> None:
    raise SystemExit(f"Rust documentation ledger check failed: {message}")


def validate_manifest(manifest: dict) -> None:
    if manifest.get("schema_version") != 3:
        fail("unsupported manifest schema")
    if manifest.get("baseline_head") != BASELINE:
        fail("baseline commit differs")
    if manifest.get("function_review_state") != "checked":
        fail("function reviews are not marked checked")


def child_nodes(node: dict) -> list[dict]:
    return [child for child in node.get("children", []) if child.get("type") == "Node"]


def tokens(node: dict | None, *, stop_at_functions: bool = False):
    if node is None:
        return
    for child in node.get("children", []):
        if child.get("type") == "Token":
            yield child
        elif not (stop_at_functions and child.get("kind") == "FN"):
            yield from tokens(child, stop_at_functions=stop_at_functions)


def fingerprint_tokens(node: dict | None, *, skip_nodes: set[str] | None = None) -> str:
    digest = hashlib.sha256()

    def visit(current: dict | None) -> None:
        if current is None:
            return
        for child in current.get("children", []):
            if child.get("type") == "Node":
                if skip_nodes and child.get("kind") in skip_nodes:
                    continue
                visit(child)
            elif child.get("kind") not in {"COMMENT", "WHITESPACE"}:
                digest.update(child.get("kind", "").encode())
                digest.update(b"\0")
                digest.update(child.get("text", "").encode())
                digest.update(b"\n")

    visit(node)
    return digest.hexdigest()


def direct_node(node: dict, kind: str) -> dict | None:
    return next((child for child in child_nodes(node) if child.get("kind") == kind), None)


def first_token(node: dict | None, kinds: set[str] | None = None) -> dict | None:
    return next(
        (token for token in tokens(node) if kinds is None or token.get("kind") in kinds),
        None,
    )


def direct_name(node: dict) -> tuple[str | None, dict | None]:
    name = direct_node(node, "NAME")
    token = first_token(name, {"IDENT", "LIFETIME_IDENT", "SELF_KW", "UNDERSCORE"})
    if token is None:
        return None, None
    return token.get("text"), token


def macro_name(node: dict) -> tuple[str | None, dict | None]:
    path = direct_node(node, "PATH")
    identifiers = [
        token
        for token in tokens(path)
        if token.get("kind") in {"CRATE_KW", "IDENT", "SELF_KW", "SUPER_KW"}
    ]
    if not identifiers:
        return None, None
    return identifiers[-1].get("text"), identifiers[-1]


def direct_doc_present(node: dict, source: bytes) -> bool:
    for child in node.get("children", []):
        if child.get("kind") == "COMMENT":
            text = child.get("text", "").lstrip()
            if text.startswith(("///", "//!", "/**", "/*!")):
                return True
        if child.get("kind") == "ATTR":
            start = child["start"][0]
            end = child["end"][0]
            spelling = source[start:end].decode(errors="replace")
            if re.match(r"\s*#\s*\[\s*doc\s*=", spelling):
                return True
    return False


def body_details(node: dict) -> tuple[bool, int, str, int | None, int | None]:
    block = direct_node(node, "BLOCK_EXPR")
    if block is None:
        return False, 0, "", None, None
    count = 0
    for token in tokens(block, stop_at_functions=True):
        if token.get("kind") != "COMMENT":
            continue
        text = token.get("text", "").lstrip()
        if text.startswith(("//", "/*")) and not text.startswith(
            ("///", "//!", "/**", "/*!")
        ):
            count += 1
    return (
        True,
        count,
        fingerprint_tokens(block),
        block["start"][0],
        block["end"][0],
    )


def owner_identity(node: dict) -> str:
    kind = node.get("kind", "")
    name, _ = direct_name(node)
    if name is not None:
        return f"{kind}:{name}"
    if kind == "IMPL":
        return f"{kind}:{fingerprint_tokens(node, skip_nodes={'ASSOC_ITEM_LIST'})}"
    if kind == "EXTERN_BLOCK":
        return f"{kind}:{fingerprint_tokens(node, skip_nodes={'EXTERN_ITEM_LIST'})}"
    return kind


def owner_fingerprint(owners: list[dict]) -> str:
    digest = hashlib.sha256()
    for owner in owners:
        if owner.get("kind") not in RAW_SYNTAX_KINDS:
            continue
        digest.update(owner_identity(owner).encode())
        digest.update(b"\n")
    return digest.hexdigest()


def syntax_row_id(path: str, index: int, item: dict) -> str:
    return stable_id(
        path,
        "syntax",
        str(index),
        item["kind"],
        item["name"],
        item["owner_fingerprint"],
        item["source_fingerprint"],
    )


def linked_line(value: str, sources: dict[str, Path]) -> str:
    link = source_link(value)
    if link is None or link[0] not in sources:
        return value
    path, line = link
    lines = sources[path].read_text(errors="replace").splitlines()
    if line < 1 or line > len(lines):
        raise RuntimeError(f"source link is outside the file: {value}")
    return f"{value}\0{lines[line - 1].strip()}"


def macro_fingerprints(row: dict, sources: dict[str, Path]) -> tuple[str, str]:
    source = hashlib.sha256()
    for value in (
        row["kind"],
        row["qualified_name"],
        row["visibility"],
        linked_line(row["macro_definition"], sources),
        linked_line(row["source_token"], sources),
    ):
        source.update(value.encode())
        source.update(b"\0")
    owner = hashlib.sha256()
    for value in (row["file"], row["qualified_name"].rsplit("::", 1)[0]):
        owner.update(value.encode())
        owner.update(b"\0")
    return source.hexdigest(), owner.hexdigest()


def macro_row_id(row: dict) -> str:
    return stable_id(
        row["file"],
        "macro-generated",
        row["kind"],
        row["qualified_name"],
        row["macro_definition"],
        row["source_token"],
        row["source_fingerprint"],
    )


def syntax_inventory(path: str, source_path: Path) -> tuple[str, list[dict]]:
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
    entries: list[dict] = []
    owners: list[dict] = []
    tuple_indexes: dict[int, int] = defaultdict(int)

    def visit(node: dict) -> None:
        raw_kind = node.get("kind")
        if raw_kind == "ERROR":
            raise RuntimeError(f"{path}: syntax error at {node['start']}")
        syntax_kind = RAW_SYNTAX_KINDS.get(raw_kind)
        name: str | None = None
        location: dict | None = None

        if syntax_kind is not None:
            if raw_kind == "IMPL":
                name = "impl"
                location = first_token(node, {"IMPL_KW"})
            elif raw_kind == "EXTERN_BLOCK":
                name = "extern_block"
                location = first_token(node, {"EXTERN_KW"})
            elif raw_kind in {"RECORD_FIELD", "TUPLE_FIELD"}:
                name, location = direct_name(node)
                if name is None:
                    owner = next(
                        (
                            parent
                            for parent in reversed(owners)
                            if parent.get("kind") in {"STRUCT", "UNION", "VARIANT"}
                        ),
                        None,
                    )
                    owner_offset = -1 if owner is None else owner["start"][0]
                    name = str(tuple_indexes[owner_offset])
                    tuple_indexes[owner_offset] += 1
                    field_type = next(
                        (
                            child
                            for child in child_nodes(node)
                            if child.get("kind", "").endswith("_TYPE")
                            or child.get("kind") == "NEVER_TYPE"
                        ),
                        None,
                    )
                    location = first_token(field_type or node)
            else:
                name, location = direct_name(node)
                if raw_kind == "CONST" and name is None:
                    location = first_token(node, {"UNDERSCORE"})
                    if location is not None:
                        name = "_"

            if name is None or location is None:
                raise RuntimeError(f"{path}: cannot identify {raw_kind} at {node['start']}")
            body = body_details(node) if raw_kind == "FN" else (False, 0, "", None, None)
            has_body, comment_count, body_fingerprint, body_start, body_end = body
            entries.append(
                {
                    "kind": syntax_kind,
                    "name": name,
                    "line": location["start"][1] + 1,
                    "offset": location["start"][0],
                    "doc_present": direct_doc_present(node, source),
                    "has_body": has_body,
                    "comments": comment_count,
                    "source_fingerprint": fingerprint_tokens(node),
                    "owner_fingerprint": owner_fingerprint(owners),
                    "signature_fingerprint": fingerprint_tokens(
                        node, skip_nodes={"BLOCK_EXPR"}
                    )
                    if raw_kind == "FN"
                    else "",
                    "body_fingerprint": body_fingerprint,
                    "body_start": body_start,
                    "body_end": body_end,
                }
            )

        owners.append(node)
        for child in child_nodes(node):
            if child.get("kind") == "MACRO_CALL" and raw_kind in {
                "ASSOC_ITEM_LIST",
                "ITEM_LIST",
                "SOURCE_FILE",
            }:
                name, location = macro_name(child)
                if name is None or location is None:
                    raise RuntimeError(f"{path}: cannot identify item macro at {child['start']}")
                entries.append(
                    {
                        "kind": "macro_call",
                        "name": name,
                        "line": location["start"][1] + 1,
                        "offset": location["start"][0],
                        "doc_present": direct_doc_present(child, source),
                        "has_body": False,
                        "comments": 0,
                        "source_fingerprint": fingerprint_tokens(child),
                        "owner_fingerprint": owner_fingerprint(owners),
                        "signature_fingerprint": "",
                        "body_fingerprint": "",
                        "body_start": None,
                        "body_end": None,
                    }
                )
            else:
                visit(child)
        owners.pop()

    visit(tree)
    return path, entries


def ledger_syntax_name(row: dict) -> str:
    syntax_kind = SYNTAX_KINDS[row["kind"]]
    if syntax_kind == "impl":
        return "impl"
    if syntax_kind == "extern_block":
        return "extern_block"
    name = row["qualified_name"].rsplit("::", 1)[-1]
    if syntax_kind == "field":
        name = name.rsplit(".", 1)[-1]
    return name


def expected_body_decision(has_body: bool, comments: int) -> str:
    if not has_body:
        return "declaration-only"
    if comments:
        return "explained-by-comments"
    return "no-comment-needed"


def cross_review_scope(primary: str) -> str:
    return {
        "formats-perf-tests": "native-process",
        "native-process-suspend-unwind": "root-python",
        "root-python": "formats-perf-tests",
    }[primary]


def source_link(value: str) -> tuple[str, int] | None:
    path, separator, line = value.rpartition(":")
    if not separator or not line.isdigit():
        return None
    return path, int(line)


def main() -> None:
    if not LEDGER.is_file() or not MANIFEST.is_file():
        fail("the ledger or its manifest is missing")
    if shutil.which("rust-analyzer") is None:
        fail("rust-analyzer is required for the syntax inventory")

    try:
        manifest = rust_documentation_json.loads(MANIFEST.read_text())
    except (json.JSONDecodeError, rust_documentation_json.DuplicateKeyError) as error:
        fail(f"invalid manifest: {error}")
    validate_manifest(manifest)

    try:
        sources = rust_sources()
    except RuntimeError as error:
        fail(str(error))
    recorded_files = manifest.get("files", {})
    if len(sources) != manifest.get("source_file_count"):
        fail("source-file count does not match")
    if set(sources) != set(recorded_files):
        added = sorted(set(sources) - set(recorded_files))
        removed = sorted(set(recorded_files) - set(sources))
        fail(f"source set changed; added={added}, removed={removed}")

    hashes = {path: sha256(source) for path, source in sources.items()}
    changed = [
        path
        for path, file_hash in hashes.items()
        if recorded_files[path].get("sha256") != file_hash
    ]
    if changed:
        fail(f"source changed after review: {', '.join(changed)}")
    if source_tree_hash(hashes) != manifest.get("source_tree_sha256"):
        fail("source-tree digest does not match")
    if sha256(LEDGER) != manifest.get("ledger_sha256"):
        fail("ledger digest does not match")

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

    row_ids = [row["row_id"] for row in rows]
    if len(row_ids) != len(set(row_ids)):
        fail("ledger contains duplicate row IDs")
    if any(row["review_state"] != "checked" for row in rows):
        fail("ledger contains an unchecked declaration")
    if any(not row["kind"] or not row["qualified_name"] for row in rows):
        fail("ledger contains an unnamed declaration")
    if any(row["docs_review"] not in DOCS_REVIEWS for row in rows):
        fail("ledger contains an unknown documentation review")
    if any(row["body_decision"] not in BODY_DECISIONS for row in rows):
        fail("ledger contains an unknown function-body decision")
    if any(row["file"] not in sources for row in rows):
        fail("ledger contains a row outside the source tree")
    for row in rows:
        if row["doc_present"] not in {"yes", "no"}:
            fail(f"unknown documentation presence: {row['row_id']}")
        if (row["doc_present"] == "yes") != (row["docs_review"] == "documented"):
            fail(f"documentation review disagrees with source: {row['row_id']}")
        if not row["source_fingerprint"] or not row["owner_fingerprint"]:
            fail(f"row lacks a source fingerprint: {row['row_id']}")
        try:
            comment_tokens = int(row["internal_comment_tokens"])
        except ValueError:
            fail(f"invalid internal comment count: {row['row_id']}")
        if comment_tokens < 0:
            fail(f"negative internal comment count: {row['row_id']}")
        if row["kind"] in FUNCTION_KINDS:
            if (
                row["body_review"] != "checked"
                or not row["body_decision"]
                or not row["body_review_note"].strip()
                or not row["cross_scope"].strip()
                or not row["signature_fingerprint"]
            ):
                fail(f"function body is unchecked: {row['row_id']}")
            if row["cross_scope"] != cross_review_scope(row["review_scope"]):
                fail(f"function cross-review scope differs: {row['row_id']}")
            if row["body_decision"] != "declaration-only" and not row["body_fingerprint"]:
                fail(f"function body lacks a fingerprint: {row['row_id']}")
        elif row["body_review"] or row["body_decision"] or comment_tokens:
            fail(f"non-function has a body review: {row['row_id']}")
        elif any(
            row[field]
            for field in (
                "signature_fingerprint",
                "body_fingerprint",
                "body_review_note",
                "cross_scope",
            )
        ):
            fail(f"non-function has function-review data: {row['row_id']}")

    syntax_rows: dict[str, list[dict]] = defaultdict(list)
    macro_rows = []
    for row in rows:
        if row["origin"] == "syntax":
            if row["kind"] not in SYNTAX_KINDS:
                fail(f"unknown syntax kind: {row['kind']}")
            syntax_rows[row["file"]].append(row)
        elif row["origin"] == "macro-generated":
            macro_rows.append(row)
            if row["syntax_index"] or row["source_offset"]:
                fail(f"macro row has a syntax position: {row['row_id']}")
            if not row["macro_definition"] or not row["source_token"]:
                fail(f"macro row lacks a source link: {row['row_id']}")
            row_line = int(row["line"])
            row_lines = sources[row["file"]].read_bytes().count(b"\n") + 1
            if row_line < 1 or row_line > row_lines:
                fail(f"macro row has an invalid line: {row['row_id']}")
            token_link = source_link(row["source_token"])
            if token_link is None or token_link[0] not in sources:
                fail(f"macro row has an invalid token link: {row['row_id']}")
            token_lines = sources[token_link[0]].read_bytes().count(b"\n") + 1
            if token_link[1] < 1 or token_link[1] > token_lines:
                fail(f"macro token line is invalid: {row['row_id']}")
            try:
                source_fingerprint, owner_fingerprint = macro_fingerprints(row, sources)
            except RuntimeError as error:
                fail(str(error))
            if row["source_fingerprint"] != source_fingerprint:
                fail(f"macro source fingerprint differs: {row['row_id']}")
            if row["owner_fingerprint"] != owner_fingerprint:
                fail(f"macro owner fingerprint differs: {row['row_id']}")
            if row["row_id"] != macro_row_id(row):
                fail(f"macro row ID differs: {row['row_id']}")
            if row["kind"] in FUNCTION_KINDS:
                if row["signature_fingerprint"] != source_fingerprint:
                    fail(f"macro signature fingerprint differs: {row['row_id']}")
                if row["body_fingerprint"] != source_fingerprint:
                    fail(f"macro body fingerprint differs: {row['row_id']}")
        else:
            fail(f"unknown row origin: {row['origin']}")

    workers = min(32, max(1, os.cpu_count() or 1))
    try:
        with ThreadPoolExecutor(max_workers=workers) as executor:
            parsed = dict(executor.map(lambda item: syntax_inventory(*item), sources.items()))
    except (json.JSONDecodeError, OSError, RuntimeError) as error:
        fail(str(error))

    for path, actual in parsed.items():
        recorded = sorted(syntax_rows.get(path, []), key=lambda row: int(row["syntax_index"]))
        indexes = [int(row["syntax_index"]) for row in recorded]
        if indexes != list(range(len(recorded))):
            fail(f"syntax indexes are not contiguous: {path}")
        if len(recorded) != len(actual):
            fail(f"syntax row count differs for {path}: {len(recorded)} != {len(actual)}")
        for index, (row, item) in enumerate(zip(recorded, actual)):
            identity = (SYNTAX_KINDS[row["kind"]], ledger_syntax_name(row))
            actual_identity = (item["kind"], item["name"])
            if identity != actual_identity:
                fail(
                    f"syntax item {index} differs in {path}: "
                    f"{identity!r} != {actual_identity!r}"
                )
            if row["row_id"] != syntax_row_id(path, index, item):
                fail(f"syntax row ID differs for {path} item {index}")
            if int(row["line"]) != item["line"] or int(row["source_offset"]) != item["offset"]:
                fail(f"syntax location differs for {path} item {index}")
            if row["source_fingerprint"] != item["source_fingerprint"]:
                fail(f"source fingerprint differs for {path} item {index}")
            if row["owner_fingerprint"] != item["owner_fingerprint"]:
                fail(f"owner fingerprint differs for {path} item {index}")
            doc_present = row["doc_present"] == "yes"
            if doc_present != item["doc_present"]:
                fail(f"documentation presence differs for {path} item {index}")
            if row["kind"] in FUNCTION_KINDS:
                if row["body_review"] != "checked":
                    fail(f"function body is unchecked: {path} item {index}")
                if int(row["internal_comment_tokens"]) != item["comments"]:
                    fail(f"internal comment count differs for {path} item {index}")
                if not item["has_body"] and row["body_decision"] != "declaration-only":
                    fail(f"bodyless function decision differs for {path} item {index}")
                if item["has_body"] and row["body_decision"] == "declaration-only":
                    fail(f"function body was classified as absent: {path} item {index}")
                if (
                    row["body_decision"] == "explained-by-comments"
                    and not item["comments"]
                ):
                    fail(f"explained function has no comment: {path} item {index}")
                if row["body_decision"] == "no-comment-needed" and item["comments"]:
                    fail(f"commented function was classified as uncommented: {path} item {index}")
                if row["signature_fingerprint"] != item["signature_fingerprint"]:
                    fail(f"signature fingerprint differs for {path} item {index}")
                if row["body_fingerprint"] != item["body_fingerprint"]:
                    fail(f"body fingerprint differs for {path} item {index}")
            elif row["body_review"] or row["body_decision"]:
                fail(f"non-function has a body review: {path} item {index}")

    local_coverage = manifest.get("macro_rules_coverage", [])
    coverage_keys = [
        (entry.get("file"), entry.get("line"), entry.get("name"))
        for entry in local_coverage
    ]
    syntax_macros = [
        (row["file"], int(row["line"]), ledger_syntax_name(row))
        for row in rows
        if row["origin"] == "syntax" and row["kind"] == "macro_definition"
    ]
    if coverage_keys != syntax_macros:
        fail("local macro coverage does not match the syntax inventory")
    local_counts = Counter(
        row["macro_definition"] for row in macro_rows if source_link(row["macro_definition"])
    )
    for entry in local_coverage:
        key = f"{entry['file']}:{entry['line']}"
        if local_counts[key] != entry.get("generated_rows"):
            fail(f"generated row count differs for {key}")
    external_coverage = manifest.get("external_item_macros", [])
    external_counts = Counter(
        row["macro_definition"] for row in macro_rows if source_link(row["macro_definition"]) is None
    )
    expected_external = Counter(
        {entry.get("definition"): entry.get("generated_rows") for entry in external_coverage}
    )
    if external_counts != expected_external:
        fail("external item-macro coverage does not match")
    if sum(local_counts.values()) + sum(external_counts.values()) != len(macro_rows):
        fail("not every macro-generated row belongs to a reviewed macro")

    rows_by_file = Counter(row["file"] for row in rows)
    syntax_by_file = Counter(row["file"] for row in rows if row["origin"] == "syntax")
    macro_by_file = Counter(row["file"] for row in rows if row["origin"] == "macro-generated")
    for path, entry in recorded_files.items():
        if entry.get("review_state") != "checked":
            fail(f"file is not reviewed: {path}")
        if rows_by_file[path] != entry.get("rows"):
            fail(f"row count changed for {path}")
        if syntax_by_file[path] != entry.get("syntax_rows"):
            fail(f"syntax row count changed for {path}")
        if macro_by_file[path] != entry.get("macro_rows"):
            fail(f"macro row count changed for {path}")

    if len(rows) != manifest.get("row_count"):
        fail("total row count changed")
    if len(macro_rows) != manifest.get("macro_generated_count"):
        fail("macro-generated row count changed")
    function_count = sum(row["kind"] in FUNCTION_KINDS for row in rows)
    if function_count != manifest.get("function_count"):
        fail("function count changed")
    enum_count = sum(row["kind"] == "enum" for row in rows)
    if enum_count != manifest.get("enum_count"):
        fail("enum count changed")
    kind_counts = Counter(row["kind"] for row in rows)
    if dict(sorted(kind_counts.items())) != manifest.get("kind_counts"):
        fail("declaration-kind counts changed")

    print(
        f"checked {len(sources)} Rust files, {len(rows)} declarations, "
        f"{function_count} functions or methods, and {enum_count} enums "
        f"({len(macro_rows)} declarations come from macro expansion)"
    )


if __name__ == "__main__":
    main()
