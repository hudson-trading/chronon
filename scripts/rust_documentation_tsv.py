#!/usr/bin/env python3
"""TSV schema checks for Rust documentation proof files."""

from __future__ import annotations

from collections import Counter
from collections.abc import Iterable


def validate_header(
    fieldnames: list[str] | None,
    required: Iterable[str],
    *,
    optional: Iterable[str] = (),
) -> None:
    if fieldnames is None:
        raise ValueError("TSV header is missing")
    counts = Counter(fieldnames)
    duplicates = sorted(name for name, count in counts.items() if count > 1)
    if duplicates:
        raise ValueError(f"duplicate TSV columns: {duplicates}")
    required_set = set(required)
    allowed = required_set | set(optional)
    actual = set(fieldnames)
    missing = sorted(required_set - actual)
    unknown = sorted(actual - allowed)
    if missing or unknown:
        raise ValueError(
            f"TSV columns differ; missing={missing}, unknown={unknown}"
        )


def validate_row(row: dict[str | None, str | list[str] | None], line: int) -> None:
    """Reject rows whose width differs from the checked header."""
    if None in row:
        raise ValueError(f"TSV row {line} has extra fields")
    missing = sorted(name for name, value in row.items() if value is None)
    if missing:
        raise ValueError(f"TSV row {line} has missing fields: {missing}")
