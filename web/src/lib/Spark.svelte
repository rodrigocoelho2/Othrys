<script>
	/** Pequeno gráfico de linha em SVG. */
	let { values = [], color = '#5AB0FF', max = null, label = '' } = $props();
	const points = $derived.by(() => {
		if (values.length < 2) return '';
		const top = max ?? Math.max(...values, 1);
		return values.map((v, i) => `${((i / (values.length - 1)) * 200).toFixed(1)},${(42 - (Math.min(v, top) / top) * 38).toFixed(1)}`).join(' ');
	});
</script>

<svg viewBox="0 0 200 44" preserveAspectRatio="none" style="width: 100%; height: 44px" role="img" aria-label={label}>
	{#if points}
		<polyline {points} fill="none" stroke={color} stroke-width="2" stroke-linejoin="round" vector-effect="non-scaling-stroke" />
	{:else}
		<text x="0" y="28" fill="#7D8898" font-size="11">collecting data…</text>
	{/if}
</svg>
