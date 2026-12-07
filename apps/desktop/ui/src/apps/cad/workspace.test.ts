// 設計記録（design 39）: CAD の作業場。STEP は閲覧位置で、図面文書の完成状態ではない。
import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLDetailsElement, type HTMLElement, type HTMLInputElement, type HTMLSelectElement, type HTMLTextAreaElement } from "happy-dom";
import { CAD_STEPS, appendMention, areaGap, cadDocumentSummary, cadMessage, cadQuickAction, elevationSketchPrompt, exportLabel, exportPrompt, importedSketchPath, isCadStep, nextSketchFilename, quantitiesHandoffPrompt, quantitiesPrompt, roomsWithoutElevation, sketchActionLabel, sketchFiles, sketchRetakePrompt, stepPrompt, tracePrompt, unfoldPrompt, unlinkedElevations, viewForStep } from "./workspace";
import type { PlanFloorReport, PlanView } from "./plan";
import type { OrbitScene } from "./orbit";
import type { FloorGeometry } from "./select";

// 案件フォルダの SVG の中身の目印。当たり判定の層にこの文字が入っていたら inline している。
const svg = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><text>案件SVGの目印</text></svg>";
const view: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 2, sheets: [
  { floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 2, svg },
  { floor: "2F", path: "GFP/plan-2F.svg", mtime_ms: 2, svg },
  { floor: "3D", path: "GFP/plan-3D.svg", mtime_ms: 2, svg },
  { floor: "展開-和室", path: "GFP/plan-展開-和室.svg", mtime_ms: 2, svg },
]}], error: null };

test("6つのSTEPを順に持ち、未知の値をSTEPとして受けない", () => {
  expect(CAD_STEPS.map(s => s.id)).toEqual(["underlay", "plan", "axo", "elevation", "quantities", "export"]);
  expect(CAD_STEPS.map(s => s.label)).toEqual(["手書き・下図", "平面", "立体", "展開図", "数量", "清書"]);
  expect(CAD_STEPS.every(s => s.handoff.length > 0)).toBe(true);
  expect(isCadStep("elevation")).toBe(true);
  expect(isCadStep("sketch")).toBe(false);
  expect(isCadStep(undefined)).toBe(false);
});

test("STEPごとに見せる図を分け、図の無いSTEPは空にする", () => {
  const floors = (step: Parameters<typeof viewForStep>[1]) => viewForStep(view, step).documents.flatMap(d => d.sheets).map(s => s.floor);
  expect(floors("underlay")).toEqual(["1F", "2F"]);
  expect(floors("plan")).toEqual(["1F", "2F"]);
  expect(floors("axo")).toEqual(["3D"]);
  expect(floors("elevation")).toEqual(["展開-和室"]);
  expect(floors("quantities")).toEqual([]);
  expect(floors("export")).toEqual([]);
  expect(viewForStep({ documents: [] }, "plan")).toEqual({ documents: [] });
});

test("相談文に案件・図面文書・STEPを添え、閲覧を採用や完了と読ませない", () => {
  const text = cadMessage("壁の厚さを確認したい", "case-a", "GFP/plan.gfp", "elevation");
  expect(text.startsWith("[CADの閲覧対象]")).toBe(true);
  expect(text).toContain("案件ID: case-a");
  expect(text).toContain("図面文書: GFP/plan.gfp");
  expect(text).toContain("STEP: 展開図");
  expect(text).toContain("画面移動は図面の確定・完了を意味しません");
  expect(text.endsWith("壁の厚さを確認したい")).toBe(true);
  expect(cadMessage("x", "case-a", null, "plan")).toContain("図面文書: 未作成（plan_write で作ってから作業する）");
  for (const step of CAD_STEPS) expect(stepPrompt(step.id).length).toBeGreaterThan(10);
  expect(stepPrompt("underlay")).toContain("plan_write");
  expect(stepPrompt("export")).toContain("plan_export");
});

