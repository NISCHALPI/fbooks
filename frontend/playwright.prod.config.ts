import { defineConfig, devices } from '@playwright/test';

// Runs against an already-running production-like stack (Caddy + built SPA + prod API):
//   PROD_URL=http://localhost:8080 npx playwright test -c playwright.prod.config.ts
// PROD_INSECURE=1 accepts a certificate the browser doesn't trust, such as the one Caddy makes for
// DOMAIN=localhost.
export default defineConfig({
	testDir: 'e2e',
	testMatch: 'prod-*.spec.ts',
	use: {
		baseURL: process.env.PROD_URL ?? 'http://localhost:8080',
		ignoreHTTPSErrors: process.env.PROD_INSECURE === '1'
	},
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }]
});
