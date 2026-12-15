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

## 6. Hosting: status and what needs the human

**Done tonight (no sudo needed):**
- dl.brbb.dk: brbb-registry upgraded to its `darwin` branch, so it accepts os=darwin.
  Data was backed up first to goon:~/backups/dl-data-2026-12-14-2257.tgz, and
  `config.toml` and `allowed_signers` were backed up there too. The `humle`
  product was added to deploy/config.toml, and the `humle` signer (~/.ssh/id_ed25519)
  to deploy/allowed_signers.
- humle.brbb.dk on goon is a serverhandler app, `/srv/serverhandler/humle-site`:
  an nginx:alpine container on 127.0.0.1:8091 that serves `dist/` with `site.conf`,
  plus `app.toml` (domain humle.brbb.dk, port 8091). Because `app.toml` describes it,
  `_nginx/app-humle-site.conf` survives a reconcile. nginx was reloaded with the
  NOPASSWD rule. Check it with `ssh goon 'curl -s -H "Host: humle.brbb.dk" http://127.0.0.1/'`
  (use 127.0.0.1, because localhost goes to IPv6 and the default site).
- Redeploy the site: `cd website && npm run build && rsync -a --delete dist/ goon:/srv/serverhandler/humle-site/dist/`
  No restart is needed.

**Needs the human (goon needs no changes):**
1. DNS: add an A record `humle 78.31.253.125` to the brbb.dk zone.
2. Edge certificate on bent (MFA): run certbot with every name, adding humle:

   ```sh
   sudo certbot certonly --nginx --cert-name brbb.dk --expand \
     -d brbb.dk -d www.brbb.dk -d api.brbb.dk -d api-dev.brbb.dk -d auth.brbb.dk -d betterbet.brbb.dk \
     -d dl.brbb.dk -d lily.brbb.dk -d registry.brbb.dk -d humle.brbb.dk
   sudo systemctl reload nginx
   ```
   The edge already forwards every *.brbb.dk name to goon, so nothing else changes.
3. Check: `curl -fsSL https://humle.brbb.dk/install.sh | sh && humle --version`
4. Optional: push the brbb-registry `darwin` branch (it is deployed but not merged into main).

## 7. Backlog: more languages (if budget remains)

Go, Zig, Ruby and PHP follow the same recipe as section 1 (grammar, symbols,
refs, deps, impact, check, fixtures, docs). They start only after C/C++, Java and
C# are merged into `night`, one agent per language with the same worktree
setup, and they go in this order:

- **Go:** `import` paths resolved through go.mod; check with `go vet` or `go build`.
- **PHP:** `use` resolved through PSR-4 in composer.json; check with `php -l` or phpstan.
- **Ruby:** `require` / `require_relative`; check with `ruby -wc` or rubocop.
- **Zig:** `@import`; check with `zig ast-check` or `zig build`.

## Result (morning of 2026-12-15)

- **Name:** humle (alias `hml`; `ccp` stays as a deprecated alias for one release).
- **Languages:** Rust, TS/JS, Python, C, C++, Java, C#, Go, PHP, Ruby, Zig.
  56 CLI tests and 42 unit tests pass, and clippy is clean.
- **Release:** humle 0.5.0 is on dl.brbb.dk for linux x86_64/aarch64 and darwin
  x86_64/aarch64 (0.4.0 is there too). A fresh install was tested in Debian.
  The darwin and aarch64 binaries have not been run on real hardware.
- **Site:** live on goon, built from `website/`. It is reachable from outside once the
  DNS record and certificate in section 6 exist.
- **Not tested for real (no toolchain here):** the check parsers for Go, PHP, Zig,
  Java, clang-tidy and RuboCop.
- **Branches:** everything is merged into `night`. The lang-*, release and site branches
  and the ../ccp-wt/ worktrees can be deleted. Master is untouched.
