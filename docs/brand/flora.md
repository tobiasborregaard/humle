# name-flora: nature / botanical names for ccp

Sibling: **lily** (violet gradient `#8b6cff → #5a35ee`, white petals, an amber `#f59e0b` centre, plain and friendly copy like "Pipelines anyone can read").
I wanted a second small flower or plant name: lowercase, 5 letters, soft to say.

## How I checked
- crates.io API: `curl https://crates.io/api/v1/crates/<name>` (404 means free).
- `command -v <name>` on this Fedora box, plus `dnf info` / `dnf provides /usr/bin/<name>`.
- Web search for tansy and vetch. The other names are judged from what I know.
- Taken and rejected: `pith` (crate already used for "codebase context for LLMs", a direct concept clash), `hypha`, `mycel` (used for an "AI CLI agents" mailbox), `sprig`, `fern`, `moss`, `twig`, `loam`, `frond`, `weft`, `tendril` (Servo's string crate), `ivy`, `rhiz` (a task runner).

## Top 5

| # | name | meaning | tagline | crates.io | clashes |
|---|------|---------|---------|-----------|---------|
| 1 | **tansy** | A hardy wildflower with tight golden button heads: many tiny florets packed into one small disc, like a whole codebase packed into a few KB. It has long been planted to keep bugs away, and its Greek name *athanasia* means "deathless". | *The whole garden in a button.* / *Small answers, packed tight.* | **404, free** | Not on PATH, not in dnf. Web search found no dev tool. The nearest is `tansu` (a Kafka-compatible broker), which is a different word. |
| 2 | **vetch** | A climbing legume whose tendrils feel their way and grip exactly the stem they need. That fits symbol-anchored edits. It also rhymes with *fetch*. | *Reach the right line. Fetch just that.* | **404, free** | Not on PATH, not in dnf. There is a tiny AUR "fetch" system-info script, `eeec-cal/vetch`, which is minor. Some may hear "kvetch". |
| 3 | **rhizo** | From rhizome, the underground root network that links everything. That fits `map`, `refs` and `deps`. | *See the roots under your code.* | **404, free** (`rhiz` and `rhizome` are taken) | Not on PATH or in dnf. "Rhizome" is a common name in art and academia. A prefix, so it reads a little techy. |
| 4 | **stolon** | A runner (as in strawberry runners) that creeps across the ground and puts down roots at each node, the way an agent moves through a repo anchoring at symbols. | *Runs across your repo, roots where it matters.* | **404, free** | Not on PATH or in dnf. It is 6 letters and easy to mistype as "stolen". |
| 5 | **sedge** | A grass-like marsh plant. The word holds *edge*, which suggests precise edits at the edges of symbols. | *Clean edits at the edge.* | **404, free** | Not on PATH or in dnf. However, **Nethermind's `sedge`** is a known Ethereum validator setup CLI (Go). That is a real if niche clash. |

All five work as `<name>.brbb.dk`.

## Favourite: **tansy** (runner-up: **vetch**)

Why tansy:
- It is a true sibling. **lily** and **tansy** are both garden flowers ending in *-y*, both short, and both lowercase-friendly (`lily run`, `tansy map`).
- The botany fits the product. One tansy head is hundreds of tiny florets packed into a button, which matches the product's core promise: the whole picture, compact. Tansy also *repels bugs*, which suits `tansy check`. Its tight, private flower heads give a gentle hint for `.env` secrecy.
- It is easy to type, with home-row-ish keys and no conflicting command. `tansy` is free on crates.io.
- Its gold harmonises with lily's violet, because lily's own centre is already amber.

### Logo concept
Three golden **button flowers** (discs with a ring of dotted florets) sit on a **branching stem** that splits from one root into three tips. The branching stem is also a call/ref tree: one symbol fans out to its uses. The full-colour version sits on a gold rounded square (rx 18, like lily's tile) with white buttons. The monochrome version below uses `currentColor` only, so it works as a favicon, on paper or inverted.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
  <!-- branching stem: one root fanning out to three buttons (a tiny ref tree) -->
  <path d="M32 58 V36 M32 40 C32 32 22 30 18 24 M32 40 C32 32 42 30 46 24 M32 36 V22" stroke-width="3.2"/>
  <!-- fern-like leaf at the base -->
  <path d="M32 52 C26 50 21 46 19 41 C25 42 29 46 32 50" fill="currentColor" stroke-width="1.5"/>
  <!-- three button flowers: solid disc + ring of florets -->
  <g fill="currentColor" stroke="none">
    <circle cx="32" cy="15" r="7.5"/>
    <circle cx="16" cy="20" r="6"/>
    <circle cx="48" cy="20" r="6"/>
  </g>
  <!-- floret texture punched as rings (reads at 16px as solid buttons) -->
  <g stroke-width="1.4" opacity="0.55" style="mix-blend-mode:normal">
    <circle cx="32" cy="15" r="3.6" stroke="#fff"/>
    <circle cx="16" cy="20" r="2.8" stroke="#fff"/>
    <circle cx="48" cy="20" r="2.8" stroke="#fff"/>
  </g>
</svg>
```
(For a strictly 1-colour print, delete the last `<g>`. The mark still reads as three buttons on a branching stem.)

## Palette (to complement lily's violet)

| role | name | hex | notes |
|------|------|-----|-------|
| primary | Tansy gold | `#e3a008` | Kin to lily's amber centre `#f59e0b`, slightly deeper so it holds up on white. Gradient for the tile: `#f2b928 → #c98a04`. |
| secondary | Fern green | `#3f7d4e` | For stems, success states and `check: ok`. Use `#5fa36f` on dark backgrounds. |
| ink | Night soil | `#1a1830` | A violet-tinted near-black, shared in spirit with lily's `#0d0d12` / `#241d45`, so the two sites feel like one family. |

Pairing: on brbb.dk, lily = violet with amber, tansy = gold with violet-ink. Each brand's accent is the other's main colour.
