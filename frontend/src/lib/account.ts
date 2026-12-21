import { server } from './api/client';
import { dialogs, toasts } from './ui/overlays.svelte';

/** Everything of yours in one zip. A plain link, so the browser saves it itself. */
export const DOWNLOAD_URL = '/api/account/download';

/** A fresh page, so nothing of yours (uploads, notices) is left for whoever signs in next. */
const leave = () => window.location.assign('/login');

export async function signOut() {
	const res = await server.POST('/api/auth/logout').catch(() => null);
	if (res?.response.ok) leave();
	else toasts.error('You’re still signed in: the server couldn’t sign you out. Try again.');
}

export async function deleteAccount() {
	const sure = await dialogs.ask({
		title: 'Delete your account?',
		body: 'Your personal books, notes and reading history are deleted at once, so download what you want to keep first. Books you shared that were accepted stay in the catalog. Backups keep copies of files, and restoring one can bring deleted accounts back.',
		confirm: 'Delete my account',
		danger: true
	});
	if (!sure) return;
	const res = await server.DELETE('/api/account').catch(() => null);
	if (!res?.response.ok) {
		toasts.error('Your account couldn’t be deleted. Try again.');
		return;
	}
	leave();
}
