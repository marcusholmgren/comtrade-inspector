<!--
// app/src/routes/waveform/+page.svelte
// This file contains the waveform page of the application.
// This file exists to display the waveform plots of the analog channels.
// RELEVANT FILES: app/src/lib/components/AnalogWaveform.svelte, app/src/lib/store.ts, app/src/lib/scaling.ts
-->
<script lang="ts">
	import { analysisResult } from '#lib/store.js';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import AnalogWaveform from '#lib/components/AnalogWaveform.svelte';
	import Switch from '#lib/components/Switch.svelte';
	import { plotValues, scaleFactor, skewTimestamps, type PlottingScale } from '#lib/scaling.js';

	interface Channel {
		index: number;
		name: string;
		units: string;
		// Raw channel values. NaN marks a missing sample.
		values: Float64Array;
		scaling_mode: string;
		skew: number;
		primary_factor: number;
		secondary_factor: number;
		circuit_component_being_monitored: string;
	}

	interface Result {
		analog_channels: Channel[];
		digital_channels: { index: number }[];
		// Absolute sample times, as Unix seconds (recorder clock, read as UTC).
		timestamps: Float64Array;
		// Absolute trigger time, as Unix seconds.
		trigger_timestamp: number;
	}

	// `$state.raw`: the result is only ever replaced as a whole, so Svelte
	// does not need to wrap every channel in a reactive proxy.
	let result = $state.raw<Result | null>(null);

	// Channels are identified by their *position* in `analog_channels`, not by
	// `channel.index`. A malformed file can repeat an index, and duplicate keys
	// crash Svelte's {#each} blocks.
	let selectedChannels = $state<number[]>([]);
	let combineChannels = $state(false);
	let applySkew = $state(false);
	let plottingScale = $state<PlottingScale>('standard');

	/** Scaled values of one channel, with gaps (null) for missing samples. */
	const channelValues = (channel: Channel) =>
		plotValues(channel.values, scaleFactor(channel, plottingScale));

	const colors = [
		'#e6194b',
		'#3cb44b',
		'#ffe119',
		'#4363d8',
		'#f58231',
		'#911eb4',
		'#46f0f0',
		'#f032e6',
		'#bcf60c',
		'#fabebe',
		'#008080',
		'#e6beff',
		'#9a6324',
		'#fffac8',
		'#800000',
		'#aaffc3',
		'#808000',
		'#ffd8b1',
		'#000075',
		'#808080'
	];

	const combinedSeries = $derived(
		result && combineChannels
			? selectedChannels.map((position) => {
					const channel = result!.analog_channels[position];
					return {
						name: channel.name,
						values: channelValues(channel),
						color: colors[position % colors.length]
					};
				})
			: []
	);

	const shouldGroup = $derived(
		result && (result.analog_channels?.length ?? 0) + (result.digital_channels?.length ?? 0) > 5
	);

	// Channel positions grouped by unit.
	const groupedChannels = $derived.by(() => {
		if (!result || !result.analog_channels) return {};
		const groups: Record<string, number[]> = {};
		result.analog_channels.forEach((channel, position) => {
			const unit = channel.units ? channel.units.trim() || 'No Unit' : 'No Unit';
			if (!groups[unit]) {
				groups[unit] = [];
			}
			groups[unit].push(position);
		});
		return groups;
	});

	onMount(() => {
		const unsubscribe = analysisResult.subscribe((value) => {
			if (value) {
				result = value as Result;
			} else {
				goto(resolve('/'));
			}
		});

		return () => unsubscribe();
	});

	function toggleChannel(position: number) {
		if (selectedChannels.includes(position)) {
			selectedChannels = selectedChannels.filter((p) => p !== position);
		} else {
			selectedChannels = [...selectedChannels, position];
		}
	}

	function toggleGroup(unit: string, isChecked: boolean) {
		const positions = groupedChannels[unit];
		if (!positions) return;

		if (isChecked) {
			const toAdd = positions.filter((p) => !selectedChannels.includes(p));
			selectedChannels = [...selectedChannels, ...toAdd];
		} else {
			selectedChannels = selectedChannels.filter((p) => !positions.includes(p));
		}
	}

	function isGroupSelected(unit: string) {
		const positions = groupedChannels[unit];
		if (!positions || positions.length === 0) return false;
		return positions.every((p) => selectedChannels.includes(p));
	}

	function isGroupIndeterminate(unit: string) {
		const positions = groupedChannels[unit];
		if (!positions || positions.length === 0) return false;
		const selectedCount = positions.filter((p) => selectedChannels.includes(p)).length;
		return selectedCount > 0 && selectedCount < positions.length;
	}
