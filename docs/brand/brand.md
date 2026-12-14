# ccp rename: brand and sound proposal (agent name-brand)

## What lily's brand is, and how to pair with it
- **Name:** "lily", two syllables, soft liquid consonants, ends in a vowel. A flower, said in lowercase.
- **Mark:** white lily on a rounded square (rx 18 of 64), violet gradient `#8b6cff` to `#5a35ee`, one amber dot `#f59e0b` at the centre.
- **Site palette:** accent `#6a46f5` / `#8e74ff`, text accent `#5131d6`, night `#0d0d12`, moon `#ececf3`.
- **Tone:** plain, calm and concrete ("Pipelines anyone can read", "Git in, SSH out"). It uses no hype words.

A sibling should have the same build: two soft syllables ending in a vowel, a word from the garden, Danish roots that brbb can own, a lowercase wordmark, and the same rounded-square mark with one warm accent. The story I suggest is that **lily is the flower and the new tool is what visits it**.

All checks were run on 2026-12-14. "crates.io 404" means the name is free. `which` was run on Fedora 42, and `dnf provides` was used to look for packaged binaries.

## Top 5

| # | Name | Say it | Meaning | Tagline | crates.io | `which` | Clash notes |
|---|---|---|---|---|---|---|---|
| 1 | **humle** | HUM-leh | Danish for bumblebee (and hops) | *"Visits every file, carries only what matters."* | 404, free | not found | No known dev tool. Hummel is a Danish sportswear brand with a different spelling. Alias `hml`: free on crates.io and in PATH. |
| 2 | **mynte** | MUN-teh | Danish for mint: fresh, and a plant beside the lily | *"Fresh context, fewer tokens."* | 404, free | not found | No known dev tool. `myn` is taken on crates.io, so an alias would be `mnt`, which is free in PATH but reads like "mount". |
| 3 | **kigge** | KIG-geh | Danish for "to peek or glance" | *"Peek, don't read."* | 404, free (`kiggi` and `kig` are free too) | not found | **The `kig` alias clashes with KDE Interactive Geometry (`/usr/bin/kig` in Fedora).** English speakers will not know how to say the double g. |
| 4 | **lirke** | LEER-keh | Danish for coaxing something open gently, like a lock or a lid | *"Gently opens any codebase."* | 404, free | not found | No known dev tool. Its "li" opening echoes lily very closely, which could be charming or confusing. `lir` is taken on crates.io. |
| 5 | **lyng** | LUNG | Danish for heather, the hardy moorland plant | *"Small, hardy, everywhere."* | 404, free | not found | Breaks the rule of ending in a vowel. There is an obscure JVM scripting language called Lyng. `lyn` is taken on crates.io. |

Also considered and dropped: **iris** (a flower and the eye, a perfect meaning; crates.io returns 404, but Iris is a well-known Go web framework and the word is used everywhere), **lupe** (German for magnifying glass; taken on crates.io by an agent-executor crate, 2026-12-10), **lupa** (taken by a Rust object inspector), **lumen** (taken by an AI commit CLI), **ivy**/**fern**/**tulip**/**viola**/**pollen**/**nektar** (all taken), **spore** (squatted).

## Favourite: **humle**

**Why it works**
- **It sounds like a sibling:** *lily & humle*, two syllables each, soft l/m sounds, both ending in a vowel. The two names roll off the tongue together.
- **The story:** a bumblebee is the most efficient forager in the garden. It visits many flowers quickly, takes only the nectar and flies home. ccp does the same with code: it visits the repo, brings back only the symbol, line range or finding it needs, and saves tokens. Agents in the live view are bees working the garden. The bee visits the lily, so the two tools have a natural reason to be together.
- **Danish and memorable:** an everyday Danish word with no meaning in English, so brbb can own it. It is easy to say ("HUM-leh"), and it hints at "humming along" and "humble" (small and frugal with tokens).
- **CLI:** `humle map`, `humle show Engine::sync`, `humle check`. 5 letters, typed with alternating hands. Alias **`hml`** (free) for agents and muscle memory. Keep `ccp` as a deprecated alias for one release.
- **Web:** `humle.brbb.dk`.

**Logo concept.** The mark uses lily's frame: a 64×64 rounded square (rx 18). Inside sits a stylised bumblebee seen from above, a rounded body with **two horizontal stripes that double as code lines** (one long and one short, like an outline). Two teardrop wings rise to the upper left and upper right, and a small antenna pair suggests `< >`. In colour, the square uses an amber-to-honey gradient, and the stripes and wings are white. For a family link, a single violet dot (lily's accent) marks where the bee's eye would be. lily is violet with an amber heart, and humle is amber with a violet heart. In monochrome, the shapes are drawn in `currentColor` on a cut-out, so the mark works as one colour.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none">
  <!-- frame: same proportions as lily's mark -->
  <rect width="64" height="64" rx="18" fill="currentColor"/>
  <!-- wings -->
  <path d="M30 24 C24 12 12 12 13 21 C14 28 23 29 30 26 Z" fill="#fff" opacity=".9"/>
  <path d="M34 24 C40 12 52 12 51 21 C50 28 41 29 34 26 Z" fill="#fff" opacity=".9"/>
  <!-- body -->
  <ellipse cx="32" cy="38" rx="12" ry="14" fill="#fff"/>
  <!-- stripes = code lines (long, short), cut back to the frame colour -->
  <rect x="22" y="34" width="20" height="4" rx="2" fill="currentColor"/>
  <rect x="22" y="42" width="13" height="4" rx="2" fill="currentColor"/>
  <!-- antennae as < > -->
  <path d="M28 20 L25 15 M36 20 L39 15" stroke="#fff" stroke-width="2.5" stroke-linecap="round"/>
</svg>
```
(For the coloured version, set the rect's fill to `#f2a516` or to a gradient from `#ffc23d` to `#e08a00`, and make the stripes the same colour. A small `#6a46f5` circle at about (32,27) adds the violet heart.)

**Wordmark:** lowercase `humle` in the same system sans as lily's site, weight 700, with tight tracking.

## Palette (complements lily)

lily owns violet with an amber accent. humle flips that to honey with a violet accent and shares lily's neutrals, so the two sites read as one family.

| Role | Hex | Notes |
|---|---|---|
| **Honey** (primary accent) | `#f2a516` | Buttons and the mark. It sits next to lily's `#f59e0b` heart without matching it. Text on it should be `#0d0d12`. |
| **Deep honey** (text accent on light backgrounds) | `#a35f00` | Links and headings on white. It passes AA contrast on `#ffffff`. |
| **Shared night** | `#0d0d12` | lily's dark background and code panels. Keep lily's `#ececf3` "moon" for light text. |
| (family accent, used sparingly) | `#6a46f5` | lily violet, used only for the bee's "heart" dot and for links back to lily. |
