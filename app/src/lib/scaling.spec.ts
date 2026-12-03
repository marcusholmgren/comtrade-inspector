// app/src/lib/scaling.spec.ts
// Unit tests for the plotting helpers in scaling.ts.
// This file exists to check the scaling rules match the comtrade library, and that gaps stay gaps.
// RELEVANT FILES: app/src/lib/scaling.ts, comtrade_rust/src/lib.rs

import { describe, expect, it } from 'vitest';
import { plotValues, scaleFactor, skewTimestamps } from './scaling';

describe('scaleFactor', () => {
	const ct = { primary_factor: 1000, secondary_factor: 5 };

	it('keeps values that are already in the chosen scale', () => {
		expect(scaleFactor({ ...ct, scaling_mode: 'Primary' }, 'primary')).toBe(1);
		expect(scaleFactor({ ...ct, scaling_mode: 'Secondary' }, 'secondary')).toBe(1);
		expect(scaleFactor({ ...ct, scaling_mode: 'Primary' }, 'standard')).toBe(1);
	});

	it('converts between primary and secondary', () => {
		expect(scaleFactor({ ...ct, scaling_mode: 'Secondary' }, 'primary')).toBe(200);
		expect(scaleFactor({ ...ct, scaling_mode: 'Primary' }, 'secondary')).toBe(0.005);
	});

	it('does not divide by zero', () => {
		const zero = { primary_factor: 0, secondary_factor: 0 };
		expect(scaleFactor({ ...zero, scaling_mode: 'Secondary' }, 'primary')).toBe(1);
		expect(scaleFactor({ ...zero, scaling_mode: 'Primary' }, 'secondary')).toBe(1);
	});
});

describe('plotValues', () => {
	it('scales values and turns missing samples (NaN) into gaps (null)', () => {
		expect(plotValues(new Float64Array([1, NaN, 3]), 2)).toEqual([2, null, 6]);
	});
});

describe('skewTimestamps', () => {
	it('shifts times by the skew in microseconds', () => {
		const shifted = skewTimestamps(new Float64Array([0, 0.001]), 250);
		expect(shifted[0]).toBeCloseTo(0.00025, 12);
		expect(shifted[1]).toBeCloseTo(0.00125, 12);
	});
});
