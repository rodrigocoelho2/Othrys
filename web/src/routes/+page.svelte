<script>
	import { app } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, hostPort, nodeColor, levelColor, greeting, rate } from '#lib/format.js';

	let filter = $state('all');

	const online = $derived(app.nodes.filter((n) => n.connected).length);
	const running = $derived(app.nodes.reduce((a, n) => a + n.containers.filter((c) => c.state === 'running').length, 0));
	const q = $derived(app.query.trim().toLowerCase());
	const svcAll = $derived(app.services.filter((s) => s.kind !== 'link'));
	const services = $derived(
		svcAll
			.filter((s) => filter === 'all' || s.node === filter)
			.filter((s) => !q || s.name.toLowerCase().includes(q) || s.url.toLowerCase().includes(q))
	);
	const down = $derived(svcAll.filter((s) => s.status === 'down').length);
	const linkGroups = $derived.by(() => {
		const groups = new Map();
		for (const l of app.services.filter((s) => s.kind === 'link')) {
			if (q && !l.name.toLowerCase().includes(q)) continue;
			const g = l.group ?? 'Links';
			if (!groups.has(g)) groups.set(g, []);
			groups.get(g).push(l);
		}
		return [...groups.entries()];
	});

	function metricsOf(n) {
		const m = n.metrics;
		if (!m) return [];
		const ram = m.mem_total ? (m.mem_used / m.mem_total) * 100 : 0;
		const out = [
			{ label: 'CPU', value: pct(m.cpu_pct), p: m.cpu_pct, sub: `${n.info?.cpu_cores ?? '?'} cores · load ${m.load[0].toFixed(2)}` },
			{ label: 'RAM', value: `${bytes(m.mem_used)} / ${bytes(m.mem_total)}`, p: ram, sub: m.swap_total ? `swap ${bytes(m.swap_used)}` : 'no swap' }
		];
		for (const d of m.disks.slice(0, 2)) {
			out.push({ label: d.path, value: `${bytes(d.used)} / ${bytes(d.total)}`, p: d.total ? (d.used / d.total) * 100 : 0, sub: `${bytes(d.total - d.used)} free` });
		}
		return out;
	}

	const kindColor = { ok: 'var(--green)', warn: 'var(--yellow)', error: 'var(--red)', action: 'var(--atlas)', info: 'var(--dim)' };
</script>

<svelte:head><title>Othrys — Overview</title></svelte:head>

<div class="top">
	<label class="search">
		<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="5" fill="none" stroke="#98A3B3" stroke-width="1.6" /><path d="M11 11l3.5 3.5" stroke="#98A3B3" stroke-width="1.6" /></svg>
		<span class="sr">Search services</span>
		<input type="search" placeholder="Search services and links…" bind:value={app.query} />
	</label>
	<span class="live" class:off={!app.live}><span class="dot" style="background: {app.live ? 'var(--green)' : 'var(--yellow)'}"></span>{app.live ? 'Live' : 'Reconnecting…'}</span>
</div>

