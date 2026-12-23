<script>
	import { app, guestAction } from '#lib/store.svelte.js';
	import { bytes, uptime, ago, date, pct, levelColor } from '#lib/format.js';
	import { tip } from '#lib/tip.js';

	const px = $derived(app.proxmox);
	const max = 26 * 3600;
	let busy = $state({});
	let confirming = $state(null);
	let msg = $state('');

	async function act(n, g, action) {
		const key = `${g.kind}:${g.vmid}:${action}`;
		if (action !== 'start' && confirming !== key) {
			confirming = key;
			setTimeout(() => confirming === key && (confirming = null), 4000);
			return;
		}
		confirming = null;
		busy[g.vmid] = true;
		const r = await guestAction(n.name, g.kind, g.vmid, action);
		busy[g.vmid] = false;
		msg = r.ok ? `${action} sent to ${g.name || g.vmid}` : r.message;
	}
	const label = (g) => g.name || `${g.kind === 'lxc' ? 'CT' : 'VM'} ${g.vmid}`;
	/** Most of the host's memory is usually one VM's: say whose. */
	function memNote(n) {
		const g = n.guests.filter((g) => g.status === 'running').sort((a, b) => b.maxmem - a.maxmem)[0];
		return g && g.maxmem > n.maxmem * 0.4 ? `${bytes(g.maxmem)} is reserved for ${label(g)}` : '';
	}
	const late = (g) => g.last_backup && Date.now() / 1000 - g.last_backup.ts > max;
</script>

<svelte:head><title>Cronos — Proxmox</title></svelte:head>

