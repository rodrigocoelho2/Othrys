<script>
	import '../app.css';
	import { page, updated } from '$app/state';
	import { beforeNavigate } from '$app/navigation';
	import { onMount } from 'svelte';
	import { app, start, logout } from '#lib/store.svelte.js';
	import { nodeColor } from '#lib/format.js';
	import { toasts, dismiss, ICON } from '#lib/actions.svelte.js';
	import Palette from '#lib/Palette.svelte';

	let { children } = $props();
	onMount(() => {
		start();
		// Install as an app: service workers only run on https (e.g. Tailscale Serve) or localhost.
		if ('serviceWorker' in navigator && window.isSecureContext) navigator.serviceWorker.register('/sw.js').catch(() => {});
	});

	// After an update, the next page you open loads the new version.
	beforeNavigate(({ willUnload, to }) => {
		if (updated.current && !willUnload && to?.url) location.href = to.url.href;
	});

	function shortcut(e) {
		if (e.key.toLowerCase() !== 'k' || e.altKey || e.shiftKey || !(e.metaKey || e.ctrlKey) || !app.loaded || app.unauthorized) return;
		// Ctrl+K means "delete to the end of the line" in a shell.
		if (e.ctrlKey && e.target.closest?.('.xterm')) return;
		e.preventDefault();
		app.palette = !app.palette;
	}

	const path = $derived(page.url.pathname);
	const nav = $derived([
		{ href: '/', label: 'Overview', active: path === '/' },
		{ href: '/stacks', label: 'Stacks', active: path.startsWith('/stacks') },
		...(app.proxmox?.configured ? [{ href: '/proxmox', label: 'Proxmox', active: path === '/proxmox' }] : []),
		{ href: '/health', label: 'Disks & backups', active: path === '/health', badge: app.issues.filter((i) => i.href === '/health').length },
		{ href: '/schedules', label: 'Schedules', active: path === '/schedules', badge: app.issues.filter((i) => i.href === '/schedules').length },
		{ href: '/feed', label: 'Feed', active: path === '/feed' },
		{ href: '/files', label: 'Files', active: path === '/files' },
		{ href: '/terminal', label: 'Terminal', active: path === '/terminal' }
	]);
	// Phone: a tab bar at the bottom; the rest goes in "More".
	const tabs = $derived([
		{ href: '/', label: 'Overview', icon: 'home', active: path === '/' },
		{ href: '/stacks', label: 'Stacks', icon: 'stack', active: path.startsWith('/stacks') },
		{ href: '/nodes', label: 'Nodes', icon: 'server', active: path.startsWith('/nodes') || path === '/proxmox' },
		{ href: '/feed', label: 'Feed', icon: 'feed', active: path === '/feed' }
	]);
	const ICONS = {
		home: 'M4 11 12 4l8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z',
		stack: 'M12 3 3 8l9 5 9-5-9-5zM3 13l9 5 9-5',
		server: 'M5 4h14a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM5 14h14a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1zM8 7h.01M8 17h.01',
		feed: 'M5 5h14M5 10h14M5 15h9M5 20h6',
		more: 'M5 12h.01M12 12h.01M19 12h.01'
	};
	let more = $state(false);
	$effect(() => {
		path;
		more = false;
		app.palette = false;
	});
	const moreActive = $derived(['/files', '/terminal', '/health', '/schedules'].includes(path));
</script>

