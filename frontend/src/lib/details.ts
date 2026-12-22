import type { components } from '#lib/api/server-schema.js';

type Book = components['schemas']['Book'];
export type NewDetails = components['schemas']['NewDetails'];

/** A book's details as a form holds them. */
export const toForm = (b: Book) => ({
	title: b.title,
	author: b.author ?? '',
	description: b.description ?? '',
	language: b.language ?? '',
	isbn: b.isbn ?? '',
	publisher: b.publisher ?? '',
	year: b.published_year?.toString() ?? '',
	edition: b.edition ?? '',
	document_type: b.document_type ?? null
});
export type DetailsForm = ReturnType<typeof toForm>;

/** What the server takes, or `null` if the year isn't one. */
export function fromForm(form: DetailsForm): NewDetails | null {
	const { year, ...text } = form;
	const given = year.trim();
	if (given && !/^\d{1,4}$/.test(given)) return null;
	return { ...text, published_year: given ? Number(given) : null };
}
