// design 39 単位 3d（一切れ目）: 図の上でのドラッグ。動かした量から新しい値を作る計算を、純関数で確かめる。
import { expect, test } from "bun:test";
import { clientToViewBox, DRAG_STEP_MM, DRAG_THRESHOLD_PX, dragChange, dragLabel, dragLabelPlace, dragOffset, dragTarget, hasChange, isDrag, mmPerPixel } from "./drag";
import type { FloorGeometry } from "./plan";

// 文書の x = 図の x − 400、文書の y = 8400 − 図の y（y は逆向き）。
const geometry: FloorGeometry = {
  view_box: [0, 0, 12000, 9000],
  points: [
    { name: "a", x: 400, y: 8400, doc_x: 0, doc_y: 0 },
    { name: "b", x: 4040, y: 8400, doc_x: 3640, doc_y: 0 },
    { name: "c", x: 4040, y: 4760, doc_x: 3640, doc_y: 3640 },
    { name: "odd", x: 1310.5, y: 7489.5, doc_x: 910.5, doc_y: 910.5 },
  ],
  grid: {
    x: [{ name: "X2", x: 2220, at_mm: 1820, line: [[2220, 400], [2220, 8800]] }, { name: "X9", x: 9000 }],
    y: [{ name: "Y2", y: 6580, at_mm: 1820, line: [[100, 6580], [11000, 6580]] }],
  },
  walls: [
    { name: "w1", kind: "exterior", thickness_mm: 150, from: "a", to: "b", axis: [[400, 8400], [4040, 8400]], polygon: [] },
    { name: "w2", kind: "exterior", thickness_mm: 150, from: "b", to: "c", axis: [[4040, 8400], [4040, 4760]], polygon: [] },
    { name: "lost", kind: "partition", thickness_mm: 100, from: "a", to: "zz", axis: [[400, 8400], [400, 8400]], polygon: [] },
    { name: "zero", kind: "partition", thickness_mm: 100, from: "a", to: "a", axis: [[400, 8400], [400, 8400]], polygon: [] },
  ],
  openings: [
    // 開口の多角形は cad-plan の帯: 最初の辺が、壁の from から to へ向かう向き（図の座標）。
    { name: "d1", kind: "door", wall: "w1", at_mm: 1200, width_mm: 800, polygon: [[1200, 8323], [2000, 8323], [2000, 8477], [1200, 8477]] },
    { name: "win", kind: "window", wall: "w2", at_mm: 1000, width_mm: 1600, polygon: [[4117, 7400], [4117, 5800], [3963, 5800], [3963, 7400]] },
    // 通り芯の交点を結ぶ壁（ふつうの書き方）。幾何の points には交点が入らないので、壁の端の点は引けない。
    { name: "AW1", kind: "window", wall: "EW-S", at_mm: 1820, width_mm: 1690, polygon: [[1375.1, 8321.1], [3064.9, 8321.1], [3064.9, 8478.9], [1375.1, 8478.9]] },
    { name: "o-zero", kind: "door", wall: "zero", at_mm: 500, width_mm: 700, polygon: [[500, 500], [500, 500], [500, 600], [500, 600]] },
    { name: "o-noshape", kind: "door", wall: "w1", at_mm: 500, width_mm: 700, polygon: [] },
  ],
  rooms: [{ name: "LDK", use: "居間", polygon: [] }],
};

test("図の 1 px が何 mm かは、図を箱に収める向き（縦横の大きい方）で決まる", () => {
  // 幅で決まる: 12000 mm を 600 px に。
  expect(mmPerPixel([0, 0, 12000, 9000], { width: 600, height: 900 })).toBe(20);
  // 高さで決まる: 9000 mm を 300 px に。
  expect(mmPerPixel([0, 0, 12000, 9000], { width: 600, height: 300 })).toBe(30);
  // 箱の大きさが分からない間は、動かせない。
  expect(mmPerPixel([0, 0, 12000, 9000], null)).toBeNull();
  expect(mmPerPixel([0, 0, 12000, 9000], { width: 0, height: 300 })).toBeNull();
  expect(mmPerPixel([0, 0, 0, 9000], { width: 600, height: 300 })).toBeNull();
});

