import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLDetailsElement, type HTMLElement, type HTMLInputElement, type HTMLSelectElement, type HTMLTextAreaElement } from "happy-dom";
import { CAD_STEPS, appendMention, areaGap, cadDocumentSummary, cadMessage, cadQuickAction, elevationSketchPrompt, exportLabel, exportPrompt, importedSketchPath, isCadStep, nextSketchFilename, quantitiesHandoffPrompt, quantitiesPrompt, roomsWithoutElevation, sketchActionLabel, sketchFiles, sketchRetakePrompt, stepPrompt, tracePrompt, unfoldPrompt, unlinkedElevations, viewForStep } from "./workspace";
import type { PlanFloorReport, PlanView } from "./plan";
import type { OrbitScene } from "./orbit";
import type { FloorGeometry } from "./select";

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
  const viewButton = (label: string) => [...doc.querySelectorAll<HTMLButtonElement>('[aria-label="CADのビュー"] button')].find(b => b.textContent?.trim() === label)!;
  const dockButton = (label: string) => [...doc.querySelectorAll<HTMLButtonElement>('[aria-label="CADの補助パネル"] button')].find(b => b.querySelector("span")?.textContent?.trim() === label || b.textContent?.trim().startsWith(label))!;
  const stepButton = (label: string) => {
    const mapped = label === "手書き・下図" ? "下図・取込" : label;
    return viewButton(mapped) ?? dockButton(mapped);
  };
  const tabs = () => [...doc.querySelectorAll('.cad-workspace [role="tab"]')].map(t => t.textContent?.trim());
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

test("ビュー切替・補助パネルを移動しても下書き・実行中表示・図面タスクを保ち、閲覧だけでは送信しない", () => {
  const m = mount();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "壁厚を確認したい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:conversation-status", {project_id:"case-a",busy:true});
  m.choosePackage("cad");
  m.loadWorkflow();
  const workspace = m.doc.querySelector(".cad-workspace");
  expect(workspace).not.toBeNull();
  expect([...m.doc.querySelectorAll('[aria-label="CADのビュー"] button')].map(b => b.textContent?.trim())).toEqual(["平面", "立体", "展開図"]);
  expect(m.doc.querySelector('[aria-label="CADのビュー"] [aria-current="page"]')!.textContent?.trim()).toBe("平面");
  // 図面タスクは下端ドロワーの「タスク」タブから開け、入力欄を保持する
  m.stepButton("タスク").click();
  const tasks = m.doc.querySelector<HTMLElement>(".cad-workspace details.estimate-work-tasks");
  expect(tasks).not.toBeNull();
  expect(tasks!.querySelector('[name="task-title"]')).not.toBeNull();
  for (const label of ["平面", "立体", "展開図", "数量", "清書"]) m.stepButton(label).click();
  expect(m.doc.querySelector(".chat-input textarea")).toBe(composer);
  expect(composer.value).toBe("壁厚を確認したい");
  expect(m.doc.querySelector<HTMLButtonElement>(".chat-input button.chat-input-send")!.textContent?.trim()).toBe("今すぐ送信");
  expect(m.latest("screen_changed")).toMatchObject({screen:"cad",cad_step:"export"});
  expect(m.latest("submit")).toBeUndefined();
  expect(m.doc.querySelector('[aria-label="CADのビュー"]')!.textContent).not.toContain("完了");
});

test("ビュー切替に応じて図を分けて見せ、補助パネルを開いても中央の図面キャンバスを保つ", () => {
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  expect(m.doc.querySelector('[aria-label="CADのビュー"] [aria-current="page"]')!.textContent?.trim()).toBe("立体");
  m.emit("gfp:plan", {project_id:"case-a", view});
  expect(m.tabs()).toEqual(["3D"]);
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F", "2F"]);
  expect(m.doc.querySelector(".cad-workspace .planpane-img")).not.toBeNull();
  m.stepButton("展開図").click();
  expect(m.tabs()).toEqual(["和室 展開図"]);
  m.stepButton("平面").click();
  m.stepButton("数量").click();
  // 数量パネルを開いても中央の平面図キャンバスは常時表示されたまま
  expect(m.tabs()).toEqual(["1F", "2F"]);
  expect(m.doc.querySelector(".cad-workspace")!.textContent).toContain("数量");
  m.emit("gfp:plan", {project_id:"case-b", view:{documents:[{path:"GFP/other.gfp",mtime_ms:9,sheets:[{floor:"1F",path:"GFP/other-1F.svg",mtime_ms:9,svg}]}]}});
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F", "2F"]);
});

test("図の無い文書では、空キャンバスに最小起動カードを示し、相談文に対象を添えて入力欄へ入れる", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view:{documents:[{path:"GFP/plan.gfp",mtime_ms:1,sheets:[{floor:"1F",path:"GFP/plan-1F.svg",mtime_ms:1,svg}]}]}});
  expect(m.doc.querySelector(".cad-empty-stage")).not.toBeNull();
  expect(m.doc.querySelector(".cad-workspace")!.textContent).toContain("展開図がまだありません");
  const ask = [...m.doc.querySelectorAll<HTMLButtonElement>(".cad-topbar button")].find(b => b.textContent?.trim() === "チャットで頼む")!;
  ask.click();
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("[CADの閲覧対象]");
  expect(composer.value).toContain("案件ID: case-a");
  expect(composer.value).toContain("図面文書: GFP/plan.gfp");
  expect(composer.value).toContain("STEP: 展開図");
  expect(m.doc.querySelector(".cad-workspace [role=status]")!.textContent).toContain("入れました");
  expect(m.latest("submit")).toBeUndefined();
  composer.value = "別の相談";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  ask.click();
  expect(composer.value).toBe("別の相談");
  expect(m.doc.querySelector(".cad-workspace [role=status]")!.textContent).toContain("残しています");
});

