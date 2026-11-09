#!/usr/bin/env python3
"""Translate English docs pages into `i18n/<locale>/docs/` with DeepSeek.

The English site must already be built into `site/`, because heading ids are
read from it. Usage:

    DEEPSEEK_API_KEY=... uv run --with openai --with pyyaml \\
        scripts/translate_docs.py --locale zh docs/guide/tutorial.md

Set `TRANSLATE_MODEL` and `TRANSLATE_BASE_URL` to use another OpenAI-compatible API.
"""

import argparse
import os
import re
import sys
from collections.abc import Iterator, Sequence
from pathlib import Path
from typing import NamedTuple

import yaml
from openai import APIError, OpenAI

MODEL = os.environ.get("TRANSLATE_MODEL", "deepseek-chat")
BASE_URL = os.environ.get("TRANSLATE_BASE_URL", "https://api.deepseek.com")
# deepseek-chat stops at 8K output tokens, so pages are sent in pieces.
MAX_TOKENS = 8192
CHUNK_CHARS = 12000
LOCALE_NAMES = {"zh": "Simplified Chinese", "es": "neutral international Spanish"}
FENCE = re.compile(r"^\s*(```|~~~)")
HEADING = re.compile(r"^#{1,6}\s+\S")
ANCHOR = re.compile(r"\{\s*#([^\s}]+)[^}]*\}\s*$")
HTML_HEADING_ID = re.compile(r'<h[1-6][^>]*\bid="([^"]+)"')
CJK = r"[\u3000-\u303f\u4e00-\u9fff\uff00-\uffef]"


def walk(markdown: str) -> Iterator[tuple[str, bool]]:
    """Yield each line, with its newline, and whether it is part of a code fence."""
    in_fence = False
    for line in markdown.splitlines(keepends=True):
        fence = bool(FENCE.match(line))
        in_fence ^= fence
        yield line, in_fence or fence


def headings(markdown: str) -> list[str]:
    return [line for line, code in walk(markdown) if not code and HEADING.match(line)]


def fences(markdown: str) -> int:
    return sum(bool(FENCE.match(line)) for line in markdown.splitlines())


def join_cjk_lines(markdown: str) -> str:
    """Join lines that break between two CJK characters.

    Markdown renders a soft line break as a space, which shows up as a stray
    space in the middle of a Chinese sentence.
    """
    out: list[str] = []
    for line, code in walk(markdown):
        if not code and out and re.search(f"{CJK}\n$", out[-1]):
            if re.match(rf"\s*{CJK}", line):
                out[-1] = out[-1][:-1] + line.lstrip()
                continue
        out.append(line)
    return "".join(out)


def chunks(markdown: str) -> list[str]:
    """Split a page before `## ` headings into chunks of whole sections."""
    sections = [""]
    for line, code in walk(markdown):
        if not code and line.startswith("## ") and sections[-1]:
            sections.append("")
        sections[-1] += line
    out: list[str] = []
    for section in sections:
        if out and len(out[-1]) + len(section) <= CHUNK_CHARS:
            out[-1] += section
        else:
            out.append(section)
    return out


def glossary_prompt(glossary: dict, locale: str) -> str:
    """Render the glossary for one locale. Its `translate` entries override `keep`."""
    translate = glossary.get("translate", {}).get(locale, {})
    keep = [*glossary["keep"], *glossary.get("keep_locale", {}).get(locale, [])]
    keep = [term for term in keep if term not in translate]
    lines = [
        "## Glossary",
        f"Keep these terms in English exactly as written: {', '.join(keep)}",
    ]
    if translate:
        lines += ["Translate these terms this way:"]
        lines += [f"- {english}: {target}" for english, target in translate.items()]
    if avoid := glossary.get("avoid", {}).get(locale):
        lines.append(f"Never write: {', '.join(avoid)}")
    return "\n".join(lines)


def validate(
    english: str, translated: str, ids: Sequence[str], avoid: Sequence[str] = ()
) -> list[str]:
    """Return the problems that make a translation unsafe to publish."""
    prose = "".join(
        re.sub(r"`[^`]*`", "", line) for line, code in walk(translated) if not code
    )
    problems = [f"uses avoided term {term}" for term in avoid if term in prose]
    if (want := fences(english)) != (got := fences(translated)):
        problems.append(f"expected {want} code fence lines, got {got}")
    lines = headings(translated)
    if len(lines) != len(ids):
        problems.append(f"expected {len(ids)} headings, got {len(lines)}")
    for index, (line, want) in enumerate(zip(lines, ids), start=1):
        if not (match := ANCHOR.search(line)):
            problems.append(f"heading {index} has no {{ #id }} anchor: {line.strip()}")
        elif match[1] != want:
            problems.append(f"heading {index} anchor is #{match[1]}, expected #{want}")
    return problems


