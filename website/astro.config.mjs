// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import tailwindcss from '@tailwindcss/vite';
import starlightLinksValidator from 'starlight-links-validator';

const sidebar = [
	{
		label: 'Getting started',
		items: [
			{ label: 'Introduction', slug: 'docs' },
			'docs/getting-started/install',
			'docs/getting-started/quick-start',
		],
	},
	{
		label: 'Guides',
		items: ['docs/guides/claude-code', 'docs/guides/agents', 'docs/guides/start', 'docs/guides/plan-board', 'docs/guides/message-board', 'docs/guides/live-view', 'docs/guides/languages'],
	},
	{ label: 'Reference', items: ['docs/reference/commands', 'docs/reference/edit'] },
	{ label: 'Help', items: ['docs/faq'] },
];

export default defineConfig({
	site: 'https://humle.brbb.dk',
	trailingSlash: 'ignore',
	integrations: [
		starlight({
			title: 'humle',
			description: 'Code understanding for Claude Code in a fraction of the tokens: map, outline, show, refs, symbol-anchored edits and one-line checks.',
			logo: { src: './src/assets/humle-mark.svg', alt: 'humle' },
			favicon: '/favicon.svg',
			customCss: ['./src/styles/starlight.css'],
			lastUpdated: false,
			pagination: true,
			tableOfContents: { minHeadingLevel: 2, maxHeadingLevel: 3 },
			head: [
				{ tag: 'meta', attrs: { name: 'theme-color', content: '#f2a516' } },
				{ tag: 'link', attrs: { rel: 'apple-touch-icon', href: '/logo/mark-180.png' } },
			],
			sidebar,
			components: { Footer: './src/components/DocsFooter.astro' },
			plugins: [starlightLinksValidator({ errorOnLocalLinks: false, exclude: ['/', '/#*', '/install.sh', '/license/', '/support/'] })],
		}),
	],
	vite: { plugins: [tailwindcss()] },
});
