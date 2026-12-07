// design 39 単位 3d（三切れ目・残り）: 壁の新設と削除。押した点の吸着・新設点・既定の値・コマンドを、純関数で確かめる。
import { expect, test } from "bun:test";
import type { FloorGeometry } from "./plan";
import { nearestPoint, newPoints, pickWallPoint, snapPoints, WALL_DEFAULTS, wallCommand, type WallDraft } from "./wall";

// 通り芯 X1(400) X2(4040)、Y1(8400) Y2(4760)。名前付きの点 P1 は通り芯に乗らない。原点は [-400, 8400]（X1/Y1 が文書の (0, 0)）。
const geometry: FloorGeometry = {
  view_box: [0, 0, 12000, 9000],
  origin: [-400, 8400],
  points: [{ name: "P1", x: 2220, y: 6580, doc_x: 1820, doc_y: 1820 }],
  grid: {
    x: [{ name: "X1", x: 400, at_mm: 0 }, { name: "X2", x: 4040, at_mm: 3640 }],
    y: [{ name: "Y1", y: 8400, at_mm: 0 }, { name: "Y2", y: 4760, at_mm: 3640 }],
  },
  walls: [
    { name: "W1", kind: "exterior", thickness_mm: 150, from: "X1/Y1", to: "X2/Y1", axis: [[400, 8400], [4040, 8400]], polygon: [[400, 8325], [4040, 8325], [4040, 8475], [400, 8475]] },
  ],
  openings: [],
  rooms: [],
};

test("吸着できる点は、名前付きの点と、通り芯の交点（X/Y の名前）", () => {
  expect(snapPoints(geometry)).toEqual([
    { name: "P1", x: 2220, y: 6580 },
    { name: "X1/Y1", x: 400, y: 8400 },
    { name: "X1/Y2", x: 400, y: 4760 },
    { name: "X2/Y1", x: 4040, y: 8400 },
    { name: "X2/Y2", x: 4040, y: 4760 },
  ]);
});

test("押した所に一番近い点を、半径の中でだけ選ぶ", () => {
  expect(nearestPoint(geometry, [4000, 8380], 100)?.name).toBe("X2/Y1");
  expect(nearestPoint(geometry, [2250, 6600], 100)?.name).toBe("P1");
  // 半径の外なら選ばない（点の無い所に壁は足さない）。
  expect(nearestPoint(geometry, [3000, 3000], 100)).toBeNull();
  // ちょうど半径の上は選ぶ。
  expect(nearestPoint(geometry, [500, 8400], 100)?.name).toBe("X1/Y1");
});

test("同じ所に名前付きの点と交点があれば、名前付きの点を選ぶ", () => {
  const g: FloorGeometry = { ...geometry, points: [{ name: "A", x: 400, y: 8400, doc_x: 0, doc_y: 0 }] };
  expect(nearestPoint(g, [400, 8400], 50)?.name).toBe("A");
});

test("既定は間仕切り・厚さ 120 mm", () => {
  expect(WALL_DEFAULTS).toEqual({ kind: "partition", thickness: 120 });
});

test("足すコマンドは、階・両端・種類・厚さを持つ。高さと名前は cad-plan に任せる", () => {
  const add: WallDraft = { kind: "add-wall", document: "GFP/plan.gfp", floor: "1F", from: "X1/Y1", to: "X2/Y1", wallKind: "partition", thickness: 120 };
  expect(wallCommand(add)).toEqual({ op: "add_wall", floor: "1F", from: "X1/Y1", to: "X2/Y1", kind: "partition", thickness: 120, height: null, name: null });
  expect(wallCommand({ ...add, wallKind: "exterior", thickness: 150 })).toMatchObject({ kind: "exterior", thickness: 150 });
});

test("厚さが数でない・正でない、両端が同じなら、足すコマンドを作らない", () => {
  const add: WallDraft = { kind: "add-wall", document: "GFP/plan.gfp", floor: "1F", from: "X1/Y1", to: "X2/Y1", wallKind: "partition", thickness: 120 };
  expect(wallCommand({ ...add, thickness: 0 })).toBeNull();
  expect(wallCommand({ ...add, thickness: Number.NaN })).toBeNull();
  expect(wallCommand({ ...add, to: "X1/Y1" })).toBeNull();
});

