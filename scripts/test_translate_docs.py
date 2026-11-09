"""Offline tests for `translate_docs.py`, with fake OpenAI clients in a git repo."""

from pathlib import Path
from types import SimpleNamespace

import pytest
import translate_docs as t
from openai import APIError

# The fence holds a fake heading and an avoided term, which both checks must skip.
FENCE = "```\n## 坏\n```\n"
ENGLISH = f"# T\n\n## S\ntext\n{FENCE}\n## U\nmore\n"
SEED = f"# 甲 {{ #t }}\n\n## 乙 {{ #s }}\n旧S\n{FENCE}\n## 丙 {{ #u }}\n旧U\n"
GOOD = SEED.replace("旧", "文本")
WRAPPED = GOOD.replace("文本", "文\n本")  # A soft wrap between CJK characters.
IDS = '<h1 id="t"></h1><h2 id="s"></h2><h2 id="u"></h2>'
API_ERROR = APIError("boom", request=None, body=None)
INVALID = [
    pytest.param(GOOD.replace("甲", "坏"), "avoided term 坏", id="avoided-term"),
    pytest.param(GOOD.replace(" { #t }", ""), "has no { #id }", id="no-anchor"),
    pytest.param(GOOD.replace("#s", "#x"), "anchor is #x", id="wrong-anchor"),
    pytest.param(GOOD + "```\n", "fence lines, got 3", id="fence-count"),
    pytest.param(GOOD + "## 丁 { #z }\n", "headings, got 4", id="heading-count"),
]


class FakeClient:
    """This client replays replies: a str, a `(str, finish_reason)` pair or an error."""

    def __init__(self, *replies):
        self.replies, self.prompts = list(replies), []
        self.chat = self.completions = self

    def create(self, messages, **_):
        self.system, prompt = (m["content"] for m in messages)
        self.prompts.append(prompt)
        reply = self.replies.pop(0)
        if isinstance(reply, Exception):
            raise reply
        text, finish = reply if isinstance(reply, tuple) else (reply, "stop")
        message = SimpleNamespace(content=text)
        choice = SimpleNamespace(finish_reason=finish, message=message)
        return SimpleNamespace(choices=[choice])


@pytest.fixture
def translate(commit, monkeypatch):
    """Return `translate(*args, replies)`, which runs `main` for `zh`."""
    glossary = "keep: [Chronon]\ntranslate: {zh: {text: 文本}}\navoid: {zh: [坏]}\n"
    files = {"i18n/glossary.yml": glossary, "i18n/prompt.md": "sys"}
    files |= {"i18n/zh/docs/a.md": SEED, "docs/a.md": ENGLISH, "docs/index.md": ENGLISH}
    files |= {"site/a/index.html": IDS, "site/index.html": IDS}
    commit(files)
    monkeypatch.setenv("DEEPSEEK_API_KEY", "deepseek")

    def run(*args, replies):
        client = FakeClient(*replies)
        monkeypatch.setattr(t, "OpenAI", lambda **_: client)
        return t.main(["--locale", "zh", *args]), client

    return run


def read(page: str) -> str:
    return Path(f"i18n/zh/docs/{page}.md").read_text()


@pytest.mark.parametrize("fixed", [True, False], ids=["retry-ok", "retry-fails"])
@pytest.mark.parametrize(("bad", "problem"), INVALID)
def test_invalid_draft_is_retried_once_then_page_kept(translate, bad, problem, fixed):
    replies = [bad, GOOD if fixed else bad, GOOD]
    rc, model = translate("docs/a.md", "docs/index.md", replies=replies)
    assert problem in model.prompts[1] and "as written: Chronon" in model.system
    assert "- text: 文本" in model.system
    assert (rc, read("a"), read("index")) == (
        (0, GOOD, GOOD) if fixed else (1, SEED, GOOD)
    )


@pytest.mark.parametrize("failure", [(GOOD, "length"), API_ERROR], ids=["cut", "error"])
def test_failed_call_keeps_old_page_and_continues(translate, failure):
    rc, *_ = translate("docs/a.md", "docs/index.md", replies=[failure, WRAPPED])
    assert (rc, read("a"), read("index")) == (1, SEED, GOOD)


def test_long_page_is_sent_in_chunks(translate, commit):
    commit({"docs/index.md": ENGLISH.replace("more", "x" * t.CHUNK_CHARS)})
    head, tail = GOOD.split("\n\n## 丙")
    rc, model = translate("docs/index.md", replies=[head + "\n", "## 丙" + tail])
    assert (rc, read("index")) == (0, GOOD)
    assert "x" * 99 in model.prompts[1] and "## U" not in model.prompts[0]