test("画面の点を図の座標にする。箱の比率が図と違う分の余白は、中央寄せで引く", () => {
  // 箱と図の比率が同じ: 余白なし。層の左上は (100, 50)。
  expect(clientToViewBox([0, 0, 12000, 9000], { left: 100, top: 50, width: 600, height: 450 }, 20, [220, 300])).toEqual([2400, 5000]);
  // 箱が横に長い（600 × 300 px、1 px = 30 mm）: 図の幅は 400 px 分で、左右に 100 px ずつ余白。
  expect(clientToViewBox([0, 0, 12000, 9000], { left: 0, top: 0, width: 600, height: 300 }, 30, [100, 0])).toEqual([0, 0]);
  expect(clientToViewBox([0, 0, 12000, 9000], { left: 0, top: 0, width: 600, height: 300 }, 30, [500, 300])).toEqual([12000, 9000]);
  // 図の原点が 0 でないとき。
  expect(clientToViewBox([-1000, 500, 12000, 9000], { left: 0, top: 0, width: 600, height: 450 }, 20, [50, 50])).toEqual([0, 1500]);
});

test("見出しは指の右上。図の右寄りでは左へ、上の端では下へ寄せる", () => {
  const box: [number, number, number, number] = [0, 0, 12000, 9000];
  expect(dragLabelPlace(box, 20, [2400, 5000])).toEqual({ x: 2680, y: 4720, anchor: "start" });
  expect(dragLabelPlace(box, 20, [10000, 5000])).toEqual({ x: 9720, y: 4720, anchor: "end" });
  // 上に文字 1 行分の余裕が無いとき。
  expect(dragLabelPlace(box, 20, [2400, 200])).toEqual({ x: 2680, y: 200 + 280 + 325, anchor: "start" });
  // ちょうど収まる所までは、上に出す。
  expect(dragLabelPlace(box, 20, [2400, 605]).y).toBe(325);
});

test("少しの動きはクリックのまま。決めた量を超えたらドラッグ", () => {
  expect(DRAG_THRESHOLD_PX).toBe(4);
  expect(isDrag([3, 0])).toBe(false);
  expect(isDrag([0, 0])).toBe(false);
  expect(isDrag([DRAG_THRESHOLD_PX - 1, 0])).toBe(false);
  expect(isDrag([0, -DRAG_THRESHOLD_PX])).toBe(true);
  expect(isDrag([3, 3])).toBe(true);
});

test("動かせるのは、位置が分かる通り芯・点・開口だけ", () => {
  expect(dragTarget(geometry, { kind: "grid_x", name: "X2" })).toEqual({ kind: "grid_x", name: "X2", at: 1820 });
  expect(dragTarget(geometry, { kind: "grid_y", name: "Y2" })).toEqual({ kind: "grid_y", name: "Y2", at: 1820 });
  expect(dragTarget(geometry, { kind: "point", name: "c" })).toEqual({ kind: "point", name: "c", x: 3640, y: 3640 });
  // 開口は、壁の from から to へ向かう向き（図の座標）に沿って動く。向きは開口の多角形の最初の辺から取る。
  expect(dragTarget(geometry, { kind: "opening", name: "d1" })).toEqual({ kind: "opening", name: "d1", at: 1200, along: [1, 0] });
  expect(dragTarget(geometry, { kind: "opening", name: "win" })).toEqual({ kind: "opening", name: "win", at: 1000, along: [0, -1] });
  // 通り芯の交点を結ぶ壁の上の開口も掴める（壁の端の点を引かない）。
  expect(dragTarget(geometry, { kind: "opening", name: "AW1" })).toEqual({ kind: "opening", name: "AW1", at: 1820, along: [1, 0] });
  // 文書の位置が届いていない通り芯、壁、部屋、文書に無い名前は動かせない。
  expect(dragTarget(geometry, { kind: "grid_x", name: "X9" })).toBeNull();
  expect(dragTarget(geometry, { kind: "wall", name: "w1" })).toBeNull();
  expect(dragTarget(geometry, { kind: "room", name: "LDK" })).toBeNull();
  expect(dragTarget(geometry, { kind: "point", name: "nope" })).toBeNull();
  // 向きが決まらない開口（形が届いていない、最初の辺の長さが 0）は動かせない。
  expect(dragTarget(geometry, { kind: "opening", name: "o-noshape" })).toBeNull();
  expect(dragTarget(geometry, { kind: "opening", name: "o-zero" })).toBeNull();
});

