import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { agreeToTerms, fillSignIn, signInAsOwner } from './helpers';

const FIXTURES = path.resolve('e2e/samples');
const ORIGIN = 'http://localhost:5173';

async function devLogin(page: Page, sub: string, email: string, invite?: string) {
	await page.goto(invite ? `/invite/${invite}` : '/login');
	await fillSignIn(page, sub, email);
}

async function newMember(browser: Browser, invite: string, sub: string) {
	const ctx = await browser.newContext({ baseURL: ORIGIN });
	const page = await ctx.newPage();
	await devLogin(page, sub, `${sub}@example.com`, invite);
	await agreeToTerms(page);
	return { ctx, page };
}

test.describe.serial('library', () => {
	let adminPage: Page;
	let cspViolations: string[] = [];

	test.beforeAll(async ({ browser }) => {
		const ctx = await browser.newContext({ baseURL: ORIGIN });
		adminPage = await ctx.newPage();
		adminPage.on('console', (m) => {
			if (/content security policy/i.test(m.text())) cspViolations.push(m.text());
		});
	});

	test('signed-out visitors are sent to the invite-only login page', async () => {
		await adminPage.goto('/library');
		await expect(adminPage).toHaveURL(/\/login$/);
		await expect(adminPage.getByRole('heading', { name: 'Welcome to fbooks' })).toBeVisible();
		await expect(adminPage.getByText('Membership is by invitation')).toBeVisible();
	});

	test('an uninvited stranger cannot create an account', async ({ browser }) => {
		const ctx = await browser.newContext({ baseURL: ORIGIN });
		const page = await ctx.newPage();
		await devLogin(page, 'stranger', 'stranger@example.com');
		await expect(page.getByRole('alert')).toContainText('invite-only');
		await expect(page).toHaveURL(/\/login$/);
		await ctx.close();
	});

	test('an admin email signs in without an invite and sees an empty library', async () => {
		await signInAsOwner(adminPage);
		await expect(adminPage).toHaveURL(/\/library$/);
		await expect(adminPage.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();
	});

	test('uploads a PDF and shows it with its real title, author and cover', async () => {
		await adminPage.goto('/upload');
		await adminPage.locator('input[type=file]').setInputFiles(path.join(FIXTURES, 'analysis.pdf'));
		await expect(adminPage.getByText('Added')).toBeVisible();

		await adminPage.getByRole('link', { name: 'Go to library' }).click();
		await expect(adminPage.getByText('Real Analysis')).toBeVisible();
		await expect(adminPage.getByText('W. Rudin')).toBeVisible();
		const cover = adminPage.locator('img[src*="/cover"]').first();
		await expect.poll(() => cover.evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth)).toBeGreaterThan(0);
	});

	test('uploads several files at once, flags scanned PDFs, rejects bad ones clearly', async () => {
		await adminPage.goto('/upload');
		await adminPage.locator('input[type=file]').setInputFiles([
			{ name: 'scan.pdf', mimeType: 'application/pdf', buffer: readFileSync(path.join(FIXTURES, 'scan.pdf')) },
			{ name: 'functional.epub', mimeType: 'application/epub+zip', buffer: readFileSync(path.join(FIXTURES, 'functional.epub')) },
			{ name: 'fake.pdf', mimeType: 'application/pdf', buffer: Buffer.from('MZ definitely not a pdf') },
			{ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') }
		]);
		await expect(adminPage.getByText('Added')).toHaveCount(2);
		await expect(adminPage.getByText('Not a PDF or EPUB file.')).toBeVisible();
		await expect(adminPage.getByText('Only PDF and EPUB files are supported.')).toBeVisible();

		await adminPage.getByRole('link', { name: 'Go to library' }).click();
		await expect(adminPage.getByText('Functional Analysis')).toBeVisible();
		await expect(adminPage.getByText(/scanned/)).toBeVisible();
		await expect(adminPage.getByText('3 books')).toBeVisible();
	});

	test('re-uploading the same book is reported as a duplicate', async () => {
		await adminPage.goto('/upload');
		await adminPage.locator('input[type=file]').setInputFiles(path.join(FIXTURES, 'analysis.pdf'));
		await expect(adminPage.getByText('Already in your library.')).toBeVisible();
	});

	test('invite flow: one link, one account; link is dead afterwards', async ({ browser }) => {
		const res = await adminPage.request.post('/api/admin/invites', {
			data: {},
			headers: { Origin: ORIGIN }
		});
		expect(res.status()).toBe(201);
		const token = ((await res.json()) as { url: string }).url.split('/invite/')[1];

		const carol = await newMember(browser, token, 'carol');
		// carol must not see the admin's private books
		await expect(carol.page.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();
		await expect(carol.page.getByText('Real Analysis')).toHaveCount(0);

		const adminBooks = await (await adminPage.request.get('/api/books')).json();
		const bookId = adminBooks.items[0].id;
		for (const suffix of ['', '/file', '/cover']) {
			const r = await carol.page.request.get(`/api/books/${bookId}${suffix}`);
			expect(r.status(), suffix).toBe(404);
		}
		await carol.ctx.close();

		const ctx = await browser.newContext({ baseURL: ORIGIN });
		const page = await ctx.newPage();
		await page.goto(`/invite/${token}`);
		await expect(page.getByRole('heading', { name: "This invite can't be used" })).toBeVisible();
		await ctx.close();
	});

	const openDetails = async (title: string) => {
		const books = await (await adminPage.request.get('/api/books')).json();
		const id = books.items.find((b: { title: string }) => b.title === title).id;
		await adminPage.goto(`/book/${id}`);
		await expect(adminPage.getByRole('heading', { name: title })).toBeVisible();
		return id as string;
	};

	test('details can be edited and the file downloaded', async () => {
		await openDetails('Real Analysis');
		await adminPage.getByRole('button', { name: 'Edit details' }).click();
		const form = adminPage.getByRole('form', { name: 'Edit details' });
		await form.getByLabel('Title').fill('Principles of Analysis');
		await form.getByLabel('Year').fill('1976');
		await form.getByLabel('Publisher').fill('McGraw-Hill');
		await form.getByRole('button', { name: 'Save' }).click();
		await expect(adminPage.getByRole('heading', { name: 'Principles of Analysis' })).toBeVisible();
		await expect(adminPage.getByText('McGraw-Hill')).toBeVisible();

		const download = adminPage.waitForEvent('download');
		await adminPage.getByRole('link', { name: 'Download' }).click();
		expect((await download).suggestedFilename()).toBe('Principles of Analysis.pdf');
	});

	test('personal tags filter the library', async () => {
		await openDetails('Principles of Analysis');
		const tags = adminPage.getByTestId('my-tags');
		await expect(tags).toBeVisible();
		await adminPage.goto('/library/tags');
		await adminPage.getByLabel('New tag name').fill('Favourites');
		await adminPage.getByRole('button', { name: 'Add tag' }).click();
		await expect(adminPage.getByTestId('tag-row')).toContainText('Favourites');
		const id = await openDetails('Principles of Analysis');
		const list = await (await adminPage.request.get('/api/tags?scope=personal')).json();
		const res = await adminPage.request.put(`/api/books/${id}/personal-tags`, {
			data: { tag_ids: [list[0].id] },
			headers: { Origin: ORIGIN }
		});
		expect(res.status()).toBe(204);
		await adminPage.goto('/library?tag=favourites');
		await expect(adminPage.getByText('1 match')).toBeVisible();
		await expect(adminPage.getByText('Principles of Analysis')).toBeVisible();
	});

	test('books are given a type, and the library and its links filter by it', async () => {
		const types = adminPage.getByRole('navigation', { name: 'Type' });
		const pick = async (name: string | RegExp, type: string) => {
			await adminPage.getByRole('button', { name }).click();
			await adminPage.getByRole('option', { name: type }).click();
		};
		// On the book's own page.
		const id = await openDetails('Principles of Analysis');
		await pick(/^Type:/, 'Textbook');
		await expect(adminPage.getByRole('button', { name: 'Type: Textbook' })).toBeVisible();

		// In the list, where the counts follow.
		await adminPage.goto('/library');
		await expect(types.getByRole('link', { name: 'Textbooks 1' })).toBeVisible();
		await expect(types.getByRole('link', { name: 'No type 2' })).toBeVisible();
		await adminPage.getByRole('button', { name: 'List view' }).click();
		// Under "No type", a book leaves the list once it has one.
		await types.getByRole('link', { name: 'No type 2' }).click();
		await expect(adminPage.getByRole('link', { name: 'Details', exact: true })).toHaveCount(2);
		await pick(/^Type of Functional Analysis/, 'Lecture notes');
		await expect(types.getByRole('link', { name: 'No type 1' })).toBeVisible();
		await expect(adminPage.getByRole('link', { name: 'Details', exact: true })).toHaveCount(1);
		await adminPage.getByRole('button', { name: 'Grid view' }).click();

		await types.getByRole('link', { name: 'Textbooks 1' }).click();
		await expect(adminPage).toHaveURL(/type=textbook/);
		await expect(adminPage.getByTestId('library-book')).toHaveCount(1);
		await expect(adminPage.getByTestId('library-book')).toContainText('Principles of Analysis');
		// The type stays while searching, and a type without books says so.
		await adminPage.getByLabel('Search your library').fill('functional');
		await expect(adminPage).toHaveURL(/type=textbook/);
		await expect(adminPage.getByText('No books match')).toBeVisible();
		await adminPage.goto('/library?type=thesis');
		await expect(adminPage.getByText(/haven’t marked a book as this type/)).toBeVisible();

		// The form with every detail keeps the type, and can clear it.
		await adminPage.goto(`/book/${id}`);
		await adminPage.getByRole('button', { name: 'Edit details' }).click();
		const form = adminPage.getByRole('form', { name: 'Edit details' });
		await form.getByRole('button', { name: 'Save' }).click();
		await expect(adminPage.getByRole('button', { name: 'Type: Textbook' })).toBeVisible();
		await adminPage.getByRole('button', { name: 'Edit details' }).click();
		await form.getByRole('button', { name: /^Type:/ }).click();
		await form.getByRole('option', { name: 'No type' }).click();
		await form.getByRole('button', { name: 'Save' }).click();
		await expect(adminPage.getByRole('button', { name: 'Type: Set a type' })).toBeVisible();
	});

	test('the admin page shows usage and disk space, and limits can be set', async () => {
		await adminPage.goto('/admin?tab=members');
		await expect(adminPage.getByTestId('server-storage')).toContainText('free of');
		const carol = adminPage.getByTestId('member').filter({ hasText: 'carol' });
		await expect(carol.getByTestId('usage')).toContainText('0 B of 2.0 GB used');
		await carol.getByRole('button', { name: 'Set limit' }).click();
		const dialog = adminPage.getByRole('dialog');
		await dialog.getByLabel('Limit in GB').fill('0.5');
		await dialog.getByRole('button', { name: 'Save' }).click();
		await expect(carol.getByTestId('usage')).toContainText('of 512 MB used (own limit)');
		await carol.getByRole('button', { name: 'Use default' }).click();
		await expect(carol.getByTestId('usage')).toContainText('of 2.0 GB used');
	});

	test('a file that would not fit is turned down before it is sent', async () => {
		const me = await (await adminPage.request.get('/api/auth/me')).json();
		const setOwnLimit = async (bytes: number | null) => {
			const res = await adminPage.request.put(`/api/admin/members/${me.id}/upload-limit`, {
				data: { limit_bytes: bytes },
				headers: { Origin: ORIGIN }
			});
			expect(res.status()).toBe(204);
		};
		await setOwnLimit(1024 * 1024);
		let sent = 0;
		const count = (r: { method(): string; url(): string }) => {
			if (r.method() === 'POST' && r.url().includes('/api/books?')) sent++;
		};
		adminPage.on('request', count);
		await adminPage.goto('/upload');
		await adminPage.locator('input[type=file]').setInputFiles({
			name: 'big.pdf',
			mimeType: 'application/pdf',
			buffer: Buffer.alloc(3 * 1024 * 1024, '%PDF-1.4 ')
		});
		const full = adminPage.getByText('Your storage limit is full.');
		await expect(full).toBeVisible();
		await adminPage.getByRole('button', { name: 'Retry' }).click();
		await expect(full).toBeVisible();
		expect(sent).toBe(0);
		adminPage.off('request', count);
		await setOwnLimit(null);
	});

	test('a server that is out of space says so, and admins see why', async () => {
		await adminPage.route('**/api/books?*', (route) =>
			route.fulfill({ status: 507, json: { code: 'server_full' } })
		);
		await adminPage.goto('/upload');
		await adminPage.locator('input[type=file]').setInputFiles({
			name: 'fine.pdf',
			mimeType: 'application/pdf',
			buffer: Buffer.from('%PDF-1.4 ')
		});
		await expect(adminPage.getByText('The server is out of space.')).toBeVisible();
		await adminPage.unroute('**/api/books?*');

		const paused = adminPage.getByText('uploads are paused');
		await adminPage.goto('/admin?tab=members');
		await expect(adminPage.getByTestId('server-storage')).toBeVisible();
		await expect(paused).toBeHidden();
		await adminPage.route('**/api/admin/storage', async (route) => {
			const response = await route.fetch();
			await route.fulfill({ response, json: { ...(await response.json()), disk_free_bytes: 1024 ** 3 } });
		});
		await adminPage.reload();
		await expect(paused).toBeVisible();
		await expect(adminPage.getByTestId('server-storage')).toContainText('until 2.0 GB is free');
		await adminPage.unroute('**/api/admin/storage');
	});

	test('notes outlive a deleted book and can be exported', async () => {
		const id = await openDetails('Principles of Analysis');
		const made = await adminPage.request.post(`/api/books/${id}/annotations`, {
			data: { kind: 'note', locator: 'p1@0.000', percent: 1, label: 'Page 1', note: 'remember this' },
			headers: { Origin: ORIGIN }
		});
		expect(made.status()).toBe(201);
		await adminPage.getByRole('button', { name: 'Delete book' }).click();
		await adminPage.getByRole('dialog').getByRole('button', { name: 'Delete book' }).click();
		await expect(adminPage).toHaveURL(/\/library$/);

		await adminPage.getByRole('link', { name: 'Notes from books you can no longer open' }).click();
		await expect(adminPage.getByTestId('kept-note')).toContainText('remember this');
		const download = adminPage.waitForEvent('download');
		await adminPage.getByRole('button', { name: 'Export' }).click();
		const file = await (await download).path();
		expect(readFileSync(file, 'utf8')).toContain('# Principles of Analysis');
	});

	test('sign out returns to the login page and protects the app again', async () => {
		// Sign out lives in the account menu (the sidebar's, at desktop width).
		await adminPage.getByRole('button', { name: /^Account menu/ }).first().click();
		await adminPage.getByRole('menuitem', { name: 'Sign out' }).click();
		await expect(adminPage).toHaveURL(/\/login$/);
		await adminPage.goto('/library');
		await expect(adminPage).toHaveURL(/\/login$/);
	});

	test('no Content-Security-Policy violations were reported', () => {
		expect(cspViolations).toEqual([]);
	});
});
