import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLSelectElement, type HTMLTextAreaElement } from "happy-dom";
import { deliveryExportPrompt, deliveryMessage, estimateCsvPrompt, formatSize, resolveDeliverySessionId } from "./delivery";
import type { SessionFacts } from "../apps/estimate/phases";

const sessions: SessionFacts[] = [
  { id: "older", project_name: "採用案", revision: 3, item_count: 2, pending_confirmations: 1, document_count: 1, snapshot_id: "snap-1", updated_at: "2026-11-20T00:00:00Z" },
  { id: "newer", project_name: "比較案", revision: 5, item_count: 4, pending_confirmations: 0, document_count: 2, snapshot_id: "snap-1", updated_at: "2026-11-21T00:00:00Z" },
];

test("相談文に成果品・納品の閲覧対象を添え、既に見出しがある文は二重包装しない", () => {
  const msg = deliveryMessage("清書とCSVを確認したい", "case-a", { documentPath: "GFP/plan.gfp", sessionId: "older" });
  expect(msg.startsWith("[成果品・納品の閲覧対象]\n")).toBe(true);
  expect(msg).toContain("案件ID: case-a");
  expect(msg).toContain("図面文書: GFP/plan.gfp");
  expect(msg).toContain("積算案ID: older");
  expect(msg).toContain("検収済み・承認済みを意味しません");
  expect(msg.endsWith("清書とCSVを確認したい")).toBe(true);
  // 既に他画面または自画面の見出しがある文は包み直さない
  expect(deliveryMessage(msg, "case-a")).toBe(msg);
  const cadDraft = "[CADの閲覧対象]\n案件ID: case-a\n図面文書: GFP/plan.gfp\nSTEP: 清書\n\nPDFを出して";
  expect(deliveryMessage(cadDraft, "case-a")).toBe(cadDraft);
});

test("図面文書ごとの清書依頼文と積算案のCSV出力依頼文を作る", () => {
  const dxf = deliveryExportPrompt("GFP/plan.gfp", "dxf");
  expect(dxf).toContain('図面文書 "GFP/plan.gfp"');
  expect(dxf).toContain('plan_export format="dxf"');
  const csv = estimateCsvPrompt(sessions[0]);
  expect(csv).toContain("採用案");
  expect(csv).toContain("積算案ID: older");
  expect(csv).toContain("保存版: 3");
  expect(csv).toContain("CSV");
  expect(formatSize(0)).toBe("1 KB");
  expect(formatSize(60_000)).toBe("59 KB");
});

test("出力対象の積算案IDは明示選択が有効なら維持し、無ければ先頭案へ倒す", () => {
  expect(resolveDeliverySessionId(sessions, "newer")).toBe("newer");
  expect(resolveDeliverySessionId(sessions, "missing")).toBe("older");
  expect(resolveDeliverySessionId(sessions, null)).toBe("older");
  expect(resolveDeliverySessionId([], "older")).toBeNull();
});

let bundle: string;
const windows: Window[] = [];
beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { flush } from 'solid-js';
        import '../main';
        const origDispatch = window.dispatchEvent.bind(window);
        window.dispatchEvent = function(e) { const r = origDispatch(e); try { flush(); } catch {} return r; };
        const origElemDispatch = EventTarget.prototype.dispatchEvent;
        EventTarget.prototype.dispatchEvent = function(e) { const r = origElemDispatch.call(this, e); try { flush(); } catch {} return r; };
        const origClick = HTMLElement.prototype.click;
        HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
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
  const messages: { kind: string; cmd: Record<string, any> }[] = [];
  const emit = (name: string, detail: object) => win.dispatchEvent(new win.CustomEvent(name, { detail }));
  Object.assign(win, { ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) } });
  win.eval(bundle);
  const latest = (type: string) => messages.filter(m => m.cmd?.type === type).at(-1)?.cmd;
  emit("gfp:ai-settings", { request_id: latest("get_settings")!.request_id, engine: "claude", installed: { claude: true, codex: true }, error: null });
  emit("gfp:echoes-sessions", { active_project_id: "case-a", projects: [{ id: "case-a", name: "案件A", last_active_ms: 1 }, { id: "case-b", name: "案件B", last_active_ms: 0 }] });
  emit("gfp:pane-state", { project_id: "case-a", pane });
  const doc = win.document;
  const choosePackage = (screen: string) => {
    doc.querySelector<HTMLButtonElement>('button[aria-label="画面を切り替え"]')!.click();
    doc.querySelector<HTMLButtonElement>(`[role="menuitemradio"][data-screen="${screen}"]`)!.click();
  };
  const click = (text: string) => {
    const button = [...doc.querySelectorAll<HTMLButtonElement>("button")].find(b => b.textContent === text);
    expect(button, `button: ${text}`).toBeDefined();
    button!.click();
  };
  return { win, doc, messages, emit, latest, choosePackage, click };
}

