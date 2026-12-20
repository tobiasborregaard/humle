# Plan board (`plan.hml` + `humle plan` + live view panel)

One shared plan per project that every agent works from. Agents tick items as
they go, add what they find, report bugs for later, and when their own task is
done they take the next open item. The live view shows it on the left.

## File: `plan.hml`

Location: the root of the **main checkout** (`live::main_checkout(project_root)`),
so all worktrees of a repo share one board. Plain Markdown, so it reads fine on
its own:

```
# Plan board for login rewrite

## Plan
- [x] #1 Parse the new token format @core — merged in a1b2c3
- [~] #2 Left panel in live.html @ui
- [ ] #3 Document `humle plan` in SKILL.md

## Found
- [ ] #4 refs misses names in macros (by tester)

## Bugs
- [ ] #5 check --changed ignores renamed files (by core)
```

- Sections, in this order: `Plan`, `Found` (follow-up work found on the way),
  `Bugs` (bugs to fix later). Unknown sections are kept as they are.
- Item: `- [S] #ID text[ @owner][ (by name)][ — note]`
  - `S`: ` ` todo, `~` doing (taken), `x` done, `-` skipped (will not be done).
  - `#ID`: integer unique across the file; new items get max+1.
  - `@owner`: who took it (set by take/next/done). `(by name)`: who added it
    (set for Found/Bugs). ` — note` (em dash): result note from `done`.
- Hand edits are fine: the parser accepts a missing `#ID` (assigns one on the
  next write), `*` bullets, `[X]`, and extra text. Writing keeps the title,
  unknown sections and their lines.
- Writes: take `plan.hml.lock` (create_new, retry ~2 s, stale after 10 s),
  write `plan.hml.tmp`, rename. Several agents run at once.

## CLI: `humle plan` (alias of course works through `hml plan`)

Agent name = `live::agent()` (HUMLE_AGENT or the registered name).

| Command | Effect | Prints |
|---|---|---|
| `humle plan` | — | the board, compact: `#2 [~] Left panel… @ui` per line, grouped by section, done items last per section collapsed to a count line if > 10 |
| `humle plan new "title"` + stdin, one task per line (`- `/`- [ ] ` prefixes allowed) | creates the board; refuses when one with open items exists unless `--force` (then appends to Plan and keeps the old items) | the board |
| `humle plan add "text" [--found \| --bug]` | appends to Plan / Found / Bugs | `added #N` |
| `humle plan take ID` | `~`, owner = me (refuses if someone else has it unless `--force`) | the item |
| `humle plan done ID [--note "..."]` | `x`, owner = me if unset | the item, then `next open: #N text` if any |
| `humle plan drop ID` | back to ` `, owner removed | the item |
| `humle plan next` | takes the first todo item, Plan → Found → Bugs | the item, or `nothing open` |

Each `humle plan` call also goes into the live feed like any other command
(`live::update` already does this from main).

## Live view

`GET /humle-plan.json?root=<project root>` (no root: the project live.json
points at) returns:

```json
{"path": "/repo/plan.hml", "title": "Plan board for login rewrite", "updated": 1734567890123,
 "sections": [{"name": "Plan", "items": [
   {"id": 1, "state": "done", "text": "Parse…", "owner": "core", "by": null, "note": "merged in a1b2c3"}]}]}
```

`404` when there is no `plan.hml`. `state` is `todo` | `doing` | `done`.
The page polls it next to `/humle-live.json` and shows a **left** panel
(the right `#side` stays): title, progress bar (done/total of Plan), sections
with checkbox-style rows, owner chips coloured like that agent in the roster,
doing items highlighted, Found/Bugs collapsible with counts. Collapsible as a
whole; hidden when there is no plan. Read-only.

## Skill

`humle outline`/start of multi-agent work: the lead writes the plan with
`humle plan new` before splitting work, each agent `humle plan take`s its
item, ticks with `humle plan done`, files `humle plan add --found/--bug`
instead of drifting off task, and runs `humle plan next` when finished,
before `humle agent --done`.

## Editing by hand (added after the first cut)

- CLI: `humle plan skip ID [--note]`, `humle plan edit ID "text"`, `humle plan rm ID`;
  `drop` reopens a skipped item. Skipped items are not open and do not count in progress.
- Live view: `POST /humle-plan?root=&op=add|edit|todo|done|skip|rm&id=&text=&section=`
  (same-origin only, like clear); the panel's checkbox toggles done/todo, hover
  buttons edit / skip / delete, each section has an add box. Changes are written as `you`.
