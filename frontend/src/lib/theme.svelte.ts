// The app's light/dark choice, per device. The reader has its own page themes; this is only the
// app around it. app.html applies the saved choice before first paint so there is no flash.
export type AppTheme = 'system' | 'light' | 'dark';
const KEY = 'fbooks-theme';

function read(): AppTheme {
	try {
		const v = localStorage.getItem(KEY);
		return v === 'light' || v === 'dark' ? v : 'system';
	} catch {
		return 'system';
	}
}

class Theme {
	value = $state<AppTheme>(typeof localStorage === 'undefined' ? 'system' : read());

	set(v: AppTheme) {
		this.value = v;
		try {
			if (v === 'system') localStorage.removeItem(KEY);
			else localStorage.setItem(KEY, v);
		} catch {
			// Private mode: the choice lasts for this page only.
		}
		const root = document.documentElement;
		if (v === 'system') delete root.dataset.theme;
		else root.dataset.theme = v;
	}

	cycle() {
		this.set(this.value === 'system' ? 'light' : this.value === 'light' ? 'dark' : 'system');
	}
}

export const theme = new Theme();
