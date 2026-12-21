<script>
	import { app } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, nodeColor } from '#lib/format.js';
</script>

<svelte:head><title>Othrys — Nodes</title></svelte:head>

<h1 style="font-size: 28px; letter-spacing: -0.02em">Nodes</h1>

<div class="grid">
	{#each app.nodes as n (n.name)}
		{@const m = n.metrics}
		{@const running = n.containers.filter((c) => c.state === 'running').length}
		<a class="card node" href={`/nodes/${n.name}`}>
			<div class="top"><span class="dot" style="background: {nodeColor(n.name)}"></span><span class="name">{n.name}</span><span class="pill" class:on={n.connected}>{n.connected ? 'online' : 'offline'}</span></div>
			<div class="dim sm">{n.info?.hostname ?? ''}{m ? ` · up ${uptime(m.uptime_s)}` : ''} · {running}/{n.containers.length} containers</div>
			{#if m}
				<div class="bars">
					<div><span>CPU</span><span class="mono">{pct(m.cpu_pct)}</span></div>
					<div class="meter"><span style="width: {m.cpu_pct}%; background: {nodeColor(n.name)}"></span></div>
					<div><span>RAM</span><span class="mono">{bytes(m.mem_used)} / {bytes(m.mem_total)}</span></div>
					<div class="meter"><span style="width: {(m.mem_used / m.mem_total) * 100}%; background: {nodeColor(n.name)}"></span></div>
				</div>
			{/if}
		</a>
	{/each}
	{#each app.proxmox?.nodes ?? [] as p (p.name)}
		<a class="card node" href="/proxmox">
			<div class="top"><span class="dot" style="background: #e57000"></span><span class="name">{p.name}</span><span class="pill" class:on={p.online}>{p.online ? 'online' : 'offline'}</span></div>
			<div class="dim sm">Proxmox host · up {uptime(p.uptime)} · {p.guests.filter((g) => g.status === 'running').length}/{p.guests.filter((g) => !g.template).length} guests</div>
			<div class="bars">
				<div><span>CPU</span><span class="mono">{pct(p.cpu * 100)}</span></div>
				<div class="meter"><span style="width: {p.cpu * 100}%; background: #e57000"></span></div>
				<div><span>RAM</span><span class="mono">{bytes(p.mem)} / {bytes(p.maxmem)}</span></div>
				<div class="meter"><span style="width: {p.maxmem ? (p.mem / p.maxmem) * 100 : 0}%; background: #e57000"></span></div>
			</div>
		</a>
	{/each}
</div>

<style>
	.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 14px; }
	.node { padding: 16px; display: flex; flex-direction: column; gap: 8px; color: var(--text); text-decoration: none; }
	.node:hover { border-color: #3a4558; }
	.top { display: flex; align-items: center; gap: 10px; }
	.name { font-weight: 600; font-size: 16px; flex: 1; }
	.sm { font-size: 12.5px; }
	.pill { font-size: 11.5px; font-weight: 600; padding: 3px 9px; border-radius: 11px; background: #1a202b; color: var(--muted); }
	.pill.on { background: #12301f; color: #7fe3b0; }
	.bars { display: flex; flex-direction: column; gap: 6px; font-size: 12px; color: var(--muted); margin-top: 4px; }
	.bars > div:not(.meter) { display: flex; justify-content: space-between; }
	.bars .mono { color: var(--text); }
	.meter { height: 6px; border-radius: 3px; background: #222a36; overflow: hidden; }
	.meter span { display: block; height: 100%; border-radius: 3px; }
</style>
