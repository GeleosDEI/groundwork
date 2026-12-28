#!/usr/bin/env bash
# Build a Debian (.deb) package for Groundwork (desktop editor + MCP server).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUST_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

# Default options
SKIP_BUILD=0
INCLUDE_MCP=1
ARCH=""
VERSION=""
TARGET_DIR="${CARGO_TARGET_DIR:-${RUST_DIR}/target}"
OUT_DIR=""

usage() {
    cat <<'EOF'
Usage: build-deb.sh [OPTIONS]

Build and package Groundwork into a Debian (.deb) installer.

Options:
  --skip-build          Package already-compiled binaries in <target-dir>/release
  --target-dir <dir>    Cargo target directory (default: rust/target or $CARGO_TARGET_DIR)
  --arch <arch>         Debian architecture (e.g. amd64, arm64; auto-detected by default)
  --version <ver>       Package version (default: workspace version in rust/Cargo.toml)
  --out-dir <dir>       Output directory for the .deb file (default: rust/target/debian)
  --no-mcp              Exclude the groundwork-mcp binary (GUI editor only)
  -h, --help            Show this help message and exit

Examples:
  ./build-deb.sh
  ./build-deb.sh --no-mcp --out-dir ./dist
  ./build-deb.sh --skip-build --target-dir /tmp/groundwork-target --arch amd64
EOF
}

die() {
    echo "Error: $*" >&2
    exit 1
}

# Require a non-empty value for flags that take an argument.
require_arg() {
    local flag="$1"
    local val="${2:-}"
    if [[ -z "${val}" ]]; then
        die "Option '${flag}' requires an argument. Run with --help for usage."
    fi
}

# Parse CLI flags (supports both '--flag value' and '--flag=value').
while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --no-mcp)
            INCLUDE_MCP=0
            shift
            ;;
        --target-dir)
            require_arg "$1" "${2:-}"
            TARGET_DIR="$2"
            shift 2
            ;;
        --target-dir=*)
            TARGET_DIR="${1#*=}"
            require_arg "--target-dir" "${TARGET_DIR}"
            shift
            ;;
        --arch)
            require_arg "$1" "${2:-}"
            ARCH="$2"
            shift 2
            ;;
        --arch=*)
            ARCH="${1#*=}"
            require_arg "--arch" "${ARCH}"
            shift
            ;;
        --version)
            require_arg "$1" "${2:-}"
            VERSION="$2"
            shift 2
            ;;
        --version=*)
            VERSION="${1#*=}"
            require_arg "--version" "${VERSION}"
            shift
            ;;
        --out-dir)
            require_arg "$1" "${2:-}"
            OUT_DIR="$2"
            shift 2
            ;;
        --out-dir=*)
            OUT_DIR="${1#*=}"
            require_arg "--out-dir" "${OUT_DIR}"
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "Unknown option '$1'. Run with --help for usage."
            ;;
    esac
done

# Default output directory if not explicitly provided.
if [[ -z "${OUT_DIR}" ]]; then
    OUT_DIR="${RUST_DIR}/target/debian"
fi

# Verify dpkg-deb is available early so we fail fast outside Debian/Ubuntu.
if ! command -v dpkg-deb >/dev/null 2>&1; then
    cat >&2 <<'EOF'
Error: 'dpkg-deb' was not found in PATH.

This script builds Debian (.deb) packages and requires dpkg-deb.
  - On Debian / Ubuntu:  sudo apt update && sudo apt install dpkg-dev
  - On macOS (Homebrew): brew install dpkg
  - On Windows:          run inside WSL (Ubuntu/Debian) or a Linux container
EOF
    exit 1
fi

# Auto-detect Debian architecture if not specified.
detect_arch() {
    if command -v dpkg >/dev/null 2>&1; then
        dpkg --print-architecture
        return
    fi

    local machine
    machine="$(uname -m)"
    case "${machine}" in
        x86_64|amd64)   echo "amd64" ;;
        aarch64|arm64)  echo "arm64" ;;
        armv7l|armhf)   echo "armhf" ;;
        i386|i686)      echo "i386" ;;
        riscv64)        echo "riscv64" ;;
        ppc64le)        echo "ppc64el" ;;
        s390x)          echo "s390x" ;;
        *)
            die "Unable to map host architecture '${machine}' to a Debian arch; pass --arch <arch>."
            ;;
    esac
}

