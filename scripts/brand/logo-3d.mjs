import { readModel, updateLogo } from './logo-model.mjs';

// q=(x-z)/2、v=(x+z)/2-y。等角投影を逆算し、3面を各平面に戻す。
export function createLogo3D(source) {
  const model = readModel(source);
  const svg = updateLogo(source);
  const points = name => svg.match(new RegExp('<polygon id="gfp-' + name + '" points="([^"]+)"'))[1].split(' ').map(pair => pair.split(',').map(Number));
  const top = points('top').map(([q, v]) => [v + q, 0, v - q]);
  const leftZ = top[0][2];
  const left = points('left').map(([q, v]) => [leftZ + 2*q, leftZ + q - v, leftZ]);
  const lowerX = left[1][0];
  const lower = points('lower').map(([q, v]) => [lowerX, lowerX - q - v, lowerX - 2*q]);
  // 天板以外は薄い板。正面の輪郭を保ち、背面方向にのみ厚みを足す。
  const panelThickness = 6;
  return {parts: [
    {name:'top', front:top, normal:[0,1,0], extrusion:[0,-model.parameters.topThickness.value,0], color:model.parameters.topColor.value},
    {name:'left', front:left, normal:[0,0,1], extrusion:[0,0,-panelThickness], color:model.parameters.leftColor.value},
    {name:'lower', front:lower, normal:[1,0,0], extrusion:[-panelThickness,0,0], color:model.parameters.lowerColor.value},
  ]};
}
