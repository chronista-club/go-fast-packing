import type { FloorGeometry } from "./plan";
export type { FloorGeometry } from "./plan";

/** 通り芯は軸ごとに種類を分ける（X と Y で同じ名前を付けられるため）。通り芯は建物で共有で、どの階の図から選んでも同じ線。 */
export type SelectionKind = "point" | "wall" | "opening" | "room" | "grid_x" | "grid_y";
export interface Selection { kind: SelectionKind; name: string }
export interface SelectedElement { document: string | null; floor: string; sel: Selection }

export const POINT_HIT_RADIUS = 60;
export const GRID_HIT_HALF_WIDTH = 70;

function distanceToSegment([px, py]: [number, number], [[x1, y1], [x2, y2]]: [[number, number], [number, number]]): number {
  const dx = x2 - x1, dy = y2 - y1;
  const length = dx * dx + dy * dy;
  const t = length === 0 ? 0 : Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / length));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}
function onGridLine(point: [number, number], l: { line?: [[number, number], [number, number]]; bubble?: { center: [number, number]; radius: number } }): boolean {
  if (l.line && distanceToSegment(point, l.line) <= GRID_HIT_HALF_WIDTH) return true;
  return !!l.bubble && Math.hypot(point[0] - l.bubble.center[0], point[1] - l.bubble.center[1]) <= l.bubble.radius;
}
export function gridLine(g: FloorGeometry, sel: Selection) {
  return sel.kind === "grid_x" ? g.grid.x.find(l => l.name === sel.name) : sel.kind === "grid_y" ? g.grid.y.find(l => l.name === sel.name) : undefined;
}

export function pointInPolygon([px, py]: [number, number], polygon: [number, number][]): boolean {
  const n = polygon.length;
  if (n < 3) return false;
  let inside = false;
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const [xi, yi] = polygon[i];
    const [xj, yj] = polygon[j];
    const cross = (px - xi) * (yj - yi) - (py - yi) * (xj - xi);
    if (Math.abs(cross) < 1e-6 && px >= Math.min(xi, xj) - 1e-6 && px <= Math.max(xi, xj) + 1e-6 && py >= Math.min(yi, yj) - 1e-6 && py <= Math.max(yi, yj) + 1e-6) return true;
    if ((yi > py) !== (yj > py)) {
      const x = ((xj - xi) * (py - yi)) / (yj - yi) + xi;
      if (px < x) inside = !inside;
    }
  }
  return inside;
}

export function hitTest(g: FloorGeometry, [x, y]: [number, number]): Selection | null {
  let nearest: { name: string; d: number } | null = null;
  for (const p of g.points) {
    const d = Math.hypot(p.x - x, p.y - y);
    if (d <= POINT_HIT_RADIUS && (!nearest || d < nearest.d)) nearest = { name: p.name, d };
  }
  if (nearest) return { kind: "point", name: nearest.name };
  const opening = g.openings.find(o => pointInPolygon([x, y], o.polygon));
  if (opening) return { kind: "opening", name: opening.name };
  const wall = g.walls.find(w => pointInPolygon([x, y], w.polygon));
  if (wall) return { kind: "wall", name: wall.name };
  const gx = g.grid.x.find(l => onGridLine([x, y], l));
  if (gx) return { kind: "grid_x", name: gx.name };
  const gy = g.grid.y.find(l => onGridLine([x, y], l));
  if (gy) return { kind: "grid_y", name: gy.name };
  const room = g.rooms.find(r => pointInPolygon([x, y], r.polygon));
  if (room) return { kind: "room", name: room.name };
  return null;
}

const mm = (v: number) => v.toLocaleString("ja-JP", { maximumFractionDigits: 3 });
const raw = (v: number) => String(v);
const KIND_LABEL: Record<SelectionKind, string> = { point: "点", wall: "壁", opening: "開口", room: "部屋", grid_x: "通り芯", grid_y: "通り芯" };

export function selectionLabel(g: FloorGeometry | null, sel: Selection): string {
  const head = `${KIND_LABEL[sel.kind]} ${sel.name}`;
  if (!g) return head;
  switch (sel.kind) {
    case "point": { const p = g.points.find(p => p.name === sel.name); return p ? `${head}（x ${mm(p.doc_x)} / y ${mm(p.doc_y)} mm）` : `${head}（図面文書に見つからない）`; }
    case "wall": { const w = g.walls.find(w => w.name === sel.name); return w ? `${head}（${w.from} → ${w.to}、${w.kind}、厚さ ${mm(w.thickness_mm)} mm）` : `${head}（図面文書に見つからない）`; }
    case "opening": { const o = g.openings.find(o => o.name === sel.name); return o ? `${head}（${o.kind}、壁 ${o.wall}、位置 ${mm(o.at_mm)} mm、幅 ${mm(o.width_mm)} mm）` : `${head}（図面文書に見つからない）`; }
    case "room": { const r = g.rooms.find(r => r.name === sel.name); return r ? `${head}（${r.use ?? "用途なし"}）` : `${head}（図面文書に見つからない）`; }
    case "grid_x": case "grid_y": { const l = gridLine(g, sel); return l?.at_mm != null ? `${head}（${sel.kind === "grid_x" ? "X" : "Y"} 方向、位置 ${mm(l.at_mm)} mm）` : `${head}（図面文書に見つからない）`; }
  }
}

