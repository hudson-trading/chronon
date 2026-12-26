"""Check the installed commands, Python API, and Jupyter extension outside the source tree."""

import json
import shutil
import subprocess
import sys
import sysconfig
import tempfile
from importlib.metadata import version
from pathlib import Path

from IPython.terminal.interactiveshell import TerminalInteractiveShell

import chronon
from chronon import _native

assert chronon.__version__ == version("chronon-profiler")
assert "site-packages" in Path(chronon.__file__).parts
assert "site-packages" in Path(_native.__file__).parts
assert callable(chronon.is_python_process)
scripts = Path(sysconfig.get_path("scripts"))
for name in ("chronon", "chronon-query"):
    binary = scripts / name
    installed = shutil.which(name)
    assert installed and binary.samefile(installed), f"expected {binary} on PATH"
    reported = subprocess.check_output([binary, "--version"], text=True).strip()
    assert reported == f"{name} {chronon.__version__}", reported
shell = TerminalInteractiveShell.instance()
shell.extension_manager.load_extension("chronon")
assert shell.find_cell_magic("profile")
# Stock CPython 3.12 lacks the debug offsets that live capture needs.
if sys.version_info < (3, 13):
    print(
        "Command and API installation passed. Live capture needs patched CPython 3.12."
    )
    sys.exit(0)
with tempfile.TemporaryDirectory() as directory:
    output = Path(directory) / "profile.bin"
    subprocess.run(
        [
            *(["sudo", "-n"] if sys.platform == "darwin" else []),
            scripts / "chronon",
            "run",
            "-f",
            "binary",
            "-o",
            str(output),
            "--",
            sys.executable,
            "-c",
            "import time; end = time.monotonic() + 1; "
            "exec('while time.monotonic() < end: sum(range(10000))')",
        ],
        check=True,
    )
    samples = chronon.read_profile(str(output)).sample_count
    assert samples > 0
    summary = json.loads(
        subprocess.check_output([scripts / "chronon-query", "summary", output])
    )
    assert summary["counts"]["samples"] == samples
print(
    f"Installed commands, Python API, and Jupyter extension passed for {chronon.__version__}"
)
