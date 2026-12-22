<script>
	import { app, refreshHealth } from '#lib/store.svelte.js';
	import { bytes, ago, nodeColor } from '#lib/format.js';

	let checking = $state({});
	async function check(node) {
		checking[node] = true;
		try {
			await refreshHealth(node);
		} catch {}
		setTimeout(() => (checking[node] = false), 8000);
	}

	// A disk needs a look when SMART fails, sectors go bad, it wears out or runs hot.
	function diskState(d) {
		if (d.passed === false) return ['bad', 'FAILING'];
		const bad = (d.reallocated ?? 0) + (d.pending ?? 0) + (d.uncorrectable ?? 0) + (d.media_errors ?? 0);
		if (bad > 0 || (d.percent_used ?? 0) >= 90 || (d.temp_c ?? 0) >= 55) return ['warn', 'WATCH'];
		if (d.passed === true) return ['ok', 'PASSED'];
		return ['unk', d.error ? 'NO DATA' : 'UNKNOWN'];
	}
	function pxState(d) {
		const h = (d.health || '').toUpperCase();
		if (h && !['PASSED', 'OK', 'UNKNOWN'].includes(h)) return ['bad', h];
		if (d.wearout != null && d.wearout <= 10) return ['warn', 'WATCH'];
		return h === 'PASSED' || h === 'OK' ? ['ok', h] : ['unk', h || 'UNKNOWN'];
	}
	const hours = (h) => (h == null ? null : h >= 24 * 365 ? `${(h / 8760).toFixed(1)} years on` : `${h.toLocaleString('en-GB')} h on`);
	const lateBackup = (b) => b.newest && Date.now() / 1000 - b.newest > (b.max_hours || 26) * 3600;
	const pxBackups = $derived((app.proxmox?.nodes ?? []).flatMap((n) => n.guests.filter((g) => !g.template).map((g) => ({ ...g, host: n.name }))));
</script>

<svelte:head><title>Othrys — Disks & backups</title></svelte:head>

<div class="head">
	<h1 style="font-size: 28px; letter-spacing: -0.02em; margin-right: auto">Disks & backups</h1>
	<span class="dim" style="font-size: 12.5px">SMART every 6 h · backups every hour</span>
</div>

