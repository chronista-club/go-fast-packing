// design 42: 平面図を大きく開く表示域。開いている間の画面の状態と、native へ送る指示を、疑似の DOM で確かめる。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLElement } from "happy-dom";

let bundle: string;
const windows: Window[] = [];
beforeAll(async () => {
  const result = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web'; import { createComponent, createSignal, flush, Show } from 'solid-js';
      import PlanViewer from './components/PlanViewer';
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const [open, setOpen] = createSignal(true); const [key, setKey] = createSignal('k1');
      const [origin, setOrigin] = createSignal([null, null]);
      window.__viewer = { setOpen: v => { setOpen(v); flush(); }, setKey: v => { setKey(v); flush(); }, setOrigin: v => { setOrigin(v); flush(); }, closes: 0 };
      // この入口は JSX の変換を通らないので、部品を関数で組み立てる。
      render(() => createComponent(Show, { get when() { return open(); }, get children() {
        return createComponent(PlanViewer, { get sceneKey() { return key(); }, get origin() { return origin(); }, size: [12000, 8000], title: 'GFP/plan.gfp 1F',
          onClose: () => { window.__viewer.closes += 1; setOpen(false); flush(); } });
      } }), document.getElementById('root'));
      flush();
    `, resolveDir: import.meta.dir, loader: "tsx" },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

type Message = { kind: string; cmd: { op: string; key?: string; rect?: number[]; dpr?: number; center?: number[]; zoom?: number; background?: number[] } };

async function mount() {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  // 器（.app-shell）と、その中央の領域（.app-stage）。表示域は器の中に入り、中央の領域と同じ場所を占める。
  // 器の中には、表示域を開いている間も使える入力欄（サイドバーの名前の変更など）と dialog（会話履歴など）がある。
  win.document.body.innerHTML = '<div class="app-shell"><aside><input id="elsewhere"></aside><main class="app-stage"><div id="root"></div></main><dialog id="history"></dialog></div>';
  const messages: Message[] = [];
  Object.assign(win, { ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) } });
  // 疑似の DOM は配置を計算しないので、表示域の場所だけ決めておく。検査の途中で動かせる。
  let slot = { left: 240, top: 76, width: 600, height: 400 };
  const setSlot = (next: typeof slot) => { slot = next; };
  const rect = (el: HTMLElement) => el.classList.contains("planviewer-canvas") ? slot : { left: 0, top: 0, width: 0, height: 0 };
  (win.HTMLElement.prototype as unknown as { getBoundingClientRect(): object }).getBoundingClientRect = function (this: HTMLElement) { const r = rect(this); return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height }; };
  // 大きさの変化の知らせ（ResizeObserver）の代わり。見ている要素があるものだけに知らせる。
  const watchers: { callback: () => void; target: unknown }[] = [];
  class FakeResizeObserver {
    private entry: { callback: () => void; target: unknown };
    constructor(callback: () => void) { this.entry = { callback, target: null }; watchers.push(this.entry); }
    observe(target: unknown) { this.entry.target = target; }
    disconnect() { this.entry.target = null; }
  }
  const resized = () => { for (const w of watchers) if (w.target) w.callback(); };
  // 表示の倍率の問い合わせ（matchMedia）の代わり。本物と同じく、当てはまるかどうかが変わったときだけ知らせる。
  const queries: { dppx: number; matches: boolean; listeners: Set<() => void> }[] = [];
  const matchMedia = (query: string) => {
    const dppx = Number(/resolution:\s*([\d.]+)dppx/.exec(query)?.[1]);
    const entry = { dppx, matches: dppx === win.devicePixelRatio, listeners: new Set<() => void>() };
    queries.push(entry);
    return { addEventListener: (_: string, fn: () => void) => entry.listeners.add(fn), removeEventListener: (_: string, fn: () => void) => entry.listeners.delete(fn) };
  };
  const setScale = (next: number) => {
    Object.defineProperty(win, "devicePixelRatio", { value: next, configurable: true });
    for (const q of [...queries]) {
      const matches = q.dppx === next;
      if (matches !== q.matches) { q.matches = matches; for (const fn of [...q.listeners]) fn(); }
    }
  };
  // 今も残っている見張りの数。大きさの変化の知らせと、倍率の問い合わせ。
  const watching = () => ({ size: watchers.filter(w => w.target).length, scale: queries.reduce((n, q) => n + q.listeners.size, 0) });
  Object.assign(win, { ResizeObserver: FakeResizeObserver, matchMedia });
  win.eval(bundle);
  const settle = async () => { await win.happyDOM.waitUntilComplete(); };
  await settle();
  const shows = () => messages.filter(m => m.cmd.op === "show");
  const button = (label: string) => Array.from(win.document.querySelectorAll("button")).find(b => b.textContent?.trim() === label || b.getAttribute("aria-label") === label)!;
  const control = (win as unknown as { __viewer: { setOpen(v: boolean): void; setKey(v: string): void; setOrigin(v: [number | null, number | null]): void; closes: number } }).__viewer;
  const ops = () => messages.map(m => m.cmd.op);
  // 疑似の DOM の WheelEvent は指の位置を持たないので、後から足す。
  const wheelAt = (deltaY: number, x: number, y: number) => {
    const event = new win.WheelEvent("wheel", { deltaY, bubbles: true, cancelable: true });
    Object.defineProperties(event, { clientX: { value: x }, clientY: { value: y } });
    win.document.querySelector(".planviewer-canvas")!.dispatchEvent(event);
  };
  return { win, messages, shows, ops, settle, button, control, wheelAt, setSlot, resized, setScale, watching };
}

test("開いている間は中央の中身を隠して body を透明にし、図の鍵・場所・全体を収めるカメラを native へ送る", async () => {
  const { win, shows } = await mount();
  const shell = win.document.querySelector(".app-shell")!;
  expect(win.document.body.classList.contains("plan-viewer-open")).toBe(true);
  expect(shell.getAttribute("data-plan-viewer")).toBe("open");
  // 表示域は器の直下に入る（中央の領域と同じ grid の場所を占めるため）。
  const host = win.document.querySelector(".planviewer-host")!;
  expect(host.parentElement).toBe(shell);
  expect(host.querySelector(".planviewer-title")!.textContent).toBe("GFP/plan.gfp 1F");
  const last = shows().at(-1)!;
  expect(last.kind).toBe("plan_gpu");
  expect(last.cmd.key).toBe("k1");
  expect(last.cmd.rect).toEqual([240, 76, 600, 400]);
  expect(last.cmd.center).toEqual([6000, 4000]);
  expect(last.cmd.zoom).toBeCloseTo((600 / 12000) * 0.94, 9);
  expect(last.cmd.dpr).toBe(win.devicePixelRatio);
  expect(last.cmd.background).toHaveLength(3);
});

test("ドラッグで動かし、ホイールで拡大し、「全体」で戻す", async () => {
  const { win, shows, settle, button, wheelAt } = await mount();
  const canvas = win.document.querySelector(".planviewer-canvas")!;
  const fit = shows().at(-1)!.cmd;
  const pointer = (type: string, x: number, y: number) => canvas.dispatchEvent(new win.MouseEvent(type, { clientX: x, clientY: y, bubbles: true }));
  pointer("pointerdown", 500, 300);
  pointer("pointermove", 530, 280);
  pointer("pointerup", 530, 280);
  await settle();
  const moved = shows().at(-1)!.cmd;
  // 右へ 30 px・上へ 20 px 引いた。中心に来る点は、左へ・下へ移る。
  expect(moved.center![0]).toBeCloseTo(6000 - 30 / fit.zoom!, 6);
  expect(moved.center![1]).toBeCloseTo(4000 + 20 / fit.zoom!, 6);
  // 離したあとの動きでは動かない。
  pointer("pointermove", 900, 900);
  await settle();
  expect(shows().at(-1)!.cmd.center).toEqual(moved.center);

  wheelAt(-200, 540, 276);
  await settle();
  const zoomed = shows().at(-1)!.cmd;
  expect(zoomed.zoom!).toBeCloseTo(moved.zoom! * Math.exp(0.4), 9);
  // 表示域の中心（540, 276）を指して拡大したので、中心に来る点は変わらない。
  expect(zoomed.center![0]).toBeCloseTo(moved.center![0], 6);
  expect(zoomed.center![1]).toBeCloseTo(moved.center![1], 6);
  // 中心から右へ 100 px の点を指して拡大すると、その点（図面の同じ場所）は動かない。
  const pointed = zoomed.center![0] + 100 / zoomed.zoom!;
  wheelAt(-200, 640, 276);
  await settle();
  const again = shows().at(-1)!.cmd;
  expect(again.center![0] + 100 / again.zoom!).toBeCloseTo(pointed, 6);

  button("全体").click();
  await settle();
  expect(shows().at(-1)!.cmd.center).toEqual([6000, 4000]);
  expect(shows().at(-1)!.cmd.zoom).toBeCloseTo(fit.zoom!, 9);
});

test("図が変わったら、カメラはそのままで新しい鍵を送る", async () => {
  const { shows, settle, control, wheelAt } = await mount();
  wheelAt(-200, 640, 300);
  await settle();
  const before = shows().at(-1)!.cmd;
  control.setKey("k2");
  await settle();
  const after = shows().at(-1)!.cmd;
  expect(after.key).toBe("k2");
  expect(after.zoom).toBe(before.zoom);
  expect(after.center).toEqual(before.center);
  expect(Number.isFinite(after.center![0])).toBe(true);
});

test("閉じたら、描くのをやめるよう native へ伝え、画面を元に戻す", async () => {
  const { win, messages, settle, button } = await mount();
  button("閉じる").click();
  await settle();
  expect(messages.at(-1)!.cmd.op).toBe("hide");
  expect(win.document.body.classList.contains("plan-viewer-open")).toBe(false);
  expect(win.document.querySelector(".app-shell")!.hasAttribute("data-plan-viewer")).toBe(false);
  expect(win.document.querySelector(".planviewer-host")).toBeNull();
});

test("Escape でも閉じる", async () => {
  const { win, messages, settle } = await mount();
  win.dispatchEvent(new win.KeyboardEvent("keydown", { key: "Escape" }));
  await settle();
  expect(messages.at(-1)!.cmd.op).toBe("hide");
  expect(win.document.querySelector(".planviewer-host")).toBeNull();
});

test("ほかの操作の Escape では閉じない", async () => {
  const { win, settle, control } = await mount();
  const open = () => win.document.querySelector(".planviewer-host") != null;
  const escape = (init: object, target: { dispatchEvent(e: unknown): boolean } = win) => {
    const event = new win.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true, ...init });
    target.dispatchEvent(event);
    return event;
  };
  // Escape でないキー。
  win.dispatchEvent(new win.KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  win.dispatchEvent(new win.KeyboardEvent("keydown", { key: "a", bubbles: true }));
  // 日本語入力の変換の取り消し。WKWebView は keyCode 229 だけを付けて届けることがある。
  escape({ isComposing: true });
  escape({ keyCode: 229 });
  // サイドバーの名前の変更のように、入力欄で押した Escape。
  escape({}, win.document.getElementById("elsewhere")!);
  // ほかの部品が処理を済ませた Escape。
  win.document.addEventListener("keydown", e => e.preventDefault(), { once: true });
  escape({}, win.document.body);
  // 会話履歴などの dialog が開いている間の Escape（dialog が自分を閉じる）。
  win.document.getElementById("history")!.setAttribute("open", "");
  escape({});
  await settle();
  expect(open()).toBe(true);
  expect(control.closes).toBe(0);
  // dialog が閉じたあとの Escape では閉じる。
  win.document.getElementById("history")!.removeAttribute("open");
  escape({});
  await settle();
  expect(open()).toBe(false);
  expect(control.closes).toBe(1);
  // 閉じたあとの Escape は、もう受けない。
  escape({});
  await settle();
  expect(control.closes).toBe(1);
});

test("操作の直後に閉じても、閉じたあとに描く指示を送らない", async () => {
  const { ops, settle, button, wheelAt } = await mount();
  // ホイールの指示は、次のフレームでまとめて送る。その前に閉じる。
  wheelAt(-200, 540, 276);
  button("閉じる").click();
  await settle();
  const sent = ops();
  expect(sent.at(-1)).toBe("hide");
  expect(sent.slice(sent.lastIndexOf("hide"))).toEqual(["hide"]);
});

test("縮小は全体が収まる大きさの 1/4 まで、拡大は 1 mm = 4 px まで。「−」「＋」は 1.25 倍ずつ", async () => {
  const { shows, settle, button } = await mount();
  const fit = shows().at(-1)!.cmd;
  button("拡大").click();
  await settle();
  const once = shows().at(-1)!.cmd;
  expect(once.zoom!).toBeCloseTo(fit.zoom! * 1.25, 9);
  // 表示域の中心を動かさない。
  expect(once.center).toEqual(fit.center);
  button("縮小").click();
  await settle();
  expect(shows().at(-1)!.cmd.zoom!).toBeCloseTo(fit.zoom!, 9);
  for (let i = 0; i < 40; i++) button("縮小").click();
  await settle();
  expect(shows().at(-1)!.cmd.zoom!).toBeCloseTo(fit.zoom! / 4, 9);
  for (let i = 0; i < 80; i++) button("拡大").click();
  await settle();
  expect(shows().at(-1)!.cmd.zoom!).toBe(4);
});

test("表示域の大きさや場所が変わったら、測り直して送る", async () => {
  const { win, shows, settle, setSlot, wheelAt } = await mount();
  // 窓の大きさが変わった。
  setSlot({ left: 240, top: 76, width: 900, height: 500 });
  win.dispatchEvent(new win.Event("resize"));
  await settle();
  expect(shows().at(-1)!.cmd.rect).toEqual([240, 76, 900, 500]);
  // チャットパネルを左へ移した。表示域は、大きさを変えずに右へ動く（大きさの変化だけを見ていると気づかない）。
  setSlot({ left: 680, top: 76, width: 900, height: 500 });
  win.document.querySelector(".app-shell")!.setAttribute("data-companion", "left");
  await settle();
  expect(shows().at(-1)!.cmd.rect).toEqual([680, 76, 900, 500]);
  // きっかけが届かなくても、次に送るときには測り直す。測り直しで場所が変わっても、送るのは 1 回。
  setSlot({ left: 700, top: 80, width: 900, height: 500 });
  const before = shows().length;
  wheelAt(-100, 1150, 330);
  await settle();
  expect(shows().at(-1)!.cmd.rect).toEqual([700, 80, 900, 500]);
  expect(shows().length).toBe(before + 1);
});

test("表示域の大きさが変わったら、測り直して送る（チャットパネルの開閉など）", async () => {
  const { shows, settle, setSlot, resized } = await mount();
  // チャットパネルを畳むと、表示域の幅が広がる。器の属性は変わらないので、大きさの変化の知らせだけが頼り。
  setSlot({ left: 240, top: 76, width: 992, height: 400 });
  resized();
  await settle();
  expect(shows().at(-1)!.cmd.rect).toEqual([240, 76, 992, 400]);
});

test("表示の倍率が変わるたびに、送り直す", async () => {
  const { win, shows, settle, setScale } = await mount();
  const first = win.devicePixelRatio;
  // 倍率の違うディスプレイへ窓を移した。
  setScale(first + 1);
  await settle();
  expect(shows().at(-1)!.cmd.dpr).toBe(first + 1);
  // さらに別の倍率へ。開いたときの倍率にも、1 つ前の倍率にも戻らない変化。
  setScale(first + 2);
  await settle();
  expect(shows().at(-1)!.cmd.dpr).toBe(first + 2);
  // 元の倍率へ戻したとき。
  setScale(first);
  await settle();
  expect(shows().at(-1)!.cmd.dpr).toBe(first);
});

test("倍率の見張りは 1 つだけ持ち、閉じたら大きさと倍率の見張りを残さない", async () => {
  const { win, settle, control, setScale, watching } = await mount();
  expect(watching()).toEqual({ size: 1, scale: 1 });
  // 倍率が変わるたびに作り直す。前の問い合わせを残さない。
  setScale(win.devicePixelRatio + 1);
  setScale(win.devicePixelRatio + 1);
  await settle();
  expect(watching()).toEqual({ size: 1, scale: 1 });
  control.setOpen(false);
  await settle();
  expect(watching()).toEqual({ size: 0, scale: 0 });
});

test("図の原点が動いたら、同じ場所を見続ける", async () => {
  const { shows, settle, control } = await mount();
  control.setOrigin([-2600, 9880]);
  await settle();
  const before = shows().at(-1)!.cmd;
  // 図面文書が変わり、図が左へ 3000 mm、上へ 1000 mm 広がった。原点が動き、図の鍵も変わる。
  control.setOrigin([-5600, 10880]);
  control.setKey("k2");
  await settle();
  const after = shows().at(-1)!.cmd;
  expect(after.key).toBe("k2");
  expect(after.zoom).toBe(before.zoom);
  expect(after.center).toEqual([before.center![0] + 3000, before.center![1] + 1000]);
});

test("テーマが変わったら、図の外側の色を送り直す", async () => {
  const { win, shows, settle } = await mount();
  const before = shows().length;
  win.document.documentElement.setAttribute("data-theme", "another-dark");
  await settle();
  expect(shows().length).toBe(before + 1);
});

test("開いている間、body は透明になり、窓の上端の帯は自分でページの背景色を塗る", async () => {
  // 帯はふだん色を持たず、body の色が見えている。body を透明にすると、下の描画面の色が帯に出る。
  // その色は画面の色と数値がわずかにずれるので（実アプリで 2 段階）、帯は画面の側で塗る。
  const styles = await Bun.file(new URL("../../index.css", import.meta.url)).text();
  const win = new Window();
  windows.push(win);
  const style = win.document.createElement("style");
  style.textContent = `:root { --color-surface-bg-base: rgb(1, 2, 3); }\n${styles}`;
  win.document.head.appendChild(style);
  win.document.body.innerHTML = '<div class="app-shell"><div class="window-bar"></div><main class="app-stage"></main></div>';
  const shell = win.document.querySelector(".app-shell")!;
  const color = (selector: string) => win.getComputedStyle(win.document.querySelector(selector)!).backgroundColor;
  const visibility = () => win.getComputedStyle(win.document.querySelector(".app-stage")!).visibility;

  expect(color("body")).toBe("rgb(1, 2, 3)");
  expect(color(".window-bar")).not.toBe("rgb(1, 2, 3)");
  expect(visibility()).not.toBe("hidden");

  win.document.body.classList.add("plan-viewer-open");
  shell.setAttribute("data-plan-viewer", "open");
  expect(color("body")).toBe("transparent");
  expect(color(".window-bar")).toBe("rgb(1, 2, 3)");
  expect(visibility()).toBe("hidden");
});
