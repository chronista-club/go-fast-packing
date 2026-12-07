/**
 * 開口（扉・窓）の新設と削除（design 39 単位 3d の二切れ目）。すべて純関数。
 *
 * コマンドを図面文書の書き換えに直すのは cad-plan の `edit::apply`（`AddOpening` / `RemoveOpening`）。画面は、押した壁と位置、
 * 欄の寸法からコマンドを作り、3c と同じくプレビューを見せて、採用で初めて書く。名前は cad-plan が決める（扉は D<n>、窓は AW<n>）。
 */
import { DRAG_STEP_MM as STEP_MM, zero } from "./drag";
import type { EditCommand } from "./edit";
import type { FloorGeometry } from "./plan";

export type OpeningKind = "door" | "window";

/** 新しい開口の既定の寸法（mm）。置いた後に欄で直す。扉は腰高を持たない。 */
export const OPENING_DEFAULTS: Record<OpeningKind, { width: number; height: number; sill: number | null }> = {
  door: { width: 780, height: 2000, sill: null },
  window: { width: 1650, height: 1100, sill: 900 },
};


/** 作りかけの新設・削除。`document` と `floor` は、押した図のもの。 */
export type OpeningDraft =
  | { kind: "add"; document: string | null; floor: string; opening: OpeningKind; wall: string; at: number; width: number; height: number; sill: number | null }
  | { kind: "remove"; document: string | null; floor: string; name: string };

/**
 * 壁を押した点（図の座標）から、開口の位置（壁の from から開口の中心までの距離、mm）を決める。
 * 壁の芯は cad-plan が返す `axis`（from → to）。押した点を芯へ写し、10 mm 刻み（ドラッグと同じ）に丸め、
 * 開口が壁からはみ出さないよう、幅の半分より内側の刻みに寄せる（端に寄せた位置も刻みに乗せる。壁の長さが刻みでなくても）。
 * はみ出さずに置ける刻みが無い壁（開口より短い壁など）、形の無い壁、無い壁は null（置けない）。
 */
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

/** 作りかけからコマンドを作る。寸法が数でない・正でない間は null（窓の腰高は 0 以上）。扉の腰高は渡さない。 */
export function openingCommand(draft: OpeningDraft): EditCommand | null {
  if (draft.kind === "remove") return { op: "remove_opening", floor: draft.floor, name: draft.name };
  if (!Number.isFinite(draft.at) || draft.at < 0 || !positive(draft.width) || !positive(draft.height)) return null;
  const sill = draft.opening === "window" ? draft.sill : null;
  if (draft.opening === "window" && !(sill != null && Number.isFinite(sill) && sill >= 0)) return null;
  return { op: "add_opening", floor: draft.floor, kind: draft.opening, wall: draft.wall, at: draft.at, width: draft.width, height: draft.height, sill, name: null };
}
