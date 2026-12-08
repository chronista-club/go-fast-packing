import { createSignal } from "solid-js";
import type { FloorGeometry, PlanSheet } from "./plan";

export interface ViewerCamera { cx: number; cy: number; zoom: number }

export const ZOOM_MAX = 4;
const FIT_MARGIN = 0.94;

export function fitCamera(size: readonly [number, number], slot: { width: number; height: number }): ViewerCamera {
  const zoom = Math.min(slot.width / size[0], slot.height / size[1]) * FIT_MARGIN;
  return { cx: size[0] / 2, cy: size[1] / 2, zoom: Number.isFinite(zoom) && zoom > 0 ? zoom : 0.01 };
}

export function panCamera(cam: ViewerCamera, dx: number, dy: number): ViewerCamera {
  return { ...cam, cx: cam.cx - dx / cam.zoom, cy: cam.cy - dy / cam.zoom };
}

export function zoomCamera(cam: ViewerCamera, factor: number, at: { x: number; y: number }, min: number): ViewerCamera {
  if (!Number.isFinite(factor) || factor <= 0) return cam;
  const zoom = Math.min(ZOOM_MAX, Math.max(min, cam.zoom * factor));
  const wx = cam.cx + at.x / cam.zoom, wy = cam.cy + at.y / cam.zoom;
  return { cx: wx - at.x / zoom, cy: wy - at.y / zoom, zoom };
}

export type DrawingOrigin = readonly [number | null, number | null];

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

export function rebaseCamera(cam: ViewerCamera, from: DrawingOrigin, to: DrawingOrigin): ViewerCamera {
  const dx = from[0] != null && to[0] != null ? from[0] - to[0] : 0;
  const dy = from[1] != null && to[1] != null ? to[1] - from[1] : 0;
  return dx === 0 && dy === 0 ? cam : { ...cam, cx: cam.cx + dx, cy: cam.cy + dy };
}

type Rgb = [number, number, number];
const channel = (value: number) => Math.min(255, Math.max(0, Math.round(value)));

export function parseColor(css: string): Rgb | null {
  const rgb = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+))?/.exec(css);
  if (rgb && rgb[4] !== undefined && Number(rgb[4]) === 0) return null;
  if (rgb) return [channel(Number(rgb[1])), channel(Number(rgb[2])), channel(Number(rgb[3]))];
  const srgb = /^color\(srgb\s+(-?[\d.]+)\s+(-?[\d.]+)\s+(-?[\d.]+)/.exec(css);
  if (srgb) return [channel(Number(srgb[1]) * 255), channel(Number(srgb[2]) * 255), channel(Number(srgb[3]) * 255)];
  return null;
}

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

export function paintColor(css: string, painter: Painter | null = canvasPainter()): Rgb | null {
  if (!painter || !css) return null;
  try {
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

export function resolveColor(css: string, paint: (css: string) => Rgb | null = paintColor): Rgb {
  return parseColor(css) ?? paint(css) ?? [255, 255, 255];
}

export function showCommand(key: string, rect: { x: number; y: number; width: number; height: number }, dpr: number, cam: ViewerCamera, background: Rgb) {
  return { kind: "plan_gpu", cmd: { op: "show", key, rect: [rect.x, rect.y, rect.width, rect.height], dpr, center: [cam.cx, cam.cy], zoom: cam.zoom, background } };
}

export const hideCommand = () => ({ kind: "plan_gpu", cmd: { op: "hide" } });

export function closesOnEscape(event: KeyboardEvent, doc: Document): boolean {
  if (event.key !== "Escape") return false;
  // WKWebView は、変換中のキー入力に keyCode 229 を付ける（isComposing が false のまま届くことがある）。
  if (event.isComposing || event.keyCode === 229 || event.defaultPrevented) return false;
  const target = event.target as Element | null;
  if (target && typeof target.closest === "function" && target.closest("input, textarea, select, [contenteditable]")) return false;
  return !doc.querySelector("dialog[open]");
}

export function viewerSceneKey(sheet: PlanSheet | null | undefined): string | undefined {
  return sheet?.scene_key && sheet.geometry ? sheet.scene_key : undefined;
}

export const postPlanGpu = (message: object) => window.ipc?.postMessage(JSON.stringify(message));

const [enabled, setEnabled] = createSignal(false);
export const planGpuEnabled = enabled;
let asked = false;
export function askPlanGpu(): void {
  if (asked || typeof window === "undefined") return;
  asked = true;
  window.addEventListener("gfp:plan-gpu", (e) => setEnabled(!!(e as CustomEvent<{ enabled?: boolean }>).detail?.enabled));
  postPlanGpu({ kind: "plan_gpu", cmd: { op: "query" } });
}
