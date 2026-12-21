
import type { PlanHistory } from "./edit";
import type { OrbitScene } from "./orbit";

/** 図の上で選ぶための幾何（Rust `cad_plan::geometry::FloorGeometry`、design 39 単位 3a）。描画と同じ変換・同じ多角形。 */
export interface GeometryPoint {
  name: string;
  x: number;
  y: number;
  doc_x: number;
  doc_y: number;
}
export type GridLine<Axis extends "x" | "y"> = {
  name: string;
  at_mm?: number;
  line?: [[number, number], [number, number]];
  bubble?: { center: [number, number]; radius: number };
} & Record<Axis, number>;
export interface GeometryWall { name: string; kind: string; thickness_mm: number; from: string; to: string; axis: [[number, number], [number, number]]; polygon: [number, number][] }
export interface GeometryOpening { name: string; kind: "door" | "window" | string; wall: string; at_mm: number; width_mm: number; polygon: [number, number][] }
export interface GeometryRoom { name: string; use: string | null; polygon: [number, number][] }
export interface FloorGeometry {
  view_box: [number, number, number, number];
  origin?: [number, number];
  points: GeometryPoint[];
  grid: { x: GridLine<"x">[]; y: GridLine<"y">[] };
  walls: GeometryWall[];
  openings: GeometryOpening[];
  rooms: GeometryRoom[];
}

export interface PlanSheet {
  floor: string;
  path: string;
  mtime_ms: number;
  svg: string;
  /** 図の上で選ぶための幾何（design 39 単位 3a）。native が cad-plan の `floor_geometry` で描画と同じ座標で付ける。無ければ選べない */
  geometry?: FloorGeometry | null;
  stale?: boolean;
  derived?: boolean;
  /** GPU の表示域で大きく開くための、native の図の鍵（design 42）。平面の STEP で、GPU の絵が今の図と同じになる階にだけ付く */
  scene_key?: string;
}

export interface PlanIssue { message: string }
export interface PlanRoomReport { name: string; use: string | null; area_m2: number; floor_area: boolean }
export interface PlanFaceReport { name: string; width_mm: number; width_from_chain: boolean; height_mm: number; chain_mm: number[]; derived_segments: number[]; openings: number }
export interface PlanFinishStatus { part: string; specified: boolean; spec: string | null }
export interface PlanOpeningStatus { face: string; ordinal: number; name: string | null; span: number; keep: boolean | null }
export interface PlanQuantityScope { finishes: PlanFinishStatus[]; openings: PlanOpeningStatus[]; to_confirm: string[] }
export interface PlanElevationReport {
  name: string;
  room: string | null;
  height_mm: number;
  faces: PlanFaceReport[];
  wall_gross_m2: number;
  openings_m2: number;
  wall_net_m2: number;
  to_confirm: string[];
  quantity_scope?: PlanQuantityScope;
}
export interface PlanFloorReport {
  name: string;
  floor_area_m2: number | null;
  rooms_area_m2: number;
  rooms: PlanRoomReport[];
  spans_x: [string, number][];
  spans_y: [string, number][];
  underlay: string | null;
  sketch_lines: number;
  elevations?: PlanElevationReport[];
}
export interface PlanReport { errors: PlanIssue[]; warnings: PlanIssue[]; floors: PlanFloorReport[] }
export interface PlanExport { path: string; kind: "pdf" | "dxf" | "glb" | "json" | string; mtime_ms: number; size: number }

export interface PlanDocument {
  path: string;
  mtime_ms: number;
  sheets: PlanSheet[];
  report?: PlanReport | null;
  parse_error?: string | null;
  exports?: PlanExport[];
  previewing?: boolean;
  version?: string;
  history?: PlanHistory | null;
  history_error?: string | null;
  orbit?: OrbitScene | null;
  floors?: { floor: string; geometry: FloorGeometry;   svg?: string; /** GPU の表示域のための図の鍵（design 42）。native が図を作れた階にだけ届く */ scene_key?: string }[];
}

