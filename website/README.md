# humle.brbb.dk

The website and documentation of humle: a landing page at `/`, the docs under `/docs`, and
`/install.sh`. Built with Astro 7, Starlight and Tailwind 4, like lily's site; the output is a
static `dist/`. The brand (logo, palette, story) is in [`../docs/brand/brand.md`](../docs/brand/brand.md)
and the logo files in [`../assets/brand/`](../assets/brand/).

```
website/
├── astro.config.mjs          # Starlight config and the docs sidebar
├── public/install.sh         # the installer (served as text/plain); a placeholder until the release lands
├── public/logo/, favicon.svg # copies of ../assets/brand/
├── src/pages/index.astro     # the landing page (Tailwind, one small inline script)
├── src/pages/license.astro   # renders ../LICENSE (GPL-3.0-or-later)
├── src/lib/releases.ts       # dl.brbb.dk API client (build time + browser)
├── src/content/docs/docs/    # the docs (MDX) → /docs/…
├── src/components/           # header, footers, <Shot> (screenshots)
├── src/assets/screens/       # screenshots (the live view), optimised by Astro
└── scripts/                  # node wrapper, site smoke test
```

## Develop and build

Node ≥ 22.23.4 is needed (Astro 7); every npm script goes through `scripts/node.sh`, which uses
`node-24` when it exists and otherwise falls back to `npx -p node@24`.

```sh
npm install
npm run dev          # http://localhost:4321 with hot reload
npm run build        # → dist/ (fails on broken internal links: starlight-links-validator)
npm run check-site   # after a build: headless check of the landing page and docs (desktop, 360 px
                     # phone, light/dark): console errors, overflow, broken images, static files;
                     # screenshots in .media-tmp/site/  (also `npm run test:site`)
```

### The release list

The landing page shows the latest version and the downloads from
`${PUBLIC_DL_URL}/api/v1/products/humle` (default `https://dl.brbb.dk`):

- **in the browser**, on every visit, so a new publish shows up without rebuilding;
- **at build time** as a fallback, embedded in the page;
- if both fail (or nothing is published yet), it says so and points to the install script.

Platforms are labelled from `os`/`arch`: `linux`/`darwin` × `x86_64`/`aarch64`
(`humle_<version>_<os>_<arch>.tar.gz`, as the release xtask names them).

### The live view screenshot

`src/assets/screens/live-view.png` is a 1440×900 capture of `http://localhost:6001` taken with
Playwright's Chromium (dark colour scheme, after the graph settles). Retake it the same way when
the view changes.

### The logo

`../assets/brand/` holds the sources: `mark.svg` (colour), `mark-mono.svg` (`currentColor`),
`wordmark.svg` / `wordmark-dark.svg` (lockups, text as paths), `favicon.svg` (bolder, for 16–32 px)
and PNG exports made with `rsvg-convert` (`mark-32.png` from the favicon, `mark-180.png`,
`mark-512.png`). Copy changes into `public/logo/`, `public/favicon.svg` and `src/assets/humle-mark.svg`.

## Deploy

The site runs on goon as the serverhandler app `/srv/serverhandler/humle-site`: docker compose
([`deploy/compose.yaml`](deploy/compose.yaml)) with an `nginx:alpine` container serving `dist/`
through [`deploy/site.conf`](deploy/site.conf) on `127.0.0.1:8091`, behind the edge nginx (TLS),
and the `humle-feedback` collector (`../feedback/`) behind `/api/feedback`. No sudo needed:

```sh
deploy/deploy.sh goon      # build the site and humle-feedback (musl, container), rsync, compose up
SKIP_FEEDBACK=1 deploy/deploy.sh   # only the site
```

`/install.sh` must be served as `text/plain`, which the conf does. Replace the placeholder
`public/install.sh` with the release's installer before the first deploy.
