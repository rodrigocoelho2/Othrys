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
	// Stacks with a single service (kardia, ledger, milo…) share one "apps" panel instead of one panel each.
	function mergeSingles(groups) {
		const singles = groups.filter(([, l]) => l.length === 1);
		if (singles.length < 3) return groups;
		const rest = groups.filter(([, l]) => l.length > 1);
		const apps = rest.find(([g]) => g === 'apps');
		const merged = [...(apps?.[1] ?? []), ...singles.map(([, l]) => l[0])].sort((a, b) => a.name.localeCompare(b.name));
		return [...rest.filter(([g]) => g !== 'apps'), ['apps', merged]].sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]));
	}
	const serviceGroups = $derived(mergeSingles(groupsOf(svcAll.filter((s) => filter === 'all' || s.node === filter).filter(match))));
	const linkGroups = $derived(groupsOf(app.services.filter((s) => s.kind === 'link' && !s.hidden).filter(match)));
	const allGroups = $derived([...new Set(app.services.map((s) => s.group).filter(Boolean))].sort());
	const nodeNames = $derived(app.nodes.map((n) => n.name));

	const fields = (s) => ({ kind: s.kind, name: s.name, url: s.url, node: s.node ?? '', group: s.group ?? '', icon: s.icon?.startsWith('auto:') ? '' : s.icon, description: s.description ?? '', check_url: s.check_url ?? '' });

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
	const hide = (s) =>
		run(s.id ? svcApi.update(s.id, { ...fields(s), hidden: true }) : svcApi.create({ ...fields(s), icon: null, hidden: true }), `Hid ${s.name}`);
	const unhide = (s) => run(svcApi.update(s.id, { ...fields(s), hidden: false }), `${s.name} is back`);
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
				<span class="dim" style="font-size: 12px">Running containers with published ports show up on their own. Edit one to rename it or change its icon, or hide it.</span>
			</div>
		{/if}
		{#if form}
			{#key form}
				<ServiceForm value={form.value} nodes={nodeNames} groups={allGroups} {busy} onsave={save} oncancel={() => (form = null)} />
			{/key}
		{/if}

		{#if serviceGroups.length === 0}
			<p class="dim" style="margin: 0">{q ? 'Nothing matches the search.' : 'No services yet. Running containers with published ports appear here, or add one with Edit → Add service.'}</p>
		{/if}
		<div class="groups">
			{#each serviceGroups as [group, list] (group)}
				{@const upCount = list.filter((s) => s.status === 'up').length}
				<section class="gpanel">
					<header class="ghead">
						<span class="gname">{group}</span>
						<span class="gcount" class:warn={upCount < list.length}>{upCount}/{list.length}</span>
					</header>
					<ul class="svc-list">
						{#each list as s (s.url)}
							<li class="svc" class:down={s.status === 'down'} style="--node: {s.node ? nodeColor(s.node) : 'var(--dim)'}">
								<a class="svc-link" href={s.url} target="_blank" rel="noopener noreferrer" title={s.description ?? s.url}>
									<span class="svc-icon"><Icon ref={s.icon} name={s.name} size={26} /></span>
									<span class="svc-text">
										<span class="svc-name">{s.name}</span>
										<span class="svc-addr mono">{hostPort(s.url)}</span>
									</span>
									{#if !editing}
										<span class="svc-state" class:up={s.status === 'up'} class:bad={s.status === 'down'}>
											{#if s.status === 'up'}{s.latency_ms ?? '–'} ms{:else if s.status === 'down'}down{:else}…{/if}
										</span>
									{/if}
								</a>
								{#if editing}
									<div class="svc-edit">
										<button type="button" class="ib" title="Edit" aria-label={`Edit ${s.name}`} onclick={() => openEdit(s)}>✎</button>
										<button type="button" class="ib" title="Hide" aria-label={`Hide ${s.name}`} onclick={() => hide(s)}>⊘</button>
										{#if s.id}<button type="button" class="ib" class:danger={confirmDel === s.id} title={confirmDel === s.id ? 'Click again to delete' : 'Delete'} aria-label={`Delete ${s.name}`} onclick={() => remove(s)}>×</button>{/if}
									</div>
								{/if}
							</li>
						{/each}
					</ul>
				</section>
			{/each}
		</div>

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
	.ib { width: 24px; height: 24px; border-radius: 6px; border: 1px solid #2c3544; background: var(--panel); color: #c9d1dc; cursor: pointer; font-size: 12px; display: inline-flex; align-items: center; justify-content: center; }
	.ib:hover { background: #222a36; color: #fff; }
	.ib.danger { border-color: #7a3030; color: #ffb3b3; }
	.group { display: flex; flex-direction: column; gap: 8px; }
	/* Masonry: panels of different heights pack into columns without gaps. */
	.groups { columns: 280px; column-gap: 12px; }
	.gpanel { break-inside: avoid; margin-bottom: 12px; background: rgba(26, 32, 43, 0.55); border: 1px solid var(--line); border-radius: 12px; overflow: hidden; }
	.ghead { display: flex; align-items: center; justify-content: space-between; padding: 10px 14px 8px; }
	.gname { font: 600 11px var(--display); letter-spacing: 0.1em; text-transform: uppercase; color: var(--muted); }
	.gcount { font: 11px var(--mono); color: #7fe3b0; background: #11241b; padding: 1px 7px; border-radius: 9px; }
	.gcount.warn { color: #ffb3b3; background: #2a1a1a; }
	.svc-list { list-style: none; margin: 0; padding: 0 6px 6px; display: flex; flex-direction: column; gap: 2px; }
	.svc { position: relative; border-radius: 9px; }
	.svc-link { display: flex; align-items: center; gap: 12px; padding: 8px 8px; border-radius: 9px; color: var(--text); text-decoration: none; transition: background 0.15s ease; }
	.svc-link:hover { background: #1f2734; color: #fff; }
	.svc-link:hover .svc-icon { border-color: var(--node); box-shadow: 0 0 0 3px color-mix(in srgb, var(--node) 18%, transparent); }
	.svc-icon { width: 38px; height: 38px; flex: 0 0 38px; display: flex; align-items: center; justify-content: center; border-radius: 10px; background: #0f141b; border: 1px solid var(--line); transition: border-color 0.15s ease, box-shadow 0.15s ease; }
	.svc-text { display: flex; flex-direction: column; min-width: 0; flex: 1; gap: 1px; }
	.svc-name { font-weight: 600; font-size: 14px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.svc-addr { font-size: 11px; color: var(--dim); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.svc-link:hover .svc-addr { color: var(--node); }
	.svc-state { flex: 0 0 auto; font: 11px var(--mono); padding: 2px 8px; border-radius: 9px; color: var(--muted); background: #1a202b; }
	.svc-state.up { color: #7fe3b0; background: #11241b; }
	.svc-state.bad { color: #ffb3b3; background: #2a1a1a; }
	.svc.down .svc-icon { opacity: 0.55; }
	.svc-edit { position: absolute; top: 50%; right: 8px; transform: translateY(-50%); display: flex; gap: 4px; }
	@media (prefers-reduced-motion: reduce) { .svc-link, .svc-icon { transition: none; } }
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
