/**
 * 壁の新設と削除（design 39 単位 3d の三切れ目・残り）。すべて純関数。
 *
 * 壁の両端は、押した所に一番近い既存の点（名前付きの点 `point` と、通り芯の交点 `X1/Y1`）→ 既存の壁の芯の上（10 mm 刻み）→
 * 自由な位置（10 mm 刻み）の優先順で決める。既存の点が無い所では、同じコマンドの `points` に新設点の候補を載せ、
 * cad-plan が `P<n>` を採番して壁と一緒に足す（取り消し 1 回で点も壁も戻る）。
 * 壁を消すと、その壁に乗った扉・窓も cad-plan が一緒に消す（見出しに出る）。
 */
import { DRAG_STEP_MM as STEP_MM, zero } from "./drag";
import type { EditCommand, NewPoint } from "./edit";
import type { FloorGeometry } from "./plan";
import { drawingOrigin } from "./viewer";

/** 新しい壁の既定。置いた後に札で直す。 */
export const WALL_DEFAULTS = { kind: "partition", thickness: 120 } as const;
export type WallKind = "exterior" | "partition";

/** 壁や分割線の端に使える点（図の座標）。`doc` は新しく作る点の文書座標 [doc_x, doc_y]（既存の点には付かない）。 */
export interface SnapPoint { name: string; x: number; y: number; doc?: [number, number] }

/** 作りかけの新設・削除。`document` と `floor` は、押した図のもの。 */
export type WallDraft =
  | { kind: "add-wall"; document: string | null; floor: string; from: string; to: string; points?: NewPoint[]; wallKind: WallKind; thickness: number }
  | { kind: "remove-wall"; document: string | null; floor: string; name: string };

/** 同じ位置とみなす距離（mm。cad-plan の same_pt と同じ）。 */
export const SAME_PT_MM = 1e-3;

/** 吸着できる既存の点。名前付きの点を先に、通り芯の交点（X の順 × Y の順）を後に並べる（同じ所なら名前付きの点が勝つ）。 */
export function snapPoints(g: FloorGeometry): SnapPoint[] {
  const named = g.points.map(p => ({ name: p.name, x: p.x, y: p.y }));
  const crossings = g.grid.x.flatMap(x => g.grid.y.map(y => ({ name: `${x.name}/${y.name}`, x: x.x, y: y.y })));
  return [...named, ...crossings];
}

/** 押した所（図の座標）から半径 `radius` の中で一番近い既存の点。無ければ null。 */
export function nearestPoint(g: FloorGeometry, at: readonly [number, number], radius: number): SnapPoint | null {
  return nearestOf(snapPoints(g), at, radius);
}

/** 候補の中で、押した所から半径の中で一番近い点（同じ距離なら先の候補）。無ければ null。 */
export function nearestOf(points: readonly SnapPoint[], [x, y]: readonly [number, number], radius: number): SnapPoint | null {
  let best: SnapPoint | null = null, bestD = Infinity;
  for (const p of points) {
    const d = Math.hypot(p.x - x, p.y - y);
    if (d <= radius && d < bestD) { best = p; bestD = d; }
  }
  return best;
}

/** 図の原点 [origin_x, origin_y]（文書の mm）。両軸とも分かるときだけ返す。 */
export function originOf(g: FloorGeometry): [number, number] | null {
  const [ox, oy] = drawingOrigin(g);
  return ox != null && oy != null && Number.isFinite(ox) && Number.isFinite(oy) ? [ox, oy] : null;
}

/** 線分の端点（参照名または図の座標）に対応する文書座標 [doc_x, doc_y] を求める。既存の点・通り芯があればその丸めなしの値を使う。 */
export function endpointDoc(g: FloorGeometry, origin: readonly [number, number], svg: readonly [number, number], ref?: string): [number, number] {
  if (ref) {
    if (!ref.includes("/")) {
      const p = g.points.find(p => p.name === ref);
      if (p) return [p.doc_x, p.doc_y];
    } else {
      const [xn, yn] = ref.split("/");
      const gx = g.grid.x.find(x => x.name === xn), gy = g.grid.y.find(y => y.name === yn);
      if (gx && gy) return [gx.at_mm ?? origin[0] + gx.x, gy.at_mm ?? origin[1] - gy.y];
    }
  }
  const named = g.points.find(p => Math.hypot(p.x - svg[0], p.y - svg[1]) <= 0.11);
  if (named) return [named.doc_x, named.doc_y];
  const gx = g.grid.x.find(x => Math.abs(x.x - svg[0]) <= 0.11);
  const gy = g.grid.y.find(y => Math.abs(y.y - svg[1]) <= 0.11);
  return [gx ? (gx.at_mm ?? origin[0] + gx.x) : origin[0] + svg[0], gy ? (gy.at_mm ?? origin[1] - gy.y) : origin[1] - svg[1]];
}

/** 線分 [docA, docB] の上で、押した位置（比率 t・文書座標 rawDoc）を 10 mm 刻みに丸めた文書座標 [doc_x, doc_y] を返す。 */
export function snapOnSegmentDoc(docA: readonly [number, number], docB: readonly [number, number], rawDoc: readonly [number, number], t: number): [number, number] {
  const dx = docB[0] - docA[0], dy = docB[1] - docA[1];
  if (Math.abs(dy) < 1e-6) {
    const low = Math.min(docA[0], docB[0]), high = Math.max(docA[0], docB[0]);
    return [zero(Math.min(high, Math.max(low, Math.round(rawDoc[0] / STEP_MM) * STEP_MM))), zero(docA[1])];
  }
  if (Math.abs(dx) < 1e-6) {
    const low = Math.min(docA[1], docB[1]), high = Math.max(docA[1], docB[1]);
    return [zero(docA[0]), zero(Math.min(high, Math.max(low, Math.round(rawDoc[1] / STEP_MM) * STEP_MM)))];
  }
  const len = Math.hypot(dx, dy);
  if (!(len > 0)) return [zero(docA[0]), zero(docA[1])];
  const stepped = Math.min(len, Math.max(0, Math.round((t * len) / STEP_MM) * STEP_MM));
  const r = stepped / len;
  return [zero(docA[0] + r * dx), zero(docA[1] + r * dy)];
}

