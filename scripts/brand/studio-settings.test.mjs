import {test, expect} from 'bun:test';
import {readFileSync} from 'node:fs';
const source = readFileSync(new URL('../../assets/brand/source.svg', import.meta.url), 'utf8');
const settings = JSON.parse(source.match(/<metadata[^>]*>([\s\S]*?)<\/metadata>/)[1]).render3d;
const api = await import('./studio-settings.mjs').catch(error => {
  if (error.code === 'ERR_MODULE_NOT_FOUND' || error.code === 'MODULE_NOT_FOUND') return {};
  throw error;
});
test('material and light settings round trip; invalid saves cannot replace them', () => {
  expect(typeof api.validateStudioSettings).toBe('function');
  const edited = {...settings, grainStrength:0.08, lightAzimuth:45};
  expect(api.validateStudioSettings(JSON.parse(JSON.stringify(edited)))).toEqual(edited);
  for (const edit of [{grainStrength:-1}, {grainScale:Infinity}, {roughness:2}, {theme:'unknown'}, {version:99}, {extra:1}]) {
    expect(() => api.validateStudioSettings({...settings, ...edit})).toThrow();
  }
});

test('a single SVG carries geometry, palette, lighting, grain and the wordmark', () => {
  expect(typeof api.setStudioSettings).toBe('function');
  const svg = readFileSync(new URL('../../assets/brand/source.svg', import.meta.url), 'utf8');
  const edited = {...settings, wordmark:'Go Fast Packing', tagline:'GFPと形を作る。', showWordmark:true, grainStrength:0.08};
  const saved = api.setStudioSettings(svg, edited);
  expect(api.getStudioSettings(saved)).toEqual(edited);
  expect(saved).toContain('fill="#ffd877"');
  expect(api.setStudioSettings(saved, edited)).toBe(saved);
});
