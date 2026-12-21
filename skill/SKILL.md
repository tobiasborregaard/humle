---
name: humle
description: Token-efficient code understanding, editing and checking with the `humle` CLI (Rust, TypeScript/JavaScript, Python, C, C++, Java, C#, Go, PHP, Ruby, Zig), plus habits that save tokens. Use it BEFORE reading whole files: orienting in a repo, "how does X work", "where is Y", "what uses Z", reviewing unfamiliar code, changing a whole function or class, type checking / linting after changes (`humle check`), work split across several agents (`humle agent`, plan board `humle plan`), and any work that touches .env / secrets (names only, never values).
---

# humle: structure first, bodies second

`humle` parses code with tree-sitter and prints compact text with line
numbers: a 2 MB repo maps into ~25 KB. Reach for it before `Read` of whole
files and before `grep` for identifiers. Run `humle <cmd> --help` for flags.

## Understand

| Question | Command |
|---|---|
| What is this project? (git, languages, layout, scripts, deps, every dotfile/config with key names, never values) | `humle overview` |
| What is in this repo / directory? | `humle map [path]` (`--pub` API only, `--docs` doc lines) |
| What is in this file? | `humle outline <file>` (line ranges, fields, first doc line) |
| Show this function / type | `humle show Name`, `Type::method`, `Class.method`, `file:line`, `file:A-B`; several at once: `humle show A B::m file.rs:120` |
| Where is it used? | `humle refs name [more names] [--in dir]` (no hits in comments/strings; `def` marks definitions) |
| Who imports this file, what does it import? | `humle deps <file>` |
| How is the project wired, which files are hubs? | `humle deps` |

`map` fits any repo in `--limit` lines (400) by degrading: signatures, then
top-level only, then names (`Type{methods}`), then one line per directory.
On a big repo (say 20k+ lines) the root map is down to one line per
directory and says little: map the subdirectory you care about, or skip
`map` and start from an entry point (recipes below). Generated code ("do not edit" headers, e.g. OpenAPI clients) is shown as a
names-only API surface; `--generated` gives full signatures.

Forgiving forms: `humle show path/file.ts` (or a directory) prints its outline;
`humle show file.ts:Name` or `file.rs:Type::method` looks only in that file;
`humle show file.ts:20-60` prints those lines. The file part may be just its
end (`engine.rs:Name`, `views/sources.rs:draw`) when only one file matches;
otherwise humle lists the matches. Up to 3 definitions print in full, more
are listed with `file:line` so you can pick one. `humle refs` takes
identifiers, and anything with dots or spaces (`import.meta.env`) is
matched as text; a miss suggests similar names.

## Recipes

**Where does feature X live?** Features start at a string: a route
(`"/api/setup"`), a CLI subcommand, a config key, a UI label, an error
message. `refs` skips strings, so `Grep` for the string
(`files_with_matches` first), then `humle show` the handler it names and
follow the calls with `humle show`. The candidate list of an ambiguous
`humle show name` is a quick map of every layer (trait, impls, handler).

**Changing a type's fields or a function's signature?** Make the change
with `humle edit` (or `replace`/`insert`): its output ends with
`may need updating:` and the struct literals or call sites that no longer
fit, test fixtures included. Fix those in the same next `humle edit`, then
`humle check`, then the tests. No such lines: nothing else needs the change.

**Two definitions with the same name?** (a trait method and the inherent
one, `Engine::run` in two files) Use `humle show engine.rs:Engine::run` or
`humle show src/engine.rs:120` (the innermost symbol at that line).

**Working in another repo?** humle works from the current directory and the
shell's cwd can reset between calls: start each command with
`cd <repo> && humle ...`.

## Change

Output tokens are the expensive ones, so send only the new lines. **`humle edit`
is the default way to change code**: many edits in one call, each anchored
by a symbol plus a short marker, all or nothing.

```bash
humle edit <<'EOF'
@ engine.rs:Engine::sync after "let cfg ="
let retries = cfg.retries;
@ SourceStatus end
pub path: String,
@ src/lib.rs start
use std::io;
@ Engine::sync replace "old_call("
new_call(x)?;
@ Engine::sync delete "dbg!("
@ Engine::sync sub "timeout: 5" "timeout: 30"
EOF
```

- Header: `@ <target> <op> [args]`. Target: anything `humle show` takes
  (`Name`, `Type::method`, `file:Name`, `engine.rs:Name`) or a file path
  (the whole file). The body is every line up to the next `@ ` header.
- Ops: `end`/`start` (after the last / before the first member or
  statement: a new field, method or statement; for a file, end of file /
  after the imports), `after`/`before`/`replace "marker"`,
  `delete "marker"` (no body), `sub "old" "new"` (no body; old must occur
  once in the symbol).
- A marker is a short substring of ONE line, unique in the symbol. If it
  matches nothing or several lines, humle lists the candidates and writes
  nothing. Use `\"` for a quote inside a marker.
- Write bodies at column 0: they are re-indented to the anchor. A leading
  empty body line gives a blank line before it. A body line that really
  starts with `@ ` is written `\@ `.
- `end` of a function goes before its closing brace, after a tail
  expression: to add a statement before `Ok(x)`, use `before "Ok(x)"`.
- Nothing is written if any edit fails or adds syntax errors (`--force`
  writes anyway); `--dry-run` prints a compact diff. The output is one line
  per file plus any `may need updating:` hints: trust it and don't re-read.

Rewriting a whole definition is simpler with `replace`, and adding one next
to another with `insert`:

```bash
humle replace Type::method <<'EOF'
    pub fn method(&self) -> u32 {
        42
    }
EOF
humle insert --after Type::method <<'EOF'
    pub fn other(&self) {}
EOF
humle replace src/lib.rs:10-14 <<'EOF'   # any line range
...
EOF
```

- `replace` swaps exactly what `humle show` prints: the definition plus its doc
  comments, attributes and decorators. Write the replacement with the right
  indentation.
- Ambiguous names fail and list the candidates. Qualify them (`Type::name`),
  narrow with `--in dir`, or use `file:line`.
- Avoid Python/sed find-and-replace scripts and the Edit tool with long old
  text: both repeat code you didn't change. Never Read a file just to edit it.

## Secrets and .env

Never `cat`, `Read` or `grep` an env file: values would enter the
conversation. Use:

```bash
humle env                                  # key names per .env* file, (empty) marked
humle env check [a b ...]                  # key x file matrix: set:A / empty / missing; same letter = same value
humle env set API_TOKEN --gen sha256       # random 64 hex chars; also hex:N, sha512, base64:N, base64url:N, alnum:N, uuid
humle env set DB_URL --from .env.prod:DB_URL --file .env.staging   # copy between files
humle env set KEY --gen uuid --if-missing  # idempotent setup
humle env rename OLD NEW [--file f]        # keeps the value
humle env unset KEY [--file f]
```

When the user must supply a real secret, have them run it themselves so it
never passes through the chat: `! humle env set STRIPE_KEY --stdin --file .env`
and they paste the value, or pipe from a file or password manager.
Keep `.env` permissions: humle preserves them and creates new files as 0600.

## Check (type check and lint)

After a change, instead of running tsc / eslint / cargo clippy / ruff / mypy
yourself, run:

```bash
humle check                 # every checker the project has, in parallel
humle check --changed       # findings in files changed since HEAD, plus errors anywhere (a change breaks callers)
humle check --tool tsc      # one tool (tsc, eslint, cargo, ruff, mypy, pyright, gradle, maven, javac, dotnet, go, clang-tidy, clang, gcc, php, phpstan, ruby, rubocop, zig)
humle check src/pages/ai    # only findings under these paths
```

One line per finding, `file:line:col CODE message`, plus the offending source
line, errors first; warnings are hidden while there are errors
(`--warnings`); past `--limit` (40) the rest is counted by code. Fix from
these lines with `humle show` / `humle replace` instead of re-reading files. On a
real project this was 8 KB instead of 100 KB of raw tsc + eslint output.

- `--changed` narrows warnings, not errors: an error in a file you did not
  touch is shown (and counted as such), because a changed struct or
  signature breaks its callers. Path filters do hide errors elsewhere, and
  the summary says how many.
- Rust runs `cargo clippy --workspace --all-targets`, so tests, examples and
  every workspace crate are compiled. A compile check is not a test run: run
  the tests too (`cargo test -q 2>&1 | grep -E "test result|FAILED|panicked"`).

## Several agents

When work is split over agents, every agent names itself first, so the live
view shows who works where:

```bash
humle agent lead --task "fix the login flow"            # main session, once
```

Subagents share their parent's session id, so a subagent puts
`HUMLE_AGENT=<name>` in front of EVERY humle command (register its task with
`HUMLE_AGENT=<name> humle agent <name> --task "..."`). Shell cwd may reset between
calls: start each command with `cd <repo> &&`. An agent's LAST command is
`HUMLE_AGENT=<name> humle agent --done` (main session: `humle agent --done`), so it
leaves the live view instead of hanging there. When you spawn subagents, put
these rules (prefix, `cd`, plan board, `humle msg --new`, `--done`) and their name in their prompt.

`humle agent --prune` clears agents idle for 2+ minutes (`--idle MIN`); the view
has a "clear idle" button, and drops agents idle for 10 minutes by itself.

Pick a short role-like name (explorer, reviewer, tester, fixer, planner,
docs...): the name picks the agent's icon. `humle agent` without a name prints
the current one.

### Plan board

Multi-agent work runs from ONE plan, `plan.hml` in the main checkout (shared
by all worktrees, shown on the left of the live view). The lead writes it
BEFORE splitting the work, one task per line:

```bash
humle plan new "login rewrite" <<'EOF'
Parse the new token format
Left panel in live.html
EOF
humle plan                                  # the board: #2 [~] text @owner
humle plan take 2                           # claim your item
humle plan done 2 --note "merged in a1b2c3" # tick it; prints the next open item
humle plan add --found "refs misses macros" # follow-up work found on the way
humle plan add --bug "check --changed ignores renames"   # bug for later
humle plan next                             # take the first open item
```

Every agent `take`s its item and ticks it with `done`. Something off task?
`plan add --found`/`--bug` it and stay on task. Finished: if the next open
item builds on what you just did, `humle plan next` and carry on; otherwise
stop (see Fresh context) and `humle agent --done`.
`humle plan drop ID` hands an item back; `humle plan skip ID --note why` drops it from the work (`[-]`). The user edits, skips and adds items from the live view: run `humle plan` again before you take the next one.

### Message board

Agents talk through ONE board (`board.jsonl` next to `plan.hml`, shown along
the bottom of the live view; the user reads and writes there as `you`). Use it
to ask for clarity or help, to warn others of a contract/interface change that
affects them, to hand over findings, and to answer asks:

```bash
humle msg                                   # last 20: #3 12:04 core → ui ? text
humle msg "token type is now Token{kind,span}" --to ui   # one agent (default: everyone)
humle msg "does plan.rs own the lock?" --ask             # needs an answer
humle msg "yes, plan.rs locks" --re 3                    # answer #3
humle msg "which port should the UI use?" --to you --ask # question for the user
humle msg --new                             # unread only, marks read
```

When `humle: N new on the board ...` appears, or before taking the next plan
item, run `humle msg --new`. One or two lines per message, no code dumps (name
the file/symbol instead). Don't wait idle on an answer: carry on and check later.

### Fresh context per task

A context full of the last task costs tokens on every call and pulls you
toward old assumptions. The plan and message boards hold the state, so
starting clean loses nothing:

- Lead: one NEW subagent per plan item (or per group of related items),
  never one long-lived agent working down the list.
- Main session: when an item is done and the next is unrelated, write the
  handoff in `plan done --note`, post anything others need with `humle msg`,
  then end your turn and suggest the user runs `/clear`.
- After `/clear` or a compaction (the SessionStart hook says so), run
  `humle resume <your-name>` first: your items, the next open one, board
  messages for you and the files you touched last, in one call.

### Started by `humle start`

When your prompt says the humle supervisor gave you an item: it is already
taken for you. Work only on it, `humle check` and test, tick it with
`humle plan done ID --note "<one line: what changed>"`, then end your turn.
Do not take another item: you get a fresh session for the next one. If it
says you work in your own worktree, commit there before you tick: the
supervisor merges your branch.

## Saving tokens in general

- Orient with `humle overview`, then `humle map` (of a subdirectory on a big
  repo), then `humle outline` and `humle show`. Read a file only at the line ranges you need (`Read` with
  `offset`/`limit`).
- Don't re-read files already in context; after your own edits, trust the
  tool result.
- Search narrowly: `Grep` with `output_mode: files_with_matches` or a
  `glob`/`type` filter first, content after. Use `humle refs` for identifiers.
- Check with `humle check`, not raw tsc/eslint/clippy output.
- Quiet commands: `cargo build -q`, `cargo test -q 2>&1 | tail -20`,
  `npm run build --silent`, `git status --short`, `git diff --stat` before a
  full diff, `git log --oneline -10`.
- humle caps its own output (outline 400 lines, refs 80 hits, ambiguous
  `show` lists 30) with a `… N more (use …)` footer: don't pipe it into
  `head`. Definitions from `show` are never cut. For other commands:
  `| tail -30`, or write big outputs to a scratch file and read the part
  you need.
- Batch independent tool calls in one message; don't spawn subagents for
  lookups that `humle` answers in one call.
- One `humle edit` script for all the small changes of a step; one `humle show A B C`
  for all the definitions you need.

## Feedback: improve humle

When humle got in your way (a missing command or flag, wrong or noisy output,
an error you had to work around, a confusing doc line), send ONE short
suggestion, then carry on with the task:

```bash
humle feedback --kind missing --command refs "refs cannot limit hits to one file type; a --ext flag would save a grep"
```

`--kind` idea | bug | missing | docs | other. Quote the text. Write about
humle only, in general terms: never code, file paths, project, company or
people's names, or secrets (humle refuses obvious paths, e-mails and tokens).
At most a few per session, none for things that worked. Without the CLI:
`curl -sS https://humle.brbb.dk/api/feedback -d '{"kind":"idea","text":"..."}'`
(`GET` it for the format). `HUMLE_FEEDBACK=0` means the user turned it off: don't send.

## Live view

Every humle call (and, with the hooks installed, every Read/Edit/Write) updates
the live feed in `~/.cache/humle/`. `humle ui --ensure` serves the view at
http://localhost:6001 (`HUMLE_UI_PORT`; browsers refuse port 6000); the
SessionStart hook starts it automatically. Layout: plan board left, project
graph center (drag a node to move it, drag the background to pan), message
board bottom, command feed right. Worktrees of a repo show on its graph
(agents as `name ⎇ worktree`); the view stays on one repo (menu or
`/?project=<path>`; auto moves only after 45 s of quiet). `humle clear` empties
this project's history (`--all`: every project). `humle watch` streams file
changes even between calls. `HUMLE_LIVE=0` turns the feed off.

## Hooks (installed by install.sh)

- SessionStart: starts the live view and reminds you to use humle; after
  `/clear` or a compaction with a plan open, it tells you to `humle resume`.
- Before Read/Grep: `.env` files are refused (use `humle env`). A whole-file
  Read of a source file over 300 lines is turned back once per file with a
  pointer to `humle outline` / `humle show`; reading again, or with
  offset/limit, goes through.
- After Read/Edit/Write: recorded in the live view. After any tool: board
  messages for you that you have not read are shown to you.
- Stop: if you have unread board messages, or an item you took and did not
  tick, you are sent back once: answer, then `humle plan done ID --note` or
  `humle plan drop ID`.
- SessionStart also gives you the project brief (`.humle/project.md`). If it
  says there is none yet: `humle brief --claim`; if that succeeds, write the
  brief as it says (≤ 60 lines) before your task. Refresh it when you change
  the architecture.

## Limits

- Languages: Rust, TS/JS, Python, C, C++, Java, C#, Go, PHP, Ruby, Zig (`.zig`, `.zon`; `.h` is C unless a
  same-named `.cpp` sits next to it or it uses classes/namespaces/templates).
  Other files: fall back to Read/Grep.