test("相談文を入れた後にパネルを変えて送っても、閲覧対象の見出しは1つで元のSTEPのまま", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view});
  m.click("チャットで頼む");
  m.stepButton("清書").click();
  m.click("送信");
  const sent = m.latest("submit")!.text as string;
  expect(sent.match(/\[CADの閲覧対象\]/g)).toHaveLength(1);
  expect(sent).toContain("STEP: 展開図");
  expect(sent).not.toContain("STEP: 清書");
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
  const unlinked = { ...floor1F, elevations: [{ ...floor1F.elevations![0], room: null }] };
  expect(roomsWithoutElevation(unlinked)).toEqual(["LDK", "和室", "水回り", "バルコニー"]);
  expect(unlinkedElevations(floor1F)).toEqual([{ name: "手描き", reason: "room なし" }]);
  expect(unlinkedElevations(unlinked)).toEqual([{ name: "LDK", reason: "room なし" }]);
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

  expect(nextSketchFilename(["手書き/sketch-1F-001.jpg", "手書き/sketch-1F-002.jpg"], "手書き/sketch-1F-002.jpg", "1F"))
    .toBe("手書き/sketch-1F-003.jpg");
  expect(nextSketchFilename(["手書き/sketch-1F-001.jpg", "手書き/sketch-1F-002.jpg"], "手書き/sketch-1F-001.jpg", "1F"))
    .toBe("手書き/sketch-1F-003.jpg");
  expect(nextSketchFilename(["写真/実測メモ.jpg"], "写真/実測メモ.jpg", "1F"))
    .toBe("写真/実測メモ-002.jpg");
  expect(nextSketchFilename([], "", "2F")).toBe("sketch-2F-001.jpg");

  const initialSketch = sketchRetakePrompt("手書き/sketch-1F-001.jpg", "1F", false);
  expect(initialSketch).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(initialSketch).toContain('plan_render floor="1F"');
  expect(initialSketch).toContain("推測で埋めず");
  const diffSketch = sketchRetakePrompt("手書き/sketch-1F-002.jpg", "1F", true);
  expect(diffSketch).toContain("手書きで追記・修正された差分だけを plan_patch で反映");
  expect(diffSketch).toContain("変えていない壁や部屋はそのまま保ち");

  const elevSketch = elevationSketchPrompt("写真/LDK実測-002.jpg", "1F", "LDK");
  expect(elevSketch).toContain('source="写真/LDK実測-002.jpg"');
  expect(elevSketch).toContain('部屋 "LDK"（room="LDK"）');
  expect(elevSketch).toContain('plan_render floor="1F" view="elev"');
  expect(elevSketch).toContain("#null");
  expect(elevSketch).toContain("guess");
  expect(elevSketch).toContain("check=#true");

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
  m.stepButton("検証・面積").click();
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
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: { errors: [], warnings: [], floors: [{ ...floor1F, floor_area_m2: 49.68, rooms_area_m2: 49.68 + 7.1e-15 }] } }], error: null }});
  expect(ws.textContent).toContain("差 0.00 ㎡");
  expect(ws.textContent).not.toContain("Σ部屋が輪より大きい");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: { errors: [], warnings: [], floors: [{ ...floor1F, floor_area_m2: 49.0, rooms_area_m2: 49.68 }] } }], error: null }});
  expect(ws.textContent).toContain("差 0.68 ㎡（Σ部屋が輪より大きい）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: null, parse_error: "3 行目: 閉じていない" }], error: null }});
  expect(m.doc.querySelector(".cad-workspace [role=alert]")!.textContent).toContain("3 行目: 閉じていない");
});

