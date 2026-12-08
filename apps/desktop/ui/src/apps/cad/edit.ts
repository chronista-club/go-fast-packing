import type { OrbitScene } from "./orbit";
import type { FloorGeometry, PlanReport, PlanView } from "./plan";
import { gridLine, type EditChange, type Selection } from "./select";

export interface NewPoint { name: string; x: number; y: number }

export type EditCommand =
  | { op: "move_point"; floor: string; name: string; x: number; y: number }
  | { op: "move_grid"; axis: "x" | "y"; name: string; at: number }
  | { op: "set_opening"; floor: string; name: string; at: number | null; width: number | null }
  | { op: "set_wall"; floor: string; name: string; thickness: number | null; kind: string | null }
  | { op: "add_opening"; floor: string; kind: "door" | "window"; wall: string; at: number; width: number; height: number; sill: number | null; name: string | null }
  | { op: "remove_opening"; floor: string; name: string }
  | { op: "add_wall"; floor: string; from: string; to: string; points?: NewPoint[]; kind: "exterior" | "partition"; thickness: number; height: number | null; name: string | null }
  | { op: "remove_wall"; floor: string; name: string }
  | { op: "split_room"; floor: string; room: string; from: string; to: string; points?: NewPoint[]; name: string; wall: { kind: "exterior" | "partition"; thickness: number } | null };

export interface PlanPreview {
  document: string;
  base_version: string;
  command: EditCommand;
  summary: string;
  added?: string | null;
  report: PlanReport;
  floors: { floor: string; geometry: FloorGeometry; svg?: string }[];
  orbit?: OrbitScene | null;
}
export interface PlanPreviewEvent { project_id: string; request_id: string; error: string | null; preview: PlanPreview | null }
export interface PlanEditEvent { project_id: string; request_id: string; error: string | null; conflict?: boolean }

export interface PlanHistoryEntry { id: string; at_ms: number; actor: "gui" | "agent" | "external"; label: string; version: string }
export interface PlanHistory {
  entries: PlanHistoryEntry[];
  head: number;
  total: number;
  can_undo: boolean;
  can_redo: boolean;
  external_change: boolean;
}

export const sameCommand = (a: EditCommand, b: EditCommand): boolean => {
  const flat = (c: EditCommand) => JSON.stringify(Object.entries(c).sort(([x], [y]) => x.localeCompare(y)));
  return flat(a) === flat(b);
};

const changed = (next: number | undefined, now: number) => next != null && Number.isFinite(next) && next !== now;

export function commandFor(floor: string, g: FloorGeometry, sel: Selection, change: EditChange): EditCommand | null {
  switch (sel.kind) {
    case "point": {
      const p = g.points.find(p => p.name === sel.name);
      if (!p) return null;
      const x = changed(change.x_mm, p.doc_x), y = changed(change.y_mm, p.doc_y);
      return x || y ? { op: "move_point", floor, name: sel.name, x: x ? change.x_mm! : p.doc_x, y: y ? change.y_mm! : p.doc_y } : null;
    }
    case "wall": {
      const w = g.walls.find(w => w.name === sel.name);
      if (!w) return null;
      const thickness = changed(change.thickness_mm, w.thickness_mm) ? change.thickness_mm! : null;
      const kind = change.kind && change.kind !== w.kind ? change.kind : null;
      return thickness != null || kind != null ? { op: "set_wall", floor, name: sel.name, thickness, kind } : null;
    }
    case "opening": {
      const o = g.openings.find(o => o.name === sel.name);
      if (!o) return null;
      const at = changed(change.at_mm, o.at_mm) ? change.at_mm! : null;
      const width = changed(change.width_mm, o.width_mm) ? change.width_mm! : null;
      return at != null || width != null ? { op: "set_opening", floor, name: sel.name, at, width } : null;
    }
    case "grid_x": case "grid_y": {
      const l = gridLine(g, sel);
      return l?.at_mm != null && changed(change.grid_mm, l.at_mm) ? { op: "move_grid", axis: sel.kind === "grid_x" ? "x" : "y", name: sel.name, at: change.grid_mm! } : null;
    }
    default: return null;
  }
}

export function applyPreview(view: PlanView, preview: PlanPreview | null): PlanView {
  if (!preview || !view.documents.some(d => d.path === preview.document && d.version === preview.base_version)) return view;
  return { ...view, documents: view.documents.map(d => d.path === preview.document ? { ...d, floors: preview.floors, orbit: preview.orbit ?? null, report: preview.report, previewing: true } : d) };
}

export interface AreaChange { floor: string; name: string | null; before: number | null; after: number | null }
const differs = (a: number | null, b: number | null) => (a == null || b == null ? a !== b : Math.abs(a - b) >= 0.005);

export function areaChanges(before: PlanReport | null | undefined, after: PlanReport | null | undefined): AreaChange[] {
  if (!before || !after) return [];
  const out: AreaChange[] = [];
  for (const next of after.floors) {
    const prev = before.floors.find(f => f.name === next.name);
    if (!prev) continue;
    const names = [...prev.rooms.map(r => r.name), ...next.rooms.map(r => r.name).filter(n => !prev.rooms.some(r => r.name === n))];
    for (const name of names) {
      const a = prev.rooms.find(r => r.name === name)?.area_m2 ?? null, b = next.rooms.find(r => r.name === name)?.area_m2 ?? null;
      if (differs(a, b)) out.push({ floor: next.name, name, before: a, after: b });
    }
    if (differs(prev.floor_area_m2, next.floor_area_m2)) out.push({ floor: next.name, name: null, before: prev.floor_area_m2, after: next.floor_area_m2 });
  }
  return out;
}
