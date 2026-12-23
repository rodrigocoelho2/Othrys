<script>
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { app, containerAction, history } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, nodeColor, levelColor, rate, iconFor } from '#lib/format.js';
	import { tempOf } from '#lib/board.js';
	import Icon from '#lib/Icon.svelte';
	import Spark from '#lib/Spark.svelte';
	import Term from '#lib/Term.svelte';
	import LogView from '#lib/LogView.svelte';
	import { tip } from '#lib/tip.js';

	const name = $derived(page.params.name);
	const node = $derived(app.nodes.find((n) => n.name === name));
	const color = $derived(nodeColor(name));
	const temp = $derived(tempOf(node, app.proxmox));

	let points = $state([]);
	let span = $state(24);
	$effect(() => {
		const n = name;
		let alive = true;
		// Right after start-up there are few 24 h samples: show the last hour until there are more.
		const load = async () => {
			let p = await history(n, 24);
			let h = 24;
			if (p.length < 3) {
				p = await history(n, 1);
				h = 1;
			}
			if (alive) {
				points = p;
				span = h;
			}
		};
		load();
		const t = setInterval(load, 60_000);
		return () => {
			alive = false;
			clearInterval(t);
		};
	});

	let stack = $state('all');
	let search = $state('');
	let confirming = $state(null);
	let busy = $state({});
	let notice = $state(null);

	const stacks = $derived([...new Set((node?.containers ?? []).map((c) => c.stack ?? 'no stack'))].sort());
	const containers = $derived(
		(node?.containers ?? [])
			.filter((c) => stack === 'all' || (c.stack ?? 'no stack') === stack)
			.filter((c) => !search || c.name.toLowerCase().includes(search.toLowerCase()) || c.image.toLowerCase().includes(search.toLowerCase()))
	);
	const runningCount = $derived((node?.containers ?? []).filter((c) => c.state === 'running').length);
	const peakCpu = $derived(points.reduce((a, p) => (p.cpu > a.cpu ? p : a), { cpu: 0, ts: 0 }));

	const STATE = {
		running: { label: 'running', color: 'var(--green)', text: '#7fe3b0' },
		restarting: { label: 'restarting', color: 'var(--yellow)', text: '#f7d77a' },
		paused: { label: 'paused', color: 'var(--yellow)', text: '#f7d77a' },
		exited: { label: 'stopped', color: '#5c6675', text: 'var(--muted)' },
		created: { label: 'created', color: '#5c6675', text: 'var(--muted)' },
		dead: { label: 'dead', color: 'var(--red)', text: '#ff9c9c' }
	};
	const VERB = { start: 'Start', stop: 'Stop', restart: 'Restart' };

	async function act(c, action) {
		const key = `${c.id}:${action}`;
		// Stop and restart need a second click.
		if (action !== 'start' && confirming !== key) {
			confirming = key;
			setTimeout(() => confirming === key && (confirming = null), 4000);
			return;
		}
		confirming = null;
		busy[c.id] = true;
		const r = await containerAction(name, c.id, action);
		busy[c.id] = false;
		notice = r.ok ? { ok: true, text: `${VERB[action]} ${c.name}: done` } : { ok: false, text: `${VERB[action]} ${c.name} failed: ${r.message}` };
	}

	// Bottom panels: shells (one tab per node) and live logs of one container.
	const shellNodes = $derived(app.nodes.filter((n) => n.info?.terminal).map((n) => n.name));
	let shells = $state([]);
	let shellTab = $state(null);
	let logsOf = $state(null);
	let panels = $state();
	$effect(() => {
		// New node page: start over.
		name;
		shells = [];
		shellTab = null;
		logsOf = null;
	});
	function openShell(n) {
		if (!shells.includes(n)) shells = [...shells, n];
		shellTab = n;
	}
	function closeShell(n) {
		shells = shells.filter((s) => s !== n);
		if (shellTab === n) shellTab = shells[0] ?? null;
	}
	function showLogs(c) {
		logsOf = c.name;
		requestAnimationFrame(() => panels?.scrollIntoView({ behavior: 'smooth', block: 'nearest' }));
	}
	// /nodes/x?logs=container (from a card or Cmd+K) opens those logs.
	const wanted = $derived(page.url.searchParams.get('logs'));
	let opened = ''; // once per link: after that, the buttons decide
	$effect(() => {
		const id = `${name}/${wanted}`;
		const c = wanted && panels && opened !== id && node?.containers.find((c) => c.name === wanted);
		if (!c) return;
		opened = id;
		untrack(() => showLogs(c));
		// Again once the new page has settled: opening a page scrolls it to the top.
		setTimeout(() => panels?.scrollIntoView({ block: 'nearest' }), 250);
	});
	const tipFor = (c, action) => (confirming === `${c.id}:${action}` ? `Click again to ${action} ${c.name}` : `${VERB[action]} ${c.name}`);

	const cpu = (v) => (v == null ? '…' : v < 10 ? `${v.toFixed(1)}%` : `${Math.round(v)}%`);
	const shortImage = (i) => (i.startsWith('sha256:') ? i.slice(7, 19) : i.replace(/^.*\//, ''));
</script>

<svelte:head><title>Othrys — {name}</title></svelte:head>

{#if !node}
	<div class="card" style="padding: 20px">Unknown node: {name}</div>
{:else}
	<div class="head">
		<div class="icon" style="background: {color}22">
			<svg width="22" height="22" viewBox="0 0 20 20" aria-hidden="true"><rect x="3" y="3" width="14" height="5" rx="1.5" fill="none" stroke={color} stroke-width="1.6" /><rect x="3" y="12" width="14" height="5" rx="1.5" fill="none" stroke={color} stroke-width="1.6" /></svg>
		</div>
		<div style="margin-right: auto; min-width: 0">
			<h1 class="nodename">{node.name}</h1>
			<div class="muted" style="font-size: 13px">
				{#if node.info}{node.info.cpu_model} · {node.info.cpu_cores} cores · {node.info.os} · kernel {node.info.kernel} · agent v{node.info.agent_version}{:else}waiting for the agent{/if}
			</div>
		</div>
		{#if !node.connected}<span class="muted">offline{node.last_seen ? `, seen ${ago(node.last_seen)}` : ''}</span>{/if}
		{#if node.info?.file_roots?.length}<a class="btn" href={`/files?node=${node.name}`}>Files</a>{/if}
		{#if node.info?.terminal}<a class="btn" href={`/terminal?node=${node.name}`}>Shell</a>{/if}
	</div>

	<div class="stats">
		<div class="card stat">
			<div class="srow"><span>CPU · {span} h</span><span class="mono" style="color: var(--text)">{pct(node.metrics?.cpu_pct)}</span></div>
			<Spark values={points.map((p) => p.cpu)} max={100} {color} label="CPU over time" />
			<div class="dim" style="font-size: 11px">{peakCpu.ts ? `peak ${pct(peakCpu.cpu)} ${ago(peakCpu.ts)}` : 'no history yet'}</div>
		</div>
		<div class="card stat">
			<div class="srow"><span>RAM · {span} h</span><span class="mono" style="color: var(--text)">{bytes(node.metrics?.mem_used)}</span></div>
			<Spark values={points.map((p) => p.mem_used)} max={node.metrics?.mem_total} color="#F2C94C" label="RAM over time" />
			<div class="dim" style="font-size: 11px">of {bytes(node.metrics?.mem_total)}</div>
		</div>
		<div class="card stat">
			<div class="srow"><span>Network</span><span class="mono" style="color: var(--text)">↓ {rate(node.metrics?.net_rx_bps)} · ↑ {rate(node.metrics?.net_tx_bps)}</span></div>
			<Spark values={points.map((p) => p.rx + p.tx)} color="#3DD68C" label="Network traffic over time" />
			<div class="dim" style="font-size: 11px">last {span} h, physical interfaces</div>
		</div>
		<div class="card stat">
			<div class="srow"><span>Health</span></div>
			<div class="kv"><span>Uptime</span><span class="mono">{uptime(node.metrics?.uptime_s)}</span></div>
			<div class="kv"><span>Temperature</span><span class="mono">{temp ? `${Math.round(temp)} °C` : '—'}</span></div>
			<div class="kv"><span>Load</span><span class="mono">{node.metrics ? node.metrics.load.map((l) => l.toFixed(2)).join(' ') : '—'}</span></div>
		</div>
	</div>

	{#if node.metrics?.disks?.length}
		<div class="disks">
			{#each node.metrics.disks as d (d.path)}
				{@const p = d.total ? (d.used / d.total) * 100 : 0}
				<div class="card disk">
					<div class="srow"><span class="mono" style="color: var(--text)">{d.path}</span><span class="mono">{Math.round(p)}%</span></div>
					<div class="meter" role="meter" aria-label="{d.path} used" aria-valuenow={Math.round(p)} aria-valuemin="0" aria-valuemax="100"><span style="width: {p}%; background: {levelColor(p, color)}"></span></div>
					<div class="dim" style="font-size: 11px">{bytes(d.used)} used · {bytes(d.total - d.used)} free of {bytes(d.total)}</div>
				</div>
			{/each}
		</div>
	{/if}

	<section class="card">
		<div class="thead">
			<h2 style="font-size: 17px; margin-right: auto">Containers <span class="muted" style="font: 500 13px Inter">{runningCount} / {node.containers.length} running</span></h2>
			<input type="search" class="filter" placeholder="Filter…" aria-label="Filter containers" bind:value={search} />
			<div class="chips">
				<button type="button" class="chip" class:on={stack === 'all'} onclick={() => (stack = 'all')}>All stacks</button>
				{#each stacks as s (s)}
					<button type="button" class="chip" class:on={stack === s} onclick={() => (stack = s)}>{s}</button>
				{/each}
			</div>
		</div>
		{#if notice}
			<div class="notice" class:bad={!notice.ok}>{notice.text}<button type="button" class="chip" onclick={() => (notice = null)}>close</button></div>
		{/if}
		{#if !app.actionsEnabled}
			<div class="notice ro">Read-only: {app.discord ? 'sign in with Discord' : 'set up Discord sign-in'} to start, stop and restart containers.</div>
		{/if}
		<div class="scroll">
			<table class="t">
				<thead>
					<tr>
						<th scope="col" style="width: 22%">Container</th>
						<th scope="col" style="width: 12%">Stack</th>
						<th scope="col" style="width: 16%">State</th>
						<th scope="col" style="width: 8%">CPU</th>
						<th scope="col" style="width: 10%">RAM</th>
						<th scope="col" style="width: 14%">Image</th>
						<th scope="col" style="width: 18%"><span class="sr">Actions</span></th>
					</tr>
				</thead>
				<tbody>
					{#each containers as c (c.id)}
						{@const st = STATE[c.state] ?? { label: c.state, color: '#5c6675', text: 'var(--muted)' }}
						<tr>
							<th scope="row"><div class="cname"><Icon ref={c.glance?.icon ?? iconFor(c.image, c.name)} name={c.name} size={24} /><div><span class="mono">{c.name}</span>{#if c.ports.length}<div class="mono dim ports">{c.ports.join(' · ')}</div>{/if}</div></div></th>
							<td class="muted">{#if c.stack}<a class="stacklink" href={`/stacks/${node.name}/${encodeURIComponent(c.stack)}`}>{c.stack}</a>{:else}—{/if}</td>
							<td><span class="state" style="color: {st.text}"><span class="dot" style="background: {st.color}"></span>{st.label}</span><div class="dim small">{c.status}</div></td>
							<td class="mono">{c.state === 'running' ? cpu(c.cpu_pct) : '—'}</td>
							<td class="mono">{c.state === 'running' ? bytes(c.mem_bytes) : '—'}</td>
							<td class="mono muted img" title={c.image}>{shortImage(c.image)}</td>
							<td>
								<div class="acts">
									<button type="button" class="ib" class:on={logsOf === c.name} aria-label="Logs of {c.name}" use:tip={`Logs of ${c.name}`} disabled={!app.actionsEnabled || !node.connected} onclick={() => showLogs(c)}>
										<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4h10M3 8h10M3 12h6" /></svg>
									</button>
									{#if c.state === 'running' || c.state === 'restarting'}
										<button type="button" class="ib" class:danger={confirming === `${c.id}:restart`} aria-label="Restart {c.name}" use:tip={tipFor(c, 'restart')} disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'restart')}>
											<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.5v3h-3" /></svg>
										</button>
										<button type="button" class="ib" class:danger={confirming === `${c.id}:stop`} aria-label="Stop {c.name}" use:tip={tipFor(c, 'stop')} disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'stop')}>
											<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="4" y="4" width="8" height="8" rx="1.5" /></svg>
										</button>
										{#if node.info?.terminal}
											<a class="ib" class:off={!app.actionsEnabled} aria-label="Console in {c.name}" use:tip={`Console in ${c.name}`} href={`/terminal?node=${node.name}&container=${encodeURIComponent(c.name)}`}>
												<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4.5 6.5 8 3 11.5M8.5 12H13" /></svg>
											</a>
										{/if}
									{:else}
										<button type="button" class="ib go" aria-label="Start {c.name}" use:tip={`Start ${c.name}`} disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'start')}>
											<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5 3.5v9l7-4.5z" class="fill" /></svg>
										</button>
									{/if}
								</div>
							</td>
						</tr>
					{:else}
						<tr><td colspan="7" class="dim">No containers{search || stack !== 'all' ? ' match this filter' : ''}.</td></tr>
					{/each}
				</tbody>
			</table>
		</div>
	</section>

	{#if app.actionsEnabled}
		<div class="panels" bind:this={panels}>
			<section class="card panel shell">
				<div class="ptabs" role="tablist" aria-label="Shells">
					{#each shells as s (s)}
						<span class="ptab" class:on={shellTab === s}>
							<button type="button" role="tab" aria-selected={shellTab === s} class="mono" onclick={() => (shellTab = s)}><span style="color: {nodeColor(s)}">›_</span> {s}</button>
							<button type="button" class="x" aria-label="Close the {s} shell" onclick={() => closeShell(s)}>×</button>
						</span>
					{/each}
					{#each shellNodes.filter((n) => !shells.includes(n)) as n (n)}
						<button type="button" class="ptab add mono" onclick={() => openShell(n)}>+ {n}</button>
					{/each}
					<a class="dim more" href={shellTab ? `/terminal?node=${shellTab}` : '/terminal'}>full screen</a>
				</div>
				<div class="pbody">
					{#each shells as s (s)}
						<div class="pane" class:hidden={shellTab !== s}><Term node={s} active={shellTab === s} /></div>
					{:else}
						<div class="empty">
							{#if node.info?.terminal}
								<button type="button" class="btn" onclick={() => openShell(node.name)}>Open a shell on {node.name}</button>
								<span class="dim">Runs on the node itself, as its shell user.</span>
							{:else}
								<span class="dim">This node has no shell.</span>
							{/if}
						</div>
					{/each}
				</div>
			</section>
			<section class="card panel logs">
				<div class="ptabs">
					<span class="ptitle">Logs{logsOf ? ` · ${logsOf}` : ''}</span>
					{#if logsOf}<button type="button" class="x" style="margin-left: auto" aria-label="Close the logs" onclick={() => (logsOf = null)}>×</button>{/if}
				</div>
				<div class="pbody">
					{#if logsOf}
						{#key `${name}/${logsOf}`}<LogView node={name} container={logsOf} />{/key}
					{:else}
						<div class="empty"><span class="dim">Press <span class="mono">≡</span> on a container to follow its logs here.</span></div>
					{/if}
				</div>
			</section>
		</div>
	{/if}
{/if}

<style>
	.nodename { font-size: 26px; letter-spacing: -0.02em; line-height: 1.2; }
	.head { display: flex; flex-wrap: wrap; gap: 14px; align-items: center; }
	.icon { width: 44px; height: 44px; border-radius: 11px; display: flex; align-items: center; justify-content: center; }
	.stats { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }
	.stat { padding: 14px 16px; display: flex; flex-direction: column; gap: 6px; }
	.srow { display: flex; justify-content: space-between; gap: 8px; font-size: 12px; color: var(--muted); white-space: nowrap; }
	.kv { display: flex; justify-content: space-between; gap: 8px; font-size: 13px; }
	.thead { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 14px 16px; border-bottom: 1px solid var(--line); }
	.filter { height: 32px; padding: 0 10px; border-radius: 8px; background: var(--panel2); border: 1px solid var(--line); outline: 0; width: 160px; }
	.chips { display: flex; flex-wrap: wrap; gap: 4px; }
	.notice { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 10px 16px; border-bottom: 1px solid var(--line); background: #11241b; color: #7fe3b0; font-size: 13px; }
	.notice.bad { background: #2a1a1a; color: #ffb3b3; }
	.notice.ro { background: #161c26; color: var(--muted); }
	.t { width: 100%; min-width: 820px; border-collapse: separate; border-spacing: 0; font-size: 13px; }
	.t thead th { font-weight: 500; color: var(--muted); text-align: left; padding: 10px 14px; border-bottom: 1px solid var(--line); font-size: 12px; }
	.t tbody th { text-align: left; font-weight: 500; }
	.t tbody th, .t td { padding: 9px 14px; border-bottom: 1px solid var(--line-soft); vertical-align: top; }
	.t tbody tr:last-child th, .t tbody tr:last-child td { border-bottom: 0; }
	.cname { display: flex; align-items: center; gap: 10px; }
	.state { display: inline-flex; align-items: center; gap: 6px; }
	.small { font-size: 11px; }
	.ports { font-size: 11px; margin-top: 2px; }
	.img { max-width: 180px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.acts { display: flex; gap: 4px; justify-content: flex-end; }
	.ib { width: 30px; height: 30px; display: inline-flex; align-items: center; justify-content: center; border-radius: 8px; border: 1px solid var(--line); background: var(--panel2); color: var(--muted); cursor: pointer; padding: 0; }
	.ib svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
	.ib svg .fill { fill: currentColor; stroke: none; }
	.ib:hover:not(:disabled) { color: var(--text); border-color: #3a4658; background: #222a36; }
	.ib.on { color: #5ab0ff; border-color: #5ab0ff66; }
	.ib.go:hover:not(:disabled) { color: #7fe3b0; }
	.ib.danger { color: #ff9c9c; border-color: #ff6b6b88; background: #2a1a1a; }
	.ib:disabled, .ib.off { opacity: 0.4; cursor: default; pointer-events: none; }
	.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
	.scroll { max-height: min(62vh, 560px); overflow: auto; }
	.t thead th { position: sticky; top: 0; z-index: 1; background: var(--panel); }
	.disks { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 12px; }
	.disk { padding: 12px 16px; display: flex; flex-direction: column; gap: 8px; }
	.meter { height: 8px; border-radius: 4px; background: #222a36; overflow: hidden; }
	.meter span { display: block; height: 100%; border-radius: 4px; }
	.panels { display: flex; flex-wrap: wrap; gap: 16px; }
	.stacklink { color: inherit; text-decoration: none; }
	.stacklink:hover { color: var(--text); text-decoration: underline; }
	/* Phone: keep name, state and actions; the rest is on the stack page or a wider screen. */
	@media (max-width: 760px) {
		.t th:nth-child(2), .t td:nth-child(2), .t th:nth-child(4), .t td:nth-child(4), .t th:nth-child(5), .t td:nth-child(5), .t th:nth-child(6), .t td:nth-child(6) { display: none; }
		.t .ports { display: none; }
		.scroll { max-height: none; }
		.panel { height: 360px; }
	}
	.panel { min-width: 0; display: flex; flex-direction: column; overflow: hidden; height: 420px; }
	.shell { flex: 3 1 520px; }
	.logs { flex: 2 1 360px; }
	.ptabs { display: flex; align-items: center; gap: 4px; padding: 8px 10px; border-bottom: 1px solid var(--line); min-height: 46px; flex-wrap: wrap; }
	.ptab { display: inline-flex; align-items: center; border-radius: 7px; font-size: 12px; color: var(--muted); }
	.ptab button { background: none; border: 0; color: inherit; font: inherit; cursor: pointer; padding: 5px 4px 5px 10px; }
	.ptab.on { background: #222a36; color: var(--text); }
	.ptab.add { background: none; border: 1px dashed var(--line); padding: 4px 10px; cursor: pointer; }
	.ptab.add:hover { color: var(--text); }
	.ptitle { font-size: 14px; font-weight: 600; padding: 0 4px; }
	.x { background: none; border: 0; color: var(--dim); cursor: pointer; font-size: 15px; padding: 2px 8px; border-radius: 6px; }
	.x:hover { color: var(--text); background: #2a3342; }
	.more { margin-left: auto; font-size: 11px; }
	.pbody { flex: 1; min-height: 0; position: relative; background: #0a0d12; }
	.pane { position: absolute; inset: 0; }
	.pane.hidden { visibility: hidden; }
	.empty { height: 100%; display: flex; flex-direction: column; gap: 10px; align-items: center; justify-content: center; text-align: center; padding: 20px; font-size: 13px; }
</style>
