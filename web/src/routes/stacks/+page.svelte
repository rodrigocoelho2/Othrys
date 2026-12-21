<script>
	import { app, stacksOf } from '#lib/store.svelte.js';
	import { nodeColor } from '#lib/format.js';

	let q = $state('');
	const stacks = $derived(stacksOf(app.nodes).filter((s) => !q.trim() || s.name.includes(q.trim().toLowerCase()) || s.containers.some((c) => c.name.includes(q.trim().toLowerCase()))));
	const byNode = $derived(app.nodes.map((n) => ({ node: n, stacks: stacks.filter((s) => s.node === n.name) })).filter((g) => g.stacks.length));
</script>

<svelte:head><title>Othrys — Stacks</title></svelte:head>

<div class="head">
	<h1 style="font-size: 28px; letter-spacing: -0.02em; margin-right: auto">Stacks</h1>
	<input type="search" class="search" placeholder="Filter stacks" aria-label="Filter stacks" bind:value={q} />
</div>
<p class="dim" style="margin: -8px 0 0; font-size: 13px">Every docker compose project on the nodes, from its containers' labels. Open one to edit its compose file and run pull or up -d.</p>

{#each byNode as g (g.node.name)}
	<section style="display: flex; flex-direction: column; gap: 10px">
		<div class="label" style="display: flex; align-items: center; gap: 8px"><span class="dot" style="background: {nodeColor(g.node.name)}"></span>{g.node.name} · {g.stacks.length}</div>
		<div class="grid">
			{#each g.stacks as s (s.name)}
				{@const all = s.running === s.containers.length}
				<a class="card stack" href={`/stacks/${s.node}/${encodeURIComponent(s.name)}`}>
					<div style="display: flex; align-items: center; gap: 10px">
						<span class="dot" style="background: {s.running === 0 ? '#5c6675' : all ? 'var(--green)' : 'var(--yellow)'}"></span>
						<span style="font-weight: 600; font-size: 15px; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis">{s.name}</span>
						<span class="chip" class:okc={all && s.running} class:warnc={!all && s.running}>{s.running} / {s.containers.length}</span>
					</div>
					<div class="dim mono path">{s.dir ?? 'no compose labels'}</div>
					<div class="dim names">{s.containers.map((c) => c.name).join(' · ')}</div>
				</a>
			{/each}
		</div>
	</section>
{:else}
	<div class="card" style="padding: 20px" class:dim={true}>{q ? 'No stack matches.' : 'No compose stacks found yet.'}</div>
{/each}

<style>
	.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
	.search { height: 38px; padding: 0 12px; border-radius: 9px; background: var(--panel); border: 1px solid var(--line); color: var(--text); outline: 0; min-width: 0; flex: 0 1 260px; }
	.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 12px; }
	.stack { padding: 14px 16px; display: flex; flex-direction: column; gap: 6px; text-decoration: none; color: var(--text); }
	.stack:hover { border-color: #3a4558; }
	.path { font-size: 11.5px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.names { font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.chip { font-size: 11.5px; font-weight: 600; padding: 3px 9px; border-radius: 11px; background: #1a202b; color: var(--muted); }
	.okc { background: #12301f; color: #7fe3b0; }
	.warnc { background: #2a2112; color: #f2c94c; }
</style>
