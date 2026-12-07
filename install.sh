#!/bin/sh
set -eu

repo="theishandubey/spawnck"
case "${SPAWNCK_VERSION:-latest}" in
    latest) base="https://github.com/$repo/releases/latest/download" ;;
    v*) base="https://github.com/$repo/releases/download/$SPAWNCK_VERSION" ;;
    *) base="https://github.com/$repo/releases/download/v$SPAWNCK_VERSION" ;;
esac
dir="${SPAWNCK_INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    echo "spawnck install: $*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "needs $1"
}

case "$(uname -s)" in
    Linux) os=unknown-linux-musl ;;
    Darwin) os=apple-darwin ;;
    *) fail "unsupported OS $(uname -s); spawnck runs on Linux and macOS" ;;
esac

case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) fail "unsupported CPU $(uname -m); spawnck supports x86_64 and aarch64/arm64" ;;
esac

target="$arch-$os"
archive="spawnck-$target.tar.gz"

need curl
need tar
if command -v sha256sum >/dev/null 2>&1; then
    sha() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    fail "needs sha256sum or shasum to verify the download"
fi

tmp="$(mktemp -d)"
staged="$dir/.spawnck-install.$$"
trap 'rm -rf "$tmp"; rm -f "$staged"' EXIT
trap 'exit 130' INT TERM

echo "downloading $archive"
curl -fsSL "$base/$archive" -o "$tmp/$archive" || fail "download failed: $base/$archive"
curl -fsSL "$base/$archive.sha256" -o "$tmp/$archive.sha256" || fail "checksum download failed"

want="$(cut -d' ' -f1 <"$tmp/$archive.sha256")"
got="$(sha "$tmp/$archive")"
[ -n "$want" ] && [ "$want" = "$got" ] || fail "checksum mismatch for $archive (expected $want, got $got)"

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$dir"
cp "$tmp/spawnck" "$staged"
chmod 755 "$staged"
mv -f "$staged" "$dir/spawnck"

case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "warning: $dir is not on your PATH; add it to run spawnck directly" >&2 ;;
esac

"$dir/spawnck" --version
