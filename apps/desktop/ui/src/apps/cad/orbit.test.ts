import { describe, expect, test } from "bun:test";
import { Window } from "happy-dom";
import { Box3, Mesh, OrthographicCamera, Vector3 } from "three";
import { disposeOrbitModel, fitOrbitCamera, highlightOrbit, makeOrbitModel, orbitTarget, parseOrbitScene, pickOrbit, readOrbitScene, sameOrbitScene, sceneUpTo, type OrbitScene } from "./orbit";

const dom = new Window();
globalThis.DOMParser = dom.DOMParser as unknown as typeof DOMParser;
const scene: OrbitScene = {
  version: 1, units: "mm", building: "家 & 小屋", top: "2F", from: "se",
  meshes: [{ kind: "floor", floor: "2F", name: "洋室", color: [226, 212, 182],
    vertices: [[1000, 2000, 2902], [5000, 2000, 2902], [1000, 6000, 2902]] }],
};
const svg = (value: unknown) => `<svg xmlns="http://www.w3.org/2000/svg"><metadata id="gfp-orbit-scene" data-encoding="base64">${Buffer.from(JSON.stringify(value)).toString("base64")}</metadata></svg>`;

describe("3D SVG の形状", () => {
  test("UTF-8 名と mm 座標を読める。古い SVG は静止画に戻す", () => {
    expect(readOrbitScene(svg(scene))).toEqual(scene);
    expect(readOrbitScene("<svg><image /></svg>")).toBeNull();
    expect(readOrbitScene('<svg><metadata id="gfp-orbit-scene" data-encoding="base64">broken</metadata></svg>')).toBeNull();
  });
  test("壊れた形状や未対応版は丸ごと拒否して静止画に戻す", () => {
    const mesh = scene.meshes[0];
    for (const bad of [
      { ...scene, version: 2 }, { ...scene, units: "m" }, { ...scene, from: "up" },
      { ...scene, meshes: [] },
      { ...scene, meshes: [{ ...mesh, vertices: [[0, 0, 0]] }] },
      { ...scene, meshes: [{ ...mesh, vertices: [[null, 0, 0], [0, 1, 0], [0, 0, 1]] }] },
      { ...scene, meshes: [{ ...mesh, color: [256, 0, 0] }] },
      { ...scene, meshes: [{ ...mesh, vertices: [[1e20, 0, 0], [0, 1, 0], [0, 0, 1]] }] },
    ]) expect(readOrbitScene(svg(bad))).toBeNull();
    expect(readOrbitScene(svg(scene).repeat(100_000))).toBeNull();
  });
  test("CAD の東・北・高さを Three の右手系とメートルへ写す", () => {
    const model = makeOrbitModel(readOrbitScene(svg(scene))!);
    const floor = model.children.find((child) => child instanceof Mesh) as Mesh;
    const p = floor.geometry.getAttribute("position");
    expect(p.getX(0)).toBeCloseTo(1);
    expect(p.getY(0)).toBeCloseTo(2.902);
    expect(p.getZ(0)).toBeCloseTo(-2);
    expect(floor.name).toBe("2F / 洋室");
    const normal = floor.geometry.getAttribute("normal");
    expect(normal.getY(0)).toBeCloseTo(1);
    // タブを離れるときに GPU の形状と材質を解放する。
    let geometryDisposed = false;
    let materialDisposed = false;
    floor.geometry.addEventListener("dispose", () => { geometryDisposed = true; });
    if (Array.isArray(floor.material)) throw new Error("single material");
    floor.material.addEventListener("dispose", () => { materialDisposed = true; });
    disposeOrbitModel(model);
    expect(geometryDisposed && materialDisposed).toBe(true);
  });
});

