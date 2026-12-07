/**
 * design 42: 平面図を大きく開く表示域。図は native の GPU の描画面が描き、画面は表示域の場所とカメラを伝える。
 * ここはカメラの計算と、native とのやり取りの形（純関数）、それに「GPU の表示域が使えるか」の状態。
 */
import { createSignal } from "solid-js";
import type { FloorGeometry, PlanSheet } from "./plan";

/** 表示域の中心にくる図面の点（mm、図の左上から）と、拡大率（1 mm が CSS px いくつか）。 */
export interface ViewerCamera { cx: number; cy: number; zoom: number }

/** これより大きくは拡大しない（1 mm = 4 CSS px）。 */
export const ZOOM_MAX = 4;
/** 全体を収めるときに、まわりに残す余白の割合。 */
const FIT_MARGIN = 0.94;

/** 図の全体が表示域に収まるカメラ。図の中心を表示域の中心に置く。 */
export function fitCamera(size: readonly [number, number], slot: { width: number; height: number }): ViewerCamera {
  const zoom = Math.min(slot.width / size[0], slot.height / size[1]) * FIT_MARGIN;
  return { cx: size[0] / 2, cy: size[1] / 2, zoom: Number.isFinite(zoom) && zoom > 0 ? zoom : 0.01 };
}

/** 図を、指の動いた分（CSS px）だけ動かす。 */
export function panCamera(cam: ViewerCamera, dx: number, dy: number): ViewerCamera {
  return { ...cam, cx: cam.cx - dx / cam.zoom, cy: cam.cy - dy / cam.zoom };
}

/** `at`（表示域の中心からの CSS px）が指している図面の点を動かさずに、拡大率を `factor` 倍にする。`min`〜`ZOOM_MAX` で止める。 */
export function zoomCamera(cam: ViewerCamera, factor: number, at: { x: number; y: number }, min: number): ViewerCamera {
  if (!Number.isFinite(factor) || factor <= 0) return cam;
  const zoom = Math.min(ZOOM_MAX, Math.max(min, cam.zoom * factor));
  const wx = cam.cx + at.x / cam.zoom, wy = cam.cy + at.y / cam.zoom;
  return { cx: wx - at.x / zoom, cy: wy - at.y / zoom, zoom };
}

/** 図の原点（図の座標の 0, 0）が、図面文書のどこに当たるか（文書の mm）。分からない向きは null。 */
export type DrawingOrigin = readonly [number | null, number | null];

/**
 * 図の原点が図面文書のどこに当たるかを、幾何から求める。
 * 図の座標は、x が「文書の x − 原点の x」、y が「原点の y − 文書の y」（図は y 下向き、文書は y 上向き）。
 * 原点は、図に描いた範囲で決まる。図が左や上へ広がると動く。通り芯か名前付きの点が 1 つあれば分かる。
 */
export function drawingOrigin(geometry: FloorGeometry | null | undefined): DrawingOrigin {
  if (!geometry) return [null, null];
  if (geometry.origin && Number.isFinite(geometry.origin[0]) && Number.isFinite(geometry.origin[1])) {
    return [geometry.origin[0], geometry.origin[1]];
  }
  const point = geometry.points[0];
  const gx = geometry.grid.x.find(g => g.at_mm != null);
  const gy = geometry.grid.y.find(g => g.at_mm != null);
  return [
    gx ? gx.at_mm! - gx.x : point ? point.doc_x - point.x : null,
    gy ? gy.at_mm! + gy.y : point ? point.doc_y + point.y : null,
  ];
}

/** 図の原点が `from` から `to` へ動いたとき、同じ場所を見続けるカメラ。原点が分からない向きは動かさない。 */
export function rebaseCamera(cam: ViewerCamera, from: DrawingOrigin, to: DrawingOrigin): ViewerCamera {
  const dx = from[0] != null && to[0] != null ? from[0] - to[0] : 0;
  const dy = from[1] != null && to[1] != null ? to[1] - from[1] : 0;
  return dx === 0 && dy === 0 ? cam : { ...cam, cx: cam.cx + dx, cy: cam.cy + dy };
}

type Rgb = [number, number, number];
const channel = (value: number) => Math.min(255, Math.max(0, Math.round(value)));