function subject(g: FloorGeometry, sel: Selection): string | null {
  switch (sel.kind) {
    case "point": { const p = g.points.find(p => p.name === sel.name); return p ? `point "${sel.name}"（今 x=${raw(p.doc_x)} y=${raw(p.doc_y)}）` : null; }
    case "wall": { const w = g.walls.find(w => w.name === sel.name); return w ? `wall "${sel.name}"（今 thickness=${raw(w.thickness_mm)} kind=${w.kind}、${w.from} → ${w.to}）` : null; }
    case "opening": { const o = g.openings.find(o => o.name === sel.name); return o ? `開口 "${sel.name}"（${o.kind}、壁 ${o.wall}、今 at=${raw(o.at_mm)} width=${raw(o.width_mm)}）` : null; }
    case "room": { const r = g.rooms.find(r => r.name === sel.name); return r ? `room "${sel.name}"（${r.use ?? "用途なし"}）` : null; }
    case "grid_x": case "grid_y": { const l = gridLine(g, sel); return l?.at_mm != null ? `grid の ${sel.kind === "grid_x" ? "x" : "y"} "${sel.name}"（今 ${raw(l.at_mm)}）` : null; }
  }
}
const WORD: Record<SelectionKind, string> = { point: "point", wall: "wall", opening: "開口", room: "room", grid_x: "grid の x", grid_y: "grid の y" };

export function mentionPrompt(document: string | null, floor: string, g: FloorGeometry | null, sel: Selection, elsewhere = false): string | null {
  const head = `[選んだ部材] ${document ? `${document}${elsewhere ? "（閲覧対象とは別の図面文書）" : ""} · ` : ""}階 ${floor} · `;
  if (!g) return `${head}${WORD[sel.kind]} "${sel.name}"`;
  const body = subject(g, sel);
  return body ? `${head}${body}` : null;
}

export interface EditChange { x_mm?: number; y_mm?: number; thickness_mm?: number; kind?: string; at_mm?: number; width_mm?: number;   grid_mm?: number }

export function editPrompt(floor: string, g: FloorGeometry, sel: Selection, change: EditChange): string | null {
  const tail = `他の値は変えないでください。直したら plan_render で階 ${floor} の平面図を描き直し、plan_read で検証の違反・注意と面積を確かめて報告してください。`;
  const changed = (next: number | undefined, now: number) => next != null && Number.isFinite(next) && next !== now;
  switch (sel.kind) {
    case "point": {
      const p = g.points.find(p => p.name === sel.name);
      if (!p) return null;
      const parts: string[] = [];
      if (changed(change.x_mm, p.doc_x)) parts.push(`x=${raw(change.x_mm!)}`);
      if (changed(change.y_mm, p.doc_y)) parts.push(`y=${raw(change.y_mm!)}`);
      if (!parts.length) return null;
      return `階 ${floor} の ${subject(g, sel)}の ${parts.join(" ")} を plan_patch で直してください。${tail}この点を共有する壁も一緒に動くので、接する部屋の面積の変化も書いてください。`;
    }
    case "wall": {
      const w = g.walls.find(w => w.name === sel.name);
      if (!w) return null;
      const parts: string[] = [];
      if (changed(change.thickness_mm, w.thickness_mm)) parts.push(`thickness=${raw(change.thickness_mm!)}`);
      if (change.kind && change.kind !== w.kind) parts.push(`kind=${change.kind}`);
      if (!parts.length) return null;
      return `階 ${floor} の ${subject(g, sel)}の ${parts.join(" ")} を plan_patch で直してください。${tail}`;
    }
    case "opening": {
      const o = g.openings.find(o => o.name === sel.name);
      if (!o) return null;
      const parts: string[] = [];
      if (changed(change.at_mm, o.at_mm)) parts.push(`at=${raw(change.at_mm!)}`);
      if (changed(change.width_mm, o.width_mm)) parts.push(`width=${raw(change.width_mm!)}`);
      if (!parts.length) return null;
      return `階 ${floor} の${subject(g, sel)}の ${parts.join(" ")} を plan_patch で直してください。開口が壁の端や他の開口に当たらないことを確かめてください。${tail}`;
    }
    case "grid_x": case "grid_y": {
      const l = gridLine(g, sel);
      if (l?.at_mm == null || !changed(change.grid_mm, l.at_mm)) return null;
      return `${subject(g, sel)}を ${raw(change.grid_mm!)} へ plan_patch で直してください。通り芯は全階で共有なので、この線に乗る全階の壁・部屋・開口の基準が動きます。全階の面積の変化を書いてください。${tail}`;
    }
    case "room": {
      const r = g.rooms.find(r => r.name === sel.name);
      if (!r) return null;
      return `階 ${floor} の ${subject(g, sel)}について、plan_read で部屋の角と接する壁を確認し、分け方や用途の変え方を提案してください。私が選ぶまで文書は変えないでください。`;
    }
  }
}
