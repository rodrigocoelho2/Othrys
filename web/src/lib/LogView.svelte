<script>
	import { onMount } from 'svelte';

	/** Live logs of one container (read only), with a filter. */
	let { node, container } = $props();

	const MAX = 3000;
	let lines = $state([]);
	let status = $state('connecting');
	let filter = $state('');
	let follow = $state(true);
	let box;
	let seq = 0;

	const re = $derived.by(() => {
		if (!filter.trim()) return null;
		try {
			return new RegExp(filter, 'i');
		} catch {
			return null;
		}
	});
	const shown = $derived(re ? lines.filter((l) => re.test(l.text)) : lines);

	const ANSI = /\x1b\[[0-9;?]*[ -/]*[@-~]/g;
	function level(t) {
		if (/\b(error|err|fatal|panic|crit(ical)?|fail(ed)?|exception)\b/i.test(t)) return 'err';
		if (/\b(warn(ing)?)\b/i.test(t)) return 'warn';
		return '';
	}
	function push(raw) {
		const add = [];
		for (const l of raw.split('\n')) {
			if (!l.trim()) continue;
			// Docker puts an RFC 3339 timestamp first: show local hh:mm:ss.
			const m = /^(\d{4}-\d\d-\d\dT[\d:.]+Z) ?(.*)$/.exec(l);
			const d = m ? new Date(m[1]) : null;
			const text = (m ? m[2] : l).replace(ANSI, '').replace(/\r/g, '');
			add.push({ id: seq++, time: d && !isNaN(d) ? d.toLocaleTimeString('en-GB', { hour12: false }) : '', text, lvl: level(text) });
		}
		if (!add.length) return;
		lines = lines.length + add.length > MAX ? [...lines, ...add].slice(-MAX) : [...lines, ...add];
	}

	$effect(() => {
		shown.length;
		if (follow && box) requestAnimationFrame(() => (box.scrollTop = box.scrollHeight));
	});

	onMount(() => {
		const proto = location.protocol === 'https:' ? 'wss' : 'ws';
		const ws = new WebSocket(`${proto}://${location.host}/api/nodes/${encodeURIComponent(node)}/logs?container=${encodeURIComponent(container)}&tail=300`);
		ws.binaryType = 'arraybuffer';
		const dec = new TextDecoder();
		let rest = '';
		ws.onopen = () => (status = 'live');
		ws.onmessage = (e) => {
			if (typeof e.data === 'string') {
				const m = JSON.parse(e.data);
				if (m.exit) {
					status = m.exit;
				}
				return;
			}
			// Keep a half line until its end arrives.
			const s = rest + dec.decode(new Uint8Array(e.data), { stream: true });
			const cut = s.lastIndexOf('\n');
			if (cut < 0) {
				rest = s;
				return;
			}
			rest = s.slice(cut + 1);
			push(s.slice(0, cut));
		};
		ws.onclose = () => {
			if (rest) push(rest);
			if (status === 'live' || status === 'connecting') status = 'closed';
		};
		return () => ws.close();
	});

	function onscroll() {
		follow = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
	}
</script>

<div class="lv">
	<div class="bar">
		<input type="search" class="mono" placeholder="filter (regex): error|warn" aria-label="Filter log lines" bind:value={filter} />
		<span class="st" class:live={status === 'live'}>{status === 'live' ? 'live' : status}</span>
		<button type="button" class="chip" onclick={() => (lines = [])}>clear</button>
		{#if !follow}<button type="button" class="chip" onclick={() => { follow = true; box.scrollTop = box.scrollHeight; }}>↓ follow</button>{/if}
	</div>
	<div class="out mono" bind:this={box} {onscroll}>
		{#each shown as l (l.id)}
			<div class="ln {l.lvl}"><span class="t">{l.time}</span>{l.text}</div>
		{:else}
			<div class="dim">{status === 'connecting' ? 'Connecting…' : re ? 'No lines match the filter.' : 'No log lines yet.'}</div>
		{/each}
	</div>
</div>

<style>
	.lv { display: flex; flex-direction: column; height: 100%; min-height: 0; }
	.bar { height: auto; border-radius: 0; background: none; overflow: visible; display: flex; align-items: center; gap: 8px; padding: 8px 10px; border-bottom: 1px solid var(--line); }
	.bar input { flex: 1; min-width: 0; height: 28px; padding: 0 9px; border-radius: 7px; background: var(--panel2); border: 1px solid var(--line); outline: 0; font-size: 12px; }
	.st { font-size: 11px; color: var(--muted); white-space: nowrap; }
	.st.live { color: #7fe3b0; }
	.st.live::before { content: ''; display: inline-block; width: 6px; height: 6px; border-radius: 3px; background: var(--green); margin-right: 5px; vertical-align: 1px; }
	.out { flex: 1; min-height: 0; overflow: auto; padding: 10px 12px; font-size: 11.5px; line-height: 1.65; color: #aeb8c5; background: #0a0d12; }
	.ln { white-space: pre-wrap; word-break: break-word; }
	.t { color: #5c6675; margin-right: 8px; }
	.ln.warn { color: #f2c94c; }
	.ln.err { color: #ff8a8a; }
</style>
