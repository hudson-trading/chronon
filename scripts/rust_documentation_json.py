#!/usr/bin/env python3
"""Strict JSON loading for Rust documentation proof metadata."""

from __future__ import annotations

import json


class DuplicateKeyError(ValueError):
    """A JSON object contains the same key more than once."""


def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise DuplicateKeyError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def loads(value: str) -> object:
    return json.loads(value, object_pairs_hook=reject_duplicate_keys)
