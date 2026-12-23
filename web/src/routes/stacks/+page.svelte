<script>
	import { app, stacksOf } from '#lib/store.svelte.js';
	import { stackState } from '#lib/board.js';
	import { nodeColor } from '#lib/format.js';

	let q = $state('');
	let view = $state('on');
	const all = $derived(stacksOf(app.nodes).map((s) => ({ ...s, st: stackState(s) })));
	const VIEWS = $derived([
		{ id: 'on', label: 'Running', list: all.filter((s) => !s.st.off) },
		{ id: 'bad', label: 'Needs attention', list: all.filter((s) => s.st.problems.length) },
		{ id: 'off', label: 'Off', list: all.filter((s) => s.st.off) }
	]);
	const needle = $derived(q.trim().toLowerCase());
	// A search looks everywhere, whatever the filter.
	const shown = $derived(needle ? all.filter((s) => s.name.toLowerCase().includes(needle) || s.containers.some((c) => c.name.toLowerCase().includes(needle))) : VIEWS.find((v) => v.id === view).list);
	const byNode = $derived(
		app.nodes
			.map((n) => ({ node: n, stacks: shown.filter((s) => s.node === n.name).sort((a, b) => (b.st.problems.length > 0) - (a.st.problems.length > 0) || a.st.off - b.st.off || a.name.localeCompare(b.name)) }))
			.filter((g) => g.stacks.length)
	);
</script>

<svelte:head><title>Cronos — Stacks</title></svelte:head>

<div class="head">
	<h1 class="ptitle">Stacks</h1>
	<span class="muted sub">every compose project on {app.nodes.length === 2 ? 'both nodes' : 'your nodes'}</span>
	<div class="tools">
		<div class="chips">
			{#each VIEWS as v (v.id)}
				<button type="button" class="chip" class:on={!needle && view === v.id} aria-pressed={!needle && view === v.id} onclick={() => ((view = v.id), (q = ''))}>{v.label} <span class:hot={v.id === 'bad' && v.list.length}>{v.list.length}</span></button>
			{/each}
		</div>
		<input type="search" class="search" placeholder="Find a stack" aria-label="Find a stack" bind:value={q} />
	</div>
</div>

{#each byNode as g (g.node.name)}
	<section style="display: flex; flex-direction: column; gap: 10px">
		<h2 class="nname"><span class="dot" style="background: {nodeColor(g.node.name)}"></span>{g.node.name}</h2>
		<div class="grid">
			{#each g.stacks as s (s.name)}
				{@const p = s.st.problems[0]}
				<a class="card stack {p?.cls ?? ''}" class:off={s.st.off} href={`/stacks/${s.node}/${encodeURIComponent(s.name)}`}>
					<span class="line"><span class="dot" style="background: {p ? (p.cls === 'bad' ? 'var(--red)' : 'var(--yellow)') : s.st.off ? '#6b7686' : 'var(--green)'}"></span><span class="name">{s.name}</span><span class="n">{s.st.off ? 'off' : `${s.st.up.length} running`}</span></span>
					<span class="names mono" title={s.st.names.join(' · ')}>{s.st.names.join(' · ')}</span>
					{#each s.st.problems.slice(0, 3) as x (x.text)}<span class="prob {x.cls}">{x.text}{x.detail ? ` (${x.detail})` : ''}</span>{/each}
					{#if s.st.jobs.length && !s.st.off}<span class="job"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12l5 5 9-10" /></svg>{s.st.jobs.join(', ')} finished OK</span>{/if}
				</a>
			{/each}
		</div>
	</section>
{:else}
	<div class="card muted" style="padding: 20px">{needle ? 'No stack matches.' : view === 'bad' ? 'Nothing needs attention.' : view === 'off' ? 'No stack is off.' : 'No compose stacks found yet.'}</div>
{/each}

<style>
	.tools { margin-left: auto; display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; min-width: 0; }
	.chips { display: flex; flex-wrap: wrap; gap: 4px; }
	.chip { min-height: 34px; padding: 0 12px; font-size: 13px; }
	.hot { color: var(--yellow); }
	.search { height: 36px; padding: 0 12px; border-radius: 9px; background: var(--panel); border: 1px solid var(--line); outline: 0; min-width: 0; width: 180px; }
	.search:focus-visible { border-color: var(--atlas); }
	.nname { display: flex; align-items: center; gap: 8px; font-size: 15px; }
	.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 1fr)); gap: 10px; }
	.stack { padding: 13px 14px; display: flex; flex-direction: column; gap: 5px; text-decoration: none; color: var(--text); min-width: 0; }
	.stack:hover { border-color: #3a4558; color: #fff; }
	.stack.warn { border-color: #5a4a1c; }
	.stack.bad { border-color: #6b2f2f; }
	.stack.off { background: transparent; border-style: dashed; }
	.line { display: flex; align-items: center; gap: 9px; }
	.name { font-weight: 600; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.n { margin-left: auto; font-size: 12px; color: var(--muted); white-space: nowrap; }
	.names { font-size: 12px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.job { display: flex; align-items: center; gap: 6px; font-size: 12px; color: #8b96a6; }
	.job svg { width: 13px; height: 13px; fill: none; stroke: currentColor; stroke-width: 2.5; stroke-linecap: round; stroke-linejoin: round; }
	.prob { font-size: 12px; font-weight: 500; }
	.prob.warn { color: var(--yellow); }
	.prob.bad { color: #ff8a8a; }
	@media (max-width: 760px) { .tools { margin-left: 0; width: 100%; } .search { flex: 1 1 100%; width: auto; height: 42px; } }
</style>
