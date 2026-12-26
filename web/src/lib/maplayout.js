// The Map page: turns a homelab-diagram file (.homelab.json) into a tidy tree for this page.
// The file says what is connected to what; sizes and places are worked out here for any width.

export const COLORS = { cable: '#5ab0ff', slow: '#f2c94c', wifi: '#3dd68c', public: '#ff9f43', backup: '#b9a5ff', data: '#4fc3c0' };
const NET = ['isp', 'router', 'firewall', 'switch', 'ap', 'accesspoint', 'patchpanel', 'gateway', 'modem'];
const PHYSICAL = ['cable', 'tunnel', 'powerline', 'lacp', 'bond'];

const slow = (s) => /^\s*\d+(\.\d+)?\s*M/i.test(s ?? '') && parseFloat(s) < 1000;
const fast = (s) => parseFloat(s) >= 2.5 && /G/i.test(s ?? '');
export const speedText = (s) => (s ?? '').replace(/^\s*([\d.]+)\s*([MG]).*$/i, (_, n, u) => `${n} ${u.toUpperCase()}b`);

/** Without a file, the map still shows the nodes Cronos knows. */
export function fallback(nodes) {
	return {
		schemaVersion: 3,
		nodes: [{ kind: 'internet', id: 'internet' }, { kind: 'device', id: 'lan', role: 'switch', name: 'Home network', type: 'LAN' }, ...nodes.map((n) => ({ kind: 'device', id: `node:${n.name}`, role: 'server', name: n.name, type: 'Node' }))],
		links: [{ id: 'i', kind: 'tunnel', a: { node: 'internet' }, b: { node: 'lan' } }, ...nodes.map((n) => ({ id: n.name, kind: 'cable', a: { node: 'lan' }, b: { node: `node:${n.name}` } }))]
	};
}

/**
 * @param file  the parsed .homelab.json
 * @param known diagram id → Cronos node name (from the hub)
 */
