<script>
	import { onMount } from 'svelte';
	import { app, refreshHealth, loadSchedules } from '#lib/store.svelte.js';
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
	const asleep = (d) => /^asleep/.test(d.error ?? '');
	function diskState(d) {
		if (asleep(d)) return ['unk', 'Asleep'];
		if (d.passed === false) return ['bad', 'Failing'];
		const bad = (d.reallocated ?? 0) + (d.pending ?? 0) + (d.uncorrectable ?? 0) + (d.media_errors ?? 0);
		if (bad > 0 || (d.percent_used ?? 0) >= 90 || (d.temp_c ?? 0) >= 55) return ['warn', 'Watch'];
		if (d.passed === true) return ['ok', 'Passed'];
		return ['unk', d.error ? 'No data' : 'Unknown'];
	}
	function pxState(d) {
		const h = (d.health || '').toUpperCase();
		if (h && !['PASSED', 'OK', 'UNKNOWN'].includes(h)) return ['bad', h];
		if (d.wearout != null && d.wearout <= 10) return ['warn', 'Watch'];
		return h === 'PASSED' || h === 'OK' ? ['ok', 'Passed'] : ['unk', 'Unknown'];
	}
	const KIND = (k) => (k === 'nvme' ? 'NVMe' : (k ?? '').toUpperCase());
	const hours = (h) => (h == null ? null : h >= 24 * 365 ? `${(h / 8760).toFixed(1)} years on` : `${h.toLocaleString('en-GB')} h on`);
	const lateBackup = (b) => b.newest && Date.now() / 1000 - b.newest > (b.max_hours || 26) * 3600;
	// A VM's virtual disk has no SMART: its host is the one to look at.
	const isVm = (n) => n.health && !n.health.disks.length && (app.proxmox?.nodes ?? []).some((p) => p.guests.some((g) => g.name === n.name));
	const withDisks = $derived(app.nodes.filter((n) => !isVm(n)).sort((a, b) => (b.health?.disks.length ?? 0) - (a.health?.disks.length ?? 0)));
	const vms = $derived(app.nodes.filter(isVm));
	const folders = $derived(app.nodes.flatMap((n) => (n.health?.backups ?? []).map((b) => ({ ...b, node: n.name }))));
	// Backup scripts run by cron or a timer.
	onMount(() => loadSchedules().catch(() => {}));
	const jobs = $derived((app.schedules?.nodes ?? []).flatMap((n) => (n.schedules?.jobs ?? []).filter((j) => !j.system && j.enabled && /backup|restic|borg/i.test(`${j.name} ${j.command ?? ''}`)).map((j) => ({ ...j, node: n.node }))));
	const JOB = { ok: ['ok', 'OK'], ran: ['ok', 'Ran'], running: ['unk', 'Running'], failed: ['bad', 'Failed'], missed: ['warn', 'Missed'], warning: ['warn', 'Check log'] };
	const pxBackups = $derived((app.proxmox?.nodes ?? []).flatMap((n) => n.guests.filter((g) => !g.template).map((g) => ({ ...g, host: n.name }))));
</script>

<svelte:head><title>Othrys — Disks & backups</title></svelte:head>

<div class="head">
	<h1 class="ptitle">Disks & backups</h1>
	<span class="muted sub">SMART every 6 h, backups every hour</span>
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

