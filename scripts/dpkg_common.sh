#!/usr/bin/env bash
#
# dpkg_common.sh -- Shared functions for Debian package builds in Podman
#
# Source this file from a distro-specific build script after setting:
#   DEFAULT_IMAGE   -- container image (e.g. debian:trixie)
#   SCRIPT_NAME     -- display name for usage text
#

# ── Argument parsing ────────────────────────────────────────────────

dpkg_parse_args() {
    SOURCE_DIR=""
    OUTPUT_DIR="./output"
    SIGN=false
    BUILD_TYPE="-b"
    RUN_LINTIAN=false
    JOBS=""
    IMAGE="${DEFAULT_IMAGE:?DEFAULT_IMAGE must be set before sourcing dpkg_common.sh}"
    KEEP=false

    while [[ $# -gt 0 ]]; do
        case "$1" in
            -o|--output)   OUTPUT_DIR="$2"; shift 2 ;;
            -s|--sign)     SIGN=true; shift ;;
            -S|--source)   BUILD_TYPE="-F"; shift ;;
            -l|--lintian)  RUN_LINTIAN=true; shift ;;
            -j|--jobs)     JOBS="$2"; shift 2 ;;
            -i|--image)    IMAGE="$2"; shift 2 ;;
            -k|--keep)     KEEP=true; shift ;;
            -h|--help)     dpkg_usage ;;
            -*)            echo "Unknown option: $1" >&2; dpkg_usage ;;
            *)             SOURCE_DIR="$1"; shift ;;
        esac
    done
}

dpkg_usage() {
    cat <<EOF
Usage: ${SCRIPT_NAME:-$0} [OPTIONS] SOURCE_DIR

Options:
  -o, --output DIR      Output directory for .deb files (default: ./output)
  -s, --sign            Sign the package (requires GPG key)
  -S, --source          Full source+binary build (default: binary-only)
  -l, --lintian         Run lintian after build
  -j, --jobs N          Parallel build jobs (default: nproc)
  -i, --image IMAGE     Container image to use (default: ${DEFAULT_IMAGE})
  -k, --keep            Keep the container after build (for debugging)
  -h, --help            Show this help message

Examples:
  ${SCRIPT_NAME:-$0} ./my-package
  ${SCRIPT_NAME:-$0} -o ./debs -l -j4 ./my-package
  ${SCRIPT_NAME:-$0} --source --sign ./my-package
EOF
    exit 0
}

# ── Validation ──────────────────────────────────────────────────────

dpkg_validate() {
    if [[ -z "$SOURCE_DIR" ]]; then
        echo "Error: No source directory specified." >&2
        echo "Usage: ${SCRIPT_NAME:-$0} [OPTIONS] SOURCE_DIR" >&2
        exit 1
    fi

    SOURCE_DIR="$(realpath "$SOURCE_DIR")"

    if [[ ! -d "$SOURCE_DIR/debian" ]]; then
        echo "Error: No debian/ directory found in $SOURCE_DIR" >&2
        exit 1
    fi

    if [[ ! -d "$SOURCE_DIR/.git" ]]; then
        echo "Error: $SOURCE_DIR is not a git repository." >&2
        echo "git archive is used to export a clean source tree." >&2
        exit 1
    fi

    if ! command -v podman &>/dev/null; then
        echo "Error: Podman is not installed." >&2
        exit 1
    fi
}

# ── Build ───────────────────────────────────────────────────────────

