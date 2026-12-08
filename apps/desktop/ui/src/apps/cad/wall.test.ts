import { expect, test } from "bun:test";
import type { FloorGeometry } from "./plan";
import { nearestPoint, newPoints, pickWallPoint, snapPoints, WALL_DEFAULTS, wallCommand, type WallDraft } from "./wall";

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
  expect(nearestPoint(geometry, [3000, 3000], 100)).toBeNull();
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
  expect(pickWallPoint(geometry, [450, 8380], 100)).toEqual({ name: "X1/Y1", x: 400, y: 8400 });
  expect(pickWallPoint(geometry, [1314, 8360], 100)).toEqual({
    name: "新しい点 (910, 0)",
    x: 1310,
    y: 8400,
    doc: [910, 0],
  });
  expect(pickWallPoint(geometry, [403, 8350], 100)).toEqual({ name: "X1/Y1", x: 400, y: 8400 });
  expect(pickWallPoint(geometry, [3004, 3006], 100)).toEqual({
    name: "新しい点 (2600, 5390)",
    x: 3000,
    y: 3010,
    doc: [2600, 5390],
  });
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
