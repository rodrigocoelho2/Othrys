// Estado partilhado do frontend: um snapshot de /api/state e depois eventos SSE.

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
		app.error = 'Não consegui falar com o othrys-hub.';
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
