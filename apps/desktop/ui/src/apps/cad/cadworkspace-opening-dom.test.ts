// design 39 単位 3d（二切れ目）: 開口（扉・窓）の新設と削除。作業場で置く・寸法を直す・プレビュー・採用・消すを、疑似の DOM で確かめる。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window } from "happy-dom";
import type { EditCommand, PlanPreview } from "./edit";
import type { FloorGeometry, PlanView } from "./plan";

let bundle: string;
const windows: Window[] = [];
beforeAll(async () => {
  const result = await build({
    stdin: { contents: `
      import { render } from '@solidjs/web'; import { createComponent, createSignal, flush } from 'solid-js';
      import CadWorkspace from './components/CadWorkspace';
      const origDispatch = EventTarget.prototype.dispatchEvent;
      EventTarget.prototype.dispatchEvent = function(e) { const r = origDispatch.call(this, e); try { flush(); } catch {} return r; };
      const origClick = HTMLElement.prototype.click;
      HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
      const [plan, setPlan] = createSignal(window.__initialPlan);
      const [step, setStep] = createSignal('plan');
      const [project, setProject] = createSignal('p1');
      // この入口は JSX の変換を通らないので、部品を関数で組み立てる。
      render(() => createComponent(CadWorkspace, {
        get projectId() { return project(); }, projectName: '検査の案件', sources: null,
        get plan() { return plan(); }, get step() { return step(); }, onStep: setStep,
        onAsk: () => true, onMention: () => true,
      }), document.getElementById('root'));
      flush();
      window.__workspace = { setPlan: v => { setPlan(v); flush(); }, setStep: v => { setStep(v); flush(); }, setProject: v => { setProject(v); flush(); } };
    `, resolveDir: import.meta.dir, loader: "tsx" },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

const svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 12000 9000'></svg>";
// 図は 12000 × 9000 mm。検査では 600 × 450 px の箱に収まるので、1 px = 20 mm。`x2` は通り芯 X2 の文書の位置。
const geometry = (x2 = 1820): FloorGeometry => ({
  view_box: [0, 0, 12000, 9000],
  points: [
    { name: "a", x: 400, y: 8400, doc_x: 0, doc_y: 0 },
    { name: "b", x: 4040, y: 8400, doc_x: 3640, doc_y: 0 },
    { name: "c", x: 4040, y: 4760, doc_x: 3640, doc_y: 3640 },
  ],
  grid: {
    x: [{ name: "X2", x: 400 + x2, at_mm: x2, line: [[400 + x2, 400], [400 + x2, 8800]] }],
    y: [{ name: "Y2", y: 6580, at_mm: 1820, line: [[400, 6580], [11000, 6580]] }],
  },
  walls: [
    { name: "w1", kind: "exterior", thickness_mm: 150, from: "a", to: "b", axis: [[400, 8400], [4040, 8400]], polygon: [[400, 8325], [4040, 8325], [4040, 8475], [400, 8475]] },
    // 短い壁（長さ 600）。扉（幅 780）は置けない。
    { name: "w-short", kind: "partition", thickness_mm: 100, from: "c", to: "e", axis: [[4040, 4760], [4640, 4760]], polygon: [[4040, 4710], [4640, 4710], [4640, 4810], [4040, 4810]] },
  ],
  openings: [{ name: "d1", kind: "door", wall: "w1", at_mm: 1200, width_mm: 800, polygon: [[1200, 8325], [2000, 8325], [2000, 8475], [1200, 8475]] }],
  rooms: [{ name: "LDK", use: "居間", polygon: [[400, 8400], [4040, 8400], [4040, 4760], [400, 4760]] }],
});
const report = { errors: [], warnings: [], floors: [] };
const plan = (version = "v1", shape = geometry()): PlanView => ({
  documents: [{
    path: "GFP/plan.gfp", mtime_ms: 5, version, report,
    sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: shape }],
    floors: [{ floor: "1F", geometry: shape }],
  }],
  error: null,
});

type Message = { kind: string; cmd: { type: string; request_id: string; project_id: string; document: string; command?: EditCommand; base_version?: string } };

async function mount(initial: PlanView = plan()) {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  // 応答の時間切れ（15 秒）を待たずに試すため、`quick(true)` の間に始めた依頼だけ、その時間を縮める。
  let quickTimeout = false;
  const original = win.setTimeout.bind(win);
  win.setTimeout = ((fn: () => void, ms?: number) => original(fn, quickTimeout && ms === 15_000 ? 1 : ms)) as typeof win.setTimeout;
  const quick = (on: boolean) => { quickTimeout = on; };
  win.document.body.innerHTML = '<div class="app-shell"><main class="app-stage"><div id="root"></div></main></div>';
  const messages: Message[] = [];
  Object.assign(win, { ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) }, __initialPlan: initial });
  // 疑似の DOM は配置を計算しないので、図の箱の大きさを決めておく。
  for (const [name, value] of [["clientWidth", 600], ["clientHeight", 450], ["offsetLeft", 0], ["offsetTop", 0]] as const) {
    Object.defineProperty(win.HTMLImageElement.prototype, name, { get: () => value, configurable: true });
  }
  // 層の箱（画面の座標）。図は 600 × 450 px に収まるので、1 px = 20 mm。
  (win.Element.prototype as unknown as { getBoundingClientRect(): object }).getBoundingClientRect = function (this: { classList?: { contains(name: string): boolean } }) {
    const r = this.classList?.contains("planpane-overlay") ? { left: 0, top: 0, width: 600, height: 450 } : { left: 0, top: 0, width: 0, height: 0 };
    return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height };
  };
  win.eval(bundle);
  await win.happyDOM.waitUntilComplete();
  // 載せた後は、次の一巡だけ待つ。プレビューの依頼には 15 秒の時間切れがあり、疑似の DOM の「全部終わるまで待つ」では、それまで待ってしまう。
  const settle = () => new Promise<void>(resolve => setTimeout(resolve, 0));
  const overlay = () => win.document.querySelector(".planpane-overlay")!;
  const hit = (selector: string) => overlay().querySelector(selector)!;
  const pointer = (target: { dispatchEvent(e: unknown): boolean }, type: string, x: number, y: number) =>
    target.dispatchEvent(new win.PointerEvent(type, { clientX: x, clientY: y, button: 0, buttons: type === "pointerup" || type === "pointercancel" ? 0 : 1, pointerId: 1, bubbles: true, cancelable: true }));
  /** 図形を押して、`by` px 動かして離す。 */
  const drag = async (selector: string, by: [number, number]) => {
    const shape = hit(selector);
    pointer(shape, "pointerdown", 200, 200);
    pointer(shape, "pointermove", 200 + by[0], 200 + by[1]);
    pointer(shape, "pointerup", 200 + by[0], 200 + by[1]);
    await settle();
  };
  const click = (target: { dispatchEvent(e: unknown): boolean }, x = 0, y = 0) => target.dispatchEvent(new win.MouseEvent("click", { clientX: x, clientY: y, bubbles: true, cancelable: true }));
  const key = (name: string) => { const e = new win.KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }); win.document.body.dispatchEvent(e); return e; };
  const card = () => win.document.querySelector(".cad-opening-draft");
  const hint = () => win.document.querySelector(".cad-place-hint")?.textContent ?? null;
  const field = (label: string) => win.document.querySelector(`input[aria-label="${label}"]`) as unknown as HTMLInputElement | null;
  const type = (label: string, text: string) => { const input = field(label)!; input.value = text; input.dispatchEvent(new win.Event("input", { bubbles: true }) as unknown as Event); };
  const button = (label: string) => Array.from(win.document.querySelectorAll("button")).find(b => b.textContent?.trim() === label) as unknown as HTMLButtonElement | undefined;
  const heading = () => win.document.querySelector(".cad-selection h3")?.textContent ?? null;
  const previews = () => messages.filter(m => m.cmd.type === "plan_preview");
  /** native からのプレビューの応答。`shape` は、コマンドを当てた後の形。 */
  const answer = async (request: Message, shape: FloorGeometry) => {
    // 疑似の native: 足すコマンドなら、足した開口の名前を載せる（本物は cad-plan の `AppliedEdit::added`）。
    const op = request.cmd.command?.op;
    const now = op === "add_opening" ? shape.openings.filter(o => !geometry().openings.some(b => b.name === o.name))
      : op === "add_wall" ? shape.walls.filter(w => !geometry().walls.some(b => b.name === w.name)) : [];
    const added = now.length === 1 ? now[0].name : null;
    const preview: PlanPreview = { document: request.cmd.document, base_version: "v1", command: request.cmd.command!, summary: "検査のプレビュー", added, report, floors: [{ floor: "1F", geometry: shape, svg }], orbit: null };
    win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: request.cmd.project_id, request_id: request.cmd.request_id, error: null, preview } }));
    await settle();
  };
  const workspace = (win as unknown as { __workspace: { setPlan(v: PlanView): void; setStep(v: string): void; setProject(v: string): void } }).__workspace;
  const edited = (request: Message) => win.dispatchEvent(new win.CustomEvent("gfp:plan-edit", { detail: { project_id: request.cmd.project_id, request_id: request.cmd.request_id, error: null, conflict: false } }));
  return { win, messages, settle, overlay, hit, drag, click, key, card, hint, field, type, button, heading, previews, answer, edited, workspace, quick };
}


