import type { Component } from 'svelte';
import Book from '@lucide/svelte/icons/book';
import BookMarked from '@lucide/svelte/icons/book-marked';
import FileText from '@lucide/svelte/icons/file-text';
import ScrollText from '@lucide/svelte/icons/scroll-text';
import NotebookPen from '@lucide/svelte/icons/notebook-pen';
import NotebookText from '@lucide/svelte/icons/notebook-text';
import Presentation from '@lucide/svelte/icons/presentation';
import ClipboardList from '@lucide/svelte/icons/clipboard-list';
import Wrench from '@lucide/svelte/icons/wrench';
import { server } from '#lib/api/client.js';
import type { components } from '#lib/api/server-schema.js';
import { toasts } from '#lib/ui/overlays.svelte.js';

export type DocumentType = components['schemas']['DocumentType'];
export type TypeCount = components['schemas']['TypeCount'];

/** What a book is, in the order it is offered. What it is about is for tags. */
export const TYPES: { value: DocumentType; label: string; plural: string; icon: Component<{ size?: number }> }[] = [
	{ value: 'book', label: 'Book', plural: 'Books', icon: Book },
	{ value: 'textbook', label: 'Textbook', plural: 'Textbooks', icon: BookMarked },
	{ value: 'paper', label: 'Paper', plural: 'Papers', icon: FileText },
	{ value: 'thesis', label: 'Thesis', plural: 'Theses', icon: ScrollText },
	{ value: 'research_notes', label: 'Research notes', plural: 'Research notes', icon: NotebookPen },
	{ value: 'lecture_notes', label: 'Lecture notes', plural: 'Lecture notes', icon: NotebookText },
	{ value: 'slides', label: 'Slides', plural: 'Slides', icon: Presentation },
	{ value: 'report', label: 'Report', plural: 'Reports', icon: ClipboardList },
	{ value: 'manual', label: 'Manual', plural: 'Manuals', icon: Wrench }
];

export const typeLabel = (type: DocumentType | null | undefined) =>
	TYPES.find((t) => t.value === type)?.label ?? null;

/** Bound books get a cover with a spine; the rest are loose pages and look like it. */
export const isBound = (type: DocumentType | null | undefined) =>
	!type || type === 'book' || type === 'textbook' || type === 'manual';

/** The `type` in a page's address: one of the types, `none` for books without one, or nothing. */
export type TypeFilter = DocumentType | 'none' | null;

export function typeFromParams(params: Pick<URLSearchParams, 'get'>): TypeFilter {
	const wanted = params.get('type');
	if (wanted === 'none') return 'none';
	return TYPES.find((t) => t.value === wanted)?.value ?? null;
}

/** The same, as the server's lists take it. */
export const typeQuery = (type: TypeFilter) =>
	type === 'none' ? { untyped: true } : { document_type: type ?? undefined };

/** Saves a book's type. Says so if that fails, and returns whether it worked. */
export async function saveType(id: string, type: DocumentType | null): Promise<boolean> {
	const res = await server
		.PUT('/api/books/{id}/type', { params: { path: { id } }, body: { document_type: type } })
		.catch(() => null);
	if (!res?.response.ok) toasts.error('Couldn’t save the type. Try again.');
	return !!res?.response.ok;
}