# Extract workspace version from [workspace.package] in rust/Cargo.toml.
extract_workspace_version() {
    local cargo_toml="${RUST_DIR}/Cargo.toml"
    [[ -f "${cargo_toml}" ]] || die "Could not find ${cargo_toml}"

    local ver
    ver="$(awk '
        BEGIN { in_ws_pkg = 0 }
        /^[[:space:]]*\[workspace\.package\][[:space:]]*$/ { in_ws_pkg = 1; next }
        /^[[:space:]]*\[/ { in_ws_pkg = 0 }
        in_ws_pkg && /^[[:space:]]*version[[:space:]]*=/ {
            sub(/^[^"]*"/, "")
            sub(/".*$/, "")
            gsub(/\r/, "")
            print
            exit
        }
    ' "${cargo_toml}")"

    [[ -n "${ver}" ]] || die "Could not extract [workspace.package] version from ${cargo_toml}; pass --version <ver>."
    echo "${ver}"
}

if [[ -z "${ARCH}" ]]; then
    ARCH="$(detect_arch)"
fi

if [[ -z "${VERSION}" ]]; then
    VERSION="$(extract_workspace_version)"
fi

# Validate packaging assets exist alongside this script.
DESKTOP_FILE="${SCRIPT_DIR}/groundwork.desktop"
ICON_FILE="${SCRIPT_DIR}/groundwork.svg"
MIME_FILE="${SCRIPT_DIR}/groundwork.xml"

for asset in "${DESKTOP_FILE}" "${ICON_FILE}" "${MIME_FILE}"; do
    [[ -f "${asset}" ]] || die "Missing packaging asset: ${asset}"
done

# Compile release binaries unless --skip-build was passed.
if [[ "${SKIP_BUILD}" -eq 0 ]]; then
    command -v cargo >/dev/null 2>&1 || die "'cargo' was not found in PATH. Install Rust via https://rustup.rs/ or pass --skip-build."

    CARGO_PACKAGES=(-p groundwork-app)
    if [[ "${INCLUDE_MCP}" -eq 1 ]]; then
        CARGO_PACKAGES+=(-p groundwork-mcp)
    fi

    echo "==> Building Groundwork release binaries (${CARGO_PACKAGES[*]})..."
    cargo build --release \
        --manifest-path "${RUST_DIR}/Cargo.toml" \
        --target-dir "${TARGET_DIR}" \
        "${CARGO_PACKAGES[@]}"
fi

RELEASE_DIR="${TARGET_DIR}/release"
BIN_GUI="${RELEASE_DIR}/groundwork"
BIN_MCP="${RELEASE_DIR}/groundwork-mcp"

[[ -f "${BIN_GUI}" ]] || die "Missing GUI binary '${BIN_GUI}'. Build first or check --target-dir."
if [[ "${INCLUDE_MCP}" -eq 1 ]]; then
    [[ -f "${BIN_MCP}" ]] || die "Missing MCP binary '${BIN_MCP}'. Build first, check --target-dir, or pass --no-mcp."
fi

# Create an isolated staging tree and always clean it up on exit.
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/groundwork-deb.XXXXXX")"
cleanup() {
    rm -rf "${STAGE_DIR}"
}
trap cleanup EXIT

echo "==> Staging Debian package root (groundwork ${VERSION} ${ARCH})..."

install -d -m 0755 \
    "${STAGE_DIR}/DEBIAN" \
    "${STAGE_DIR}/usr/bin" \
    "${STAGE_DIR}/usr/share/applications" \
    "${STAGE_DIR}/usr/share/icons/hicolor/scalable/apps" \
    "${STAGE_DIR}/usr/share/mime/packages" \
    "${STAGE_DIR}/usr/share/doc/groundwork"

# Strip debug symbols into a temporary file outside usr/bin so failed strip
# invocations (e.g. cross-architecture binaries) never leave stray artifacts.
strip_binary() {
    local bin="$1"
    if ! command -v strip >/dev/null 2>&1; then
        return
    fi
    local tmp_out="${STAGE_DIR}/.strip-tmp"
    rm -f "${tmp_out}"
    if strip --strip-unneeded -o "${tmp_out}" "${bin}" 2>/dev/null; then
        chmod 0755 "${tmp_out}"
        mv -f "${tmp_out}" "${bin}"
    else
        rm -f "${tmp_out}"
    fi
}

# Install binaries and strip debug symbols on the staged copies if strip is available.
install -m 0755 "${BIN_GUI}" "${STAGE_DIR}/usr/bin/groundwork"
strip_binary "${STAGE_DIR}/usr/bin/groundwork"
if [[ "${INCLUDE_MCP}" -eq 1 ]]; then
    install -m 0755 "${BIN_MCP}" "${STAGE_DIR}/usr/bin/groundwork-mcp"
    strip_binary "${STAGE_DIR}/usr/bin/groundwork-mcp"
fi

# Install Linux desktop integration assets.
install -m 0644 "${DESKTOP_FILE}" "${STAGE_DIR}/usr/share/applications/groundwork.desktop"
install -m 0644 "${ICON_FILE}" "${STAGE_DIR}/usr/share/icons/hicolor/scalable/apps/groundwork.svg"
install -m 0644 "${MIME_FILE}" "${STAGE_DIR}/usr/share/mime/packages/groundwork.xml"

# Write Debian copyright file with GPL-3.0-or-later license and WorldPainter attribution.
cat > "${STAGE_DIR}/usr/share/doc/groundwork/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Groundwork
Comment:
 Groundwork is an unofficial Rust port of WorldPainter by Pepijn Schmitz
 (https://www.worldpainter.net/) and is not affiliated with or endorsed by
 the WorldPainter project. Its data model, terrain/biome tables, editing
 operations, and export logic are derived from WorldPainter's Java source.

Files: *
Copyright: Groundwork contributors
           Pepijn Schmitz (WorldPainter original Java source)
License: GPL-3.0-or-later

License: GPL-3.0-or-later
 This program is free software: you can redistribute it and/or modify
 it under the terms of the GNU General Public License as published by
 the Free Software Foundation, either version 3 of the License, or
 (at your option) any later version.
 .
 This program is distributed in the hope that it will be useful,
 but WITHOUT ANY WARRANTY; without even the implied warranty of
 MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 GNU General Public License for more details.
 .
 On Debian systems, the complete text of the GNU General Public License
 version 3 can be found in "/usr/share/common-licenses/GPL-3".
EOF
chmod 0644 "${STAGE_DIR}/usr/share/doc/groundwork/copyright"

# Compute Installed-Size in KiB from staged payload under usr/.
INSTALLED_SIZE="$(du -sk "${STAGE_DIR}/usr" | awk '{print $1}')"

if [[ "${INCLUDE_MCP}" -eq 1 ]]; then
    PACKAGE_CONTENTS_DESC=" This package installs the Groundwork GUI editor (groundwork) and the
 Model Context Protocol server (groundwork-mcp) for AI-assisted world
 editing and Minecraft export."
else
    PACKAGE_CONTENTS_DESC=" This package installs the Groundwork GUI editor (groundwork)."
fi

# Generate DEBIAN/control metadata.
cat > "${STAGE_DIR}/DEBIAN/control" <<EOF
Package: groundwork
Version: ${VERSION}
Section: graphics
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: Groundwork Contributors <groundwork@users.noreply.github.com>
Depends: libc6, libgcc-s1, libgl1, libgtk-3-0 | libgtk-3-0t64, libxkbcommon0, libfontconfig1
Recommends: xdg-desktop-portal
Description: Minecraft map painter and world editor
 Groundwork is a native Rust desktop editor for sculpting, eroding,
 painting, and exporting Minecraft Java Edition worlds, inspired by
 WorldPainter.
 .
${PACKAGE_CONTENTS_DESC}
EOF
chmod 0644 "${STAGE_DIR}/DEBIAN/control"

# Generate DEBIAN/postinst and DEBIAN/postrm to refresh desktop, MIME, and icon caches safely.
cat > "${STAGE_DIR}/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi

exit 0
EOF
chmod 0755 "${STAGE_DIR}/DEBIAN/postinst"

cat > "${STAGE_DIR}/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi

exit 0
EOF
chmod 0755 "${STAGE_DIR}/DEBIAN/postrm"

# Assemble the .deb archive.
mkdir -p "${OUT_DIR}"
DEB_FILENAME="groundwork_${VERSION}_${ARCH}.deb"
DEB_PATH="${OUT_DIR}/${DEB_FILENAME}"

echo "==> Building ${DEB_PATH}..."
if dpkg-deb --help 2>&1 | grep -q -- '--root-owner-group'; then
    dpkg-deb --root-owner-group --build "${STAGE_DIR}" "${DEB_PATH}"
else
    dpkg-deb --build "${STAGE_DIR}" "${DEB_PATH}"
fi

DEB_SIZE_HUMAN="$(du -h "${DEB_PATH}" | awk '{print $1}')"
ABS_DEB_PATH="$(cd "$(dirname "${DEB_PATH}")" && pwd)/$(basename "${DEB_PATH}")"

cat <<EOF

Package built successfully:
  File: ${ABS_DEB_PATH}
  Size: ${DEB_SIZE_HUMAN}

Install with:
  sudo apt install ./${DEB_FILENAME}
(or from any directory: sudo apt install "${ABS_DEB_PATH}")
EOF
