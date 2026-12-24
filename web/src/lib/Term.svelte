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
	let send = () => {};

	// Phones and tablets have no Ctrl+V, Tab, Ctrl or arrows: a row of keys under the terminal
	// gives them, and sits just above the on-screen keyboard while that is open.
	let ctrl = $state(false);
	let kbTop = $state(null);
	let bar = $state();
	let sheet = $state();
	let clip = $state('');

	const KEYS = [
		{ label: 'Tab', seq: '\t' },
		{ label: 'Esc', seq: '\x1b' },
		{ label: '^C', name: 'Ctrl C, stop', seq: '\x03' },
		{ label: '↑', name: 'Up', arrow: 'A' },
		{ label: '↓', name: 'Down', arrow: 'B' },
		{ label: '←', name: 'Left', arrow: 'D' },
		{ label: '→', name: 'Right', arrow: 'C' }
	];

	function press(k) {
		send({ t: 'i', d: k.arrow ? `\x1b${term.modes.applicationCursorKeysMode ? 'O' : '['}${k.arrow}` : k.seq });
	}

	/** Reading the clipboard needs https; over http a box to paste into does the same job. */
	async function paste() {
		try {
			const t = await navigator.clipboard.readText();
			if (t) return insert(t);
		} catch {}
		clip = '';
		sheet.showModal();
	}

	/** Without the last line break, so nothing runs before you see it. */
	function insert(text, run = false) {
		sheet?.close();
		text = text.replace(/[\r\n]+$/, '');
		if (text) term.paste(text);
		if (run) send({ t: 'i', d: '\r' });
		term.focus();
	}

	/** With Ctrl armed, the next letter typed becomes its control key. */
	function typed(d) {
		if (!ctrl) return d;
		ctrl = false;
		return /^[a-z@[\\\]^_]$/i.test(d) ? String.fromCharCode(d.toUpperCase().charCodeAt(0) & 31) : d;
	}

	function followKeyboard() {
		const v = window.visualViewport;
		const open = v && matchMedia('(pointer: coarse)').matches && window.innerHeight - v.height > 140 && el?.contains(document.activeElement);
		kbTop = open ? v.offsetTop + v.height - (bar?.offsetHeight ?? 52) : null;
	}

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
		send = (m) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify(m));
		term.onData((d) => send({ t: 'i', d: typed(d) }));
		term.onResize(({ cols, rows }) => send({ t: 'r', c: cols, r: rows }));

		const ro = new ResizeObserver(safeFit);
		ro.observe(el);
		term.focus();
		const v = window.visualViewport;
		v?.addEventListener('resize', followKeyboard);
		v?.addEventListener('scroll', followKeyboard);

		return () => {
			v?.removeEventListener('resize', followKeyboard);
			v?.removeEventListener('scroll', followKeyboard);
			ro.disconnect();
			ws.close();
			term.dispose();
		};
	});
</script>

<div class="box">
	<div class="wrap" bind:this={el}></div>
	<!-- mousedown is cancelled so that tapping a key keeps the on-screen keyboard open -->
	<div class="keys" class:float={active && kbTop !== null} style:top={active && kbTop !== null ? `${kbTop}px` : null} bind:this={bar} role="toolbar" tabindex="-1" aria-label="Terminal keys" onmousedown={(e) => e.preventDefault()}>
		<button type="button" class="paste" onclick={paste}>Paste</button>
		<button type="button" aria-pressed={ctrl} class:on={ctrl} onclick={() => (ctrl = !ctrl)}>Ctrl</button>
		{#each KEYS as k (k.label)}
			<button type="button" aria-label={k.name ?? k.label} onclick={() => press(k)}>{k.label}</button>
		{/each}
	</div>
</div>

<dialog bind:this={sheet} aria-labelledby="paste-title-{node}">
	<h2 id="paste-title-{node}">Paste into the terminal</h2>
	<p class="dim">Hold your finger on the box and choose Paste.</p>
	<!-- svelte-ignore a11y_autofocus -->
	<textarea bind:value={clip} rows="4" autofocus autocapitalize="off" autocomplete="off" spellcheck="false" aria-label="Text to paste"></textarea>
	<div class="acts">
		<button type="button" class="btn" onclick={() => sheet.close()}>Cancel</button>
		<button type="button" class="btn" disabled={!clip.trim()} onclick={() => insert(clip)}>Insert</button>
		<button type="button" class="btn primary" disabled={!clip.trim()} onclick={() => insert(clip, true)}>Insert and run</button>
	</div>
</dialog>

<style>
	.box { display: flex; flex-direction: column; width: 100%; height: 100%; }
	.wrap { flex: 1; min-height: 0; width: 100%; padding: 8px 4px 4px 10px; box-sizing: border-box; background: #0a0d12; }
	.wrap :global(.xterm) { height: 100%; }
	.wrap :global(.xterm-helper-textarea) { scroll-margin-bottom: 70px; }
	.keys { display: none; }
	@media (pointer: coarse) {
		.keys { display: flex; flex: none; gap: 6px; padding: 6px 8px; overflow-x: auto; scrollbar-width: none; background: #0f131a; border-top: 1px solid var(--line); }
		.keys.float { position: fixed; left: 0; right: 0; z-index: 40; }
	}
	.keys button { flex: 1 0 auto; min-width: 44px; height: 44px; padding: 0 10px; border: 1px solid #2c3544; border-radius: 8px; background: var(--panel2); color: var(--text); font: 500 14px Inter, system-ui, sans-serif; touch-action: manipulation; }
	.keys button:active { background: #2c3544; }
	.keys .paste, .keys .on { border-color: var(--prometheus); color: var(--prometheus); }
	dialog { width: min(480px, calc(100vw - 24px)); max-width: none; margin: 12px auto auto; box-sizing: border-box; padding: 18px; border: 1px solid var(--line); border-radius: 14px; background: var(--panel); color: var(--text); }
	dialog::backdrop { background: rgba(5, 7, 10, 0.68); }
	h2 { margin: 0; font-size: 17px; }
	dialog p { margin: 4px 0 12px; }
	/* 16px: below that, iOS zooms the page in when the box gets focus. */
	textarea { width: 100%; box-sizing: border-box; padding: 10px; border: 1px solid #2c3544; border-radius: 9px; background: #0a0d12; color: var(--text); font: 16px/1.4 'JetBrains Mono', ui-monospace, monospace; resize: vertical; }
	.acts { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 8px; margin-top: 12px; }
	.acts .btn { min-height: 44px; }
</style>
