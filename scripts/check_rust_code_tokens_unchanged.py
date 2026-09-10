#!/usr/bin/env python3
"""Check that the documentation pass did not change Rust code tokens."""

from __future__ import annotations

import json
import os
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
BASELINE = "6955477ae56b0b3722cbc054c9bb09d6066fe5dc"
SKIP_DIRS = {".git", ".venv", "target"}


def fail(message: str) -> None:
    raise SystemExit(f"Rust code-token check failed: {message}")


def current_sources() -> list[str]:
    return sorted(
        path.relative_to(ROOT).as_posix()
        for path in ROOT.rglob("*.rs")
        if not any(part in SKIP_DIRS for part in path.relative_to(ROOT).parts)
    )


def baseline_sources() -> list[str]:
    result = subprocess.run(
        ["git", "ls-tree", "-r", "--name-only", BASELINE],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        text=True,
    )
    if result.returncode != 0:
        detail = result.stderr.strip()
        raise RuntimeError(f"cannot list Rust files at {BASELINE}: {detail}")
    return sorted(path for path in result.stdout.splitlines() if path.endswith(".rs"))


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


def code_tokens(path: str, source: bytes) -> list[dict]:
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
    rows: list[dict] = []
    ancestors: list[str] = []

    def visit(node: dict) -> None:
        if node.get("kind") == "ERROR":
            raise RuntimeError(f"{path}: syntax error at {node['start']}")
        ancestors.append(node.get("kind", ""))
        for child in node.get("children", []):
            if child.get("type") == "Node":
                visit(child)
            elif child.get("kind") not in {"COMMENT", "WHITESPACE"}:
                rows.append(
                    {
                        "kind": child.get("kind"),
                        "text": child.get("text"),
                        "line": child["start"][1] + 1,
                        "ancestors": tuple(ancestors),
                    }
                )
        ancestors.pop()

    visit(tree)
    return rows


def identity(token: dict) -> tuple[str, str]:
    return token["kind"], token["text"]


def is_doc_formatting_comma(tokens: list[dict], index: int) -> bool:
    token = tokens[index]
    return (
        token["kind"] == "COMMA"
        and index + 1 < len(tokens)
        and tokens[index + 1]["kind"] == "R_CURLY"
        and "RECORD_FIELD_LIST" in token["ancestors"]
        and "VARIANT" in token["ancestors"]
    )


def compare_file(path: str) -> tuple[int, int, list[int]]:
    original = code_tokens(path, baseline_source(path))
    current = code_tokens(path, (ROOT / path).read_bytes())
    old_index = 0
    new_index = 0
    inserted_commas: list[int] = []

    while old_index < len(original) and new_index < len(current):
        if identity(original[old_index]) == identity(current[new_index]):
            old_index += 1
            new_index += 1
            continue
        if is_doc_formatting_comma(current, new_index):
            inserted_commas.append(current[new_index]["line"])
            new_index += 1
            continue
        old = original[old_index]
        new = current[new_index]
        raise RuntimeError(
            f"{path}: code differs near original line {old['line']} and "
            f"current line {new['line']}: {identity(old)!r} != {identity(new)!r}"
        )

    while new_index < len(current) and is_doc_formatting_comma(current, new_index):
        inserted_commas.append(current[new_index]["line"])
        new_index += 1
    if old_index != len(original) or new_index != len(current):
        old = identity(original[old_index]) if old_index < len(original) else None
        new = identity(current[new_index]) if new_index < len(current) else None
        raise RuntimeError(f"{path}: code-token tail differs: {old!r} != {new!r}")
    return len(original), len(current), inserted_commas


def main() -> None:
    current = current_sources()
    baseline = baseline_sources()
    if current != baseline:
        added = sorted(set(current) - set(baseline))
        removed = sorted(set(baseline) - set(current))
        fail(f"Rust source set changed; added={added}, removed={removed}")

    workers = min(32, max(1, os.cpu_count() or 1))
    try:
        with ThreadPoolExecutor(max_workers=workers) as executor:
            results = dict(zip(current, executor.map(compare_file, current)))
    except (json.JSONDecodeError, OSError, RuntimeError) as error:
        fail(str(error))

    original_count = sum(result[0] for result in results.values())
    current_count = sum(result[1] for result in results.values())
    comma_sites = [
        f"{path}:{line}"
        for path, (_, _, lines) in results.items()
        for line in lines
    ]
    print(
        f"checked {len(current)} Rust files and {original_count} baseline code tokens; "
        f"the current tree adds {current_count - original_count} "
        f"record-variant trailing commas"
    )
    if comma_sites:
        print("allowed formatting commas: " + ", ".join(comma_sites))


if __name__ == "__main__":
    main()
