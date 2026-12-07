/**
 * 部屋を分ける（design 39 単位 3d の四切れ目・残り）。すべて純関数。
 *
 * 分ける線の両端は、その部屋の輪郭の上にある既存の点（角か、辺の上に乗る名前付きの点・通り芯の交点）か、
 * 輪郭の辺の上に 10 mm 刻みで作る新しい点。画面は押した所に一番近い輪郭の上の点へ吸着させ（無ければ辺の上に新しい点を作り）、
 * 2 つの点と新しい部屋の名前からコマンドを作る。1 つは元の名前のまま残り、もう 1 つが新しい名前になる
 * （どちらが残るかは cad-plan が決める）。分けた線に沿って、間仕切り 120 mm の壁も一緒に足す（既にあれば足さない。手元の裁定 2026-11-22）。
 */
import type { EditCommand, NewPoint } from "./edit";
import type { FloorGeometry } from "./plan";
import { endpointDoc, nearestOf, originOf, pointAtDoc, SAME_PT_MM, snapOnSegmentDoc, snapPoints, validNewPoints, WALL_DEFAULTS, type SnapPoint } from "./wall";

/** 作りかけの分割。`document` と `floor` は、押した図のもの。`name` は新しい部屋の名前（札の欄）。 */
export type SplitDraft = { kind: "split-room"; document: string | null; floor: string; room: string; from: string; to: string; points?: NewPoint[]; name: string };

/** 輪郭の上とみなす距離（図の座標、mm。cad-plan の same_pt と同じ）。 */
const ON_OUTLINE_MM = SAME_PT_MM;

const onSegment = ([x, y]: readonly [number, number], [ax, ay]: [number, number], [bx, by]: [number, number]) => {
  const dx = bx - ax, dy = by - ay, len2 = dx * dx + dy * dy;
  const t = len2 > 0 ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / len2)) : 0;
  return Math.hypot(ax + t * dx - x, ay + t * dy - y) <= ON_OUTLINE_MM;
};

/** その部屋の輪郭の上にある既存の点（吸着の候補）。並びは `snapPoints` と同じ（名前付きの点が先）。無い部屋なら空。 */
export function outlinePoints(g: FloorGeometry, room: string): SnapPoint[] {
  const r = g.rooms.find(r => r.name === room);
  if (!r || r.polygon.length < 3) return [];
  const edges = r.polygon.map((p, i) => [p, r.polygon[(i + 1) % r.polygon.length]] as const);
  return snapPoints(g).filter(p => edges.some(([a, b]) => onSegment([p.x, p.y], a, b)));
}

/**
 * 部屋を分ける線の端の点を選ぶ。
 * 1. 半径 `radius` の中に、その部屋の輪郭の上にある既存の点があれば、一番近い点。
 * 2. 無ければ、半径の中にその部屋の輪郭の辺があれば、一番近い辺の上に写して 10 mm 刻みに丸めた新しい点。
 * 3. 輪郭から半径の外（部屋の中や外）なら null。
 */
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

/** 新しい部屋の既定の名前。「元の名前-2」から、その階で使われていない番号まで進める。 */
export function splitName(g: FloorGeometry, room: string): string {
  for (let n = 2; ; n++) {
    const name = `${room}-${n}`;
    if (!g.rooms.some(r => r.name === name)) return name;
  }
}

/** 作りかけからコマンドを作る。新しい名前が空、両端が同じ、新設点候補が不正な間は null。壁は間仕切りの既定の厚さで足す。 */
export function splitCommand(draft: SplitDraft): EditCommand | null {
  const name = draft.name.trim();
  if (!name || draft.from === draft.to || !validNewPoints(draft.from, draft.to, draft.points)) return null;
  const points = draft.points?.length ? { points: draft.points } : {};
  return { op: "split_room", floor: draft.floor, room: draft.room, from: draft.from, to: draft.to, ...points, name, wall: { kind: WALL_DEFAULTS.kind, thickness: WALL_DEFAULTS.thickness } };
}
