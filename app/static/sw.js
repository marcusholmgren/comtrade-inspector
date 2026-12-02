// app/static/sw.js
// Retired service worker: it clears the old caches, removes itself, and reloads open tabs.
// This file exists because releases before SvelteKit 3 installed a Workbox worker at this URL. Without it, those users would be stuck on the old cached app.
// RELEVANT FILES: app/src/service-worker/index.ts, app/src/routes/+layout.svelte

// The browser checks this URL for updates. When it finds this file, it
// replaces the old Workbox worker with this one.
self.addEventListener('install', () => self.skipWaiting());

self.addEventListener('activate', (event) => {
	event.waitUntil(
		(async () => {
			// Remove the old Workbox caches, so the old app is never served again.
			for (const key of await caches.keys()) {
				if (key.startsWith('workbox-')) await caches.delete(key);
			}
			await self.registration.unregister();

			// Reload open tabs. They load the current app from the network,
			// which then installs the new service worker (service-worker.js).
			const tabs = await self.clients.matchAll({ type: 'window' });
			for (const tab of tabs) tab.navigate(tab.url);
		})()
	);
});
