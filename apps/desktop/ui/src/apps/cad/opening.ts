import { DRAG_STEP_MM as STEP_MM, zero } from "./drag";
import type { EditCommand } from "./edit";
import type { FloorGeometry } from "./plan";

export type OpeningKind = "door" | "window";

export const OPENING_DEFAULTS: Record<OpeningKind, { width: number; height: number; sill: number | null }> = {
  door: { width: 780, height: 2000, sill: null },
  window: { width: 1650, height: 1100, sill: 900 },
};


export type OpeningDraft =
  | { kind: "add"; document: string | null; floor: string; opening: OpeningKind; wall: string; at: number; width: number; height: number; sill: number | null }
  | { kind: "remove"; document: string | null; floor: string; name: string };

export function placeOnWall(g: FloorGeometry, wall: string, [x, y]: readonly [number, number], width: number): { at: number } | null {
  const w = g.walls.find(w => w.name === wall);
  if (!w?.axis) return null;
  const [a, b] = w.axis;
  const length = Math.hypot(b[0] - a[0], b[1] - a[1]);
  if (!(length > 0) || !(width > 0)) return null;
  const along = ((x - a[0]) * (b[0] - a[0]) + (y - a[1]) * (b[1] - a[1])) / length;
  const half = width / 2;
  const low = Math.ceil(half / STEP_MM) * STEP_MM, high = Math.floor((length - half) / STEP_MM) * STEP_MM;
  if (low > high) return null;
  return { at: zero(Math.min(high, Math.max(low, Math.round(along / STEP_MM) * STEP_MM))) };
}

const positive = (v: number) => Number.isFinite(v) && v > 0;

export function openingCommand(draft: OpeningDraft): EditCommand | null {
  if (draft.kind === "remove") return { op: "remove_opening", floor: draft.floor, name: draft.name };
  if (!Number.isFinite(draft.at) || draft.at < 0 || !positive(draft.width) || !positive(draft.height)) return null;
  const sill = draft.opening === "window" ? draft.sill : null;
  if (draft.opening === "window" && !(sill != null && Number.isFinite(sill) && sill >= 0)) return null;
  return { op: "add_opening", floor: draft.floor, kind: draft.opening, wall: draft.wall, at: draft.at, width: draft.width, height: draft.height, sill, name: null };
}