export interface FloorSketchState {
  floor: string;
  latest_path?: string | null;
  latest_mtime_ms?: number | null;
  applied_path?: string | null;
  applied_mtime_ms?: number | null;
  applied_at_ms?: number | null;
  applied_plan_version?: string | null;
  grid_module_mm?: number | null;
}

export interface SketchStateView {
  floors: FloorSketchState[];
  error?: string | null;
}

export interface PlanView {
  documents: PlanDocument[];
  error?: string | null;
  sketch_state?: SketchStateView | null;
}

export interface PlanEvent {
  project_id: string;
  view: PlanView;
  seq?: number;
}

export const EMPTY_PLAN: PlanView = { documents: [] };

export function planSheets(view: PlanView): PlanSheet[] {
  return view.documents.flatMap((d) => d.sheets);
}

function newest(docs: PlanDocument[]): PlanDocument | null {
  return docs.reduce<PlanDocument | null>((a, d) => (a == null || d.mtime_ms > a.mtime_ms ? d : a), null);
}

export function pickSheet(view: PlanView, wanted: string | null): PlanSheet | null {
  if (wanted != null) {
    const hit = planSheets(view).find((s) => s.path === wanted);
    if (hit) return hit;
  }
  return newest(view.documents.filter((d) => d.sheets.length > 0))?.sheets[0] ?? null;
}

export function keepSheet(view: PlanView, chosen: string | null, kept: { sheet: string | null; document: string | null }, seen: ReadonlyMap<string, number>): PlanSheet | null {
  const find = (path: string | null) => (path == null ? null : planSheets(view).find((s) => s.path === path) ?? null);
  const picked = find(chosen);
  if (picked) return picked;
  const current = find(kept.sheet) ?? view.documents.find((d) => d.path === kept.document)?.sheets[0] ?? null;
  if (current) {
    const latest = newest(view.documents.filter((d) => d.sheets.length > 0));
    const before = latest ? seen.get(latest.path) : undefined;
    const edited = latest != null && before !== undefined && latest.mtime_ms > before && !latest.sheets.some((s) => s.path === current.path);
    if (!edited) return current;
  }
  return pickSheet(view, null);
}

export function sheetDocument(view: PlanView, sheet: PlanSheet | null): PlanDocument | null {
  if (sheet == null) return newest(view.documents);
  return view.documents.find((d) => d.sheets.some((s) => s.path === sheet.path)) ?? null;
}

export function svgDataUrl(svg: string): string {
  const bytes = new TextEncoder().encode(svg);
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return `data:image/svg+xml;base64,${btoa(bin)}`;
}

function elevationRoom(floor: string): string | null {
  return floor.startsWith("展開-") && floor.length > "展開-".length ? floor.slice("展開-".length) : null;
}

export type SheetKind = "floor" | "3d" | "elev";
export function sheetKind(floor: string): SheetKind {
  if (floor === "3D") return "3d";
  return elevationRoom(floor) != null ? "elev" : "floor";
}

export function currentDocument(view: PlanView): PlanDocument | null {
  return newest(view.documents);
}

export function sheetAlt(floor: string): string {
  if (floor === "3D") return "建物の立体（アクソメ）";
  const room = elevationRoom(floor);
  return room != null ? `${room} の展開図` : `${floor} の平面図`;
}

export function sheetLabel(floor: string): string {
  const room = elevationRoom(floor);
  return room != null ? `${room} 展開図` : floor;
}

export function tabLabel(view: PlanView, sheet: PlanSheet): string {
  const label = sheetLabel(sheet.floor);
  if (planSheets(view).filter((s) => s.floor === sheet.floor).length < 2) return label;
  const stem = sheetDocument(view, sheet)?.path.replace(/^.*\//, "").replace(/\.gfp$/, "");
  return stem ? `${label}（${stem}）` : label;
}

export function formatUpdated(mtimeMs: number): string {
  const d = new Date(mtimeMs);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}
