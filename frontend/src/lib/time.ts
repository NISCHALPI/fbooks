// "3 days ago" for when something happened, with the exact date and time for a tooltip.

const units: [Intl.RelativeTimeFormatUnit, number][] = [
	['year', 365 * 24 * 3600],
	['month', 30 * 24 * 3600],
	['week', 7 * 24 * 3600],
	['day', 24 * 3600],
	['hour', 3600],
	['minute', 60]
];

export function timeAgo(when: string | Date, now = Date.now()): string {
	const secs = Math.round((new Date(when).getTime() - now) / 1000);
	if (Math.abs(secs) < 60) return 'just now';
	const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });
	for (const [unit, size] of units) {
		if (Math.abs(secs) >= size) return rtf.format(Math.round(secs / size), unit);
	}
	return 'just now';
}

export function fullDate(when: string | Date): string {
	return new Date(when).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}
