// design 39 単位 3d（一切れ目）: 図の上でドラッグして離した後の、作業場の動き（選ぶ・欄に値を入れる・プレビューを頼む）を、疑似の DOM で確かめる。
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
      // この入口は JSX の変換を通らないので、部品を関数で組み立てる。
      render(() => createComponent(CadWorkspace, {
        projectId: 'p1', projectName: '検査の案件', sources: null,
        get plan() { return plan(); }, get step() { return step(); }, onStep: setStep,
        onAsk: () => true, onMention: () => true,
      }), document.getElementById('root'));
      flush();
      window.__workspace = { setPlan: v => { setPlan(v); flush(); }, setStep: v => { setStep(v); flush(); } };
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
  walls: [{ name: "w1", kind: "exterior", thickness_mm: 150, from: "a", to: "b", axis: [[400, 8400], [4040, 8400]], polygon: [[400, 8325], [4040, 8325], [4040, 8475], [400, 8475]] }],
  openings: [{ name: "d1", kind: "door", wall: "w1", at_mm: 1200, width_mm: 800, polygon: [[1200, 8325], [2000, 8325], [2000, 8475], [1200, 8475]] }],
  rooms: [],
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
  win.document.body.innerHTML = '<div class="app-shell"><main class="app-stage"><div id="root"></div></main></div>';
  const messages: Message[] = [];
  Object.assign(win, { ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) }, __initialPlan: initial });
  // 疑似の DOM は配置を計算しないので、図の箱の大きさを決めておく。
  for (const [name, value] of [["clientWidth", 600], ["clientHeight", 450], ["offsetLeft", 0], ["offsetTop", 0]] as const) {
    Object.defineProperty(win.HTMLImageElement.prototype, name, { get: () => value, configurable: true });
  }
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
  const click = (target: { dispatchEvent(e: unknown): boolean }) => target.dispatchEvent(new win.MouseEvent("click", { bubbles: true, cancelable: true }));
  const field = (label: string) => win.document.querySelector(`input[aria-label="${label}"]`) as unknown as HTMLInputElement | null;
  const type = (label: string, text: string) => { const input = field(label)!; input.value = text; input.dispatchEvent(new win.Event("input", { bubbles: true }) as unknown as Event); };
  const button = (label: string) => Array.from(win.document.querySelectorAll("button")).find(b => b.textContent?.trim() === label) as unknown as HTMLButtonElement | undefined;
  const heading = () => win.document.querySelector(".cad-selection h3")?.textContent ?? null;
  const previews = () => messages.filter(m => m.cmd.type === "plan_preview");
  /** native からのプレビューの応答。`shape` は、コマンドを当てた後の形。 */
  const answer = async (request: Message, shape: FloorGeometry) => {
    const preview: PlanPreview = { document: request.cmd.document, base_version: "v1", command: request.cmd.command!, summary: "検査のプレビュー", report, floors: [{ floor: "1F", geometry: shape, svg }], orbit: null };
    win.dispatchEvent(new win.CustomEvent("gfp:plan-preview", { detail: { project_id: request.cmd.project_id, request_id: request.cmd.request_id, error: null, preview } }));
    await settle();
  };
  const workspace = (win as unknown as { __workspace: { setPlan(v: PlanView): void; setStep(v: string): void } }).__workspace;
  return { win, messages, settle, overlay, hit, drag, click, field, type, button, heading, previews, answer, workspace };
}

test("通り芯をドラッグして離すと、その通り芯を選び、欄に離した所の値を入れて、プレビューを頼む。図面文書には書かない", async () => {
  const { messages, drag, field, heading, previews } = await mount();
  // 右へ 9 px = 180 mm。1820 + 180 = 2000。
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  expect(heading()).toBe("通り芯 X2（X 方向、位置 1,820 mm）");
  expect(field("通り芯の位置 (mm)")!.value).toBe("2000");
  expect(previews().length).toBe(1);
  expect(previews()[0].cmd.command).toEqual({ op: "move_grid", axis: "x", name: "X2", at: 2000 });
  expect(previews()[0].cmd.document).toBe("GFP/plan.gfp");
  // ドラッグだけでは書かない。図面文書への依頼は、プレビューだけ（採用は出ていない）。
  expect(messages.filter(m => m.kind === "pane").map(m => m.cmd.type)).toEqual(["plan_preview"]);
});

