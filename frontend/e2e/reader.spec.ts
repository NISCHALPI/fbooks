import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type BrowserContext, type Page } from '@playwright/test';
import { signInAsOwner } from './helpers';

const FIXTURES = path.resolve('e2e/samples');
const ORIGIN = 'http://localhost:5173';

/** Collects every CSP violation (also those raised inside the book iframe). */
function watchCsp(page: Page, sink: string[]) {
	page.on('console', (m) => {
		if (/content security policy/i.test(m.text())) sink.push(m.text());
	});
}

async function signIn(browser: Browser, opts: Parameters<Browser['newContext']>[0] = {}) {
	const ctx = await browser.newContext({ baseURL: ORIGIN, ...opts });
	const page = await ctx.newPage();
	await signInAsOwner(page);
	await expect(page).toHaveURL(/\/library$/);
	return { ctx, page };
}

async function upload(page: Page, file: string) {
	const res = await page.request.post(`/api/books?filename=${file}`, {
		data: readFileSync(path.join(FIXTURES, file)),
		headers: { 'Content-Type': 'application/octet-stream', Origin: ORIGIN }
	});
	expect([201, 409]).toContain(res.status());
}

const where = (p: Page) => p.getByTestId('where');
const percent = (p: Page) => p.getByTestId('percent');
// The exact position. The displayed percentage is too coarse to tell whether a page turned.
const locator = async (p: Page) => (await where(p).getAttribute('data-locator'))!;

async function openBook(page: Page, title: string) {
	await page.goto('/library');
	// A book being read is on the Continue reading shelf too; the last link is the one in the grid.
	await page.locator('a[href^="/read/"]').filter({ hasText: title }).last().click();
	await expect(page.getByTestId('stage')).toBeVisible();
	await expect(where(page)).toHaveText(/\S/); // the book has opened: shortcuts are live
	// Nothing covers the pages any more, so the mouse reaches them.
	await expect(page.getByText('Opening…')).toHaveCount(0);
}

async function savedProgress(page: Page, title: string) {
	const books = await (await page.request.get('/api/books')).json();
	const id = books.items.find((b: { title: string }) => b.title === title).id;
	return (await (await page.request.get(`/api/books/${id}/progress`)).json()) as {
		locator: string | null;
		percent: number;
	};
}

