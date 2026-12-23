// What the cards and stacks show: which containers belong to an app, and whether it is fine.

const ONE_SHOT = ['-db-deploy', '-migrate', '-migrations', '-init', '-setup'];
/** Containers that run once and exit (same list as the hub). */
export const oneShot = (name) => ONE_SHOT.some((s) => name.endsWith(s));

/** "Exited (1) 3 hours ago" → 1 */
export function exitCode(c) {
	const m = /^Exited \((\d+)\)/.exec(c.status ?? '');
	return m ? +m[1] : null;
}
// 0 = finished; 130, 137 and 143 = someone stopped it.
const crashed = (c) => c.state === 'dead' || (c.state === 'exited' && ![null, 0, 130, 137, 143].includes(exitCode(c)));
const unhealthy = (c) => c.state === 'running' && /\(unhealthy\)/.test(c.status ?? '');

/** Same key as the hub: the stack for `stack` / `stack-…` containers, else the container name. */
export function appKey(c) {
	const s = c.stack;
	return s && (c.name === s || c.name.startsWith(`${s}-`) || c.name.startsWith(`${s}_`)) ? s : c.name;
}

export const isUnit = (s) => !!s.container?.startsWith('systemd:');

/** The containers a card follows. */
export function containersOf(s, nodes) {
	if (!s.container || isUnit(s)) return [];
	return nodes.filter((n) => !s.node || n.name === s.node).flatMap((n) => n.containers.filter((c) => appKey(c) === s.container));
}
export const mainOf = (cs) => cs.filter((c) => !oneShot(c.name));
/** The container whose logs say the most: the API, then the one named like the app. */
export function logsTarget(cs, key) {
	const m = mainOf(cs);
	return m.find((c) => /api/.test(c.name)) ?? m.find((c) => c.name === key) ?? m[0];
}

const short = (name, key) => (key && name.startsWith(`${key}-`) ? name.slice(key.length + 1) : name);

/** Problems among an app's (or stack's) containers, worst first. Empty = fine. */
export function problemsOf(cs, key) {
	const out = [];
	const main = mainOf(cs);
	const up = main.some((c) => c.state === 'running' || c.state === 'restarting');
	for (const c of cs) {
		const n = short(c.name, key);
		const who = main.length > 1 || oneShot(c.name) ? `${n} ` : '';
		if (oneShot(c.name)) {
			if (crashed(c)) out.push({ cls: 'bad', text: `${n} failed`, detail: `exit ${exitCode(c) ?? '?'}` });
		} else if (c.state === 'restarting') out.push({ cls: 'warn', text: `${who}restarting` });
		else if (crashed(c)) out.push({ cls: 'bad', text: `${who}crashed (exit ${exitCode(c) ?? '?'})` });
		else if (unhealthy(c)) out.push({ cls: 'bad', text: `${who}unhealthy` });
		else if (up && c.state !== 'running') out.push({ cls: 'warn', text: `${n} is ${c.state === 'paused' ? 'paused' : 'stopped'}` });
	}
	return out.sort((a, b) => (a.cls === 'bad' ? 0 : 1) - (b.cls === 'bad' ? 0 : 1));
}

/**
 * State of one card: { cls: ok | warn | bad | off | wait, text }.
 * Containers are live; the hub adds whether the page answers (every 30 s).
 */
export function cardState(s, nodes) {
	const node = nodes.find((n) => n.name === s.node);
	if (s.container && !isUnit(s)) {
		if (node && !node.connected) return { cls: 'wait', text: 'node offline' };
		const cs = containersOf(s, nodes);
		const main = mainOf(cs);
		if (!main.length) return s.state === 'unknown' ? { cls: 'wait', text: 'checking…' } : { cls: 'off', text: 'not deployed' };
		const p = problemsOf(cs, s.container);
		if (p.length) return p[0];
		if (!main.some((c) => c.state === 'running')) return { cls: 'off', text: 'stopped' };
	} else if (s.state === 'stopped') return { cls: 'off', text: 'stopped' };
	else if (s.state === 'missing') return { cls: 'off', text: 'not deployed' };
	else if (s.state === 'restarting') return { cls: 'warn', text: 'restarting' };
	else if (s.state === 'unknown') return { cls: 'wait', text: 'node offline' };
	if (s.status === 'down') return { cls: 'bad', text: 'not responding' };
	if (!s.state && s.status !== 'up' && s.kind !== 'link') return { cls: 'wait', text: 'checking…' };
	return { cls: 'ok', text: s.state ? 'running' : 'online' };
}

const SEVERITY = { bad: 0, warn: 1, wait: 2, ok: 3, off: 4 };

/**
 * One card per app: "Alloy" on two nodes is one card with two node dots, and
 * "Portainer agent" joins "Portainer". Cards on the same node never merge.
 */
export function mergeCards(list, nodes) {
	const base = (n) => n.trim().toLowerCase().replace(/[\s_-]+agent$/, '');
	const names = new Set(list.map((s) => s.name.trim().toLowerCase()));
	const by = new Map();
	const out = [];
	for (const s of list) {
		const st = cardState(s, nodes);
		const own = s.name.trim().toLowerCase();
		const key = names.has(base(s.name)) ? base(s.name) : own;
		const m = { s, st, primary: own === key };
		const card = by.get(key);
		if (card && s.node && card.members.every((x) => x.s.node && x.s.node !== s.node)) card.members.push(m);
		else {
			const c = { members: [m] };
			if (!card) by.set(key, c);
			out.push(c);
		}
	}
	return out.map(({ members }) => {
		members.sort((a, b) => b.primary - a.primary || (a.s.node ?? '').localeCompare(b.s.node ?? ''));
		const worst = [...members].sort((a, b) => SEVERITY[a.st.cls] - SEVERITY[b.st.cls])[0];
		const s = members[0].s;
		const trouble = worst.st.cls === 'bad' || worst.st.cls === 'warn' || worst.st.cls === 'wait';
		return {
			id: members.map((m) => m.s.id).join('+'),
			s,
			name: s.name,
			url: s.url || members.find((m) => m.s.url)?.s.url || '',
			members: members.map((m) => ({ ...m, node: m.s.node })),
			nodes: [...new Set(members.map((m) => m.s.node).filter(Boolean))].sort(),
			// Place among the favourites, 0 = not one.
			favourite: Math.max(...members.map((m) => m.s.favourite ?? 0)),
			cls: worst.st.cls,
			text: trouble && members.length > 1 ? `${worst.s.node}: ${worst.st.text}` : worst.st.text,
			trouble
		};
	});
}

/** A stack's state: what runs, jobs that finished, and what needs a look. */
export function stackState(s) {
	const main = mainOf(s.containers);
	const up = main.filter((c) => c.state === 'running');
	const problems = problemsOf(s.containers, s.name);
	const jobs = s.containers.filter((c) => oneShot(c.name) && c.state === 'exited' && exitCode(c) === 0);
	return {
		up,
		problems,
		off: !up.length && !problems.length,
		names: (up.length ? up : main).map((c) => short(c.name, s.name)),
		jobs: jobs.map((c) => ONE_SHOT.find((x) => c.name.endsWith(x)).slice(1))
	};
}

/** CPU temperature: the node's own sensor, or its Proxmox host's when the node is a VM. */
export function tempOf(n, proxmox) {
	if (n?.metrics?.temp_c) return n.metrics.temp_c;
	return (proxmox?.nodes ?? []).find((p) => p.guests.some((g) => g.name === n?.name && g.status === 'running'))?.temp_c ?? null;
}