test("下図STEPは資料のPDFと頁を選んで下図にする相談文を作る", () => {
  const m = mount({last_screen:"cad", cad_step:"underlay", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  m.emit("gfp:sources", sourcesEvent);
  m.stepButton("下図・取込").click();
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

  const ctx = ws.querySelector('[aria-label="図面文書の状況"]')!;
  expect(ctx).not.toBeNull();
  expect(ctx.textContent).toContain("1階");
  expect(ctx.textContent).toContain("4室");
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

  m.choosePackage("cad");
  const ws = m.doc.querySelector(".cad-workspace")!;
  // 空の図面キャンバスに最小の起動カードが浮かび、長文ウィザードを出さない
  expect(ws.querySelector(".cad-empty-stage")).not.toBeNull();
  expect(ws.querySelector(".cad-empty-card")).not.toBeNull();
  expect(ws.querySelector(".cad-empty-card")!.textContent).toContain("手書き/sketch-1F-001.jpg");

  // 起動カードから下図・取込ドロワーを開ける
  m.click("写真・PDFを取り込む");
  const cardLabels = [...ws.querySelectorAll(".cad-workspace-card")].map(c => c.getAttribute("aria-label"));
  expect(cardLabels.slice(0, 2)).toEqual(["手書き図面・撮り直し", "下図"]);
  const underlayDetails = ws.querySelector<HTMLDetailsElement>('details[aria-label="下図"]')!;
  expect(underlayDetails).not.toBeNull();
  expect(underlayDetails.open).toBe(false);
  expect(ws.querySelector('[aria-label="手書き状態の同期状況"]')!.textContent).toContain("未反映");

  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("手書き図面からCADを起こす（チャットで頼む）");
  expect(composer.value).toContain('手書き図面の資料 "手書き/sketch-1F-001.jpg"');
  expect(composer.value).toContain("plan_write または plan_patch で起こして");

  // 反映済みにする操作が KDL 更新 IPC (sketch_state_update) を送る
  m.click("反映済みにする");
  expect(m.latest("sketch_state_update")).toMatchObject({
    project_id: "case-a",
    floor: "1F",
    action: "mark_applied",
    path: "手書き/sketch-1F-001.jpg",
  });

  m.click("平面で確認・直接編集する");
  expect(m.doc.querySelector('[aria-label="CADのビュー"] [aria-current="page"]')!.textContent?.trim()).toBe("平面");
});

test("手書き図面の自動連番取り込み・原図プレビュー・基準グリッド（910/1000mm）選択が動く", async () => {
  expect(importedSketchPath([], "", "1F", "IMG_4821.PNG")).toBe("sketch-1F-001.png");
  expect(importedSketchPath([], "", "1F", "IMG_4821.HEIC")).toBe("sketch-1F-001.jpg");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "IMG_4822.heif")).toBe("手書き/sketch-1F-002.jpg");
  expect(nextSketchFilename(["手書き/IMG_0001.HEIC"], "手書き/IMG_0001.HEIC", "1F")).toBe("手書き/IMG_0002.jpg");
  expect(importedSketchPath(["手書き/IMG_0001.HEIC", "手書き/img_0002.jpg"], "手書き/IMG_0001.HEIC", "1F", "IMG_4823.HEIC")).toBe("手書き/IMG_0003.jpg");
  expect(importedSketchPath([], "", "1F", "scan.TIFF")).toBe("sketch-1F-001.tiff");
  expect(importedSketchPath([], "", "1F", "memo.BMP")).toBe("sketch-1F-001.bmp");
  expect(importedSketchPath([], "", "1F", "A-01.dxf")).toBe("sketch-1F-001.dxf");
  expect(importedSketchPath([], "", "1F", "README")).toBe("sketch-1F-001");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "retake.png")).toBe("手書き/sketch-1F-002.png");
  expect(importedSketchPath(["手書き/sketch-1F-001.jpg"], "手書き/sketch-1F-001.jpg", "1F", "scan.PDF")).toBe("手書き/sketch-1F-002.pdf");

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
  m.stepButton("下図・取込").click();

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

  const gridSelect = ws.querySelector<HTMLSelectElement>('select[aria-label="基準グリッド"]')!;
  expect(gridSelect).not.toBeNull();
  gridSelect.value = "910";
  gridSelect.dispatchEvent(new m.win.Event("change", { bubbles: true }));
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  m.click("手書き図面からCADを起こす（チャットで頼む）");
  expect(composer.value).toContain("910 mm（尺モジュール）");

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
  expect(ws.textContent).toContain("案件フォルダへ 手書き/sketch-1F-002.png として保存し、最新の手書き状態へ記録しました。");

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
  m.stepButton("下図・取込").click();
  const wsB = m.doc.querySelector(".cad-workspace")!;
  expect(wsB.textContent).not.toContain("案件フォルダへ 手書き/sketch-1F-002.png として保存し");
  expect(wsB.querySelector<HTMLInputElement>('input[aria-label="手書き図面の階"]')!.value).toBe("");
});

test("展開図STEPは要確認を見せ、展開図の無い部屋を起こす相談文を作る", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  m.emit("gfp:sources", sourcesEvent);
  m.stepButton("検証・面積").click();
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.querySelector('[aria-label="LDK の要確認"]')!.textContent).toContain("左から 1 つ目の (890)");
  expect(ws.textContent).toContain("天井高 2,400 mm");
  m.click("展開図を起こす: 和室");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain('plan_unfold floor="1F" room="和室"');
  expect(composer.value).toContain("STEP: 展開図");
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
  const handoffBtn = () => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "数量を積算へ引き継ぐ（チャットで頼む）")!;
  expect(handoffBtn().disabled).toBe(true);
  m.click("数量を出す: LDK");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("plan_quantities");
  expect(composer.value).toContain('"LDK"');
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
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
  m.click("積算の数量拾いSTEPを開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "estimate-v2", estimate_step: "quantities" });
  m.choosePackage("cad");
  m.stepButton("清書").click();
  expect(ws().querySelector('[aria-label="書き出した清書物"]')!.textContent).toContain("GFP/plan.pdf");
  expect(ws().querySelector('[aria-label="書き出した清書物"]')!.textContent).toContain("清書 PDF（A3）");
  m.click("DXF（AutoCAD / Jw_cad）を書き出す");
  expect(composer.value).toContain('plan_export format="dxf"');
  expect(m.latest("submit")).toBeUndefined();
  m.click("成果品・納品を開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "delivery" });
});

