#!/usr/bin/env bash
set -euo pipefail

# Build a native Arch / CachyOS .pkg.tar.zst package directly from the current
# git working tree using `makepkg` (no GitHub tag download required).
#
# Usage:
#   ./packaging/arch/build-local.sh            # build dist/yoricamera-<ver>-1-x86_64.pkg.tar.zst
#   ./packaging/arch/build-local.sh --install  # build and install via `pacman -U`

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$REPO_DIR/desktop/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
OUT_DIR="${OUT_DIR:-$REPO_DIR/dist}"
WORK_DIR="$OUT_DIR/arch-build"

INSTALL_AFTER=0
for arg in "$@"; do
  case "$arg" in
    --install|-i) INSTALL_AFTER=1 ;;
    -h|--help)
      echo "Usage: $0 [--install]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

mkdir -p "$OUT_DIR"
rm -rf "$WORK_DIR"
mkdir -p "$WORK_DIR"

TARBALL="$WORK_DIR/yoricamera-${VERSION}.tar.gz"
echo "==> Creating source tarball from current tree (version ${VERSION})..."
tar -czf "$TARBALL" \
  -C "$REPO_DIR" \
  --transform="s,^\.,YoriCamera-${VERSION}," \
  --exclude='./.git' \
  --exclude='./dist' \
  --exclude='./moto_g86_opt' \
  --exclude='./android/.gradle' \
  --exclude='./android/app/build' \
  --exclude='./android/build' \
  --exclude='./desktop/target' \
  --exclude='./desktop/installer/target' \
  --exclude='./pc/.zig-cache' \
  --exclude='./pc/zig-out' \
  --exclude='./win/.zig-cache' \
  --exclude='./win/zig-out' \
  .

cp "$SCRIPT_DIR/yoricamera.install" "$WORK_DIR/yoricamera.install"

# Patch PKGBUILD copy to use the local tarball and current version.
sed -E \
  -e "s|^pkgver=.*|pkgver=${VERSION}|" \
  -e "s|^source=.*|source=(\"yoricamera-${VERSION}.tar.gz\")|" \
  -e "s|^sha256sums=.*|sha256sums=('SKIP')|" \
  "$SCRIPT_DIR/PKGBUILD" > "$WORK_DIR/PKGBUILD"

# Reuse host Zig global cache if available (supports offline builds too).
if [ -z "${ZIG_GLOBAL_CACHE_DIR:-}" ] && [ -d "${HOME}/.cache/zig" ]; then
  export ZIG_GLOBAL_CACHE_DIR="${HOME}/.cache/zig"
fi

echo "==> Running makepkg..."
(
  cd "$WORK_DIR"
  makepkg -f --noconfirm
)

PKG_FILE="$(find "$WORK_DIR" -maxdepth 1 -name "yoricamera-${VERSION}-*.pkg.tar*" | head -n 1)"
if [ -z "$PKG_FILE" ]; then
  echo "ERROR: makepkg did not produce a package file" >&2
  exit 1
fi

DEST_PKG="$OUT_DIR/$(basename "$PKG_FILE")"
cp -f "$PKG_FILE" "$DEST_PKG"
echo "==> Built Arch package: $DEST_PKG"

if [ "$INSTALL_AFTER" -eq 1 ]; then
  echo "==> Installing $DEST_PKG..."
  if command -v pkexec >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    pkexec pacman -U --noconfirm "$DEST_PKG"
  else
    sudo pacman -U "$DEST_PKG"
  fi
fi
