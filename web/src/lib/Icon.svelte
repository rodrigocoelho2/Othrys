<script>
	/** Service/container icon from the hub's icon cache, with a letter fallback. */
	let { ref = '', name = '', size = 28 } = $props();
	let failed = $state(false);
	$effect(() => {
		ref;
		failed = false;
	});
	const letter = $derived((name.trim()[0] ?? '?').toUpperCase());
	const hue = $derived([...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7));
	const mono = $derived(ref.startsWith('si:'));
</script>

{#if ref && !failed}
	<img
		class="icon"
		class:mono
		src={`/api/icon?ref=${encodeURIComponent(ref)}`}
		alt=""
		width={size}
		height={size}
		loading="lazy"
		onerror={() => (failed = true)}
	/>
{:else}
	<span class="letter" style="width: {size}px; height: {size}px; font-size: {Math.round(size * 0.46)}px; background: hsl({hue} 35% 22%); color: hsl({hue} 70% 78%)" aria-hidden="true">{letter}</span>
{/if}

<style>
	.icon { object-fit: contain; flex: 0 0 auto; border-radius: 6px; }
	.icon.mono { filter: invert(1); opacity: 0.85; }
	.letter { display: inline-flex; align-items: center; justify-content: center; border-radius: 8px; font-weight: 600; flex: 0 0 auto; font-family: var(--display); }
</style>
