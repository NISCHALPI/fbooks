import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
	testDir: 'e2e',
	testIgnore: [
		'prod-*.spec.ts',
		// Their routes aren't built in the Rust server yet. Phase 4 turns the first two back on,
		// phase 5 the last.
		'library.spec.ts',
		'reader.spec.ts',
		'sharing.spec.ts'
	],
	workers: 1, // tests share one database
	fullyParallel: false,
	reporter: [['list']],
	use: { baseURL: 'http://localhost:5173', trace: 'retain-on-failure' },
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: [
		{
			command: 'bash e2e/start-backend.sh',
			url: 'http://localhost:8000/api/healthz',
			reuseExistingServer: false,
			// Long enough for a first build of the server.
			timeout: 600_000,
			// Without this Playwright kills the docker command and leaves the container running.
			gracefulShutdown: { signal: 'SIGTERM', timeout: 10_000 }
		},
		{
			// The production build, so the real Content-Security-Policy (a meta tag) is in force.
			command: 'npm run build && npm run preview -- --port 5173 --strictPort',
			url: 'http://localhost:5173',
			reuseExistingServer: false,
			timeout: 180_000
		}
	]
});
