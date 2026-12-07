/**
 * 図面文書（cad-plan、docs/design/16-cad-plan.md）の表示材料。native が `gfp:plan` で配る
 * `GFP/<stem>.gfp` と `GFP/<stem>-<階>.svg` を、CadTool の図面パネルが描く。
 *
 * SVG は Box 共有の案件フォルダに置かれる可視ファイルなので `<img>` の data URL で描く
 * （inline にしない = script を走らせない）。判定・整形はここの純関数。
 */

import type { PlanHistory } from "./edit";
import type { OrbitScene } from "./orbit";

/** 図の上で選ぶための幾何（Rust `cad_plan::geometry::FloorGeometry`、design 39 単位 3a）。描画と同じ変換・同じ多角形。 */
export interface GeometryPoint {
  name: string;
  /** SVG 座標（当たり判定・表示用。viewBox 単位は mm、y 下向き） */
  x: number;
  y: number;
  /** 文書の mm（y 上向き、丸めなし）。相談文に使う。描画の変換を TS で逆算しない */
  doc_x: number;
  doc_y: number;
}
export type GridLine<Axis extends "x" | "y"> = {
  name: string;
  at_mm?: number;
  line?: [[number, number], [number, number]];
  /** 端に描いた符号の丸い記号（SVG 座標、単位 3d）。届いた通り芯は、ここでも選べて掴める */
  bubble?: { center: [number, number]; radius: number };
} & Record<Axis, number>;
/** 壁。`axis` は芯の from → to（SVG 座標、小数 1 桁、cad-plan の `WallGeometry::axis`）。`polygon` は描いた帯。 */
export interface GeometryWall { name: string; kind: string; thickness_mm: number; from: string; to: string; axis: [[number, number], [number, number]]; polygon: [number, number][] }
export interface GeometryOpening { name: string; kind: "door" | "window" | string; wall: string; at_mm: number; width_mm: number; polygon: [number, number][] }
export interface GeometryRoom { name: string; use: string | null; polygon: [number, number][] }
export interface FloorGeometry {
  /** 描画と同じ `0 0 width height` */
  view_box: [number, number, number, number];
  /** 図の原点（SVG 座標 (0, 0) に当たる文書の mm [doc_x, doc_y]、丸めなし、単位 3d）。doc_x = origin[0] + svg_x、doc_y = origin[1] - svg_y */
  origin?: [number, number];
  points: GeometryPoint[];
  /** 通り芯。`x` / `y` は SVG 座標。`at_mm` は文書の位置（丸めなし）、`line` は描いた破線の始点・終点（SVG 座標、単位 3c）、`bubble` は端の丸い記号（単位 3d）。 */
  grid: { x: GridLine<"x">[]; y: GridLine<"y">[] };
  walls: GeometryWall[];
  openings: GeometryOpening[];
  rooms: GeometryRoom[];
}

export interface PlanSheet {
  /** 階の名前（`plan-1F.svg` → "1F"） */
  floor: string;
  /** 案件フォルダからの相対パス（`GFP/plan-1F.svg`） */
  path: string;
  mtime_ms: number;
  svg: string;
  /** 図の上で選ぶための幾何（design 39 単位 3a）。native が cad-plan の `floor_geometry` で描画と同じ座標で付ける。無ければ選べない */
  geometry?: FloorGeometry | null;
  /** 図が図面文書より古い（更新時刻が図面文書より前）。幾何は付かない。平面 STEP で理由を示し、描き直しを頼める */
  stale?: boolean;
  /** Agent が描いた図ではなく、文書から描いた図（design 39 単位 3c、`viewForStep` が `floors[].svg` から作る）。下図の画像は入らない */
  derived?: boolean;
  /** GPU の表示域で大きく開くための、native の図の鍵（design 42）。平面の STEP で、GPU の絵が今の図と同じになる階にだけ付く */
  scene_key?: string;
}

