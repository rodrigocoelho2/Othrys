// Runs inside the homelab-diagram editor when Cronos shows it (see scripts/diagram.sh).
// The diagram is read from and saved to Cronos instead of this browser. Outside edit mode the
// drawing can only be moved and zoomed, so nothing changes by accident.
(() => {
	const tell = (type, data) => parent !== window && parent.postMessage({ cronos: type, ...data }, location.origin);
	const C = (window.cronos = { editing: false, opens: () => false });
	let ed = null; // the editor's own view: get(), set(v), el()
	let etag = null;
	let saved = null;
	let touched = false;

	// ---- the file
	/** The file says how full each volume was when it was drawn: show what the node says now. */
	async function real(text) {
		const [map, state] = await Promise.all(['/api/map', '/api/state'].map((u) => fetch(u, { cache: 'no-store' }).then((r) => r.json())));
		const file = JSON.parse(text);
		const byId = new Map(file.nodes.map((n) => [n.id, n]));
		for (const n of file.nodes) {
			if (typeof n.pool?.usedPercent !== 'number') continue;
			let at = n;
			for (let i = 0; at && !map.nodes[at.id] && i < 20; i++) at = byId.get(at.parent);
			const disks = state.nodes.find((x) => x.name === map.nodes[at?.id])?.metrics?.disks ?? [];
			const d = disks.find((d) => d.total && d.path.split('/').pop() === n.name);
			if (d) Object.assign(n.pool, { usedPercent: Math.round((d.used / d.total) * 100), free: `${Math.round((d.total - d.used) / 2 ** 30)} GB` });
		}
		return JSON.stringify(file);
	}
	C.load = async () => {
		const r = await fetch('/api/map/file', { cache: 'no-store' });
		if (!r.ok) return null;
		etag = r.headers.get('etag');
		saved = await r.text();
		const now = await real(saved).catch(() => saved);
		return JSON.stringify({ Project: now, FileName: 'cronos.homelab.json', Dirty: false });
	};
	C.save = async (value) => {
		const text = JSON.parse(value).Project;
		if (!C.editing || text === saved) return true;
		tell('saving');
		const r = await fetch('/api/map', { method: 'PUT', headers: { 'X-Othrys': '1', 'Content-Type': 'application/json', ...(etag ? { 'If-Match': etag } : {}) }, body: text }).catch(() => null);
		if (!r?.ok) {
			tell('failed', { status: r?.status ?? 0, why: r ? await r.text() : 'Cronos is not answering' });
			throw new Error('not saved');
		}
		etag = r.headers.get('etag');
		saved = text;
		tell('saved');
		return true;
	};
	C.edit = (on) => {
		C.editing = on;
		document.body.classList.toggle('edit', on);
		if (!on) document.querySelector('.canvas')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		requestAnimationFrame(() => C.fit());
	};

	// ---- view
	const clampK = (k) => Math.min(4, Math.max(0.08, k));
	const show = (v) => (ed.set(v), tell('zoom', { k: v.k }));
	function bounds() {
		const v = ed.get();
		const r = ed.el().getBoundingClientRect();
		let b = null;
		for (const n of document.querySelectorAll('g.viewport > [data-node]')) {
			const q = n.getBoundingClientRect();
			if (!q.width) continue;
			b = b ? { l: Math.min(b.l, q.left), t: Math.min(b.t, q.top), r: Math.max(b.r, q.right), b: Math.max(b.b, q.bottom) } : { l: q.left, t: q.top, r: q.right, b: q.bottom };
		}
		const x = (p) => (p - r.left - v.x) / v.k;
		const y = (p) => (p - r.top - v.y) / v.k;
		return b && { x: x(b.l), y: y(b.t), w: x(b.r) - x(b.l), h: y(b.b) - y(b.t) };
	}
	C.fit = () => {
		const b = ed && bounds();
		if (!b) return;
		const { clientWidth: W, clientHeight: H } = ed.el();
		const pad = W < 600 ? 12 : 28;
		const k = clampK(Math.min((W - 2 * pad) / b.w, (H - 2 * pad) / b.h, 1.2));
		show({ k, x: (W - b.w * k) / 2 - b.x * k, y: (H - b.h * k) / 2 - b.y * k });
		touched = false;
	};
	function zoomAt(k, mx, my) {
		const v = ed.get();
		k = clampK(k);
		show({ k, x: mx - (mx - v.x) * (k / v.k), y: my - (my - v.y) * (k / v.k) });
		touched = true;
	}
	C.scale = () => ed.get().k;
	C.zoom = (by) => ed && zoomAt(ed.get().k * by, ed.el().clientWidth / 2, ed.el().clientHeight / 2);

	C.bind = (editor) => {
		ed = editor;
		const wait = setInterval(() => {
			if (!document.querySelector('g.viewport > [data-node]')) return;
			clearInterval(wait);
			C.fit();
			setTimeout(C.fit, 250); // after the editor's own first framing
			new ResizeObserver(() => touched || C.fit()).observe(ed.el());
			tell('ready');
		}, 50);
	};

	// ---- pointers in view mode: drag to move, wheel or two fingers to zoom, click to open
	const down = new Map();
	let start = null;
	const mine = (e) => !C.editing && ed && e.target.closest?.('svg.canvas');
	const stop = (e) => (e.stopImmediatePropagation(), e.preventDefault());
	const local = (e) => { const r = ed.el().getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
	function what(e) {
		const t = document.elementFromPoint(e.clientX, e.clientY);
		return { text: t?.tagName === 'text' || t?.tagName === 'tspan' ? t.textContent.trim() : '', node: t?.closest('g.viewport > [data-node]')?.dataset.node ?? '' };
	}
	const begin = () => {
		const p = [...down.values()];
		const v = ed.get();
		start = p.length === 2 ? { v, d: Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y), mx: (p[0].x + p[1].x) / 2, my: (p[0].y + p[1].y) / 2 } : p.length ? { v, x: p[0].x, y: p[0].y, moved: start?.moved ?? false } : null;
	};
	addEventListener('pointerdown', (e) => {
		if (!mine(e)) return;
		stop(e);
		if (e.button > 1 || down.size > 1) return;
		ed.el().setPointerCapture(e.pointerId);
		if (!down.size) start = null;
		down.set(e.pointerId, local(e));
		begin();
		ed.el().classList.add('held');
	}, true);
	addEventListener('pointermove', (e) => {
		if (!mine(e)) return;
		if (!down.has(e.pointerId)) {
			ed.el().classList.toggle('opens', !!C.opens(what(e)));
			return; // the editor shows its own hints
		}
		stop(e);
		down.set(e.pointerId, local(e));
		const p = [...down.values()];
		const v = start.v;
		if (p.length === 2) {
			const k = clampK(v.k * (Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y) / start.d));
			const mx = (p[0].x + p[1].x) / 2, my = (p[0].y + p[1].y) / 2;
			start.moved = touched = true;
			show({ k, x: mx - (start.mx - v.x) * (k / v.k), y: my - (start.my - v.y) * (k / v.k) });
		} else {
			if (!start.moved && Math.hypot(p[0].x - start.x, p[0].y - start.y) < 4) return;
			start.moved = touched = true;
			show({ k: v.k, x: v.x + p[0].x - start.x, y: v.y + p[0].y - start.y });
		}
	}, true);
	const end = (e) => {
		if (!down.has(e.pointerId)) return;
		stop(e);
		const click = e.type === 'pointerup' && down.size === 1 && start && !start.moved;
		const moved = start?.moved || down.size > 1;
		down.delete(e.pointerId);
		begin();
		if (start) start.moved = moved;
		if (!down.size) ed.el().classList.remove('held');
		if (click) { const w = what(e); if (C.opens(w)) tell('open', w); }
	};
	addEventListener('pointerup', end, true);
	addEventListener('pointercancel', end, true);
	addEventListener('wheel', (e) => {
		if (!mine(e)) return;
		stop(e);
		const { x, y } = local(e);
		// A mouse wheel sends whole, large, vertical steps; a trackpad sends small ones, and those move the drawing.
		const wheel = e.deltaMode !== 0 || (e.deltaX === 0 && Math.abs(e.deltaY) >= 60 && Number.isInteger(e.deltaY));
		if (wheel || e.ctrlKey || e.metaKey) {
			const step = wheel ? Math.sign(e.deltaY) * 14 : Math.max(-14, Math.min(14, e.deltaY));
			zoomAt(ed.get().k * Math.exp(-step * 0.01), x, y);
		} else {
			const v = ed.get();
			touched = true;
			show({ k: v.k, x: v.x - e.deltaX, y: v.y - e.deltaY });
		}
	}, { capture: true, passive: false });
	for (const t of ['dblclick', 'contextmenu', 'mousedown', 'dragstart']) addEventListener(t, (e) => mine(e) && stop(e), true);
	// Outside edit mode only the keys that move the view do something.
	addEventListener('keydown', (e) => {
		if (C.editing || !ed) return;
		const step = { ArrowLeft: [60, 0], ArrowRight: [-60, 0], ArrowUp: [0, 60], ArrowDown: [0, -60] }[e.key];
		if (e.isTrusted && e.key !== 'Tab') e.stopImmediatePropagation();
		if (e.ctrlKey || e.metaKey || e.altKey) return;
		if (step) { const v = ed.get(); touched = true; show({ k: v.k, x: v.x + step[0], y: v.y + step[1] }); }
		else if (e.key === '+' || e.key === '=') C.zoom(1.25);
		else if (e.key === '-') C.zoom(0.8);
		else if (e.key === '0') C.fit();
	}, true);

	// ---- colours: the same as on the live page, by what each link is
	const sheet = document.createElement('style');
	document.head.append(sheet);
	C.paint = (links) => {
		// Links have an outline in the colour of the canvas: that one stays.
		const halo = '#' + (getComputedStyle(document.querySelector('svg.canvas')).backgroundColor.match(/\d+/g) ?? []).slice(0, 3).map((n) => (+n).toString(16).padStart(2, '0')).join('');
		const thick = 'min(2.4, max(1, .8 / var(--zoom, 1)))'; // still easy to follow when zoomed out
		sheet.textContent = links.map((l) => {
			const g = `.viewport [data-cable="${CSS.escape(l.id)}"]`;
			if (l.hidden) return `${g}{display:none}`;
			return `${g} > path:not(.cable-hit):not([stroke="${halo}"]){stroke:${l.color};stroke-width:calc(${l.width}px * ${thick})}
${g} path:not([stroke]){fill:${l.color}} ${g} text{fill:${l.color}}`;
		}).join('\n');
	};
})();
