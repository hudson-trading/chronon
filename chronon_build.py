"""PEP 517 backend: add both native commands to Maturin's Python API wheel."""

import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path

import maturin

ROOT = Path(__file__).resolve().parent
COMMANDS = {"chronon", "chronon-query"}
SCRIPTS = ROOT / "build/chronon.data/scripts"
SCRIPTS.mkdir(parents=True, exist_ok=True)

get_requires_for_build_wheel = maturin.get_requires_for_build_wheel
get_requires_for_build_editable = maturin.get_requires_for_build_editable
get_requires_for_build_sdist = maturin.get_requires_for_build_sdist
prepare_metadata_for_build_wheel = maturin.prepare_metadata_for_build_wheel
build_sdist = maturin.build_sdist


def _build_commands(config_settings):
    if shutil.which("cargo") is None:
        raise RuntimeError("Install Rust and Cargo before a Chronon source build.")
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument("--profile", default="release")
    parser.add_argument("--target", default=os.environ.get("CARGO_BUILD_TARGET"))
    options, _ = parser.parse_known_args(
        maturin.get_maturin_pep517_args(config_settings)
    )
    command = [
        "cargo",
        "build",
        "--locked",
        "--package",
        "chronon-profiler",
        "--bins",
        "--profile",
        options.profile,
        "--message-format=json-render-diagnostics",
    ]
    if options.target:
        command.extend(["--target", options.target])
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True)
    if result.returncode:
        print(result.stdout)
        result.check_returncode()
    binaries = {}
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item.get("reason") != "compiler-artifact" or not item.get("executable"):
            continue
        name = item["target"]["name"]
        if name in binaries:
            raise RuntimeError(f"Cargo produced more than one {name} executable")
        binaries[name] = Path(item["executable"])
    if binaries.keys() != COMMANDS:
        raise RuntimeError(f"Expected {sorted(COMMANDS)}, got {sorted(binaries)}")
    # Maturin includes every file in this directory, even from earlier builds.
    unexpected = {path.name for path in SCRIPTS.iterdir()} - COMMANDS
    if unexpected:
        raise RuntimeError(
            f"Remove unexpected files from {SCRIPTS}: {sorted(unexpected)}"
        )
    for name, executable in binaries.items():
        shutil.copy2(executable, SCRIPTS / name)


def build_wheel(wheel_directory, config_settings=None, metadata_directory=None):
    _build_commands(config_settings)
    return maturin.build_wheel(wheel_directory, config_settings, metadata_directory)


def build_editable(wheel_directory, config_settings=None, metadata_directory=None):
    _build_commands(config_settings)
    return maturin.build_editable(wheel_directory, config_settings, metadata_directory)
