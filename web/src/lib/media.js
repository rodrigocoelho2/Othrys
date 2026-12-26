// The Media page: where each title sits in the diagram, and the words around it.

export const LANES = [
	{ kind: 'movie', label: 'Movies', color: '#ff9f43' },
	{ kind: 'tv', label: 'TV', color: '#5ab0ff' },
	{ kind: 'music', label: 'Music', color: '#b9a5ff' }
];

/** Which column of the diagram shows a title: the app it is waiting at. */
export function columnOf(i) {
	if (i.state === 'ready') return null;
	return i.stage === 'request' ? 'seerr' : i.stage === 'search' ? 'prowlarr' : 'qbittorrent';
}

/** Chips of one column: movies above the card, shows and music below; at most `max` on each side. */
export function chipsFor(items, column, max = 3) {
	const all = items.filter((i) => columnOf(i) === column);
	const side = (l) => (l.length > max ? { list: l.slice(0, max - 1), more: l.length - max + 1 } : { list: l, more: 0 });
	return { above: side(all.filter((i) => i.kind === 'movie')), below: side(all.filter((i) => i.kind !== 'movie')) };
}

export const chipText = (i) => (i.state === 'downloading' && i.short !== 'moving' && i.pct !== null ? `${i.pct}%` : (i.short ?? ''));

export function groupsOf(items) {
	const of = (...s) => items.filter((i) => s.includes(i.state));
	return { stuck: of('stuck'), downloading: of('downloading'), waiting: of('waiting', 'unreleased'), ready: of('ready') };
}

export function left(s) {
	if (!s) return '';
	if (s < 60) return 'less than a minute left';
	const m = Math.round(s / 60);
	if (m < 90) return `${m} min left`;
	const h = Math.round(m / 60);
	return h < 48 ? `${h} h left` : `${Math.round(h / 24)} days left`;
}

/** "6 days", "3 h": how long a title has been where it is. */
export function age(ts, now = Date.now() / 1000) {
	if (!ts) return '';
	const s = Math.max(0, now - ts);
	if (s < 3600) return `${Math.max(1, Math.round(s / 60))} min`;
	if (s < 86400 * 2) return `${Math.round(s / 3600)} h`;
	return `${Math.round(s / 86400)} days`;
}

export const plural = (n, one, many = `${one}s`) => `${n.toLocaleString('en')} ${n === 1 ? one : many}`;