test.describe.serial('reader', () => {
	const csp: string[] = [];
	let ctx: BrowserContext;
	let page: Page;

	test.beforeAll(async ({ browser }) => {
		({ ctx, page } = await signIn(browser));
		watchCsp(page, csp);
		for (const f of ['long.pdf', 'topology.epub', 'evil.epub', 'scan.pdf']) await upload(page, f);
	});

	test.afterAll(async () => ctx.close());

	// ---- PDF -------------------------------------------------------------------------

	test('PDF: renders pages with a selectable text layer and turns pages by key', async () => {
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 1 / 30');
		await expect(page.locator('.pdf-page canvas').first()).toBeVisible();
		await expect(page.locator('.pdf-page .textLayer').first()).toContainText('Page 1 of 30');

		for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
		await expect(where(page)).toHaveText('Page 5 / 30');
		await expect(page.locator('.pdf-page .textLayer', { hasText: 'Page 5 of 30' })).toBeVisible();

		await page.keyboard.press('ArrowLeft');
		await expect(where(page)).toHaveText('Page 4 / 30');
	});

	test('PDF: only nearby pages are kept rendered (memory stays bounded)', async () => {
		await page.keyboard.press('g');
		await page.getByLabel(/Page \(1/).fill('25');
		await page.keyboard.press('Enter');
		await expect(where(page)).toHaveText('Page 25 / 30');
		await expect(page.locator('.pdf-page .textLayer', { hasText: 'Page 25 of 30' })).toBeVisible();
		await expect.poll(() => page.locator('.pdf-page canvas').count()).toBeLessThan(14);
		expect(await page.locator('.pdf-page canvas').count()).toBeGreaterThan(0);
	});

	test('PDF: the position survives a reload (resume) and is saved on the server', async () => {
		await page.keyboard.press('Home'); // native scroll to top, then move to a known page
		await page.keyboard.press('g');
		await page.getByLabel(/Page \(1/).fill('12');
		await page.keyboard.press('Enter');
		await expect(where(page)).toHaveText('Page 12 / 30');

		await expect.poll(async () => (await savedProgress(page, 'Long Notes')).locator, { timeout: 8000 }).toMatch(/^p12@/);
		await page.reload();
		await expect(where(page)).toHaveText('Page 12 / 30');
		await expect(page.locator('.pdf-page .textLayer', { hasText: 'Page 12 of 30' })).toBeVisible();
		// ~ (12-1)/30 of the way through
		expect(Number((await percent(page).textContent())?.replace('%', ''))).toBeCloseTo(37, -1);
	});

	test('PDF: the slider jumps by percent; the library shows the progress bar', async () => {
		await page.getByLabel('Reading position').fill('50');
		await expect(where(page)).toHaveText('Page 16 / 30');
		await expect.poll(async () => (await savedProgress(page, 'Long Notes')).percent, { timeout: 8000 }).toBeGreaterThan(45);
		await page.getByRole('link', { name: 'Back to library' }).click();
		await expect(page.getByRole('link', { name: /Long Notes/ }).first().getByTestId('progress')).toBeVisible();
	});

	test('PDF: zoom (buttons and ctrl+wheel) re-lays out and keeps the page', async () => {
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText(/Page 1[56] \/ 30/);
		const before = await page.locator('.pdf-page').first().boundingBox();
		await page.keyboard.press('+');
		await page.keyboard.press('+');
		await expect(async () => {
			const after = await page.locator('.pdf-page').first().boundingBox();
			expect(after!.width).toBeGreaterThan(before!.width * 1.25);
		}).toPass();
		await expect(where(page)).toHaveText(/Page 1[56] \/ 30/); // still on the same page

		const w1 = (await page.locator('.pdf-page').first().boundingBox())!.width;
		await page.mouse.move(400, 400);
		await page.keyboard.down('Control');
		await page.mouse.wheel(0, 200); // ctrl+wheel down = zoom out
		await page.keyboard.up('Control');
		await expect(async () => {
			expect((await page.locator('.pdf-page').first().boundingBox())!.width).toBeLessThan(w1);
		}).toPass();
	});

	// ---- EPUB ------------------------------------------------------------------------

	test('EPUB: opens in a sandboxed frame, shows the TOC and jumps to a chapter', async () => {
		await openBook(page, 'Topology Notes');
		const frame = page.frameLocator('iframe');
		await expect(frame.locator('h1')).toHaveText('Chapter 1');
		// Book content must not be able to run scripts.
		const sandbox = await page.locator('iframe').first().getAttribute('sandbox');
		expect(sandbox ?? '').not.toContain('allow-scripts');

		await page.keyboard.press('t');
		await expect(page.getByRole('dialog', { name: 'Contents' })).toBeVisible();
		await page.getByRole('button', { name: 'Chapter 4' }).click();
		await expect(page.getByRole('dialog')).toBeHidden();
		await expect(frame.locator('h1')).toHaveText('Chapter 4');
		await expect(where(page)).toHaveText('Chapter 4');
	});

	test('EPUB: arrow keys turn pages, also while focus is inside the book', async () => {
		const frame = page.frameLocator('iframe');
		await frame.locator('h1').click(); // focus inside the iframe
		const before = await locator(page);
		await page.keyboard.press('ArrowRight');
		await expect(where(page)).not.toHaveAttribute('data-locator', before);
		await page.keyboard.press('ArrowLeft');
		await expect(where(page)).toHaveAttribute('data-locator', before);
	});

	test('EPUB: resumes at the same spot after a reload', async () => {
		await page.keyboard.press('t');
		await page.getByRole('button', { name: 'Chapter 5' }).click();
		await expect(where(page)).toHaveText('Chapter 5');
		await page.keyboard.press('ArrowRight'); // a chapter is only a couple of pages long
		await expect(percent(page)).not.toHaveText('0%');
		const chapter = (await where(page).textContent())!;
		const shown = async () => Number((await percent(page).textContent())!.replace('%', ''));

		// The percentage is refined once epub.js has indexed the whole book, so wait until what is
		// on screen and what is saved on the server agree before reloading.
		await expect
			.poll(async () => Math.abs((await savedProgress(page, 'Topology Notes')).percent - (await shown())), {
				timeout: 10_000
			})
			.toBeLessThan(1);
		const spot = await percent(page).textContent();
		const cfi = (await savedProgress(page, 'Topology Notes')).locator;
		await page.reload();
		await expect(where(page)).toHaveText(chapter);
		await expect.poll(() => percent(page).textContent()).toBe(spot);
		expect((await savedProgress(page, 'Topology Notes')).locator).toBe(cfi);
	});

	test('EPUB: text size and theme apply and are remembered', async () => {
		await page.keyboard.press('s');
		const dialog = page.getByRole('dialog', { name: 'Display settings' });
		const fontBefore = await page.frameLocator('iframe').locator('p').first().evaluate((e) => parseFloat(getComputedStyle(e).fontSize));
		await dialog.getByRole('button', { name: 'Larger text' }).click();
		await dialog.getByRole('button', { name: 'Larger text' }).click();
		await expect(dialog.getByText('120%')).toBeVisible();
		await expect(async () => {
			const f = await page.frameLocator('iframe').locator('p').first().evaluate((e) => parseFloat(getComputedStyle(e).fontSize));
			expect(f).toBeGreaterThan(fontBefore * 1.1);
		}).toPass();

		await dialog.getByRole('radio', { name: 'Dark' }).click();
		await expect(page.locator('.reader')).toHaveAttribute('data-theme', 'dark');
		await expect(async () => {
			const bg = await page.frameLocator('iframe').locator('body').evaluate((e) => getComputedStyle(e).backgroundColor);
			expect(bg).toBe('rgb(23, 23, 27)');
		}).toPass();

		await page.reload();
		await expect(page.locator('.reader')).toHaveAttribute('data-theme', 'dark');
		await expect(where(page)).toHaveText(/Chapter/); // book open: shortcuts are live
		await page.keyboard.press('s');
		await expect(page.getByRole('dialog').getByText('120%')).toBeVisible();
		await page.keyboard.press('Escape');
		await page.getByRole('button', { name: 'Display settings' }).click();
		await page.getByRole('dialog').getByRole('radio', { name: 'Light' }).click();
	});

	test('EPUB: scripts inside a hostile book never run', async () => {
		await openBook(page, 'Hostile Book');
		const frame = page.frameLocator('iframe');
		await expect(frame.locator('h1')).toHaveText('Chapter 1');
		expect(await frame.locator('body').getAttribute('data-ran')).toBeNull();
		expect(await page.title()).not.toBe('PWNED');
	});

	// ---- cross-device ----------------------------------------------------------------

	test('devices never overwrite each other: a stale one is offered the further position', async ({ browser }) => {
		const server = async () => savedProgress(page, 'Topology Notes');
		const goToChapter = async (p: Page, n: number) => {
			await p.keyboard.press('t');
			await p.getByRole('button', { name: `Chapter ${n}` }).click();
			await expect(where(p)).toHaveText(`Chapter ${n}`);
		};

		// Device A reads to chapter 2.
		await openBook(page, 'Topology Notes');
		await goToChapter(page, 2);
		// (the server still holds an earlier, further position until this save lands)
		await expect.poll(async () => (await server()).percent, { timeout: 8000 }).toBeLessThan(40);

		// Device B (another browser, nothing stored locally) opens it: it resumes at chapter 2.
		const b = await signIn(browser);
		watchCsp(b.page, csp);
		await openBook(b.page, 'Topology Notes');
		await expect(where(b.page)).toHaveText('Chapter 2');
		await expect(b.page.getByRole('status')).toBeHidden();

		// A moves on to chapter 5 and saves.
		await goToChapter(page, 5);
		await expect.poll(async () => (await server()).percent, { timeout: 8000 }).toBeGreaterThan(50);
		const aSpot = await server();

		// B was only looking, so it has not touched the server. When B turns a page it learns
		// that A is further along instead of overwriting it.
		await b.page.keyboard.press('ArrowRight');
		await expect(b.page.getByRole('status')).toContainText('another device', { timeout: 8000 });
		expect((await server()).locator).toBe(aSpot.locator); // A's position is intact

		// B takes A's position; its further reading is then saved normally.
		await b.page.getByRole('button', { name: 'Continue from there' }).click();
		await expect(where(b.page)).toHaveText('Chapter 5');
		await expect(b.page.getByRole('status')).toBeHidden();
		await b.page.keyboard.press('t');
		await b.page.getByRole('button', { name: 'Chapter 6' }).click();
		await expect(where(b.page)).toHaveText('Chapter 6');
		await expect.poll(async () => (await server()).percent, { timeout: 8000 }).toBeGreaterThan(aSpot.percent);
		const bSpot = await server();

		// Now A is the stale one. It chooses to stay where it is, which replaces B's position.
		await page.keyboard.press('ArrowLeft');
		await expect(page.getByRole('status')).toContainText('another device', { timeout: 8000 });
		await page.getByRole('button', { name: 'Stay here' }).click();
		await expect(page.getByRole('status')).toBeHidden();
		await expect.poll(async () => (await server()).locator, { timeout: 8000 }).not.toBe(bSpot.locator);
		await b.ctx.close();
	});

	/** Put the server, and this browser's remembered position, into a known state. */
	async function arrange(serverAt: string, serverPct: number, local: 'in-sync' | string) {
		const books = await (await page.request.get('/api/books')).json();
		const id = books.items.find((b: { title: string }) => b.title === 'Long Notes').id;
		await page.goto('/library'); // leave any open reader, so it can't save over this
		const me = await (await page.request.get('/api/auth/me')).json();
		const url = `/api/books/${id}/progress`;
		const headers = { Origin: ORIGIN };
		await expect(async () => {
			const cur = await (await page.request.get(url)).json();
			const res = await page.request.put(url, {
				headers,
				data: { locator: serverAt, percent: serverPct, base_revision: cur.revision }
			});
			expect(res.status()).toBe(200);
		}).toPass();
		const saved = await (await page.request.get(url)).json();
		const stored =
			local === 'in-sync'
				? { locator: serverAt, percent: serverPct, revision: saved.revision }
				: { locator: local, percent: 6.7, revision: 0 };
		await page.evaluate(
			([k, v]) => localStorage.setItem(k, v),
			[`fbooks.pos.${me.id}.${id}`, JSON.stringify(stored)]
		);
	}

	test('switching tabs away and back is not mistaken for another device', async () => {
		await arrange('p8@0.000', 23.3, 'in-sync');
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 8 / 30');

		await page.keyboard.press('ArrowRight');
		await expect(where(page)).toHaveText('Page 9 / 30');
		const setVisibility = (state: string) =>
			page.evaluate((v) => {
				Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => v });
				document.dispatchEvent(new Event('visibilitychange'));
			}, state);
		const hiddenSave = page.waitForResponse(
			(r) => r.request().method() === 'PUT' && r.url().endsWith('/progress')
		);
		await setVisibility('hidden'); // saves at once, with keepalive
		expect((await hiddenSave).status()).toBe(200);
		await setVisibility('visible');

		const nextSave = page.waitForResponse(
			(r) => r.request().method() === 'PUT' && r.url().endsWith('/progress')
		);
		await page.keyboard.press('ArrowRight');
		await expect(where(page)).toHaveText('Page 10 / 30');
		expect((await nextSave).status()).toBe(200);
		await expect(page.getByRole('status')).toBeHidden();
	});

	test('reading on without answering the prompt does not overwrite the other device', async () => {
		await arrange('p20@0.000', 63.3, 'p3@0.000');
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 3 / 30');
		await expect(page.getByRole('status')).toContainText('another device');

		await page.keyboard.press('ArrowRight');
		await expect(where(page)).toHaveText('Page 4 / 30');
		await page.waitForTimeout(3500); // well past the save debounce
		expect((await savedProgress(page, 'Long Notes')).locator).toBe('p20@0.000');

		await page.getByRole('button', { name: 'Stay here' }).click();
		await expect
			.poll(async () => (await savedProgress(page, 'Long Notes')).locator, { timeout: 8000 })
			.toMatch(/^p4@/);
	});

	test('a sign-in that runs out while reading is shown, and saving goes on after signing in', async ({ browser }) => {
		const m = await signIn(browser);
		await openBook(m.page, 'Long Notes');
		await m.ctx.clearCookies();
		await m.page.keyboard.press('ArrowRight');
		const banner = m.page.getByText('You’ve been signed out.');
		await expect(banner).toBeVisible({ timeout: 8000 });
		const here = await locator(m.page);
		await m.page.getByRole('link', { name: 'Sign in' }).click();
		await expect(m.page).toHaveURL(/\/login$/);
		await signInAsOwner(m.page);
		await openBook(m.page, 'Long Notes');
		await expect(where(m.page)).toHaveAttribute('data-locator', here);
		await expect(banner).toBeHidden();
		await m.ctx.close();
	});

	// ---- bookmarks and highlights ----------------------------------------------------

	const star = () => page.getByRole('button', { name: 'Bookmark this page' });

	test('PDF: a bookmark persists, takes a note, and jumping to it keeps your place', async () => {
		await arrange('p5@0.000', 13.3, 'in-sync');
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 5 / 30');
		await expect(star()).toHaveAttribute('aria-pressed', 'false');
		await page.keyboard.press('b');
		await expect(star()).toHaveAttribute('aria-pressed', 'true');

		await page.keyboard.press('m');
		const mark = page.getByTestId('mark');
		await expect(mark).toHaveCount(1);
		await mark.getByRole('button', { name: 'Add note' }).click();
		// Markup in a note must be shown as text, never interpreted.
		const text = '<img src=x onerror="window.pwned=1"> check this proof';
		await mark.getByLabel('Note').fill(text);
		await mark.getByRole('button', { name: 'Save note' }).click();
		await expect(mark.locator('.note')).toHaveText(text);
		await expect(mark.locator('img')).toHaveCount(0);
		await page.keyboard.press('Escape');

		await arrange('p12@0.000', 36.7, 'in-sync');
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 12 / 30');
		await expect(star()).toHaveAttribute('aria-pressed', 'false');
		await page.keyboard.press('m');
		await expect(page.getByTestId('mark').locator('.note')).toHaveText(text);
		await page.getByTestId('mark').locator('.jump').click();
		await expect(where(page)).toHaveText('Page 5 / 30');
		await expect(star()).toHaveAttribute('aria-pressed', 'true');

		// Looking at the bookmark, and even turning a page there, must not move the saved place.
		await expect(page.getByTestId('peek')).toBeVisible();
		await page.keyboard.press('ArrowRight');
		await expect(where(page)).toHaveText('Page 6 / 30');
		await page.waitForTimeout(3000);
		expect((await savedProgress(page, 'Long Notes')).locator).toBe('p12@0.000');

		await page.getByRole('button', { name: 'Back to Page 12 / 30' }).click();
		await expect(where(page)).toHaveText('Page 12 / 30');
		await expect(page.getByTestId('peek')).toBeHidden();
	});

	test('PDF: "Read from here" makes the place you jumped to the saved one', async () => {
		await page.keyboard.press('m');
		await page.getByTestId('mark').locator('.jump').click();
		await expect(where(page)).toHaveText('Page 5 / 30');
		await page.getByRole('button', { name: 'Read from here' }).click();
		await expect
			.poll(async () => (await savedProgress(page, 'Long Notes')).locator, { timeout: 8000 })
			.toMatch(/^p5@/);
	});

	test('PDF: a bookmark can be removed', async () => {
		await star().click();
		// It has a note, so it asks first.
		await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
		await expect(star()).toHaveAttribute('aria-pressed', 'false');
		await page.keyboard.press('m');
		await expect(page.getByTestId('mark')).toHaveCount(0);
		await page.keyboard.press('Escape');
	});

	test('EPUB: selected text can be highlighted, survives a reload, and can be deleted', async () => {
		await openBook(page, 'Topology Notes');
		await page.keyboard.press('t');
		await page.getByRole('button', { name: /Chapter 3/ }).click();
		const frame = page.frameLocator('iframe');
		await expect(frame.locator('h1', { hasText: 'Chapter 3' })).toBeVisible();

		await frame.locator('h1').selectText();
		const bar = page.getByRole('toolbar', { name: 'Highlight selected text' });
		await bar.getByRole('button', { name: 'Highlight green' }).click();
		await expect(bar).toBeHidden();
		const drawn = page.locator('.fb-highlight');
		await expect(drawn).not.toHaveCount(0);
		await expect(drawn.first()).toHaveAttribute('fill', '#3fb950');

		await page.reload();
		await expect(where(page)).toHaveText(/\S/);
		await page.keyboard.press('m');
		const mark = page.getByTestId('mark');
		await expect(mark).toHaveCount(1);
		await expect(mark.locator('.quote')).toContainText('Chapter 3');
		await mark.locator('.jump').click();
		await expect(frame.locator('h1', { hasText: 'Chapter 3' })).toBeVisible();
		await expect(page.locator('.fb-highlight')).not.toHaveCount(0);

		await page.keyboard.press('m');
		await mark.getByRole('button', { name: 'Delete' }).click();
		await expect(mark).toHaveCount(0);
		await expect(page.locator('.fb-highlight')).toHaveCount(0);
		await page.keyboard.press('Escape');
	});

	test('EPUB: bookmarking a page lights the star there and not elsewhere', async () => {
		await openBook(page, 'Topology Notes');
		await page.keyboard.press('t');
		await page.getByRole('button', { name: /Chapter 5/ }).click();
		await expect(page.frameLocator('iframe').locator('h1', { hasText: 'Chapter 5' })).toBeVisible();
		await expect(where(page)).toContainText('Chapter 5');
		await page.keyboard.press('b');
		await expect(star()).toHaveAttribute('aria-pressed', 'true');
		await page.keyboard.press('t');
		await page.getByRole('button', { name: /Chapter 2/ }).click();
		await expect(where(page)).toContainText('Chapter 2');
		await expect(star()).toHaveAttribute('aria-pressed', 'false');
	});

	// ---- search ----------------------------------------------------------------------

	test('PDF: search finds text on a far page and jumping there keeps your place', async () => {
		await arrange('p3@0.000', 6.7, 'in-sync');
		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 3 / 30');
		await page.keyboard.press('/');
		const box = page.getByRole('searchbox', { name: 'Search this book' });
		await expect(box).toBeFocused();
		await box.fill('page 17 OF');
		const hits = page.getByTestId('hit');
		await expect(page.getByRole('dialog').getByRole('status')).toHaveText('1 result');
		await expect(hits).toContainText('Page 17 of 30');
		await hits.click();
		await expect(where(page)).toHaveText('Page 17 / 30');
		await expect(page.locator('.pdf-flash')).toBeVisible();
		await page.waitForTimeout(3000);
		expect((await savedProgress(page, 'Long Notes')).locator).toBe('p3@0.000');
		await page.getByRole('button', { name: 'Back to Page 3 / 30' }).click();
		await expect(where(page)).toHaveText('Page 3 / 30');
	});

	test('EPUB: search finds every match in every chapter and jumps to one', async () => {
		await openBook(page, 'Topology Notes');
		await page.keyboard.press('/');
		const box = page.getByRole('searchbox', { name: 'Search this book' });
		const status = page.getByRole('dialog').getByRole('status');
		await box.fill('LAZY   dog'); // six chapters of thirty paragraphs, one match in each
		await expect(status).toHaveText('180 results');

		await box.fill('Chapter 4, paragraph 27');
		await expect(status).toHaveText('1 result');
		await page.getByTestId('hit').click();
		await expect(where(page)).toContainText('Chapter 4');
		await expect(page.locator('.fb-search-hit')).not.toHaveCount(0);
		await expect(page.getByTestId('peek')).toBeVisible();

		await page.keyboard.press('/');
		await page.getByRole('searchbox').fill('zzzz-not-in-the-book');
		await expect(status).toHaveText('No results.');
		await page.keyboard.press('Escape');
		await expect(page.getByRole('dialog')).toBeHidden();
	});

	test('a scanned PDF says why it cannot be searched', async () => {
		await openBook(page, 'scan');
		await page.getByRole('button', { name: 'Search', exact: true }).click();
		await expect(page.getByRole('dialog')).toContainText('can’t be searched');
		await expect(page.getByRole('searchbox')).toHaveCount(0);
	});

	// ---- reading time and stats ------------------------------------------------------

	test('time spent reading is counted and shows up on the stats page', async () => {
		const stats = async () => (await page.request.get('/api/stats')).json();
		await arrange('p3@0.000', 6.7, 'in-sync');
		const before = (await stats()).total_seconds as number;

		await openBook(page, 'Long Notes');
		await page.waitForTimeout(8500);
		// Leaving the reader saves the session.
		await page.getByRole('link', { name: 'Back to library' }).click();
		await expect.poll(async () => (await stats()).total_seconds - before).toBeGreaterThanOrEqual(5);
		const counted = (await stats()).total_seconds as number;

		// Time outside the reader is not reading time.
		await page.waitForTimeout(2500);
		expect((await stats()).total_seconds).toBe(counted);

		await page.getByRole('link', { name: 'Stats' }).click();
		await expect(page.getByRole('heading', { name: 'Continue reading' })).toBeVisible();
		await expect(page.getByRole('region', { name: 'Continue reading' }).getByRole('link', { name: /Long Notes/ })).toBeVisible();
		// The row scrolls inside itself and never widens the page.
		const spill = () => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
		expect(await spill()).toBe(0);
		await expect(page.getByTestId('finished')).toHaveText(/^\d+$/);
		await page.locator('.chart .col').last().hover();
		await expect(page.getByTestId('readout')).toContainText(':');
	});

	test('PDF: reading to the end marks the book finished', async () => {
		const stats = async () => (await page.request.get('/api/stats')).json();
		await arrange('p28@0.000', 90, 'in-sync');
		const before = (await stats()).finished as number;

		await openBook(page, 'Long Notes');
		await expect(where(page)).toHaveText('Page 28 / 30');
		await page.locator('.pdf-scroller').evaluate((el) => (el.scrollTop = el.scrollHeight));
		await expect(percent(page)).toHaveText('100%');
		await expect
			.poll(async () => (await savedProgress(page, 'Long Notes')).percent, { timeout: 8000 })
			.toBe(100);

		const after = await stats();
		expect(after.finished).toBe(before + 1);
		expect(after.continue_reading.map((b: { title: string }) => b.title)).not.toContain('Long Notes');
	});

	test('opening a book for a moment is not a reading session', async () => {
		let created = 0;
		const count = (r: { method(): string; url(): string }) => {
			if (r.method() === 'POST' && r.url().endsWith('/sessions')) created++;
		};
		page.on('request', count);
		await openBook(page, 'Long Notes');
		await page.waitForTimeout(1500);
		await page.getByRole('link', { name: 'Back to library' }).click();
		await expect(page).toHaveURL(/\/library$/);
		await page.waitForTimeout(500);
		page.off('request', count);
		expect(created).toBe(0);
	});

	// ---- phones ----------------------------------------------------------------------

	// No page-change animation: while one runs, a tap lands on it instead of on the book.
	const PHONE = { viewport: { width: 390, height: 780 }, hasTouch: true, isMobile: true, reducedMotion: 'reduce' } as const;

	test('on a phone: tap zones turn pages, the centre hides the toolbars, no sideways scroll', async ({ browser }) => {
		const m = await signIn(browser, PHONE);
		watchCsp(m.page, csp);
		await openBook(m.page, 'Topology Notes');
		const frame = m.page.frameLocator('iframe');
		await expect(frame.locator('h1')).toBeVisible();
		await expect(m.page.locator('.edge.next')).toBeHidden(); // desktop arrows are not shown on touch

		const start = await locator(m.page);
		await m.page.touchscreen.tap(360, 400); // right edge
		await expect(where(m.page)).not.toHaveAttribute('data-locator', start);
		await m.page.touchscreen.tap(30, 400); // left edge
		await expect(where(m.page)).toHaveAttribute('data-locator', start); // back where we began

		const cdp = await m.ctx.newCDPSession(m.page);
		const swipe = async (from: number, to: number) => {
			const at = (x: number) => [{ x, y: 400 }];
			await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(from) });
			await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at((from + to) / 2) });
			await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at(to) });
			await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
		};
		await swipe(300, 90); // leftwards: next page
		await expect(where(m.page)).not.toHaveAttribute('data-locator', start);
		await swipe(90, 300); // rightwards: previous page
		await expect(where(m.page)).toHaveAttribute('data-locator', start);

		await m.page.touchscreen.tap(195, 400); // centre
		await expect(m.page.locator('.bar.top')).toHaveClass(/hidden/);
		await m.page.touchscreen.tap(195, 400);
		await expect(m.page.locator('.bar.top')).not.toHaveClass(/hidden/);

		const overflow = await m.page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
		expect(overflow).toBeLessThanOrEqual(0);

		// The sheet rises from the bottom and fits the screen.
		await m.page.getByRole('button', { name: 'Contents' }).click();
		// Measure where the sheet comes to rest, not partway through its slide-in.
		await m.page.getByRole('dialog').evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
		const box = (await m.page.getByRole('dialog').boundingBox())!;
		expect(box.width).toBeLessThanOrEqual(390);
		expect(box.y + box.height).toBeCloseTo(780, -1);
		await m.ctx.close();
	});

	/** Safari never calls a listener added inside a sandboxed frame. Makes this browser do the same. */
	function deafFrames() {
		const real = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, 'contentDocument')!.get!;
		const view = Object.getOwnPropertyDescriptor(HTMLIFrameElement.prototype, 'contentWindow')!.get!;
		const deafen = (frame: HTMLIFrameElement) => {
			const w = view.call(frame);
			if (w && frame.hasAttribute('sandbox')) w.EventTarget.prototype.addEventListener = () => {};
			return w;
		};
		Object.defineProperty(HTMLIFrameElement.prototype, 'contentWindow', {
			get() {
				return deafen(this);
			}
		});
		Object.defineProperty(HTMLIFrameElement.prototype, 'contentDocument', {
			get() {
				deafen(this);
				return real.call(this);
			}
		});
	}

	test('EPUB, as in Safari on a phone: taps and swipes turn pages, links work, holding selects', async ({ browser }) => {
		const m = await signIn(browser, PHONE);
		watchCsp(m.page, csp);
		await m.page.addInitScript(deafFrames);
		await openBook(m.page, 'Topology Notes');
		await expect(m.page.frameLocator('iframe').locator('h1')).toBeVisible();
		await expect(m.page.getByTestId('shield')).toBeAttached();
		await m.page.keyboard.press('t');
		await m.page.getByRole('button', { name: 'Chapter 1' }).click();
		await expect(where(m.page)).toHaveText('Chapter 1');

		const start = await locator(m.page);
		await m.page.touchscreen.tap(360, 400);
		await expect(where(m.page)).not.toHaveAttribute('data-locator', start);
		await m.page.touchscreen.tap(30, 400);
		await expect(where(m.page)).toHaveAttribute('data-locator', start);

		const cdp = await m.ctx.newCDPSession(m.page);
		const touch = (type: string, x?: number, y = 400) =>
			cdp.send('Input.dispatchTouchEvent', { type, touchPoints: x === undefined ? [] : [{ x, y }] } as never);
		await touch('touchStart', 300);
		await touch('touchMove', 200);
		await touch('touchMove', 90);
		await touch('touchEnd');
		await expect(where(m.page)).not.toHaveAttribute('data-locator', start);
		await touch('touchStart', 90);
		await touch('touchMove', 200);
		await touch('touchMove', 300);
		await touch('touchEnd');
		await expect(where(m.page)).toHaveAttribute('data-locator', start);

		await m.page.touchscreen.tap(195, 400);
		await expect(m.page.locator('.bar.top')).toHaveClass(/hidden/);
		await m.page.touchscreen.tap(195, 400);
		await expect(m.page.locator('.bar.top')).not.toHaveClass(/hidden/);

		// Two quick taps are two page turns, not a double click on a word.
		const bar = m.page.getByRole('toolbar', { name: 'Highlight selected text' });
		await m.page.touchscreen.tap(360, 400);
		await m.page.touchscreen.tap(360, 400);
		await m.page.waitForTimeout(500);
		await expect(bar).toBeHidden();
		await m.page.touchscreen.tap(30, 400);
		await expect(where(m.page)).not.toHaveAttribute('data-locator', start);
		await m.page.touchscreen.tap(30, 400);
		await expect(where(m.page)).toHaveAttribute('data-locator', start);

		// Holding a word selects it, and a tap elsewhere only puts the selection away.
		const heading = (await m.page.frameLocator('iframe').locator('h1').boundingBox())!;
		const [x, y] = [heading.x + 15, heading.y + heading.height / 2];
		await touch('touchStart', x, y);
		await m.page.waitForTimeout(700);
		await touch('touchEnd');
		await expect(bar).toBeVisible();
		await m.page.touchscreen.tap(360, 500);
		await expect(bar).toBeHidden();
		await expect(where(m.page)).toHaveAttribute('data-locator', start);

		// A link does what epub.js set it to do.
		await m.page.locator('iframe').evaluate((frame: HTMLIFrameElement) => {
			const h1 = frame.contentDocument!.querySelector('h1')!;
			h1.innerHTML = `<a href="c3.xhtml">${h1.textContent}</a>`;
			h1.querySelector('a')!.onclick = () => (document.title = 'followed') as never;
		});
		await m.page.touchscreen.tap(x, y);
		await expect(m.page).toHaveTitle('followed');
		// Any other link's handler could only be the book's own.
		await m.page.locator('iframe').evaluate((frame: HTMLIFrameElement) => {
			const a = frame.contentDocument!.querySelector('h1 a')! as HTMLAnchorElement;
			a.setAttribute('href', 'https://example.com/');
			a.onclick = () => (document.title = 'pwned') as never;
		});
		await m.page.touchscreen.tap(x, y);
		await m.page.waitForTimeout(300);
		await expect(m.page).toHaveTitle('followed');
		await m.ctx.close();
	});

	test('EPUB, as in Safari on a computer: dragging selects, copies and highlights; keys still work', async ({ browser }) => {
		const m = await signIn(browser);
		watchCsp(m.page, csp);
		await m.page.addInitScript(deafFrames);
		await openBook(m.page, 'Topology Notes');
		await m.page.keyboard.press('t');
		await m.page.getByRole('button', { name: 'Chapter 4' }).click();
		const h1 = m.page.frameLocator('iframe').locator('h1', { hasText: 'Chapter 4' });
		await expect(h1).toBeVisible();
		const box = (await h1.boundingBox())!;
		const y = box.y + box.height / 2;
		await m.page.mouse.move(box.x + 1, y);
		await m.page.mouse.down();
		await m.page.mouse.move(box.x + 40, y);
		await m.page.mouse.move(box.x + box.width - 2, y);
		await m.page.mouse.up();
		const bar = m.page.getByRole('toolbar', { name: 'Highlight selected text' });
		await expect(bar).toBeVisible();
		const copied = await m.page.evaluate(() => {
			const e = new ClipboardEvent('copy', { clipboardData: new DataTransfer(), cancelable: true });
			document.dispatchEvent(e);
			return e.clipboardData!.getData('text/plain');
		});
		expect(copied).toContain('Chapter 4');
		await bar.getByRole('button', { name: 'Highlight green' }).click();
		await expect(m.page.locator('.fb-highlight')).not.toHaveCount(0);

		const here = await locator(m.page);
		await m.page.keyboard.press('ArrowRight');
		await expect(where(m.page)).not.toHaveAttribute('data-locator', here);
		await m.page.keyboard.press('m');
		const mark = m.page.getByTestId('mark').filter({ hasText: 'Highlight' });
		await mark.getByRole('button', { name: 'Delete' }).click();
		await expect(mark).toHaveCount(0);
		await m.ctx.close();
	});

	test('PDF: pages show in a browser without the newest JavaScript', async ({ browser }) => {
		const m = await signIn(browser);
		const older = `for (const type of [Map, WeakMap]) {
			delete type.prototype.getOrInsert;
			delete type.prototype.getOrInsertComputed;
		}
		delete Math.sumPrecise;`;
		await m.page.addInitScript(older);
		let workers = 0;
		await m.ctx.route(/pdf\.worker.*\.mjs/, async (route) => {
			workers++;
			const response = await route.fetch();
			await route.fulfill({ response, body: `${older}\n${await response.text()}` });
		});
		await openBook(m.page, 'Long Notes');
		await expect(m.page.locator('.pdf-page canvas').first()).toBeVisible();
		await expect(m.page.locator('.textLayer').first()).toContainText(/Page \d+ of 30/);
		expect(workers).toBeGreaterThan(0);
		await m.ctx.close();
	});

	test('on a phone: the library and stats pages fit the screen', async ({ browser }) => {
		const m = await signIn(browser, { viewport: { width: 360, height: 700 }, hasTouch: true });
		for (const path of ['/library', '/stats']) {
			await m.page.goto(path);
			await expect(m.page.getByRole('link', { name: 'Stats' })).toBeVisible();
			await expect(m.page.locator('main h1')).toBeVisible();
			const width = await m.page.evaluate(() => document.documentElement.scrollWidth);
			expect(width, path).toBeLessThanOrEqual(360);
		}
		await m.ctx.close();
	});

	test('on a phone: tapping a PDF hides and shows the toolbars; pinching zooms it', async ({ browser }) => {
		const m = await signIn(browser, PHONE);
		await openBook(m.page, 'Long Notes');
		await expect(m.page.locator('.pdf-page canvas').first()).toBeVisible();
		const w0 = (await m.page.locator('.pdf-page').first().boundingBox())!.width;

		await m.page.touchscreen.tap(195, 400);
		await expect(m.page.locator('.bar.top')).toHaveClass(/hidden/);
		await m.page.touchscreen.tap(195, 400);
		await expect(m.page.locator('.bar.top')).not.toHaveClass(/hidden/);

		const cdp = await m.ctx.newCDPSession(m.page);
		const pts = (d: number) => [
			{ x: 195 - d, y: 390, id: 1 },
			{ x: 195 + d, y: 390, id: 2 }
		];
		await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: pts(40) });
		for (const d of [60, 80, 100, 120]) {
			await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: pts(d) });
		}
		await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });

		await expect(async () => {
			const w = (await m.page.locator('.pdf-page').first().boundingBox())!.width;
			expect(w).toBeGreaterThan(w0 * 1.8);
		}).toPass();
		await expect(m.page.locator('.bar.top')).not.toHaveClass(/hidden/); // a pinch is not a tap
		await m.ctx.close();
	});

	test('no Content-Security-Policy violations anywhere in the reader', () => {
		expect(csp).toEqual([]);
	});
});
