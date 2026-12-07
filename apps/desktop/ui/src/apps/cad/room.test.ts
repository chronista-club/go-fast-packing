// design 39 単位 3d（四切れ目・残り）: 部屋を分ける。輪郭の上の点・辺の上の新設点への吸着、既定の名前、コマンドを、純関数で確かめる。
import { expect, test } from "bun:test";
import type { FloorGeometry } from "./plan";
import { outlinePoints, pickOutlinePoint, splitCommand, splitName, type SplitDraft } from "./room";
import { newPoints } from "./wall";

// 通り芯 X1(400) X2(2220) X3(4040)、Y1(8400) Y2(6580) Y3(4760)。部屋 LDK は X1..X3 × Y1..Y3 の輪（原点は [-400, 8400]）。
const geometry: FloorGeometry = {
  view_box: [0, 0, 12000, 9000],
  origin: [-400, 8400],
  points: [{ name: "P1", x: 3000, y: 3000, doc_x: 2600, doc_y: 5400 }, { name: "P2", x: 4040, y: 7000, doc_x: 3640, doc_y: 1400 }],
  grid: {
    x: [{ name: "X1", x: 400, at_mm: 0 }, { name: "X2", x: 2220, at_mm: 1820 }, { name: "X3", x: 4040, at_mm: 3640 }],
    y: [{ name: "Y1", y: 8400, at_mm: 0 }, { name: "Y2", y: 6580, at_mm: 1820 }, { name: "Y3", y: 4760, at_mm: 3640 }],
  },
  walls: [],
  openings: [],
  rooms: [{ name: "LDK", use: "living", polygon: [[400, 8400], [4040, 8400], [4040, 4760], [400, 4760]] }],
};

test("吸着できるのは、その部屋の輪郭の上にある点だけ（角と、辺の上の点）", () => {
  const names = outlinePoints(geometry, "LDK").map(p => p.name).sort();
  // 輪郭の上: 名前付きの点 P2（右の辺の上）と、交点のうち X2/Y2 以外の 8 つ。部屋の中の X2/Y2 と、外の P1 は入らない。
  expect(names).toEqual(["P2", "X1/Y1", "X1/Y2", "X1/Y3", "X2/Y1", "X2/Y3", "X3/Y1", "X3/Y2", "X3/Y3"]);
});

test("無い部屋なら、吸着できる点は無い", () => {
  expect(outlinePoints(geometry, "無い")).toEqual([]);
});

test("新しい部屋の既定の名前は「元の名前-2」。使われていれば番号を進める", () => {
  expect(splitName(geometry, "LDK")).toBe("LDK-2");
  const used: FloorGeometry = { ...geometry, rooms: [...geometry.rooms, { name: "LDK-2", use: null, polygon: [] }] };
  expect(splitName(used, "LDK")).toBe("LDK-3");
});

test("分けるコマンドは、部屋・両端・新しい名前と、間仕切り 120 mm の壁を持つ", () => {
  const draft: SplitDraft = { kind: "split-room", document: "GFP/plan.gfp", floor: "1F", room: "LDK", from: "X2/Y1", to: "X2/Y3", name: "LDK-2" };
  expect(splitCommand(draft)).toEqual({ op: "split_room", floor: "1F", room: "LDK", from: "X2/Y1", to: "X2/Y3", name: "LDK-2", wall: { kind: "partition", thickness: 120 } });
});

test("新しい名前が空・空白だけ、両端が同じなら、コマンドを作らない。名前の前後の空白は落とす", () => {
  const draft: SplitDraft = { kind: "split-room", document: "GFP/plan.gfp", floor: "1F", room: "LDK", from: "X2/Y1", to: "X2/Y3", name: "LDK-2" };
  expect(splitCommand({ ...draft, name: "" })).toBeNull();
  expect(splitCommand({ ...draft, name: "  " })).toBeNull();
  expect(splitCommand({ ...draft, to: "X2/Y1" })).toBeNull();
  expect(splitCommand({ ...draft, name: " 書斎 " })?.name).toBe("書斎");
});

