<script>
	import { onMount } from 'svelte';

	/** Live output of `docker compose <action>` for one stack. */
	let { node, project, action, ondone = () => {} } = $props();

	let text = $state('');
	let status = $state('running');
	let box;
	const ANSI = /\x1b\[[0-9;?]*[ -/]*[@-~]/g;

	onMount(() => {
		const proto = location.protocol === 'https:' ? 'wss' : 'ws';
		const ws = new WebSocket(`${proto}://${location.host}/api/nodes/${encodeURIComponent(node)}/stacks/${encodeURIComponent(project)}/run?action=${action}`);
		ws.binaryType = 'arraybuffer';
		const dec = new TextDecoder();
		ws.onmessage = (e) => {
			if (typeof e.data === 'string') {
				const m = JSON.parse(e.data);
				if (m.exit) {
					status = m.exit;
					ondone(m.exit === 'exit 0');
				}
				return;
			}
			// Progress lines end in \r: keep only the last state of each line.
			const chunk = dec.decode(new Uint8Array(e.data), { stream: true }).replace(ANSI, '');
			text = (text + chunk).replace(/[^\n]*\r(?!\n)/g, '').slice(-200_000);
			requestAnimationFrame(() => box && (box.scrollTop = box.scrollHeight));
		};
		ws.onclose = () => {
			if (status === 'running') {
				status = 'connection closed';
				ondone(false);
			}
		};
		return () => ws.close();
	});
</script>

<div class="rv">
	<div class="bar">
		<span class="mono" style="font-size: 12.5px; flex: 1">docker compose {action === 'up' ? 'up -d' : action}</span>
		<span class="st" class:ok={status === 'exit 0'} class:bad={status !== 'running' && status !== 'exit 0'}>
			{status === 'running' ? 'running…' : status === 'exit 0' ? 'done' : status}
		</span>
	</div>
	<pre class="out mono" bind:this={box}>{text || ' '}</pre>
</div>

<style>
	.rv { display: flex; flex-direction: column; min-height: 0; }
	.bar { height: auto; border-radius: 0; background: none; overflow: visible; display: flex; align-items: center; gap: 10px; padding: 10px 14px; border-bottom: 1px solid var(--line); }
	.st { font-size: 12px; color: var(--muted); }
	.st.ok { color: #7fe3b0; }
	.st.bad { color: #ff9c9c; }
	.out { margin: 0; padding: 10px 14px; min-height: 120px; max-height: 340px; overflow: auto; background: #0a0d12; color: #aeb8c5; font-size: 11.5px; line-height: 1.6; white-space: pre-wrap; word-break: break-word; }
</style>
