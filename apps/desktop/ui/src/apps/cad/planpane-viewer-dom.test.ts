// design 42: 図面パネルの「大きく開く」。出す条件と、開けない図に移ったときの扱いを、疑似の DOM で確かめる。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window } from "happy-dom";
import type { FloorGeometry, PlanView } from "./plan";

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
      window.__pane = { setView: v => { setView(v); flush(); } };
      // この入口は JSX の変換を通らないので、部品を関数で組み立てる。
      render(() => createComponent(PlanPane, { get view() { return view(); }, scope: 'p1', onAskCompanion: () => {} }), document.getElementById('root'));
      flush();
    `, resolveDir: import.meta.dir, loader: "tsx" },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

const svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 12000 8000'></svg>";
const geometry: FloorGeometry = { view_box: [0, 0, 12000, 8000], points: [], grid: { x: [], y: [] }, walls: [], openings: [], rooms: [] };
/** 1F の図が 1 枚ある案件。`key` があれば、GPU で描ける図。`shape` は、その図の幾何。 */
const view = (key?: string, shape: FloorGeometry = geometry): PlanView => ({
  documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: shape, ...(key ? { scene_key: key } : {}) }] }],
  error: null,
});

async function mount(initial: PlanView) {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  win.document.body.innerHTML = '<div class="app-shell"><main class="app-stage"><div id="root"></div></main></div>';
  const messages: { kind: string; cmd: { op: string; key?: string; center?: number[]; zoom?: number } }[] = [];
  Object.assign(win, { ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) }, __initialView: initial });
  // 疑似の DOM は配置を計算しないので、表示域の場所だけ決めておく。
  (win.HTMLElement.prototype as unknown as { getBoundingClientRect(): object }).getBoundingClientRect = function (this: { classList: { contains(name: string): boolean } }) {
    const r = this.classList.contains("planviewer-canvas") ? { left: 240, top: 76, width: 600, height: 400 } : { left: 0, top: 0, width: 0, height: 0 };
    return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height };
  };
  win.eval(bundle);
  const settle = async () => { await win.happyDOM.waitUntilComplete(); };
  await settle();
  const openButton = () => Array.from(win.document.querySelectorAll("button")).find(b => b.textContent?.trim() === "大きく開く");
  const viewer = () => win.document.querySelector(".planviewer-host");
  const answer = (enabled: boolean) => win.dispatchEvent(new win.CustomEvent("gfp:plan-gpu", { detail: { enabled } }));
  const setView = (next: PlanView) => (win as unknown as { __pane: { setView(v: PlanView): void } }).__pane.setView(next);
  return { win, messages, settle, openButton, viewer, answer, setView };
}

test("「大きく開く」は、native が使えると答えてから、GPU で描ける図にだけ出す", async () => {
  const { messages, settle, openButton, answer, setView } = await mount(view("k1"));
  // 使えるかを 1 回だけ尋ねる。答えが来るまで、ボタンは出さない。
  expect(messages.filter(m => m.kind === "plan_gpu").map(m => m.cmd.op)).toEqual(["query"]);
  expect(openButton()).toBeUndefined();
  // 使えないと答えたら、出さない。
  answer(false);
  await settle();
  expect(openButton()).toBeUndefined();
  // 使えると答えたら、出す。
  answer(true);
  await settle();
  expect(openButton()).toBeDefined();
  // GPU で描けない図（鍵が無い）では、出さない。
  setView(view());
  await settle();
  expect(openButton()).toBeUndefined();
});

test("開けない図に切り替わったら閉じる。開ける図に戻っても、勝手には開き直さない", async () => {
  const { settle, openButton, viewer, answer, setView } = await mount(view("k1"));
  answer(true);
  await settle();
  openButton()!.click();
  await settle();
  expect(viewer()).not.toBeNull();
  // 図面文書が変わり、同じ階が GPU で描けなくなった。
  setView(view());
  await settle();
  expect(viewer()).toBeNull();
  // 描ける図に戻った。ボタンは戻るが、表示域は閉じたまま。
  setView(view("k2"));
  await settle();
  expect(openButton()).toBeDefined();
  expect(viewer()).toBeNull();
  // 押せば、また開く。
  openButton()!.click();
  await settle();
  expect(viewer()).not.toBeNull();
});

test("同じ図が配り直されても、描く指示を送り直さない", async () => {
  const { messages, settle, openButton, answer, setView } = await mount(view("k1"));
  answer(true);
  await settle();
  openButton()!.click();
  await settle();
  const shows = () => messages.filter(m => m.cmd.op === "show").length;
  const before = shows();
  expect(before).toBeGreaterThan(0);
  // 案件フォルダを読み直すたびに、中身の同じ図が、新しい値として届く。
  setView(view("k1"));
  await settle();
  setView(view("k1"));
  await settle();
  expect(shows()).toBe(before);
});

test("図面文書が変わって図が左へ広がっても、同じ場所を見続ける", async () => {
  // 通り芯 X1（文書の 0 mm）が、図の座標で 2600 の所にある図。図の原点は、文書の -2600 に当たる。
  const before: FloorGeometry = { ...geometry, grid: { x: [{ name: "X1", x: 2600, at_mm: 0 }], y: [{ name: "Y1", y: 5400, at_mm: 0 }] } };
  // 図面文書に、左へ 3000 mm はみ出す形が足された。図の原点が左へ動き、X1 は図の座標で 5600 に来る。
  const after: FloorGeometry = { ...geometry, view_box: [0, 0, 15000, 8000], grid: { x: [{ name: "X1", x: 5600, at_mm: 0 }], y: [{ name: "Y1", y: 5400, at_mm: 0 }] } };
  const { messages, settle, openButton, answer, setView } = await mount(view("k1", before));
  answer(true);
  await settle();
  openButton()!.click();
  await settle();
  const last = () => messages.filter(m => m.cmd.op === "show").at(-1)!.cmd;
  const first = last();
  setView(view("k2", after));
  await settle();
  expect(last().key).toBe("k2");
  expect(last().zoom).toBe(first.zoom);
  // 同じ壁や部屋は、図の座標で 3000 右に来る。カメラも 3000 右へ直す。
  expect(last().center).toEqual([first.center![0] + 3000, first.center![1]]);
});