test("輪郭の上で点を選ぶ: 既存の輪郭点が半径内ならそれ、無ければ輪郭の辺の上に 10 mm 刻みで新しい点を作る。輪郭の外は null", () => {
  // 1. 既存の輪郭点（X2/Y1: 図の (2220, 8400)）から半径 100 mm 以内は既存の点に吸着する。
  expect(pickOutlinePoint(geometry, "LDK", [2250, 8380], 100)).toEqual({ name: "X2/Y1", x: 2220, y: 8400 });
  // 2. 南の辺（y = 8400、doc_y = 0）の上で既存の点が無い所（図の x = 1314 → doc_x = 914 → 910）は、辺の上に新しい点を作る。
  expect(pickOutlinePoint(geometry, "LDK", [1314, 8360], 100)).toEqual({
    name: "新しい点 (910, 0)",
    x: 1310,
    y: 8400,
    doc: [910, 0],
  });
  // 東の辺（x = 4040、doc_x = 3640）の上で既存の点が無い所（図の y = 5666 → doc_y = 2734 → 2730）。
  expect(pickOutlinePoint(geometry, "LDK", [4010, 5666], 100)).toEqual({
    name: "新しい点 (3640, 2730)",
    x: 4040,
    y: 5670,
    doc: [3640, 2730],
  });
  // 3. 部屋の中の交点 X2/Y2 (2220, 6580) や輪郭から半径の外は null。
  expect(pickOutlinePoint(geometry, "LDK", [2220, 6580], 100)).toBeNull();
  expect(pickOutlinePoint(geometry, "LDK", [3000, 3000], 100)).toBeNull();
  // 斜めの辺でも、新設点の文書座標は辺の線分上（距離 < 0.001 mm = cad-plan の same_pt）に乗る。
  const tri: FloorGeometry = {
    view_box: [0, 0, 6000, 6000],
    origin: [0, 4000],
    points: [
      { name: "A", x: 0, y: 4000, doc_x: 0, doc_y: 0 },
      { name: "B", x: 3000, y: 0, doc_x: 3000, doc_y: 4000 },
      { name: "C", x: 0, y: 0, doc_x: 0, doc_y: 4000 },
    ],
    grid: { x: [], y: [] },
    walls: [],
    openings: [],
    rooms: [{ name: "三角", use: null, polygon: [[0, 4000], [3000, 0], [0, 0]] }],
  };
  const diag = pickOutlinePoint(tri, "三角", [1500, 2000], 100)!;
  expect(diag.doc).toBeDefined();
  const [dx, dy] = diag.doc!;
  // A(0,0) → B(3000,4000) の直線 4x - 3y = 0 からの距離が 0.001 mm 未満。
  expect(Math.abs(4 * dx - 3 * dy) / 5).toBeLessThan(1e-3);
});

test("新しい点を含む部屋の分割コマンドは points に候補を載せる", () => {
  const p1 = pickOutlinePoint(geometry, "LDK", [1314, 8360], 100)!;
  const p2 = pickOutlinePoint(geometry, "LDK", [1314, 4790], 100)!;
  const cmd = splitCommand({
    kind: "split-room",
    document: "GFP/plan.gfp",
    floor: "1F",
    room: "LDK",
    from: p1.name,
    to: p2.name,
    points: newPoints([p1, p2]),
    name: "LDK-2",
  });
  expect(cmd).toEqual({
    op: "split_room",
    floor: "1F",
    room: "LDK",
    from: "新しい点 (910, 0)",
    to: "新しい点 (910, 3640)",
    points: [
      { name: "新しい点 (910, 0)", x: 910, y: 0 },
      { name: "新しい点 (910, 3640)", x: 910, y: 3640 },
    ],
    name: "LDK-2",
    wall: { kind: "partition", thickness: 120 },
  });
});
