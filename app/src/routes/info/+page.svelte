<!--
// app/src/routes/info/+page.svelte
// This file contains the information page of the application.
// This file exists to display the analysis results of the COMTRADE file.
// RELEVANT FILES: app/src/routes/+page.svelte, app/src/lib/store.ts
-->
<script lang="ts">
	import { analysisResult } from '#lib/store.js';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';

	interface AnalogChannel {
		index: number;
		circuit_component_being_monitored: string;
		name: string;
		units: string;
		min_value: number;
		max_value: number;
		multiplier: number;
		offset_adder: number;
		phase: string;
		scaling_mode: string;
		primary_factor: number;
		secondary_factor: number;
		skew: number;
	}

	interface FileInfo {
		cfgFileName?: string;
		datFileName?: string;
		cffFileName?: string;
	}

	interface DigitalChannel {
		index: number;
		name: string;
		initial_value: number;
	}

	interface ComtradeInfo extends FileInfo {
		station: string;
		recording_device_id: string;
		start_time: string;
		trigger_time: string;
		data_format: string;
		frequency: number;
		analog_channels: AnalogChannel[];
		digital_channels: DigitalChannel[];
		warnings: string[];
		errors: string[];
		analysis_notes: string[];
	}

	let result: ComtradeInfo | null = null;

	import { resolve } from '$app/paths';

	onMount(() => {
		const unsubscribe = analysisResult.subscribe((value) => {
			if (value) {
				result = value as ComtradeInfo;
			} else {
				// If there's no result, redirect back to the upload page.
				goto(resolve('/'));
			}
		});

		return () => unsubscribe();
	});

	// Date formatter used across the UI.
	// We wrap formatting in a small helper to gracefully handle invalid or missing dates.
	const dateFormater = new Intl.DateTimeFormat('en-US', {
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit',
		fractionalSecondDigits: 3,
		timeZoneName: 'short'
	});

	// Safely format a date-like input.
	// - Accepts strings (ISO, numeric timestamps, etc.).
	// - Returns a human readable string or a friendly placeholder when parsing fails.
	const formatDate = (dateString: string | null | undefined) => {
		// Show a clean placeholder for empty values.
		if (!dateString) return '—';

		// Try to construct a Date from the input.
		const d = new Date(dateString);

		// If the Date is invalid, try to coerce numeric strings (unix ms) and retry.
		if (Number.isNaN(d.getTime())) {
			const asNum = Number(dateString);
			if (!Number.isNaN(asNum)) {
				const d2 = new Date(asNum);
				if (!Number.isNaN(d2.getTime())) {
					try {
						return dateFormater.format(d2);
					} catch {
						return 'Invalid date';
					}
				}
			}
			// Fallback when parsing fails.
			return 'Invalid date';
		}

		// Normal case: valid Date object.
		try {
			return dateFormater.format(d);
		} catch {
			return 'Invalid date';
		}
	};
</script>

<header class="mb-8">
	<h2 class="text-4xl font-bold tracking-tight">COMTRADE File Information</h2>
