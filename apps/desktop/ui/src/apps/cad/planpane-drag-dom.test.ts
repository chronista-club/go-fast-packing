// design 39 単位 3d（一切れ目）: 図面パネルの図の上でのドラッグを、疑似の DOM で確かめる。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window } from "happy-dom";
import type { FloorGeometry, PlanView } from "./plan";
import type { EditChange, SelectedElement } from "./select";

let bundle: string;
const windows: Window[] = [];
beforeAll(async () => {
  const result = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web'; import { createComponent, createSignal, flush } from 'solid-js';
      import PlanPane from './components/PlanPane';
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const [view, setView] = createSignal(window.__initialView);
      const [selection, setSelection] = createSignal(null);
      const [draggable, setDraggable] = createSignal(true);
      const picks = [], drags = [];
      // この入口は JSX の変換を通らないので、部品を関数で組み立てる。
      const dispose = render(() => createComponent(PlanPane, {
        get view() { return view(); }, scope: 'p1', onAskCompanion: () => {},
        get selection() { return selection(); },
        onSelect: picked => { picks.push(picked); setSelection(picked); },
        get onDrag() { return draggable() ? (target, change) => drags.push({ target, change }) : undefined; },
      }), document.getElementById('root'));
      flush();
      window.__pane = { setView: v => { setView(v); flush(); }, setDraggable: v => { setDraggable(v); flush(); }, picks, drags, dispose: () => { dispose(); flush(); } };
    `, resolveDir: import.meta.dir, loader: "tsx" },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

const svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 12000 9000'></svg>";
// 図は 12000 × 9000 mm。検査では 600 × 450 px の箱に収まるので、1 px = 20 mm。
const geometry = (): FloorGeometry => ({
  view_box: [0, 0, 12000, 9000],
  points: [
    { name: "a", x: 400, y: 8400, doc_x: 0, doc_y: 0 },
    { name: "b", x: 4040, y: 8400, doc_x: 3640, doc_y: 0 },
    { name: "c", x: 4040, y: 4760, doc_x: 3640, doc_y: 3640 },
  ],
  grid: {
    x: [
      { name: "X2", x: 2220, at_mm: 1820, line: [[2220, 400], [2220, 8800]], bubble: { center: [2220, 50], radius: 320 } },
      { name: "X3", x: 4040, at_mm: 3640, line: [[4040, 400], [4040, 8800]] },
    ],
    y: [{ name: "Y2", y: 6580, at_mm: 1820, line: [[400, 6580], [11000, 6580]], bubble: { center: [50, 6580], radius: 320 } }],
  },
  walls: [{ name: "w1", kind: "exterior", thickness_mm: 150, from: "a", to: "b", axis: [[400, 8400], [4040, 8400]], polygon: [[400, 8325], [4040, 8325], [4040, 8475], [400, 8475]] }],
  openings: [{ name: "d1", kind: "door", wall: "w1", at_mm: 1200, width_mm: 800, polygon: [[1200, 8325], [2000, 8325], [2000, 8475], [1200, 8475]] }],
  rooms: [{ name: "LDK", use: "居間", polygon: [[400, 8400], [4040, 8400], [4040, 4760], [400, 4760]] }],
});
const view = (shape: FloorGeometry = geometry(), path = "GFP/plan-1F.svg"): PlanView => ({
  documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path, mtime_ms: 5, svg, geometry: shape }] }],
  error: null,
});
const here = { document: "GFP/plan.gfp", floor: "1F" };

type Pane = { setView(v: PlanView): void; setDraggable(v: boolean): void; picks: (SelectedElement | null)[]; drags: { target: SelectedElement; change: EditChange }[]; dispose(): void };

async function mount(initial: PlanView = view()) {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  win.document.body.innerHTML = '<div class="app-shell"><main class="app-stage"><div id="root"></div></main></div>';
  Object.assign(win, { ipc: { postMessage: () => {} }, __initialView: initial });
  // 疑似の DOM は配置を計算しないので、図の箱の大きさと、層の場所を決めておく。
  for (const [name, value] of [["clientWidth", 600], ["clientHeight", 450], ["offsetLeft", 0], ["offsetTop", 0]] as const) {
    Object.defineProperty(win.HTMLImageElement.prototype, name, { get: () => value, configurable: true });
  }
  (win.Element.prototype as unknown as { getBoundingClientRect(): object }).getBoundingClientRect = function (this: { classList?: { contains(name: string): boolean } }) {
    const r = this.classList?.contains("planpane-overlay") ? { left: 100, top: 50, width: 600, height: 450 } : { left: 0, top: 0, width: 0, height: 0 };
    return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height };
  };
  // 窓に残っている登録を数える（ドラッグの間だけ、窓で動きと離す操作を受ける）。
  const listening = new Map<string, number>();
  const add = win.addEventListener.bind(win), remove = win.removeEventListener.bind(win);
  win.addEventListener = ((type: string, ...rest: unknown[]) => { listening.set(type, (listening.get(type) ?? 0) + 1); return (add as (...a: unknown[]) => void)(type, ...rest); }) as typeof win.addEventListener;
  win.removeEventListener = ((type: string, ...rest: unknown[]) => { listening.set(type, (listening.get(type) ?? 0) - 1); return (remove as (...a: unknown[]) => void)(type, ...rest); }) as typeof win.removeEventListener;
  const before = new Map(listening);
  win.eval(bundle);
  const settle = async () => { await win.happyDOM.waitUntilComplete(); };
  await settle();
  const pane = (win as unknown as { __pane: Pane }).__pane;
  const overlay = () => win.document.querySelector(".planpane-overlay")!;
  const hit = (selector: string) => overlay().querySelector(selector)!;
  const pointer = (target: { dispatchEvent(e: unknown): boolean }, type: string, x: number, y: number, extra: object = {}) =>
    target.dispatchEvent(new win.PointerEvent(type, { clientX: x, clientY: y, button: 0, buttons: type === "pointerup" || type === "pointercancel" ? 0 : 1, pointerId: 1, bubbles: true, cancelable: true, ...extra }));
  const click = (target: { dispatchEvent(e: unknown): boolean }) => target.dispatchEvent(new win.MouseEvent("click", { bubbles: true, cancelable: true }));
  const key = (name: string) => { const e = new win.KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }); win.document.body.dispatchEvent(e); return e; };
  const ghost = () => overlay().querySelector(".planpane-drag");
  const label = () => overlay().querySelector(".planpane-drag-label");
  /** ドラッグのために窓に足した登録の数（部品を載せる前との差）。 */
  const held = () => ["pointermove", "pointerup", "pointercancel", "keydown", "blur", "contextmenu"].reduce((n, type) => n + (listening.get(type) ?? 0) - (before.get(type) ?? 0), 0);
  return { win, pane, settle, overlay, hit, pointer, click, key, ghost, label, held };
}

test("少し動かして離しただけなら、選ぶだけ（値は渡さない）", async () => {
  const { pane, hit, pointer, click, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 213, 302);
  await settle();
  expect(ghost()).toBeNull();
  pointer(line, "pointerup", 213, 302);
  click(line);
  expect(pane.drags).toEqual([]);
  expect(pane.picks).toEqual([{ ...here, sel: { kind: "grid_x", name: "X2" } }]);
});

test("通り芯をドラッグすると、動かす先を仮に示し、離した所の値を渡す", async () => {
  const { pane, hit, pointer, ghost, label, overlay, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  // 右へ 9 px = 180 mm。縦の動きは数えない。1820 + 180 = 2000。
  pointer(line, "pointermove", 220, 340);
  await settle();
  expect(overlay().classList.contains("dragging")).toBe(true);
  expect(ghost()!.getAttribute("transform")).toBe("translate(180 0)");
  // 仮の図形は、掴んだ通り芯の線と丸い記号。
  expect(ghost()!.querySelector("line")!.getAttribute("x1")).toBe("2220");
  expect(ghost()!.querySelector("circle")!.getAttribute("r")).toBe("320");
  expect(label()!.textContent).toBe("通り芯 X2: 1,820 → 2,000 mm");
  // さらに動かすと、仮の表示も付いてくる。
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(400 0)");
  expect(label()!.textContent).toBe("通り芯 X2: 1,820 → 2,220 mm");
  expect(pane.drags).toEqual([]);
  pointer(line, "pointerup", 231, 300);
  await settle();
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_x", name: "X2" } }, change: { grid_mm: 2220 } }]);
  expect(ghost()).toBeNull();
  expect(label()).toBeNull();
  expect(overlay().classList.contains("dragging")).toBe(false);
});

test("Y の通り芯は縦に動く。図の上で下へ動かすと、値は減る", async () => {
  const { pane, hit, pointer, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_y"][data-name="Y2"]');
  pointer(line, "pointerdown", 300, 379);
  pointer(line, "pointermove", 360, 394);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(0 300)");
  pointer(line, "pointerup", 360, 394);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_y", name: "Y2" } }, change: { grid_mm: 1520 } }]);
});

test("ドラッグの直後のクリックでは、選び直さず、選択も外さない。次に押してからは、また選べる", async () => {
  const { pane, hit, pointer, click, overlay } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  pointer(line, "pointerup", 231, 300);
  // 離した場所にあった部屋や、図の余白にクリックが届いても、何もしない。
  click(hit('polygon[data-kind="room"]'));
  click(overlay());
  expect(pane.picks).toEqual([]);
  // 次に押して離したクリックは、今までどおり選ぶ。
  const room = hit('polygon[data-kind="room"]');
  pointer(room, "pointerdown", 150, 400);
  pointer(room, "pointerup", 150, 400);
  click(room);
  expect(pane.picks).toEqual([{ ...here, sel: { kind: "room", name: "LDK" } }]);
});

test("Escape でやめる。離しても値を渡さず、その後のクリックでも選ばない", async () => {
  const { pane, hit, pointer, click, key, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()).not.toBeNull();
  const escape = key("Escape");
  await settle();
  // ほかの部品（表示域を閉じるなど）に、この Escape を渡さない。
  expect(escape.defaultPrevented).toBe(true);
  expect(ghost()).toBeNull();
  // やめた後は、動かしても仮の表示を出さない。
  pointer(line, "pointermove", 260, 300);
  await settle();
  expect(ghost()).toBeNull();
  pointer(line, "pointerup", 260, 300);
  click(line);
  expect(pane.drags).toEqual([]);
  expect(pane.picks).toEqual([]);
});

test("ドラッグ中でも、Escape でないキーには手を出さない（ドラッグは続く）", async () => {
  const { pane, hit, pointer, key, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 220, 300);
  await settle();
  expect(key("a").defaultPrevented).toBe(false);
  expect(key("Enter").defaultPrevented).toBe(false);
  await settle();
  expect(ghost()).not.toBeNull();
  pointer(line, "pointerup", 220, 300);
  expect(pane.drags.length).toBe(1);
});

test("ドラッグしていない間の Escape には、手を出さない", async () => {
  const { hit, pointer, key } = await mount();
  expect(key("Escape").defaultPrevented).toBe(false);
  // 押しただけ（まだ動かしていない）の間も、Escape はほかの部品のもの。
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  expect(key("Escape").defaultPrevented).toBe(false);
  pointer(line, "pointerup", 211, 300);
});

test("軸と違う向きに動かしただけなら、値を渡さない（クリックにもしない）", async () => {
  const { pane, hit, pointer, click, settle, label } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 211, 380);
  await settle();
  // 動かしている間は、値が変わらないことを見出しで示す。
  expect(label()!.textContent).toBe("通り芯 X2: 1,820 mm");
  pointer(line, "pointerup", 211, 380);
  click(line);
  expect(pane.drags).toEqual([]);
  expect(pane.picks).toEqual([]);
});

test("点は縦横に、開口は壁に沿って動く", async () => {
  const { pane, hit, pointer, ghost, settle } = await mount();
  const point = hit('circle[data-kind="point"][data-name="c"]');
  pointer(point, "pointerdown", 302, 288);
  // 右へ 5 px、上へ 10 px = x +100 mm、y +200 mm。
  pointer(point, "pointermove", 307, 278);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(100 -200)");
  expect(ghost()!.querySelector("circle")!.getAttribute("cx")).toBe("4040");
  pointer(point, "pointerup", 307, 278);
  const door = hit('polygon[data-kind="opening"][data-name="d1"]');
  pointer(door, "pointerdown", 180, 470);
  // 壁は右向き。右へ 15 px = 300 mm。縦の動きは数えない。
  pointer(door, "pointermove", 195, 430);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(300 0)");
  expect(ghost()!.querySelector("polygon")!.getAttribute("points")).toBe("1200,8325 2000,8325 2000,8475 1200,8475");
  pointer(door, "pointerup", 195, 430);
  expect(pane.drags).toEqual([
    { target: { ...here, sel: { kind: "point", name: "c" } }, change: { x_mm: 3740, y_mm: 3840 } },
    { target: { ...here, sel: { kind: "opening", name: "d1" } }, change: { at_mm: 1500 } },
  ]);
});

test("壁と部屋は動かせない（今までどおり選べる）", async () => {
  const { pane, hit, pointer, click, ghost, settle } = await mount();
  for (const selector of ['polygon[data-kind="wall"]', 'polygon[data-kind="room"]']) {
    const shape = hit(selector);
    pointer(shape, "pointerdown", 200, 400);
    pointer(shape, "pointermove", 260, 400);
    await settle();
    expect(ghost()).toBeNull();
    pointer(shape, "pointerup", 260, 400);
    click(shape);
  }
  expect(pane.drags).toEqual([]);
  expect(pane.picks.map(p => p?.sel.kind)).toEqual(["wall", "room"]);
});

test("通り芯は、端の丸い記号でも選べて、掴める。丸い記号が届いていない通り芯は、線だけ", async () => {
  const { pane, hit, overlay, pointer, click, ghost, settle } = await mount();
  expect(overlay().querySelectorAll("circle.bubble").length).toBe(2);
  expect(overlay().querySelector('circle.bubble[data-name="X3"]')).toBeNull();
  const bubble = hit('circle.bubble[data-kind="grid_x"][data-name="X2"]');
  expect([bubble.getAttribute("cx"), bubble.getAttribute("cy"), bubble.getAttribute("r")]).toEqual(["2220", "50", "320"]);
  pointer(bubble, "pointerdown", 211, 52);
  pointer(bubble, "pointerup", 211, 52);
  click(bubble);
  expect(pane.picks).toEqual([{ ...here, sel: { kind: "grid_x", name: "X2" } }]);
  await settle();
  // 選ぶと、線と丸い記号の両方が選択の見た目になる。
  expect(bubble.classList.contains("selected")).toBe(true);
  expect(hit('line[data-kind="grid_x"][data-name="X2"]').classList.contains("selected")).toBe(true);
  pointer(bubble, "pointerdown", 211, 52);
  pointer(bubble, "pointermove", 202, 52);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(-180 0)");
  // 丸い記号から掴んでも、仮の図形は線と丸い記号の両方。
  expect(ghost()!.querySelector("line")).not.toBeNull();
  expect(ghost()!.querySelector("circle")!.getAttribute("r")).toBe("320");
  pointer(bubble, "pointerup", 202, 52);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_x", name: "X2" } }, change: { grid_mm: 1640 } }]);
});

test("ドラッグの受け口が無い図では、押して動かしても何も起きない（選べる）。右ボタンでも動かさない", async () => {
  const { pane, hit, overlay, pointer, click, ghost, settle } = await mount();
  expect(overlay().classList.contains("draggable")).toBe(true);
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300, { button: 2 });
  pointer(line, "pointermove", 240, 300, { button: 2 });
  await settle();
  expect(ghost()).toBeNull();
  pointer(line, "pointerup", 240, 300, { button: 2 });
  pane.setDraggable(false);
  await settle();
  expect(overlay().classList.contains("draggable")).toBe(false);
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 240, 300);
  await settle();
  expect(ghost()).toBeNull();
  pointer(line, "pointerup", 240, 300);
  click(line);
  expect(pane.drags).toEqual([]);
  expect(pane.picks).toEqual([{ ...here, sel: { kind: "grid_x", name: "X2" } }]);
});

test("ドラッグ中に同じ図が届き直しても、掴んだときの値から数えて続ける", async () => {
  const { pane, hit, win, pointer, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 220, 300);
  await settle();
  // Agent の turn のたびに、同じ中身の図が配り直される（図形は作り直される）。
  pane.setView(view());
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(180 0)");
  // 掴んだ図形はもう図に無いので、動きと離す操作は窓で受ける。
  pointer(win.document.body, "pointermove", 231, 300);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(400 0)");
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_x", name: "X2" } }, change: { grid_mm: 2220 } }]);
});

test("ドラッグ中に、掴んだ要素の値が図面文書で変わったら（Agent が動かした）、やめる", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 220, 300);
  await settle();
  // 同じ図のパスで、X2 が 3000 に動いた図が届いた。
  const moved = geometry();
  moved.grid.x[0] = { ...moved.grid.x[0], x: 3400, at_mm: 3000, line: [[3400, 400], [3400, 8800]] };
  pane.setView(view(moved));
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags).toEqual([]);
});

test("ドラッグ中に受け口が無くなったら（別の STEP へ移った、応答を待ち始めた）、やめる", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()).not.toBeNull();
  pane.setDraggable(false);
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  pane.setDraggable(true);
  await settle();
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags).toEqual([]);
});

test("ドラッグ中に、同じパスの図の枠（viewBox）が変わったら、やめる", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  const wider = geometry();
  wider.view_box = [0, 0, 14000, 9000];
  pane.setView(view(wider));
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags).toEqual([]);
});

test("見ている図が別の図に替わったら、ドラッグをやめる", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()).not.toBeNull();
  pane.setView(view(geometry(), "GFP/plan-2F.svg"));
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags).toEqual([]);
});

test("離した後と、ドラッグの途中で部品が外れた後に、窓への登録を残さない", async () => {
  const { pane, hit, win, pointer, held } = await mount();
  expect(held()).toBe(0);
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  expect(held()).toBeGreaterThan(0);
  pointer(line, "pointermove", 231, 300);
  pointer(line, "pointerup", 231, 300);
  expect(held()).toBe(0);
  // 押しただけで離したときも残さない。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointerup", 211, 300);
  expect(held()).toBe(0);
  // 途中で取り消されたとき（ブラウザがポインタを取り上げた）。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  pointer(line, "pointercancel", 231, 300);
  expect(held()).toBe(0);
  expect(pane.drags.length).toBe(1);
  // ドラッグの途中で部品が外れたとき。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  pane.dispose();
  expect(held()).toBe(0);
  pointer(win.document.body, "pointerup", 231, 300);
  expect(pane.drags.length).toBe(1);
});

test("窓が前面でなくなったら、ドラッグをやめる（離す操作が届かないことがある）", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()).not.toBeNull();
  win.dispatchEvent(new win.Event("blur"));
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  expect(pane.drags).toEqual([]);
});

test("離す操作が届かないままでも、次に押せば、また掴める", async () => {
  const { pane, hit, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  // 離す操作が届かなかった。次に別の図形を押す。前の続きにはしない。
  const other = hit('line[data-kind="grid_y"][data-name="Y2"]');
  pointer(other, "pointerdown", 300, 379);
  await settle();
  expect(ghost()).toBeNull();
  pointer(other, "pointermove", 300, 394);
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(0 300)");
  pointer(other, "pointerup", 300, 394);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_y", name: "Y2" } }, change: { grid_mm: 1520 } }]);
  expect(held()).toBe(0);
});

test("離す操作が届かないまま、ボタンを押さずに動かしたら、値を渡さずにやめる（文脈メニューでもやめる）", async () => {
  const { pane, hit, win, pointer, ghost, settle, held } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  expect(ghost()).not.toBeNull();
  // 離す操作が届かなかった。ボタンを押していない動き。
  pointer(win.document.body, "pointermove", 250, 300, { buttons: 0 });
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  // 層の外を押して離しても、前の続きの値は渡らない。
  pointer(win.document.body, "pointerdown", 260, 300);
  pointer(win.document.body, "pointerup", 260, 300);
  expect(pane.drags).toEqual([]);
  // 文脈メニュー。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  win.dispatchEvent(new win.MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  await settle();
  expect(ghost()).toBeNull();
  expect(held()).toBe(0);
  pointer(line, "pointerup", 231, 300);
  expect(pane.drags).toEqual([]);
});

test("一度ドラッグになった後は、押した所の近くへ戻して離しても、その値を渡す", async () => {
  const { pane, hit, pointer, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  await settle();
  // 押した所から 1 px（20 mm）の所へ戻した。もうドラッグなので、クリックには戻さない。ただし 4 px 未満は「動かしていない」なので値は今のまま。
  pointer(line, "pointermove", 212, 300);
  pointer(line, "pointerup", 212, 300);
  expect(pane.drags).toEqual([]);
  // 5 px 戻した所（100 mm）なら、その値。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 231, 300);
  pointer(line, "pointermove", 216, 300);
  pointer(line, "pointerup", 216, 300);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_x", name: "X2" } }, change: { grid_mm: 1920 } }]);
});

test("ほかの指やペンの操作では、動かさず、やめもしない", async () => {
  const { pane, hit, pointer, ghost, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 220, 300);
  await settle();
  // 別のポインタ（pointerId が違う）の動き・取り消し・離す操作。
  pointer(line, "pointermove", 400, 300, { pointerId: 2 });
  pointer(line, "pointercancel", 400, 300, { pointerId: 2 });
  pointer(line, "pointerup", 400, 300, { pointerId: 2 });
  await settle();
  expect(ghost()!.getAttribute("transform")).toBe("translate(180 0)");
  expect(pane.drags).toEqual([]);
  pointer(line, "pointerup", 220, 300);
  expect(pane.drags).toEqual([{ target: { ...here, sel: { kind: "grid_x", name: "X2" } }, change: { grid_mm: 2000 } }]);
});

test("見出しは指の近くに出す。図の右や上の端では、はみ出さない側へ寄せる", async () => {
  const { hit, pointer, label, settle } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  // 層の左上は (100, 50)。指は層の中の (120, 250) px = 図の (2400, 5000) mm。
  pointer(line, "pointerdown", 211, 300);
  pointer(line, "pointermove", 220, 300);
  await settle();
  expect(label()!.getAttribute("text-anchor")).toBe("start");
  expect(Number(label()!.getAttribute("x"))).toBe(2400 + 14 * 20);
  expect(Number(label()!.getAttribute("y"))).toBe(5000 - 14 * 20);
  expect(label()!.getAttribute("font-size")).toBe(String(13 * 20));
  // 右の端の近く: 指の左へ出す。
  pointer(line, "pointermove", 600, 300);
  await settle();
  expect(label()!.getAttribute("text-anchor")).toBe("end");
  expect(Number(label()!.getAttribute("x"))).toBe(10000 - 14 * 20);
  // 上の端の近く: 指の下へ出す。
  pointer(line, "pointermove", 220, 60);
  await settle();
  expect(Number(label()!.getAttribute("y"))).toBe(200 + 14 * 20 + 13 * 20 * 1.25);
});
