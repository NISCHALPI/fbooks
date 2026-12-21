import createClient from 'openapi-fetch';
import type { paths } from './schema';
import type { paths as serverPaths } from './server-schema';

// Same-origin: in dev Vite proxies /api to the server, in production Caddy does. The session cookie
// is httpOnly, so the app never sees it; the browser attaches it (and Origin) on its own.
export const api = createClient<paths>({ baseUrl: '' });

// Typed from the Rust server's own description (`npm run gen:api`). Screens move to this one as
// their routes are built there; `api` and schema.d.ts go when the last one has.
export const server = createClient<serverPaths>({ baseUrl: '' });