{#if app.issues.length}
	<section class="card issues">
		{#each app.issues as i (i.key)}
			<a class="issue" class:error={i.level === 'error'} href={i.href}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4 2.5 20h19z" /><path d="M12 10v4M12 17h.01" /></svg>
				<span style="flex: 1">{i.title}</span><span class="dim" style="font-size: 12px">{ago(i.since)}</span>
			</a>
		{/each}
	</section>
{/if}

{#each app.nodes as n (n.name)}
	{@const h = n.health}
	<section class="card">
		<div class="srow">
			<span class="dot" style="background: {nodeColor(n.name)}"></span>
			<h2 style="font-size: 17px; margin: 0; flex: 1">{n.name}</h2>
			{#if h}<span class="dim" style="font-size: 12px">read {ago(h.ts)}</span>{/if}
			{#if app.actionsEnabled && n.info?.stacks}<button type="button" class="btn sm" disabled={checking[n.name] || !n.connected} onclick={() => check(n.name)}>{checking[n.name] ? 'Checking…' : 'Check now'}</button>{/if}
		</div>
		{#if !h}
			<div class="dim pad">{n.info?.stacks ? 'Waiting for the first reading…' : 'Update this agent to see disk health and backups.'}</div>
		{:else}
			<div class="list">
				{#each h.disks as d (d.device)}
					{@const [cls, word] = diskState(d)}
					<div class="row">
						<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="3" /><circle cx="12" cy="12" r="4" /></svg>
						<div class="main">
							<div><span class="mono">{d.device}</span> · {d.model || 'unknown model'} <span class="dim">· {d.kind.toUpperCase()}{d.size_bytes ? ` · ${bytes(d.size_bytes)}` : ''}</span></div>
							<div class="facts">
								{#if d.temp_c != null}<span>{Math.round(d.temp_c)} °C</span>{/if}
								{#if hours(d.power_on_hours)}<span>{hours(d.power_on_hours)}</span>{/if}
								{#if d.reallocated != null}<span class:warn={d.reallocated > 0}>{d.reallocated} reallocated</span>{/if}
								{#if d.pending}<span class="warn">{d.pending} pending</span>{/if}
								{#if d.uncorrectable}<span class="warn">{d.uncorrectable} uncorrectable</span>{/if}
								{#if d.media_errors}<span class="warn">{d.media_errors} media errors</span>{/if}
								{#if d.percent_used != null}<span class:warn={d.percent_used >= 90}>{d.percent_used}% worn</span>{/if}
								{#if d.error}<span class="dim">{d.error}</span>{/if}
							</div>
						</div>
						<span class="pill {cls}">{word}</span>
					</div>
				{:else}
					<div class="dim pad">{h.note ?? 'No disks reported.'}</div>
				{/each}
			</div>
			{#if h.backups.length}
				<h3 class="sec">Backup folders</h3>
				<div class="list">
					{#each h.backups as b (b.name)}
						<div class="row">
							<div class="main">
								<div>{b.name}</div>
								<div class="facts"><span class="mono">{b.path}</span>{#if !b.error}<span>{b.files.toLocaleString('en-GB')} files · {bytes(b.bytes)}</span>{/if}</div>
								<div class="facts">{#if b.error}<span class="warn">{b.error}</span>{:else if b.newest}<span class:warn={lateBackup(b)}>newest file {ago(b.newest)} · expected every {b.max_hours} h</span>{/if}</div>
							</div>
							<span class="pill {b.error || lateBackup(b) ? 'warn' : 'ok'}">{b.error ? 'CHECK' : lateBackup(b) ? 'LATE' : 'OK'}</span>
						</div>
					{/each}
				</div>
			{/if}
		{/if}
	</section>
{/each}

{#each app.proxmox?.nodes ?? [] as n (n.name)}
	<section class="card">
		<div class="srow">
			<span class="dot" style="background: #e57000"></span>
			<h2 style="font-size: 17px; margin: 0; flex: 1">{n.name} <span class="dim" style="font-size: 12.5px; font-weight: 400">· Proxmox host</span></h2>
		</div>
		<div class="list">
			{#each n.disks as d (d.device)}
				{@const [cls, word] = pxState(d)}
				<div class="row">
					<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="3" /><circle cx="12" cy="12" r="4" /></svg>
					<div class="main">
						<div><span class="mono">{d.device}</span> · {d.model || 'disk'} <span class="dim">· {(d.kind || '').toUpperCase()} · {bytes(d.size)}</span></div>
						{#if d.wearout != null}<div class="facts"><span class:warn={d.wearout <= 10}>{d.wearout}% life left</span></div>{/if}
					</div>
					<span class="pill {cls}">{word}</span>
				</div>
			{:else}
				<div class="dim pad">The API token can't read the disks (it needs Sys.Audit).</div>
			{/each}
		</div>
	</section>
{/each}

{#if pxBackups.length}
	<section class="card">
		<h3 class="sec">Proxmox backups</h3>
		<div class="list">
			{#each pxBackups as g (g.host + g.vmid)}
				{@const late = g.last_backup && Date.now() / 1000 - g.last_backup.ts > 26 * 3600}
				<div class="row">
					<div class="main">
						<div>{g.name || g.vmid} <span class="dim">· {g.kind === 'lxc' ? 'LXC' : 'VM'} {g.vmid} on {g.host}</span></div>
						<div class="facts">{#if g.last_backup}<span class:warn={late}>last {ago(g.last_backup.ts)}{#if g.last_backup.size} · {bytes(g.last_backup.size)}{/if}{#if g.last_backup.storage} · {g.last_backup.storage}{/if}</span>{:else}<span>no backups found</span>{/if}{#if g.backup_hint}<span class="warn">{g.backup_hint}</span>{/if}</div>
					</div>
					<span class="pill {!g.last_backup ? 'unk' : late ? 'warn' : 'ok'}">{!g.last_backup ? 'NONE' : late ? 'LATE' : 'OK'}</span>
				</div>
			{/each}
		</div>
	</section>
{/if}

<style>
	.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
	.pad { padding: 16px; }
	.srow { display: flex; align-items: center; gap: 10px; padding: 14px 16px; border-bottom: 1px solid var(--line-soft); }
	.btn.sm { height: 32px; padding: 0 12px; font-size: 12.5px; }
	.list > * + * { border-top: 1px solid var(--line-soft); }
	.row { display: flex; align-items: center; gap: 12px; padding: 12px 16px; }
	.ico { width: 20px; height: 20px; flex: none; fill: none; stroke: var(--muted); stroke-width: 1.7; }
	.main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; font-size: 14px; }
	.facts { display: flex; flex-wrap: wrap; gap: 4px 14px; font-size: 12px; color: var(--muted); }
	.warn { color: var(--yellow) !important; }
	.sec { font-size: 12px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); padding: 14px 16px 4px; margin: 0; border-top: 1px solid var(--line-soft); }
	.pill { font-size: 11px; font-weight: 700; letter-spacing: 0.03em; padding: 4px 9px; border-radius: 11px; white-space: nowrap; }
	.pill.ok { background: #12301f; color: #7fe3b0; }
	.pill.warn { background: #2a2112; color: #f2c94c; }
	.pill.bad { background: #3a1c1c; color: #ffb3b3; }
	.pill.unk { background: #1a202b; color: var(--muted); }
	.issues { display: flex; flex-direction: column; }
	.issue { display: flex; align-items: center; gap: 12px; padding: 12px 16px; color: #f7e2b5; text-decoration: none; background: #2a2112; font-size: 14px; }
	.issue + .issue { border-top: 1px solid #4a3a1c; }
	.issue.error { background: #2e1818; color: #ffc4c4; }
	.issue svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.issues { overflow: hidden; }
</style>
