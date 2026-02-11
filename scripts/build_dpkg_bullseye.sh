#!/usr/bin/env bash
#
# build_dpkg_bullseye.sh -- Build a Debian package for Debian Bullseye
#
# Rust is installed via rustup during the build (Bullseye ships Rust 1.48
# which is too old).  The toolchain version is controlled by RUST_VERSION
# in debian/rules.
#
# Usage:
#   ./build_dpkg_bullseye.sh [OPTIONS] [SOURCE_DIR]
#
# See --help for options.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SCRIPT_NAME="$(basename "$0")"
DEFAULT_IMAGE="debian:bullseye"

source "$SCRIPT_DIR/dpkg_common.sh"

dpkg_parse_args "$@"
dpkg_validate
dpkg_build
