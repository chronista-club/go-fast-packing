// 設計記録（design 39 単位 3a）: 図の上で要素を選び、直し方をチャットで頼む。文書は書かない。
import { expect, test } from "bun:test";
import { hitTest, selectionLabel, editPrompt, mentionPrompt, pointInPolygon, type FloorGeometry } from "./select";

// 架空の 1 室（SVG 座標。viewBox 単位は mm、y は下向き）。実案件の図ではない。
const geometry: FloorGeometry = {
  view_box: [0, 0, 6000, 5000],
  // x/y は SVG 座標（当たり判定用）、doc_x/doc_y は文書の mm（y 上向き。相談文に使う）。
  points: [
    { name: "A", x: 1000, y: 4000, doc_x: 0, doc_y: 0 }, { name: "B", x: 5000, y: 4000, doc_x: 4000, doc_y: 0 },
    { name: "C", x: 5000, y: 1000, doc_x: 4000, doc_y: 3000 }, { name: "D", x: 1000, y: 1000, doc_x: 0, doc_y: 3000 },
  ],
  grid: { x: [{ name: "X1", x: 1000 }, { name: "X2", x: 5000 }], y: [{ name: "Y1", y: 4000 }, { name: "Y2", y: 1000 }] },
  walls: [
    { name: "W-S", kind: "exterior", thickness_mm: 120, from: "A", to: "B", axis: [[1000, 4000], [5000, 4000]], polygon: [[1000, 4060], [5000, 4060], [5000, 3940], [1000, 3940]] },
    { name: "W-E", kind: "exterior", thickness_mm: 120, from: "B", to: "C", axis: [[5000, 4000], [5000, 1000]], polygon: [[4940, 4000], [5060, 4000], [5060, 1000], [4940, 1000]] },
  ],
  openings: [
    { name: "D1", kind: "door", wall: "W-S", at_mm: 1500, width_mm: 800, polygon: [[2500, 4060], [3300, 4060], [3300, 3940], [2500, 3940]] },
  ],
  rooms: [
    { name: "居間", use: "ldk", polygon: [[1000, 4000], [5000, 4000], [5000, 1000], [1000, 1000]] },
  ],
};

test("多角形の内外判定（純関数）", () => {
  const square: [number, number][] = [[0, 0], [10, 0], [10, 10], [0, 10]];
  expect(pointInPolygon([5, 5], square)).toBe(true);
  expect(pointInPolygon([15, 5], square)).toBe(false);
  expect(pointInPolygon([0, 5], square)).toBe(true); // 辺の上は内側
});

test("当たり判定は 点 > 開口 > 壁 > 部屋 の順で、どれにも当たらなければ null", () => {
  expect(hitTest(geometry, [1000, 4000])).toEqual({ kind: "point", name: "A" });
  expect(hitTest(geometry, [1040, 4030])).toEqual({ kind: "point", name: "A" }); // 点の近く（半径 60）は点
  expect(hitTest(geometry, [2900, 4000])).toEqual({ kind: "opening", name: "D1" });
  expect(hitTest(geometry, [2000, 4000])).toEqual({ kind: "wall", name: "W-S" });
  expect(hitTest(geometry, [3000, 2500])).toEqual({ kind: "room", name: "居間" });
  expect(hitTest(geometry, [5500, 4500])).toBeNull();
});

test("選んだ要素の見出しは記号と要点を持つ", () => {
  expect(selectionLabel(geometry, { kind: "point", name: "A" })).toBe("点 A（x 0 / y 0 mm）");
  expect(selectionLabel(geometry, { kind: "point", name: "C" })).toBe("点 C（x 4,000 / y 3,000 mm）");
  expect(selectionLabel(geometry, { kind: "wall", name: "W-S" })).toBe("壁 W-S（A → B、exterior、厚さ 120 mm）");
  expect(selectionLabel(geometry, { kind: "opening", name: "D1" })).toBe("開口 D1（door、壁 W-S、位置 1,500 mm、幅 800 mm）");
  expect(selectionLabel(geometry, { kind: "room", name: "居間" })).toBe("部屋 居間（ldk）");
  expect(selectionLabel(geometry, { kind: "point", name: "Z" })).toBe("点 Z（図面文書に見つからない）");
});

