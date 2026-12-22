import { server } from './api/client';
import type { DocumentType } from './documentTypes';
import { errorCode, formatBytes } from './errors';

export type UploadStatus = 'queued' | 'uploading' | 'done' | 'error' | 'canceled';

const ACCEPT = /\.(pdf|epub)$/i;

const tooLarge = (maxBytes: number) => `Too large (limit ${formatBytes(maxBytes)}).`;
const FULL = 'Your storage limit is full. Delete a book or ask an admin for more room.';

function describe(status: number, body: unknown): string {
	switch (errorCode(body)) {
		case 'file_too_large':
			return tooLarge((body as { max_bytes: number }).max_bytes);
		case 'quota_exceeded':
			return FULL;
		case 'server_full':
			return 'The server is out of space. Tell an admin, then retry later.';
		case 'duplicate':
			return 'Already in your library.';
		case 'unsupported_format':
			return 'Not a PDF or EPUB file.';
		case 'invalid_file':
			return 'The file looks damaged and could not be read.';
		case 'empty_upload':
			return 'The file is empty.';
		case 'upload_interrupted':
			return 'The upload was cut off. Check your connection and retry.';
		case 'too_many_uploads_at_once':
			return 'Too many uploads are running. Wait for one to finish, then retry.';
		case 'rate_limited':
			return 'You’ve uploaded a lot in the last hour. Wait a while, then retry.';
		default:
			return status === 401 ? 'Your session expired. Sign in again.' : `Upload failed (${status}).`;
	}
}

export class UploadItem {
	file: File;
	status = $state<UploadStatus>('queued');
	progress = $state(0);
	message = $state('');
	bookId = $state<string | null>(null);
	/** What kind of document it was marked as, once it is here. */
	type = $state<DocumentType | null>(null);
	xhr: XMLHttpRequest | null = null;

	constructor(file: File) {
		this.file = file;
	}
}

export class UploadQueue {
	items = $state<UploadItem[]>([]);
	/** Few parallel uploads keep each one fast and the server's connection pool free. */
	readonly maxParallel = 2;
	/** Goes up each time a book is added, so open pages can refresh. */
	added = $state(0);
	pending = $derived(this.items.filter((i) => i.status === 'queued' || i.status === 'uploading'));
	#active = 0;

	add(files: Iterable<File>) {
		for (const file of files) {
			const item = new UploadItem(file);
			if (!ACCEPT.test(file.name)) {
				item.status = 'error';
				item.message = 'Only PDF and EPUB files are supported.';
			}
			this.items.push(item);
		}
		this.#checkThenSend();
	}

	/**
	 * A browser often reports a refusal that comes while it is still sending as a network error,
	 * so a file that is too big, or won't fit under the upload limit, is turned down before it is
	 * sent. The server checks again.
	 */
	#checkThenSend() {
		void this.#refuseWhatWontFit().finally(() => this.#pump());
	}

	async #refuseWhatWontFit() {
		const res = await server.GET('/api/storage').catch(() => null);
		if (!res?.data) return;
		const { used_bytes, limit_bytes, max_file_bytes } = res.data;
		// What is on its way or waiting takes up room too.
		let total = used_bytes;
		for (const item of this.items) if (item.status === 'uploading') total += item.file.size;
		for (const item of this.items) {
			if (item.status !== 'queued') continue;
			const size = item.file.size;
			if (size <= max_file_bytes && total + size <= limit_bytes) {
				total += size;
				continue;
			}
			item.status = 'error';
			item.message = size > max_file_bytes ? tooLarge(max_file_bytes) : FULL;
		}
	}

	cancel(item: UploadItem) {
		if (item.status === 'uploading') item.xhr?.abort();
		else if (item.status === 'queued') item.status = 'canceled';
	}

	retry(item: UploadItem) {
		item.status = 'queued';
		item.progress = 0;
		item.message = '';
		this.#checkThenSend();
	}

	clearFinished() {
		this.items = this.items.filter((i) => i.status === 'queued' || i.status === 'uploading');
	}

	#pump() {
		while (this.#active < this.maxParallel) {
			const next = this.items.find((i) => i.status === 'queued');
			if (!next) return;
			this.#start(next);
		}
	}

	#start(item: UploadItem) {
		this.#active++;
		item.status = 'uploading';
		const xhr = new XMLHttpRequest();
		item.xhr = xhr;
		// Raw body, not multipart: the server enforces its size cap while bytes arrive.
		xhr.open('POST', `/api/books?filename=${encodeURIComponent(item.file.name)}`);
		xhr.setRequestHeader('Content-Type', 'application/octet-stream');
		xhr.upload.onprogress = (e) => {
			if (e.lengthComputable) item.progress = e.loaded / e.total;
		};
		const finish = () => {
			this.#active--;
			item.xhr = null;
			this.#pump();
		};
		xhr.onload = () => {
			let body: unknown = null;
			try {
				body = JSON.parse(xhr.responseText);
			} catch {
				/* non-JSON error page */
			}
			if (xhr.status === 201) {
				item.status = 'done';
				item.progress = 1;
				item.bookId = (body as { id: string }).id;
				this.added++;
			} else {
				item.status = 'error';
				item.message = describe(xhr.status, body);
			}
			finish();
		};
		xhr.onerror = () => {
			item.status = 'error';
			item.message = 'Network error. Check your connection and retry.';
			finish();
		};
		xhr.onabort = () => {
			item.status = 'canceled';
			finish();
		};
		xhr.send(item.file);
	}
}

/** One queue for the whole app: uploads keep going while the person moves between pages. */
export const uploads = new UploadQueue();
