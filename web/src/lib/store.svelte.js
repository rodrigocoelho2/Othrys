// Shared frontend state: a snapshot from /api/state, then SSE events.

export const app = $state({
	loaded: false,
	unauthorized: false,
	error: null,
	live: false,
	discord: false,
	user: null,
	actionsEnabled: false,
	nodes: [],
	services: [],
	activity: [],
	query: ''
});

let source;

export async function start() {
	try {
		const me = await fetch('/api/me').then((r) => r.json());
		app.discord = me.discord;
		app.user = me.user;
		const r = await fetch('/api/state');
		if (r.status === 401) {
			app.unauthorized = true;
			app.loaded = true;
			return;
		}
		const s = await r.json();
		app.nodes = s.nodes;
		app.services = s.services;
		app.activity = s.activity;
		app.user = s.user;
		app.actionsEnabled = s.actions_enabled;
		app.loaded = true;
		listen();
	} catch (e) {
		app.error = 'Could not reach othrys-hub.';
		app.loaded = true;
	}
}

function listen() {
	source?.close();
	source = new EventSource('/api/events');
	source.onopen = () => (app.live = true);
	source.onerror = () => (app.live = false);
	source.addEventListener('node', (e) => {
		const n = JSON.parse(e.data);
		const i = app.nodes.findIndex((x) => x.name === n.name);
		if (i >= 0) app.nodes[i] = n;
		else app.nodes.push(n);
	});
	source.addEventListener('services', (e) => (app.services = JSON.parse(e.data)));
	source.addEventListener('activity', (e) => {
		app.activity = [JSON.parse(e.data), ...app.activity].slice(0, 50);
	});
}

export async function containerAction(node, id, action) {
	const r = await fetch(`/api/nodes/${encodeURIComponent(node)}/containers/${encodeURIComponent(id)}/${action}`, {
		method: 'POST',
		headers: { 'X-Othrys': '1' }
	});
	return { ok: r.ok, message: r.ok ? '' : await r.text() };
}

export async function history(node, hours = 24) {
	const r = await fetch(`/api/nodes/${encodeURIComponent(node)}/history?hours=${hours}`);
	return r.ok ? (await r.json()).points : [];
}

export async function logout() {
	await fetch('/auth/logout', { method: 'POST' });
	location.href = '/';
}

// ---------- files ----------

const enc = encodeURIComponent;

async function json(r) {
	if (!r.ok) throw new Error((await r.text()) || r.statusText);
	return r.json();
}

export const files = {
	roots: (node) => fetch(`/api/nodes/${enc(node)}/files`).then(json),
	list: (node, path) => fetch(`/api/nodes/${enc(node)}/files?path=${enc(path)}`).then(json),
	async read(node, path) {
		const r = await fetch(`/api/nodes/${enc(node)}/files/content?path=${enc(path)}`);
		if (!r.ok) throw new Error((await r.text()) || r.statusText);
		return new Uint8Array(await r.arrayBuffer());
	},
	downloadUrl: (node, path) => `/api/nodes/${enc(node)}/files/content?path=${enc(path)}&download=1`,
	write: (node, path, body, create = false) =>
		fetch(`/api/nodes/${enc(node)}/files/content?path=${enc(path)}${create ? '&create=1' : ''}`, {
			method: 'PUT',
			headers: { 'X-Othrys': '1' },
			body
		}).then(json),
	post: (node, op, body) =>
		fetch(`/api/nodes/${enc(node)}/files/${op}`, {
			method: 'POST',
			headers: { 'X-Othrys': '1', 'Content-Type': 'application/json' },
			body: JSON.stringify(body)
		}).then(json)
};

// ---------- services and links (stored in Othrys) ----------

const send = (method, url, body) =>
	fetch(url, {
		method,
		headers: { 'X-Othrys': '1', 'Content-Type': 'application/json' },
		body: body ? JSON.stringify(body) : undefined
	}).then(json);

export const services = {
	create: (s) => send('POST', '/api/services', s),
	update: (id, s) => send('PUT', `/api/services/${id}`, s),
	remove: (id) => send('DELETE', `/api/services/${id}`)
};
