import { expect, test } from '@playwright/test';
import { signInAsOwner } from './helpers';

test('signed-out visitors are sent to sign in, and the server refuses them', async ({ page }) => {
	await page.goto('/library');
	await expect(page).toHaveURL(/\/login$/);
	await expect(page.getByRole('heading', { name: 'Welcome to fbooks' })).toBeVisible();

	const me = await page.request.get('/api/auth/me');
	expect(me.status()).toBe(401);
	expect(await me.json()).toEqual({ code: 'not_signed_in' });
});

test('signing in and out again', async ({ page }) => {
	await signInAsOwner(page);
	// The configured owner gets the admin page.
	await expect(page.getByRole('link', { name: 'Admin' }).first()).toBeVisible();
	await page.reload();
	await expect(page).toHaveURL(/\/library$/);

	const signOut = async () => {
		await page.getByRole('button', { name: 'Account menu for admin' }).click();
		await page.getByRole('menuitem', { name: 'Sign out' }).click();
	};
	// A sign-out that didn't happen must not look like one that did.
	await page.route('**/api/auth/logout', (route) => route.fulfill({ status: 500, json: { code: 'internal_error' } }));
	await signOut();
	await expect(page.getByText('You’re still signed in')).toBeVisible();
	await expect(page).toHaveURL(/\/library$/);
	await page.unroute('**/api/auth/logout');

	await signOut();
	await expect(page).toHaveURL(/\/login$/);
	expect((await page.request.get('/api/auth/me')).status()).toBe(401);
});