/** 1F の図に、開口を 1 つ足した形。 */
const withOpening = (name: string, kind: "door" | "window", at: number, width: number) => {
  const g = geometry();
  g.openings = [...g.openings, { name, kind, wall: "w1", at_mm: at, width_mm: width, polygon: [[400 + at - width / 2, 8325], [400 + at + width / 2, 8325], [400 + at + width / 2, 8475], [400 + at - width / 2, 8475]] }];
  return g;
};
const panes = (messages: Message[]) => messages.filter(m => m.kind === "pane").map(m => m.cmd.type);

test("「扉を足す」を押してから壁を押すと、そこに既定の幅の扉を置いてプレビューを頼む。図面文書には書かない", async () => {
  const { messages, button, overlay, hit, click, card, hint, field, previews, settle } = await mount();
  expect(button("扉を足す")!.getAttribute("aria-pressed")).toBe("false");
  button("扉を足す")!.click();
  await settle();
  expect(button("扉を足す")!.getAttribute("aria-pressed")).toBe("true");
  expect(overlay().classList.contains("placing")).toBe(true);
  expect(hint()).toContain("扉を置く壁を押してください");
  // 壁 w1 の芯の上、図の x = 2220 mm（画面 111 px）。from（x = 400）から 1820。
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "add_opening", floor: "1F", kind: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null, name: null }]);
  expect(panes(messages)).toEqual(["plan_preview"]);
  // 置いたら、置くのは終わる。新しい扉の札に、位置と寸法が入っている。
  expect(overlay().classList.contains("placing")).toBe(false);
  expect(card()!.querySelector("h3")!.textContent).toBe("新しい扉（壁 w1）");
  expect([field("新しい開口の位置 (mm)")!.value, field("新しい開口の幅 (mm)")!.value, field("新しい開口の高さ (mm)")!.value]).toEqual(["1820", "780", "2000"]);
  // 扉には腰高の欄が無い。
  expect(field("新しい開口の腰高 (mm)")).toBeNull();
});

test("窓は既定の寸法と腰高で置く", async () => {
  const { button, hit, click, field, previews, settle } = await mount();
  button("窓を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  expect(previews()[0].cmd.command).toEqual({ op: "add_opening", floor: "1F", kind: "window", wall: "w1", at: 1820, width: 1650, height: 1100, sill: 900, name: null });
  expect(field("新しい開口の腰高 (mm)")!.value).toBe("900");
});

test("置いている間は、壁のほかを押しても選ばない。Escape でやめる（ほかの部品に渡さない）", async () => {
  const { button, overlay, hit, click, key, heading, previews, hint, settle } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="room"]'), 100, 300);
  click(hit('circle[data-kind="point"][data-name="c"]'), 202, 238);
  await settle();
  expect(heading()).toBeNull();
  expect(previews()).toEqual([]);
  expect(hint()).toContain("扉を置く壁を押してください");
  const escape = key("Escape");
  await settle();
  expect(escape.defaultPrevented).toBe(true);
  expect(overlay().classList.contains("placing")).toBe(false);
  expect(hint()).toBeNull();
  // やめた後は、今までどおり選べる。
  click(hit('polygon[data-kind="room"]'), 100, 300);
  await settle();
  expect(heading()).toContain("部屋 LDK");
  // もう一度押すと、置くのをやめる（押したまま）。
  button("窓を足す")!.click();
  await settle();
  button("窓を足す")!.click();
  await settle();
  expect(overlay().classList.contains("placing")).toBe(false);
});

test("開口より短い壁には置けない。理由を出し、置き続ける", async () => {
  const { button, overlay, hit, click, previews, settle, win } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w-short"]'), 217, 238);
  await settle();
  expect(previews()).toEqual([]);
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("壁 w-short は扉の幅（780 mm）より短いので置けません");
  expect(overlay().classList.contains("placing")).toBe(true);
});

test("採用すると足した開口を書き、書いた後はその開口を選ぶ", async () => {
  const { messages, button, hit, click, previews, answer, edited, heading, card, settle, workspace } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  expect(adopt.cmd.command).toEqual({ op: "add_opening", floor: "1F", kind: "door", wall: "w1", at: 1820, width: 780, height: 2000, sill: null, name: null });
  expect(adopt.cmd.base_version).toBe("v1");
  // native と同じ順: 新しい版を配り直してから、結果を返す。
  workspace.setPlan(plan("v2", withOpening("D2", "door", 1820, 780)));
  edited(adopt);
  await settle();
  expect(card()).toBeNull();
  expect(heading()).toBe("開口 D2（door、壁 w1、位置 1,820 mm、幅 780 mm）");
});

