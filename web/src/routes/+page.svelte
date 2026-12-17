<script>
	import { app } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, hostPort, nodeColor, levelColor, greeting, rate } from '#lib/format.js';

	let filter = $state('todos');

	const online = $derived(app.nodes.filter((n) => n.connected).length);
	const running = $derived(app.nodes.reduce((a, n) => a + n.containers.filter((c) => c.state === 'running').length, 0));
	const q = $derived(app.query.trim().toLowerCase());
	const services = $derived(
		app.services
			.filter((s) => filter === 'todos' || s.node === filter)
			.filter((s) => !q || s.name.toLowerCase().includes(q) || s.url.toLowerCase().includes(q))
	);
	const down = $derived(app.services.filter((s) => s.status === 'down').length);

	function metricsOf(n) {
		const m = n.metrics;
		if (!m) return [];
		const ram = m.mem_total ? (m.mem_used / m.mem_total) * 100 : 0;
		const out = [
			{ label: 'CPU', value: pct(m.cpu_pct), p: m.cpu_pct, sub: `${n.info?.cpu_cores ?? '?'} cores · load ${m.load[0].toFixed(2)}` },
			{ label: 'RAM', value: `${bytes(m.mem_used)} / ${bytes(m.mem_total)}`, p: ram, sub: m.swap_total ? `swap ${bytes(m.swap_used)}` : 'sem swap' }
		];
		for (const d of m.disks.slice(0, 2)) {
			out.push({ label: d.path, value: `${bytes(d.used)} / ${bytes(d.total)}`, p: d.total ? (d.used / d.total) * 100 : 0, sub: `livre ${bytes(d.total - d.used)}` });
		}
		return out;
	}

	const kindColor = { ok: 'var(--green)', warn: 'var(--yellow)', error: 'var(--red)', action: 'var(--atlas)', info: 'var(--dim)' };
</script>

<svelte:head><title>Othrys — Visão geral</title></svelte:head>

<div class="top">
	<label class="search">
		<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="5" fill="none" stroke="#98A3B3" stroke-width="1.6" /><path d="M11 11l3.5 3.5" stroke="#98A3B3" stroke-width="1.6" /></svg>
		<span class="sr">Procurar serviços</span>
		<input type="search" placeholder="Procurar serviço…" bind:value={app.query} />
	</label>
	<span class="live" class:off={!app.live}><span class="dot" style="background: {app.live ? 'var(--green)' : 'var(--yellow)'}"></span>{app.live ? 'Em direto' : 'A religar…'}</span>
</div>

<div>
	<h1 class="hello">{greeting()}, {app.user?.username ?? 'Rodas'}</h1>
	<p class="muted" style="margin: 6px 0 0">
		{online} de {app.nodes.length} nós online · {running} contentores a correr{#if down}{' · '}<span style="color: var(--red)">{down} serviço{down > 1 ? 's' : ''} em baixo</span>{/if}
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
					<div class="muted" style="font-size: 13px">{n.info?.cpu_model || 'sem dados do agente'}</div>
				</div>
				<div class="mono muted" style="text-align: right; font-size: 12px">
					{n.info?.hostname ?? ''}<br />
					{#if n.connected}uptime {uptime(n.metrics?.uptime_s)}{:else if n.last_seen}visto {ago(n.last_seen)}{/if}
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
				<p class="dim" style="margin: 0">À espera do agente deste nó.</p>
			{/if}
			<div class="foot">
				<span class="muted" style="margin-right: auto; font-size: 13px">
					{n.containers.filter((c) => c.state === 'running').length} / {n.containers.length} contentores
					{#if n.metrics?.temp_c} · {Math.round(n.metrics.temp_c)} °C{/if}
					{#if n.metrics} · ↓ {rate(n.metrics.net_rx_bps)} ↑ {rate(n.metrics.net_tx_bps)}{/if}
				</span>
				<a class="btn" href={`/nodes/${n.name}`}>Contentores</a>
			</div>
		</section>
	{:else}
		<div class="card" style="padding: 20px">Nenhum nó configurado. Define OTHRYS_AGENT_TOKENS no hub.</div>
	{/each}
</div>

<div class="row">
	<section class="card services">
		<div class="shead">
			<h2 style="font-size: 17px">Serviços</h2>
			<span class="muted" style="font-size: 12px">{app.services.length} · verificados a cada 30 s</span>
			<div class="chips">
				<button type="button" class="chip" class:on={filter === 'todos'} onclick={() => (filter = 'todos')}>Todos</button>
				{#each app.nodes as n (n.name)}
					<button type="button" class="chip" class:on={filter === n.name} style="color: {filter === n.name ? '' : nodeColor(n.name)}" onclick={() => (filter = n.name)}>{n.name}</button>
				{/each}
			</div>
		</div>
		{#if app.services.length === 0}
			<p class="dim" style="margin: 0">Ainda sem serviços. Aponta OTHRYS_GLANCE_CONFIG para o glance.yml ou cria o config/services.yaml.</p>
		{/if}
		<div class="tiles">
			{#each services as s (s.url)}
				<a class="tile" href={s.url} target="_blank" rel="noopener noreferrer">
					<div style="display: flex; align-items: center; gap: 6px; min-width: 0">
						<span class="dot" style="background: {s.status === 'up' ? 'var(--green)' : s.status === 'down' ? 'var(--red)' : '#5c6675'}" title={s.status === 'up' ? `responde (${s.http_status}, ${s.latency_ms} ms)` : 'não responde'}></span>
						<span class="tname">{s.name}</span>
					</div>
					<span class="mono taddr" style="color: {s.node ? nodeColor(s.node) : 'var(--dim)'}">{hostPort(s.url)}</span>
				</a>
			{/each}
		</div>
	</section>

	<section class="card feed">
		<h2 style="font-size: 15px">Atividade</h2>
		{#each app.activity.slice(0, 12) as a (a.id)}
			<div class="ev">
				<span class="dot" style="margin-top: 6px; background: {kindColor[a.kind] ?? 'var(--dim)'}"></span>
				<div style="min-width: 0">
					<div>{a.text}</div>
					<div class="mono dim" style="font-size: 11px">{ago(a.ts)}{a.node ? ` · ${a.node}` : ''}</div>
				</div>
			</div>
		{:else}
			<p class="dim" style="margin: 0">Nada ainda.</p>
		{/each}
	</section>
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
	.feed { flex: 1 1 300px; min-width: 0; padding: 16px; display: flex; flex-direction: column; gap: 12px; }
	.ev { display: flex; gap: 10px; font-size: 13px; line-height: 1.4; }
</style>
