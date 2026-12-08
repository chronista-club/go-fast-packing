import type { FloorGeometry } from "./plan";
import { gridLine, type EditChange, type Selection } from "./select";

export const DRAG_THRESHOLD_PX = 4;
export const DRAG_STEP_MM = 10;

export function mmPerPixel(viewBox: readonly [number, number, number, number], box: { width: number; height: number } | null): number | null {
  if (!box || !(box.width > 0) || !(box.height > 0) || !(viewBox[2] > 0) || !(viewBox[3] > 0)) return null;
  return Math.max(viewBox[2] / box.width, viewBox[3] / box.height);
}

export function clientToViewBox(viewBox: readonly [number, number, number, number], rect: { left: number; top: number; width: number; height: number }, scale: number, [x, y]: readonly [number, number]): [number, number] {
  return [
    viewBox[0] + (x - rect.left) * scale - (rect.width * scale - viewBox[2]) / 2,
    viewBox[1] + (y - rect.top) * scale - (rect.height * scale - viewBox[3]) / 2,
  ];
}

export const DRAG_LABEL_FONT_PX = 13;
const LABEL_GAP_PX = 14;

export function dragLabelPlace(viewBox: readonly [number, number, number, number], scale: number, [x, y]: readonly [number, number]): { x: number; y: number; anchor: "start" | "end" } {
  const gap = LABEL_GAP_PX * scale;
  const right = x > viewBox[0] + viewBox[2] * 0.6;
  const above = y - gap - DRAG_LABEL_FONT_PX * scale * 1.25 >= viewBox[1];
  return { x: right ? x - gap : x + gap, y: above ? y - gap : y + gap + DRAG_LABEL_FONT_PX * scale * 1.25, anchor: right ? "end" : "start" };
}

export const zero = (v: number) => v + 0;

export const isDrag = ([dx, dy]: readonly [number, number]): boolean => Math.hypot(dx, dy) >= DRAG_THRESHOLD_PX;

export type DragTarget =
  | { kind: "grid_x" | "grid_y"; name: string; at: number }
  | { kind: "point"; name: string; x: number; y: number }
  | { kind: "opening"; name: string; at: number; along: [number, number] };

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
      const unit = (v: number) => zero(Math.round((v / length) * 1e6) / 1e6);
      return length > 0 ? { kind: "opening", name: sel.name, at: o.at_mm, along: [unit(x2 - x1), unit(y2 - y1)] } : null;
    }
    default:
      return null;
  }
}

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

export function hasChange(target: DragTarget, change: EditChange): boolean {
  switch (target.kind) {
    case "grid_x": case "grid_y": return change.grid_mm != null && change.grid_mm !== target.at;
    case "point": return (change.x_mm != null && change.x_mm !== target.x) || (change.y_mm != null && change.y_mm !== target.y);
    case "opening": return change.at_mm != null && change.at_mm !== target.at;
  }
}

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

export function dragLabel(target: DragTarget, change: EditChange): string {
  switch (target.kind) {
    case "grid_x": case "grid_y": return `通り芯 ${target.name}: ${fromTo(target.at, change.grid_mm)} mm`;
    case "point": {
      const parts = [change.x_mm != null ? `x ${fromTo(target.x, change.x_mm)}` : null, change.y_mm != null ? `y ${fromTo(target.y, change.y_mm)}` : null].filter(Boolean);
      return `点 ${target.name}: ${parts.length ? parts.join(" / ") : `x ${mm(target.x)} / y ${mm(target.y)}`} mm`;
    }
    case "opening": return `開口 ${target.name}: 位置 ${fromTo(target.at, change.at_mm)} mm`;
  }
}