dpkg_build() {
    local PACKAGE_NAME PACKAGE_VERSION
    PACKAGE_NAME=$(dpkg-parsechangelog -l "$SOURCE_DIR/debian/changelog" -S Source 2>/dev/null || basename "$SOURCE_DIR")
    PACKAGE_VERSION=$(dpkg-parsechangelog -l "$SOURCE_DIR/debian/changelog" -S Version 2>/dev/null || echo "unknown")

    mkdir -p "$OUTPUT_DIR"
    OUTPUT_DIR="$(realpath "$OUTPUT_DIR")"

    echo "Package:    $PACKAGE_NAME"
    echo "Version:    $PACKAGE_VERSION"
    echo "Source:     $SOURCE_DIR"
    echo "Output:     $OUTPUT_DIR"
    echo "Image:      $IMAGE"
    echo "Build type: $BUILD_TYPE"
    echo "Sign:       $SIGN"
    echo "Lintian:    $RUN_LINTIAN"
    echo ""

    local DPKG_FLAGS="$BUILD_TYPE"

    if [[ "$SIGN" == false ]]; then
        DPKG_FLAGS+=" -us -uc"
    fi

    if [[ -n "$JOBS" ]]; then
        DPKG_FLAGS+=" -j${JOBS}"
    else
        DPKG_FLAGS+=' -j$(nproc)'
    fi

    local LINTIAN_CMD=""
    if [[ "$RUN_LINTIAN" == true ]]; then
        LINTIAN_CMD="
echo 'Running lintian...'
lintian --info --display-experimental /output/*.changes || true
"
    fi

    local PODMAN_FLAGS="--name deb-build-${PACKAGE_NAME}-$$"
    if [[ "$KEEP" == false ]]; then
        PODMAN_FLAGS="--rm $PODMAN_FLAGS"
    fi

    local INNER_SCRIPT
    INNER_SCRIPT=$(cat <<EOFSCRIPT
#!/bin/bash
set -euo pipefail

# Enable deb-src so mk-build-deps / apt-get build-dep work
sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/*.sources 2>/dev/null \
    || sed -i '/^deb /{ p; s/^deb /deb-src /; }' /etc/apt/sources.list 2>/dev/null

apt-get update -qq

apt-get install -y -qq --no-install-recommends \
    build-essential devscripts debhelper dh-make fakeroot lintian \
    equivs >/dev/null

echo "Installing build dependencies..."
cd /build/pkg
mk-build-deps --install --remove \
    --tool='apt-get -y -qq --no-install-recommends' \
    debian/control || {
        echo "mk-build-deps failed, falling back to apt-get build-dep"
        apt-get build-dep -y -qq .
    }

echo "Running dpkg-buildpackage ${DPKG_FLAGS}..."
dpkg-buildpackage ${DPKG_FLAGS}

echo "Collecting artifacts..."
cp -v /build/*.deb       /output/ 2>/dev/null || true
cp -v /build/*.dsc       /output/ 2>/dev/null || true
cp -v /build/*.tar.*     /output/ 2>/dev/null || true
cp -v /build/*.changes   /output/ 2>/dev/null || true
cp -v /build/*.buildinfo /output/ 2>/dev/null || true

${LINTIAN_CMD}

echo ""
echo "Build artifacts:"
ls -lh /output/
EOFSCRIPT
)

    echo "Exporting source (tracked files only)..."
    BUILD_TREE=$(mktemp -d)
    trap 'rm -rf "$BUILD_TREE"' EXIT
    git -C "$SOURCE_DIR" archive HEAD | tar -x -C "$BUILD_TREE"

    # Copy debian/ directory if it wasn't included in the git archive (e.g. untracked)
    if [[ ! -d "$BUILD_TREE/debian" ]]; then
        echo "debian/ not in git, copying from source tree..."
        cp -a "$SOURCE_DIR/debian" "$BUILD_TREE/debian"
    fi

    echo "Pulling $IMAGE..."
    podman pull -q "$IMAGE"

    echo "Starting build..."
    echo ""

    podman run \
        $PODMAN_FLAGS \
        -e DEBIAN_FRONTEND=noninteractive \
        -v "${BUILD_TREE}:/build/pkg:Z" \
        -v "${OUTPUT_DIR}:/output:Z" \
        "$IMAGE" \
        bash -c "$INNER_SCRIPT"

    local BUILD_EXIT=$?

    echo ""
    if [[ $BUILD_EXIT -eq 0 ]]; then
        echo "Build succeeded. Artifacts in: ${OUTPUT_DIR}"
        ls -1 "$OUTPUT_DIR"/*.deb 2>/dev/null || echo "Warning: no .deb files found in output."
    else
        echo "Build failed with exit code $BUILD_EXIT" >&2
        if [[ "$KEEP" == true ]]; then
            echo "Container kept: deb-build-${PACKAGE_NAME}-$$"
            echo "Attach with: podman exec -it deb-build-${PACKAGE_NAME}-$$ bash"
        fi
        exit $BUILD_EXIT
    fi
}
