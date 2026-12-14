#!/usr/bin/env bash
# Install or update humle (formerly ccp): the binary (~/.cargo/bin/humle, with
# the short alias hml) and the Claude Code skill (~/.claude/skills/humle).
# Re-run any time to update. An earlier ccp install (binary, skill, hooks,
# ~/.cache/ccp) is migrated; `ccp` stays as a deprecated alias for one release.
#
#   ./install.sh            build and install (or update) both
#   ./install.sh --pull     git pull --ff-only first, then install
#   ./install.sh --check    show installed vs source version, change nothing
#   ./install.sh --no-hooks  install without Claude Code hooks
#   ./install.sh --uninstall
#
# Hooks (in ~/.claude/settings.json, backup kept): SessionStart starts the
# live view (http://localhost:6001) and tells Claude to use humle; PreToolUse
# keeps .env files out of Read/Grep and turns big whole-file Reads back to
# humle once; PostToolUse puts Read/Edit/Write into the live view.
set -euo pipefail

SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKILL_DIR="${CLAUDE_SKILLS_DIR:-$HOME/.claude/skills}/humle"
BIN_DIR="${CARGO_HOME:-$HOME/.cargo}/bin"

say() { printf '\033[1;34mhumle:\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mhumle:\033[0m %s\n' "$*" >&2; exit 1; }

source_version() { sed -n 's/^version = "\(.*\)"/\1/p' "$SRC/Cargo.toml" | head -1; }
installed_version() {
  if [ -x "$BIN_DIR/humle" ]; then "$BIN_DIR/humle" --version 2>/dev/null | awk '{print $2}'; fi
}
skill_version() { [ -f "$SKILL_DIR/VERSION" ] && cat "$SKILL_DIR/VERSION" || true; }

case "${1:-}" in
  --check)
    echo "source:    $(source_version) ($SRC)"
    echo "binary:    $(installed_version) $BIN_DIR/humle"
    echo "skill:     $(skill_version) $SKILL_DIR"
    exit 0
    ;;
  --uninstall)
    [ -x "$BIN_DIR/humle" ] && "$BIN_DIR/humle" hook uninstall || true
    rm -f "$BIN_DIR/humle" "$BIN_DIR/hml"
    [ -L "$BIN_DIR/ccp" ] && rm -f "$BIN_DIR/ccp"
    rm -rf "$SKILL_DIR"
    say "removed $BIN_DIR/humle, $BIN_DIR/hml and $SKILL_DIR (the live feed ~/.cache/humle is left in place)"
    exit 0
    ;;
  --pull)
    if git -C "$SRC" remote | grep -q .; then
      say "pulling latest source"
      git -C "$SRC" pull --ff-only
    else
      say "no git remote configured; installing the local source"
    fi
    ;;
  ""|--no-hooks) ;;
  *) die "unknown option $1 (use --pull, --check, --no-hooks or --uninstall)" ;;
esac

command -v cargo >/dev/null || die "cargo not found; install Rust from https://rustup.rs"

old="$(installed_version)"
new="$(source_version)"

say "building humle $new (release)"
cargo install --path "$SRC" --force --locked --quiet
# The old name: drop the ccp package, keep `ccp` working as a symlink.
if [ -f "$BIN_DIR/ccp" ] && [ ! -L "$BIN_DIR/ccp" ]; then
  cargo uninstall ccp --quiet 2>/dev/null || rm -f "$BIN_DIR/ccp"
  ln -sf humle "$BIN_DIR/ccp"
  say "ccp is now humle: \`ccp\` stays as a deprecated alias for one release"
fi
ln -sf humle "$BIN_DIR/hml"

# Sanity check before touching the skill: the new binary must run.
"$BIN_DIR/humle" --version >/dev/null || die "installed binary does not run"

if [ -z "$old" ]; then
  say "installed humle $new -> $BIN_DIR/humle"
elif [ "$old" = "$new" ]; then
  say "reinstalled humle $new (rebuilt from current source)"
else
  say "updated humle $old -> $new"
fi
# Skill (embedded in the binary) + hooks; also removes the old ccp skill and hooks.
setup_args=""
if [ "${1:-}" = "--no-hooks" ]; then setup_args="--no-hooks"; fi
# shellcheck disable=SC2086
"$BIN_DIR/humle" setup $setup_args | while IFS= read -r line; do say "$line"; done
# A running live view keeps serving the old page: restart it on the new binary.
if pkill -f "(humle|ccp) ui --port" 2>/dev/null; then sleep 0.3; fi
say "$("$BIN_DIR/humle" ui --ensure 2>&1 || true)"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "note: $BIN_DIR is not on PATH; add it to use humle from any shell" ;;
esac