def built_page(site: Path, page: Path) -> Path:
    """Map `docs/guide/tutorial.md` to `site/guide/tutorial/index.html`."""
    relative = page.relative_to("docs").with_suffix("")
    if relative.name == "index":
        relative = relative.parent
    return site / relative / "index.html"


class Writer(NamedTuple):
    """The client and settings shared by every chunk of one run."""

    client: OpenAI
    system: str
    locale: str
    avoid: Sequence[str]

    def ask(self, prompt: str) -> str:
        # DeepSeek recommends 1.3 for translation. Other providers may cap it at 1.
        extra = {"temperature": 1.3} if MODEL.startswith("deepseek") else {}
        messages = [
            {"role": "system", "content": self.system},
            {"role": "user", "content": prompt},
        ]
        response = self.client.chat.completions.create(
            model=MODEL, max_tokens=MAX_TOKENS, messages=messages, **extra
        )
        choice = response.choices[0]
        if choice.finish_reason != "stop":
            raise RuntimeError(f"{MODEL} stopped early: {choice.finish_reason}")
        text = (choice.message.content or "").strip() + "\n"
        return join_cjk_lines(text) if self.locale == "zh" else text

    def translate(self, label: str, english: str, ids: Sequence[str]) -> str:
        """Translate one chunk, retrying once with the problems listed."""
        anchors = "\n".join(f"{i}. {heading_id}" for i, heading_id in enumerate(ids, 1))
        prompt = (
            f"Translate this page into {LOCALE_NAMES[self.locale]}.\n\n"
            f"Heading anchors, in order:\n{anchors}\n\n<page>\n{english}\n</page>"
        )
        draft = self.ask(prompt)
        if problems := validate(english, draft, ids, self.avoid):
            draft = self.ask(
                f"{prompt}\n\nYour previous attempt failed: {'; '.join(problems)}"
            )
            if problems := validate(english, draft, ids, self.avoid):
                raise RuntimeError(f"{label}: {'; '.join(problems)}")
        return draft


def translate_page(writer: Writer, label: str, english: str, ids: Sequence[str]) -> str:
    parts, offset = [], 0
    for index, chunk in enumerate(chunks(english), 1):
        count = len(headings(chunk))
        chunk_ids = ids[offset : offset + count]
        parts.append(writer.translate(f"{label} chunk {index}", chunk, chunk_ids))
        offset += count
    return "\n".join(parts)


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--locale", required=True, choices=sorted(LOCALE_NAMES))
    parser.add_argument("--site", type=Path, default=Path("site"), metavar="DIR")
    parser.add_argument("--prompt", type=Path, default=Path("i18n/prompt.md"))
    parser.add_argument("--glossary", type=Path, default=Path("i18n/glossary.yml"))
    parser.add_argument("pages", nargs="+", type=Path, metavar="docs/PAGE.md")
    args = parser.parse_args(argv)

    if not (key := os.environ.get("DEEPSEEK_API_KEY")):
        parser.error("DEEPSEEK_API_KEY is not set")
    glossary = yaml.safe_load(args.glossary.read_text())
    writer = Writer(
        client=OpenAI(api_key=key, base_url=BASE_URL),
        system=f"{args.prompt.read_text()}\n{glossary_prompt(glossary, args.locale)}\n",
        locale=args.locale,
        avoid=glossary.get("avoid", {}).get(args.locale, []),
    )
    failed = 0
    for page in args.pages:
        english = page.read_text()
        ids = HTML_HEADING_ID.findall(built_page(args.site, page).read_text())
        target = Path("i18n", args.locale) / page
        try:
            translated = translate_page(writer, str(target), english, ids)
            problems = validate(english, translated, ids)
        except (RuntimeError, APIError) as error:
            problems = [str(error)]
        if problems:
            failed += 1
            print(f"{target}: kept previous version: {'; '.join(problems)}")
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(translated)
        print(f"{target}: updated")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
