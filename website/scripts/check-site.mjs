// Smoke-test the built site: start `astro preview`, load the landing page and some docs pages
// in headless Chromium at desktop and phone widths (light and dark), fail on console errors,
// broken images or horizontal scrolling, and save screenshots for a human look.
//   npm run build && npm run test:site            (screenshots in .media-tmp/site/)
//   SITE_URL=https://humle.brbb.dk npm run test:site   (check a deployed site instead)
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUT = path.join(ROOT, '.media-tmp', 'site');
fs.mkdirSync(OUT, { recursive: true });
const PAGES = ['/', '/docs/', '/docs/getting-started/install/', '/docs/getting-started/quick-start/', '/docs/guides/claude-code/', '/docs/guides/live-view/', '/docs/guides/languages/', '/docs/reference/commands/', '/docs/reference/edit/', '/docs/faq/', '/license/', '/support/'];
const DARK = new Set(['/', '/docs/guides/live-view/', '/docs/reference/commands/']);

const freePort = () => new Promise((r) => { const s = net.createServer(); s.listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => r(p)); }); });

let failures = 0;
const fail = (m) => { failures++; console.log(`  FAIL ${m}`); };
let base = process.env.SITE_URL, preview;
if (!base) {
	const port = await freePort();
	preview = spawn(process.execPath, [path.join(ROOT, 'node_modules/astro/bin/astro.mjs'), 'preview', '--ignore-lock', '--port', String(port), '--host', '127.0.0.1'], { cwd: ROOT, stdio: 'ignore' });
	base = `http://127.0.0.1:${port}`;
	for (let i = 0; i < 100; i++) { try { if ((await fetch(base)).ok) break; } catch {} await new Promise((r) => setTimeout(r, 150)); }
}

// static files the pages and the install line rely on
for (const f of ['/install.sh', '/favicon.svg', '/logo/mark.svg', '/logo/mark-mono.svg', '/logo/wordmark.svg', '/logo/mark-180.png', '/logo/mark-512.png', '/sitemap-index.xml']) {
	const r = await fetch(base + f).catch(() => null);
	if (!r || !r.ok) fail(`${f}: HTTP ${r?.status}`); else console.log(`  ok   ${f}`);
}

const browser = await chromium.launch().catch(() => chromium.launch({ channel: 'chrome' }));
for (const [label, viewport] of [['desktop', { width: 1440, height: 900 }], ['phone', { width: 360, height: 780 }]]) {
	for (const scheme of ['light', 'dark']) {
		const ctx = await browser.newContext({ viewport, colorScheme: scheme });
		const page = await ctx.newPage();
		const errors = [];
		page.on('console', (m) => { if (m.type() === 'error' && !/dl\.brbb\.dk|Failed to load resource/.test(m.text())) errors.push(m.text()); });
		page.on('pageerror', (e) => errors.push(e.message));
		for (const p of PAGES) {
			if (scheme === 'dark' && !DARK.has(p)) continue;
			// 'load', not 'networkidle': the release list is fetched from dl.brbb.dk and may be slow or blocked.
			const r = await page.goto(base + p, { waitUntil: 'load' });
			await page.waitForTimeout(300);
			if (!r || r.status() !== 200) { fail(`${p}: HTTP ${r?.status()}`); continue; }
			const info = await page.evaluate(() => ({
				overflow: document.documentElement.scrollWidth - window.innerWidth,
				broken: [...document.images].filter((i) => i.complete && i.naturalWidth === 0 && i.loading !== 'lazy').map((i) => i.src),
				theme: document.documentElement.dataset.theme,
				h1: document.querySelector('h1')?.textContent?.trim(),
			}));
			if (info.overflow > 1) fail(`${label} ${p}: horizontal overflow ${info.overflow}px`);
			if (info.broken.length) fail(`${p}: broken images ${info.broken.join(', ')}`);
			if (info.theme !== scheme) fail(`${p}: theme ${info.theme}, expected ${scheme}`);
			const name = `${label}-${scheme}${p.replace(/\//g, '_') || '_'}.png`;
			await page.screenshot({ path: path.join(OUT, name), fullPage: p === '/' });
			console.log(`  ok   ${label} ${scheme} ${p}  (${info.h1})`);
		}
		if (label === 'desktop' && scheme === 'light') {
			// the downloads list (live API or the build-time fallback) and the copy button
			await page.goto(base + '/', { waitUntil: 'load' });
			// the list settles within the page's own 8 s fetch timeout: a table, or the fallback message
			await page.waitForFunction(() => !/is loading/.test(document.getElementById('dl')?.innerText ?? ''), null, { timeout: 12000 }).catch(() => fail('downloads list never settled'));
			if (await page.locator('[data-copy]').count() !== 1) fail('install copy button missing');
			if ((await page.locator('#install-cmd').innerText()) !== 'curl -fsSL https://humle.brbb.dk/install.sh | sh') fail('install line differs');
			const dl = await page.locator('#dl').innerText();
			console.log(`  downloads: ${dl.split('\n').slice(0, 3).join(' | ')}`);
			const chip = await page.locator('[data-latest-chip]').innerText();
			console.log(`  hero chip: ${chip}`);
		}
		for (const e of errors) fail(`console: ${e}`);
		await ctx.close();
	}
}
await browser.close();
preview?.kill('SIGTERM');
console.log(failures ? `\n${failures} problem(s)` : '\nall good');
process.exit(failures ? 1 : 0);
