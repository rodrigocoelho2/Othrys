<script>
	/** The "⋯" menu of a card. A card on two nodes picks the node first. */
	import { app } from '#lib/store.svelte.js';
	import { nodeColor } from '#lib/format.js';
	import { isUnit } from '#lib/board.js';
	import { runOn, setFavourite, linksOf, ICON } from '#lib/actions.svelte.js';

	let { card, onclose } = $props();
	let at = $state(0);
	let sure = $state(false);
	const m = $derived(card.members[at] ?? card.members[0]);
	const l = $derived(linksOf(m.s));
	const can = $derived(app.actionsEnabled && l.known);

	let box = $state();
	$effect(() => {
		box?.querySelector('a, button')?.focus({ preventScroll: true });
		// A narrow card at the left edge (phone): slide the menu back in.
		const left = box?.getBoundingClientRect().left;
		if (left < 10) box.style.right = `${left - 10}px`;
		// The last row of cards: keep the whole menu on screen.
		box?.scrollIntoView({ block: 'nearest' });
	});
	function act(action) {
		if (action === 'stop' && !sure) {
			sure = true;
			setTimeout(() => (sure = false), 4000);
			return;
		}
		onclose();
		runOn(m.s, action);
	}
	function key(e) {
		if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
		e.preventDefault();
		const all = [...box.querySelectorAll('a.mi, button.mi')];
		const i = all.indexOf(document.activeElement);
		all[(i + (e.key === 'ArrowDown' ? 1 : -1) + all.length) % all.length]?.focus();
	}
</script>

{#snippet ico(d)}<svg viewBox="0 0 24 24" aria-hidden="true"><path {d} /></svg>{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="menu" role="group" aria-label="Actions for {card.name}" bind:this={box} onkeydown={key}>
	{#if card.members.length > 1}
		<div class="pick">
			{#each card.members as x, i (x.s.id)}
				<button type="button" class:on={i === at} aria-pressed={i === at} onclick={() => ((at = i), (sure = false))}><span class="dot" style="background: {nodeColor(x.s.node)}"></span>{x.s.node}</button>
			{/each}
		</div>
	{/if}
	{#if card.url}<a class="mi" href={card.url} target="_blank" rel="noopener noreferrer" onclick={onclose}>{@render ico(ICON.open)}Open</a>{/if}
	{#if can && l.running}<button type="button" class="mi" onclick={() => act('restart')}>{@render ico(ICON.restart)}Restart</button>{/if}
	{#if can && !l.running}<button type="button" class="mi" onclick={() => act('start')}>{@render ico(ICON.start)}Start</button>{/if}
	{#if can && l.logs}<a class="mi" href={l.logs} onclick={onclose}>{@render ico(ICON.logs)}Logs</a>{/if}
	{#if l.stack}<a class="mi" href={l.stack} onclick={onclose}>{@render ico(ICON.stack)}Open stack</a>{/if}
	{#if isUnit(m.s)}<a class="mi" href={`/terminal?node=${encodeURIComponent(m.s.node ?? '')}`} onclick={onclose}>{@render ico(ICON.shell)}Shell on {m.s.node}</a>{/if}
	{#if app.actionsEnabled}
		<button type="button" class="mi" onclick={() => (onclose(), setFavourite(card, !card.favourite))}><span class="star" class:on={card.favourite}>{@render ico(ICON.star)}</span>{card.favourite ? 'Remove from favourites' : 'Add to favourites'}</button>
	{/if}
	{#if can && l.running}<button type="button" class="mi stop" onclick={() => act('stop')}>{@render ico(ICON.stop)}{sure ? 'Click again to stop' : 'Stop'}</button>{/if}
	{#if isUnit(m.s)}<p>Runs on {m.s.node} itself, not in a container.</p>{/if}
</div>

<style>
	.menu {
		position: absolute; z-index: 5; top: calc(100% + 4px); right: 0; min-width: 210px; padding: 6px; border-radius: 12px;
		border: 1px solid #2f3a4a; background: #1a202b; box-shadow: 0 14px 34px rgba(0, 0, 0, 0.55); display: flex; flex-direction: column;
	}
	.mi {
		min-height: 36px; padding: 0 10px; border: 0; border-radius: 8px; background: transparent; color: var(--text); font: 13px Inter, sans-serif;
		text-align: left; text-decoration: none; cursor: pointer; display: flex; align-items: center; gap: 10px; white-space: nowrap;
	}
	.mi:hover, .mi:focus-visible { background: #262f3d; color: #fff; outline: 0; }
	.mi.stop { color: #ff9c9c; }
	svg { width: 16px; height: 16px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	.star { display: contents; }
	.star.on svg { fill: #f2c94c; stroke: #f2c94c; }
	.pick { display: flex; gap: 4px; padding: 0 0 6px; margin-bottom: 4px; border-bottom: 1px solid #2a3342; }
	.pick button { flex: 1; min-height: 30px; padding: 0 8px; border: 0; border-radius: 7px; background: transparent; color: var(--muted); font: 500 12px Inter, sans-serif; cursor: pointer; display: flex; align-items: center; justify-content: center; gap: 6px; }
	.pick button.on { background: #2a3342; color: #fff; }
	p { margin: 4px 10px 6px; max-width: 200px; font-size: 12px; color: var(--muted); }
	/* The phone's tab bar covers the bottom of the page. */
	@media (max-width: 760px) { .menu { scroll-margin: 70px 0 84px; } }
	@media (hover: none) { .mi { min-height: 44px; } }
</style>
