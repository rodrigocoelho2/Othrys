import assert from 'node:assert/strict';
import { read, place, fallback, speedText } from '../src/lib/maplayout.js';
import { chipsFor, groupsOf, left, age } from '../src/lib/media.js';

const dev = (id, role, x, more = {}) => ({ kind: 'device', id, role, name: id, x, ...more });
const ports = (n) => Array.from({ length: n }, (_, i) => ({ id: `p${i + 1}`, label: `${i + 1}` }));
const file = {
	schemaVersion: 3,
	vlans: [{ id: 'ts', name: 'Tailscale', overlay: true }],
	nodes: [
		{ kind: 'title', id: 't' }, { kind: 'internet', id: 'internet', note: 'ISP' },
		dev('router', 'isp', 10, { showPortRow: true, ports: ports(4) }), dev('switch', 'switch', 10, { showPortRow: true, ports: ports(8) }),
		dev('nas', 'nas', 0, { ip: '10.0.0.2', overlays: ['ts'] }), dev('pve', 'server', 50, { ip: '10.0.0.3' }), { kind: 'item', id: 'vm', parent: 'pve', type: 'VM', name: 'vm', ip: '10.0.0.4' },
		{ kind: 'item', id: 'edge', parent: 'vm', name: 'edge' }, { kind: 'item', id: 'media', parent: 'nas', name: 'media' },
		dev('pc', 'workstation', 99), dev('phone', 'other', 5), dev('cf', 'cloud', 900), dev('gh', 'cloud', 0), dev('lost', 'other', 0)
	],
	links: [
		{ id: '1', kind: 'tunnel', a: { node: 'internet' }, b: { node: 'router' } }, { id: '2', kind: 'cable', a: { node: 'router', port: 'p1' }, b: { node: 'switch', port: 'p1' }, speed: '1G' },
		{ id: '3', kind: 'cable', a: { node: 'switch', port: 'p2' }, b: { node: 'nas' }, speed: '1G' }, { id: '4', kind: 'cable', a: { node: 'pve' }, b: { node: 'switch', port: 'p3' }, speed: '100M' }, { id: '5', kind: 'cable', a: { node: 'switch', port: 'p4' }, b: { node: 'pc' } },
		{ id: 'w', kind: 'wireless', a: { node: 'router' }, b: { node: 'phone' } },
		{ id: 'f1', kind: 'flow', a: { node: 'cf' }, b: { node: 'edge' }, label: 'Cloudflare Tunnel' }, { id: 'f2', kind: 'flow', a: { node: 'edge' }, b: { node: 'media' }, label: 'jellyfin' },
		{ id: 'f3', kind: 'flow', a: { node: 'pve' }, b: { node: 'nas' }, label: 'vzdump' }, { id: 'f4', kind: 'flow', a: { node: 'gh' }, b: { node: 'media' }, label: 'mirrors' }, { id: 'in', kind: 'flow', a: { node: 'edge' }, b: { node: 'vm' }, label: 'inside' }
	]
};
const m = read(file, { nas: 'nas', vm: 'atlas' }, '10.0.0.3');
assert.equal(m.root, 'internet');
assert.deepEqual(m.kids.get('switch').slice(0, 3), ['nas', 'pve', 'pc'], 'in the order of the file, whatever the direction of the cable');
assert.equal(m.devices.get('pve').role, 'machine');
assert.equal(m.devices.get('pve').vms[0].node, 'atlas');
assert.equal(m.devices.get('switch').ports[2].use, 'slow');
assert.deepEqual(m.wifi.get('router'), ['phone']);
assert.ok(m.up.get('lost').loose, 'a device without cables still shows');
assert.deepEqual(Object.fromEntries(m.flows.map((f) => [f.id, f.kind])), { f1: 'public', f2: 'public', f3: 'backup', f4: 'data' }, 'flows inside one machine are left out');
assert.equal(read(file, { nas: 'nas', pve: 'atlas', vm: 'atlas' }, '10.0.0.3').devices.get('pve').node, null, 'the Proxmox host is not the VM');
assert.deepEqual(Object.fromEntries(m.styles.map((l) => [l.id, l.kind])), { 1: 'cable', 2: 'cable', 3: 'cable', 4: 'slow', 5: 'cable', w: 'wifi', f1: 'public', f2: 'public', f3: 'backup', f4: 'data', in: 'public' });
assert.deepEqual(m.overlays[0].members.map((x) => x.id), ['nas']);

for (const w of [1080, 1400, 1720]) {
	const p = place(m, w);
	const boxes = [...p.box, ...p.wifi.map((x) => ['wifi', x.box])];
	assert.equal(p.box.size, 9);
	for (const [a, A] of boxes) {
		assert.ok(A.x >= 0 && A.x + A.w <= p.width && A.y + A.h <= p.height, `${a} inside at ${w}`);
		for (const [b, B] of boxes) if (a !== b) assert.ok(A.x + A.w <= B.x || B.x + B.w <= A.x || A.y + A.h <= B.y || B.y + B.h <= A.y, `${a} over ${b} at ${w}`);
	}
	assert.equal(p.cables.find((c) => c.id === 'pve').note, '100 Mb');
}
const f = read(fallback([{ name: 'a' }, { name: 'b' }]));
assert.equal(f.devices.get('node:a').node, 'a');
assert.equal(place(f, 1100).cables.length, 3);
assert.equal(place(read({ nodes: [], links: [] }), 1000).height, 0);
assert.equal(speedText('2.5G'), '2.5 Gb');

const t = (id, kind, state, stage) => ({ id, kind, state, stage, short: null, pct: null });
const c = chipsFor([1, 2, 3, 4, 5].map((i) => t(i, 'movie', 'downloading', 'download')).concat(t(9, 'tv', 'stuck', 'import'), t(8, 'tv', 'ready', 'library')), 'qbittorrent');
assert.deepEqual([c.above.list.length, c.above.more, c.below.list.length], [2, 3, 1]);
assert.equal(groupsOf([t(1, 'tv', 'unreleased', 'search')]).waiting.length, 1);
assert.deepEqual([left(30), left(1080), left(3600 * 5), left(86400 * 3)], ['less than a minute left', '18 min left', '5 h left', '3 days left']);
assert.deepEqual([age(0, 100), age(1, 7201), age(1, 86400 * 6 + 1)], ['', '2 h', '6 days']);
console.log('map ok');
