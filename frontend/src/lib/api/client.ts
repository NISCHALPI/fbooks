import createClient from 'openapi-fetch';
import type { paths } from './schema';

// Same-origin: in dev Vite proxies /api to FastAPI, in production Caddy does. The session cookie
// is httpOnly, so the app never sees it; the browser attaches it (and Origin) on its own.
export const api = createClient<paths>({ baseUrl: '' });