test("通り芯は軸の向きにだけ動く。図の y は下向きなので、Y の通り芯は逆に数える", () => {
  const x = dragTarget(geometry, { kind: "grid_x", name: "X2" })!;
  expect(dragChange(x, [183, 999], 1)).toEqual({ grid_mm: 2000 });
  expect(dragChange(x, [-1824, 0], 1)).toEqual({ grid_mm: 0 });
  const y = dragTarget(geometry, { kind: "grid_y", name: "Y2" })!;
  // 図の上で下へ 300 動かすと、文書の値は 300 減る。
  expect(dragChange(y, [999, 300], 1)).toEqual({ grid_mm: 1520 });
  expect(dragChange(y, [0, -904], 1)).toEqual({ grid_mm: 2720 });
});

test("値は決めた刻みに丸める。画面でほとんど動かしていない向き（4 px 未満）は、元の値のまま", () => {
  expect(DRAG_STEP_MM).toBe(10);
  const p = dragTarget(geometry, { kind: "point", name: "odd" })!;
  // x だけ動かした。y は 3 px しか動いていないので、y は渡さない（欄に打ってある値も、今の値も変えない）。
  expect(dragChange(p, [204, 3], 1)).toEqual({ x_mm: 1110 });
  // 両方動かした。図の下向きは、文書の y が減る向き。
  expect(dragChange(p, [-96, 96], 1)).toEqual({ x_mm: 810, y_mm: 810 });
  // どちらも動いていなければ、何も渡さない。
  expect(dragChange(p, [3.9, -3.9], 1)).toEqual({});
  // 0 を負の 0 にしない（文書に -0 と書かない）。1820 から 1824 戻すと -4 で、丸めると 0。
  const x = dragTarget(geometry, { kind: "grid_x", name: "X2" })!;
  expect(Object.is(dragChange(x, [-1824, 0], 1).grid_mm, 0)).toBe(true);
  const origin = dragTarget(geometry, { kind: "point", name: "a" })!;
  expect(dragChange(origin, [-6, 0], 1)).toEqual({ x_mm: -10 });
});

test("図が縮んで見えているとき（1 px = 20 mm）、横へ動かす途中の縦の 1〜3 px のぶれでは、y を変えない", () => {
  const p = dragTarget(geometry, { kind: "point", name: "c" })!;
  // 右へ 30 px（600 mm）、縦に 1・2・3 px ぶれた。ぶれは 20〜60 mm になるが、画面では動かしていない。
  for (const wobble of [1, -2, 3]) expect(dragChange(p, [600, wobble * 20], 20)).toEqual({ x_mm: 4240 });
  // 4 px（80 mm）動かせば、y も動かしたと見なす。
  expect(dragChange(p, [600, 80], 20)).toEqual({ x_mm: 4240, y_mm: 3560 });
  // 実寸（1 px = 5 mm）でも、上へ 1 px のぶれでは y を変えない。
  expect(dragChange(p, [150, -5], 5)).toEqual({ x_mm: 3790 });
  // 開口は壁に沿った分で数える。壁と直交するぶれは、そもそも数えない。
  const d1 = dragTarget(geometry, { kind: "opening", name: "d1" })!;
  expect(dragChange(d1, [60, 400], 20)).toEqual({});
  expect(dragChange(d1, [80, 400], 20)).toEqual({ at_mm: 1280 });
});