export function read(file, known = {}, proxmoxHost = null) {
	const all = new Map((file.nodes ?? []).map((n) => [n.id, n]));
	const topOf = (id) => {
		let n = all.get(id);
		for (let i = 0; n?.parent && i < 20; i++) n = all.get(n.parent);
		return n && (n.kind === 'device' || n.kind === 'internet') ? n.id : null;
	};
	const tops = [...all.values()].filter((n) => (n.kind === 'device' || n.kind === 'internet') && !n.parent);
	const links = (file.links ?? []).map((l) => ({ ...l, from: topOf(l.a.node), to: topOf(l.b.node) })).filter((l) => l.from && l.to);

	const devices = new Map(
		tops.map((n) => {
			const inside = [...all.values()].filter((x) => x.parent && topOf(x.id) === n.id);
			const vms = inside.filter((x) => /^(vm|lxc|ct)$/i.test(x.type ?? '')).map((x) => ({ id: x.id, name: x.name, ref: x.ref, ip: x.ip, node: known[x.id] ?? null }));
			const isPx = proxmoxHost && n.ip === proxmoxHost;
			const node = isPx ? null : known[n.id] ?? (n.id.startsWith('node:') ? n.id.slice(5) : null);
			const role = n.kind === 'internet' ? 'internet' : n.role === 'cloud' ? 'cloud' : node || isPx || vms.some((v) => v.node) ? 'machine' : NET.includes((n.role ?? '').toLowerCase()) || (n.showPortRow && n.ports?.length > 1) ? 'net' : 'simple';
			return [n.id, { id: n.id, raw: n, role, node, proxmox: !!isPx, vms, name: n.kind === 'internet' ? 'Internet' : n.name || n.type || n.id, about: n.kind === 'internet' ? n.note || '' : n.model || n.type || '', ip: n.ip ?? '', url: /^https?:\/\//.test(n.url ?? '') ? n.url : '', ports: role === 'net' && n.showPortRow ? (n.ports ?? []).map((p) => ({ ...p, use: null })) : [], x0: n.x ?? 0 }];
		})
	);

	// Cables: who hangs from whom.
	const cables = links.filter((l) => PHYSICAL.includes(l.kind) && l.from !== l.to);
	const wireless = links.filter((l) => l.kind === 'wireless' && l.from !== l.to);
	for (const l of cables)
		for (const [end, dev] of [[l.a, l.from], [l.b, l.to]]) {
			const p = devices.get(dev).ports.find((p) => p.id === end.port);
			if (p) p.use = slow(l.speed) ? 'slow' : 'on';
		}
	const degree = (id) => cables.filter((l) => l.from === id || l.to === id).length;
	const root = tops.find((n) => n.kind === 'internet' && degree(n.id))?.id ?? tops.find((n) => n.role === 'isp')?.id ?? tops.filter((n) => devices.get(n.id).role !== 'cloud').sort((a, b) => degree(b.id) - degree(a.id))[0]?.id ?? null;
	const kids = new Map();
	const up = new Map();
	if (root) {
		const seen = new Set([root]);
		const queue = [root];
		while (queue.length) {
			const id = queue.shift();
			const next = cables
				.filter((l) => l.from === id || l.to === id)
				.map((l) => ({ l, id: l.from === id ? l.to : l.from, port: l.from === id ? l.a.port : l.b.port }))
				.filter((c) => !seen.has(c.id) && (seen.add(c.id), true));
			next.sort((a, b) => devices.get(a.id).x0 - devices.get(b.id).x0);
			kids.set(id, next.map((c) => c.id));
			for (const c of next) up.set(c.id, { parent: id, port: c.port, speed: c.l.speed ?? '' });
			queue.push(...next.map((c) => c.id));
		}
	}
	// A device with cables of its own that never reach the root still deserves a place.
	const wifi = new Map(); // provider → devices
	const onWifi = new Set();
	const isNet = (id) => ['net', 'machine'].includes(devices.get(id).role);
	for (const l of wireless) {
		const provider = isNet(l.from) || !isNet(l.to) ? l.from : l.to;
		const client = provider === l.from ? l.to : l.from;
		if (up.has(client) || client === root) continue;
		onWifi.add(client);
		wifi.set(provider, [...(wifi.get(provider) ?? []), client]);
	}
	const clouds = [...devices.values()].filter((d) => d.role === 'cloud' && !up.has(d.id)).map((d) => d.id);
	const loose = [...devices.keys()].filter((id) => id !== root && !up.has(id) && !onWifi.has(id) && !clouds.includes(id));
	if (root && loose.length) {
		const at = [...up.keys()].reverse().find((id) => devices.get(id).role === 'net') ?? root;
		kids.set(at, [...(kids.get(at) ?? []), ...loose]);
		for (const id of loose) up.set(id, { parent: at, port: null, speed: '', loose: true });
	}

	// What travels: public path, backups, other data. A flow that starts where the public path
	// comes in is part of it.
	const cloudIds = new Set(clouds);
	const words = (l) => `${l.label ?? ''} ${all.get(l.a.node)?.name ?? ''} ${all.get(l.b.node)?.name ?? ''}`;
	const flowsAll = links.filter((l) => l.kind === 'flow');
	const kindOf = (l) => (/backup|vzdump|snapshot|restic/i.test(words(l)) ? 'backup' : null);
	const publicAt = new Set();
	const tagged = new Map();
	for (const l of flowsAll) {
		const cloud = cloudIds.has(l.from) || cloudIds.has(l.to);
		if (cloud && /tunnel|public|proxy|dns/i.test(`${l.label ?? ''}`)) {
			tagged.set(l.id, 'public');
			publicAt.add(cloudIds.has(l.from) ? l.b.node : l.a.node);
		}
	}
	for (const l of flowsAll) if (!tagged.has(l.id) && !kindOf(l) && publicAt.has(l.a.node)) tagged.set(l.id, 'public');
	const flows = flowsAll.filter((l) => l.from !== l.to).map((l) => ({ id: l.id, from: l.from, to: l.to, label: l.label ?? '', kind: tagged.get(l.id) ?? kindOf(l) ?? 'data' }));

	// Every link by kind, also those inside one machine (for the full diagram).
	const insideKind = (l) => tagged.get(l.id) ?? (publicAt.has(l.b.node) && /tunnel|public|proxy/i.test(l.label ?? '') ? 'public' : null) ?? kindOf(l) ?? 'data';
	const styles = (file.links ?? []).filter((l) => l.id).map((l) => {
		const kind = l.kind === 'wireless' ? 'wifi' : l.kind === 'flow' ? insideKind({ ...l, from: topOf(l.a.node), to: topOf(l.b.node) }) : slow(l.speed) ? 'slow' : 'cable';
		return { id: l.id, kind, color: COLORS[kind], width: kind === 'cable' ? 3 : 2.4 };
	});

	const overlays = (file.vlans ?? []).filter((v) => v.overlay).map((v) => ({
		id: v.id,
		name: v.name ?? v.id,
		members: [...all.values()].filter((n) => (n.overlays ?? []).includes(v.id)).map((n) => ({ id: n.id, name: n.name, ip: JSON.stringify(n.services ?? '').match(/\b100\.\d+\.\d+\.\d+\b/)?.[0] ?? '' }))
	})).filter((v) => v.members.length);

	return { title: file.meta?.title ?? '', devices, root, kids, up, wifi, clouds, flows, styles, overlays };
}

const SIZE = { internet: [228, 66], cloud: [228, 66], net: [328, 104], simple: [236, 80], machine: [348, 318] };
const WIFI_W = 268;
const wifiH = (n) => 58 + Math.ceil(n / 2) * 40;

/** Places everything for a width of `w` px. Returns boxes, cables, flows and the height. */
export function place(m, w) {
	const box = new Map();
	if (!m.root) return { box, cables: [], flows: [], wifi: [], width: w, height: 0 };
	const size = (id) => {
		const d = m.devices.get(id);
		const [a, b] = SIZE[d.role];
		return { w: d.role === 'machine' && d.vms.length ? 400 : a, h: d.role === 'net' && !d.ports.length ? 72 : b };
	};
	const PAD = 24;
	const siblingFlows = (a, b) => m.flows.filter((f) => (f.from === a && f.to === b) || (f.from === b && f.to === a)).length;
	const gap = (a, b) => (siblingFlows(a, b) ? 172 : 44);
	const children = (id) => m.kids.get(id) ?? [];

	// Tidy tree: each subtree as wide as its children, parents centred above them.
	const width = new Map();
	const measure = (id) => {
		const k = children(id);
		let sum = 0;
		k.forEach((c, i) => (sum += measure(c) + (i ? gap(k[i - 1], c) : 0)));
		width.set(id, Math.max(size(id).w, sum));
		return width.get(id);
	};
	const total = measure(m.root);
	const W = Math.max(w, total + 2 * PAD);
	const rows = [];
	const put = (id, x, depth) => {
		const s = size(id);
		const k = children(id);
		(rows[depth] ??= []).push(id);
		let sum = 0;
		k.forEach((c, i) => (sum += width.get(c) + (i ? gap(k[i - 1], c) : 0)));
		let cx = x + (width.get(id) - sum) / 2;
		k.forEach((c, i) => {
			if (i) cx += gap(k[i - 1], c);
			put(c, cx, depth + 1);
			cx += width.get(c);
		});
		const first = k.length && box.get(k[0]);
		const last = k.length && box.get(k[k.length - 1]);
		const mid = k.length ? (first.x + first.w / 2 + last.x + last.w / 2) / 2 : x + width.get(id) / 2;
		box.set(id, { x: Math.round(Math.min(Math.max(mid, x + s.w / 2), x + width.get(id) - s.w / 2) - s.w / 2), y: 0, ...s });
	};
	put(m.root, (W - total) / 2, 0);
	// The backbone (one device per row) goes in the middle of the page when it fits there.
	for (const r of rows.filter((r) => r.length === 1)) box.get(r[0]).x = Math.round((W - box.get(r[0]).w) / 2);

	let y = PAD;
	rows.forEach((r, i) => {
		for (const id of r) box.get(id).y = y;
		y += Math.max(...r.map((id) => box.get(id).h)) + ((rows[i + 1]?.length ?? 0) > 1 ? 88 : 54);
	});

	// Wi-Fi: beside its router, on the left (or right) when there is room; else under everything.
	const wifi = [];
	let bottom = Math.max(...[...box.values()].map((b) => b.y + b.h));
	for (const [provider, ids] of m.wifi) {
		const p = box.get(provider);
		if (!p) continue;
		const h = wifiH(ids.length);
		const clash = (x, yy) => [...box.values(), ...wifi.map((v) => v.box)].some((b) => x < b.x + b.w + 24 && x + WIFI_W + 24 > b.x && yy < b.y + b.h + 16 && yy + h + 16 > b.y);
		const yy = p.y + Math.round((p.h - h) / 2);
		let b = { x: PAD, y: yy, w: WIFI_W, h };
		if (p.x < PAD + WIFI_W + 60 || clash(b.x, b.y)) b = { ...b, x: W - PAD - WIFI_W };
		if (clash(b.x, b.y)) b = { x: PAD, y: bottom + 40, w: WIFI_W, h };
		if (b.y > bottom) bottom = b.y + b.h;
		wifi.push({ provider, ids, box: b, cable: b.x > p.x ? { x1: p.x + p.w, y1: p.y + p.h / 2, x2: b.x, y2: b.y + h / 2 } : { x1: p.x, y1: p.y + p.h / 2, x2: b.x + b.w, y2: b.y + h / 2 } });
	}

	// Clouds: at the top, on the side of the machine they talk to, wherever there is a free spot.
	const reach = (id) => {
		const f = m.flows.find((f) => f.from === id || f.to === id);
		const b = f && box.get(f.from === id ? f.to : f.from);
		return b ? b.x + b.w / 2 : W;
	};
	const [cw, ch] = SIZE.cloud;
	const order = [...m.clouds].sort((a, b) => reach(a) - reach(b));
	order.forEach((id, i) => {
		const left = order.length > 1 ? i < Math.floor(order.length / 2) : reach(id) < W / 2;
		const free = (x, yy) => [...box.values(), ...wifi.map((v) => v.box)].every((b) => x >= b.x + b.w + 24 || x + cw + 24 <= b.x || yy >= b.y + b.h + 12 || yy + ch + 12 <= b.y);
		// Clear of the Wi-Fi group, so the line going down does not run behind it.
		const wx = Math.max(0, ...wifi.filter((v) => v.box.x < W / 2 && v.box.y < bottom).map((v) => v.box.x + v.box.w)) + 24 - cw / 2;
		const xs = left ? [Math.max(PAD + 90, wx), PAD + 90, PAD, W - PAD - cw] : [W - PAD - cw, W - PAD - cw - 90, PAD];
		let spot = null;
		for (let yy = PAD; !spot && yy < bottom + 400; yy += 78) for (const x of xs) if (!spot && x >= PAD && free(x, yy)) spot = { x, y: yy };
		box.set(id, { ...(spot ?? { x: PAD, y: bottom + 40 }), w: cw, h: ch });
		bottom = Math.max(bottom, box.get(id).y + ch);
	});

	// Cables, each from its own port.
	const portX = (id, port) => {
		const d = m.devices.get(id);
		const b = box.get(id);
		const i = d.ports.findIndex((p) => p.id === port);
		return i < 0 ? b.x + b.w / 2 : b.x + 16 + i * 37 + 16;
	};
	const cables = [];
	for (const [id, u] of m.up) {
		const a = box.get(u.parent);
		const b = box.get(id);
		if (!a || !b) continue;
		const only = children(u.parent).length === 1;
		const s = slow(u.speed);
		cables.push({ id, x1: only ? b.x + b.w / 2 : portX(u.parent, u.port), y1: a.y + a.h, x2: b.x + b.w / 2, y2: b.y, color: s ? COLORS.slow : COLORS.cable, width: fast(u.speed) ? 5 : s ? 2.5 : 3, note: s || fast(u.speed) ? speedText(u.speed) : '', slow: s, loose: !!u.loose });
	}

	const flows = [];
	const used = new Map();
	for (const f of m.flows) {
		const a = box.get(f.from);
		const b = box.get(f.to);
		if (!a || !b) continue;
		const color = COLORS[f.kind];
		if (m.clouds.includes(f.from) || m.clouds.includes(f.to)) {
			const cloudFirst = m.clouds.includes(f.from);
			const [c, t] = cloudFirst ? [a, b] : [b, a];
			const out = c.x + c.w / 2;
			// Land beside the cable that enters at the middle, on the side it comes from.
			const mid = t.x + t.w / 2;
			let to = Math.min(Math.max(out, t.x + 34), t.x + t.w - 34);
			if (Math.abs(to - mid) < 125) to = out >= mid ? Math.min(mid + 125, t.x + t.w - 34) : Math.max(mid - 125, t.x + 34);
			const p = [out, c.y + c.h, to, t.y - 2];
			flows.push({ ...f, color, down: true, x1: cloudFirst ? p[0] : p[2], y1: cloudFirst ? p[1] : p[3], x2: cloudFirst ? p[2] : p[0], y2: cloudFirst ? p[3] : p[1] + 2, lx: (out + to) / 2 + (out > W / 2 ? -16 : 16), ly: (p[1] + p[3]) / 2 - 14, end: out > W / 2 });
			continue;
		}
		const key = [f.from, f.to].sort().join('|');
		const n = used.get(key) ?? 0;
		used.set(key, n + 1);
		const [l, r] = a.x < b.x ? [a, b] : [b, a];
		// Straight across, under whatever smaller device stands between the two.
		const between = [...box.values()].filter((o) => o !== a && o !== b && o.y < l.y + l.h && o.y + o.h > l.y && o.x + o.w > l.x + l.w && o.x < r.x);
		const top = Math.max(l.y + 60, ...between.map((o) => o.y + o.h + 44));
		const yy = top + n * 62;
		if (a.y === b.y && yy < l.y + Math.min(l.h, r.h) - 16) {
			const right = a === l;
			flows.push({ ...f, color, x1: right ? l.x + l.w : r.x, y1: yy, x2: right ? r.x - 2 : l.x + l.w + 2, y2: yy, lx: (l.x + l.w + r.x) / 2, ly: yy - 24, center: true });
		} else {
			const base = Math.max(a.y + a.h, b.y + b.h);
			flows.push({ ...f, color, bow: 46 + n * 18, x1: a.x + a.w / 2, y1: base, x2: b.x + b.w / 2, y2: base + 2, lx: (a.x + a.w / 2 + b.x + b.w / 2) / 2, ly: base + 38 + n * 16, center: true });
			bottom = Math.max(bottom, base + 66 + n * 18);
		}
	}
	return { box, cables, flows, wifi, width: W, height: bottom + PAD };
}