/** 検証の指摘 1 件（Rust `cad_plan::check::Issue`） */
export interface PlanIssue { message: string }
/** 部屋の報告（`RoomReport`）。`floor_area` = 床面積の内訳に入る（バルコニー・吹抜は false） */
export interface PlanRoomReport { name: string; use: string | null; area_m2: number; floor_area: boolean }
/** 展開図の面（`FaceReport`） */
export interface PlanFaceReport { name: string; width_mm: number; width_from_chain: boolean; height_mm: number; chain_mm: number[]; derived_segments: number[]; openings: number }
/** 展開図全体の部位（壁 / 天井 / 床 / 廻り縁 / 幅木）の finish の記入状況（`FinishStatus`）。未指定は「対象外を確認済み」ではない */
export interface PlanFinishStatus { part: string; specified: boolean; spec: string | null }
/** 面内の開口の keep の記入状況（`OpeningStatus`）。`ordinal` はその面の記入順（1 始まり）で、永続 ID ではない */
export interface PlanOpeningStatus { face: string; ordinal: number; name: string | null; span: number; keep: boolean | null }
/** 工事範囲・建具の記入状況（`QuantityScopeReport`）。数量・採用状態ではない。検証の違反があるときは 3 配列とも空で届く（記入済みの意味ではない） */
export interface PlanQuantityScope { finishes: PlanFinishStatus[]; openings: PlanOpeningStatus[]; to_confirm: string[] }
/** 展開図の報告（`ElevationReport`）。`to_confirm` は寸法の要確認。`room` は平面の部屋への明示の紐付け（無ければ null。名前一致で補わない） */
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
/** 階の報告（`FloorReport`）。`floor_area_m2` は外壁の閉じた輪の面積（輪が閉じていなければ null） */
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
/** 検証結果（`cad_plan::Report`）。`errors` が空なら書いてよい文書。STEP の位置とは無関係 */
export interface PlanReport { errors: PlanIssue[]; warnings: PlanIssue[]; floors: PlanFloorReport[] }
/** `plan_export` が書いた清書物（native `ExportFile`） */
export interface PlanExport { path: string; kind: "pdf" | "dxf" | "glb" | "json" | string; mtime_ms: number; size: number }

export interface PlanDocument {
  /** `GFP/plan.gfp` */
  path: string;
  mtime_ms: number;
  sheets: PlanSheet[];
  /** 検証結果（design 39 単位2）。読めない文書は無く、理由が `parse_error` に入る */
  report?: PlanReport | null;
  parse_error?: string | null;
  exports?: PlanExport[];
  /** プレビューを当てた表示用の文書（`applyPreview` が付ける。native は配らない）。階の図・値・立体・検証結果は、まだ文書に書いていない形 */
  previewing?: boolean;
  /** 文書の本文の版（sha256、design 39 単位 3c）。プレビューと採用の間に文書が書き換わっていないかを確かめるのに使う。読めない文書には無い */
  version?: string;
  /** 版の履歴（単位 3c）。画面のコマンドも Agent の編集も同じ並び。直近だけ届く */
  history?: PlanHistory | null;
  /** 履歴を読めなかった理由（壊れた索引など）。あれば取り消し・やり直しは出さない */
  history_error?: string | null;
  /** 文書から直接作った立体（design 39 単位 3b、Rust `cad_plan::axo::OrbitScene`）。図を描き直さなくても今の形。読めない文書には無い */
  orbit?: OrbitScene | null;
  /** 階ごとの今の値（単位 3b）。選んだ部材の札と相談文に使う。図の有無・鮮度に依らず文書から導く。図の上の当たり判定は `PlanSheet.geometry` */
  floors?: { floor: string; geometry: FloorGeometry; /** 文書から描いた平面図（単位 3c）。Agent の図が今の文書と合っている階には無い */ svg?: string; /** GPU の表示域のための図の鍵（design 42）。native が図を作れた階にだけ届く */ scene_key?: string }[];
}

export interface PlanView {
  documents: PlanDocument[];
  /** 読めなかった理由（一部でも）。読めた分は描いた上で出す */
  error?: string | null;
}

export interface PlanEvent {
  project_id: string;
  view: PlanView;
  /**
   * native が集め始めた順の番号（増えるだけ）。後から届いても、これより大きい番号を受け取った後なら古い版なので捨てる。
   * 番号の無い配信（番号を付ける前の native）は、今までどおり受け取る。
   */
  seq?: number;
}

export const EMPTY_PLAN: PlanView = { documents: [] };

/** 全文書の階を文書順・階名順に並べる（純関数） */
export function planSheets(view: PlanView): PlanSheet[] {
  return view.documents.flatMap((d) => d.sheets);
}

/** 一番新しく更新した文書（同じ時刻なら先の文書。純関数） */
function newest(docs: PlanDocument[]): PlanDocument | null {
  return docs.reduce<PlanDocument | null>((a, d) => (a == null || d.mtime_ms > a.mtime_ms ? d : a), null);
}

