<script>
	import { onMount } from 'svelte';
	import { app, loadSchedules, refreshSchedules } from '#lib/store.svelte.js';
	import { ago, until, date, nodeColor } from '#lib/format.js';

	let loading = $state(true);
	let open = $state({});
	let showSystem = $state({});
	let checking = $state({});

	onMount(async () => {
		await loadSchedules().catch(() => {});
		loading = false;
	});

	async function check(node) {
		checking[node] = true;
		try {
			await refreshSchedules(node);
		} catch {}
		setTimeout(() => (checking[node] = false), 6000);
	}

	const PILL = {
		ok: ['ok', 'OK'],
		ran: ['ok', 'RAN'],
		running: ['run', 'RUNNING'],
		failed: ['bad', 'FAILED'],
		missed: ['warn', 'MISSED'],
		warning: ['warn', 'CHECK LOG'],
		never: ['unk', 'NOT YET'],
		unknown: ['unk', '—']
	};
	const pill = (s) => PILL[s] ?? PILL.unknown;
	const KIND = { cron: 'cron', timer: 'systemd timer', container: 'container', proxmox: 'Proxmox' };
	const ICON = {
		cron: 'M12 7v5l3 2M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z',
		timer: 'M10 2h4M12 14l3-3M20 14a8 8 0 1 1-16 0 8 8 0 0 1 16 0z',
		container: 'M3 8l9-5 9 5v8l-9 5-9-5zM3 8l9 5 9-5M12 13v8',
		proxmox: 'M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01'
	};

	const nodes = $derived(app.schedules?.nodes ?? []);
	const px = $derived(app.schedules?.proxmox);
	const pxError = $derived(app.proxmox?.backup_jobs_error ?? (px?.configured && !px?.ok ? px?.error : null));
	const mine = (s) => (s?.jobs ?? []).filter((j) => !j.system);
	const system = (s) => (s?.jobs ?? []).filter((j) => j.system);
	const tzNote = (s) => (s?.timezone ? s.timezone : 'UTC');
	const scheduleIssues = $derived(app.issues.filter((i) => i.href === '/schedules'));
	const toggle = (id) => (open[id] = !open[id]);
</script>

<svelte:head><title>Othrys — Schedules</title></svelte:head>

<div class="head">
	<h1 style="font-size: 28px; letter-spacing: -0.02em; margin-right: auto">Scheduled jobs</h1>
	<span class="dim" style="font-size: 12.5px">cron, systemd timers, containers and Proxmox backups · read every 5 min</span>
</div>

