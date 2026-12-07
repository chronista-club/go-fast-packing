// design 39 単位 3d（二切れ目）: 開口の新設と削除。壁の上の位置、既定の寸法、コマンドを、純関数で確かめる。
import { expect, test } from "bun:test";
import { OPENING_DEFAULTS, openingCommand, placeOnWall, type OpeningDraft } from "./opening";
import type { FloorGeometry } from "./plan";

// 壁の芯 `axis` は cad-plan が返す from → to（図の座標）。多角形は帯 [a+n·h, b+n·h, b−n·h, a−n·h]。
const geometry: FloorGeometry = {
  view_box: [0, 0, 12000, 9000],
  points: [],
  grid: { x: [], y: [] },
  walls: [
    // 横の壁: a = (400, 8400)、b = (4040, 8400)、長さ 3640、厚さ 150。
    { name: "w1", kind: "exterior", thickness_mm: 150, from: "X1/Y1", to: "X3/Y1", axis: [[400, 8400], [4040, 8400]], polygon: [[400, 8325], [4040, 8325], [4040, 8475], [400, 8475]] },
    // 縦の壁（図の上向き）: a = (4040, 8400)、b = (4040, 4760)。
    { name: "w2", kind: "partition", thickness_mm: 120, from: "X3/Y1", to: "X3/Y3", axis: [[4040, 8400], [4040, 4760]], polygon: [[4100, 8400], [4100, 4760], [3980, 4760], [3980, 8400]] },
    // 短い壁: 長さ 600。
    { name: "short", kind: "partition", thickness_mm: 100, from: "p", to: "q", axis: [[0, 0], [600, 0]], polygon: [[0, 50], [600, 50], [600, -50], [0, -50]] },
    { name: "bad", kind: "partition", thickness_mm: 100, from: "p", to: "p", axis: [[0, 0], [0, 0]], polygon: [] },
    // 芯だけで決める（多角形は見ない）。芯 (0, 1000) → (2000, 1000)、多角形は空。
    { name: "axis-only", kind: "partition", thickness_mm: 100, from: "p", to: "q", axis: [[0, 1000], [2000, 1000]], polygon: [] },
  ],
  openings: [{ name: "D1", kind: "door", wall: "w1", at_mm: 1200, width_mm: 780, polygon: [] }],
  rooms: [],
};

test("既定の寸法は、扉 780 × 2000、窓 1650 × 1100（腰高 900）", () => {
  expect(OPENING_DEFAULTS.door).toEqual({ width: 780, height: 2000, sill: null });
  expect(OPENING_DEFAULTS.window).toEqual({ width: 1650, height: 1100, sill: 900 });
});

test("押した点を壁の芯へ写し、壁の from からの距離（開口の中心）にする。10 mm 刻み", () => {
  // 芯の上、from から 1823 の所。
  expect(placeOnWall(geometry, "w1", [2223, 8400], 780)).toEqual({ at: 1820 });
  // 芯から外れた所を押しても、芯へ写す。
  expect(placeOnWall(geometry, "w1", [2223, 8460], 780)).toEqual({ at: 1820 });
  // 縦の壁: 上へ向かって数える（図の y は下向き）。
  expect(placeOnWall(geometry, "w2", [4040, 7400], 780)).toEqual({ at: 1000 });
});

test("開口が壁からはみ出さないよう、端の近くでは中に寄せる", () => {
  // from の端の近く: 中心は幅の半分より内側。
  expect(placeOnWall(geometry, "w1", [450, 8400], 780)).toEqual({ at: 390 });
  // to の端の近く。3640 − 390 = 3250。
  expect(placeOnWall(geometry, "w1", [4000, 8400], 780)).toEqual({ at: 3250 });
  // 壁の外（from の手前）を押しても、中に寄せる。
  expect(placeOnWall(geometry, "w1", [-500, 8400], 780)).toEqual({ at: 390 });
});

test("位置は壁の芯（cad-plan の axis）から決める。多角形からは推し量らない", () => {
  expect(placeOnWall(geometry, "axis-only", [1234, 1100], 780)).toEqual({ at: 1230 });
});

test("開口より短い壁、形の無い壁、無い壁には置けない", () => {
  expect(placeOnWall(geometry, "short", [300, 0], 780)).toBeNull();
  expect(placeOnWall(geometry, "short", [300, 0], 500)).toEqual({ at: 300 });
  expect(placeOnWall(geometry, "bad", [0, 0], 780)).toBeNull();
  expect(placeOnWall(geometry, "none", [0, 0], 780)).toBeNull();
});

