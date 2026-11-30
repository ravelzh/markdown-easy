#!/usr/bin/env bash
# Baut ein reproduzierbares Debian-Paket (.deb) + .sha256 aus Cargo.toml (SSoT).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/.." && pwd)"

usage() {
  cat <<'EOF'
Usage: build-deb.sh [OPTIONS]

Options:
  --arch <arch>      Debian target architecture (default: dpkg --print-architecture)
  --out-dir <dir>    Output directory for .deb and .sha256 (default: ./dist)
  --skip-build       Skip 'cargo build --release --locked' and reuse target/release
  -h, --help         Show this help
EOF
}

ARCH=""
OUT_DIR="$REPO/dist"
SKIP_BUILD=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      shift
      ARCH="${1:-}"
      [[ -n "$ARCH" ]] || {
        echo "FAIL [DEB-ARG] --arch requires a value." >&2
        exit 2
      }
      ;;
    --out-dir)
      shift
      OUT_DIR="${1:-}"
      [[ -n "$OUT_DIR" ]] || {
        echo "FAIL [DEB-ARG] --out-dir requires a value." >&2
        exit 2
      }
      ;;
    --skip-build)
      SKIP_BUILD=1
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "FAIL [DEB-ARG] Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [[ -z "$ARCH" ]]; then
  ARCH="$(dpkg --print-architecture)"
fi

if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$PWD/$OUT_DIR"
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "FAIL [DEB-DEP] 'dpkg-deb' is required." >&2
  exit 1
fi

read_cargo_field() {
  local key="$1"
  awk -v k="$key" '
    /^\[package\]/ { in_pkg=1; next }
    /^\[/ && in_pkg { exit }
    in_pkg && $0 ~ "^" k "[[:space:]]*=" {
      sub(/^[^=]*=[[:space:]]*"/, "", $0)
      sub(/".*$/, "", $0)
      print $0
      exit
    }
  ' "$REPO/Cargo.toml"
}

PKG_NAME="$(read_cargo_field "name")"
VERSION="$(read_cargo_field "version")"

if [[ -z "$PKG_NAME" || -z "$VERSION" ]]; then
  echo "FAIL [DEB-META] Could not read package name/version from Cargo.toml." >&2
  exit 1
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  (cd "$REPO" && cargo build --release --locked)
fi

BIN_PATH="$REPO/target/release/$PKG_NAME"
if [[ ! -x "$BIN_PATH" ]]; then
  echo "FAIL [DEB-BIN] Release binary not found: $BIN_PATH" >&2
  exit 1
fi

DESKTOP_SRC="$REPO/assets/org.ravel.MarkdownEasy.desktop"
if [[ ! -f "$DESKTOP_SRC" ]]; then
  echo "FAIL [DEB-ASSET] Desktop file not found: $DESKTOP_SRC" >&2
  exit 1
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

install -Dm755 "$BIN_PATH" "$STAGE_DIR/usr/bin/$PKG_NAME"

mkdir -p "$STAGE_DIR/usr/share/applications"
sed "s|@EXEC@|/usr/bin/$PKG_NAME|g" "$DESKTOP_SRC" > "$STAGE_DIR/usr/share/applications/org.ravel.MarkdownEasy.desktop"
chmod 644 "$STAGE_DIR/usr/share/applications/org.ravel.MarkdownEasy.desktop"

mkdir -p "$STAGE_DIR/usr/share/doc/$PKG_NAME"
cat > "$STAGE_DIR/usr/share/doc/$PKG_NAME/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: markdown-easy
Source: https://github.com/ravelzh/markdown-easy

Files: *
Copyright: 2026 ravelzh
License: MIT
 Permission is hereby granted, free of charge, to any person obtaining a copy
 of this software and associated documentation files (the "Software"), to deal
 in the Software without restriction, including without limitation the rights
 to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 copies of the Software, and to permit persons to whom the Software is
 furnished to do so, subject to the following conditions:
 .
 The above copyright notice and this permission notice shall be included in all
 copies or substantial portions of the Software.
 .
 THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 SOFTWARE.
EOF
chmod 644 "$STAGE_DIR/usr/share/doc/$PKG_NAME/copyright"

INSTALLED_SIZE="$(du -sk "$STAGE_DIR/usr" | awk '{print $1}')"

mkdir -p "$STAGE_DIR/DEBIAN"
cat > "$STAGE_DIR/DEBIAN/control" <<EOF
Package: $PKG_NAME
Version: $VERSION
Section: editors
Priority: optional
Architecture: $ARCH
Maintainer: ravelzh <18251104+ravelzh@users.noreply.github.com>
Homepage: https://github.com/ravelzh/markdown-easy
Depends: libgtk-4-1 (>= 4.12), libgtksourceview-5-0 (>= 5.2), libwebkitgtk-6.0-4, libx11-6
Installed-Size: $INSTALLED_SIZE
Description: Fast, native GTK4 Markdown reader and editor
 Built in Rust with GTK4, GtkSourceView 5 and WebKitGTK 6.0 without
 libadwaita so system themes remain intact. Features lazy preview loading,
 flicker-free block patching, full-width toggle for wide tables, outline,
 in-preview search, live reload and automatic software-rendering fallback.
EOF

for hook in postinst postrm; do
  cat > "$STAGE_DIR/DEBIAN/$hook" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
EOF
  chmod 755 "$STAGE_DIR/DEBIAN/$hook"
done

mkdir -p "$OUT_DIR"
DEB_FILE="${PKG_NAME}_${VERSION}_${ARCH}.deb"
DEB_PATH="$OUT_DIR/$DEB_FILE"

chmod 755 "$STAGE_DIR"
find "$STAGE_DIR/usr" -type d -exec chmod 755 {} +
chmod 755 "$STAGE_DIR/DEBIAN"

dpkg-deb --root-owner-group --build "$STAGE_DIR" "$DEB_PATH"
(
  cd "$OUT_DIR"
  sha256sum "$DEB_FILE" > "${DEB_FILE}.sha256"
)

dpkg-deb --info "$DEB_PATH" >/dev/null
dpkg-deb --contents "$DEB_PATH" >/dev/null

echo "OK: Built $DEB_PATH (and ${DEB_FILE}.sha256)"
