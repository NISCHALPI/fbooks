import { execSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';

const ORIGIN = 'http://localhost:5173';
const headers = { Origin: ORIGIN };
const FIXTURES = path.resolve('e2e/.fixtures');

test.beforeAll(() => {
	if (existsSync(path.join(FIXTURES, 'long.pdf'))) return;
	execSync(`uv run python -W ignore scripts/make_samples.py ${FIXTURES}`, {
		cwd: path.resolve('../backend'),
		stdio: 'inherit'
	});
});

async function signIn(browser: Browser, sub: string, email: string, invite?: string) {
	const ctx = await browser.newContext({ baseURL: ORIGIN });
	const page = await ctx.newPage();
	const res = await page.request.post('/api/auth/dev-login', {
		headers,
		data: { sub, email, name: sub, invite }
	});
	expect(res.status()).toBe(200);
	await page.goto('/library');
	return { ctx, page };
}

test.describe.serial('admin and sharing', () => {
	const csp: string[] = [];
	let admin: Page;

	test.beforeAll(async ({ browser }) => {
		({ page: admin } = await signIn(browser, 'admin', 'admin@example.com'));
		admin.on('console', (m) => {
			if (/content security policy/i.test(m.text())) csp.push(m.text());
		});
	});

	test.afterAll(async () => admin.context().close());

	test('an admin creates an invite link in the app and someone joins with it', async ({ browser }) => {
		await admin.getByRole('link', { name: 'Admin' }).click();
		await admin.getByRole('button', { name: 'Create invite link' }).click();
		const url = await admin.getByTestId('invite-link').innerText();
		const token = url.split('/invite/')[1];
		expect(token).toBeTruthy();

		const erin = await signIn(browser, 'erin', 'erin@example.com', token);
		await expect(erin.page.getByRole('link', { name: 'Library' })).toBeVisible();
		await expect(erin.page.getByRole('link', { name: 'Admin' })).toHaveCount(0);
		await erin.page.goto('/admin');
		await expect(erin.page.getByRole('heading', { name: 'Page not found' })).toBeVisible();
		await erin.ctx.close();

		await admin.reload();
		await expect(admin.getByTestId('invite').first()).toContainText('joined: erin');
	});

	test('an invite can be revoked', async () => {
		await admin.getByRole('button', { name: 'Create invite link' }).click();
		const row = admin.getByTestId('invite').first();
		await expect(row).toContainText('active');
		await row.getByRole('button', { name: 'Revoke' }).click();
		await admin.getByRole('dialog').getByRole('button', { name: 'Revoke invite' }).click();
		await expect(row).toContainText('revoked');
	});

	test('suspending a member signs them out at once', async ({ browser }) => {
		const erin = await signIn(browser, 'erin', 'erin@example.com');
		await admin.getByRole('link', { name: 'Members' }).click();
		const row = admin.getByTestId('member').filter({ hasText: 'erin@example.com' });
		await row.getByRole('button', { name: 'Suspend' }).click();
		await admin.getByRole('dialog').getByRole('button', { name: 'Suspend' }).click();
		await expect(row).toContainText('suspended');
		expect((await erin.page.request.get('/api/books')).status()).toBe(401);
		await row.getByRole('button', { name: 'Unsuspend' }).click();
		await expect(row).not.toContainText('suspended');
		await erin.ctx.close();
	});

	let bookUrl = '';

	/** Fills in the app's text dialog and presses its confirm button. */
	async function answer(p: Page, text: string, button: string) {
		const dialog = p.getByRole('dialog');
		await dialog.getByRole('textbox').fill(text);
		await dialog.getByRole('button', { name: button }).click();
	}

	async function addTag(name: string, parent?: string) {
		await admin.getByLabel('New tag name').fill(name);
		await admin.getByRole('button', { name: /^New tag goes under/ }).click();
		await admin.getByRole('option', { name: parent ?? 'Top level', exact: true }).click();
		await admin.getByRole('button', { name: 'Add tag' }).click();
		await expect(admin.getByTestId('tag-row').filter({ hasText: name })).toBeVisible();
	}

	test('an admin builds the catalog tag tree', async () => {
		await admin.goto('/admin?tab=tags');
		await addTag('Science');
		await addTag('Physics', 'Science');
		await addTag('History');

		const row = admin.getByTestId('tag-row').filter({ hasText: 'Physics' });
		await row.getByRole('button', { name: 'Edit' }).click();
		await admin.getByLabel(/Other names/).fill('natural philosophy');
		await admin.getByRole('button', { name: 'Save' }).click();
		await expect(row).toContainText('natural philosophy');
	});

	test('a member submits a book and an admin approves it', async ({ browser }) => {
		const erin = await signIn(browser, 'erin', 'erin@example.com');
		const p = erin.page;
		await p.goto('/upload');
		await p.locator('input[type=file]').setInputFiles(path.join(FIXTURES, 'analysis.pdf'));
		await expect(p.getByRole('link', { name: 'Open' })).toBeVisible();
		await p.goto('/library');
		await p.getByRole('link', { name: 'Details' }).click();
		await expect(p).toHaveURL(/\/book\//);
		bookUrl = new URL(p.url()).pathname;

		const submit = p.getByRole('button', { name: 'Submit to catalog' });
		await expect(submit).toBeDisabled();
		await p.getByTestId('sharing').getByLabel('Add a tag').fill('natural phil');
		await p.getByRole('button', { name: 'Science › Physics' }).click();
		await submit.click();
		await expect(p.getByText('Waiting for an admin to review it')).toBeVisible();

		await admin.goto('/admin?tab=review');
		const item = admin.getByTestId('review');
		await expect(item).toContainText('from erin');
		await item.getByRole('button', { name: 'Approve' }).click();
		await expect(admin.getByText('Nothing is waiting for review.')).toBeVisible();

		await p.reload();
		await expect(p.getByText('This book is in the catalog.')).toBeVisible();
		await erin.ctx.close();
	});

	test('another member finds it by parent tag and by search, adds it and tags it', async ({ browser }) => {
		const invite = await admin.request.post('/api/admin/invites', { data: {}, headers });
		const frank = await signIn(browser, 'frank', 'frank@example.com', (await invite.json()).token);
		const p = frank.page;
		await expect(p.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();

		await p.getByRole('link', { name: 'Catalog' }).click();
		await expect(p.getByTestId('catalog-book')).toHaveCount(1);
		await p.getByText('Browse by tag').click();
		const tree = p.getByTestId('tag-tree');
		await tree.getByRole('link', { name: /History/ }).click();
		await expect(p).toHaveURL(/tag=history/);
		await expect(p.getByText('No books match.')).toBeVisible();
		await p.getByRole('link', { name: /History.*remove filter/ }).click();
		await tree.getByRole('link', { name: /Science/ }).click();
		await expect(p).toHaveURL(/tag=science/);
		await expect(p.getByTestId('catalog-book')).toHaveCount(1);

		// The link is shareable: a fresh load of a nested filter shows the same thing.
		await p.goto('/catalog?tag=science/physics');
		await expect(p.getByRole('link', { name: /Science › Physics.*remove filter/ })).toBeVisible();
		await expect(p.getByTestId('catalog-book')).toHaveCount(1);

		await p.goto('/catalog');
		const search = p.getByLabel('Search the catalog');
		await search.fill('zzzznotabook');
		await expect(p.getByText('No books match.')).toBeVisible();
		await search.fill('natural philosophy');
		await expect(p.getByTestId('catalog-book')).toHaveCount(1);

		// A click opens the quick preview; its link leads on to the full details page.
		await p.getByTestId('catalog-book').click();
		await p.getByRole('dialog').getByRole('link', { name: 'Open details' }).click();
		await p.getByRole('button', { name: 'Add to my library' }).click();
		const mine = p.getByTestId('my-tags');
		await mine.getByLabel('Add a tag').fill('Summer');
		await mine.getByRole('button', { name: 'Create “Summer”' }).click();
		await expect(mine.getByRole('button', { name: 'Remove Summer' })).toBeVisible();

		await p.goto('/library?tag=summer');
		await expect(p.getByRole('link', { name: 'Details' })).toHaveCount(1);

		// erin and the admin never see frank's tag.
		const seen = await admin.request.get('/api/tags?scope=personal');
		expect(await seen.text()).not.toContain('Summer');
		await frank.ctx.close();
	});

	test('unpublishing leaves the book with members who added it', async ({ browser }) => {
		const erin = await signIn(browser, 'erin', 'erin@example.com');
		await erin.page.goto(bookUrl);
		await erin.page.getByRole('button', { name: 'Remove from the catalog' }).click();
		await erin.page.getByRole('dialog').getByRole('button', { name: 'Remove from catalog' }).click();
		await expect(erin.page.getByRole('button', { name: 'Submit to catalog' })).toBeVisible();
		await erin.ctx.close();

		const frank = await signIn(browser, 'frank', 'frank@example.com');
		await expect(frank.page.getByRole('link', { name: 'Details' })).toHaveCount(1);
		await frank.page.goto('/catalog');
		await expect(frank.page.getByText('The catalog is empty.')).toBeVisible();
		await frank.ctx.close();
	});

	test('a rejection shows the owner the reason', async ({ browser }) => {
		const erin = await signIn(browser, 'erin', 'erin@example.com');
		const p = erin.page;
		await p.goto(bookUrl);
		const submit = p.getByRole('button', { name: 'Submit to catalog' });
		await expect(submit).toBeEnabled();
		await submit.click();
		await expect(p.getByText('Waiting for an admin to review it')).toBeVisible();

		await admin.goto('/admin?tab=review');
		await admin.getByTestId('review').getByRole('button', { name: 'Reject' }).click();
		await answer(admin, 'Please add the author', 'Reject');
		await expect(admin.getByText('Nothing is waiting for review.')).toBeVisible();

		await p.reload();
		await expect(p.getByText('Not accepted: Please add the author')).toBeVisible();
		await p.getByRole('button', { name: 'Submit to catalog' }).click();
		await expect(p.getByText('Waiting for an admin to review it')).toBeVisible();
		await admin.reload();
		await admin.getByTestId('review').getByRole('button', { name: 'Approve' }).click();
		await expect(admin.getByText('Nothing is waiting for review.')).toBeVisible();
		await erin.ctx.close();
	});

	test('a report leads to a takedown that removes the book from other libraries', async ({ browser }) => {
		const frank = await signIn(browser, 'frank', 'frank@example.com');
		await frank.page.goto(bookUrl);
		await frank.page.getByRole('button', { name: 'Report' }).click();
		await answer(frank.page, 'This is not ours to share', 'Send report');
		await expect(frank.page.getByText('An admin will take a look.')).toBeVisible();

		await admin.goto('/admin?tab=reports');
		const report = admin.getByTestId('report');
		await expect(report).toContainText('This is not ours to share');
		await report.getByRole('button', { name: 'Take down' }).click();
		await answer(admin, 'Copyright', 'Take down');
		await expect(admin.getByText('No open reports.')).toBeVisible();

		await frank.page.goto('/library');
		await expect(frank.page.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();
		await frank.page.goto(bookUrl);
		await expect(frank.page.getByRole('heading', { name: 'Book not found' })).toBeVisible();
		await frank.ctx.close();

		const erin = await signIn(browser, 'erin', 'erin@example.com');
		await erin.page.goto(bookUrl);
		await expect(erin.page.getByText('An admin took this book down: Copyright')).toBeVisible();
		await expect(erin.page.getByRole('button', { name: 'Submit to catalog' })).toHaveCount(0);
		await erin.ctx.close();
	});

	test('the new pages fit a phone screen', async () => {
		await admin.setViewportSize({ width: 360, height: 740 });
		for (const path of ['/catalog', '/library', '/library/tags', '/admin', '/admin?tab=tags']) {
			await admin.goto(path);
			await expect(admin.getByRole('navigation', { name: 'Main' })).toBeVisible();
			const overflow = await admin.evaluate(
				() => document.documentElement.scrollWidth - document.documentElement.clientWidth
			);
			expect(overflow, path).toBeLessThanOrEqual(0);
		}
	});

	test('no Content-Security-Policy violations', () => {
		expect(csp).toEqual([]);
	});
});
