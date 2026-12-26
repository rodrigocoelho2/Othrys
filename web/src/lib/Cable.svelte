<script module>
	let seq = 0;
</script>

<script>
	/**
	 * One curved cable between two points of a diagram. Light dashes run along it, from start to
	 * end, while `live`. `down`: leaves and arrives vertically (map); otherwise horizontally (media).
	 */
	let { x1, y1, x2, y2, color, width = 3, live = false, solid = live, dim = false, down = false, arrow = false, dash = '', bow = 0, label = '' } = $props();
	const id = `cable-${++seq}`;
	const d = $derived.by(() => {
		if (bow) return `M ${x1} ${y1} C ${x1} ${y1 + bow} ${x2} ${y2 + bow} ${x2} ${y2}`;
		const mx = (x1 + x2) / 2;
		const my = (y1 + y2) / 2;
		return down ? `M ${x1} ${y1} C ${x1} ${my} ${x2} ${my} ${x2} ${y2}` : `M ${x1} ${y1} C ${mx} ${y1} ${mx} ${y2} ${x2} ${y2}`;
	});
</script>

<g class="cable" class:dim role="img" aria-label={label || undefined} aria-hidden={label ? undefined : 'true'}>
	{#if arrow}
		<defs><marker {id} orient="auto" markerWidth="5" markerHeight="5" refX="3.4" refY="2" overflow="visible"><path d="M0 0 L4 2 L0 4 Z" fill={color} /></marker></defs>
	{/if}
	<path {d} stroke={color} stroke-width={width} stroke-opacity={solid ? 0.85 : 0.55} stroke-dasharray={dash || undefined} marker-end={arrow ? `url(#${id})` : undefined} />
	{#if live}<path class="run" {d} stroke="#fff" stroke-opacity="0.3" stroke-width={Math.max(1.5, width - 0.5)} stroke-dasharray="22 98" />{/if}
</g>

<style>
	path { fill: none; stroke-linecap: round; }
	marker path { fill: revert-layer; }
	.cable { transition: opacity 0.2s; }
	.dim { opacity: 0.13; }
	.run { animation: run 5s linear infinite; }
	:global(.still) .run { animation: none; opacity: 0; }
	@keyframes run { to { stroke-dashoffset: -120; } }
	@media (prefers-reduced-motion: reduce) { .run { animation: none; opacity: 0; } .cable { transition: none; } }
</style>