test("寸法を直すとプレビューは外れ、「プレビュー」で直した値を頼み直す。「足すのをやめる」で札を閉じる", async () => {
  const { button, hit, click, type, previews, answer, card, settle, win } = await mount();
  button("窓を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("AW1", "window", 1820, 1650));
  expect(button("採用する")).toBeDefined();
  type("新しい開口の幅 (mm)", "1200");
  await settle();
  expect(button("採用する")).toBeUndefined();
  button("プレビュー")!.click();
  await settle();
  expect(previews().at(-1)!.cmd.command).toEqual({ op: "add_opening", floor: "1F", kind: "window", wall: "w1", at: 1820, width: 1200, height: 1100, sill: 900, name: null });
  await answer(previews().at(-1)!, withOpening("AW1", "window", 1820, 1200));
  // 数でない寸法では、頼めない。
  type("新しい開口の高さ (mm)", "");
  await settle();
  expect((button("プレビュー") as unknown as { disabled: boolean }).disabled).toBe(true);
  button("足すのをやめる")!.click();
  await settle();
  expect(card()).toBeNull();
  expect(win.document.querySelector(".cad-preview-banner")).toBeNull();
});

test("足している途中で図の要素を選ぶと、足すのをやめる（開口を選んでも）", async () => {
  const { button, hit, click, previews, answer, card, heading, settle } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  expect(card()).toBeNull();
  expect(heading()).toContain("開口 d1");
  expect(button("採用する")).toBeUndefined();
});

test("置いている間は、余白を押しても選択を外さず、図形を掴んでも動かさない", async () => {
  const { win, button, hit, click, overlay, heading, settle } = await mount();
  click(hit('circle[data-kind="point"][data-name="c"]'));
  await settle();
  button("扉を足す")!.click();
  await settle();
  click(overlay());
  await settle();
  expect(heading()).toContain("点 c");
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  const fire = (type: string, x: number) => line.dispatchEvent(new win.PointerEvent(type, { clientX: x, clientY: 200, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, bubbles: true, cancelable: true }));
  fire("pointerdown", 111);
  fire("pointermove", 140);
  await settle();
  expect(overlay().querySelector(".planpane-drag")).toBeNull();
  fire("pointerup", 140);
});

test("選んだ開口は「この開口を消す」でプレビューし、採用で消す。消した後は選択を外す", async () => {
  const { messages, button, hit, click, previews, answer, edited, heading, settle, workspace } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  button("この開口を消す")!.click();
  await settle();
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "remove_opening", floor: "1F", name: "d1" }]);
  const gone = geometry();
  gone.openings = [];
  await answer(previews()[0], gone);
  expect(button("採用する")).toBeDefined();
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  expect(adopt.cmd.command).toEqual({ op: "remove_opening", floor: "1F", name: "d1" });
  workspace.setPlan(plan("v2", gone));
  edited(adopt);
  await settle();
  expect(heading()).toBeNull();
});

test("消すプレビューは、別の要素を選ぶか値を変えると外れる", async () => {
  const { button, hit, click, previews, answer, type, settle } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  button("この開口を消す")!.click();
  await settle();
  const gone = geometry();
  gone.openings = [];
  await answer(previews()[0], gone);
  // 消すのをやめて、幅を直したくなった。
  type("幅 (mm)", "900");
  await settle();
  expect(button("採用する")).toBeUndefined();
  button("プレビュー")!.click();
  await settle();
  expect(previews().at(-1)!.cmd.command).toEqual({ op: "set_opening", floor: "1F", name: "d1", at: null, width: 900 });
});

test("足す・消すボタンは平面の STEP だけ。応答を待っている間は押せない", async () => {
  const { button, hit, click, settle, workspace } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  button("この開口を消す")!.click();
  await settle();
  // プレビューの応答を待っている。
  expect((button("扉を足す") as unknown as { disabled: boolean }).disabled).toBe(true);
  expect((button("この開口を消す") as unknown as { disabled: boolean }).disabled).toBe(true);
  workspace.setStep("axo");
  await settle();
  expect(button("扉を足す")).toBeUndefined();
  expect(button("窓を足す")).toBeUndefined();
});

test("消すプレビューを出したまま点をドラッグすると、消すのはやめて点を動かす方を頼む", async () => {
  const { button, hit, click, drag, previews, answer, heading, settle } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  button("この開口を消す")!.click();
  await settle();
  const gone = geometry();
  gone.openings = [];
  await answer(previews()[0], gone);
  await drag('circle[data-kind="point"][data-name="c"]', [5, 0]);
  expect(heading()).toContain("点 c");
  expect(previews().at(-1)!.cmd.command).toEqual({ op: "move_point", floor: "1F", name: "c", x: 3740, y: 3640 });
});

test("扉を置いた札が出ている間に点をドラッグすると、足すのはやめて点を動かす方を頼む", async () => {
  const { button, hit, click, drag, previews, answer, card, settle } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  await drag('circle[data-kind="point"][data-name="c"]', [5, 0]);
  expect(card()).toBeNull();
  expect(previews().at(-1)!.cmd.command).toEqual({ op: "move_point", floor: "1F", name: "c", x: 3740, y: 3640 });
});

test("置いている間に別の依頼が始まったら、置くのをやめる", async () => {
  const { button, hit, click, overlay, previews, settle } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  button("扉を足す")!.click();
  await settle();
  // 置いている間も、選んだ開口の札のボタンは押せる。
  button("この開口を消す")!.click();
  await settle();
  expect(overlay().classList.contains("placing")).toBe(false);
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  expect(previews().map(m => m.cmd.command!.op)).toEqual(["remove_opening"]);
});

test("ほかのプレビューを見せている間に「扉を足す」を押すと、そのプレビューを外す（押す壁は図面文書の形）", async () => {
  const { button, hit, click, drag, previews, answer, settle, win } = await mount();
  await drag('circle[data-kind="point"][data-name="c"]', [5, 0]);
  await answer(previews()[0], geometry());
  expect(win.document.querySelector(".cad-preview-banner")).not.toBeNull();
  button("扉を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-preview-banner")).toBeNull();
  // 実物と同じく、押す・離す・クリックの順（ドラッグの直後のクリックは捨てられるので、押すところから送る）。
  const wall = hit('polygon[data-kind="wall"][data-name="w1"]');
  for (const type of ["pointerdown", "pointerup"]) wall.dispatchEvent(new win.PointerEvent(type, { clientX: 111, clientY: 420, button: 0, buttons: type === "pointerdown" ? 1 : 0, pointerId: 1, bubbles: true, cancelable: true }));
  click(wall, 111, 420);
  await settle();
  expect(previews().at(-1)!.cmd.command).toMatchObject({ op: "add_opening", at: 1820 });
});

