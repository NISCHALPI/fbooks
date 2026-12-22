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

test('trouble reaching the server is not mistaken for being signed out', async ({ page }) => {
	await signInAsOwner(page);
	const down = page.getByRole('heading', { name: 'Can’t reach fbooks' });
	for (const fail of ['502', 'no connection']) {
		await page.route('**/api/auth/me', (route) =>
			fail === '502' ? route.fulfill({ status: 502, body: '' }) : route.abort()
		);
		await page.goto('/upload');
		await expect(down, fail).toBeVisible();
		await page.unroute('**/api/auth/me');
		await page.getByRole('button', { name: 'Try again' }).click();
		await expect(page.getByRole('heading', { name: 'Upload books' })).toBeVisible();
		await expect(page).toHaveURL(/\/upload$/);
	}
});

test('an invite that couldn’t be checked is not called invalid', async ({ page, browser }) => {
	await signInAsOwner(page);
	const made = await page.request.post('/api/admin/invites', {
		data: {},
		headers: { Origin: 'http://localhost:5173' }
	});
	const token = ((await made.json()).url as string).split('/invite/')[1];
	const guest = await browser.newPage({ baseURL: 'http://localhost:5173' });
	await guest.route('**/api/invites/*', (route) =>
		route.fulfill({ status: 429, json: { code: 'rate_limited' } })
	);
	await guest.goto(`/invite/${token}`);
	await expect(guest.getByText('Too many attempts.')).toBeVisible();
	await guest.unroute('**/api/invites/*');
	await guest.getByRole('button', { name: 'Try again' }).click();
	await expect(guest.getByRole('heading', { name: 'You\'re invited' })).toBeVisible();

	await guest.route('**/api/auth/providers', (route) => route.abort());
	await guest.goto('/login');
	await expect(guest.getByText('fbooks couldn’t be reached.')).toBeVisible();
	await guest.unroute('**/api/auth/providers');
	await guest.getByRole('button', { name: 'Try again' }).click();
	await expect(guest.getByLabel('Identity')).toBeVisible();
	await guest.close();
});

test('a refused download says why; one that works is saved', async ({ page }) => {
	await signInAsOwner(page);
	await page.goto('/account');
	const button = page.getByRole('link', { name: 'Download my books' });
	await page.route('**/api/account/download/check', (route) =>
		route.fulfill({ status: 507, json: { code: 'server_full' } })
	);
	await button.click();
	await expect(page.getByText('The server is too full')).toBeVisible();
	await page.unroute('**/api/account/download/check');
	const saved = page.waitForEvent('download');
	await button.click();
	expect((await saved).suggestedFilename()).toBe('fbooks.zip');
});
