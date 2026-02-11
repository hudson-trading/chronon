#!/usr/bin/env bash
#
# build_dpkg_trixie.sh -- Build a Debian package for Debian Trixie
#
# Usage:
#   ./build_dpkg_trixie.sh [OPTIONS] [SOURCE_DIR]
#
# See --help for options.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRIPT_NAME="$(basename "$0")"
DEFAULT_IMAGE="debian:trixie"

source "$SCRIPT_DIR/dpkg_common.sh"

dpkg_parse_args "$@"
dpkg_validate
dpkg_build
