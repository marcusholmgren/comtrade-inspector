// app/src/lib/scaling.ts
// Turns raw channel data from the WASM module into values and times ready to plot.
// This file exists so scaling and skew are computed only for plotted channels, instead of for every channel in Rust.
// RELEVANT FILES: app/src/routes/waveform/+page.svelte, app/src/lib/components/AnalogWaveform.svelte, comtrade_rust/src/lib.rs

export type PlottingScale = 'standard' | 'primary' | 'secondary';

/** The scaling fields of an analog channel, as sent by the WASM module. */
export interface ScalingInfo {
	scaling_mode: string; // "Primary" or "Secondary": how the values in the file are scaled.
	primary_factor: number;
	secondary_factor: number;
}

/**
 * The factor that converts a channel's values to the chosen scale.
 * Same rule as the comtrade library's `primary_value` / `secondary_value`:
 * convert with primary / secondary (or the inverse), unless a factor is 0.
 */
export function scaleFactor(channel: ScalingInfo, scale: PlottingScale): number {
	const { scaling_mode, primary_factor: p, secondary_factor: s } = channel;
	if (scale === 'primary' && scaling_mode === 'Secondary') return s === 0 ? 1 : p / s;
	if (scale === 'secondary' && scaling_mode === 'Primary') return p === 0 ? 1 : s / p;
	return 1; // Standard scale, or the values are already in the chosen scale.
}

/**
 * Values ready for uPlot: scaled, with missing samples (NaN) as null.
 * uPlot draws null as a gap, so the engineer sees where data is missing.
 */
export function plotValues(values: Float64Array, factor: number): (number | null)[] {
	return Array.from(values, (v) => (Number.isNaN(v) ? null : v * factor));
}

/** Sample times shifted by the channel's skew (given in microseconds). */
export function skewTimestamps(timestamps: Float64Array, skewMicroseconds: number): Float64Array {
	const offset = skewMicroseconds * 1e-6;
	return timestamps.map((t) => t + offset);
}
