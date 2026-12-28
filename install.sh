#!/bin/sh
# Install Erg from a GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/erg-lang/erg/main/install.sh | sh
#
# Environment:
#   ERG_VERSION      version to install, without the leading `v` (default: the latest release)
#   ERG_INSTALL_DIR  where to install (default: $HOME/.erg)
#
# The executable goes to $ERG_INSTALL_DIR/bin and the standard library to
# $ERG_INSTALL_DIR/lib, which is where the executable looks for it (one level up from
# itself). The library is copied over any existing one rather than replacing it, so that
# packages already installed under lib/pkgs survive.

set -eu

REPO="erg-lang/erg"
INSTALL_DIR="${ERG_INSTALL_DIR:-$HOME/.erg}"

err() {
    echo "error: $*" >&2
    exit 1
}

target() {
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$os" in
    Linux)
        case "$arch" in
        x86_64 | amd64) echo "x86_64-unknown-linux-gnu" ;;
        aarch64 | arm64) echo "aarch64-unknown-linux-gnu" ;;
        armv7l | armv6l) echo "armv7-unknown-linux-gnueabihf" ;;
        *) err "no release is built for $os $arch; build from source with \`cargo install erg\`" ;;
        esac
        ;;
    Darwin)
        case "$arch" in
        x86_64) echo "x86_64-apple-darwin" ;;
        arm64) echo "aarch64-apple-darwin" ;;
        *) err "no release is built for $os $arch; build from source with \`cargo install erg\`" ;;
        esac
        ;;
    MINGW* | MSYS* | CYGWIN*)
        err "on Windows, use install.ps1 instead"
        ;;
    *)
        err "unsupported OS: $os; build from source with \`cargo install erg\`"
        ;;
    esac
}

download() {
    # $1: url, $2: destination
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -q "$1" -O "$2"
    else
        err "neither curl nor wget is available"
    fi
}

TARGET="$(target)"
if [ -n "${ERG_VERSION:-}" ]; then
    URL="https://github.com/$REPO/releases/download/v$ERG_VERSION/erg-$TARGET.tar.gz"
else
    URL="https://github.com/$REPO/releases/latest/download/erg-$TARGET.tar.gz"
fi

TMP="$(mktemp -d)"
# shellcheck disable=SC2064 # the directory to remove is the one made just now, not one named later
trap "rm -rf '$TMP'" EXIT INT TERM

echo "downloading $URL"
download "$URL" "$TMP/erg.tar.gz" || err "download failed; check the version and the network"
tar -xzf "$TMP/erg.tar.gz" -C "$TMP" || err "the downloaded archive could not be read"
[ -f "$TMP/erg" ] || err "the archive holds no \`erg\` executable"

mkdir -p "$INSTALL_DIR/bin" "$INSTALL_DIR/lib"
cp "$TMP/erg" "$INSTALL_DIR/bin/erg"
chmod +x "$INSTALL_DIR/bin/erg"
if [ -d "$TMP/lib" ]; then
    cp -R "$TMP/lib/." "$INSTALL_DIR/lib/"
fi

echo "installed $("$INSTALL_DIR/bin/erg" --version 2>/dev/null || echo erg) to $INSTALL_DIR/bin/erg"

if ! command -v python3 >/dev/null 2>&1 && ! command -v python >/dev/null 2>&1; then
    echo "warning: no Python interpreter found. Erg compiles to Python bytecode and needs Python 3.11+." >&2
fi

case ":$PATH:" in
*":$INSTALL_DIR/bin:"*) ;;
*)
    echo
    echo "Add it to your PATH:"
    echo "    export PATH=\"$INSTALL_DIR/bin:\$PATH\""
    ;;
esac
