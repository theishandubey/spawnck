#!/bin/sh
set -eu

repo="theishandubey/spawnck"
dir="${SPAWNCK_INSTALL_DIR:-$HOME/.local/bin}"
requested="${SPAWNCK_VERSION:-latest}"

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
    tty=1
    bold=$(printf '\033[1m')
    dim=$(printf '\033[2m')
    green=$(printf '\033[32m')
    yellow=$(printf '\033[33m')
    red=$(printf '\033[31m')
    reset=$(printf '\033[0m')
    tick="${green}✓${reset}"
else
    tty=
    bold=
    dim=
    green=
    yellow=
    red=
    reset=
    tick="ok"
fi

say() { printf '%s\n' "$*"; }
field() { printf '  %s%-9s%s %s\n' "$dim" "$1" "$reset" "$2"; }
done_step() { printf '  %s %s\n' "$tick" "$*"; }
warn() { printf '  %s!%s %s\n' "$yellow" "$reset" "$*"; }
fail() {
    printf '%sspawnck install: %s%s\n' "$red" "$*" "$reset" >&2
    exit 1
}
need() {
    command -v "$1" >/dev/null 2>&1 || fail "needs $1"
}
tilde() {
    case "$1" in
        "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
        *) printf '%s' "$1" ;;
    esac
}

need curl
need tar
if command -v sha256sum >/dev/null 2>&1; then
    sha() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    fail "needs sha256sum or shasum to verify the download"
fi

kernel="$(uname -s)"
machine="$(uname -m)"
case "$kernel" in
    Linux)
        os=unknown-linux-musl
        os_name="$(. /etc/os-release 2>/dev/null && printf '%s' "${PRETTY_NAME:-}")" || os_name=
        os_name="Linux${os_name:+ ($os_name)}"
        ;;
    Darwin)
        os=apple-darwin
        os_name="macOS $(sw_vers -productVersion 2>/dev/null || true)"
        ;;
    *) fail "unsupported OS $kernel; spawnck runs on Linux and macOS" ;;
esac

cpu_note=
case "$machine" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) fail "unsupported CPU $machine; spawnck supports x86_64 and aarch64/arm64" ;;
esac
if [ "$kernel" = Darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
    arch=aarch64
    cpu_note=" (under Rosetta; installing the native Apple silicon build)"
fi

target="$arch-$os"
archive="spawnck-$target.tar.gz"

case "$requested" in
    latest)
        tag="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest" 2>/dev/null || true)"
        tag="${tag##*/}"
        case "$tag" in v[0-9]*) ;; *) tag= ;; esac
        ;;
    v*) tag="$requested" ;;
    *) tag="v$requested" ;;
esac
if [ -n "$tag" ]; then
    base="https://github.com/$repo/releases/download/$tag"
    label="${tag#v}"
else
    base="https://github.com/$repo/releases/latest/download"
    label="latest"
fi

old=
if [ -x "$dir/spawnck" ]; then
    old="$("$dir/spawnck" --version 2>/dev/null | awk '{print $2}')" || old=
fi
case "$old" in
    "") plan="$label" ;;
    "$label") plan="$label (reinstalling)" ;;
    *) plan="$label (upgrading from $old)" ;;
esac

say ""
say "  ${bold}spawnck${reset} installer"
say ""
field os "$os_name"
field cpu "$machine$cpu_note"
field target "$target"
field version "$plan"
field into "$(tilde "$dir")"
say ""

tmp="$(mktemp -d)"
staged="$dir/.spawnck-install.$$"
trap 'rm -rf "$tmp"; rm -f "$staged"' EXIT
trap 'exit 130' INT TERM

if [ -n "$tty" ]; then
    curl -fL --progress-bar "$base/$archive" -o "$tmp/$archive" ||
        fail "download failed: $base/$archive"
else
    curl -fsSL "$base/$archive" -o "$tmp/$archive" ||
        fail "download failed: $base/$archive"
fi
curl -fsSL "$base/$archive.sha256" -o "$tmp/$archive.sha256" || fail "checksum download failed"
done_step "downloaded $archive ($(wc -c <"$tmp/$archive" | awk '{printf "%d KB", $1 / 1024 + 0.5}'))"

want="$(cut -d' ' -f1 <"$tmp/$archive.sha256")"
got="$(sha "$tmp/$archive")"
[ -n "$want" ] && [ "$want" = "$got" ] || fail "checksum mismatch for $archive (expected $want, got $got)"
done_step "verified SHA-256 $(printf '%.16s' "$got")"

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$dir"
cp "$tmp/spawnck" "$staged"
chmod 755 "$staged"
mv -f "$staged" "$dir/spawnck"
done_step "installed $(tilde "$dir/spawnck")"

version="$("$dir/spawnck" --version)"

say ""
say "  ${green}${bold}$version is ready.${reset}"

on_path=1
case ":$PATH:" in
    *":$dir:"*) ;;
    *) on_path= ;;
esac
found="$(command -v spawnck 2>/dev/null || true)"

if [ -z "$on_path" ]; then
    case "$(basename "${SHELL:-sh}")" in
        zsh) add="echo 'export PATH=\"$dir:\$PATH\"' >> ~/.zshrc" ;;
        bash) add="echo 'export PATH=\"$dir:\$PATH\"' >> ~/.bashrc" ;;
        fish) add="fish_add_path $dir" ;;
        *) add="echo 'export PATH=\"$dir:\$PATH\"' >> ~/.profile" ;;
    esac
    say ""
    warn "$(tilde "$dir") is not on your PATH. Add it, then open a new terminal:"
    say "      $add"
elif [ -n "$found" ] && [ "$found" != "$dir/spawnck" ]; then
    say ""
    warn "another spawnck at $found comes first on your PATH; remove it or put $(tilde "$dir") first."
fi

say ""
say "  ${dim}This machine right now:${reset}"
now="$("$dir/spawnck" check 2>&1)" || true
say "    $now"

say ""
say "  ${bold}Next steps${reset}"
say "    spawnck status                            ${dim}see every signal and its rating${reset}"
say "    spawnck check --needs mem=2G              ${dim}ask before starting a 2 GB job${reset}"
say "    claude mcp add spawnck -- spawnck serve   ${dim}let Claude Code ask for itself${reset}"
say "    npx skills add theishandubey/spawnck      ${dim}teach your agents when to check${reset}"
say ""
say "  Docs: https://spawnck.ishandubey.com"
say ""