test("下図の階と資料の選択は、gfp:plan の再配信や資料の更新で表示と相談文がずれない", () => {
  const twoFloors: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [], warnings: [],
    floors: [floor1F, { ...floor1F, name: "2F", underlay: null, sketch_lines: 0, elevations: [] }] } }], error: null };
  const m = mount({last_screen:"cad", cad_step:"underlay", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: twoFloors});
  m.emit("gfp:sources", sourcesEvent);
  m.stepButton("下図・取込").click();
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const floorSelect = () => ws().querySelector<HTMLSelectElement>('select[aria-label="下図を敷く階"]')!;
  floorSelect().value = "2F"; floorSelect().dispatchEvent(new m.win.Event("change", {bubbles:true}));
  const pdf = ws().querySelector<HTMLSelectElement>('select[aria-label="下図にする資料"]')!;
  pdf.value = "意匠/平面.pdf"; pdf.dispatchEvent(new m.win.Event("change", {bubbles:true}));
  m.emit("gfp:plan", {project_id:"case-a", view: structuredClone(twoFloors)});
  expect(floorSelect().value).toBe("2F");
  m.click("下図にする（チャットで頼む）");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain('floor="2F"');
  composer.value = ""; composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.emit("gfp:sources", { ...sourcesEvent, snapshot: { ...sourcesEvent.snapshot, files: [] } });
  expect(pdf.value).toBe("");
  const button = [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "下図にする（チャットで頼む）")!;
  expect(button.disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...view.documents[0], report: null, parse_error: "3 行目: 閉じていない" }], error: null }});
  expect(ws().textContent).toContain("plan_patch");
  expect(ws().querySelector('[aria-label="下図"]')!.textContent).not.toContain("plan_write");
  expect(floorSelect().disabled).toBe(true);
});

test("展開図STEPは部屋との紐付けを示し、紐付かない展開図を別枠にする", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  m.stepButton("検証・面積").click();
  const ws = m.doc.querySelector(".cad-workspace")!;
  expect(ws.textContent).toContain("部屋: LDK");
  expect(ws.querySelector('[aria-label="平面と紐付かない展開図"]')!.textContent).toContain("手描き（room なし）");
  const buttons = [...ws.querySelectorAll("button")].map(b => b.textContent);
  expect(buttons).toContain("展開図を起こす: 和室");
  expect(buttons).not.toContain("展開図を起こす: LDK");
  expect(buttons).not.toContain("展開図を起こす: 手描き");
  const renamed: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [], warnings: [],
    floors: [{ ...floor1F, elevations: [{ ...floor1F.elevations![0], room: "旧LDK" }] }] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: renamed});
  expect(ws.textContent).toContain("部屋: 旧LDK（平面に無い部屋）");
  expect(ws.querySelector('[aria-label="平面と紐付かない展開図"]')!.textContent).toContain("LDK（平面に無い部屋）");
  expect([...ws.querySelectorAll("button")].map(b => b.textContent)).toContain("展開図を起こす: LDK");
});

test("数量STEPは finish / keep の記入状況と記入の要確認を見せ、検証の違反があるときは空を完了と読まない", () => {
  const m = mount({last_screen:"cad", cad_step:"quantities", companion_open:true, companion_side:"right"});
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
  const invalid: PlanView = { documents: [{ ...reported.documents[0], report: { errors: [{ message: "wall \"W9\" の点 \"P9\" が無い" }], warnings: [],
    floors: [{ ...floor1F, elevations: [{ ...floor1F.elevations![0], quantity_scope: { finishes: [], openings: [], to_confirm: [] } }] }] } }], error: null };
  m.emit("gfp:plan", {project_id:"case-a", view: invalid});
  expect(ws().textContent).toContain("検証の違反があるため記入状況は出ません");
  expect(ws().querySelector('[aria-label="LDK の記入状況"]')).toBeNull();
  expect(ws().textContent).not.toContain("未記入");
  expect(ws().textContent).not.toContain("記入の要確認 0 件");
  m.emit("gfp:plan", {project_id:"case-a", view: reported});
  expect(ws().querySelector('[aria-label="LDK の記入状況"]')).toBeNull();
  expect(ws().textContent).not.toContain("未記入");
});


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
  expect(composer.value).not.toContain("y=0 を");
  expect(composer.value).toContain("共有する壁も一緒に動く");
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
  overlay().querySelector('[data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 120 mm");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("GFP/plan.gfp");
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
  expect(ask().disabled).toBe(true);
  const th = () => ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  th().value = ""; th().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(ask().disabled).toBe(true);
  th().value = "150"; th().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(ask().disabled).toBe(false);
  ask().click();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  expect(th().value).toBe("150");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("thickness=150");
  expect(composer.value).not.toContain("thickness=0");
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
  x().value = "1100.50"; x().dispatchEvent(new m.win.Event("input", {bubbles:true}));
  expect(x().value).toBe("1100.50");
  const ask = [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!;
  expect(ask.disabled).toBe(false);
  ask.click();
  expect(m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!.value).toContain("x=1100.5 ");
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
  m.stepButton("立体").click();
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 120 mm）");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("選択 · 1F · GFP/plan.gfp");
  m.stepButton("平面").click();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  expect(ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.classList.contains("selected")).toBe(true);
  m.stepButton("展開図").click();
  expect(ws().querySelector(".cad-selection")).toBeNull();
  m.stepButton("平面").click();
  expect(ws().querySelector(".cad-selection")).toBeNull();
  expect(ws().querySelector("svg.planpane-overlay .selected")).toBeNull();
  select();
  expect(ws().querySelector(".cad-selection")).not.toBeNull();
  m.emit("gfp:echoes-sessions", {active_project_id:"case-b", projects:[{id:"case-a",name:"案件A",last_active_ms:1},{id:"case-b",name:"案件B",last_active_ms:2}]});
  m.emit("gfp:pane-state", {project_id:"case-b", pane:{last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"}});
  m.emit("gfp:plan", {project_id:"case-b", view: structuredClone(withGeometry)});
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay [data-kind]")).not.toBeNull();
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
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  expect(ws().querySelector(".cad-selection h3")!.textContent).toBe("点 A");
  expect(ws().querySelector(".cad-selection input")).toBeNull();
  expect(ask()).toBeUndefined();
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
  expect(ws().textContent).toContain("図面文書より古い");
  const moved = { ...geometry1F, points: geometry1F.points.map(p => p.name === "A" ? { ...p, doc_x: 1100.5 } : p) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: moved })});
  expect(ws().textContent).not.toContain("図面文書より古い");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("点 A（x 1,100.5 / y 0 mm）");
  expect(x().value).toBe("1100.5");
  expect(ask().disabled).toBe(true);
  pick("wall", "W-S");
  const th = () => ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!;
  expect(th().value).toBe("120");
  const thick = { ...geometry1F, walls: geometry1F.walls.map(w => w.name === "W-S" ? { ...w, thickness_mm: 150 } : w) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: thick })});
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("厚さ 150 mm");
  expect(th().value).toBe("150");
  expect(ask().disabled).toBe(true);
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
  m.stepButton("立体").click();
  expect(ws().textContent).not.toContain("図面文書より古い");
  m.stepButton("展開図").click();
  expect(ws().textContent).not.toContain("図面文書より古い");
});