test("プレビューが届いたら「採用する」で書ける。採用は、見ていた版と、ドラッグで決めたコマンドを送る", async () => {
  const { messages, drag, button, previews, answer, settle } = await mount();
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  expect(button("採用する")).toBeUndefined();
  await answer(previews()[0], geometry(2000));
  button("採用する")!.click();
  await settle();
  const adopt = messages.find(m => m.cmd.type === "plan_adopt")!;
  expect(adopt.cmd.base_version).toBe("v1");
  expect(adopt.cmd.command).toEqual({ op: "move_grid", axis: "x", name: "X2", at: 2000 });
});

test("別の要素を選んでいても、掴んだ要素に選び直す。前の要素に打ちかけた値は持ち越さない", async () => {
  const { hit, click, drag, type, field, heading, previews, settle } = await mount();
  click(hit('circle[data-kind="point"][data-name="c"]'));
  await settle();
  type("x (mm)", "9999");
  // 下へ 15 px = 300 mm。図の下向きは、文書の y が減る向き。1820 − 300 = 1520。
  await drag('line[data-kind="grid_y"][data-name="Y2"]', [0, 15]);
  expect(heading()).toBe("通り芯 Y2（Y 方向、位置 1,820 mm）");
  expect(field("x (mm)")).toBeNull();
  expect(field("通り芯の位置 (mm)")!.value).toBe("1520");
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "move_grid", axis: "y", name: "Y2", at: 1520 }]);
});

test("同じ要素を選んだまま別の欄に打った値は残し、ドラッグした欄だけ置き換える", async () => {
  const { hit, click, drag, type, field, previews, settle } = await mount();
  click(hit('polygon[data-kind="opening"][data-name="d1"]'));
  await settle();
  type("幅 (mm)", "900");
  // 壁は右向き。右へ 15 px = 300 mm。1200 + 300 = 1500。
  await drag('polygon[data-kind="opening"][data-name="d1"]', [15, 0]);
  expect(field("位置 (mm)")!.value).toBe("1500");
  expect(field("幅 (mm)")!.value).toBe("900");
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "set_opening", floor: "1F", name: "d1", at: 1500, width: 900 }]);
});

test("点を横だけに動かしたら、y の欄に打ってあった値は残す", async () => {
  const { hit, click, drag, type, field, previews, settle } = await mount();
  click(hit('circle[data-kind="point"][data-name="c"]'));
  await settle();
  type("y (mm)", "5000");
  // 右へ 5 px = 100 mm。縦には動かしていない。
  await drag('circle[data-kind="point"][data-name="c"]', [5, 0]);
  expect(field("x (mm)")!.value).toBe("3740");
  expect(field("y (mm)")!.value).toBe("5000");
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "move_point", floor: "1F", name: "c", x: 3740, y: 5000 }]);
});

test("点は、x と y の両方を欄に入れて頼む", async () => {
  const { drag, field, previews } = await mount();
  // 右へ 5 px、上へ 10 px = x +100 mm、y +200 mm。
  await drag('circle[data-kind="point"][data-name="c"]', [5, -10]);
  expect(field("x (mm)")!.value).toBe("3740");
  expect(field("y (mm)")!.value).toBe("3840");
  expect(previews().map(m => m.cmd.command)).toEqual([{ op: "move_point", floor: "1F", name: "c", x: 3740, y: 3840 }]);
});

