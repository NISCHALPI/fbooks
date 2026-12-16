import { expect, test } from '@playwright/test';

// The page boots from an inline script that only a hash in the meta CSP permits. A wrong CSP shows
// up as a blank page in production only, so this runs against the real Caddy + built SPA.
test('production build boots under the real CSP and security headers', async ({ page }) => {
	const violations: string[] = [];
	page.on('console', (m) => {
		if (/content security policy|refused to/i.test(m.text())) violations.push(m.text());
	});
	page.on('pageerror', (e) => violations.push(`pageerror: ${e.message}`));

	const res = await page.goto('/login');
	expect(res?.headers()['x-frame-options']).toBe('DENY');
	expect(res?.headers()['x-robots-tag']).toContain('noindex');
	expect(res?.headers()['content-security-policy']).toContain("frame-ancestors 'none'");

	await expect(page.getByRole('heading', { name: 'Welcome to fbooks' })).toBeVisible();
	// The provider list comes from the API, so this also proves the /api proxy works.
	await expect(page.getByText(/Continue with (Google|GitHub)/).first()).toBeVisible();

	// SPA fallback: a deep link that is not a file still loads the app.
	await page.goto('/invite/not-a-real-token');
	await expect(page.getByRole('heading', { name: "This invite can't be used" })).toBeVisible();

	// Unauthenticated API access through the proxy is refused.
	expect((await page.request.get('/api/books')).status()).toBe(401);
	// Served from static/robots.txt (not the SPA fallback), with real line breaks.
	const robots = await page.request.get('/robots.txt');
	expect(robots.headers()['content-type']).toContain('text/plain');
	const lines = (await robots.text()).split('\n').map((l) => l.trim());
	expect(lines).toContain('User-agent: *');
	expect(lines).toContain('Disallow: /');

	expect(violations).toEqual([]);
});
