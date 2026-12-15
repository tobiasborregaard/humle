// Site-wide facts: brbb branding, contact and donations. Edit here only.
export const SITE = {
	org: 'brbb',
	orgUrl: 'https://brbb.dk',
	email: 'info@brbb.dk',
	licenseName: 'GPL-3.0-or-later',
	/** The sibling sites of the brbb garden. */
	family: [
		{ name: 'lily', url: 'https://lily.brbb.dk', what: 'readable CI/CD' },
		{ name: 'dl.brbb.dk', url: 'https://dl.brbb.dk', what: 'downloads' },
	],
	year: 2026,
	/**
	 * Donation link (e.g. a Stripe Payment Link with "customer chooses amount",
	 * https://buy.stripe.com/...). Empty = no donate buttons anywhere.
	 * PUBLIC_DONATE_URL at build time overrides it.
	 */
	donateUrl: (import.meta.env.PUBLIC_DONATE_URL as string | undefined) ?? '',
} as const;

export const hasDonate = /^https:\/\//.test(SITE.donateUrl);
