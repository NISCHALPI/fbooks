<script lang="ts">
	import Logo from '#lib/components/Logo.svelte';
	import '../app.css';
	import favicon from '#lib/assets/favicon.svg';
	import { goto, onNavigate } from '$app/navigation';
	import { page } from '$app/state';
	import { session } from '#lib/session.svelte.js';
	import { signOut } from '#lib/account.js';
	import { inbox } from '#lib/notices.svelte.js';
	import Bell from '@lucide/svelte/icons/bell';
	import UserRound from '@lucide/svelte/icons/user-round';
	import { theme } from '#lib/theme.svelte.js';
	import { onMount, untrack } from 'svelte';
	import LibraryBig from '@lucide/svelte/icons/library-big';
	import Compass from '@lucide/svelte/icons/compass';
	import Upload from '@lucide/svelte/icons/upload';
	import ChartColumn from '@lucide/svelte/icons/chart-no-axes-column';
	import ShieldCheck from '@lucide/svelte/icons/shield-check';
	import Sun from '@lucide/svelte/icons/sun';
	import Moon from '@lucide/svelte/icons/moon';
	import SunMoon from '@lucide/svelte/icons/sun-moon';
	import LogOut from '@lucide/svelte/icons/log-out';
	import SearchIcon from '@lucide/svelte/icons/search';
	import CommandPalette, { palette } from '#lib/components/CommandPalette.svelte';
	import ShortcutsHelp, { shortcuts } from '#lib/components/ShortcutsHelp.svelte';
	import ConfirmHost from '#lib/ui/ConfirmHost.svelte';
	import Toaster from '#lib/ui/Toaster.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import { tip } from '#lib/ui/tooltip.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import CloudOff from '@lucide/svelte/icons/cloud-off';
	import RotateCw from '@lucide/svelte/icons/rotate-cw';
	import Monitor from '@lucide/svelte/icons/monitor';
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import ChevronsUpDown from '@lucide/svelte/icons/chevrons-up-down';

	let { children } = $props();

	const path = $derived(page.url.pathname);
	const isPublic = $derived(path.startsWith('/login') || path.startsWith('/invite/'));
	// Before agreeing, the terms page is the only one; after, it stays open to read again.
	const agreeing = $derived(path === '/terms');
	// Removed: all they can do is download their books.
	const leaving = $derived(!!session.user?.leaving);
	// Signed in, but nothing works until the terms are agreed to.
	const mustAgree = $derived(!!session.user && !session.user.terms_accepted && !leaving);
	// The reader covers the whole screen and brings its own toolbars.
	const bare = $derived(path.startsWith('/read/'));

	const nav = $derived([
		{ href: '/library', label: 'Library', icon: LibraryBig },
		{ href: '/catalog', label: 'Catalog', icon: Compass },
		{ href: '/upload', label: 'Upload', icon: Upload },
		{ href: '/stats', label: 'Stats', icon: ChartColumn },
		...(session.isAdmin
			? [{ href: '/admin', label: 'Admin', icon: ShieldCheck }]
			: [])
	]);
	const current = (href: string) =>
		path === href ||
		path.startsWith(href + '/') ||
		(href === '/library' && path.startsWith('/book/'));

	const themeLabel = $derived(
		theme.value === 'system' ? 'System theme' : theme.value === 'light' ? 'Light theme' : 'Dark theme'
	);

	onMount(() => {
		void session.load();
		const online = () => session.failed && void session.load();
		window.addEventListener('online', online);
		return () => window.removeEventListener('online', online);
	});
	// News may have arrived since; looked for on moving between pages, but not while reading.
	$effect(() => {
		if (path.startsWith('/read/')) return;
		if (session.user?.terms_accepted && !leaving) untrack(() => void inbox.load());
	});

	$effect(() => {
		if (!session.loaded || session.failed) return;
		if (!session.user && !isPublic) goto('/login', { replace: true });
		else if (leaving) {
			if (path !== '/leaving') goto('/leaving', { replace: true });
		} else if (mustAgree) {
			if (!agreeing) goto('/terms', { replace: true });
		} else if (session.user && (isPublic || path === '/leaving'))
			goto('/library', { replace: true });
	});

	// A quick cross-fade between pages where the browser supports it.
	onNavigate((nav) => {
		if (!document.startViewTransition || nav.from?.url.pathname === nav.to?.url.pathname) return;
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		return new Promise((resolve) => {
			document.startViewTransition(async () => {
				resolve();
				await nav.complete;
			});
		});
	});

	const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
	const profileItems = $derived<MenuItem[]>([
		{
			label: inbox.unread ? `Notices (${inbox.unread})` : 'Notices',
			icon: Bell,
			onselect: () => void goto('/notices')
		},
		{ label: 'Your account', icon: UserRound, onselect: () => void goto('/account') },
		{ separator: true },
		{ heading: 'Theme' },
		{ label: 'System', icon: Monitor, checked: theme.value === 'system', onselect: () => theme.set('system') },
		{ label: 'Light', icon: Sun, checked: theme.value === 'light', onselect: () => theme.set('light') },
		{ label: 'Dark', icon: Moon, checked: theme.value === 'dark', onselect: () => theme.set('dark') },
		{ separator: true },
		{ label: 'Keyboard shortcuts', icon: Keyboard, hint: '?', onselect: () => (shortcuts.open = true) },
		{ separator: true },
		{ label: 'Sign out', icon: LogOut, onselect: signOut }
	]);
	const initial = $derived((session.user?.name ?? '?').trim().charAt(0).toUpperCase());
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
	<title>fbooks</title>
