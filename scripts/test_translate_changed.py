"""Tests for `translate_changed.py` in a real git repo, with `translate_docs.main` faked."""

import json
from pathlib import Path

import pytest
import translate_changed as tc

ONE = "5626abf0f72e58d7a153368ba57db4c673c0e171"  # the git blob id of "one\n"
EDIT = {"docs/a.md": "two\n"}
ZH_FIX = {"i18n/zh/docs/a.md": "zh by hand\n"}
BOT = ZH_FIX | {"i18n/es/docs/a.md": "es by bot\n"}
A = "zh:a es:a"
B = "zh:b es:b"
BEFORE = ["--before", "HEAD~"]
# This git command puts the push on the default branch.
SYNCED = "update-ref refs/remotes/origin/main HEAD"

# fmt: off
CASES = {  # id: (steps: files to commit or a git command, argv, exit code, calls, calls of the next run)
    "edit": ([EDIT], [], 0, A, ""),
    "translation-only": ([ZH_FIX], [], 0, "", ""),
    "translation-deleted": ([{"i18n/zh/docs/a.md": None}], [], 0, "zh:a", ""),
    "new-page": ([{"docs/b.md": "new\n"}], [], 0, B, ""),
    "rename": ([{"docs/a.md": None, "docs/c.md": "one\n"}], [], 0, "zh:c es:c", ""),
    "delete": ([{"docs/a.md": None}], [], 0, "", ""),
    "validation-failure": ([EDIT | {"docs/b.md": "fail\n"}], [], 3, f"{A} {B}", B),
    "crash": ([EDIT | {"docs/b.md": "crash\n"}], [], "crash", "zh:a zh:b", "zh:b"),
    "human-fix-with-edit": ([EDIT | ZH_FIX], BEFORE, 0, "es:a", "zh:a"),
    "human-translation-of-new-page": ([{"docs/b.md": "new\n", "i18n/zh/docs/b.md": "zh\n"}], BEFORE, 0, "es:b", ""),
    "force-push": ([EDIT, BOT, "reset -q --hard origin/main", {"docs/a.md": "3\n"}], ["--before", "ORIG_HEAD"], 0, A, ""),
    "default-branch-manual-run": ([EDIT, SYNCED], [], 0, A, ""),
    "default-branch-push": ([EDIT, SYNCED], BEFORE, 0, A, ""),
    "cancelled-run-on-default-branch": ([EDIT, {"docs/b.md": "new\n"}, SYNCED], BEFORE, 0, f"{A} {B}", ""),
}
# fmt: on


@pytest.fixture
def run(git, commit, monkeypatch):
    """Return `run(*argv)`: `(exit code or "crash", calls as locale:page)`."""
    monkeypatch.setenv("DEEPSEEK_API_KEY", "test")
    files = {"docs/a.md": "one\n"}
    files |= {f"i18n/{loc}/docs/a.md": f"{loc} one\n" for loc in tc.LOCALES}
    records = {loc: {"docs/a.md": ONE} for loc in tc.LOCALES}
    commit(files | {"i18n/sources.json": json.dumps(records)}, "base")
    git("update-ref", "refs/remotes/origin/main", "HEAD")
    git("switch", "-qc", "feat")
    calls = []

    def fake_main(argv: list[str]) -> int:
        _, locale, page = argv
        calls.append(f"{locale}:{page[5:-3]}")
        if "crash" in (text := Path(page).read_text()):
            raise RuntimeError("crash")
        if "fail" in text:
            return 1
        Path("i18n", locale, page).write_text(locale)
        return 0

    monkeypatch.setattr(tc.translate_docs, "main", fake_main)

    def run(*argv: str) -> tuple[int | str, set[str]]:
        calls.clear()
        try:
            return tc.main(list(argv)), set(calls)
        except RuntimeError:
            return "crash", set(calls)

    return run


@pytest.mark.parametrize("steps, argv, rc, calls, later", CASES.values(), ids=CASES)
def test_push_translates_what_needs_it(run, git, commit, steps, argv, rc, calls, later):
    for step in steps:
        if isinstance(step, dict):
            commit(step)
        else:
            git(*step.split())
    assert run(*argv) == (rc, set(calls.split()))

    # the bot commits its output, so the next run only retries unrecorded pages
    commit({}, "docs(i18n): bot")
    assert run()[1] == set(later.split())
    pages = (Path(*p.parts[2:]) for p in Path("i18n").glob("*/docs/*.md"))
    assert all(page.exists() for page in pages)


def test_missing_api_key_skips_translation(run, commit, monkeypatch):
    monkeypatch.delenv("DEEPSEEK_API_KEY")
    commit(EDIT)
    assert run() == (0, set())