let bundle: string;
const windows: Window[] = [];
beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { flush } from 'solid-js';
        import '../../main';
        window.__gfpFlush = flush;
        const wrapDispatch = (obj) => {
          if (!obj || typeof obj.dispatchEvent !== 'function' || Object.prototype.hasOwnProperty.call(obj, '__gfpWrapped')) return;
          const orig = obj.dispatchEvent;
          obj.dispatchEvent = function(e) { const r = orig.call(this, e); try { (this.ownerDocument?.defaultView || this).__gfpFlush?.(); } catch {} return r; };
          Object.defineProperty(obj, '__gfpWrapped', { value: true });
        };
        const walkProto = (p) => { for (let cur = p; cur && cur !== Object.prototype; cur = Object.getPrototypeOf(cur)) wrapDispatch(cur); };
        wrapDispatch(window);
        walkProto(window);
        for (const tag of ['div', 'button', 'input', 'select', 'textarea']) walkProto(document.createElement(tag));
        for (const tag of ['svg', 'polygon', 'line', 'circle', 'g', 'text']) walkProto(document.createElementNS('http://www.w3.org/2000/svg', tag));
        if (!HTMLElement.prototype.__gfpClickWrapped) {
          const origClick = HTMLElement.prototype.click;
          HTMLElement.prototype.click = function() { origClick.call(this); try { this.ownerDocument?.defaultView?.__gfpFlush?.(); } catch {} };
          Object.defineProperty(HTMLElement.prototype, '__gfpClickWrapped', { value: true });
        }
        const origSetTimeout = window.setTimeout.bind(window);
        window.setTimeout = function(fn, ms, ...args) {
          return origSetTimeout(() => { try { fn(...args); } finally { try { window.__gfpFlush?.(); } catch {} } }, ms);
        };
        flush();`,
      resolveDir: import.meta.dir, loader: "tsx",
    },
    bundle: true, write: false, format: "iife", platform: "browser", preserveSymlinks: true,
    plugins: [solidPlugin()], loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});
afterEach(() => { for (const win of windows.splice(0)) win.happyDOM.abort(); });

function mount(pane: Record<string, unknown> | null = null) {
  const win = new Window({ settings: { enableJavaScriptEvaluation: true, suppressInsecureJavaScriptEnvironmentWarning: true } });
  windows.push(win);
  Object.defineProperty(win, "localStorage", { get() { throw new win.DOMException("opaque origin", "SecurityError"); } });
  win.document.body.innerHTML = '<div id="root"></div>';
  const messages: {kind: string; cmd: Record<string, any>}[] = [];
  const emit = (name: string, detail: object) => win.dispatchEvent(new win.CustomEvent(name, {detail}));
  Object.assign(win, {ipc: {postMessage: (raw: string) => messages.push(JSON.parse(raw))}});
  win.eval(bundle);
  const latest = (type: string) => messages.filter(m => m.cmd?.type === type).at(-1)?.cmd;
  emit("gfp:ai-settings", {request_id: latest("get_settings")!.request_id, engine:"claude", installed:{claude:true,codex:true}, error:null});
  emit("gfp:echoes-sessions", {active_project_id:"case-a", projects:[{id:"case-a",name:"案件A",last_active_ms:1}]});
  emit("gfp:pane-state", {project_id:"case-a", pane});
  const doc = win.document;
  const choosePackage = (screen: string) => {
    doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]')!.click();
    doc.querySelector<HTMLButtonElement>(`[role="menuitemradio"][data-screen="${screen}"]`)!.click();
  };
  const stepButton = (label: string) => [...doc.querySelectorAll<HTMLButtonElement>('[aria-label="CADのSTEP"] button')].find(b => b.textContent === label)!;
  const tabs = () => [...doc.querySelectorAll('.cad-workspace [role="tab"]')].map(t => t.textContent?.trim());
  // 図面タスクの台帳は native が返す。応答は要求IDを照合する（fixture は積算の試験と同じ形）。
  const loadWorkflow = () => {
    const req = latest("workflow")!;
    emit("gfp:workflow", {project_id:req.project_id, request_id:req.request_id, error:null, data:{ledger:{version:1,revision:0,tasks:[
      {id:"cad-task",tool:"cad",title:"図面の確認",instructions:"土間厚を確認",status:"todo",source:null,origin_task_id:null,created_at:"today",updated_at:"today"},
    ]},gfp_dir:"/case-a/GFP",box_source:null}});
  };
  const click = (text: string) => {
    const button = [...doc.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === text);
    expect(button, `button: ${text}`).toBeDefined();
    button!.click();
  };
  return {win, doc, messages, emit, latest, choosePackage, stepButton, tabs, loadWorkflow, click};
}

test("6STEPを移動しても下書き・実行中表示・図面タスクを保ち、閲覧だけでは送信しない", () => {
  const m = mount();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "壁厚を確認したい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:conversation-status", {project_id:"case-a",busy:true});
  m.choosePackage("cad");
  m.loadWorkflow();
  const workspace = m.doc.querySelector(".cad-workspace");
  expect(workspace).not.toBeNull();
  const labels = ["手書き・下図", "平面", "立体", "展開図", "数量", "清書"];
  expect([...m.doc.querySelectorAll('[aria-label="CADのSTEP"] button')].map(b => b.textContent)).toEqual(labels);
  expect(m.doc.querySelector('[aria-label="CADのSTEP"] [aria-current="step"]')!.textContent).toBe("手書き・下図");
  // 図面タスクの台帳は作業場の中の折りたたみとして残る（切替検査の task-title を保つ）。
  const tasks = m.doc.querySelector<HTMLElement>(".cad-workspace details.estimate-work-tasks");
  expect(tasks).not.toBeNull();
  expect(tasks!.querySelector('[name="task-title"]')).not.toBeNull();
  for (const label of labels) m.stepButton(label).click();
  expect(m.doc.querySelector('[aria-label="CADのSTEP"] [aria-current="step"]')!.textContent).toBe("清書");
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("壁厚を確認したい");
  expect(m.doc.querySelector<HTMLButtonElement>(".chat-input button")!.disabled).toBe(true);
  expect(m.latest("screen_changed")).toMatchObject({screen:"cad",cad_step:"export"});
  expect(m.latest("submit")).toBeUndefined();
  expect(m.doc.querySelector('[aria-label="CADのSTEP"]')!.textContent).not.toContain("完了");
  // 前後の移動は端で止まる。
  const prev = [...m.doc.querySelectorAll<HTMLButtonElement>(".cad-workspace button")].find(b => b.textContent === "前のSTEP")!;
  const next = [...m.doc.querySelectorAll<HTMLButtonElement>(".cad-workspace button")].find(b => b.textContent === "次のSTEPを見る")!;
  expect(next.disabled).toBe(true);
  expect(prev.disabled).toBe(false);
  prev.click();
  expect(m.latest("screen_changed")).toMatchObject({screen:"cad",cad_step:"quantities"});
});

test("STEPに応じて図を分けて見せ、保存したSTEPを復元する", () => {
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  expect(m.doc.querySelector('[aria-label="CADのSTEP"] [aria-current="step"]')!.textContent).toBe("立体");
  m.emit("gfp:plan", {project_id:"case-a", view});
  expect(m.tabs()).toEqual(["3D"]);
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F", "2F"]);
  expect(m.doc.querySelector(".cad-workspace .planpane-img")).not.toBeNull();
  m.stepButton("展開図").click();
  expect(m.tabs()).toEqual(["和室 展開図"]);
  m.stepButton("数量").click();
  expect(m.tabs()).toEqual([]);
  expect(m.doc.querySelector(".cad-workspace")!.textContent).toContain("plan_quantities");
  // 別案件の図面は混ぜない。
  m.emit("gfp:plan", {project_id:"case-b", view:{documents:[{path:"GFP/other.gfp",mtime_ms:9,sheets:[{floor:"1F",path:"GFP/other-1F.svg",mtime_ms:9,svg}]}]}});
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F", "2F"]);
});

test("図の無い文書では、STEPごとの頼み方を示し、相談文に対象を添えて入力欄へ入れる", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view:{documents:[{path:"GFP/plan.gfp",mtime_ms:1,sheets:[{floor:"1F",path:"GFP/plan-1F.svg",mtime_ms:1,svg}]}]}});
  expect(m.doc.querySelector(".cad-workspace")!.textContent).toContain("展開図がまだありません");
  const ask = [...m.doc.querySelectorAll<HTMLButtonElement>(".cad-workspace button")].find(b => b.textContent === "チャットで確認する")!;
  ask.click();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(composer.value).toContain("案件ID: case-a");
  expect(composer.value).toContain("図面文書: GFP/plan.gfp");
  expect(composer.value).toContain("STEP: 展開図");
  expect(m.doc.querySelector(".cad-workspace [role=status]")!.textContent).toContain("入れました");
  expect(m.latest("submit")).toBeUndefined();
  // 入力中の文章は置き換えない。
  composer.value = "別の相談";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  ask.click();
  expect(composer.value).toBe("別の相談");
  expect(m.doc.querySelector(".cad-workspace [role=status]")!.textContent).toContain("残しています");
});

test("相談文を入れた後にSTEPを変えて送っても、閲覧対象の見出しは1つで元のSTEPのまま", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view});
  m.click("チャットで確認する");
  m.stepButton("清書").click();
  m.click("送信");
  const sent = m.latest("submit")!.text as string;
  expect(sent.match(/\[CADの閲覧対象\]/g)).toHaveLength(1);
  expect(sent).toContain("STEP: 展開図");
  expect(sent).not.toContain("STEP: 清書");
  // 積算v2 で作った下書きを CAD 画面から送っても、CAD の見出しを重ねない。
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "[積算v2の閲覧対象]\n案件ID: case-a\n積算案ID: older\nSTEP: 数量拾い\n\n土間の厚さ";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:conversation-status", {project_id:"case-a",busy:false});
  m.click("送信");
  const crossed = m.latest("submit")!.text as string;
  expect(crossed.startsWith("[積算v2の閲覧対象]\n")).toBe(true);
  expect(crossed).not.toContain("[CADの閲覧対象]");
});

test("案件ホームで図面タスクを選ぶと、CADの作業場で図面タスクの欄が開いた状態で出る", () => {
  const m = mount();
  m.loadWorkflow();
  const task = [...m.doc.querySelectorAll<HTMLButtonElement>(".workflow-task-list button")].find(b => b.textContent?.includes("図面の確認"));
  expect(task).toBeDefined();
  task!.click();
  expect(m.latest("screen_changed")).toMatchObject({screen:"cad"});
  const details = m.doc.querySelector<HTMLDetailsElement>(".cad-workspace details.estimate-work-tasks")!;
  expect(details).not.toBeNull();
  expect(details.open).toBe(true);
  expect(details.querySelector<HTMLInputElement>('[name="task-title"]')!.value).toBe("図面の確認");
});

// ---------------------------------------------------------------------------
// 単位2: STEP の中身（検証結果・要確認・清書物と、対象を添えた頼み方）
// ---------------------------------------------------------------------------

const floor1F: PlanFloorReport = {
  name: "1F", floor_area_m2: 53.0, rooms_area_m2: 49.68,
  rooms: [
    { name: "LDK", use: "ldk", area_m2: 16.56, floor_area: true },
    { name: "和室", use: null, area_m2: 16.56, floor_area: true },
    { name: "水回り", use: null, area_m2: 16.56, floor_area: true },
    { name: "バルコニー", use: "balcony", area_m2: 3.0, floor_area: false },
  ],
  spans_x: [["X1-X2", 1820], ["X2-X3", 1820]], spans_y: [["Y1-Y2", 2730]],
  underlay: "意匠/平面.pdf p.1", sketch_lines: 29,
  elevations: [
    { name: "LDK", room: "LDK", height_mm: 2400, faces: [], wall_gross_m2: 38.4, openings_m2: 4.2, wall_net_m2: 34.2, to_confirm: ["東: 左から 1 つ目の (890) は全幅 3,505 との差引"],
      quantity_scope: { finishes: [
        { part: "壁", specified: true, spec: "ビニルクロス" }, { part: "天井", specified: false, spec: null }, { part: "床", specified: false, spec: null },
        { part: "廻り縁", specified: false, spec: null }, { part: "幅木", specified: true, spec: null },
      ], openings: [ { face: "東", ordinal: 1, name: "窓", span: 1, keep: null }, { face: "南", ordinal: 1, name: null, span: 2, keep: false } ],
      to_confirm: ["天井・床・廻り縁は finish が無く行にしない", "東の窓 keep 未記入"] } },
    { name: "手描き", room: null, height_mm: 2320, faces: [], wall_gross_m2: 20, openings_m2: 0, wall_net_m2: 20, to_confirm: [],
      quantity_scope: { finishes: ["壁", "天井", "床", "廻り縁", "幅木"].map(part => ({ part, specified: false, spec: null })), openings: [], to_confirm: ["工事の範囲（finish）が無い"] } },
  ],
};
const reported: PlanView = { documents: [{ ...view.documents[0], report: {
  errors: [{ message: "wall \"W9\" の点 \"P9\" が無い" }],
  warnings: [{ message: "1F: 外壁の輪 53.00 ㎡ と Σ部屋 49.68 ㎡ の差 3.32 ㎡" }],
  floors: [floor1F],
}, exports: [{ path: "GFP/plan.pdf", kind: "pdf", mtime_ms: 3, size: 60_000 }] }], error: null };
const sourcesEvent = { project_id: "case-a", scanning: false, snapshot: { id: "snap", taken_at: "2026-11-09T00:00:00Z", confidence: "exact",
  files: [{ path: "意匠/平面.pdf", kind: "pdf", size: 10, mtime_ms: 1, status: "indexed" }, { path: "写真/外観.jpg", kind: "image", size: 10, mtime_ms: 1, status: "listed" }],
  sheets: [] } };

test("検証結果から、展開図の無い部屋と面積の差を読む", () => {
  expect(roomsWithoutElevation(floor1F)).toEqual(["和室", "水回り", "バルコニー"]);
  expect(roomsWithoutElevation({ ...floor1F, elevations: undefined })).toEqual(["LDK", "和室", "水回り", "バルコニー"]);
  // 紐付けは room で見る。名前が同じでも room が無ければ「起こした」とはしない（2b の契約）。
  const unlinked = { ...floor1F, elevations: [{ ...floor1F.elevations![0], room: null }] };
  expect(roomsWithoutElevation(unlinked)).toEqual(["LDK", "和室", "水回り", "バルコニー"]);
  expect(unlinkedElevations(floor1F)).toEqual([{ name: "手描き", reason: "room なし" }]);
  expect(unlinkedElevations(unlinked)).toEqual([{ name: "LDK", reason: "room なし" }]);
  // 部屋の改名で紐付けが切れた展開図は「平面に無い部屋」として別枠に出し、紐付き済みとはしない。
  const renamed = { ...floor1F, elevations: [{ ...floor1F.elevations![0], room: "旧LDK" }] };
  expect(unlinkedElevations(renamed)).toEqual([{ name: "LDK", reason: "平面に無い部屋" }]);
  expect(roomsWithoutElevation(renamed)).toEqual(["LDK", "和室", "水回り", "バルコニー"]);
  expect(areaGap(floor1F)).toBeCloseTo(3.32, 5);
  expect(areaGap({ ...floor1F, floor_area_m2: null })).toBeNull();
  expect(exportLabel("pdf")).toBe("清書 PDF（A3）");
  expect(exportLabel("json")).toContain("JSON");
});

test("対象を添えた頼み方は tool 名と引数を含み、値を推測で埋めない", () => {
  const trace = tracePrompt("意匠/平面.pdf", 3, "2F");
  expect(trace).toContain('plan_trace pdf="意匠/平面.pdf" page=3 floor="2F"');
  expect(trace).toContain("自動で確定しない");
  expect(trace).toContain("推測で入れない");
  expect(trace).not.toContain("scale を指定");
  const unfold = unfoldPrompt("1F", "和室");
  expect(unfold).toContain('plan_unfold floor="1F" room="和室"');
  expect(unfold).toContain("推測で入れない");
  expect(quantitiesPrompt("1F", "LDK")).toContain("plan_quantities");
  expect(quantitiesPrompt("1F", "LDK")).toContain("finish");
  const handoff = quantitiesHandoffPrompt();
  expect(handoff).toContain("plan_quantities");
  expect(handoff).toContain("GetSession");
  expect(handoff).toContain("basis");
  expect(handoff).toContain("assumptions");
  expect(handoff).toContain("placeholder");
  expect(quantitiesHandoffPrompt("1F", "LDK")).toContain('1F の展開図 "LDK"');
  expect(exportPrompt("dxf")).toContain('plan_export format="dxf"');
});

test("手書き図面・撮り直し資料の抽出・連番推奨名・相談文・図面文書サマリを純関数で導く", () => {
  const files = [
    { path: "メモ/メモ.txt", kind: "other" as const, size: 10, mtime_ms: 99, status: "listed" as const },
    { path: "手書き/sketch-1F-001.jpg", kind: "image" as const, size: 10, mtime_ms: 10, status: "listed" as const },
    { path: "意匠/平面.pdf", kind: "pdf" as const, size: 10, mtime_ms: 20, status: "indexed" as const },
    { path: "手書き/sketch-1F-002.jpg", kind: "image" as const, size: 10, mtime_ms: 30, status: "listed" as const },
  ];
  expect(sketchFiles(files).map(f => f.path)).toEqual([
    "手書き/sketch-1F-002.jpg",
    "意匠/平面.pdf",
    "手書き/sketch-1F-001.jpg",
  ]);
  expect(sketchFiles([])).toEqual([]);
  expect(sketchFiles(null)).toEqual([]);

  // 連番の引き継ぎと重複回避
  expect(nextSketchFilename(["手書き/sketch-1F-001.jpg", "手書き/sketch-1F-002.jpg"], "手書き/sketch-1F-002.jpg", "1F"))
    .toBe("手書き/sketch-1F-003.jpg");
  expect(nextSketchFilename(["手書き/sketch-1F-001.jpg", "手書き/sketch-1F-002.jpg"], "手書き/sketch-1F-001.jpg", "1F"))
    .toBe("手書き/sketch-1F-003.jpg");
  expect(nextSketchFilename(["写真/実測メモ.jpg"], "写真/実測メモ.jpg", "1F"))
    .toBe("写真/実測メモ-002.jpg");
  expect(nextSketchFilename([], "", "2F")).toBe("sketch-2F-001.jpg");

  // 相談文（新規の階 vs 既存の階の差分更新）
  const initialSketch = sketchRetakePrompt("手書き/sketch-1F-001.jpg", "1F", false);
  expect(initialSketch).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(initialSketch).toContain('plan_render floor="1F"');
  expect(initialSketch).toContain("推測で埋めず");
  const diffSketch = sketchRetakePrompt("手書き/sketch-1F-002.jpg", "1F", true);
  expect(diffSketch).toContain("手書きで追記・修正された差分だけを plan_patch で反映");
  expect(diffSketch).toContain("変えていない壁や部屋はそのまま保ち");

  // 実測メモ写真からの展開図相談文
  const elevSketch = elevationSketchPrompt("写真/LDK実測-002.jpg", "1F", "LDK");
  expect(elevSketch).toContain('source="写真/LDK実測-002.jpg"');
  expect(elevSketch).toContain('部屋 "LDK"（room="LDK"）');
  expect(elevSketch).toContain('plan_render floor="1F" view="elev"');
  expect(elevSketch).toContain("#null");
  expect(elevSketch).toContain("guess");
  expect(elevSketch).toContain("check=#true");

  // 図面文書の要約
  expect(cadDocumentSummary(null)).toBeNull();
  expect(cadDocumentSummary(reported.documents[0])).toEqual({
    floorCount: 1,
    roomCount: 4,
    elevationCount: 2,
    toConfirmCount: 4,
    errorCount: 1,
    warningCount: 1,
    exportCount: 1,
    historySteps: null,
  });
});

test("平面STEPは違反・注意・部屋ごとの面積と差を見せ、読めない文書は理由を出す", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.querySelector('[aria-label="検証の違反"]')!.textContent).toContain('wall "W9" の点 "P9" が無い');
  expect(ws.querySelector('[aria-label="検証の注意"]')!.textContent).toContain("差 3.32 ㎡");
  const rows = [...ws.querySelectorAll('[aria-label="1F の部屋"] tbody tr')].map(r => r.textContent?.replace(/\s+/g, " ").trim());
  expect(rows[0]).toContain("LDK");
  expect(rows[0]).toContain("16.56 ㎡");
  expect(rows[3]).toContain("バルコニー");
  expect(rows[3]).toContain("床面積に入らない");
  expect(ws.textContent).toContain("Σ部屋 49.68 ㎡");
  expect(ws.textContent).toContain("外壁の輪 53.00 ㎡");
  expect(ws.textContent).toContain("差 3.32 ㎡");
  // 浮動小数の誤差だけでは「Σ部屋が輪より大きい」と言わない。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: { errors: [], warnings: [], floors: [{ ...floor1F, floor_area_m2: 49.68, rooms_area_m2: 49.68 + 7.1e-15 }] } }], error: null }});
  expect(ws.textContent).toContain("差 0.00 ㎡");
  expect(ws.textContent).not.toContain("Σ部屋が輪より大きい");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: { errors: [], warnings: [], floors: [{ ...floor1F, floor_area_m2: 49.0, rooms_area_m2: 49.68 }] } }], error: null }});
  expect(ws.textContent).toContain("差 0.68 ㎡（Σ部屋が輪より大きい）");
  // 読めない文書は理由を出し、図は描いた分だけ見せる。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: null, parse_error: "3 行目: 閉じていない" }], error: null }});
  expect(m.doc.querySelector(".cad-workspace [role=alert]")!.textContent).toContain("3 行目: 閉じていない");
});

test("下図STEPは資料のPDFと頁を選んで下図にする相談文を作る", () => {
  const m = mount({last_screen:"cad", cad_step:"underlay", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  m.emit("gfp:sources", sourcesEvent);
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.textContent).toContain("意匠/平面.pdf p.1");
  expect(ws.textContent).toContain("候補線 29 本");
  const pdf = ws.querySelector<HTMLSelectElement>('select[aria-label="下図にする資料"]')!;
  expect([...pdf.options].map(o => o.value)).toEqual(["", "意匠/平面.pdf"]);
  pdf.value = "意匠/平面.pdf"; pdf.dispatchEvent(new m.win.Event("change", {bubbles:true}));
  const page = ws.querySelector<HTMLInputElement>('input[aria-label="頁"]')!;
  page.value = "3"; page.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("下図にする（チャットで頼む）");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain('plan_trace pdf="意匠/平面.pdf" page=3 floor="1F"');
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(m.latest("submit")).toBeUndefined();

  // 手書き図面・撮り直しカード: 最新の画像・PDF が選ばれ、次の連番案内と再スキャン・相談文の差し込みができる
  const validPlan: PlanView = { documents: [{ ...reported.documents[0], report: { ...reported.documents[0].report!, errors: [] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: validPlan});
  m.emit("gfp:sources", {
    ...sourcesEvent,
    snapshot: {
      ...sourcesEvent.snapshot,
      files: [
        { path: "意匠/平面.pdf", kind: "pdf", size: 10, mtime_ms: 10, status: "indexed" },
        { path: "手書き/sketch-1F-001.jpg", kind: "image", size: 10, mtime_ms: 20, status: "listed" },
        { path: "手書き/sketch-1F-002.jpg", kind: "image", size: 10, mtime_ms: 30, status: "listed" },
      ],
    },
  });
  const retakeCard = ws.querySelector('[aria-label="手書き図面・撮り直し"]')!;
  expect(retakeCard).not.toBeNull();
  expect(retakeCard.textContent).toContain("手書き/sketch-1F-003.jpg");
  const retakeSelect = retakeCard.querySelector<HTMLSelectElement>('select[aria-label="手書き・撮り直し資料"]')!;
  expect(retakeSelect.value).toBe("手書き/sketch-1F-002.jpg");
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("手書き・撮り直しを反映（チャットで頼む）");
  expect(composer.value).toContain('手書き図面の資料 "手書き/sketch-1F-002.jpg"');
  expect(composer.value).toContain("手書きで追記・修正された差分だけを plan_patch で反映");
  m.click("資料を再スキャン");
  expect(m.latest("rescan")).toMatchObject({ type: "rescan", project_id: "case-a" });

  // 図面文書の要約バー（.cad-workspace-context）が表示される
  const ctx = ws.querySelector('[aria-label="図面文書の状況"]')!;
  expect(ctx).not.toBeNull();
  expect(ctx.textContent).toContain("階 1");
  expect(ctx.textContent).toContain("部屋 4");
  expect(ctx.textContent).toContain("展開図 2");
  expect(ctx.textContent).toContain("違反なし");
});

test("手書き図面からCADに落とし込む初手フロー: STEP1先頭ガイド・初回と撮り直しの切替・平面STEPへの遷移・案件ホーム導線", () => {
  const files = [
    { path: "意匠/平面.pdf", kind: "pdf" as const, size: 10, mtime_ms: 10, status: "indexed" as const },
    { path: "手書き/sketch-1F-001.jpg", kind: "image" as const, size: 10, mtime_ms: 20, status: "listed" as const },
  ];
  expect(sketchActionLabel(false)).toBe("手書き図面からCADを起こす（チャットで頼む）");
  expect(sketchActionLabel(true)).toBe("手書き・撮り直しを反映（チャットで頼む）");

  const initialQuick = cadQuickAction(files, null);
  expect(initialQuick.label).toBe("手書き図面・資料からCADを起こす（チャットで頼む）");
  expect(initialQuick.step).toBe("underlay");
  expect(initialQuick.prompt).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(initialQuick.prompt).toContain("plan_write または plan_patch で起こして");

  const noSourceQuick = cadQuickAction([], null);
  expect(noSourceQuick.label).toBe("手書き図面・資料からCADを起こす（チャットで頼む）");
  expect(noSourceQuick.step).toBe("underlay");
  expect(noSourceQuick.prompt).toBe(stepPrompt("underlay"));

  const existingQuick = cadQuickAction(files, reported.documents[0]);
  expect(existingQuick.label).toBe("図面の検証・要確認を整理する（チャットで頼む）");
  expect(existingQuick.step).toBe("plan");
  expect(existingQuick.prompt).toBe(stepPrompt("plan"));

  // 1. 案件ホーム（STEP 2 · CAD）からワンクリックで手書き図面の初回相談文を入れられる
  const m = mount();
  m.loadWorkflow();
  m.emit("gfp:sources", {
    ...sourcesEvent,
    snapshot: { ...sourcesEvent.snapshot, files },
  });
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("手書き図面・資料からCADを起こす（チャットで頼む）");
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(composer.value).toContain("STEP: 手書き・下図");
  expect(composer.value).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');

  // 2. CAD画面のSTEP 1（手書き・下図）では、まだ図面が無いときは空の図面枠を出さず「手書き図面・撮り直し」カードが最上段の主役になり、既存PDF下図は折りたたみにしまわれる
  m.choosePackage("cad");
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.querySelector(".planpane")).toBeNull();
  const cardLabels = [...ws.querySelectorAll(".cad-workspace-card")].map(c => c.getAttribute("aria-label"));
  expect(cardLabels.slice(0, 2)).toEqual(["手書き図面・撮り直し", "下図"]);
  const underlayDetails = ws.querySelector<HTMLDetailsElement>('details[aria-label="下図"]')!;
  expect(underlayDetails).not.toBeNull();
  expect(underlayDetails.open).toBe(false);
  const stepsList = ws.querySelectorAll('[aria-label="手書き図面・撮り直し"] .cad-sketch-steps li');
  expect(stepsList.length).toBe(3);

  // 図面文書がまだ無いときは、見出しの「チャットで確認する」も手書きカードのボタンも初回書き起こしになる
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("チャットで確認する");
  expect(composer.value).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(composer.value).toContain("plan_write または plan_patch で起こして");

  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("手書き図面からCADを起こす（チャットで頼む）");
  expect(composer.value).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(composer.value).toContain("plan_write または plan_patch で起こして");

  // 3.「平面STEPで確認・直接編集する」ボタンで STEP 2（平面）へ移動できる
  m.click("平面STEPで確認・直接編集する");
  expect(m.doc.querySelector('[aria-label="CADのSTEP"] [aria-current="step"]')!.textContent).toBe("平面");
});

test("手書き図面の自動連番取り込み・原図プレビュー・基準グリッド（910/1000mm）選択が動く", async () => {
  // 純関数: 取り込むファイル名の拡張子を保った推奨連番パス（HEIC / HEIF は自動 JPEG 変換に備え .jpg へ正規化）
  expect(importedSketchPath([], "", "1F", "IMG_4821.PNG")).toBe("sketch-1F-001.png");
  expect(importedSketchPath([], "", "1F", "IMG_4821.HEIC")).toBe("sketch-1F-001.jpg");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "IMG_4822.heif")).toBe("手書き/sketch-1F-002.jpg");
  expect(nextSketchFilename(["手書き/IMG_0001.HEIC"], "手書き/IMG_0001.HEIC", "1F")).toBe("手書き/IMG_0002.jpg");
  // 大文字・小文字違いの既存ファイルとも衝突しない（macOS / Windows のケース非依存 FS 対策）
  expect(importedSketchPath(["手書き/IMG_0001.HEIC", "手書き/img_0002.jpg"], "手書き/IMG_0001.HEIC", "1F", "IMG_4823.HEIC")).toBe("手書き/IMG_0003.jpg");
  // TIFF / BMP はそのまま拡張子を保ち、非対応拡張子・拡張子なしは .jpg に偽装せずそのまま渡して native 側で拒否させる
  expect(importedSketchPath([], "", "1F", "scan.TIFF")).toBe("sketch-1F-001.tiff");
  expect(importedSketchPath([], "", "1F", "memo.BMP")).toBe("sketch-1F-001.bmp");
  expect(importedSketchPath([], "", "1F", "A-01.dxf")).toBe("sketch-1F-001.dxf");
  expect(importedSketchPath([], "", "1F", "README")).toBe("sketch-1F-001");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "retake.png")).toBe("手書き/sketch-1F-002.png");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "scan.PDF")).toBe("手書き/sketch-1F-002.pdf");

  // 純関数: 基準グリッド（910mm 尺 / 1000mm メーター）付きの相談文
  expect(sketchRetakePrompt("sketch-1F-001.jpg", "1F", false, 910)).toContain("910 mm（尺モジュール）");
  expect(sketchRetakePrompt("sketch-1F-001.jpg", "1F", false, 1000)).toContain("1000 mm（メーターモジュール）");
  expect(sketchRetakePrompt("sketch-1F-001.jpg", "1F", false, null)).not.toContain("モジュール");

  const files = [
    { path: "手書き/sketch-1F-001.jpg", kind: "image" as const, size: 10, mtime_ms: 20, status: "listed" as const },
  ];
  const m = mount({ last_screen: "cad", cad_step: "underlay", companion_open: true, companion_side: "right" });
  m.emit("gfp:sources", {
    ...sourcesEvent,
    snapshot: { ...sourcesEvent.snapshot, files },
  });

  // 1. 選択中の手書き資料のプレビュー描画要求（render_page）が送られ、gfp:page が届くと原図プレビュー画像が出る
  const renderReq = m.latest("render_page");
  expect(renderReq).toMatchObject({ project_id: "case-a", file: "手書き/sketch-1F-001.jpg", page: 1 });
  m.emit("gfp:page", {
    project_id: "case-a",
    file: "手書き/sketch-1F-001.jpg",
    page: 1,
    request_id: renderReq!.request_id,
    pages: 1,
    dpi: 150,
    png: "data:image/jpeg;base64,AA==",
    error: null,
    cached: false,
  });
  const ws = m.doc.querySelector(".cad-workspace")!;
  const previewImg = ws.querySelector<HTMLElement>('[aria-label="手書き原図プレビュー"] img');
  expect(previewImg).not.toBeNull();
  expect(previewImg!.getAttribute("src")).toBe("data:image/jpeg;base64,AA==");

  // 2. 基準グリッド（910mm 尺モジュール）を選んで相談文を入れると、プロンプトに反映される
  const gridSelect = ws.querySelector<HTMLSelectElement>('select[aria-label="基準グリッド"]')!;
  expect(gridSelect).not.toBeNull();
  gridSelect.value = "910";
  gridSelect.dispatchEvent(new m.win.Event("change", { bubbles: true }));
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  m.click("手書き図面からCADを起こす（チャットで頼む）");
  expect(composer.value).toContain("910 mm（尺モジュール）");

  // 3.「写真・PDFを取り込む」でファイルを選ぶと自動連番パスで import_sketch IPC が送られ、完了後に最新として選択される
  const fileInput = ws.querySelector<HTMLInputElement>('input[aria-label="写真・PDFファイルを選択"]')!;
  expect(fileInput).not.toBeNull();
  expect(fileInput.getAttribute("accept")).toContain(".heic");
  expect(fileInput.getAttribute("accept")).toContain(".heif");
  const fakeFile = new m.win.File([new Uint8Array([137, 80, 78, 71])], "IMG_9999.png", { type: "image/png" });
  Object.defineProperty(fileInput, "files", { value: [fakeFile], configurable: true });
  fileInput.dispatchEvent(new m.win.Event("change", { bubbles: true }));
  await new Promise(resolve => setTimeout(resolve, 30));

  const importReq = m.latest("import_sketch");
  expect(importReq).toMatchObject({
    project_id: "case-a",
    target_path: "手書き/sketch-1F-002.png",
  });
  m.emit("gfp:sources", {
    ...sourcesEvent,
    snapshot: {
      ...sourcesEvent.snapshot,
      files: [
        ...files,
        { path: "手書き/sketch-1F-002.png", kind: "image" as const, size: 4, mtime_ms: 30, status: "listed" as const },
      ],
    },
  });
  m.emit("gfp:sketch-imported", {
    project_id: "case-a",
    request_id: importReq!.request_id,
    path: "手書き/sketch-1F-002.png",
    error: null,
  });
  const retakeSelect = ws.querySelector<HTMLSelectElement>('select[aria-label="手書き・撮り直し資料"]')!;
  expect(retakeSelect.value).toBe("手書き/sketch-1F-002.png");
  expect(ws.textContent).toContain("案件フォルダへ 手書き/sketch-1F-002.png として保存し、選択しました。");

  // 4. 案件を切り替えたら、取り込み完了メッセージ・手入力の階・別案件の遅延 gfp:sketch-imported を持ち越さない
  const floorInput = ws.querySelector<HTMLInputElement>('input[aria-label="手書き図面の階"]')!;
  floorInput.value = "3F";
  floorInput.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-b",
    projects: [
      { id: "case-a", name: "案件A", last_active_ms: 1 },
      { id: "case-b", name: "案件B", last_active_ms: 2 },
    ],
  });
  m.emit("gfp:pane-state", { project_id: "case-b", pane: { last_screen: "cad", cad_step: "underlay" } });
  const wsB = m.doc.querySelector(".cad-workspace")!;
  expect(wsB.textContent).not.toContain("案件フォルダへ 手書き/sketch-1F-002.png として保存し、選択しました。");
  expect(wsB.querySelector<HTMLInputElement>('input[aria-label="手書き図面の階"]')!.value).toBe("");
});

test("展開図STEPは要確認を見せ、展開図の無い部屋を起こす相談文を作る", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  m.emit("gfp:sources", sourcesEvent);
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.querySelector('[aria-label="LDK の要確認"]')!.textContent).toContain("左から 1 つ目の (890)");
  expect(ws.textContent).toContain("天井高 2,400 mm");
  m.click("展開図を起こす: 和室");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain('plan_unfold floor="1F" room="和室"');
  expect(composer.value).toContain("STEP: 展開図");
  // 実測メモ・撮り直し写真から展開図を起こす相談文も入れられる
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  const roomSelect = ws.querySelector<HTMLSelectElement>('select[aria-label="実測メモの部屋"]')!;
  roomSelect.value = "和室"; roomSelect.dispatchEvent(new m.win.Event("change", {bubbles:true}));
  m.click("実測メモ写真から展開図を起こす（チャットで頼む）");
  expect(composer.value).toContain('source="写真/外観.jpg"');
  expect(composer.value).toContain('部屋 "和室"（room="和室"）');
  expect(composer.value).toContain('plan_render floor="1F" view="elev"');
});

test("数量STEPは展開図ごとに数量を出す相談文を作り、清書STEPは書き出した物と形式を示す", () => {
  const m = mount({last_screen:"cad", cad_step:"quantities", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(ws().textContent).toContain("finish");
  // 違反があるうちは積算への引き継ぎボタンは押せない
  const handoffBtn = () => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "数量を積算へ引き継ぐ（チャットで頼む）")!;
  expect(handoffBtn().disabled).toBe(true);
  m.click("数量を出す: LDK");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("plan_quantities");
  expect(composer.value).toContain('"LDK"');
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  // 違反が解消されると数量を積算へ引き継ぐ相談文を入れられる
  const valid: PlanView = { documents: [{ ...reported.documents[0], report: { ...reported.documents[0].report!, errors: [] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: valid});
  expect(handoffBtn().disabled).toBe(false);
  handoffBtn().click();
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(composer.value).toContain("STEP: 数量");
  expect(composer.value).toContain("GetSession");
  expect(composer.value).toContain("basis");
  expect(composer.value).toContain("assumptions");
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  // 数量STEPから積算パッケージの数量拾いSTEPへ直接切り替えられる
  m.click("積算の数量拾いSTEPを開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "estimate-v2", estimate_step: "quantities" });
  m.choosePackage("cad");
  m.stepButton("清書").click();
  expect(ws().querySelector('[aria-label="書き出した清書物"]')!.textContent).toContain("GFP/plan.pdf");
  expect(ws().querySelector('[aria-label="書き出した清書物"]')!.textContent).toContain("清書 PDF（A3）");
  m.click("DXF（AutoCAD / Jw_cad）を書き出す");
  expect(composer.value).toContain('plan_export format="dxf"');
  expect(m.latest("submit")).toBeUndefined();
  // 清書STEPから共通の成果品・納品画面へ移動できる
  m.click("成果品・納品を開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "delivery" });
});

test("下図の階と資料の選択は、gfp:plan の再配信や資料の更新で表示と相談文がずれない", () => {
  const twoFloors: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [], warnings: [],
    floors: [floor1F, { ...floor1F, name: "2F", underlay: null, sketch_lines: 0, elevations: [] }] } }], error: null };
  const m = mount({last_screen:"cad", cad_step:"underlay", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: twoFloors});
  m.emit("gfp:sources", sourcesEvent);
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const floorSelect = () => ws().querySelector<HTMLSelectElement>('select[aria-label="下図を敷く階"]')!;
  floorSelect().value = "2F"; floorSelect().dispatchEvent(new m.win.Event("change", {bubbles:true}));
  const pdf = ws().querySelector<HTMLSelectElement>('select[aria-label="下図にする資料"]')!;
  pdf.value = "意匠/平面.pdf"; pdf.dispatchEvent(new m.win.Event("change", {bubbles:true}));
  // 毎 turn の再配信（native は毎回新しく parse した JSON を送る）で選択肢が作り直されても、選んだ 2F のまま。
  m.emit("gfp:plan", {project_id:"case-a", view: structuredClone(twoFloors)});
  expect(floorSelect().value).toBe("2F");
  m.click("下図にする（チャットで頼む）");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain('floor="2F"');
  // 資料が消えたら、古いパスを送らない（札は押せない）。
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:sources", { ...sourcesEvent, snapshot: { ...sourcesEvent.snapshot, files: [] } });
  expect(pdf.value).toBe("");
  const button = [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "下図にする（チャットで頼む）")!;
  expect(button.disabled).toBe(true);
  // 読めない文書では plan_write を勧めず、plan_patch で直す案内。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: null, parse_error: "3 行目: 閉じていない" }], error: null }});
  expect(ws().textContent).toContain("plan_patch");
  expect(ws().querySelector('[aria-label="下図"]')!.textContent).not.toContain("plan_write");
  expect(floorSelect().disabled).toBe(true);
});

test("展開図STEPは部屋との紐付けを示し、紐付かない展開図を別枠にする", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.textContent).toContain("部屋: LDK");
  expect(ws.querySelector('[aria-label="平面と紐付かない展開図"]')!.textContent).toContain("手描き（room なし）");
  const buttons = [...ws.querySelectorAll("button")].map(b => b.textContent);
  expect(buttons).toContain("展開図を起こす: 和室");
  expect(buttons).not.toContain("展開図を起こす: LDK");
  expect(buttons).not.toContain("展開図を起こす: 手描き");
  // 部屋の改名で紐付けが切れた展開図は、見出しに注記し、紐付かない枠にも理由つきで出る。
  const renamed: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [], warnings: [],
    floors: [{ ...floor1F, elevations: [{ ...floor1F.elevations![0], room: "旧LDK" }] }] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: renamed});
  expect(ws.textContent).toContain("部屋: 旧LDK（平面に無い部屋）");
  expect(ws.querySelector('[aria-label="平面と紐付かない展開図"]')!.textContent).toContain("LDK（平面に無い部屋）");
  expect([...ws.querySelectorAll("button")].map(b => b.textContent)).toContain("展開図を起こす: LDK");
});

test("数量STEPは finish / keep の記入状況と記入の要確認を見せ、検証の違反があるときは空を完了と読まない", () => {
  const m = mount({last_screen:"cad", cad_step:"quantities", companion_open:true, companion_side:"right"});
  // 検証に通った文書（違反なし）。cad-plan は違反があると quantity_scope を空で返すので、記入状況は違反なしのときだけ見せる。
  const valid: PlanView = { documents: [{ ...reported.documents[0], report: { ...reported.documents[0].report!, errors: [] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: valid});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const scope = () => ws().querySelector('[aria-label="LDK の記入状況"]')!;
  expect(scope()).not.toBeNull();
  expect(scope().textContent).toContain("壁: ビニルクロス");
  expect(scope().textContent).toContain("天井: 未記入");
  expect(scope().textContent).toContain("幅木: 仕様未記入");
  expect(scope().textContent).toContain("東 1 窓: keep 未記入");
  expect(scope().textContent).toContain("南 1: 交換");
  expect(ws().textContent).toContain("記入の要確認 2 件");
  expect(ws().textContent).toContain("天井・床・廻り縁は finish が無く行にしない");
  expect(ws().textContent).toContain("寸法の要確認 1 件");
  // 違反があると quantity_scope は空で返る。空を「記入済み」と見せない。
  const invalid: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [{ message: "wall \"W9\" の点 \"P9\" が無い" }], warnings: [],
    floors: [{ ...floor1F, elevations: [{ ...floor1F.elevations![0], quantity_scope: { finishes: [], openings: [], to_confirm: [] } }] }] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: invalid});
  expect(ws().textContent).toContain("検証の違反があるため記入状況は出ません");
  expect(ws().querySelector('[aria-label="LDK の記入状況"]')).toBeNull();
  expect(ws().textContent).not.toContain("未記入");
  expect(ws().textContent).not.toContain("記入の要確認 0 件");
  // 違反があるのに記入状況が埋まって届いても（契約外の形）、札を出さない。
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  expect(ws().querySelector('[aria-label="LDK の記入状況"]')).toBeNull();
  expect(ws().textContent).not.toContain("未記入");
});

// ---------------------------------------------------------------------------
// 単位 3a: 図の上で選んで、直し方をチャットで頼む（文書は書かない）
// ---------------------------------------------------------------------------

const geometry1F: FloorGeometry = {
  view_box: [0, 0, 6000, 5000],
  points: [
    { name: "A", x: 1000, y: 4000, doc_x: 0, doc_y: 0 }, { name: "B", x: 5000, y: 4000, doc_x: 4000, doc_y: 0 },
    { name: "C", x: 5000, y: 1000, doc_x: 4000, doc_y: 3000 }, { name: "D", x: 1000, y: 1000, doc_x: 0, doc_y: 3000 },
  ],
  grid: { x: [], y: [] },
  walls: [
    { name: "W-S", kind: "exterior", thickness_mm: 120, from: "A", to: "B", axis: [[1000, 4000], [5000, 4000]], polygon: [[1000, 4060], [5000, 4060], [5000, 3940], [1000, 3940]] },
  ],
  openings: [
    { name: "D1", kind: "door", wall: "W-S", at_mm: 1500, width_mm: 800, polygon: [[2500, 4060], [3300, 4060], [3300, 3940], [2500, 3940]] },
  ],
  rooms: [{ name: "居間", use: "ldk", polygon: [[1000, 4000], [5000, 4000], [5000, 1000], [1000, 1000]] }],
};
const withGeometry: PlanView = { documents: [{ ...view.documents[0], sheets: view.documents[0].sheets.map(s => s.floor === "1F" ? { ...s, geometry: geometry1F } : s) }], error: null };

test("平面STEPで図の上の要素を選ぶと記号と今の値が出て、画像は<img>のまま", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(ws().querySelector(".planpane-img")).not.toBeNull();
  const overlay = ws().querySelector("svg.planpane-overlay")!;
  expect(overlay).not.toBeNull();
  expect(overlay.getAttribute("viewBox")).toBe("0 0 6000 5000");
  // 案件フォルダの SVG の中身は入っていない（透明な図形と、その名前の title だけ）。
  expect(overlay.innerHTML).not.toContain("案件SVGの目印");
  expect([...overlay.children].every(c => c.hasAttribute("data-kind") && [...c.children].every(t => t.tagName.toLowerCase() === "title"))).toBe(true);
  expect(overlay.children.length).toBe(geometry1F.rooms.length + geometry1F.walls.length + geometry1F.openings.length + geometry1F.points.length);
  expect(ws().querySelector(".cad-selection")).toBeNull();
  overlay.querySelector('[data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const card = ws().querySelector(".cad-selection")!;
  expect(card).not.toBeNull();
  expect(card.textContent).toContain("壁 W-S（A → B、exterior、厚さ 120 mm）");
  expect(overlay.querySelector('[data-kind="wall"][data-name="W-S"]')!.classList.contains("selected")).toBe(true);
  overlay.querySelector('[data-kind="point"][data-name="C"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("点 C（x 4,000 / y 3,000 mm）");
  expect(overlay.querySelector('[data-kind="wall"][data-name="W-S"]')!.classList.contains("selected")).toBe(false);
  m.click("選択を外す");
  expect(ws().querySelector(".cad-selection")).toBeNull();
  // 立体の STEP には当たり判定の層は無い（図が 3D）。
  m.stepButton("立体").click();
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
});

test("選んだ要素の新しい値を入れてチャットで頼むと、対象・今の値・新しい値を含む相談文が入り、送信はしない", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const overlay = () => ws().querySelector("svg.planpane-overlay")!;
  overlay().querySelector('[data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const thickness = ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  expect(thickness.value).toBe("120");
  thickness.value = "150"; thickness.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この修正をチャットで頼む");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(composer.value).toContain('wall "W-S"');
  expect(composer.value).toContain("今 thickness=120");
  expect(composer.value).toContain("thickness=150");
  expect(composer.value).toContain("plan_patch");
  expect(m.latest("submit")).toBeUndefined();
  // 点: 今の文書座標が初期値で、新しい値で頼む。共有する壁も動くと書く。
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  overlay().querySelector('[data-kind="point"][data-name="A"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const x = ws().querySelector<HTMLInputElement>('input[aria-label="x (mm)"]')!;
  const y = ws().querySelector<HTMLInputElement>('input[aria-label="y (mm)"]')!;
  expect([x.value, y.value]).toEqual(["0", "0"]);
  x.value = "100"; x.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この修正をチャットで頼む");
  expect(composer.value).toContain('point "A"');
  expect(composer.value).toContain("今 x=0 y=0");
  expect(composer.value).toContain("の x=100 を");
  expect(composer.value).not.toContain("y=0 を"); // 変えていない項目は頼まない
  expect(composer.value).toContain("共有する壁も一緒に動く");
  // 開口: 位置と幅。部屋: 読み直して提案を頼む。
  overlay().querySelector('[data-kind="opening"][data-name="D1"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector<HTMLInputElement>('input[aria-label="位置 (mm)"]')!.value).toBe("1500");
  overlay().querySelector('[data-kind="room"][data-name="居間"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("部屋 居間（ldk）");
  expect(ws().querySelector('.cad-selection input')).toBeNull();
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この修正をチャットで頼む");
  expect(composer.value).toContain('room "居間"');
  expect(composer.value).toContain("plan_read");
});

test("同じ階名の写しがあっても、選んだ図の文書の幾何と文書名で頼む", () => {
  const thin = { ...geometry1F, walls: [{ ...geometry1F.walls[0], thickness_mm: 100 }] };
  const two: PlanView = { documents: [
    { path: "GFP/plan-before.gfp", mtime_ms: 1, sheets: [{ floor: "1F", path: "GFP/plan-before-1F.svg", mtime_ms: 1, svg, geometry: thin }] },
    { path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: geometry1F }] },
  ], error: null };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: two});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const overlay = () => ws().querySelector("svg.planpane-overlay")!;
  // 最初に見せるのは一番新しい文書（plan.gfp）の 1F。
  overlay().querySelector('[data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 120 mm");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("GFP/plan.gfp");
  // 写しのタブへ移ると、写しの幾何と文書名になる。前の選択は別の図のものなので強調しない。
  const copyTab = [...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before")) as HTMLButtonElement;
  expect(copyTab).toBeDefined();
  copyTab.click();
  expect(overlay().querySelector('[data-kind="wall"][data-name="W-S"]')!.classList.contains("selected")).toBe(false);
  overlay().querySelector('[data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 100 mm");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("GFP/plan-before.gfp");
  const th = ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  th.value = "150"; th.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この修正をチャットで頼む");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("図面文書: GFP/plan-before.gfp");
  expect(composer.value).toContain("今 thickness=100");
});

test("チャットの開閉など画面設定の変化で選択と入力を失わず、空欄・変更なしでは頼めない", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:false, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const ask = () => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!;
  // 今の値のまま（変更なし）では頼めない。
  expect(ask().disabled).toBe(true);
  const th = () => ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  th().value = ""; th().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(ask().disabled).toBe(true); // 空欄は 0 にしない
  th().value = "150"; th().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(ask().disabled).toBe(false);
  // 頼むとチャットが開く（shell の変化）。選択と入力はそのまま。
  ask().click();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  expect(th().value).toBe("150");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("thickness=150");
  expect(composer.value).not.toContain("thickness=0");
  // 図の再配信（毎 turn）でも入力を保つ。
  m.emit("gfp:plan", {project_id:"case-a", view: structuredClone(withGeometry)});
  expect(th().value).toBe("150");
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
});

test("入力欄は選び直したときだけ書き換わり、打っている途中の表記（末尾の 0 など）を消さない", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const overlay = () => ws().querySelector("svg.planpane-overlay")!;
  overlay().querySelector('[data-kind="point"][data-name="A"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const x = () => ws().querySelector<HTMLInputElement>('input[aria-label="x (mm)"]')!;
  expect(x().value).toBe("0");
  // 下書きが変わるたびに欄へ書き戻すと "1100.50" が "1100.5" に、"12." が "12" になり、小数点や符号を打てない。
  x().value = "1100.50"; x().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(x().value).toBe("1100.50");
  const ask = [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!;
  expect(ask.disabled).toBe(false);
  ask.click();
  expect(m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!.value).toContain("x=1100.5 ");
  // 別の点を選ぶと今の値に戻る。
  overlay().querySelector('[data-kind="point"][data-name="C"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(x().value).toBe("4000");
});

test("選択は平面と立体で共有し、他の STEP や案件へ移ると外れる", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const select = () => ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  select();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  // 立体へ移っても同じ部材を選んだまま（札に今の値が出る）。戻ると図の上の強調も残っている。
  m.stepButton("立体").click();
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 120 mm）");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("選択 · 1F · GFP/plan.gfp");
  m.stepButton("平面").click();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  expect(ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.classList.contains("selected")).toBe(true);
  // 選べない STEP（展開図など）へ移ると外れる。
  m.stepButton("展開図").click();
  expect(ws().querySelector(".cad-selection")).toBeNull();
  m.stepButton("平面").click();
  expect(ws().querySelector(".cad-selection")).toBeNull();
  expect(ws().querySelector("svg.planpane-overlay .selected")).toBeNull();
  select();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  // 案件を切り替える（同じ平面 STEP）。別案件の図に前の案件の選択を持ち越さない。
  m.emit("gfp:echoes-sessions", {active_project_id:"case-b", projects:[{id:"case-a",name:"案件A",last_active_ms:1},{id:"case-b",name:"案件B",last_active_ms:2}]});
  m.emit("gfp:pane-state", {project_id:"case-b", pane:{last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"}});
  m.emit("gfp:plan", {project_id:"case-b", view: structuredClone(withGeometry)});
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay [data-kind]")).not.toBeNull(); // 案件 b の層は出ている
  expect(m.doc.querySelector(".cad-workspace .cad-selection")).toBeNull();
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay .selected")).toBeNull();
});

const withSheet1F = (patch: Partial<PlanView["documents"][0]["sheets"][0]>): PlanView => ({ documents: [{ ...view.documents[0], sheets: view.documents[0].sheets.map(s => s.floor === "1F" ? { ...s, geometry: geometry1F, ...patch } : s) }], error: null });

test("Agent が直して値が変わったら入力欄は新しい値になり、触っていない項目を変更扱いにしない", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const ask = () => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!;
  const pick = (kind: string, name: string) => ws().querySelector(`svg.planpane-overlay [data-kind="${kind}"][data-name="${name}"]`)!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  pick("point", "A");
  const x = () => ws().querySelector<HTMLInputElement>('input[aria-label="x (mm)"]')!;
  x().value = "1100.5"; x().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  ask().click();
  // plan_patch の直後: 図は文書より古い（native は幾何を付けず stale を立てる）。札は名前だけになり（値と入力欄は出さない）、理由と描き直しの導線が出る。
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  expect(ws().querySelector(".cad-selection h3")!.textContent).toBe("点 A");
  expect(ws().querySelector(".cad-selection input")).toBeNull();
  expect(ask()).toBeUndefined();
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
  expect(ws().textContent).toContain("図面文書より古い");
  // plan_render の後: 直った値の幾何が届く。入力欄は新しい値になり、変えていないので頼めない。
  const moved = { ...geometry1F, points: geometry1F.points.map(p => p.name === "A" ? { ...p, doc_x: 1100.5 } : p) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: moved })});
  expect(ws().textContent).not.toContain("図面文書より古い");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("点 A（x 1,100.5 / y 0 mm）");
  expect(x().value).toBe("1100.5");
  expect(ask().disabled).toBe(true);
  // 触っていない項目が文書側で変わっても、元に戻す依頼にしない。
  pick("wall", "W-S");
  const th = () => ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  expect(th().value).toBe("120");
  const thick = { ...geometry1F, walls: geometry1F.walls.map(w => w.name === "W-S" ? { ...w, thickness_mm: 150 } : w) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: thick })});
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 150 mm");
  expect(th().value).toBe("150");
  expect(ask().disabled).toBe(true);
  // 値が同じ再配信では、打ちかけの入力を保つ。
  th().value = "180"; th().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: structuredClone(thick) })});
  expect(th().value).toBe("180");
  expect(ask().disabled).toBe(false);
});

test("古い図を挟んで同じ値のまま戻ったら、入力欄も下書きも今の値に揃う（見えていない値で頼めない）", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  ws().querySelector('svg.planpane-overlay [data-kind="point"][data-name="A"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const x = () => ws().querySelector<HTMLInputElement>('input[aria-label="x (mm)"]')!;
  x().value = "1100.5"; x().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  // 頼まないうちに Agent が別の仕事で文書を書き（全階 stale）、描き直した。点 A の値は変わっていない。
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  expect(ws().querySelector(".cad-selection input")).toBeNull();
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: structuredClone(geometry1F) })});
  expect(x().value).toBe("0");
  const ask = [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!;
  expect(ask.disabled).toBe(true);
});

test("文書より古い図では理由を示し、その階の描き直しをチャットで頼める", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(ws().textContent).toContain("図面文書より古い");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("描き直しをチャットで頼む");
  expect(composer.value).toContain("plan_render");
  expect(composer.value).toContain('"1F"');
  expect(composer.value).toContain("GFP/plan.gfp");
  expect(m.messages.some(x => x.cmd?.type === "submit")).toBe(false);
  // 立体の図は古くない（この fixture で古いのは 1F だけ）ので、立体の STEP には出ない。
  m.stepButton("立体").click();
  expect(ws().textContent).not.toContain("図面文書より古い");
  // 下図の STEP は図を選ばないので、古くても出さない。
  m.stepButton("手書き・下図").click();
  expect(ws().textContent).not.toContain("図面文書より古い");
});

test("文書より古い立体では形が古いと示し、立体の描き直しをチャットで頼める", () => {
  const stale3d: PlanView = { documents: [{ ...view.documents[0], sheets: view.documents[0].sheets.map(s => s.floor === "3D" ? { ...s, stale: true } : s) }], error: null };
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: stale3d});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(ws().querySelector(".planpane-stale")!.textContent).toContain("この立体は図面文書より古い形です");
  // 平面図の文言（図の上で選べません・階の平面図の描き直し）を立体に出さない。
  expect(ws().querySelector(".planpane-stale")!.textContent).not.toContain("選べません");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("描き直しをチャットで頼む");
  expect(composer.value).toContain('plan_render view="axo"');
  expect(composer.value).toContain("GFP/plan.gfp");
  expect(composer.value).not.toContain('階 "3D"');
});

// ---------------------------------------------------------------------------
// 単位 3b: 選んだ部材を、値を変えなくてもチャットに入れる（頼みごとは利用者が書く）
// ---------------------------------------------------------------------------

test("選んだ部材をチャットに入れられ、入力中の文章があれば置き換えずに足す", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:false, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const pick = (kind: string, name: string) => ws().querySelector(`svg.planpane-overlay [data-kind="${kind}"][data-name="${name}"]`)!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const wall = '[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）';
  pick("wall", "W-S");
  // 値を変えていなくても入れられる（修正の依頼は変えた値が要る）。
  expect([...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!.disabled).toBe(true);
  m.click("この部材をチャットに入れる");
  // 空の入力欄には閲覧対象を添えて入れる。頼みごとは書かず、続きを利用者が書く。
  expect(composer.value).toBe(`${cadMessage(wall, "case-a", "GFP/plan.gfp", "plan")}\n`);
  expect(composer.value).not.toContain("plan_patch");
  expect(ws().querySelector('[role="status"]')!.textContent).toContain("選んだ部材をチャットの入力欄に入れました");
  // 続けて別の部材を入れると、先の内容を残して次の行に足す（閲覧対象は 1 回だけ）。
  pick("point", "C");
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe(`${cadMessage(wall, "case-a", "GFP/plan.gfp", "plan")}\n[選んだ部材] GFP/plan.gfp · 階 1F · point "C"（今 x=4000 y=3000）\n`);
  expect(composer.value.match(/\[CADの閲覧対象\]/g)!.length).toBe(1);
  // 利用者が先に書いた文章は置き換えない。
  composer.value = "この部屋を広げたい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  pick("room", "居間");
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe('この部屋を広げたい\n[選んだ部材] GFP/plan.gfp · 階 1F · room "居間"（ldk）\n');
  // 自動送信しない。
  expect(m.messages.some(x => x.cmd?.type === "submit")).toBe(false);
});

test("立体の STEP でも選んだ部材をチャットに入れられ、古い選択は入れられない", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.stepButton("立体").click();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("この部材をチャットに入れる");
  expect(composer.value).toContain("STEP: 立体");
  expect(composer.value).toContain('wall "W-S"（今 thickness=120 kind=exterior、A → B）');
  // Agent が壁の名前を変えた（今の文書に無い）。値を作らず、入れられない。
  const renamed = { ...geometry1F, walls: geometry1F.walls.map(w => ({ ...w, name: "W-South" })) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: renamed })});
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（図面文書に見つからない）");
  expect([...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この部材をチャットに入れる")!.disabled).toBe(true);
  // 平面図がまだ無い・古い階の部材は、名前だけで入れられる（値は書かない）。
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  expect(ws().querySelector(".cad-selection h3")!.textContent).toBe("壁 W-S");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("今の値は出せません");
  composer.value = "";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value).toContain('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"\n');
  expect(composer.value).not.toContain("thickness");
});

test("当たり判定の層は平面STEPだけに出る", () => {
  const m = mount({last_screen:"cad", cad_step:"underlay", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  expect(m.doc.querySelector(".cad-workspace .planpane-img")).not.toBeNull();
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay")).toBeNull();
  m.stepButton("平面").click();
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay")).not.toBeNull();
});

// ---------------------------------------------------------------------------
// 単位 3b（二切れ目）: 立体と今の値は文書から届く（図を描き直さなくても今の形・今の値）
// ---------------------------------------------------------------------------

// 文書から作った立体（native が cad-plan の orbit_scene で配る形）。架空の 1 室。
const orbit: OrbitScene = {
  version: 1, units: "mm", building: "架空の家", top: "1F", from: "se",
  floors: [{ name: "1F", level: 0, height: 2400 }],
  meshes: [{ kind: "floor", floor: "1F", name: "居間", color: [226, 212, 182], vertices: [[0, 0, 2], [4000, 0, 2], [4000, 3000, 2]] }],
  openings: [],
};

test("立体の STEP は、3D の図を描いていなくても文書の立体を見せる", () => {
  const noSvg: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg }], orbit }], error: null };
  // 図の一覧（純関数）: 立体だけ、文書の立体の置き場を 1 枚足す。他の STEP と、3D の図がある文書には足さない。
  expect(viewForStep(noSvg, "axo").documents[0].sheets).toEqual([{ floor: "3D", path: "GFP/plan-3D.svg", mtime_ms: 5, svg: "" }]);
  expect(viewForStep(noSvg, "plan").documents[0].sheets.map(s => s.floor)).toEqual(["1F"]);
  expect(viewForStep(noSvg, "elevation").documents[0].sheets).toEqual([]);
  expect(viewForStep({ documents: [{ ...view.documents[0], orbit }], error: null }, "axo").documents[0].sheets.map(s => s.path)).toEqual(["GFP/plan-3D.svg"]);
  // 階の骨だけで壁も部屋も無い文書は、見せる形が無い。置き場を足さず、STEP の案内を出す（画像の無い「静止画」にしない）。
  const bones: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [], orbit: { ...orbit, meshes: [] } }], error: null };
  expect(viewForStep(bones, "axo").documents[0].sheets).toEqual([]);
  // 画面で扱えない形（座標が大きすぎる等）も同じ。
  const far: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [], orbit: { ...orbit, meshes: [{ ...orbit.meshes[0], vertices: [[0, 0, 0], [1, 0, 0], [0, 2e7, 0]] }] } }], error: null };
  expect(viewForStep(far, "axo").documents[0].sheets).toEqual([]);
  // 立体を作れない文書（読めない・階が無い）で図も無ければ、何も足さない。
  expect(viewForStep({ documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [] }], error: "x" }, "axo")).toEqual({ documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [] }], error: "x" });
  // 画面: 3D のタブが出る。この検査の DOM は WebGL を持たないので、操作できない理由を示す（図が無いので静止画は出さない）。
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: noSvg});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(m.tabs()).toEqual(["3D"]);
  expect(ws().querySelector(".plan-orbit")!.textContent).toContain("架空の家");
  expect(ws().querySelector(".plan-orbit")!.textContent).toContain("この環境では3D操作を使えません");
  expect(ws().querySelector(".plan-orbit img")).toBeNull();
  expect(ws().textContent).not.toContain("まだありません");
  m.emit("gfp:plan", {project_id:"case-a", view: bones});
  expect(m.tabs()).toEqual([]);
  expect(ws().querySelector(".plan-orbit")).toBeNull();
  expect(ws().textContent).toContain("まだありません");
});

test("文書から立体が届いていれば形は今のものなので、古い図の注意は静止画にだけ出す", () => {
  const stale3d = (extra: object): PlanView => ({ documents: [{ ...view.documents[0], ...extra, sheets: view.documents[0].sheets.map(s => s.floor === "3D" ? { ...s, stale: true } : s) }], error: null });
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: stale3d({ orbit })});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  // 立体そのものは文書から作るので「この立体は古い」とは言わない。
  expect(ws().querySelector(".planpane-stale")).toBeNull();
  // この検査の DOM は WebGL を持たず静止画（保存済みの図）になる。その図は古いので、そう示して描き直しを頼める。
  expect(ws().querySelector(".plan-orbit")!.textContent).toContain("この静止画は図面文書より古い形です");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("描き直しをチャットで頼む");
  expect(composer.value).toContain('plan_render view="axo"');
  // 文書の形が届いても画面で扱えない（座標が大きすぎる等）ときは、保存済みの古い形を見せることになる。そのときは古いと伝える。
  const far = { ...orbit, meshes: [{ ...orbit.meshes[0], vertices: [[0, 0, 0], [1, 0, 0], [0, 2e7, 0]] }] };
  m.emit("gfp:plan", {project_id:"case-a", view: stale3d({ orbit: far })});
  expect(ws().querySelector(".planpane-stale")!.textContent).toContain("この立体は図面文書より古い形です");
  expect(ws().querySelector(".plan-orbit")!.textContent).not.toContain("この静止画は図面文書より古い形です");
});

test("Agent が後から写しを取っても、見ている図は写しへ移らない", () => {
  const mine = { path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: geometry1F }], orbit };
  // 写しの方が新しい（Agent が直す前に plan_write で取った）。写しにも階の図と、文書から作る立体がある。
  const copy = { path: "GFP/plan-before-x.gfp", mtime_ms: 9, sheets: [{ floor: "1F", path: "GFP/plan-before-x-1F.svg", mtime_ms: 9, svg, geometry: geometry1F }], orbit };
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const active = () => ws().querySelector('[role="tab"][aria-selected="true"]')?.textContent?.trim();
  const heading = () => ws().querySelector(".planpane-title code")?.textContent;
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  expect(m.tabs()).toEqual(["3D"]);
  // 写しが届く。タブは増えるが、見ている立体は元の文書のまま（写しへ移ると、視点も表示する階も戻ってしまう）。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  expect(m.tabs()).toEqual(["3D（plan-before-x）", "3D（plan）"]);
  expect(active()).toBe("3D（plan）");
  expect(heading()).toBe("GFP/plan.gfp");
  // 平面でも同じ。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F"]);
  // 平面でタブを押してから立体へ移っても同じ（押したタブは立体の一覧に無い。それを理由に一番新しい文書へ移らない）。
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent === "1F") as HTMLButtonElement).click();
  m.stepButton("立体").click();
  expect(active()).toBe("3D");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  expect(active()).toBe("3D（plan）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  m.stepButton("平面").click();
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  expect(active()).toBe("1F（plan）");
  expect(heading()).toBe("GFP/plan.gfp");
  // 利用者が写しのタブを押せば写しを見せる。
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before-x")) as HTMLButtonElement).click();
  expect(active()).toBe("1F（plan-before-x）");
  // 見ていた図が無くなったら（写しを消した）、残っている一番新しい文書の図へ。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  expect(active()).toBe("1F");
  expect(heading()).toBe("GFP/plan.gfp");
  // 写しの方が新しい間に STEP を移っても、見ていた文書のまま（平面で選んだ部材と、立体で見せる文書が食い違わない）。
  // （上で写しのタブを押したので、写しが戻ると写しを見せる。元の文書のタブを押し直してから確かめる。）
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  expect(active()).toBe("1F（plan-before-x）");
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent === "1F（plan）") as HTMLButtonElement).click();
  expect(active()).toBe("1F（plan）");
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.stepButton("立体").click();
  expect(active()).toBe("3D（plan）");
  expect(heading()).toBe("GFP/plan.gfp");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("選択 · 1F · GFP/plan.gfp");
  m.stepButton("平面").click();
  expect(active()).toBe("1F（plan）");
  m.click("選択を外す");
  // 写しを見ているうちに元の文書が直されたら（前からある文書が更新されて一番新しくなった）、今直している文書へ移る。古い写しに留まらない。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before-x")) as HTMLButtonElement).click();
  m.stepButton("立体").click(); // 見ていた文書（写し）の立体を見せる
  expect(active()).toBe("3D（plan-before-x）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, { ...mine, mtime_ms: 12 }], error: null }});
  expect(active()).toBe("3D（plan）");
  // 同じ内容の再配信では動かない。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, { ...mine, mtime_ms: 12 }], error: null }});
  expect(active()).toBe("3D（plan）");
  m.stepButton("平面").click();
  // 最初から両方あるときは、これまでどおり一番新しい文書を見せる。別の案件へ移ったら、前の案件で選んだタブ・見ていた図を引きずらない
  // （案件 A で plan.gfp のタブを選んでいても、案件 B では B の一番新しい文書から）。
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent === "1F（plan）") as HTMLButtonElement).click();
  expect(active()).toBe("1F（plan）");
  m.emit("gfp:echoes-sessions", {active_project_id:"case-b", projects:[{id:"case-a",name:"案件A",last_active_ms:1},{id:"case-b",name:"案件B",last_active_ms:2}]});
  m.emit("gfp:pane-state", {project_id:"case-b", pane:{last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"}});
  m.emit("gfp:plan", {project_id:"case-b", view: { documents: [copy, mine], error: null }});
  expect(m.doc.querySelector('.cad-workspace [role="tab"][aria-selected="true"]')?.textContent?.trim()).toBe("1F（plan-before-x）");
});

test("選んだ部材の今の値は文書から出るので、平面図が古くても札に値が出る", () => {
  const values = (g: FloorGeometry) => [{ floor: "1F", geometry: g }];
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...withGeometry.documents[0], floors: values(geometry1F) }], error: null }});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 120 mm");
  // Agent が厚さを直した直後: 平面図は古い（図の上の層は消える）が、文書の値は新しい。札は今の値を出し続ける。
  const thick = { ...geometry1F, walls: geometry1F.walls.map(w => ({ ...w, thickness_mm: 150 })) };
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...withSheet1F({ geometry: undefined, stale: true }).documents[0], floors: values(thick) }], error: null }});
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 150 mm）");
  expect(ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!.value).toBe("150");
  expect(ws().querySelector(".cad-selection")!.textContent).not.toContain("今の値は出せません");
  // 立体へ移っても同じ値。チャットに入れる参照も今の値。
  m.stepButton("立体").click();
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 150 mm");
  m.click("この部材をチャットに入れる");
  expect(m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!.value).toContain("今 thickness=150");
});

test("参照を足した後の入力欄: 空なら閲覧対象つき、文章があれば次の行、同じ行は二度足さない（純関数）", () => {
  const line = (elsewhere: boolean) => `[選んだ部材] GFP/plan.gfp${elsewhere ? "（閲覧対象とは別の図面文書）" : ""} · 階 1F · wall "W-S"`;
  const standalone = cadMessage(line(false), "case-a", "GFP/plan.gfp", "axo");
  const add = (previous: string, document = "GFP/plan.gfp", current: string | null = "GFP/plan.gfp") => appendMention(previous, line, document, standalone, current);
  expect(add("")).toBe(`${standalone}\n`);
  expect(add("  \n")).toBe(`${standalone}\n`);
  expect(add("この壁を確認したい")).toBe(`この壁を確認したい\n${line(false)}\n`);
  expect(add("この壁を確認したい\n\n\n")).toBe(`この壁を確認したい\n${line(false)}\n`);
  // 同じ参照がすでにあれば足さない（二度押しで同じ行を重ねない）。
  expect(add(`${standalone}\n`)).toBe(`${standalone}\n`);
  expect(add(`この壁を確認したい\n${line(false)}\n続き`)).toBe(`この壁を確認したい\n${line(false)}\n続き`);
  // 見出しの文書と違う文書の部材は、そう明記する。見出しがまだ無い文章は、送信時に今の図面文書の見出しが付く。
  expect(add("この壁を確認したい", "GFP/plan-before.gfp")).toBe(`この壁を確認したい\n${line(true)}\n`);
  expect(add(`${standalone}\n`, "GFP/plan-before.gfp")).toBe(`${standalone}\n${line(true)}\n`);
  // 見出しがその文書のものなら、今の図面文書が別でも明記は要らない。
  const copy = cadMessage("x", "case-a", "GFP/plan-before.gfp", "plan");
  expect(add(copy, "GFP/plan-before.gfp", "GFP/plan.gfp")).toBe(`${copy}\n${line(false)}\n`);
  expect(add(copy, "GFP/plan.gfp", "GFP/plan.gfp")).toBe(`${copy}\n${line(true)}\n`);
});

test("写しの部材を入力中の文章に足すと、今の図面文書とは別の文書だと分かる", () => {
  const two: PlanView = { documents: [
    { path: "GFP/plan-before.gfp", mtime_ms: 1, sheets: [{ floor: "1F", path: "GFP/plan-before-1F.svg", mtime_ms: 1, svg, geometry: geometry1F }] },
    { path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: geometry1F }] },
  ], error: null };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: two});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "この壁は残したい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  // 写しのタブで壁を選んで足す。送信時の見出しは今の図面文書（plan.gfp）になるので、参照は別の文書だと明記する。
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before")) as HTMLButtonElement).click();
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe('この壁は残したい\n[選んだ部材] GFP/plan-before.gfp（閲覧対象とは別の図面文書） · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）\n');
  // 二度押しても同じ行は増えず、そう伝える。
  m.click("この部材をチャットに入れる");
  expect(composer.value.match(/\[選んだ部材\]/g)!.length).toBe(1);
  expect(ws().querySelector('[role="status"]')!.textContent).toContain("すでに入力欄にあります");
  // 今の図面文書（plan.gfp）の同じ名前の壁は、別の行として足される（文書で見分ける）。
  ([...ws().querySelectorAll('[role="tab"]')].find(t => !t.textContent?.includes("plan-before")) as HTMLButtonElement).click();
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value.endsWith('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）\n')).toBe(true);
  expect(composer.value.match(/\[選んだ部材\]/g)!.length).toBe(2);
});

// ---------------------------------------------------------------------------
// 単位 3c: 平面図も文書から描いた図を見せる（Agent の図が古い・無い階でも、今の形の上で選んで直せる）
// ---------------------------------------------------------------------------

// 文書から描いた図の目印（native が cad-plan の render_floor で描いて配る）。
const drawnNow = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><text>文書から描いた図</text></svg>";
const shownSvg = (root: { querySelector(selector: string): unknown }) => Buffer.from((root.querySelector(".planpane-img") as { getAttribute(name: string): string }).getAttribute("src").split(",")[1], "base64").toString("utf8");

test("平面の図: Agent の図が今の文書と合えばその図、合わなければ文書から描いた図（純関数）", () => {
  const saved = (floor: string, extra: object = {}) => ({ floor, path: `GFP/plan-${floor}.svg`, mtime_ms: 2, svg, ...extra });
  const doc = { path: "GFP/plan.gfp", mtime_ms: 9, sheets: [saved("1F", { geometry: geometry1F }), saved("2F", { stale: true }), saved("3D"), saved("9F", { stale: true })],
    // 1F は Agent の図が合っている（文書から描いた図は届かない）。2F は図が古い。R は図が無い。9F は文書にもう無い階の図。
    floors: [{ floor: "1F", geometry: geometry1F }, { floor: "2F", geometry: geometry1F, svg: drawnNow }, { floor: "R", geometry: geometry1F, svg: drawnNow }] };
  const sheets = (step: Parameters<typeof viewForStep>[1]) => viewForStep({ documents: [doc], error: null }, step).documents[0].sheets;
  // 平面: 文書の階の順。合う図はそのまま、古い図・無い図は文書から描いた図（同じ path、古い印なし、幾何つき）。文書に無い階の図は後ろに残す。
  expect(sheets("plan")).toEqual([
    saved("1F", { geometry: geometry1F }),
    { floor: "2F", path: "GFP/plan-2F.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    { floor: "R", path: "GFP/plan-R.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    saved("9F", { stale: true }),
  ]);
  // 下図: Agent の図（下図の画像が入る）をそのまま。図が無い階だけ、文書から描いた図で場所を作る。
  expect(sheets("underlay")).toEqual([
    saved("1F", { geometry: geometry1F }),
    saved("2F", { stale: true }),
    { floor: "R", path: "GFP/plan-R.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    saved("9F", { stale: true }),
  ]);
  // 立体・展開図には階の図を足さない。
  expect(sheets("axo").map(s => s.floor)).toEqual(["3D"]);
  expect(sheets("elevation")).toEqual([]);
  // 階の値が届かない文書（読めない文書）は、これまでどおり Agent の図だけ。
  expect(viewForStep({ documents: [{ ...doc, floors: undefined }], error: null }, "plan").documents[0].sheets.map(s => s.floor)).toEqual(["1F", "2F", "9F"]);
});

test("Agent の図が古くても、平面は文書から描いた図の上で選べる（古い図の注意は出ない）", () => {
  const view = (floors: object[] | undefined): PlanView => ({ documents: [{ ...withSheet1F({ geometry: undefined, stale: true }).documents[0], floors } as PlanView["documents"][0]], error: null });
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: view([{ floor: "1F", geometry: geometry1F, svg: drawnNow }])});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(shownSvg(ws())).toContain("文書から描いた図");
  expect(ws().textContent).not.toContain("図面文書より古い");
  // Agent の図ではなく文書から描いた図だと分かる（下図の画像が入らない理由）。
  expect(ws().querySelector(".planpane-bar")!.textContent).toContain("図面文書から描いた図");
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 120 mm）");
  // 下図の STEP は Agent の図（下図の画像が入る図）のまま。
  m.stepButton("手書き・下図").click();
  expect(shownSvg(ws())).toContain("案件SVGの目印");
  expect(ws().querySelector(".planpane-bar")!.textContent).not.toContain("図面文書から描いた図");
  // 文書を読めなくなったら（階の値が届かない）、平面は Agent の古い図と注意に戻る。
  m.stepButton("平面").click();
  m.emit("gfp:plan", {project_id:"case-a", view: view(undefined)});
  expect(shownSvg(ws())).toContain("案件SVGの目印");
  expect(ws().textContent).toContain("図面文書より古い");
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
});

test("平面図を描いていない文書でも、平面の STEP に階の図が出て選べる", () => {
  const bare: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [], floors: [{ floor: "1F", geometry: geometry1F, svg: drawnNow }] }], error: null };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: bare});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(m.tabs()).toEqual(["1F"]);
  expect(shownSvg(ws())).toContain("文書から描いた図");
  expect(ws().querySelector("svg.planpane-overlay [data-kind]")).not.toBeNull();
  expect(ws().textContent).not.toContain("まだありません");
});

// ---------------------------------------------------------------------------
// 単位 3c: 画面のコマンドで直す。プレビューしてから採用し、履歴で何段でも戻せる
// ---------------------------------------------------------------------------

const roomsReport = (area: number, errors: string[] = []) => ({ errors: errors.map(message => ({ message })), warnings: [], floors: [{ name: "1F", floor_area_m2: 12, rooms_area_m2: area,
  rooms: [{ name: "居間", use: "ldk", area_m2: area, floor_area: true }], spans_x: [], spans_y: [], underlay: null, sketch_lines: 0 }] });
// 画面で直せる文書: 本文の版・階ごとの値・検証結果・履歴が届いている。
const editable = (extra: object = {}): PlanView => ({ documents: [{ ...withGeometry.documents[0], version: "v1", floors: [{ floor: "1F", geometry: geometry1F }], report: roomsReport(12), ...extra } as PlanView["documents"][0]], error: null });
const previewSvg = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><text>プレビューの図</text></svg>";
const thickWall = { ...geometry1F, walls: geometry1F.walls.map(w => ({ ...w, thickness_mm: 150 })) };
const previewOf = (request: Record<string, any>, extra: object = {}) => ({ project_id: "case-a", request_id: request.request_id, error: null, preview: {
  document: "GFP/plan.gfp", base_version: "v1", command: request.command, summary: '階 1F の wall "W-S" を thickness=150 へ', report: roomsReport(11.8),
  floors: [{ floor: "1F", geometry: thickWall, svg: previewSvg }], orbit: null, ...extra } });
const startPreview = () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: editable()});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const button = (text: string) => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === text);
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const th = () => ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  const type = (value: string) => { th().value = value; th().dispatchEvent(new m.win.Event("input", {bubbles:true})); };
  return { m, ws, button, th, type };
};

test("値を入れてプレビューすると、まだ書いていない形が図と検証結果に出て、採用で初めて書く", () => {
  const { m, ws, button, th, type } = startPreview();
  // 値を変えるまではプレビューできない。
  expect(button("プレビュー")!.disabled).toBe(true);
  type("150");
  button("プレビュー")!.click();
  const request = m.latest("plan_preview")!;
  expect(request).toMatchObject({ project_id: "case-a", document: "GFP/plan.gfp", command: { op: "set_wall", floor: "1F", name: "W-S", thickness: 150, kind: null } });
  expect(typeof request.request_id).toBe("string");
  // 応答が届くまで、採用はできない。図も元のまま。
  expect(button("採用する")).toBeUndefined();
  expect(shownSvg(ws())).toContain("案件SVGの目印");
  m.emit("gfp:plan-preview", previewOf(request));
  // 図・部屋の表はプレビューの形になる。まだ書いていないと分かる。
  expect(ws().textContent).toContain("プレビュー中");
  expect(shownSvg(ws())).toContain("プレビューの図");
  // 図面パネルの見出しも、文書の形ではなくプレビューの形だと言う（「図面文書から描いた図」とは言わない。まだ文書に無い形）。
  expect(ws().querySelector(".planpane-bar")!.textContent).toContain("プレビューの形");
  expect(ws().querySelector(".planpane-bar")!.textContent).not.toContain("図面文書から描いた図");
  expect(ws().querySelector('[aria-label="1F の部屋"]')!.textContent).toContain("11.80");
  const block = ws().querySelector('[aria-label="プレビュー"]')!;
  expect(block.textContent).toContain('階 1F の wall "W-S" を thickness=150 へ');
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("居間");
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("12.00");
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("11.80");
  // 札の「今の値」は文書の値のまま。入力欄をプレビューの値で書き換えない。
  expect(ws().querySelector(".cad-selection h3")!.textContent).toContain("厚さ 120 mm");
  expect(th().value).toBe("150");
  // 文書はまだ書かれていない（採用の依頼は出ていない）。
  expect(m.latest("plan_adopt")).toBeUndefined();
  button("採用する")!.click();
  const adopt = m.latest("plan_adopt")!;
  expect(adopt).toMatchObject({ project_id: "case-a", document: "GFP/plan.gfp", base_version: "v1", command: { op: "set_wall", floor: "1F", name: "W-S", thickness: 150, kind: null } });
  // native は、新しい版の図面文書を配り直してから、採用の結果を返す（結果が先だと、その間に古い形と古い版が見えてしまう）。
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v2", floors: [{ floor: "1F", geometry: thickWall, svg: drawnNow }], report: roomsReport(11.8),
    sheets: withSheet1F({ geometry: undefined, stale: true }).documents[0].sheets })});
  // 配り直しが届いた時点: プレビューは消え、図は新しい形。採用の結果を待つ間の版の変化なので、注意は出さない。結果が届くまで重ねて頼めない。
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(shownSvg(ws())).toContain("文書から描いた図");
  expect(ws().querySelector('.cad-edit-status[role="alert"]')).toBeNull();
  expect(ws().textContent).not.toContain("採用しました");
  expect(button("プレビュー")!.disabled).toBe(true);
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: adopt.request_id, error: null });
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(ws().textContent).toContain("採用しました");
  expect(ws().querySelector(".cad-selection h3")!.textContent).toContain("厚さ 150 mm");
  expect(shownSvg(ws())).toContain("文書から描いた図");
  expect(button("プレビュー")!.disabled).toBe(true);
  // Agent へは何も送らない。
  expect(m.messages.some(x => x.cmd?.type === "submit")).toBe(false);
});

test("違反の出るプレビューは採用できない。やめる・値を変える・選び直すと、元の図に戻る", () => {
  const { m, ws, button, type } = startPreview();
  type("5000");
  button("プレビュー")!.click();
  const request = m.latest("plan_preview")!;
  m.emit("gfp:plan-preview", previewOf(request, { report: roomsReport(3, ["開口 D1 が壁 W-S からはみ出す"]) }));
  expect(ws().querySelector('[aria-label="プレビューの違反"]')!.textContent).toContain("開口 D1 が壁 W-S からはみ出す");
  expect(button("採用する")!.disabled).toBe(true);
  button("やめる")!.click();
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(shownSvg(ws())).toContain("案件SVGの目印");
  // 値を変えると、前の値のプレビューは消える（見ている形と、採用する値を食い違わせない）。
  type("150");
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  expect(ws().textContent).toContain("プレビュー中");
  type("160");
  expect(ws().textContent).not.toContain("プレビュー中");
  // 選び直しても消える。
  type("150");
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  expect(ws().textContent).toContain("プレビュー中");
  ws().querySelector('svg.planpane-overlay [data-kind="point"][data-name="A"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().textContent).not.toContain("プレビュー中");
});

test("プレビューの応答は依頼と照合し、失敗は理由を示す。文書が書き換わっていたら採用させない", () => {
  const { m, ws, button, type } = startPreview();
  type("150");
  button("プレビュー")!.click();
  const request = m.latest("plan_preview")!;
  // 別の依頼・別の案件の応答は使わない。
  m.emit("gfp:plan-preview", { ...previewOf(request), request_id: "other" });
  m.emit("gfp:plan-preview", { ...previewOf(request), project_id: "case-b" });
  expect(ws().textContent).not.toContain("プレビュー中");
  // 失敗は理由を示す（コマンドを当てられなかった）。
  m.emit("gfp:plan-preview", { project_id: "case-a", request_id: request.request_id, error: "対象が無い: wall \"W-S\"", preview: null });
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("対象が無い");
  // プレビューの後で Agent が文書を書き換えた（版が変わった）。古いプレビューは見せず、採用もさせない。
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  expect(ws().textContent).toContain("プレビュー中");
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v2" })});
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(button("採用する")).toBeUndefined();
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("図面文書が変わった");
  // 採用の依頼が版の違いで断られたとき（届く前に書き換わった）も、書かなかったと伝える。
  button("プレビュー")!.click();
  const again = m.latest("plan_preview")!;
  m.emit("gfp:plan-preview", previewOf(again, { base_version: "v2" }));
  button("採用する")!.click();
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_adopt")!.request_id, error: "文書の版が変わった", conflict: true });
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("書いていません");
});

test("履歴に画面のコマンドも Agent の編集も並び、取り消しとやり直しを頼める", () => {
  const history = { total: 3, head: 2, can_undo: true, can_redo: false, external_change: false, entries: [
    { id: "a", at_ms: 1_700_000_000_000, actor: "external", label: "履歴を取り始める前の文書", version: "v0" },
    { id: "b", at_ms: 1_700_000_100_000, actor: "agent", label: "plan_patch GFP/plan.gfp (1箇所)", version: "v0b" },
    { id: "c", at_ms: 1_700_000_200_000, actor: "gui", label: '階 1F の wall "W-S" を thickness=150 へ', version: "v1" },
  ] };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ history })});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const button = (text: string) => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === text)!;
  const card = () => ws().querySelector('[aria-label="履歴"]')!;
  // 新しい順に並ぶ。誰の変更かと見出しが出て、いまの版に印が付く。
  const rows = [...card().querySelectorAll("li")].map(li => li.textContent);
  expect(rows.length).toBe(3);
  expect(rows[0]).toContain("画面");
  expect(rows[0]).toContain('階 1F の wall "W-S" を thickness=150 へ');
  expect(rows[0]).toContain("いまの版");
  expect(rows[1]).toContain("Agent");
  expect(rows[2]).toContain("外部");
  expect(button("やり直す").disabled).toBe(true);
  button("取り消す").click();
  const undo = m.latest("plan_undo")!;
  expect(undo).toMatchObject({ project_id: "case-a", document: "GFP/plan.gfp", expected_version: "v1" });
  // 結果が届くまで、重ねて頼めない。新しい版の配り直しが先に届いても、結果が届くまでは同じ（古い版を前提に、続けて取り消させない）。
  expect(button("取り消す").disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v0b", history: { ...history, head: 1, can_redo: true } })});
  expect(button("取り消す").disabled).toBe(true);
  expect(button("やり直す").disabled).toBe(true);
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: undo.request_id, error: null });
  expect(button("取り消す").disabled).toBe(false);
  // 続けて取り消すときは、配り直された今の版を前提にする。
  button("取り消す").click();
  expect(m.latest("plan_undo")).toMatchObject({ expected_version: "v0b" });
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_undo")!.request_id, error: "文書の版が変わった", conflict: true });
  // 取り消しが版の違いで断られたときは、プレビューの話をしない。
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("取り消していません");
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).not.toContain("プレビュー");
  button("取り消す").click();
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_undo")!.request_id, error: null });
  expect(ws().textContent).toContain("取り消しました");
  expect([...card().querySelectorAll("li")][0].textContent).toContain("取り消し済み");
  expect([...card().querySelectorAll("li")][1].textContent).toContain("いまの版");
  button("やり直す").click();
  expect(m.latest("plan_redo")).toMatchObject({ document: "GFP/plan.gfp", expected_version: "v0b" });
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_redo")!.request_id, error: "やり直す版は無い" });
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("やり直す版は無い");
  // 履歴がまだ無い文書・履歴を読めない文書では、取り消しを出さない。
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ history: { total: 0, head: 0, can_undo: false, can_redo: false, external_change: true, entries: [] } })});
  expect(card().textContent).toContain("まだ履歴はありません");
  expect(button("取り消す").disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ history: null, history_error: "履歴が壊れている: 索引" })});
  expect(card().textContent).toContain("履歴を読めません");
  expect([...ws().querySelectorAll("button")].some(b => b.textContent === "取り消す")).toBe(false);
  // 下図・展開図など、図を直さない STEP には出さない。
  m.stepButton("展開図").click();
  expect(ws().querySelector('[aria-label="履歴"]')).toBeNull();
});

test("平面図の上で通り芯を選び、位置を入れてプレビューを頼める", () => {
  const grid = { ...geometry1F, grid: { x: [{ name: "X1", x: 1000, at_mm: 0, line: [[1000, 200], [1000, 4800]] }], y: [{ name: "Y2", y: 1000, at_mm: 3000, line: [[200, 1000], [5800, 1000]] }] } };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...withGeometry.documents[0], version: "v1", floors: [{ floor: "1F", geometry: grid }], report: roomsReport(12),
    sheets: withGeometry.documents[0].sheets.map(s => s.floor === "1F" ? { ...s, geometry: grid } : s) }], error: null }});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const overlay = ws().querySelector("svg.planpane-overlay")!;
  // 通り芯は cad-plan が返した線分のまま置く（描かれた破線の上だけが当たり）。部屋より上、壁より下。
  const line = overlay.querySelector('line[data-kind="grid_y"][data-name="Y2"]')!;
  expect(["x1", "y1", "x2", "y2"].map(a => line.getAttribute(a))).toEqual(["200", "1000", "5800", "1000"]);
  const order = [...overlay.children].map(c => c.getAttribute("data-kind"));
  expect(order.indexOf("grid_y")).toBeGreaterThan(order.lastIndexOf("room"));
  expect(order.lastIndexOf("grid_x")).toBeLessThan(order.indexOf("wall"));
  // 交点では X が上（当たり判定 hitTest が X を先に拾うのと同じ優先）。
  expect(order.indexOf("grid_x")).toBeGreaterThan(order.lastIndexOf("grid_y"));
  line.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(line.classList.contains("selected")).toBe(true);
  expect(ws().querySelector(".cad-selection h3")!.textContent).toBe("通り芯 Y2（Y 方向、位置 3,000 mm）");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("全階");
  const at = ws().querySelector<HTMLInputElement>('input[aria-label="通り芯の位置 (mm)"]')!;
  expect(at.value).toBe("3000");
  at.value = "3200"; at.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "プレビュー")!.click();
  expect(m.latest("plan_preview")).toMatchObject({ document: "GFP/plan.gfp", command: { op: "move_grid", axis: "y", name: "Y2", at: 3200 } });
});

test("応答が来ないとき、プレビューは取り直しを促し、書く依頼は履歴と図で確かめるよう伝える", async () => {
  const { m, ws, button, type } = startPreview();
  const timers: (() => void)[] = [];
  // 待ち時間の timer だけを手で進める（15 秒待たない）。
  const original = m.win.setTimeout.bind(m.win);
  (m.win as unknown as { setTimeout: unknown }).setTimeout = (fn: () => void, ms?: number) => (ms === 15_000 ? (timers.push(() => { fn(); (m.win as any).__gfpFlush?.(); }), 0) : original(fn, ms));
  type("150");
  button("プレビュー")!.click();
  expect(timers.length).toBe(1);
  timers.shift()!();
  const alert = () => ws().querySelector('.cad-edit-status[role="alert"]')!.textContent!;
  expect(alert()).toContain("プレビューの応答がありませんでした");
  expect(alert()).not.toContain("書けたか");
  // 採用の依頼に応答が来ないときは、書けたか分からないと伝える。
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  timers.length = 0;
  button("採用する")!.click();
  timers.shift()!();
  expect(alert()).toContain("書けたか");
  // 遅れて届いた応答でも、書けていたならそう伝える（単位 3d。足す作りかけを残して、同じものをもう一度書かせない）。
  // 別の依頼や別の案件の応答は使わない。
  m.emit("gfp:plan-edit", { project_id: "case-b", request_id: m.latest("plan_adopt")!.request_id, error: null });
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: "other", error: null });
  expect(ws().textContent).not.toContain("採用しました");
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_adopt")!.request_id, error: null });
  expect(ws().textContent).toContain("採用しました");
});
