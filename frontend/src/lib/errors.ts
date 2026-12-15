/** FastAPI errors are either {detail: "text"} or {detail: {code, ...}}. */
export function errorCode(body: unknown): string {
	const detail = (body as { detail?: unknown } | null)?.detail;
	if (typeof detail === 'string') return detail;
	if (detail && typeof detail === 'object' && 'code' in detail) return String((detail as { code: unknown }).code);
	return 'unknown';
}

const LOGIN_MESSAGES: Record<string, string> = {
	invite_required: 'This is an invite-only library. Ask a member for an invite link.',
	invalid_invite: 'That invite link is invalid, already used, revoked or expired.',
	suspended: 'This account has been suspended.',
	oauth_failed: 'Sign-in with the provider did not complete. Please try again.'
};
export const loginMessage = (code: string | null) =>
	code ? (LOGIN_MESSAGES[code] ?? 'Sign-in failed.') : '';

export function formatBytes(n: number): string {
	if (n < 1024) return `${n} B`;
	const units = ['KB', 'MB', 'GB'];
	let v = n / 1024;
	let i = 0;
	while (v >= 1024 && i < units.length - 1) {
		v /= 1024;
		i++;
	}
	return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}
