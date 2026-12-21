import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		tailwindcss(),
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
					// The sha256 is app.html's theme script; change both together.
					'script-src': ['self', 'wasm-unsafe-eval', 'sha256-Ofeqh2bB/Pzt8z/TQjV6JoLbAx1mnSfO6Dd9OuN7Rh4='],
					// blob: because epub.js rewrites a book's own stylesheets and fonts into blob URLs.
					'style-src': ['self', 'unsafe-inline', 'blob:'],
					'img-src': ['self', 'data:', 'blob:'],
					'font-src': ['self', 'data:', 'blob:'],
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
	// The browser talks to one origin (the Vite server); /api goes to the server.
	server: { proxy: { '/api': 'http://localhost:8000' } },
	preview: { proxy: { '/api': 'http://localhost:8000' } }
});
