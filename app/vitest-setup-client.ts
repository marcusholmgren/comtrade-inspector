// app/vitest-setup-client.ts
// Setup for the browser (client) tests: loads the type definitions for Vitest's browser matchers.
// This file exists so `expect.element(...)` assertions are typed in *.svelte.spec.ts files.
// RELEVANT FILES: app/vite.config.ts, app/src/lib/components/Upload.svelte.spec.ts

/// <reference types="@vitest/browser/matchers" />
/// <reference types="@vitest/browser-playwright" />