test("横長・縦長の領域に全体が収まり、視点を戻すとズームと向きも戻る", () => {
  const bounds = new Box3(new Vector3(100, 0, -20), new Vector3(120, 6, -2));
  for (const aspect of [0.4, 2.5]) {
    const camera = new OrthographicCamera();
    const target = fitOrbitCamera(camera, bounds, aspect, "se");
    expect(camera.position.x).toBeGreaterThan(target.x);
    expect(camera.position.z).toBeGreaterThan(target.z);
    const original = camera.position.clone();
    for (const x of [bounds.min.x, bounds.max.x]) for (const y of [bounds.min.y, bounds.max.y]) for (const z of [bounds.min.z, bounds.max.z]) {
      const p = new Vector3(x, y, z).project(camera);
      expect(Math.abs(p.x)).toBeLessThan(1);
      expect(Math.abs(p.y)).toBeLessThan(1);
      expect(Math.abs(p.z)).toBeLessThan(1);
    }
    camera.zoom = 9;
    camera.position.set(-10, 5, 15);
    fitOrbitCamera(camera, bounds, aspect, "se");
    expect(camera.zoom).toBe(1);
    expect(camera.position.equals(original)).toBe(true);
    fitOrbitCamera(camera, bounds, aspect, "nw");
    expect(camera.position.x).toBeLessThan(target.x);
    expect(camera.position.z).toBeLessThan(target.z);
  }
});

// ---------------------------------------------------------------------------
// 単位 3b: 立体の上で部材を選ぶ（壁 = wall、床 = その部屋）。WebGL は要らない（光線と形状だけ）。
// ---------------------------------------------------------------------------

// cad-plan の壁の箱と同じ頂点順（上面・底面・側面 4 枚、外向き）。足元は反時計回り。
const box = (x0: number, y0: number, x1: number, y1: number, z0: number, z1: number): [number, number, number][] => {
  const f: [number, number][] = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
  const out: [number, number, number][] = [];
  for (const [z, faces] of [[z1, [[0, 1, 2], [0, 2, 3]]], [z0, [[2, 1, 0], [3, 2, 0]]]] as const) for (const t of faces) for (const i of t) out.push([f[i][0], f[i][1], z]);
  for (let e = 0; e < 4; e++) {
    const p = f[e], q = f[(e + 1) % 4];
    out.push([p[0], p[1], z0], [q[0], q[1], z0], [q[0], q[1], z1], [p[0], p[1], z0], [q[0], q[1], z1], [p[0], p[1], z1]);
  }
  return out;
};
// 架空の 1 室: 床（居間）と、北の壁 W-N（開口で 2 つの箱に割れている）、東の壁 W-E。
const room: OrbitScene = {
  version: 1, units: "mm", building: "試し", top: "1F", from: "se",
  meshes: [
    { kind: "floor", floor: "1F", name: "居間", color: [226, 212, 182], vertices: [[0, 0, 2], [4000, 0, 2], [4000, 3000, 2], [0, 0, 2], [4000, 3000, 2], [0, 3000, 2]] },
    { kind: "wall", floor: "1F", name: "W-N", color: [244, 241, 234], vertices: box(0, 2940, 1500, 3060, 0, 2400) },
    { kind: "wall", floor: "1F", name: "W-N", color: [244, 241, 234], vertices: box(2300, 2940, 4000, 3060, 0, 2400) },
    { kind: "wall", floor: "1F", name: "W-W", color: [244, 241, 234], vertices: box(-60, 0, 60, 3000, 0, 2400) },
  ],
};
// CAD の mm (東, 北, 上) の点を、カメラから見た画面座標（-1..1）へ
const screen = (camera: OrthographicCamera, [x, y, z]: [number, number, number]) => new Vector3(x / 1000, z / 1000, -y / 1000).project(camera);

