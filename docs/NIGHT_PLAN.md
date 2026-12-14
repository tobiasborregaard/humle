# Night plan (2026-12-14 → 15)

All work lands on the `night` branch (master is untouched until reviewed).
Agent branches merge into `night`; each agent registers with `ccp agent` and
uses ccp for reading and editing.

## 1. Languages (parallel, worktrees in ../ccp-wt/)

| Agent | Branch | Scope |
|---|---|---|
| lang-cc | lang-c | C and C++ (`.c .h .cc .cpp .cxx .hpp .hh`) |
| lang-java | lang-java | Java, plus a Python parity audit (Python already exists) |
| lang-cs | lang-csharp | C# |

Every language needs: parsing (`lang.rs`), map / outline / show / refs
(`symbols.rs`), replace / insert / edit syntax checks, `deps` (`imports.rs`:
`#include`, `import`, `using`), `impact` shapes where practical, `ccp check`
(gcc/clang `-fsyntax-only` or clang-tidy, javac, `dotnet build`), tests with
fixtures in `tests/fixtures/`, SKILL.md and README updated.

## 2. Name and brand: **humle** (chosen by the user; alias `hml`)

Three naming agents each propose names, then all three vote on the pooled
shortlist. The criteria are: short CLI name, free on crates.io, not a known
dev tool, sounds like a sibling of **lily**, and it works as `humle.brbb.dk`.
The winner gets a logo (SVG, monochrome plus colour) and a palette.

## 3. Website: `humle.brbb.dk`

Astro static site modelled on `lily/website`: landing page, install, docs
(the commands, the live view, languages), and the version list read from
dl.brbb.dk. It lives in `website/` with a deploy script like lily's.

## 4. Release: dl.brbb.dk

- An `xtask` like lily's: `dist` and `publish`, signed uploads.
- Targets: linux x86_64 and aarch64 (static musl), macOS x86_64 and aarch64
  (cargo-zigbuild in Docker).
- Windows: no native build. It is supported through WSL with the Linux binary.
- brbb-registry has to accept `os = darwin`. Check this, and extend it if needed.
- `install.sh` detects the OS and arch, downloads from dl.brbb.dk, and installs
  the skill and hooks.

## 5. Rename

This comes after the language branches are merged. It covers the crate, the
binary, the skill name, the hooks, the `~/.cache/humle` directory with a
migration from ccp, the docs, and the live view title. A `ccp` alias stays
for one version.

## 6. Hosting: needs the human (no sudo on goon; bent needs MFA)

1. DNS: an A record `humle.brbb.dk → 78.31.253.125`.
2. Edge certificate on bent: rerun certbot with every name plus `humle.brbb.dk`
   (see lily/docs/DEPLOY.md).
3. goon nginx: either `sudo install` the conf into `/etc/nginx/conf.d/`, or
   serve the site through a serverhandler app.
4. Add the product signer to `/srv/serverhandler/brbb-dl/deploy/allowed_signers`.
   This file is writable without sudo, so it is done tonight.

## 7. Backlog: more languages (if budget remains)

Go, Zig, Ruby and PHP follow the same recipe as section 1 (grammar, symbols,
refs, deps, impact, check, fixtures, docs). They start only after C/C++, Java and
C# are merged into `night`, one agent per language with the same worktree
setup, and they go in this order:

- **Go:** `import` paths resolved through go.mod; check with `go vet` or `go build`.
- **PHP:** `use` resolved through PSR-4 in composer.json; check with `php -l` or phpstan.
- **Ruby:** `require` / `require_relative`; check with `ruby -wc` or rubocop.
- **Zig:** `@import`; check with `zig ast-check` or `zig build`.