test("位置の欄を空にしたらプレビューを頼めない（0 として扱わない）", async () => {
  const { button, hit, click, type, settle, previews, answer } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  // 応答が届いた後は押せる。
  expect((button("プレビュー") as unknown as { disabled: boolean }).disabled).toBe(false);
  type("新しい開口の位置 (mm)", "");
  await settle();
  expect((button("プレビュー") as unknown as { disabled: boolean }).disabled).toBe(true);
});

test("置くと選択の札を閉じる。平面の STEP を離れる・案件が変わると、置くのも作りかけもやめる", async () => {
  const { button, hit, click, heading, card, settle, workspace, overlay, previews, answer } = await mount();
  click(hit('circle[data-kind="point"][data-name="c"]'));
  await settle();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  expect(heading()).toBeNull();
  expect(card()).not.toBeNull();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  workspace.setStep("axo");
  await settle();
  workspace.setStep("plan");
  await settle();
  expect(card()).toBeNull();
  button("窓を足す")!.click();
  await settle();
  expect(overlay().classList.contains("placing")).toBe(true);
  workspace.setProject("p2");
  await settle();
  expect(overlay().classList.contains("placing")).toBe(false);
});

test("壁の形が図面文書から読めないときは、短いのでなく、その理由を出す", async () => {
  const shape = geometry();
  // 図の上の当たりはあるが、図面文書から導いた値には形が無い（芯の長さが 0、多角形も無い）。
  const doc = plan();
  doc.documents[0].floors = [{ floor: "1F", geometry: { ...shape, walls: shape.walls.map(w => (w.name === "w1" ? { ...w, axis: [[400, 8400], [400, 8400]], polygon: [] } : w)) } }];
  const { button, hit, click, previews, settle, win } = await mount(doc);
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  expect(previews()).toEqual([]);
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("壁 w1 の形が図面文書から読めないので置けません");
});

test("採用の応答が時間切れの後に届いても、書けていたなら札を片付けて足した開口を選ぶ（同じ扉をもう一度足させない）", async () => {
  const { messages, button, hit, click, previews, answer, edited, heading, card, settle, workspace, win, quick } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  quick(true);
  button("採用する")!.click();
  quick(false);
  // 時間切れ（縮めてある）。書けたか分からないと出る。
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("応答がありませんでした");
  // 遅れて、native と同じ順で届く: 新しい版の配り直し → 採用の成功。
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", withOpening("D2", "door", 1820, 780)));
  await settle();
  // 自分の採用が書いた版なので、「図面文書が変わった」とは言わない。
  expect(win.document.querySelector(".cad-edit-status")!.textContent).not.toContain("図面文書が変わったので");
  edited(adopt);
  await settle();
  expect(card()).toBeNull();
  expect(heading()).toBe("開口 D2（door、壁 w1、位置 1,820 mm、幅 780 mm）");
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("採用しました");
});

/** 1F と 2F の文書。2F には同じ名前の壁 w1 があり、長さが違う（2F は 2000 mm）。 */
const twoFloors = (): PlanView => {
  const first = geometry();
  const second: FloorGeometry = { ...geometry(), walls: [{ name: "w1", kind: "exterior", thickness_mm: 150, from: "a", to: "b", axis: [[400, 8400], [2400, 8400]], polygon: [[400, 8325], [2400, 8325], [2400, 8475], [400, 8475]] }], openings: [], rooms: [] };
  return {
    documents: [{
      path: "GFP/plan.gfp", mtime_ms: 5, version: "v1", report,
      sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: first }, { floor: "2F", path: "GFP/plan-2F.svg", mtime_ms: 5, svg, geometry: second }],
      floors: [{ floor: "1F", geometry: first }, { floor: "2F", geometry: second }],
    }],
    error: null,
  };
};

test("2F の壁に置くと、2F の壁の長さで位置を決め、採用後は 2F の足した開口を選ぶ", async () => {
  const doc = twoFloors();
  const { win, messages, button, hit, click, previews, edited, heading, settle, workspace } = await mount(doc);
  // 2F のタブへ。
  Array.from(win.document.querySelectorAll(".drawing-tab")).find(t => t.textContent?.includes("2F"))!.dispatchEvent(new win.MouseEvent("click", { bubbles: true }));
  await settle();
  button("扉を足す")!.click();
  await settle();
  // 2F の w1 の to の端（x = 2400）。2F の壁は長さ 2000 なので、2000 − 390 = 1610。1F の壁（3640）なら 1990 になる。
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 119, 420);
  await settle();
  expect(previews()[0].cmd.command).toMatchObject({ op: "add_opening", floor: "2F", wall: "w1", at: 1610 });
  const after = twoFloors();
  after.documents[0].floors![1].geometry.openings = [{ name: "D2", kind: "door", wall: "w1", at_mm: 1610, width_mm: 780, polygon: [] }];
  const preview = { document: "GFP/plan.gfp", base_version: "v1", command: previews()[0].cmd.command!, summary: "足す", added: "D2", report, floors: after.documents[0].floors!.map(f => ({ ...f, svg })), orbit: null };
  win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: "p1", request_id: previews()[0].cmd.request_id, error: null, preview } }));
  await settle();
  button("採用する")!.click();
  await settle();
  const next = twoFloors();
  next.documents[0].version = "v2";
  next.documents[0].floors![1].geometry.openings = after.documents[0].floors![1].geometry.openings;
  workspace.setPlan(next);
  edited(messages.find(m => m.cmd.type === "plan_adopt")!);
  await settle();
  expect(win.document.querySelector(".cad-selection .workflow-eyebrow")!.textContent).toContain("2F");
  expect(heading()).toContain("開口 D2");
});

test("「この開口を消す」は、平面の STEP で開口を選んだときだけ出る", async () => {
  const { button, hit, click, settle, workspace } = await mount();
  for (const selector of ['polygon[data-kind="wall"][data-name="w1"]', 'circle[data-kind="point"][data-name="c"]', 'line[data-kind="grid_x"][data-name="X2"]', 'polygon[data-kind="room"]']) {
    click(hit(selector));
    await settle();
    expect(button("この開口を消す")).toBeUndefined();
  }
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  expect(button("この開口を消す")).toBeDefined();
  // 立体の STEP でも同じ開口を選んだまま（選択は共有）だが、消すボタンは出さない。
  workspace.setStep("axo");
  await settle();
  expect(button("この開口を消す")).toBeUndefined();
});