</svelte:head>

<a class="skip sr-only" href="#main">Skip to content</a>

{#snippet themeButton(cls: string)}
	<button class={cls} onclick={() => theme.cycle()} use:tip={`${themeLabel} · click to change`} aria-label="{themeLabel}. Change theme">
		{#if theme.value === 'light'}<Sun size={18} />{:else if theme.value === 'dark'}<Moon size={18} />{:else}<SunMoon size={18} />{/if}
	</button>
{/snippet}

{#snippet profileHeader()}
	<div class="text-sm font-semibold">{session.user?.name}</div>
	{#if session.user?.email}<div class="muted truncate text-xs">{session.user.email}</div>{/if}
{/snippet}

{#if session.failed}
	<div class="grid min-h-dvh place-items-center px-4">
		<EmptyState icon={CloudOff} title="Can’t reach fbooks" tone="error">
			Check your connection, then try again.
			{#snippet actions()}
				<button class="btn" onclick={() => session.load()}><RotateCw size={16} /> Try again</button>
			{/snippet}
		</EmptyState>
	</div>
{:else if bare && session.user && !mustAgree && !leaving}
	<main id="main">{@render children()}</main>
{:else if !session.loaded || (!session.user && !isPublic) || (mustAgree && !agreeing) || (leaving && path !== '/leaving')}
	<div class="grid min-h-dvh place-items-center" aria-live="polite">
		<span class="text-2xl opacity-60"><Logo /></span>
	</div>
{:else if !session.user || mustAgree || leaving}
	<!-- Sign-in, invite, terms and leaving pages: no navigation. -->
	<div class="relative min-h-dvh">
		<div class="absolute top-3 right-3">{@render themeButton('icon-btn')}</div>
		<main id="main" class="mx-auto grid min-h-dvh w-[min(26rem,100%-2rem)] content-center py-12">
			{@render children()}
		</main>
	</div>
{:else}
	<div class="shell">
		<aside class="sidebar" aria-label="Main">
			<a class="brand-link px-3 text-[1.45rem]" href="/library" aria-label="fbooks home"><Logo /></a>
			<button class="find" onclick={() => (palette.open = true)} use:tip={{ text: 'Search books and pages', keys: `${mac ? '⌘' : 'Ctrl'} K` }}>
				<SearchIcon size={16} strokeWidth={2} />
				<span>Search</span>
				<kbd>{mac ? '⌘' : 'Ctrl'} K</kbd>
			</button>
			<nav class="mt-3 grid gap-0.5">
				{#each nav as item (item.href)}
					<a class="side-link" href={item.href} aria-current={current(item.href) ? 'page' : undefined}>
						<item.icon size={18} strokeWidth={1.9} />
						{item.label}
					</a>
				{/each}
			</nav>
			<div class="profile mt-auto border-t border-line pt-3">
				<Menu items={profileItems} label="Account" placement="above" header={profileHeader}>
					{#snippet trigger(props)}
						<button class="profile-btn" {...props} aria-label="Account menu for {session.user?.name}">
							<span class="avatar" class:news={inbox.unread} aria-hidden="true">{initial}</span>
							<span class="min-w-0 flex-1 truncate text-left text-sm font-medium">{session.user?.name}</span>
							<ChevronsUpDown size={15} class="text-muted" />
						</button>
					{/snippet}
				</Menu>
			</div>
		</aside>

		<header class="topbar">
			<a class="brand-link text-[1.3rem]" href="/library" aria-label="fbooks home"><Logo /></a>
			<div class="ml-auto flex items-center gap-1">
				<button class="icon-btn" onclick={() => (palette.open = true)} aria-label="Search" use:tip={'Search'}><SearchIcon size={18} /></button>
				<Menu items={profileItems} label="Account" align="end" header={profileHeader}>
					{#snippet trigger(props)}
						<button class="icon-btn" {...props} aria-label="Account menu for {session.user?.name}">
							<span class="avatar small" class:news={inbox.unread} aria-hidden="true">{initial}</span>
						</button>
					{/snippet}
				</Menu>
			</div>
		</header>

		<main id="main" class="content">
			{@render children()}
		</main>
		<CommandPalette />
		<ShortcutsHelp />

		<nav class="tabbar" aria-label="Main">
			{#each nav as item (item.href)}
				<a href={item.href} aria-current={current(item.href) ? 'page' : undefined}>
					<item.icon size={21} strokeWidth={current(item.href) ? 2.2 : 1.8} />
					<span>{item.label}</span>
				</a>
			{/each}
		</nav>
	</div>
{/if}

<!-- Everywhere, the reader included. -->
<ConfirmHost />
<Toaster />

<style>
	.brand-link {
		text-decoration: none;
	}
	:global(.brand-mark) {
		font-family: var(--serif);
		font-weight: 600;
		font-style: italic;
		letter-spacing: -0.02em;
		color: var(--ink);
		text-decoration: none;
	}
	:global(.icon-btn) {
		display: inline-grid;
		place-items: center;
		width: 36px;
		height: 36px;
		border-radius: var(--radius);
		border: 0;
		background: transparent;
		color: var(--muted);
		cursor: pointer;
		transition:
			background-color 0.15s,
			color 0.15s;
	}
	:global(.icon-btn:hover) {
		background: var(--sunken);
		color: var(--ink);
	}
	.find {
		display: flex;
		align-items: center;
		gap: var(--space-8);
		margin-top: var(--space-20);
		height: 38px;
		padding: 0 var(--space-10) 0 var(--space-12);
		border: 1px solid var(--border);
		border-radius: var(--radius);
		background: var(--surface);
		color: var(--muted);
		font: inherit;
		font-size: var(--text-14);
		cursor: pointer;
		transition:
			border-color 0.15s,
			color 0.15s;
	}
	.find:hover {
		border-color: var(--border-strong);
		color: var(--ink);
	}
	.find kbd {
		margin-left: auto;
		font: inherit;
		font-size: var(--text-11);
		padding: var(--space-2) var(--space-6);
		border-radius: var(--radius-xs);
		background: var(--sunken);
	}
	.shell {
		min-height: 100dvh;
	}
	.content {
		position: relative;
		view-transition-name: main;
		width: min(1180px, 100% - 2rem);
		margin-inline: auto;
		padding-block: var(--space-20) calc(5.5rem + env(safe-area-inset-bottom));
	}
	.sidebar {
		display: none;
	}
	.topbar {
		position: sticky;
		top: 0;
		z-index: 10;
		display: flex;
		align-items: center;
		height: 52px;
		padding: 0 var(--space-8) 0 var(--space-16);
		background: color-mix(in srgb, var(--bg) 85%, transparent);
		backdrop-filter: saturate(1.4) blur(12px);
		border-bottom: 1px solid var(--border);
	}
	.tabbar {
		position: fixed;
		inset: auto 0 0 0;
		z-index: 10;
		display: flex;
		justify-content: space-around;
		padding: var(--space-6) var(--space-4) calc(var(--space-6) + env(safe-area-inset-bottom));
		background: color-mix(in srgb, var(--surface) 88%, transparent);
		backdrop-filter: saturate(1.4) blur(14px);
		border-top: 1px solid var(--border);
	}
	.tabbar a {
		flex: 1;
		display: grid;
		justify-items: center;
		gap: var(--space-2);
		min-height: 48px;
		padding-top: var(--space-6);
		font-size: var(--text-11);
		font-weight: 500;
		color: var(--muted);
		text-decoration: none;
		border-radius: var(--radius);
	}
	.tabbar a[aria-current='page'] {
		color: var(--accent);
	}
	.profile :global(.menu-wrap) {
		display: block;
	}
	.profile :global(.pop) {
		width: 100%;
	}
	.profile-btn {
		display: flex;
		align-items: center;
		gap: var(--space-10);
		width: 100%;
		min-height: 44px;
		padding: var(--space-6) var(--space-8);
		border: 0;
		border-radius: var(--radius);
		background: transparent;
		color: var(--ink);
		cursor: pointer;
		transition: background-color 0.15s;
	}
	.profile-btn:hover,
	.profile-btn[aria-expanded='true'] {
		background: var(--sunken);
	}
	.avatar.news {
		position: relative;
	}
	.avatar.news::after {
		content: '';
		position: absolute;
		top: -1px;
		right: -1px;
		width: 9px;
		height: 9px;
		border-radius: 50%;
		background: var(--danger);
		border: 2px solid var(--surface);
	}
	.avatar.small {
		width: 26px;
		height: 26px;
		font-size: var(--text-12);
	}
	.avatar {
		display: grid;
		place-items: center;
		width: 28px;
		height: 28px;
		flex: none;
		border-radius: 50%;
		background: var(--accent-soft);
		color: var(--accent);
		font-size: var(--text-13);
		font-weight: 600;
	}
	.side-link {
		display: flex;
		align-items: center;
		gap: var(--space-12);
		min-height: 38px;
		padding: 0 var(--space-12);
		border: 0;
		border-radius: var(--radius);
		background: transparent;
		color: var(--muted);
		font-size: var(--text-15);
		font-weight: 500;
		text-decoration: none;
		text-align: left;
		cursor: pointer;
		transition:
			background-color 0.12s,
			color 0.12s;
	}
	.side-link:hover {
		background: var(--sunken);
		color: var(--ink);
	}
	.side-link[aria-current='page'] {
		background: var(--accent-soft);
		color: var(--accent);
		font-weight: 600;
	}
	@media (min-width: 900px) {
		.shell {
			display: grid;
			/* minmax(0, …) so wide content (the heatmap, shelves) scrolls inside itself, not the page. */
			grid-template-columns: 232px minmax(0, 1fr);
		}
		.sidebar {
			position: sticky;
			top: 0;
			height: 100dvh;
			display: flex;
			flex-direction: column;
			padding: var(--space-20) var(--space-12) var(--space-12);
			border-right: 1px solid var(--border);
			background: var(--surface);
		}
		.topbar,
		.tabbar {
			display: none;
		}
		.content {
			width: min(1180px, 100% - 4rem);
			padding-block: var(--space-32) var(--space-64);
		}
	}
	.skip:focus {
		position: fixed;
		top: 0.5rem;
		left: 0.5rem;
		width: auto;
		height: auto;
		clip: auto;
		padding: var(--space-8) var(--space-16);
		background: var(--surface);
		z-index: 30;
	}
</style>
