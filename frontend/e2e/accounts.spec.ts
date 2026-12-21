import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { agreeToTerms, fillSignIn, signInAsOwner } from './helpers';

test('invite someone, make them an admin, then suspend them', async ({ page, browser }) => {
	await signInAsOwner(page);
	await page.goto('/admin?tab=invites');
	await page.getByRole('button', { name: 'Create invite link' }).click();
	const link = (await page.getByTestId('invite-link').textContent())!;

	const context = await browser.newContext();
	const guest: Page = await context.newPage();
	await guest.goto(link);
	await expect(guest.getByRole('heading', { name: "You're invited" })).toBeVisible();
	await fillSignIn(guest, 'bea', 'bea@example.com');
	// Nothing else is reachable first.
	await expect(guest).toHaveURL(/\/terms$/);
	await guest.goto('/library');
	await agreeToTerms(guest);
	await expect(guest.getByRole('link', { name: 'Admin' })).toHaveCount(0);
	expect((await guest.request.get('/api/admin/members')).status()).toBe(403);

	await page.goto('/admin?tab=members');
	const bea = page.getByTestId('member').filter({ hasText: 'bea@example.com' });
	await expect(bea).toContainText('invited by admin');
	await bea.getByRole('button', { name: 'Make admin' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Make admin' }).click();
	await expect(bea).toContainText('· admin');
	await guest.reload();
	await expect(guest.getByRole('link', { name: 'Admin' }).first()).toBeVisible();

	await bea.getByRole('button', { name: 'Suspend' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Suspend' }).click();
	await expect(bea).toContainText('suspended');
	await guest.reload();
	await expect(guest).toHaveURL(/\/login$/);
	await fillSignIn(guest, 'bea', 'bea@example.com');
	await expect(guest.getByRole('alert')).toContainText('suspended');

	// A used link says so.
	await guest.goto(link);
	await expect(guest.getByRole('heading', { name: "This invite can't be used" })).toBeVisible();
	await context.close();
});

test('a stranger is told it is invite only', async ({ page }) => {
	await page.goto('/login');
	await fillSignIn(page, 'stranger', 'stranger@example.com');
	await expect(page.getByRole('alert')).toContainText('invite-only');
	await expect(page).toHaveURL(/\/login$/);
});

const ORIGIN = 'http://localhost:5173';
const headers = { Origin: ORIGIN };

/** Someone new, invited by the owner, in a browser of their own. Stops at the terms. */
async function join(owner: Page, browser: Browser, name: string) {
	const invite = await owner.request.post('/api/admin/invites', { data: {}, headers });
	const token = ((await invite.json()).url as string).split('/invite/')[1];
	const context = await browser.newContext({ baseURL: ORIGIN });
	const page = await context.newPage();
	await page.goto(`/invite/${token}`);
	await fillSignIn(page, name, `${name}@example.com`);
	await expect(page).toHaveURL(/\/terms$/);
	return { context, page };
}

test('someone removed can only download, until it is undone', async ({ page, browser }) => {
	await signInAsOwner(page);
	const cal = await join(page, browser, 'cal');
	await agreeToTerms(cal.page);
	const uploaded = await cal.page.request.post('/api/books?filename=analysis.pdf', {
		data: readFileSync(path.resolve('e2e/samples/analysis.pdf')),
		headers: { ...headers, 'Content-Type': 'application/octet-stream' }
	});
	expect(uploaded.status()).toBe(201);

	await page.goto('/admin?tab=members');
	const row = page.getByTestId('member').filter({ hasText: 'cal@example.com' });
	await row.getByRole('button', { name: 'Remove', exact: true }).click();
	await page.getByRole('dialog').getByRole('textbox').fill('Shared the link around');
	await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
	await expect(row.getByTestId('leaving')).toContainText('Shared the link around');
	await expect(row.getByRole('button', { name: 'Suspend' })).toHaveCount(0);

	await cal.page.goto('/library');
	await expect(cal.page).toHaveURL(/\/leaving$/);
	await expect(cal.page.getByText('Shared the link around')).toBeVisible();
	await expect(cal.page.getByRole('navigation', { name: 'Main' })).toHaveCount(0);
	const [download] = await Promise.all([
		cal.page.waitForEvent('download'),
		cal.page.getByRole('link', { name: 'Download my books' }).click()
	]);
	expect(download.suggestedFilename()).toBe('fbooks.zip');
	expect(readFileSync((await download.path())!).subarray(0, 2).toString()).toBe('PK');

	await row.getByRole('button', { name: 'Undo removal' }).click();
	await expect(row.getByTestId('leaving')).toHaveCount(0);
	await cal.page.reload();
	await expect(cal.page).toHaveURL(/\/library$/);

	// An owner can also delete someone at once.
	await row.getByRole('button', { name: 'Delete now' }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Delete now' }).click();
	await expect(row).toHaveCount(0);
	await cal.page.reload();
	await expect(cal.page).toHaveURL(/\/login$/);
	await cal.context.close();
});

test('members delete their own account; an owner cannot', async ({ page, browser }) => {
	await signInAsOwner(page);
	await page.goto('/account');
	await expect(page.getByRole('link', { name: 'Download my books' })).toBeVisible();
	await expect(page.getByRole('button', { name: 'Delete my account' })).toHaveCount(0);

	const dan = await join(page, browser, 'dan');
	await agreeToTerms(dan.page);
	await dan.page.getByRole('button', { name: 'Account menu for dan' }).first().click();
	await dan.page.getByRole('menuitem', { name: 'Your account' }).click();
	await dan.page.getByRole('button', { name: 'Delete my account' }).click();
	await expect(dan.page.getByRole('dialog')).toContainText('Backups keep copies');
	await dan.page.getByRole('dialog').getByRole('button', { name: 'Delete my account' }).click();
	await expect(dan.page).toHaveURL(/\/login$/);
	await fillSignIn(dan.page, 'dan', 'dan@example.com');
	await expect(dan.page.getByRole('alert')).toContainText('invite-only');
	await dan.context.close();

	// Someone who won't agree to the terms can leave from there.
	const gus = await join(page, browser, 'gus');
	await expect(gus.page.getByRole('link', { name: 'Download my books' })).toBeVisible();
	await gus.page.getByRole('button', { name: 'Delete my account' }).click();
	await gus.page.getByRole('dialog').getByRole('button', { name: 'Delete my account' }).click();
	await expect(gus.page).toHaveURL(/\/login$/);
	await gus.context.close();

	await page.goto('/admin?tab=history');
	await expect(page.getByTestId('history').first()).toContainText('gus deleted their own account');
});

test('after agreeing, the terms can be read again from the account page', async ({ page }) => {
	await signInAsOwner(page);
	await page.goto('/account');
	await page.getByRole('link', { name: 'Read the terms' }).click();
	await expect(page).toHaveURL(/\/terms$/);
	await expect(page.getByRole('heading', { name: 'Your personal books are private' })).toBeVisible();
	await expect(page.getByRole('button', { name: 'I agree' })).toHaveCount(0);
	// The app's own navigation is there, not the bare agreeing screen.
	await expect(page.getByRole('link', { name: 'Library' }).first()).toBeVisible();
});
