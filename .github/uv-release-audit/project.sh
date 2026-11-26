#!/usr/bin/env bash
set -euo pipefail
uv_bin="$1"
audit="$2"
uvx_bin="$(dirname "$uv_bin")/uvx"
export UV_PYTHON_INSTALL_DIR="$audit/pythons"
export UV_CACHE_DIR="$audit/cache"
export UV_TOOL_DIR="$audit/tools"
export UV_TOOL_BIN_DIR="$audit/tool-bin"
export UV_DEFAULT_INDEX=https://pypi.org/simple
export UV_PYTHON_DOWNLOADS=never
mkdir -p "$audit/project" "$UV_TOOL_BIN_DIR"
cd "$audit/project"
"$uv_bin" init --no-config --bare --no-workspace --python 3.14
"$uv_bin" add --no-config --managed-python --no-build 'chronon-profiler[jupyter]==0.17.1'
"$uv_bin" lock --no-config --check
"$uv_bin" run --no-config --locked --managed-python chronon --version
"$uv_bin" run --no-config --locked --managed-python python -c '
import chronon, os, sys
from pathlib import Path
assert chronon.__version__ == "0.17.1"
assert Path(sys._base_executable).resolve().is_relative_to(Path(os.environ["UV_PYTHON_INSTALL_DIR"]).resolve())
print("Locked uv project imports Chronon with uv-managed Python")
'
"$uvx_bin" --no-config --managed-python --python 3.14 --no-build \
  --from chronon-profiler==0.17.1 chronon --version
"$uv_bin" tool install --no-config --managed-python --python 3.14 --no-build chronon-profiler==0.17.1
test "$("$UV_TOOL_BIN_DIR/chronon" --version)" = "chronon 0.17.1"
"$uv_bin" tool list --no-config

