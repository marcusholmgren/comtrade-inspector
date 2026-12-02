// app/tailwind.config.js
// Legacy Tailwind v3 configuration. NOTE: Tailwind v4 does not load this file unless app.css has `@config`.
// This file exists from before the Tailwind v4 upgrade; nothing uses its `primary-color` class, so it can likely be deleted.
// RELEVANT FILES: app/src/app.css, app/vite.config.ts

/** @type {import('tailwindcss').Config} */
export default {
	content: ['./src/**/*.{html,js,svelte,ts}'],
	theme: {
		extend: {
			colors: {
				'primary-color': 'var(--primary-color)'
			}
		}
	},
	plugins: []
};
