// app/src/app.d.ts
// Declares global type definitions for the app.
// This file exists to enable TypeScript support for the build-time globals defined in vite.config.ts.
// RELEVANT FILES: app/vite.config.ts, app/src/routes/+layout.svelte

// See https://svelte.dev/docs/kit/types#app.d.ts
// for information about these interfaces
declare global {
	const __APP_VERSION__: string;
	const __GIT_HASH__: string;

	namespace App {
		// interface Error {}
		// interface Locals {}
		// interface PageData {}
		// interface PageState {}
		// interface Platform {}
	}
}

export {};