test("成果品・納品画面でCAD清書物と清書依頼を扱い、CADの清書STEPへ移動できる", () => {
  const m = mount({ last_screen: "delivery", companion_open: true, companion_side: "right" });
  m.emit("gfp:plan", {
    project_id: "case-a",
    view: {
      documents: [{
        path: "GFP/plan.gfp",
        mtime_ms: 1000,
        sheets: [],
        exports: [
          { path: "GFP/plan.pdf", kind: "pdf", mtime_ms: 2000, size: 60_000 },
          { path: "GFP/plan.json", kind: "json", mtime_ms: 2000, size: 4_096 },
        ],
      }],
      error: null,
    },
  });
  const ws = m.doc.querySelector(".delivery-workspace")!;
  expect(ws).not.toBeNull();
  expect(m.doc.querySelector(".package-entry")).toBeNull();
  const cadCard = ws.querySelector('[aria-label="CADの清書物"]')!;
  expect(cadCard.textContent).toContain("GFP/plan.gfp");
  expect(cadCard.textContent).toContain("GFP/plan.pdf");
  expect(cadCard.textContent).toContain("清書 PDF（A3）");
  expect(cadCard.textContent).toContain("JSON（cad-core）");
  expect(cadCard.textContent).toContain("59 KB");
  expect(cadCard.textContent).toContain("検収");

  m.click("DXF（AutoCAD / Jw_cad）を書き出す");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("[成果品・納品の閲覧対象]");
  expect(composer.value).toContain("図面文書: GFP/plan.gfp");
  expect(composer.value).toContain('plan_export format="dxf"');
  expect(m.latest("submit")).toBeUndefined();

  // 入力中の文章は上書きしない
  composer.value = "手元の下書き";
  composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  m.click("GLB（3D）を書き出す");
  expect(composer.value).toBe("手元の下書き");
  expect(ws.querySelector('[role="status"]')!.textContent).toContain("入力中の文章を残しています");

  // CAD の清書 STEP へ直接移動できる
  m.click("CADの清書STEPを開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "cad", cad_step: "export" });
});

test("成果品・納品画面で積算の確認版CSV出力と納品台帳を扱い、見積確認STEPへ移動できる", () => {
  const m = mount({ last_screen: "delivery", companion_open: true, companion_side: "right" });
  m.emit("gfp:phases", {
    project_id: "case-a",
    facts: {
      sources: null,
      sessions,
      deliveries: [
        { session_id: "older", path: "GFP/見積_20261120.csv", revision: 2, snapshot_id: "snap-1", delivered_at: "2026-11-20T09:30:00Z", size: 12_345 },
      ],
    },
  });

  // 初期選択案（older）の確認版一覧を自動で読む
  const readReq = m.latest("review_read")!;
  expect(readReq).toMatchObject({ project_id: "case-a", session_id: "older", query: { kind: "current" } });

  const target = { project_id: "case-a", session_id: "older" };
  const version = {
    id: "01900000-0000-7000-8000-000000000038",
    input: { name: "社内1次確認", reviewer: "佐藤", scope: "土間・躯体", comment: "鉄筋径は回答待ち", acknowledged_unresolved: true },
    created_at: "2026-11-20T08:00:00Z",
    recorded_revision: 3,
    source: { revision: 2, sha256: "a".repeat(64), size: 512 },
    summary: { revision: 2, total: 1_280_000, rows: [{ item: {} as any, amount: 1_280_000, quantity_status: "adopted", quantity_basis: "", inclusion: "", amount_basis: "" }], documents: [], issues: [{ kind: "unanswered", id: "q1", item_ids: [], message: "鉄筋径の回答待ち" }], confirmations: [], premises: [], strategy: null },
  };
  m.emit("gfp:review-read", {
    ...readReq,
    state: { target, current: { revision: 3, head: null }, summary: version.summary, versions: [version], history: [] },
    error: null,
  });

  const ws = m.doc.querySelector(".delivery-workspace")!;
  const estCard = ws.querySelector('[aria-label="積算の成果品と確認版出力"]')!;
  expect(estCard.textContent).toContain("社内1次確認");
  expect(estCard.textContent).toContain("元保存版 2");
  expect(estCard.textContent).toContain("佐藤");
  expect(estCard.textContent).toContain("1,280,000 円");

  // 確認版 CSV を直接出力（native IPC）
  m.click("この確認版をCSVへ出力");
  const expReq = m.latest("review_export")!;
  expect(expReq).toMatchObject({ project_id: "case-a", session_id: "older", version_id: version.id });

  // 別案の遅延応答は無視する
  m.emit("gfp:review-exported", { ...expReq, session_id: "newer", receipt: { target, version_id: version.id, source: version.source, path: "GFP/wrong.csv" }, error: null });
  expect(estCard.textContent).not.toContain("GFP/wrong.csv");

  // 正しい応答で出力先パスを表示する
  m.emit("gfp:review-exported", { ...expReq, receipt: { target, version_id: version.id, source: version.source, path: "GFP/確認版_社内1次確認.csv" }, error: null });
  expect(estCard.textContent).toContain("確認版のCSVを出力しました: GFP/確認版_社内1次確認.csv");

  // 納品台帳の表示（保存版が進んでいる注記を含む）
  const ledger = ws.querySelector('[aria-label="納品台帳"]')!;
  expect(ledger.textContent).toContain("GFP/見積_20261120.csv");
  expect(ledger.textContent).toContain("採用案");
  expect(ledger.textContent).toContain("版2");
  expect(ledger.textContent).toContain("現在の保存版は 版3");

  // 現在の積算案の CSV 出力をチャットで頼む
  m.click("現在の積算案のCSV出力をチャットで頼む");
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  expect(composer.value).toContain("[成果品・納品の閲覧対象]");
  expect(composer.value).toContain("積算案ID: older");
  expect(composer.value).toContain("採用案");

  // 出力する積算案を切り替えると pane state と確認版読取が切り替わる
  const select = ws.querySelector<HTMLSelectElement>('select[aria-label="出力する積算案"]')!;
  select.value = "newer";
  select.dispatchEvent(new m.win.Event("change", { bubbles: true }));
  expect(m.latest("screen_changed")).toMatchObject({ estimate_session_id: "newer" });
  const newerRead = m.latest("review_read")!;
  expect(newerRead).toMatchObject({ project_id: "case-a", session_id: "newer", query: { kind: "current" } });
  m.emit("gfp:review-read", { ...newerRead, state: { target: { project_id: "case-a", session_id: "newer" }, current: { revision: 5, head: null }, summary: version.summary, versions: [], history: [] }, error: null });

  // gfp:estimate の通知で選択中の案の確認版一覧を再読込する
  m.emit("gfp:estimate", { project_id: "case-a", view: {} });
  expect(m.latest("review_read")!.request_id).not.toBe(newerRead.request_id);

  // 積算の見積確認 STEP へ移動する
  m.click("積算の見積確認STEPを開く");
  expect(m.latest("screen_changed")).toMatchObject({ screen: "estimate-v2", estimate_session_id: "newer", estimate_step: "review" });
});

test("成果品・納品画面からの通常送信は閲覧対象を1回だけ添える", () => {
  const m = mount({ last_screen: "delivery", estimate_session_id: "older", companion_open: true, companion_side: "right" });
  m.emit("gfp:plan", { project_id: "case-a", view: { documents: [{ path: "GFP/plan.gfp", mtime_ms: 1, sheets: [] }], error: null } });
  m.emit("gfp:phases", { project_id: "case-a", facts: { sources: null, sessions, deliveries: [] } });
  const composer = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  composer.value = "成果品の一覧を整理して";
  composer.dispatchEvent(new m.win.Event("input", { bubbles: true }));
  m.click("送信");
  const sent = m.latest("submit")!.text as string;
  expect(sent.match(/\[成果品・納品の閲覧対象\]/g)).toHaveLength(1);
  expect(sent).toContain("案件ID: case-a");
  expect(sent).toContain("図面文書: GFP/plan.gfp");
  expect(sent).toContain("積算案ID: older");
});