test("消すコマンドは、階と名前だけ", () => {
  expect(wallCommand({ kind: "remove-wall", document: "GFP/plan.gfp", floor: "1F", name: "W3" })).toEqual({ op: "remove_wall", floor: "1F", name: "W3" });
});

test("壁の点を選ぶ優先順: 既存の点（半径内）→ 既存の壁の芯の上（半径内・10 mm 刻み）→ 自由な位置（10 mm 刻み）", () => {
  // 1. 半径の中に既存の点（交点 X1/Y1）があれば、壁 W1 の芯の上でも既存の点が勝つ。
  expect(pickWallPoint(geometry, [450, 8380], 100)).toEqual({ name: "X1/Y1", x: 400, y: 8400 });
  // 2. 既存の点から離れ、壁 W1 の芯（y = 8400、doc_y = 0）から半径 100 mm の中: 芯の上に写して 10 mm 刻みに丸める。
  // 図の (1314, 8360) → doc_x = 914 → 910 mm（図の x = 1310）、doc_y = 0（図の y = 8400）。
  expect(pickWallPoint(geometry, [1314, 8360], 100)).toEqual({
    name: "新しい点 (910, 0)",
    x: 1310,
    y: 8400,
    doc: [910, 0],
  });
  // 壁の端の近くで丸めた結果が既存の端点（X1/Y1）に重なるなら、新しい点を作らず既存の点を返す。
  expect(pickWallPoint(geometry, [403, 8350], 100)).toEqual({ name: "X1/Y1", x: 400, y: 8400 });
  // 3. 既存の点からも壁の芯からも離れた自由な位置: 図の (3004, 3006) → doc_x = 2604 → 2600、doc_y = 5394 → 5390。
  expect(pickWallPoint(geometry, [3004, 3006], 100)).toEqual({
    name: "新しい点 (2600, 5390)",
    x: 3000,
    y: 3010,
    doc: [2600, 5390],
  });
  // 原点が分からない幾何で、既存の点も半径の中になければ null。
  const noOrigin: FloorGeometry = { view_box: [0, 0, 1000, 1000], points: [], grid: { x: [], y: [] }, walls: [], openings: [], rooms: [] };
  expect(pickWallPoint(noOrigin, [500, 500], 100)).toBeNull();
});

test("新しい点を含む壁のコマンドは points に候補を載せ、既存の点だけなら points を省く", () => {
  const p1 = pickWallPoint(geometry, [1314, 8360], 100)!;
  const p2 = pickWallPoint(geometry, [3004, 3006], 100)!;
  const existing = pickWallPoint(geometry, [400, 8400], 100)!;
  expect(newPoints([existing, p1])).toEqual([{ name: "新しい点 (910, 0)", x: 910, y: 0 }]);
  expect(newPoints([p1, p2])).toEqual([
    { name: "新しい点 (910, 0)", x: 910, y: 0 },
    { name: "新しい点 (2600, 5390)", x: 2600, y: 5390 },
  ]);
  const cmd = wallCommand({
    kind: "add-wall",
    document: "GFP/plan.gfp",
    floor: "1F",
    from: p1.name,
    to: p2.name,
    points: newPoints([p1, p2]),
    wallKind: "partition",
    thickness: 120,
  });
  expect(cmd).toEqual({
    op: "add_wall",
    floor: "1F",
    from: "新しい点 (910, 0)",
    to: "新しい点 (2600, 5390)",
    points: [
      { name: "新しい点 (910, 0)", x: 910, y: 0 },
      { name: "新しい点 (2600, 5390)", x: 2600, y: 5390 },
    ],
    kind: "partition",
    thickness: 120,
    height: null,
    name: null,
  });
  // 同じ座標の 2 候補や非有限の座標はコマンドを作らない。
  expect(wallCommand({
    kind: "add-wall",
    document: "GFP/plan.gfp",
    floor: "1F",
    from: "a",
    to: "b",
    points: [{ name: "a", x: 100, y: 200 }, { name: "b", x: 100, y: 200 }],
    wallKind: "partition",
    thickness: 120,
  })).toBeNull();
});
