"""Fixtures shared by the `translate_*` script tests."""

import subprocess
from pathlib import Path

import pytest


@pytest.fixture
def git(tmp_path, monkeypatch):
    """Return `git(*args)` for a new repo in a tmp dir that is also the cwd."""
    monkeypatch.chdir(tmp_path)

    def run(*args: str) -> str:
        cmd = ["git", "-c", "user.name=n", "-c", "user.email=e", *args]
        return subprocess.check_output(cmd, text=True).strip()

    run("init", "-q", "-b", "main")
    return run


@pytest.fixture
def commit(git):
    """Return `commit(files, message)`: write `{path: text}` (None deletes), commit."""

    def run(files: dict[str, str | None], message: str = "edit") -> None:
        for path, text in files.items():
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            if text is None:
                Path(path).unlink()
            else:
                Path(path).write_text(text)
        git("add", "-A")
        git("commit", "-qm", message, "--allow-empty")

    return run
