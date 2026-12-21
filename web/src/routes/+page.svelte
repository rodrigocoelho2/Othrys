<script>
	import { app, services as svcApi } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, hostPort, nodeColor, levelColor, greeting, rate } from '#lib/format.js';
	import Icon from '#lib/Icon.svelte';
	import ServiceForm from '#lib/ServiceForm.svelte';

	let filter = $state('all');
	let editing = $state(false);
	let form = $state(null); // { value, id? } while the add/edit form is open
	let busy = $state(false);
	let notice = $state(null);
	let confirmDel = $state(null);

	const online = $derived(app.nodes.filter((n) => n.connected).length);
	const running = $derived(app.nodes.reduce((a, n) => a + n.containers.filter((c) => c.state === 'running').length, 0));
	const q = $derived(app.query.trim().toLowerCase());
	const match = (s) => !q || s.name.toLowerCase().includes(q) || s.url.toLowerCase().includes(q) || (s.group ?? '').toLowerCase().includes(q);
	const svcAll = $derived(app.services.filter((s) => s.kind !== 'link' && !s.hidden));
	const hidden = $derived(app.services.filter((s) => s.hidden));
	const down = $derived(svcAll.filter((s) => s.status === 'down').length);
	const groupsOf = (list) => {
		const m = new Map();
		for (const s of list) {
			const g = s.group ?? 'other';
			if (!m.has(g)) m.set(g, []);
			m.get(g).push(s);
		}
		return [...m.entries()].sort((a, b) => (a[0] === 'other') - (b[0] === 'other') || a[0].localeCompare(b[0]));
	};
	const ORDER = ['apps', 'media', 'automation', 'infrastructure', 'monitoring', 'secrets & code', 'tools', 'games', 'system'];
	const rank = (g) => (ORDER.includes(g) ? ORDER.indexOf(g) : g === 'other' ? 999 : 100);
	const STATE_RANK = { running: 0, restarting: 1, unknown: 2, stopped: 3, missing: 4 };
	const serviceGroups = $derived(
		groupsOf(svcAll.filter((s) => filter === 'all' || s.node === filter).filter(match))
			.map(([g, list]) => [g, list.sort((a, b) => (STATE_RANK[a.state] ?? 0) - (STATE_RANK[b.state] ?? 0) || a.name.localeCompare(b.name))])
			.sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
	);
	const linkGroups = $derived(groupsOf(app.services.filter((s) => s.kind === 'link' && !s.hidden).filter(match)));
	const allGroups = $derived([...new Set([...ORDER, ...app.services.map((s) => s.group).filter(Boolean)])]);
	const nodeNames = $derived(app.nodes.map((n) => n.name));

	const fields = (s) => ({ kind: s.kind, name: s.name, url: s.url, node: s.node ?? '', group: s.group ?? '', icon: s.icon?.startsWith('auto:') ? '' : s.icon, description: s.description ?? '', check_url: s.check_url ?? '', container: s.container ?? null });

	/** Status line of a card: the container state first, then whether the page answers. */
	function statusOf(s) {
		if (s.state === 'stopped') return { text: 'stopped', cls: 'off' };
		if (s.state === 'missing') return { text: 'not deployed', cls: 'off' };
		if (s.state === 'restarting') return { text: 'restarting', cls: 'warn' };
		if (s.state === 'unknown') return { text: 'node offline', cls: 'off' };
		if (s.state === 'running') {
			if (s.status === 'down') return { text: 'not responding', cls: 'bad' };
			return { text: 'running', cls: 'ok' };
		}
		if (s.status === 'up') return { text: 'online', cls: 'ok' };
		if (s.status === 'down') return { text: 'offline', cls: 'bad' };
		return { text: 'checking…', cls: 'off' };
	}
	const dimmed = (s) => s.state === 'stopped' || s.state === 'missing' || s.state === 'unknown';

	function openAdd(kind) {
		form = { value: { kind } };
	}
	function openEdit(s) {
		form = { id: s.id, value: { ...fields(s), autoIcon: s.icon?.startsWith('auto:') ? s.icon : '' } };
	}

	async function run(p, ok) {
		busy = true;
		try {
			await p;
			notice = { ok: true, text: ok };
			form = null;
		} catch (e) {
			notice = { ok: false, text: e.message };
		}
		busy = false;
	}

	// A discovered service (no id) is saved as an Othrys entry with the same URL, which then wins.
	const save = (v) => run(form.id ? svcApi.update(form.id, v) : svcApi.create(v), `Saved ${v.name}`);
	const hide = (s) => run(svcApi.update(s.id, { ...fields(s), icon: s.icon, hidden: true }), `Hid ${s.name}`);
	const unhide = (s) => run(svcApi.update(s.id, { ...fields(s), icon: s.icon, hidden: false }), `${s.name} is back`);
	function remove(s) {
		if (confirmDel !== s.id) {
			confirmDel = s.id;
			setTimeout(() => confirmDel === s.id && (confirmDel = null), 4000);
			return;
		}
		confirmDel = null;
		run(svcApi.remove(s.id), `Removed ${s.name}`);
	}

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
	const dotColor = (s) => (s.status === 'up' ? 'var(--green)' : s.status === 'down' ? 'var(--red)' : '#5c6675');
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

