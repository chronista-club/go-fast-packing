import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';

const source = readFileSync(new URL('../../assets/brand/source.svg', import.meta.url), 'utf8');
const api = await import('./logo-model.mjs').catch(error => {
  if (error.code === 'ERR_MODULE_NOT_FOUND' || error.code === 'MODULE_NOT_FOUND') return {};
  throw error;
});
const points = (svg, id) => svg.match(new RegExp(`<polygon id="${id}" points="([^"]+)"`))?.[1];
const vertices = (svg, id) => points(svg, id).split(' ').map(pair => pair.split(',').map(Number));

describe('editable GFP SVG', () => {
  test('exports can reopen the same parameters without a separate JSON file', () => {
    expect(typeof api.updateLogo).toBe('function');
    const edited = api.updateLogo(source, {topThickness: 42, openingGap: 28, topColor: '#d0e0b0'});
    const model = api.readModel(edited);
    expect(model.parameters.topThickness.value).toBe(42);
    expect(model.parameters.openingGap.value).toBe(28);
    expect(model.parameters.topColor.value).toBe('#d0e0b0');
    expect(api.updateLogo(edited, {})).toBe(edited);
  });

  test('thickness changes the cap edges while preserving the top and left silhouettes', () => {
    expect(typeof api.updateLogo).toBe('function');
    const thin = api.updateLogo(source, {topThickness: 0});
    const thick = api.updateLogo(source, {topThickness: 100});
    expect(points(thin, 'gfp-top')).toBe(points(thick, 'gfp-top'));
    expect(points(thin, 'gfp-left')).toBe(points(thick, 'gfp-left'));
    expect(points(thin, 'gfp-top-right-edge')).not.toBe(points(thick, 'gfp-top-right-edge'));
    expect(thin).toContain('id="gfp-top-right-edge"');
    const [start, end, endDown, startDown] = vertices(thin, 'gfp-top-right-edge');
    expect(startDown).toEqual(start);
    expect(endDown).toEqual(end);
  });

  test('the G opening stays open at both parameter extremes', () => {
    expect(typeof api.updateLogo).toBe('function');
    for (const topThickness of [0, 100]) for (const openingGap of [4, 56]) {
      const svg = api.updateLogo(source, {topThickness, openingGap});
      const polygon = vertices(svg, 'gfp-lower');
      const [tipX, tipY] = polygon[2];
      const [, , right, front] = vertices(svg, 'gfp-top');
      const capY = front[1] + (right[1] - front[1]) * (tipX - front[0]) / (right[0] - front[0]) + topThickness;
      expect(tipY - capY).toBeCloseTo(openingGap, 1);
      expect(tipY).toBeLessThan(polygon[1][1]);
    }
  });

  test('every face keeps exact 60/120 degree corners while thickness and gap change', () => {
    for (const topThickness of [0, 42, 68, 100]) for (const openingGap of [4, 12, 28, 56]) {
      const svg = api.updateLogo(source, {topThickness, openingGap});
      const transform = svg.match(/<g id="gfp-symbol" transform="matrix\(([^)]+)\)"/);
      const [a, b, c, d, e, f] = transform ? transform[1].split(/\s+/).map(Number) : [1, 0, 0, 1, 0, 0];
      for (const match of svg.matchAll(/<polygon id="([^"]+)"/g)) {
        const polygon = vertices(svg, match[1]).map(([x, y]) => [a*x + c*y + e, b*x + d*y + f]);
        const edges = polygon.map((p, i) => {
          const next = polygon[(i + 1) % polygon.length];
          return [next[0] - p[0], next[1] - p[1]];
        });
        for (const edge of edges) {
          if (Math.hypot(...edge) < 1e-9) continue;
          const direction = (Math.atan2(edge[1], edge[0]) * 180 / Math.PI + 180) % 180;
          expect(Math.min(...[30, 90, 150].map(target => Math.abs(direction - target)))).toBeLessThan(1e-7);
        }
        if (edges.some(edge => Math.hypot(...edge) < 1e-9)) continue;
        for (let i = 0; i < edges.length; i++) {
          const incoming = edges[(i + edges.length - 1) % edges.length];
          const outgoing = edges[i];
          const cosine = -(incoming[0]*outgoing[0] + incoming[1]*outgoing[1]) / Math.hypot(...incoming) / Math.hypot(...outgoing);
          const angle = Math.acos(Math.max(-1, Math.min(1, cosine))) * 180 / Math.PI;
          expect(Math.min(Math.abs(angle - 60), Math.abs(angle - 120))).toBeLessThan(1e-7);
        }
      }
    }
  });

  test('invalid edits and unrelated SVGs are rejected rather than silently saved', () => {
    expect(typeof api.updateLogo).toBe('function');
    for (const patch of [{topThickness: -1}, {openingGap: 999}, {topColor: 'url(https://example.com)'}, {missing: 5}]) {
      expect(() => api.updateLogo(source, patch)).toThrow();
    }
    expect(() => api.updateLogo('<svg/>', {})).toThrow();
    expect(() => api.updateLogo(source.replace(/"version":\d+/, '"version":999'), {})).toThrow();
  });
});
