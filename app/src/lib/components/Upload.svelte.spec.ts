// app/src/lib/components/Upload.svelte.spec.ts
// Browser tests for the Upload component, using a fake parser instead of the WASM module.
// This file exists to check file selection, the CFG/DAT name warning, and error handling.
// RELEVANT FILES: app/src/lib/components/Upload.svelte, app/src/routes/+page.svelte, app/vite.config.ts

import { page } from 'vitest/browser';
import { describe, expect, it, vi } from 'vitest';
import { render } from 'vitest-browser-svelte';
import Upload from './Upload.svelte';

/** Selects files in the hidden file input, like the file picker does. */
function selectFiles(...names: string[]) {
	const input = document.querySelector<HTMLInputElement>('#file-input')!;
	const transfer = new DataTransfer();
	for (const name of names) transfer.items.add(new File(['data'], name));
	input.files = transfer.files;
	input.dispatchEvent(new Event('change', { bubbles: true }));
}

describe('Upload', () => {
	it('parses a CFG/DAT pair and passes the result and file names on', async () => {
		const parse = vi.fn(() => ({ station: 'TEST' }));
		const onanalyse = vi.fn();
		render(Upload, { parse_comtrade: parse, onanalyse });

		selectFiles('fault.cfg', 'fault.dat');
		await page.getByRole('button', { name: 'Analyse' }).click();

		await expect.poll(() => onanalyse.mock.calls.length).toBe(1);
		expect(parse).toHaveBeenCalledWith(
			expect.any(Uint8Array),
			expect.any(Uint8Array),
			null,
			'utf-8'
		);
		expect(onanalyse).toHaveBeenCalledWith({
			data: { station: 'TEST' },
			cfgFileName: 'fault.cfg',
			datFileName: 'fault.dat'
		});
	});

	it('warns when the CFG and DAT names differ', async () => {
		render(Upload, { parse_comtrade: vi.fn(), onanalyse: vi.fn() });

		selectFiles('fault_01.cfg', 'fault_02.dat');
		await expect.element(page.getByRole('alert')).toMatchTextContent(/different names/);
	});

	it('does not warn when only the case of the names differs', async () => {
		render(Upload, { parse_comtrade: vi.fn(), onanalyse: vi.fn() });

		selectFiles('Fault.CFG', 'fault.dat');
		await expect.element(page.getByRole('button', { name: 'Analyse' })).toBeVisible();
		await expect.element(page.getByRole('alert')).not.toBeInTheDocument();
	});

	it('shows the parser error and does not pass on a result', async () => {
		const parse = vi.fn(() => {
			throw new Error('Parse error: bad file');
		});
		const onanalyse = vi.fn();
		render(Upload, { parse_comtrade: parse, onanalyse });

		selectFiles('sample.cff');
		await page.getByRole('button', { name: 'Analyse' }).click();

		await expect.element(page.getByText('Error: Parse error: bad file')).toBeVisible();
		await expect.element(page.getByRole('button', { name: 'Analyse' })).toBeEnabled();
		expect(onanalyse).not.toHaveBeenCalled();
	});
});
