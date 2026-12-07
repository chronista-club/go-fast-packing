/** Geometry, parameter values and limits live in assets/brand/source.svg.
 * Grid diagonals have dx = ±dy; scaling x by √3 gives exact 60°/120° corners.
 */
const parameterNames = ['topThickness', 'openingGap', 'topColor', 'leftColor', 'lowerColor'];
const xml = text => String(text).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const number = value => String(Math.round(value * 100) / 100);

function validateValue(field, value) {
  if (field.type === 'number') {
    if (!Number.isFinite(value) || value < field.min || value > field.max) throw new Error(`${field.label}: 範囲外の値です`);
  } else if (field.type !== 'color' || typeof value !== 'string' || !/^#[0-9a-f]{6}$/i.test(value)) {
    throw new Error(`${field.label}: 色は #RRGGBB で指定してください`);
  }
}

export function readModel(svg) {
  const raw = svg.match(/<metadata\b[^>]*\bid="gfp-logo-model"[^>]*>([\s\S]*?)<\/metadata>/)?.[1];
  if (!raw) throw new Error('GFPロゴの編集情報がないSVGです');
  const model = JSON.parse(raw.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&'));
  if (model.version !== 2) throw new Error('未対応のロゴ形式です');
  if (Object.keys(model.parameters ?? {}).sort().join() !== [...parameterNames].sort().join()) throw new Error('ロゴのパラメータが不正です');
  for (const [key, field] of Object.entries(model.parameters)) {
    if (typeof field.label !== 'string') throw new Error('パラメータの名前が不正です');
    const expectedType = key.endsWith('Color') ? 'color' : 'number';
    if (field.type !== expectedType) throw new Error('パラメータの型が不正です');
    if (field.type === 'number' && (![field.min, field.max, field.step].every(Number.isFinite) || field.min > field.max || field.step <= 0)) throw new Error('パラメータの範囲が不正です');
    validateValue(field, field.value);
  }
  if (model.geometry?.coordinateSystem !== 'isometric' || !Array.isArray(model.geometry.origin) || model.geometry.origin.length !== 2 || !model.geometry.origin.every(v => Number.isFinite(v) && v >= 0 && v <= 1280)) throw new Error('等角グリッドの原点が不正です');
  for (const [key, count] of [['top', 4], ['left', 4], ['lower', 7]]) {
    const points = model.geometry?.[key];
    if (!Array.isArray(points) || points.length !== count || !points.every(p => Array.isArray(p) && p.length === 2 && p.every(v => Number.isFinite(v) && v >= -1280 && v <= 1280))) throw new Error('ロゴの形状が不正です');
    for (let i = 0; i < points.length; i++) {
      const next = points[(i + 1) % points.length];
      const dx = next[0] - points[i][0]; const dy = next[1] - points[i][1];
      if (Math.abs(dx) > 1e-8 && Math.abs(Math.abs(dx) - Math.abs(dy)) > 1e-8) throw new Error('辺が60°・120°の等角グリッドに揃っていません');
    }
  }
  return model;
}

function shade(hex, factor) {
  return '#' + hex.slice(1).match(/../g).map(value => Math.round(parseInt(value, 16) * factor).toString(16).padStart(2, '0')).join('');
}

export function updateLogo(svg, patch = {}) {
  const model = readModel(svg);
  for (const [key, value] of Object.entries(patch)) {
    if (!Object.hasOwn(model.parameters, key)) throw new Error(`未知のパラメータ: ${key}`);
    validateValue(model.parameters[key], value);
    model.parameters[key].value = value;
  }
  const values = Object.fromEntries(Object.entries(model.parameters).map(([key, field]) => [key, field.value]));
  const {top, left} = model.geometry;
  const lower = model.geometry.lower.map(point => [...point]);
  const front = top[3]; const right = top[2];
  const capY = front[1] + (right[1] - front[1]) * (lower[2][0] - front[0]) / (right[0] - front[0]);
  const tipY = capY + values.topThickness + values.openingGap;
  if (!Number.isFinite(tipY) || tipY >= lower[1][1]) throw new Error('開口部を保てない形状です');
  lower[3][1] += tipY - lower[2][1];
  lower[2][1] = tipY;
  const down = point => [point[0], point[1] + values.topThickness];
  const polygon = (id, points, fill) => `    <polygon id="${id}" points="${points.map(p => p.map(number).join(',')).join(' ')}" fill="${fill}"/>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 1280" role="img" aria-labelledby="gfp-title gfp-description">
  <title id="gfp-title">GFP — 形を作る</title>
  <desc id="gfp-description">60°・120°で面を揃え、上面だけに厚みを持たせた、3つの面による開いたG。</desc>
  <metadata id="gfp-logo-model">
${xml(JSON.stringify(model))}
  </metadata>
  <g id="gfp-symbol" transform="matrix(${Math.sqrt(3)} 0 0 1 ${model.geometry.origin.join(' ')})">
${polygon('gfp-lower', lower, values.lowerColor)}
${polygon('gfp-top-left-edge', [left[1], front, down(front), down(left[1])], shade(values.topColor, 0.77))}
${polygon('gfp-top-right-edge', [front, right, down(right), down(front)], shade(values.topColor, 0.85))}
${polygon('gfp-left', left, values.leftColor)}
${polygon('gfp-top', top, values.topColor)}
  </g>
</svg>
`;
}
