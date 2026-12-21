import { expect, type Page } from '@playwright/test';

/** The test sign-in form, on the login page or behind an invite link. */
export async function fillSignIn(page: Page, identity: string, email: string) {
	await page.getByLabel('Identity').fill(identity);
	await page.getByLabel('Verified email (optional)').fill(email);
	await page.getByRole('button', { name: 'Sign in' }).click();
}

export async function agreeToTerms(page: Page) {
	await expect(page).toHaveURL(/\/terms$/);
	await expect(page.getByRole('heading', { name: 'Your personal books are private' })).toBeVisible();
	await page.getByRole('button', { name: 'I agree' }).click();
	await expect(page).toHaveURL(/\/library$/);
}

/** The configured owner. They agree to the terms the first time in a run. */
export async function signInAsOwner(page: Page) {
	await page.goto('/login');
	await fillSignIn(page, 'admin', 'admin@example.com');
	// Wait for whichever screen comes up.
	const terms = page.getByRole('heading', { name: 'Terms and privacy' });
	const app = page.getByRole('link', { name: 'Admin' }).first();
	await expect(terms.or(app)).toBeVisible();
	if (await terms.isVisible()) await agreeToTerms(page);
}
