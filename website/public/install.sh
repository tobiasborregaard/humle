#!/bin/sh
# Install or update humle from dl.brbb.dk (Linux, macOS, Windows via WSL).
#
#   curl -fsSL https://humle.brbb.dk/install.sh | sh
#   curl -fsSL https://humle.brbb.dk/install.sh | sh -s -- --no-hooks
#
# Options:  --no-hooks   install the Claude Code skill but not the hooks
#           --no-setup   install the binary only (no skill, no hooks)
#           --version V  install version V instead of the latest
# Env:      HUMLE_DL_URL (default https://dl.brbb.dk), HUMLE_INSTALL_DIR
#           (default ~/.cargo/bin when that is on PATH, else ~/.local/bin)
#
# It downloads <product>_<version>_<os>_<arch>.tar.gz, checks its sha256,
# installs the binary (plus the short alias), then runs `<product> setup`,
# which writes the Claude Code skill to ~/.claude/skills and the hooks to
# ~/.claude/settings.json (a backup is kept).
set -eu

PRODUCT=humle
ALIAS=hml
DL_URL="${HUMLE_DL_URL:-https://dl.brbb.dk}"
DL_URL="${DL_URL%/}"

say() { printf '%s: %s\n' "$PRODUCT" "$*"; }
die() { printf '%s: error: %s\n' "$PRODUCT" "$*" >&2; exit 1; }

version=""
setup_args=""
do_setup=1
while [ $# -gt 0 ]; do
  case "$1" in
    --no-hooks) setup_args="--no-hooks" ;;
    --no-setup) do_setup=0 ;;
    --version) [ $# -ge 2 ] || die "--version needs a value"; version="$2"; shift ;;
    --version=*) version="${1#--version=}" ;;
    -h|--help) echo "usage: install.sh [--no-hooks] [--no-setup] [--version V]"; exit 0 ;;
    *) die "unknown option $1 (use --no-hooks, --no-setup or --version V)" ;;
  esac
  shift
done

case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  MINGW*|MSYS*|CYGWIN*|Windows_NT)
    die "Windows is supported through WSL: open a WSL shell (wsl --install) and run this there" ;;
  *) die "unsupported OS $(uname -s) (supported: Linux, macOS, Windows via WSL)" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) die "unsupported CPU $(uname -m) (supported: x86_64, arm64)" ;;
esac
# An x86_64 shell under Rosetta on Apple silicon: take the native build.
if [ "$os" = darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  arch=aarch64
fi

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 3 "$1"; }
  fetch_to() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -qO- "$1"; }
  fetch_to() { wget -qO "$2" "$1"; }
else
  die "need curl or wget"
fi
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | awk '{print $1}'; }
else
  die "need sha256sum or shasum"
fi

if [ -z "$version" ]; then
  version="$(fetch "$DL_URL/$PRODUCT/latest" | tr -d '[:space:]')" || die "cannot reach $DL_URL/$PRODUCT/latest"
  [ -n "$version" ] || die "$DL_URL/$PRODUCT/latest is empty"
fi
file="${PRODUCT}_${version}_${os}_${arch}.tar.gz"
url="$DL_URL/$PRODUCT/$version/$file"

case ":$PATH:" in
  *":$HOME/.cargo/bin:"*) default_dir="$HOME/.cargo/bin" ;;
  *) default_dir="$HOME/.local/bin" ;;
esac
bin_dir="${HUMLE_INSTALL_DIR:-$default_dir}"

tmp="$(mktemp -d 2>/dev/null || mktemp -d -t "$PRODUCT")"
trap 'rm -rf "$tmp"' EXIT INT TERM

say "downloading $PRODUCT $version ($os $arch)"
fetch_to "$url" "$tmp/$file" || die "download failed: $url"
want="$(fetch "$url.sha256" | awk '{print $1}')" || die "download failed: $url.sha256"
got="$(sha256 "$tmp/$file")"
[ -n "$want" ] && [ "$want" = "$got" ] || die "sha256 mismatch for $file (expected $want, got $got)"

mkdir -p "$tmp/x"
tar -xzf "$tmp/$file" -C "$tmp/x"
[ -f "$tmp/x/$PRODUCT" ] || die "$file has no $PRODUCT binary"
"$tmp/x/$PRODUCT" --version >/dev/null 2>&1 || die "the downloaded binary does not run on this machine"

old=""
[ -x "$bin_dir/$PRODUCT" ] && old="$("$bin_dir/$PRODUCT" --version 2>/dev/null | awk '{print $2}')" || true
mkdir -p "$bin_dir"
# Replace by rename: a running copy (the live view) keeps its old inode.
cp "$tmp/x/$PRODUCT" "$bin_dir/.$PRODUCT.new"
chmod 755 "$bin_dir/.$PRODUCT.new"
mv -f "$bin_dir/.$PRODUCT.new" "$bin_dir/$PRODUCT"
ln -sf "$PRODUCT" "$bin_dir/$ALIAS"
# humle was called ccp: a ccp binary becomes a deprecated alias for one release.
if [ -f "$bin_dir/ccp" ] && [ ! -L "$bin_dir/ccp" ]; then
  ln -sf "$PRODUCT" "$bin_dir/ccp"
  say "ccp is now $PRODUCT: \`ccp\` stays as a deprecated alias for one release"
fi

if [ -z "$old" ]; then
  say "installed $PRODUCT $version -> $bin_dir/$PRODUCT (alias: $ALIAS)"
elif [ "$old" = "$version" ]; then
  say "reinstalled $PRODUCT $version -> $bin_dir/$PRODUCT"
else
  say "updated $PRODUCT $old -> $version ($bin_dir/$PRODUCT)"
fi

if [ "$do_setup" = 1 ]; then
  # Skill (embedded in the binary) + Claude Code hooks.
  # shellcheck disable=SC2086
  "$bin_dir/$PRODUCT" setup $setup_args || die "$PRODUCT setup failed"
  # A running live view keeps serving the old page: restart it on the new binary.
  if command -v pkill >/dev/null 2>&1 && pkill -f "($PRODUCT|ccp) ui --port" 2>/dev/null; then sleep 1; fi
fi

if grep -qi microsoft /proc/version 2>/dev/null; then
  say "WSL detected: the live view (http://localhost:6001) opens in your Windows browser too"
fi
case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *) say "note: $bin_dir is not on PATH; add this to your shell profile:"
     printf '    export PATH="%s:$PATH"\n' "$bin_dir" ;;
esac
