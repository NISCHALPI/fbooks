import { execSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { expect, test, type Browser, type Page } from '@playwright/test';

const ORIGIN = 'http://localhost:5173';
const headers = { Origin: ORIGIN };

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
		admin.once('dialog', (d) => void d.accept());
		await row.getByRole('button', { name: 'Revoke' }).click();
		await expect(row).toContainText('revoked');
	});

	test('suspending a member signs them out at once', async ({ browser }) => {
		const erin = await signIn(browser, 'erin', 'erin@example.com');
		await admin.getByRole('link', { name: 'Members' }).click();
		const row = admin.getByTestId('member').filter({ hasText: 'erin@example.com' });
		admin.once('dialog', (d) => void d.accept());
		await row.getByRole('button', { name: 'Suspend' }).click();
		await expect(row).toContainText('suspended');
		expect((await erin.page.request.get('/api/books')).status()).toBe(401);
		await row.getByRole('button', { name: 'Unsuspend' }).click();
		await expect(row).not.toContainText('suspended');
		await erin.ctx.close();
	});
});
