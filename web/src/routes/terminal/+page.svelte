<script>
	import { page } from '$app/state';
	import { app } from '#lib/store.svelte.js';
	import { nodeColor } from '#lib/format.js';
	import Term from '#lib/Term.svelte';

	const nodes = $derived(app.nodes.filter((n) => n.info?.terminal && n.connected));

	let seq = 0;
	let tabs = $state([]);
	let current = $state(null);

	function add(node, container = null) {
		const id = ++seq;
		tabs.push({ id, node, container, status: 'connecting' });
		current = id;
	}

	function close(id) {
		const i = tabs.findIndex((t) => t.id === id);
		tabs.splice(i, 1);
		if (current === id) current = tabs[Math.max(0, i - 1)]?.id ?? null;
	}

	// /terminal?node=prometheus&container=sonarr opens that one straight away.
	let started = false;
	$effect(() => {
		if (started || !app.user) return;
		const node = page.url.searchParams.get('node') ?? nodes[0]?.name;
		if (!node || !app.nodes.some((n) => n.name === node)) return;
		started = true;
		add(node, page.url.searchParams.get('container'));
	});

	const statusColor = { connecting: 'var(--yellow)', open: 'var(--green)', closed: '#5c6675' };
</script>

<svelte:head><title>Cronos — Terminal</title></svelte:head>

<div class="top">
	<h1 class="ptitle" style="margin-right: auto">Terminal</h1>
	{#if app.user}
		{#each nodes as n (n.name)}
			<button type="button" class="btn" onclick={() => add(n.name)}><span class="dot" style="background: {nodeColor(n.name)}"></span>New shell on {n.name}</button>
		{/each}
	{/if}
</div>

{#if !app.user}
	<div class="card msg">
		{app.discord ? 'Sign in with Discord to open a terminal.' : 'Terminals need Discord sign-in. Set DISCORD_CLIENT_ID, DISCORD_CLIENT_SECRET and OTHRYS_DISCORD_ALLOWED_IDS on the hub.'}
		{#if app.discord}<a class="btn primary" href="/auth/login">Sign in with Discord</a>{/if}
	</div>
{:else if tabs.length === 0}
	<div class="card msg">
		{nodes.length ? 'Open a shell on a node, or a console from a container on its node page.' : 'No node with a terminal is online.'}
	</div>
{:else}
	<section class="card term">
		<div class="tabs" role="tablist" aria-label="Terminal sessions">
			{#each tabs as t (t.id)}
				<div class="tab" class:on={t.id === current}>
					<button type="button" role="tab" aria-selected={t.id === current} class="tlabel mono" onclick={() => (current = t.id)}>
						<span class="dot" style="background: {statusColor[t.status]}"></span>
						{t.container ? `${t.container} · ${t.node}` : `shell · ${t.node}`}
					</button>
					<button type="button" class="x" aria-label="Close session" onclick={() => close(t.id)}>×</button>
				</div>
			{/each}
			<span class="dim hint">Every session is recorded in Activity</span>
		</div>
		<div class="screens">
			{#each tabs as t (t.id)}
				<div class="screen" class:hidden={t.id !== current}>
					<Term node={t.node} container={t.container} active={t.id === current} onstatus={(s) => (t.status = s)} />
				</div>
			{/each}
		</div>
	</section>
{/if}

<style>
	.top { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }
	.msg { padding: 20px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
	.term { overflow: hidden; display: flex; flex-direction: column; }
	.tabs { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; padding: 8px 10px; border-bottom: 1px solid var(--line); }
	.tab { display: flex; align-items: center; border-radius: 7px; }
	.tab.on { background: #222a36; }
	.tlabel { display: flex; align-items: center; gap: 8px; height: 30px; padding: 0 6px 0 10px; border: 0; background: none; color: var(--muted); font-size: 12px; cursor: pointer; }
	.tab.on .tlabel { color: var(--text); }
	.x { width: 24px; height: 24px; border: 0; background: none; color: var(--dim); cursor: pointer; border-radius: 5px; font-size: 15px; }
	.x:hover { color: var(--text); background: #2c3544; }
	.hint { margin-left: auto; font-size: 11px; }
	.screens { height: calc(100vh - 210px); min-height: 360px; }
	.screen { width: 100%; height: 100%; }
	.screen.hidden { display: none; }
	/* Phone: end above the tab bar, so the last lines and the row of keys stay in view. */
	@media (max-width: 760px) {
		.hint { display: none; }
		.screens { height: calc(100dvh - 320px - env(safe-area-inset-top) - env(safe-area-inset-bottom)); min-height: 260px; }
	}
</style>
