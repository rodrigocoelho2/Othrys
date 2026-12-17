<script>
	import { page } from '$app/state';
	import { app, containerAction, history } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, nodeColor, rate, iconFor } from '#lib/format.js';
	import Icon from '#lib/Icon.svelte';
	import Spark from '#lib/Spark.svelte';

	const name = $derived(page.params.name);
	const node = $derived(app.nodes.find((n) => n.name === name));
	const color = $derived(nodeColor(name));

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
			<h1 style="font-size: 28px; letter-spacing: -0.02em">{node.name}</h1>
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
			<div class="srow"><span>Network · {span} h</span><span class="mono" style="color: var(--text)">↓ {rate(node.metrics?.net_rx_bps)} · ↑ {rate(node.metrics?.net_tx_bps)}</span></div>
			<Spark values={points.map((p) => p.rx + p.tx)} color="#3DD68C" label="Network traffic over time" />
			<div class="dim" style="font-size: 11px">physical interfaces</div>
		</div>
		<div class="card stat">
			<div class="srow"><span>Health</span></div>
			<div class="kv"><span>Uptime</span><span class="mono">{uptime(node.metrics?.uptime_s)}</span></div>
			<div class="kv"><span>Temperature</span><span class="mono">{node.metrics?.temp_c ? `${Math.round(node.metrics.temp_c)} °C` : '—'}</span></div>
			<div class="kv"><span>Load</span><span class="mono">{node.metrics ? node.metrics.load.map((l) => l.toFixed(2)).join(' ') : '—'}</span></div>
			{#each node.metrics?.disks ?? [] as d (d.path)}
				<div class="kv"><span class="mono">{d.path}</span><span class="mono">{Math.round((d.used / d.total) * 100)}% of {bytes(d.total)}</span></div>
			{/each}
		</div>
	</div>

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
		<div style="overflow-x: auto">
			<table class="t">
				<thead>
					<tr>
						<th scope="col" style="width: 22%">Container</th>
						<th scope="col" style="width: 12%">Stack</th>
						<th scope="col" style="width: 16%">State</th>
						<th scope="col" style="width: 8%">CPU</th>
						<th scope="col" style="width: 10%">RAM</th>
						<th scope="col" style="width: 14%">Image</th>
						<th scope="col" style="width: 18%">Actions</th>
					</tr>
				</thead>
				<tbody>
					{#each containers as c (c.id)}
						{@const st = STATE[c.state] ?? { label: c.state, color: '#5c6675', text: 'var(--muted)' }}
						<tr>
							<th scope="row"><div class="cname"><Icon ref={c.glance?.icon ?? iconFor(c.image, c.name)} name={c.name} size={24} /><div><span class="mono">{c.name}</span>{#if c.ports.length}<div class="mono dim ports">{c.ports.join(' · ')}</div>{/if}</div></div></th>
							<td class="muted">{c.stack ?? '—'}</td>
							<td><span class="state" style="color: {st.text}"><span class="dot" style="background: {st.color}"></span>{st.label}</span><div class="dim small">{c.status}</div></td>
							<td class="mono">{c.state === 'running' ? cpu(c.cpu_pct) : '—'}</td>
							<td class="mono">{c.state === 'running' ? bytes(c.mem_bytes) : '—'}</td>
							<td class="mono muted img" title={c.image}>{shortImage(c.image)}</td>
							<td>
								<div class="acts">
									{#if c.state === 'running' || c.state === 'restarting'}
										<button type="button" class="btn sm" class:danger={confirming === `${c.id}:restart`} disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'restart')}>{confirming === `${c.id}:restart` ? 'Confirm' : 'Restart'}</button>
										<button type="button" class="btn sm" class:danger={confirming === `${c.id}:stop`} disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'stop')}>{confirming === `${c.id}:stop` ? 'Confirm' : 'Stop'}</button>
										{#if node.info?.terminal}<a class="btn sm" class:off={!app.actionsEnabled} href={`/terminal?node=${node.name}&container=${encodeURIComponent(c.name)}`}>Console</a>{/if}
									{:else}
										<button type="button" class="btn sm" disabled={!app.actionsEnabled || busy[c.id] || !node.connected} onclick={() => act(c, 'start')}>Start</button>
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
{/if}

<style>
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
	.acts { display: flex; gap: 6px; }
	.btn.sm { height: 28px; padding: 0 10px; font-size: 12px; }
	.btn.off { opacity: 0.45; pointer-events: none; }
</style>
