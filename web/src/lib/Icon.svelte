<script module>
	// Icons drawn in black vanish on the dark cards. Measured once per icon, then remembered.
	const seen = new Map();
	function needsTile(img) {
		try {
			const n = 32;
			const cv = document.createElement('canvas');
			cv.width = cv.height = n;
			const cx = cv.getContext('2d', { willReadFrequently: true });
			cx.drawImage(img, 0, 0, n, n);
			const d = cx.getImageData(0, 0, n, n).data;
			let ink = 0;
			let dark = 0;
			let light = 0;
			for (let i = 0; i < d.length; i += 4) {
				if (d[i + 3] < 128) continue;
				ink++;
				const y = 0.2126 * d[i] + 0.7152 * d[i + 1] + 0.0722 * d[i + 2];
				// Dark red or navy still reads as a colour; near-black doesn't.
				if (Math.max(d[i], d[i + 1], d[i + 2]) < 80) dark++;
				else if (y > 200) light++;
			}
			// A full dark square with a light drawing on it is a tile already.
			const tile = ink > n * n * 0.88 && dark < ink * 0.93;
			return ink > 0 && dark / ink > 0.38 && light / ink < 0.25 && !tile;
		} catch {
			return false;
		}
	}
</script>

<script>
	/** Service/container icon from the hub's icon cache, with a letter fallback. */
	let { ref = '', name = '', size = 28 } = $props();
	let failed = $state(false);
	let tile = $state(false);
	$effect(() => {
		failed = false;
		tile = seen.get(ref) ?? false;
	});
	const letter = $derived((name.trim()[0] ?? '?').toUpperCase());
	const hue = $derived([...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7));
	const mono = $derived(ref.startsWith('si:'));
	function loaded(e) {
		if (mono) return;
		if (!seen.has(ref)) seen.set(ref, needsTile(e.currentTarget));
		tile = seen.get(ref);
	}
</script>

{#if ref && !failed}
	<img
		class="icon"
		class:mono
		class:tile
		style="padding: {tile ? Math.max(1, Math.round(size * 0.13)) : 0}px; border-radius: {Math.max(4, Math.round(size * 0.22))}px"
		src={`/api/icon?ref=${encodeURIComponent(ref)}`}
		alt=""
		width={size}
		height={size}
		loading="lazy"
		onload={loaded}
		onerror={() => (failed = true)}
	/>
{:else}
	<span class="letter" style="width: {size}px; height: {size}px; font-size: {Math.round(size * 0.46)}px; background: hsl({hue} 35% 22%); color: hsl({hue} 70% 78%)" aria-hidden="true">{letter}</span>
{/if}

<style>
	.icon { box-sizing: border-box; object-fit: contain; flex: 0 0 auto; }
	.icon.mono { filter: invert(1); opacity: 0.85; }
	.icon.tile { background: #e9edf3; }
	.letter { display: inline-flex; align-items: center; justify-content: center; border-radius: 8px; font-weight: 600; flex: 0 0 auto; font-family: var(--display); }
</style>
