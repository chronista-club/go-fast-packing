import { afterEach, beforeAll, expect, test } from "bun:test";
import { build } from "esbuild";
import { solidPlugin } from "../../../scripts/solid-plugin.mjs";
import { Window, type HTMLButtonElement, type HTMLTextAreaElement } from "happy-dom";

let bundle: string;
const windows: Window[] = [];

beforeAll(async () => {
  const result = await build({
    stdin: {
      contents: `import { flush } from 'solid-js';
        import '../../main';
        const origDispatch = window.dispatchEvent.bind(window);
        window.dispatchEvent = function(e) { const r = origDispatch(e); try { flush(); } catch {} return r; };
        const origElemDispatch = EventTarget.prototype.dispatchEvent;
        EventTarget.prototype.dispatchEvent = function(e) { const r = origElemDispatch.call(this, e); try { flush(); } catch {} return r; };
        const origClick = HTMLElement.prototype.click;
        HTMLElement.prototype.click = function() { origClick.call(this); try { flush(); } catch {} };
        flush();`,
      resolveDir: import.meta.dir,
      loader: "tsx",
    },
    bundle: true,
    write: false,
    format: "iife",
    platform: "browser",
    preserveSymlinks: true,
    plugins: [solidPlugin()],
    loader: { ".svg": "text" },
  });
  bundle = result.outputFiles![0].text;
});

afterEach(() => {
  for (const win of windows.splice(0)) win.happyDOM.abort();
});

function mountApp(settleSettings = true) {
  const win = new Window({
    settings: {
      enableJavaScriptEvaluation: true,
      suppressInsecureJavaScriptEnvironmentWarning: true,
    },
  });
  windows.push(win);
  Object.defineProperty(win, "localStorage", {
    get() {
      throw new win.DOMException("opaque origin", "SecurityError");
    },
  });
  win.document.body.innerHTML = '<div id="root"></div>';
  const messages: { kind: string; cmd: Record<string, any> }[] = [];
  const emit = (name: string, detail: object) =>
    win.dispatchEvent(new win.CustomEvent(name, { detail }));
  Object.assign(win, {
    ipc: { postMessage: (raw: string) => messages.push(JSON.parse(raw)) },
  });
  win.eval(bundle);
  const latest = (type: string) =>
    messages.filter((m) => m.cmd?.type === type).at(-1)?.cmd;
  if (settleSettings) {
    emit("gfp:ai-settings", {
      request_id: latest("get_settings")!.request_id,
      engine: "agy",
      installed: { claude: true, codex: true, agy: true },
      error: null,
    });
  }
  return { win, doc: win.document, messages, emit, latest };
}

test("Gemini の stop_turn は request_id 一致の応答だけを反映し、会話本文を汚さず engine_exited でも停止を終端する", () => {
  const m = mountApp();
  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "agy", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });
  m.emit("gfp:conversation-status", { project_id: "case-a", busy: true });

  const stopBtn = () =>
    m.doc.querySelector<HTMLButtonElement>('button[aria-label="応答を停止"]');
  expect(stopBtn()).not.toBeNull();
  stopBtn()!.click();

  const stopCmd = m.latest("stop_turn");
  expect(stopCmd?.project_id).toBe("case-a");
  expect(typeof stopCmd?.request_id).toBe("string");
  expect(stopBtn()?.disabled).toBe(true);
  expect(stopBtn()?.textContent).toContain("停止中");

  // 古い request_id のエラーは無視する
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: "stale-request-id",
    error: "古い失敗",
  });
  expect(m.doc.querySelector(".chat-stop-error")).toBeNull();
  expect(stopBtn()?.disabled).toBe(true);

  // 一致する request_id の失敗は .chat-stop-error にだけ出て再試行でき、会話本文には混入しない
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: stopCmd!.request_id,
    error: "停止できる Gemini の会話がありません",
  });
  expect(m.doc.querySelector(".chat-stop-error")?.textContent).toBe(
    "停止できる Gemini の会話がありません",
  );
  expect(m.doc.querySelector(".chat-log")?.textContent ?? "").not.toContain(
    "停止できる Gemini の会話がありません",
  );
  expect(stopBtn()?.disabled).toBe(false);

  // 再試行の ACK (error: null) は完了扱いせず停止中を維持し、engine_exited で停止と busy を終端する
  stopBtn()!.click();
  const retryCmd = m.latest("stop_turn");
  expect(retryCmd?.request_id).not.toBe(stopCmd!.request_id);
  m.emit("gfp:stop-turn", {
    project_id: "case-a",
    request_id: retryCmd!.request_id,
    error: null,
  });
  expect(m.doc.querySelector(".chat-stop-error")).toBeNull();
  expect(stopBtn()?.disabled).toBe(true);

  m.emit("gfp:echoes-event", {
    project_id: "case-a",
    event: { kind: "engine_exited", message: "cancelled" },
  });
  expect(stopBtn()).toBeNull();
  const sendBtn = [...m.doc.querySelectorAll<HTMLButtonElement>(".chat-input button")].find(
    (b) => b.textContent?.trim() === "送信",
  );
  expect(sendBtn?.disabled).toBe(false);
});

test("案件未選択時は設定読込前を含めチャットの入力欄・画像添付・送信ボタンを非活性にして「送信」ラベルと案内を維持し、案件選択で活性化する", () => {
  const m = mountApp(false);
  const bootSendBtn = m.doc.querySelector<HTMLButtonElement>(".chat-input button:last-of-type")!;
  expect(bootSendBtn.disabled).toBe(true);
  expect(bootSendBtn.textContent?.trim()).toBe("送信");

  m.emit("gfp:ai-settings", {
    request_id: m.latest("get_settings")!.request_id,
    engine: "agy",
    installed: { claude: true, codex: true, agy: true },
    error: null,
  });
  m.emit("gfp:echoes-sessions", { active_project_id: "", projects: [] });

  const textarea = m.doc.querySelector<HTMLTextAreaElement>(".chat-input textarea")!;
  const attachBtn = m.doc.querySelector<HTMLButtonElement>('button[aria-label="画像を添付"]')!;
  const sendBtn = () =>
    [...m.doc.querySelectorAll<HTMLButtonElement>(".chat-input button")].find(
      (b) => b.textContent?.trim() === "送信",
    );

  expect(textarea.disabled).toBe(true);
  expect(textarea.placeholder).toBe("左のサイドバーでプロジェクトを選ぶとチャットできます");
  expect(attachBtn.disabled).toBe(true);
  expect(sendBtn()).toBeDefined();
  expect(sendBtn()!.disabled).toBe(true);

  m.emit("gfp:echoes-sessions", {
    active_project_id: "case-a",
    projects: [{ id: "case-a", name: "案件A", engine: "agy", last_active_ms: 1 }],
  });
  m.emit("gfp:pane-state", { project_id: "case-a", pane: null });

  expect(textarea.disabled).toBe(false);
  expect(textarea.placeholder).toBe("メッセージを入力（Enter で送信 / Shift+Enter で改行）");
  expect(attachBtn.disabled).toBe(false);
  expect(sendBtn()!.disabled).toBe(false);
});
