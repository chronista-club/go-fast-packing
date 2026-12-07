uniform float uGrainStrength;
uniform float uGrainScale;
varying vec3 vGrainPosition;

float pigmentHash(vec3 p) {
  p = fract(p * 0.1031);
  p += dot(p, p.yzx + 33.33);
  return fract((p.x + p.y) * p.z);
}

float pigmentNoise(vec3 p) {
  vec3 cell = floor(p);
  vec3 f = fract(p);
  f = f*f*(3.0-2.0*f);
  return mix(
    mix(mix(pigmentHash(cell), pigmentHash(cell+vec3(1,0,0)), f.x),
        mix(pigmentHash(cell+vec3(0,1,0)), pigmentHash(cell+vec3(1,1,0)), f.x), f.y),
    mix(mix(pigmentHash(cell+vec3(0,0,1)), pigmentHash(cell+vec3(1,0,1)), f.x),
        mix(pigmentHash(cell+vec3(0,1,1)), pigmentHash(cell+vec3(1,1,1)), f.x), f.y), f.z);
}

// 物体座標に固定した顔料。画面座標や時刻は使わない。
float pigmentGrain(vec3 p) {
  vec3 q = p * uGrainScale;
  float footprint = max(length(dFdx(q)), length(dFdy(q)));
  float coarse = pigmentNoise(q);
  float fine = pigmentNoise(q*2.07+vec3(8.1,3.7,1.9));
  float resolved = mix(0.5, fine, 1.0-smoothstep(0.7,2.3,footprint*2.07));
  return mix(0.5, coarse*0.7 + resolved*0.3, 1.0-smoothstep(0.9,3.0,footprint));
}

vec3 pigmentBump(vec3 viewPosition, vec3 surfaceNormal, float height) {
  vec3 sx = dFdx(viewPosition);
  vec3 sy = dFdy(viewPosition);
  vec3 r1 = cross(sy, surfaceNormal);
  vec3 r2 = cross(surfaceNormal, sx);
  float determinant = dot(sx, r1);
  vec3 gradient = sign(determinant) * (dFdx(height)*r1 + dFdy(height)*r2);
  return normalize(abs(determinant)*surfaceNormal - gradient);
}