test("文書より古い立体では形が古いと示し、立体の描き直しをチャットで頼める", () => {
  const stale3d: PlanView = { documents: [{ ...view.documents[0], sheets: view.documents[0].sheets.map(s => s.floor === "3D" ? { ...s, stale: true } : s) }], error: null };
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: stale3d});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(ws().querySelector(".planpane-stale")!.textContent).toContain("この立体は図面文書より古い形です");
  expect(ws().querySelector(".planpane-stale")!.textContent).not.toContain("選べません");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("描き直しをチャットで頼む");
  expect(composer.value).toContain('plan_render view="axo"');
  expect(composer.value).toContain("GFP/plan.gfp");
  expect(composer.value).not.toContain('階 "3D"');
});


test("選んだ部材をチャットに入れられ、入力中の文章があれば置き換えずに足す", () => {
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:false, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const pick = (kind: string, name: string) => ws().querySelector(`svg.planpane-overlay [data-kind="${kind}"][data-name="${name}"]`)!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const wall = '[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）';
  pick("wall", "W-S");
  expect([...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この修正をチャットで頼む")!.disabled).toBe(true);
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe(`${cadMessage(wall, "case-a", "GFP/plan.gfp", "plan")}\n`);
  expect(composer.value).not.toContain("plan_patch");
  expect(ws().querySelector('[role="status"]')!.textContent).toContain("選んだ部材をチャットの入力欄に入れました");
  pick("point", "C");
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe(`${cadMessage(wall, "case-a", "GFP/plan.gfp", "plan")}\n[選んだ部材] GFP/plan.gfp · 階 1F · point "C"（今 x=4000 y=3000）\n`);
  expect(composer.value.match(/\[CADの閲覧対象\]/g)!.length).toBe(1);
  composer.value = "この部屋を広げたい";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  pick("room", "居間");
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe('この部屋を広げたい\n[選んだ部材] GFP/plan.gfp · 階 1F · room "居間"（ldk）\n');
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
  const renamed = { ...geometry1F, walls: geometry1F.walls.map(w => ({ ...w, name: "W-South" })) };
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: renamed })});
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（図面文書に見つからない）");
  expect([...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === "この部材をチャットに入れる")!.disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: withSheet1F({ geometry: undefined, stale: true })});
  expect(ws().querySelector(".cad-selection h3")!.textContent).toBe("壁 W-S");
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("今の値は出せません");
  composer.value = "";
  composer.dispatchEvent(new m.win.Event("input", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value).toContain('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"\n');
  expect(composer.value).not.toContain("thickness");
});

test("当たり判定の層は平面ビューだけに出る", () => {
  const m = mount({last_screen:"cad", cad_step:"elevation", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: withGeometry});
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay")).toBeNull();
  m.stepButton("平面").click();
  expect(m.doc.querySelector(".cad-workspace svg.planpane-overlay")).not.toBeNull();
});


const orbit: OrbitScene = {
  version: 1, units: "mm", building: "架空の家", top: "1F", from: "se",
  floors: [{ name: "1F", level: 0, height: 2400 }],
  meshes: [{ kind: "floor", floor: "1F", name: "居間", color: [226, 212, 182], vertices: [[0, 0, 2], [4000, 0, 2], [4000, 3000, 2]] }],
  openings: [],
};

