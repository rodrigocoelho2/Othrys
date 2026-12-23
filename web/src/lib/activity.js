// The Activity list in few lines: one app starting is one line, not one per container.
import { appKey, oneShot } from './board.js';

const CONTAINER = [
	[/^new container (.+)$/, 'new'],
	[/^container (.+) removed$/, 'gone'],
	[/^(.+) was recreated \(new image\?\)$/, 'updated'],
	[/^(.+) updated to \S+$/, 'updated'],
	[/^(.+) started$/, 'up'],
	[/^(.+) stopped$/, 'down'],
	[/^(.+) is restarting$/, 'looping'],
	[/^(.+) was paused$/, 'paused'],
	[/^(.+) changed state$/, 'other']
];
const list = (a) => (a.length < 2 ? a.join('') : a.length > 4 ? `${a.slice(0, 3).join(', ')} and ${a.length - 3} more` : `${a.slice(0, -1).join(', ')} and ${a[a.length - 1]}`);
const day = (ts) => new Date(ts * 1000).toDateString();

/** What a burst of container events (oldest first) amounts to. */
function verb(events) {
	const has = (w) => events.some((e) => e.what === w);
	const last = events.filter((e) => e.what !== 'other').at(-1)?.what;
	if (last === 'gone') return 'removed';
	if (last === 'down') return 'stopped';
	if (last === 'looping') return 'is restarting';
	if (last === 'paused') return 'paused';
	if (has('new') && !has('gone')) return 'deployed';
	if (has('updated') || has('gone')) return 'updated';
	if (has('up')) return has('down') || has('looping') ? 'restarted' : 'started';
	return null;
}
const COLOR = { stopped: 'warn', 'is restarting': 'warn', removed: 'info', paused: 'info' };

/**
 * `activity` newest first → [{ id, ts, kind, text, nodes, items }], newest first.
 * `items` are the original events of the line.
 */
export function groupActivity(activity, nodes = [], services = []) {
	const keyOf = (node, name) => {
		const c = nodes.find((n) => n.name === node)?.containers.find((x) => x.name === name);
		return c ? appKey(c) : name.replace(/-(website|webapi|frontend|web|api|db|db-deploy)$/, '');
	};
	const label = (node, key) => services.find((s) => s.container === key && (!s.node || s.node === node))?.name ?? key;

	const lines = [];
	const bursts = [];
	const actions = [];
	for (const a of [...activity].reverse()) {
		const hit = !a.actor && CONTAINER.map(([re, what]) => [re.exec(a.text), what]).find(([m]) => m);
		// "X stopped responding" is about a page, not a container.
		if (hit && a.node) {
			const name = hit[0][1];
			// Names compose uses for a moment while it recreates a container.
			if (/^[0-9a-f]{12}_|-(replaced|replacement)-[0-9a-f]{12}$/.test(name)) continue;
			const app = keyOf(a.node, name);
			const e = { ...a, what: hit[1], name };
			const b = bursts.findLast((x) => x.app === app && x.node === a.node && a.ts - x.ts <= 180);
			if (b) {
				b.events.push(e);
				b.ts = a.ts;
			} else bursts.push({ app, node: a.node, ts: a.ts, events: [e] });
			continue;
		}
		if (a.actor) actions.push(a);
		const shell = /^(\S+) opened a shell on (\S+)$/.exec(a.text);
		if (shell) {
			const l = lines.find((x) => x.shell === shell[1] && day(x.ts) === day(a.ts));
			if (l) {
				l.items.push(a);
				l.ts = a.ts;
				l.nodes.add(shell[2]);
				l.text = `${shell[1]} opened ${l.items.length} shells`;
			} else lines.push({ shell: shell[1], ts: a.ts, kind: 'info', text: a.text, nodes: new Set([shell[2]]), items: [a] });
			continue;
		}
		const link = /^(\S+) (disconnected|connected \(agent v.+\))$/.exec(a.text);
		if (link && a.node === link[1]) {
			const l = lines.findLast((x) => x.link === a.node && a.ts - x.ts <= 600);
			if (l) {
				l.items.push(a);
				l.ts = a.ts;
				l.kind = link[2] === 'disconnected' ? 'warn' : 'ok';
				l.text = link[2] === 'disconnected' ? a.text : `${a.node} reconnected`;
				continue;
			}
			lines.push({ link: a.node, ts: a.ts, kind: a.kind, text: a.text, nodes: new Set([a.node]), items: [a] });
			continue;
		}
		// The same notice again (a disk still full after a restart) is the same line.
		const prev = a.actor ? lines.at(-1) : lines.findLast((x) => x.text === a.text && day(x.ts) === day(a.ts));
		if (prev && prev.text === a.text) {
			prev.items.push(a);
			prev.ts = a.ts;
			continue;
		}
		lines.push({ ts: a.ts, kind: a.kind, text: a.text, nodes: new Set(a.node ? [a.node] : []), items: [a] });
	}

	const done = [];
	for (const b of bursts) {
		// Deploy jobs come and go with the app: they only count when they are the whole story.
		const real = b.events.filter((e) => !oneShot(e.name));
		const v = verb(real.length ? real : b.events);
		if (!v) continue;
		// "rodas ran restart on jellyfin" already says it.
		const mine = (n) => n === b.app || b.events.some((e) => e.name === n) || nodes.some((x) => x.name === b.node && x.containers.some((c) => c.stack === n && appKey(c) === b.app));
		const cause = actions.find((a) => a.node === b.node && Math.abs(a.ts - b.events[0].ts) <= 180 && / ran .+ on (\S+)$/.test(a.text) && mine(/ on (\S+)$/.exec(a.text)[1]));
		if (cause && v !== 'is restarting') {
			lines.find((l) => l.items.includes(cause))?.items.push(...b.events);
			continue;
		}
		const name = label(b.node, b.app);
		const l = done.findLast((x) => x.verb === v && b.ts - x.ts <= 600 && b.ts >= x.ts);
		if (l) {
			if (!l.names.includes(name)) l.names.push(name);
			l.ts = b.ts;
			l.nodes.add(b.node);
			l.items.push(...b.events);
		} else done.push({ verb: v, names: [name], ts: b.ts, kind: COLOR[v] ?? 'ok', nodes: new Set([b.node]), items: [...b.events] });
	}
	// Updating Othrys drops both nodes for a moment: part of the update, not news.
	for (const u of bursts.filter((b) => b.app === 'othrys' || b.app === 'othrys-hub')) {
		const l = done.find((x) => x.items.includes(u.events[0]));
		if (!l) continue;
		for (const x of lines.filter((x) => x.link && Math.abs(x.ts - u.ts) <= 180 && !/ disconnected$/.test(x.text))) {
			l.items.push(...x.items);
			lines.splice(lines.indexOf(x), 1);
		}
	}
	for (const l of done) {
		const many = l.names.length > 1;
		l.text = `${list(l.names)} ${many && l.verb === 'is restarting' ? 'are restarting' : l.verb}`;
		lines.push(l);
	}
	return lines
		.sort((a, b) => b.ts - a.ts || b.items[0].id - a.items[0].id)
		.map((l) => ({ id: l.items[0].id, ts: l.ts, kind: l.kind, text: l.text, nodes: [...l.nodes], items: [...l.items].sort((a, b) => b.id - a.id) }));
}
