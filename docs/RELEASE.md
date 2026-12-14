# Releasing humle

Binaries are published on `dl.brbb.dk` (the brbb-registry server, same as
lily; its URL and upload contract is in `lily/docs/DISTRIBUTION.md`). The
product name lives in one place per tool: `PRODUCT` in `xtask/src/main.rs`
and `PRODUCT`/`ALIAS` at the top of `dist/install.sh`. Until src/ is renamed,
`CRATE` in `xtask/src/main.rs` names the cargo package/binary that is built
(`ccp`); the tarball ships it under the product name.

## Platforms

| os | arch | how it is built |
|---|---|---|
| linux | x86_64 | static musl, `cargo build` in `rust:1-alpine` (docker or podman) |
| linux | aarch64 | static musl, `cargo zigbuild` in `ghcr.io/rust-cross/cargo-zigbuild` (no qemu needed) |
| darwin | x86_64, aarch64 | `cargo zigbuild` in the same image (it carries the macOS SDK; zig compiles tree-sitter's C) |

**Windows** has no native build. Run the static Linux binary in WSL (WSL1 or
WSL2): open a WSL shell and use the normal install command. Claude Code
under WSL finds the skill and hooks in the WSL home directory.

## Commands

```sh
cargo xtask dist        # build, check, pack into target/dist/<version>/ (no upload)
cargo xtask publish     # dist + signed upload + publish on dl.brbb.dk
cargo xtask publish --dry-run
cargo xtask notices     # print THIRD-PARTY-LICENSES.txt
# --os linux,darwin  --arch x86_64,aarch64  (default: all four)
```

`dist` checks each binary: linux ones are static ELF of the right machine,
darwin ones 64-bit Mach-O of the right CPU; the native one (and linux
aarch64 when qemu is registered) must print `<name> <version>`.

Each tarball `humle_<version>_<os>_<arch>.tar.gz` holds the binary `humle`,
`README.md`, `LICENSE`, `skill/SKILL.md` and `THIRD-PARTY-LICENSES.txt`.
The skill is also embedded in the binary: `humle setup` writes it to
`~/.claude/skills/` and installs the Claude Code hooks (`--no-hooks`,
`--uninstall`).

## Publish a version

1. Bump `version` in Cargo.toml, commit (publish refuses a dirty tree).
2. dl.brbb.dk must accept `os=darwin` (brbb-registry branch `darwin`) and
   `deploy/allowed_signers` on goon must allow your key for the product:
   `humle namespaces="brbb-registry" ssh-ed25519 AAAA… you@host`
   (or principal `*`).
3. `cargo xtask publish` (signs with `~/.ssh/id_ed25519`, override with
   `BRBB_SSH_KEY`; `BRBB_DL_URL` for another server). If the edge says 413,
   use the SSH tunnel from `lily/docs/DEPLOY.md`.
4. Check: `curl https://dl.brbb.dk/humle/latest`.

## Install script

`dist/install.sh` is the hosted script (served as
`https://humle.brbb.dk/install.sh`). It detects linux/darwin and
x86_64/arm64 (Rosetta shells get the arm64 build), downloads the latest
version (or `--version V`), checks its sha256, installs `humle` (plus the
`hml` symlink) to `~/.cargo/bin` when that is on PATH, else `~/.local/bin`
(`HUMLE_INSTALL_DIR` overrides), then runs `humle setup`.