describe("立体の上で部材を選ぶ", () => {
  const setup = () => {
    const model = makeOrbitModel(room);
    const camera = new OrthographicCamera();
    fitOrbitCamera(camera, new Box3().setFromObject(model), 1.5, "se");
    return { model, camera };
  };
  test("面には、どの階のどの部材かが付く（壁は wall、床はその部屋）", () => {
    const { model } = setup();
    const targets = model.children.filter((c) => c instanceof Mesh).map((c) => orbitTarget(c));
    expect(targets).toEqual([
      { floor: "1F", sel: { kind: "room", name: "居間" } },
      { floor: "1F", sel: { kind: "wall", name: "W-N" } },
      { floor: "1F", sel: { kind: "wall", name: "W-N" } },
      { floor: "1F", sel: { kind: "wall", name: "W-W" } },
    ]);
    // 稜線は部材ではない（線に当たっても選ばない）。
    expect(model.children.filter((c) => !(c instanceof Mesh)).every((c) => orbitTarget(c) === null)).toBe(true);
  });
  test("画面の点から、手前に見えている部材を返す。何も無い所は null", () => {
    const { model, camera } = setup();
    const at = (p: [number, number, number]) => { const s = screen(camera, p); return pickOrbit(model, camera, s.x, s.y); };
    // 南東の上から見ている。北の壁の南面（部屋側）と、床が見える。
    expect(at([800, 2940, 1200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-N" } });
    expect(at([3000, 2940, 1200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-N" } });
    expect(at([2000, 1000, 2])).toEqual({ floor: "1F", sel: { kind: "room", name: "居間" } });
    expect(at([60, 1500, 1200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-W" } });
    // 開口の位置（壁の箱が無い）からは、向こうに何も無いので選ばない。
    expect(at([1900, 3000, 1200])).toBeNull();
    expect(pickOrbit(model, camera, 0.98, 0.98)).toBeNull();
    // 回した後も、今のカメラで見えているものを返す（北西から見ると北の壁は外側の面が手前）。
    fitOrbitCamera(camera, new Box3().setFromObject(model), 1.5, "nw");
    expect(at([800, 3060, 1200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-N" } });
  });
  test("選んだ部材は同じ名前の面をすべて色で示し、外すと元の色に戻る", () => {
    const { model } = setup();
    const meshes = model.children.filter((c): c is Mesh => c instanceof Mesh);
    const colors = () => meshes.map((m) => (Array.isArray(m.material) ? "" : (m.material as unknown as { color: { getHexString(): string } }).color.getHexString()));
    const base = colors();
    // 開口で割れた壁は 2 つの箱とも示す。
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "wall", name: "W-N" } })).toBe(2);
    const lit = colors();
    expect(lit[1]).not.toBe(base[1]);
    expect(lit[2]).toBe(lit[1]);
    expect([lit[0], lit[3]]).toEqual([base[0], base[3]]);
    // 選び直すと前の強調は消える。
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "room", name: "居間" } })).toBe(1);
    expect(colors().slice(1)).toEqual(base.slice(1));
    expect(colors()[0]).not.toBe(base[0]);
    // 別の階の同じ名前、立体に形の無い要素（点）は示さない。
    expect(highlightOrbit(model, { floor: "2F", sel: { kind: "wall", name: "W-N" } })).toBe(0);
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "point", name: "A" } })).toBe(0);
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "wall", name: "W-W" } })).toBe(1);
    const glow = () => meshes.map((m) => (m.material as unknown as { emissive: { getHexString(): string } }).emissive.getHexString());
    expect(glow()[3]).not.toBe("000000");
    expect(highlightOrbit(model, null)).toBe(0);
    expect(colors()).toEqual(base);
    expect(glow()).toEqual(["000000", "000000", "000000", "000000"]);
  });
});

// ---------------------------------------------------------------------------
// 単位 3b（二切れ目）: 文書から届く立体。階の一覧と、開口の当たり箱を持つ。
// ---------------------------------------------------------------------------

// 北の壁の開口 D1（幅 800、高さ 2000）。壁の箱は開口の左右と、上の垂れ壁。
const withDoor: OrbitScene = {
  ...room,
  floors: [{ name: "1F", level: 0, height: 2400 }],
  meshes: [...room.meshes, { kind: "wall", floor: "1F", name: "W-N", color: [244, 241, 234], vertices: box(1500, 2940, 2300, 3060, 2000, 2400) }],
  openings: [{ floor: "1F", name: "D1", wall: "W-N", kind: "door", vertices: box(1500, 2940, 2300, 3060, 0, 2000) }],
};
// 2 階建て: 2F に床と壁と窓。
const twoStory: OrbitScene = {
  ...withDoor, top: "2F",
  floors: [{ name: "1F", level: 0, height: 2400 }, { name: "2F", level: 2400, height: 2400 }],
  meshes: [...withDoor.meshes,
    { kind: "floor", floor: "2F", name: "寝室", color: [226, 212, 182], vertices: [[0, 0, 2402], [4000, 0, 2402], [4000, 3000, 2402]] },
    { kind: "wall", floor: "2F", name: "W-N", color: [244, 241, 234], vertices: box(0, 2940, 4000, 3060, 2400, 4800) }],
  openings: [...withDoor.openings!, { floor: "2F", name: "AW1", wall: "W-N", kind: "window", vertices: box(1000, 2940, 2000, 3060, 3200, 4200) }],
};

