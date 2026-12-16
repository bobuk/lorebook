#!/bin/sh
# Build lb (lorebook) from this checkout and install it into ${PREFIX:-$HOME/.local}/bin.
#
#   ./install.sh                     # -> ~/.local/bin/lb
#   PREFIX=/opt/lorebook ./install.sh
#
# Needs: cargo (Rust >= 1.89) and git.
set -eu

PREFIX="${PREFIX:-$HOME/.local}"
BIN="$PREFIX/bin"
for arg in "$@"; do
    case "$arg" in
        -h | --help)
            sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "install.sh: unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

die() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

case "$(uname -s)" in
    Darwin | Linux) ;;
    *) echo "warning: lb is developed on macOS and Linux; $(uname -s) is untested" >&2 ;;
esac
command -v git >/dev/null 2>&1 || die "git is not installed"
command -v cargo >/dev/null 2>&1 || die "cargo is not installed: get Rust from https://rustup.rs"

SRC="$(cd "$(dirname "$0")" && pwd)"
[ -f "$SRC/Cargo.toml" ] || die "run install.sh from a lorebook checkout ($SRC has no Cargo.toml)"

echo "building lb (release) in $SRC"
cargo build --release --locked -p lorebook --manifest-path "$SRC/Cargo.toml"
TARGET_DIR="${CARGO_TARGET_DIR:-$SRC/target}"
BUILT="$TARGET_DIR/release/lb"
[ -x "$BUILT" ] || die "build finished but $BUILT is missing"

mkdir -p "$BIN"
cp "$BUILT" "$BIN/lb.new" && mv "$BIN/lb.new" "$BIN/lb"
echo "installed $BIN/lb ($("$BIN/lb" --version))"
case ":$PATH:" in
    *":$BIN:"*) ;;
    *) echo "note: $BIN is not in PATH" ;;
esac