test("立体の STEP は、3D の図を描いていなくても文書の立体を見せる", () => {
  const noSvg: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg }], orbit }], error: null };
  expect(viewForStep(noSvg, "axo").documents[0].sheets).toEqual([{ floor: "3D", path: "GFP/plan-3D.svg", mtime_ms: 5, svg: "" }]);
  expect(viewForStep(noSvg, "plan").documents[0].sheets.map(s => s.floor)).toEqual(["1F"]);
  expect(viewForStep(noSvg, "elevation").documents[0].sheets).toEqual([]);
  expect(viewForStep({ documents: [{ ...view.documents[0], orbit }], error: null }, "axo").documents[0].sheets.map(s => s.path)).toEqual(["GFP/plan-3D.svg"]);
  const bones: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [], orbit: { ...orbit, meshes: [] } }], error: null };
  expect(viewForStep(bones, "axo").documents[0].sheets).toEqual([]);
  const far: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [], orbit: { ...orbit, meshes: [{ ...orbit.meshes[0], vertices: [[0, 0, 0], [1, 0, 0], [0, 2e7, 0]] }] } }], error: null };
  expect(viewForStep(far, "axo").documents[0].sheets).toEqual([]);
  expect(viewForStep({ documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [] }], error: "x" }, "axo")).toEqual({ documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [] }], error: "x" });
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
  expect(ws().querySelector(".planpane-stale")).toBeNull();
  expect(ws().querySelector(".plan-orbit")!.textContent).toContain("この静止画は図面文書より古い形です");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  m.click("描き直しをチャットで頼む");
  expect(composer.value).toContain('plan_render view="axo"');
  const far = { ...orbit, meshes: [{ ...orbit.meshes[0], vertices: [[0, 0, 0], [1, 0, 0], [0, 2e7, 0]] }] };
  m.emit("gfp:plan", {project_id:"case-a", view: stale3d({ orbit: far })});
  expect(ws().querySelector(".planpane-stale")!.textContent).toContain("この立体は図面文書より古い形です");
  expect(ws().querySelector(".plan-orbit")!.textContent).not.toContain("この静止画は図面文書より古い形です");
});

test("Agent が後から写しを取っても、見ている図は写しへ移らない", () => {
  const mine = { path: "GFP/plan.gfp", mtime_ms: 5, sheets: [{ floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg, geometry: geometry1F }], orbit };
  const copy = { path: "GFP/plan-before-x.gfp", mtime_ms: 9, sheets: [{ floor: "1F", path: "GFP/plan-before-x-1F.svg", mtime_ms: 9, svg, geometry: geometry1F }], orbit };
  const m = mount({last_screen:"cad", cad_step:"axo", companion_open:true, companion_side:"right"});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const active = () => ws().querySelector('[role="tab"][aria-selected="true"]')?.textContent?.trim();
  const heading = () => ws().querySelector(".planpane-title code")?.textContent;
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  expect(m.tabs()).toEqual(["3D"]);
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  expect(m.tabs()).toEqual(["3D（plan-before-x）", "3D（plan）"]);
  expect(active()).toBe("3D（plan）");
  expect(heading()).toBe("GFP/plan.gfp");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  m.stepButton("平面").click();
  expect(m.tabs()).toEqual(["1F"]);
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
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before-x")) as HTMLButtonElement).click();
  expect(active()).toBe("1F（plan-before-x）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [mine], error: null }});
  expect(active()).toBe("1F");
  expect(heading()).toBe("GFP/plan.gfp");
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
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, mine], error: null }});
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before-x")) as HTMLButtonElement).click();
  m.stepButton("立体").click();
  expect(active()).toBe("3D（plan-before-x）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, { ...mine, mtime_ms: 12 }], error: null }});
  expect(active()).toBe("3D（plan）");
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [copy, { ...mine, mtime_ms: 12 }], error: null }});
  expect(active()).toBe("3D（plan）");
  m.stepButton("平面").click();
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
  const thick = { ...geometry1F, walls: geometry1F.walls.map(w => ({ ...w, thickness_mm: 150 })) };
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...withSheet1F({ geometry: undefined, stale: true }).documents[0], floors: values(thick) }], error: null }});
  expect(ws().querySelector("svg.planpane-overlay")).toBeNull();
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 150 mm）");
  expect(ws().querySelector<HTMLInputElement>('input[aria-label="厚さ (mm)"]')!.value).toBe("150");
  expect(ws().querySelector(".cad-selection")!.textContent).not.toContain("今の値は出せません");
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
  expect(add(`${standalone}\n`)).toBe(`${standalone}\n`);
  expect(add(`この壁を確認したい\n${line(false)}\n続き`)).toBe(`この壁を確認したい\n${line(false)}\n続き`);
  expect(add("この壁を確認したい", "GFP/plan-before.gfp")).toBe(`この壁を確認したい\n${line(true)}\n`);
  expect(add(`${standalone}\n`, "GFP/plan-before.gfp")).toBe(`${standalone}\n${line(true)}\n`);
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
  ([...ws().querySelectorAll('[role="tab"]')].find(t => t.textContent?.includes("plan-before")) as HTMLButtonElement).click();
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value).toBe('この壁は残したい\n[選んだ部材] GFP/plan-before.gfp（閲覧対象とは別の図面文書） · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）\n');
  m.click("この部材をチャットに入れる");
  expect(composer.value.match(/\[選んだ部材\]/g)!.length).toBe(1);
  expect(ws().querySelector('[role="status"]')!.textContent).toContain("すでに入力欄にあります");
  ([...ws().querySelectorAll('[role="tab"]')].find(t => !t.textContent?.includes("plan-before")) as HTMLButtonElement).click();
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  m.click("この部材をチャットに入れる");
  expect(composer.value.endsWith('[選んだ部材] GFP/plan.gfp · 階 1F · wall "W-S"（今 thickness=120 kind=exterior、A → B）\n')).toBe(true);
  expect(composer.value.match(/\[選んだ部材\]/g)!.length).toBe(2);
});


