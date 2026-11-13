#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 ]]; then
  echo "usage: $0 [build|serve] [extra args...]"
  exit 1
fi

cmd="$1"
shift

case "$cmd" in
  build|serve)
    uv run --python .venv/bin/python python -m zensical "$cmd" "$@"
    if [[ "$cmd" == build ]]; then
      cp LICENSE THIRD_PARTY_NOTICES.txt site/
      cp -R LICENSES site/
    fi
    ;;
  *)
    echo "unknown command: $cmd"
    echo "expected one of: build, serve"
    exit 2
    ;;
esac