</header>
<div class="space-y-8">
	<section class="rounded-lg bg-[#181C21] p-6 print:bg-transparent">
		<h3 class="mb-4 text-xl font-semibold">File Information</h3>
		{#if result}
			<div class="mb-4 text-sm text-gray-400">
				{#if result.cffFileName}
					<p><span class="font-semibold text-gray-200">CFF File:</span> {result.cffFileName}</p>
				{:else}
					<p><span class="font-semibold text-gray-200">CFG File:</span> {result.cfgFileName}</p>
					<p><span class="font-semibold text-gray-200">DAT File:</span> {result.datFileName}</p>
				{/if}
			</div>
			<div class="grid grid-cols-1 gap-x-8 gap-y-4 md:grid-cols-[2fr_1fr]">
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">Station</p>
					<p>{result.station}</p>
				</div>
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">Recorder ID</p>
					<p>{result.recording_device_id}</p>
				</div>
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">Start Time</p>
					<p>{formatDate(result.start_time)}</p>
				</div>
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">File Type</p>
					<p>{result.data_format}</p>
				</div>
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">Trigger Time</p>
					<p>{formatDate(result.trigger_time)}</p>
				</div>
				<div class="flex justify-between border-b border-[#3b4754] pb-2">
					<p class="text-[#9dabb9]">Frequency</p>
					<p>{result.frequency} Hz</p>
				</div>
			</div>
		{:else}
			<p>No analysis result available. Please upload a file first.</p>
		{/if}
	</section>
	<section class="rounded-lg bg-[#181C21] p-6 print:bg-transparent">
		<h3 class="mb-4 text-xl font-semibold">Analysis Results</h3>
		{#if result}
			{#if result.errors && result.errors.length > 0}
				<div class="mb-4 rounded-md border border-red-500/50 bg-red-900/50 p-4 text-red-200">
					<h4 class="mb-2 font-bold">Errors</h4>
					<ul class="list-disc pl-5">
						{#each result.errors as error, i (i)}
							<li>{error}</li>
						{/each}
					</ul>
				</div>
			{/if}
			{#if result.warnings && result.warnings.length > 0}
				<div
					class="mb-4 rounded-md border border-yellow-500/50 bg-yellow-900/50 p-4 text-yellow-200"
				>
					<h4 class="mb-2 font-bold">Warnings</h4>
					<ul class="list-disc pl-5">
						{#each result.warnings as warning, i (i)}
							<li>{warning}</li>
						{/each}
					</ul>
				</div>
			{/if}
			{#if result.analysis_notes && result.analysis_notes.length > 0}
				<div class="mb-4 rounded-md border border-blue-500/50 bg-blue-900/50 p-4 text-blue-200">
					<h4 class="mb-2 font-bold">Analysis Notes</h4>
					<ul class="list-disc pl-5">
						{#each result.analysis_notes as note, i (i)}
							<li>{note}</li>
						{/each}
					</ul>
				</div>
			{/if}
			{#if (!result.errors || result.errors.length === 0) && (!result.warnings || result.warnings.length === 0) && (!result.analysis_notes || result.analysis_notes.length === 0)}
				<p class="text-gray-400">No issues or specific patterns detected.</p>
			{/if}
		{/if}
	</section>
	<section>
		<h3 class="mb-4 text-xl font-semibold">Analog Channels</h3>
		<div class="overflow-x-auto rounded-lg bg-[#181C21]">
			<table class="min-w-full text-sm">
				<thead class="bg-[#283039] text-left text-gray-200">
					<tr>
						<th class="p-3">Channel</th>
						<th class="p-3">Circuit</th>
						<th class="p-3">Name</th>
						<th class="p-3">Phase</th>
						<th class="p-3">Units</th>
						<th class="p-3">Scaling Mode</th>
						<th class="p-3">Primary Factor</th>
						<th class="p-3">Secondary Factor</th>
						<th class="p-3">Skew (μs)</th>
						<th class="p-3">Min</th>
						<th class="p-3">Max</th>
						<th class="p-3">Multiplier</th>
						<th class="p-3">Offset</th>
					</tr>
				</thead>
				<tbody>
					{#if result}
						{#each result.analog_channels as channel (channel.index)}
							<tr class="border-b border-[#3b4754]">
								<td class="p-3 font-medium text-white">{channel.index}</td>
								<td class="p-3 text-[#9dabb9]">{channel.circuit_component_being_monitored}</td>
								<td class="p-3 font-semibold text-[#9dabb9]">{channel.name}</td>
								<td class="p-3 text-[#9dabb9]">{channel.phase || '—'}</td>
								<td class="p-3 text-[#9dabb9]">{channel.units}</td>
								<td class="p-3 text-[#9dabb9]">
									<span
										class="inline-flex items-center rounded-md px-2 py-0.5 text-xs font-semibold {channel.scaling_mode ===
										'Primary'
											? 'bg-indigo-400/10 text-indigo-400 ring-1 ring-indigo-400/30 ring-inset'
											: 'bg-pink-400/10 text-pink-400 ring-1 ring-pink-400/30 ring-inset'}"
									>
										{channel.scaling_mode}
									</span>
								</td>
								<td class="p-3 text-[#9dabb9]">{channel.primary_factor}</td>
								<td class="p-3 text-[#9dabb9]">{channel.secondary_factor}</td>
								<td class="p-3 text-[#9dabb9]">{channel.skew}</td>
								<td class="p-3 text-[#9dabb9]">{channel.min_value}</td>
								<td class="p-3 text-[#9dabb9]">{channel.max_value}</td>
								<td class="p-3 text-[#9dabb9]">{channel.multiplier}</td>
								<td class="p-3 text-[#9dabb9]">{channel.offset_adder}</td>
							</tr>
						{/each}
					{/if}
				</tbody>
			</table>
		</div>
	</section>
	<section>
		<h3 class="mb-4 text-xl font-semibold">Digital Channels</h3>
		<div class="overflow-x-auto rounded-lg bg-[#181C21]">
			<table class="min-w-full text-sm">
				<thead class="bg-[#283039] text-left">
					<tr>
						<th class="w-1/3 p-3">Channel</th>
						<th class="w-1/3 p-3">Name</th>
						<th class="w-1/3 p-3">Initial Value</th>
					</tr>
				</thead>
				<tbody>
					{#if result}
						{#each result.digital_channels as channel (channel.index)}
							<tr class="border-b border-[#3b4754]">
								<td class="p-3 font-medium">{channel.index}</td>
								<td class="p-3 text-[#9dabb9]">{channel.name}</td>
								<td class="p-3 text-[#9dabb9]">{channel.initial_value}</td>
							</tr>
						{/each}
					{/if}
				</tbody>
			</table>
		</div>
	</section>
</div>
