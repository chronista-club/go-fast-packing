import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { updateLogo } from './logo-model.mjs';

const source = readFileSync(new URL('../../assets/brand/source.svg', import.meta.url), 'utf8');
const api = await import('./logo-3d.mjs').catch(error => {
  if (error.code === 'ERR_MODULE_NOT_FOUND' || error.code === 'MODULE_NOT_FOUND') return {};
  throw error;
});
const svgPoints = (svg, name) => svg.match(new RegExp(`<polygon id="gfp-${name}" points="([^"]+)"`))[1].split(' ').map(pair => pair.split(',').map(Number));

test('the three-dimensional faces project exactly onto the canonical SVG silhouette', () => {
  expect(typeof api.createLogo3D).toBe('function');
  for (const patch of [{}, {topThickness: 100, openingGap: 56}]) {
    const svg = updateLogo(source, patch);
    const {parts} = api.createLogo3D(svg);
    expect(parts.map(part => part.name)).toEqual(['top', 'left', 'lower']);
    for (const part of parts) {
      const expected = svgPoints(svg, part.name);
      expect(part.front.length).toBe(expected.length);
      part.front.forEach(([x, y, z], i) => {
        expect((x - z) / 2).toBeCloseTo(expected[i][0], 8);
        expect((x + z) / 2 - y).toBeCloseTo(expected[i][1], 8);
      });
    }
    expect(parts[0].front.every(p => p[1] === 0)).toBe(true);
    expect(new Set(parts[1].front.map(p => p[1])).size).toBe(2);
    expect(new Set(parts[2].front.map(p => p[2])).size).toBeGreaterThan(2);
  }
});

test('3D thickness and palette are derived from the edited SVG', () => {
  expect(typeof api.createLogo3D).toBe('function');
  const {parts} = api.createLogo3D(updateLogo(source, {topThickness: 42, lowerColor: '#ffd877'}));
  expect(parts[0].extrusion).toEqual([0, -42, 0]);
  expect(parts[2].color).toBe('#ffd877');
  for (const part of parts) {
    expect(part.front.flat().every(Number.isFinite)).toBe(true);
    expect(part.normal.reduce((sum, n, i) => sum + n * part.extrusion[i], 0)).toBeLessThan(0);
  }
});