test("足すコマンドは、種類・壁・位置・寸法を持つ。扉は腰高を持たない。名前は cad-plan に決めてもらう", () => {
  const door: OpeningDraft = { kind: "add", document: "GFP/plan.gfp", floor: "1F", opening: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null };
  expect(openingCommand(door)).toEqual({ op: "add_opening", floor: "1F", kind: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null, name: null });
  const window: OpeningDraft = { ...door, opening: "window", width: 1650, height: 1100, sill: 900 };
  expect(openingCommand(window)).toEqual({ op: "add_opening", floor: "1F", kind: "window", wall: "w1", at: 1820, width: 1650, height: 1100, sill: 900, name: null });
  // 扉に腰高が入っていても、渡さない。
  expect(openingCommand({ ...door, sill: 300 })).toEqual({ op: "add_opening", floor: "1F", kind: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null, name: null });
});

test("寸法が数でない・正でない間は、足すコマンドを作らない（窓の腰高は 0 でもよい）", () => {
  const door: OpeningDraft = { kind: "add", document: "GFP/plan.gfp", floor: "1F", opening: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null };
  expect(openingCommand({ ...door, width: 0 })).toBeNull();
  expect(openingCommand({ ...door, height: Number.NaN })).toBeNull();
  expect(openingCommand({ ...door, at: -1 })).toBeNull();
  const window: OpeningDraft = { ...door, opening: "window", width: 1650, height: 2000, sill: 0 };
  expect(openingCommand(window)?.op).toBe("add_opening");
  expect(openingCommand({ ...window, sill: -10 })).toBeNull();
  expect(openingCommand({ ...window, sill: null })).toBeNull();
});

test("消すコマンドは、階と名前だけ", () => {
  expect(openingCommand({ kind: "remove", document: "GFP/plan.gfp", floor: "1F", name: "D1" })).toEqual({ op: "remove_opening", floor: "1F", name: "D1" });
});


test("幅と同じ長さの壁にはちょうど真ん中に置ける。端に寄せた位置も 10 mm 刻み（斜めの壁で長さが刻みでなくても）", () => {
  const g: FloorGeometry = {
    ...geometry,
    walls: [
      // 長さ 780 ちょうど。
      { name: "exact", kind: "partition", thickness_mm: 100, from: "p", to: "q", axis: [[0, 0], [780, 0]], polygon: [[0, 50], [780, 50], [780, -50], [0, -50]] },
      // 斜めの壁: (0, 0) → (1820, −2730)（図の座標）。長さ 3281.05…。
      { name: "slant", kind: "partition", thickness_mm: 100, from: "p", to: "r", axis: [[0, 0], [1820, -2730]], polygon: [[41.6, 27.7], [1861.6, -2702.3], [1778.4, -2757.7], [-41.6, -27.7]] },
      // 長さ 785（刻みでない）。幅 780 なら、置ける中心は 390〜395 で、刻みに乗るのは 390 だけ。幅 784 なら 392〜393 で、刻みに乗る所が無い。
      { name: "odd", kind: "partition", thickness_mm: 100, from: "p", to: "q", axis: [[0, 0], [785, 0]], polygon: [[0, 50], [785, 50], [785, -50], [0, -50]] },
    ],
  };
  expect(placeOnWall(g, "exact", [10, 0], 780)).toEqual({ at: 390 });
  expect(placeOnWall(g, "exact", [770, 0], 780)).toEqual({ at: 390 });
  // 斜めの壁の to の端を押すと、はみ出さない最も外の刻み（3281.05 − 390 = 2891.05 → 2890）。
  expect(placeOnWall(g, "slant", [1820, -2730], 780)).toEqual({ at: 2890 });
  // from の端は 390（幅の半分が刻みに乗っているとき）。窓の幅 1650 なら半分は 825 → 830 に寄せる。
  expect(placeOnWall(g, "slant", [0, 0], 1650)).toEqual({ at: 830 });
  expect(placeOnWall(g, "odd", [400, 0], 780)).toEqual({ at: 390 });
  expect(placeOnWall(g, "odd", [400, 0], 784)).toBeNull();
});