test("直し方の相談文は plan_patch と対象・今の値・新しい値を含み、他を変えないと書く", () => {
  const move = editPrompt("1F", geometry, { kind: "point", name: "A" }, { x_mm: 1100, y_mm: 1000 });
  expect(move).toContain("plan_patch");
  expect(move).toContain('point "A"');
  expect(move).toContain("今 x=0 y=0");
  expect(move).toContain("x=1100");
  expect(move).toContain("y=1000");
  expect(move).toContain("他の値は変えない");
  // plan_patch は図を描き直さないので、描き直しまで頼む（古い図に新しい幾何を重ねない）。
  expect(move).toContain("plan_render");
  expect(move!.indexOf("plan_render")).toBeLessThan(move!.indexOf("plan_read"));
  expect(move).toContain("点を共有する壁も一緒に動く");
  const thick = editPrompt("1F", geometry, { kind: "wall", name: "W-S" }, { thickness_mm: 150 });
  expect(thick).toContain('wall "W-S"');
  expect(thick).toContain("thickness=150");
  expect(thick).toContain("120");
  // 変えていない・空欄・図面文書に無い要素では頼めない（null）。値は丸めない。
  expect(editPrompt("1F", geometry, { kind: "wall", name: "W-S" }, { thickness_mm: 120, kind: "exterior" })).toBeNull();
  expect(editPrompt("1F", geometry, { kind: "wall", name: "W-S" }, {})).toBeNull();
  expect(editPrompt("1F", geometry, { kind: "point", name: "Z" }, { x_mm: 1 })).toBeNull();
  expect(editPrompt("1F", geometry, { kind: "point", name: "A" }, { x_mm: 1100.5, y_mm: 0 })).toContain("x=1100.5");
  expect(editPrompt("1F", geometry, { kind: "point", name: "A" }, { x_mm: 1100.5, y_mm: 0 })).not.toContain("y=0 を");
  const open = editPrompt("1F", geometry, { kind: "opening", name: "D1" }, { at_mm: 1700, width_mm: 900 });
  expect(open).toContain('"D1"');
  expect(open).toContain("at=1700");
  expect(open).toContain("width=900");
  expect(open).toContain("開口が壁の端や他の開口に当たらない");
  // 部屋の分割は直接編集（3c）の後半なので、相談文は「どう分けるか」を Agent に委ねる。
  const room = editPrompt("1F", geometry, { kind: "room", name: "居間" }, {});
  expect(room).toContain('room "居間"');
  expect(room).toContain("plan_read");
});

