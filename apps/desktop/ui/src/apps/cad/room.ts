import type { EditCommand, NewPoint } from "./edit";
import type { FloorGeometry } from "./plan";
import { endpointDoc, nearestOf, originOf, pointAtDoc, SAME_PT_MM, snapOnSegmentDoc, snapPoints, validNewPoints, WALL_DEFAULTS, type SnapPoint } from "./wall";

export type SplitDraft = { kind: "split-room"; document: string | null; floor: string; room: string; from: string; to: string; points?: NewPoint[]; name: string };

const ON_OUTLINE_MM = SAME_PT_MM;

const onSegment = ([x, y]: readonly [number, number], [ax, ay]: [number, number], [bx, by]: [number, number]) => {
  const dx = bx - ax, dy = by - ay, len2 = dx * dx + dy * dy;
  const t = len2 > 0 ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / len2)) : 0;
  return Math.hypot(ax + t * dx - x, ay + t * dy - y) <= ON_OUTLINE_MM;
};

export function outlinePoints(g: FloorGeometry, room: string): SnapPoint[] {
  const r = g.rooms.find(r => r.name === room);
  if (!r || r.polygon.length < 3) return [];
  const edges = r.polygon.map((p, i) => [p, r.polygon[(i + 1) % r.polygon.length]] as const);
  return snapPoints(g).filter(p => edges.some(([a, b]) => onSegment([p.x, p.y], a, b)));
}

export function pickOutlinePoint(g: FloorGeometry, room: string, at: readonly [number, number], radius: number): SnapPoint | null {
  const existing = nearestOf(outlinePoints(g, room), at, radius);
  if (existing) return existing;
  const r = g.rooms.find(r => r.name === room);
  const origin = originOf(g);
  if (!r || r.polygon.length < 3 || !origin) return null;
  let bestEdge: { docA: [number, number]; docB: [number, number]; t: number; d: number } | null = null;
  for (let i = 0; i < r.polygon.length; i++) {
    const a = r.polygon[i], b = r.polygon[(i + 1) % r.polygon.length];
    const dx = b[0] - a[0], dy = b[1] - a[1], len2 = dx * dx + dy * dy;
    if (!(len2 > 0)) continue;
    const t = Math.max(0, Math.min(1, ((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / len2));
    const d = Math.hypot(a[0] + t * dx - at[0], a[1] + t * dy - at[1]);
    if (d <= radius && (!bestEdge || d < bestEdge.d)) {
      bestEdge = { docA: endpointDoc(g, origin, a), docB: endpointDoc(g, origin, b), t, d };
    }
  }
  if (!bestEdge) return null;
  const rawDoc: [number, number] = [origin[0] + at[0], origin[1] - at[1]];
  return pointAtDoc(g, origin, snapOnSegmentDoc(bestEdge.docA, bestEdge.docB, rawDoc, bestEdge.t));
}

export function splitName(g: FloorGeometry, room: string): string {
  for (let n = 2; ; n++) {
    const name = `${room}-${n}`;
    if (!g.rooms.some(r => r.name === name)) return name;
  }
}

export function splitCommand(draft: SplitDraft): EditCommand | null {
  const name = draft.name.trim();
  if (!name || draft.from === draft.to || !validNewPoints(draft.from, draft.to, draft.points)) return null;
  const points = draft.points?.length ? { points: draft.points } : {};
  return { op: "split_room", floor: draft.floor, room: draft.room, from: draft.from, to: draft.to, ...points, name, wall: { kind: WALL_DEFAULTS.kind, thickness: WALL_DEFAULTS.thickness } };
}