<div class="head">
	<h1 class="ptitle">Proxmox</h1>
	{#if px.version}<span class="muted sub">version {px.version}</span>{/if}
	{#if px.url}<a class="btn" style="margin-left: auto" href={px.url} target="_blank" rel="noopener noreferrer">Open the web UI</a>{/if}
</div>

{#if !px.configured}
	<div class="card pad">
		<p style="margin: 0 0 8px">Proxmox is not set up yet.</p>
		<p class="dim" style="margin: 0">Add <span class="mono">OTHRYS_PROXMOX_URL</span> and <span class="mono">OTHRYS_PROXMOX_TOKEN</span> to the hub's .env (see the README).</p>
	</div>
{:else if !px.ok}
	<div class="card err">Can't reach the Proxmox API: {px.error ?? 'waiting for the first answer…'}</div>
{/if}

{#if msg}<div class="card pad" style="padding: 10px 16px; font-size: 13px">{msg}</div>{/if}

{#each px.nodes ?? [] as n (n.name)}
	<section class="card host">
		<div class="hrow">
			<span class="dot" style="background: {n.online ? 'var(--green)' : '#5c6675'}"></span>
			<h2 style="font-size: 18px; margin: 0">{n.name}</h2>
			<span class="dim" style="font-size: 12.5px">{n.online ? `up ${uptime(n.uptime)}` : 'offline'}</span>
			{#if n.temp_c}<span class="mono" style="margin-left: auto; font-size: 13px">{Math.round(n.temp_c)} °C</span>{/if}
		</div>
		<div class="stats">
			<div><div class="label">CPU</div><div class="mono big">{pct(n.cpu * 100)}</div><div class="meter"><span style="width: {n.cpu * 100}%; background: {levelColor(n.cpu * 100, '#5ab0ff')}"></span></div><div class="dim sm">{n.maxcpu} threads</div></div>
			{#if n.maxmem}
				{@const p = (n.mem / n.maxmem) * 100}
				<div><div class="label">Memory</div><div class="mono big" style="color: {p >= 90 ? '#ff9c9c' : ''}">{pct(p)}</div><div class="meter"><span style="width: {p}%; background: {levelColor(p, '#5ab0ff')}"></span></div><div class="dim sm">{bytes(n.mem)} of {bytes(n.maxmem)}{#if memNote(n)}<br />{memNote(n)}{/if}</div></div>
			{/if}
			{#each n.storages.filter((s) => s.active && s.total) as s (s.name)}
				{@const p = (s.used / s.total) * 100}
				<div><div class="label">{s.name}</div><div class="mono big">{pct(p)}</div><div class="meter"><span style="width: {p}%; background: {levelColor(p, '#5ab0ff')}"></span></div><div class="dim sm">{bytes(s.used)} of {bytes(s.total)} · {s.kind}</div></div>
			{/each}
		</div>
	</section>

	<div class="pcols">
	<section class="card">
		<h3 class="sec">Guests</h3>
		<div class="list">
			{#each n.guests.filter((g) => !g.template) as g (g.kind + g.vmid)}
				{@const running = g.status === 'running'}
				<div class="g">
					<span class="dot" style="background: {running ? 'var(--green)' : '#5c6675'}"></span>
					<div class="gmain">
						<div class="gname"><span>{label(g)}</span><span class="kind">{g.kind === 'lxc' ? 'LXC' : 'VM'} {g.vmid}</span></div>
						<div class="dim sm">
							{g.cpus} vCPU · {bytes(g.maxmem)}{#if running} · {pct(g.cpu * 100)} CPU · {bytes(g.mem)} used · up {uptime(g.uptime)}{/if}
						</div>
						<div class="sm" class:warn={late(g)} class:dim={!late(g)}>
							{#if g.last_backup}Last backup {ago(g.last_backup.ts)}{#if g.last_backup.size} · {bytes(g.last_backup.size)}{/if}{#if g.last_backup.storage} · {g.last_backup.storage}{/if}{:else}No backups{/if}{#if g.backup_hint}<br /><span class="warn">{g.backup_hint}</span>{/if}
						</div>
					</div>
					<div class="acts">
						{#if running}
							<button type="button" class="ib" class:danger={confirming === `${g.kind}:${g.vmid}:reboot`} aria-label="Reboot {label(g)}" use:tip={confirming === `${g.kind}:${g.vmid}:reboot` ? `Click again to reboot ${label(g)}` : `Reboot ${label(g)}`} disabled={!app.actionsEnabled || busy[g.vmid]} onclick={() => act(n, g, 'reboot')}>
								<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12a8 8 0 1 1-2.4-5.7M20 4v4h-4" /></svg>
							</button>
							<button type="button" class="ib" class:danger={confirming === `${g.kind}:${g.vmid}:shutdown`} aria-label="Shut down {label(g)}" use:tip={confirming === `${g.kind}:${g.vmid}:shutdown` ? `Click again to shut down ${label(g)}` : `Shut down ${label(g)}`} disabled={!app.actionsEnabled || busy[g.vmid]} onclick={() => act(n, g, 'shutdown')}>
								<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v9" /><path d="M6.3 7.3a8 8 0 1 0 11.4 0" /></svg>
							</button>
						{:else}
							<button type="button" class="ib go" aria-label="Start {label(g)}" use:tip={`Start ${label(g)}`} disabled={!app.actionsEnabled || busy[g.vmid]} onclick={() => act(n, g, 'start')}>
								<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 5v14l11-7z" class="fill" /></svg>
							</button>
						{/if}
					</div>
				</div>
			{:else}
				<div class="dim pad">No guests on {n.name}.</div>
			{/each}
		</div>
	</section>

	{#if n.backup_tasks.length}
		<section class="card">
			<h3 class="sec">Backup runs</h3>
			<div class="list">
				{#each n.backup_tasks.slice(0, 8) as t (t.start + (t.vmid ?? ''))}
					<div class="g" style="padding: 10px 16px">
						<span class="when">{date(t.start)}</span>
						<span class="muted sm took">{t.end ? `${Math.max(1, Math.round((t.end - t.start) / 60))} min` : 'running'}</span>
						{#if n.guests.length > 1 && t.vmid}<span class="muted sm">guest {t.vmid}</span>{/if}
						<span class="pill" class:okp={t.status === 'OK'} class:badp={t.end && t.status !== 'OK'}>{t.end ? t.status : 'running'}</span>
					</div>
				{/each}
			</div>
		</section>
	{/if}
	</div>
{/each}

<style>
	.when { flex: 0 0 104px; font-weight: 500; font-size: 13.5px; }
	.took { flex: 0 0 52px; }
	.pad { padding: 16px; }
	.err { padding: 12px 16px; background: #2a1a1a; color: #ffb3b3; }
	.host { padding: 16px; display: flex; flex-direction: column; gap: 14px; }
	.hrow { display: flex; align-items: center; gap: 10px; }
	.stats { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 16px; }
	.big { font-size: 18px; margin: 4px 0 8px; }
	.sm { font-size: 12px; }
	.meter { height: 6px; border-radius: 3px; background: #222a36; overflow: hidden; margin-bottom: 6px; }
	.meter span { display: block; height: 100%; background: #5ab0ff; border-radius: 3px; }
	.sec { font-size: 13px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); padding: 14px 16px 6px; margin: 0; }
	.list > * + * { border-top: 1px solid var(--line-soft); }
	.g { display: flex; align-items: center; gap: 12px; padding: 12px 12px 12px 16px; }
	.gmain { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
	.gname { display: flex; align-items: center; gap: 8px; font-weight: 500; }
	.kind { font-size: 10.5px; color: var(--muted); background: #1a202b; padding: 2px 7px; border-radius: 9px; }
	.warn { color: var(--yellow); }
	.acts { display: flex; gap: 6px; }
	.ib { width: 40px; height: 40px; display: inline-flex; align-items: center; justify-content: center; border-radius: 10px; border: 1px solid var(--line); background: var(--panel2); color: var(--muted); cursor: pointer; padding: 0; }
	.ib svg { width: 17px; height: 17px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.ib svg .fill { fill: currentColor; stroke: none; }
	.ib:hover:not(:disabled) { color: var(--text); }
	.ib.go:hover:not(:disabled) { color: #7fe3b0; }
	.ib.danger { color: #ff9c9c; border-color: #ff6b6b88; background: #2a1a1a; }
	.ib:disabled { opacity: 0.4; cursor: default; }
	.pill { font-size: 11.5px; font-weight: 600; padding: 3px 9px; border-radius: 11px; background: #1a202b; color: var(--muted); white-space: nowrap; }
	.okp { background: #12301f; color: #7fe3b0; }
	.badp { background: #3a1c1c; color: #ffb3b3; }
</style>
