import { execSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';

const FIXTURES = path.resolve('e2e/.fixtures');
const ORIGIN = 'http://localhost:5173';

test.beforeAll(() => {
	// Generated once per run (start-backend.sh clears the folder): the files must stay identical so
	// uploading them again is recognised as a duplicate.
	if (existsSync(path.join(FIXTURES, 'long.pdf'))) return;
	execSync(`uv run python -W ignore scripts/make_samples.py ${FIXTURES}`, {
		cwd: path.resolve('../backend'),
		stdio: 'inherit'
	});
});

async function devLogin(page: Page, sub: string, email?: string, invite?: string) {
	await page.goto(invite ? `/invite/${invite}` : '/login');
	await page.getByLabel('Identity').fill(sub);
	if (email) await page.getByLabel('Verified email (optional)').fill(email);
	await page.getByRole('button', { name: 'Sign in' }).click();
}

async function newMember(browser: Browser, invite: string, sub: string) {
	const ctx = await browser.newContext({ baseURL: ORIGIN });
	const page = await ctx.newPage();
	await devLogin(page, sub, `${sub}@example.com`, invite);
	await expect(page).toHaveURL(/\/library$/);
	return { ctx, page };
}

test.describe.serial('phase 3 frontend', () => {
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
		await devLogin(adminPage, 'admin', 'admin@example.com');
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
		const { token } = await res.json();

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