const drawnNow = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><text>文書から描いた図</text></svg>";
const shownSvg = (root: { querySelector(selector: string): unknown }) => Buffer.from((root.querySelector(".planpane-img") as { getAttribute(name: string): string }).getAttribute("src").split(",")[1], "base64").toString("utf8");

test("平面の図: Agent の図が今の文書と合えばその図、合わなければ文書から描いた図（純関数）", () => {
  const saved = (floor: string, extra: object = {}) => ({ floor, path: `GFP/plan-${floor}.svg`, mtime_ms: 2, svg, ...extra });
  const doc = { path: "GFP/plan.gfp", mtime_ms: 9, sheets: [saved("1F", { geometry: geometry1F }), saved("2F", { stale: true }), saved("3D"), saved("9F", { stale: true })],
    floors: [{ floor: "1F", geometry: geometry1F }, { floor: "2F", geometry: geometry1F, svg: drawnNow }, { floor: "R", geometry: geometry1F, svg: drawnNow }] };
  const sheets = (step: Parameters<typeof viewForStep>[1]) => viewForStep({ documents: [doc], error: null }, step).documents[0].sheets;
  expect(sheets("plan")).toEqual([
    saved("1F", { geometry: geometry1F }),
    { floor: "2F", path: "GFP/plan-2F.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    { floor: "R", path: "GFP/plan-R.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    saved("9F", { stale: true }),
  ]);
  expect(sheets("underlay")).toEqual([
    saved("1F", { geometry: geometry1F }),
    saved("2F", { stale: true }),
    { floor: "R", path: "GFP/plan-R.svg", mtime_ms: 9, svg: drawnNow, geometry: geometry1F, derived: true },
    saved("9F", { stale: true }),
  ]);
  expect(sheets("axo").map(s => s.floor)).toEqual(["3D"]);
  expect(sheets("elevation")).toEqual([]);
  expect(viewForStep({ documents: [{ ...doc, floors: undefined }], error: null }, "plan").documents[0].sheets.map(s => s.floor)).toEqual(["1F", "2F", "9F"]);
});

test("Agent の図が古くても、平面は文書から描いた図の上で選べる（古い図の注意は出ない）", () => {
  const view = (floors: object[] | undefined): PlanView => ({ documents: [{ ...withSheet1F({ geometry: undefined, stale: true }).documents[0], floors } as PlanView["documents"][0]], error: null });
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: view([{ floor: "1F", geometry: geometry1F, svg: drawnNow }])});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  expect(shownSvg(ws())).toContain("文書から描いた図");
  expect(ws().textContent).not.toContain("図面文書より古い");
  expect(ws().querySelector(".planpane-bar")!.textContent).toContain("図面文書から描いた図");
  ws().querySelector('svg.planpane-overlay [data-kind="wall"][data-name="W-S"]')!.dispatchEvent(new m.win.MouseEvent("click", {bubbles:true}));
  expect(ws().querySelector(".cad-selection")!.textContent).toContain("壁 W-S（A → B、exterior、厚さ 120 mm）");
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


const roomsReport = (area: number, errors: string[] = []) => ({ errors: errors.map(message => ({ message })), warnings: [], floors: [{ name: "1F", floor_area_m2: 12, rooms_area_m2: area,
  rooms: [{ name: "居間", use: "ldk", area_m2: area, floor_area: true }], spans_x: [], spans_y: [], underlay: null, sketch_lines: 0 }] });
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
  expect(button("プレビュー")!.disabled).toBe(true);
  type("150");
  button("プレビュー")!.click();
  const request = m.latest("plan_preview")!;
  expect(request).toMatchObject({ project_id: "case-a", document: "GFP/plan.gfp", command: { op: "set_wall", floor: "1F", name: "W-S", thickness: 150, kind: null } });
  expect(typeof request.request_id).toBe("string");
  expect(button("採用する")).toBeUndefined();
  expect(shownSvg(ws())).toContain("案件SVGの目印");
  m.emit("gfp:plan-preview", previewOf(request));
  expect(ws().textContent).toContain("プレビュー中");
  expect(shownSvg(ws())).toContain("プレビューの図");
  expect(ws().querySelector(".planpane-bar")!.textContent).toContain("プレビューの形");
  expect(ws().querySelector(".planpane-bar")!.textContent).not.toContain("図面文書から描いた図");
  m.stepButton("検証・面積").click();
  expect(ws().querySelector('[aria-label="1F の部屋"]')!.textContent).toContain("11.80");
  const block = ws().querySelector('[aria-label="プレビュー"]')!;
  expect(block.textContent).toContain('階 1F の wall "W-S" を thickness=150 へ');
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("居間");
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("12.00");
  expect(ws().querySelector('[aria-label="面積の変化"]')!.textContent).toContain("11.80");
  expect(ws().querySelector(".cad-selection h3")!.textContent).toContain("厚さ 120 mm");
  expect(th().value).toBe("150");
  expect(m.latest("plan_adopt")).toBeUndefined();
  button("採用する")!.click();
  const adopt = m.latest("plan_adopt")!;
  expect(adopt).toMatchObject({ project_id: "case-a", document: "GFP/plan.gfp", base_version: "v1", command: { op: "set_wall", floor: "1F", name: "W-S", thickness: 150, kind: null } });
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v2", floors: [{ floor: "1F", geometry: thickWall, svg: drawnNow }], report: roomsReport(11.8),
    sheets: withSheet1F({ geometry: undefined, stale: true }).documents[0].sheets })});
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
  type("150");
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  expect(ws().textContent).toContain("プレビュー中");
  type("160");
  expect(ws().textContent).not.toContain("プレビュー中");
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
  m.emit("gfp:plan-preview", { ...previewOf(request), request_id: "other" });
  m.emit("gfp:plan-preview", { ...previewOf(request), project_id: "case-b" });
  expect(ws().textContent).not.toContain("プレビュー中");
  m.emit("gfp:plan-preview", { project_id: "case-a", request_id: request.request_id, error: "対象が無い: wall \"W-S\"", preview: null });
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("対象が無い");
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  expect(ws().textContent).toContain("プレビュー中");
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v2" })});
  expect(ws().textContent).not.toContain("プレビュー中");
  expect(button("採用する")).toBeUndefined();
  expect(ws().querySelector('.cad-edit-status[role="alert"]')!.textContent).toContain("図面文書が変わった");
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
  m.stepButton("履歴").click();
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const button = (text: string) => [...ws().querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === text)!;
  const card = () => ws().querySelector('[aria-label="履歴"]')!;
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
  expect(button("取り消す").disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ version: "v0b", history: { ...history, head: 1, can_redo: true } })});
  expect(button("取り消す").disabled).toBe(true);
  expect(button("やり直す").disabled).toBe(true);
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: undo.request_id, error: null });
  expect(button("取り消す").disabled).toBe(false);
  button("取り消す").click();
  expect(m.latest("plan_undo")).toMatchObject({ expected_version: "v0b" });
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_undo")!.request_id, error: "文書の版が変わった", conflict: true });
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
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ history: { total: 0, head: 0, can_undo: false, can_redo: false, external_change: true, entries: [] } })});
  expect(card().textContent).toContain("まだ履歴はありません");
  expect(button("取り消す").disabled).toBe(true);
  m.emit("gfp:plan", {project_id:"case-a", view: editable({ history: null, history_error: "履歴が壊れている: 索引" })});
  expect(card().textContent).toContain("履歴を読めません");
  expect([...ws().querySelectorAll("button")].some(b => b.textContent === "取り消す")).toBe(false);
  m.stepButton("履歴").click();
  expect(ws().querySelector('[aria-label="履歴"]')).toBeNull();
});

