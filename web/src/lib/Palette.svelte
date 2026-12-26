<script>
	/** Cmd+K: find an app, a page, a stack or a link, and act on it. */
	import { goto } from '$app/navigation';
	import { app, stacksOf } from '#lib/store.svelte.js';
	import { cardState, isUnit } from '#lib/board.js';
	import { runOn, linksOf, ICON } from '#lib/actions.svelte.js';
	import { nodeColor } from '#lib/format.js';

	let q = $state('');
	let sel = $state(0);
	let sure = $state(null);
	let input = $state();
	let dialog = $state();
	const close = () => (app.palette = false);
	$effect(() => {
		// Give the focus back to where it was.
		const before = document.activeElement;
		dialog.showModal();
		input?.focus();
		return () => before?.focus?.({ preventScroll: true });
	});

	const PAGES = $derived([
		['Overview', '/'], ['Stacks', '/stacks'], ...(app.proxmox?.configured ? [['Proxmox', '/proxmox']] : []), ['Disks & backups', '/health'],
		['Map', '/map'], ['Media', '/media'], ['Schedules', '/schedules'], ['Files', '/files'], ['Terminal', '/terminal']
	]);
	// Portuguese words work too.
	const WORDS = { Open: 'abrir', Restart: 'reiniciar', Logs: 'registos', Stack: 'compose', Start: 'ligar iniciar arrancar', Stop: 'parar desligar', 'Go to': 'ir pagina', Shell: 'terminal consola ssh', Link: '' };

	const commands = $derived.by(() => {
		const out = [];
		const add = (verb, what, node, icon, run, extra = {}) => out.push({ key: `${verb}:${what}:${node ?? ''}:${out.length}`, verb, what, node, icon, run, ...extra });
		const go = (href) => () => goto(href);
		const tab = (url) => () => window.open(url, '_blank', 'noopener');
		for (const [name, href] of PAGES) add('Go to', name, null, ICON.page, go(href), { page: true });
		for (const n of app.nodes) add('Go to', n.name, null, ICON.page, go(`/nodes/${n.name}`), { page: true, dot: n.name });
		for (const s of app.services.filter((s) => !s.hidden)) {
			if (s.kind === 'link' && !s.node) {
				add('Link', s.name, null, ICON.open, tab(s.url), { hint: s.group ?? 'link' });
				continue;
			}
			const off = cardState(s, app.nodes).cls === 'off';
			if (s.url && !off) add('Open', s.name, s.node, ICON.open, tab(s.url));
			const l = isUnit(s) || !s.container ? null : linksOf(s);
			if (!l?.known) continue;
			if (app.actionsEnabled) {
				if (l.running) add('Restart', s.name, s.node, ICON.restart, () => runOn(s, 'restart'), { confirm: true });
				else add('Start', s.name, s.node, ICON.start, () => runOn(s, 'start'));
				if (l.logs) add('Logs', s.name, s.node, ICON.logs, go(l.logs));
			}
			if (l.stack) add('Stack', s.name, s.node, ICON.stack, go(l.stack));
			if (app.actionsEnabled && l.running) add('Stop', s.name, s.node, ICON.stop, () => runOn(s, 'stop'), { confirm: true });
		}
		for (const s of stacksOf(app.nodes)) add('Stack', s.name, s.node, ICON.stack, go(`/stacks/${encodeURIComponent(s.node)}/${encodeURIComponent(s.name)}`), { hint: 'compose' });
		if (app.actionsEnabled) for (const n of app.nodes.filter((n) => n.info?.terminal)) add('Shell', n.name, null, ICON.shell, go(`/terminal?node=${encodeURIComponent(n.name)}`), { dot: n.name });
		return out;
	});

	const plain = (s) => s.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
	const words = $derived(plain(q).split(/\s+/).filter(Boolean));
	const VERB_RANK = ['Go to', 'Open', 'Restart', 'Start', 'Logs', 'Stack', 'Shell', 'Stop', 'Link'];
	/** Every word must start a word of the command; matches in the name count most. */
	function score(c) {
		let total = 0;
		const name = plain(c.what);
		const verb = plain(`${c.verb} ${WORDS[c.verb]}`).split(' ');
		const rest = plain(`${c.node ?? ''} ${c.hint ?? ''}`).split(' ');
		for (const w of words) {
			if (name.startsWith(w)) total += 5;
			else if (name.split(/[\s-]+/).some((x) => x.startsWith(w))) total += 4;
			else if (verb.some((x) => x.startsWith(w))) total += 3;
			else if (rest.some((x) => x.startsWith(w))) total += 2;
			else if (w.length > 2 && name.includes(w)) total += 1;
			else return -1;
		}
		return total;
	}
	const results = $derived.by(() => {
		if (!words.length) return commands.filter((c) => c.page);
		const seen = new Set();
		return commands
			.map((c) => ({ c, n: score(c) }))
			.filter((x) => x.n >= 0)
			.sort((a, b) => b.n - a.n || VERB_RANK.indexOf(a.c.verb) - VERB_RANK.indexOf(b.c.verb) || a.c.what.length - b.c.what.length || a.c.what.localeCompare(b.c.what))
			.map((x) => x.c)
			// The stack "jellyfin" and the app "Jellyfin" are the same line.
			.filter((c) => {
				const k = `${c.verb}|${plain(c.what)}|${c.node ?? ''}`;
				return !seen.has(k) && seen.add(k);
			})
			.slice(0, 9);
	});
	const at = $derived(Math.min(sel, Math.max(0, results.length - 1)));

	function run(c) {
		if (c.confirm && sure !== c.key) {
			sure = c.key;
			return;
		}
		close();
		c.run();
	}
	function key(e) {
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			e.preventDefault();
			if (!results.length) return;
			sel = (at + (e.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length;
			sure = null;
		} else if (e.key === 'Enter' && !e.isComposing) {
			e.preventDefault();
			if (results[at]) run(results[at]);
		}
	}
	$effect(() => {
		at;
		dialog?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
	});
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog bind:this={dialog} aria-label="Command palette" onclose={close} onclick={(e) => e.target === dialog && close()}>
	<div class="box">
		<label class="in">
			<svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICON.search} /></svg>
			<input
				bind:this={input} bind:value={q} onkeydown={key} oninput={() => ((sel = 0), (sure = null))} type="text" placeholder="restart jellyfin, logs kardia, open grafana"
				role="combobox" aria-expanded="true" aria-controls="palette-list" aria-activedescendant={results.length ? `cmd-${at}` : undefined} aria-label="Command" autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="go"
			/>
			<button type="button" class="x" aria-label="Close" onclick={close}>esc</button>
		</label>
		<ul id="palette-list" role="listbox" aria-label="Commands">
			{#each results as c, i (c.key)}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<li id="cmd-{i}" role="option" aria-selected={i === at} class:on={i === at} class:ask={sure === c.key} onclick={() => ((sel = i), run(c))} onpointermove={() => sel !== i && ((sel = i), (sure = null))}>
					<svg viewBox="0 0 24 24" aria-hidden="true"><path d={c.icon} /></svg>
					{#if sure === c.key}
						<span class="what">Press Enter again to {c.verb.toLowerCase()} {c.what}</span>
					{:else}
						<span class="verb">{c.verb}</span><span class="what">{c.what}</span>
					{/if}
					<span class="where">{#if c.node || c.dot}<span class="dot" style="background: {nodeColor(c.node ?? c.dot)}"></span>{/if}{c.node ?? c.hint ?? ''}</span>
				</li>
			{:else}
				<li class="none">No app, page or action matches that.</li>
			{/each}
		</ul>
		<div class="keys" aria-hidden="true"><span>↑↓ choose</span><span>↵ run</span><span>esc close</span></div>
	</div>
</dialog>

<style>
	dialog { width: min(640px, calc(100vw - 24px)); max-width: none; margin: 12vh auto auto; padding: 0; border: 0; background: none; color: var(--text); overflow: visible; }
	dialog::backdrop { background: rgba(5, 7, 10, 0.68); }
	.box { border-radius: 16px; border: 1px solid #2f3a4a; background: var(--panel); box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6); overflow: hidden; }
	.in { display: flex; align-items: center; gap: 12px; padding: 0 16px 0 18px; border-bottom: 1px solid var(--line); }
	input { flex: 1; min-width: 0; height: 56px; border: 0; outline: 0; background: transparent; color: #fff; font: 17px Inter, sans-serif; }
	input::placeholder { color: #7d8898; }
	.x { border: 1px solid #2c3544; background: #222a36; color: var(--muted); border-radius: 6px; font: 500 11px var(--mono); padding: 4px 8px; cursor: pointer; }
	svg { width: 18px; height: 18px; flex: none; fill: none; stroke: var(--muted); stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
	ul { list-style: none; margin: 0; padding: 8px; max-height: min(56vh, 430px); overflow-y: auto; }
	li { min-height: 44px; padding: 0 12px; border-radius: 10px; display: flex; align-items: center; gap: 8px; cursor: pointer; }
	li svg { margin-right: 4px; }
	li.on { background: #222a36; }
	li.ask { background: #3a2f16; }
	li.none { color: var(--muted); cursor: default; }
	.verb { color: var(--muted); }
	.what { font-weight: 600; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.where { margin-left: auto; display: flex; align-items: center; gap: 7px; font-size: 12px; color: var(--muted); white-space: nowrap; }
	.keys { display: flex; gap: 18px; padding: 10px 20px; border-top: 1px solid var(--line); font-size: 12px; color: var(--muted); }
	@media (max-width: 760px) { dialog { margin-top: 12px; } .keys { display: none; } ul { max-height: 50vh; } }
</style>