test("置く状態は、同じボタンをもう一度押すとやめる。窓のボタンも押した状態を示す。STEP を離れて戻ると置いていない", async () => {
  const { button, overlay, settle, workspace } = await mount();
  button("窓を足す")!.click();
  await settle();
  expect(button("窓を足す")!.getAttribute("aria-pressed")).toBe("true");
  expect(button("扉を足す")!.getAttribute("aria-pressed")).toBe("false");
  button("窓を足す")!.click();
  await settle();
  expect(overlay().classList.contains("placing")).toBe(false);
  button("扉を足す")!.click();
  await settle();
  workspace.setStep("underlay");
  await settle();
  workspace.setStep("plan");
  await settle();
  expect(overlay().classList.contains("placing")).toBe(false);
  expect(button("扉を足す")!.getAttribute("aria-pressed")).toBe("false");
});

test("置いている間の Escape は、ほかの受け手に届かない。やめた後の Escape には手を出さない", async () => {
  const { win, button, key, settle } = await mount();
  let heard = 0;
  win.addEventListener("keydown", () => { heard += 1; });
  button("扉を足す")!.click();
  await settle();
  key("Escape");
  expect(heard).toBe(0);
  expect(key("Escape").defaultPrevented).toBe(false);
  expect(heard).toBe(1);
});

test("置いている間に開口や点を押しても、理由も出さず、何もしない", async () => {
  const { win, button, hit, click, previews, overlay, settle } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'), 80, 420);
  click(hit('circle[data-kind="point"][data-name="c"]'), 202, 238);
  await settle();
  expect(previews()).toEqual([]);
  expect(win.document.querySelector(".cad-edit-status")).toBeNull();
  expect(overlay().classList.contains("placing")).toBe(true);
});

test("案件が変わったら、新しい開口の札も閉じる", async () => {
  const { button, hit, click, previews, answer, card, settle, workspace } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  expect(card()).not.toBeNull();
  workspace.setProject("p2");
  await settle();
  expect(card()).toBeNull();
});

test("本文の版が届いていない（読めない）文書では、足すボタンを押せない", async () => {
  const doc = plan();
  delete (doc.documents[0] as { version?: string }).version;
  const { button } = await mount(doc);
  expect((button("扉を足す") as unknown as { disabled: boolean }).disabled).toBe(true);
  expect((button("窓を足す") as unknown as { disabled: boolean }).disabled).toBe(true);
});

test("プレビューを見せている間に採用を押しても、図面のタブを作り直さない（キーボードの位置を保つ）", async () => {
  const { button, hit, click, previews, answer, settle, win } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  const tab = win.document.querySelector(".drawing-tab");
  expect(tab).not.toBeNull();
  // 採用を押すと待つ印と知らせが変わる。見せているプレビューは同じなので、図は描き直さない。
  button("採用する")!.click();
  await settle();
  expect(win.document.querySelector(".drawing-tab")).toBe(tab);
});

test("採用が失敗したら、作りかけの札を残し、選択は書き換えない", async () => {
  const { messages, button, hit, click, previews, answer, heading, card, settle, win } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  win.dispatchEvent(new win.CustomEvent("gfp:plan-edit", { detail: { project_id: adopt.cmd.project_id, request_id: adopt.cmd.request_id, error: "検証に通らない", conflict: false } }));
  await settle();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("採用できませんでした: 検証に通らない");
  expect(card()).not.toBeNull();
  expect(heading()).toBeNull();
});

test("時間切れにした採用の結果が、次のプレビューを待つ間に届いても、そのプレビューの時間切れは止めない", async () => {
  const { messages, button, hit, click, type, previews, answer, edited, settle, win, quick } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  quick(true);
  button("採用する")!.click();
  quick(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  // 寸法を直して、プレビューを頼み直す（その応答は来ない）。
  type("新しい開口の幅 (mm)", "900");
  await settle();
  quick(true);
  button("プレビュー")!.click();
  quick(false);
  // 待っている間に、さっきの採用の結果が遅れて届く。
  edited(adopt);
  await new Promise(resolve => setTimeout(resolve, 20));
  // プレビューの時間切れは来て、待つ印は外れる（押せないままにしない）。
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("プレビューの応答がありませんでした");
  expect((button("扉を足す") as unknown as { disabled: boolean }).disabled).toBe(false);
});

test("案件が変わったら、時間切れにした採用の控えも捨てる（前の案件の遅れた結果を、今の案件で知らせない）", async () => {
  const { messages, button, hit, click, previews, answer, edited, settle, workspace, win, quick } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  quick(true);
  button("採用する")!.click();
  quick(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setProject("p2");
  await settle();
  edited(adopt);
  await settle();
  expect(win.document.querySelector(".cad-edit-status")?.textContent ?? "").not.toContain("採用しました");
});

test("採用後に選ぶ開口は、native がプレビューに載せた名前で決める（形の差分から推し量らない）", async () => {
  const { messages, button, hit, click, previews, heading, settle, workspace, win } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  // プレビューの形には開口が 2 つ増えている（差分では、どれを足したか決められない）。足した名前は D2。
  const shape = withOpening("D2", "door", 1820, 780);
  shape.openings.push({ name: "D9", kind: "door", wall: "w1", at_mm: 3000, width_mm: 600, polygon: [] });
  const request = previews()[0];
  const preview: PlanPreview = { document: request.cmd.document, base_version: "v1", command: request.cmd.command!, summary: "足す", added: "D2", report, floors: [{ floor: "1F", geometry: shape, svg }], orbit: null };
  win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: "p1", request_id: request.cmd.request_id, error: null, preview } }));
  await settle();
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", shape));
  win.dispatchEvent(new win.CustomEvent("gfp:plan-edit", { detail: { project_id: "p1", request_id: adopt.cmd.request_id, error: null, conflict: false } }));
  await settle();
  expect(heading()).toBe("開口 D2（door、壁 w1、位置 1,820 mm、幅 780 mm）");
});

test("時間切れにした採用の結果が、作り直したプレビューの後に届いたら、作り直した札は残し、何も選ばない（後のプレビューの名前も選ばない）", async () => {
  const { messages, button, hit, click, type, previews, answer, edited, heading, card, settle, workspace, win, quick } = await mount();
  button("扉を足す")!.click();
  await settle();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await settle();
  await answer(previews()[0], withOpening("D2", "door", 1820, 780));
  quick(true);
  button("採用する")!.click();
  quick(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  // 採用は書けていて、D2 の入った版が先に届く。
  const v2 = withOpening("D2", "door", 1820, 780);
  workspace.setPlan(plan("v2", v2));
  await settle();
  // 利用者は幅を直して、もう一度プレビューする（native は D3 と名付ける）。
  type("新しい開口の幅 (mm)", "900");
  await settle();
  button("プレビュー")!.click();
  await settle();
  const again = previews().at(-1)!;
  const shape = { ...v2, openings: [...v2.openings, { name: "D3", kind: "door", wall: "w1", at_mm: 1820, width_mm: 900, polygon: [] as [number, number][] }] };
  win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: "p1", request_id: again.cmd.request_id, error: null, preview: { document: again.cmd.document, base_version: "v2", command: again.cmd.command!, summary: "足す", added: "D3", report, floors: [{ floor: "1F", geometry: shape, svg }], orbit: null } } }));
  await settle();
  // ここで、最初の採用の成功が遅れて届く。
  edited(adopt);
  await settle();
  // 札が残っている間は選ばない（選ぶと、選択の札で直した値が、作りかけのコマンドとして頼まれる）。
  expect(heading()).toBeNull();
  expect(card()).not.toBeNull();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("採用しました");
});

