// 平面図の描画。座標は図面 mm（描画の原点から）、x 右・y 下。色は sRGB の値をそのまま書く。

struct Camera {
  center: vec2<f32>,    // 表示域の中心にくる図面の点 (mm)
  px_per_mm: f32,       // 1 mm が何物理 px か
  pad0: f32,
  viewport: vec2<f32>,  // 表示域の大きさ (物理 px)
  pad1: vec2<f32>,
};

@group(0) @binding(0) var<uniform> cam: Camera;

fn to_clip(px: vec2<f32>) -> vec4<f32> {
  return vec4<f32>(px.x / (cam.viewport.x * 0.5), -px.y / (cam.viewport.y * 0.5), 0.0, 1.0);
}

// ---- 塗り（多角形・円・背景） ----

struct FillOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) color: vec4<f32>,
};

@vertex
fn fill_vs(@location(0) position: vec2<f32>, @location(1) color: vec4<f32>) -> FillOut {
  var out: FillOut;
  out.pos = to_clip((position - cam.center) * cam.px_per_mm);
  out.color = color;
  return out;
}

@fragment
fn fill_fs(in: FillOut) -> @location(0) vec4<f32> {
  return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}

// ---- 線分 ----
// 太さは図面 mm。縮小しても 1 px より細くしない（引いて見たときに線が消えないように）。

struct LineOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) color: vec4<f32>,
  @location(1) local: vec2<f32>,  // x: 始点からの道のり (px)、y: 線の中心からの距離 (px)
  @location(2) shape: vec4<f32>,  // 長さ (px)、太さの半分 (px)、始点を丸めるか、終点を丸めるか
};

@vertex
fn line_vs(
  @builtin(vertex_index) vi: u32,
  @location(0) seg: vec4<f32>,     // x0, y0, x1, y1 (mm)
  @location(1) params: vec4<f32>,  // 太さ (mm)、始点を丸めるか、終点を丸めるか、空き
  @location(2) color: vec4<f32>,
) -> LineOut {
  var corners = array<vec2<f32>, 6>(
    vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
  );
  let c = corners[vi];
  let p0 = (seg.xy - cam.center) * cam.px_per_mm;
  let p1 = (seg.zw - cam.center) * cam.px_per_mm;
  let d = p1 - p0;
  let len = length(d);
  let dir = select(vec2<f32>(1.0, 0.0), d / len, len > 0.000001);
  let n = vec2<f32>(-dir.y, dir.x);
  let half_w = max(params.x * cam.px_per_mm, 1.0) * 0.5;
  // 丸い端と、縁をなめらかにする分だけ外へ広げる。
  let grow = half_w + 1.0;
  let along = c.x * len + (c.x * 2.0 - 1.0) * grow;
  var out: LineOut;
  out.pos = to_clip(p0 + dir * along + n * (c.y * grow));
  out.color = color;
  out.local = vec2<f32>(along, c.y * grow);
  out.shape = vec4<f32>(len, half_w, params.y, params.z);
  return out;
}

@fragment
fn line_fs(in: LineOut) -> @location(0) vec4<f32> {
  let len = in.shape.x;
  let half_w = in.shape.y;
  // 幅方向の覆い方。
  let side = clamp(half_w + 0.5 - abs(in.local.y), 0.0, 1.0);
  // 端を丸める: 端の点までの距離で決める。切り落とす: 幅方向の割合に、端からの内側への距離を掛ける
  // （端の画素では半分だけ覆う）。始点と終点で別々に決め、小さいほうを使う。
  let before = max(-in.local.x, 0.0);
  let after = max(in.local.x - len, 0.0);
  let start_round = clamp(half_w + 0.5 - length(vec2<f32>(before, in.local.y)), 0.0, 1.0);
  let start_butt = side * clamp(in.local.x + 0.5, 0.0, 1.0);
  let end_round = clamp(half_w + 0.5 - length(vec2<f32>(after, in.local.y)), 0.0, 1.0);
  let end_butt = side * clamp(len - in.local.x + 0.5, 0.0, 1.0);
  let a = min(mix(start_butt, start_round, in.shape.z), mix(end_butt, end_round, in.shape.w)) * in.color.a;
  return vec4<f32>(in.color.rgb * a, a);
}

// ---- 文字（輪郭を三角形に割ったもの） ----

@vertex
fn glyph_vs(
  @location(0) em: vec2<f32>,     // 輪郭の点 (em、y 上向き)
  @location(1) place: vec4<f32>,  // 原点 x, y (mm)、大きさ (mm)、回転
  @location(2) color: vec4<f32>,
) -> FillOut {
  let c = cos(place.w);
  let s = sin(place.w);
  let local = vec2<f32>(em.x, -em.y) * place.z;
  let world = place.xy + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
  var out: FillOut;
  out.pos = to_clip((world - cam.center) * cam.px_per_mm);
  out.color = color;
  return out;
}
