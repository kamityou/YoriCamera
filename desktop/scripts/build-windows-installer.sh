#!/usr/bin/env bash
set -euo pipefail

# Builds the single-file native Windows 11 .exe installer:
#   dist/YoriCamera-Setup-v<VERSION>-x86_64.exe
# Combines:
#   - desktop/installer (setup-stub.exe with UAC requireAdministrator + YoriCamera icon)
#   - payload.zip (yoricamera-gui.exe, yoricamera.exe, YoriCameraVcam.dll)
#   - 24-byte YORIPKG1 footer

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_DIR="$(cd "$DESKTOP_DIR/.." && pwd)"
INSTALLER_DIR="$DESKTOP_DIR/installer"

VERSION="${VERSION:-$(grep -m1 '^version' "$DESKTOP_DIR/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')}"
OUT_DIR="${OUT_DIR:-$REPO_DIR/dist}"
mkdir -p "$OUT_DIR"

echo "==> [1/4] Building Windows 11 CLI & Virtual Camera DLL (win/)..."
(cd "$REPO_DIR/win" && zig build -Doptimize=ReleaseFast)

echo "==> [2/4] Cross-compiling Windows 11 Desktop GUI (desktop/)..."
"$SCRIPT_DIR/build-windows.sh"

echo "==> [3/4] Cross-compiling native Windows .exe installer stub (desktop/installer/)..."
CARGO_BIN="${CARGO_BIN:-$HOME/.cargo/bin/cargo}"
if [ ! -x "$CARGO_BIN" ]; then
    CARGO_BIN="$(command -v cargo)"
fi
WRAP_DIR="$DESKTOP_DIR/target/.zig-win-wrap"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
REMAP_FLAGS="--remap-path-prefix=${CARGO_HOME_DIR}=/cargo --remap-path-prefix=${HOME}=/build --remap-path-prefix=${REPO_DIR}=/src"
export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }${REMAP_FLAGS}"
export PATH="$WRAP_DIR:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$WRAP_DIR/zig-win-cc.sh"
export CC_x86_64_pc_windows_gnu="$WRAP_DIR/zig-win-cc.sh"
export AR_x86_64_pc_windows_gnu="$WRAP_DIR/zig-win-ar.sh"

(cd "$INSTALLER_DIR" && "$CARGO_BIN" build --release --target x86_64-pc-windows-gnu)

echo "==> [4/4] Packing payload.zip + YORIPKG1 SFX footer..."
STUB_EXE="$INSTALLER_DIR/target/x86_64-pc-windows-gnu/release/yoricamera-setup.exe"
GUI_EXE="$DESKTOP_DIR/target/x86_64-pc-windows-gnu/release/yoricamera-gui.exe"
CLI_EXE="$REPO_DIR/win/zig-out/bin/yoricamera.exe"
VCAM_DLL="$REPO_DIR/win/zig-out/bin/YoriCameraVcam.dll"
LICENSE_FILE="$REPO_DIR/LICENSE"
NOTICES_FILE="$REPO_DIR/THIRD_PARTY_NOTICES.txt"
OUT_EXE="$OUT_DIR/YoriCamera-Setup-v${VERSION}-x86_64.exe"

python3 - "$STUB_EXE" "$GUI_EXE" "$CLI_EXE" "$VCAM_DLL" "$LICENSE_FILE" "$NOTICES_FILE" "$OUT_EXE" <<'PY'
import os, struct, sys, zipfile

stub_path, gui_path, cli_path, dll_path, license_path, notices_path, out_path = sys.argv[1:8]
with open(stub_path, "rb") as f:
    stub = f.read()

tmp_zip = out_path + ".payload.zip"
with zipfile.ZipFile(tmp_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
    zf.write(gui_path, "yoricamera-gui.exe")
    zf.write(cli_path, "yoricamera.exe")
    zf.write(dll_path, "YoriCameraVcam.dll")
    if os.path.isfile(license_path):
        zf.write(license_path, "LICENSE")
    if os.path.isfile(notices_path):
        zf.write(notices_path, "THIRD_PARTY_NOTICES.txt")

with open(tmp_zip, "rb") as f:
    payload = f.read()
os.remove(tmp_zip)

footer = struct.pack("<QQ8s", len(stub), len(payload), b"YORIPKG1")
with open(out_path, "wb") as f:
    f.write(stub)
    f.write(payload)
    f.write(footer)

print(f"Built {out_path} ({os.path.getsize(out_path):,} bytes: stub={len(stub):,}, payload={len(payload):,})")
PY