test("消す採用の結果が遅れて届いたとき、別の要素を選んでいたら、その選択は残す", async () => {
  const { messages, button, hit, click, previews, answer, edited, heading, settle, workspace, quick } = await mount();
  click(hit('[data-kind="opening"][data-name="d1"]'), 80, 420);
  await settle();
  button("この開口を消す")!.click();
  await settle();
  const removed = geometry();
  removed.openings = [];
  await answer(previews()[0], removed);
  quick(true);
  button("採用する")!.click();
  quick(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  // 待つ間に、壁 w1 を選び直す。
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  const chosen = heading();
  expect(chosen).toContain("w1");
  workspace.setPlan(plan("v2", removed));
  edited(adopt);
  await settle();
  expect(heading()).toBe(chosen);
});

test("芯の長さで、置けない理由を言い分ける（多角形の点の数ではない）", async () => {
  const shape = geometry();
  // 芯に長さがあり、多角形が無い壁: 形は読めている。扉より短いだけ。
  const doc = plan();
  doc.documents[0].floors = [{ floor: "1F", geometry: { ...shape, walls: shape.walls.map(w => (w.name === "w-short" ? { ...w, polygon: [] } : w)) } }];
  const first = await mount(doc);
  first.button("扉を足す")!.click();
  await first.settle();
  first.click(first.hit('polygon[data-kind="wall"][data-name="w-short"]'), 215, 237);
  await first.settle();
  expect(first.win.document.querySelector(".cad-edit-status")!.textContent).toContain("より短いので置けません");
  // 芯の長さが 0 で、多角形が 4 点ある壁: 形は読めていない。
  const zero = plan();
  zero.documents[0].floors = [{ floor: "1F", geometry: { ...shape, walls: shape.walls.map(w => (w.name === "w1" ? { ...w, axis: [[400, 8400], [400, 8400]] } : w)) } }];
  const second = await mount(zero);
  second.button("扉を足す")!.click();
  await second.settle();
  second.click(second.hit('polygon[data-kind="wall"][data-name="w1"]'), 111, 420);
  await second.settle();
  expect(second.win.document.querySelector(".cad-edit-status")!.textContent).toContain("形が図面文書から読めない");
});


// ---- 単位 3d の三切れ目: 壁の新設と削除 ----
// 点 a (400, 8400)、b (4040, 8400)、c (4040, 4760)。通り芯の交点 X2/Y2 は (2220, 6580)。1 px = 20 mm、吸着の半径は 12 px = 240 mm。

/** 1F の図に、壁を 1 本足した形。 */
const withWall = (name: string, from: [number, number], to: [number, number], thickness = 120) => {
  const g = geometry();
  const h = thickness / 2;
  // 横か縦の壁だけ（検査用）。
  const poly: [number, number][] = from[1] === to[1]
    ? [[from[0], from[1] - h], [to[0], to[1] - h], [to[0], to[1] + h], [from[0], from[1] + h]]
    : [[from[0] + h, from[1]], [to[0] + h, to[1]], [to[0] - h, to[1]], [from[0] - h, from[1]]];
  g.walls = [...g.walls, { name, kind: "partition", thickness_mm: thickness, from: "a", to: "c", axis: [from, to], polygon: poly }];
  return g;
};

test("「壁を足す」から始まりと終わりの点を押すと、その 2 点を結ぶ壁を既定の値でプレビューし、採用後はその壁を選ぶ", async () => {
  const { messages, overlay, button, click, previews, answer, edited, heading, settle, workspace, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("始まりの点");
  // 点 a の近く（8 px ずれ）を押す。a に吸着する。
  click(overlay(), 28, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("a から");
  expect(previews()).toEqual([]);
  // 点 c を押す。
  click(overlay(), 202, 238);
  await settle();
  expect(previews()).toHaveLength(1);
  expect(previews()[0].cmd.command).toEqual({ op: "add_wall", floor: "1F", from: "a", to: "c", kind: "partition", thickness: 120, height: null, name: null });
  // 置き終えたので、ヒントは消える。札が出る。
  expect(win.document.querySelector(".cad-place-hint")).toBeNull();
  expect(win.document.querySelector(".cad-wall-draft h3")!.textContent).toBe("新しい壁（a → c）");
  const shape = withWall("W2", [400, 8400], [4040, 4760]);
  await answer(previews()[0], shape);
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", shape));
  edited(adopt);
  await settle();
  expect(win.document.querySelector(".cad-wall-draft")).toBeNull();
  expect(heading()).toBe("壁 W2（a → c、partition、厚さ 120 mm）");
});

test("通り芯の交点にも吸着する。種類と厚さを直して頼み直せる", async () => {
  const { overlay, button, click, previews, answer, type, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  click(overlay(), 111, 329);
  await settle();
  click(overlay(), 202, 420);
  await settle();
  expect(previews()[0].cmd.command).toMatchObject({ op: "add_wall", from: "X2/Y2", to: "b" });
  await answer(previews()[0], withWall("W2", [2220, 6580], [4040, 8400]));
  type("新しい壁の厚さ (mm)", "150");
  const select = win.document.querySelector('select[aria-label="新しい壁の種別"]') as unknown as HTMLSelectElement;
  select.value = "exterior";
  select.dispatchEvent(new win.Event("change", { bubbles: true }) as unknown as Event);
  await settle();
  expect(button("採用する")).toBeUndefined();
  button("プレビュー")!.click();
  await settle();
  expect(previews().at(-1)!.cmd.command).toMatchObject({ op: "add_wall", from: "X2/Y2", to: "b", kind: "exterior", thickness: 150 });
});

test("既存の点が無い所を押しても、10 mm 刻みの新しい点で壁を足せる。始まりと同じ点を押したら理由を出し、Escape でやめる", async () => {
  const { overlay, button, click, previews, key, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  // 点 a (20, 420) を押してから、同じ所（22, 421: 半径 12 px 以内でまた a に吸着）を押すと理由を出す。
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 22, 421);
  await settle();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("始まりと同じ点");
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("a から");
  expect(previews()).toEqual([]);
  const e = key("Escape");
  await settle();
  expect(e.defaultPrevented).toBe(true);
  expect(win.document.querySelector(".cad-place-hint")).toBeNull();
  // やめた後にもう一度始め、今度は何も無い所（画面 400, 100 → 図の 8000, 2000 → 文書の 7600, 6400）と点 c (202, 238) を押す。
  button("壁を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("始まりの点");
  click(overlay(), 400, 100);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("新しい点 (7600, 6400) から");
  click(overlay(), 202, 238);
  await settle();
  expect(previews()).toHaveLength(1);
  expect(previews()[0].cmd.command).toEqual({
    op: "add_wall",
    floor: "1F",
    from: "新しい点 (7600, 6400)",
    to: "c",
    points: [{ name: "新しい点 (7600, 6400)", x: 7600, y: 6400 }],
    kind: "partition",
    thickness: 120,
    height: null,
    name: null,
  });
});

test("部屋の輪郭の辺の上で既存の点が無い所を押しても、新しい点を作って部屋を分けられる", async () => {
  const { overlay, hit, button, click, previews, settle, win } = await mount();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  button("この部屋を分ける")!.click();
  await settle();
  // 南の辺（y = 8400 = 画面 420 px）の上で、既存の点 a(20 px)・b(202 px) から離れた 70 px（図の x = 1400 → doc_x = 1000）を押す。
  click(overlay(), 70, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("新しい点 (1000, 0) から");
  // 北の辺（y = 4760 = 画面 238 px）の上の 70 px（図の x = 1400 → doc_x = 1000, doc_y = 3640）を押す。
  click(overlay(), 70, 238);
  await settle();
  expect(previews()).toHaveLength(1);
  expect(previews()[0].cmd.command).toEqual({
    op: "split_room",
    floor: "1F",
    room: "LDK",
    from: "新しい点 (1000, 0)",
    to: "新しい点 (1000, 3640)",
    points: [
      { name: "新しい点 (1000, 0)", x: 1000, y: 0 },
      { name: "新しい点 (1000, 3640)", x: 1000, y: 3640 },
    ],
    name: "LDK-2",
    wall: { kind: "partition", thickness: 120 },
  });
});

test("壁を足している間は、図の要素を押しても選ばず、ドラッグもしない。扉を足すに切り替えると、選んだ始まりの点は忘れる", async () => {
  const { hit, button, click, drag, heading, previews, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  // 開口 d1 の上を押す。開口を選ばずに、壁 w1 の芯の上の新しい点を始まりの点として扱う。
  click(hit('[data-kind="opening"][data-name="d1"]'), 80, 420);
  await settle();
  expect(heading()).toBeNull();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("新しい点 (1200, 0) から");
  await drag('[data-kind="point"][data-name="b"]', [10, 0]);
  expect(previews()).toEqual([]);
  button("扉を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("扉を置く壁");
  button("壁を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("始まりの点");
});

test("選んだ壁は「この壁を消す」でプレビューし、採用で消す。消した後は選択を外す", async () => {
  const { messages, hit, button, click, previews, answer, edited, heading, settle, workspace } = await mount();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  expect(heading()).toContain("壁 w1");
  button("この壁を消す")!.click();
  await settle();
  expect(previews()[0].cmd.command).toEqual({ op: "remove_wall", floor: "1F", name: "w1" });
  const removed = geometry();
  removed.walls = removed.walls.filter(w => w.name !== "w1");
  removed.openings = [];
  await answer(previews()[0], removed);
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", removed));
  edited(adopt);
  await settle();
  expect(heading()).toBeNull();
});

test("「壁を足す」「この壁を消す」は平面の STEP だけ。応答を待っている間は押せない", async () => {
  const { hit, button, click, settle, workspace } = await mount();
  expect(button("壁を足す")).toBeDefined();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  expect(button("この壁を消す")).toBeDefined();
  button("この壁を消す")!.click();
  await settle();
  expect((button("壁を足す") as unknown as { disabled: boolean }).disabled).toBe(true);
  workspace.setStep("axo");
  await settle();
  expect(button("壁を足す")).toBeUndefined();
  expect(button("この壁を消す")).toBeUndefined();
});

test("壁を消すプレビューの途中で種別や厚さを直したら、消すのはやめて値を直す方にする", async () => {
  for (const change of ["kind", "thickness"] as const) {
    const { hit, button, click, type, previews, answer, settle, win } = await mount();
    click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
    await settle();
    button("この壁を消す")!.click();
    await settle();
    const removed = geometry();
    removed.walls = removed.walls.filter(w => w.name !== "w1");
    await answer(previews()[0], removed);
    expect(button("採用する")).toBeDefined();
    if (change === "kind") {
      const select = win.document.querySelector('select[aria-label="種別"]') as unknown as HTMLSelectElement;
      select.value = "partition";
      select.dispatchEvent(new win.Event("change", { bubbles: true }) as unknown as Event);
    } else type("厚さ (mm)", "180");
    await settle();
    expect(button("採用する")).toBeUndefined();
    button("プレビュー")!.click();
    await settle();
    expect(previews().at(-1)!.cmd.command!.op).toBe("set_wall");
  }
});

test("点の円を押しても、その点に吸着する（点を選ばない）", async () => {
  const { hit, button, click, heading, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  click(hit('[data-kind="point"][data-name="b"]'), 202, 420);
  await settle();
  expect(heading()).toBeNull();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("b から");
});

test("新しい壁の札は「足すのをやめる」で閉じる", async () => {
  const { overlay, button, click, previews, answer, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 202, 238);
  await settle();
  await answer(previews()[0], withWall("W2", [400, 8400], [4040, 4760]));
  button("足すのをやめる")!.click();
  await settle();
  expect(win.document.querySelector(".cad-wall-draft")).toBeNull();
  expect(win.document.querySelector(".cad-preview-banner")).toBeNull();
});

test("応答を待っている間は「この壁を消す」も押せない。消すプレビューのまま同じ壁を選び直しても、プレビューは残る", async () => {
  const { hit, button, click, previews, answer, settle } = await mount();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  button("この壁を消す")!.click();
  await settle();
  expect((button("この壁を消す") as unknown as { disabled: boolean }).disabled).toBe(true);
  // 応答を待つ間に同じ壁を選び直す（プレビューが出た後は、その壁は図から消えていて押せない）。
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  const removed = geometry();
  removed.walls = removed.walls.filter(w => w.name !== "w1");
  await answer(previews()[0], removed);
  expect(button("採用する")).toBeDefined();
});

test("時間切れにした壁の採用の結果が、厚さを直した後に届いたら、札は残して何も選ばない", async () => {
  const { messages, overlay, button, click, type, previews, answer, edited, heading, settle, workspace, win, quick } = await mount();
  button("壁を足す")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 202, 238);
  await settle();
  const shape = withWall("W2", [400, 8400], [4040, 4760]);
  await answer(previews()[0], shape);
  quick(true);
  button("採用する")!.click();
  quick(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", shape));
  await settle();
  type("新しい壁の厚さ (mm)", "150");
  await settle();
  edited(adopt);
  await settle();
  expect(win.document.querySelector(".cad-wall-draft")).not.toBeNull();
  expect(heading()).toBeNull();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("採用しました");
});

test("始まりの点を選んだ後に別の階の図で点を押したら、そこを始まりにし直す（階をまたいで結ばない）", async () => {
  const { win, overlay, button, click, previews, settle } = await mount(twoFloors());
  button("壁を足す")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("a から");
  Array.from(win.document.querySelectorAll(".drawing-tab")).find(t => t.textContent?.includes("2F"))!.dispatchEvent(new win.MouseEvent("click", { bubbles: true }));
  await settle();
  click(overlay(), 202, 420);
  await settle();
  expect(previews()).toEqual([]);
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("b から");
});

// ---- 単位 3d の四切れ目: 部屋を分ける ----
// 部屋 LDK の輪郭は (400, 8400) (4040, 8400) (4040, 4760) (400, 4760)。輪郭の上の点は a・b・c（角）。交点 X2/Y2 (2220, 6580) は部屋の中。

test("選んだ部屋を「この部屋を分ける」から輪郭の上の 2 点で分け、新しい名前で頼む。採用後は新しい部屋を選ぶ", async () => {
  const { messages, overlay, hit, button, click, previews, edited, heading, settle, workspace, win } = await mount();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  expect(heading()).toContain("部屋 LDK");
  button("この部屋を分ける")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("部屋 LDK を分ける線の始まりの点");
  click(overlay(), 22, 419);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("a から");
  click(overlay(), 200, 240);
  await settle();
  expect(previews()).toHaveLength(1);
  expect(previews()[0].cmd.command).toEqual({ op: "split_room", floor: "1F", room: "LDK", from: "a", to: "c", name: "LDK-2", wall: { kind: "partition", thickness: 120 } });
  expect(win.document.querySelector(".cad-split-draft h3")!.textContent).toBe("部屋 LDK を分ける（a → c）");
  const shape = geometry();
  shape.rooms = [
    { name: "LDK", use: "居間", polygon: [[400, 8400], [4040, 8400], [4040, 4760]] },
    { name: "LDK-2", use: "居間", polygon: [[400, 8400], [4040, 4760], [400, 4760]] },
  ];
  const request = previews()[0];
  win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: "p1", request_id: request.cmd.request_id, error: null, preview: { document: request.cmd.document, base_version: "v1", command: request.cmd.command!, summary: "分ける", added: "LDK-2", report, floors: [{ floor: "1F", geometry: shape, svg }], orbit: null } } }));
  await settle();
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  workspace.setPlan(plan("v2", shape));
  edited(adopt);
  await settle();
  expect(win.document.querySelector(".cad-split-draft")).toBeNull();
  expect(heading()).toContain("部屋 LDK-2");
});

test("新しい部屋の名前を直して頼み直せる。空なら頼めない。「分けるのをやめる」で閉じる", async () => {
  const { overlay, hit, button, click, type, previews, answer, settle, win } = await mount();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  button("この部屋を分ける")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 202, 238);
  await settle();
  await answer(previews()[0], geometry());
  type("新しい部屋の名前", "書斎");
  await settle();
  expect(button("採用する")).toBeUndefined();
  button("プレビュー")!.click();
  await settle();
  expect(previews().at(-1)!.cmd.command).toMatchObject({ op: "split_room", name: "書斎" });
  await answer(previews().at(-1)!, geometry());
  type("新しい部屋の名前", " ");
  await settle();
  expect((button("プレビュー") as unknown as { disabled: boolean }).disabled).toBe(true);
  button("分けるのをやめる")!.click();
  await settle();
  expect(win.document.querySelector(".cad-split-draft")).toBeNull();
});

test("部屋を分けている間、輪郭の上でない点（部屋の中の交点）は使えない。理由を出し、Escape でやめる", async () => {
  const { overlay, hit, button, click, key, previews, settle, win } = await mount();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  button("この部屋を分ける")!.click();
  await settle();
  click(overlay(), 111, 329);
  await settle();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("部屋 LDK の輪郭の上の点");
  // 始まりと同じ点を 2 度押しても、分けない。
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 21, 421);
  await settle();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("始まりと同じ点");
  expect(previews()).toEqual([]);
  key("Escape");
  await settle();
  expect(win.document.querySelector(".cad-place-hint")).toBeNull();
});

test("部屋を分けている間に別の階の図で点を押しても使えず、始まりの点も変わらない", async () => {
  const { win, overlay, hit, button, click, previews, settle } = await mount(twoFloors());
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  button("この部屋を分ける")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("1F の a から");
  Array.from(win.document.querySelectorAll(".drawing-tab")).find(t => t.textContent?.includes("2F"))!.dispatchEvent(new win.MouseEvent("click", { bubbles: true }));
  await settle();
  click(overlay(), 202, 420);
  await settle();
  expect(win.document.querySelector(".cad-edit-status")!.textContent).toContain("部屋 LDK の輪郭の上の点");
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("1F の a から");
  expect(previews()).toEqual([]);
});

test("「この部屋を分ける」は平面の STEP で部屋を選んだときだけ。もう一度押すか壁を足すに切り替えるとやめる。応答待ちでは押せない", async () => {
  const { overlay, hit, button, click, settle, workspace, win } = await mount();
  click(hit('polygon[data-kind="wall"][data-name="w1"]'), 150, 420);
  await settle();
  expect(button("この部屋を分ける")).toBeUndefined();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  expect(button("この部屋を分ける")!.getAttribute("aria-pressed")).toBe("false");
  button("この部屋を分ける")!.click();
  await settle();
  expect(button("この部屋を分ける")!.getAttribute("aria-pressed")).toBe("true");
  click(overlay(), 20, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("1F の a から");
  // もう一度押すと、分けるのをやめて始まりの点も忘れる。
  button("この部屋を分ける")!.click();
  await settle();
  expect(button("この部屋を分ける")!.getAttribute("aria-pressed")).toBe("false");
  expect(win.document.querySelector(".cad-place-hint")).toBeNull();
  button("この部屋を分ける")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("部屋 LDK を分ける線の始まりの点");
  button("壁を足す")!.click();
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("壁の始まりの点");
  // 立体の STEP では「この部屋を分ける」は出ない。
  workspace.setStep("axo");
  await settle();
  expect(button("この部屋を分ける")).toBeUndefined();
  workspace.setStep("plan");
  await settle();
  expect(button("この部屋を分ける")).toBeDefined();
  // 応答を待っている間は「この部屋を分ける」を押せない。
  button("この部屋を分ける")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  click(overlay(), 202, 238);
  await settle();
  click(hit('polygon[data-kind="room"][data-name="LDK"]'), 150, 300);
  await settle();
  expect((button("この部屋を分ける") as unknown as { disabled: boolean }).disabled).toBe(true);
});

test("壁を足すときのヒントは、始まりの点の階も示す", async () => {
  const { overlay, button, click, settle, win } = await mount();
  button("壁を足す")!.click();
  await settle();
  click(overlay(), 20, 420);
  await settle();
  expect(win.document.querySelector(".cad-place-hint")!.textContent).toContain("1F の a から");
});