<div class="pcols">
	{#each withDisks as n (n.name)}
		{@const h = n.health}
		<section class="card">
			<div class="srow">
				<span class="dot" style="background: {nodeColor(n.name)}"></span>
				<h2 class="sname">{n.name}</h2>
				{#if app.actionsEnabled && n.info?.stacks}<button type="button" class="btn sm" title={h ? `Read ${ago(h.ts)}` : undefined} disabled={checking[n.name] || !n.connected} onclick={() => check(n.name)}>{checking[n.name] ? 'Checking…' : 'Check now'}</button>{/if}
			</div>
			{#if !h}
				<div class="dim pad">{n.info?.stacks ? 'Waiting for the first reading…' : 'Update this agent to see disk health and backups.'}</div>
			{:else}
				<div class="list">
					{#each h.disks as d (d.device)}
						{@const [cls, word] = diskState(d)}
						<div class="row">
							<div class="t"><span class="name">{d.device}{asleep(d) && !d.model ? '' : `, ${d.model || 'unknown model'}`}</span><span class="pill {cls}">{word}</span></div>
							<div class="facts">
								{#if d.size_bytes || d.kind}<span>{d.size_bytes ? `${bytes(d.size_bytes)} ` : ''}{KIND(d.kind)}</span>{/if}
								{#if d.temp_c != null}<span class:warn={d.temp_c >= 55}>{Math.round(d.temp_c)} °C</span>{/if}
								{#if hours(d.power_on_hours)}<span>{hours(d.power_on_hours)}</span>{/if}
								{#if d.reallocated != null}<span class:warn={d.reallocated > 0}>{d.reallocated} reallocated</span>{/if}
								{#if d.pending}<span class="warn">{d.pending} pending</span>{/if}
								{#if d.uncorrectable}<span class="warn">{d.uncorrectable} uncorrectable</span>{/if}
								{#if d.media_errors}<span class="warn">{d.media_errors} media errors</span>{/if}
								{#if d.percent_used != null}<span class:warn={d.percent_used >= 90}>{d.percent_used}% worn</span>{/if}
								{#if d.error}<span class="dim">{d.error}</span>{/if}
							</div>
						</div>
					{:else}
						<div class="dim pad">{h.note ?? 'No disks reported.'}</div>
					{/each}
				</div>
			{/if}
		</section>
	{/each}

	{#each app.proxmox?.nodes ?? [] as n (n.name)}
		<section class="card">
			<div class="srow">
				<span class="dot" style="background: #e57000"></span>
				<h2 class="sname">{n.name}</h2><span class="muted sm">Proxmox host</span>
			</div>
			<div class="list">
				{#each n.disks as d (d.device)}
					{@const [cls, word] = pxState(d)}
					<div class="row">
						<div class="t"><span class="name">{d.device}, {d.model || 'disk'}</span><span class="pill {cls}">{word}</span></div>
						<div class="facts"><span>{bytes(d.size)} {KIND(d.kind)}</span>{#if d.wearout != null}<span class:warn={d.wearout <= 10}>{d.wearout}% life left</span>{/if}</div>
					</div>
				{:else}
					<div class="dim pad">The API token can't read the disks (it needs Sys.Audit).</div>
				{/each}
			</div>
		</section>
	{/each}

	{#if pxBackups.length || folders.length || jobs.length}
		<section class="card">
			<div class="srow"><h2 class="sname">Backups</h2></div>
			<div class="list">
				{#each pxBackups as g (g.host + g.vmid)}
					{@const late = g.last_backup && Date.now() / 1000 - g.last_backup.ts > 26 * 3600}
					<div class="row">
						<div class="t"><span class="name">{g.kind === 'lxc' ? 'Container' : 'VM'} {g.name || g.vmid}</span><span class="pill {!g.last_backup ? 'unk' : late ? 'warn' : 'ok'}">{!g.last_backup ? 'None' : late ? 'Late' : 'OK'}</span></div>
						<div class="facts">{#if g.last_backup}<span class:warn={late}>{ago(g.last_backup.ts)}</span>{#if g.last_backup.size}<span>{bytes(g.last_backup.size)}</span>{/if}{#if g.last_backup.storage}<span>{g.last_backup.storage}</span>{/if}{:else}<span>no backups found</span>{/if}{#if g.backup_hint}<span class="warn">{g.backup_hint}</span>{/if}</div>
					</div>
				{/each}
				{#each jobs as j (j.node + j.id)}
					{@const [cls, word] = JOB[j.status] ?? ['unk', 'Not yet']}
					<a class="row" href="/schedules">
						<div class="t"><span class="name">{j.name}</span><span class="pill {cls}">{word}</span></div>
						<div class="facts">{#if j.last_run ?? j.last_output}<span>{ago(j.last_run ?? j.last_output)}</span>{/if}<span>{j.human ?? j.schedule}</span><span>{j.node}</span></div>
					</a>
				{/each}
				{#each folders as b (b.node + b.name)}
					<div class="row">
						<div class="t"><span class="name">{b.name}</span><span class="pill {b.error || lateBackup(b) ? 'warn' : 'ok'}">{b.error ? 'Check' : lateBackup(b) ? 'Late' : 'OK'}</span></div>
						<div class="facts">
							{#if b.error}<span class="warn">{b.error}</span>{:else}{#if b.newest}<span class:warn={lateBackup(b)}>newest file {ago(b.newest)}</span>{/if}<span>{b.files.toLocaleString('en-GB')} files, {bytes(b.bytes)}</span>{/if}
							<span class="mono">{b.path}</span><span>{b.node}</span>
						</div>
					</div>
				{/each}
			</div>
		</section>
	{/if}
</div>

{#each vms as n (n.name)}
	<p class="dim" style="margin: 0; font-size: 13px">{n.name} is a virtual machine, so its disk is checked on {(app.proxmox?.nodes ?? []).find((p) => p.guests.some((g) => g.name === n.name))?.name ?? 'its host'}.</p>
{/each}

<style>
	.pad { padding: 14px 18px; }
	.srow { display: flex; align-items: center; gap: 10px; padding: 12px 18px; min-height: 58px; box-sizing: border-box; }
	.sname { font-size: 16px; }
	.sm { font-size: 13px; }
	.btn.sm { height: 32px; padding: 0 12px; margin-left: auto; }
	.row { display: flex; flex-direction: column; gap: 4px; padding: 12px 18px; border-top: 1px solid var(--line-soft); color: var(--text); text-decoration: none; }
	a.row:hover { background: rgba(255, 255, 255, 0.025); }
	.t { display: flex; align-items: center; gap: 10px; min-width: 0; }
	.name { font-weight: 600; min-width: 0; overflow-wrap: anywhere; }
	.facts { display: flex; flex-wrap: wrap; gap: 2px 14px; font-size: 13px; color: var(--muted); }
	.warn { color: var(--yellow) !important; }
	.pill { font-size: 12px; font-weight: 500; padding: 2px 8px; border-radius: 8px; white-space: nowrap; }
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
