import { expect, test } from '@playwright/test';

test('signed-out visitors are sent to sign in, and the server refuses them', async ({ page }) => {
	await page.goto('/library');
	await expect(page).toHaveURL(/\/login$/);
	await expect(page.getByRole('heading', { name: 'Welcome to fbooks' })).toBeVisible();

	const me = await page.request.get('/api/auth/me');
	expect(me.status()).toBe(401);
	expect(await me.json()).toEqual({ code: 'not_signed_in' });
});

test('signing in and out again', async ({ page }) => {
	await page.goto('/login');
	await page.getByLabel('Identity').fill('admin');
	await page.getByLabel('Verified email (optional)').fill('admin@example.com');
	await page.getByRole('button', { name: 'Sign in' }).click();

	await expect(page).toHaveURL(/\/library$/);
	// The configured owner gets the admin page.
	await expect(page.getByRole('link', { name: 'Admin' }).first()).toBeVisible();
	await page.reload();
	await expect(page).toHaveURL(/\/library$/);

	await page.getByRole('button', { name: 'Account menu for admin' }).click();
	await page.getByRole('menuitem', { name: 'Sign out' }).click();
	await expect(page).toHaveURL(/\/login$/);
	expect((await page.request.get('/api/auth/me')).status()).toBe(401);
});
