// What a card's menu and the command palette can do to an app.
import { app, containerAction, services as api } from '#lib/store.svelte.js';
import { containersOf, mainOf, logsTarget } from '#lib/board.js';

/** Short messages at the bottom of the screen. */
export const toasts = $state([]);
let seq = 0;
export function toast(text, ok = true, ms = ok ? 3500 : 8000) {
	const t = { id: ++seq, text, ok };
	toasts.push(t);
	setTimeout(() => dismiss(t.id), ms);
	return t.id;
}
export function dismiss(id) {
	const i = toasts.findIndex((t) => t.id === id);
	if (i >= 0) toasts.splice(i, 1);
}

const DOING = { start: 'Starting', stop: 'Stopping', restart: 'Restarting' };
const DONE = { start: 'started', stop: 'stopped', restart: 'restarted' };

/** Start, stop or restart every container of an app (never its one-shot jobs). */
export async function runOn(s, action) {
	const cs = mainOf(containersOf(s, app.nodes)).filter((c) => (action === 'start' ? c.state !== 'running' : c.state === 'running' || c.state === 'restarting' || c.state === 'paused'));
	if (!cs.length) return toast(`${s.name} has no container to ${action}`, false);
	const where = app.nodes.length > 1 && s.node ? ` on ${s.node}` : '';
	const t = toast(`${DOING[action]} ${s.name}${where}…`, true, 70_000);
	const rs = await Promise.all(cs.map(async (c) => ({ c, r: await containerAction(s.node, c.name, action).catch((e) => ({ ok: false, message: e.message })) })));
	dismiss(t);
	const bad = rs.filter((x) => !x.r.ok);
	if (bad.length) toast(`Couldn't ${action} ${bad.map((x) => x.c.name).join(', ')}: ${bad[0].r.message || 'no answer from the node'}`, false);
	else toast(`${s.name} ${DONE[action]}${where}`);
}

export async function setFavourite(card, on) {
	try {
		// Unstar every member, star only the main one.
		await Promise.all((on ? [card.s] : card.members.map((m) => m.s).filter((s) => s.favourite)).map((s) => api.favourite(s.id, on)));
		toast(on ? `${card.name} added to favourites` : `${card.name} removed from favourites`);
	} catch (e) {
		toast(`Couldn't change the favourites: ${e.message}`, false);
	}
}

/** Where an app's logs and stack are, or null. */
export function linksOf(s) {
	const cs = containersOf(s, app.nodes);
	const log = logsTarget(cs, s.container);
	const stack = cs.find((c) => c.stack)?.stack;
	const n = encodeURIComponent(s.node ?? '');
	return {
		logs: log ? `/nodes/${n}?logs=${encodeURIComponent(log.name)}` : null,
		stack: stack ? `/stacks/${n}/${encodeURIComponent(stack)}` : null,
		running: mainOf(cs).some((c) => c.state === 'running' || c.state === 'restarting'),
		known: cs.length > 0
	};
}

export const ICON = {
	open: 'M14 5h5v5M19 5l-8 8M11 6H6v12h12v-5',
	restart: 'M19 12a7 7 0 1 1-2.2-5.1M19 4v4h-4',
	logs: 'M5 7h14M5 12h14M5 17h9',
	stack: 'M12 4l8 4-8 4-8-4zM4 12l8 4 8-4M4 16l8 4 8-4',
	stop: 'M7 7h10v10H7z',
	start: 'M8 6v12l10-6z',
	star: 'M12 4l2.5 5.2 5.5.7-4 3.9 1 5.6-5-2.8-5 2.8 1-5.6-4-3.9 5.5-.7z',
	page: 'M5 12h14M13 6l6 6-6 6',
	shell: 'M5 7l5 5-5 5M12 18h7',
	search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4'
};
