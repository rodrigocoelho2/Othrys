<script module>
	// Icons drawn in black vanish on the dark cards. Their black parts are redrawn in a light grey,
	// keeping the colours and the transparent background. Worked out once per icon, then remembered:
	// ref → the redrawn picture, or null when the icon is fine as it is.
	const seen = new Map();
	const N = 128;
	function lighten(img) {
		try {
			const cv = document.createElement('canvas');
			cv.width = cv.height = N;
			const cx = cv.getContext('2d', { willReadFrequently: true });
			// Keep the proportions, as object-fit: contain does.
			const w = img.naturalWidth || N;
			const h = img.naturalHeight || N;
			const k = N / Math.max(w, h);
			cx.drawImage(img, (N - w * k) / 2, (N - h * k) / 2, w * k, h * k);
			const px = cx.getImageData(0, 0, N, N);
			const d = px.data;
			let ink = 0;
			let dark = 0;
			let light = 0;
			for (let i = 0; i < d.length; i += 4) {
				if (d[i + 3] < 128) continue;
				ink++;
				// Dark red or navy still reads as a colour; near-black doesn't.
				if (Math.max(d[i], d[i + 1], d[i + 2]) < 80) dark++;
				else if (0.2126 * d[i] + 0.7152 * d[i + 1] + 0.0722 * d[i + 2] > 200) light++;
			}
			// A full dark square with a light drawing on it is a tile already.
			const tile = ink > N * N * 0.88 && dark < ink * 0.93;
			if (!ink || dark / ink <= 0.38 || light / ink >= 0.25 || tile) return null;
			for (let i = 0; i < d.length; i += 4) {
				if (!d[i + 3]) continue;
				const v = Math.max(d[i], d[i + 1], d[i + 2]);
				const grey = 1 - (v - Math.min(d[i], d[i + 1], d[i + 2])) / Math.max(v, 60);
				// 1 for near-black, fading to 0 for anything with light or colour of its own.
				const t = Math.min(1, Math.max(0, (120 - v) / 60)) * Math.max(grey, v < 40 ? 1 : 0);
				for (let j = 0; j < 3; j++) d[i + j] += (228 + j * 5 - d[i + j]) * t;
			}
			cx.putImageData(px, 0, 0);
			return cv.toDataURL();
		} catch {
			return null;
		}
	}
</script>

<script>
	/** Service/container icon from the hub's icon cache, with a letter fallback. */
	let { ref = '', name = '', size = 28 } = $props();
	let failed = $state(false);
	let redrawn = $state(null);
	$effect(() => {
		failed = false;
		redrawn = seen.get(ref) ?? null;
	});
	const letter = $derived((name.trim()[0] ?? '?').toUpperCase());
	const hue = $derived([...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7));
	const mono = $derived(ref.startsWith('si:'));
	function loaded(e) {
		if (mono || redrawn) return;
		if (!seen.has(ref)) seen.set(ref, lighten(e.currentTarget));
		redrawn = seen.get(ref);
	}
</script>

{#if ref && !failed}
	<img
		class="icon"
		class:mono
		src={redrawn ?? `/api/icon?ref=${encodeURIComponent(ref)}`}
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
	.icon { object-fit: contain; flex: 0 0 auto; border-radius: 6px; }
	.icon.mono { filter: invert(1); opacity: 0.85; }
	.letter { display: inline-flex; align-items: center; justify-content: center; border-radius: 8px; font-weight: 600; flex: 0 0 auto; font-family: var(--display); }
</style>
