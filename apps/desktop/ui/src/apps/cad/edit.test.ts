// 設計記録（design 39 単位 3c）: 画面のコマンドで図面文書を直す。プレビューしてから採用し、履歴で何段でも戻せる。
import { expect, test } from "bun:test";
import { applyPreview, areaChanges, commandFor, type PlanPreview } from "./edit";
import type { FloorGeometry } from "./select";
import type { PlanReport, PlanView } from "./plan";

// 架空の 1 室（select.test.ts と同じ形）。実案件の図ではない。
const geometry: FloorGeometry = {
  view_box: [0, 0, 6000, 5000],
  points: [{ name: "A", x: 1000, y: 4000, doc_x: 0, doc_y: 0 }, { name: "B", x: 5000, y: 4000, doc_x: 4000, doc_y: 0 }],
  grid: { x: [], y: [] },
  walls: [{ name: "W-S", kind: "exterior", thickness_mm: 120, from: "A", to: "B", axis: [[1000, 4000], [5000, 4000]], polygon: [[1000, 4060], [5000, 4060], [5000, 3940], [1000, 3940]] }],
  openings: [{ name: "D1", kind: "door", wall: "W-S", at_mm: 1500, width_mm: 800, polygon: [[2500, 4060], [3300, 4060], [3300, 3940], [2500, 3940]] }],
  rooms: [{ name: "居間", use: "ldk", polygon: [[1000, 4000], [5000, 4000], [5000, 1000], [1000, 1000]] }],
};

test("コマンドは変えた項目だけを持ち、変えていない・空欄・文書に無い要素では作らない", () => {
  // 点: x と y を両方渡す（変えていない軸は今の値）。値は丸めない。
  expect(commandFor("1F", geometry, { kind: "point", name: "A" }, { x_mm: 1100.5, y_mm: 0 })).toEqual({ op: "move_point", floor: "1F", name: "A", x: 1100.5, y: 0 });
  expect(commandFor("1F", geometry, { kind: "point", name: "A" }, { x_mm: undefined, y_mm: 300 })).toEqual({ op: "move_point", floor: "1F", name: "A", x: 0, y: 300 });
  expect(commandFor("1F", geometry, { kind: "point", name: "A" }, { x_mm: 0, y_mm: 0 })).toBeNull();
  // 壁: 変えた項目だけ。変えていない項目は null（文書の表記に触らない）。
  expect(commandFor("1F", geometry, { kind: "wall", name: "W-S" }, { thickness_mm: 150, kind: "exterior" })).toEqual({ op: "set_wall", floor: "1F", name: "W-S", thickness: 150, kind: null });
  expect(commandFor("1F", geometry, { kind: "wall", name: "W-S" }, { thickness_mm: 120, kind: "partition" })).toEqual({ op: "set_wall", floor: "1F", name: "W-S", thickness: null, kind: "partition" });
  expect(commandFor("1F", geometry, { kind: "wall", name: "W-S" }, { thickness_mm: 120, kind: "exterior" })).toBeNull();
  expect(commandFor("1F", geometry, { kind: "wall", name: "W-S" }, {})).toBeNull();
  // 開口。
  expect(commandFor("1F", geometry, { kind: "opening", name: "D1" }, { at_mm: 1700, width_mm: 800 })).toEqual({ op: "set_opening", floor: "1F", name: "D1", at: 1700, width: null });
  expect(commandFor("1F", geometry, { kind: "opening", name: "D1" }, { at_mm: 1500, width_mm: 900 })).toEqual({ op: "set_opening", floor: "1F", name: "D1", at: null, width: 900 });
  // 通り芯: 軸は選んだ種類から。
  const grid: FloorGeometry = { ...geometry, grid: { x: [{ name: "X2", x: 5000, at_mm: 4000, line: [[5000, 200], [5000, 4800]] }], y: [{ name: "Y2", y: 1000, at_mm: 3000, line: [[200, 1000], [5800, 1000]] }] } };
  expect(commandFor("1F", grid, { kind: "grid_x", name: "X2" }, { grid_mm: 4100.5 })).toEqual({ op: "move_grid", axis: "x", name: "X2", at: 4100.5 });
  expect(commandFor("1F", grid, { kind: "grid_y", name: "Y2" }, { grid_mm: 2800 })).toEqual({ op: "move_grid", axis: "y", name: "Y2", at: 2800 });
  expect(commandFor("1F", grid, { kind: "grid_y", name: "Y2" }, { grid_mm: 3000 })).toBeNull();
  expect(commandFor("1F", grid, { kind: "grid_x", name: "Y2" }, { grid_mm: 1 })).toBeNull();
  // 文書に無い名前、部屋（分け方は Agent に頼む）は作らない。
  expect(commandFor("1F", geometry, { kind: "point", name: "Z" }, { x_mm: 1 })).toBeNull();
  expect(commandFor("1F", geometry, { kind: "room", name: "居間" }, {})).toBeNull();
});

