#!/usr/bin/env python3
"""Regression tests for strict proof-manifest JSON loading."""

from __future__ import annotations

import unittest

import rust_documentation_json


class StrictJsonTests(unittest.TestCase):
    def test_unique_keys_are_accepted(self) -> None:
        self.assertEqual(
            rust_documentation_json.loads('{"state": "checked"}'),
            {"state": "checked"},
        )

    def test_duplicate_keys_are_rejected(self) -> None:
        with self.assertRaisesRegex(
            rust_documentation_json.DuplicateKeyError, "duplicate JSON key: state"
        ):
            rust_documentation_json.loads(
                '{"state": "pending", "state": "checked"}'
            )


if __name__ == "__main__":
    unittest.main()
