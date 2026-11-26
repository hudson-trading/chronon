#!/usr/bin/env bash
set -euo pipefail
uv_bin="$1"
root="$2"
version="$3"
shift 3
export UV_PYTHON_INSTALL_DIR="$root/pythons"
export UV_CACHE_DIR="$root/cache"
export UV_DEFAULT_INDEX=https://pypi.org/simple
export UV_PYTHON_DOWNLOADS=never
export AUDIT_UV="$uv_bin"
export AUDIT_PYTHON="$version"
export PYTHONUNBUFFERED=1
cd "$root"
"$uv_bin" tool run --no-config --managed-python --python "$version" --no-build \
  --from chronon-profiler==0.17.1 chronon --version
"$uv_bin" run --no-config --no-project --managed-python --python "$version" --no-build \
  --with 'chronon-profiler[jupyter]==0.17.1' python "$root/check_uv.py" "$@"

