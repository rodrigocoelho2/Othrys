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
	proxmox: { configured: false, nodes: [] },
	issues: [],
	/** /api/schedules, loaded when the Schedules page opens. */
	schedules: null,
	/** The command palette (Cmd+K) is open. */
	palette: false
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
		app.proxmox = s.proxmox ?? app.proxmox;
		app.issues = s.issues ?? [];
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
	source.addEventListener('proxmox', (e) => (app.proxmox = JSON.parse(e.data)));
	source.addEventListener('issues', (e) => (app.issues = JSON.parse(e.data)));
	// Only refetch when the Schedules page has been opened.
	source.addEventListener('schedules', () => app.schedules && loadSchedules());
	source.addEventListener('activity', (e) => {
		app.activity = [JSON.parse(e.data), ...app.activity].slice(0, 200);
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
	remove: (id) => send('DELETE', `/api/services/${id}`),
	favourite: (id, on) => send('PUT', `/api/services/${id}/favourite`, { on })
};

// ---------- stacks, health, Proxmox ----------

/** Stacks from the container labels: one entry per (node, compose project). */
export function stacksOf(nodes) {
	const out = [];
	for (const n of nodes) {
		const by = new Map();
		for (const c of n.containers ?? []) {
			if (!c.stack) continue;
			let s = by.get(c.stack);
			if (!s) {
				s = { node: n.name, name: c.stack, dir: c.stack_dir, files: c.stack_files ?? [], containers: [], running: 0, connected: n.connected, can: !!n.info?.stacks };
				by.set(c.stack, s);
			}
			s.containers.push(c);
			if (c.state === 'running') s.running++;
		}
		out.push(...by.values());
	}
	return out.sort((a, b) => a.name.localeCompare(b.name));
}

async function bodyOrThrow(r) {
	if (!r.ok) throw new Error((await r.text()) || r.statusText);
	return r.json();
}

export async function readStack(node, project) {
	return bodyOrThrow(await fetch(`/api/nodes/${encodeURIComponent(node)}/stacks/${encodeURIComponent(project)}`));
}

export async function saveStack(node, project, file, data) {
	return bodyOrThrow(
		await fetch(`/api/nodes/${encodeURIComponent(node)}/stacks/${encodeURIComponent(project)}`, {
			method: 'PUT',
			headers: { 'X-Othrys': '1', 'Content-Type': 'application/json' },
			body: JSON.stringify({ file, data })
		})
	);
}

export async function loadSchedules() {
	const r = await fetch('/api/schedules');
	if (r.ok) app.schedules = await r.json();
	return app.schedules;
}

export async function refreshSchedules(node) {
	return bodyOrThrow(await fetch(`/api/nodes/${encodeURIComponent(node)}/schedules/refresh`, { method: 'POST', headers: { 'X-Othrys': '1' } }));
}

export async function refreshHealth(node) {
	return bodyOrThrow(await fetch(`/api/nodes/${encodeURIComponent(node)}/health/refresh`, { method: 'POST', headers: { 'X-Othrys': '1' } }));
}

export async function guestAction(node, kind, vmid, action) {
	const r = await fetch(`/api/proxmox/${encodeURIComponent(node)}/${kind}/${vmid}/${action}`, { method: 'POST', headers: { 'X-Othrys': '1' } });
	return { ok: r.ok, message: r.ok ? '' : await r.text() };
}
