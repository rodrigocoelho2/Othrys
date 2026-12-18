<script>
	import '../app.css';
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import { app, start, logout } from '#lib/store.svelte.js';
	import { nodeColor } from '#lib/format.js';

	let { children } = $props();
	onMount(start);

	const path = $derived(page.url.pathname);
	const firstNode = $derived(app.nodes[0]?.name);
	const nav = $derived([
		{ href: '/', label: 'Overview', active: path === '/' },
		{ href: firstNode ? `/nodes/${firstNode}` : '/', label: 'Containers', active: path.startsWith('/nodes') },
		{ href: '/feed', label: 'Feed', active: path === '/feed' },
		{ href: '/files', label: 'Files', active: path === '/files' },
		{ href: '/terminal', label: 'Terminal', active: path === '/terminal' }
	]);
</script>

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
				{#if item.soon}<span class="soon">soon</span>{/if}
			</a>
		{/each}

		<div class="label" style="padding: 18px 12px 6px">Nodes</div>
		{#each app.nodes as n (n.name)}
			<a class="item" class:active={path === `/nodes/${n.name}`} href={`/nodes/${n.name}`}>
				<span class="dot" style="background: {nodeColor(n.name)}"></span>{n.name}
				<span class="dot" style="margin-left: auto; background: {n.connected ? 'var(--green)' : '#5c6675'}" title={n.connected ? 'connected' : 'offline'}></span>
			</a>
		{/each}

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
	@media (max-width: 899px) {
		.side { flex-direction: row; flex-wrap: wrap; align-items: center; padding: 12px; border-right: 0; border-bottom: 1px solid var(--line-soft); }
		.side .brand { width: 100%; padding: 2px 10px 8px; }
		.side .label, .soon { display: none; }
		.who { width: 100%; margin-top: 6px; padding-top: 10px; }
	}
	.brand { display: flex; align-items: center; gap: 10px; padding: 4px 10px 18px; color: var(--text); text-decoration: none; font: 700 20px var(--display); }
	.item { display: flex; align-items: center; gap: 10px; padding: 9px 12px; border-radius: 8px; color: #b4bdca; text-decoration: none; }
	.item:hover { background: #18202b; color: var(--text); }
	.item.active { background: #18202b; color: #fff; }
	.soon { margin-left: auto; font-size: 10px; color: var(--dim); border: 1px solid var(--line); border-radius: 8px; padding: 1px 6px; }
	.who { margin-top: auto; padding: 14px 12px 0; border-top: 1px solid var(--line-soft); display: flex; align-items: center; gap: 10px; }
	.who img, .avatar { width: 32px; height: 32px; border-radius: 16px; flex: 0 0 32px; }
	.avatar { background: #5865f2; display: flex; align-items: center; justify-content: center; font-weight: 600; }
	.link { background: none; border: 0; padding: 0; color: var(--muted); font: inherit; font-size: 12px; cursor: pointer; }
	.link:hover { color: var(--text); }
	main { flex: 999 1 560px; min-width: 0; padding: 24px 32px 40px; display: flex; flex-direction: column; gap: 20px; }
	@media (max-width: 600px) { main { padding: 18px 16px 32px; } }
	.login { max-width: 420px; margin: 12vh auto; padding: 32px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
</style>
