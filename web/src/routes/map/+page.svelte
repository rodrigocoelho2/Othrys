<script>
	import { onMount } from 'svelte';
	import { app } from '#lib/store.svelte.js';
	import { ago } from '#lib/format.js';
	import { toast } from '#lib/actions.svelte.js';
	import { read, place, fallback, COLORS } from '#lib/maplayout.js';
	import Cable from '#lib/Cable.svelte';
	import MapMachine from '#lib/MapMachine.svelte';

	let data = $state.raw(null);
	let error = $state('');
	let wide = $state(1144);
	let dialog = $state();
	let sending = $state(false);
	let moving = $state(true);
	let saved = {};
	try {
		moving = localStorage.getItem('cronos.motion') !== 'off';
		saved = JSON.parse(localStorage.getItem('cronos.map') ?? '{}');
	} catch {}
	const layers = $state({ wifi: true, public: true, backup: true, data: true, ...saved });

	async function load() {
		try {
			const r = await fetch('/api/map');
			if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
			data = await r.json();
			error = '';
		} catch (e) {
			error = e.message;
		}
	}
	onMount(() => {
		load();
		const t = setInterval(() => document.visibilityState === 'visible' && load(), 60_000);
		return () => clearInterval(t);
	});

	const names = $derived(app.nodes.map((n) => n.name).join(','));
	const map = $derived.by(() => {
		if (!data) return null;
		const file = data.file ?? fallback(names.split(',').filter(Boolean).map((name) => ({ name })));
		try {
			return read(file, data.nodes, data.proxmox_host);
		} catch {
			return null;
		}
	});
	const W = $derived(Math.min(1720, Math.max(1080, wide)));
	const at = $derived(map ? place(map, W) : null);
	const devices = $derived(map ? [...map.devices.values()].filter((d) => d.role !== 'internet' && d.role !== 'cloud') : []);

	/** up, down, or null when nobody can tell. */
	function status(d) {
		if (d.role === 'internet') return data.internet_ms === null ? 'down' : 'up';
		if (d.node) return app.nodes.find((n) => n.name === d.node)?.connected ? 'up' : 'down';
		if (d.proxmox && app.proxmox?.configured) return app.proxmox.ok ? 'up' : 'down';
		const r = data.reach?.[d.id];
		return r ? (r.up ? 'up' : 'down') : null;
	}
	const checked = $derived(data && map ? [...map.devices.values()].filter((d) => status(d) !== null) : []);
	const silent = $derived(checked.filter((d) => status(d) === 'down'));
	const href = (d) => (d.node ? `/nodes/${encodeURIComponent(d.node)}` : d.proxmox && app.proxmox?.configured ? '/proxmox' : d.url || null);
	const out = (h) => /^https?:/.test(h ?? '');
	const DOT = { up: 'var(--green)', down: '#5c6675' };
	const LAYERS = $derived(
		[
			{ id: 'wifi', label: 'Wi-Fi', on: map?.wifi.size > 0 },
			{ id: 'public', label: 'Public path', on: map?.flows.some((f) => f.kind === 'public') },
			{ id: 'backup', label: 'Backups', on: map?.flows.some((f) => f.kind === 'backup') },
			{ id: 'data', label: 'Other data', on: map?.flows.some((f) => f.kind === 'data') }
		].filter((l) => l.on)
	);
	const shown = (id) => {
		const f = map.flows.filter((f) => f.from === id || f.to === id);
		return !map.clouds.includes(id) || !f.length || f.some((x) => layers[x.kind]);
	};
	function toggle(k) {
		layers[k] = !layers[k];
		try {
			localStorage.setItem('cronos.map', JSON.stringify(layers));
		} catch {}
	}
	function motion() {
		moving = !moving;
		try {
			localStorage.setItem('cronos.motion', moving ? 'on' : 'off');
		} catch {}
	}

	async function upload(e) {
		const f = e.currentTarget.files?.[0];
		e.currentTarget.value = '';
		if (!f) return;
		sending = true;
		try {
			const text = await f.text();
			read(JSON.parse(text)); // a file this page can't draw is not worth saving
			const r = await fetch('/api/map', { method: 'PUT', headers: { 'X-Othrys': '1', 'Content-Type': 'application/json' }, body: text });
			if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
			await load();
			dialog.close();
			toast('Map updated');
		} catch (err) {
			toast(err instanceof SyntaxError || err instanceof TypeError ? 'This is not a homelab-diagram file (.homelab.json)' : err.message, false);
		}
		sending = false;
	}
	const FLOW = { public: 'Public path', backup: 'Backups', data: 'Data' };
	const GLOBE = 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18';
	const CLOUD = 'M7 18a4.5 4.5 0 0 1-.4-9A6 6 0 0 1 18 10.5 3.8 3.8 0 0 1 17.5 18z';
	const SCREEN = 'M3 5h18v11H3zM9 20h6M12 16v4';
	const about = (d) => (d.role === 'internet' ? [d.about, data.internet_ms ? `${data.internet_ms} ms` : 'not answering'].filter(Boolean).join(', ') : d.about);