/**
 * 選んでいた図（パス）が残っていればそれ、無ければ一番新しく更新した文書の最初の図（純関数）。図が無ければ null。
 * 文書は名前順なので、Agent が取った写し（`plan-before-parapet.gfp`）が先に来ても、いま描いている文書を見せる
 */
export function pickSheet(view: PlanView, wanted: string | null): PlanSheet | null {
  if (wanted != null) {
    const hit = planSheets(view).find((s) => s.path === wanted);
    if (hit) return hit;
  }
  return newest(view.documents.filter((d) => d.sheets.length > 0))?.sheets[0] ?? null;
}

/**
 * 見せ続ける図を決める（design 39 単位 3b、純関数）。
 * 利用者が選んだ図（今の一覧にあれば）> いま見えている図 > 見ていた文書の最初の図 > 一番新しい文書の最初の図。
 *
 * いま見えている図を保つのは、Agent が直す前に取った写し（`plan-before-*.gfp`）へ移らないため。写しは届いた時点で一番新しく、
 * そこで図を移すと立体の視点も表示する階も戻ってしまう。利用者が別の STEP で選んだ図は今の一覧に無いので、それを理由に移らない。
 * STEP を移ると見ていた図も今の一覧に無いが、見ていた文書の図を見せる（平面で選んだ部材と、立体で見せる文書を食い違わせない）。
 * ただし、前の配信にもあった別の文書が更新されて一番新しくなったら、そちらが今直している文書なので移る
 * （写しを見ているうちに元の文書が直されたとき、古い写しに留まらない）。`seen` = 前の配信の文書と更新時刻。
 * Agent が前からある写しを同じ名前で取り直したときは、本体の編集と見分けられず写しへ移る（既知の限界。本体が直されれば戻る）。
 */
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

/** 見出しに出す文書 = 今見ている図の文書。図が無ければ一番新しく更新した文書（純関数） */
export function sheetDocument(view: PlanView, sheet: PlanSheet | null): PlanDocument | null {
  if (sheet == null) return newest(view.documents);
  return view.documents.find((d) => d.sheets.some((s) => s.path === sheet.path)) ?? null;
}

/** SVG テキスト → `<img src>` 用の data URL（UTF-8 を base64 に。日本語の室名を壊さない） */
export function svgDataUrl(svg: string): string {
  const bytes = new TextEncoder().encode(svg);
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return `data:image/svg+xml;base64,${btoa(bin)}`;
}

/** `plan_render view="elev"` が書く「展開-<室名>」なら室名（純関数） */
function elevationRoom(floor: string): string | null {
  return floor.startsWith("展開-") && floor.length > "展開-".length ? floor.slice("展開-".length) : null;
}

/** 図の種類（階の平面図 / 立体 / 展開図。純関数）。CAD の STEP が見せる図を選ぶのに使う（design 39） */
export type SheetKind = "floor" | "3d" | "elev";
export function sheetKind(floor: string): SheetKind {
  if (floor === "3D") return "3d";
  return elevationRoom(floor) != null ? "elev" : "floor";
}

/** 今の図面文書 = 一番新しく更新した文書（純関数）。相談文に添えるパスに使う。図が無くても文書があれば返す */
export function currentDocument(view: PlanView): PlanDocument | null {
  return newest(view.documents);
}

/** 図面の代替テキスト（「3D」は立体、「展開-<室名>」は展開図。純関数） */
export function sheetAlt(floor: string): string {
  if (floor === "3D") return "建物の立体（アクソメ）";
  const room = elevationRoom(floor);
  return room != null ? `${room} の展開図` : `${floor} の平面図`;
}

/** タブの表示（「展開-和室」→「和室 展開図」、階と 3D はそのまま。純関数） */
export function sheetLabel(floor: string): string {
  const room = elevationRoom(floor);
  return room != null ? `${room} 展開図` : floor;
}

/** タブの表示。同じ階の図が別の文書にもあれば文書名を添える（「1F（plan-before-parapet）」。純関数） */
export function tabLabel(view: PlanView, sheet: PlanSheet): string {
  const label = sheetLabel(sheet.floor);
  if (planSheets(view).filter((s) => s.floor === sheet.floor).length < 2) return label;
  const stem = sheetDocument(view, sheet)?.path.replace(/^.*\//, "").replace(/\.gfp$/, "");
  return stem ? `${label}（${stem}）` : label;
}

/** 更新時刻の表示（ローカル時刻 `HH:MM:SS`） */
export function formatUpdated(mtimeMs: number): string {
  const d = new Date(mtimeMs);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}