/** 文書座標 [docX, docY] に既存の点・通り芯の交点があればそれを返し、無ければ新設点の SnapPoint を作る。 */
export function pointAtDoc(g: FloorGeometry, origin: readonly [number, number], [docX, docY]: readonly [number, number]): SnapPoint {
  for (const p of g.points) {
    if (Math.hypot(p.doc_x - docX, p.doc_y - docY) < SAME_PT_MM) return { name: p.name, x: p.x, y: p.y };
  }
  for (const gx of g.grid.x) {
    const xDoc = gx.at_mm ?? origin[0] + gx.x;
    for (const gy of g.grid.y) {
      const yDoc = gy.at_mm ?? origin[1] - gy.y;
      if (Math.hypot(xDoc - docX, yDoc - docY) < SAME_PT_MM) return { name: `${gx.name}/${gy.name}`, x: gx.x, y: gy.y };
    }
  }
  const x = zero(docX - origin[0]), y = zero(origin[1] - docY);
  const base = `新しい点 (${zero(docX)}, ${zero(docY)})`;
  let name = base;
  for (let n = 2; g.points.some(p => p.name === name); n++) name = `${base}#${n}`;
  return { name, x, y, doc: [zero(docX), zero(docY)] };
}

/**
 * 壁を足すときの点を選ぶ。
 * 1. 半径 `radius` の中に既存の点（名前付きの点か通り芯の交点）があれば、一番近い点。
 * 2. 無ければ、半径の中に既存の壁の芯（`w.axis`）があれば、一番近い芯の上に写して 10 mm 刻みに丸めた点。
 * 3. それも無ければ、押した所を 10 mm 刻みに丸めた新しい点（原点が分からない幾何なら null）。
 */
export function pickWallPoint(g: FloorGeometry, at: readonly [number, number], radius: number): SnapPoint | null {
  const existing = nearestPoint(g, at, radius);
  if (existing) return existing;
  const origin = originOf(g);
  if (!origin) return null;
  let bestWall: { docA: [number, number]; docB: [number, number]; t: number; d: number } | null = null;
  for (const w of g.walls) {
    if (!w.axis) continue;
    const [a, b] = w.axis;
    const dx = b[0] - a[0], dy = b[1] - a[1], len2 = dx * dx + dy * dy;
    if (!(len2 > 0)) continue;
    const t = Math.max(0, Math.min(1, ((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / len2));
    const d = Math.hypot(a[0] + t * dx - at[0], a[1] + t * dy - at[1]);
    if (d <= radius && (!bestWall || d < bestWall.d)) {
      bestWall = { docA: endpointDoc(g, origin, a, w.from), docB: endpointDoc(g, origin, b, w.to), t, d };
    }
  }
  const rawDoc: [number, number] = [origin[0] + at[0], origin[1] - at[1]];
  if (bestWall) {
    return pointAtDoc(g, origin, snapOnSegmentDoc(bestWall.docA, bestWall.docB, rawDoc, bestWall.t));
  }
  return pointAtDoc(g, origin, [
    zero(Math.round(rawDoc[0] / STEP_MM) * STEP_MM),
    zero(Math.round(rawDoc[1] / STEP_MM) * STEP_MM),
  ]);
}

/** 両端の SnapPoint から、コマンドの `points` に載せる新設点候補の配列を作る。既存の点だけなら空。 */
export function newPoints(endpoints: readonly [SnapPoint, SnapPoint]): NewPoint[] {
  const out: NewPoint[] = [];
  for (const p of endpoints) {
    if (p.doc && !out.some(e => e.name === p.name)) out.push({ name: p.name, x: p.doc[0], y: p.doc[1] });
  }
  return out;
}

/** 新設点候補の配列が cad-plan の契約（有限座標・非空で `/` を含まない一意名・端点から参照・同位置でない）を満たすか。 */
export function validNewPoints(from: string, to: string, points?: readonly NewPoint[]): boolean {
  if (!points || points.length === 0) return true;
  if (points.length > 2) return false;
  for (const p of points) {
    if (!p.name.trim() || p.name.includes("/") || !Number.isFinite(p.x) || !Number.isFinite(p.y)) return false;
    if (p.name !== from && p.name !== to) return false;
  }
  if (points.length === 2 && (points[0].name === points[1].name || Math.hypot(points[0].x - points[1].x, points[0].y - points[1].y) < SAME_PT_MM)) {
    return false;
  }
  return true;
}

/** 作りかけからコマンドを作る。厚さが数でない・正でない、両端が同じ、新設点候補が不正な間は null。 */
export function wallCommand(draft: WallDraft): EditCommand | null {
  if (draft.kind === "remove-wall") return { op: "remove_wall", floor: draft.floor, name: draft.name };
  if (!Number.isFinite(draft.thickness) || draft.thickness <= 0 || draft.from === draft.to || !validNewPoints(draft.from, draft.to, draft.points)) return null;
  const points = draft.points?.length ? { points: draft.points } : {};
  return { op: "add_wall", floor: draft.floor, from: draft.from, to: draft.to, ...points, kind: draft.wallKind, thickness: draft.thickness, height: null, name: null };
}