</script>

<svelte:head><title>Cronos — Map</title></svelte:head>

{#snippet ports(d)}
	{#if d.ports.length}
		<span class="ports">{#each d.ports.slice(0, 8) as p (p.id)}<span class="port {p.use ?? ''}" class:tiny={(p.label ?? '').length > 2}>{p.label ?? ''}</span>{/each}{#if d.ports.length > 8}<span class="port">+</span>{/if}</span>
	{/if}
{/snippet}
{#snippet body(d)}
	{#if d.role === 'machine'}<MapMachine {d} />
	{:else if d.role === 'net'}
		<span class="line">{#if status(d)}<span class="dot8" style="background: {DOT[status(d)]}"></span>{/if}<b>{d.name}</b><span class="right">{d.about}</span></span>
		{@render ports(d)}
	{:else}
		<svg class="gl" viewBox="0 0 24 24" aria-hidden="true"><path d={d.role === 'internet' ? GLOBE : d.role === 'cloud' ? CLOUD : SCREEN} /></svg>
		<span class="two"><b>{d.name}{#if d.role === 'simple' && status(d)}<span class="dot8" style="background: {DOT[status(d)]}"></span>{/if}</b><span>{about(d)}</span></span>
	{/if}
{/snippet}
{#snippet chip(id)}
	{@const d = map.devices.get(id)}
	<span class="wchip" title={d.about}>{#if status(d)}<span class="dot8" style="background: {DOT[status(d)]}"></span>{/if}{d.name}</span>
{/snippet}
{#snippet branch(id)}
	{@const d = map.devices.get(id)}
	{@const h = href(d)}
	{@const kids = map.kids.get(id) ?? []}
	<svelte:element this={h ? 'a' : 'div'} class="pdev {d.role}" href={h || undefined} target={out(h) ? '_blank' : undefined} rel={out(h) ? 'noopener noreferrer' : undefined}>
		{#if d.role === 'machine'}<MapMachine {d} compact />
		{:else}<span class="line">{#if d.role === 'internet'}<svg class="gl" viewBox="0 0 24 24" aria-hidden="true"><path d={GLOBE} /></svg>{:else if status(d)}<span class="dot8" style="background: {DOT[status(d)]}"></span>{/if}<b>{d.name}</b><span class="right">{d.ip || about(d)}</span></span>{/if}
		{#if layers.wifi && map.wifi.get(id)}<span class="wchips">{#each map.wifi.get(id) as c (c)}{@render chip(c)}{/each}</span>{/if}
		{#if map.up.get(id)?.speed && at.cables.find((c) => c.id === id)?.slow}<span class="slow">Linked at {at.cables.find((c) => c.id === id).note}, check the cable</span>{/if}
	</svelte:element>
	{#if kids.length === 1}
		<div class="wire"></div>
		{@render branch(kids[0])}
	{:else if kids.length}
		<div class="kids">{#each kids as k (k)}<div class="kid">{@render branch(k)}</div>{/each}</div>
	{/if}
{/snippet}

<div class="head">
	<h1 class="ptitle">Map</h1>
	{#if map}<span class="sub muted">{devices.length} devices{checked.length ? (silent.length ? `, ${silent.map((d) => d.name).join(', ')} not answering` : ', all that can be checked are up') : ''}</span>{/if}
	{#if map}
		<div class="tools">
			{#each LAYERS as l (l.id)}<button type="button" class="layer" class:on={layers[l.id]} aria-pressed={layers[l.id]} onclick={() => toggle(l.id)}><span class="key" style="background: {COLORS[l.id]}"></span>{l.label}</button>{/each}
			<button type="button" class="layer wideonly" onclick={motion}>{moving ? 'Pause motion' : 'Resume motion'}</button>
			<button type="button" class="btn" onclick={() => dialog.showModal()}>{data.file ? 'Edit diagram' : 'Add your diagram'}</button>
		</div>
	{/if}
</div>

{#if error}
	<div class="card" style="padding: 16px 18px; color: #ffc4c4">Couldn't load the map: {error}</div>
{:else if !data}
	<p class="muted">Checking who answers…</p>
{:else if !map}
	<div class="card" style="padding: 18px">Cronos can't draw this diagram. Load another file with Edit diagram.</div>
{:else}
	{#if !data.file}<div class="card" style="padding: 14px 18px; color: var(--muted)">These are only the nodes Cronos knows. Add a homelab-diagram file to see the router, the switch, the cables and everything else.</div>{/if}
	<div class="wrap" class:still={!moving} bind:clientWidth={wide}>
		<div class="canvas" style="width: {at.width}px; height: {at.height}px">
			<svg width={at.width} height={at.height}>
				{#each at.cables as c (c.id)}
					{@const d = map.devices.get(c.id)}
					<Cable x1={c.x1} y1={c.y1} x2={c.x2} y2={c.y2} down color={c.color} width={c.width} live={!c.loose && status(d) !== 'down'} dash={c.loose ? '3 7' : ''} label="Cable from {map.devices.get(map.up.get(c.id).parent).name} to {d.name}{c.note ? `, ${c.note}` : ''}" />
				{/each}
				{#if layers.wifi}{#each at.wifi as f (f.provider)}<Cable {...f.cable} color={COLORS.wifi} width={2.5} live label="Wi-Fi from {map.devices.get(f.provider).name}" />{/each}{/if}
				{#each at.flows.filter((f) => layers[f.kind]) as f (f.id)}<Cable x1={f.x1} y1={f.y1} x2={f.x2} y2={f.y2} down={f.down} bow={f.bow} color={f.color} width={2.5} live arrow label="{FLOW[f.kind]}: {map.devices.get(f.from).name} to {map.devices.get(f.to).name}, {f.label}" />{/each}
			</svg>
			{#each [...at.box].filter(([id]) => shown(id)) as [id, b] (id)}
				{@const d = map.devices.get(id)}
				{@const h = href(d)}
				<svelte:element this={h ? 'a' : 'div'} class="dev {d.role}" style="left: {b.x}px; top: {b.y}px; width: {b.w}px; height: {b.h}px" href={h || undefined} target={out(h) ? '_blank' : undefined} rel={out(h) ? 'noopener noreferrer' : undefined}>{@render body(d)}</svelte:element>
			{/each}
			{#if layers.wifi}
				{#each at.wifi as f (f.provider)}
					<div class="dev wifi" style="left: {f.box.x}px; top: {f.box.y}px; width: {f.box.w}px; height: {f.box.h}px"><span><b>Wi-Fi</b> <span class="muted" style="font-size: 13px">{f.ids.length} device{f.ids.length === 1 ? '' : 's'}</span></span><span class="wgrid">{#each f.ids as i (i)}{@render chip(i)}{/each}</span></div>
				{/each}
			{/if}
			{#each at.cables.filter((c) => c.note) as c (c.id)}<span class="cnote" class:slow={c.slow} style="left: {c.x2 + 12}px; top: {c.y2 - (c.slow ? 42 : 24)}px">{c.note}{#if c.slow}<br />check the cable{/if}</span>{/each}
			{#each at.flows.filter((f) => layers[f.kind] && f.label) as f (f.id)}<span class="fnote" class:center={f.center} class:end={f.end} style="left: {f.lx}px; top: {f.ly}px; color: {f.color}">{f.label}</span>{/each}
		</div>
	</div>
	<div class="phone">
		{#if map.root}{@render branch(map.root)}{/if}
		{#if at.flows.some((f) => layers[f.kind])}
			<section class="card travels"><h2>What travels</h2>{#each at.flows.filter((f) => layers[f.kind]) as f (f.id)}<div class="trip"><span class="key" style="background: {f.color}"></span><span>{map.devices.get(f.from).name} to {map.devices.get(f.to).name}<span class="muted">{f.label}</span></span></div>{/each}</section>
		{/if}
	</div>

	{#each map.overlays as o (o.id)}
		<section class="card over"><h2>{o.name}</h2><div class="members">{#each o.members as d (d.id)}<span class="wchip">{d.name}{#if d.ip}<span class="mono dim" style="font-size: 12px">{d.ip}</span>{/if}</span>{/each}</div></section>
	{/each}
	{#if data.file}<p class="dim foot">Cables come from your diagram, saved {ago(data.updated)}. What is up, the containers and the disks are live.</p>{/if}
{/if}

<dialog bind:this={dialog} aria-labelledby="edit-title" onclick={(e) => e.target === dialog && dialog.close()}>
	<div class="dbody">
		<h2 id="edit-title">Edit the diagram</h2>
		<p class="muted">The map is drawn from a homelab-diagram file. Change it there, then load it here again.</p>
		<ol>
			{#if data?.file}<li><span>Download the current file</span><a class="btn" href="/api/map/file" download="cronos.homelab.json">Download</a></li>{/if}
			<li><span>Open it in homelab-diagram and make your changes</span><a class="btn" href="https://goblinmine.github.io/homelab-diagram/" target="_blank" rel="noopener noreferrer">Open the editor</a></li>
			<li><span>Load the file you saved</span>
				{#if app.actionsEnabled}<label class="btn primary">{sending ? 'Loading…' : 'Choose file'}<input type="file" accept=".json,application/json" disabled={sending} onchange={upload} /></label>{:else}<span class="dim">Sign in to load a file</span>{/if}</li>
		</ol>
		<button type="button" class="btn" style="align-self: flex-end" onclick={() => dialog.close()}>Close</button>
	</div>
</dialog>

<style>
	.tools { margin-left: auto; display: flex; flex-wrap: wrap; gap: 8px; }
	.layer { min-height: 36px; padding: 0 13px; border-radius: 9px; border: 1px solid #2c3544; background: transparent; color: var(--muted); font: 13px Inter, sans-serif; cursor: pointer; display: inline-flex; align-items: center; gap: 8px; }
	.layer:hover { color: var(--text); }
	.layer.on { background: #1f2a38; color: #fff; }
	.layer:not(.on) .key { opacity: 0.4; }
	.key { width: 14px; height: 4px; border-radius: 2px; }
	.tools .btn { height: 36px; }
	.wrap { border: 1px solid var(--line); border-radius: 14px; background: #10151d; overflow-x: auto; min-width: 0; }
	.canvas { position: relative; margin: 0 auto; }
	.canvas > svg { position: absolute; inset: 0; overflow: visible; }
	.dev { position: absolute; border: 1px solid #2c3544; border-radius: 13px; background: #171d27; color: var(--text); text-decoration: none; display: flex; align-items: center; gap: 12px; padding: 0 16px; }
	a.dev:hover, a.pdev:hover { border-color: var(--atlas); color: var(--text); }
	.dev.machine { flex-direction: column; align-items: stretch; gap: 11px; padding: 16px; }
	.dev.net { flex-direction: column; align-items: stretch; justify-content: center; gap: 13px; }
	.dev.wifi { flex-direction: column; align-items: stretch; gap: 9px; padding: 12px 14px; }
	.line { display: flex; align-items: center; gap: 9px; min-width: 0; }
	b { font-weight: 600; }
	.right { margin-left: auto; font-size: 13px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.dot8 { display: inline-block; width: 8px; height: 8px; border-radius: 4px; flex: 0 0 8px; }
	.two { min-width: 0; display: flex; flex-direction: column; }
	.two b { display: flex; align-items: center; gap: 8px; }
	.two > span { font-size: 13px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.gl { flex: 0 0 26px; width: 26px; height: 26px; fill: none; stroke: var(--muted); stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; }
	.ports { display: flex; gap: 5px; }
	.port { width: 32px; height: 28px; border-radius: 5px; background: #242c39; color: var(--muted); font: 500 11px var(--mono); display: flex; align-items: center; justify-content: center; overflow: hidden; }
	.port.tiny { font-size: 9.5px; letter-spacing: -0.03em; }
	.port.on { background: var(--atlas); color: #08121d; } .port.slow { background: var(--yellow); color: #1a1505; }
	.wgrid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px; }
	.wchip { min-height: 34px; padding: 0 10px; border-radius: 8px; background: #1f2734; display: flex; align-items: center; gap: 8px; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.cnote, .fnote { position: absolute; font-size: 13px; line-height: 18px; white-space: nowrap; color: #9ccfff; pointer-events: none; }
	.cnote.slow, .slow { color: var(--yellow); }
	.fnote.center { transform: translateX(-50%); }
	.fnote.end { transform: translateX(-100%); }
	.over { padding: 14px 18px; display: flex; flex-wrap: wrap; align-items: center; gap: 10px 18px; }
	.over h2 { font-size: 15px; }
	.members, .wchips { display: flex; flex-wrap: wrap; gap: 6px; }
	.foot { margin: 0; font-size: 13px; }
	.phone { display: none; }
	dialog { width: min(520px, calc(100vw - 24px)); padding: 0; border: 1px solid var(--line); border-radius: 14px; background: var(--panel); color: var(--text); }
	dialog::backdrop { background: rgba(5, 7, 10, 0.68); }
	.dbody { padding: 20px; display: flex; flex-direction: column; gap: 14px; }
	.dbody h2 { font-size: 18px; } .dbody p { margin: 0; }
	ol { margin: 0; padding: 0; list-style: none; display: flex; flex-direction: column; }
	li { padding: 12px 0; border-top: 1px solid var(--line-soft); display: flex; align-items: center; justify-content: space-between; gap: 14px; }
	li .btn { height: 40px; flex: none; }
	input[type='file'] { position: absolute; width: 1px; height: 1px; opacity: 0; }
	label.btn:focus-within, button:focus-visible, a:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; }

	@media (max-width: 760px) {
		.wrap, .wideonly { display: none; }
		.tools { margin-left: 0; width: 100%; }
		.tools .btn { flex: 1; height: 40px; } .layer { min-height: 40px; }
		.phone { display: flex; flex-direction: column; }
		.pdev { padding: 13px 14px; border: 1px solid #2c3544; border-radius: 12px; background: var(--panel); color: var(--text); text-decoration: none; display: flex; flex-direction: column; gap: 10px; }
		.pdev .gl { width: 20px; height: 20px; flex-basis: 20px; }
		.pdev .right { font: 500 12px var(--mono); }
		.wire { width: 3px; height: 22px; margin-left: 26px; background: var(--atlas); }
		.kids { margin-left: 14px; padding: 12px 0 0 14px; border-left: 3px solid var(--atlas); display: flex; flex-direction: column; gap: 12px; }
		.slow { font-size: 13px; }
		.travels { margin-top: 20px; padding: 14px; display: flex; flex-direction: column; gap: 12px; } .travels h2 { font-size: 15px; }
		.trip { display: flex; align-items: baseline; gap: 12px; } .trip .key { flex: 0 0 14px; } .trip .muted { display: block; font-size: 13px; }
	}
</style>