test("平面図の上で通り芯を選び、位置を入れてプレビューを頼める", () => {
  const grid = { ...geometry1F, grid: { x: [{ name: "X1", x: 1000, at_mm: 0, line: [[1000, 200], [1000, 4800]] }], y: [{ name: "Y2", y: 1000, at_mm: 3000, line: [[200, 1000], [5800, 1000]] }] } };
  const m = mount({last_screen:"cad", cad_step:"plan", companion_open:true, companion_side:"right"});
  m.emit("gfp:plan", {project_id:"case-a", view: { documents: [{ ...withGeometry.documents[0], version: "v1", floors: [{ floor: "1F", geometry: grid }], report: roomsReport(12),
    sheets: withGeometry.documents[0].sheets.map(s => s.floor === "1F" ? { ...s, geometry: grid } : s) }], error: null }});
  const ws = () => m.doc.querySelector(".cad-workspace")!;
  const overlay = ws().querySelector("svg.planpane-overlay")!;
  const line = overlay.querySelector('line[data-kind="grid_y"][data-name="Y2"]')!;
  expect(["x1", "y1", "x2", "y2"].map(a => line.getAttribute(a))).toEqual(["200", "1000", "5800", "1000"]);
  const order = [...overlay.children].map(c => c.getAttribute("data-kind"));
  expect(order.indexOf("grid_y")).toBeGreaterThan(order.lastIndexOf("room"));
  expect(order.lastIndexOf("grid_x")).toBeLessThan(order.indexOf("wall"));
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
  const original = m.win.setTimeout.bind(m.win);
  (m.win as unknown as { setTimeout: unknown }).setTimeout = (fn: () => void, ms?: number) => (ms === 15_000 ? (timers.push(() => { fn(); (m.win as any).__gfpFlush?.(); }), 0) : original(fn, ms));
  type("150");
  button("プレビュー")!.click();
  expect(timers.length).toBe(1);
  timers.shift()!();
  const alert = () => ws().querySelector('.cad-edit-status[role="alert"]')!.textContent!;
  expect(alert()).toContain("プレビューの応答がありませんでした");
  expect(alert()).not.toContain("書けたか");
  button("プレビュー")!.click();
  m.emit("gfp:plan-preview", previewOf(m.latest("plan_preview")!));
  timers.length = 0;
  button("採用する")!.click();
  timers.shift()!();
  expect(alert()).toContain("書けたか");
  m.emit("gfp:plan-edit", { project_id: "case-b", request_id: m.latest("plan_adopt")!.request_id, error: null });
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: "other", error: null });
  expect(ws().textContent).not.toContain("採用しました");
  m.emit("gfp:plan-edit", { project_id: "case-a", request_id: m.latest("plan_adopt")!.request_id, error: null });
  expect(ws().textContent).toContain("採用しました");
});