</script>

<svelte:head>
	<title>Analog Waveforms</title>
</svelte:head>

<div class="p-8">
	<h2 class="text-4xl font-bold tracking-tight">Analog Waveforms</h2>

	{#if result}
		<div class="my-8">
			<h3 class="text-xl font-semibold">Select Channels</h3>

			{#if shouldGroup}
				{#each Object.entries(groupedChannels) as [unit, positions] (unit)}
					<div class="mt-6">
						<div class="flex items-center space-x-2">
							<input
								type="checkbox"
								checked={isGroupSelected(unit)}
								indeterminate={isGroupIndeterminate(unit)}
								onchange={(e) => toggleGroup(unit, e.currentTarget.checked)}
								class="h-5 w-5 rounded border-gray-300 text-blue-600 focus:ring-blue-500"
							/>
							<h4 class="text-lg font-bold">{unit}</h4>
						</div>
						<div class="mt-2 ml-4 grid grid-cols-2 gap-4 md:grid-cols-4 lg:grid-cols-6">
							{#each positions as position (position)}
								<label class="flex items-center space-x-2">
									<input
										type="checkbox"
										checked={selectedChannels.includes(position)}
										onchange={() => toggleChannel(position)}
									/>
									<span>{result.analog_channels[position].name}</span>
								</label>
							{/each}
						</div>
					</div>
				{/each}
			{:else}
				<div class="mt-4 grid grid-cols-2 gap-4 md:grid-cols-4 lg:grid-cols-6">
					{#each result.analog_channels as channel, position (position)}
						<label class="flex items-center space-x-2">
							<input
								type="checkbox"
								checked={selectedChannels.includes(position)}
								onchange={() => toggleChannel(position)}
							/>
							<span>{channel.name}</span>
						</label>
					{/each}
				</div>
			{/if}

			<div
				class="mt-6 flex flex-wrap gap-x-8 gap-y-4 rounded-lg border border-gray-700/50 bg-gray-800/40 p-4"
			>
				<div>
					<label for="scale-select" class="block text-sm font-semibold text-gray-300"
						>Plotting Scale</label
					>
					<select
						id="scale-select"
						bind:value={plottingScale}
						class="mt-1 block rounded-md border-gray-600 bg-gray-700 text-sm text-white shadow-sm focus:border-blue-500 focus:ring-blue-500"
					>
						<option value="standard">Standard (Configured)</option>
						<option value="primary">Primary Scaling</option>
						<option value="secondary">Secondary Scaling</option>
					</select>
				</div>
				<div class="flex items-end">
					<Switch bind:checked={combineChannels} label="Combine channels in one plot" />
				</div>
				{#if !combineChannels}
					<div class="flex items-end">
						<Switch bind:checked={applySkew} label="Apply Channel Skew Offset" />
					</div>
				{/if}
			</div>
		</div>

		<div class="space-y-8">
			{#if combineChannels && selectedChannels.length > 0}
				<div class="mt-4 rounded-lg bg-gray-800 p-4">
					<AnalogWaveform
						timestamps={result.timestamps}
						series={combinedSeries}
						title="Combined Analog Waveforms"
						trigger_timestamp={result.trigger_timestamp}
					/>
				</div>
			{:else}
				{#each selectedChannels as position (position)}
					{@const channel = result.analog_channels[position]}
					{#if channel}
						<div>
							<h3 class="text-lg font-semibold">{channel.name}</h3>
							<p class="text-sm text-gray-400">
								{channel.circuit_component_being_monitored} - {channel.units}
								{#if channel.scaling_mode}
									({channel.scaling_mode} scaled, Skew: {channel.skew} μs)
								{/if}
							</p>
							<div class="mt-4 rounded-lg bg-gray-800 p-4">
								<AnalogWaveform
									timestamps={applySkew
										? skewTimestamps(result.timestamps, channel.skew)
										: result.timestamps}
									series={[
										{
											name: channel.name,
											values: channelValues(channel),
											color: colors[position % colors.length]
										}
									]}
									title={channel.name}
									trigger_timestamp={result.trigger_timestamp}
								/>
							</div>
						</div>
					{/if}
				{/each}
			{/if}
		</div>
	{:else}
		<p>Loading analysis results...</p>
	{/if}
</div>