const report = (rooms: [string, number][], floor_area: number | null = 12): PlanReport => ({ errors: [], warnings: [], floors: [{
  name: "1F", floor_area_m2: floor_area, rooms_area_m2: rooms.reduce((sum, [, a]) => sum + a, 0),
  rooms: rooms.map(([name, area_m2]) => ({ name, use: null, area_m2, floor_area: true })), spans_x: [], spans_y: [], underlay: null, sketch_lines: 0,
}] });

test("プレビューは、その文書の階の図・値・立体・検証結果だけを差し替える（純関数）", () => {
  const view: PlanView = { documents: [
    { path: "GFP/plan-before.gfp", mtime_ms: 1, sheets: [], report: report([["居間", 9]]) },
    { path: "GFP/plan.gfp", mtime_ms: 5, version: "v1", sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg: "<svg/>", geometry }], report: report([["居間", 12]]), floors: [{ floor: "1F", geometry }] },
  ], error: null };
  const moved = { ...geometry, points: geometry.points.map(p => p.name === "A" ? { ...p, doc_x: 1100 } : p) };
  const preview: PlanPreview = { document: "GFP/plan.gfp", base_version: "v1", command: { op: "move_point", floor: "1F", name: "A", x: 1100, y: 0 }, summary: "x",
    report: report([["居間", 8.7]]), floors: [{ floor: "1F", geometry: moved, svg: "<svg>preview</svg>" }], orbit: null };
  const shown = applyPreview(view, preview);
  expect(shown.documents[0]).toBe(view.documents[0]); // 他の文書はそのまま
  expect(shown.documents[1].floors).toEqual(preview.floors);
  expect(shown.documents[1].report).toEqual(preview.report);
  expect(shown.documents[1].sheets).toEqual(view.documents[1].sheets); // Agent の図は残す（下図の STEP が使う）
  expect(shown.documents[1].version).toBe("v1");
  // プレビューを当てた文書には印が付く（図面パネルが「まだ書いていない形」と言うため）。他の文書には付かない。
  expect(shown.documents[1].previewing).toBe(true);
  expect(shown.documents[0].previewing).toBeUndefined();
  // プレビューが無い・別の版の文書に対するプレビューは当てない（文書が変わったら古いプレビューを見せない）。
  expect(applyPreview(view, null)).toBe(view);
  expect(applyPreview(view, { ...preview, base_version: "v0" })).toBe(view);
  expect(applyPreview(view, { ...preview, document: "GFP/other.gfp" })).toBe(view);
});

test("面積の変化は、変わった部屋と階の合計だけを並べる", () => {
  const before = report([["居間", 12], ["和室", 6], ["玄関", 2]], 20);
  const after = report([["居間", 10.7], ["和室", 6], ["納戸", 1.3]], 18);
  expect(areaChanges(before, after)).toEqual([
    { floor: "1F", name: "居間", before: 12, after: 10.7 },
    { floor: "1F", name: "玄関", before: 2, after: null },
    { floor: "1F", name: "納戸", before: null, after: 1.3 },
    { floor: "1F", name: null, before: 20, after: 18 }, // 階の外壁の輪の面積
  ]);
  // 変わっていなければ空。丸め誤差（0.005 ㎡ 未満）は変化としない。
  expect(areaChanges(before, before)).toEqual([]);
  expect(areaChanges(before, report([["居間", 12.004], ["和室", 6], ["玄関", 2]], 20))).toEqual([]);
  // 検証結果が無い（読めない文書）ときは空。
  expect(areaChanges(null, after)).toEqual([]);
});
