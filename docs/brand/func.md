# ccp rename: function-first proposal (agent name-func)

Context: lily (lily.brbb.dk) is a flower name. Its logo is a white lily on a violet
rounded square (#8b6cff to #5a35ee) with an amber (#f59e0b) centre. Its copy is plain and
calm ("pipelines you can actually read", "Everything a small ops team needs, in one
readable tool"). The sibling should also be a soft, short word that a CLI user can type,
and it should hint at what ccp does: let an agent *see* code cheaply and precisely.

Checks run on 2026-12-14: `curl -s https://crates.io/api/v1/crates/<name> -H 'User-Agent: naming-check'`
(404 = free), `which <name>`, and `dnf provides '*/bin/<name>'` for distro binaries.

## Top 5

### 1. iris (favourite)
- **Meaning:** a flower, like lily, and the part of the eye that lets in just the right
  amount of light. That is what ccp does for an agent: it lets the right part of the code
  through and none of the rest.
- **Tagline:** "See the code, not the whole file." / alt: "Code at a glance, for agents."
- **crates.io:** 404, `crate 'iris' does not exist`. **Free.**
- **CLI:** 4 letters, home row friendly; `which iris` not found; no Fedora package ships `/bin/iris`.
- **Clashes:** the name is common elsewhere: Iris (a Go web framework), SciTools Iris (a Python
  climate data library), Intel Iris graphics, InterSystems IRIS (a database). None of them is
  a CLI or an AI/code-reading tool, but search results will be crowded, so use
  "iris code" / iris.brbb.dk in copy. iris.brbb.dk works.
- **Sibling fit:** strong. lily + iris are both flowers, both 4 letters, both start soft. "lily runs it, iris reads it."

### 2. glimt (runner-up)
- **Meaning:** Danish for "glimpse" or "gleam" (brbb.dk is Danish). A quick look that shows you
  what matters, which is what `map`/`outline`/`show` give an agent.
- **Tagline:** "One glimpse instead of a thousand lines."
- **crates.io:** 404. **Free.**
- **CLI:** 5 letters, `which` not found, no distro binary.
- **Clashes:** Bodø/Glimt (a Norwegian football club). No dev tool. Non-Danes may say "glimp-t", which is fine.
- **Sibling fit:** good. A Nordic word, short and light, but not a flower.

### 3. lumie
- **Meaning:** "little light", a lantern for agents that lights up only the code they need.
- **Tagline:** "A little light for agents in big codebases."
- **crates.io:** 404. **Free.**
- **CLI:** 5 letters, `which` not found.
- **Clashes:** Lumie is a UK brand of light therapy lamps (consumer goods, not dev tools).
- **Sibling fit:** very soft and l-led like lily, though more generic.

### 4. kig
- **Meaning:** Danish for "a look/peek" ("tag et kig" = take a look). It is the shortest to type.
- **Tagline:** "Take a look. Spend a fraction of the tokens."
- **crates.io:** 404. **Free.**
- **Clashes:** **KDE's Kig (an interactive geometry app) ships a `kig` binary**
  (`dnf provides` finds kig-25.12.3 in Fedora updates). It is not installed here, but it is a
  real command clash on KDE desktops. That is the main reason it is ranked 4th.
- **Sibling fit:** fine, but it sounds harder than lily.

### 5. petal
- **Meaning:** one small, complete piece of the flower, the way ccp hands over one symbol at a time instead of the whole file.
- **Tagline:** "Code, one petal at a time."
- **crates.io:** taken, but **nearly free**: `petal` 0.0.0 from 2019-08-07 ("a small js engine",
  1,340 downloads, never released). It is a good candidate for a crates.io ownership/transfer request;
  otherwise publish as `petal-cli` and keep the binary as `petal`.
- **CLI:** 5 letters, `which` not found.
- **Clashes:** no well-known dev tool. It is the closest sibling to lily, but the weakest hint of what the tool does.

Also checked and rejected (crate taken, or a clash): loupe (crate taken + `/usr/bin/loupe` GNOME image viewer),
lens, prism, lumen, optic, glim, glint, lume, luma, lumi, lupa (a Rust object inspector, too close), lupe,
mira, posy, opal, gist, seer, sage, fern, aster, lilac, nectar, bloom, sprig, glimpse, peek, lucid, lys.
Free but weaker: dewy, lampy, kenn, skue, viol, irid, stamen, glo, lorn.

## Favourite: iris

### Logo concept
An eye whose iris is an iris flower. An almond eye outline, with three petals inside
(the three "falls" of an iris flower, 120 degrees apart) that also read as a camera
aperture. In the middle is a round pupil, which is amber in colour, just as lily's flower has
an amber centre. Placed next to lily's mark, it uses the same construction: a white mark on a
rounded square with a gradient, plus an amber dot. Monochrome: the outline and petals are in
`currentColor` and the pupil is a cut-out, so it works in one ink at 16px.

Monochrome mark (64x64, currentColor, pupil knocked out with a mask):

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none">
  <defs>
    <mask id="iris-pupil">
      <rect width="64" height="64" fill="#fff"/>
      <circle cx="32" cy="32" r="4.2" fill="#000"/>
    </mask>
  </defs>
  <!-- eye -->
  <path d="M4 32 C14 15 50 15 60 32 C50 49 14 49 4 32 Z"
        stroke="currentColor" stroke-width="4" stroke-linejoin="round"/>
  <!-- three iris petals = aperture -->
  <g fill="currentColor" mask="url(#iris-pupil)">
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z"/>
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z" transform="rotate(120 32 32)"/>
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z" transform="rotate(240 32 32)"/>
    <circle cx="32" cy="32" r="7"/>
  </g>
</svg>
```

Colour app icon (the same structure as lily's favicon):

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <defs><linearGradient id="iris-g" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#6f86ff"/><stop offset="1" stop-color="#3346d9"/>
  </linearGradient></defs>
  <rect width="64" height="64" rx="18" fill="url(#iris-g)"/>
  <path d="M8 32 C17 18 47 18 56 32 C47 46 17 46 8 32 Z" fill="none" stroke="#fff" stroke-width="3.5" stroke-linejoin="round"/>
  <g fill="#fff">
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z"/>
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z" transform="rotate(120 32 32)"/>
    <path d="M32 32 C27.5 27 27.5 22 32 19 C36.5 22 36.5 27 32 32 Z" transform="rotate(240 32 32)"/>
  </g>
  <circle cx="32" cy="32" r="4" fill="#f59e0b"/>
</svg>
```

### Palette (complements lily)
lily is a warm violet (#6a46f5) with amber. iris moves one step cooler, to the blue-indigo of a real
iris flower, and keeps the same amber as the shared family accent.

| Role | Light | Dark mode | Note |
|---|---|---|---|
| **Iris indigo** (primary) | `#4255e8` (hover `#3346d9`) | `#8b9bff` | cooler neighbour of lily `#6a46f5` |
| **Iris mist** (soft bg / chips) | `#e9ecfe` | `#1c2147` | mirrors lily-soft `#efeafe` / `#241d45` |
| **Pollen amber** (accent, focus ring, pupil) | `#f59e0b` | `#f59e0b` | the same accent as lily, tying the brands together |

Text-on-soft colour: `#2c3bb8` (light) / `#b3bdff` (dark). Neutrals (ink, night, moon) can be
reused from lily's landing.css unchanged, so both sites share one frame.
