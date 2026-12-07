/**
 * 図の上でのドラッグ（design 39 単位 3d の一切れ目）。すべて純関数。
 *
 * ドラッグで作るのは、数値の欄に入れるのと同じ「新しい値」（`EditChange`）。コマンドにするのは `edit.ts` の `commandFor`、
 * 図面文書に書くのは、プレビューを見て採用したときだけ（単位 3c と同じ）。
 * 動かした量は図の座標（viewBox 単位 = mm、y は下向き）で受ける。図の原点は使わない（今の値に、動かした量を足す）。
 */
import type { FloorGeometry } from "./plan";
import { gridLine, type EditChange, type Selection } from "./select";

/** ドラッグと見なす動き（CSS px）。これ未満はクリックのまま（選ぶだけ）。 */
export const DRAG_THRESHOLD_PX = 4;
/** ドラッグで決める値の刻み（mm）。細かい値は数値の欄で入れる。 */
export const DRAG_STEP_MM = 10;

/**
 * 図の 1 px（CSS px）が何 mm か。層は図と同じ `xMidYMid meet` で箱に重ねるので、縦横の大きい方で決まる。
 * 箱の大きさが分からない（まだ測れていない）・図の大きさが正でないなら null（動かせない）。
 */
export function mmPerPixel(viewBox: readonly [number, number, number, number], box: { width: number; height: number } | null): number | null {
  if (!box || !(box.width > 0) || !(box.height > 0) || !(viewBox[2] > 0) || !(viewBox[3] > 0)) return null;
  return Math.max(viewBox[2] / box.width, viewBox[3] / box.height);
}

/**
 * 画面の点（clientX / clientY）を、図の座標にする。`rect` は層の箱（画面の座標）、`scale` は `mmPerPixel`。
 * 図は箱の中央に収まるので、箱の比率が図と違う分の余白を引く。
 */
export function clientToViewBox(viewBox: readonly [number, number, number, number], rect: { left: number; top: number; width: number; height: number }, scale: number, [x, y]: readonly [number, number]): [number, number] {
  return [
    viewBox[0] + (x - rect.left) * scale - (rect.width * scale - viewBox[2]) / 2,
    viewBox[1] + (y - rect.top) * scale - (rect.height * scale - viewBox[3]) / 2,
  ];
}

/** 見出しの文字の大きさと、指からの離れ（CSS px）。 */
export const DRAG_LABEL_FONT_PX = 13;
const LABEL_GAP_PX = 14;

/**
 * ドラッグ中の見出しを置く場所（図の座標）。指の右上に出す。図の右寄りでは左へ、上の端では下へ寄せる（層の外にはみ出すと切れる）。
 */
export function dragLabelPlace(viewBox: readonly [number, number, number, number], scale: number, [x, y]: readonly [number, number]): { x: number; y: number; anchor: "start" | "end" } {
  const gap = LABEL_GAP_PX * scale;
  const right = x > viewBox[0] + viewBox[2] * 0.6;
  const above = y - gap - DRAG_LABEL_FONT_PX * scale * 1.25 >= viewBox[1];
  return { x: right ? x - gap : x + gap, y: above ? y - gap : y + gap + DRAG_LABEL_FONT_PX * scale * 1.25, anchor: right ? "end" : "start" };
}

/** 負の 0 を 0 にする（文書や欄に -0 と出さない）。 */
export const zero = (v: number) => v + 0;

/** 押してからの動き（CSS px）が、ドラッグと見なす量に達したか。 */
export const isDrag = ([dx, dy]: readonly [number, number]): boolean => Math.hypot(dx, dy) >= DRAG_THRESHOLD_PX;

/**
 * ドラッグで動かす要素と、今の値（文書の mm）。開口の `along` は、壁の from から to へ向かう単位ベクトル（図の座標）。
 * 開口の向きは、開口の多角形の最初の辺から取る（cad-plan の帯は j1 → j2 の辺から始まり、j1 → j2 は壁の from → to の向き）。
 * 壁の端の点は引かない。幾何の `points` には文書の点ノードしか入らず、通り芯の交点（"X1/Y1"）を結ぶ壁では見つからないため。
 */
export type DragTarget =
  | { kind: "grid_x" | "grid_y"; name: string; at: number }
  | { kind: "point"; name: string; x: number; y: number }
  | { kind: "opening"; name: string; at: number; along: [number, number] };

/**
 * 選んだ要素をドラッグで動かせるなら、その今の値。動かせなければ null。
 * 動かせるのは、位置が分かる通り芯・点・開口。壁と部屋、図面文書に無い名前、壁の向きが決まらない開口は動かせない。
 */
