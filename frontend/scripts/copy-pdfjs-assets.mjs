// pdf.js loads fonts, CMaps and wasm decoders at runtime. Serve them from our own origin
// (the CSP only allows 'self'), copied from node_modules so they always match the pdfjs version.
import { cpSync, mkdirSync, rmSync } from 'node:fs';

const src = 'node_modules/pdfjs-dist';
const dest = 'static/pdfjs';
rmSync(dest, { recursive: true, force: true });
mkdirSync(dest, { recursive: true });
for (const dir of ['cmaps', 'standard_fonts', 'wasm', 'iccs']) {
	cpSync(`${src}/${dir}`, `${dest}/${dir}`, { recursive: true });
}
console.log('copied pdf.js runtime assets to', dest);