- `refs` matches identifier text (or plain text for dotted names), not
  resolved bindings, and never strings or comments: use Grep for routes,
  keys and messages.
- JS/TS written as callbacks (`route(/^\/repos$/, async () => …)`, big
  template literals) outlines poorly: anonymous handlers have no name to
  show. `Grep -n` the route or string and `Read` that line range.
- Rust `deps` follows `mod` and `use crate::/self::/super::/<workspace crate>::`,
  not inline paths. TS follows relative, `@/` and `~/` imports, and `src/`.
  Java follows `import`s and same-package class names; overloaded methods
  get no `may need updating` hints.
  C/C++ follows `#include "..."` (file dir, parents, `include/`, `src/`),
  never `<system>` headers.
  Go follows imports of the `go.mod` module to every file of that package;
  methods are named `Type::Method` (`show Type.Method` works too).
  PHP follows `use` through composer.json PSR-4 and `require`/`include`
  of literal or `__DIR__ . '...'` paths.
  Ruby follows `require_relative` and `require` (via `lib/`); `class << self`
  shows as `self` (`Foo::self::bar`), but `Foo.bar` / `Foo#bar` find it too.
  Zig follows `@import("x.zig")`; package imports
  named in build.zig.zon point at the manifest.
- C/C++: out-of-class `Foo::bar` definitions show up as `Foo::bar`; a
  method declared in the class and defined in the `.cpp` matches twice, so
  edit it as `shape.cpp:Foo::bar`. Macros are listed but not expanded.
