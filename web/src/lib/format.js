export function bytes(n) {
	if (n == null) return '—';
	const u = ['B', 'KB', 'MB', 'GB', 'TB'];
	let i = 0;
	while (n >= 1024 && i < u.length - 1) {
		n /= 1024;
		i++;
	}
	return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)} ${u[i]}`;
}

export const rate = (n) => (n == null ? '—' : `${bytes(n)}/s`);

export const pct = (n) => (n == null ? '—' : `${Math.round(n)}%`);

export function uptime(s) {
	if (!s) return '—';
	const d = Math.floor(s / 86400);
	const h = Math.floor((s % 86400) / 3600);
	const m = Math.floor((s % 3600) / 60);
	return d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${m} min`;
}

export function ago(ts) {
	const s = Math.max(0, Math.floor(Date.now() / 1000 - ts));
	if (s < 60) return 'just now';
	if (s < 3600) return `${Math.floor(s / 60)} min ago`;
	if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
	return date(ts);
}

export function date(ts) {
	return new Date(ts * 1000).toLocaleString('en-GB', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

export function hostPort(url) {
	try {
		const u = new URL(url);
		return u.port ? `${u.hostname}:${u.port}` : u.hostname;
	} catch {
		return url;
	}
}

const NODE_COLORS = { atlas: '#5AB0FF', prometheus: '#FF9F43' };
const EXTRA = ['#3DD6C0', '#B48CFF', '#F27AB0'];
export function nodeColor(name) {
	if (!name) return '#7D8898';
	if (NODE_COLORS[name]) return NODE_COLORS[name];
	let h = 0;
	for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0;
	return EXTRA[h % EXTRA.length];
}

/** Bar colour: node colour up to 70%, yellow up to 85%, red above. */
export const levelColor = (p, base) => (p >= 85 ? '#FF6B6B' : p >= 70 ? '#F2C94C' : base);

export function greeting() {
	const h = new Date().getHours();
	return h < 5 ? 'Good evening' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening';
}

/** rwxr-xr-x */
export function mode(m) {
	const c = 'rwxrwxrwx';
	let out = '';
	for (let i = 0; i < 9; i++) out += m & (1 << (8 - i)) ? c[i] : '-';
	return out;
}
