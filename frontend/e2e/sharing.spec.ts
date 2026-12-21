import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { agreeToTerms, fillSignIn, signInAsOwner } from './helpers';

const ORIGIN = 'http://localhost:5173';
const headers = { Origin: ORIGIN };
const BOOK = path.resolve('e2e/samples/analysis.pdf');

test.describe.serial('the shared catalog', () => {
	const csp: string[] = [];
	let admin: Page;

	function watch(page: Page) {
		page.on('console', (m) => {
			if (/content security policy/i.test(m.text())) csp.push(m.text());
		});
	}

	/** A member in a browser of their own: invited the first time, signed in again after that. */
	async function member(browser: Browser, name: string) {
		const ctx = await browser.newContext({ baseURL: ORIGIN });
		const page = await ctx.newPage();
		watch(page);
		const invite = await admin.request.post('/api/admin/invites', { data: {}, headers });
		const token = ((await invite.json()).url as string).split('/invite/')[1];
		await page.goto(`/invite/${token}`);
		await fillSignIn(page, name, `${name}@example.com`);
		await expect(page).toHaveURL(/\/(terms|library)$/);
		if (page.url().endsWith('/terms')) await agreeToTerms(page);
		return { ctx, page };
	}

	/** Fills in the app's text dialog and presses its confirm button. */
	async function answer(p: Page, text: string, button: string) {
		const dialog = p.getByRole('dialog');
		if (text) await dialog.getByRole('textbox').fill(text);
		await dialog.getByRole('button', { name: button }).click();
	}

	async function addTag(name: string, parent?: string) {
		await admin.getByLabel('New tag name').fill(name);
		await admin.getByRole('button', { name: /^New tag goes under/ }).click();
		await admin.getByRole('option', { name: parent ?? 'Top level', exact: true }).click();
		await admin.getByRole('button', { name: 'Add tag' }).click();
		await expect(admin.getByTestId('tag-row').filter({ hasText: name })).toBeVisible();
	}

	/** Submits the book whose page is open, with the Physics tag. */
	async function submit(p: Page) {
		await p.getByRole('button', { name: 'Submit to catalog' }).click();
		const form = p.getByRole('form', { name: 'Submit to the catalog' });
		await form.getByLabel('Add a tag').fill('natural phil');
		await form.getByRole('button', { name: 'Science › Physics' }).click();
		await expect(form.getByRole('button', { name: 'Submit' })).toBeDisabled();
		await form.getByLabel('I’m allowed to share this book').check();
		await form.getByRole('button', { name: 'Submit' }).click();
		await expect(p.getByText('Waiting for an admin to review it.')).toBeVisible();
	}

	async function approve() {
		await admin.goto('/admin?tab=review');
		await admin.getByTestId('review').getByRole('button', { name: 'Approve' }).click();
		await expect(admin.getByText('Nothing is waiting for review.')).toBeVisible();
	}

	/** erin's own book, and the catalog copy of it as it stands. */
	let own = '';
	let copy = '';

	test.beforeAll(async ({ browser }) => {
		const ctx = await browser.newContext({ baseURL: ORIGIN });
		admin = await ctx.newPage();
		watch(admin);
		await signInAsOwner(admin);
	});

	test.afterAll(async () => admin.context().close());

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

	test('a member submits a copy, with fetched details, and an admin accepts it', async ({ browser }) => {
		const erin = await member(browser, 'erin');
		const p = erin.page;
		await p.goto('/upload');
		await p.locator('input[type=file]').setInputFiles(BOOK);
		await p.getByRole('link', { name: 'Open', exact: true }).click();
		await expect(p).toHaveURL(/\/read\//);
		own = `/book/${p.url().split('/read/')[1]}`;
		await p.goto(own);

		// The lookup services aren't called from a test.
		await p.route('**/api/book-details/lookup', (route) =>
			route.fulfill({
				json: {
					results: [
						{
							title: 'Real Analysis, Third Edition',
							author: 'Walter Rudin',
							publisher: 'McGraw-Hill',
							published_year: 1987,
							isbn: '9780070542341',
							language: 'en'
						}
					]
				}
			})
		);
		await p.getByRole('button', { name: 'Submit to catalog' }).click();
		const form = p.getByRole('form', { name: 'Submit to the catalog' });
		await expect(form.getByLabel('Title')).toHaveValue('Real Analysis');
		await expect(form.getByLabel('Author')).toHaveValue('W. Rudin');
		await form.getByRole('button', { name: 'Fetch details' }).click();
		await form.getByRole('button', { name: 'Use' }).click();
		await expect(form.getByLabel('Publisher')).toHaveValue('McGraw-Hill');
		await expect(form.getByLabel('Year')).toHaveValue('1987');
		await form.getByRole('button', { name: 'Cancel' }).click();
		await submit(p);

		await admin.goto('/admin?tab=review');
		await expect(admin.getByTestId('review')).toContainText('from erin');
		await approve();

		await p.reload();
		await expect(p.getByText('This book is in the catalog.')).toBeVisible();
		// Their own book and the catalog's are two, and they see only theirs.
		await p.goto('/library');
		await expect(p.getByTestId('library-book')).toHaveCount(1);
		await expect(p.getByTestId('library-book')).not.toContainText('Catalog');
		await expect(p.getByTestId('notice')).toContainText('was accepted into the catalog');
		await p.goto(own);
		await p.getByRole('link', { name: 'See it in the catalog' }).click();
		await expect(p.getByText('You submitted this.')).toBeVisible();
		copy = new URL(p.url()).pathname;
		expect(copy).not.toBe(own);
		await erin.ctx.close();
	});

	test('another member finds it by tag and by search, adds it and tags it', async ({ browser }) => {
		const frank = await member(browser, 'frank');
		const p = frank.page;
		await expect(p.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();

		await p.getByRole('link', { name: 'Catalog' }).first().click();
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
		await expect(p.getByTestId('library-book')).toHaveCount(1);
		await expect(p.getByTestId('library-book')).toContainText('Catalog');

		// The admin never sees frank's tag.
		const seen = await admin.request.get('/api/tags?scope=personal');
		expect(await seen.text()).not.toContain('Summer');
		await frank.ctx.close();
	});

	test('an admin makes a catalog book read-only: members still read it, but can’t download it', async ({ browser }) => {
		await admin.goto(copy);
		const allow = admin.getByTestId('catalog-admin').getByRole('switch', { name: 'Allow downloads' });
		await expect(allow).toBeChecked();
		await allow.click();
		await expect(admin.getByText('Read-only now')).toBeVisible();
		await expect(allow).not.toBeChecked();

		const frank = await member(browser, 'frank');
		const p = frank.page;
		await p.goto(copy);
		await expect(p.getByText('Read-only', { exact: true })).toBeVisible();
		await expect(p.getByRole('link', { name: 'Download' })).toHaveCount(0);
		await p.getByRole('link', { name: 'Read', exact: true }).click();
		await expect(p.getByTestId('where')).toHaveText(/Page 1 \//);
		await frank.ctx.close();

		// Back as it was, for the tests that follow.
		await allow.click();
		await expect(allow).toBeChecked();
	});

	test('the submitter asks for removal; members who have it keep it', async ({ browser }) => {
		const erin = await member(browser, 'erin');
		await erin.page.goto(copy);
		await erin.page.getByRole('button', { name: 'Ask for removal' }).click();
		await answer(erin.page, 'A better scan exists', 'Send request');
		await expect(erin.page.getByText('You’ve asked for it to be removed.')).toBeVisible();

		await admin.goto('/admin?tab=reports');
		const asked = admin.getByTestId('removal-request');
		await expect(asked).toContainText('A better scan exists');
		await asked.getByRole('button', { name: 'Remove it' }).click();
		await answer(admin, '', 'Remove it');
		await expect(asked).toHaveCount(0);

		const frank = await member(browser, 'frank');
		const p = frank.page;
		await p.goto('/catalog');
		await expect(p.getByText('The catalog is empty.')).toBeVisible();
		await p.goto(copy);
		await expect(p.getByText('This book is no longer in the catalog.')).toBeVisible();
		await p.getByRole('button', { name: 'Remove from my library' }).click();
		await expect(p.getByRole('dialog')).toContainText('won’t be able to add it again');
		await answer(p, '', 'Remove');
		await expect(p).toHaveURL(/\/library$/);
		await expect(p.getByRole('heading', { name: 'Nothing here yet' })).toBeVisible();

		await erin.page.goto('/notices');
		await expect(erin.page.getByTestId('notice').first()).toContainText('was removed from the catalog');
		await frank.ctx.close();
		await erin.ctx.close();
	});

	test('a rejection shows the submitter the reason', async ({ browser }) => {
		const erin = await member(browser, 'erin');
		const p = erin.page;
		await p.goto(own);
		await submit(p);

		await admin.goto('/admin?tab=review');
		await admin.getByTestId('review').getByRole('button', { name: 'Reject' }).click();
		await answer(admin, 'Please add the edition', 'Reject');
		await expect(admin.getByText('Nothing is waiting for review.')).toBeVisible();

		await p.reload();
		await expect(p.getByText('Not accepted: Please add the edition')).toBeVisible();
		await submit(p);
		await approve();
		await p.reload();
		await p.getByRole('link', { name: 'See it in the catalog' }).click();
		await expect(p.getByText('You submitted this.')).toBeVisible();
		copy = new URL(p.url()).pathname;
		await erin.ctx.close();
	});

	test('a report leads to a take-down that removes it from other libraries', async ({ browser }) => {
		const frank = await member(browser, 'frank');
		await frank.page.goto(copy);
		await frank.page.getByRole('button', { name: 'Add to my library' }).click();
		await expect(frank.page.getByRole('button', { name: 'Remove from my library' })).toBeVisible();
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
		await frank.page.goto(copy);
		await expect(frank.page.getByRole('heading', { name: 'Book not found' })).toBeVisible();
		await frank.ctx.close();

		const erin = await member(browser, 'erin');
		await erin.page.goto(own);
		await expect(erin.page.getByText('An admin took this book down: Copyright')).toBeVisible();
		await expect(erin.page.getByRole('button', { name: 'Submit to catalog' })).toHaveCount(0);
		await erin.ctx.close();
	});

	test('an admin sees a member’s titles and removes a book with a reason', async ({ browser }) => {
		await admin.goto('/admin?tab=members');
		const row = admin.getByTestId('member').filter({ hasText: 'erin@example.com' });
		await row.getByRole('button', { name: 'Titles' }).click();
		const titles = row.getByTestId('titles');
		await expect(titles).toContainText('Real Analysis');
		await titles.getByRole('button', { name: 'Remove' }).click();
		await answer(admin, 'Not for this library', 'Remove book');
		await expect(titles).toContainText('No personal books.');

		const erin = await member(browser, 'erin');
		await expect(erin.page.getByTestId('notice').first()).toContainText('An admin removed your book');
		await expect(erin.page.getByTestId('notice').first()).toContainText('Not for this library');
		await erin.page.getByRole('button', { name: 'Dismiss' }).click();
		await expect(erin.page.getByTestId('notice')).toHaveCount(0);
		await erin.ctx.close();

		await admin.goto('/admin?tab=history');
		const newest = admin.getByTestId('history').first();
		await expect(newest).toContainText('removed the personal book');
		await expect(newest).toContainText('from erin');
		await expect(admin.getByTestId('history').filter({ hasText: 'took down' })).toContainText(
			'Copyright'
		);
	});

	test('the catalog’s pages fit a phone screen', async ({ browser }) => {
		const erin = await member(browser, 'erin');
		await erin.page.goto('/upload');
		await erin.page.locator('input[type=file]').setInputFiles(path.resolve('e2e/samples/long.pdf'));
		await erin.page.getByRole('link', { name: 'Open', exact: true }).click();
		await expect(erin.page).toHaveURL(/\/read\//);
		const book = `/book/${erin.page.url().split('/read/')[1]}`;

		const fits = async (p: Page, where: string) => {
			await p.goto(where);
			await expect(p.getByRole('navigation', { name: 'Main' })).toBeVisible();
			await p.waitForLoadState('networkidle');
			const overflow = await p.evaluate(
				() => document.documentElement.scrollWidth - document.documentElement.clientWidth
			);
			expect(overflow, where).toBeLessThanOrEqual(0);
		};
		await erin.page.setViewportSize({ width: 360, height: 740 });
		for (const where of ['/catalog', '/library', '/library/submissions', '/notices', book]) {
			await fits(erin.page, where);
		}
		await erin.page.getByRole('button', { name: 'Submit to catalog' }).click();
		await expect(erin.page.getByRole('form', { name: 'Submit to the catalog' })).toBeVisible();
		expect(
			await erin.page.evaluate(
				() => document.documentElement.scrollWidth - document.documentElement.clientWidth
			)
		).toBeLessThanOrEqual(0);
		await erin.ctx.close();

		await admin.setViewportSize({ width: 360, height: 740 });
		for (const tab of ['members', 'review', 'reports', 'tags', 'removed', 'history']) {
			await fits(admin, `/admin?tab=${tab}`);
		}
	});

	test('two people sharing a browser don’t see each other’s place or uploads', async ({ browser }) => {
		const gina = await member(browser, 'gina');
		const p = gina.page;
		await p.goto('/upload');
		await p.locator('input[type=file]').setInputFiles(path.resolve('e2e/samples/long.pdf'));
		const mine = (await p.getByRole('link', { name: 'Open', exact: true }).getAttribute('href'))!.split('/').pop();
		const post = async (who: Page, url: string, data = {}) => {
			const res = await who.request.post(url, { data, headers });
			expect(res.ok(), url).toBe(true);
			return res;
		};
		const tags = await (await p.request.get('/api/tags?scope=catalog')).json();
		const tag_ids = [tags[0].id];
		const text = { description: '', language: '', isbn: '', publisher: '', edition: '', published_year: null };
		await post(p, `/api/books/${mine}/submit`, {
			details: { title: 'Shared Notes', author: 'Gina', ...text },
			tag_ids,
			suggested_tag: null,
			may_share: true
		});
		const waiting = await (await admin.request.get('/api/admin/submissions')).json();
		const id = waiting.find((w: { book: { title: string } }) => w.book.title === 'Shared Notes').book.id;
		await post(admin, `/api/admin/submissions/${id}/approve`, { tag_ids, new_tag: null });

		await post(p, `/api/books/${id}/library?anyway=true`);
		await p.goto(`/read/${id}`);
		const where = p.getByTestId('where');
		await expect(where).toHaveText('Page 1 / 30');
		const saved = p.waitForResponse((r) => r.request().method() === 'PUT' && r.url().endsWith('/progress'));
		await p.keyboard.press('ArrowRight');
		await p.keyboard.press('ArrowRight');
		await expect(where).toHaveText('Page 3 / 30');
		await saved;

		await p.goto('/upload');
		await p.locator('input[type=file]').setInputFiles({ name: 'private.pdf', mimeType: 'application/pdf', buffer: Buffer.from('no') });
		await expect(p.getByText('private.pdf')).toBeVisible();
		await p.getByRole('button', { name: 'Account menu for gina' }).click();
		await p.getByRole('menuitem', { name: 'Sign out' }).click();
		await expect(p).toHaveURL(/\/login$/);
		await fillSignIn(p, 'erin', 'erin@example.com');
		await expect(p).toHaveURL(/\/library$/);
		await p.getByRole('link', { name: 'Upload', exact: true }).first().click();
		await expect(p.getByRole('heading', { name: 'Upload books' })).toBeVisible();
		await expect(p.getByText('private.pdf')).toHaveCount(0);

		await post(p, `/api/books/${id}/library?anyway=true`);
		await p.goto(`/read/${id}`);
		await expect(where).toHaveText('Page 1 / 30');
		await gina.ctx.close();
	});

	test('no Content-Security-Policy violations', () => {
		expect(csp).toEqual([]);
	});
});
