<script>
	import { app, services as svcApi } from '#lib/store.svelte.js';
	import { bytes, pct, uptime, ago, nodeColor, levelColor, greeting } from '#lib/format.js';
	import { mergeCards, cardState, containersOf, tempOf } from '#lib/board.js';
	import { groupActivity } from '#lib/activity.js';
	import { runOn, ICON } from '#lib/actions.svelte.js';
	import Icon from '#lib/Icon.svelte';
	import CardMenu from '#lib/CardMenu.svelte';
	import ServiceForm from '#lib/ServiceForm.svelte';

	let filter = $state('all');
	let editing = $state(false);
	let form = $state(null); // { value, id? } while the add/edit form is open
	let busy = $state(false);
	let notice = $state(null);
	let confirmDel = $state(null);
	let menu = $state(null); // id of the card whose menu is open
	// What is installed but off stays in sight; folding it away is remembered in this browser.
	let showOff = $state(true);
	try {
		showOff = localStorage.getItem('othrys.off') !== 'closed';
	} catch {}
	function toggleOff() {
		showOff = !showOff;
		try {
			localStorage.setItem('othrys.off', showOff ? 'open' : 'closed');
		} catch {}
	}
	let openLine = $state(null);
	const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

	const online = $derived(app.nodes.filter((n) => n.connected).length);
	const running = $derived(app.nodes.reduce((a, n) => a + n.containers.filter((c) => c.state === 'running').length, 0));
	const svcAll = $derived(app.services.filter((s) => s.kind !== 'link' && !s.hidden));
	const hidden = $derived(app.services.filter((s) => s.hidden));
	const inFilter = $derived(svcAll.filter((s) => filter === 'all' || s.node === filter));

	// What runs (or should) goes on the board, one card per app; the rest waits under "off".
	const cards = $derived(mergeCards(inFilter.filter((s) => cardState(s, app.nodes).cls !== 'off'), app.nodes));
	const off = $derived(
		inFilter
			.map((s) => ({ s, st: cardState(s, app.nodes) }))
			.filter((x) => x.st.cls === 'off')
			.sort((a, b) => a.st.text.length - b.st.text.length || a.s.name.localeCompare(b.s.name))
	);
	const attention = $derived(cards.filter((c) => c.cls === 'bad' || c.cls === 'warn').length);
	const favourites = $derived(mergeCards(svcAll.filter((s) => s.favourite), app.nodes).sort((a, b) => a.favourite - b.favourite));

	const ORDER = ['websites', 'apps', 'automation', 'infrastructure', 'monitoring', 'media', 'secrets & code', 'tools', 'games'];
	const rank = (g) => (ORDER.includes(g) ? ORDER.indexOf(g) : g === 'other' ? 999 : 100);
	// Tailscale alone in "system" is not worth a section of its own.
	const section = (s) => (!s.group ? 'other' : s.group === 'system' ? 'infrastructure' : s.group);
	const bySection = (list, of, name) => {
		const m = new Map();
		for (const x of list) {
			const g = of(x);
			if (!m.has(g)) m.set(g, []);
			m.get(g).push(x);
		}
		return [...m.entries()].map(([g, l]) => [g, l.sort((a, b) => name(a).localeCompare(name(b)))]);
	};
	const sections = $derived(
		bySection(cards, (c) => section(c.s), (c) => c.name).sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
	);
	const editSections = $derived(bySection(inFilter, section, (s) => s.name).sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0])));
	const linkGroups = $derived(bySection(app.services.filter((s) => s.kind === 'link' && !s.hidden), (s) => s.group ?? 'other', (s) => s.name).sort((a, b) => (a[0] === 'other') - (b[0] === 'other') || a[0].localeCompare(b[0])));
	const allGroups = $derived([...new Set([...ORDER, ...app.services.map((s) => s.group).filter(Boolean)])]);
	const nodeNames = $derived(app.nodes.map((n) => n.name));
	const lines = $derived(groupActivity(app.activity, app.nodes, app.services).slice(0, 8));

	const fields = (s) => ({ kind: s.kind, name: s.name, url: s.url, node: s.node ?? '', group: s.group ?? '', icon: s.icon?.startsWith('auto:') ? '' : s.icon, description: s.description ?? '', check_url: s.check_url ?? '', container: s.container ?? null });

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
		return [
			{ label: 'CPU', p: m.cpu_pct, sub: `load ${m.load[0].toFixed(2)}` },
			{ label: 'RAM', p: ram, sub: `${bytes(m.mem_used)} of ${bytes(m.mem_total)}` },
			...m.disks.slice(0, 4).map((d) => ({ label: d.path, short: d.path.replace(/^\/volume/, 'vol'), p: d.total ? (d.used / d.total) * 100 : 0, sub: `${bytes(d.total - d.used)} free` }))
		];
	}

	const kindColor = { ok: 'var(--green)', warn: 'var(--yellow)', error: 'var(--red)', action: 'var(--atlas)', info: 'var(--dim)' };
	const DOT = { ok: 'var(--green)', warn: 'var(--yellow)', bad: 'var(--red)', wait: '#7d8898', off: '#7d8898' };
	const canStart = (s) => app.actionsEnabled && containersOf(s, app.nodes).length > 0;
	const both = (l) => (l.length > 1 && l.length === app.nodes.length ? (l.length === 2 ? 'both nodes' : 'all nodes') : l.join(', '));
	const toggle = (id) => (menu = menu === id ? null : id);
	function closeMenu(e) {
		if (menu && !e.target.closest?.('.has-menu')) menu = null;
	}
