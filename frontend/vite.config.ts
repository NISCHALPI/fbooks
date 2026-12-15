import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},

			// Single-page app: every route is served by index.html (matches Caddy's try_files).
			adapter: adapter({ fallback: 'index.html' }),

			// SvelteKit's bootstrap is an inline <script>. Hash mode puts its hash in a meta CSP so
			// it runs without 'unsafe-inline'. The Caddy header only adds directives that a meta CSP
			// cannot carry (frame-ancestors); browsers enforce both policies.
			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['self'],
					'script-src': ['self', 'wasm-unsafe-eval'],
					'style-src': ['self', 'unsafe-inline'],
					'img-src': ['self', 'data:', 'blob:'],
					'font-src': ['self', 'data:'],
					'connect-src': ['self'],
					'worker-src': ['self', 'blob:'],
					'frame-src': ['self', 'blob:'],
					'object-src': ['none'],
					'base-uri': ['self'],
					'form-action': ['self']
				}
			}
		})
	],
	server: {
		// The browser talks to one origin (the Vite server); /api goes to FastAPI.
		proxy: { '/api': 'http://localhost:8000' }
	}
});