// 単位 3b: 値を変えなくても、選んだ部材をチャットに入れられる（頼みごとは利用者が書く）。
test("部材の参照文は文書・階・記号と今の値だけで、頼みごとを書かない", () => {
  const doc = "GFP/plan.gfp";
  expect(mentionPrompt(doc, "1F", geometry, { kind: "wall", name: "W-S" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）');
  expect(mentionPrompt(doc, "1F", geometry, { kind: "point", name: "C" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · point "C"（今 x=4000 y=3000）');
  expect(mentionPrompt(doc, "1F", geometry, { kind: "opening", name: "D1" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · 開口 "D1"（door、壁 W-S、今 at=1500 width=800）');
  expect(mentionPrompt(doc, "1F", geometry, { kind: "room", name: "居間" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · room "居間"（ldk）');
  // 幾何が無い（平面図が文書より古い・まだ描いていない）ときは名前だけ。値を作らない。
  expect(mentionPrompt(doc, "1F", null, { kind: "wall", name: "W-S" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"');
  expect(mentionPrompt(null, "2F", null, { kind: "room", name: "寝室" })).toBe('[選んだ部材] 階 2F · room "寝室"');
  // 閲覧対象の見出しと違う文書の部材は、そう明記できる。
  expect(mentionPrompt(doc, "1F", geometry, { kind: "room", name: "居間" }, true)).toBe('[選んだ部材] GFP/plan.gfp（閲覧対象とは別の図面文書） · 階 1F · room "居間"（ldk）');
  expect(mentionPrompt(null, "2F", null, { kind: "room", name: "寝室" }, true)).toBe('[選んだ部材] 階 2F · room "寝室"');
  // 図面文書に無い名前（古い選択）は入れない。
  expect(mentionPrompt(doc, "1F", geometry, { kind: "wall", name: "Z" })).toBeNull();
  for (const kind of ["point", "wall", "opening", "room"] as const) {
    const name = { point: "A", wall: "W-S", opening: "D1", room: "居間" }[kind];
    expect(mentionPrompt(doc, "1F", geometry, { kind, name })).not.toMatch(/plan_patch|ください/);
  }
});

test("幾何が無いときの見出しは記号だけ", () => {
  expect(selectionLabel(null, { kind: "wall", name: "W-S" })).toBe("壁 W-S");
  expect(selectionLabel(null, { kind: "room", name: "居間" })).toBe("部屋 居間");
});

// 単位 3c: 通り芯を選んで動かす。通り芯は建物で共有（全階の壁・部屋が動く）。線分と文書の位置は cad-plan が返す。
const withGrid: FloorGeometry = { ...geometry, grid: {
  x: [{ name: "X1", x: 1000, at_mm: 0, line: [[1000, 200], [1000, 4800]] }, { name: "X2", x: 5000, at_mm: 4000, line: [[5000, 200], [5000, 4800]] }],
  y: [{ name: "Y1", y: 4000, at_mm: 0, line: [[200, 4000], [5800, 4000]] }, { name: "Y2", y: 1000, at_mm: 3000, line: [[200, 1000], [5800, 1000]] }],
} };

test("通り芯は線の近くで当たり、点・開口・壁より後、部屋より先", () => {
  // 建物の外（余白）に伸びた線の上。
  expect(hitTest(withGrid, [1030, 300])).toEqual({ kind: "grid_x", name: "X1" });
  expect(hitTest(withGrid, [5600, 1040])).toEqual({ kind: "grid_y", name: "Y2" });
  // 壁の上は壁、点の近くは点（通り芯は壁の芯を通る）。
  expect(hitTest(withGrid, [2000, 4000])).toEqual({ kind: "wall", name: "W-S" });
  expect(hitTest(withGrid, [1000, 4000])).toEqual({ kind: "point", name: "A" });
  // 部屋の中を通る通り芯の上は通り芯。線から離れれば部屋。線分の外（端より先）は当たらない。
  expect(hitTest(withGrid, [3000, 1020])).toEqual({ kind: "grid_y", name: "Y2" });
  expect(hitTest(withGrid, [3000, 2500])).toEqual({ kind: "room", name: "居間" });
  expect(hitTest(withGrid, [1000, 100])).toBeNull();
  // 線分が届いていない通り芯（古い形）は当てない。
  expect(hitTest({ ...geometry, grid: { x: [{ name: "X1", x: 1000 }], y: [] } }, [1000, 300])).toBeNull();
});

test("通り芯は、端の丸い記号の中でも当たる（届いた通り芯だけ）", () => {
  // 単位 3d: 丸い記号は、線の端より先（余白）にある。
  const withBubble: FloorGeometry = { ...geometry, grid: {
    x: [{ name: "X1", x: 1000, at_mm: 0, line: [[1000, 200], [1000, 4800]], bubble: { center: [1000, -150], radius: 320 } }, { name: "X2", x: 5000, at_mm: 4000, line: [[5000, 200], [5000, 4800]] }],
    y: [{ name: "Y2", y: 1000, at_mm: 3000, line: [[200, 1000], [5800, 1000]], bubble: { center: [-150, 1000], radius: 320 } }],
  } };
  expect(hitTest(withBubble, [1000, -150])).toEqual({ kind: "grid_x", name: "X1" });
  expect(hitTest(withBubble, [1200, -350])).toEqual({ kind: "grid_x", name: "X1" });
  expect(hitTest(withBubble, [-400, 1100])).toEqual({ kind: "grid_y", name: "Y2" });
  // 円の外は当たらない。丸い記号が届いていない通り芯は、線だけ。
  expect(hitTest(withBubble, [1000, -480])).toBeNull();
  expect(hitTest(withBubble, [5000, -150])).toBeNull();
});

test("通り芯の見出し・参照・相談文は軸と文書の位置を持ち、全階が動くと書く", () => {
  expect(selectionLabel(withGrid, { kind: "grid_x", name: "X2" })).toBe("通り芯 X2（X 方向、位置 4,000 mm）");
  expect(selectionLabel(withGrid, { kind: "grid_y", name: "Y2" })).toBe("通り芯 Y2（Y 方向、位置 3,000 mm）");
  expect(selectionLabel(withGrid, { kind: "grid_x", name: "X9" })).toBe("通り芯 X9（図面文書に見つからない）");
  expect(mentionPrompt("GFP/plan.gfp", "1F", withGrid, { kind: "grid_x", name: "X2" })).toBe('[選んだ部材] GFP/plan.gfp · 階 1F · grid の x "X2"（今 4000）');
  const move = editPrompt("1F", withGrid, { kind: "grid_y", name: "Y2" }, { grid_mm: 3200 });
  expect(move).toContain('grid の y "Y2"（今 3000）');
  expect(move).toContain("3200");
  expect(move).toContain("plan_patch");
  expect(move).toContain("全階");
  expect(editPrompt("1F", withGrid, { kind: "grid_y", name: "Y2" }, { grid_mm: 3000 })).toBeNull();
  expect(editPrompt("1F", withGrid, { kind: "grid_y", name: "Y2" }, {})).toBeNull();
  expect(editPrompt("1F", withGrid, { kind: "grid_x", name: "X9" }, { grid_mm: 1 })).toBeNull();
});
