#!/usr/bin/env python3
"""Translate the English pages that changed since their last translation.

`i18n/sources.json` records, per locale and page, the git blob of the English
page that the committed translation was made from. A page is translated only
when its English blob differs from that record. Re-running after a force-push,
an amend, or a cancelled run therefore repeats no work. Usage:

    scripts/translate_changed.py --before SHA --after SHA --default-branch main
"""

import argparse
import json
import os
import subprocess
import sys
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path
from typing import NamedTuple

import translate_docs

LOCALES = tuple(translate_docs.LOCALE_NAMES)
SOURCES = Path("i18n/sources.json")


class Job(NamedTuple):
    """One page to translate into one locale, and the English blob it comes from."""

    locale: str
    page: str
    blob: str


def plan(
    pages: Iterable[str],
    blobs: Mapping[str, str],
    sources: dict,
    corrected: set[tuple[str, str]],
) -> tuple[list[Job], list[str]]:
    """Decide which (locale, page) pairs need translating.

    `corrected` holds the `(locale, page)` pairs whose translation a human edited
    in this push.
    """
    jobs, notes = [], []
    for locale in LOCALES:
        for page in pages:
            recorded = sources.get(locale, {}).get(page)
            if recorded == blobs[page]:
                notes.append(f"{locale}/{page}: already translated from this English")
            elif (locale, page) in corrected:
                notes.append(f"{locale}/{page}: edited by a human in this push")
            else:
                jobs.append(Job(locale, page, blobs[page]))
    return jobs, notes


def git(*args: str) -> str | None:
    result = subprocess.run(["git", *args], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None


def changed(before: str, after: str, pathspecs: Sequence[str]) -> list[str]:
    # Without --no-renames a moved page shows as R and the filter drops it.
    out = git(
        "diff", "--no-renames", "--name-only", "--diff-filter=AM", before, after,
        "--", *pathspecs,
    )  # fmt: skip
    return out.split() if out else []


def remove_orphans(sources: dict) -> None:
    """Delete translations and records whose English page no longer exists.

    A record whose translation was deleted goes too, so the page is translated again.
    """
    for locale in LOCALES:
        root = Path("i18n", locale)
        pages = {p.relative_to(root).as_posix() for p in root.glob("docs/**/*.md")}
        for page in sorted(pages | set(sources.get(locale, {}))):
            if page not in pages or not Path(page).exists():
                sources.get(locale, {}).pop(page, None)
            if not Path(page).exists():
                (root / page).unlink(missing_ok=True)
                print(f"{locale}/{page}: removed, its English page is gone")


def candidate_pages(before: str | None, after: str, default_branch: str) -> list[str]:
    """Return English pages that may need translating.

    On a feature branch this is every page changed since the default branch,
    so a skipped or cancelled run is caught up by the next one.
    """
    base = git("merge-base", f"origin/{default_branch}", after)
    if base == git("rev-parse", after) and before:
        base = before
    # The changelog is an HTML snippet with no Markdown headings to anchor.
    pages = ["docs/*.md", ":!docs/changelog.md"]
    return changed(base, after, pages) if base else []


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--before", help="commit before the push, if any")
    parser.add_argument("--after", default="HEAD")
    parser.add_argument("--default-branch", default="main", metavar="BRANCH")
    args = parser.parse_args(argv)

    before = args.before
    if before and git("merge-base", "--is-ancestor", before, args.after) is None:
        before = None  # Missing, or a force-push: not this push's own edits.
    sources = json.loads(SOURCES.read_text()) if SOURCES.exists() else {}
    # Recorded pages are rechecked too, so the next run catches up after a
    # cancelled run on the default branch or a deleted translation.
    known = {page for per_locale in sources.values() for page in per_locale}
    remove_orphans(sources)
    candidates = candidate_pages(before, args.after, args.default_branch)
    pages = sorted({*candidates, *filter(os.path.exists, known)})
    blobs = {page: git("rev-parse", f"{args.after}:{page}") or "" for page in pages}
    edits = changed(before, args.after, ["i18n/*/docs/*"]) if before else []
    corrected = {(locale, page) for _, locale, page in (e.split("/", 2) for e in edits)}
    jobs, notes = plan(pages, blobs, sources, corrected)
    for note in notes:
        print(note)

    # A human translation of an unrecorded page records the current English.
    # A stale record is kept, so the next run translates the page again.
    for locale, page in corrected:
        blob = git("rev-parse", f"{args.after}:{page}")
        if blob and page not in sources.get(locale, {}):
            sources.setdefault(locale, {})[page] = blob
    if jobs and not os.environ.get("DEEPSEEK_API_KEY"):
        print("DEEPSEEK_API_KEY is not set; skipping translation")
        jobs = []
    failed = 0
    try:
        for job in jobs:
            if translate_docs.main(["--locale", job.locale, job.page]) == 0:
                sources.setdefault(job.locale, {})[job.page] = job.blob
            else:
                failed += 1
    finally:
        # A crash still saves the records of the pages that passed before it.
        SOURCES.write_text(json.dumps(sources, indent=2, sort_keys=True) + "\n")
    return 3 if failed else 0


if __name__ == "__main__":
    # Exit code 3 means some pages failed validation; a crash exits 1.
    sys.exit(main())
