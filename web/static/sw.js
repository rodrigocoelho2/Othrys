// Othrys service worker: keeps the app shell so it opens instantly and offline,
// but never caches /api or /auth (live data and sign-in always go to the hub).
const CACHE = 'othrys-shell-v1';

self.addEventListener('install', (e) => {
	e.waitUntil(caches.open(CACHE).then((c) => c.addAll(['/', '/manifest.webmanifest', '/icon-192.png'])).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (e) => {
	e.waitUntil(
		caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim())
	);
});

self.addEventListener('fetch', (e) => {
	const url = new URL(e.request.url);
	if (e.request.method !== 'GET' || url.origin !== location.origin) return;
	if (url.pathname.startsWith('/api') || url.pathname.startsWith('/auth') || url.pathname.startsWith('/agent')) return;
	// Hashed build files never change: cache first.
	if (url.pathname.startsWith('/_app/immutable/')) {
		e.respondWith(
			caches.match(e.request).then((hit) => hit || fetch(e.request).then((r) => {
				const copy = r.clone();
				caches.open(CACHE).then((c) => c.put(e.request, copy));
				return r;
			}))
		);
		return;
	}
	// Pages: network first, the cached shell when offline.
	if (e.request.mode === 'navigate') {
		e.respondWith(fetch(e.request).catch(() => caches.match('/')));
	}
});
