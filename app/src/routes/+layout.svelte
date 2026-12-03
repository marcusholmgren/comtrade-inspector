<script lang="ts">
	// app/src/routes/+layout.svelte
	// Defines the main layout structure, sidebar integration, and favicon links.
	// This file exists to establish a consistent shell across all routes.
	// RELEVANT FILES: app/src/routes/+layout.ts, app/src/app.html, app/src/service-worker/index.ts

	import '../app.css';
	import Sidebar from '#lib/components/Sidebar.svelte';
	import { asset } from '$app/paths';

	let { children } = $props();

	let isSidebarOpen = $state(false);

	function toggleSidebar() {
		isSidebarOpen = !isSidebarOpen;
	}

	import { onMount } from 'svelte';
	onMount(() => {
		// Log app build info on load.
		// The service worker (src/service-worker/) is registered by SvelteKit itself.
		console.log(`comtrade-inspector v${__APP_VERSION__} (${__GIT_HASH__})`);
	});
</script>

<!-- app/src/routes/+layout.svelte -->
<!-- The root layout component of the SvelteKit application, providing the sidebar and main layout. -->
<!-- This file exists to define global styles, initialize common resources, log build details, and register the PWA service worker. -->
<!-- RELEVANT FILES: app/src/routes/+layout.ts, app/src/app.html, app/vite.config.ts -->

<svelte:head>
	<link rel="icon" type="image/svg+xml" href={asset('favicon.svg')} />

	<link rel="alternate icon" href={asset('favicon.svg')} />
	<style>
		:root {
			--primary-color: #1173d4;
		}
	</style>
</svelte:head>

<div class="flex min-h-screen">
	<Sidebar {isSidebarOpen} {toggleSidebar} />

	<main class="flex-1 p-8">
		<button
			class="fixed top-4 left-4 z-20 md:hidden"
			onclick={toggleSidebar}
			aria-label="Toggle sidebar"
		>
			<span class="material-symbols-outlined text-3xl">menu</span>
		</button>
		{@render children?.()}
	</main>
</div>
