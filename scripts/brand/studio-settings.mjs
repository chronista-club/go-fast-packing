export const studioFields = {
  grainStrength: {label:'粒子の強さ', min:0, max:0.4, step:0.01},
  grainScale: {label:'粒子の細かさ', min:60, max:400, step:5},
  roughness: {label:'マットさ', min:0.35, max:1, step:0.01},
  lightAzimuth: {label:'光の向き', min:-180, max:180, step:1},
  lightElevation: {label:'光の高さ', min:15, max:80, step:1},
  lightIntensity: {label:'主光の強さ', min:0.2, max:6, step:0.1},
  fillIntensity: {label:'補助光の強さ', min:0, max:3, step:0.1},
};

export function validateStudioSettings(value) {
  if (!value || value.version !== 1 || !['light','dark'].includes(value.theme)) throw new Error('未対応の質感設定です');
  if (typeof value.showWordmark !== 'boolean' || ![value.wordmark, value.tagline].every(text => typeof text === 'string' && text.length <= 100)) throw new Error('ロゴの表記が不正です');
  const keys = ['version','theme','wordmark','tagline','showWordmark',...Object.keys(studioFields)].sort();
  if (Object.keys(value).sort().join() !== keys.join()) throw new Error('質感設定の項目が不正です');
  for (const [key, field] of Object.entries(studioFields)) {
    if (!Number.isFinite(value[key]) || value[key] < field.min || value[key] > field.max) throw new Error(field.label + ': 範囲外の値です');
  }
  return {...value};
}

export function getStudioSettings(svg) {
  return validateStudioSettings(readModel(svg).render3d);
}

export function setStudioSettings(svg, settings) {
  const model = readModel(svg);
  model.render3d = validateStudioSettings(settings);
  const metadata = JSON.stringify(model).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  return updateLogo('<svg><metadata id="gfp-logo-model">' + metadata + '</metadata></svg>');
}
import {readModel, updateLogo} from './logo-model.mjs';
