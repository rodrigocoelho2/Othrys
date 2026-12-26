<script>
	import { onMount } from 'svelte';
	import { app } from '#lib/store.svelte.js';
	import { bytes, ago } from '#lib/format.js';
	import { toast } from '#lib/actions.svelte.js';
	import { LANES, chipsFor, chipText, groupsOf, left, age, plural } from '#lib/media.js';
	import Icon from '#lib/Icon.svelte';
	import Cable from '#lib/Cable.svelte';

	let data = $state(null);
	let error = $state('');
	let lane = $state('all');
	let tab = $state('all');
	let moving = $state(true);
	let open = $state({}); // group -> show every row
	let marked = $state(null); // the row a chip points at
	let sure = $state(null); // `${what}:${id}` waiting for a second click
	let busy = $state(null);
	let wide = $state(1100);
	try {
		moving = localStorage.getItem('cronos.motion') !== 'off';
	} catch {}

	async function load(fresh = false) {
		try {
			const r = await fetch(`/api/media${fresh ? '?fresh=1' : ''}`);
			if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
			data = await r.json();
			error = '';
		} catch (e) {
			error = e.message;
		}
	}
	onMount(() => {
		load();
		const t = setInterval(() => document.visibilityState === 'visible' && load(), 30_000);
		const back = () => document.visibilityState === 'visible' && load();
		document.addEventListener('visibilitychange', back);
		return () => (clearInterval(t), document.removeEventListener('visibilitychange', back));
	});

	const items = $derived((data?.items ?? []).filter((i) => lane === 'all' || i.kind === lane));
	const groups = $derived(groupsOf(items));
	const apps = $derived(data?.apps ?? {});
	const answering = $derived(Object.values(apps).filter((a) => a.status === 'ok').length);
	const problems = $derived(Object.values(apps).filter((a) => a.status !== 'ok'));
	const live = $derived(new Set((data?.items ?? []).filter((i) => i.state === 'downloading').map((i) => i.kind)));
	const stuckAt = $derived((data?.items ?? []).filter((i) => i.state === 'stuck').reduce((m, i) => ((m[i.app] = (m[i.app] ?? 0) + 1), m), {}));

	// ---- the diagram ----
	const W = $derived(Math.min(1640, Math.max(1040, wide)));
	const cw = $derived(Math.min(196, Math.round(W * 0.125)));
	const CH = 76;
	const PAD = 22;
	const X = $derived([0, 1, 2, 3, 4, 5].map((i) => Math.round(PAD + (i * (W - 2 * PAD - cw)) / 5)));
	const ROW = { movie: 70, tv: 192, music: 314 };
	const MID = ROW.tv;
	const OFF = { movie: -10, tv: 0, music: 10 };
	const has = (a) => !!apps[a];
	const cables = $derived(
		LANES.slice()
			.reverse()
			.flatMap(({ kind, color }) => {
				const arr = { movie: 'radarr', tv: 'sonarr', music: 'lidarr' }[kind];
				if (!has(arr)) return [];
				const y = ROW[kind];
				const o = MID + OFF[kind];
				const c = (a, y1, b, y2) => ({ kind, color, x1: X[a] + cw, y1, x2: X[b], y2, live: live.has(kind), dim: lane !== 'all' && lane !== kind });
				return [...(kind !== 'music' && has('seerr') ? [c(0, o, 1, y)] : []), c(1, y, 2, o), c(2, o, 3, o), c(3, o, 4, y), c(4, y, 5, o)];
			})
	);
	const lib = (k, one, many) => (data?.library?.[k] ? plural(data.library[k].count, one, many) : '');
	const say = (a, text, cls = '') => {
		const x = apps[a];
		if (!x) return { text: 'not installed', cls: '' };
		if (x.status === 'down') return { text: 'not running', cls: 'bad' };
		if (x.status === 'key') return { text: 'no key', cls: 'warn' };
		if (x.status === 'error') return { text: 'not answering', cls: 'bad' };
		return { text, cls };
	};
	const queued = (a) => say(a, apps[a]?.n ? `${apps[a].n} in queue` : 'idle', apps[a]?.n ? 'info' : '');
	const cards = $derived([
		{ app: 'seerr', col: 0, y: MID, name: 'Seerr', ...say('seerr', data?.requests ? plural(data.requests, 'request') : 'no requests', data?.requests ? 'info' : '') },
		{ app: 'radarr', col: 1, y: ROW.movie, name: 'Radarr', ...queued('radarr') },
		{ app: 'sonarr', col: 1, y: ROW.tv, name: 'Sonarr', ...queued('sonarr') },
		{ app: 'lidarr', col: 1, y: ROW.music, name: 'Lidarr', ...queued('lidarr') },
		{ app: 'prowlarr', col: 2, y: MID, name: 'Prowlarr', ...say('prowlarr', apps.prowlarr?.total ? (apps.prowlarr.n === apps.prowlarr.total ? `all ${apps.prowlarr.total} work` : `${apps.prowlarr.n} of ${apps.prowlarr.total} work`) : 'no indexers', apps.prowlarr?.n < apps.prowlarr?.total ? 'warn' : '') },
		{ app: 'qbittorrent', col: 3, y: MID, name: 'qBittorrent', ...say('qbittorrent', apps.qbittorrent?.n ? `${apps.qbittorrent.n} active` : 'idle', apps.qbittorrent?.n ? 'info' : '') },
		{ lib: 'movie', col: 4, y: ROW.movie, name: 'Movies', text: lib('movie', 'movie'), cls: '' },
		{ lib: 'tv', col: 4, y: ROW.tv, name: 'TV shows', text: cw < 172 ? lib('tv', 'ep.', 'ep.') : lib('tv', 'episode'), cls: '' },
		{ lib: 'music', col: 4, y: ROW.music, name: 'Music', text: lib('music', 'track'), cls: '' },
		{ app: 'jellyfin', col: 5, y: MID, name: 'Jellyfin', ...say('jellyfin', apps.jellyfin?.n ? `${apps.jellyfin.n} watching` : apps.jellyfin?.n === 0 ? 'nobody watching' : 'running', apps.jellyfin?.n ? 'good' : '') },
		{ app: 'bazarr', col: 5, y: ROW.music, name: 'Bazarr', ...say('bazarr', apps.bazarr?.n ? plural(apps.bazarr.n, 'missing', 'missing') : 'all subtitled', '') }
	]);
	const GLYPH = {
		movie: 'M4 5h16v14H4zM8 5v14M16 5v14M4 9h4M4 15h4M16 9h4M16 15h4',
		tv: 'M3 7h18v12H3zM8 3l4 4 4-4',
		music: 'M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z'
	};
	const color = (k) => LANES.find((l) => l.kind === k).color;
	const columns = $derived([
		{ col: 0, ...chipsFor(items, 'seerr') },
		{ col: 2, ...chipsFor(items, 'prowlarr') },
		{ col: 3, ...chipsFor(items, 'qbittorrent') }
	]);

	function find(i) {
		tab = 'all';
		const g = i.state === 'unreleased' ? 'waiting' : i.state;
		if (groups[g]?.findIndex((x) => x.id === i.id) >= 6) open[g] = true;
		marked = i.id;
		setTimeout(() => document.getElementById(`t-${i.id}`)?.scrollIntoView({ behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth', block: 'center' }), 30);
		setTimeout(() => marked === i.id && (marked = null), 3500);
	}

	const DONE = { retry: 'Looking for another release', remove: 'Removed from the queue', search: 'Searching now' };
	async function act(what, i) {
		const key = `${what}:${i.id}`;
		// Both throw away what was downloaded: ask for a second click.
		if (what !== 'search' && sure !== key) {
			sure = key;
			setTimeout(() => sure === key && (sure = null), 4000);
			return;
		}
		sure = null;
		busy = key;
		try {
			const r = await fetch(`/api/media/${what}/${encodeURIComponent(i.id)}`, { method: 'POST', headers: { 'X-Othrys': '1' } });
			if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
			toast(`${DONE[what]}: ${i.title}`);
			await load(true);
		} catch (e) {
			toast(e.message, false);
		}
		busy = null;
	}
	function motion() {
		moving = !moving;
		try {
			localStorage.setItem('cronos.motion', moving ? 'on' : 'off');
		} catch {}
	}
	const TAG = { movie: 'Movie', tv: 'TV', music: 'Music' };
	const nameOf = (i) => apps[i.app]?.name ?? i.app;
	const SECTIONS = $derived([
		{ id: 'stuck', title: 'Needs you', dot: 'var(--red)', show: tab !== 'ready', list: groups.stuck },
		{ id: 'downloading', title: 'Downloading', dot: 'var(--atlas)', show: tab === 'all', list: groups.downloading },
		{ id: 'waiting', title: 'Waiting', note: 'Radarr and Sonarr keep looking by themselves', dot: '#8b96a6', show: tab === 'all', list: groups.waiting },
		{ id: 'ready', title: 'Ready to watch', note: 'added in the last 7 days', dot: 'var(--green)', show: tab === 'ready', list: groups.ready }
	]);
	const TABS = $derived([
		{ id: 'all', n: groups.stuck.length + groups.downloading.length + groups.waiting.length, label: 'In progress', color: 'var(--text)' },
		{ id: 'stuck', n: groups.stuck.length, label: groups.stuck.length === 1 ? 'Needs you' : 'Need you', color: groups.stuck.length ? '#ff9c9c' : 'var(--text)' },
		{ id: 'ready', n: groups.ready.length, label: 'Ready this week', color: '#7fe3b0' }
	]);
	const strip = $derived([
		{ app: 'seerr', text: data?.requests ? `${data.requests} open` : 'none open' },
		{ app: 'radarr', text: stuckAt.radarr ? `${stuckAt.radarr} stuck` : `${apps.radarr?.n ?? 0} queued`, bad: stuckAt.radarr },
		{ app: 'sonarr', text: stuckAt.sonarr ? `${stuckAt.sonarr} stuck` : `${apps.sonarr?.n ?? 0} queued`, bad: stuckAt.sonarr },
		{ app: 'qbittorrent', text: `${apps.qbittorrent?.n ?? 0} active` },
		{ app: 'jellyfin', text: apps.jellyfin?.n ? `${apps.jellyfin.n} watching` : 'ready', good: apps.jellyfin?.n }
	].filter((s) => apps[s.app]));
</script>

<svelte:head><title>Cronos — Media</title></svelte:head>

<div class="head">
	<h1 class="ptitle">Media</h1>
	{#if data}<span class="sub muted">{answering} of {Object.keys(apps).length} apps answering, read {ago(data.updated)}</span>{/if}
</div>

{#if error}
	<div class="card" style="padding: 16px 18px; color: #ffc4c4">Couldn't read the media apps: {error}</div>
{:else if !data}
	<p class="muted">Asking the media apps… The first time also looks for their API keys, and can take a little longer.</p>
{:else if !Object.keys(apps).length}
	<div class="card" style="padding: 20px">No media apps found. This page follows Seerr, Radarr, Sonarr, Lidarr, Prowlarr, Bazarr, qBittorrent and Jellyfin once their containers show up on the Overview.</div>
{:else}
	{#if problems.length}
		<div class="card trouble">
			{#each problems as p (p.name)}
				<div><b>{p.name}</b> {p.status === 'down' ? 'is not running' : p.error}</div>
			{/each}
		</div>
	{/if}

	<section class="flow" class:still={!moving} aria-label="How titles travel">
		<div class="bar2">
			<div class="seg" role="group" aria-label="Highlight">
				<button type="button" aria-pressed={lane === 'all'} class:on={lane === 'all'} onclick={() => (lane = 'all')}>All</button>
				{#each LANES as l (l.kind)}
					<button type="button" aria-pressed={lane === l.kind} class:on={lane === l.kind} onclick={() => (lane = lane === l.kind ? 'all' : l.kind)}><span class="key" style="background: {l.color}"></span>{l.label}</button>
				{/each}
			</div>
			<button type="button" class="quiet" onclick={motion}>{moving ? 'Pause motion' : 'Resume motion'}</button>
		</div>

		<div class="scroll" bind:clientWidth={wide}>
			<div class="canvas" style="width: {W}px">
				<svg width={W} height="400" aria-hidden="true">
					{#each cables as c, i (i)}<Cable {...c} />{/each}
					{#if has('bazarr') && has('jellyfin')}<Cable x1={X[5] + cw / 2} y1={MID + CH / 2} x2={X[5] + cw / 2} y2={ROW.music - CH / 2} down color="#3dd68c" width={2.5} dash="1 7" />{/if}
				</svg>
				{#each cards as c (c.name)}
					{@const a = c.app ? apps[c.app] : null}
					{#if c.lib || a}
						<svelte:element this={a?.url ? 'a' : 'div'} class="node" style="left: {X[c.col]}px; top: {c.y - CH / 2}px; width: {cw}px; height: {CH}px" href={a?.url || undefined} target={a?.url ? '_blank' : undefined} rel={a?.url ? 'noopener noreferrer' : undefined}>
							{#if c.lib}
								<span class="glyph" style="background: {color(c.lib)}26; color: {color(c.lib)}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d={GLYPH[c.lib]} /></svg></span>
							{:else}<Icon ref={a.icon} name={c.name} size={32} />{/if}
							<span class="words"><b>{c.name}</b><span class="state {c.cls}">{c.text}</span></span>
							{#if (c.app === 'radarr' || c.app === 'sonarr' || c.app === 'lidarr') && stuckAt[c.app]}<span class="flag">{stuckAt[c.app]} stuck</span>{/if}
						</svelte:element>
					{/if}
				{/each}
				{#each columns as k (k.col)}
					{#each [['above', k.above], ['below', k.below]] as [side, s] (side)}
						{@const rows = s.list.length + (s.more ? 1 : 0)}
						{#each s.list as i, n (i.id)}
							<button type="button" class="tchip" class:bad={i.state === 'stuck'} style="left: {X[k.col]}px; width: {cw}px; top: {side === 'above' ? MID - CH / 2 - 14 - (rows - n) * 32 + 4 : MID + CH / 2 + 12 + n * 32}px" title="{i.title}{i.part ? `, ${i.part}` : ''}: {i.reason ?? chipText(i)}" onclick={() => find(i)}>
								{#if i.pct && i.stage === 'download'}<span class="fill" class:bad={i.state === 'stuck'} style="width: {i.pct}%"></span>{/if}
								<span class="t">{i.title}</span><span class="w">{chipText(i)}</span>
							</button>
						{/each}
						{#if s.more}<span class="more" style="left: {X[k.col]}px; width: {cw}px; top: {side === 'above' ? MID - CH / 2 - 14 - 28 : MID + CH / 2 + 12 + s.list.length * 32}px">+{s.more} more</span>{/if}
					{/each}
				{/each}
				{#if data.storage}
					<span class="disk" class:full={data.storage.pct >= 90} style="left: {X[4]}px">{data.storage.name}{data.storage.pct ? ` is ${Math.round(data.storage.pct)}% full` : ''}, {bytes(data.storage.free)} left</span>
				{/if}
			</div>
		</div>

		<div class="strip">
			<svg aria-hidden="true" preserveAspectRatio="none">
				<Cable x1={0} y1={3} x2={600} y2={3} color="#ff9f43" live={live.has('movie')} dim={lane !== 'all' && lane !== 'movie'} />
				<Cable x1={0} y1={13} x2={600} y2={13} color="#5ab0ff" live={live.has('tv')} dim={lane !== 'all' && lane !== 'tv'} />
			</svg>
			{#each strip as s (s.app)}
				<span class="step"><span class="ico"><Icon ref={apps[s.app].icon} name={apps[s.app].name} size={30} /></span><span class:bad={s.bad} class:good={s.good}>{s.text}</span></span>
			{/each}
		</div>
		{#if data.storage?.pct >= 90}<div class="stripdisk">{data.storage.name} is {Math.round(data.storage.pct)}% full, {bytes(data.storage.free)} left</div>{/if}
	</section>

	<div class="tabs" role="group" aria-label="Show">
		{#each TABS as t (t.id)}
			<button type="button" aria-pressed={tab === t.id} class:on={tab === t.id} onclick={() => (tab = t.id)}><span class="num" style="color: {t.color}">{t.n}</span>{t.label}</button>
		{/each}
	</div>

	{#each SECTIONS.filter((s) => s.show && s.list.length) as s (s.id)}
		<section class="card group">
			<h2><span class="gdot" style="background: {s.dot}"></span>{s.title}{#if s.note}<span class="note">{s.note}</span>{/if}</h2>
			{#each open[s.id] ? s.list : s.list.slice(0, 6) as i (i.id)}
				<div class="title" id="t-{i.id}" class:marked={marked === i.id}>
					<span class="tag {i.kind}">{TAG[i.kind]}</span>
					<span class="what"><b>{i.title}{i.year ? ` (${i.year})` : ''}</b><span class="muted">{[i.part, i.by ? `asked by ${i.by}` : ''].filter(Boolean).join(' · ') || (i.kind === 'movie' && i.state === 'ready' ? 'Movie' : nameOf(i))}</span></span>
					<span class="why">
						{#if i.pct !== null && i.stage === 'download'}
							<span class="prog"><span class="track"><span style="width: {i.pct}%; background: {i.state === 'stuck' ? 'var(--red)' : 'var(--atlas)'}"></span></span>{i.pct}%</span>
							{#if i.reason || i.eta}<span class="muted">{i.reason ?? left(i.eta)}</span>{/if}
						{:else}<span>{i.reason ?? (i.state === 'ready' ? 'In the library' : '')}</span>{/if}
					</span>
					<span class="when muted">{age(i.since)}{i.since && i.state === 'ready' ? ' ago' : ''}</span>
					<span class="acts">
						{#if app.actionsEnabled && i.queue_id && i.state === 'stuck' && i.stage === 'download'}
							<button type="button" class="btn" class:danger={sure === `retry:${i.id}`} disabled={!!busy} onclick={() => act('retry', i)}>{sure === `retry:${i.id}` ? 'Drop this one?' : 'Try another'}</button>
							<button type="button" class="btn" class:danger={sure === `remove:${i.id}`} disabled={!!busy} onclick={() => act('remove', i)}>{sure === `remove:${i.id}` ? 'Remove it?' : 'Remove'}</button>
						{:else if app.actionsEnabled && i.state === 'waiting' && i.target}
							<button type="button" class="btn" disabled={!!busy} onclick={() => act('search', i)}>{busy === `search:${i.id}` ? 'Searching…' : 'Search now'}</button>
						{/if}
						{#if i.url && !(i.state === 'stuck' && i.stage === 'download')}<a class="btn" href={i.url} target="_blank" rel="noopener noreferrer">Open in {nameOf(i)}</a>{/if}
					</span>
				</div>
			{/each}
			{#if s.list.length > 6}<button type="button" class="all" onclick={() => (open[s.id] = !open[s.id])}>{open[s.id] ? 'Show fewer' : `Show all ${s.list.length}`}</button>{/if}
		</section>
	{/each}
	{#if !SECTIONS.some((s) => s.show && s.list.length)}
		<div class="card" style="padding: 20px; color: var(--muted)">{tab === 'stuck' ? 'Nothing needs you.' : tab === 'ready' ? 'Nothing new in the library this week.' : 'Nothing in progress.'}</div>
	{/if}
{/if}

<style>
	.trouble { padding: 14px 18px; display: flex; flex-direction: column; gap: 6px; border-color: #5a4520; background: #221c12; color: #f0d9a8; }
	.flow { border: 1px solid var(--line); border-radius: 14px; background: #10151d; min-width: 0; }
	.bar2 { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 14px 18px 0; }
	.seg { display: flex; flex-wrap: wrap; gap: 4px; padding: 3px; border-radius: 10px; background: #171d27; }
	.seg button { min-height: 36px; padding: 0 13px; border: 0; border-radius: 8px; background: transparent; color: var(--text); font: 13px Inter, sans-serif; cursor: pointer; display: flex; align-items: center; gap: 8px; }
	.seg button:hover { background: #202836; }
	.seg button.on { background: #2a3546; }
	.key { width: 14px; height: 4px; border-radius: 2px; }
	.quiet { margin-left: auto; min-height: 36px; padding: 0 12px; border: 0; background: transparent; color: var(--muted); font: 13px Inter, sans-serif; cursor: pointer; }
	.quiet:hover { color: var(--text); }
	.scroll { overflow-x: auto; }
	.canvas { position: relative; height: 400px; margin: 0 auto; }
	.canvas > svg { position: absolute; inset: 0; overflow: visible; }
	.node { position: absolute; padding: 0 11px; border: 1px solid #2c3544; border-radius: 13px; background: #171d27; color: var(--text); text-decoration: none; display: flex; align-items: center; gap: 10px; }
	a.node:hover { border-color: var(--atlas); color: var(--text); }
	.words { min-width: 0; display: flex; flex-direction: column; }
	.words b { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.state { font-size: 12px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.info { color: #9ccfff; } .good { color: #7fe3b0; } .warn { color: var(--yellow); } .bad { color: #ff9c9c; }
	.glyph { flex: 0 0 32px; height: 32px; border-radius: 9px; display: flex; align-items: center; justify-content: center; }
	.glyph svg { width: 20px; height: 20px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.flag { position: absolute; right: -9px; top: -13px; padding: 1px 9px; border-radius: 9px; background: #43201f; border: 1px solid #8a3d39; color: #ffc1bd; font-size: 12px; font-weight: 500; white-space: nowrap; }
	.tchip { position: absolute; height: 28px; padding: 0 9px; border: 1px solid #2c3544; border-radius: 8px; background: #171d27; color: #a9b4c4; font: 12px Inter, sans-serif; cursor: pointer; overflow: hidden; display: flex; align-items: center; justify-content: space-between; gap: 7px; }
	.tchip:hover { border-color: #4a5a73; }
	.tchip.bad { border-color: #6b3230; background: #2b1717; color: #ffc1bd; }
	.tchip .t { position: relative; min-width: 0; color: var(--text); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
	.tchip .w { position: relative; flex: none; }
	.fill { position: absolute; left: 0; top: 0; bottom: 0; background: #1e3650; }
	.fill.bad { background: #5a2927; }
	.more { position: absolute; height: 28px; font-size: 12px; line-height: 28px; text-align: center; color: var(--muted); }
	.disk { position: absolute; top: 366px; font-size: 13px; color: var(--muted); white-space: nowrap; }
	.disk.full, .stripdisk { color: #ff9c9c; }
	.strip, .stripdisk { display: none; }

	.tabs { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 12px; }
	.tabs button { min-height: 64px; padding: 10px 16px; border-radius: 12px; border: 1px solid var(--line); background: var(--panel); color: var(--text); display: flex; align-items: center; gap: 12px; text-align: left; font: 14px Inter, sans-serif; cursor: pointer; }
	.tabs button:hover { border-color: #3a475b; }
	.tabs button.on { background: #1a2534; border-color: var(--atlas); }
	.num { font: 700 26px var(--display); }
	.group { padding: 16px 20px 6px; }
	h2 { font-size: 16px; font-weight: 600; display: flex; flex-wrap: wrap; align-items: center; gap: 4px 10px; padding-bottom: 12px; }
	.gdot { width: 9px; height: 9px; border-radius: 5px; }
	.note { font: 400 13px Inter, sans-serif; color: var(--muted); letter-spacing: 0; }
	.title { padding: 13px 0; border-top: 1px solid var(--line-soft); display: flex; flex-wrap: wrap; align-items: center; gap: 10px 16px; scroll-margin: 90px; }
	.title.marked { background: #1a2534; box-shadow: 0 0 0 8px #1a2534; border-radius: 4px; }
	.tag { flex: 0 0 54px; padding: 3px 0; border-radius: 7px; font-size: 12px; font-weight: 500; text-align: center; }
	.tag.movie { background: #33261a; color: #ffc48a; } .tag.tv { background: #182838; color: #9ccfff; } .tag.music { background: #272238; color: #cfc2ff; }
	.what { flex: 1 1 220px; min-width: 0; display: flex; flex-direction: column; overflow-wrap: anywhere; }
	.what b { font-weight: 600; }
	.what .muted, .why, .when { font-size: 13px; }
	.why { flex: 1 1 240px; min-width: 0; display: flex; flex-direction: column; gap: 4px; overflow-wrap: anywhere; }
	.prog { display: flex; align-items: center; gap: 10px; }
	.track { flex: 1; max-width: 220px; height: 6px; border-radius: 3px; background: #222a36; overflow: hidden; }
	.track span { display: block; height: 100%; }
	.when { flex: 0 0 76px; }
	.acts { flex: 0 1 270px; display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; }
	.all { min-height: 44px; padding: 0; border: 0; background: transparent; color: var(--atlas); font: 13px Inter, sans-serif; cursor: pointer; }
	button:focus-visible, a:focus-visible { outline: 2px solid var(--atlas); outline-offset: 2px; }

	@media (max-width: 760px) {
		.scroll { display: none; }
		.quiet { display: none; }
		.bar2 { padding: 10px 10px 0; }
		.seg { width: 100%; } .seg button { flex: 1; justify-content: center; padding: 0 6px; min-height: 40px; }
		.strip { display: flex; position: relative; padding: 16px 6px 14px; }
		.strip > svg { position: absolute; left: 10%; width: 80%; top: 31px; height: 16px; overflow: hidden; }
		.step { position: relative; flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: center; gap: 7px; font-size: 12px; color: var(--muted); white-space: nowrap; }
		.ico { width: 46px; height: 46px; border-radius: 13px; border: 1px solid #2c3544; background: #171d27; display: flex; align-items: center; justify-content: center; }
		.stripdisk { display: block; padding: 0 14px 14px; font-size: 13px; text-align: center; }
		.tabs { grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
		.tabs button { flex-direction: column; align-items: flex-start; justify-content: center; gap: 0; padding: 9px 12px; font-size: 12px; }
		.num { font-size: 22px; }
		.group { padding: 14px 14px 4px; }
		.title { gap: 8px 10px; }
		.what { flex: 1 1 60%; }
		.when { order: -1; margin-left: auto; flex: none; }
		.tag { order: -2; }
		.what { flex: 1 1 100%; }
		.why { flex: 1 1 100%; }
		.track { max-width: none; }
		.acts { flex: 1 1 100%; justify-content: stretch; }
		.acts .btn { flex: 1; height: 44px; font-size: 14px; }
	}
</style>