/** CSS の色の表記（`rgb()` / `rgba()` / `color(srgb …)`）を sRGB の 8 bit に読む。それ以外の表記と、透明は null。 */
export function parseColor(css: string): Rgb | null {
  const rgb = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+))?/.exec(css);
  // 透明（色が決まっていない要素の既定値 `rgba(0, 0, 0, 0)`）を黒として読まない。
  if (rgb && rgb[4] !== undefined && Number(rgb[4]) === 0) return null;
  // 範囲の外の値は 0〜255 に収める（native は 0〜255 の整数しか読まない）。
  if (rgb) return [channel(Number(rgb[1])), channel(Number(rgb[2])), channel(Number(rgb[3]))];
  const srgb = /^color\(srgb\s+(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)/.exec(css);
  if (srgb) return [channel(Number(srgb[1]) * 255), channel(Number(srgb[2]) * 255), channel(Number(srgb[3]) * 255)];
  return null;
}

/** 色を塗って読み戻すのに使う、canvas の 2D の描画先のうち、ここで使う部分。 */
interface Painter {
  fillStyle: string | CanvasGradient | CanvasPattern;
  fillRect(x: number, y: number, w: number, h: number): void;
  getImageData(x: number, y: number, w: number, h: number): { data: ArrayLike<number> };
}

function canvasPainter(): Painter | null {
  try {
    return typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
  } catch {
    return null;
  }
}

/**
 * 1 画素の canvas に塗らせて、色を sRGB の 8 bit に解く（`oklch()` など、文字列からは読めない表記のため）。
 * 読めなかったときと、透明のときは null。`painter` は検査で差し替える。
 */
export function paintColor(css: string, painter: Painter | null = canvasPainter()): Rgb | null {
  if (!painter || !css) return null;
  try {
    // 読めない表記を入れても fillStyle は変わらない。目印の色が残っていたら、読めなかったと分かる。
    const untouched = "#010203";
    painter.fillStyle = untouched;
    painter.fillStyle = css;
    if (painter.fillStyle === untouched) return null;
    painter.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = Array.from(painter.getImageData(0, 0, 1, 1).data);
    return a === 0 ? null : [r, g, b];
  } catch {
    return null;
  }
}

/** 色を sRGB の 8 bit にする。表記から読めなければ `paint` に解かせ、それも無理なら白。 */
export function resolveColor(css: string, paint: (css: string) => Rgb | null = paintColor): Rgb {
  return parseColor(css) ?? paint(css) ?? [255, 255, 255];
}

/** 「この図を、ここに、このカメラで描く」。位置と大きさは WebView の左上からの CSS px。 */
export function showCommand(key: string, rect: { x: number; y: number; width: number; height: number }, dpr: number, cam: ViewerCamera, background: Rgb) {
  return { kind: "plan_gpu", cmd: { op: "show", key, rect: [rect.x, rect.y, rect.width, rect.height], dpr, center: [cam.cx, cam.cy], zoom: cam.zoom, background } };
}

export const hideCommand = () => ({ kind: "plan_gpu", cmd: { op: "hide" } });

/**
 * この Escape で、表示域を閉じてよいか。
 * ほかの操作の Escape では閉じない。日本語入力の変換の取り消し、ほかの部品が処理済みの Escape、
 * 入力欄での Escape（名前の変更の取り消しなど）、開いている dialog を閉じる Escape。
 */
export function closesOnEscape(event: KeyboardEvent, doc: Document): boolean {
  if (event.key !== "Escape") return false;
  // WKWebView は、変換中のキー入力に keyCode 229 を付ける（isComposing が false のまま届くことがある）。
  if (event.isComposing || event.keyCode === 229 || event.defaultPrevented) return false;
  const target = event.target as Element | null;
  if (target && typeof target.closest === "function" && target.closest("input, textarea, select, [contenteditable]")) return false;
  return !doc.querySelector("dialog[open]");
}

/** 大きく開ける図なら、native の図の鍵を返す。今の文書と合っている図（幾何が付いた図）だけ。 */
export function viewerSceneKey(sheet: PlanSheet | null | undefined): string | undefined {
  return sheet?.scene_key && sheet.geometry ? sheet.scene_key : undefined;
}

export const postPlanGpu = (message: object) => window.ipc?.postMessage(JSON.stringify(message));

const [enabled, setEnabled] = createSignal(false);
/** GPU の表示域が使えるか（native が答えるまでは false）。 */
export const planGpuEnabled = enabled;
let asked = false;
/** native に、GPU の表示域が使えるかを 1 回だけ尋ねる。答えは `gfp:plan-gpu` で届く。 */
export function askPlanGpu(): void {
  if (asked || typeof window === "undefined") return;
  asked = true;
  window.addEventListener("gfp:plan-gpu", (e) => setEnabled(!!(e as CustomEvent<{ enabled?: boolean }>).detail?.enabled));
  postPlanGpu({ kind: "plan_gpu", cmd: { op: "query" } });
}
