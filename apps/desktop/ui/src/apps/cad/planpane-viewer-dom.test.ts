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
  expect(messages.filter(m => m.kind === "plan_gpu").map(m => m.cmd.op)).toEqual(["query"]);
  expect(openButton()).toBeUndefined();
  answer(false);
  await settle();
  expect(openButton()).toBeUndefined();
  answer(true);
  await settle();
  expect(openButton()).toBeDefined();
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
  setView(view());
  await settle();
  expect(viewer()).toBeNull();
  setView(view("k2"));
  await settle();
  expect(openButton()).toBeDefined();
  expect(viewer()).toBeNull();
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
  setView(view("k1"));
  await settle();
  setView(view("k1"));
  await settle();
  expect(shows()).toBe(before);
});

test("図面文書が変わって図が左へ広がっても、同じ場所を見続ける", async () => {
  const before: FloorGeometry = { ...geometry, grid: { x: [{ name: "X1", x: 2600, at_mm: 0 }], y: [{ name: "Y1", y: 5400, at_mm: 0 }] } };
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
  expect(last().center).toEqual([first.center![0] + 3000, first.center![1]]);
});