test("欄に打ち直した後で、前と同じ値へドラッグしても、欄は離した所の値になる", async () => {
  const { drag, type, field, previews, answer, settle } = await mount();
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  await answer(previews()[0], geometry(2000));
  // 欄に別の値を打つ。プレビューは外れ、図は図面文書の形（1820）に戻る。
  type("通り芯の位置 (mm)", "2500");
  await settle();
  // もう一度、同じ 2000 へドラッグする。欄には打った 2500 が見えているが、離した所の値に置き換える。
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  expect(field("通り芯の位置 (mm)")!.value).toBe("2000");
  expect(previews().at(-1)!.cmd.command).toEqual({ op: "move_grid", axis: "x", name: "X2", at: 2000 });
});

test("プレビュー中の図をさらにドラッグすると、見えている位置から数える", async () => {
  const { drag, field, previews, answer, overlay } = await mount();
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  await answer(previews()[0], geometry(2000));
  // プレビューの形では、通り芯は 2000 の位置に描かれている。
  expect(overlay().querySelector('line[data-kind="grid_x"]')!.getAttribute("x1")).toBe("2400");
  // 右へ 5 px = 100 mm。2000 + 100 = 2100（文書の 1820 からではない）。
  await drag('line[data-kind="grid_x"][data-name="X2"]', [5, 0]);
  expect(field("通り芯の位置 (mm)")!.value).toBe("2100");
  expect(previews().map(m => m.cmd.command)).toEqual([
    { op: "move_grid", axis: "x", name: "X2", at: 2000 },
    { op: "move_grid", axis: "x", name: "X2", at: 2100 },
  ]);
});

test("プレビューの応答を待っている間は掴めない。応答が届いたら、また掴める", async () => {
  const { drag, overlay, previews, answer } = await mount();
  expect(overlay().classList.contains("draggable")).toBe(true);
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  expect(overlay().classList.contains("draggable")).toBe(false);
  await drag('line[data-kind="grid_y"][data-name="Y2"]', [0, 15]);
  expect(previews().length).toBe(1);
  await answer(previews()[0], geometry(2000));
  expect(overlay().classList.contains("draggable")).toBe(true);
});

test("採用・取り消し・やり直しの応答を待っている間も掴めない", async () => {
  const { drag, button, overlay, previews, answer, settle, messages } = await mount();
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  await answer(previews()[0], geometry(2000));
  button("採用する")!.click();
  await settle();
  expect(messages.filter(m => m.cmd.type === "plan_adopt").length).toBe(1);
  // 採用の応答はまだ来ていない。
  expect(overlay().classList.contains("draggable")).toBe(false);
  await drag('line[data-kind="grid_y"][data-name="Y2"]', [0, 15]);
  expect(previews().length).toBe(1);
});

test("ドラッグ中に別の STEP へ移ったら、離してもプレビューを頼まない", async () => {
  const { win, hit, previews, settle, workspace } = await mount();
  const line = hit('line[data-kind="grid_x"][data-name="X2"]');
  const fire = (target: { dispatchEvent(e: unknown): boolean }, type: string, x: number) =>
    target.dispatchEvent(new win.PointerEvent(type, { clientX: x, clientY: 200, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, bubbles: true, cancelable: true }));
  fire(line, "pointerdown", 200);
  fire(line, "pointermove", 220);
  await settle();
  // 下図の STEP には同じ平面図が出る。
  workspace.setStep("underlay");
  await settle();
  fire(win.document.body, "pointerup", 220);
  await settle();
  expect(previews().length).toBe(0);
});

test("文書の値へ戻すドラッグでは、プレビューをやめて、何も頼まない", async () => {
  const { drag, field, button, previews, answer } = await mount();
  await drag('line[data-kind="grid_x"][data-name="X2"]', [9, 0]);
  await answer(previews()[0], geometry(2000));
  expect(button("採用する")).toBeDefined();
  // プレビューの 2000 から、左へ 9 px = 180 mm 戻すと、文書の値の 1820。変える所が無い。
  await drag('line[data-kind="grid_x"][data-name="X2"]', [-9, 0]);
  expect(field("通り芯の位置 (mm)")!.value).toBe("1820");
  expect(button("採用する")).toBeUndefined();
  expect(previews().length).toBe(1);
});
