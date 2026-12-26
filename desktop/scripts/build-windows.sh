#!/usr/bin/env bash
set -euo pipefail

# Cross-compiles desktop/ (yoricamera-gui.exe) for Windows 11 (x86_64-pc-windows-gnu)
# from Linux using user-local rustup + Zig 0.17.1 as the MinGW-w64 C linker.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

CARGO_BIN="${CARGO_BIN:-$HOME/.cargo/bin/cargo}"
if [ ! -x "$CARGO_BIN" ]; then
    CARGO_BIN="$(command -v cargo)"
fi

WRAP_DIR="$DESKTOP_DIR/target/.zig-win-wrap"
mkdir -p "$WRAP_DIR"

cat > "$WRAP_DIR/zig-win-cc.sh" <<'EOF'
#!/usr/bin/env bash
# Adapt rustc x86_64-pc-windows-gnu linker args for Zig's bundled MinGW-w64 + libunwind + lld.
args=()
for a in "$@"; do
    case "$a" in
        -Wl,--disable-auto-image-base|-Wl,--nxcompat|-Wl,--dynamicbase|-Wl,--high-entropy-va|-Wl,-Bdynamic|-Wl,-Bstatic|-nodefaultlibs|-l:libpthread.a|-lmsvcrt|-lmingwex|-lmingw32|-lgcc|-lgcc_eh|-Wl,-O1)
            ;;
        -lsynchronization)
            args+=("-lapi-ms-win-core-synch-l1-2-0")
            ;;
        *)
            args+=("$a")
            ;;
    esac
done
exec zig c++ -target x86_64-windows-gnu "${args[@]}"
EOF
chmod +x "$WRAP_DIR/zig-win-cc.sh"

cat > "$WRAP_DIR/zig-win-ar.sh" <<'EOF'
#!/usr/bin/env bash
exec zig ar "$@"
EOF
chmod +x "$WRAP_DIR/zig-win-ar.sh"

cat > "$WRAP_DIR/x86_64-w64-mingw32-dlltool" <<'EOF'
#!/usr/bin/env bash
exec zig dlltool "$@"
EOF
chmod +x "$WRAP_DIR/x86_64-w64-mingw32-dlltool"

ln -sfn "$WRAP_DIR/zig-win-cc.sh" "$WRAP_DIR/x86_64-w64-mingw32-gcc"
ln -sfn "$WRAP_DIR/zig-win-ar.sh" "$WRAP_DIR/x86_64-w64-mingw32-ar"

cd "$DESKTOP_DIR"
REPO_DIR="$(cd "$DESKTOP_DIR/.." && pwd)"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
REMAP_FLAGS="--remap-path-prefix=${CARGO_HOME_DIR}=/cargo --remap-path-prefix=${HOME}=/build --remap-path-prefix=${REPO_DIR}=/src"
export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }${REMAP_FLAGS}"
export PATH="$WRAP_DIR:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$WRAP_DIR/zig-win-cc.sh"
export CC_x86_64_pc_windows_gnu="$WRAP_DIR/zig-win-cc.sh"
export AR_x86_64_pc_windows_gnu="$WRAP_DIR/zig-win-ar.sh"

"$CARGO_BIN" build --release --target x86_64-pc-windows-gnu "$@"
ls -lh "$DESKTOP_DIR/target/x86_64-pc-windows-gnu/release/yoricamera-gui.exe"