<div>
	<h1 class="hello">{greeting()}, {app.user?.username ?? 'Rodas'}</h1>
	<p class="muted" style="margin: 6px 0 0">
		{online} of {app.nodes.length} node{app.nodes.length === 1 ? '' : 's'} online · {running} containers running{#if down}{' · '}<span style="color: var(--red)">{down} service{down > 1 ? 's' : ''} down</span>{/if}
	</p>
</div>

<div class="nodes">
	{#each app.nodes as n (n.name)}
		{@const color = nodeColor(n.name)}
		<section class="card node">
			<div class="head">
				<div class="icon" style="background: {color}22">
					<svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><rect x="3" y="3" width="14" height="5" rx="1.5" fill="none" stroke={color} stroke-width="1.6" /><rect x="3" y="12" width="14" height="5" rx="1.5" fill="none" stroke={color} stroke-width="1.6" /></svg>
				</div>
				<div style="flex: 1; min-width: 0">
					<div style="display: flex; align-items: center; gap: 8px">
						<h2 style="font-size: 20px">{n.name}</h2>
						{#if n.connected}<span class="pill ok">online</span>{:else}<span class="pill off">offline</span>{/if}
					</div>
					<div class="muted" style="font-size: 13px">{n.info?.cpu_model || 'no data from the agent yet'}</div>
				</div>
				<div class="mono muted" style="text-align: right; font-size: 12px">
					{n.info?.hostname ?? ''}<br />
					{#if n.connected}uptime {uptime(n.metrics?.uptime_s)}{:else if n.last_seen}seen {ago(n.last_seen)}{/if}
				</div>
			</div>
			{#if n.metrics}
				<div class="metrics">
					{#each metricsOf(n) as m (m.label)}
						<div class="metric">
							<div class="mrow"><span>{m.label}</span><span class="mono" style="color: var(--text)">{m.value}</span></div>
							<div class="bar"><div style="width: {Math.min(100, m.p)}%; background: {levelColor(m.p, color)}"></div></div>
							<div class="mono dim" style="font-size: 11px">{m.sub}</div>
						</div>
					{/each}
				</div>
			{:else}
				<p class="dim" style="margin: 0">Waiting for this node's agent.</p>
			{/if}
			<div class="foot">
				<span class="muted" style="margin-right: auto; font-size: 13px">
					{n.containers.filter((c) => c.state === 'running').length} / {n.containers.length} containers
					{#if n.metrics?.temp_c} · {Math.round(n.metrics.temp_c)} °C{/if}
					{#if n.metrics} · ↓ {rate(n.metrics.net_rx_bps)} ↑ {rate(n.metrics.net_tx_bps)}{/if}
				</span>
				{#if n.info?.file_roots?.length}<a class="btn" href={`/files?node=${n.name}`}>Files</a>{/if}
				{#if n.info?.terminal}<a class="btn" href={`/terminal?node=${n.name}`}>Terminal</a>{/if}
				<a class="btn" href={`/nodes/${n.name}`}>Containers</a>
			</div>
		</section>
	{:else}
		<div class="card" style="padding: 20px">No nodes configured. Set OTHRYS_AGENT_TOKENS on the hub.</div>
	{/each}
</div>

<div class="row">
	<section class="card services">
		<div class="shead">
			<h2 style="font-size: 17px">Services</h2>
			<span class="muted" style="font-size: 12px">{svcAll.length} · checked every 30 s</span>
			<div class="chips">
				<button type="button" class="chip" class:on={filter === 'all'} onclick={() => (filter = 'all')}>All</button>
				{#each app.nodes as n (n.name)}
					<button type="button" class="chip" class:on={filter === n.name} style="color: {filter === n.name ? '' : nodeColor(n.name)}" onclick={() => (filter = n.name)}>{n.name}</button>
				{/each}
			</div>
		</div>
		{#if svcAll.length === 0}
			<p class="dim" style="margin: 0">No services yet. Add glance.url labels to containers, a monitor widget in Glance, or a config/services.yaml.</p>
		{/if}
		<div class="tiles">
			{#each services as s (s.url)}
				<a class="tile" href={s.url} target="_blank" rel="noopener noreferrer" title={s.description ?? ''}>
					<div style="display: flex; align-items: center; gap: 6px; min-width: 0">
						<span class="dot" style="background: {s.status === 'up' ? 'var(--green)' : s.status === 'down' ? 'var(--red)' : '#5c6675'}" title={s.status === 'up' ? `up (${s.http_status}, ${s.latency_ms} ms)` : 'not responding'}></span>
						<span class="tname">{s.name}</span>
					</div>
					<span class="mono taddr" style="color: {s.node ? nodeColor(s.node) : 'var(--dim)'}">{hostPort(s.url)}</span>
				</a>
			{/each}
		</div>
	</section>

	<div class="side-col">
	<section class="card feed">
		<h2 style="font-size: 15px">Activity</h2>
		{#each app.activity.slice(0, 12) as a (a.id)}
			<div class="ev">
				<span class="dot" style="margin-top: 6px; background: {kindColor[a.kind] ?? 'var(--dim)'}"></span>
				<div style="min-width: 0">
					<div>{a.text}</div>
					<div class="mono dim" style="font-size: 11px">{ago(a.ts)}{a.node ? ` · ${a.node}` : ''}</div>
				</div>
			</div>
		{:else}
			<p class="dim" style="margin: 0">Nothing yet.</p>
		{/each}
	</section>
	{#if linkGroups.length}
		<section class="card feed">
			<h2 style="font-size: 15px">Links</h2>
			{#each linkGroups as [group, links] (group)}
				<div class="lgroup">
					<div class="label">{group}</div>
					<div class="links">
						{#each links as l (l.url)}
							<a class="lnk" href={l.url} target="_blank" rel="noopener noreferrer" title={l.url}>{l.name}</a>
						{/each}
					</div>
				</div>
			{/each}
		</section>
	{/if}
	</div>
</div>

<style>
	.top { display: flex; flex-wrap: wrap; gap: 12px; align-items: center; }
	.search { flex: 1 1 320px; display: flex; align-items: center; gap: 10px; height: 40px; padding: 0 14px; border-radius: 10px; background: var(--panel); border: 1px solid var(--line); }
	.search input { flex: 1; background: none; border: 0; outline: 0; min-width: 0; }
	.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
	.live { display: inline-flex; align-items: center; gap: 8px; height: 40px; padding: 0 14px; border-radius: 10px; background: #11241b; border: 1px solid #1e4a33; color: #7fe3b0; font-size: 13px; }
	.live.off { background: #2a2412; border-color: #4a3e1e; color: #f7d77a; }
	.hello { font-size: 34px; font-weight: 600; letter-spacing: -0.02em; line-height: 1.15; }
	.nodes { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 460px), 1fr)); gap: 16px; }
	.node { padding: 20px; display: flex; flex-direction: column; gap: 16px; }
	.head { display: flex; align-items: center; gap: 12px; }
	.icon { width: 40px; height: 40px; border-radius: 10px; display: flex; align-items: center; justify-content: center; flex: 0 0 40px; }
	.pill { font-size: 12px; padding: 2px 8px; border-radius: 10px; }
	.pill.ok { background: #11241b; color: #7fe3b0; }
	.pill.off { background: #2a1a1a; color: #ff9c9c; }
	.metrics { display: grid; grid-template-columns: repeat(auto-fit, minmax(130px, 1fr)); gap: 16px; }
	.metric { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
	.mrow { display: flex; justify-content: space-between; gap: 8px; font-size: 12px; color: var(--muted); }
	.mrow span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.foot { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; padding-top: 12px; border-top: 1px solid var(--line-soft); }
	.row { display: flex; flex-wrap: wrap; gap: 16px; align-items: flex-start; }
	.services { flex: 2 1 520px; min-width: 0; padding: 20px; display: flex; flex-direction: column; gap: 14px; }
	.shead { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
	.chips { margin-left: auto; display: flex; gap: 4px; flex-wrap: wrap; }
	.tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(160px, 1fr)); gap: 10px; }
	.tile { display: flex; flex-direction: column; gap: 4px; padding: 12px; border-radius: 10px; background: var(--panel2); border: 1px solid var(--line); text-decoration: none; color: var(--text); min-width: 0; }
	.tile:hover { border-color: #3a4558; color: #fff; }
	.tname { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.taddr { font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.side-col { flex: 1 1 300px; min-width: 0; display: flex; flex-direction: column; gap: 16px; }
	.lgroup { display: flex; flex-direction: column; gap: 6px; }
	.links { display: flex; flex-wrap: wrap; gap: 6px; }
	.lnk { font-size: 12px; padding: 4px 10px; border-radius: 8px; background: var(--panel2); border: 1px solid var(--line); color: var(--text); text-decoration: none; }
	.lnk:hover { border-color: #3a4558; color: #fff; }
	.feed { min-width: 0; padding: 16px; display: flex; flex-direction: column; gap: 12px; }
	.ev { display: flex; gap: 10px; font-size: 13px; line-height: 1.4; }
</style>
