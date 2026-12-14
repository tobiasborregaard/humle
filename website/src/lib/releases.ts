// The dl.brbb.dk v1 contract (same as lily's docs/DISTRIBUTION.md): GET /api/v1/products/humle
export interface ReleaseFile {
	name: string;
	os: string;
	arch: string;
	size: number;
	sha256: string;
	url: string;
}
export interface Release {
	version: string;
	published_at?: string;
	commit?: string;
	files: ReleaseFile[];
}
export interface Product {
	name: string;
	description?: string;
	homepage?: string;
	latest: string;
	versions: Release[];
}

export const DL_URL = (import.meta.env.PUBLIC_DL_URL || 'https://dl.brbb.dk').replace(/\/+$/, '');
export const PRODUCT = 'humle';
export const PRODUCT_URL = `${DL_URL}/api/v1/products/${PRODUCT}`;

const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

/** Keep only well-formed data: this JSON comes from another host and ends up in the page. */
export function sanitize(raw: unknown): Product | null {
	if (!raw || typeof raw !== 'object') return null;
	const p = raw as Record<string, unknown>;
	if (typeof p.latest !== 'string' || !SEMVER.test(p.latest) || !Array.isArray(p.versions)) return null;
	const versions: Release[] = [];
	for (const v of p.versions as Record<string, unknown>[]) {
		if (!v || typeof v.version !== 'string' || !SEMVER.test(v.version) || !Array.isArray(v.files)) continue;
		const files: ReleaseFile[] = [];
		for (const f of v.files as Record<string, unknown>[]) {
			if (!f || typeof f.name !== 'string' || typeof f.url !== 'string' || !/^https?:\/\//.test(f.url)) continue;
			files.push({
				name: f.name,
				os: typeof f.os === 'string' ? f.os : 'linux',
				arch: typeof f.arch === 'string' ? f.arch : '',
				size: typeof f.size === 'number' ? f.size : 0,
				sha256: typeof f.sha256 === 'string' && /^[0-9a-f]{64}$/i.test(f.sha256) ? f.sha256.toLowerCase() : '',
				url: f.url,
			});
		}
		versions.push({
			version: v.version,
			published_at: typeof v.published_at === 'string' ? v.published_at : undefined,
			commit: typeof v.commit === 'string' ? v.commit : undefined,
			files,
		});
	}
	return { name: PRODUCT, latest: p.latest, versions };
}

export async function fetchProduct(timeoutMs = 5000): Promise<Product | null> {
	try {
		const r = await fetch(PRODUCT_URL, { signal: AbortSignal.timeout(timeoutMs), headers: { accept: 'application/json' } });
		if (!r.ok) return null;
		return sanitize(await r.json());
	} catch {
		return null;
	}
}

export function fmtSize(n: number): string {
	if (!n) return '';
	if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
	return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export function fmtDate(s?: string): string {
	if (!s) return '';
	const d = new Date(s);
	return isNaN(d.getTime()) ? '' : d.toISOString().slice(0, 10);
}

const PLATFORM: Record<string, string> = {
	'linux x86_64': 'Linux x86-64 (Intel/AMD)',
	'linux aarch64': 'Linux ARM64 (aarch64)',
	'darwin x86_64': 'macOS Intel',
	'darwin aarch64': 'macOS Apple Silicon',
};
/** "linux x86_64" → "Linux x86-64 (Intel/AMD)"; unknown pairs are shown as they are. */
export function platformLabel(os: string, arch: string): string {
	return PLATFORM[`${os} ${arch}`] ?? `${os} ${arch}`.trim();
}
