<script>
	import { onMount } from 'svelte';
	import { Terminal } from '@xterm/xterm';
	import { FitAddon } from '@xterm/addon-fit';
	import '@xterm/xterm/css/xterm.css';

	/** One terminal session: a shell on the node, or a console in a container. */
	let { node, container = null, active = true, onstatus = () => {} } = $props();

	let el;
	let fit;
	let term;

	/** Fit only when the terminal is on screen: a hidden tab (display: none) measures as ~100 px
	 * and would tell the shell it has ~10 columns, which breaks wide output like docker compose. */
	function safeFit() {
		if (!fit || !el || el.offsetWidth < 80 || el.offsetHeight < 40) return;
		try {
			fit.fit();
		} catch {}
	}

	$effect(() => {
		// A hidden tab can't be measured: fit again when it comes back.
		if (active && fit) {
			requestAnimationFrame(() => {
				safeFit();
				term?.focus();
			});
		}
	});

	onMount(() => {
		term = new Terminal({
			fontFamily: "'JetBrains Mono', ui-monospace, monospace",
			fontSize: 13,
			cursorBlink: true,
			scrollback: 5000,
			theme: {
				background: '#0a0d12',
				foreground: '#c9d1dc',
				cursor: '#c9d1dc',
				selectionBackground: '#2c3544',
				blue: '#5ab0ff',
				yellow: '#f2c94c',
				green: '#3dd68c',
				red: '#ff6b6b'
			}
		});
		fit = new FitAddon();
		term.loadAddon(fit);
		term.open(el);
		safeFit();

		const q = new URLSearchParams({ cols: String(term.cols), rows: String(term.rows) });
		if (container) q.set('container', container);
		const proto = location.protocol === 'https:' ? 'wss' : 'ws';
		const ws = new WebSocket(`${proto}://${location.host}/api/nodes/${encodeURIComponent(node)}/terminal?${q}`);
		ws.binaryType = 'arraybuffer';
		let ended = false;
		onstatus('connecting');

		ws.onopen = () => {
			onstatus('open');
			// The tab may have been fitted after the URL was built: tell the shell the real size now.
			safeFit();
			ws.send(JSON.stringify({ t: 'r', c: term.cols, r: term.rows }));
		};
		ws.onmessage = (e) => {
			if (typeof e.data === 'string') {
				const m = JSON.parse(e.data);
				if (m.exit) {
					ended = true;
					term.write(`\r\n\x1b[90m[${m.exit}]\x1b[0m\r\n`);
					onstatus('closed');
				}
			} else {
				term.write(new Uint8Array(e.data));
			}
		};
		ws.onclose = () => {
			if (!ended) term.write('\r\n\x1b[90m[connection closed]\x1b[0m\r\n');
			onstatus('closed');
		};
		const send = (m) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(m));
		term.onData((d) => send({ t: 'i', d }));
		term.onResize(({ cols, rows }) => send({ t: 'r', c: cols, r: rows }));

		const ro = new ResizeObserver(safeFit);
		ro.observe(el);
		term.focus();

		return () => {
			ro.disconnect();
			ws.close();
			term.dispose();
		};
	});
</script>

<div class="wrap" bind:this={el}></div>

<style>
	.wrap { width: 100%; height: 100%; padding: 8px 4px 4px 10px; box-sizing: border-box; background: #0a0d12; }
	.wrap :global(.xterm) { height: 100%; }
</style>