<svelte:window onkeydown={shortcut} />
<div class="bg" aria-hidden="true"></div>
<div class="shell">
	<nav class="side" aria-label="Main navigation">
		<a class="brand" href="/">
			<svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true"
				><path d="M3 23 L11 8 L15 15 L18 10 L25 23 Z" fill="none" stroke="#FF9F43" stroke-width="2" stroke-linejoin="round" /><circle cx="18" cy="6" r="2" fill="#5AB0FF" /></svg
			>
			<span>Othrys</span>
		</a>
		{#each nav as item (item.label)}
			<a class="item" class:active={item.active} href={item.href}>
				{item.label}
				{#if item.badge}<span class="badge" aria-label="{item.badge} problems">{item.badge}</span>{/if}
			</a>
		{/each}

		<div class="label" style="padding: 18px 12px 6px">Nodes</div>
		{#each app.nodes as n (n.name)}
			<a class="item" class:active={path === `/nodes/${n.name}`} href={`/nodes/${n.name}`}>
				<span class="dot" style="background: {nodeColor(n.name)}"></span>{n.name}
				{#if n.connected}<span class="count" title="containers running">{n.containers.filter((c) => c.state === 'running').length}</span>{:else}<span class="count" style="color: #ff9c9c">offline</span>{/if}
			</a>
		{/each}

		{#if app.loaded && !app.live && !app.unauthorized}<div class="recon" role="status"><span class="dot" style="background: var(--yellow)"></span>Reconnecting…</div>{/if}
		<div class="who">
			{#if app.user}
				{#if app.user.avatar}<img src={app.user.avatar} alt="" width="32" height="32" />{:else}<span class="avatar">{app.user.username[0]}</span>{/if}
				<div style="min-width: 0">
					<div style="font-weight: 600">{app.user.username}</div>
					<button class="link" type="button" onclick={logout}>Sign out</button>
				</div>
			{:else if app.discord}
				<a class="btn" href="/auth/login" style="width: 100%">Sign in with Discord</a>
			{:else}
				<div class="dim" style="font-size: 12px">Read-only mode. Set up Discord sign-in to use actions, files and terminals.</div>
			{/if}
		</div>
	</nav>

	<header class="top">
		<a class="brand" href="/">
			<svg width="26" height="26" viewBox="0 0 28 28" aria-hidden="true"
				><path d="M3 23 L11 8 L15 15 L18 10 L25 23 Z" fill="none" stroke="#FF9F43" stroke-width="2" stroke-linejoin="round" /><circle cx="18" cy="6" r="2" fill="#5AB0FF" /></svg
			>
			<span>Othrys</span>
		</a>
		<span class="live" class:on={app.live} title={app.live ? 'live' : 'reconnecting'}></span>
		{#if app.loaded && !app.unauthorized}
			<button type="button" class="find" aria-label="Search or run a command" onclick={() => (app.palette = true)}><svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICON.search} /></svg></button>
		{/if}
		{#if app.user}
			{#if app.user.avatar}<img class="me" src={app.user.avatar} alt="Signed in as {app.user.username}" width="32" height="32" />{:else}<span class="avatar me">{app.user.username[0]}</span>{/if}
		{:else if app.discord}
			<a class="btn" href="/auth/login" style="height: 34px">Sign in</a>
		{/if}
	</header>

	<main>
		{#if !app.loaded}
			<p class="muted">Loading…</p>
		{:else if app.error}
			<div class="card" style="padding: 20px">{app.error}</div>
		{:else if app.unauthorized}
			<div class="card login">
				<h1>Othrys</h1>
				<p class="muted">Sign in with Discord to see the homelab.</p>
				<a class="btn primary" href="/auth/login">Sign in with Discord</a>
			</div>
		{:else}
			{@render children()}
		{/if}
	</main>

	<nav class="tabbar" aria-label="Main">
		{#each tabs as t (t.label)}
			<a href={t.href} class:on={t.active} aria-current={t.active ? 'page' : undefined}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[t.icon]} /></svg>
				{t.label}
			</a>
		{/each}
		<button type="button" class:on={moreActive || more} aria-expanded={more} aria-controls="more-sheet" onclick={() => (more = !more)}>
			<svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS.more} style="stroke-width: 3" /></svg>
			More
			{#if app.issues.length}<span class="badge tab">{app.issues.length}</span>{/if}
		</button>
	</nav>
	{#if app.palette}<Palette />{/if}
	<div class="toasts" role="status" aria-live="polite">
		{#each toasts as t (t.id)}
			<button type="button" class="toast" class:bad={!t.ok} title="Dismiss" onclick={() => dismiss(t.id)}>{t.text}</button>
		{/each}
	</div>
	{#if more}
		<button type="button" class="scrim" aria-label="Close the menu" onclick={() => (more = false)}></button>
		<div class="sheet" id="more-sheet" role="dialog" aria-label="More">
			<a class="item" href="/health">Disks & backups {#if app.issues.filter((i) => i.href !== '/schedules').length}<span class="badge">{app.issues.filter((i) => i.href !== '/schedules').length}</span>{/if}</a>
			<a class="item" href="/schedules">Schedules {#if app.issues.filter((i) => i.href === '/schedules').length}<span class="badge">{app.issues.filter((i) => i.href === '/schedules').length}</span>{/if}</a>
			{#if app.proxmox?.configured}<a class="item" href="/proxmox">Proxmox</a>{/if}
			<a class="item" href="/files">Files</a>
			<a class="item" href="/terminal">Terminal</a>
			<div class="who" style="margin-top: 8px">
				{#if app.user}
					<div style="flex: 1; min-width: 0; font-weight: 600">{app.user.username}</div>
					<button class="btn" type="button" onclick={logout}>Sign out</button>
				{:else if app.discord}
					<a class="btn primary" href="/auth/login" style="width: 100%">Sign in with Discord</a>
				{:else}
					<div class="dim" style="font-size: 12px">Read-only mode.</div>
				{/if}
			</div>
		</div>
	{/if}
</div>

<style>
	/* Moving grid, like Dexo's: two line layers drifting diagonally, fading out towards the bottom. */
	.bg {
		position: fixed; inset: -48px; z-index: 0; pointer-events: none;
		background:
			repeating-linear-gradient(0deg, rgba(130, 150, 185, 0.11) 0 1px, transparent 1px 48px),
			repeating-linear-gradient(90deg, rgba(130, 150, 185, 0.11) 0 1px, transparent 1px 48px);
		-webkit-mask-image: radial-gradient(ellipse 90% 75% at 55% 0%, #000 35%, transparent 100%);
		mask-image: radial-gradient(ellipse 90% 75% at 55% 0%, #000 35%, transparent 100%);
		animation: drift 14s linear infinite;
		will-change: transform;
	}
	@keyframes drift { to { transform: translate(48px, 48px); } }
	:global(body)::before {
		content: ''; position: fixed; inset: 0; z-index: 0; pointer-events: none;
		background: linear-gradient(118deg, transparent 0 58%, rgba(90, 120, 190, 0.05) 58% 70%, transparent 70%);
	}
	@media (prefers-reduced-motion: reduce) { .bg { animation: none; } }
	.shell { position: relative; z-index: 1; min-height: 100vh; display: flex; flex-wrap: wrap; }
	.side {
		flex: 1 1 232px; max-width: 100%; padding: 20px 14px; background: rgba(15, 19, 26, 0.82); backdrop-filter: blur(2px);
		border-right: 1px solid var(--line-soft); display: flex; flex-direction: column; gap: 4px;
	}
	@media (min-width: 900px) { .side { max-width: 232px; min-height: 100vh; position: sticky; top: 0; align-self: flex-start; height: 100vh; } }
	@media (min-width: 761px) and (max-width: 899px) {
		.side { flex-direction: row; flex-wrap: wrap; align-items: center; padding: 12px; border-right: 0; border-bottom: 1px solid var(--line-soft); }
		.side .brand { width: 100%; padding: 2px 10px 8px; }
		.side .label { display: none; }
		.side .who { width: 100%; margin-top: 6px; padding-top: 10px; }
	}
	.count { margin-left: auto; font: 500 11px var(--mono); color: var(--dim); }
	.recon { margin-top: auto; padding: 10px 12px; display: flex; align-items: center; gap: 8px; font-size: 13px; color: #f7d77a; }
	.recon + .who { margin-top: 0; }
	.toasts { position: fixed; z-index: 60; right: 24px; bottom: 24px; display: flex; flex-direction: column; align-items: flex-end; gap: 8px; pointer-events: none; }
	.toast { pointer-events: auto; max-width: min(440px, calc(100vw - 28px)); padding: 12px 16px; border-radius: 12px; border: 1px solid #1e4a33; background: #11241b; color: #9becc4; font: 14px/1.4 Inter, sans-serif; text-align: left; overflow-wrap: anywhere; cursor: pointer; box-shadow: 0 14px 34px rgba(0, 0, 0, 0.5); }
	.toast.bad { border-color: #6b2f2f; background: #2e1818; color: #ffc4c4; }
	/* Phone: top bar + bottom tab bar instead of the sidebar. */
	.top, .tabbar, .sheet, .scrim { display: none; }
	@media (max-width: 760px) {
		.side { display: none; }
		.top {
			display: flex; align-items: center; gap: 10px; position: sticky; top: 0; z-index: 20; width: 100%;
			padding: calc(10px + env(safe-area-inset-top)) 16px 10px; background: rgba(11, 14, 19, 0.92); backdrop-filter: blur(6px);
			border-bottom: 1px solid var(--line-soft);
		}
		.top .brand { padding: 0; margin-right: auto; font-size: 19px; }
		.toasts { left: 14px; right: 14px; bottom: calc(76px + env(safe-area-inset-bottom)); align-items: stretch; }
		.find { width: 44px; height: 44px; margin: -4px 0; border-radius: 11px; border: 1px solid #2c3544; background: var(--panel); color: #c9d1dc; display: flex; align-items: center; justify-content: center; cursor: pointer; }
		.find svg { width: 19px; height: 19px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; }
		.live { width: 8px; height: 8px; border-radius: 4px; background: #5c6675; }
		.live.on { background: var(--green); }
		.me { width: 32px; height: 32px; border-radius: 16px; }
		main { padding: 16px 14px calc(92px + env(safe-area-inset-bottom)); gap: 16px; }
		.tabbar {
			display: flex; position: fixed; left: 0; right: 0; bottom: 0; z-index: 30;
			padding: 0 6px env(safe-area-inset-bottom); background: rgba(15, 19, 26, 0.96); backdrop-filter: blur(8px);
			border-top: 1px solid var(--line-soft);
		}
		.tabbar a, .tabbar button {
			flex: 1; position: relative; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 4px;
			height: 62px; color: var(--muted); text-decoration: none; font: 500 11px var(--sans, Inter, sans-serif); background: none; border: 0; cursor: pointer;
		}
		.tabbar svg { width: 22px; height: 22px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
		.tabbar .on { color: var(--text); }
		.tabbar .on svg { stroke: #5ab0ff; }
		.badge.tab { position: absolute; top: 6px; left: calc(50% + 6px); margin: 0; }
		.scrim { display: block; position: fixed; inset: 0; z-index: 25; background: #0008; border: 0; }
		.sheet {
			display: flex; flex-direction: column; gap: 2px; position: fixed; left: 8px; right: 8px; z-index: 28;
			bottom: calc(70px + env(safe-area-inset-bottom)); padding: 10px; border-radius: 16px; background: var(--panel); border: 1px solid var(--line);
			box-shadow: 0 -10px 30px #0009;
		}
		.sheet .item { padding: 13px 12px; font-size: 15px; }
		.sheet .who { border-top: 1px solid var(--line-soft); padding: 12px 4px 2px; }
	}
	.badge { margin-left: auto; min-width: 18px; height: 18px; padding: 0 5px; border-radius: 9px; background: #8a5a12; color: #fff3d6; font-size: 11px; font-weight: 600; display: inline-flex; align-items: center; justify-content: center; }
	.brand { display: flex; align-items: center; gap: 10px; padding: 4px 10px 18px; color: var(--text); text-decoration: none; font: 700 20px var(--display); }
	.item { display: flex; align-items: center; gap: 10px; padding: 9px 12px; border-radius: 8px; color: #b4bdca; text-decoration: none; }
	.item:hover { background: #18202b; color: var(--text); }
	.item.active { background: #18202b; color: #fff; }
		.who { margin-top: auto; padding: 14px 12px 0; border-top: 1px solid var(--line-soft); display: flex; align-items: center; gap: 10px; }
	.who img, .avatar { width: 32px; height: 32px; border-radius: 16px; flex: 0 0 32px; }
	.avatar { background: #5865f2; display: flex; align-items: center; justify-content: center; font-weight: 600; }
	.link { background: none; border: 0; padding: 0; color: var(--muted); font: inherit; font-size: 12px; cursor: pointer; }
	.link:hover { color: var(--text); }
	main { flex: 999 1 560px; min-width: 0; padding: 24px 32px 40px; display: flex; flex-direction: column; gap: 20px; }
	@media (max-width: 600px) { main { padding: 18px 16px 32px; } }
	.login { max-width: 420px; margin: 12vh auto; padding: 32px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
</style>
