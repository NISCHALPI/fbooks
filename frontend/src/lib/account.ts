import { server } from './api/client';
import { errorCode } from './errors';
import { dialogs, toasts } from './ui/overlays.svelte';

/** Everything of yours in one zip. */
export const DOWNLOAD_URL = '/api/account/download';

const REFUSED: Record<string, string> = {
	server_full: 'The server is too full to pack your books right now. Tell an admin, then try again.',
	download_in_progress: 'Your last download is still going. Wait for it to finish, then try again.'
};

/**
 * For a click on a link to `DOWNLOAD_URL`. The browser saves the zip itself, but would show a
 * refusal only as a failed download, so this asks first.
 */
export async function downloadBooks(e: MouseEvent) {
	e.preventDefault();
	const res = await server.GET('/api/account/download/check').catch(() => null);
	if (!res?.response.ok) {
		toasts.error(REFUSED[errorCode(res?.error)] ?? 'Your books couldn’t be downloaded. Try again.');
		return;
	}
	const link = document.createElement('a');
	link.href = DOWNLOAD_URL;
	link.download = '';
	link.click();
}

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
