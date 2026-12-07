/**
 * 画面のコマンドで図面文書を直す（design 39 単位 3c）。すべて純関数と、native との線の型。
 *
 * コマンドを文書の書き換えに直すのは cad-plan の `edit::apply`、保存と版の履歴は `store`（どちらも native が呼ぶ）。
 * 画面は、選んだ要素と入れた数値からコマンドを作り、プレビュー（まだ書いていない形）を見せ、採用で初めて書く。
 */
import type { OrbitScene } from "./orbit";
import type { FloorGeometry, PlanReport, PlanView } from "./plan";
import { gridLine, type EditChange, type Selection } from "./select";

/** 壁を足す・部屋を分けるときに、同じ操作で一緒に作る点の候補（文書の mm）。`name` は `from` / `to` が使う仮の参照名（採番した `P<n>` に置き換わる）。 */
export interface NewPoint { name: string; x: number; y: number }

/** 画面のコマンド（Rust `cad_plan::edit::Command` の写し。JSON の形は同じ）。変えない項目は null（文書の表記に触らない）。 */
export type EditCommand =
  | { op: "move_point"; floor: string; name: string; x: number; y: number }
  | { op: "move_grid"; axis: "x" | "y"; name: string; at: number }
  | { op: "set_opening"; floor: string; name: string; at: number | null; width: number | null }
  | { op: "set_wall"; floor: string; name: string; thickness: number | null; kind: string | null }
  // 単位 3d: 開口の新設と削除。名前が null なら cad-plan が決める（扉は D<n>、窓は AW<n>）。扉の sill は null。
  | { op: "add_opening"; floor: string; kind: "door" | "window"; wall: string; at: number; width: number; height: number; sill: number | null; name: string | null }
  | { op: "remove_opening"; floor: string; name: string }
  // 単位 3d: 壁の新設と削除。両端は既にある点か、同じ操作で足す新しい点（`points`）。名前が null なら cad-plan が決める（W<n>、点は P<n>）。
  | { op: "add_wall"; floor: string; from: string; to: string; points?: NewPoint[]; kind: "exterior" | "partition"; thickness: number; height: number | null; name: string | null }
  | { op: "remove_wall"; floor: string; name: string }
  // 単位 3d: 部屋を分ける。両端は部屋の輪郭の上の点（既にある点か、`points` で同じ操作で足す辺の上の点）。name は新しい部屋の名前。wall があれば、分けた線に沿った壁も足す（既にあれば足さない）。
  | { op: "split_room"; floor: string; room: string; from: string; to: string; points?: NewPoint[]; name: string; wall: { kind: "exterior" | "partition"; thickness: number } | null };

/** プレビュー: コマンドを当てた後の形（まだ文書に書いていない）。`base_version` = 当てる前の文書の版。 */
export interface PlanPreview {
  document: string;
  base_version: string;
  command: EditCommand;
  /** 履歴に残る見出し（cad-plan の `Command::summary`） */
  summary: string;
  /** 足した開口の名前（cad-plan が決めた名前）。足すプレビューのときだけ。採用した後に、その開口を選ぶ */
  added?: string | null;
  /** 当てた後の文書の検証結果。違反があれば採用できない */
  report: PlanReport;
  floors: { floor: string; geometry: FloorGeometry; svg?: string }[];
  orbit?: OrbitScene | null;
}
export interface PlanPreviewEvent { project_id: string; request_id: string; error: string | null; preview: PlanPreview | null }
/** 採用・取り消し・やり直しの結果。`conflict` = 文書の版が変わっていて書かなかった */
export interface PlanEditEvent { project_id: string; request_id: string; error: string | null; conflict?: boolean }

/** 版の履歴（Rust `cad_plan::store::History` を native が直近だけに絞ったもの）。画面のコマンドも Agent の編集も同じ並び。 */
export interface PlanHistoryEntry { id: string; at_ms: number; actor: "gui" | "agent" | "external"; label: string; version: string }
export interface PlanHistory {
  entries: PlanHistoryEntry[];
  /** いまの版の位置（`entries` の中）。履歴がまだ無ければ entries は空 */
  head: number;
  /** 絞る前の段数 */
  total: number;
  can_undo: boolean;
  can_redo: boolean;
  /** 履歴に記録されていない変更がある（次に書くとき「外部で変更」として記録される） */
  external_change: boolean;
}

/** 同じコマンドか（鍵の順に依らない）。プレビューを作ったコマンドと、今の入力から作ったコマンドを比べる。 */
export const sameCommand = (a: EditCommand, b: EditCommand): boolean => {
  const flat = (c: EditCommand) => JSON.stringify(Object.entries(c).sort(([x], [y]) => x.localeCompare(y)));
  return flat(a) === flat(b);
};

const changed = (next: number | undefined, now: number) => next != null && Number.isFinite(next) && next !== now;

/**
 * 選んだ要素と入れた値からコマンドを作る。変えた項目が無い・要素が文書に無い・部屋（分け方は Agent に頼む）は null。
 * `editPrompt`（Agent に頼む文）と同じ「変えた項目だけ・丸めない」。点は x と y を両方渡す（変えていない軸は今の値）。
 */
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

/**
 * プレビューを当てた view（純関数）。その文書の階の図と値・立体・検証結果だけを差し替え、Agent の図や他の文書はそのまま。
 * プレビューが無い、文書が無い、文書の版がプレビューを作ったときと違う（その間に書き換わった）ときは、元の view を返す。
 */
export function applyPreview(view: PlanView, preview: PlanPreview | null): PlanView {
  if (!preview || !view.documents.some(d => d.path === preview.document && d.version === preview.base_version)) return view;
  return { ...view, documents: view.documents.map(d => d.path === preview.document ? { ...d, floors: preview.floors, orbit: preview.orbit ?? null, report: preview.report, previewing: true } : d) };
}

/** 面積の変化 1 件。`name` が null なら階の外壁の輪の面積。無くなった・増えた部屋は片方が null */
export interface AreaChange { floor: string; name: string | null; before: number | null; after: number | null }
const differs = (a: number | null, b: number | null) => (a == null || b == null ? a !== b : Math.abs(a - b) >= 0.005);

/** 採用前後の検証結果から、面積が変わった部屋と階だけを並べる（純関数）。どちらかが無ければ空 */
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
