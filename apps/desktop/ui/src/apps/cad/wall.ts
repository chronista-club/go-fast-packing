import { DRAG_STEP_MM as STEP_MM, zero } from "./drag";
import type { EditCommand, NewPoint } from "./edit";
import type { FloorGeometry } from "./plan";
import { drawingOrigin } from "./viewer";

export const WALL_DEFAULTS = { kind: "partition", thickness: 120 } as const;
export type WallKind = "exterior" | "partition";

export interface SnapPoint { name: string; x: number; y: number; doc?: [number, number] }

export type WallDraft =
  | { kind: "add-wall"; document: string | null; floor: string; from: string; to: string; points?: NewPoint[]; wallKind: WallKind; thickness: number }
  | { kind: "remove-wall"; document: string | null; floor: string; name: string };

export const SAME_PT_MM = 1e-3;

export function snapPoints(g: FloorGeometry): SnapPoint[] {
  const named = g.points.map(p => ({ name: p.name, x: p.x, y: p.y }));
  const crossings = g.grid.x.flatMap(x => g.grid.y.map(y => ({ name: `${x.name}/${y.name}`, x: x.x, y: y.y })));
  return [...named, ...crossings];
}

export function nearestPoint(g: FloorGeometry, at: readonly [number, number], radius: number): SnapPoint | null {
  return nearestOf(snapPoints(g), at, radius);
}

export function nearestOf(points: readonly SnapPoint[], [x, y]: readonly [number, number], radius: number): SnapPoint | null {
  let best: SnapPoint | null = null, bestD = Infinity;
  for (const p of points) {
    const d = Math.hypot(p.x - x, p.y - y);
    if (d <= radius && d < bestD) { best = p; bestD = d; }
  }
  return best;
}

export function originOf(g: FloorGeometry): [number, number] | null {
  const [ox, oy] = drawingOrigin(g);
  return ox != null && oy != null && Number.isFinite(ox) && Number.isFinite(oy) ? [ox, oy] : null;
}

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

export function newPoints(endpoints: readonly [SnapPoint, SnapPoint]): NewPoint[] {
  const out: NewPoint[] = [];
  for (const p of endpoints) {
    if (p.doc && !out.some(e => e.name === p.name)) out.push({ name: p.name, x: p.doc[0], y: p.doc[1] });
  }
  return out;
}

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

export function wallCommand(draft: WallDraft): EditCommand | null {
  if (draft.kind === "remove-wall") return { op: "remove_wall", floor: draft.floor, name: draft.name };
  if (!Number.isFinite(draft.thickness) || draft.thickness <= 0 || draft.from === draft.to || !validNewPoints(draft.from, draft.to, draft.points)) return null;
  const points = draft.points?.length ? { points: draft.points } : {};
  return { op: "add_wall", floor: draft.floor, from: draft.from, to: draft.to, ...points, kind: draft.wallKind, thickness: draft.thickness, height: null, name: null };
}
