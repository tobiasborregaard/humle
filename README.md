# humle

**Code understanding for Claude Code, in a fraction of the tokens.**

Formerly ccp. Hosted at [humle.brbb.dk](https://humle.brbb.dk); `hml` is a short alias.

`humle` is a small Rust CLI that parses your code with tree-sitter and answers
the questions an AI coding agent keeps asking, *what is in this repo, where
is this defined, who uses it, did my change break anything*, in compact,
line-numbered text instead of whole files. It also edits code by symbol
name, runs your type checkers and linters as one-line findings, and manages
`.env` files without a single secret value ever entering the conversation.

Languages: **Rust, TypeScript/JavaScript, Python, C, C++, Java, C#, Go, PHP, Ruby, Zig.** Honours `.gitignore`.

```
$ humle show engine.rs:Engine::sync_workspace
== src/engine.rs:3064-3107 Engine::sync_workspace (method)
    /// Pull the workspace repo now (single-repo mode only). Pipelines are re-read from disk on
    /// every request, so new commits take effect immediately; cached analysis is dropped.
    pub async fn sync_workspace(&self) -> Result<WorkspaceInfo> {
        let mode = self.st().repo.clone();
        …
```

## Why

An agent that reads whole files to find one function pays for every line of
them, and pays again when it re-reads after an edit. On a real 2.4 MB
Rust/JS project ([measured](#numbers)):

| To learn… | Reading files | With humle |
|---|---|---|
| what the whole project contains | 2.4 MB | **17 KB** `humle map` |
| what is in a 217 KB file | 217 KB | **22 KB** `humle outline` |
| one method | 217 KB | **2 KB** `humle show Type::method` |
| every use of a type, across 10 files | grep + reads | **3 KB** `humle refs Type` |
| whether the workspace builds and lints clean | pages of `cargo clippy` | **one line**: `cargo clippy: ok` |

Less context also means fewer turns: an exact symbol and its line range
answer the question directly, so the agent doesn't have to look around.

## Quick start

```bash
curl -fsSL https://humle.brbb.dk/install.sh | sh
```

installs the latest release (Linux, macOS, Windows via WSL) with its skill
and hooks. Or build from source:

```bash
git clone git@github.com:tobiasborregaard/humle.git
cd humle
./install.sh        # binary -> ~/.cargo/bin/humle (+ hml), skill -> ~/.claude/skills/humle, hooks
```

Coming from ccp: either install migrates it (skill, hooks, `~/.cache/ccp`);
`ccp` keeps working as a deprecated alias for one release, and
`CCP_AGENT` is still read as a fallback for `HUMLE_AGENT`.

Needs a Rust toolchain (edition 2024, Rust 1.85+) and git. Start a new
Claude Code session: the skill tells Claude when to reach for `humle`, and the
hooks keep it honest (see [Claude Code integration](#claude-code-integration)).

```bash
./install.sh --pull       # update from git, then install
./install.sh --check      # installed vs source version
./install.sh --no-hooks   # binary and skill only
./install.sh --uninstall
```

Tab completion, symbols included: `source <(COMPLETE=zsh humle)` in `~/.zshrc`
(bash: `COMPLETE=bash`).

## A tour

### Understand

```bash
humle overview                 # git state, languages, layout, manifests, scripts, every config file (key names only)
humle map [PATH]               # every file with its definitions as one-line signatures
humle outline FILE...          # symbols with line ranges, fields and first doc line
humle show NAME...             # the source of definitions, docs and attributes included
humle refs NAME...             # where identifiers are used, from the syntax tree
humle deps [FILE]              # imports and importers, or the whole graph with its hub files
```

`humle show` accepts whatever is quickest to type:

| Form | Example |
|---|---|
| name | `humle show parse_config` |
| method | `humle show Engine::run`, `humle show Store.save` |
| in one file | `humle show src/engine.rs:Engine::run` |
| file by its tail, if unique | `humle show engine.rs:Engine::run` |
| innermost symbol at a line | `humle show src/engine.rs:120` |
| a line range | `humle show src/engine.rs:120-160` |
| a file or directory | `humle show src/tui` (its outline) |

Ambiguous names list their candidates with `file:line`, which is often the
fastest map of every layer a feature passes through.

`humle map` always fits in `--limit` lines (400): it degrades from full
signatures to top-level names to `Type{methods}` to one line per directory.
Generated code (a `do not edit` header, OpenAPI clients) shows as a
names-only API surface. Secret-looking constants (`API_KEY = "…"`) are masked.

`humle refs` skips comments and strings, so its hits are real uses, and marks
definitions with `def`. Both take several targets per call. Output is capped
with a `… N more (use …)` footer (outline 400 lines, refs 80 hits), but a
definition you asked for by name is always printed whole.

### Change

For an agent, output tokens are the expensive ones, and a classic edit
repeats old code just to find its place. `humle edit` sends only the new
lines: each edit is anchored by a symbol and a short marker, and a whole
step's edits, across files, go in one call.

```bash
humle edit <<'EOF'
@ model.rs:Status end
pub path: String,
@ engine.rs:Engine::sync after "let cfg ="
let retries = cfg.retries;
@ Engine::sync sub "timeout: 5" "timeout: 30"
@ Engine::sync delete "dbg!("
EOF
```
```
src/model.rs: 1 edit, +1 -0 (line 3)
src/engine.rs: 3 edits, +2 -2 (lines 6-7)
syntax ok
may need updating: 1 struct literal of Status (fields +path)
  src/main.rs:5  let s = Status { name: "a".into() };
```

- **Ops:** `end`/`start` (a new field, method or statement), `after`,
  `before` and `replace "marker"`, `delete "marker"`, `sub "old" "new"`.
  A marker is a short piece of one line that must be unique inside the
  symbol; otherwise humle lists the candidates.
- **Indentation:** bodies are written at column 0 and re-indented to fit
  where they land.
- **All or nothing:** every edit is resolved and applied in memory, each
  touched file is syntax-checked, and only then is everything written.
  `--dry-run` shows a compact diff.
- **Impact hints:** when a struct's fields or a function's parameters
  change, the output lists the struct literals and call sites that no
  longer fit (Rust, Python, TS/JS, C/C++, C#, Go, PHP, Ruby, Zig), so the follow-up fix needs no extra
  lookup.

Whole definitions can be swapped or added directly; these give the same
hints:

```bash
humle replace Engine::run < new_run.rs          # swap a definition (docs and attributes included)
humle replace src/lib.rs:10-14 < lines.rs       # or any line range
humle insert --after Engine::run < method.rs    # add next to a symbol
```

Edits that would add syntax errors are refused and nothing is written
(`--force` writes anyway, `--dry-run` previews).

### Check

```bash
humle check                    # every checker the project has, in parallel
humle check --changed          # warnings only for files you changed; errors from anywhere
humle check --tool tsc         # one tool
humle check src/pages          # findings under a path
```

Runs whatever the project has: `tsc` and `eslint` from `node_modules/.bin`,
`cargo clippy --workspace --all-targets` (or `cargo check`), `ruff`, `mypy`
and `pyright` from the virtualenv, for Java `./gradlew compileJava`,
`mvn compile`, or else `javac` on the changed files, `dotnet build` next to a
`.sln`/`.csproj`, `go vet ./...` next to a `go.mod`, and for C/C++ projects (CMake, Make, meson or
`compile_commands.json`) `clang-tidy` with the compile database, else
`clang`/`gcc -fsyntax-only` on the changed sources, and for PHP `php -l` on
the changed files plus `vendor/bin/phpstan` when installed, and for Ruby `ruby -wc`
on the changed files plus RuboCop (`--format emacs`) when installed, and for Zig `zig build`
next to a `build.zig`, else `zig ast-check` on the changed files. Each finding is one line plus the offending source line, errors first:

```
cargo clippy: 1 error (1 in unchanged files, shown: the change likely caused it)  [changed files only: 1]
src/tui/tests.rs:74:29 E0063 missing field `path` in initializer of `sources::SourceStatus`
    | app.data.sources = vec![SourceStatus {
```

`--changed` filters warnings but never hides errors: adding a struct field
breaks the test fixture you didn't touch, and that is exactly the error you
need to see.

### Secrets

The agent never needs to see a secret, so humle never prints one:

```bash
humle env                                      # key names per .env* file, empty ones marked
humle env check                                # key x file matrix: set:A / empty / missing (same letter = same value)
humle env set API_TOKEN --gen sha256           # also hex:N, sha512, base64:N, base64url:N, alnum:N, uuid
humle env set DB_URL --from .env.prod:DB_URL --file .env.staging
humle env set STRIPE_KEY --stdin --file .env   # for you to run: the value goes straight to the file
humle env rename OLD NEW
humle env unset KEY
```

File permissions are kept, and new files are created `0600`. With the hooks
installed, `Read` and `Grep` refuse `.env` files outright.

## Claude Code integration

`install.sh` installs a skill (`~/.claude/skills/humle/SKILL.md`) and hooks in
`~/.claude/settings.json` (a backup is kept):

- **Session start:** launches the live view and reminds Claude to use humle.
- **Before `Read`/`Grep`:** refuses `.env` files. A whole-file `Read` of a
  source file over 300 lines is sent back once with a pointer to
  `humle outline` / `humle show`; a second attempt, or a read with
  offset/limit, goes through.
- **After `Read`/`Edit`/`Write`:** records the file in the live view.

### Several agents

When work is split across subagents, each names itself so you can see who
is working where:

```bash
humle agent lead --task "fix the login flow"
HUMLE_AGENT=tester humle agent tester --task "regression tests"   # subagents prefix every call
HUMLE_AGENT=tester humle agent --done                              # and sign off at the end
```

### Plan board

All agents work from one shared plan, `plan.hml` at the root of the main
checkout (so every worktree sees the same board). It is plain Markdown with
three sections, `Plan`, `Found` (follow-up work found on the way) and `Bugs`
(to fix later), and items like `- [~] #2 Left panel in live.html @ui`. The
lead writes it before splitting the work; agents claim items, tick them off,
and file what they stumble on instead of drifting off task. An agent that
finishes takes the next open item:

```bash
humle plan new "login rewrite" <<'EOF'        # one task per line; --force appends to an open board
Parse the new token format
Left panel in live.html
EOF
humle plan                                    # print the board
humle plan take 2                             # claim #2 (doing, owner = this agent)
humle plan done 2 --note "merged in a1b2c3"   # tick it, prints the next open item
humle plan add "write the changelog"          # add to Plan (--found / --bug for the other sections)
humle plan drop 2                             # hand it back (also reopens a skipped one)
humle plan skip 3 --note "not needed"         # [-]: will not be done
humle plan edit 3 "new text"                  # reword it
humle plan rm 3                               # delete it
humle plan next                               # take the first open item, or "nothing open"
```

Writes are locked, so several agents can update the board at once, and hand
edits to `plan.hml` are fine. The skill tells agents to work this way.

### Fresh context per task

The boards hold the state, so an agent can start each new task with a clean
context: the skill has a lead give every plan item to a new subagent, and a
main session end its turn after an item so you can `/clear`. After `/clear`
(or a compaction) the SessionStart hook points at the open plan, and one call
brings the agent back up to speed:

```bash
humle resume core     # your items, the next open one, board messages for you, your recent files
```

### humle start: agents in tmux

`humle start` runs the plan with Claude Code agents in tmux, every item in a
fresh session:

```bash
humle plan new "login rewrite" < tasks.txt   # or: humle start --prompt "goal" (the first agent writes the plan)
humle start --ui --agents 2                   # tmux session humle-<repo>, live view in the browser
```

The session has a `humle` window (`humle watch` and the supervisor) and an
`agents` window with one pane per agent (`worker-1`, … or `--names a,b`;
`--claude-args "..."` is passed to `claude`). The supervisor takes the next
open item for an agent, starts `claude` in its pane with a prompt naming that
item, and when the agent ticks it with `humle plan done`, restarts the pane
with the next one: a new session, not `/clear` typed into the old one. The
ticked session first gets a grace period to finish its last message: until
its pane sits idle, at most `--grace` seconds (20). An agent whose pane dies
hands its item back. When the plan is done, the supervisor starts one more
session that writes `CHANGELOG.md`. Running `humle start` again attaches to
the session.

By default the agents share one checkout, so give them items that touch
different files. With `--worktrees` every agent works in its own git worktree,
`.humle/worktrees/<name>` on branch `humle/<name>` (kept out of `git status`
via `.git/info/exclude`), reset to your current branch for every item. The
agent commits there; when it ticks the item, the supervisor commits anything
left over and merges the branch into your branch in the main checkout
(`--no-ff`, one merge commit per item). A merge that fails is aborted and only
that agent pauses: the board tells you to `git merge humle/<name>` by hand,
and the agent goes on once the branch is merged. Leftovers of an item that was
not done are stashed and unmerged commits kept on a side branch, never thrown
away.

The Stop hook keeps agents honest: an agent that stops with unread board
messages, or with an item it took but did not tick, is sent back once to
answer or to `humle plan done` / `humle plan drop` it.

### Project brief and changelog

`.humle/project.md` is a short brief of the project (purpose, architecture,
conventions, how to build and test, gotchas) that every session gets from the
SessionStart hook, capped at 60 lines. When it is missing, the first agent
claims it with `humle brief --claim` and writes it from `humle overview` and
`humle map`; a brief more than 50 commits old is marked as possibly stale.

```bash
humle brief             # print it
humle brief --claim     # claim the writing (one agent at a time, 15 min), prints the instructions
humle changelog         # the plan's done items with notes + git log since the plan began
humle changelog --prompt  # the same, as a prompt for a release-notes session
```

### Skills per language

`humle skills` installs vetted best-practice skills for the languages it finds
into the project's `.claude/skills/`. Every entry is pinned to a commit and a
sha256 of its files, checked before anything is copied; humle asks before it
downloads, and updates or removes only skills it installed itself.

```bash
humle skills            # languages found, matching skills, what is installed
humle skills sync       # show the plan, ask, fetch, verify, install (--yes: no question)
humle skills hash DIR   # the hash to pin a skill of your own in .humle/skills.json
```

The built-in list is short on purpose (Rust, React, Java): a skill is
instructions your agents follow, so an entry is only added after its licence
and every file were read. Add your own in `.humle/skills.json`, same format.

### Message board

Agents write to each other, and to you, on one shared board: `board.jsonl`
next to `plan.hml` (local, git-ignored). They use it to ask for clarity or
help, to warn the others about an interface change that affects them, to hand
over findings and to answer each other's questions. You read and write along
in the live view, where your messages show as `you`.

```bash
humle msg                                   # the last 20 messages: #3 12:04 core → ui ? text
humle msg "Token is now Token{kind,span}"   # to everyone
humle msg "rebase on night" --to ui         # to one agent (--to you: to the user)
humle msg "who owns the plan lock?" --ask   # a question that needs an answer (?)
humle msg "plan.rs does" --re 3             # answer #3 (↳#3)
humle msg --new                             # only what is new for this agent, marks it read
humle msg --all                             # the whole board
```

Messages reach the agents by themselves: with the hooks installed, an agent
gets its unread messages after its next tool call (any tool), and an agent
about to stop is shown them first. Under `humle start` the supervisor also
types them into the pane of an agent that sits idle. Without the hooks, the
next humle command prints one line on stderr,
`humle: 2 new on the board (1 from you): humle msg --new`.

### Feedback

Agents that hit a gap in humle send one short suggestion to the maintainers,
and so can you:

```bash
humle feedback --kind missing --command refs "refs cannot limit hits to one file type"
humle feedback --dry-run "..."     # print what would be sent
```

It sends only the text, its kind (idea, bug, missing, docs, other), the command
it is about, the humle version and the OS name to
`https://humle.brbb.dk/api/feedback` (through `curl`), nothing else. Text with
file paths, e-mail addresses or token-like strings is refused before sending.
`HUMLE_FEEDBACK=0` turns it off; `HUMLE_FEEDBACK_URL` sends elsewhere. The
server is in [`feedback/`](feedback/).

### Live view

Every humle call, plus every `Read`/`Edit`/`Write` once the hooks are in, feeds
a live view of the project at **http://localhost:6001**. It fills the window
without scrollbars:

- **Center, the graph:** the project's files, linked by their imports, lighting
  up as they are read, edited, changed and added, with each agent at the file
  it is on and repo events such as commits. Drag a node to move it, as in
  Obsidian; drag the background to pan. When code is
  inserted, by `humle edit`, `replace`/`insert` or Claude's own `Edit`/`Write`,
  a short popup with the new lines and their line numbers hangs below the file
  for a few seconds (secret-looking values hidden, never for `.env` files; the
  `code` checkbox turns it off).
- **Left, the plan board** (when the repo has a `plan.hml`): a progress bar,
  checkbox rows with owner chips in each agent's colour, items in progress
  highlighted, and Found/Bugs folded with counts. Click a checkbox to tick or
  reopen an item, hover a row to edit (or double-click the text), skip or
  delete it, and type into a section's add box to add one (written `by you`).
- **Bottom, the message board:** what the agents write to each other, with
  questions and replies marked. Type a message to post it as `you`, to everyone
  or to one agent, or answer a question.
- **Right, the command feed:** every call, newest first, with the files it
  touched and the tokens it saved.

Git worktrees of a repo share its graph, their agents labelled
`name ⎇ worktree`. The view stays on one repo: pick it in the project menu (or
open `/?project=<repo path>`), or leave it on auto, which moves to another repo
only after the shown one has been quiet for 45 s; a button offers any other
repo that is active meanwhile. Each repo keeps its layout, so switching back
does not reshuffle it. It is served by the binary itself (WebGPU with a
Canvas 2D fallback, no framework). `humle ui --ensure` starts it,
`humle watch` also captures changes made between calls, `humle clear` resets
the history, and `HUMLE_LIVE=0` turns it off.

## Numbers

Measured on a 2.4 MB, 68-file Rust + JavaScript project:

| Command | Output | vs. source |
|---|---|---|
| `humle map` | 17 KB | 0.7% of the repo |
| `humle map src/tui` | 14 KB | 2.9% of 493 KB |
| `humle outline src/engine.rs` | 22 KB | 10% of 217 KB |
| `humle show Engine::sync_workspace` | 2 KB | 0.9% of the file |
| `humle refs SourceStatus` (40 refs, 10 files) | 3 KB | — |
| `humle check` on a clean workspace | 17 bytes | — |

Earlier measurements: a 2 MB Rust repo maps to 18 KB, and a 2.1 MB React
frontend (600 files, 220 of them a generated API client) maps to 25 KB with
every directory covered.

## How it works

- **Parsing:** tree-sitter grammars for Rust, TypeScript/TSX/JavaScript,
  Python, C, C++, Java, C#, Go, PHP, Ruby and Zig. Files are walked with `ignore` (gitignore-aware) and parsed in
  parallel with `rayon`.
- **Symbols:** one extractor turns every syntax tree into nested
  definitions with byte and line ranges, doc comments, attributes and
  decorators. `map`, `outline`, `show`, `replace` and `insert` all work from
  that.
- **References:** identifier nodes, never comments or strings. They match by
  name, not by resolved binding.
- **Dependencies:** Rust `mod` / `use crate::|self::|super::|<workspace
  crate>::`; TS relative, `@/`, `~/` and `src/` imports; Python imports (relative ones too); Java `import`s
  (wildcards and same-package classes) via the `package` declaration; C# `using`s, through an
  index of which files declare types in each namespace; PHP `use` (also `function`/`const` and
  groups) through composer.json PSR-4 maps and a declaration index, plus
  `require`/`include` of literal paths; C/C++ `#include "..."`; Go imports through `go.mod`'s
  module path to every file of the imported package directory; Ruby `require_relative`, and
  `require` / `autoload` against the `lib/` directories above the file and the project root; Zig `@import("x.zig")` and build.zig.zon package
  names (pointing at the manifest).
- **Edits:** the new file is re-parsed before it is written. An edit that
  adds syntax errors is refused unless you pass `--force`.

## Limits

- Three language families. Anything else: fall back to grep and line ranges.
- `refs` is by name, so two unrelated `run` methods share hits. Narrow with
  `--in DIR` or qualified `show` targets.
- JS written as anonymous callbacks (`route(/^\/x$/, async () => …)`) and
  big template literals outlines thinly. Grep for the route string instead.

## Development

```bash
cargo test           # unit tests + CLI tests against fixtures in tests/fixtures
humle check            # humle checks itself
```

Code map: `src/main.rs` (CLI), `symbols.rs` (extraction), `target.rs`
(resolving `show`/`replace` targets), `edit.rs` (replace/insert),
`script.rs` (`humle edit`), `impact.rs` (may-need-updating hints),
`check.rs`, `env.rs`, `imports.rs` (deps), `overview.rs`, `live.rs` +
`ui.rs` (live view), `hook.rs` (Claude Code hooks).

## License

GPL-3.0-or-later, see [LICENSE](LICENSE). You can use, study, change and
share humle freely. If you distribute it or a modified version, you must
share the source under the same license.