export function dragTarget(g: FloorGeometry, sel: Selection): DragTarget | null {
  switch (sel.kind) {
    case "grid_x": case "grid_y": {
      const at = gridLine(g, sel)?.at_mm;
      return at != null ? { kind: sel.kind, name: sel.name, at } : null;
    }
    case "point": {
      const p = g.points.find(p => p.name === sel.name);
      return p ? { kind: "point", name: sel.name, x: p.doc_x, y: p.doc_y } : null;
    }
    case "opening": {
      const o = g.openings.find(o => o.name === sel.name);
      if (!o || o.polygon.length < 2) return null;
      const [[x1, y1], [x2, y2]] = o.polygon;
      const length = Math.hypot(x2 - x1, y2 - y1);
      // 座標は小数 1 桁に丸めて届くので、向きも丸める（[0.99999, 0] を [1, 0] に）。
      const unit = (v: number) => zero(Math.round((v / length) * 1e6) / 1e6);
      return length > 0 ? { kind: "opening", name: sel.name, at: o.at_mm, along: [unit(x2 - x1), unit(y2 - y1)] } : null;
    }
    default:
      return null;
  }
}

/**
 * 動かした量（図の座標、mm。y は下向き）から、新しい値を作る。数値の欄と同じ形で返す。`scale` は図の 1 px が何 mm か（`mmPerPixel`）。
 * 通り芯は軸の向きだけ、開口は壁に沿った分だけ数える。文書の y は上向きなので、図の下向きは値が減る。
 * 値は刻みに丸める。その向きに画面で 4 px（ドラッグと見なす量）も動かしていなければ、その値は渡さない
 * （横へ動かす途中の縦のぶれで、もう一方の値を変えない。欄に打ってある値も残す。図が縮んで見えていると、1 px のぶれでも数十 mm になる）。
 */
export function dragChange(target: DragTarget, [dx, dy]: readonly [number, number], scale: number): EditChange {
  const moved = (now: number, by: number) => (Math.abs(by) < DRAG_THRESHOLD_PX * scale ? undefined : zero(Math.round((now + by) / DRAG_STEP_MM) * DRAG_STEP_MM));
  const only = (change: EditChange) => Object.fromEntries(Object.entries(change).filter(([, v]) => v !== undefined)) as EditChange;
  switch (target.kind) {
    case "grid_x": return only({ grid_mm: moved(target.at, dx) });
    case "grid_y": return only({ grid_mm: moved(target.at, -dy) });
    case "point": return only({ x_mm: moved(target.x, dx), y_mm: moved(target.y, -dy) });
    case "opening": return only({ at_mm: moved(target.at, dx * target.along[0] + dy * target.along[1]) });
  }
}

/** 新しい値が、今の値と違うか（ドラッグしても値が変わらなければ、何も頼まない）。 */
export function hasChange(target: DragTarget, change: EditChange): boolean {
  switch (target.kind) {
    case "grid_x": case "grid_y": return change.grid_mm != null && change.grid_mm !== target.at;
    case "point": return (change.x_mm != null && change.x_mm !== target.x) || (change.y_mm != null && change.y_mm !== target.y);
    case "opening": return change.at_mm != null && change.at_mm !== target.at;
  }
}

/** 仮に示す図形を、今の位置からどれだけずらすか（図の座標）。丸めた後の値に合わせる。 */
export function dragOffset(target: DragTarget, change: EditChange): [number, number] {
  switch (target.kind) {
    case "grid_x": return [zero((change.grid_mm ?? target.at) - target.at), 0];
    case "grid_y": return [0, zero(target.at - (change.grid_mm ?? target.at))];
    case "point": return [zero((change.x_mm ?? target.x) - target.x), zero(target.y - (change.y_mm ?? target.y))];
    case "opening": {
      const by = (change.at_mm ?? target.at) - target.at;
      return [zero(by * target.along[0]), zero(by * target.along[1])];
    }
  }
}

const mm = (v: number) => v.toLocaleString("ja-JP", { maximumFractionDigits: 3 });
const fromTo = (now: number, next: number | undefined) => (next == null || next === now ? mm(now) : `${mm(now)} → ${mm(next)}`);

/** ドラッグ中の見出し。今の値と新しい値を並べる（変わらない値は 1 つだけ）。 */
export function dragLabel(target: DragTarget, change: EditChange): string {
  switch (target.kind) {
    case "grid_x": case "grid_y": return `通り芯 ${target.name}: ${fromTo(target.at, change.grid_mm)} mm`;
    case "point": {
      // 動かしていない向きは出さない（離すと欄に打ってある値で頼むので、今の値を「そのまま」と見せない）。どちらも動かしていなければ今の値。
      const parts = [change.x_mm != null ? `x ${fromTo(target.x, change.x_mm)}` : null, change.y_mm != null ? `y ${fromTo(target.y, change.y_mm)}` : null].filter(Boolean);
      return `点 ${target.name}: ${parts.length ? parts.join(" / ") : `x ${mm(target.x)} / y ${mm(target.y)}`} mm`;
    }
    case "opening": return `開口 ${target.name}: 位置 ${fromTo(target.at, change.at_mm)} mm`;
  }
}
