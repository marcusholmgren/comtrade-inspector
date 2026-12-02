// app/src/service-worker/index.ts
// Service worker that caches the whole app (pages, JS, CSS, WASM) so it works offline.
// This file exists so engineers can use the inspector in the field without internet access.
// RELEVANT FILES: app/vite.config.ts, app/static/sw.js, app/static/manifest.webmanifest, app/src/routes/+layout.svelte

import { self } from '$app/service-worker';
import { immutable, assets, prerendered } from '$app/manifest';
import { dev, version } from '$app/env';

// One cache per build. A new build gets a new cache, and old ones are deleted.
const CACHE = `comtrade-inspector-${version}`;

// Google Fonts (the Inter font and the Material Symbols icons). They are not
// part of the build, so they are cached the first time they load online. This
// cache is kept across builds, because the fonts do not change with the app.
const FONT_CACHE = 'comtrade-inspector-fonts';
const FONT_HOSTS = ['fonts.googleapis.com', 'fonts.gstatic.com'];

// Every file of this build. The paths are relative to the base path, so we
// prefix them with './'. In a service worker, relative URLs resolve against
// the worker's own URL, which sits at the base path (e.g. /comtrade-inspector/).
const FILES = [...immutable, ...assets, ...prerendered].map(({ path }) => `./${path}`);

// In development, files change all the time. Caching them would serve stale
// code (for example an old WASM build), so the worker does nothing in dev.
if (!dev) {
	self.addEventListener('install', (event) => {
		// Download every file before the worker is installed. If one fails,
		// the install fails and the previous worker keeps running.
		event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(FILES)));
	});

	self.addEventListener('activate', (event) => {
		event.waitUntil(
			(async () => {
				// Delete caches from older builds, and from the old Workbox worker.
				for (const key of await caches.keys()) {
					if (key !== CACHE && key !== FONT_CACHE) await caches.delete(key);
				}
				// Control open tabs right away, so the first visit is already offline-ready.
				await self.clients.claim();
			})()
		);
	});

	self.addEventListener('fetch', (event) => {
		const url = new URL(event.request.url);

		if (event.request.method !== 'GET') return;

		// Fonts: serve from the font cache, and store them on the first load.
		if (FONT_HOSTS.includes(url.hostname)) {
			event.respondWith(cacheFont(event.request));
			return;
		}

		// Apart from fonts, only handle our own requests.
		if (url.origin !== self.location.origin) return;

		event.respondWith(
			(async () => {
				const cache = await caches.open(CACHE);

				// Files never change within one build, so the cache always wins.
				const cached = await cache.match(event.request);
				if (cached) return cached;

				try {
					return await fetch(event.request);
				} catch (error) {
					// Offline, and not in the cache. For page loads, fall back to the
					// app's start page, so the user sees the app instead of an error.
					if (event.request.mode === 'navigate') {
						const startPage = await cache.match(new URL('./', self.registration.scope));
						if (startPage) return startPage;
					}
					throw error;
				}
			})()
		);
	});
}

/** Cache-first for Google Fonts: the stored copy if there is one, otherwise the network. */
async function cacheFont(request: Request): Promise<Response> {
	const cache = await caches.open(FONT_CACHE);
	const cached = await cache.match(request);
	if (cached) return cached;

	const response = await fetch(request);
	// The font CSS is loaded without CORS, so its response is "opaque"
	// (status 0). It cannot be read, but it can be stored and served again.
	if (response.ok || response.type === 'opaque') {
		await cache.put(request, response.clone());
	}
	return response;
}
