#!/bin/sh
# Builds a Debian/Ubuntu .deb package from an already-built release binary.
# Bundles only MIT-licensed Reconstruction of ZZT runtime resources (DEMO.ZZT,
# ZZT.DAT, *.HLP) so the package is 100% DFSG-free.
#
# Usage: sh scripts/build-deb.sh <version> [output-dir]
set -eu

VERSION="${1:?usage: build-deb.sh <version> [output-dir]}"
VERSION="${VERSION#v}"
# `dpkg-deb` requires a version that starts with a digit. A manual
# `workflow_dispatch` run passes the branch name (`main`), so prefix a
# non-numeric value instead of failing the dry run.
case "${VERSION}" in
  [0-9]*) ;;
  *) VERSION="0.0.0~${VERSION}" ;;
esac
# Debian versions allow only alphanumerics and `. + - ~`; map anything else
# (for example `/` or `_` from a feature-branch name) to `~`.
VERSION="$(printf '%s' "${VERSION}" | tr -c 'A-Za-z0-9.+~-' '~')"
OUT_DIR="${2:-dist}"
BIN="target/release/zzt-rust"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"

if [ ! -x "$BIN" ]; then
  echo "error: release binary not found at $BIN (run 'cargo build --release --locked' first)" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

PKG_ROOT="${STAGE}/pkg"
mkdir -p \
  "${PKG_ROOT}/DEBIAN" \
  "${PKG_ROOT}/usr/bin" \
  "${PKG_ROOT}/usr/share/zzt-rust" \
  "${PKG_ROOT}/usr/share/applications" \
  "${PKG_ROOT}/usr/share/metainfo" \
  "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps" \
  "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps" \
  "${PKG_ROOT}/usr/share/doc/zzt-rust"

install -m755 "$BIN" "${PKG_ROOT}/usr/bin/zzt-rust"
install -m644 assets/ZZT.DAT "${PKG_ROOT}/usr/share/zzt-rust/ZZT.DAT"
install -m644 reference/reconstruction-of-zzt/RES/DEMO.ZZT "${PKG_ROOT}/usr/share/zzt-rust/DEMO.ZZT"
install -m644 reference/reconstruction-of-zzt/DOC/*.HLP "${PKG_ROOT}/usr/share/zzt-rust/"

install -m644 packaging/linux/io.github.duhubz.zzt-rust.desktop \
  "${PKG_ROOT}/usr/share/applications/io.github.duhubz.zzt-rust.desktop"
install -m644 packaging/linux/io.github.duhubz.zzt-rust.metainfo.xml \
  "${PKG_ROOT}/usr/share/metainfo/io.github.duhubz.zzt-rust.metainfo.xml"
install -m644 packaging/linux/io.github.duhubz.zzt-rust.svg \
  "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/io.github.duhubz.zzt-rust.svg"
install -m644 packaging/linux/io.github.duhubz.zzt-rust.png \
  "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps/io.github.duhubz.zzt-rust.png"

install -m644 LICENSE "${PKG_ROOT}/usr/share/doc/zzt-rust/copyright"
install -m644 NOTICE "${PKG_ROOT}/usr/share/doc/zzt-rust/NOTICE"
install -m644 README.md "${PKG_ROOT}/usr/share/doc/zzt-rust/README.md"

INSTALLED_SIZE="$(du -sk "${PKG_ROOT}/usr" | awk '{print $1}')"

cat > "${PKG_ROOT}/DEBIAN/control" <<EOF
Package: zzt-rust
Version: ${VERSION}
Section: games
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_SIZE}
Depends: libc6, libasound2t64 | libasound2, libudev1
Maintainer: duhubz <https://github.com/duhubz/zzt-rust>
Homepage: https://github.com/duhubz/zzt-rust
Description: Modern cross-platform Rust port of ZZT 3.2 (1991)
 Play existing .ZZT worlds, resume .SAV games, and edit boards in a native
 IBM EGA graphical window or classic 80x25 terminal UI (--tui).
 Bundles the MIT-licensed Reconstruction of ZZT demo world (DEMO.ZZT) and
 help resources (ZZT.DAT).
EOF

mkdir -p "$OUT_DIR"
OUT_DEB="${OUT_DIR}/zzt-rust_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG_ROOT" "$OUT_DEB"
echo "built ${OUT_DEB}"
