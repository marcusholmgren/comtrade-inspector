// app/vite.config.ts
// Configures Vite, Vitest and SvelteKit for the application.
// This file exists to define the build options, adapter settings, base path and test suites.
// RELEVANT FILES: app/package.json, app/src/service-worker/index.ts, app/static/manifest.webmanifest

import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vitest/config';
import { execSync } from 'child_process';
import { readFileSync } from 'fs';
import { playwright } from '@vitest/browser-playwright';

const getGitHash = () => {
	try {
		return execSync('git rev-parse --short HEAD').toString().trim();
	} catch {
		return 'unknown';
	}
};

const getVersion = () => {
	try {
		const pkg = JSON.parse(readFileSync('./package.json', 'utf-8'));
		return pkg.version;
	} catch {
		return '0.0.0';
	}
};

/** The base path for SvelteKit: '' for the root, otherwise '/something' (no trailing slash). */
const basePath = (value: string | undefined): '' | `/${string}` => {
	const trimmed = (value ?? '').replace(/\/+$/, '');
	return trimmed.startsWith('/') ? (trimmed as `/${string}`) : '';
};

export default defineConfig({
	define: {
		__APP_VERSION__: JSON.stringify(getVersion()),
		__GIT_HASH__: JSON.stringify(getGitHash())
	},
	plugins: [
		tailwindcss(),
		sveltekit({
			// Consult https://svelte.dev/docs/kit/integrations
			// for more information about preprocessors
			preprocess: vitePreprocess(),

			// adapter-auto only supports some environments, see https://svelte.dev/docs/kit/adapter-auto for a list.
			// If your environment is not supported, or you settled on a specific environment, switch out the adapter.
			// See https://svelte.dev/docs/kit/adapters for more information about adapters.
			adapter: adapter({
				pages: 'build',
				assets: 'build',
				fallback: 'index.html',
				precompress: false
			}),

			paths: {
				// GitHub Pages serves the app under /<repository name>, set by CI in BASE_URL.
				// SvelteKit only accepts '' or a path starting with '/'.
				base: basePath(process.env.BASE_URL)
			}
			// The service worker in src/service-worker/ is registered automatically by SvelteKit.
		})
	],
	server: {
		fs: {
			allow: ['..']
		},
		headers: {
			'Cross-Origin-Embedder-Policy': 'require-corp',
			'Cross-Origin-Opener-Policy': 'same-origin'
		}
	},
	assetsInclude: ['**/*.wasm'],
	optimizeDeps: {
		exclude: ['comtrade_rust']
	},
	test: {
		expect: { requireAssertions: true },
		projects: [
			{
				extends: './vite.config.ts',
				test: {
					name: 'client',
					browser: {
						enabled: true,
						provider: playwright(),
						instances: [{ browser: 'chromium' }]
					},
					include: ['src/**/*.svelte.{test,spec}.{js,ts}'],
					exclude: ['src/lib/server/**'],
					setupFiles: ['./vitest-setup-client.ts']
				}
			},
			{
				extends: './vite.config.ts',
				test: {
					name: 'server',
					environment: 'node',
					include: ['src/**/*.{test,spec}.{js,ts}'],
					exclude: ['src/**/*.svelte.{test,spec}.{js,ts}']
				}
			}
		]
	}
});
