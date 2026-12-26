<script>
	/** What Cronos knows about a machine right now: load, containers, disks. */
	import { app } from '#lib/store.svelte.js';
	import { levelColor, nodeColor, pct } from '#lib/format.js';
	import { tempOf, mergeCards } from '#lib/board.js';
	import Icon from '#lib/Icon.svelte';
	let { d, compact = false } = $props();

	const px = $derived(d.proxmox ? app.proxmox?.nodes?.[0] : null);
	const vm = $derived(d.vms.find((v) => v.node) ?? null);
	const name = $derived(d.node ?? vm?.node ?? null);
	const n = $derived(app.nodes.find((x) => x.name === name) ?? null);
	const temp = $derived(n ? tempOf(n, app.proxmox) : null);
	const running = $derived(n?.containers.filter((c) => c.state === 'running').length ?? 0);
	const icons = $derived(name ? mergeCards(app.services.filter((s) => s.node === name && s.kind !== 'link' && !s.hidden && s.state === 'running'), app.nodes).slice(0, 13) : []);
	const disks = $derived((n?.metrics?.disks ?? []).slice(0, 3).map((x) => ({ name: x.path === '/' ? 'Disk' : x.path.replace(/^\//, ''), p: x.total ? (x.used / x.total) * 100 : 0 })));
	const ram = $derived(n?.metrics?.mem_total ? (n.metrics.mem_used / n.metrics.mem_total) * 100 : null);
	const up = $derived(d.proxmox ? (px ? px.online !== false : app.proxmox?.ok) : n?.connected);
</script>

{#snippet inside()}
	{#if n?.connected}
		{#if !compact}<span class="icons">{#each icons as c (c.id)}<Icon ref={c.s.icon} name={c.name} size={28} />{/each}</span>{/if}
		<span class="load">{running} containers running, CPU {pct(n.metrics?.cpu_pct)}{#if ram !== null}, RAM {pct(ram)}{/if}</span>
		<span class="disks">
			{#each disks as k (k.name)}
				<span class="disk"><span class="dl"><span>{k.name}</span><span style="color: {k.p >= 90 ? '#ff9c9c' : ''}">{pct(k.p)}</span></span><span class="bar"><div style="width: {Math.min(100, k.p)}%; background: {levelColor(k.p, nodeColor(name))}"></div></span></span>
			{/each}
		</span>
	{:else}<span class="load">{name} is offline</span>{/if}
{/snippet}

<span class="top"><span class="dot" style="background: {up ? (d.node ? nodeColor(d.node) : 'var(--green)') : 'var(--red)'}"></span><b>{d.name}</b>{#if temp}<span class="t">{Math.round(temp)} °C</span>{/if}</span>
<span class="about">{d.about}{#if d.ip}<span class="ip">{d.ip}</span>{/if}</span>
{#if vm && !d.node}
	<span class="vm">
		<span class="top small"><span class="dot" style="background: {n?.connected ? nodeColor(name) : 'var(--red)'}"></span><b>{vm.name}</b><span class="ref">VM{vm.ref ? ` ${vm.ref}` : ''}</span><span class="ip end">{vm.ip}</span></span>
		{@render inside()}
	</span>
{:else}{@render inside()}{/if}

<style>
	.top { display: flex; align-items: center; gap: 9px; min-width: 0; }
	.top b { font: 600 17px var(--display); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.top.small b { font: 600 14px Inter, sans-serif; }
	.dot { width: 9px; height: 9px; border-radius: 5px; flex: 0 0 9px; }
	.t { margin-left: auto; font: 500 12px var(--mono); }
	.about { font-size: 13px; color: var(--muted); display: flex; gap: 10px; justify-content: space-between; white-space: nowrap; overflow: hidden; }
	.ip { font: 500 12px/1.6 var(--mono); color: #a3b1c4; } .end { margin-left: auto; }
	.ref, .load { font-size: 13px; color: #a3b1c4; }
	.icons { display: flex; flex-wrap: wrap; align-items: center; gap: 9px; }
	.vm { flex: 1; min-height: 0; border: 1px solid #2a3a50; border-radius: 10px; background: #131d2a; padding: 12px 14px; display: flex; flex-direction: column; gap: 11px; }
	.disks { margin-top: auto; display: flex; flex-direction: column; gap: 9px; }
	.disk { display: flex; flex-direction: column; gap: 5px; font-size: 13px; }
	.dl { display: flex; justify-content: space-between; }
	.bar { display: block; }
</style>
