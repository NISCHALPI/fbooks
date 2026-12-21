import { expect, test, type Page } from '@playwright/test';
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
