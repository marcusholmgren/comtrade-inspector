// app/src/service-worker/index.ts
// Service worker that caches the whole app (pages, JS, CSS, WASM) so it works offline.
// This file exists so engineers can use the inspector in the field without internet access.
// RELEVANT FILES: app/vite.config.ts, app/static/sw.js, app/static/manifest.webmanifest, app/src/routes/+layout.svelte

import { self } from '$app/service-worker';
import { immutable, assets, prerendered } from '$app/manifest';
import { dev, version } from '$app/env';

// One cache per build. A new build gets a new cache, and old ones are deleted.
const CACHE = `comtrade-inspector-${version}`;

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
					if (key !== CACHE) await caches.delete(key);
				}
				// Control open tabs right away, so the first visit is already offline-ready.
				await self.clients.claim();
			})()
		);
	});

	self.addEventListener('fetch', (event) => {
		const url = new URL(event.request.url);

		// Only handle our own GET requests. Other origins (Google Fonts) go to the network.
		if (event.request.method !== 'GET' || url.origin !== self.location.origin) return;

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