describe("文書から届く立体", () => {
  test("階と開口を持つ形を受け、壊れた階・開口は丸ごと拒否する", () => {
    expect(parseOrbitScene(structuredClone(twoStory))).toEqual(twoStory);
    // SVG に埋めた形も同じ検査を通る（cad-plan は同じデータを metadata に入れる）。
    expect(readOrbitScene(svg(twoStory))).toEqual(twoStory);
    // 階・開口の無い古い形もそのまま読める。
    expect(parseOrbitScene(structuredClone(room))).toEqual(room);
    const opening = twoStory.openings![0];
    for (const bad of [
      { ...twoStory, floors: [{ name: "1F", level: null, height: 2400 }] },
      { ...twoStory, floors: [{ name: 1, level: 0, height: 2400 }] },
      { ...twoStory, floors: "1F" },
      { ...twoStory, openings: [{ ...opening, kind: "hole" }] },
      { ...twoStory, openings: [{ ...opening, vertices: [[0, 0, 0]] }] },
      { ...twoStory, openings: [{ ...opening, vertices: [[0, 0, 0], [0, 1, 0], [0, 0, 1e20]] }] },
      { ...twoStory, openings: [{ ...opening, wall: 3 }] },
      null, "scene", [],
    ]) expect(parseOrbitScene(bad)).toBeNull();
  });
  test("開口は穴を埋める見えない箱で選べ、選んだときだけ示す", () => {
    const model = makeOrbitModel(withDoor);
    const camera = new OrthographicCamera();
    fitOrbitCamera(camera, new Box3().setFromObject(model), 1.5, "se");
    const at = (p: [number, number, number]) => { const s = screen(camera, p); return pickOrbit(model, camera, s.x, s.y); };
    // 穴の位置は開口、その上の垂れ壁と左右は壁、床は部屋。
    expect(at([1900, 2940, 1000])).toEqual({ floor: "1F", sel: { kind: "opening", name: "D1" } });
    expect(at([1900, 2940, 2200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-N" } });
    expect(at([800, 2940, 1200])).toEqual({ floor: "1F", sel: { kind: "wall", name: "W-N" } });
    expect(at([2000, 1000, 2])).toEqual({ floor: "1F", sel: { kind: "room", name: "居間" } });
    const door = model.children.find((c) => orbitTarget(c)?.sel.kind === "opening") as Mesh;
    const opacity = () => (door.material as unknown as { opacity: number; transparent: boolean }).opacity;
    // 選ぶまでは描かない（穴のまま見える）。稜線も引かない。
    expect((door.material as unknown as { transparent: boolean }).transparent).toBe(true);
    expect(opacity()).toBe(0);
    expect(model.children.filter((c) => !(c instanceof Mesh)).length).toBe(withDoor.meshes.length);
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "opening", name: "D1" } })).toBe(1);
    expect(opacity()).toBeGreaterThan(0.3);
    expect(highlightOrbit(model, { floor: "1F", sel: { kind: "wall", name: "W-N" } })).toBe(3);
    expect(opacity()).toBe(0);
    disposeOrbitModel(model);
  });
  test("表示する階を絞ると、その階までの面と開口だけになる", () => {
    const lower = sceneUpTo(twoStory, "1F");
    expect(lower.top).toBe("1F");
    expect(lower.meshes.every((m) => m.floor === "1F")).toBe(true);
    expect(lower.meshes.length).toBe(withDoor.meshes.length);
    expect(lower.openings!.map((o) => o.name)).toEqual(["D1"]);
    expect(lower.floors).toEqual(twoStory.floors); // 階の一覧は選択肢として残す
    // 一番上の階まで・知らない階・階の一覧が無い形は、そのまま（同じもの）を返す。
    expect(sceneUpTo(twoStory, "2F")).toBe(twoStory);
    expect(sceneUpTo(twoStory, "3F")).toBe(twoStory);
    expect(sceneUpTo(room, "1F")).toBe(room);
  });
  test("毎 turn 届く同じ内容は同じ形とみなし、値が変われば違う形とみなす", () => {
    expect(sameOrbitScene(twoStory, structuredClone(twoStory))).toBe(true);
    const moved = structuredClone(twoStory);
    moved.meshes[1].vertices[0][0] += 10;
    expect(sameOrbitScene(twoStory, moved)).toBe(false);
    expect(sameOrbitScene(twoStory, sceneUpTo(twoStory, "1F"))).toBe(false);
  });
});