</script>

<svelte:window onpointerdown={closeMenu} onkeydown={(e) => e.key === 'Escape' && (menu = null)} />
<svelte:head><title>Cronos — Overview</title></svelte:head>

<div class="top">
	<h1 class="hello">{greeting()}, {app.user?.username ?? 'Rodas'}</h1>
	<span class="muted" style="font-size: 13px">{online} of {app.nodes.length} node{app.nodes.length === 1 ? '' : 's'} online · {running} containers running</span>
	<button type="button" class="search" onclick={() => (app.palette = true)}>
		<svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICON.search} /></svg>Search or run a command<kbd>{mac ? '⌘K' : 'Ctrl K'}</kbd>
	</button>
</div>

{#if app.issues.length}
	<section class="card issues" aria-label="Problems">
		{#each app.issues.slice(0, 3) as i (i.key)}
			<a class="issue" class:error={i.level === 'error'} href={i.href}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4 2.5 20h19z" /><path d="M12 10v4M12 17h.01" /></svg>
				<span style="flex: 1">{i.title}</span>
				<span class="since">{ago(i.since)}</span>
			</a>
		{/each}
		{#if app.issues.length > 3}<a class="issue more" href="/health">and {app.issues.length - 3} more</a>{/if}
	</section>
{/if}

<div class="nodes">
	{#each app.nodes as n (n.name)}
		{@const color = nodeColor(n.name)}
		{@const t = tempOf(n, app.proxmox)}
		<a class="card node" href={`/nodes/${n.name}`}>
			<div class="nhead">
				<span class="dot big" style="background: {color}"></span>
				<h2 style="font-size: 18px">{n.name}</h2>
				<span class="muted" style="font-size: 13px">{#if n.connected}up {uptime(n.metrics?.uptime_s)}{:else}<span style="color: #ff9c9c">offline{n.last_seen ? `, seen ${ago(n.last_seen)}` : ''}</span>{/if}</span>
				{#if t && n.connected}<span class="mono temp" style="color: {t >= 80 ? '#ff9c9c' : t >= 70 ? 'var(--yellow)' : ''}">{Math.round(t)} °C</span>{/if}
			</div>
			{#if n.metrics}
				<div class="metrics">
					{#each metricsOf(n) as m (m.label)}
						<div class="metric">
							<div class="mrow"><span title={m.label}><span class="long">{m.label}</span>{#if m.short}<span class="short">{m.short}</span>{:else}<span class="short">{m.label}</span>{/if}</span><span class="mono" style="color: {m.p >= 90 ? '#ff9c9c' : 'var(--text)'}">{pct(m.p)}</span></div>
							<div class="bar"><div style="width: {Math.min(100, m.p)}%; background: {levelColor(m.p, color)}"></div></div>
							<div class="mono dim msub">{m.sub}</div>
						</div>
					{/each}
				</div>
			{:else}
				<p class="dim" style="margin: 0">Waiting for this node's agent.</p>
			{/if}
		</a>
	{:else}
		<div class="card" style="padding: 20px">No nodes configured. Set OTHRYS_AGENT_TOKENS on the hub.</div>
	{/each}
</div>

{#if favourites.length}
	<section class="favs" aria-label="Favourites">
		{#each favourites as c (c.id)}
			<div class="fav has-menu" class:quiet={c.cls === 'off'}>
				<svelte:element this={c.url && c.cls !== 'off' ? 'a' : 'button'} class="flink" role={c.url && c.cls !== 'off' ? undefined : 'button'} type={c.url && c.cls !== 'off' ? undefined : 'button'} href={c.url && c.cls !== 'off' ? c.url : undefined} target={c.url ? '_blank' : undefined} rel={c.url ? 'noopener noreferrer' : undefined} onclick={() => !(c.url && c.cls !== 'off') && toggle(`f${c.id}`)}>
					<Icon ref={c.s.icon} name={c.name} size={44} />
					<span class="fname">{#if c.cls !== 'ok'}<span class="dot" style="background: {DOT[c.cls]}" title={c.text}></span>{/if}{c.name}</span>
					{#if c.cls !== 'ok'}<span class="sr">{c.text}</span>{/if}
				</svelte:element>
				{#if menu === `f${c.id}`}<CardMenu card={c} onclose={() => (menu = null)} />{/if}
			</div>
		{/each}
	</section>
{/if}

<div class="row">
	<section class="services" aria-label="Services">
		<div class="shead">
			<h2 style="font-size: 17px">Services</h2>
			<span class="muted" style="font-size: 13px">{cards.filter((c) => c.cls === "ok").length} running{#if attention}, <span style="color: var(--yellow)">{attention} need{attention === 1 ? 's' : ''} attention</span>{/if}</span>
			<div class="chips">
				<button type="button" class="chip" class:on={filter === 'all'} aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>All</button>
				{#each app.nodes as n (n.name)}
					<button type="button" class="chip" class:on={filter === n.name} aria-pressed={filter === n.name} style="color: {filter === n.name ? '' : nodeColor(n.name)}" onclick={() => (filter = n.name)}>{n.name}</button>
				{/each}
				{#if app.actionsEnabled}
					<button type="button" class="btn sm" class:primary={editing} onclick={() => ((editing = !editing), (form = null), (menu = null))}>{editing ? 'Done' : 'Edit'}</button>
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

		{#if editing}
			<div class="boards">
				{#each editSections as [group, list] (group)}
					<section class="board">
						<h3 class="board-title">{group}</h3>
						<div class="board-grid">
							{#each list as s (s.id)}
								<div class="app editing">
									<div class="app-link">
										<Icon ref={s.icon} name={s.name} size={36} />
										<span class="app-text">
											<span class="app-name"><span class="cut">{s.name}</span>{#if s.node}<span class="dot nd" style="background: {nodeColor(s.node)}" title={s.node}></span>{/if}</span>
											<span class="app-desc">{s.description ?? ''}</span>
										</span>
									</div>
									<div class="app-edit">
										<button type="button" class="ib" title="Edit" aria-label={`Edit ${s.name}`} onclick={() => openEdit(s)}>✎</button>
										<button type="button" class="ib" title="Hide" aria-label={`Hide ${s.name}`} onclick={() => hide(s)}>⊘</button>
										{#if !s.container}<button type="button" class="ib" class:danger={confirmDel === s.id} title={confirmDel === s.id ? 'Click again to delete' : 'Delete'} aria-label={`Delete ${s.name}`} onclick={() => remove(s)}>×</button>{/if}
									</div>
								</div>
							{/each}
						</div>
					</section>
				{/each}
			</div>
			{#if hidden.length}
				<div class="group">
					<div class="label">Hidden</div>
					<div class="hidden-list">
						{#each hidden as s (s.id)}
							<span class="hid"><span>{s.name}{#if s.node} <span class="dim">{s.node}</span>{/if}</span>
								<button type="button" class="chip" onclick={() => unhide(s)}>show</button>
							</span>
						{/each}
					</div>
				</div>
			{/if}
		{:else}
			{#if !cards.length && !off.length}
				<p class="dim" style="margin: 0">No apps yet. Containers show up here on their own, or add one with Edit → Add service.</p>
			{/if}
			<div class="boards">
				{#each sections as [group, list] (group)}
					<section class="board">
						<h3 class="board-title">{group}</h3>
						<div class="board-grid">
							{#each list as c (c.id)}
								<div class="app has-menu {c.trouble ? c.cls : ''}" class:open={menu === c.id}>
									<svelte:element this={c.url ? 'a' : 'div'} class="app-link" href={c.url || undefined} target={c.url ? '_blank' : undefined} rel={c.url ? 'noopener noreferrer' : undefined}>
										<span class="app-icon"><Icon ref={c.s.icon} name={c.name} size={36} /><span class="sdot" style="background: {DOT[c.cls]}" role="img" aria-label={c.text} title={c.text}></span></span>
										<span class="app-text">
											<span class="app-name"><span class="cut" title={c.name}>{c.name}</span>{#each c.nodes as nn (nn)}<span class="dot nd" style="background: {nodeColor(nn)}" role="img" aria-label={nn} title={nn}></span>{/each}</span>
											{#if c.trouble}<span class="app-desc {c.cls}" title={c.text}>{c.text}</span>
											{:else}<span class="app-desc" title={c.s.description}>{c.s.description ?? ''}</span>{/if}
										</span>
									</svelte:element>
									<button type="button" class="more" aria-label="Actions for {c.name}" aria-expanded={menu === c.id} onclick={() => toggle(c.id)}>
										<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="5" cy="12" r="2" /><circle cx="12" cy="12" r="2" /><circle cx="19" cy="12" r="2" /></svg>
									</button>
									{#if menu === c.id}<CardMenu card={c} onclose={() => (menu = null)} />{/if}
								</div>
							{/each}
						</div>
					</section>
				{/each}
			</div>

			{#if off.length}
				<div class="offs">
					<button type="button" class="offb" aria-expanded={showOff} onclick={toggleOff}>
						<svg viewBox="0 0 24 24" class:down={showOff} aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>{off.length} off
					</button>
					{#if showOff}
						<div class="board-grid">
							{#each off as { s, st } (s.id)}
								<div class="app offc" class:absent={st.text !== 'stopped'}>
									<div class="app-link">
										<span class="app-icon"><Icon ref={s.icon} name={s.name} size={36} /></span>
										<span class="app-text">
											<span class="app-name"><span class="cut" title={s.name}>{s.name}</span>{#if s.node}<span class="dot nd" style="background: {nodeColor(s.node)}" role="img" aria-label={s.node} title={s.node}></span>{/if}</span>
											<span class="app-desc">{st.text}</span>
										</span>
										{#if st.text === 'stopped' && canStart(s)}
											<button type="button" class="play" aria-label="Start {s.name}" title="Start {s.name}" onclick={() => runOn(s, 'start')}><svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICON.start} /></svg></button>
										{/if}
									</div>
								</div>
							{/each}
						</div>
					{/if}
				</div>
			{/if}
		{/if}
	</section>

	<div class="side-col"><div class="side-in">
		<section class="card aside">
			<h2>Activity</h2>
			{#each lines as a (a.id)}
				<div class="ev">
					<span class="dot" style="margin-top: 6px; background: {kindColor[a.kind] ?? 'var(--dim)'}"></span>
					<div style="min-width: 0; flex: 1">
						{#if a.items.length > 1}
							<button type="button" class="evb" aria-expanded={openLine === a.id} onclick={() => (openLine = openLine === a.id ? null : a.id)}>{a.text}</button>
						{:else}<div>{a.text}</div>{/if}
						<div class="mono dim" style="font-size: 12px; margin-top: 2px">{ago(a.ts)}{a.nodes.length ? ` · ${both(a.nodes)}` : ''}</div>
						{#if openLine === a.id}
							<ul class="evs">{#each a.items.slice(0, 30) as i (i.id)}<li>{i.text}</li>{/each}</ul>
						{/if}
					</div>
				</div>
			{:else}
				<p class="dim" style="margin: 0">Nothing yet.</p>
			{/each}
		</section>
		{#if linkGroups.length || editing}
			<section class="card aside">
				<h2>Links</h2>
				{#each linkGroups as [group, links] (group)}
					<div class="lgroup">
						<div class="label">{group}</div>
						<div class="links">
							{#each links as l (l.url)}
								{#if editing}
									<button type="button" class="lnk" title="Edit" onclick={() => openEdit(l)}><Icon ref={l.icon} name={l.name} size={18} />{l.name} ✎</button>
								{:else}
									<a class="lnk" href={l.url} target="_blank" rel="noopener noreferrer" title={l.url}><Icon ref={l.icon} name={l.name} size={18} />{l.name}</a>
								{/if}
							{/each}
						</div>
					</div>
				{/each}
				{#if editing}<button type="button" class="btn sm" onclick={() => openAdd('link')}>Add link</button>{/if}
			</section>
		{/if}
	</div></div>
</div>

<style>
	.top { display: flex; flex-wrap: wrap; gap: 6px 14px; align-items: center; }
	.hello { font-size: 26px; font-weight: 600; letter-spacing: -0.02em; line-height: 1.2; }
	.search { margin-left: auto; flex: 0 1 340px; height: 40px; padding: 0 8px 0 14px; border-radius: 10px; border: 1px solid #2c3544; background: var(--panel); color: var(--muted); font: 14px Inter, sans-serif; text-align: left; cursor: pointer; display: flex; align-items: center; gap: 10px; white-space: nowrap; }
	.search:hover { border-color: #3a4558; color: var(--text); }
	.search svg { width: 17px; height: 17px; flex: none; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; }
	kbd { margin-left: auto; padding: 3px 8px; border-radius: 6px; background: #222a36; color: #c9d1dc; font: 500 12px var(--mono); }
	.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }

	.issues { display: flex; flex-direction: column; overflow: hidden; border-color: #5a4520; }
	.issue { display: flex; align-items: center; gap: 12px; padding: 10px 16px; color: #f7e2b5; text-decoration: none; background: #2a2112; font-size: 14px; }
	.issue + .issue { border-top: 1px solid #4a3a1c; }
	.issue.error { background: #2e1818; color: #ffc4c4; }
	.issue.more { color: #d9bf86; font-size: 13px; }
	.issue svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.since { font-size: 12px; white-space: nowrap; opacity: 0.8; }

	.nodes { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 420px), 1fr)); gap: 14px; }
	.node { padding: 16px 18px; display: flex; flex-direction: column; gap: 14px; color: var(--text); text-decoration: none; min-width: 0; }
	.node:hover { border-color: #3a4558; color: var(--text); }
	.nhead { display: flex; align-items: center; gap: 10px; }
	.dot.big { width: 10px; height: 10px; border-radius: 5px; flex-basis: 10px; }
	.temp { margin-left: auto; font-size: 13px; font-weight: 500; }
	.metrics { display: flex; flex-wrap: wrap; gap: 14px 16px; }
	.metric { flex: 1 1 90px; display: flex; flex-direction: column; gap: 6px; min-width: 0; }
	.mrow { display: flex; justify-content: space-between; gap: 6px; font-size: 12px; color: var(--muted); }
	.mrow span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.short { display: none; }
	.msub { font-size: 11px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

	.favs { display: grid; grid-template-columns: repeat(auto-fit, minmax(112px, 1fr)); gap: 10px; }
	.fav { position: relative; }
	.flink { all: unset; box-sizing: border-box; width: 100%; height: 100%; padding: 14px 8px 12px; border: 1px solid var(--line); border-radius: 12px; background: #171c25; color: var(--text); display: flex; flex-direction: column; align-items: center; gap: 8px; font: 500 13px Inter, sans-serif; cursor: pointer; }
	.flink:hover { background: #1f2632; color: #fff; }
	.flink:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; }
	.quiet .flink { opacity: 0.55; }
	.fname { display: flex; align-items: center; gap: 6px; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

	/* The right column grows with the screen instead of staying a narrow strip. */
	.row { display: grid; grid-template-columns: minmax(0, 1fr) clamp(290px, 27%, 960px); gap: 16px; align-items: start; }
	@media (max-width: 1100px) { .row { grid-template-columns: minmax(0, 1fr); } }
	.services { min-width: 0; padding: 16px 18px 14px; display: flex; flex-direction: column; gap: 16px; border: 1px solid var(--line-soft); border-radius: 14px; background: rgba(16, 21, 28, 0.86); }
	.shead { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 10px; }
	.chips { margin-left: auto; display: flex; gap: 4px; flex-wrap: wrap; }
	.chips .chip { min-height: 32px; padding: 0 12px; font-size: 13px; }
	/* One section per line, in the same order whatever the filter. */
	.boards { display: flex; flex-direction: column; gap: 18px; }
	.board { min-width: 0; display: flex; flex-direction: column; gap: 8px; }
	.board-title { margin: 0; font: 600 12px var(--mono); letter-spacing: 0.1em; text-transform: uppercase; color: var(--muted); }
	.board-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 186px), 1fr)); gap: 8px; }
	.app { position: relative; border-radius: 10px; background: #171c25; border: 1px solid transparent; min-width: 0; }
	.app:hover, .app.open { background: #1f2632; }
	.app.open { z-index: 4; }
	.app.warn { border-color: #5a4a1c; }
	.app.bad { border-color: #6b2f2f; }
	.app-link { display: flex; align-items: center; gap: 11px; padding: 10px; color: var(--text); text-decoration: none; border-radius: 10px; min-width: 0; }
	a.app-link:hover { color: #fff; }
	a.app-link:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; }
	.app-icon { position: relative; flex: 0 0 36px; width: 36px; height: 36px; display: flex; }
	.sdot { position: absolute; right: -4px; bottom: -4px; width: 13px; height: 13px; border-radius: 7px; border: 2px solid #171c25; }
	.app-text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
	.app-name { display: flex; align-items: center; gap: 5px; font-weight: 600; font-size: 13.5px; }
	.cut { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.nd { width: 6px; height: 6px; border-radius: 3px; flex-basis: 6px; }
	.app-desc { min-height: 17px; font-size: 12px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.app-desc.warn { color: var(--yellow); }
	.app-desc.bad { color: #ff8a8a; }
	.app-desc.warn::first-letter, .app-desc.bad::first-letter { text-transform: uppercase; }
	.more { position: absolute; top: 5px; right: 5px; width: 28px; height: 28px; border-radius: 7px; border: 0; background: #1f2632; color: #c9d1dc; cursor: pointer; display: flex; align-items: center; justify-content: center; opacity: 0; }
	.more svg { width: 16px; height: 16px; fill: currentColor; }
	.more:hover { background: #2a3342; color: #fff; }
	.app:hover .more, .app:focus-within .more, .app.open .more { opacity: 1; }
	.more:focus-visible { outline: 2px solid var(--atlas); }
	@media (hover: none) {
		.more { opacity: 0.6; background: transparent; width: 40px; height: 40px; top: 0; right: 0; }
		.app:not(.open) .app-text { padding-right: 20px; }
	}
	.app-edit { position: absolute; top: 6px; right: 6px; display: flex; gap: 4px; }
	.app.editing .app-link { padding-right: 66px; }
	.ib { width: 26px; height: 26px; border-radius: 6px; border: 1px solid #2c3544; background: var(--panel); color: #c9d1dc; cursor: pointer; font-size: 12px; display: inline-flex; align-items: center; justify-content: center; }
	.ib:hover { background: #222a36; color: #fff; }
	.ib.danger { border-color: #7a3030; color: #ffb3b3; }

	.offs { border-top: 1px solid var(--line-soft); padding-top: 10px; display: flex; flex-direction: column; gap: 10px; }
	.offb { align-self: flex-start; min-height: 32px; padding: 0 10px 0 4px; border: 0; border-radius: 8px; background: transparent; color: var(--muted); font: 13px Inter, sans-serif; cursor: pointer; display: flex; align-items: center; gap: 6px; }
	.offb:hover { color: var(--text); }
	.offb svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; transition: transform 0.15s; }
	.offb svg.down { transform: rotate(90deg); }
	.offc { background: rgba(23, 28, 37, 0.55); }
	.offc.absent { background: none; border: 1px dashed #2c3544; }
	.offc .app-icon { filter: grayscale(0.85); opacity: 0.55; transition: filter 0.15s, opacity 0.15s; }
	.offc:hover .app-icon { filter: none; opacity: 0.9; }
	.offc .app-name { color: #aeb8c6; }
	.offc .nd { opacity: 0.7; }
	.play { flex: 0 0 32px; width: 32px; height: 32px; border-radius: 8px; border: 1px solid #2c3544; background: var(--panel2); color: #c9d1dc; cursor: pointer; display: flex; align-items: center; justify-content: center; }
	.play svg { width: 15px; height: 15px; fill: currentColor; }
	.play:hover { background: #11241b; border-color: #1e4a33; color: #7fe3b0; }
	.play:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; }
	.offc .app-desc::first-letter { text-transform: uppercase; }
	@media (hover: none) {
		.offc.app .app-text { padding-right: 0; }
		.offc .app-link { gap: 8px; }
		/* Small to leave room for the name, but easy to hit. */
		.play { position: relative; flex-basis: 30px; width: 30px; height: 30px; }
		.play::after { content: ''; position: absolute; inset: -12px -10px; }
	}

	.group { display: flex; flex-direction: column; gap: 8px; }
	.editbar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
	.notice { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 8px 12px; border-radius: 9px; background: #11241b; color: #7fe3b0; font-size: 13px; }
	.notice.bad { background: #2a1a1a; color: #ffb3b3; }
	.hidden-list { display: flex; flex-wrap: wrap; gap: 6px; }
	.hid { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; padding: 2px 4px 2px 10px; border-radius: 8px; background: var(--panel2); border: 1px dashed var(--line); }
	.btn.sm { height: 32px; padding: 0 12px; font-size: 13px; }

	.side-col { min-width: 0; container-type: inline-size; }
	.side-in { display: grid; grid-template-columns: minmax(0, 1fr); gap: 16px; align-items: start; }
	/* Room for both: activity and links side by side. */
	@container (min-width: 700px) { .side-in { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
	.lgroup { display: flex; flex-direction: column; gap: 8px; }
	.links { display: flex; flex-wrap: wrap; gap: 8px; }
	.lnk { display: inline-flex; align-items: center; gap: 8px; min-height: 34px; box-sizing: border-box; font: 13px Inter, sans-serif; padding: 0 12px 0 9px; border-radius: 8px; background: var(--panel2); border: 1px solid var(--line); color: var(--text); text-decoration: none; cursor: pointer; }
	.lnk:hover { border-color: #3a4558; color: #fff; }
	.aside { min-width: 0; padding: 18px 20px 20px; display: flex; flex-direction: column; gap: 16px; }
	.aside h2 { font-size: 17px; }
	.ev { display: flex; gap: 12px; font-size: 14px; line-height: 1.45; overflow-wrap: anywhere; }
	.evb { all: unset; cursor: pointer; }
	.evb:hover { color: #fff; text-decoration: underline; text-decoration-color: #4a5668; text-underline-offset: 3px; }
	.evb:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; border-radius: 3px; }
	.evs { list-style: none; margin: 6px 0 0; padding: 0 0 0 10px; border-left: 1px solid var(--line); font-size: 12px; color: var(--muted); display: flex; flex-direction: column; gap: 3px; overflow-wrap: anywhere; }
	/* Phone: what you open every day comes first. */
	@media (max-width: 760px) {
		.top { display: none; }
		.issues { order: 1; }
		.favs { order: 2; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px 6px; }
		.flink { padding: 2px 0; border: 0; background: none; gap: 6px; font-size: 12px; }
		.nodes { order: 3; gap: 12px; }
		.node { padding: 12px 14px; gap: 10px; }
		.metric { flex-basis: 60px; }
		.msub, .long { display: none; }
		.short { display: inline; }
		.row { order: 4; }
		.services { padding: 0; border: 0; background: none; }
		.board-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
	}
	@media (prefers-reduced-motion: reduce) { .offb svg, .offc .app-icon { transition: none; } }
</style>