{#if app.issues.length}
	<section class="card issues" aria-label="Problems">
		{#each app.issues.slice(0, 3) as i (i.key)}
			<a class="issue" class:error={i.level === 'error'} href={i.href}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4 2.5 20h19z" /><path d="M12 10v4M12 17h.01" /></svg>
				<span style="flex: 1">{i.title}</span>
				<span class="dim" style="font-size: 12px; white-space: nowrap">{ago(i.since)}</span>
			</a>
		{/each}
		{#if app.issues.length > 3}<a class="issue more" href="/health">and {app.issues.length - 3} more</a>{/if}
	</section>
{/if}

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
				{#if app.actionsEnabled}
					<button type="button" class="btn sm" class:primary={editing} onclick={() => ((editing = !editing), (form = null))}>{editing ? 'Done' : 'Edit'}</button>
				{/if}
			</div>
		</div>

		{#if notice}
			<div class="notice" class:bad={!notice.ok}>{notice.text}<button type="button" class="chip" onclick={() => (notice = null)}>close</button></div>
		{/if}
		{#if editing}
			<div class="editbar">
				<button type="button" class="btn sm" onclick={() => openAdd('service')}>Add service</button>
				<button type="button" class="btn sm" onclick={() => openAdd('link')}>Add link</button>
				<span class="dim" style="font-size: 12px">Every app (container or stack) shows up on its own. Edit a card to rename it, change its icon, description or section, or hide it.</span>
			</div>
		{/if}
		{#if form}
			{#key form}
				<ServiceForm value={form.value} nodes={nodeNames} groups={allGroups} {busy} onsave={save} oncancel={() => (form = null)} />
			{/key}
		{/if}

		{#if serviceGroups.length === 0}
			<p class="dim" style="margin: 0">{q ? 'Nothing matches the search.' : 'No apps yet. Containers show up here on their own, or add one with Edit → Add service.'}</p>
		{/if}
		{#each serviceGroups as [group, list] (group)}
			<section class="board">
				<h3 class="board-title">{group}</h3>
				<div class="board-grid">
					{#each list as s (s.id ?? s.url)}
						{@const st = statusOf(s)}
						<div class="app" class:dim={dimmed(s)} class:editing style="--node: {s.node ? nodeColor(s.node) : 'var(--dim)'}">
							<svelte:element
								this={s.url && !editing ? 'a' : 'div'}
								class="app-link"
								href={s.url && !editing ? s.url : undefined}
								target={s.url && !editing ? '_blank' : undefined}
								rel={s.url && !editing ? 'noopener noreferrer' : undefined}
								title={s.url ? `${s.url}${s.latency_ms != null ? ` · ${s.latency_ms} ms` : ''}` : s.node ?? ''}
							>
								<span class="app-icon"><Icon ref={s.icon} name={s.name} size={40} /></span>
								<span class="app-text">
									<span class="app-name">{s.name}</span>
									{#if s.description}<span class="app-desc">{s.description}</span>{/if}
									<span class="app-state {st.cls}"><span class="sdot"></span>{st.text}</span>
								</span>
							</svelte:element>
							{#if editing}
								<div class="app-edit">
									<button type="button" class="ib" title="Edit" aria-label={`Edit ${s.name}`} onclick={() => openEdit(s)}>✎</button>
									<button type="button" class="ib" title="Hide" aria-label={`Hide ${s.name}`} onclick={() => hide(s)}>⊘</button>
									{#if !s.container}<button type="button" class="ib" class:danger={confirmDel === s.id} title={confirmDel === s.id ? 'Click again to delete' : 'Delete'} aria-label={`Delete ${s.name}`} onclick={() => remove(s)}>×</button>{/if}
								</div>
							{/if}
						</div>
					{/each}
				</div>
			</section>
		{/each}

		{#if editing && hidden.length}
			<div class="group">
				<div class="label">Hidden</div>
				<div class="hidden-list">
					{#each hidden as s (s.id)}
						<span class="hid"><span class="mono">{s.name}</span>
							<button type="button" class="chip" onclick={() => unhide(s)}>show</button>
						</span>
					{/each}
				</div>
			</div>
		{/if}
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
		{#if linkGroups.length || editing}
			<section class="card feed">
				<h2 style="font-size: 15px">Links</h2>
				{#each linkGroups as [group, links] (group)}
					<div class="lgroup">
						<div class="label">{group}</div>
						<div class="links">
							{#each links as l (l.url)}
								{#if editing}
									<button type="button" class="lnk" title="Edit" onclick={() => openEdit(l)}><Icon ref={l.icon} name={l.name} size={16} />{l.name} ✎</button>
								{:else}
									<a class="lnk" href={l.url} target="_blank" rel="noopener noreferrer" title={l.url}><Icon ref={l.icon} name={l.name} size={16} />{l.name}</a>
								{/if}
							{/each}
						</div>
					</div>
				{/each}
				{#if editing}<button type="button" class="btn sm" onclick={() => openAdd('link')}>Add link</button>{/if}
			</section>
		{/if}
	</div>
</div>

<style>
	.issues { display: flex; flex-direction: column; overflow: hidden; border-color: #5a4520; }
	.issue { display: flex; align-items: center; gap: 12px; padding: 12px 16px; color: #f7e2b5; text-decoration: none; background: #2a2112; font-size: 14px; }
	.issue + .issue { border-top: 1px solid #4a3a1c; }
	.issue.error { background: #2e1818; color: #ffc4c4; }
	.issue.more { color: #c9b58a; font-size: 13px; }
	.issue svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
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
	.services { flex: 2 1 520px; min-width: 0; padding: 20px; display: flex; flex-direction: column; gap: 14px; background: rgba(20, 25, 34, 0.6); }
	.shead { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
	.chips { margin-left: auto; display: flex; gap: 4px; flex-wrap: wrap; }
	.ib { width: 24px; height: 24px; border-radius: 6px; border: 1px solid #2c3544; background: var(--panel); color: #c9d1dc; cursor: pointer; font-size: 12px; display: inline-flex; align-items: center; justify-content: center; }
	.ib:hover { background: #222a36; color: #fff; }
	.ib.danger { border-color: #7a3030; color: #ffb3b3; }
	.group { display: flex; flex-direction: column; gap: 8px; }
	.board { display: flex; flex-direction: column; gap: 10px; }
	.board-title { margin: 6px 0 0 2px; font: 600 13px var(--mono); letter-spacing: 0.14em; text-transform: uppercase; color: #aab4c3; }
	.board-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(215px, 1fr)); gap: 10px; padding: 14px; border: 1px solid #1f2530; border-radius: 10px; background: rgba(12, 15, 20, 0.55); }
	.app { position: relative; border-radius: 9px; background: #171b22; transition: background 0.15s ease, opacity 0.15s ease; }
	.app:hover { background: #1d222b; }
	.app.dim { opacity: 0.42; }
	.app.dim:hover { opacity: 0.75; }
	.app.dim .app-icon { filter: grayscale(0.7); }
	.app-link { display: flex; align-items: center; gap: 14px; padding: 13px 14px; color: var(--text); text-decoration: none; border-radius: 9px; height: 100%; box-sizing: border-box; }
	a.app-link:hover .app-name { color: #fff; }
	a.app-link:focus-visible { outline: 2px solid var(--node); outline-offset: 2px; }
	.app-icon { width: 44px; height: 44px; flex: 0 0 44px; display: flex; align-items: center; justify-content: center; }
	.app-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
	.app-name { font: 700 14px var(--mono); letter-spacing: -0.01em; color: #eef2f7; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.app-desc { font: 12px var(--mono); color: #7d8898; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.app-state { display: inline-flex; align-items: center; gap: 6px; margin-top: 3px; font: 11.5px var(--mono); }
	.app-state .sdot { width: 7px; height: 7px; border-radius: 4px; background: currentColor; }
	.app-state.ok { color: #3dd68c; }
	.app-state.warn { color: #f2c94c; }
	.app-state.bad { color: #ff6b6b; }
	.app-state.off { color: #8a94a3; }
	.app-edit { position: absolute; top: 6px; right: 6px; display: flex; gap: 4px; }
	.app.editing .app-link { padding-right: 66px; }
	@media (prefers-reduced-motion: reduce) { .app { transition: none; } }
	.editbar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
	.notice { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 8px 12px; border-radius: 9px; background: #11241b; color: #7fe3b0; font-size: 13px; }
	.notice.bad { background: #2a1a1a; color: #ffb3b3; }
	.hidden-list { display: flex; flex-wrap: wrap; gap: 6px; }
	.hid { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; padding: 2px 4px 2px 10px; border-radius: 8px; background: var(--panel2); border: 1px dashed var(--line); }
	.btn.sm { height: 28px; padding: 0 10px; font-size: 12px; }
	.side-col { flex: 1 1 300px; min-width: 0; display: flex; flex-direction: column; gap: 16px; }
	.lgroup { display: flex; flex-direction: column; gap: 6px; }
	.links { display: flex; flex-wrap: wrap; gap: 6px; }
	.lnk { display: inline-flex; align-items: center; gap: 6px; font: 12px Inter, sans-serif; padding: 4px 10px 4px 6px; border-radius: 8px; background: var(--panel2); border: 1px solid var(--line); color: var(--text); text-decoration: none; cursor: pointer; }
	.lnk:hover { border-color: #3a4558; color: #fff; }
	.feed { min-width: 0; padding: 16px; display: flex; flex-direction: column; gap: 12px; }
	.ev { display: flex; gap: 10px; font-size: 13px; line-height: 1.4; }
</style>
