#!/usr/bin/env bash
set -euo pipefail

# Build a native Debian / Ubuntu .deb package for YoriCamera:
#   dist/yoricamera_<VERSION>_<DISTRO>_amd64.deb
#
# Run this script on the target Debian / Ubuntu environment (or in a container
# such as debian:trixie or ubuntu:24.04) so dpkg-shlibdeps binds the exact
# FFmpeg / glibc SONAME dependencies for that distribution.
#
# Usage:
#   ./packaging/deb/build-deb.sh [--version <VER>] [--distro <TAG>] [--skip-build]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"

VERSION="$(grep -m1 '^version' "$REPO_DIR/desktop/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
DISTRO_TAG=""
SKIP_BUILD=0
OUT_DIR="${OUT_DIR:-$REPO_DIR/dist}"

detect_distro_tag() {
  if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    local id_clean ver_clean
    id_clean="$(printf '%s' "${ID:-linux}" | tr '[:upper:]' '[:lower:]' | tr -cd 'a-z0-9')"
    ver_clean="$(printf '%s' "${VERSION_ID:-}" | tr -cd '0-9')"
    if [ -n "$ver_clean" ]; then
      printf '%s%s' "$id_clean" "$ver_clean"
      return
    fi
    if [ -n "${VERSION_CODENAME:-}" ]; then
      printf '%s-%s' "$id_clean" "$VERSION_CODENAME"
      return
    fi
    printf '%s' "$id_clean"
    return
  fi
  printf 'linux'
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      VERSION="$2"
      shift 2
      ;;
    --distro)
      DISTRO_TAG="$2"
      shift 2
      ;;
    --arch)
      ARCH="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--version <VER>] [--distro <TAG>] [--arch <ARCH>] [--skip-build]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

if [ -z "$DISTRO_TAG" ]; then
  DISTRO_TAG="$(detect_distro_tag)"
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "ERROR: dpkg-deb not found. Run this script on Debian or Ubuntu." >&2
  exit 1
fi

if [ "$SKIP_BUILD" -eq 0 ]; then
  echo "==> [1/3] Building Linux CLI (pc/) with Zig (baseline CPU)..."
  (
    cd "$REPO_DIR/pc"
    zig build test -Dcpu=baseline
    zig build -Doptimize=ReleaseFast -Dcpu=baseline
  )

  echo "==> [2/3] Building Desktop GUI (desktop/) with Cargo..."
  (
    cd "$REPO_DIR/desktop"
    CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
    export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }--remap-path-prefix=${CARGO_HOME_DIR}=/cargo --remap-path-prefix=${REPO_DIR}=/src --remap-path-prefix=${HOME}=/build"
    cargo test --locked
    cargo build --release --locked
  )
fi

CLI_BIN="$REPO_DIR/pc/zig-out/bin/yoricamera"
GUI_BIN="$REPO_DIR/desktop/target/release/yoricamera-gui"

for f in "$CLI_BIN" "$GUI_BIN"; do
  if [ ! -x "$f" ]; then
    echo "ERROR: missing built binary: $f" >&2
    exit 1
  fi
done

echo "==> [3/3] Assembling .deb package (${VERSION}, distro=${DISTRO_TAG}, arch=${ARCH})..."
mkdir -p "$OUT_DIR"
WORK_DIR="$OUT_DIR/deb-build-${DISTRO_TAG}"
PKGROOT="$WORK_DIR/pkgroot"
rm -rf "$WORK_DIR"
mkdir -p "$PKGROOT/DEBIAN" "$WORK_DIR/debian"

install -Dm755 "$CLI_BIN" "$PKGROOT/usr/bin/yoricamera"
install -Dm755 "$GUI_BIN" "$PKGROOT/usr/bin/yoricamera-gui"
install -Dm644 "$REPO_DIR/desktop/yoricamera.desktop" "$PKGROOT/usr/share/applications/yoricamera.desktop"
install -Dm644 "$REPO_DIR/assets/yoricamera-256.png" "$PKGROOT/usr/share/icons/hicolor/256x256/apps/yoricamera.png"
install -Dm644 "$REPO_DIR/packaging/common/modules-load-yoricamera.conf" "$PKGROOT/usr/lib/modules-load.d/yoricamera.conf"
install -Dm644 "$REPO_DIR/packaging/common/modprobe-yoricamera.conf" "$PKGROOT/usr/lib/modprobe.d/yoricamera.conf"
install -Dm644 "$REPO_DIR/LICENSE" "$PKGROOT/usr/share/doc/yoricamera/copyright"
if [ -f "$REPO_DIR/THIRD_PARTY_NOTICES.txt" ]; then
  install -Dm644 "$REPO_DIR/THIRD_PARTY_NOTICES.txt" "$PKGROOT/usr/share/doc/yoricamera/THIRD_PARTY_NOTICES.txt"
fi
install -Dm644 "$REPO_DIR/README.md" "$PKGROOT/usr/share/doc/yoricamera/README.md"

install -Dm755 "$SCRIPT_DIR/postinst" "$PKGROOT/DEBIAN/postinst"
install -Dm755 "$SCRIPT_DIR/postrm" "$PKGROOT/DEBIAN/postrm"

# Compute exact runtime shared-library dependencies via dpkg-shlibdeps.
SHLIBS_DEPENDS=""
if command -v dpkg-shlibdeps >/dev/null 2>&1; then
  cat > "$WORK_DIR/debian/control" <<EOF
Source: yoricamera
Maintainer: kamityou <145241295+kamityou@users.noreply.github.com>

Package: yoricamera
Architecture: ${ARCH}
EOF
  SHLIBS_OUT="$(cd "$WORK_DIR" && dpkg-shlibdeps -O "$PKGROOT/usr/bin/yoricamera" "$PKGROOT/usr/bin/yoricamera-gui")"
  SHLIBS_DEPENDS="$(printf '%s\n' "$SHLIBS_OUT" | sed -n 's/^shlibs:Depends=//p' | head -n 1)"
fi

BASE_DEPENDS="adb, v4l2loopback-dkms, v4l-utils"
if [ -n "$SHLIBS_DEPENDS" ]; then
  ALL_DEPENDS="${SHLIBS_DEPENDS}, ${BASE_DEPENDS}"
else
  ALL_DEPENDS="${BASE_DEPENDS}"
fi

INSTALLED_SIZE="$(du -sk "$PKGROOT" | awk '{print $1}')"

cat > "$PKGROOT/DEBIAN/control" <<EOF
Package: yoricamera
Version: ${VERSION}-1
Section: video
Priority: optional
Architecture: ${ARCH}
Maintainer: kamityou <145241295+kamityou@users.noreply.github.com>
Homepage: https://github.com/kamityou/YoriCamera
Installed-Size: ${INSTALLED_SIZE}
Depends: ${ALL_DEPENDS}
Recommends: android-sdk-platform-tools-common
Description: Use your Android smartphone as a low-latency USB (ADB) webcam
 YoriCamera turns an Android smartphone into a virtual webcam on Linux over
 USB debugging (ADB) without requiring the Android INTERNET permission.
 Includes both the native desktop GUI (yoricamera-gui) and CLI (yoricamera)
 backed by FFmpeg and v4l2loopback.
EOF

OUT_DEB="$OUT_DIR/yoricamera_${VERSION}_${DISTRO_TAG}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKGROOT" "$OUT_DEB"

echo "==> Package info:"
dpkg-deb --info "$OUT_DEB"
echo "==> Package contents:"
dpkg-deb --contents "$OUT_DEB"
echo "==> Built Debian package: $OUT_DEB"