test("開口は壁に沿った分だけ動く", () => {
  const d1 = dragTarget(geometry, { kind: "opening", name: "d1" })!;
  // 壁は図の右向き。縦の動きは数えない。
  expect(dragChange(d1, [300, 700], 1)).toEqual({ at_mm: 1500 });
  expect(dragChange(d1, [-204, 0], 1)).toEqual({ at_mm: 1000 });
  const win = dragTarget(geometry, { kind: "opening", name: "win" })!;
  // 壁は図の上向き。上へ 500 動かすと、from からの距離が 500 増える。
  expect(dragChange(win, [900, -500], 1)).toEqual({ at_mm: 1500 });
  expect(dragChange(win, [0, 3], 1)).toEqual({});
});

test("変わった値があるときだけ、動かしたと見なす", () => {
  const x = dragTarget(geometry, { kind: "grid_x", name: "X2" })!;
  expect(hasChange(x, dragChange(x, [2, 0], 1))).toBe(false);
  expect(hasChange(x, dragChange(x, [20, 0], 1))).toBe(true);
  const p = dragTarget(geometry, { kind: "point", name: "c" })!;
  expect(hasChange(p, dragChange(p, [0, 0], 1))).toBe(false);
  expect(hasChange(p, dragChange(p, [0, 40], 1))).toBe(true);
  const d1 = dragTarget(geometry, { kind: "opening", name: "d1" })!;
  expect(hasChange(d1, dragChange(d1, [0, 500], 1))).toBe(false);
  expect(hasChange(d1, dragChange(d1, [50, 0], 1))).toBe(true);
});

test("仮に示す位置は、丸めた後の値に合わせる", () => {
  const x = dragTarget(geometry, { kind: "grid_x", name: "X2" })!;
  expect(dragOffset(x, dragChange(x, [183, 999], 1))).toEqual([180, 0]);
  const y = dragTarget(geometry, { kind: "grid_y", name: "Y2" })!;
  // 文書の値が 300 減る = 図の上では下へ 300。
  expect(dragOffset(y, dragChange(y, [0, 302], 1))).toEqual([0, 300]);
  const p = dragTarget(geometry, { kind: "point", name: "c" })!;
  expect(dragOffset(p, dragChange(p, [-96, 104], 1))).toEqual([-100, 100]);
  const win = dragTarget(geometry, { kind: "opening", name: "win" })!;
  expect(dragOffset(win, dragChange(win, [0, -497], 1))).toEqual([0, -500]);
  // 変わっていなければ、ずらさない。
  expect(dragOffset(x, dragChange(x, [1, 0], 1))).toEqual([0, 0]);
});

test("ドラッグ中の見出しは、元の値と新しい値を並べる", () => {
  const x = dragTarget(geometry, { kind: "grid_x", name: "X2" })!;
  expect(dragLabel(x, dragChange(x, [183, 0], 1))).toBe("通り芯 X2: 1,820 → 2,000 mm");
  const p = dragTarget(geometry, { kind: "point", name: "odd" })!;
  // 動かしていない向きは見出しに出さない（欄に打ってある値で頼むので、今の値を「そのまま」と見せない）。
  expect(dragLabel(p, dragChange(p, [204, 0], 1))).toBe("点 odd: x 910.5 → 1,110 mm");
  expect(dragLabel(p, dragChange(p, [0, 104], 1))).toBe("点 odd: y 910.5 → 810 mm");
  expect(dragLabel(p, dragChange(p, [1, 1], 1))).toBe("点 odd: x 910.5 / y 910.5 mm");
  expect(dragLabel(x, dragChange(x, [1, 0], 1))).toBe("通り芯 X2: 1,820 mm");
  expect(dragLabel(p, dragChange(p, [204, 104], 1))).toBe("点 odd: x 910.5 → 1,110 / y 910.5 → 810 mm");
  const d1 = dragTarget(geometry, { kind: "opening", name: "d1" })!;
  expect(dragLabel(d1, dragChange(d1, [300, 0], 1))).toBe("開口 d1: 位置 1,200 → 1,500 mm");
});