{#if scheduleIssues.length}
	<section class="card issues">
		{#each scheduleIssues as i (i.key)}
			<div class="issue" class:error={i.level === 'error'}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4 2.5 20h19z" /><path d="M12 10v4M12 17h.01" /></svg>
				<span style="flex: 1">{i.title}</span><span class="dim" style="font-size: 12px">{ago(i.since)}</span>
			</div>
		{/each}
	</section>
{/if}

{#snippet row(j)}
	{@const [cls, word] = pill(j.status)}
	<div class="job" class:off={!j.enabled}>
		<button type="button" class="row" aria-expanded={!!open[j.id]} onclick={() => toggle(j.id)}>
			<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><path d={ICON[j.kind] ?? ICON.cron} /></svg>
			<div class="main">
				<div class="title">
					<span class="name">{j.name}</span>
					<span class="dim when">{j.human ?? j.schedule}</span>
				</div>
				<div class="facts">
					{#if !j.enabled}<span>disabled</span>{:else if j.next_run}<span title={date(j.next_run)}>next {until(j.next_run)}</span>{/if}
					{#if j.last_run}<span title={date(j.last_run)}>last run {ago(j.last_run)}</span>
					{:else if j.last_output}<span title={date(j.last_output)}>last output {ago(j.last_output)}</span>{/if}
					<span class="mono src">{KIND[j.kind] ?? j.kind} · {j.source}</span>
					{#if j.detail}<span class:warn={j.status !== 'ok'}>{j.detail}</span>{/if}
				</div>
			</div>
			<span class="pill {cls}">{word}</span>
			<svg class="chev" class:up={open[j.id]} viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
		</button>
		{#if open[j.id]}
			<div class="more">
				<dl>
					<dt>Schedule</dt><dd class="mono">{j.schedule}</dd>
					{#if j.command}<dt>{j.kind === 'timer' ? 'Runs' : 'Command'}</dt><dd class="mono wrap">{j.command}</dd>{/if}
					{#if j.user}<dt>User</dt><dd class="mono">{j.user}</dd>{/if}
					{#if j.next_run}<dt>Next</dt><dd>{date(j.next_run)}</dd>{/if}
					{#if j.last_run}<dt>Last run</dt><dd>{date(j.last_run)}</dd>{/if}
					{#if j.log_path}<dt>Log</dt><dd class="mono">{j.log_path}{#if j.last_output} · written {ago(j.last_output)}{/if}</dd>{/if}
				</dl>
				{#if j.log_tail.length}
					<pre class="log">{j.log_tail.join('\n')}</pre>
				{:else if j.kind === 'cron' && !j.log_path}
					<div class="dim" style="font-size: 12px">This job doesn't write to a log file, so there is no output to show.</div>
				{/if}
			</div>
		{/if}
	</div>
{/snippet}

{#if loading && !app.schedules}
	<section class="card"><div class="dim pad">Loading…</div></section>
{/if}

{#each nodes as n (n.node)}
	{@const s = n.schedules}
	<section class="card">
		<div class="srow">
			<span class="dot" style="background: {nodeColor(n.node)}"></span>
			<h2 style="font-size: 17px; margin: 0; flex: 1">{n.node} {#if s}<span class="dim" style="font-size: 12.5px; font-weight: 400">· {tzNote(s)}</span>{/if}</h2>
			{#if s}<span class="dim" style="font-size: 12px">read {ago(s.ts)}</span>{/if}
			{#if app.actionsEnabled && n.supported}<button type="button" class="btn sm" disabled={checking[n.node] || !n.connected} onclick={() => check(n.node)}>{checking[n.node] ? 'Checking…' : 'Check now'}</button>{/if}
		</div>
		{#if !n.supported}
			<div class="dim pad">Update this node's agent to see its scheduled jobs.</div>
		{:else if !s}
			<div class="dim pad">{n.connected ? 'Waiting for the first reading…' : 'This node is offline.'}</div>
		{:else}
			<div class="list">
				{#each mine(s) as j (j.id)}
					{@render row(j)}
				{:else}
					<div class="dim pad">No scheduled jobs of your own on this node.</div>
				{/each}
			</div>
			{#if system(s).length}
				<button type="button" class="sys" aria-expanded={!!showSystem[n.node]} onclick={() => (showSystem[n.node] = !showSystem[n.node])}>
					<svg class="chev" class:up={showSystem[n.node]} viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
					System jobs ({system(s).length}){#if system(s).some((j) => j.status === 'failed')}<span class="warn"> · {system(s).filter((j) => j.status === 'failed').length} failed</span>{/if}
				</button>
				{#if showSystem[n.node]}
					<div class="list">
						{#each system(s) as j (j.id)}{@render row(j)}{/each}
					</div>
				{/if}
			{/if}
			{#each s.notes as note}<div class="dim note">{note}</div>{/each}
		{/if}
	</section>
{/each}

{#if px?.configured}
	<section class="card">
		<div class="srow">
			<span class="dot" style="background: #e57000"></span>
			<h2 style="font-size: 17px; margin: 0; flex: 1">Proxmox <span class="dim" style="font-size: 12.5px; font-weight: 400">· backup jobs</span></h2>
		</div>
		{#if pxError}
			<div class="pad warn" style="font-size: 13.5px">{pxError}</div>
		{:else}
			<div class="list">
				{#each px.jobs as b (b.id)}
					{@render row({
						id: `px:${b.id}`,
						kind: 'proxmox',
						name: b.comment || `Backup ${b.guests === 'all' ? 'of all guests' : `of ${b.guests}`}`,
						schedule: b.schedule,
						human: null,
						command: `vzdump ${b.guests === 'all' ? '--all' : b.guests} → ${b.storage}${b.mode ? ` (${b.mode})` : ''}`,
						source: b.node ? `${b.node} · ${b.storage}` : b.storage,
						enabled: b.enabled,
						next_run: b.next_run,
						last_run: b.last_run,
						status: b.status,
						detail: b.detail,
						log_tail: []
					})}
				{:else}
					<div class="dim pad">No backup jobs in Datacenter → Backup.</div>
				{/each}
			</div>
		{/if}
	</section>
{/if}

<style>
	.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
	.pad { padding: 16px; }
	.srow { display: flex; align-items: center; gap: 10px; padding: 14px 16px; border-bottom: 1px solid var(--line-soft); }
	.btn.sm { height: 32px; padding: 0 12px; font-size: 12.5px; }
	.list > * + * { border-top: 1px solid var(--line-soft); }
	.job.off { opacity: 0.55; }
	.row { all: unset; box-sizing: border-box; width: 100%; display: flex; align-items: center; gap: 12px; padding: 12px 16px; cursor: pointer; }
	.row:hover { background: rgba(255, 255, 255, 0.025); }
	.row:focus-visible { outline: 2px solid var(--accent, #5ab0ff); outline-offset: -2px; }
	.ico { width: 20px; height: 20px; flex: none; fill: none; stroke: var(--muted); stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
	.main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; font-size: 14px; }
	.title { display: flex; align-items: baseline; gap: 10px; flex-wrap: wrap; min-width: 0; }
	.name { font-weight: 600; }
	.when { font-size: 13px; }
	.facts { display: flex; flex-wrap: wrap; gap: 4px 14px; font-size: 12px; color: var(--muted); }
	.src { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
	.warn { color: var(--yellow) !important; }
	.chev { width: 16px; height: 16px; flex: none; fill: none; stroke: var(--muted); stroke-width: 2; transition: transform 0.15s; }
	.chev.up { transform: rotate(180deg); }
	.more { padding: 0 16px 14px 48px; display: flex; flex-direction: column; gap: 10px; }
	dl { display: grid; grid-template-columns: max-content 1fr; gap: 6px 14px; margin: 0; font-size: 12.5px; }
	dt { color: var(--muted); }
	dd { margin: 0; min-width: 0; }
	.wrap { white-space: pre-wrap; word-break: break-all; }
	.log { margin: 0; padding: 10px 12px; background: #0b0f15; border: 1px solid var(--line-soft); border-radius: 8px; font-size: 11.5px; line-height: 1.5; max-height: 260px; overflow: auto; white-space: pre-wrap; word-break: break-word; color: #c9d3e0; }
	.sys { all: unset; box-sizing: border-box; width: 100%; display: flex; align-items: center; gap: 8px; padding: 11px 16px; border-top: 1px solid var(--line-soft); font-size: 12.5px; color: var(--muted); cursor: pointer; }
	.sys:hover { color: var(--text, #e6edf5); }
	.note { font-size: 12px; padding: 8px 16px 12px; border-top: 1px solid var(--line-soft); }
	.pill { font-size: 11px; font-weight: 700; letter-spacing: 0.03em; padding: 4px 9px; border-radius: 11px; white-space: nowrap; }
	.pill.ok { background: #12301f; color: #7fe3b0; }
	.pill.run { background: #13263d; color: #8cc8ff; }
	.pill.warn { background: #2a2112; color: #f2c94c; }
	.pill.bad { background: #3a1c1c; color: #ffb3b3; }
	.pill.unk { background: #1a202b; color: var(--muted); }
	.issues { display: flex; flex-direction: column; overflow: hidden; }
	.issue { display: flex; align-items: center; gap: 12px; padding: 12px 16px; color: #f7e2b5; background: #2a2112; font-size: 14px; }
	.issue + .issue { border-top: 1px solid #4a3a1c; }
	.issue.error { background: #2e1818; color: #ffc4c4; }
	.issue svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	@media (max-width: 640px) {
		.more { padding-left: 16px; }
		.when { flex-basis: 100%; }
	}
</style>
